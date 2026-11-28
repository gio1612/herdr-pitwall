# Herdr desktop app mod

The `herdr-app-mod/` folder holds the screen as a mod for the Herdr desktop app (`herdr-app`). The mod only draws. Every 1.5 seconds it runs `pitwall snapshot --json` and shows what the binary prints. An unchanged answer causes no redraw.

## Install

1. Get the binary: `herdr plugin install gio1612/herdr-pitwall`, or clone the repository and run `cargo build --release`.

2. Put the mod in the app's mods folder under the name `pitwall`. The mod loads its icons from `mods/pitwall/icons`, so the name matters.

	```sh
	# after herdr plugin install: herdr records the plugin's folder in plugins.json
	PITWALL_ROOT=$(awk '/"plugin_id": *"pitwall"/{f=1} f&&/"plugin_root"/{gsub(/.*"plugin_root": *"|",?$/,""); print; exit}' ~/.config/herdr/plugins.json)
	ln -sfn "$PITWALL_ROOT/herdr-app-mod" ~/.config/herdr-app/mods/pitwall
	# or from a clone
	ln -sfn ~/Projects/pitwall/herdr-app-mod ~/.config/herdr-app/mods/pitwall
	```

	`herdr plugin update` moves the plugin to a new folder, so link it again after an update.

	Herdr then writes its `jsconfig.json` and `gpui-kit.d.ts` into `herdr-app-mod/`, and `.gitignore` keeps them out of git. A copy (`cp -r`) works too, but then each update needs copying again.

3. Check that the mod loads:

	```sh
	herdr-app check ~/.config/herdr-app/mods/pitwall
	```

4. Bind a key in the `global` section of `~/.config/herdr-app/keys.json`:

	```json
	"ctrl-shift-m": { "command": "pane.split", "args": { "direction": "right", "mod": "pitwall", "props": { "fit": "third" } } }
	```

When a mod copy starts, it looks for the binary once, and the first match wins:

1. `~/<REPO>/target/release/pitwall`, with `REPO` set to `Projects/pitwall` at the top of `herdr-app-mod/main.js`. Change `REPO` if you cloned the repository somewhere else.
2. `<plugin_root>/target/release/pitwall`, where `plugin_root` is the folder herdr records for the `pitwall` plugin in `~/.config/herdr/plugins.json` (`$XDG_CONFIG_HOME/herdr/` when set): a `herdr plugin install` or a `herdr plugin link`.
3. `~/.cargo/bin/pitwall`, from `cargo install --path .`.
4. `pitwall` on the `PATH`.

Without a match, the pane shows `NO SIGNAL` with the commands that build it.

`mod.json` sets `"place": "none"`, so Herdr does not add the mod to a layout on its own.

## Opening a pane

Focus the pane that runs Claude Code and press the key. The mod pane watches the folder of the terminal that had focus when it opened. It keeps that folder when focus moves, also onto the mod pane itself.

A split gives each side half the width. With the `fit` prop set to `third`, the new pane moves its left border to leave itself a third of the width the two share. It does this once per pane, so it never undoes a border you dragged later, also not after an app start. The prop is for a right split only. Leave it out to keep the half.

## Props

