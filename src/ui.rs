//! Draws telemetry as an F1 pitwall screen. Reads a `View`, writes a frame.

use std::path::Path;

use chrono::Local;
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Cell, Paragraph, Row, Sparkline, Table};

use crate::driver::{Driver, UsageZone, Window};
use crate::telemetry::{
    CacheAlarm, CallStatus, CarState, CrewMember, CrewState, FuelZone, Limits, SkillStats, Team, Telemetry, ToolStats,
    TyreTemp,
};
use crate::transcript::Ts;

pub struct View<'a> {
    pub team: &'a Team,
    /// The plan's usage limits, from the latest status line run.
    pub driver: Option<&'a Driver>,
    pub cwd: &'a Path,
    pub transcripts: &'a Path,
    pub session: Option<&'a Path>,
    pub error: Option<&'a str>,
    pub limits: Limits,
    pub now: Ts,
}

const BG: Color = Color::Rgb(10, 10, 13);
const TEXT: Color = Color::Rgb(232, 232, 236);
const DIM: Color = Color::Rgb(122, 122, 136);
const TRACK: Color = Color::Rgb(38, 38, 48);
const BAND: Color = Color::Rgb(24, 24, 32);
const F1_RED: Color = Color::Rgb(225, 6, 0);
const PURPLE: Color = Color::Rgb(178, 102, 255);
const GREEN: Color = Color::Rgb(0, 214, 100);
const YELLOW: Color = Color::Rgb(255, 214, 0);
const TRACE: Color = Color::Rgb(0, 200, 220);
/// Cold tyres: a cold or expired prompt cache.
const COLD_BLUE: Color = Color::Rgb(64, 150, 255);
/// The crew's share of the telemetry, and the FUEL gauge in the dumb zone.
const PAPAYA: Color = Color::Rgb(255, 135, 0);

const TOWER_MAX_ROWS: usize = 8;
const CREW_MAX_ROWS: usize = 6;
const STRATEGY_MAX_ROWS: usize = 5;

pub fn render(frame: &mut Frame, view: &View) {
    let area = frame.area();
    frame.render_widget(Block::new().style(Style::new().bg(BG).fg(TEXT)), area);
    let t = &view.team.car;

    if view.session.is_none() || view.error.is_some() {
        let [header, body] = Layout::vertical([Constraint::Length(2), Constraint::Min(0)]).areas(area);
        render_header(frame, header, view);
        render_no_signal(frame, body, view);
        return;
    }

    let tower_rows = t.tools_ranked().len().clamp(1, TOWER_MAX_ROWS) as u16;
    let spark_height = match area.height {
        32.. => 4,
        26.. => 2,
        _ => 0,
    };
    let show_tower = area.height >= 18;
    let crew_rows = view.team.crew().len().min(CREW_MAX_ROWS) as u16;
    let show_crew = crew_rows > 0 && show_tower;
    let skills = view.team.skills();
    let strategy_rows = skills.len().min(STRATEGY_MAX_ROWS) as u16;
    let show_strategy = strategy_rows > 0 && show_tower;
    let mut constraints = vec![
        Constraint::Length(2),
        Constraint::Length(2 + driver_rows(view)),
        Constraint::Length(3 + spark_height + split_height(view.team)),
    ];
    if show_crew {
        constraints.push(Constraint::Length(2 + crew_rows));
    }
    if show_strategy {
        constraints.push(Constraint::Length(2 + strategy_rows));
    }
    if show_tower {
        constraints.push(Constraint::Length(2 + tower_rows));
    }
    constraints.push(Constraint::Min(0));
    let areas = Layout::vertical(constraints).split(area);

    render_header(frame, areas[0], view);
    render_gauges(frame, areas[1], view);
    render_telemetry(frame, areas[2], view, spark_height);
    let mut next = 3;
    if show_crew {
        render_crew(frame, areas[next], view);
        next += 1;
    }
    if show_strategy {
        render_strategy(frame, areas[next], view, &skills);
        next += 1;
    }
    if show_tower {
        render_tower(frame, areas[next], t);
    }
    render_radio(frame, areas[areas.len() - 1], view);
}

/// The CAR / CREW / TOTAL output line shows only when there is a crew.
fn split_height(team: &Team) -> u16 {
    u16::from(!team.crew().is_empty())
}

/// Which side of a split row stays whole when the row is short of space.
enum Keep {
    /// The right side is dropped rather than cut.
    Left,
    /// The left side is cut.
    Right,
}

fn render_split_row(frame: &mut Frame, area: Rect, left: Line, right: Line, keep: Keep) {
    let room = usize::from(area.width);
    let right_width = match keep {
        Keep::Right => right.width().min(room),
        Keep::Left if left.width() + 1 + right.width() <= room => right.width(),
        Keep::Left => 0,
    } as u16;
    let [l, _, r] = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(right_width),
    ])
    .areas(area);
    frame.render_widget(Paragraph::new(left), l);
    frame.render_widget(Paragraph::new(right).alignment(Alignment::Right), r);
}

