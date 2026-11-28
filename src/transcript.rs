//! The boundary with Claude Code's transcript files. Everything that knows the
//! JSONL format and the folder layout lives here; the rest of pitwall sees
//! only `Record`s and `CrewMeta`.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub type Ts = DateTime<Utc>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub thinking: u64,
}

impl Usage {
    /// Tokens the request sent to the model, which is how full its context was.
    pub fn context(&self) -> u64 {
        self.input + self.cache_read + self.cache_write
    }

    pub fn add(self, other: Usage) -> Usage {
        Usage {
            input: self.input + other.input,
            output: self.output + other.output,
            cache_read: self.cache_read + other.cache_read,
            cache_write: self.cache_write + other.cache_write,
            thinking: self.thinking + other.thinking,
        }
    }
}

/// The lifetime of a prompt cache entry. Each request that reads the entry
/// starts its lifetime again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CacheTtl {
    FiveMinutes,
    OneHour,
}

impl CacheTtl {
    pub fn minutes(self) -> i64 {
        match self {
            Self::FiveMinutes => 5,
            Self::OneHour => 60,
        }
    }

    /// A cache write's price over the base input price.
    pub fn write_multiplier(self) -> f64 {
        match self {
            Self::FiveMinutes => 1.25,
            Self::OneHour => 2.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Record {
    /// One API response. Claude Code writes a response as one line per content
    /// block, and every line repeats the same request id and usage.
    Request {
        request_id: String,
        ts: Ts,
        model: Option<String>,
        usage: Usage,
        /// How long the prompt cache it wrote lives, when it wrote any.
        cache_ttl: Option<CacheTtl>,
        turn_ended: bool,
        /// The skill Claude Code credits the request to.
        skill: Option<String>,
    },
    ToolCall {
        id: String,
        name: String,
        summary: String,
        ts: Ts,
    },
    ToolResult {
        id: String,
        ts: Ts,
        is_error: bool,
    },
    /// A prompt from the human: the start of a turn.
    Lap { ts: Ts },
    /// The human stopped the turn.
    Interrupt { ts: Ts },
    Title(String),
    /// A skill started. `name` is how Claude Code names it, `plugin:skill`
    /// for a plugin's skill.
    SkillUse { name: String, how: SkillStart, ts: Ts },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SkillStart {
    /// The human typed it as a slash command.
    Typed,
    /// The model called the `Skill` tool. The call's result says whether
    /// the skill loaded.
    Model { tool_use_id: String },
    /// The model read `file`, a file in the skill's folder, with the `Read`
    /// tool. Agents that the `Skill` tool refuses load a skill this way.
    Read { file: String },
}

impl Record {
    pub fn ts(&self) -> Option<Ts> {
        match self {
            Record::Request { ts, .. }
            | Record::ToolCall { ts, .. }
            | Record::ToolResult { ts, .. }
            | Record::Lap { ts }
            | Record::Interrupt { ts }
            | Record::SkillUse { ts, .. } => Some(*ts),
            Record::Title(_) => None,
        }
    }
}

/// The transcript a line comes from. Every line of a subagent's own transcript
/// is a sidechain line. A session transcript can hold sidechain lines too,
/// which older Claude Code versions wrote for subagents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Session,
    Subagent,
}

/// Parses the lines of one transcript in order. A typed skill takes two
/// lines, the slash command and then the skill body Claude Code loads for
/// it, so the parser remembers the last command.
pub struct Parser {
    source: Source,
    command: Option<Command>,
}

/// A slash command, waiting for the skill body that makes it a skill.
/// Built-in commands such as `/model` never get one.
struct Command {
    uuid: String,
    name: String,
    ts: Ts,
}

/// How a skill body starts, for a typed skill and for a `Skill` tool call.
const SKILL_BODY: &str = "Base directory for this skill:";

impl Parser {
    pub fn new(source: Source) -> Self {
        Parser { source, command: None }
    }

    /// Lines of other types, malformed lines and sidechain lines in a
    /// session transcript yield nothing.
    pub fn line(&mut self, line: &str) -> Vec<Record> {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return Vec::new();
        };
        if self.source == Source::Session && v["isSidechain"].as_bool() == Some(true) {
            return Vec::new();
        }
        match v["type"].as_str() {
            Some("assistant") => parse_assistant(&v),
            Some("user") => self.parse_user(&v),
            Some("ai-title") => v["aiTitle"]
                .as_str()
                .map(|t| Record::Title(t.to_owned()))
                .into_iter()
                .collect(),
            _ => Vec::new(),
        }
    }

    fn parse_user(&mut self, v: &Value) -> Vec<Record> {
        let Some(ts) = timestamp(v) else {
            return Vec::new();
        };
        let message = &v["message"];
        let results: Vec<Record> = blocks(message)
            .filter(|b| b["type"] == "tool_result")
            .filter_map(|b| {
                Some(Record::ToolResult {
                    id: b["tool_use_id"].as_str()?.to_owned(),
                    ts,
                    is_error: b["is_error"].as_bool().unwrap_or(false),
                })
            })
            .collect();
        if !results.is_empty() {
            return results;
        }
        let text = texts(message).next().unwrap_or("");

        // Skill bodies, command prompts and compaction summaries are written
        // as user lines. A skill body that answers the last command line makes
        // that command a typed skill; one for a `Skill` tool call answers the
        // assistant line instead.
        if v["isMeta"].as_bool() == Some(true) {
            let answers = |c: &Command| v["parentUuid"].as_str() == Some(c.uuid.as_str());
            if text.starts_with(SKILL_BODY) && self.command.as_ref().is_some_and(answers) {
                return self.command.take().map(Command::typed).into_iter().collect();
            }
            return Vec::new();
        }
        if v["isCompactSummary"].as_bool() == Some(true) {
            return Vec::new();
        }

        if text.starts_with("[Request interrupted") {
            return vec![Record::Interrupt { ts }];
        }
        let mut records = Vec::new();
        if let Some(name) = command_name(text) {
            let command = Command {
                uuid: v["uuid"].as_str().unwrap_or("").to_owned(),
                name: name.to_owned(),
                ts,
            };
            if texts(message).any(|t| t.contains(SKILL_BODY)) {
                records.push(command.typed());
            } else {
                self.command = Some(command);
            }
        }
        let human = match v["origin"]["kind"].as_str() {
            Some(kind) => kind == "human",
            // Transcripts from before `origin` existed: drop the lines Claude Code
            // writes itself and local commands that never reach the model.
            None => !["<task-notification>", "<local-command-", "<command-name>"]
                .iter()
                .any(|prefix| text.starts_with(prefix)),
        };
        if human {
            records.push(Record::Lap { ts });
        }
        records
    }
}

impl Command {
    fn typed(self) -> Record {
        Record::SkillUse {
            name: self.name,
            how: SkillStart::Typed,
            ts: self.ts,
        }
    }
}

/// The text of a message: its content when that is a string, else its text
/// blocks.
fn texts(message: &Value) -> impl Iterator<Item = &str> {
    message["content"]
        .as_str()
        .into_iter()
        .chain(blocks(message).filter_map(|b| b["text"].as_str()))
}

/// The command of a slash-command line, without its `/`: `pstack:bro` for
/// `<command-message>…</command-message><command-name>/pstack:bro</command-name>`.
fn command_name(text: &str) -> Option<&str> {
    if !text.starts_with("<command-") {
        return None;
    }
    let (_, rest) = text.split_once("<command-name>")?;
    let (name, _) = rest.split_once("</command-name>")?;
    Some(name.trim().trim_start_matches('/')).filter(|name| !name.is_empty())
}

fn timestamp(v: &Value) -> Option<Ts> {
    let raw = v["timestamp"].as_str()?;
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

fn blocks(message: &Value) -> impl Iterator<Item = &Value> {
    message["content"].as_array().into_iter().flatten()
}

fn count(v: &Value) -> u64 {
    v.as_u64().unwrap_or(0)
}

fn parse_assistant(v: &Value) -> Vec<Record> {
    let Some(ts) = timestamp(v) else {
        return Vec::new();
    };
    let message = &v["message"];
    let mut records = Vec::new();

    let request_id = v["requestId"].as_str().or(message["id"].as_str());
    let usage = &message["usage"];
    if let (Some(request_id), true) = (request_id, usage.is_object()) {
        records.push(Record::Request {
            request_id: request_id.to_owned(),
            ts,
            // "<synthetic>" marks messages Claude Code wrote itself.
            model: message["model"]
                .as_str()
                .filter(|m| !m.starts_with('<'))
                .map(str::to_owned),
            usage: Usage {
                input: count(&usage["input_tokens"]),
                output: count(&usage["output_tokens"]),
                cache_read: count(&usage["cache_read_input_tokens"]),
                cache_write: count(&usage["cache_creation_input_tokens"]),
                thinking: count(&usage["output_tokens_details"]["thinking_tokens"]),
            },
            // A request writes one lifetime; the 1h one wins if both show.
            cache_ttl: match &usage["cache_creation"] {
                c if count(&c["ephemeral_1h_input_tokens"]) > 0 => Some(CacheTtl::OneHour),
                c if count(&c["ephemeral_5m_input_tokens"]) > 0 => Some(CacheTtl::FiveMinutes),
                _ if count(&usage["cache_creation_input_tokens"]) > 0 => Some(CacheTtl::FiveMinutes),
                _ => None,
            },
            turn_ended: matches!(
                message["stop_reason"].as_str(),
                Some("end_turn" | "stop_sequence" | "max_tokens" | "refusal")
            ),
            skill: v["attributionSkill"].as_str().map(str::to_owned),
        });
    }

    for block in blocks(message).filter(|b| b["type"] == "tool_use") {
        if let (Some(id), Some(name)) = (block["id"].as_str(), block["name"].as_str()) {
            records.push(Record::ToolCall {
                id: id.to_owned(),
                name: name.to_owned(),
                summary: summarize(name, &block["input"]),
                ts,
            });
            let input = &block["input"];
            let read = |file: &str| Some((skill_of_path(file)?, SkillStart::Read { file: file.to_owned() }));
            let starts: Vec<(String, SkillStart)> = match name {
                "Skill" => input["skill"]
                    .as_str()
                    .map(|skill| (skill.to_owned(), SkillStart::Model { tool_use_id: id.to_owned() }))
                    .into_iter()
                    .collect(),
                "Read" | "NotebookRead" => input["file_path"]
                    .as_str()
                    .or(input["notebook_path"].as_str())
                    .and_then(read)
                    .into_iter()
                    .collect(),
                "Bash" => skill_files_in_command(input["command"].as_str().unwrap_or(""))
                    .filter_map(read)
                    .collect(),
                _ => Vec::new(),
            };
            for (name, how) in starts {
                records.push(Record::SkillUse { name, how, ts });
            }
        }
    }
    records
}

/// The skill whose folder holds `path`, named as Claude Code names it:
/// `plugin:skill` for a plugin's skill, `skill` for a user or project skill.
/// None for a path outside every skill folder. The first `skills/<skill>`
/// with a known place above it and a file below it decides:
///
/// | Path | Skill |
/// | --- | --- |
/// | `…/plugins/cache/<marketplace>/<plugin>/<version>/skills/<skill>/…` | `plugin:skill` |
/// | `…/plugins/marketplaces/<marketplace>/skills/<skill>/…` | `skill`: the plugin's name is not in the path |
/// | `…/plugins/…/<plugin>/skills/<skill>/…` | `plugin:skill` |
/// | `…/.claude/skills/<skill>/…` | `skill` |
pub fn skill_of_path(path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    (1..parts.len().saturating_sub(2))
        .filter(|&i| parts[i] == "skills")
        .find_map(|i| {
            let skill = parts[i + 1];
            if parts[i - 1] == ".claude" {
                return Some(skill.to_owned());
            }
            let plugins = parts[..i].iter().position(|&p| p == "plugins")?;
            Some(match &parts[plugins + 1..i] {
                ["cache", _, plugin, _] => format!("{plugin}:{skill}"),
                [] | ["marketplaces", _] => skill.to_owned(),
                [.., plugin] => format!("{plugin}:{skill}"),
            })
        })
}

/// Markdown files a shell command names by a literal absolute path, such as
/// `cat /…/skills/unslop/SKILL.md | head -80`. A path built from a variable
/// (`$K/$s/SKILL.md`) can't be resolved and is skipped, as is a bare folder.
fn skill_files_in_command(command: &str) -> impl Iterator<Item = &str> {
    command
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')' | '<' | '>'))
        .map(|token| token.trim_matches(|c| c == '"' || c == '\''))
        .filter(|token| token.starts_with('/') && token.ends_with(".md") && !token.contains('$'))
}

const SUMMARY_MAX: usize = 120;

/// A short target for a tool call: the file, pattern, or command it acts on.
fn summarize(tool: &str, input: &Value) -> String {
    let field = |key: &str| input[key].as_str().unwrap_or("");
    let raw = match tool {
        "Bash" => Some(field("description"))
            .filter(|d| !d.is_empty())
            .unwrap_or(field("command")),
        "Read" | "Edit" | "MultiEdit" | "Write" => basename(field("file_path")),
        "NotebookEdit" => basename(field("notebook_path")),
        "Grep" | "Glob" => field("pattern"),
        "Agent" | "Task" => field("description"),
        "Skill" => field("skill"),
        "WebFetch" => host(field("url")),
        "WebSearch" => field("query"),
        _ => "",
    };
    raw.lines()
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .take(SUMMARY_MAX)
        .collect()
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#', ':']).next().unwrap_or(rest)
}

/// Claude Code's transcript folder for a working directory.
pub fn project_dir(cwd: &Path) -> Option<PathBuf> {
    let root = match std::env::var_os("CLAUDE_CONFIG_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(std::env::var_os("HOME")?).join(".claude"),
    };
    Some(root.join("projects").join(slug(cwd)))
}

/// Claude Code names a project folder after its absolute path, with every
/// character outside `[A-Za-z0-9-]` replaced by `-`.
pub fn slug(cwd: &Path) -> String {
    cwd.to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' })
        .collect()
}

fn newest_transcript(dir: &Path) -> io::Result<Option<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut newest = None;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "jsonl") {
            continue;
        }
        let meta = entry.metadata()?;
        if !meta.is_file() {
            continue;
        }
        let modified = meta.modified()?;
        if newest.as_ref().is_none_or(|(t, _)| modified > *t) {
            newest = Some((modified, path));
        }
    }
    Ok(newest.map(|(_, path)| path))
}

