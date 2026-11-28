mod driver;
mod pricing;
mod settings;
mod snapshot;
mod telemetry;
mod transcript;
mod ui;

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use telemetry::{CarState, Limits, Team};
use transcript::Tail;

const USAGE: &str = "\
usage: pitwall [pane] [--cwd DIR]             live pitwall screen (q or Esc quits)
       pitwall snapshot [--cwd DIR] [--json]  the same telemetry as plain text, or as
                                              one JSON object (session null when the
                                              folder has none)
       pitwall open                           herdr action: open the pane beside the focused pane
       pitwall statusline                     Claude Code status line: saves the plan's usage
                                              limits for the DRIVER rows, prints them
       pitwall settings [set KEY=VALUE...]    the alarm thresholds as JSON, after saving
                                              each KEY=VALUE (an empty VALUE is the default)

Shows telemetry for the newest Claude Code session started in DIR.
DIR defaults to $PITWALL_CWD, then the focused herdr pane's cwd, then the
current directory.

Alarm thresholds, in tokens unless named. Each comes from its variable, else
~/.config/pitwall/settings.json, else its default. Tokens take k and M: 150k.
  KEY            VARIABLE
  context_limit  PITWALL_CONTEXT_LIMIT  the context window            (default 1M)
  near_dumb      PITWALL_NEAR_DUMB      FUEL turns yellow, NEAR DUMB   (default 150k)
  dumb           PITWALL_DUMB           FUEL turns orange, DUMB ZONE   (default 200k)
  deep_dumb      PITWALL_DEEP_DUMB      FUEL turns red, DEEP DUMB      (default 500k)
  burn_usd       PITWALL_BURN_USD       dollars a cache rewrite must cost to raise BURNING (default 1)";

const POLL_INTERVAL: Duration = Duration::from_millis(500);

enum Command {
    Pane,
    Snapshot,
    Open,
    Help,
    /// `settings`, with the `KEY=VALUE` assignments after `set`.
    Settings(Vec<String>),
}

struct Args {
    command: Command,
    cwd: Option<PathBuf>,
    json: bool,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut command = None;
    let mut cwd = None;
    let mut json = false;
    while let Some(arg) = args.next() {
        let next = match arg.as_str() {
            "pane" => Command::Pane,
            "snapshot" => Command::Snapshot,
            "open" => Command::Open,
            "-h" | "--help" | "help" => Command::Help,
            // Everything after `settings set` is an assignment.
            "settings" => {
                let rest: Vec<String> = args.by_ref().collect();
                match rest.split_first() {
                    None => Command::Settings(Vec::new()),
                    Some((set, assignments)) if set == "set" && !assignments.is_empty() => {
                        Command::Settings(assignments.to_vec())
                    }
                    _ => return Err("settings takes `set KEY=VALUE...`".to_owned()),
                }
            }
            "--cwd" => {
                cwd = Some(PathBuf::from(args.next().ok_or("--cwd needs a directory")?));
                continue;
            }
            "--json" => {
                json = true;
                continue;
            }
            other => return Err(format!("unexpected argument: {other}")),
        };
        if command.replace(next).is_some() {
            return Err("give one command".to_owned());
        }
    }
    if json && !matches!(command, Some(Command::Snapshot)) {
        return Err("--json goes with snapshot".to_owned());
    }
    Ok(Args {
        command: command.unwrap_or(Command::Pane),
        cwd,
        json,
    })
}

/// The project folder to watch: the flag, then $PITWALL_CWD (the `open`
/// action sets it), then the pane focused when herdr ran this command, then
/// the current directory.
fn resolve_cwd(flag: Option<PathBuf>) -> Result<PathBuf, String> {
    let from_context = || {
        let json = std::env::var("HERDR_PLUGIN_CONTEXT_JSON").ok()?;
        let context: serde_json::Value = serde_json::from_str(&json).ok()?;
        context["focused_pane_cwd"].as_str().map(PathBuf::from)
    };
    let dir = flag
        .or_else(|| std::env::var_os("PITWALL_CWD").map(PathBuf::from))
        .or_else(from_context)
        .map_or_else(std::env::current_dir, Ok)
        .map_err(|e| format!("cannot read the current directory: {e}"))?;
    // Claude Code keys transcripts by the resolved path.
    dir.canonicalize()
        .map_err(|e| format!("{}: {e}", dir.display()))
}

