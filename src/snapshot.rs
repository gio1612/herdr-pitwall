//! The `snapshot --json` format: one object with everything a panel draws,
//! projected from `Telemetry` at a moment. The structs here are the contract.

use std::path::Path;

use chrono::{Local, SecondsFormat};
use serde::Serialize;

use crate::telemetry::{CallStatus, CarState, Telemetry};
use crate::transcript::Ts;

const MINUTES: usize = 60;
const RADIO_ROWS: usize = 30;

#[derive(Serialize)]
pub struct Snapshot<'a> {
    session: Option<Session<'a>>,
    car_state: Car<'a>,
    laps: u32,
    clock_seconds: i64,
    context: Context,
    /// Share of input-side tokens read from the cache, 0 to 1.
    cache_hit: Option<f64>,
    totals: Totals,
    /// Output tokens per minute for the last 60 minutes, oldest first.
    output_per_minute: Vec<u64>,
    /// Most calls first.
    tools: Vec<Tool<'a>>,
    /// Newest first.
    radio: Vec<Radio<'a>>,
}

#[derive(Serialize)]
struct Session<'a> {
    path: String,
    title: Option<&'a str>,
    model: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Car<'a> {
    Idle,
    Parked { idle_minutes: i64 },
    Thinking,
    Tool { tool: &'a str },
}

#[derive(Serialize)]
struct Context {
    used: u64,
    limit: u64,
}

#[derive(Serialize)]
struct Totals {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
    thinking: u64,
}

#[derive(Serialize)]
struct Tool<'a> {
    name: &'a str,
    calls: u32,
    errors: u32,
    in_flight: usize,
    last_ms: Option<i64>,
    avg_ms: Option<i64>,
    max_ms: Option<i64>,
    /// The latest call was the tool's fastest.
    best: bool,
}

#[derive(Serialize)]
struct Radio<'a> {
    /// RFC 3339 in local time, so characters 11..19 are the wall clock.
    ts: String,
    tool: &'a str,
    summary: &'a str,
    status: &'static str,
    /// For a call in flight, how long it has run so far.
    duration_ms: Option<i64>,
}