/// What Claude Code records about a subagent in `agent-<id>.meta.json`. The
/// file can be missing, and older versions write fewer fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CrewMeta {
    pub agent_type: Option<String>,
    pub description: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Claude Code wrote the subagent's result. Missing means not yet.
    pub finished: bool,
}

fn read_meta(path: &Path) -> CrewMeta {
    let Some(v) = fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
    else {
        return CrewMeta::default();
    };
    let text = |key: &str| v[key].as_str().map(str::to_owned);
    CrewMeta {
        agent_type: text("agentType"),
        description: text("description"),
        model: text("model"),
        effort: text("effort"),
        finished: v["finished"].as_bool().unwrap_or(false),
    }
}

/// The subagent transcripts of a session, `<session>/subagents/agent-<id>.jsonl`,
/// as (id, path) in id order.
fn crew_transcripts(subagents: &Path) -> io::Result<Vec<(String, PathBuf)>> {
    let entries = match fs::read_dir(subagents) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut crew = Vec::new();
    for entry in entries {
        let path = entry?.path();
        let id = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix("agent-")?.strip_suffix(".jsonl"));
        if let Some(id) = id {
            crew.push((id.to_owned(), path.clone()));
        }
    }
    crew.sort();
    Ok(crew)
}

/// Reads one transcript incrementally by byte offset.
struct FileTail {
    path: PathBuf,
    offset: u64,
    parser: Parser,
}