fn render_header(frame: &mut Frame, area: Rect, view: &View) {
    let t = &view.team.car;
    let [top, bottom] = Layout::vertical([Constraint::Length(1), Constraint::Length(1)]).areas(area);

    let state = t.car_state(view.now);
    let blink = view.now.timestamp() % 2 == 0;
    let crew_running = view
        .team
        .crew()
        .iter()
        .filter(|m| m.state(view.now) == CrewState::Running)
        .count();
    let car_resting = matches!(state, CarState::Idle | CarState::Parked { .. });
    let (light, label) = match state {
        _ if view.session.is_none() => (DIM, "NO SIGNAL".to_owned()),
        _ if car_resting && crew_running > 0 => (PAPAYA, format!("CREW AT WORK ×{crew_running}")),
        CarState::Idle => (DIM, "IDLE".to_owned()),
        CarState::Parked { minutes } => (DIM, format!("PARKED · {} ago", since(minutes))),
        CarState::Thinking => (GREEN, "THINKING".to_owned()),
        CarState::ToolRunning(tool) => (YELLOW, format!("TOOL {}", tool_label(tool))),
    };
    let running = !car_resting || crew_running > 0;
    let dot = if running && blink { "○" } else { "●" };
    let left = Line::from(vec![
        Span::styled(" PITWALL ", Style::new().fg(Color::White).bg(F1_RED).bold()),
        Span::raw(" "),
        Span::styled(dot, Style::new().fg(light)),
        Span::styled(format!(" {label}"), Style::new().fg(light).bold()),
    ]);

    let clock = race_clock(t.clock_seconds(view.now));
    let right = Line::from(vec![
        Span::styled("LAP ", Style::new().fg(DIM)),
        Span::styled(t.laps().to_string(), Style::new().fg(TEXT).bold()),
        Span::raw("  "),
        Span::styled(clock, Style::new().fg(YELLOW).bold()),
        Span::raw(" "),
    ]);
    render_split_row(frame, top, left, right, Keep::Left);

    let title = t
        .title()
        .map(str::to_owned)
        .unwrap_or_else(|| view.cwd.display().to_string());
    let title = Line::from(Span::styled(format!(" {title}"), Style::new().fg(TEXT)));
    let mut right = vec![Span::styled(format!("{} ", t.model().unwrap_or("-")), Style::new().fg(TRACE))];
    // The running skill joins the model only where the title stays whole.
    if let Some(skill) = t.active_skill() {
        let marked = [
            Span::styled("▶ ", Style::new().fg(YELLOW)),
            Span::styled(skill_label(skill).0.to_owned(), Style::new().fg(TEXT).bold()),
            Span::styled(" · ", Style::new().fg(DIM)),
        ];
        let width = title.width() + 1 + Line::from(marked.to_vec()).width() + Line::from(right.clone()).width();
        if width <= usize::from(bottom.width) {
            right.splice(0..0, marked);
        }
    }
    render_split_row(frame, bottom, title, Line::from(right), Keep::Right);
}

fn since(minutes: i64) -> String {
    match minutes {
        m if m < 60 => format!("{m}m"),
        m if m < 48 * 60 => format!("{}h", m / 60),
        m => format!("{}d", m / (24 * 60)),
    }
}

fn render_no_signal(frame: &mut Frame, area: Rect, view: &View) {
    let mut lines = vec![
        Line::default(),
        Line::from(Span::styled("NO SIGNAL", Style::new().fg(F1_RED).bold())),
        Line::default(),
        Line::from(Span::styled("Waiting for a Claude Code session in", Style::new().fg(DIM))),
        Line::from(Span::styled(view.cwd.display().to_string(), Style::new().fg(TEXT))),
        Line::default(),
        Line::from(Span::styled("Transcripts", Style::new().fg(DIM))),
        Line::from(Span::styled(view.transcripts.display().to_string(), Style::new().fg(TEXT))),
    ];
    if let Some(error) = view.error {
        lines.push(Line::default());
        lines.push(Line::from(Span::styled(error.to_owned(), Style::new().fg(F1_RED))));
    }
    frame.render_widget(
        Paragraph::new(lines)
            .alignment(Alignment::Center)
            .wrap(ratatui::widgets::Wrap { trim: true }),
        area,
    );
}

fn section(frame: &mut Frame, area: Rect, title: &str, note: String) {
    frame.render_widget(Block::new().style(Style::new().bg(BAND)), area);
    let left = Line::from(vec![
        Span::styled("▌", Style::new().fg(F1_RED)),
        Span::styled(title.to_owned(), Style::new().fg(TEXT).bold()),
    ]);
    let right = Line::from(Span::styled(format!("{note} "), Style::new().fg(DIM)));
    render_split_row(frame, area, left, right, Keep::Left);
}

/// A flat telemetry bar on a dark track, with eighth-cell resolution. The
/// parts are shares of the width, stacked from the left in their colours.
fn bar(width: u16, parts: &[(f64, Color)]) -> Vec<Span<'static>> {
    const PARTIAL: [&str; 8] = ["", "▏", "▎", "▍", "▌", "▋", "▊", "▉"];
    let eighths = usize::from(width) * 8;
    // Where each part ends, in eighths of a cell.
    let mut sum = 0.0;
    let ends: Vec<(usize, Color)> = parts
        .iter()
        .map(|&(ratio, color)| {
            sum = (sum + ratio.max(0.0)).min(1.0);
            ((sum * eighths as f64).round() as usize, color)
        })
        .collect();
    let color_at = |eighth: usize| ends.iter().find(|(end, _)| eighth < *end).map(|&(_, color)| color);
    (0..eighths)
        .step_by(8)
        .map(|start| {
            let left = color_at(start);
            let filled = (start..start + 8).take_while(|&e| color_at(e) == left).count();
            match left {
                None => Span::styled(" ", Style::new().bg(TRACK)),
                Some(color) if filled == 8 => Span::styled("█", Style::new().fg(color)),
                Some(color) => Span::styled(
                    PARTIAL[filled],
                    Style::new().fg(color).bg(color_at(start + filled).unwrap_or(TRACK)),
                ),
            }
        })
        .collect()
}

fn gauge_row(frame: &mut Frame, area: Rect, label: &str, ratio: f64, color: Color, readout: Vec<Span<'static>>) {
    ticked_gauge_row(frame, area, label, ratio, color, &[], readout);
}

/// A gauge with ticks at [(ratio, color)]: a dark line in the fill, or the
/// tick's colour on the empty track.
fn ticked_gauge_row(
    frame: &mut Frame,
    area: Rect,
    label: &str,
    ratio: f64,
    color: Color,
    ticks: &[(f64, Color)],
    readout: Vec<Span<'static>>,
) {
    let readout = Line::from(readout);
    let [name, track, value] = Layout::horizontal([
        Constraint::Length(9),
        Constraint::Min(0),
        Constraint::Length(readout.width() as u16 + 2),
    ])
    .areas(area);
    let mut cells = bar(track.width, &[(ratio, color)]);
    for &(at, tick) in ticks {
        let Some(cell) = cells.get_mut(((at * f64::from(track.width)) as usize).min(usize::from(track.width).saturating_sub(1))) else {
            continue;
        };
        let style = if at < ratio { Style::new().fg(BG).bg(color) } else { Style::new().fg(tick).bg(TRACK) };
        *cell = Span::styled("▏", style);
    }
    frame.render_widget(Paragraph::new(Span::styled(format!(" {label}"), Style::new().fg(DIM).bold())), name);
    frame.render_widget(Paragraph::new(Line::from(cells)), track);
    frame.render_widget(Paragraph::new(readout).alignment(Alignment::Right), value);
}

