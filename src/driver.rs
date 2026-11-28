//! The driver: the Claude plan's usage limits, which are account-wide, not
//! per session. Claude Code hands them only to a status line command, so
//! `pitwall statusline` saves them to a file and the screens read it.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::transcript::Ts;

/// The rate limits as the latest status line run saw them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Driver {
    pub received_at: Ts,
    /// The 5-hour session window.
    pub session: Option<Window>,
    /// The 7-day weekly window.
    pub week: Option<Window>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Window {
    /// 0 to 100.
    pub used_percentage: f64,
    pub resets_at: Ts,
}

impl Window {
    /// Usage at `now`: 0 once the window has reset, since nothing has
    /// counted against the new one that the file could know of.
    pub fn used_at(&self, now: Ts) -> f64 {
        if now >= self.resets_at { 0.0 } else { self.used_percentage }
    }
}

/// How close a plan window is to its limit, as FUEL's zones are to the dumb zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageZone {
    Clear,
    /// 50% or more.
    Half,
    /// 75% or more.
    Low,
    /// 90% or more.
    Limit,
}

impl UsageZone {
    pub fn of(used_percentage: f64) -> Self {
        match used_percentage {
            u if u >= 90.0 => Self::Limit,
            u if u >= 75.0 => Self::Low,
            u if u >= 50.0 => Self::Half,
            _ => Self::Clear,
        }
    }

    /// The `snapshot --json` name, which the app mod draws.
    pub fn name(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::Half => "half",
            Self::Low => "low",
            Self::Limit => "limit",
        }
    }
}

impl Driver {
    /// Reads the status line input Claude Code sends: `rate_limits.five_hour`
    /// and `rate_limits.seven_day`, each with `used_percentage` and
    /// `resets_at` in Unix seconds. `None` without either window.
    pub fn from_status_line(input: &Value, now: Ts) -> Option<Driver> {
        let window = |key: &str| {
            let w = &input["rate_limits"][key];
            Some(Window {
                used_percentage: w["used_percentage"].as_f64()?,
                resets_at: DateTime::<Utc>::from_timestamp(w["resets_at"].as_i64()?, 0)?,
            })
        };
        let driver = Driver { received_at: now, session: window("five_hour"), week: window("seven_day") };
        (driver.session.is_some() || driver.week.is_some()).then_some(driver)
    }

    /// The status line text: `5h 34% · 7d 61%`.
    pub fn status_line(&self) -> String {
        [("5h", self.session), ("7d", self.week)]
            .into_iter()
            .filter_map(|(name, w)| w.map(|w| format!("{name} {:.0}%", w.used_at(self.received_at))))
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// Claude Code drops a window once it resets, until a response brings the
    /// new one; the previous window stays, so its row shows the reset.
    fn keep_dropped(mut self, previous: Option<Driver>) -> Driver {
        if let Some(previous) = previous {
            self.session = self.session.or(previous.session);
            self.week = self.week.or(previous.week);
        }
        self
    }

    pub fn load(path: &Path) -> Option<Driver> {
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    /// Writes through a temporary file, so a screen that reads while
    /// several sessions write never sees half a file.
    fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension(format!("tmp{}", std::process::id()));
        fs::write(&tmp, serde_json::to_vec(self)?)?;
        fs::rename(tmp, path)
    }
}

pub fn path() -> Option<PathBuf> {
    crate::transcript::cache_dir().map(|dir| dir.join("driver.json"))
}

/// `pitwall statusline`: saves the rate limits from stdin and prints the
/// status line. It never fails, since Claude Code would show the error in
/// the status line; without rate limits it prints nothing and keeps the file.
pub fn run_status_line() {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let Some(driver) = serde_json::from_str(&input).ok().and_then(|v| Driver::from_status_line(&v, Utc::now())) else {
        return;
    };
    let driver = match path() {
        Some(path) => {
            let driver = driver.keep_dropped(Driver::load(&path));
            let _ = driver.save(&path);
            driver
        }
        None => driver,
    };
    println!("{}", driver.status_line());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_both_windows_from_the_status_line_input() {
        let now: Ts = "2026-01-01T10:00:00Z".parse().unwrap();
        let input = json!({ "rate_limits": {
            "five_hour": { "used_percentage": 34.4, "resets_at": 1_767_272_400 },
            "seven_day": { "used_percentage": 61.0, "resets_at": 1_767_603_600 },
        }});
        let d = Driver::from_status_line(&input, now).unwrap();
        assert_eq!(d.session.unwrap().resets_at, "2026-01-01T13:00:00Z".parse::<Ts>().unwrap());
        assert_eq!(d.status_line(), "5h 34% · 7d 61%");
        assert_eq!(d.session.unwrap().used_at("2026-01-01T13:00:00Z".parse().unwrap()), 0.0);
        assert_eq!(Driver::from_status_line(&json!({ "model": {} }), now), None);
    }

    #[test]
    fn a_dropped_window_stays_and_zones_follow_usage() {
        let now: Ts = "2026-01-01T10:00:00Z".parse().unwrap();
        let w = |used| Some(Window { used_percentage: used, resets_at: now });
        let previous = Driver { received_at: now, session: w(80.0), week: w(20.0) };
        let latest = Driver { received_at: now, session: None, week: w(21.0) };
        let kept = latest.keep_dropped(Some(previous));
        assert_eq!((kept.session, kept.week), (w(80.0), w(21.0)));
        let zones: Vec<_> = [49.9, 50.0, 75.0, 90.0].map(UsageZone::of).into();
        assert_eq!(zones, [UsageZone::Clear, UsageZone::Half, UsageZone::Low, UsageZone::Limit]);
    }

    #[test]
    fn saves_and_loads_the_file() {
        let dir = std::env::temp_dir().join(format!("pitwall-driver-{}", std::process::id()));
        let path = dir.join("driver.json");
        let now: Ts = "2026-01-01T10:00:00Z".parse().unwrap();
        let d = Driver { received_at: now, session: None, week: Some(Window { used_percentage: 5.0, resets_at: now }) };
        d.save(&path).unwrap();
        assert_eq!(Driver::load(&path), Some(d));
        fs::remove_dir_all(dir).unwrap();
    }
}
