<p align="center">
  <img src="herdr-app-mod/icons/mark.svg" width="96" height="96" alt="Pitwall mark: a prompt racing to a chequered flag">
</p>

<h1 align="center">Pitwall</h1>

<p align="center">
  Live telemetry for a Claude Code session, styled as the timing screen on an F1 pit wall.
</p>

<p align="center">
  <a href="https://github.com/gio1612/herdr-pitwall/actions/workflows/ci.yml"><img src="https://github.com/gio1612/herdr-pitwall/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
  <a href="https://herdr.dev/plugins"><img src="https://img.shields.io/badge/herdr-plugin-00c8dc" alt="herdr plugin"></a>
</p>

<p align="center">
  <img src="docs/screenshot-resume.png" width="400" alt="Pitwall with the gauges as bars">
  &nbsp;
  <img src="docs/screenshot-detailed.png" width="400" alt="Pitwall with the gauges as tiles">
</p>

Pitwall watches the Claude Code session in a project folder and shows how it runs while it runs: how full the context is, whether the prompt cache is warm, what the session costs, which tools it calls and how fast, what its subagents do, and which skills it spends its output on.

It runs in [Herdr](https://herdr.dev), beside the pane where the agent works: as a mod for the Herdr desktop app, or as a plugin pane in the herdr terminal app. Pitwall only reads the transcripts that Claude Code already writes. It sends nothing anywhere.

## What it shows

The agent is the car. Its subagents are the pit crew.

| Section | Shows |
| --- | --- |
| Header | The car's state (`THINKING`, `TOOL <name>`, `CREW AT WORK`, `PARKED`, `IDLE`), the session title, the model, laps (prompts you typed), the session clock, and the skill the car runs. |
| `DRIVER` | Your Claude plan's 5-hour and weekly usage limits, and when each resets. |
| `FUEL` | The context left. It turns yellow, orange, and red as the context passes 150k, 200k, and 500k tokens (`NEAR DUMB`, `DUMB ZONE`, `DEEP DUMB`), because a model gets worse as its context grows. |
| `TYRES` | The prompt cache hit rate, `WARM`, `COOL`, or `COLD`, and a countdown to the cache expiring. When an expiry would cost $1 or more to rewrite, it warns, then shows `BURNING`. |
| `TELEMETRY` | Output tokens per minute for the last hour, the session's estimated cost, and its token totals, split into car and crew. |
| `PIT CREW` | One row per subagent: its task, model, output, its own context, tool calls, errors, and clock. |
| `STRATEGY` | One row per skill: how it started (typed, called by the model, or read), its requests, and its share of the output. |
| `TIMING TOWER` | Tools ranked by calls, with errors and the last, average, and slowest time. The last time is purple for a tool's best. |
| `TEAM RADIO` | The latest tool calls, newest first, with their target, status, and time. |

[docs/screens.md](docs/screens.md) explains each section and how Pitwall reads the transcripts.

## Install

Pitwall is a Rust binary that reads the transcripts, plus a screen that draws what it prints. It runs on Linux and macOS and needs [Rust](https://rustup.rs) to build.

Install it as a herdr plugin. Herdr clones the repository and runs `cargo build --release`:

```sh
herdr plugin install gio1612/herdr-pitwall
```

To work on Pitwall itself, clone it to `~/Projects/pitwall` instead, build it, and run `herdr plugin link ~/Projects/pitwall`.

### herdr terminal app

Bind the plugin action in `~/.config/herdr/config.toml`:

```toml
[[keys.command]]
key = "prefix+t"
type = "plugin_action"
command = "pitwall.open"
description = "open pitwall"
```

Focus the pane where Claude Code runs and press the key. Press `q` or `Esc` in the Pitwall pane to close it.

### Herdr desktop app

The plugin's folder also holds the desktop app mod. herdr records that folder in `~/.config/herdr/plugins.json`.

1. Link the mod under the name `pitwall`:

	```sh
	PITWALL_ROOT=$(awk '/"plugin_id": *"pitwall"/{f=1} f&&/"plugin_root"/{gsub(/.*"plugin_root": *"|",?$/,""); print; exit}' ~/.config/herdr/plugins.json)
	ln -sfn "$PITWALL_ROOT/herdr-app-mod" ~/.config/herdr-app/mods/pitwall
	herdr-app check ~/.config/herdr-app/mods/pitwall
	```

	`herdr plugin update` moves the plugin to a new folder, so run these lines again after an update. From a clone, link `~/Projects/pitwall/herdr-app-mod` instead.

2. Bind a key in the `global` section of `~/.config/herdr-app/keys.json`:

	```json
	"ctrl-shift-m": { "command": "pane.split", "args": { "direction": "right", "mod": "pitwall", "props": { "fit": "third" } } }
	```

3. Focus the pane where Claude Code runs and press the key. Pitwall opens to its right, a third of the width.

The mod finds the binary in a clone at `~/Projects/pitwall`, in the herdr plugin's folder, in `~/.cargo/bin`, or on the `PATH`, so it needs no setting. [docs/herdr-app-mod.md](docs/herdr-app-mod.md) covers the layouts, the settings form, and the props a pane takes.

### Plan usage limits (optional)

Claude Code passes your plan's usage limits only to a status line command. To see them in `DRIVER`, make Pitwall your status line in `~/.claude/settings.json`:

```json
"statusLine": { "type": "command", "command": "/path/to/pitwall statusline" }
```

Use the binary's full path: `echo "$PITWALL_ROOT/target/release/pitwall"`, with `PITWALL_ROOT` set as in the mod's step 1, prints it. Update the path after `herdr plugin update`. It prints `5h 34% · 7d 61%` as the status line and saves the numbers for Pitwall. See [docs/configuration.md](docs/configuration.md#driver-statistics).

## Configure

The alarm thresholds are rules of thumb, so each one can be set: the context window, the three `FUEL` zones, and the cache rewrite cost that raises `BURNING`. Use the gear in the mod's header, or the command line:

```sh
pitwall settings set context_limit=200k dumb=150k
```

[docs/configuration.md](docs/configuration.md) lists every setting, its environment variable, and its default.

## Documentation

| Page | Covers |
| --- | --- |
| [docs/screens.md](docs/screens.md) | Each section in detail, how Pitwall reads Claude Code's transcripts, and how it finds skills. |
| [docs/herdr-app-mod.md](docs/herdr-app-mod.md) | The desktop app mod: panels, layouts, header states, the settings form, and pane props. |
| [docs/configuration.md](docs/configuration.md) | Alarm thresholds, the settings file, and the plan usage limits. |
| [docs/cli.md](docs/cli.md) | The `pitwall` commands and the `snapshot --json` format. |

## How it works

Claude Code writes each session to `~/.claude/projects/<folder>/<session>.jsonl`, and each subagent to a file beside it. Pitwall follows the newest session in the folder, counts each API request once, and keeps the parsed records of finished subagents in `~/.cache/pitwall`, so a refresh does not parse megabytes of finished work again.

The desktop app mod only draws. Every 1.5 seconds it runs `pitwall snapshot --json` and shows the answer. The terminal plugin runs the same telemetry as a full-screen pane.

The cost is an estimate at Anthropic's standard API rates, in `src/pricing.rs`. A Claude subscription does not bill per token, so read it as what the work would cost on the API.

## Development

```sh
cargo test             # parser, telemetry, and snapshot tests against tests/fixtures
cargo build --release  # the mod picks up the new binary on its next poll
```

Herdr reloads a mod when its files change, so with the symlink above an edit to `herdr-app-mod/main.js` shows at once. `herdr-app check herdr-app-mod` loads it once and reports errors.

## License

[MIT](LICENSE).

## Disclaimer

Pitwall is an independent project. It is not affiliated with or endorsed by Formula 1, the FIA, any racing team, or Anthropic. The racing words are a metaphor.