/// Both plan windows once the driver file exists, session then week; a
/// window the file has never had still gets its row, empty.
fn driver_windows<'a>(view: &View<'a>) -> Vec<(&'static str, Option<&'a Window>)> {
    let Some(d) = view.driver else { return Vec::new() };
    vec![("SESSION", d.session.as_ref()), ("WEEK", d.week.as_ref())]
}

fn driver_rows(view: &View) -> u16 {
    driver_windows(view).len() as u16
}

/// The colour and alarm chip of a plan window's zone, in FUEL's colours.
fn usage_look(zone: UsageZone) -> (Color, Option<&'static str>) {
    match zone {
        UsageZone::Clear => (GREEN, None),
        UsageZone::Half => (YELLOW, Some("HALF USED")),
        UsageZone::Low => (PAPAYA, Some("RUNNING LOW")),
        UsageZone::Limit => (F1_RED, Some("LIMIT NEAR")),
    }
}

/// One plan window: an alarm chip as it fills, the share used, and when it
/// resets, with a countdown for the 5-hour session. Without data, or after
/// the reset, the bar stays, empty.
fn driver_row(frame: &mut Frame, area: Rect, label: &str, w: Option<&Window>, now: Ts) {
    let Some(w) = w else {
        let readout = vec![Span::styled(" --% no data", Style::new().fg(DIM))];
        return gauge_row(frame, area, label, 0.0, DIM, readout);
    };
    let used = w.used_at(now);
    let (color, alarm) = usage_look(UsageZone::of(used));
    let at = w.resets_at.with_timezone(&Local);
    let resets = if now >= w.resets_at {
        "reset".to_owned()
    } else if label == "SESSION" {
        format!("resets {} ({})", at.format("%H:%M"), countdown_hm((w.resets_at - now).num_seconds()))
    } else {
        format!("resets {}", at.format("%a %H:%M"))
    };
    let mut readout = Vec::new();
    if let Some(alarm) = alarm {
        readout.extend([chip(alarm, color), Span::raw(" ")]);
    }
    readout.extend([
        Span::styled(format!("{used:>3.0}% "), Style::new().fg(color).bold()),
        Span::styled(resets, Style::new().fg(DIM)),
    ]);
    gauge_row(frame, area, label, used / 100.0, color, readout);
}

/// A duration as `2h10m`, or `45m` under an hour.
fn countdown_hm(seconds: i64) -> String {
    let minutes = seconds / 60;
    match minutes {
        ..60 => format!("{minutes}m"),
        _ => format!("{}h{:02}m", minutes / 60, minutes % 60),
    }
}

fn render_gauges(frame: &mut Frame, area: Rect, view: &View) {
    let t = &view.team.car;
    let windows = driver_windows(view);
    let rows = Layout::vertical(vec![Constraint::Length(1); windows.len() + 2]).split(area);
    for (&(label, w), &row) in windows.iter().zip(rows.iter()) {
        driver_row(frame, row, label, w, view.now);
    }
    let (fuel, tyres) = (rows[windows.len()], rows[windows.len() + 1]);

    let used = t.context_used();
    // Fuel is the context left: a fresh session starts on a full tank.
    let left = (1.0 - used as f64 / view.limits.context as f64).max(0.0);
    let (fuel_color, alarm) = fuel_look(FuelZone::of(used, &view.limits));
    let mut readout = Vec::new();
    if let Some(alarm) = alarm {
        readout.extend([chip(alarm, fuel_color), Span::raw(" ")]);
    }
    // What to act on is the distance to the next zone, not the share of the window.
    let l = &view.limits;
    let zones = [(l.near_dumb, "~dumb", YELLOW), (l.dumb, "dumb", PAPAYA), (l.deep_dumb, "deep", F1_RED)];
    let ahead = match zones.iter().find(|&&(at, ..)| at > used) {
        Some(&(at, name, _)) => format!("{} to {name}", tokens(at - used)),
        None => format!("{} ctx", tokens(used)),
    };
    // Each zone's start as a tick where the draining bar will cross it.
    let ticks: Vec<(f64, Color)> = zones
        .iter()
        .filter(|&&(at, ..)| at < l.context)
        .map(|&(at, _, color)| (1.0 - at as f64 / l.context as f64, color))
        .collect();
    readout.extend([
        Span::styled(format!("{:>3.0}% ", left * 100.0), Style::new().fg(fuel_color).bold()),
        Span::styled(ahead, Style::new().fg(DIM)),
    ]);
    ticked_gauge_row(frame, fuel, "FUEL", left, fuel_color, &ticks, readout);

    let hit = t.cache_hit_rate();
    // The colours of a tyre temperature display: green in the window, blue cold.
    let (temp, color) = match t.tyre_temp(view.now) {
        Some(TyreTemp::Warm) => (Some("WARM"), GREEN),
        Some(TyreTemp::Cool) => (Some("COOL"), YELLOW),
        Some(TyreTemp::Cold) => (Some("COLD"), COLD_BLUE),
        None => (None, DIM),
    };
    let rewrite = t.cache_rewrite_usd().map(|usd| format!("${usd:.2}"));
    let alarm = t.cache_alarm(view.now, &view.limits);
    let note = match (alarm, t.cold_in_seconds(view.now)) {
        (Some(CacheAlarm::Burning), _) => Span::styled(
            format!("rewrite {}", rewrite.unwrap_or_default()),
            Style::new().fg(F1_RED).bold(),
        ),
        (Some(CacheAlarm::AtRisk), Some(s)) => Span::styled(
            format!("{} in {}", rewrite.unwrap_or_default(), countdown(s)),
            Style::new().fg(F1_RED).bold(),
        ),
        (_, Some(s)) => Span::styled(format!("cold in {}", countdown(s)), Style::new().fg(DIM)),
        (_, None) => Span::styled("cache hit", Style::new().fg(DIM)),
    };
    let mut readout = vec![
        Span::styled(hit.map_or(" --% ".to_owned(), |h| format!("{:>3.0}% ", h * 100.0)), Style::new().fg(color).bold()),
        note,
    ];
    match (alarm, temp) {
        (Some(CacheAlarm::Burning), _) => readout.extend([Span::raw(" "), chip("BURNING", F1_RED)]),
        (_, Some(temp)) => readout.extend([Span::raw(" "), chip(temp, color)]),
        (_, None) => {}
    }
    gauge_row(frame, tyres, "TYRES", hit.unwrap_or(0.0), color, readout);
}