| Prop | Values | Does |
| --- | --- | --- |
| `cwd` | a folder | Watches that folder. Without it, a pane that restarts (an app start, a change to the mod's files) reads its folder again: the focused terminal, or the agent terminal in the focused tab when a mod pane has focus. |
| `fit` | `third` | Narrows a fresh right split to a third, once. |
| `gauges` | `resume`, `detailed` | The gauge layout to start on. |
| `upper` | `crew`, `strategy` | The upper panel's tab to start on. |
| `lower` | `tower`, `radio` | The lower panel's tab to start on. |
| `settings` | `true` | Opens on the settings form. |

A prop wins over the remembered pick when the pane starts.

## Panels

The mod puts the four lists in two tabbed panels under `TELEMETRY`. The upper panel holds `PIT CREW` and `STRATEGY`. The lower panel holds `TIMING TOWER` and `TEAM RADIO`. Click a title in a panel's header to show that list. A bright bar marks the list that shows. Each title except `TEAM RADIO` has its row count, and a narrow pane drops the counts. Each mod copy remembers its picks in `localStorage`, and a new copy starts on `PIT CREW` and `TEAM RADIO`.

A title shows only when its list has rows, and `TEAM RADIO` always shows. Without subagents and skills, the upper panel is gone. With both tabs, the upper panel is always as tall as 5 crew rows, whichever tab shows, so a switch does not move the lower panel. With one tab, it fits that tab's rows, up to the same height. It only shrinks further when the pane is too short to hold it. The lower panel takes the rest of the pane. Each table scrolls inside its panel and shows its own scrollbar when it has more rows than fit. `PIT CREW` lists the newest subagent first, so the running ones are at the top. A skill without output dims in `STRATEGY`.

The mod keeps red for alarms and errors, so the brand, the selected tab, and the buttons are neutral.

## Gauge layouts

A switch in the header's first row shows the two layouts as icons, bars for `RESUME` and a grid for `DETAILED`, with the name in each one's tooltip. The bright icon is the layout shown, and a click on the dim one changes it. A new pane starts on `RESUME` and then remembers the last pick.

| Layout | Shows |
| --- | --- |
| `RESUME` | `FUEL` and `TYRES` as bars, each with its chip, value, and detail at the right. The driver's limits go on the header's last line as `5H 8% · 4h22m  7D 11% · Fri`: the share used, and the time to the session's reset or the day of the week's. Hover for the full reset time. |
| `DETAILED` | Every gauge as a tile with a large value, a bar, its chip, and one line of detail: `SESSION` and `WEEK` under `DRIVER`, `FUEL` and `TYRES` under `CAR`. Two tiles share a row, and a pane narrower than 300 units shows one. Two tiles in a pane narrower than 440 units take the chips' short text. |

`FUEL`'s detail is the distance to the next zone, as `8k to dumb`, because that is the number to act on. Past `DEEP DUMB` it is the context used. The bar has a tick where each zone starts: a gap in the fill, or the zone's colour on the empty track. The chips are outlines in their colour, so a chip never reads as the end of a bar of the same colour. A red chip is solid and blinks.

`TELEMETRY` shows `COST` in place of the input tokens, which caching keeps near zero. Hover it for the car and crew split. See [screens.md](screens.md#the-cost).

## Header

The badge holds the Pitwall mark and the name. Beside it, the car's state shows as a coloured icon with its name. A pane narrower than 360 units shows only the icon, and hovering it shows the name. A live state pulses.

| Icon | Colour | State |
| --- | --- | --- |
| brain | green | `THINKING` |
| wrench | yellow | `TOOL <name>` |
| crew | papaya | `CREW AT WORK ×n` |
| P sign | dim | `PARKED · <time> ago` |
| pause | dim | `IDLE` |
| spinner | dim | `CONNECTING` |
| crossed-out signal | red | `NO SIGNAL` |

The model drops its `claude-` prefix, and the folder is in the session title's tooltip. The header's last line shows only when it has something: the skill of the running car's latest request, and in `RESUME` the driver's limits.

## Settings form

The gear at the end of the header's first row opens `ALARM SETTINGS` in place of the telemetry, with one field per [alarm threshold](configuration.md#alarm-thresholds). Each field shows its default, and a variable that overrides it shows in yellow.

- A field that differs from the saved value is marked `EDITED`.
- A field the form can already tell is wrong (not a number, or a fuel threshold above the next one) turns red with the reason, and `SAVE` stays off until it is fixed.
- Below the fields, `FUEL ZONES PREVIEW` paints the `FUEL` bar's zones at the values typed.
- `SAVE` or Enter runs `pitwall settings set` with every field. Pitwall checks them all and saves only when all pass, and the form shows its answer: green when saved, red with Pitwall's reason when not.
- `RESET TO DEFAULTS` fills in every default, and `SAVE` keeps them.
- `BACK` or the gear returns to the telemetry, which uses the new thresholds from its next poll. With unsaved edits, the first click warns and `BACK` becomes `DISCARD`, and a second click leaves without saving.
