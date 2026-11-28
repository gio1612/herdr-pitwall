# What Pitwall shows

Pitwall uses a racing metaphor. The Claude Code session is the car, its subagents are the pit crew, and you are the driver. This page explains each section, then how Pitwall reads the transcripts that Claude Code writes.

The desktop app mod and the terminal plugin show the same telemetry. Where they differ, the section says so. [herdr-app-mod.md](herdr-app-mod.md) covers what only the mod has.

## Sections

| Section | Shows |
| --- | --- |
| Header | Car state (`IDLE`, `THINKING`, or `TOOL <name>`), session title, model, laps (human prompts), and the session clock. While the car runs, `▶` names the skill of its latest request when the line has room. |
| `FUEL` | Context left before the context limit, so a fresh session starts on a full tank and the bar drains as the context of the latest request fills. The percent is the context left. The colour and an alarm chip follow the tokens in the context, whatever the limit, because a model gets worse as its context grows, not as its window fills: green below 150k, yellow with `NEAR DUMB` from 150k, orange with `DUMB ZONE` from 200k, and red with a blinking `DEEP DUMB` from 500k. The detail after the percent is the distance to the next zone, as `8k to dumb`, and past `DEEP DUMB` the context used. The bar has a tick where each zone starts. The thresholds are rules of thumb, so each can be set. See [configuration.md](configuration.md#alarm-thresholds). |
| `TYRES` | Cache hit rate: cache reads over all input-side tokens. The bar, the percent, and a chip show the tyre temperature, with the colours of a tyre temperature display: `WARM` in green at 80% or more, `COOL` in yellow at 50% or more, and `COLD` in blue below 50%. The tyres are also `COLD` once the prompt cache has expired since the latest request. While the tyres are warm or cool, a countdown such as `cold in 42m` shows when the cache expires, in whole minutes rounded down and in seconds in the last minute. |
| `TELEMETRY` | Output tokens per minute for the last hour, and session totals of output, cache read, cache write, and thinking tokens. The totals cover the car. With subagents, the crew's output stacks on the per-minute bars in a second colour, and a `CAR` / `CREW` / `TOTAL` line splits the output total. The first cell is `COST`, in place of the input tokens that caching keeps near zero. |
| `PIT CREW` | One row per subagent: a status light for running, done, or parked, its task, model and effort, output tokens, its own context under `CTX`, cache-read tokens, tool calls, errors, and clock. Each subagent has its own context window, so `CTX` takes the colour of that agent's `FUEL` zone. The section shows only when the session has subagents. |
| `STRATEGY` | One row per skill, most output first: the skill with its plugin as a dim tag, how it started, its requests, its output tokens, and its share of all output. A skill starts when the human types it (`typed`), the model calls it (`model`, with `✗` for failed calls), or an agent reads its files (`read`). A narrow pane names only the kinds that started the skill. The share bar splits into car and crew. `▶` marks the skill of the car's latest request while the car runs. The section shows only when a skill ran. |
| `TIMING TOWER` | Tools ranked by calls, with errors and the last, average, and maximum duration. The last time is purple for the tool's best, green when it is no slower than average, and yellow when it is slower. `▶` marks a running tool. |
| `TEAM RADIO` | The latest tool calls, newest first (50 in the terminal plugin, 30 in the app mod), with their target, status (`RUN`, `OK`, `ERR`, or `DNF`), and duration. |
| `DRIVER` | The Claude plan's 5-hour and weekly usage limits. See [configuration.md](configuration.md#driver-statistics). |

## The cache alarm

The cache lives 5 minutes or 1 hour from the start of each request. Pitwall takes the lifetime from the latest request that wrote cache, from the `ephemeral_5m_input_tokens` and `ephemeral_1h_input_tokens` fields of its usage, and assumes 5 minutes before any request writes cache. A request starts at the prompt or tool result it answers, because Claude Code writes a response's lines only as its blocks finish.

The cache alarm prices what an expiry costs. Once the cache expires, the next request writes the whole context to the cache again, at 1.25 times the model's input price for a 5-minute cache and 2 times for a 1-hour one. When that rewrite costs $1 or more, the countdown turns red with the price in its last 5 minutes, as in `$4.80 in 3m`. After the expiry, a blinking `BURNING` chip replaces `COLD`, with `rewrite $4.80`. The prices are Anthropic's standard first-party rates in `src/pricing.rs`, without fast mode. A model missing from that table raises no cache alarm.

## The cost

`COST` is what the car and crew spent at Anthropic's standard first-party rates in `src/pricing.rs`, without fast mode: each request's input, output, cache reads, and cache writes at its model's prices, and a cache write at 1.25 or 2 times the input price for its cache lifetime. Output costs 5 times the input price, and a cache read a tenth of it, except where `src/pricing.rs` lists the model's own cache read price. Requests of a model missing from the table cost nothing.

A Claude subscription does not bill per token, so read `COST` as what the same work would cost on the API.

## Transcripts

Pitwall reads the transcripts that Claude Code writes to `~/.claude/projects/<folder>/<session>.jsonl`. It follows the newest transcript in the folder and switches when a newer one appears. It counts each API request once, although Claude Code writes one line per content block.

Subagents write their own transcripts to `<session>/subagents/agent-<id>.jsonl`, with an `agent-<id>.meta.json` beside each that gives its task, model, effort, and whether it finished. Pitwall reads both and picks up new subagents while the session runs. It keeps the parsed records of each finished subagent in `$XDG_CACHE_HOME/pitwall`, or `~/.cache/pitwall`, until its transcript changes, so the app mod does not parse megabytes of finished work every 1.5 seconds. A cache file from an older Pitwall version is parsed again. Deleting the folder is safe.

The crew numbers are sums over every request. Claude Code's own "subagent tokens" figure is about the subagent's final context size, so it is much smaller than Pitwall's sum.

## Skills

Pitwall finds skills in four kinds of transcript lines:

- A typed skill. The human types a slash command, such as `/pstack:poteto-mode`. Claude Code writes the command line, then a skill body line that starts with `Base directory for this skill:` and names the command line in `parentUuid`. Built-in commands, such as `/model` and `/init`, get no skill body and do not count.
- A model call. The model calls the `Skill` tool with the skill name in `input.skill`. A tool result with `is_error` counts as a failed call.
- A read. The model calls the `Read` tool, or `NotebookRead`, on a file in a skill's folder. Some subagents load skills this way, because the `Skill` tool refuses some plugin skills.
- A credited request. Claude Code writes the skill that a request runs under in `attributionSkill` on each assistant line. Pitwall adds each request's tokens to that skill once, from the main session and from subagents, and keeps the subagents' part as crew output. A request without `attributionSkill` belongs to no skill.

Pitwall names the skill of a read from the file's path, the way Claude Code names the skill, so that a read, a typed command, and a credited request of one skill share one row. The first `skills/<skill>` folder that matches a row decides:

| Path | Skill |
| --- | --- |
| `…/plugins/cache/<marketplace>/<plugin>/<version>/skills/<skill>/…` | `<plugin>:<skill>` |
| `…/plugins/marketplaces/<marketplace>/skills/<skill>/…` | `<skill>`. The path does not give the plugin's name. |
| `…/plugins/…/<plugin>/skills/<skill>/…` | `<plugin>:<skill>` |
| `…/.claude/skills/<skill>/…`, a user or project skill | `<skill>` |

Every file in the folder counts for the skill: `SKILL.md`, and also files such as `worker.md` or `playbooks/feature.md`. Each file counts once per transcript, so a second read of a file in the same transcript adds nothing. A read counts when the model makes the call, also when the call fails. A `Bash` command counts too when it names a skill's `.md` file by a literal absolute path, as in `cat /…/skills/unslop/SKILL.md | head -80`. A path built from a variable or a glob (`cat $K/$s/SKILL.md`) only resolves in the shell, so it does not count.