/// The colour and alarm chip of a FUEL zone.
fn fuel_look(zone: FuelZone) -> (Color, Option<&'static str>) {
    match zone {
        FuelZone::Clear => (GREEN, None),
        FuelZone::NearDumb => (YELLOW, Some("NEAR DUMB")),
        FuelZone::Dumb => (PAPAYA, Some("DUMB ZONE")),
        FuelZone::DeepDumb => (F1_RED, Some("DEEP DUMB")),
    }
}

/// An alarm chip: dark text on its colour, blinking when red.
fn chip(text: &str, color: Color) -> Span<'static> {
    let style = Style::new().fg(BG).bg(color).bold();
    let style = if color == F1_RED { style.add_modifier(Modifier::SLOW_BLINK) } else { style };
    Span::styled(format!(" {text} "), style)
}

fn render_telemetry(frame: &mut Frame, area: Rect, view: &View, spark_height: u16) {
    let team = view.team;
    let t = &team.car;
    let [head, spark, totals, split] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(spark_height),
        Constraint::Length(2),
        Constraint::Length(split_height(team)),
    ])
    .areas(area);

    let minutes = usize::from(spark.width.max(1));
    let mut series = t.output_per_minute(view.now, minutes);
    for (sum, crew) in series.iter_mut().zip(team.crew_output_per_minute(view.now, minutes)) {
        *sum += crew;
    }
    let peak = series.iter().copied().max().unwrap_or(0);
    let what = if team.crew().is_empty() { "out tok/min" } else { "car+crew out/min" };
    section(
        frame,
        head,
        "TELEMETRY",
        format!("{what} · {minutes}m · peak {}", tokens(peak)),
    );
    if spark_height > 0 {
        frame.render_widget(
            Sparkline::default().data(&series).style(Style::new().fg(TRACE).bg(BG)),
            spark,
        );
    }

    let sum = t.totals();
    let cells = Layout::horizontal([Constraint::Ratio(1, 5); 5]).split(totals);
    let short = cells[0].width < 9;
    // COST, car and crew at standard API rates, in place of the input
    // tokens that caching keeps near zero.
    let cost = t.cost_usd() + team.crew_cost_usd();
    let readouts = [
        ("COST", "$", dollars(cost)),
        ("OUT", "OUT", tokens(sum.output)),
        ("C.READ", "CR", tokens(sum.cache_read)),
        ("C.WRITE", "CW", tokens(sum.cache_write)),
        ("THINK", "THK", tokens(sum.thinking)),
    ];
    for ((long_label, short_label, value), cell) in readouts.into_iter().zip(cells.iter()) {
        let label = if short { short_label } else { long_label };
        let lines = vec![
            Line::from(Span::styled(format!(" {label}"), Style::new().fg(DIM))),
            Line::from(Span::styled(format!(" {value}"), Style::new().fg(TEXT).bold())),
        ];
        frame.render_widget(Paragraph::new(lines), *cell);
    }

    if split.height > 0 {
        let crew = team.crew_totals().output;
        let line = Line::from(vec![
            Span::styled(" OUT  CAR ", Style::new().fg(DIM)),
            Span::styled(tokens(sum.output), Style::new().fg(TRACE).bold()),
            Span::styled("  CREW ", Style::new().fg(DIM)),
            Span::styled(tokens(crew), Style::new().fg(PAPAYA).bold()),
            Span::styled("  TOTAL ", Style::new().fg(DIM)),
            Span::styled(tokens(sum.output + crew), Style::new().fg(TEXT).bold()),
        ]);
        frame.render_widget(Paragraph::new(line), split);
    }
}

/// What a crew member is called: what it was asked to do, else its type.
fn crew_label(m: &CrewMember) -> &str {
    m.meta
        .description
        .as_deref()
        .or(m.meta.agent_type.as_deref())
        .unwrap_or(&m.id)
}

fn render_crew(frame: &mut Frame, area: Rect, view: &View) {
    let [head, table] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
    let crew = view.team.crew();
    let running = crew
        .iter()
        .filter(|m| m.state(view.now) == CrewState::Running)
        .count();
    let earlier = crew.len().saturating_sub(CREW_MAX_ROWS);
    let agents = if crew.len() == 1 { "agent" } else { "agents" };
    let mut note = format!("{} {agents} · {running} running", crew.len());
    if earlier > 0 {
        note.push_str(&format!(" · {earlier} earlier not shown"));
    }
    section(frame, head, "PIT CREW", note);

    // Columns go as the pane narrows: the model, then the cache reads.
    let wide = area.width >= 64;
    let medium = area.width >= 50;
    let mut header = vec!["", "AGENT"];
    let mut widths = vec![Constraint::Length(2), Constraint::Min(8)];
    if wide {
        header.push("MODEL");
        widths.push(Constraint::Length(12));
    }
    header.push("OUT");
    widths.push(Constraint::Length(6));
    // Each agent's own context, coloured by its FUEL zone.
    header.push("CTX");
    widths.push(Constraint::Length(5));
    if medium {
        header.push("C.READ");
        widths.push(Constraint::Length(6));
    }
    header.extend(["CALLS", "ERR", "TIME"]);
    widths.extend([Constraint::Length(5), Constraint::Length(3), Constraint::Length(8)]);

    let blink = view.now.timestamp() % 2 == 0;
    // The members that started last.
    let rows = crew.iter().skip(earlier).map(|m| {
        let usage = m.telemetry.totals();
        let (calls, errors) = m.telemetry.tool_call_totals();
        let state = m.state(view.now);
        let (light, color) = match state {
            CrewState::Running => (if blink { "○" } else { "●" }, GREEN),
            CrewState::Done => ("●", DIM),
            CrewState::Parked => ("○", DIM),
        };
        let running = state == CrewState::Running;
        let right = |text: String, style: Style| Cell::from(Line::from(Span::styled(text, style)).alignment(Alignment::Right));

        let mut cells = vec![
            Cell::from(Span::styled(format!(" {light}"), Style::new().fg(color))),
            Cell::from(Span::styled(
                crew_label(m).to_owned(),
                if running { Style::new().fg(TEXT).bold() } else { Style::new().fg(TEXT) },
            )),
        ];
        if wide {
            // Every model id starts with "claude-", which the column cannot spare.
            let model = m.model().map(|id| id.strip_prefix("claude-").unwrap_or(id));
            let model = match (model, m.meta.effort.as_deref()) {
                (Some(model), Some(effort)) => format!("{model}·{effort}"),
                (model, _) => model.unwrap_or("-").to_owned(),
            };
            cells.push(Cell::from(Span::styled(model, Style::new().fg(TRACE))));
        }
        cells.push(right(tokens(usage.output), Style::new().fg(TEXT).bold()));
        let ctx = m.telemetry.context_used();
        cells.push(right(tokens(ctx), Style::new().fg(fuel_look(FuelZone::of(ctx, &view.limits)).0)));
        if medium {
            cells.push(right(tokens(usage.cache_read), Style::new().fg(DIM)));
        }
        cells.extend([
            right(calls.to_string(), Style::new().fg(TEXT)),
            right(errors.to_string(), Style::new().fg(if errors > 0 { F1_RED } else { DIM })),
            right(
                race_clock(m.clock_seconds(view.now)),
                Style::new().fg(if running { YELLOW } else { DIM }),
            ),
        ]);
        Row::new(cells)
    });

    let header = Row::new(header.into_iter().map(|h| {
        Cell::from(Line::from(Span::styled(h, Style::new().fg(DIM))).alignment(
            if matches!(h, "" | "AGENT" | "MODEL") { Alignment::Left } else { Alignment::Right },
        ))
    }));
    frame.render_widget(Table::new(rows, widths).header(header).column_spacing(1), table);
}

