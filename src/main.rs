mod telemetry;
mod transcript;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use telemetry::{CarState, Telemetry};
use transcript::Tail;

const USAGE: &str = "\
usage: pitwall snapshot [--cwd DIR]

Shows telemetry for the newest Claude Code session started in DIR.
DIR defaults to $PITWALL_CWD, then the focused herdr pane's cwd, then the
current directory. $PITWALL_CONTEXT_LIMIT sets the context window (default 200000).";

const DEFAULT_CONTEXT_LIMIT: u64 = 200_000;

enum Command {
    Snapshot,
}

struct Args {
    command: Command,
    cwd: Option<PathBuf>,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut command = None;
    let mut cwd = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "snapshot" if command.is_none() => command = Some(Command::Snapshot),
            "--cwd" => cwd = Some(PathBuf::from(args.next().ok_or("--cwd needs a directory")?)),
            other => return Err(format!("unexpected argument: {other}")),
        }
    }
    let command = command.ok_or("missing command")?;
    Ok(Args { command, cwd })
}

/// The project folder to watch: the flag, then the env herdr passes to the
/// pane, then the pane that was focused when the plugin ran.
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

fn context_limit() -> Result<u64, String> {
    match std::env::var("PITWALL_CONTEXT_LIMIT") {
        Ok(raw) => raw
            .trim()
            .parse()
            .ok()
            .filter(|&n| n > 0)
            .ok_or(format!("PITWALL_CONTEXT_LIMIT must be a positive integer, got {raw:?}")),
        Err(_) => Ok(DEFAULT_CONTEXT_LIMIT),
    }
}

fn main() -> ExitCode {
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
    let limit = context_limit()?;
    let cwd = resolve_cwd(args.cwd)?;
    let dir = transcript::project_dir(&cwd).ok_or("HOME is not set")?;
    match args.command {
        Command::Snapshot => snapshot(&cwd, Tail::new(dir), limit),
    }
}

fn snapshot(cwd: &Path, mut tail: Tail, limit: u64) -> Result<(), String> {
    let poll = tail
        .poll()
        .map_err(|e| format!("{}: {e}", tail.dir().display()))?;
    let Some(session) = tail.session() else {
        return Err(format!(
            "no Claude Code session for {} in {}",
            cwd.display(),
            tail.dir().display()
        ));
    };
    let mut t = Telemetry::default();
    for record in poll.records {
        t.apply(record);
    }

    let totals = t.totals();
    let state = match t.car_state() {
        CarState::Idle => "idle".to_owned(),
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
            entry.ts.format("%H:%M:%S"),
            entry.tool,
            format!("{:?}", entry.status),
            entry.duration_ms.map_or("-".into(), |ms| format!("{ms}ms")),
            entry.summary,
        );
    }
    Ok(())
}