impl FileTail {
    fn new(path: PathBuf, source: Source) -> Self {
        FileTail {
            path,
            offset: 0,
            parser: Parser::new(source),
        }
    }

    /// The lines completed since the last read, parsed. True when the file
    /// shrank, so the records start over from its first line.
    fn read(&mut self) -> io::Result<(bool, Vec<Record>)> {
        let mut file = File::open(&self.path)?;
        let len = file.metadata()?.len();
        let shrank = len < self.offset;
        if shrank {
            self.offset = 0;
            self.parser = Parser::new(self.parser.source);
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut buf = Vec::new();
        file.take(len - self.offset).read_to_end(&mut buf)?;

        // A last line without its newline is still being written: leave it
        // for the next read.
        let complete = buf.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        self.offset += complete as u64;
        let records = buf[..complete]
            .split(|&b| b == b'\n')
            .filter_map(|line| std::str::from_utf8(line).ok())
            .flat_map(|line| self.parser.line(line))
            .collect();
        Ok((shrank, records))
    }

    /// `read` from the start of a subagent transcript that no longer
    /// changes, through a file in `cache` that holds its records for as long
    /// as the transcript keeps its length and modification time. A cache file
    /// that cannot be read or written is skipped.
    fn read_cached(&mut self, cache: &Path) -> io::Result<(bool, Vec<Record>)> {
        let meta = fs::metadata(&self.path)?;
        let (len, modified) = (meta.len(), meta.modified()?);
        let file = cache.join(format!("{}.json", slug(&self.path)));
        let hit = fs::read(&file)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Cached>(&bytes).ok())
            .filter(|c| c.version == CACHE_VERSION && c.len == len && c.modified == modified);
        if let Some(hit) = hit {
            self.offset = hit.offset;
            return Ok((false, hit.records));
        }

        let (shrank, records) = self.read()?;
        let cached = Cached {
            version: CACHE_VERSION,
            len,
            modified,
            offset: self.offset,
            records,
        };
        // Only a whole transcript that did not grow during the read.
        if cached.offset == len {
            let _ = store(cache, &file, &cached);
        }
        Ok((shrank, cached.records))
    }
}