/// A skill's name and its plugin: `("poteto-mode", Some("pstack"))` for
/// `pstack:poteto-mode`. The plugin reads as a tag after the name, so a
/// narrow column cuts it first.
fn skill_label(name: &str) -> (&str, Option<&str>) {
    match name.split_once(':') {
        Some((plugin, skill)) => (skill, Some(plugin)),
        None => (name, None),
    }
}

fn percent(part: u64, whole: u64) -> String {
    if whole == 0 { "-".to_owned() } else { format!("{:.0}%", part as f64 * 100.0 / whole as f64) }
}

fn render_strategy(frame: &mut Frame, area: Rect, view: &View, skills: &[(&str, SkillStats)]) {
    let [head, table] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
    let grand = view.team.grand_totals().output;
    let credited: u64 = skills.iter().map(|(_, s)| s.usage.output).sum();
    let n = skills.len();
    let mut note = format!("{n} {} · {} of output", if n == 1 { "skill" } else { "skills" }, percent(credited, grand));
    let more = skills.len().saturating_sub(STRATEGY_MAX_ROWS);
    if more > 0 {
        note.push_str(&format!(" · {more} more not shown"));
    }
    section(frame, head, "STRATEGY", note);

    // Columns go as the pane narrows: how each skill started, then the bar.
    // Below 80 columns, STARTED names only the kinds that started the skill.
    let wide = area.width >= 64;
    let every_kind = area.width >= 80;
    let medium = area.width >= 46;
    const BAR: u16 = 8;
    let shown = &skills[..skills.len().min(STRATEGY_MAX_ROWS)];
    let started = |s: &SkillStats| {
        let mut spans = Vec::new();
        for (kind, n) in [("typed", s.typed), ("model", s.model_calls), ("read", s.reads)] {
            if n == 0 && !every_kind {
                continue;
            }
            let gap = if spans.is_empty() { "" } else { " · " };
            spans.push(Span::styled(format!("{gap}{kind} "), Style::new().fg(DIM)));
            spans.push(Span::styled(n.to_string(), Style::new().fg(TEXT)));
            if kind == "model" && s.errors > 0 {
                spans.push(Span::styled(format!(" ✗{}", s.errors), Style::new().fg(F1_RED).bold()));
            }
        }
        Line::from(spans)
    };
    let mut header = vec!["", "SKILL"];
    let mut widths = vec![Constraint::Length(1), Constraint::Min(8)];
    if wide {
        header.push("STARTED");
        let width = shown.iter().map(|(_, s)| started(s).width()).max().unwrap_or(0);
        widths.push(Constraint::Length(width.max("STARTED".len()) as u16));
    }
    header.extend(["REQ", "OUT", if medium { "SHARE" } else { "%" }]);
    widths.extend([
        Constraint::Length(4),
        Constraint::Length(6),
        Constraint::Length(if medium { BAR + 5 } else { 4 }),
    ]);

    let active = view.team.car.active_skill();
    let rows = shown.iter().map(|&(name, ref s)| {
        let running = active == Some(name);
        let (skill, plugin) = skill_label(name);
        let mut label = vec![Span::styled(
            skill.to_owned(),
            Style::new().fg(if running { YELLOW } else { TEXT }).bold(),
        )];
        if let Some(plugin) = plugin {
            label.push(Span::styled(format!(" {plugin}"), Style::new().fg(DIM)));
        }
        let right = |line: Line<'static>| Cell::from(line.alignment(Alignment::Right));
        let mut cells = vec![
            Cell::from(Span::styled(if running { "▶" } else { " " }, Style::new().fg(YELLOW))),
            Cell::from(Line::from(label)),
        ];
        if wide {
            cells.push(Cell::from(started(s)));
        }
        let crew = s.crew_output as f64 / grand.max(1) as f64;
        let car = (s.usage.output - s.crew_output) as f64 / grand.max(1) as f64;
        let mut share = Vec::new();
        if medium {
            share.extend(bar(BAR, &[(car, TRACE), (crew, PAPAYA)]));
            share.push(Span::raw(" "));
        }
        share.push(Span::styled(
            format!("{:>4}", percent(s.usage.output, grand)),
            Style::new().fg(TEXT),
        ));
        cells.extend([
            right(Line::from(Span::styled(s.requests.to_string(), Style::new().fg(TEXT)))),
            right(Line::from(Span::styled(tokens(s.usage.output), Style::new().fg(TEXT).bold()))),
            right(Line::from(share)),
        ]);
        Row::new(cells)
    });

    let header = Row::new(header.into_iter().map(|h| {
        Cell::from(Line::from(Span::styled(h, Style::new().fg(DIM))).alignment(
            if matches!(h, "" | "SKILL" | "STARTED") { Alignment::Left } else { Alignment::Right },
        ))
    }));
    frame.render_widget(Table::new(rows, widths).header(header).column_spacing(1), table);
}

