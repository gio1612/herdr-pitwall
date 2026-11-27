# Pitwall

Pitwall is a [herdr](https://herdr.dev) plugin that shows live telemetry for the Claude Code session in a project folder. It opens as a split pane to the right of the agent pane and looks like the timing screen on an F1 pit wall.

## What it shows

| Section | Shows |
| --- | --- |
| Header | Car state (`IDLE`, `THINKING`, or `TOOL <name>`), session title, model, laps (human prompts), and the session clock. |
| `FUEL` | Context fill of the latest request against the context limit. |
| `TYRES` | Cache hit rate: cache reads over all input-side tokens. The colour follows tyre compounds: soft (red) at 80% or more, medium (yellow) at 50% or more, hard (white) below. |
| `TELEMETRY` | Output tokens per minute, and session totals for input, output, cache read, cache write, and thinking tokens. |
| `TIMING TOWER` | Tools ranked by calls, with errors and the last, average, and maximum duration. The last time is purple for the tool's best, green when it is no slower than average, and yellow when it is slower. `▶` marks a running tool. |
| `TEAM RADIO` | The last 50 tool calls, newest first, with their target, status (`RUN`, `OK`, `ERR`, or `DNF`), and duration. |

Pitwall reads the transcripts that Claude Code writes to `~/.claude/projects/<folder>/<session>.jsonl`. It follows the newest transcript in the folder and switches when a newer one appears. It counts each API request once, although Claude Code writes one line per content block. Subagent work is not included.

The transcript does not record the model's context window. Pitwall assumes 200,000 tokens. Set `PITWALL_CONTEXT_LIMIT` to change it, for example to `1000000` for a 1M-context model.

## Install

Pitwall needs `cargo` to build.

1. Build the binary:

	```sh
	cargo build --release
	```

2. Link the plugin:

	```sh
	herdr plugin link /path/to/pitwall
	```

3. Bind a free key to the action in `~/.config/herdr/config.toml`:

	```toml
	[[keys.command]]
	key = "prefix+t"
	type = "plugin_action"
	command = "pitwall.open"
	description = "open pitwall"
	```

Focus the pane that runs Claude Code and press the key. Press `q` or `Esc` in the pitwall pane to close it.

## Command line

| Command | Does |
| --- | --- |
| `pitwall [pane] [--cwd DIR]` | Runs the live screen. |
| `pitwall snapshot [--cwd DIR]` | Prints the same telemetry as plain text. |
| `pitwall open` | Opens the pane beside the focused herdr pane. The plugin action runs it. |

Without `--cwd`, pitwall uses `$PITWALL_CWD`, then the cwd of the focused herdr pane, then the current directory.