/// Where pitwall keeps the parsed records of finished subagents:
/// `$XDG_CACHE_HOME/pitwall`, else `~/.cache/pitwall`.
pub fn cache_dir() -> Option<PathBuf> {
    let base = match std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from) {
        Some(dir) if dir.is_absolute() => dir,
        _ => PathBuf::from(std::env::var_os("HOME")?).join(".cache"),
    };
    Some(base.join("pitwall"))
}

/// The shape of the cached records. Raise it whenever `Record` changes, so
/// a file an older pitwall wrote is parsed again rather than misread. Files
/// from before the version existed lack the field and fail to parse.
const CACHE_VERSION: u32 = 5;

#[derive(Serialize, Deserialize)]
struct Cached {
    version: u32,
    len: u64,
    modified: std::time::SystemTime,
    offset: u64,
    records: Vec<Record>,
}

/// Writes through a temporary file, so a reader never sees half a file.
fn store(cache: &Path, file: &Path, cached: &Cached) -> io::Result<()> {
    fs::create_dir_all(cache)?;
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, serde_json::to_vec(cached)?)?;
    fs::rename(&tmp, file)
}

/// Follows the live session in a project folder: the newest transcript by
/// modification time and the transcripts of its subagents, each read
/// incrementally.
pub struct Tail {
    dir: PathBuf,
    session: Option<FileTail>,
    /// Keyed by agent id.
    crew: BTreeMap<String, FileTail>,
    /// See `cache_dir`. None reads every transcript in full.
    cache: Option<PathBuf>,
}

pub struct Poll {
    /// The records belong to a different session than the previous poll's,
    /// so state built from earlier records is stale.
    pub restarted: bool,
    pub records: Vec<Record>,
    /// Every subagent of the session, also those with no new records, since
    /// their meta can change on its own.
    pub crew: Vec<CrewPoll>,
}

pub struct CrewPoll {
    pub id: String,
    pub meta: CrewMeta,
    /// The transcript shrank: records from earlier polls are stale.
    pub restarted: bool,
    pub records: Vec<Record>,
}

impl Tail {
    pub fn new(dir: PathBuf) -> Self {
        Tail {
            dir,
            session: None,
            crew: BTreeMap::new(),
            cache: None,
        }
    }

