//! The alarm thresholds: each one from its environment variable, else the
//! settings file, else its default. The file keeps only values that differ
//! from the default, so a later default still reaches an untouched setting.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::telemetry::Limits;

#[derive(Clone, Copy)]
enum Unit {
    Tokens,
    Usd,
}

/// One threshold: its key in the file, its variable, and where it lives in
/// `Limits`.
struct Field {
    key: &'static str,
    env: &'static str,
    unit: Unit,
    get: fn(&Limits) -> f64,
    set: fn(&mut Limits, f64),
}

const FIELDS: [Field; 5] = [
    Field { key: "context_limit", env: "PITWALL_CONTEXT_LIMIT", unit: Unit::Tokens,
        get: |l| l.context as f64, set: |l, v| l.context = v as u64 },
    Field { key: "near_dumb", env: "PITWALL_NEAR_DUMB", unit: Unit::Tokens,
        get: |l| l.near_dumb as f64, set: |l, v| l.near_dumb = v as u64 },
    Field { key: "dumb", env: "PITWALL_DUMB", unit: Unit::Tokens,
        get: |l| l.dumb as f64, set: |l, v| l.dumb = v as u64 },
    Field { key: "deep_dumb", env: "PITWALL_DEEP_DUMB", unit: Unit::Tokens,
        get: |l| l.deep_dumb as f64, set: |l, v| l.deep_dumb = v as u64 },
    Field { key: "burn_usd", env: "PITWALL_BURN_USD", unit: Unit::Usd,
        get: |l| l.burn_usd, set: |l, v| l.burn_usd = v },
];

/// What the settings file holds: a key and its number per changed setting.
type Saved = BTreeMap<String, f64>;

/// `$XDG_CONFIG_HOME/pitwall/settings.json`, else `~/.config/pitwall/settings.json`.
pub fn path() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
        Some(dir) if dir.is_absolute() => dir,
        _ => PathBuf::from(std::env::var_os("HOME")?).join(".config"),
    };
    Some(base.join("pitwall").join("settings.json"))
}

/// A missing file is an empty one; an unreadable one is an error, so a typo
/// made by hand does not silently fall back to the defaults.
fn load(path: &Path) -> Result<Saved, String> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Saved::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Writes through a temporary file, so a pane polling the file never reads
/// half of it. No changed setting leaves no file.
fn save(path: &Path, saved: &Saved) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    if saved.is_empty() {
        return match fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(fail(e)),
            _ => Ok(()),
        };
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(fail)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let json = serde_json::to_vec_pretty(saved).map_err(|e| e.to_string())?;
    fs::write(&tmp, json).map_err(fail)?;
    fs::rename(&tmp, path).map_err(fail)
}

/// A positive number. Tokens are whole and may end in k or M: 150k, 1M, 1.5M.
fn parse(unit: Unit, raw: &str) -> Option<f64> {
    let raw = raw.trim().replace(['_', ','], "");
    let value = match unit {
        Unit::Usd => raw.strip_prefix('$').unwrap_or(&raw).parse::<f64>().ok()?,
        Unit::Tokens => {
            let (digits, scale) = match raw.chars().last()? {
                'k' | 'K' => (&raw[..raw.len() - 1], 1e3),
                'm' | 'M' => (&raw[..raw.len() - 1], 1e6),
                _ => (raw.as_str(), 1.0),
            };
            let n = (digits.parse::<f64>().ok()? * scale).round();
            (n <= u64::MAX as f64).then_some(n)?
        }
    };
    (value.is_finite() && value > 0.0).then_some(value)
}

fn check(limits: &Limits) -> Result<(), String> {
    if limits.near_dumb <= limits.dumb && limits.dumb <= limits.deep_dumb {
        Ok(())
    } else {
        Err("NEAR DUMB, DUMB ZONE and DEEP DUMB must not decrease".into())
    }
}

/// The settings with the file applied, before the environment.
fn with_saved(saved: &Saved) -> Result<Limits, String> {
    let mut limits = Limits::default();
    for (key, &value) in saved {
        let field = FIELDS.iter().find(|f| f.key == key).ok_or(format!("unknown setting {key:?}"))?;
        (field.set)(&mut limits, value);
    }
    Ok(limits)
}