pub fn project<'a>(t: &'a Telemetry, session: Option<&Path>, context_limit: u64, now: Ts) -> Snapshot<'a> {
    let totals = t.totals();
    Snapshot {
        session: session.map(|path| Session {
            path: path.to_string_lossy().into_owned(),
            title: t.title(),
            model: t.model(),
        }),
        car_state: match t.car_state(now) {
            CarState::Idle => Car::Idle,
            CarState::Parked { minutes } => Car::Parked { idle_minutes: minutes },
            CarState::Thinking => Car::Thinking,
            CarState::ToolRunning(tool) => Car::Tool { tool },
        },
        laps: t.laps(),
        clock_seconds: t.clock_seconds(now),
        context: Context {
            used: t.context_used(),
            limit: context_limit,
        },
        cache_hit: t.cache_hit_rate(),
        totals: Totals {
            input: totals.input,
            output: totals.output,
            cache_read: totals.cache_read,
            cache_write: totals.cache_write,
            thinking: totals.thinking,
        },
        output_per_minute: t.output_per_minute(now, MINUTES),
        tools: t
            .tools_ranked()
            .into_iter()
            .map(|(name, stats)| Tool {
                name,
                calls: stats.calls,
                errors: stats.errors,
                in_flight: t.in_flight(name),
                last_ms: stats.last_ms,
                avg_ms: stats.avg_ms(),
                max_ms: (stats.completed > 0).then_some(stats.max_ms),
                best: stats.last_is_best(),
            })
            .collect(),
        radio: t
            .radio()
            .take(RADIO_ROWS)
            .map(|entry| Radio {
                ts: entry
                    .ts
                    .with_timezone(&Local)
                    .to_rfc3339_opts(SecondsFormat::Millis, false),
                tool: &entry.tool,
                summary: &entry.summary,
                status: match entry.status {
                    CallStatus::InFlight => "in_flight",
                    CallStatus::Ok => "ok",
                    CallStatus::Error => "error",
                    CallStatus::Dnf => "dnf",
                },
                duration_ms: match entry.status {
                    CallStatus::InFlight => Some((now - entry.ts).num_milliseconds().max(0)),
                    _ => entry.duration_ms,
                },
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::parse_line;
    use serde_json::{Value, json};

    fn fold(jsonl: &str) -> Telemetry {
        let mut t = Telemetry::default();
        for record in jsonl.lines().flat_map(parse_line) {
            t.apply(record);
        }
        t
    }

    /// The JSON a reader gets, with radio times moved to UTC so the test does
    /// not depend on the machine's zone.
    fn json_at(t: &Telemetry, session: Option<&Path>, now: &str) -> Value {
        let mut v = serde_json::to_value(project(t, session, 200_000, now.parse().unwrap())).unwrap();
        for entry in v["radio"].as_array_mut().unwrap() {
            let ts = chrono::DateTime::parse_from_rfc3339(entry["ts"].as_str().unwrap()).unwrap();
            entry["ts"] = json!(ts.with_timezone(&chrono::Utc).to_rfc3339_opts(SecondsFormat::Millis, true));
        }
        v
    }

    #[test]
    fn fixture_session_as_json() {
        let t = fold(include_str!("../tests/fixtures/session.jsonl"));
        let mut per_minute = vec![0; 60];
        // req_1 (300 out) three minutes before 10:03, req_2 (50 out) one minute before.
        per_minute[56] = 300;
        per_minute[58] = 50;
        assert_eq!(
            json_at(&t, Some(Path::new("/p/s1.jsonl")), "2026-01-01T10:03:30Z"),
            json!({
                "session": { "path": "/p/s1.jsonl", "title": "Build the pitwall", "model": "claude-opus-5-5" },
                "car_state": { "kind": "thinking" },
                "laps": 2,
                "clock_seconds": 210,
                "context": { "used": 1704, "limit": 200000 },
                "cache_hit": 2500.0 / 3214.0,
                "totals": { "input": 14, "output": 350, "cache_read": 2500, "cache_write": 700, "thinking": 120 },
                "output_per_minute": per_minute,
                "tools": [
                    { "name": "Bash", "calls": 2, "errors": 1, "in_flight": 0, "last_ms": 4000, "avg_ms": 2750, "max_ms": 4000, "best": false },
                    { "name": "Read", "calls": 1, "errors": 0, "in_flight": 0, "last_ms": 250, "avg_ms": 250, "max_ms": 250, "best": true },
                ],
                "radio": [
                    { "ts": "2026-01-01T10:02:00.100Z", "tool": "Bash", "summary": "Build release", "status": "error", "duration_ms": 4000 },
                    { "ts": "2026-01-01T10:02:00.000Z", "tool": "Read", "summary": "main.rs", "status": "ok", "duration_ms": 250 },
                    { "ts": "2026-01-01T10:00:06.500Z", "tool": "Bash", "summary": "List files", "status": "ok", "duration_ms": 1500 },
                ],
            })
        );
    }

    #[test]
    fn a_running_call_reports_its_time_so_far() {
        let t = fold(concat!(
            r#"{"type":"user","timestamp":"2026-01-01T10:00:00Z","origin":{"kind":"human"},"message":{"content":"go"}}"#,
            "\n",
            r#"{"type":"assistant","timestamp":"2026-01-01T10:00:01Z","requestId":"r1","message":{"stop_reason":"tool_use","usage":{},"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"description":"Run tests"}}]}}"#,
        ));
        let v = json_at(&t, Some(Path::new("/s.jsonl")), "2026-01-01T10:00:04.500Z");
        assert_eq!(v["car_state"], json!({ "kind": "tool", "tool": "Bash" }));
        assert_eq!(v["tools"][0]["in_flight"], 1);
        assert_eq!(v["tools"][0]["last_ms"], Value::Null);
        assert_eq!(v["tools"][0]["max_ms"], Value::Null);
        assert_eq!(v["radio"][0]["status"], "in_flight");
        assert_eq!(v["radio"][0]["duration_ms"], 3500);
    }

    #[test]
    fn idle_parked_and_missing_sessions() {
        let t = fold(concat!(
            r#"{"type":"user","timestamp":"2026-01-01T10:00:00Z","origin":{"kind":"human"},"message":{"content":"go"}}"#,
            "\n",
            r#"{"type":"assistant","timestamp":"2026-01-01T10:00:03Z","requestId":"r1","message":{"stop_reason":"end_turn","usage":{},"content":[]}}"#,
        ));
        let s = Some(Path::new("/s.jsonl"));
        assert_eq!(json_at(&t, s, "2026-01-01T10:05:00Z")["car_state"], json!({ "kind": "idle" }));
        assert_eq!(
            json_at(&t, s, "2026-01-01T10:40:03Z")["car_state"],
            json!({ "kind": "parked", "idle_minutes": 40 })
        );

        let none = json_at(&Telemetry::default(), None, "2026-01-01T10:00:00Z");
        assert_eq!(none["session"], Value::Null);
        assert_eq!(none["cache_hit"], Value::Null);
        assert_eq!(none["tools"], json!([]));
    }
}