    pub fn with_cache(mut self, cache: Option<PathBuf>) -> Self {
        self.cache = cache;
        self
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn session(&self) -> Option<&Path> {
        self.session.as_ref().map(|s| s.path.as_path())
    }

    pub fn poll(&mut self) -> io::Result<Poll> {
        let newest = newest_transcript(&self.dir)?;
        let mut restarted = false;
        if newest.as_deref() != self.session() {
            self.session = newest.map(|path| FileTail::new(path, Source::Session));
            restarted = true;
        }
        let Some(session) = &mut self.session else {
            return Ok(Poll {
                restarted,
                records: Vec::new(),
                crew: Vec::new(),
            });
        };
        let (shrank, records) = session.read()?;
        restarted |= shrank;
        if restarted {
            self.crew.clear();
        }

        let subagents = session.path.with_extension("").join("subagents");
        let mut crew = Vec::new();
        for (id, path) in crew_transcripts(&subagents)? {
            let meta = read_meta(&subagents.join(format!("agent-{id}.meta.json")));
            let tail = self
                .crew
                .entry(id.clone())
                .or_insert_with(|| FileTail::new(path, Source::Subagent));
            let read = match &self.cache {
                Some(cache) if meta.finished && tail.offset == 0 => tail.read_cached(cache),
                _ => tail.read(),
            };
            let (restarted, records) = match read {
                Ok(read) => read,
                // Listed, then removed before the read.
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            crew.push(CrewPoll {
                id,
                meta,
                restarted,
                records,
            });
        }
        Ok(Poll {
            restarted,
            records,
            crew,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pitwall-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn append(path: &Path, text: &str) {
        let mut f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }

    const PROMPT: &str = r#"{"type":"user","timestamp":"2026-01-01T10:00:00Z","origin":{"kind":"human"},"message":{"role":"user","content":"go"}}"#;
    const TITLE: &str = r#"{"type":"ai-title","aiTitle":"Build pitwall"}"#;

    #[test]
    fn slug_replaces_everything_outside_alnum_and_dash() {
        assert_eq!(slug(Path::new("/home/gio1612/.config")), "-home-gio1612--config");
        assert_eq!(
            slug(Path::new("/a/IA - Premier Integrator")),
            "-a-IA---Premier-Integrator"
        );
    }

    #[test]
    fn partial_last_line_waits_for_its_newline() {
        let dir = scratch_dir("partial");
        let file = dir.join("s.jsonl");
        let (head, tail) = TITLE.split_at(20);
        append(&file, &format!("{PROMPT}\n{head}"));

        let mut t = Tail::new(dir.clone());
        let first = t.poll().unwrap();
        assert!(first.restarted);
        assert_eq!(first.records, vec![Record::Lap { ts: "2026-01-01T10:00:00Z".parse().unwrap() }]);

        append(&file, &format!("{tail}\n"));
        let second = t.poll().unwrap();
        assert!(!second.restarted);
        assert_eq!(second.records, vec![Record::Title("Build pitwall".into())]);

        assert!(t.poll().unwrap().records.is_empty());
    }

    #[test]
    fn switches_to_a_newer_session_file() {
        let dir = scratch_dir("switch");
        append(&dir.join("old.jsonl"), &format!("{PROMPT}\n"));
        let mut t = Tail::new(dir.clone());
        assert_eq!(t.poll().unwrap().records.len(), 1);

        std::thread::sleep(std::time::Duration::from_millis(20));
        append(&dir.join("new.jsonl"), &format!("{TITLE}\n"));
        let poll = t.poll().unwrap();
        assert!(poll.restarted);
        assert_eq!(poll.records, vec![Record::Title("Build pitwall".into())]);
        assert_eq!(t.session(), Some(dir.join("new.jsonl").as_path()));
    }

    #[test]
    fn sidechain_lines_count_only_in_a_subagent_transcript() {
        let line = r#"{"type":"assistant","isSidechain":true,"timestamp":"2026-01-01T10:00:00Z","requestId":"r1","message":{"usage":{"output_tokens":7},"content":[]}}"#;
        assert!(Parser::new(Source::Session).line(line).is_empty());
        match Parser::new(Source::Subagent).line(line).as_slice() {
            [Record::Request { request_id, usage, .. }] => {
                assert_eq!((request_id.as_str(), usage.output), ("r1", 7));
            }
            other => panic!("expected one request, got {other:?}"),
        }
    }

    const SIDE_REQUEST: &str = r#"{"type":"assistant","isSidechain":true,"timestamp":"2026-01-01T10:00:01Z","requestId":"r1","message":{"usage":{"output_tokens":5},"content":[]}}"#;

    fn crew_ids(poll: &Poll) -> Vec<(&str, usize)> {
        poll.crew.iter().map(|c| (c.id.as_str(), c.records.len())).collect()
    }

    #[test]
    fn follows_subagent_transcripts_as_they_appear() {
        let dir = scratch_dir("crew");
        append(&dir.join("s1.jsonl"), &format!("{PROMPT}\n"));
        let subagents = dir.join("s1").join("subagents");
        let mut t = Tail::new(dir.clone());
        assert!(t.poll().unwrap().crew.is_empty());

        fs::create_dir_all(&subagents).unwrap();
        append(&subagents.join("agent-b2.jsonl"), &format!("{SIDE_REQUEST}\n"));
        append(&subagents.join("agent-b2.meta.json"), "{}");
        let poll = t.poll().unwrap();
        assert!(!poll.restarted);
        assert_eq!(crew_ids(&poll), [("b2", 1)]);

        // Each transcript is read on from where the last poll stopped.
        append(&subagents.join("agent-a1.jsonl"), &format!("{SIDE_REQUEST}\n{SIDE_REQUEST}\n"));
        append(&subagents.join("agent-b2.jsonl"), &format!("{SIDE_REQUEST}\n"));
        append(&subagents.join("notes.txt"), "not a transcript");
        let poll = t.poll().unwrap();
        assert_eq!(crew_ids(&poll), [("a1", 2), ("b2", 1)]);
        assert_eq!(crew_ids(&t.poll().unwrap()), [("a1", 0), ("b2", 0)]);
    }

    #[test]
    fn subagent_meta_tolerates_missing_and_partial_files() {
        let dir = scratch_dir("meta");
        append(&dir.join("s1.jsonl"), &format!("{PROMPT}\n"));
        let subagents = dir.join("s1").join("subagents");
        fs::create_dir_all(&subagents).unwrap();
        let metas = [
            ("full", r#"{"agentType":"pstack:poteto-agent","description":"Build it","model":"opus","effort":"xhigh","finished":true}"#),
            ("partial", r#"{"description":"Scan logs","model":42}"#),
            ("broken", r#"{"description":"#),
        ];
        for (id, meta) in metas {
            append(&subagents.join(format!("agent-{id}.meta.json")), meta);
        }
        for id in ["full", "partial", "broken", "none"] {
            append(&subagents.join(format!("agent-{id}.jsonl")), "");
        }

        let poll = Tail::new(dir).poll().unwrap();
        let meta: BTreeMap<_, _> = poll.crew.iter().map(|c| (c.id.as_str(), &c.meta)).collect();
        assert_eq!(
            *meta["full"],
            CrewMeta {
                agent_type: Some("pstack:poteto-agent".into()),
                description: Some("Build it".into()),
                model: Some("opus".into()),
                effort: Some("xhigh".into()),
                finished: true,
            }
        );
        assert_eq!(
            *meta["partial"],
            CrewMeta {
                description: Some("Scan logs".into()),
                ..CrewMeta::default()
            }
        );
        assert_eq!(*meta["broken"], CrewMeta::default());
        assert_eq!(*meta["none"], CrewMeta::default());
    }

    #[test]
    fn a_finished_subagent_is_read_through_the_cache() {
        let dir = scratch_dir("cache");
        let cache = dir.join("cache");
        let project = dir.join("project");
        let subagents = project.join("s1").join("subagents");
        fs::create_dir_all(&subagents).unwrap();
        append(&project.join("s1.jsonl"), &format!("{PROMPT}\n"));
        let request = |output: u8| {
            format!(r#"{{"type":"assistant","isSidechain":true,"timestamp":"2026-01-01T10:00:01Z","requestId":"r1","message":{{"usage":{{"output_tokens":{output}}},"content":[]}}}}"#)
        };
        let finished = subagents.join("agent-a1.jsonl");
        append(&finished, &format!("{}\n", request(5)));
        append(&subagents.join("agent-a1.meta.json"), r#"{"finished":true}"#);
        append(&subagents.join("agent-b2.jsonl"), &format!("{}\n", request(6)));

        let outputs = || -> Vec<u64> {
            let mut tail = Tail::new(project.clone()).with_cache(Some(cache.clone()));
            let poll = tail.poll().unwrap();
            poll.crew
                .iter()
                .map(|c| match c.records.as_slice() {
                    [Record::Request { usage, .. }] => usage.output,
                    other => panic!("expected one request, got {other:?}"),
                })
                .collect()
        };
        assert_eq!(outputs(), [5, 6]);
        // b2 has not finished, so only a1 is cached.
        assert_eq!(fs::read_dir(&cache).unwrap().count(), 1);

        // Same length and modification time: the cache answers.
        let modified = fs::metadata(&finished).unwrap().modified().unwrap();
        let set_modified = |t| File::options().write(true).open(&finished).unwrap().set_modified(t).unwrap();
        fs::write(&finished, format!("{}\n", request(7))).unwrap();
        set_modified(modified);
        assert_eq!(outputs(), [5, 6]);

        set_modified(modified + std::time::Duration::from_secs(1));
        assert_eq!(outputs(), [7, 6]);
    }

    #[test]
    fn a_typed_skill_pairs_with_a_body_that_arrives_in_a_later_poll() {
        let dir = scratch_dir("typed-split");
        let file = dir.join("s.jsonl");
        append(
            &file,
            concat!(
                r#"{"type":"user","uuid":"u1","timestamp":"2026-01-01T10:00:00Z","origin":{"kind":"human"},"message":{"content":"<command-message>pstack:bro</command-message>\n<command-name>/pstack:bro</command-name>"}}"#,
                "\n"
            ),
        );
        let mut t = Tail::new(dir.clone());
        let ts: Ts = "2026-01-01T10:00:00Z".parse().unwrap();
        assert_eq!(t.poll().unwrap().records, [Record::Lap { ts }]);

        append(
            &file,
            concat!(
                r#"{"type":"user","uuid":"u2","parentUuid":"u1","isMeta":true,"timestamp":"2026-01-01T10:00:00Z","message":{"content":[{"type":"text","text":"Base directory for this skill: /skills/bro\n\n# Bro"}]}}"#,
                "\n"
            ),
        );
        assert_eq!(
            t.poll().unwrap().records,
            [Record::SkillUse { name: "pstack:bro".into(), how: SkillStart::Typed, ts }]
        );
    }

    #[test]
    fn a_cache_file_from_an_older_pitwall_is_parsed_again() {
        let dir = scratch_dir("cache-version");
        let cache = dir.join("cache");
        let project = dir.join("project");
        let subagents = project.join("s1").join("subagents");
        fs::create_dir_all(&subagents).unwrap();
        append(&project.join("s1.jsonl"), &format!("{PROMPT}\n"));
        let transcript = subagents.join("agent-a1.jsonl");
        append(
            &transcript,
            concat!(
                r#"{"type":"assistant","isSidechain":true,"attributionSkill":"pdf","timestamp":"2026-01-01T10:00:01Z","requestId":"r1","message":{"usage":{"output_tokens":5},"content":[]}}"#,
                "\n"
            ),
        );
        append(&subagents.join("agent-a1.meta.json"), r#"{"finished":true}"#);

        // What older pitwalls wrote, each with a different output so a hit
        // would show: before skills, no version and no skill; before skill
        // reads, version 2.
        let meta = fs::metadata(&transcript).unwrap();
        let old = |version: Option<u32>| {
            let mut old = serde_json::json!({
                "len": meta.len(),
                "modified": meta.modified().unwrap(),
                "offset": meta.len(),
                "records": [{ "Request": {
                    "request_id": "r1", "ts": "2026-01-01T10:00:01Z", "model": null, "turn_ended": false,
                    "usage": { "input": 0, "output": 99, "cache_read": 0, "cache_write": 0, "thinking": 0 },
                } }],
            });
            if let Some(version) = version {
                old["version"] = version.into();
                old["records"][0]["Request"]["skill"] = "pdf".into();
            }
            old.to_string()
        };
        let read = || {
            let mut tail = Tail::new(project.clone()).with_cache(Some(cache.clone()));
            tail.poll().unwrap().crew.remove(0).records
        };
        fs::create_dir_all(&cache).unwrap();
        for version in [None, Some(2)] {
            fs::write(cache.join(format!("{}.json", slug(&transcript))), old(version)).unwrap();
            for _ in 0..2 {
                match read().as_slice() {
                    [Record::Request { usage, skill, .. }] => assert_eq!((usage.output, skill.as_deref()), (5, Some("pdf"))),
                    other => panic!("expected one request, got {other:?}"),
                }
            }
        }
    }

    #[test]
    fn a_new_session_drops_the_old_crew() {
        let dir = scratch_dir("crew-switch");
        append(&dir.join("old.jsonl"), &format!("{PROMPT}\n"));
        fs::create_dir_all(dir.join("old/subagents")).unwrap();
        append(&dir.join("old/subagents/agent-a1.jsonl"), &format!("{SIDE_REQUEST}\n"));
        let mut t = Tail::new(dir.clone());
        assert_eq!(crew_ids(&t.poll().unwrap()), [("a1", 1)]);

        std::thread::sleep(std::time::Duration::from_millis(20));
        append(&dir.join("new.jsonl"), &format!("{TITLE}\n"));
        let poll = t.poll().unwrap();
        assert!(poll.restarted);
        assert!(poll.crew.is_empty());
    }

    #[test]
    fn missing_project_folder_is_no_session() {
        let mut t = Tail::new(std::env::temp_dir().join("pitwall-does-not-exist"));
        let poll = t.poll().unwrap();
        assert!(poll.records.is_empty());
        assert_eq!(t.session(), None);
    }

    #[test]
    fn summaries_name_the_target() {
        let call = |name: &str, input: &str| {
            let line = format!(
                r#"{{"type":"assistant","timestamp":"2026-01-01T10:00:00Z","message":{{"content":[{{"type":"tool_use","id":"t","name":"{name}","input":{input}}}]}}}}"#
            );
            match Parser::new(Source::Session).line(&line).into_iter().next() {
                Some(Record::ToolCall { summary, .. }) => summary,
                other => panic!("expected a tool call, got {other:?}"),
            }
        };
        assert_eq!(call("Bash", r#"{"command":"ls -la\npwd","description":"List files"}"#), "List files");
        assert_eq!(call("Bash", r#"{"command":"ls -la\npwd"}"#), "ls -la");
        assert_eq!(call("Read", r#"{"file_path":"/a/b/main.rs"}"#), "main.rs");
        assert_eq!(call("Grep", r#"{"pattern":"fn main"}"#), "fn main");
        assert_eq!(call("Agent", r#"{"description":"Review diff"}"#), "Review diff");
        assert_eq!(call("Skill", r#"{"skill":"pdf"}"#), "pdf");
        assert_eq!(call("WebFetch", r#"{"url":"https://docs.rs:443/ratatui?x=1"}"#), "docs.rs");
        assert_eq!(call("TodoWrite", r#"{"todos":[]}"#), "");
    }

    #[test]
    fn a_file_in_a_skill_folder_names_its_skill() {
        let cases = [
            // The plugin cache, as Claude Code installs a plugin.
            ("/home/me/.claude/plugins/cache/cursor-plugins/pstack/0.15.48/skills/poteto-mode/SKILL.md", Some("pstack:poteto-mode")),
            ("/home/me/.claude/plugins/cache/econ-ignition/econ/1.2.0/skills/ignition-resources/SKILL.md", Some("econ:ignition-resources")),
            // Any file deep in the folder counts for the skill.
            ("/home/me/.claude/plugins/cache/cursor-plugins/pstack/0.15.48/skills/poteto-mode/playbooks/feature.md", Some("pstack:poteto-mode")),
            ("/home/me/.claude/plugins/cache/m/p/1.0/skills/pdf/references/forms/fields.md", Some("p:pdf")),
            // Marketplace checkouts: the folder above `skills` is the plugin,
            // except at the marketplace root, whose plugin name is not in the path.
            ("/home/me/.claude/plugins/marketplaces/cursor-plugins/pstack/skills/unslop/SKILL.md", Some("pstack:unslop")),
            ("/home/me/.claude/plugins/marketplaces/official/plugins/figma/skills/figma-use/SKILL.md", Some("figma:figma-use")),
            ("/home/me/.claude/plugins/marketplaces/obsidian-skills/skills/defuddle/SKILL.md", Some("defuddle")),
            // User and project skills have no plugin.
            ("/home/me/.claude/skills/technical-writing/SKILL.md", Some("technical-writing")),
            ("/home/me/Projects/app/.claude/skills/deploy/SKILL.md", Some("deploy")),
            ("/home/me/Projects/app/./.claude/skills/deploy/steps/run.md", Some("deploy")),
            // Not a skill: no known place above `skills`, no file below the
            // skill's folder, or no `skills` at all.
            ("/home/me/Projects/pitwall/skills/notes/a.md", None),
            ("/home/me/.claude/skills/technical-writing", None),
            ("/home/me/.claude/plugins/cache/m/p/1.0/skills", None),
            ("/home/me/Projects/pitwall/src/transcript.rs", None),
            ("/home/me/.claude/CLAUDE.md", None),
            ("", None),
        ];
        for (path, skill) in cases {
            assert_eq!(skill_of_path(path).as_deref(), skill, "{path}");
        }
    }

    #[test]
    fn reading_a_skill_file_starts_the_skill() {
        let read = |tool: &str, input: &str| {
            let line = format!(
                r#"{{"type":"assistant","timestamp":"2026-01-01T10:00:00Z","message":{{"content":[{{"type":"tool_use","id":"t","name":"{tool}","input":{input}}}]}}}}"#
            );
            Parser::new(Source::Subagent)
                .line(&line)
                .into_iter()
                .filter_map(|r| match r {
                    Record::SkillUse { name, how, .. } => Some((name, how)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let file = "/h/.claude/plugins/cache/cursor-plugins/pstack/0.15.48/skills/poteto-mode/worker.md";
        assert_eq!(
            read("Read", &format!(r#"{{"file_path":"{file}","limit":80}}"#)),
            [("pstack:poteto-mode".to_owned(), SkillStart::Read { file: file.to_owned() })]
        );
        assert_eq!(
            read("NotebookRead", r#"{"notebook_path":"/h/.claude/skills/charts/demo.ipynb"}"#),
            [("charts".to_owned(), SkillStart::Read { file: "/h/.claude/skills/charts/demo.ipynb".to_owned() })]
        );
        // Other files, and other tools on a skill file, start nothing.
        assert_eq!(read("Read", r#"{"file_path":"/repo/README.md"}"#), []);
        assert_eq!(read("Edit", &format!(r#"{{"file_path":"{file}"}}"#)), []);

        // A shell command counts each skill file it names by a literal path.
        let unslop = "/h/.claude/plugins/cache/cursor-plugins/pstack/0.15.48/skills/unslop/SKILL.md";
        assert_eq!(
            read("Bash", &format!(r#"{{"command":"cat {file} | head -80; sed -n 1,80p '{unslop}'"}}"#)),
            [
                ("pstack:poteto-mode".to_owned(), SkillStart::Read { file: file.to_owned() }),
                ("pstack:unslop".to_owned(), SkillStart::Read { file: unslop.to_owned() }),
            ]
        );
        // Paths built from variables, skill folders, and other files start nothing.
        assert_eq!(read("Bash", r#"{"command":"for s in a b; do cat $K/$s/SKILL.md; done"}"#), []);
        assert_eq!(read("Bash", r#"{"command":"ls /h/.claude/skills/charts/"}"#), []);
        assert_eq!(read("Bash", r#"{"command":"cat /repo/README.md"}"#), []);
    }
}
