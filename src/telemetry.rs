//! Session telemetry, folded from transcript records. Pure: no IO, no clock.

use std::collections::{BTreeSet, HashMap, VecDeque};

use crate::pricing;
use crate::transcript::{CacheTtl, CrewMeta, Poll, Record, SkillStart, Ts, Usage};

pub const RADIO_LEN: usize = 50;

/// An idle session this long after its last activity is parked.
pub const PARKED_AFTER_MINUTES: i64 = 15;

/// The cache alarm warns this long before an expiry that would burn.
pub const BURN_WARNING_SECONDS: i64 = 300;

/// The thresholds the alarms use. Context rot follows the tokens in the
/// context, not the window's size, so the fuel zones are absolute; none of
/// the numbers is a measured limit, so each can be set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// The context window.
    pub context: u64,
    pub near_dumb: u64,
    pub dumb: u64,
    pub deep_dumb: u64,
    /// A cache rewrite that costs this many dollars or more burns tokens.
    pub burn_usd: f64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { context: 1_000_000, near_dumb: 150_000, dumb: 200_000, deep_dumb: 500_000, burn_usd: 1.0 }
    }
}

/// How deep into the dumb zone the context of the latest request is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FuelZone {
    Clear,
    NearDumb,
    Dumb,
    DeepDumb,
}

impl FuelZone {
    pub fn of(context_used: u64, limits: &Limits) -> Self {
        match context_used {
            n if n >= limits.deep_dumb => Self::DeepDumb,
            n if n >= limits.dumb => Self::Dumb,
            n if n >= limits.near_dumb => Self::NearDumb,
            _ => Self::Clear,
        }
    }

    /// The `snapshot --json` name, which the app mod draws.
    pub fn name(self) -> &'static str {
        match self {
            Self::Clear => "clear",
            Self::NearDumb => "near_dumb",
            Self::Dumb => "dumb",
            Self::DeepDumb => "deep_dumb",
        }
    }
}

/// The cost of letting a large prompt cache expire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheAlarm {
    /// It expires within `BURN_WARNING_SECONDS`.
    AtRisk,
    /// It expired: the next request writes the whole context again.
    Burning,
}

impl CacheAlarm {
    /// The `snapshot --json` name, which the app mod draws.
    pub fn name(self) -> &'static str {
        match self {
            Self::AtRisk => "at_risk",
            Self::Burning => "burning",
        }
    }
}

/// The prompt cache as tyre temperature. Warm tyres grip, as a warm cache
/// serves the prompt cheap and fast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TyreTemp {
    /// Hit rate 80% or more.
    Warm,
    /// Hit rate 50% or more.
    Cool,
    /// Hit rate below 50%, or the cache expired since the latest request.
    Cold,
}

