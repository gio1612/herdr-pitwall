# Configuration

## Alarm thresholds

The transcript does not record the model's context window, and no study fixes where the dumb zone starts. Each threshold has a default. The settings file `~/.config/pitwall/settings.json` (`$XDG_CONFIG_HOME/pitwall/` when set) changes it, and an environment variable overrides the file. The fuel thresholds must not decrease.

Change them in the app mod's settings form (the gear in the header, see [herdr-app-mod.md](herdr-app-mod.md#settings-form)) or with `pitwall settings set KEY=VALUE`. Token values take `k` and `M`, as in `150k` or `1M`. An empty value goes back to the default. The file keeps only the values that differ from their default, so it disappears when every value is the default.

| Key | Variable | Default | Sets |
| --- | --- | --- | --- |
| `context_limit` | `PITWALL_CONTEXT_LIMIT` | `1M` | The context window that `FUEL` drains from, for example `200k` for a 200k-context model. |
| `near_dumb` | `PITWALL_NEAR_DUMB` | `150k` | Tokens where `FUEL` turns yellow with `NEAR DUMB`. |
| `dumb` | `PITWALL_DUMB` | `200k` | Tokens where `FUEL` turns orange with `DUMB ZONE`. |
| `deep_dumb` | `PITWALL_DEEP_DUMB` | `500k` | Tokens where `FUEL` turns red with `DEEP DUMB`. |
| `burn_usd` | `PITWALL_BURN_USD` | `1` | Dollars a cache rewrite must cost to raise the cache alarm. |

```sh
pitwall settings                              # print every setting as JSON
pitwall settings set context_limit=200k       # save one
pitwall settings set near_dumb= dumb=         # back to the defaults
```

## Driver statistics

The `SESSION` and `WEEK` rows show the Claude plan's usage limits: the share of the 5-hour session window and of the 7-day weekly window used, and when each resets. `SESSION` also counts down to its reset. The colour and an alarm chip follow the share used, in `FUEL`'s colours: green below 50%, yellow with `HALF USED` from 50%, orange with `RUNNING LOW` from 75%, and red with a blinking `LIMIT NEAR` from 90%. The limits belong to the account, so every pane shows the same numbers.

Claude Code hands the limits only to a status line command. `pitwall statusline` reads them from its input (`rate_limits.five_hour` and `rate_limits.seven_day`), saves them to `$XDG_CACHE_HOME/pitwall/driver.json` or `~/.cache/pitwall/driver.json`, and prints `5h 34% · 7d 61%` as the status line. Set it in `~/.claude/settings.json`:

```json
"statusLine": { "type": "command", "command": "/path/to/pitwall/target/release/pitwall statusline" }
```

Without the file, the rows do not show. Claude Code sends the limits only for a Claude subscription, after the first response of a session. The numbers change only when a Claude Code session gets a response, so use on claude.ai or in another app shows up with the next one. Claude Code stops sending a window once its reset time passes, until a response brings the new one. `pitwall statusline` keeps the last window it saved, so the row stays with an empty bar, 0%, and `reset`. A window Pitwall has never seen also keeps its row, with an empty bar and `no data`.

## Folder

Without `--cwd`, Pitwall watches `$PITWALL_CWD`, then the folder of the focused herdr pane, then the current directory. The app mod passes the folder of the terminal it opened beside, or its `cwd` prop.
