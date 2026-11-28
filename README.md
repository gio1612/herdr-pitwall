# Pitwall

Pitwall is a [herdr](https://herdr.dev) plugin that shows live telemetry for the Claude Code session in a project folder. It opens as a split pane to the right of the agent pane and looks like the timing screen on an F1 pit wall. The same screen also runs as a mod for the Herdr desktop app. See [Herdr app mod](#herdr-app-mod).

## What it shows

| Section | Shows |
| --- | --- |
| Header | Car state (`IDLE`, `THINKING`, or `TOOL <name>`), session title, model, laps (human prompts), and the session clock. While the car runs, `▶` names the skill of its latest request when the line has room. |
| `FUEL` | Context left before the context limit, so a fresh session starts on a full tank and the bar drains as the context of the latest request fills. The percent is the context left, and the tokens are the context used over the limit. The colour and an alarm chip follow the tokens in the context, whatever the limit, because a model gets worse as its context grows, not as its window fills: green below 150k, yellow with `NEAR DUMB` from 150k, orange with `DUMB ZONE` from 200k, and red with a blinking `DEEP DUMB` from 500k. A narrow app mod pane shortens the chip to `~DUMB`, `DUMB`, or `DEEP`. The thresholds are rules of thumb, so each can be set. See [Alarm thresholds](#alarm-thresholds). |
| `TYRES` | Cache hit rate: cache reads over all input-side tokens. The bar, the percent, and a chip show the tyre temperature, with the colours of a tyre temperature display: `WARM` in green at 80% or more, `COOL` in yellow at 50% or more, and `COLD` in blue below 50%. The tyres are also `COLD` once the prompt cache has expired since the latest request. The cache lives 5 minutes or 1 hour from the start of each request. Pitwall takes the lifetime from the latest request that wrote cache, from the `ephemeral_5m_input_tokens` and `ephemeral_1h_input_tokens` fields of its usage, and assumes 5 minutes before any request writes cache. A request starts at the prompt or tool result it answers, because Claude Code writes a response's lines only as its blocks finish. While the tyres are warm or cool, a countdown such as `cold in 42m` shows when the cache expires, in whole minutes rounded down and in seconds in the last minute. A narrow app mod pane leaves it out.<br><br>The cache alarm prices what an expiry costs. Once the cache expires, the next request writes the whole context to the cache again, at 1.25 times the model's input price for a 5-minute cache and 2 times for a 1-hour one. When that rewrite costs $1 or more, the countdown turns red with the price in its last 5 minutes, as in `$4.80 in 3m`. After the expiry, a blinking `BURNING` chip replaces `COLD`, with `rewrite $4.80`. The prices are Anthropic's standard first-party rates in `src/pricing.rs`, without fast mode. A model missing from that table raises no cache alarm. |
| `TELEMETRY` | Output tokens per minute, and session totals for input, output, cache read, cache write, and thinking tokens. The totals cover the main session, called the car. With subagents, the crew's output stacks on the per-minute bars in a second colour, and a `CAR` / `CREW` / `TOTAL` line splits the output total. |
| `PIT CREW` | One row per subagent, in the order they started: a status light for running, done, or parked, its task, model and effort, output tokens, its own context under `CTX`, cache-read tokens, tool calls, errors, and clock. Each subagent has its own context window, so `CTX` takes the colour of that agent's `FUEL` zone. The section shows only when the session has subagents. |
| `STRATEGY` | One row per skill, most output first: the skill with its plugin as a dim tag, how it started, its requests, its output tokens, and its share of all output. A skill starts when the human types it (`typed`), the model calls it (`model`, with `✗` for failed calls), or an agent reads its files (`read`). A narrow pane names only the kinds that started the skill. The share bar splits into car and crew. `▶` marks the skill of the car's latest request while the car runs. The section shows only when a skill ran. |
| `TIMING TOWER` | Tools ranked by calls, with errors and the last, average, and maximum duration. The last time is purple for the tool's best, green when it is no slower than average, and yellow when it is slower. `▶` marks a running tool. |
| `TEAM RADIO` | The last 50 tool calls, newest first, with their target, status (`RUN`, `OK`, `ERR`, or `DNF`), and duration. |

Pitwall reads the transcripts that Claude Code writes to `~/.claude/projects/<folder>/<session>.jsonl`. It follows the newest transcript in the folder and switches when a newer one appears. It counts each API request once, although Claude Code writes one line per content block.

Subagents write their own transcripts to `<session>/subagents/agent-<id>.jsonl`, with an `agent-<id>.meta.json` beside each that gives its task, model, effort, and whether it finished. Pitwall reads both and picks up new subagents while the session runs. It keeps the parsed records of each finished subagent in `$XDG_CACHE_HOME/pitwall`, or `~/.cache/pitwall`, until its transcript changes, so the app mod does not parse megabytes of finished work every 1.5 seconds. A cache file from an older pitwall version is parsed again. Deleting the folder is safe. Its crew numbers are sums over every request. Claude Code's own "subagent tokens" figure is about the subagent's final context size, so it is much smaller than Pitwall's sum.

Pitwall finds skills in four kinds of transcript lines:

- A typed skill. The human types a slash command, such as `/pstack:poteto-mode`. Claude Code writes the command line, then a skill body line that starts with `Base directory for this skill:` and names the command line in `parentUuid`. Built-in commands, such as `/model` and `/init`, get no skill body and do not count.
- A model call. The model calls the `Skill` tool with the skill name in `input.skill`. A tool result with `is_error` counts as a failed call.
- A read. The model calls the `Read` tool, or `NotebookRead`, on a file in a skill's folder. Subagents that follow pstack load skills this way, because the `Skill` tool refuses most pstack skills.
- A credited request. Claude Code writes the skill that a request runs under in `attributionSkill` on each assistant line. Pitwall adds each request's tokens to that skill once, from the main session and from subagents, and keeps the subagents' part as crew output. A request without `attributionSkill` belongs to no skill.

Pitwall names the skill of a read from the file's path, the way Claude Code names the skill, so that a read, a typed command, and a credited request of one skill share one row. The first `skills/<skill>` folder that matches a row decides:

| Path | Skill |
| --- | --- |
| `…/plugins/cache/<marketplace>/<plugin>/<version>/skills/<skill>/…` | `<plugin>:<skill>` |
| `…/plugins/marketplaces/<marketplace>/skills/<skill>/…` | `<skill>`. The path does not give the plugin's name. |
| `…/plugins/…/<plugin>/skills/<skill>/…` | `<plugin>:<skill>` |
| `…/.claude/skills/<skill>/…`, a user or project skill | `<skill>` |

Every file in the folder counts for the skill: `SKILL.md`, and also files such as `worker.md` or `playbooks/feature.md`. Each file counts once per transcript, so a second read of a file in the same transcript adds nothing. A read counts when the model makes the call, also when the call fails. A `Bash` command counts too when it names a skill's `.md` file by a literal absolute path, as in `cat /…/skills/unslop/SKILL.md | head -80`. A path built from a variable or a glob (`cat $K/$s/SKILL.md`) only resolves in the shell, so it does not count.

### Alarm thresholds

The transcript does not record the model's context window, and no study fixes where the dumb zone starts. Each threshold has a default. The settings file `~/.config/pitwall/settings.json` (`$XDG_CONFIG_HOME/pitwall/` when set) changes it, and an environment variable overrides the file. The fuel thresholds must not decrease.

Change them in the app mod's settings form (the gear in the header, see [Herdr app mod](#herdr-app-mod)) or with `pitwall settings set KEY=VALUE`. Token values take `k` and `M`, as in `150k` or `1M`. The file keeps only the values that differ from their default, so it disappears when every value is the default.

| Key | Variable | Default | Sets |
| --- | --- | --- | --- |
| `context_limit` | `PITWALL_CONTEXT_LIMIT` | `1M` | The context window that `FUEL` drains from, for example `200k` for a 200k-context model. |
| `near_dumb` | `PITWALL_NEAR_DUMB` | `150k` | Tokens where `FUEL` turns yellow with `NEAR DUMB`. |
| `dumb` | `PITWALL_DUMB` | `200k` | Tokens where `FUEL` turns orange with `DUMB ZONE`. |
| `deep_dumb` | `PITWALL_DEEP_DUMB` | `500k` | Tokens where `FUEL` turns red with `DEEP DUMB`. |
| `burn_usd` | `PITWALL_BURN_USD` | `1` | Dollars a cache rewrite must cost to raise the cache alarm. |

### Driver statistics

The `SESSION` and `WEEK` rows show the Claude plan's usage limits: the share of the 5-hour session window and of the 7-day weekly window used, and when each resets. `SESSION` also counts down to its reset. The colour and an alarm chip follow the share used, in `FUEL`'s colours: green below 50%, yellow with `HALF USED` from 50%, orange with `RUNNING LOW` from 75%, and red with a blinking `LIMIT NEAR` from 90%. The limits belong to the account, so every pane shows the same numbers.

Claude Code hands the limits only to a status line command. `pitwall statusline` reads them from its input (`rate_limits.five_hour` and `rate_limits.seven_day`), saves them to `$XDG_CACHE_HOME/pitwall/driver.json` or `~/.cache/pitwall/driver.json`, and prints `5h 34% · 7d 61%` as the status line. Set it in `~/.claude/settings.json`:

```json
"statusLine": { "type": "command", "command": "/path/to/pitwall/target/release/pitwall statusline" }
```

Without the file, the rows do not show. Claude Code sends the limits only for a Claude subscription, after the first response of a session. The numbers change only when a Claude Code session gets a response, so use on claude.ai or in another app shows up with the next one. Claude Code stops sending a window once its reset time passes, until a response brings the new one. `pitwall statusline` keeps the last window it saved, so the row stays with an empty bar, 0%, and `reset`. A window Pitwall has never seen also keeps its row, with an empty bar and `no data`.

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

The mod puts the four lists in two tabbed panels under `TELEMETRY`. The upper panel holds `PIT CREW` and `STRATEGY`. The lower panel holds `TIMING TOWER` and `TEAM RADIO`. Click a title in a panel's header to show that list. A bright bar marks the list that shows. The mod keeps red for alarms and errors, so the brand, the selected tab and the buttons are neutral. Each title except `TEAM RADIO` has its row count, and a narrow pane drops the counts. Each mod copy remembers its picks in `localStorage`, and a new copy starts on `PIT CREW` and `TEAM RADIO`.

A title shows only when its list has rows, and `TEAM RADIO` always shows. Without subagents and skills, the upper panel is gone. With both tabs, the upper panel is always as tall as 5 crew rows, whichever tab shows and however many rows it has, so a switch does not move the lower panel. With one tab, it fits that tab's rows, up to the same height. Either way it only shrinks further when the pane is too short to hold it. The lower panel takes the rest of the pane. Each table scrolls inside its panel and shows its own scrollbar when it has more rows than fit. `PIT CREW` lists the newest subagent first, so the running ones are at the top.

The mod runs the binary at the path in the `PITWALL` constant at the top of `herdr-app-mod/main.js`. If the repository is not at `~/Projects/pitwall`, change that path first. The section icons are SVG files in `herdr-app-mod/icons/`, which the mod loads from `mods/pitwall/icons` in the app's folder, so install the mod under the name `pitwall`.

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
	"ctrl-shift-m": { "command": "pane.split", "args": { "direction": "right", "mod": "pitwall", "props": { "fit": "third" } } }
	```

Focus the pane that runs Claude Code and press the key. A split gives each side half the width. With the `fit` prop set to `third`, the new pane moves its left border to leave itself a third of the width the two share. It does this once per pane, so it never undoes a border you dragged later, also not after an app start. The prop is for a right split only. Leave it out to keep the half. The mod pane watches the folder of the terminal that had focus when it opened. It keeps that folder when focus moves, also onto the mod pane itself.

To watch a fixed folder, give the pane a `cwd` prop: `"args": { "direction": "right", "mod": "pitwall", "props": { "cwd": "/path/to/project" } }`. Without the prop, a pane that restarts reads its folder again: after an app start, or after a change to the mod's files. It takes the focused terminal, or the agent terminal in the focused tab when a mod pane has focus.

The gauges have two layouts. A switch in the header's first row shows them as two icons, bars for `RESUME` and a grid for `DETAILED`, with the name in each one's tooltip. The bright icon is the layout shown, and a click on the dim one changes it.

| Layout | Shows |
| --- | --- |
| `RESUME` | `FUEL` and `TYRES` as bars, each with its chip, value and detail at the right. The driver's limits go on the header's last line as `5H 8% · 4h22m  7D 11% · Fri`: the share used, and the time to the session's reset or the day of the week's. Hover for the full reset time. |
| `DETAILED` | Every gauge as a tile with a large value, a bar, its chip, and one line of detail: `SESSION` and `WEEK` under `DRIVER`, `FUEL` and `TYRES` under `CAR`. Two tiles share a row, and a pane narrower than 300 units shows one. Two tiles in a pane narrower than 440 units take the chips' short text. |

In the mod, `FUEL`'s detail is the distance to the next zone, as `8k to dumb`, because that is the number to act on. Past `DEEP DUMB` it is the context used. The bar has a tick where each zone starts: a gap in the fill, or the zone's colour on the empty track. The chips are outlines in their colour, so a chip never reads as the end of a bar of the same colour. A red chip is solid and blinks.

`TELEMETRY` shows `COST` in place of the input tokens, which caching keeps near zero. It is what the car and crew spent at Anthropic's standard first-party rates in `src/pricing.rs`, without fast mode: each request's input, output, cache reads, and cache writes at its model's prices, a write at 1.25 or 2 times the input price for its cache lifetime. Output costs 5 times the input price, and a cache read a tenth of it, except where `src/pricing.rs` lists the model's own cache read price. Requests of a model missing from the table cost nothing. Hover for the car and crew split. `pitwall snapshot --json` gives the two as `cost_usd` and `crew_cost_usd`, and the zone thresholds in `context`. A skill without output dims in `STRATEGY`.

A new pane starts on `RESUME` and then remembers the last pick, the same way it remembers the tabs.

The header shows the car's state as a coloured icon with its name beside it. A pane narrower than 360 units shows only the icon, and hovering it shows the name. A live state pulses. The model drops its `claude-` prefix, and the folder is in the session title's tooltip. The header's last line shows only when it has something: the skill of the running car's latest request, and in `RESUME` the driver's limits.

| Icon | Colour | State |
| --- | --- | --- |
| brain | green | `THINKING` |
| wrench | yellow | `TOOL <name>` |
| crew | papaya | `CREW AT WORK ×n` |
| P sign | dim | `PARKED · <time> ago` |
| pause | dim | `IDLE` |
| spinner | dim | `CONNECTING` |
| crossed-out signal | red | `NO SIGNAL` |

The gear at the end of the header's first row opens `ALARM SETTINGS` in place of the telemetry, with one field per [alarm threshold](#alarm-thresholds). Each field shows its default, and a variable that overrides it shows in yellow. A field that differs from the saved value is marked `EDITED`. A field the form can already tell is wrong (not a number, or a fuel threshold above the next one) turns red with the reason, and `SAVE` stays off until it is fixed. Below the fields, `FUEL ZONES PREVIEW` paints the `FUEL` bar's zones at the values typed. `SAVE` or Enter runs `pitwall settings set` with every field. pitwall checks them all and saves only when all pass, and the form shows its answer: green when saved, red with pitwall's reason when not. `RESET TO DEFAULTS` fills in every default, and `SAVE` keeps them. `BACK` or the gear returns to the telemetry, which uses the new thresholds from its next poll. With unsaved edits, the first click warns and `BACK` becomes `DISCARD`, and a second click leaves without saving.

To start a pane on other lists, give it an `upper` prop (`crew` or `strategy`) or a `lower` prop (`tower` or `radio`). A `gauges` prop (`resume` or `detailed`) sets the layout, and `"settings": true` opens the settings form. A prop wins over the remembered pick when the pane starts.

`mod.json` sets `"place": "none"`, so Herdr does not add the mod to a layout on its own.

## Command line

| Command | Does |
| --- | --- |
| `pitwall [pane] [--cwd DIR]` | Runs the live screen. |
| `pitwall snapshot [--cwd DIR]` | Prints the same telemetry as plain text. |
| `pitwall snapshot [--cwd DIR] --json` | Prints the telemetry as one JSON object, which the Herdr app mod draws. `session` is `null` when the folder has no session. `crew`, `crew_totals`, and `crew_output_per_minute` describe the subagents, and `grand_totals` adds them to the main session. `skills` covers the main session and the subagents. `active_skill` is the skill of the main session's latest request while the main session runs, else `null`. `driver` holds `session` and `week`, each with `used_percentage`, `zone` (`clear`, `half`, `low`, or `limit`), `resets_at`, and `resets_in_seconds`, and `age_seconds` since the status line saved them. It is `null` without the file. `context.zone` is the `FUEL` alarm: `clear`, `near_dumb`, `dumb`, or `deep_dumb`, and each object in `crew` has the `zone` of its own context. `tyres` is the `TYRES` temperature: `warm`, `cool`, or `cold`, or `null` before any request. `cold_in_seconds` is the time until warm or cool tyres go cold, else `null`. `cache_rewrite_usd` is the price of writing the context to the cache again after it expires, or `null` for a model without a known price. `cache_alarm` is `at_risk`, `burning`, or `null`. The other fields describe the main session only. |
| `pitwall open` | Opens the pane beside the focused herdr pane. The plugin action runs it. |
| `pitwall settings [set KEY=VALUE...]` | Prints the [alarm thresholds](#alarm-thresholds) as JSON, after saving each `KEY=VALUE`. An empty `VALUE` goes back to the default. Each object in `fields` has `key`, `env`, `value` (from the file, else the default), `default`, and `env_value`, the variable's text when one overrides the file, else `null`. The app mod's settings form runs it. |
| `pitwall statusline` | Runs as Claude Code's status line: saves the plan's usage limits for the driver rows and prints them. See [Driver statistics](#driver-statistics). |

Without `--cwd`, pitwall uses `$PITWALL_CWD`, then the cwd of the focused herdr pane, then the current directory.

Each object in `skills` has these fields. The array is sorted by `output`, most first, then by starts, most first. The starts are `typed`, `model_calls`, and `reads` added together.

| Field | Value |
| --- | --- |
| `name` | The skill as Claude Code names it: `plugin:skill` for a plugin's skill. |
| `plugin` | The part of `name` before the first `:`, or `null`. |
| `typed` | Starts as a slash command that the human typed. |
| `model_calls` | Starts by the model's `Skill` tool. |
| `errors` | Model calls whose result was an error. |
| `reads` | Files of the skill's folder read with the `Read` tool. Each file counts once per transcript, in the main session and in each subagent. |
| `read_files` | The distinct files behind `reads`. |
| `read_by_crew` | Subagents that read a file of the skill. |
| `requests` | Requests credited to the skill. |
| `output` | Output tokens of those requests. |
| `input_side` | Input, cache-read, and cache-write tokens of those requests. |
| `crew_output` | The subagents' part of `output`. |
| `share` | `output` divided by `grand_totals.output`, from 0 to 1. |
| `first_ts`, `last_ts` | The first and the last start or credited request, as RFC 3339 in local time. Every read call counts here, also a second read of a file. |
