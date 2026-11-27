//! The `snapshot --json` format: one object with everything a panel draws,
//! projected from `Telemetry` at a moment. The structs here are the contract.

use std::path::Path;

use chrono::{Local, SecondsFormat};
use serde::Serialize;

use crate::telemetry::{CallStatus, CarState, CrewMember, Team};
use crate::transcript::{Ts, Usage};

const MINUTES: usize = 60;
const RADIO_ROWS: usize = 30;
const CREW_TOP_TOOLS: usize = 3;

/// The fields without a `crew` prefix describe the car: the session's own
/// transcript, without its subagents.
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
    /// Subagents in order of first activity.
    crew: Vec<Crew<'a>>,
    crew_totals: Totals,
    /// Car and crew.
    grand_totals: Totals,
    /// As `output_per_minute`, for the crew.
    crew_output_per_minute: Vec<u64>,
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

impl From<Usage> for Totals {
    fn from(u: Usage) -> Self {
        Totals {
            input: u.input,
            output: u.output,
            cache_read: u.cache_read,
            cache_write: u.cache_write,
            thinking: u.thinking,
        }
    }
}

#[derive(Serialize)]
struct Crew<'a> {
    /// The `<id>` of `agent-<id>.jsonl`.
    id: &'a str,
    description: Option<&'a str>,
    agent_type: Option<&'a str>,
    model: Option<&'a str>,
    effort: Option<&'a str>,
    finished: bool,
    state: &'static str,
    clock_seconds: i64,
    requests: usize,
    totals: Totals,
    context_used: u64,
    tool_calls: u32,
    errors: u32,
    /// Most calls first, at most three.
    top_tools: Vec<TopTool<'a>>,
    /// The tool of the newest call.
    last_tool: Option<&'a str>,
}

#[derive(Serialize)]
struct TopTool<'a> {
    name: &'a str,
    calls: u32,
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

pub fn project<'a>(team: &'a Team, session: Option<&Path>, context_limit: u64, now: Ts) -> Snapshot<'a> {
    let t = &team.car;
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
        totals: t.totals().into(),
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
        crew: team.crew().iter().map(|m| crew(m, now)).collect(),
        crew_totals: team.crew_totals().into(),
        grand_totals: team.grand_totals().into(),
        crew_output_per_minute: team.crew_output_per_minute(now, MINUTES),
    }
}

fn crew(m: &CrewMember, now: Ts) -> Crew<'_> {
    let t = &m.telemetry;
    let tools = t.tools_ranked();
    Crew {
        id: &m.id,
        description: m.meta.description.as_deref(),
        agent_type: m.meta.agent_type.as_deref(),
        model: m.model(),
        effort: m.meta.effort.as_deref(),
        finished: m.meta.finished,
        state: m.state(now).name(),
        clock_seconds: m.clock_seconds(now),
        requests: t.request_count(),
        totals: t.totals().into(),
        context_used: t.context_used(),
        tool_calls: tools.iter().map(|(_, s)| s.calls).sum(),
        errors: tools.iter().map(|(_, s)| s.errors).sum(),
        top_tools: tools
            .iter()
            .take(CREW_TOP_TOOLS)
            .map(|&(name, stats)| TopTool {
                name,
                calls: stats.calls,
            })
            .collect(),
        last_tool: t.radio().next().map(|entry| entry.tool.as_str()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::{Source, Tail, parse_line};
    use serde_json::{Value, json};

    /// A session without subagents.
    fn fold(jsonl: &str) -> Team {
        let mut team = Team::default();
        for record in jsonl.lines().flat_map(|line| parse_line(line, Source::Session)) {
            team.car.apply(record);
        }
        team
    }

    /// The JSON a reader gets, with radio times moved to UTC so the test does
    /// not depend on the machine's zone.
    fn json_at(t: &Team, session: Option<&Path>, now: &str) -> Value {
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
        let totals = json!({ "input": 14, "output": 350, "cache_read": 2500, "cache_write": 700, "thinking": 120 });
        assert_eq!(
            json_at(&t, Some(Path::new("/p/s1.jsonl")), "2026-01-01T10:03:30Z"),
            json!({
                "session": { "path": "/p/s1.jsonl", "title": "Build the pitwall", "model": "claude-opus-5-5" },
                "car_state": { "kind": "thinking" },
                "laps": 2,
                "clock_seconds": 210,
                "context": { "used": 1704, "limit": 200000 },
                "cache_hit": 2500.0 / 3214.0,
                "totals": totals,
                "output_per_minute": per_minute,
                "crew": [],
                "crew_totals": { "input": 0, "output": 0, "cache_read": 0, "cache_write": 0, "thinking": 0 },
                "grand_totals": totals,
                "crew_output_per_minute": vec![0; 60],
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

        let none = json_at(&Team::default(), None, "2026-01-01T10:00:00Z");
        assert_eq!(none["session"], Value::Null);
        assert_eq!(none["cache_hit"], Value::Null);
        assert_eq!(none["tools"], json!([]));
        assert_eq!(none["crew"], json!([]));
    }

    #[test]
    fn fixture_crew_as_json() {
        let mut team = Team::default();
        let mut tail = Tail::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/crew"));
        team.apply(tail.poll().unwrap());
        let v = json_at(&team, Some(Path::new("/p/s1.jsonl")), "2026-01-01T10:03:30Z");

        let usage = |input, output, cache_read, cache_write| {
            json!({ "input": input, "output": output, "cache_read": cache_read, "cache_write": cache_write, "thinking": 0 })
        };
        assert_eq!(
            v["crew"],
            json!([
                {
                    "id": "c3", "description": "Find the config", "agent_type": null,
                    "model": "claude-opus-5-5", "effort": null, "finished": false,
                    "state": "done", "clock_seconds": 3, "requests": 1,
                    "totals": usage(2, 15, 1000, 0), "context_used": 1002,
                    "tool_calls": 0, "errors": 0, "top_tools": [], "last_tool": null,
                },
                {
                    "id": "a1", "description": "Review the diff", "agent_type": "pstack:poteto-agent",
                    "model": "opus", "effort": "xhigh", "finished": true,
                    "state": "done", "clock_seconds": 100, "requests": 3,
                    "totals": usage(19, 400, 16_900, 1_300), "context_used": 6304,
                    "tool_calls": 4, "errors": 1,
                    "top_tools": [{ "name": "Bash", "calls": 2 }, { "name": "Read", "calls": 1 }, { "name": "SubagentHandback", "calls": 1 }],
                    "last_tool": "SubagentHandback",
                },
                {
                    "id": "b2", "description": null, "agent_type": null,
                    "model": "claude-haiku-4-5", "effort": null, "finished": false,
                    "state": "running", "clock_seconds": 150, "requests": 1,
                    "totals": usage(7, 30, 0, 900), "context_used": 907,
                    "tool_calls": 1, "errors": 0, "top_tools": [{ "name": "Grep", "calls": 1 }], "last_tool": "Grep",
                },
            ])
        );
        assert_eq!(v["totals"], usage(5, 100, 4_100, 150));
        assert_eq!(v["crew_totals"], usage(28, 445, 17_900, 2_200));
        assert_eq!(v["grand_totals"], usage(33, 545, 22_000, 2_350));
        let mut crew_per_minute = vec![0; 60];
        crew_per_minute[56] = 335;
        crew_per_minute[57] = 110;
        assert_eq!(v["crew_output_per_minute"], json!(crew_per_minute));
    }
}
