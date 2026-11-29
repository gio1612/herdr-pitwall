# Pitwall

A pane beside your Claude Code session, styled as the timing screen on an F1 pit wall. The agent is the car and its subagents are the pit crew. It shows how full the context is (`FUEL`), whether the prompt cache is warm (`TYRES`), your plan's 5-hour and weekly limits (`DRIVER`), output per minute and the estimated cost (`TELEMETRY`), and every subagent, skill and tool call as it happens.

![Pitwall](preview.png)

## What you see

Top to bottom, on the theme's background and text colours, with a few fixed timing-screen accents: red `#e10600`, green `#00d664`, yellow `#ffd600`, papaya `#ff8700`, cyan `#00c8dc`, cold blue `#4096ff`, purple `#b266ff`.

- **Header.** The first row has a `PITWALL` badge (mark and bold italic name, 11px), then the car's state as a coloured icon with its name: green brain `THINKING`, yellow wrench `TOOL <name>`, papaya crew `CREW AT WORK ×n`, dim P sign `PARKED · <time> ago`, dim pause `IDLE`. At the right: a two-icon switch for the gauge layout, `LAP` with the count of prompts you typed, the session clock as `01:02:19` (12.5px bold), and a gear. The second row has the session title (13px semibold) and the model without its `claude-` prefix in cyan. A third row, shown only when it has something, has `▶` and the running skill, and in `RESUME` the plan limits.
- **Gauges**, in one of two layouts:
  - `DETAILED`: tiles two to a row (one row below 300 units wide). Under `DRIVER` are `SESSION` and `WEEK`, and under `CAR` are `FUEL` and `TYRES`. Each tile has an icon and label, an outlined chip, a large value (18px bold, in the gauge's colour), a bar and one dim line of detail, such as `328k · 172k to deep` or `cold in 59m`.
  - `RESUME`: `FUEL` and `TYRES` as single bars, each with its chip, value and detail at the right.
- **`FUEL`** is green, then yellow `NEAR DUMB` past 150k tokens, papaya `DUMB ZONE` past 200k, and red `DEEP DUMB` past 500k. The bar has a tick where each zone starts. **`TYRES`** is the cache hit rate: green `WARM`, yellow `COOL` or blue `COLD`. When a cache expiry would cost $1 or more to rewrite, its chip becomes a solid red `BURNING`.
- **`TELEMETRY`**: a bar chart of output tokens per minute over the last 60 minutes, cyan for the car and papaya for the crew, with the peak at the right of the title. Under it, `COST`, `OUTPUT`, `C.READ`, `C.WRITE` and `THINK`, then `CAR OUT`, `CREW OUT` and `TOTAL OUT`.
- **Upper panel**, with tabs `PIT CREW` (one row per subagent: task, model, output, context, tools, errors and clock, newest first) and `STRATEGY` (one row per skill: how it started, requests, output and a share bar). It is as tall as 5 rows, and it is hidden when the session has neither subagents nor skills.
- **Lower panel**, with tabs `TIMING TOWER` (tools by calls, with the last, average and slowest time, and purple for a tool's best) and `TEAM RADIO` (the latest tool calls, newest first, with time, tool, target, `RUN`/`OK`/`ERR` and duration). It fills the rest of the pane.

A tab title is bold italic with its row count. A bright bar marks the tab that shows, and a dim title is a tab you can click.

## How it behaves

- Every 1.5 s the pane runs `pitwall snapshot --cwd <folder> --json` and redraws only when the answer changed.
- It watches the folder of the terminal that had focus when it opened, and keeps that folder when focus moves.
- Agent status shows in the header: a live state (`THINKING`, `TOOL`, `CREW AT WORK`) pulses. `IDLE` means the car is waiting for you, and after 15 minutes idle it becomes `PARKED · <time> ago`. Before the first answer it shows a dim `CONNECTING`. When the binary is missing or fails, it shows a red `NO SIGNAL` with the error and the commands that build it.
- A click on a tab title switches its panel. A click on the dim layout icon switches between `RESUME` and `DETAILED`. Each pane remembers both picks in `localStorage`.
- The gear opens `ALARM SETTINGS` in place of the telemetry, with fields for the context window, the three `FUEL` thresholds and the `BURNING` cost, plus a live preview of the fuel zones. `SAVE` or Enter runs `pitwall settings set`. `BACK` with unsaved edits first turns into `DISCARD`.
- Hovering gives the full text: the folder on the title, the car and crew split on `COST`, and the exact reset times on the limits.
- A pane narrower than 360 units shows only the state icon, and a narrow pane drops the tab counts and takes the chips' short text (`~DUMB`, `DUMB`, `DEEP`).

## Built from

- One mod, `mods/pitwall/main.js`, with `mod.json` `{ "place": "none", "title": "Pitwall" }`, so it opens only from a key binding such as:
  `"ctrl-shift-m": { "command": "pane.split", "args": { "direction": "right", "mod": "pitwall", "props": { "fit": "third" } } }`
- Props: `cwd` (the folder to watch), `fit: "third"` (narrows a fresh right split to a third of the width, once), `gauges` (`resume` or `detailed`), `upper` (`crew` or `strategy`), `lower` (`tower` or `radio`) and `settings: true`.
- It imports `gpui-kit` (`View`, `div`, `image`, `svg`), `gpui-base` (`v_flex`, `h_flex`, `Scrollbar`, `InputState`, `Input`) and, from `herdr`, `exec`, `focused`, `panes`, `spaces`, `run("pane.resize", …)`, `props`, `settings`, `theme`, `home` and `checking`.
- **Programs run:** `/bin/sh` once, to find the `pitwall` binary, then `pitwall snapshot --json` and `pitwall settings`. The binary is the Rust crate in this repository. It reads Claude Code's transcripts under `~/.claude/projects/` and does all the counting, so the mod only draws. It searches `~/Projects/pitwall/target/release/pitwall`, then the herdr plugin's `plugin_root` from `~/.config/herdr/plugins.json`, then `~/.cargo/bin/pitwall`, then the `PATH`.
- **Art:** Lucide-style stroke icons in `icons/*.svg`, drawn in the text colour.

## Watch out

- The mod is nothing without the binary. Install it with `herdr plugin install gio1612/herdr-pitwall` (which runs `cargo build --release`) or build a clone.
- The folder must be named `pitwall`, because `svg()` reads icons from `mods/pitwall/icons` relative to the app's folder.
- `herdr-app check` runs `init()` for real, so under `checking` the mod draws the waiting screen and runs no programs.
- `localStorage` can throw, so every read and write is guarded.
- `fit` acts once per pane id. It must never undo a border you dragged later, even after an app restart.
- The cost is an estimate at Anthropic's API rates. A subscription is not billed per token.
- Plan limits appear only when `pitwall statusline` is Claude Code's status line command. Otherwise `DRIVER` is empty.

## Done when

- `herdr-app check ~/.config/herdr-app/mods/pitwall` loads with no errors.
- With a Claude Code session running in the focused terminal, the key opens Pitwall at a third of the width, and the header shows its title, model and a ticking clock.
- `FUEL` changes colour as the context passes each threshold, and `TYRES` counts down to the cache expiring.
- Starting a subagent adds a `PIT CREW` row and turns the header papaya `CREW AT WORK`.
- Each tool call appears at the top of `TEAM RADIO` as `RUN`, then `OK` or `ERR` with its time.
- Saving a new `dumb` value in the settings form moves the `FUEL` zone tick on the next poll.
- With the binary removed from every search location, the pane shows `NO SIGNAL` and the build commands.