/// Sector colours for a tool's latest time: purple for its best, green for
/// no slower than its average, yellow for slower.
fn sector_color(stats: &ToolStats) -> Color {
    match (stats.last_ms, stats.avg_ms()) {
        _ if stats.last_is_best() => PURPLE,
        (Some(last), Some(avg)) if last <= avg => GREEN,
        _ => YELLOW,
    }
}

fn render_tower(frame: &mut Frame, area: Rect, t: &Telemetry) {
    let [head, table] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
    let tools = t.tools_ranked();
    let calls: u32 = tools.iter().map(|(_, s)| s.calls).sum();
    section(frame, head, "TIMING TOWER", format!("{calls} calls"));

    if tools.is_empty() {
        frame.render_widget(
            Paragraph::new(Span::styled("  no tool calls yet", Style::new().fg(DIM))),
            table,
        );
        return;
    }

    let wide = area.width >= 56;
    let medium = area.width >= 46;
    let mut header = vec!["P", "", "TOOL", "CALLS", "ERR"];
    let mut widths = vec![
        Constraint::Length(2),
        Constraint::Length(1),
        Constraint::Min(6),
        Constraint::Length(5),
        Constraint::Length(3),
    ];
    if medium {
        header.push("LAST");
        widths.push(Constraint::Length(6));
    }
    header.push("AVG");
    widths.push(Constraint::Length(6));
    if wide {
        header.push("MAX");
        widths.push(Constraint::Length(6));
    }

    let rows = tools.iter().take(TOWER_MAX_ROWS).enumerate().map(|(i, (name, stats))| {
        let running = t.in_flight(name) > 0;
        let mut cells = vec![
            Cell::from(Span::styled(format!("{:>2}", i + 1), Style::new().fg(DIM))),
            Cell::from(Span::styled(if running { "▶" } else { " " }, Style::new().fg(YELLOW))),
            Cell::from(Span::styled(
                tool_label(name).to_owned(),
                Style::new().fg(if running { YELLOW } else { TEXT }).bold(),
            )),
            Cell::from(Line::from(stats.calls.to_string()).alignment(Alignment::Right)),
            Cell::from(
                Line::from(Span::styled(
                    stats.errors.to_string(),
                    Style::new().fg(if stats.errors > 0 { F1_RED } else { DIM }),
                ))
                .alignment(Alignment::Right),
            ),
        ];
        if medium {
            cells.push(time_cell(stats.last_ms, sector_color(stats)));
        }
        cells.push(time_cell(stats.avg_ms(), TEXT));
        if wide {
            cells.push(time_cell(stats.completed.gt(&0).then_some(stats.max_ms), DIM));
        }
        Row::new(cells)
    });

    let header = Row::new(header.into_iter().map(|h| {
        Cell::from(Line::from(Span::styled(h, Style::new().fg(DIM))).alignment(
            if matches!(h, "" | "TOOL") { Alignment::Left } else { Alignment::Right },
        ))
    }));
    frame.render_widget(Table::new(rows, widths).header(header).column_spacing(1), table);
}

fn time_cell(ms: Option<i64>, color: Color) -> Cell<'static> {
    let text = ms.map_or("-".to_owned(), lap_time);
    Cell::from(Line::from(Span::styled(text, Style::new().fg(color))).alignment(Alignment::Right))
}

fn render_radio(frame: &mut Frame, area: Rect, view: &View) {
    let t = &view.team.car;
    let [head, table] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(area);
    section(frame, head, "TEAM RADIO", "tool calls, newest first".to_owned());

    let show_time = area.width >= 50;
    let visible: Vec<_> = t.radio().take(usize::from(table.height)).collect();
    let tool_width = visible
        .iter()
        .map(|e| tool_label(&e.tool).chars().count())
        .max()
        .unwrap_or(0)
        .clamp(4, 16) as u16
        + 1;
    let rows = visible.into_iter().map(|entry| {
        let (status, color) = match entry.status {
            CallStatus::InFlight => ("RUN", YELLOW),
            CallStatus::Ok => ("OK", GREEN),
            CallStatus::Error => ("ERR", F1_RED),
            CallStatus::Dnf => ("DNF", DIM),
        };
        let duration = match entry.status {
            CallStatus::InFlight => Some((view.now - entry.ts).num_milliseconds().max(0)),
            _ => entry.duration_ms,
        };
        let mut cells = Vec::new();
        if show_time {
            cells.push(Cell::from(Span::styled(
                format!(" {}", entry.ts.with_timezone(&Local).format("%H:%M:%S")),
                Style::new().fg(DIM),
            )));
        }
        cells.extend([
            Cell::from(Span::styled(format!(" {}", tool_label(&entry.tool)), Style::new().fg(TEXT).bold())),
            Cell::from(Span::styled(entry.summary.clone(), Style::new().fg(DIM))),
            Cell::from(Line::from(Span::styled(status, Style::new().fg(color).bold())).alignment(Alignment::Right)),
            time_cell(duration, if entry.status == CallStatus::InFlight { YELLOW } else { TEXT }),
        ]);
        Row::new(cells)
    });

    let mut widths = Vec::new();
    if show_time {
        widths.push(Constraint::Length(9));
    }
    widths.extend([
        Constraint::Length(tool_width),
        Constraint::Min(4),
        Constraint::Length(3),
        Constraint::Length(7),
    ]);
    frame.render_widget(Table::new(rows, widths).column_spacing(1), table);
}

/// MCP tools carry a `mcp__server__tool` prefix too long for a pane.
fn tool_label(name: &str) -> &str {
    match name.strip_prefix("mcp__") {
        Some(rest) => rest.rsplit("__").next().unwrap_or(rest),
        None => name,
    }
}