/// The thresholds every screen uses: each variable, else the file, else the default.
pub fn limits() -> Result<Limits, String> {
    let saved = path().map_or(Ok(Saved::new()), |p| load(&p))?;
    let mut limits = with_saved(&saved)?;
    for field in &FIELDS {
        if let Ok(raw) = std::env::var(field.env) {
            let value = parse(field.unit, &raw).ok_or(format!("{} must be a positive number, got {raw:?}", field.env))?;
            (field.set)(&mut limits, value);
        }
    }
    check(&limits)?;
    Ok(limits)
}

/// One row of `pitwall settings`: the value the file gives, its default, and
/// the variable's raw text when one overrides it.
#[derive(Serialize)]
struct Row {
    key: &'static str,
    env: &'static str,
    value: f64,
    default: f64,
    env_value: Option<String>,
}

#[derive(Serialize)]
struct Report {
    path: String,
    fields: Vec<Row>,
}

fn report(path: &Path, saved: &Saved) -> Result<String, String> {
    let limits = with_saved(saved)?;
    let defaults = Limits::default();
    let fields = FIELDS.iter().map(|f| Row {
        key: f.key,
        env: f.env,
        value: (f.get)(&limits),
        default: (f.get)(&defaults),
        env_value: std::env::var(f.env).ok(),
    });
    let out = Report { path: path.display().to_string(), fields: fields.collect() };
    serde_json::to_string(&out).map_err(|e| e.to_string())
}

/// `pitwall settings [set KEY=VALUE...]`: prints the settings as JSON, after
/// applying each assignment. An empty value goes back to the default. The
/// assignments are checked together and saved only when all of them pass.
pub fn run(assignments: &[String]) -> Result<(), String> {
    let path = path().ok_or("HOME is not set")?;
    let mut saved = load(&path)?;
    if !assignments.is_empty() {
        let defaults = Limits::default();
        for assignment in assignments {
            let (key, raw) = assignment.split_once('=').ok_or(format!("expected KEY=VALUE, got {assignment:?}"))?;
            let field = FIELDS.iter().find(|f| f.key == key).ok_or(format!("unknown setting {key:?}"))?;
            let value = if raw.trim().is_empty() {
                (field.get)(&defaults)
            } else {
                parse(field.unit, raw).ok_or(format!("{key} must be a positive number, got {raw:?}"))?
            };
            if value == (field.get)(&defaults) {
                saved.remove(key);
            } else {
                saved.insert(key.to_owned(), value);
            }
        }
        check(&with_saved(&saved)?)?;
        save(&path, &saved)?;
    }
    println!("{}", report(&path, &saved)?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tokens_with_a_suffix_and_dollars_with_a_sign() {
        let tokens = |raw| parse(Unit::Tokens, raw);
        assert_eq!(tokens("150k"), Some(150_000.0));
        assert_eq!(tokens("1.00M"), Some(1_000_000.0));
        assert_eq!(tokens(" 250,000 "), Some(250_000.0));
        assert_eq!(tokens("0"), None);
        assert_eq!(tokens("-5k"), None);
        assert_eq!(tokens("lots"), None);
        assert_eq!(parse(Unit::Usd, "$2.50"), Some(2.5));
    }

    #[test]
    fn saves_only_changes_and_refuses_thresholds_that_decrease() {
        let dir = std::env::temp_dir().join(format!("pitwall-settings-{}", std::process::id()));
        let path = dir.join("settings.json");
        let mut saved = Saved::new();
        saved.insert("dumb".into(), 250_000.0);
        save(&path, &saved).unwrap();
        assert_eq!(with_saved(&load(&path).unwrap()).unwrap().dumb, 250_000);
        assert_eq!(with_saved(&load(&path).unwrap()).unwrap().near_dumb, Limits::default().near_dumb);

        saved.insert("deep_dumb".into(), 100_000.0);
        assert!(check(&with_saved(&saved).unwrap()).is_err());

        save(&path, &Saved::new()).unwrap();
        assert!(!path.exists());
        assert_eq!(load(&path).unwrap(), Saved::new());
        fs::remove_dir_all(dir).unwrap();
    }
}
