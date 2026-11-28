# Command line

| Command | Does |
| --- | --- |
| `pitwall [pane] [--cwd DIR]` | Runs the live screen in the terminal. |
| `pitwall snapshot [--cwd DIR]` | Prints the same telemetry as plain text. |
| `pitwall snapshot [--cwd DIR] --json` | Prints the telemetry as one JSON object, which the Herdr app mod draws. See [the JSON format](#snapshot-json). |
| `pitwall open` | Opens the pane beside the focused herdr pane. The herdr plugin action runs it. |
| `pitwall settings [set KEY=VALUE...]` | Prints the [alarm thresholds](configuration.md#alarm-thresholds) as JSON, after saving each `KEY=VALUE`. An empty `VALUE` goes back to the default. The app mod's settings form runs it. |
| `pitwall statusline` | Runs as Claude Code's status line: saves the plan's usage limits for the driver rows and prints them. See [configuration.md](configuration.md#driver-statistics). |

Without `--cwd`, Pitwall uses `$PITWALL_CWD`, then the cwd of the focused herdr pane, then the current directory.

## settings JSON

`pitwall settings` prints `path`, the settings file, and `fields`. Each object in `fields` has `key`, `env`, `value` (from the file, else the default), `default`, and `env_value`, the variable's text when one overrides the file, else `null`.

## snapshot JSON

The fields before `crew` describe the car, the main session without its subagents, unless this table says otherwise.

| Field | Value |
| --- | --- |
| `session` | `path`, `title`, and `model` of the session, or `null` when the folder has no session. |
| `car_state` | `kind`: `idle`, `parked` (with `idle_minutes`), `thinking`, or `tool` (with `tool`). |
| `laps` | Human prompts. |
| `clock_seconds` | Time from the session's first line to its latest, or to now while a turn runs. |
| `driver` | `session` and `week`, each with `used_percentage`, `zone` (`clear`, `half`, `low`, or `limit`), `resets_at`, and `resets_in_seconds`, and `age_seconds` since the status line saved them. `null` without the file. |
| `context` | `used` and `limit` tokens, `zone` (`clear`, `near_dumb`, `dumb`, or `deep_dumb`), and the tokens where each zone starts: `near_dumb`, `dumb`, `deep_dumb`. |
| `cache_hit` | Cache reads over input-side tokens, 0 to 1, or `null` before any request. |
| `tyres` | `warm`, `cool`, or `cold`, or `null` before any request. |
| `cold_in_seconds` | Time until warm or cool tyres go cold, else `null`. |
| `cache_rewrite_usd` | The price of writing the context to the cache again after it expires, or `null` for a model without a known price. |
| `cache_alarm` | `at_risk`, `burning`, or `null`. |
| `totals` | `input`, `output`, `cache_read`, `cache_write`, and `thinking` tokens. |
| `cost_usd` | The car's estimated cost at standard API rates. |
| `crew_cost_usd` | The same for the crew. |
| `output_per_minute` | Output tokens per minute for the last 60 minutes, oldest first. |
| `tools` | Tools, most calls first: `name`, `calls`, `errors`, `in_flight`, `last_ms`, `avg_ms`, `max_ms`, and `best` when the latest call was the tool's fastest. |
| `radio` | The latest 30 tool calls, newest first: `ts` (RFC 3339, local time), `tool`, `summary`, `status` (`in_flight`, `ok`, `error`, or `dnf`), and `duration_ms`, which for a call in flight is its time so far. |
| `crew` | Subagents in order of first activity: `id`, `description`, `agent_type`, `model`, `effort`, `finished`, `state` (`running`, `done`, or `parked`), `clock_seconds`, `requests`, `totals`, `context_used`, `zone` of its own context, `tool_calls`, `errors`, `top_tools` (at most three, with `name` and `calls`), and `last_tool`. |
| `crew_totals` | `totals` summed over the crew. |
| `grand_totals` | Car and crew together. |
| `crew_output_per_minute` | As `output_per_minute`, for the crew. |
| `skills` | Car and crew. See below. |
| `active_skill` | The skill of the car's latest request while the car runs, else `null`. |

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