/// Token counts as the app mod writes them: 45.9k, 192k, 1M, 9.37M.
fn tokens(n: u64) -> String {
    // Trailing zeros go: 1M, not 1.00M; 2k, not 2.0k.
    let trim = |s: String| s.trim_end_matches('0').trim_end_matches('.').to_owned();
    match n {
        0..1_000 => n.to_string(),
        1_000..100_000 => format!("{}k", trim(format!("{:.1}", n as f64 / 1e3))),
        100_000..1_000_000 => format!("{:.0}k", n as f64 / 1e3),
        _ => format!("{}M", trim(format!("{:.2}", n as f64 / 1e6))),
    }
}

/// Dollars: cents under $100, whole dollars above.
fn dollars(usd: f64) -> String {
    if usd < 100.0 { format!("${usd:.2}") } else { format!("${usd:.0}") }
}

/// Time left in whole minutes, rounded down, or seconds in the last minute.
fn countdown(seconds: i64) -> String {
    match seconds {
        ..60 => format!("{seconds}s"),
        _ => format!("{}m", seconds / 60),
    }
}

fn lap_time(ms: i64) -> String {
    let secs = ms as f64 / 1000.0;
    match ms {
        ..10_000 => format!("{secs:.2}s"),
        10_000..60_000 => format!("{secs:.1}s"),
        _ => format!("{}:{:04.1}", ms / 60_000, (ms % 60_000) as f64 / 1000.0),
    }
}