impl TyreTemp {
    /// The `snapshot --json` name, which the app mod draws.
    pub fn name(self) -> &'static str {
        match self {
            Self::Warm => "warm",
            Self::Cool => "cool",
            Self::Cold => "cold",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CarState<'a> {
    Idle,
    /// Idle for at least `PARKED_AFTER_MINUTES`.
    Parked { minutes: i64 },
    Thinking,
    ToolRunning(&'a str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallStatus {
    InFlight,
    Ok,
    Error,
    /// The turn ended before the call got a result.
    Dnf,
}

#[derive(Debug, Clone)]
pub struct RadioEntry {
    pub id: String,
    pub ts: Ts,
    pub tool: String,
    pub summary: String,
    pub status: CallStatus,
    pub duration_ms: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolStats {
    pub calls: u32,
    pub errors: u32,
    /// Calls that got a result, which is what the durations cover.
    pub completed: u32,
    pub total_ms: i64,
    pub max_ms: i64,
    pub best_ms: Option<i64>,
    pub last_ms: Option<i64>,
}

impl ToolStats {
    pub fn avg_ms(&self) -> Option<i64> {
        (self.completed > 0).then(|| self.total_ms / i64::from(self.completed))
    }

    /// The latest call was the tool's fastest.
    pub fn last_is_best(&self) -> bool {
        matches!((self.last_ms, self.best_ms), (Some(last), Some(best)) if last <= best)
    }
}

/// What a skill did: how it started and the requests credited to it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillStats {
    /// Started as a slash command the human typed.
    pub typed: u32,
    /// Started by the model's `Skill` tool.
    pub model_calls: u32,
    /// Model calls whose result was an error.
    pub errors: u32,
    /// Files of the skill's folder read with the `Read` tool, each counted
    /// once per transcript: a transcript that reads a file again adds
    /// nothing, and two transcripts that read it add two.
    pub reads: u32,
    /// The distinct files behind `reads`.
    pub read_files: BTreeSet<String>,
    /// Crew members that read a file of the skill.
    pub read_by_crew: u32,
    /// Requests Claude Code credits to the skill, each counted once.
    pub requests: usize,
    pub usage: Usage,
    /// The crew's part of `usage.output`.
    pub crew_output: u64,
    pub first_ts: Option<Ts>,
    pub last_ts: Option<Ts>,
}

impl SkillStats {
    fn seen(&mut self, ts: Ts) {
        self.first_ts = Some(self.first_ts.map_or(ts, |t| t.min(ts)));
        self.last_ts = Some(self.last_ts.map_or(ts, |t| t.max(ts)));
    }

    /// Starts of every kind.
    pub fn starts(&self) -> u32 {
        self.typed + self.model_calls + self.reads
    }

    fn add(&mut self, other: SkillStats) {
        self.typed += other.typed;
        self.model_calls += other.model_calls;
        self.errors += other.errors;
        self.reads += other.reads;
        self.read_files.extend(other.read_files);
        self.read_by_crew += other.read_by_crew;
        self.requests += other.requests;
        self.usage = self.usage.add(other.usage);
        self.crew_output += other.crew_output;
        self.first_ts = self.first_ts.into_iter().chain(other.first_ts).min();
        self.last_ts = self.last_ts.into_iter().chain(other.last_ts).max();
    }
}

struct Request {
    /// Its latest line: when the response finished.
    ts: Ts,
    /// When the request was sent, which starts the cache lifetime.
    started: Ts,
    usage: Usage,
    skill: Option<String>,
    /// The model that answered, which prices the request.
    model: Option<String>,
    /// How long the cache it wrote lives, which prices the write.
    cache_ttl: Option<CacheTtl>,
}

impl Request {
    /// What the request cost at standard rates; `None` for an unknown model.
    fn cost_usd(&self) -> Option<f64> {
        let u = &self.usage;
        let r = pricing::rates(self.model.as_deref()?, u.context())?;
        let write = r.input * self.cache_ttl.unwrap_or(CacheTtl::FiveMinutes).write_multiplier();
        Some((u.input as f64 * r.input + u.output as f64 * r.output + u.cache_read as f64 * r.cache_read + u.cache_write as f64 * write) / 1e6)
    }
}

struct Pending {
    name: String,
    ts: Ts,
    /// The skill a `Skill` call starts, whose errors it counts.
    skill: Option<String>,
}

#[derive(Default)]
pub struct Telemetry {
    /// Keyed by request id: a response's repeated lines overwrite one entry.
    requests: HashMap<String, Request>,
    last_request: Option<String>,
    tools: HashMap<String, ToolStats>,
    pending: HashMap<String, Pending>,
    /// How each skill started. `skills` adds the requests.
    skill_starts: HashMap<String, SkillStats>,
    radio: VecDeque<RadioEntry>,
    laps: u32,
    first_ts: Option<Ts>,
    last_ts: Option<Ts>,
    model: Option<String>,
    title: Option<String>,
    /// Between a prompt and the response that ends its turn.
    in_turn: bool,
    /// The cache lifetime of the latest request that wrote cache.
    cache_ttl: Option<CacheTtl>,
    /// The latest prompt or tool result, which the next request answers.
    last_input_ts: Option<Ts>,
}

impl Telemetry {
    pub fn apply(&mut self, record: Record) {
        if let Some(ts) = record.ts() {
            self.first_ts = Some(self.first_ts.map_or(ts, |t| t.min(ts)));
            self.last_ts = Some(self.last_ts.map_or(ts, |t| t.max(ts)));
        }
        match record {
            Record::Request {
                request_id,
                ts,
                model,
                usage,
                cache_ttl,
                turn_ended,
                skill,
            } => {
                self.cache_ttl = cache_ttl.or(self.cache_ttl);
                // Claude Code writes a response's lines as its blocks finish, so
                // the request started at the input it answers: a prompt or a tool result.
                let started = match self.requests.get(&request_id) {
                    Some(seen) => seen.started,
                    None => self.last_input_ts.filter(|&input| input <= ts).unwrap_or(ts),
                };
                if model.is_some() {
                    self.model = model;
                }
                let model = self.model.clone();
                self.requests.insert(request_id.clone(), Request { ts, started, usage, skill, model, cache_ttl });
                self.last_request = Some(request_id);
                self.in_turn = !turn_ended;
            }
            Record::ToolCall {
                id,
                name,
                summary,
                ts,
            } => {
                self.tools.entry(name.clone()).or_default().calls += 1;
                self.radio.push_front(RadioEntry {
                    id: id.clone(),
                    ts,
                    tool: name.clone(),
                    summary,
                    status: CallStatus::InFlight,
                    duration_ms: None,
                });
                self.radio.truncate(RADIO_LEN);
                self.pending.insert(id, Pending { name, ts, skill: None });
                self.in_turn = true;
            }
            Record::ToolResult { id, ts, is_error } => {
                self.in_turn = true;
                self.last_input_ts = Some(ts);
                // A result whose call came before the transcript's first line.
                let Some(call) = self.pending.remove(&id) else {
                    return;
                };
                if is_error
                    && let Some(stats) = call.skill.and_then(|skill| self.skill_starts.get_mut(&skill))
                {
                    stats.errors += 1;
                }
                let ms = (ts - call.ts).num_milliseconds().max(0);
                let stats = self.tools.entry(call.name).or_default();
                stats.completed += 1;
                stats.errors += u32::from(is_error);
                stats.total_ms += ms;
                stats.max_ms = stats.max_ms.max(ms);
                stats.best_ms = Some(stats.best_ms.map_or(ms, |b| b.min(ms)));
                stats.last_ms = Some(ms);
                if let Some(entry) = self.radio.iter_mut().find(|e| e.id == id) {
                    entry.status = if is_error { CallStatus::Error } else { CallStatus::Ok };
                    entry.duration_ms = Some(ms);
                }
            }
            Record::Lap { ts } => {
                self.last_input_ts = Some(ts);
                self.laps += 1;
                self.end_pending_calls();
                self.in_turn = true;
            }
            Record::Interrupt { .. } => {
                self.end_pending_calls();
                self.in_turn = false;
            }
            Record::Title(title) => self.title = Some(title),
            Record::SkillUse { name, how, ts } => {
                let stats = self.skill_starts.entry(name.clone()).or_default();
                stats.seen(ts);
                match how {
                    SkillStart::Typed => stats.typed += 1,
                    SkillStart::Model { tool_use_id } => {
                        stats.model_calls += 1;
                        if let Some(call) = self.pending.get_mut(&tool_use_id) {
                            call.skill = Some(name);
                        }
                    }
                    SkillStart::Read { file } => {
                        if stats.read_files.insert(file) {
                            stats.reads += 1;
                        }
                    }
                }
            }
        }
    }

    fn end_pending_calls(&mut self) {
        for (id, _) in self.pending.drain() {
            if let Some(entry) = self.radio.iter_mut().find(|e| e.id == id) {
                entry.status = CallStatus::Dnf;
            }
        }
    }

    pub fn totals(&self) -> Usage {
        self.requests
            .values()
            .fold(Usage::default(), |sum, r| sum.add(r.usage))
    }

    /// Dollars spent at standard rates, over the requests of a known model.
    pub fn cost_usd(&self) -> f64 {
        // A fold from 0.0: an empty f64 sum is -0.0.
        self.requests.values().filter_map(Request::cost_usd).fold(0.0, |sum, usd| sum + usd)
    }

    /// Every skill that started or has requests credited to it.
    fn skills(&self) -> HashMap<&str, SkillStats> {
        let mut skills: HashMap<&str, SkillStats> = self
            .skill_starts
            .iter()
            .map(|(name, stats)| (name.as_str(), stats.clone()))
            .collect();
        for r in self.requests.values() {
            if let Some(name) = r.skill.as_deref() {
                let stats = skills.entry(name).or_default();
                stats.requests += 1;
                stats.usage = stats.usage.add(r.usage);
                stats.seen(r.ts);
            }
        }
        skills
    }

    /// The skill the latest request is credited to, while a turn runs.
    pub fn active_skill(&self) -> Option<&str> {
        let latest = self.last_request.as_ref().and_then(|id| self.requests.get(id))?;
        latest.skill.as_deref().filter(|_| self.in_turn)
    }

    pub fn request_count(&self) -> usize {
        self.requests.len()
    }

    /// Context fill of the latest request.
    pub fn context_used(&self) -> u64 {
        self.last_request
            .as_ref()
            .and_then(|id| self.requests.get(id))
            .map_or(0, |r| r.usage.context())
    }

    /// The prompt cache as tyre temperature: cold once the cache has expired
    /// since the latest request, else by hit rate. `None` before any request.
    pub fn tyre_temp(&self, now: Ts) -> Option<TyreTemp> {
        if self.cache_left_seconds(now)? == 0 {
            return Some(TyreTemp::Cold);
        }
        Some(match self.cache_hit_rate() {
            Some(h) if h >= 0.8 => TyreTemp::Warm,
            Some(h) if h >= 0.5 => TyreTemp::Cool,
            _ => TyreTemp::Cold,
        })
    }

    /// Seconds until the prompt cache expires, one lifetime after the latest
    /// request started; 0 once it has. `None` before any request.
    pub fn cache_left_seconds(&self, now: Ts) -> Option<i64> {
        let latest = self.last_request.as_ref().and_then(|id| self.requests.get(id))?;
        Some((self.ttl().minutes() * 60 - (now - latest.started).num_seconds()).max(0))
    }

    fn ttl(&self) -> CacheTtl {
        self.cache_ttl.unwrap_or(CacheTtl::FiveMinutes)
    }

    /// What the next request pays to write the whole context to the cache
    /// again, once it has expired. `None` for a model without a known price.
    pub fn cache_rewrite_usd(&self) -> Option<f64> {
        let used = self.context_used();
        let per_mtok = pricing::input_usd_per_mtok(self.model.as_deref()?, used)?;
        Some(used as f64 / 1e6 * per_mtok * self.ttl().write_multiplier())
    }

    /// Whether letting the cache expire costs at least `limits.burn_usd`:
    /// burning once it has, at risk in its last `BURN_WARNING_SECONDS`.
    pub fn cache_alarm(&self, now: Ts, limits: &Limits) -> Option<CacheAlarm> {
        if self.cache_rewrite_usd()? < limits.burn_usd {
            return None;
        }
        match self.cache_left_seconds(now)? {
            0 => Some(CacheAlarm::Burning),
            ..BURN_WARNING_SECONDS => Some(CacheAlarm::AtRisk),
            _ => None,
        }
    }

    /// Seconds until warm or cool tyres go cold; `None` when they are cold
    /// or before any request.
    pub fn cold_in_seconds(&self, now: Ts) -> Option<i64> {
        self.cache_left_seconds(now).filter(|_| self.tyre_temp(now) != Some(TyreTemp::Cold))
    }

    /// Share of input-side tokens served from the prompt cache.
    pub fn cache_hit_rate(&self) -> Option<f64> {
        let totals = self.totals();
        let input_side = totals.context();
        (input_side > 0).then(|| totals.cache_read as f64 / input_side as f64)
    }

    /// Output tokens per minute for the `minutes` minutes ending at `end`,
    /// oldest first.
    pub fn output_per_minute(&self, end: Ts, minutes: usize) -> Vec<u64> {
        let mut buckets = vec![0; minutes];
        let end_minute = end.timestamp().div_euclid(60);
        for r in self.requests.values() {
            let age = end_minute - r.ts.timestamp().div_euclid(60);
            if let Ok(age) = usize::try_from(age)
                && age < minutes
            {
                buckets[minutes - 1 - age] += r.usage.output;
            }
        }
        buckets
    }

    /// Tools with the most calls first.
    pub fn tools_ranked(&self) -> Vec<(&str, &ToolStats)> {
        let mut tools: Vec<_> = self.tools.iter().map(|(n, s)| (n.as_str(), s)).collect();
        tools.sort_by(|a, b| b.1.calls.cmp(&a.1.calls).then(a.0.cmp(b.0)));
        tools
    }

    /// Calls and errors over every tool.
    pub fn tool_call_totals(&self) -> (u32, u32) {
        self.tools
            .values()
            .fold((0, 0), |(calls, errors), s| (calls + s.calls, errors + s.errors))
    }

    pub fn in_flight(&self, tool: &str) -> usize {
        self.pending.values().filter(|p| p.name == tool).count()
    }

    /// Tool calls, newest first.
    pub fn radio(&self) -> impl Iterator<Item = &RadioEntry> {
        self.radio.iter()
    }

    pub fn car_state(&self, now: Ts) -> CarState<'_> {
        if !self.in_turn {
            return match self.last_ts.map(|last| (now - last).num_minutes()) {
                Some(minutes) if minutes >= PARKED_AFTER_MINUTES => CarState::Parked { minutes },
                _ => CarState::Idle,
            };
        }
        match self.pending.values().max_by_key(|p| p.ts) {
            Some(call) => CarState::ToolRunning(&call.name),
            None => CarState::Thinking,
        }
    }

    /// Session time from the first record: to the last one when idle, and
    /// on to `now` while a turn runs.
    pub fn clock_seconds(&self, now: Ts) -> i64 {
        let (Some(first), Some(last)) = (self.first_ts, self.last_ts) else {
            return 0;
        };
        let end = if self.in_turn { now.max(last) } else { last };
        (end - first).num_seconds()
    }

    pub fn laps(&self) -> u32 {
        self.laps
    }

    pub fn model(&self) -> Option<&str> {
        self.model.as_deref()
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn first_ts(&self) -> Option<Ts> {
        self.first_ts
    }

    pub fn last_ts(&self) -> Option<Ts> {
        self.last_ts
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrewState {
    Running,
    Done,
    /// Unfinished and idle for at least `PARKED_AFTER_MINUTES`.
    Parked,
}

impl CrewState {
    pub fn name(self) -> &'static str {
        match self {
            CrewState::Running => "running",
            CrewState::Done => "done",
            CrewState::Parked => "parked",
        }
    }
}

/// One subagent: what Claude Code says about it and the telemetry of its
/// transcript.
pub struct CrewMember {
    pub id: String,
    pub meta: CrewMeta,
    pub telemetry: Telemetry,
}

impl CrewMember {
    /// The car's rules, except that a finished subagent is done: its
    /// transcript can end on a tool result, which leaves its turn open.
    pub fn state(&self, now: Ts) -> CrewState {
        if self.meta.finished {
            return CrewState::Done;
        }
        match self.telemetry.car_state(now) {
            CarState::Thinking | CarState::ToolRunning(_) => CrewState::Running,
            CarState::Idle => CrewState::Done,
            CarState::Parked { .. } => CrewState::Parked,
        }
    }

    /// A finished subagent's clock stops at its last record.
    pub fn clock_seconds(&self, now: Ts) -> i64 {
        let now = match self.telemetry.last_ts() {
            Some(last) if self.meta.finished => last,
            _ => now,
        };
        self.telemetry.clock_seconds(now)
    }

    /// The model the subagent was asked for, else the one its transcript names.
    pub fn model(&self) -> Option<&str> {
        self.meta.model.as_deref().or(self.telemetry.model())
    }
}

/// A session: its own transcript (the car) and its subagents (the crew).
#[derive(Default)]
pub struct Team {
    pub car: Telemetry,
    /// In order of first activity.
    crew: Vec<CrewMember>,
}

impl Team {
    pub fn apply(&mut self, poll: Poll) {
        if poll.restarted {
            *self = Team::default();
        }
        for record in poll.records {
            self.car.apply(record);
        }
        for update in poll.crew {
            let i = match self.crew.iter().position(|m| m.id == update.id) {
                Some(i) => i,
                None => {
                    self.crew.push(CrewMember {
                        id: update.id,
                        meta: CrewMeta::default(),
                        telemetry: Telemetry::default(),
                    });
                    self.crew.len() - 1
                }
            };
            let member = &mut self.crew[i];
            if update.restarted {
                member.telemetry = Telemetry::default();
            }
            member.meta = update.meta;
            for record in update.records {
                member.telemetry.apply(record);
            }
        }
        // A subagent with no records yet goes last.
        self.crew.sort_by(|a, b| {
            let start = |m: &CrewMember| (m.telemetry.first_ts().is_none(), m.telemetry.first_ts());
            start(a).cmp(&start(b)).then_with(|| a.id.cmp(&b.id))
        });
    }

    pub fn crew(&self) -> &[CrewMember] {
        &self.crew
    }

    pub fn crew_totals(&self) -> Usage {
        self.crew
            .iter()
            .fold(Usage::default(), |sum, m| sum.add(m.telemetry.totals()))
    }

    pub fn crew_cost_usd(&self) -> f64 {
        self.crew.iter().map(|m| m.telemetry.cost_usd()).fold(0.0, |sum, usd| sum + usd)
    }

    /// Car and crew together.
    pub fn grand_totals(&self) -> Usage {
        self.car.totals().add(self.crew_totals())
    }

    /// The skills of car and crew in one table, most output first, then
    /// most starts.
    pub fn skills(&self) -> Vec<(&str, SkillStats)> {
        let mut skills = self.car.skills();
        for m in &self.crew {
            for (name, stats) in m.telemetry.skills() {
                let crew = SkillStats {
                    crew_output: stats.usage.output,
                    read_by_crew: u32::from(stats.reads > 0),
                    ..stats
                };
                skills.entry(name).or_default().add(crew);
            }
        }
        let mut skills: Vec<_> = skills.into_iter().collect();
        skills.sort_by(|a, b| {
            (b.1.usage.output, b.1.starts())
                .cmp(&(a.1.usage.output, a.1.starts()))
                .then(a.0.cmp(b.0))
        });
        skills
    }

    /// The crew's output tokens per minute, as `Telemetry::output_per_minute`.
    pub fn crew_output_per_minute(&self, end: Ts, minutes: usize) -> Vec<u64> {
        let mut sum = vec![0; minutes];
        for m in &self.crew {
            for (total, out) in sum.iter_mut().zip(m.telemetry.output_per_minute(end, minutes)) {
                *total += out;
            }
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::{Parser, Source, Tail};
    use std::path::Path;

    fn fold(jsonl: &str) -> Telemetry {
        let mut t = Telemetry::default();
        let mut parser = Parser::new(Source::Session);
        for record in jsonl.lines().flat_map(|line| parser.line(line)) {
            t.apply(record);
        }
        t
    }

    const SESSION: &str = include_str!("../tests/fixtures/session.jsonl");

    #[test]
    fn repeated_response_lines_count_once() {
        let t = fold(SESSION);
        // req_1 is written as three lines and req_2 as two; the sidechain
        // request must not count.
        assert_eq!(t.request_count(), 2);
        assert_eq!(
            t.totals(),
            Usage {
                input: 10 + 4,
                output: 300 + 50,
                cache_read: 1000 + 1500,
                cache_write: 500 + 200,
                thinking: 120,
            }
        );
    }

    #[test]
    fn fuel_zone_starts_at_each_threshold() {
        for (used, zone) in [
            (149_999, FuelZone::Clear),
            (150_000, FuelZone::NearDumb),
            (199_999, FuelZone::NearDumb),
            (200_000, FuelZone::Dumb),
            (499_999, FuelZone::Dumb),
            (500_000, FuelZone::DeepDumb),
        ] {
            assert_eq!(FuelZone::of(used, &Limits::default()), zone, "{used}");
        }
    }

    #[test]
    fn the_cache_lifetime_starts_at_the_input_the_request_answers() {
        // The prompt at 10:00:00; the response's lines finish at 10:02:00.
        let t = fold(concat!(
            r#"{"type":"user","isSidechain":false,"timestamp":"2026-01-01T10:00:00.000Z","message":{"role":"user","content":"go"}}"#,
            "\n",
            r#"{"type":"assistant","isSidechain":false,"timestamp":"2026-01-01T10:01:00.000Z","requestId":"r1","message":{"usage":{"input_tokens":0,"output_tokens":1,"cache_read_input_tokens":0,"cache_creation_input_tokens":10},"content":[]}}"#,
            "\n",
            r#"{"type":"assistant","isSidechain":false,"timestamp":"2026-01-01T10:02:00.000Z","requestId":"r1","message":{"usage":{"input_tokens":0,"output_tokens":1,"cache_read_input_tokens":0,"cache_creation_input_tokens":10},"content":[]}}"#,
        ));
        // A 5-minute cache from 10:00:00, not from 10:02:00.
        assert_eq!(t.cache_left_seconds("2026-01-01T10:04:00Z".parse().unwrap()), Some(60));
    }

    #[test]
    fn letting_a_large_cache_expire_burns() {
        // 600k tokens of Opus 5.5 in a 1-hour cache: a rewrite costs 600k x $4/M x 2 = $4.80.
        let t = fold(
            r#"{"type":"assistant","isSidechain":false,"timestamp":"2026-01-01T10:00:00.000Z","requestId":"r1","message":{"model":"claude-opus-5-5","usage":{"input_tokens":0,"output_tokens":1,"cache_read_input_tokens":599000,"cache_creation_input_tokens":1000,"cache_creation":{"ephemeral_1h_input_tokens":1000}},"content":[]}}"#,
        );
        assert!((t.cache_rewrite_usd().unwrap() - 4.8).abs() < 1e-9);
        let at = |time: &str| t.cache_alarm(format!("2026-01-01T{time}Z").parse().unwrap(), &Limits::default());
        assert_eq!(at("10:55:00"), None);
        assert_eq!(at("10:55:01"), Some(CacheAlarm::AtRisk));
        assert_eq!(at("11:00:00"), Some(CacheAlarm::Burning));
        let cheap = Limits { burn_usd: 5.0, ..Limits::default() };
        assert_eq!(t.cache_alarm("2026-01-01T11:00:00Z".parse().unwrap(), &cheap), None);
    }

    #[test]
    fn tyres_go_cold_when_the_cache_expires() {
        // One request at 10:00 with a 90% hit rate, writing cache with the given lifetime.
        let request = |cache_creation: &str| {
            fold(&format!(
                r#"{{"type":"assistant","isSidechain":false,"timestamp":"2026-01-01T10:00:00.000Z","requestId":"r1","message":{{"usage":{{"input_tokens":0,"output_tokens":1,"cache_read_input_tokens":900,"cache_creation_input_tokens":100,"cache_creation":{cache_creation}}},"content":[]}}}}"#
            ))
        };
        let at = |t: &Telemetry, time: &str| t.tyre_temp(format!("2026-01-01T{time}Z").parse().unwrap());
        let five = request(r#"{"ephemeral_5m_input_tokens":100,"ephemeral_1h_input_tokens":0}"#);
        assert_eq!(at(&five, "10:04:59"), Some(TyreTemp::Warm));
        assert_eq!(at(&five, "10:05:00"), Some(TyreTemp::Cold));
        let cold_in = |t: &Telemetry, time: &str| t.cold_in_seconds(format!("2026-01-01T{time}Z").parse().unwrap());
        assert_eq!(cold_in(&five, "10:03:00"), Some(120));
        assert_eq!(cold_in(&five, "10:05:00"), None);
        let hour = request(r#"{"ephemeral_5m_input_tokens":0,"ephemeral_1h_input_tokens":100}"#);
        assert_eq!(at(&hour, "10:59:59"), Some(TyreTemp::Warm));
        assert_eq!(at(&hour, "11:00:00"), Some(TyreTemp::Cold));
        assert_eq!(at(&Telemetry::default(), "10:00:00"), None);
    }

    #[test]
    fn latest_request_sets_context_fill() {
        let t = fold(SESSION);
        assert_eq!(t.context_used(), 4 + 1500 + 200);
    }

    #[test]
    fn tool_results_time_and_flag_calls() {
        let t = fold(SESSION);
        let tools: HashMap<_, _> = t.tools_ranked().into_iter().collect();

        let bash = tools["Bash"];
        assert_eq!((bash.calls, bash.completed, bash.errors), (2, 2, 1));
        assert_eq!(bash.best_ms, Some(1_500));
        assert_eq!(bash.max_ms, 4_000);
        assert_eq!(bash.avg_ms(), Some(2_750));
        assert_eq!(bash.last_ms, Some(4_000));

        let read = tools["Read"];
        assert_eq!((read.calls, read.completed, read.errors), (1, 1, 0));
        assert_eq!(read.last_ms, Some(250));

        let ranked: Vec<_> = t.tools_ranked().into_iter().map(|(n, _)| n).collect();
        assert_eq!(ranked, ["Bash", "Read"]);
    }

    #[test]
    fn radio_lists_calls_newest_first_with_outcome() {
        let t = fold(SESSION);
        let radio: Vec<_> = t
            .radio()
            .map(|e| (e.tool.as_str(), e.summary.as_str(), e.status, e.duration_ms))
            .collect();
        assert_eq!(
            radio,
            [
                ("Bash", "Build release", CallStatus::Error, Some(4_000)),
                ("Read", "main.rs", CallStatus::Ok, Some(250)),
                ("Bash", "List files", CallStatus::Ok, Some(1_500)),
            ]
        );
    }

    #[test]
    fn only_human_prompts_count_as_laps() {
        // The fixture has two human prompts plus a skill body (isMeta), an
        // interrupt, a task notification, a local command and tool results.
        let t = fold(SESSION);
        assert_eq!(t.laps(), 2);
        assert_eq!(t.title(), Some("Build the pitwall"));
        assert_eq!(t.model(), Some("claude-opus-5-5"));
    }

    #[test]
    fn car_state_follows_the_turn() {
        let now: Ts = "2026-01-01T10:00:04Z".parse().unwrap();
        let mut t = Telemetry::default();
        assert_eq!(t.car_state(now), CarState::Idle);
        let lines = [
            r#"{"type":"user","timestamp":"2026-01-01T10:00:00Z","origin":{"kind":"human"},"message":{"content":"go"}}"#,
            r#"{"type":"assistant","timestamp":"2026-01-01T10:00:01Z","requestId":"r1","message":{"model":"m","stop_reason":"tool_use","usage":{"output_tokens":1},"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{}}]}}"#,
            r#"{"type":"user","timestamp":"2026-01-01T10:00:02Z","message":{"content":[{"type":"tool_result","tool_use_id":"t1"}]}}"#,
            r#"{"type":"assistant","timestamp":"2026-01-01T10:00:03Z","requestId":"r2","message":{"model":"m","stop_reason":"end_turn","usage":{"output_tokens":1},"content":[{"type":"text","text":"done"}]}}"#,
        ];
        let expected = [
            CarState::Thinking,
            CarState::ToolRunning("Bash"),
            CarState::Thinking,
            CarState::Idle,
        ];
        let mut parser = Parser::new(Source::Session);
        for (line, state) in lines.iter().zip(expected) {
            for record in parser.line(line) {
                t.apply(record);
            }
            assert_eq!(t.car_state(now), state, "after {line}");
        }
    }

    #[test]
    fn an_idle_session_parks_after_fifteen_minutes() {
        // The turn ends at 10:00:03.
        let t = fold(concat!(
            r#"{"type":"user","timestamp":"2026-01-01T10:00:00Z","origin":{"kind":"human"},"message":{"content":"go"}}"#,
            "\n",
            r#"{"type":"assistant","timestamp":"2026-01-01T10:00:03Z","requestId":"r1","message":{"stop_reason":"end_turn","usage":{},"content":[]}}"#,
        ));
        let at = |time: &str| -> Ts { format!("2026-01-01T{time}Z").parse().unwrap() };
        assert_eq!(t.car_state(at("10:15:02")), CarState::Idle);
        assert_eq!(t.car_state(at("10:15:03")), CarState::Parked { minutes: 15 });
        assert_eq!(t.car_state(at("12:00:03")), CarState::Parked { minutes: 120 });
    }

    #[test]
    fn race_clock_runs_only_during_a_turn() {
        let mut t = fold(SESSION);
        let now: Ts = "2026-01-01T10:04:00Z".parse().unwrap();
        // The fixture ends on a prompt at 10:03:00, so the turn is running.
        assert_eq!(t.clock_seconds(now), 240);
        let end = r#"{"type":"assistant","timestamp":"2026-01-01T10:03:10Z","requestId":"r9","message":{"stop_reason":"end_turn","usage":{},"content":[]}}"#;
        for record in Parser::new(Source::Session).line(end) {
            t.apply(record);
        }
        assert_eq!(t.clock_seconds(now), 190);
        assert_eq!(Telemetry::default().clock_seconds(now), 0);
    }

    #[test]
    fn calls_left_open_by_a_new_prompt_did_not_finish() {
        let t = fold(concat!(
            r#"{"type":"assistant","timestamp":"2026-01-01T10:00:01Z","requestId":"r1","message":{"stop_reason":"tool_use","usage":{},"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{}}]}}"#,
            "\n",
            r#"{"type":"user","timestamp":"2026-01-01T10:05:00Z","origin":{"kind":"human"},"message":{"content":"again"}}"#,
        ));
        assert_eq!(t.radio().next().map(|e| e.status), Some(CallStatus::Dnf));
        assert_eq!(t.in_flight("Bash"), 0);
        assert_eq!(t.car_state("2026-01-01T10:05:01Z".parse().unwrap()), CarState::Thinking);
    }

    #[test]
    fn output_tokens_bucket_by_minute() {
        let t = fold(SESSION);
        let end: Ts = "2026-01-01T10:03:59Z".parse().unwrap();
        // req_1 at 10:00 (300 out), req_2 at 10:02 (50 out).
        assert_eq!(t.output_per_minute(end, 5), [0, 300, 0, 50, 0]);
    }

    /// The fixture session s1 with subagents c3, a1 and b2 under s1/subagents.
    fn crew_fixture() -> Team {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/crew");
        let mut team = Team::default();
        team.apply(Tail::new(dir).poll().unwrap());
        team
    }

    fn at(time: &str) -> Ts {
        format!("2026-01-01T{time}Z").parse().unwrap()
    }

    #[test]
    fn each_subagent_folds_on_its_own_in_order_of_first_activity() {
        let team = crew_fixture();
        let ids: Vec<_> = team.crew().iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["c3", "a1", "b2"]);

        let a1 = &team.crew()[1].telemetry;
        // req_a1 and req_a2 are each written as two lines.
        assert_eq!(a1.request_count(), 3);
        assert_eq!(
            a1.totals(),
            Usage { input: 19, output: 400, cache_read: 16_900, cache_write: 1_300, thinking: 0 }
        );
    }

    #[test]
    fn crew_and_grand_totals_add_up_car_and_crew() {
        let team = crew_fixture();
        // The sidechain request in the session transcript is not the car's.
        assert_eq!(
            team.car.totals(),
            Usage { input: 5, output: 100, cache_read: 4_100, cache_write: 150, thinking: 0 }
        );
        assert_eq!(
            team.crew_totals(),
            Usage { input: 28, output: 445, cache_read: 17_900, cache_write: 2_200, thinking: 0 }
        );
        assert_eq!(
            team.grand_totals(),
            Usage { input: 33, output: 545, cache_read: 22_000, cache_write: 2_350, thinking: 0 }
        );
        // 10:00 has a1's 200 and 120 and c3's 15; 10:01 has a1's 80 and b2's 30.
        assert_eq!(team.crew_output_per_minute(at("10:03:30"), 5), [0, 335, 110, 0, 0]);
    }

    #[test]
    fn a_finished_subagent_is_done_and_the_rest_follow_the_car() {
        let team = crew_fixture();
        let states = |now| team.crew().iter().map(|m| m.state(now)).collect::<Vec<_>>();
        let clocks = |now| team.crew().iter().map(|m| m.clock_seconds(now)).collect::<Vec<_>>();
        // c3 ended its turn. a1 ends on a tool result, but its meta says it
        // finished. b2 waits on a Grep.
        assert_eq!(states(at("10:03:30")), [CrewState::Done, CrewState::Done, CrewState::Running]);
        assert_eq!(clocks(at("10:03:30")), [3, 100, 150]);
        assert_eq!(states(at("10:20:00")), [CrewState::Parked, CrewState::Done, CrewState::Running]);

        let models: Vec<_> = team.crew().iter().map(CrewMember::model).collect();
        assert_eq!(models, [Some("claude-opus-5-5"), Some("opus"), Some("claude-haiku-4-5")]);
    }

    #[test]
    fn a_new_session_clears_car_and_crew() {
        let mut team = crew_fixture();
        team.apply(Poll {
            restarted: true,
            records: Vec::new(),
            crew: Vec::new(),
        });
        assert!(team.crew().is_empty());
        assert_eq!(team.grand_totals(), Usage::default());
    }

    /// The fixture session s1 with subagent k1, both using skills.
    fn skills_fixture() -> Team {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/skills");
        let mut team = Team::default();
        team.apply(Tail::new(dir).poll().unwrap());
        team
    }

    #[test]
    fn skills_of_car_and_crew_merge_into_one_table() {
        let team = skills_fixture();
        let usage = |input, output, cache_read, cache_write| Usage { input, output, cache_read, cache_write, thinking: 0 };
        let ts = |time| Some(at(time));
        assert_eq!(
            team.skills(),
            [
                // Loaded by the car's model. Its requests: req_2 and req_3 in
                // the car, req_k1 (two lines) and req_k3 in the crew.
                (
                    "technical-writing",
                    SkillStats {
                        typed: 0,
                        model_calls: 1,
                        errors: 0,
                        requests: 4,
                        usage: usage(14, 320, 9_700, 760),
                        crew_output: 220,
                        first_ts: ts("10:00:06"),
                        last_ts: ts("10:01:20"),
                        ..SkillStats::default()
                    }
                ),
                // Typed. Its one request, req_1, is written as two lines.
                (
                    "pstack:poteto-mode",
                    SkillStats {
                        typed: 1,
                        requests: 1,
                        usage: usage(10, 100, 1_000, 500),
                        first_ts: ts("10:00:00"),
                        last_ts: ts("10:00:06"),
                        ..SkillStats::default()
                    }
                ),
                // Called in the crew, and with no requests credited to it.
                (
                    "dataviz",
                    SkillStats {
                        model_calls: 1,
                        first_ts: ts("10:00:26"),
                        last_ts: ts("10:00:26"),
                        ..SkillStats::default()
                    }
                ),
                // Called, and the call failed.
                (
                    "figma-use",
                    SkillStats {
                        model_calls: 1,
                        errors: 1,
                        first_ts: ts("10:00:10"),
                        last_ts: ts("10:00:10"),
                        ..SkillStats::default()
                    }
                ),
            ]
        );
        // /model and /init are commands, not skills, and the requests credited
        // to no skill stay out of the table.
        assert_eq!(team.grand_totals().output, 457);
    }

    #[test]
    fn skill_file_reads_count_once_per_file_and_transcript() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/reads");
        let mut team = Team::default();
        team.apply(Tail::new(dir).poll().unwrap());
        let usage = |input, output, cache_read, cache_write| Usage { input, output, cache_read, cache_write, thinking: 0 };
        let ts = |time| Some(at(time));
        let files = |names: &[&str]| -> BTreeSet<String> {
            let folder = "/home/me/.claude/plugins/cache/cursor-plugins/pstack/0.15.48/skills/poteto-mode";
            names.iter().map(|name| format!("{folder}/{name}")).collect()
        };
        assert_eq!(
            team.skills(),
            [
                // One row for the typed command, the credited requests and
                // every read: the read path gives the same id. The car reads
                // SKILL.md twice (1), a1 reads three files, worker.md twice
                // (3), and b2 reads SKILL.md (1).
                (
                    "pstack:poteto-mode",
                    SkillStats {
                        typed: 1,
                        reads: 5,
                        read_files: files(&["SKILL.md", "playbooks/feature.md", "worker.md"]),
                        read_by_crew: 2,
                        // req_1 and req_2 in the car, req_b1 in b2.
                        requests: 3,
                        usage: usage(17, 190, 5_000, 800),
                        crew_output: 40,
                        first_ts: ts("10:00:00"),
                        last_ts: ts("10:00:31"),
                        ..SkillStats::default()
                    }
                ),
                // Skills with only reads still get a row; the tie on output
                // and starts goes by name. b2 reads deploy twice.
                (
                    "deploy",
                    SkillStats {
                        reads: 1,
                        read_files: ["/repo/.claude/skills/deploy/SKILL.md".to_owned()].into(),
                        read_by_crew: 1,
                        first_ts: ts("10:00:33"),
                        last_ts: ts("10:00:40"),
                        ..SkillStats::default()
                    }
                ),
                (
                    "technical-writing",
                    SkillStats {
                        reads: 1,
                        read_files: ["/home/me/.claude/skills/technical-writing/SKILL.md".to_owned()].into(),
                        read_by_crew: 1,
                        first_ts: ts("10:00:15"),
                        last_ts: ts("10:00:15"),
                        ..SkillStats::default()
                    }
                ),
            ]
        );
    }

    #[test]
    fn skills_tied_on_output_rank_by_starts() {
        let mut t = Telemetry::default();
        let start = |name: &str, how| Record::SkillUse { name: name.into(), how, ts: at("10:00:00") };
        let read = |file: &str| SkillStart::Read { file: file.into() };
        t.apply(start("a-once", SkillStart::Typed));
        t.apply(start("b-twice", SkillStart::Typed));
        t.apply(start("b-twice", read("/h/.claude/skills/b-twice/SKILL.md")));
        let team = Team { car: t, crew: Vec::new() };
        let names: Vec<_> = team.skills().into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["b-twice", "a-once"]);
    }

    #[test]
    fn the_active_skill_is_the_latest_requests_while_the_turn_runs() {
        let request = |id: &str, skill: &str, stop: &str| {
            format!(
                r#"{{"type":"assistant","timestamp":"2026-01-01T10:00:01Z","requestId":"{id}","attributionSkill":{skill},"message":{{"stop_reason":"{stop}","usage":{{}},"content":[]}}}}"#
            )
        };
        let mut t = Telemetry::default();
        let mut parser = Parser::new(Source::Session);
        let mut after = |line: String| {
            for record in parser.line(&line) {
                t.apply(record);
            }
            t.active_skill().map(str::to_owned)
        };
        assert_eq!(after(request("r1", r#""pdf""#, "tool_use")), Some("pdf".into()));
        assert_eq!(after(request("r2", "null", "tool_use")), None);
        assert_eq!(after(request("r3", r#""pdf""#, "end_turn")), None);
    }
}