fn main() -> ExitCode {
    // Claude Code runs the status line on every update; it must never fail.
    if std::env::args().nth(1).as_deref() == Some("statusline") {
        driver::run_status_line();
        return ExitCode::SUCCESS;
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("pitwall: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args = parse_args(std::env::args().skip(1)).map_err(|e| format!("{e}\n\n{USAGE}"))?;
    let watch = || -> Result<(PathBuf, Tail, Limits), String> {
        let cwd = resolve_cwd(args.cwd.clone())?;
        let dir = transcript::project_dir(&cwd).ok_or("HOME is not set")?;
        Ok((cwd, Tail::new(dir).with_cache(transcript::cache_dir()), settings::limits()?))
    };
    match args.command {
        Command::Settings(assignments) => settings::run(&assignments),
        Command::Help => {
            println!("{USAGE}");
            Ok(())
        }
        Command::Open => open_pane(),
        Command::Snapshot => {
            let (cwd, mut tail, limit) = watch()?;
            let poll = tail
                .poll()
                .map_err(|e| format!("{}: {e}", tail.dir().display()))?;
            let mut team = Team::default();
            team.apply(poll);
            if args.json {
                let driver = driver::path().and_then(|p| driver::Driver::load(&p));
                let out = snapshot::project(&team, tail.session(), driver.as_ref(), &limit, chrono::Utc::now());
                println!("{}", serde_json::to_string(&out).map_err(|e| e.to_string())?);
                Ok(())
            } else {
                snapshot(&cwd, &tail, &team, limit)
            }
        }
        Command::Pane => {
            let (cwd, tail, limit) = watch()?;
            pane(&cwd, tail, limit).map_err(|e| format!("terminal: {e}"))
        }
    }
}

/// The herdr action: open the pitwall pane to the right of the focused pane,
/// watching that pane's folder.
fn open_pane() -> Result<(), String> {
    let json = std::env::var("HERDR_PLUGIN_CONTEXT_JSON")
        .map_err(|_| "HERDR_PLUGIN_CONTEXT_JSON is not set; run this as a herdr plugin action")?;
    let context: serde_json::Value =
        serde_json::from_str(&json).map_err(|e| format!("HERDR_PLUGIN_CONTEXT_JSON: {e}"))?;
    let cwd = context["focused_pane_cwd"]
        .as_str()
        .ok_or("the herdr context has no focused pane cwd")?;

    let herdr = std::env::var_os("HERDR_BIN_PATH").unwrap_or_else(|| "herdr".into());
    let mut command = std::process::Command::new(&herdr);
    command.args([
        "plugin", "pane", "open", "--plugin", "pitwall", "--entrypoint", "pitwall",
        "--placement", "split", "--direction", "right", "--no-focus", "--cwd", cwd,
        "--env",
    ]);
    command.arg(format!("PITWALL_CWD={cwd}"));
    if let Some(pane) = context["focused_pane_id"].as_str() {
        command.args(["--target-pane", pane]);
    }
    let status = command
        .status()
        .map_err(|e| format!("{}: {e}", Path::new(&herdr).display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("herdr plugin pane open failed: {status}"))
    }
}

fn pane(cwd: &Path, mut tail: Tail, limit: Limits) -> io::Result<()> {
    let mut terminal = ratatui::init();
    let mut team = Team::default();
    let result = loop {
        let error = match tail.poll() {
            Ok(poll) => {
                team.apply(poll);
                None
            }
            Err(e) => Some(format!("{}: {e}", tail.dir().display())),
        };
        let driver = driver::path().and_then(|p| driver::Driver::load(&p));
        let view = ui::View {
            team: &team,
            driver: driver.as_ref(),
            cwd,
            transcripts: tail.dir(),
            session: tail.session(),
            error: error.as_deref(),
            limits: limit,
            now: chrono::Utc::now(),
        };
        if let Err(e) = terminal.draw(|frame| ui::render(frame, &view)) {
            break Err(e);
        }
        match quit_requested() {
            Ok(false) => {}
            Ok(true) => break Ok(()),
            Err(e) => break Err(e),
        }
    };
    ratatui::restore();
    result
}

/// Waits up to one poll interval for a key; true when it asks to quit.
fn quit_requested() -> io::Result<bool> {
    if !event::poll(POLL_INTERVAL)? {
        return Ok(false);
    }
    Ok(match event::read()? {
        Event::Key(key) if key.kind == KeyEventKind::Press => {
            matches!(key.code, KeyCode::Char('q') | KeyCode::Esc)
                || (key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL))
        }
        _ => false,
    })
}

fn snapshot(cwd: &Path, tail: &Tail, team: &Team, limits: Limits) -> Result<(), String> {
    let limit = limits.context;
    let Some(session) = tail.session() else {
        return Err(format!(
            "no Claude Code session for {} in {}",
            cwd.display(),
            tail.dir().display()
        ));
    };

    let t = &team.car;
    let now = chrono::Utc::now();
    let totals = t.totals();
    let state = match t.car_state(now) {
        CarState::Idle => "idle".to_owned(),
        CarState::Parked { minutes } => format!("parked {minutes}m"),
        CarState::Thinking => "thinking".to_owned(),
        CarState::ToolRunning(tool) => format!("tool {tool}"),
    };
    let elapsed = match (t.first_ts(), t.last_ts()) {
        (Some(first), Some(last)) => (last - first).num_seconds(),
        _ => 0,
    };
    println!("session      {}", session.display());
    println!("title        {}", t.title().unwrap_or("-"));
    println!("model        {}", t.model().unwrap_or("-"));
    println!("state        {state}");
    println!("laps         {}", t.laps());
    println!("requests     {}", t.request_count());
    println!("elapsed_s    {elapsed}");
    println!("input        {}", totals.input);
    println!("output       {}", totals.output);
    println!("cache_read   {}", totals.cache_read);
    println!("cache_write  {}", totals.cache_write);
    println!("thinking     {}", totals.thinking);
    println!(
        "context      {} / {limit} ({:.1}%)",
        t.context_used(),
        t.context_used() as f64 * 100.0 / limit as f64
    );
    match t.cache_hit_rate() {
        Some(rate) => println!("cache_hit    {:.1}%", rate * 100.0),
        None => println!("cache_hit    -"),
    }
    println!("tools        calls errors avg_ms max_ms in_flight");
    for (name, stats) in t.tools_ranked() {
        println!(
            "  {name:<24} {:>5} {:>6} {:>6} {:>6} {:>9}",
            stats.calls,
            stats.errors,
            stats.avg_ms().map_or("-".into(), |ms| ms.to_string()),
            stats.max_ms,
            t.in_flight(name),
        );
    }
    println!("radio        newest first");
    for entry in t.radio().take(10) {
        println!(
            "  {} {:<12} {:<9} {:>7} {}",
            entry.ts.with_timezone(&chrono::Local).format("%H:%M:%S"),
            entry.tool,
            format!("{:?}", entry.status),
            entry.duration_ms.map_or("-".into(), |ms| format!("{ms}ms")),
            entry.summary,
        );
    }
    println!("crew         state requests output cache_read description");
    for m in team.crew() {
        let usage = m.telemetry.totals();
        println!(
            "  {:<18} {:<7} {:>5} {:>8} {:>10} {}",
            m.id,
            m.state(now).name(),
            m.telemetry.request_count(),
            usage.output,
            usage.cache_read,
            m.meta.description.as_deref().unwrap_or("-"),
        );
    }
    println!("crew_output  {}", team.crew_totals().output);
    println!("total_output {}", team.grand_totals().output);
    println!("skills       typed model reads errors requests output crew_output");
    for (name, s) in team.skills() {
        println!(
            "  {name:<32} {:>5} {:>5} {:>5} {:>6} {:>8} {:>8} {:>11}",
            s.typed, s.model_calls, s.reads, s.errors, s.requests, s.usage.output, s.crew_output,
        );
    }
    println!("active_skill {}", t.active_skill().unwrap_or("-"));
    Ok(())
}