fn race_clock(secs: i64) -> String {
    let secs = secs.max(0);
    format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::{Parser, Source, Tail};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    fn draw(view: &View, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| render(f, view)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn session() -> Team {
        let mut team = Team::default();
        let lines = include_str!("../tests/fixtures/session.jsonl").lines();
        let mut parser = Parser::new(Source::Session);
        for record in lines.flat_map(|line| parser.line(line)) {
            team.car.apply(record);
        }
        team
    }

    fn view<'a>(team: &'a Team, session: Option<&'a Path>) -> View<'a> {
        View {
            team,
            driver: None,
            cwd: Path::new("/repo"),
            transcripts: Path::new("/home/me/.claude/projects/-repo"),
            session,
            error: None,
            limits: Limits { context: 200_000, ..Limits::default() },
            now: "2026-01-01T10:03:30Z".parse().unwrap(),
        }
    }

    #[test]
    fn shows_every_section_in_a_split_pane() {
        let t = session();
        let screen = draw(&view(&t, Some(Path::new("/s.jsonl"))), 70, 40);
        if std::env::var_os("PITWALL_PRINT").is_some() {
            println!("{screen}");
        }
        for text in ["PITWALL", "LAP 2", "FUEL", "TYRES", "TELEMETRY", "TIMING TOWER", "TEAM RADIO", "Build release", "main.rs"] {
            assert!(screen.contains(text), "missing {text:?} in\n{screen}");
        }
    }

    #[test]
    fn driver_rows_show_usage_and_resets() {
        let t = session();
        let now: Ts = "2026-01-01T10:03:30Z".parse().unwrap();
        let window = |used, resets: &str| Some(Window { used_percentage: used, resets_at: resets.parse().unwrap() });
        let driver = Driver {
            received_at: now,
            session: window(34.0, "2026-01-01T12:13:30Z"),
            week: window(92.0, "2026-01-05T09:00:00Z"),
        };
        let mut v = view(&t, Some(Path::new("/s.jsonl")));
        v.driver = Some(&driver);
        let screen = draw(&v, 70, 40);
        if std::env::var_os("PITWALL_PRINT").is_some() {
            println!("{screen}");
        }
        let line = |label| screen.lines().find(|l| l.contains(label)).unwrap_or_else(|| panic!("no {label} in\n{screen}"));
        assert!(line("SESSION").contains("34%") && line("SESSION").contains("(2h10m)"), "{}", line("SESSION"));
        assert!(line("WEEK").contains("92%") && line("WEEK").contains("LIMIT NEAR"), "{}", line("WEEK"));
        assert!(screen.contains("FUEL") && screen.contains("TYRES"));
        // A window the file lacks keeps its row, empty.
        let no_session = Driver { session: None, ..driver.clone() };
        v.driver = Some(&no_session);
        let screen = draw(&v, 70, 40);
        assert!(screen.lines().any(|l| l.contains("SESSION") && l.contains("no data")), "{screen}");
        // Without the file, the rows are gone.
        assert!(!draw(&view(&t, Some(Path::new("/s.jsonl"))), 70, 40).contains("SESSION"));
    }

    #[test]
    fn fuel_raises_an_alarm_in_each_zone() {
        for (cache_read, alarm) in [(100_000, None), (160_000, Some("NEAR DUMB")), (250_000, Some("DUMB ZONE")), (600_000, Some("DEEP DUMB"))] {
            let line = format!(
                r#"{{"type":"assistant","isSidechain":false,"timestamp":"2026-01-01T10:00:05.000Z","requestId":"req_1","message":{{"model":"claude-opus-5-5","usage":{{"input_tokens":0,"output_tokens":1,"cache_read_input_tokens":{cache_read},"cache_creation_input_tokens":0}},"content":[]}}}}"#
            );
            let mut team = Team::default();
            for record in Parser::new(Source::Session).line(&line) {
                team.car.apply(record);
            }
            let mut v = view(&team, Some(Path::new("/s.jsonl")));
            v.limits.context = 1_000_000;
            let screen = draw(&v, 70, 40);
            let fuel = screen.lines().find(|l| l.contains("FUEL")).unwrap();
            if std::env::var_os("PITWALL_PRINT").is_some() {
                println!("{fuel}");
            }
            match alarm {
                Some(alarm) => assert!(fuel.contains(alarm), "missing {alarm:?} in {fuel:?}"),
                None => assert!(!fuel.contains("DUMB") && !fuel.contains("BURNING"), "{fuel:?}"),
            }
        }
    }

    /// The fixture session s1 with three subagents.
    fn crew_session() -> Team {
        let mut team = Team::default();
        let mut tail = Tail::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/crew"));
        team.apply(tail.poll().unwrap());
        team
    }

    #[test]
    fn shows_the_pit_crew_only_when_there_is_one() {
        let team = crew_session();
        let screen = draw(&view(&team, Some(Path::new("/s1.jsonl"))), 70, 40);
        if std::env::var_os("PITWALL_PRINT").is_some() {
            println!("{screen}");
        }
        for text in [
            "PIT CREW",
            "3 agents · 1 running",
            "Find the config",
            "Review the diff",
            "opus·xhigh",
            "CAR 100  CREW 445  TOTAL 545",
            "CREW AT WORK ×1",
        ] {
            assert!(screen.contains(text), "missing {text:?} in\n{screen}");
        }

        let solo = draw(&view(&session(), Some(Path::new("/s.jsonl"))), 70, 40);
        assert!(!solo.contains("PIT CREW"), "{solo}");
        assert!(!solo.contains("TOTAL"), "{solo}");
    }

    /// The fixture session s1 with a subagent, both using skills.
    fn skills_session() -> Team {
        let mut team = Team::default();
        let mut tail = Tail::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/skills"));
        team.apply(tail.poll().unwrap());
        team
    }

    #[test]
    fn shows_the_strategy_only_when_skills_ran() {
        let team = skills_session();
        let screen = draw(&view(&team, Some(Path::new("/s1.jsonl"))), 70, 40);
        if std::env::var_os("PITWALL_PRINT").is_some() {
            println!("{screen}");
        }
        // 420 of 457 output tokens are credited to a skill; technical-writing has 320.
        for text in ["4 skills · 92% of output", "technical-writing", "poteto-mode pstack", "STARTED", "model 1 ✗1", "70%"] {
            assert!(screen.contains(text), "missing {text:?} in\n{screen}");
        }
        let at = |text| screen.find(text).unwrap_or_else(|| panic!("missing {text:?} in\n{screen}"));
        assert!(at("PIT CREW") < at("STRATEGY") && at("STRATEGY") < at("TIMING TOWER"), "{screen}");
        // Below 80 columns STARTED drops the kinds with no starts.
        assert!(!screen.contains("model 0"), "{screen}");
        let wide = draw(&view(&team, Some(Path::new("/s1.jsonl"))), 90, 40);
        assert!(wide.contains("typed 1 · model 0 · read 0"), "{wide}");

        for team in [session(), crew_session()] {
            let screen = draw(&view(&team, Some(Path::new("/s.jsonl"))), 70, 40);
            assert!(!screen.contains("STRATEGY"), "{screen}");
        }
    }

    #[test]
    fn strategy_counts_skill_file_reads_as_starts() {
        let mut team = Team::default();
        let mut tail = Tail::new(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/reads"));
        team.apply(tail.poll().unwrap());
        let row = |screen: &str, skill: &str| -> String {
            let line = screen.lines().find(|l| l.contains(skill));
            line.unwrap_or_else(|| panic!("missing {skill:?} in\n{screen}")).to_owned()
        };

        let wide = draw(&view(&team, Some(Path::new("/s1.jsonl"))), 90, 40);
        if std::env::var_os("PITWALL_PRINT").is_some() {
            println!("{wide}");
        }
        assert!(wide.contains("3 skills · 63% of output"), "{wide}");
        assert!(row(&wide, "poteto-mode").contains("typed 1 · model 0 · read 5"), "{wide}");
        // A skill with only reads gets a row with no requests and no output.
        let deploy = row(&wide, "deploy");
        assert!(deploy.contains("typed 0 · model 0 · read 1"), "{wide}");
        assert_eq!(deploy.split_whitespace().rev().take(3).collect::<Vec<_>>(), ["0%", "0", "0"], "{wide}");

        let narrow = draw(&view(&team, Some(Path::new("/s1.jsonl"))), 70, 40);
        if std::env::var_os("PITWALL_PRINT").is_some() {
            println!("{narrow}");
        }
        assert!(row(&narrow, "poteto-mode").contains("typed 1 · read 5"), "{narrow}");
        assert!(row(&narrow, "technical-writing").contains("read 1"), "{narrow}");
        assert!(!narrow.contains("model 0"), "{narrow}");
    }

    #[test]
    fn the_header_names_the_running_skill_where_the_title_stays_whole() {
        // The fixture up to req_1, which runs under pstack:poteto-mode.
        let mut team = Team::default();
        let mut parser = Parser::new(Source::Session);
        let lines = include_str!("../tests/fixtures/skills/s1.jsonl").lines().take(9);
        for record in lines.flat_map(|line| parser.line(line)) {
            team.car.apply(record);
        }
        let header = |width| {
            let screen = draw(&view(&team, Some(Path::new("/s1.jsonl"))), width, 40);
            screen.lines().nth(1).unwrap().to_owned()
        };
        assert!(header(70).contains(" Write the race plan"), "{}", header(70));
        assert!(header(70).contains("▶ poteto-mode · claude-opus-5-5"), "{}", header(70));
        assert!(header(40).contains(" Write the race plan"), "{}", header(40));
        assert!(!header(40).contains("poteto-mode"), "{}", header(40));
    }

    #[test]
    fn narrow_and_short_panes_still_draw() {
        for t in [session(), crew_session(), skills_session()] {
            for (w, h) in [(40, 20), (30, 10), (12, 4), (1, 1)] {
                let screen = draw(&view(&t, Some(Path::new("/s.jsonl"))), w, h);
                if std::env::var_os("PITWALL_PRINT").is_some() {
                    println!("{w}x{h}\n{screen}\n");
                }
            }
        }
    }

    #[test]
    fn without_a_session_says_what_it_waits_for() {
        let t = Team::default();
        let screen = draw(&view(&t, None), 60, 20);
        assert!(screen.contains("NO SIGNAL"), "{screen}");
        assert!(screen.contains("/repo"), "{screen}");
    }

    #[test]
    fn formats_read_like_timing_screens() {
        assert_eq!(tokens(48), "48");
        assert_eq!(tokens(13_824), "13.8k");
        assert_eq!(tokens(123_951), "124k");
        assert_eq!(tokens(1_868_517), "1.87M");
        assert_eq!(tokens(1_000_000), "1M");
        assert_eq!(tokens(2_000), "2k");
        assert_eq!(dollars(4.061), "$4.06");
        assert_eq!(dollars(123.4), "$123");
        assert_eq!(lap_time(250), "0.25s");
        assert_eq!(lap_time(10_758), "10.8s");
        assert_eq!(lap_time(83_456), "1:23.5");
        assert_eq!(race_clock(695), "00:11:35");
        assert_eq!(tool_label("mcp__claude_ai_Microsoft_Learn__microsoft_docs_search"), "microsoft_docs_search");
    }
}
