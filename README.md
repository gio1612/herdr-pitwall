# Pitwall

Pitwall is a [herdr](https://herdr.dev) plugin that shows live telemetry for the Claude Code session in a project folder. It opens as a split pane to the right of the agent pane and looks like the timing screen on an F1 pit wall. The same screen also runs as a mod for the Herdr desktop app. See [Herdr app mod](#herdr-app-mod).

## What it shows

| Section | Shows |
| --- | --- |
| Header | Car state (`IDLE`, `THINKING`, or `TOOL <name>`), session title, model, laps (human prompts), and the session clock. |
| `FUEL` | Context fill of the latest request against the context limit. |
| `TYRES` | Cache hit rate: cache reads over all input-side tokens. The bar is green at 80% or more, yellow at 50% or more, red below. The compound chip follows tyre compounds: soft (S) at 80% or more, medium (M) at 50% or more, hard (H) below. |
| `TELEMETRY` | Output tokens per minute, and session totals for input, output, cache read, cache write, and thinking tokens. The totals cover the main session, called the car. With subagents, the crew's output stacks on the per-minute bars in a second colour, and a `CAR` / `CREW` / `TOTAL` line splits the output total. |
| `PIT CREW` | One row per subagent, in the order they started: a status light for running, done, or parked, its task, model and effort, output and cache-read tokens, tool calls, errors, and clock. The section shows only when the session has subagents. |
| `TIMING TOWER` | Tools ranked by calls, with errors and the last, average, and maximum duration. The last time is purple for the tool's best, green when it is no slower than average, and yellow when it is slower. `▶` marks a running tool. |
| `TEAM RADIO` | The last 50 tool calls, newest first, with their target, status (`RUN`, `OK`, `ERR`, or `DNF`), and duration. |

Pitwall reads the transcripts that Claude Code writes to `~/.claude/projects/<folder>/<session>.jsonl`. It follows the newest transcript in the folder and switches when a newer one appears. It counts each API request once, although Claude Code writes one line per content block.

Subagents write their own transcripts to `<session>/subagents/agent-<id>.jsonl`, with an `agent-<id>.meta.json` beside each that gives its task, model, effort, and whether it finished. Pitwall reads both and picks up new subagents while the session runs. It keeps the parsed records of each finished subagent in `$XDG_CACHE_HOME/pitwall`, or `~/.cache/pitwall`, until its transcript changes, so the app mod does not parse megabytes of finished work every 1.5 seconds. Deleting the folder is safe. Its crew numbers are sums over every request. Claude Code's own "subagent tokens" figure is about the subagent's final context size, so it is much smaller than Pitwall's sum.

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

## Herdr app mod

The `herdr-app-mod/` folder holds the screen as a mod for the Herdr desktop app (`herdr-app`). The mod only draws. Every 1.5 seconds it runs `pitwall snapshot --json` and shows what the binary prints.

The mod runs the binary at the path in the `PITWALL` constant at the top of `herdr-app-mod/main.js`. If the repository is not at `~/Projects/pitwall`, change that path first.

1. Build the binary:

	```sh
	cargo build --release
	```

2. Copy the mod into the app's mods folder:

	```sh
	cp -r herdr-app-mod ~/.config/herdr-app/mods/pitwall
	```

	A symlink works too: `ln -s "$PWD/herdr-app-mod" ~/.config/herdr-app/mods/pitwall`. Herdr then writes its `jsconfig.json` and `gpui-kit.d.ts` into `herdr-app-mod/`, and `.gitignore` keeps them out of git.

3. Check that the mod loads:

	```sh
	herdr-app check ~/.config/herdr-app/mods/pitwall
	```

4. Bind a key in the `global` section of `~/.config/herdr-app/keys.json`:

	```json
	"ctrl-shift-m": { "command": "pane.split", "args": { "direction": "right", "mod": "pitwall" } }
	```

Focus the pane that runs Claude Code and press the key. The mod pane watches the folder of the terminal that had focus when it opened. It keeps that folder when focus moves, also onto the mod pane itself.

To watch a fixed folder, give the pane a `cwd` prop: `"args": { "direction": "right", "mod": "pitwall", "props": { "cwd": "/path/to/project" } }`. Without the prop, a pane that restarts reads its folder again: after an app start, or after a change to the mod's files. It takes the focused terminal, or the agent terminal in the focused tab when a mod pane has focus.

`mod.json` sets `"place": "none"`, so Herdr does not add the mod to a layout on its own.

## Command line

| Command | Does |
| --- | --- |
| `pitwall [pane] [--cwd DIR]` | Runs the live screen. |
| `pitwall snapshot [--cwd DIR]` | Prints the same telemetry as plain text. |
| `pitwall snapshot [--cwd DIR] --json` | Prints the telemetry as one JSON object, which the Herdr app mod draws. `session` is `null` when the folder has no session. `crew`, `crew_totals`, and `crew_output_per_minute` describe the subagents, and `grand_totals` adds them to the main session. The other fields describe the main session only. |
| `pitwall open` | Opens the pane beside the focused herdr pane. The plugin action runs it. |

Without `--cwd`, pitwall uses `$PITWALL_CWD`, then the cwd of the focused herdr pane, then the current directory.
