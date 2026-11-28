// Pitwall: F1 pitwall telemetry for the Claude Code session in one folder.
// Every number comes from `pitwall snapshot --json`; this file only draws it.

import { View, div, svg } from "gpui-kit";
import { v_flex, h_flex, Scrollbar, InputState, Input } from "gpui-base";
import { exec, focused, panes, spaces, home, props, settings, theme } from "herdr";

const PITWALL = "/home/gio1612/Projects/pitwall/target/release/pitwall";
const POLL_MS = 1500;

// The section icons, Lucide-style strokes in icons/, drawn in the text colour.
// svg() reads paths against the app's folder, where the mod is mods/pitwall.
const ICONS = "mods/pitwall/icons";
const icon = (name, size) => svg(`${ICONS}/${name}.svg`).flex_none().size(size);

// Timing-screen accents. Surfaces and text come from the theme.
const RED = "#e10600";
const PURPLE = "#b266ff";
const GREEN = "#00d664";
const YELLOW = "#ffd600";
const TRACE = "#00c8dc";
// Cold tyres: a cold or expired prompt cache.
const COLD_BLUE = "#4096ff";
// The crew's share of the telemetry, and the FUEL gauge in the dumb zone.
const PAPAYA = "#ff8700";

// TYRES colour and chip per `tyres`, as a tyre temperature display: green in
// the window, blue cold. pitwall decides the temperature.
const TYRE_TEMPS = {
  warm: [GREEN, "WARM"],
  cool: [YELLOW, "COOL"],
  cold: [COLD_BLUE, "COLD"],
};

// FUEL colour, alarm chip, its narrow-pane text and ink per `context.zone`.
// pitwall sets the thresholds.
const FUEL_ZONES = {
  clear: [GREEN, null],
  near_dumb: [YELLOW, "NEAR DUMB", "~DUMB", "#111111"],
  dumb: [PAPAYA, "DUMB ZONE", "DUMB", "#111111"],
  deep_dumb: [RED, "DEEP DUMB", "DEEP", "#ffffff"],
};

// The plan windows' colour, alarm chip, its narrow-pane text and ink per
// `zone`, in FUEL's colours. pitwall sets the thresholds.
const USAGE_ZONES = {
  clear: [GREEN, null],
  half: [YELLOW, "HALF USED", "HALF", "#111111"],
  low: [PAPAYA, "RUNNING LOW", "LOW", "#111111"],
  limit: [RED, "LIMIT NEAR", "LIMIT", "#ffffff"],
};

// The settings form's rows per `pitwall settings` key: [title, what it sets,
// its alarm colour]. pitwall reads, checks and saves the values.
const SETTINGS = {
  context_limit: ["CONTEXT WINDOW", "tokens · FUEL's full tank", null],
  near_dumb: ["NEAR DUMB", "tokens · FUEL turns yellow", YELLOW],
  dumb: ["DUMB ZONE", "tokens · FUEL turns orange", PAPAYA],
  deep_dumb: ["DEEP DUMB", "tokens · FUEL turns red", RED],
  burn_usd: ["BURNING", "dollars · a cache rewrite this dear burns TYRES", RED],
};

// A setting as the form shows it: tokens as 150k or 1M, which pitwall reads back.
function settingText(key, n) {
  if (key === "burn_usd") return String(n);
  if (n % 1e6 === 0) return `${n / 1e6}M`;
  if (n % 1e3 === 0) return `${n / 1e3}k`;
  return String(n);
}

// A red alarm chip pulses.
const chip = (color, ink, text) => div().flex_none().px(4).h(14).flex().items_center().rounded(2).bg(color)
  .text_size(9).font_bold().whitespace_nowrap().text_color(ink).child(text)
  .when(color === RED, (el) => el.loop("opacity", { from: 0.35, to: 1, period: 700 }));

// The upper panel grows to this many rows of its tab, then scrolls. The lower
// panel takes the height left, never less than LOWER_MIN: its header 22, a
// column head 18, and six rows of 20.
// The upper panel: tab strip 22, column head 18, five 34-tall crew rows
// (or eight skill rows), bottom gap 6. It only shrinks, down to UPPER_MIN,
// when the pane is too short.
const UPPER_H = 22 + 18 + 5 * 34 + 6;
const UPPER_MIN = 22 + 18 + 2 * 34 + 6;
const LOWER_MIN = 160;

// The tab each panel shows until one is picked.
const FIRST_TAB = { upper: "crew", lower: "radio" };

// The picked tabs and gauge layout live in localStorage, which can throw (an
// unreadable or full file); a pick that is lost costs one click.
function recall(panel) {
  try {
    return localStorage.getItem(`tab.${panel}`);
  } catch {
    return null;
  }
}

function remember(panel, key) {
  try {
    localStorage.setItem(`tab.${panel}`, key);
  } catch {}
}

// The feed is one of:
//   { kind: "wait" }             before pitwall first answers
//   { kind: "live", data }       data is one `pitwall snapshot --json` object
//   { kind: "no_session" }       the folder has no Claude Code session yet
//   { kind: "error", message }   pitwall failed or printed something unreadable
function read({ code, stdout, stderr }) {
  if (code !== 0) return { kind: "error", message: stderr.trim() || `pitwall exited with code ${code}` };
  let data;
  try {
    data = JSON.parse(stdout);
  } catch (e) {
    return { kind: "error", message: `pitwall printed something other than JSON: ${e.message}` };
  }
  if (data?.session === null) return { kind: "no_session" };
  const whole = data?.session && data.car_state && data.context && data.totals && data.crew_totals && data.grand_totals
    && [data.output_per_minute, data.tools, data.radio, data.crew, data.crew_output_per_minute, data.skills].every(Array.isArray)
    && data.skills.every((s) => Number.isInteger(s.reads));
  return whole ? { kind: "live", data } : { kind: "error", message: "pitwall's JSON lacks fields; rebuild pitwall" };
}

// MCP tools carry a `mcp__server__tool` prefix too long for a pane.
const toolLabel = (name) => (name.startsWith("mcp__") ? name.split("__").at(-1) : name);

function tokens(n) {
  if (n < 1e3) return String(n);
  if (n < 1e5) return `${(n / 1e3).toFixed(1)}k`;
  if (n < 1e6) return `${(n / 1e3).toFixed(0)}k`;
  return `${(n / 1e6).toFixed(2)}M`;
}

const pad2 = (n) => String(n).padStart(2, "0");

// At most seven characters, so a time column never overflows: 0.25s, 10.8s,
// 1:23.4, 12m05s, 9h22m.
function lapTime(ms) {
  if (ms == null) return "-";
  if (ms < 10000) return `${(ms / 1000).toFixed(2)}s`;
  if (ms < 60000) return `${(ms / 1000).toFixed(1)}s`;
  const s = Math.floor(ms / 1000);
  if (s < 600) return `${Math.floor(s / 60)}:${pad2(s % 60)}.${Math.floor((ms % 1000) / 100)}`;
  if (s < 3600) return `${Math.floor(s / 60)}m${pad2(s % 60)}s`;
  return `${Math.floor(s / 3600)}h${pad2(Math.floor(s / 60) % 60)}m`;
}
// A duration as 2h10m, or 45m under an hour.
const hoursMinutes = (secs) => {
  const m = Math.floor(secs / 60);
  return m < 60 ? `${m}m` : `${Math.floor(m / 60)}h${pad2(m % 60)}m`;
};
// Time left in whole minutes, rounded down, or seconds in the last minute.
const countdown = (secs) => (secs < 60 ? `${secs}s` : `${Math.floor(secs / 60)}m`);
const raceClock = (secs) => `${pad2(Math.floor(secs / 3600))}:${pad2(Math.floor(secs / 60) % 60)}:${pad2(secs % 60)}`;

function since(minutes) {
  if (minutes < 60) return `${minutes}m`;
  if (minutes < 48 * 60) return `${Math.floor(minutes / 60)}h`;
  return `${Math.floor(minutes / (24 * 60))}d`;
}

// The car's state as the header's icon (in icons/), its colour, and the
// label its tooltip shows. A live state pulses.
function light(feed, t) {
  if (feed.kind === "wait") return { icon: "state-connecting", color: t.dim, label: "CONNECTING", live: false };
  if (feed.kind !== "live") return { icon: "state-no-signal", color: RED, label: "NO SIGNAL", live: false };
  const car = feed.data.car_state;
  if (car.kind === "thinking") return { icon: "state-thinking", color: GREEN, label: "THINKING", live: true };
  if (car.kind === "tool") return { icon: "state-tool", color: YELLOW, label: `TOOL ${toolLabel(car.tool)}`, live: true };
  const crewRunning = (feed.data.crew ?? []).filter((c) => c.state === "running").length;
  if (crewRunning > 0) return { icon: "crew", color: PAPAYA, label: `CREW AT WORK ×${crewRunning}`, live: true };
  if (car.kind === "parked") return { icon: "state-parked", color: t.foreground, label: `PARKED · ${since(car.idle_minutes)} ago`, live: false };
  return { icon: "state-idle", color: t.foreground, label: "IDLE", live: false };
}

// A tool's latest time: purple for its best, green when no slower than its average.
function sector(tool) {
  if (tool.best) return PURPLE;
  if (tool.last_ms != null && tool.avg_ms != null && tool.last_ms <= tool.avg_ms) return GREEN;
  return YELLOW;
}

const RADIO = {
  ok: { label: "OK", color: GREEN },
  error: { label: "ERR", color: RED },
  in_flight: { label: "RUN", color: YELLOW },
  dnf: { label: "DNF", color: null },
};

// What a crew member is called: what it was asked to do, else its type.
const crewLabel = (c) => c.description || c.agent_type || c.id;

// Every model id starts with "claude-", which the row cannot spare.
function crewModel(c) {
  const model = c.model?.replace(/^claude-/, "");
  return [model, c.effort].filter(Boolean).join("·") || "-";
}

// A skill's name and its plugin: ["poteto-mode", "pstack"] for "pstack:poteto-mode".
function skillLabel(name) {
  const i = name.indexOf(":");
  return i < 0 ? [name, null] : [name.slice(i + 1), name.slice(0, i)];
}

const percent = (share) => `${Math.round(share * 100)}%`;

// How a skill started, as [kind, count]: every kind, or only those that started it.
function starts(s, everyKind) {
  return [["typed", s.typed], ["model", s.model_calls], ["read", s.reads]].filter(([, n]) => everyKind || n > 0);
}

// The STARTED cell as one line of text, to size its column.
function startedText(s, everyKind) {
  return starts(s, everyKind).map(([kind, n]) => `${kind} ${n}${kind === "model" && s.errors > 0 ? ` ✗${s.errors}` : ""}`).join(" · ");
}

// The hover over a skill row: the details the row has no room for.
function skillTip(s) {
  const plural = (n, one, many) => `${n} ${n === 1 ? one : many}`;
  return [
    s.name,
    starts(s, true).map(([kind, n]) => `${kind} ${n}`).join(" · ") + (s.errors > 0 ? ` · ${s.errors} failed` : ""),
    s.reads > 0 && [plural(s.read_files, "file", "files") + " read",
      s.read_by_crew > 0 && `by ${plural(s.read_by_crew, "crew member", "crew members")}`].filter(Boolean).join(" · "),
    `${s.requests} requests · out ${tokens(s.output)}, crew ${tokens(s.crew_output)} · in ${tokens(s.input_side)}`,
    s.first_ts && `first ${s.first_ts.slice(11, 19)} · last ${s.last_ts.slice(11, 19)}`,
  ].filter(Boolean).join("\n");
}

// The text after the TYRES percent: the cache rewrite's price when the cache
// alarm is up, else the countdown to cold.
function tyreNote(d) {
  const usd = d.cache_rewrite_usd == null ? "" : `$${d.cache_rewrite_usd.toFixed(2)}`;
  if (d.cache_alarm === "burning") return `rewrite ${usd}`;
  if (d.cache_alarm === "at_risk") return `${usd} in ${countdown(d.cold_in_seconds)}`;
  return d.cold_in_seconds == null ? "cache" : `cold in ${countdown(d.cold_in_seconds)}`;
}

// The gauge layouts: [key, the switch's tooltip]. Each draws as icons/mode-<key>.svg.
const GAUGE_MODES = [["resume", "RESUME: bars"], ["detailed", "DETAILED: tiles"]];

// Every gauge as data, which both layouts draw: the driver's plan windows
// and the car's FUEL and TYRES.
function gaugeModels(t, d) {
  const window = (label, short, w, session) => {
    // A window the driver file has never had keeps its gauge, empty.
    if (!w) return { label, short, value: "--%", ratio: 0, color: t.dim, detail: "no data", brief: "--" };
    const [color, alarm, alarmShort, alarmInk] = USAGE_ZONES[w.zone] ?? USAGE_ZONES.clear;
    const at = new Date(w.resets_at);
    const hm = `${pad2(at.getHours())}:${pad2(at.getMinutes())}`;
    // The mod's runtime ignores toLocaleDateString's weekday option.
    const day = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][at.getDay()];
    const reset = w.resets_in_seconds === 0;
    return {
      label, short,
      value: `${Math.round(w.used_percentage)}%`,
      ratio: w.used_percentage / 100,
      color,
      chip: alarm && { color, ink: alarmInk, text: alarm, short: alarmShort },
      detail: reset ? "reset" : session ? `resets ${hm} · ${hoursMinutes(w.resets_in_seconds)}` : `resets ${day} ${hm}`,
      brief: reset ? "reset" : session ? hoursMinutes(w.resets_in_seconds) : day,
    };
  };
  const driver = d.driver
    ? [window("SESSION", "5H", d.driver.session, true), window("WEEK", "7D", d.driver.week, false)]
    : [];
  // Fuel is the context left: a fresh session starts on a full tank.
  const left = Math.max(0, 1 - d.context.used / d.context.limit);
  const [fuel, alarm, alarmShort, alarmInk] = FUEL_ZONES[d.context.zone] ?? FUEL_ZONES.clear;
  const [tyre, temp] = TYRE_TEMPS[d.tyres] ?? [t.dim, null];
  const burning = d.cache_alarm === "burning";
  const car = [
    {
      label: "FUEL", value: `${Math.round(left * 100)}%`, ratio: left, color: fuel,
      chip: alarm && { color: fuel, ink: alarmInk, text: alarm, short: alarmShort },
      detail: `${tokens(d.context.used)} / ${tokens(d.context.limit)} ctx`,
    },
    {
      label: "TYRES", value: d.cache_hit == null ? "--%" : `${Math.round(d.cache_hit * 100)}%`,
      ratio: d.cache_hit ?? 0, color: tyre,
      chip: burning ? { color: RED, ink: "#ffffff", text: "BURNING", short: "BURN" }
        : temp && { color: tyre, ink: "#111111", text: temp, short: temp },
      detail: tyreNote(d), alert: d.cache_alarm != null,
    },
  ];
  return { driver, car };
}

// `items` in rows of `n`.
const chunks = (items, n) => Array.from({ length: Math.ceil(items.length / n) }, (_, i) => items.slice(i * n, i * n + n));

// The hover over a crew row: the details the row has no room for.
function crewTip(c) {
  const tools = c.top_tools.map((tool) => `${toolLabel(tool.name)} ${tool.calls}`).join(", ");
  return [
    crewLabel(c),
    [c.agent_type, crewModel(c)].filter(Boolean).join(" · "),
    `${c.requests} requests · in ${tokens(c.totals.input)} · cache write ${tokens(c.totals.cache_write)} · context ${tokens(c.context_used)}`,
    tools && `top tools: ${tools}`,
    c.last_tool && `last tool: ${toolLabel(c.last_tool)}`,
  ].filter(Boolean).join("\n");
}

export default class Pitwall extends View {
  init(_props, cx) {
    // A `cwd` prop, else the folder of the terminal this pane was split from,
    // read once: focus moving later, onto this pane too, must not retarget it.
    // A copy that restarts (an app start, a saved mod) while a mod pane has
    // focus takes the agent terminal in the focused tab, else any terminal there.
    const f = focused();
    const tab = panes().filter((p) => p.tab === f?.tab && p.terminal && p.cwd);
    const terminal = tab.find((p) => p.program?.agent) ?? tab[0];
    const space = spaces().find((s) => s.id === f?.space);
    const p = props();
    this.dir = p?.cwd || f?.cwd || terminal?.cwd || space?.folder || home();
    // An `upper` or `lower` prop sets the tab shown first, over the last pick.
    this.picked = {
      upper: p?.upper || recall("upper") || FIRST_TAB.upper,
      lower: p?.lower || recall("lower") || FIRST_TAB.lower,
    };
    // A `gauges` prop (`resume` or `detailed`) sets the layout first, over the last pick.
    const mode = p?.gauges || recall("gauges");
    this.mode = GAUGE_MODES.some(([key]) => key === mode) ? mode : "resume";
    this.feed = { kind: "wait" };
    this.seen = null;
    this.busy = false;
    this.size = { width: 420, height: 900 };
    // The settings form: open or not, the last `pitwall settings` report,
    // one text state per field, and the answer to the last load or save as
    // { ok, text }.
    // A `settings: true` prop opens on the form.
    this.settingsOpen = false;
    this.report = null;
    this.saving = false;
    this.formNote = null;
    this.inputs = Object.fromEntries(Object.keys(SETTINGS).map((key) => {
      const state = InputState.new({});
      state.on("submit", (_e, cx) => this.saveSettings(cx));
      return [key, state];
    }));
    if (p?.settings) this.toggleSettings(cx);
    this.poll(cx);
    cx.timer.every(POLL_MS, (cx) => this.poll(cx));
  }

  poll(cx) {
    if (this.busy) return;
    this.busy = true;
    cx.spawn(async (cx) => {
      let seen;
      let feed;
      try {
        const r = await exec(PITWALL, ["snapshot", "--cwd", this.dir, "--json"]);
        seen = `${r.code}\n${r.stdout}\n${r.stderr}`;
        feed = seen === this.seen ? null : read(r);
      } catch (e) {
        seen = `rejected\n${e?.message ?? e}`;
        feed = seen === this.seen ? null : { kind: "error", message: String(e?.message ?? e) };
      }
      this.busy = false;
      // An unchanged answer needs no redraw: an idle session prints the same object.
      if (!feed) return;
      this.seen = seen;
      this.feed = feed;
      cx.notify();
    });
  }

  render(cx) {
    const t = theme();
    const { font_family: mono, zoom } = settings();
    const num = (el) => (mono ? el.font_family(mono) : el);
    // on_size_change reports window pixels; element sizes here are scaled by
    // the zoom, so the breakpoints below compare in element units.
    const width = this.size.width / (zoom || 1);
    const height = this.size.height / (zoom || 1);
    const root = v_flex()
      .id("root")
      .size_full()
      .min_h(0)
      .overflow_hidden()
      .bg(t.background)
      .text_color(t.foreground)
      .text_size(12)
      .on_size_change((size, cx) => {
        this.size = size;
        cx.notify();
      })
      .child(this.header(t, num, width));
    if (this.settingsOpen) return root.child(this.settingsForm(t, num));
    if (this.feed.kind !== "live") return root.child(this.noSignal(t, num));
    const d = this.feed.data;
    // A tab shows when it has rows; TEAM RADIO always does.
    const upper = [d.crew.length > 0 && this.crew(t, num, d, width), d.skills.length > 0 && this.strategy(t, num, d, width)].filter(Boolean);
    const lower = [d.tools.length > 0 && this.tower(t, num, d, width), this.radio(t, num, d, width)].filter(Boolean);
    return root
      .child(this.gauges(t, num, d, width))
      .child(this.telemetry(t, num, d, width, height >= 520))
      .when(upper.length > 0, (el) => el.child(this.panel(t, num, "upper", upper, width)))
      .child(this.panel(t, num, "lower", lower, width));
  }

  choose(panel, key, cx) {
    this.picked[panel] = key;
    remember(panel, key);
    cx.notify();
  }

  // A panel shows one tab: the picked one when it has rows, else the default.
  // Heights are fixed: the upper panel is always UPPER_H tall whatever its tab
  // or row count (it only shrinks when the pane is too short to hold it), and
  // the lower one takes the rest. Each table scrolls inside its panel with a
  // scrollbar that is always shown.
  panel(t, num, side, tabs, width) {
    const shown = tabs.find((tab) => tab.key === this.picked[side])
      ?? tabs.find((tab) => tab.key === FIRST_TAB[side])
      ?? tabs[0];
    const many = tabs.length > 1;
    // Narrow, the counts go so both titles keep their room; narrower, the
    // titles shorten.
    const heads = tabs.map((tab) => ({
      key: tab.key,
      title: many && width < 200 ? tab.short ?? tab.title : tab.title,
      count: many && width >= 280 ? tab.count : null,
      on: tab === shown,
      pick: many && tab !== shown ? (_e, cx) => this.choose(side, tab.key, cx) : null,
    }));
    const { head, rows } = shown.body();
    const id = `list-${shown.key}`;
    const list = rows.length > 0
      ? div().flex_1().min_h(0).relative()
        .child(v_flex().id(id).size_full().overflow_y_scroll().pr(8).when(!head, (el) => el.pt(2)).children(rows))
        .child(Scrollbar.vertical(id).mode("always").absolute().inset_0())
      : div().flex_1().px(10).py(6).text_color(t.dim).child(shown.empty);
    const body = v_flex()
      .child(this.section(t, num, heads, shown.note))
      .when(Boolean(head), (el) => el.child(head))
      .child(list);
    if (side === "lower") return body.flex_1().min_h(LOWER_MIN);
    return body.h(UPPER_H).flex_shrink(1).min_h(UPPER_MIN).child(div().flex_none().h(6));
  }

  header(t, num, width) {
    const state = light(this.feed, t);
    const d = this.feed.kind === "live" ? this.feed.data : null;
    const h = home();
    const folder = this.dir.startsWith(h) ? `~${this.dir.slice(h.length)}` : this.dir;
    // Narrow, the lap and clock leave the status row for one of their own and
    // the model goes, so the state label keeps its room.
    const narrow = width < 280;
    const lap = () => h_flex().flex_none().gap(4).items_center()
      .child(div().text_size(10).text_color(t.dim).child("LAP"))
      .child(num(div().text_size(12).font_bold()).child(String(d.laps)));
    const clock = () => num(div().flex_none().text_size(12.5).font_bold().text_color(YELLOW)).child(raceClock(d.clock_seconds));
    return v_flex()
      .flex_none()
      .px(10)
      .pt(8)
      .pb(7)
      .gap(4)
      .border_b(1)
      .border_color(t.border)
      .child(
        h_flex()
          .gap(8)
          .items_center()
          .child(div().flex_none().px(6).h(18).flex().items_center().rounded(2).bg(RED)
            .text_size(11).font_bold().italic().text_color("#ffffff").child("PITWALL"))
          .child(div().id("state").flex_none().size(18).flex().items_center().justify_center().rounded(3)
            .tooltip(state.label)
            .bg(state.color + "26")
            .text_color(state.color)
            .child(icon(state.icon, 13))
            .when(state.live, (el) => el.loop("opacity", { from: 0.35, to: 1, period: 1000 })))
          .child(div().flex_1())
          .when(Boolean(d) && !this.settingsOpen, (el) => el.child(this.modeSwitch(t)))
          .when(Boolean(d) && !narrow, (el) => el.child(lap()).child(clock()))
          .child(this.settingsButton(t)),
      )
      .when(Boolean(d) && narrow, (el) => el.child(h_flex().items_center().child(lap()).child(div().flex_1()).child(clock())))
      .when(Boolean(d), (el) => el.child(
        h_flex()
          .gap(8)
          .items_center()
          .child(div().flex_1().min_w(0).truncate().text_size(13).font_semibold().child(d.session.title ?? "untitled session"))
          .when(!narrow, (el) => el.child(num(div().flex_none().text_size(11).text_color(TRACE)).child(d.session.model ?? "-"))),
      ))
      .child(h_flex()
        .gap(8)
        .items_center()
        .child(num(div().flex_1().min_w(0).text_size(10.5).text_color(t.dim).overflow_hidden().whitespace_nowrap().text_ellipsis_start()).child(folder))
        // The skill the running car's latest request is credited to.
        .when(Boolean(d?.active_skill) && !narrow, (el) => el.child(h_flex().flex_none().max_w(width * 0.3).gap(4).items_center()
          .child(div().flex_none().text_size(8.5).text_color(YELLOW).child("▶"))
          .child(div().min_w(0).truncate().text_size(10.5).font_semibold().child(skillLabel(d.active_skill)[0]))))
        .when(Boolean(d?.driver) && this.mode === "resume", (el) => el.child(this.driverStrip(t, num, d, width))));
  }

  noSignal(t, num) {
    const waiting = this.feed.kind === "wait";
    return v_flex()
      .flex_1()
      .min_h(0)
      .px(16)
      .gap(8)
      .items_center()
      .justify_center()
      .child(div().text_size(20).font_bold().italic().text_color(waiting ? t.dim : RED).child(waiting ? "CONNECTING" : "NO SIGNAL"))
      .when(!waiting, (el) => el
        .child(div().text_size(12).text_color(t.muted).child("Waiting for a Claude Code session in"))
        .child(num(div().text_size(12).text_center()).child(this.dir)))
      .when(this.feed.kind === "error", (el) => el
        .child(num(div().mt(6).px(8).py(6).rounded(4).bg(RED + "1f").text_size(11).text_color(RED)).child(this.feed.message)));
  }

  // A section's header: its titles, [{key, title, count, on, pick}], then the
  // note of the shown one on the right. With more than one title they are
  // tabs: the shown one bright beside the red bar, the others dim and picked
  // with a click.
  section(t, num, heads, note) {
    return h_flex()
      .flex_none()
      .h(22)
      .pr(10)
      .items_center()
      .bg(t.foreground + "0f")
      .children(heads.map((head) => h_flex()
        .id(`tab-${head.key}`)
        .min_w(0)
        .h_full()
        .pr(10)
        .gap(7)
        .items_center()
        .text_color(head.on ? t.foreground : t.dim)
        .child(div().flex_none().w(3).h_full().when(head.on, (el) => el.bg(RED)))
        .child(icon(head.key, 12).when(head.on, (el) => el.text_color(RED)))
        .child(div().min_w(0).truncate().text_size(11).font_bold().italic().child(head.title))
        .when(head.count != null, (el) => el.child(num(div().flex_none().text_size(10.5)).child(String(head.count))))
        .when(Boolean(head.pick), (el) => el
          .cursor_pointer()
          .hover((s) => s.bg(t.foreground + "0f").text_color(t.muted))
          .on_click(head.pick))))
      .child(div().flex_1().min_w(0).truncate().text_right().text_size(10.5).text_color(t.dim).child(note));
  }

  // A track with parts stacked from the left: [[ratio, color], ...].
  bar(t, parts, height = 9) {
    const pct = (ratio) => Math.round(Math.min(1, Math.max(0, ratio)) * 1000) / 10;
    return h_flex().flex_1().min_w(0).h(height).rounded(2).overflow_hidden().bg(t.foreground + "17")
      .children(parts.map(([ratio, color]) => div().flex_none().h_full().w(`${pct(ratio)}%`).bg(color)));
  }

  gauge(t, label, bar, readout, wide) {
    return h_flex().h(18).gap(8).items_center()
      .child(h_flex().flex_none().w(64).gap(5).items_center().text_color(t.muted)
        .child(icon(label.toLowerCase(), 11))
        .child(div().text_size(10.5).font_bold().child(label)))
      .child(bar)
      .child(h_flex().flex_none().w(wide ? 118 : 64).gap(6).items_center().justify_end().children(readout));
  }

  // RESUME: the car's gauges as bars; the driver's limits sit in the header.
  // DETAILED: every gauge as a tile, DRIVER above CAR, two to a row.
  gauges(t, num, d, width) {
    const { driver, car } = gaugeModels(t, d);
    if (this.mode === "resume") {
      const wide = width >= 300;
      return v_flex().flex_none().px(10).py(7).gap(3)
        .children(car.map((g) => this.gauge(t, g.label, this.bar(t, [[g.ratio, g.color]]), [
          g.chip ? chip(g.chip.color, g.chip.ink, wide ? g.chip.text : g.chip.short) : null,
          num(div().text_size(12).font_bold().text_color(g.color)).child(g.value),
          wide ? num(div().text_size(10.5).text_color(g.alert ? RED : t.dim)).whitespace_nowrap()
            .when(g.alert, (el) => el.font_bold()).child(g.detail) : null,
        ].filter(Boolean), wide)));
    }
    const columns = width >= 300 ? 2 : 1;
    const group = (title, items) => v_flex().gap(4)
      .child(h_flex().gap(5).items_center().text_color(t.dim)
        .child(icon(title.toLowerCase(), 11))
        .child(div().text_size(9).font_bold().child(title)))
      .children(chunks(items, columns).map((row) => h_flex().gap(6).children(row.map((g) => this.tile(t, num, g)))));
    return v_flex().flex_none().px(10).py(7).gap(6)
      .when(driver.length > 0, (el) => el.child(group("DRIVER", driver)))
      .child(group("CAR", car));
  }

  // One gauge as a tile: its name, chip and value, a bar, and one line of detail.
  tile(t, num, g) {
    return v_flex().flex_1().min_w(0).gap(4).px(8).py(6).rounded(4).bg(t.foreground + "08")
      .child(h_flex().gap(6).items_center()
        .child(icon(g.label.toLowerCase(), 12).text_color(g.color))
        .child(div().flex_none().text_size(10.5).font_bold().text_color(t.muted).child(g.label))
        .when(Boolean(g.chip), (el) => el.child(chip(g.chip.color, g.chip.ink, g.chip.text)))
        .child(div().flex_1())
        .child(num(div().flex_none().text_size(18).font_bold().text_color(g.color)).child(g.value)))
      .child(this.bar(t, [[g.ratio, g.color]], 6))
      .child(num(div().truncate().text_size(10.5).text_color(g.alert ? RED : t.dim))
        .when(g.alert, (el) => el.font_bold()).child(g.detail));
  }

  // The driver's limits in RESUME, on the header's folder line: a small bar,
  // the share used, and the time to the session reset or the week's day.
  driverStrip(t, num, d, width) {
    const { driver } = gaugeModels(t, d);
    const bars = width >= 360;
    return h_flex().flex_none().gap(10).items_center().children(driver.map((g) => h_flex().gap(4).items_center()
      .tooltip(`${g.label}: ${g.value} used, ${g.detail}`)
      .child(div().text_size(10).font_bold().text_color(t.dim).child(g.short))
      .when(bars, (el) => el.child(div().w(34).child(this.bar(t, [[g.ratio, g.color]], 5))))
      .child(num(div().text_size(11).font_bold().text_color(g.color)).child(g.value))
      .child(num(div().text_size(10).text_color(t.dim)).whitespace_nowrap().child(g.brief))));
  }

  // RESUME and DETAILED as icons, the shown one bright; a click on the other switches.
  modeSwitch(t) {
    return h_flex().flex_none().h(18).rounded(3).overflow_hidden().border(1).border_color(t.border)
      .children(GAUGE_MODES.map(([key, tip]) => div().id(`mode-${key}`).w(20).h_full().flex().items_center().justify_center()
        .tooltip(tip)
        .when(this.mode === key, (el) => el.bg(t.foreground + "1f").text_color(t.foreground))
        .when(this.mode !== key, (el) => el.text_color(t.dim).cursor_pointer()
          .hover((s) => s.text_color(t.foreground))
          .on_click((_e, cx) => this.chooseMode(key, cx)))
        .child(icon(`mode-${key}`, 11))));
  }

  chooseMode(key, cx) {
    this.mode = key;
    remember("gauges", key);
    cx.notify();
  }

  // The gear: opens the settings form over the telemetry, red while open; a
  // second click goes back.
  settingsButton(t) {
    const open = this.settingsOpen;
    return div().id("settings").flex_none().size(18).flex().items_center().justify_center().rounded(3)
      .cursor_pointer()
      .tooltip(open ? "Back to the telemetry" : "Alarm settings")
      .text_color(open ? RED : t.dim)
      .when(open, (el) => el.bg(t.foreground + "1f"))
      .hover((s) => s.bg(t.foreground + "0f").text_color(open ? RED : t.foreground))
      .on_click((_e, cx) => this.toggleSettings(cx))
      .child(icon("settings", 13));
  }

  toggleSettings(cx) {
    this.settingsOpen = !this.settingsOpen;
    this.formNote = null;
    if (this.settingsOpen) this.runSettings([], cx);
    cx.notify();
  }

  // Runs `pitwall settings`, with `set` and the assignments when there are
  // any. A good answer refills the form with pitwall's view of the values.
  runSettings(assignments, cx) {
    const saving = assignments.length > 0;
    if (saving) this.saving = true;
    cx.spawn(async (cx) => {
      let note;
      try {
        const r = await exec(PITWALL, assignments.length > 0 ? ["settings", "set", ...assignments] : ["settings"]);
        if (r.code !== 0) throw new Error(r.stderr.trim().replace(/^pitwall: /, "") || `pitwall exited with code ${r.code}`);
        this.report = JSON.parse(r.stdout);
        for (const f of this.report.fields) this.inputs[f.key]?.set_value(settingText(f.key, f.value));
        note = saving ? { ok: true, text: "Saved. The gauges use the new thresholds." } : null;
        // The next poll redraws the gauges against the saved thresholds.
        if (saving) this.seen = null;
      } catch (e) {
        note = { ok: false, text: String(e?.message ?? e) };
      }
      this.saving = false;
      this.formNote = note;
      cx.notify();
    });
  }

  saveSettings(cx) {
    if (this.saving || !this.report) return;
    this.runSettings(this.report.fields.map((f) => `${f.key}=${this.inputs[f.key].value()}`), cx);
  }

  // Puts every default in the form; Save keeps them.
  fillDefaults(cx) {
    for (const f of this.report?.fields ?? []) this.inputs[f.key].set_value(settingText(f.key, f.default));
    this.formNote = { ok: true, text: "Defaults filled in. Save to keep them." };
    cx.notify();
  }

  settingsForm(t, num) {
    const r = this.report;
    const h = home();
    const where = r ? (r.path.startsWith(h) ? `~${r.path.slice(h.length)}` : r.path) : "";
    const button = (id, label, primary, enabled, onClick) => div().id(id).flex_none().h(24).px(12).flex().items_center()
      .rounded(3).text_size(10.5).font_bold()
      .when(primary, (el) => el.bg(enabled ? RED : t.foreground + "17").text_color(enabled ? "#ffffff" : t.dim))
      .when(!primary, (el) => el.border(1).border_color(t.border).text_color(enabled ? t.foreground : t.dim))
      .when(enabled, (el) => el.cursor_pointer().hover((s) => s.opacity(0.85)).on_click(onClick))
      .child(label);
    const row = (f) => {
      const [title, hint, color] = SETTINGS[f.key] ?? [f.key, "", null];
      return h_flex().flex_none().px(10).py(6).gap(8).items_center()
        .child(div().flex_none().w(3).h(26).rounded(1).bg(color ?? t.foreground + "26"))
        .child(v_flex().flex_1().min_w(0).gap(1)
          .child(div().truncate().text_size(11).font_bold().italic().child(title))
          .child(div().truncate().text_size(10).text_color(t.dim).child(`${hint} · default ${settingText(f.key, f.default)}`))
          .when(f.env_value != null, (el) => el.child(num(div().truncate().text_size(10).text_color(YELLOW))
            .child(`${f.env}=${f.env_value} overrides this`))))
        .child(num(div().id(`set-${f.key}`).flex_none().w(92).h(26).px(8).flex().items_center().rounded(3)
          .border(1).border_color(t.border).bg(t.foreground + "08").cursor_text()
          .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
          .child(Input.new(this.inputs[f.key]).h_full().text_size(12).text_color(t.foreground))));
    };
    const note = this.formNote;
    return v_flex().flex_1().min_h(0)
      .child(this.section(t, num, [{ key: "settings", title: "ALARM SETTINGS", on: true }], where))
      .child(r
        ? div().flex_1().min_h(0).relative()
          .child(v_flex().id("settings-list").size_full().overflow_y_scroll().pr(8).pt(4)
            .child(div().px(10).pb(4).text_size(10.5).text_color(t.muted)
              .child("Tokens take k and M, like 150k or 1M. Enter or Save applies them to every pitwall screen."))
            .children(r.fields.map(row)))
          .child(Scrollbar.vertical("settings-list").mode("always").absolute().inset_0())
        : div().flex_1().px(10).py(6).text_color(t.dim).child(note ? "" : "Loading…"))
      .when(Boolean(note), (el) => el.child(div().flex_none().mx(10).mb(6).px(8).py(5).rounded(3)
        .bg((note.ok ? GREEN : RED) + "1f").text_size(11).text_color(note.ok ? GREEN : RED).child(note.text)))
      .child(h_flex().flex_none().px(10).py(8).gap(8).items_center().border_t(1).border_color(t.border)
        .child(button("settings-back", "BACK", false, true, (_e, cx) => this.toggleSettings(cx)))
        .child(div().flex_1())
        .child(button("settings-defaults", "DEFAULTS", false, Boolean(r), (_e, cx) => this.fillDefaults(cx)))
        .child(button("settings-save", this.saving ? "SAVING…" : "SAVE", true, Boolean(r) && !this.saving, (_e, cx) => this.saveSettings(cx))));
  }

  telemetry(t, num, d, width, chart) {
    const minutes = width >= 260 ? 60 : 30;
    const car = d.output_per_minute.slice(-minutes);
    const crew = d.crew_output_per_minute.slice(-minutes);
    const hasCrew = d.crew.length > 0;
    const peak = Math.max(0, ...car.map((v, i) => v + crew[i]));
    const sum = d.totals;
    const cell = ([label, value, color]) => v_flex().flex_1().min_w(0)
      .child(div().whitespace_nowrap().text_size(9.5).text_color(t.dim).child(label))
      .child(num(div().whitespace_nowrap().text_size(13).font_bold()).when(Boolean(color), (el) => el.text_color(color)).child(tokens(value)));
    const cells = [
      ["INPUT", sum.input],
      ["OUTPUT", sum.output],
      ["C.READ", sum.cache_read],
      ["C.WRITE", sum.cache_write],
      ["THINK", sum.thinking],
    ].map(cell);
    // Five across, or three then two under them when narrow; empty cells keep the columns.
    const perRow = width >= 330 ? 5 : 3;
    const rows = [];
    const row = (cells) => {
      while (cells.length < perRow) cells.push(div().flex_1());
      return h_flex().children(cells);
    };
    for (let i = 0; i < cells.length; i += perRow) rows.push(row(cells.slice(i, i + perRow)));
    // The cells above are the car's; this row splits the output with the crew.
    // Narrow, the labels drop "OUT" so three fit side by side.
    const out = width >= 240 ? " OUT" : "";
    const split = row([
      [`CAR${out}`, sum.output, TRACE],
      [`CREW${out}`, d.crew_totals.output, PAPAYA],
      [`TOTAL${out}`, d.grand_totals.output, null],
    ].map(cell));
    const H = 46;
    // One bar a minute: the car's output with the crew's stacked on top.
    const bar = (v, color, latest) => div().h(v > 0 ? Math.max(2, Math.round((v / peak) * H)) : 0).bg(latest ? color : color + "b0");
    const swatch = (color, label) => h_flex().gap(4).items_center()
      .child(div().size(7).rounded(1).bg(color)).child(div().child(label));
    return v_flex()
      .flex_none()
      .child(this.section(t, num, [{ key: "telemetry", title: "TELEMETRY", on: true }], `out tok/min · ${minutes}m · peak ${tokens(peak)}`))
      .when(chart, (el) => el
        .child(h_flex().px(10).pt(8).h(H + 8).items_end().gap(1).children(car.map((v, i) => {
          const latest = i === car.length - 1;
          return v + crew[i] > 0
            ? v_flex().flex_1().child(bar(crew[i], PAPAYA, latest)).child(bar(v, TRACE, latest))
            : div().flex_1().h(1).bg(t.foreground + "26");
        })))
        .child(h_flex().px(10).pt(2).gap(10).items_center().text_size(9.5).text_color(t.dim)
          .child(div().flex_1().child(`-${minutes}m`))
          .when(hasCrew, (el) => el.child(swatch(TRACE, "car")).child(swatch(PAPAYA, "crew")))
          .child(div().flex_1().text_right().child("now"))))
      .child(v_flex().px(10).pt(6).pb(8).gap(4).children(rows)
        .when(hasCrew, (el) => el.child(div().h(1).my(2).bg(t.border)).child(split)));
  }

  // Each list below is a tab: {key, title, short, count, note, empty, body},
  // and body() builds its column head (or null) and its rows.

  crew(t, num, d, width) {
    const running = d.crew.filter((c) => c.state === "running").length;
    const n = d.crew.length;
    return {
      key: "crew",
      title: "PIT CREW",
      short: "CREW",
      count: n,
      note: `${n} ${n === 1 ? "agent" : "agents"} · ${running} running`,
      body: () => this.crewRows(t, num, d, width),
    };
  }

  crewRows(t, num, d, width) {
    // Columns go as the pane narrows, calls first, then cache reads, then the
    // clock, so the agent keeps about 110 units.
    const showCalls = width >= 426;
    const showRead = width >= 386;
    const showTime = width >= 336;
    const cell = (w, el) => el.flex_none().w(w).text_right().whitespace_nowrap();
    const head = h_flex().flex_none().h(18).px(10).gap(6).items_center().text_size(9.5).text_color(t.dim)
      .child(div().flex_none().w(8))
      .child(div().flex_1().min_w(0).truncate().child("AGENT"))
      .child(cell(44, div()).child("OUT"))
      .child(cell(40, div()).child("CTX"))
      .when(showRead, (el) => el.child(cell(46, div()).child("C.READ")))
      .when(showCalls, (el) => el.child(cell(36, div()).child("CALLS")))
      .child(cell(26, div()).child("ERR"))
      .when(showTime, (el) => el.child(cell(54, div()).child("TIME")));
    // Newest first: the list opens at its top, where the running members are.
    const rows = d.crew.slice().reverse().map((c, i) => {
      const live = c.state === "running";
      // Running pulses green; done is a dim dot; parked, unfinished but idle, a dim ring.
      const light = div().flex_none().size(8).rounded(4)
        .when(live, (el) => el.bg(GREEN).loop("opacity", { from: 0.15, to: 1, period: 1000 }))
        .when(c.state === "done", (el) => el.bg(t.dim).opacity(0.6))
        .when(c.state === "parked", (el) => el.border(1).border_color(t.dim));
      const tools = c.top_tools.map((tool) => `${toolLabel(tool.name)} ${tool.calls}`).join(" · ");
      return h_flex().id(`crew-${c.id}`).flex_none().h(34).px(10).gap(6).items_center()
        .tooltip(crewTip(c))
        .when(i % 2 === 1, (el) => el.bg(t.foreground + "08"))
        .child(light)
        .child(v_flex().flex_1().min_w(0)
          .child(div().truncate().font_semibold().text_color(live ? t.foreground : t.muted).child(crewLabel(c)))
          .child(num(div().truncate().text_size(10).text_color(t.dim)).child([crewModel(c), tools].filter(Boolean).join(" · "))))
        .child(num(cell(44, div())).font_bold().child(tokens(c.totals.output)))
        // Its own context, coloured by its FUEL zone.
        .child(num(cell(40, div())).text_color(c.zone === "clear" ? t.muted : FUEL_ZONES[c.zone]?.[0] ?? t.muted)
          .child(tokens(c.context_used)))
        .when(showRead, (el) => el.child(num(cell(46, div())).text_color(t.muted).child(tokens(c.totals.cache_read))))
        .when(showCalls, (el) => el.child(num(cell(36, div())).child(String(c.tool_calls))))
        .child(num(cell(26, div())).text_color(c.errors > 0 ? RED : t.dim).when(c.errors > 0, (el) => el.font_bold()).child(String(c.errors)))
        .when(showTime, (el) => el.child(num(cell(54, div())).text_size(11.5).text_color(live ? YELLOW : t.dim).child(raceClock(c.clock_seconds))));
    });
    return { head, rows };
  }

  strategy(t, num, d, width) {
    const grand = d.grand_totals.output;
    const credited = d.skills.reduce((n, s) => n + s.output, 0);
    const n = d.skills.length;
    return {
      key: "strategy",
      title: "STRATEGY",
      count: n,
      note: `${n} ${n === 1 ? "skill" : "skills"} · ${grand > 0 ? percent(credited / grand) : "-"} of output`,
      body: () => this.strategyRows(t, num, d, width),
    };
  }

  strategyRows(t, num, d, width) {
    // Columns go as the pane narrows: how each skill started, the share bar,
    // the requests, then the share, so the skill keeps about 100 units.
    // Below 480, STARTED names only the kinds that started the skill.
    const showStarted = width >= 400;
    const everyKind = width >= 480;
    const showBar = width >= 290;
    const showReq = width >= 250;
    const showShare = width >= 210;
    const grand = d.grand_totals.output;
    // About 6.6 units a character at this size, as "typed 1 · model 0" fit 112.
    const startedW = Math.ceil(6.6 * Math.max(7, ...d.skills.map((s) => startedText(s, everyKind).length)));
    const cell = (w, el) => el.flex_none().w(w).text_right().whitespace_nowrap();
    const head = h_flex().flex_none().h(18).px(10).gap(6).items_center().text_size(9.5).text_color(t.dim)
      .child(div().flex_1().min_w(0).truncate().child("SKILL"))
      .when(showStarted, (el) => el.child(div().flex_none().w(startedW).child("STARTED")))
      .when(showReq, (el) => el.child(cell(30, div()).child("REQ")))
      .child(cell(44, div()).child("OUT"))
      .when(showShare, (el) => el.child(cell(showBar ? 84 : 34, div()).child(showBar ? "SHARE" : "%")));
    const rows = d.skills.map((s, i) => {
      const running = s.name === d.active_skill;
      const [skill, plugin] = skillLabel(s.name);
      const share = grand > 0 ? s.output / grand : 0;
      const crewShare = grand > 0 ? s.crew_output / grand : 0;
      return h_flex().id(`skill-${s.name}`).flex_none().h(20).px(10).gap(6).items_center()
        .tooltip(skillTip(s))
        .when(i % 2 === 1, (el) => el.bg(t.foreground + "08"))
        // The plugin tag takes only the room the name leaves, so it goes first.
        .child(h_flex().flex_1().min_w(0).gap(5).items_center()
          .when(running, (el) => el.child(div().flex_none().text_size(9).text_color(YELLOW).child("▶")))
          .child(div().min_w(0).truncate().font_semibold().text_color(running ? YELLOW : t.foreground).child(skill))
          .when(Boolean(plugin), (el) => el.child(div().flex_1().min_w(0).truncate().text_size(10).text_color(t.dim).child(plugin))))
        .when(showStarted, (el) => el.child(h_flex().flex_none().w(startedW).items_center().whitespace_nowrap().text_size(10.5).text_color(t.dim)
          .children(starts(s, everyKind).flatMap(([kind, count], j) => [
            div().child(`${j > 0 ? " · " : ""}${kind} `),
            num(div()).text_color(t.foreground).child(String(count)),
            ...(kind === "model" && s.errors > 0 ? [num(div().ml(4)).font_bold().text_color(RED).child(`✗${s.errors}`)] : []),
          ]))))
        .when(showReq, (el) => el.child(num(cell(30, div())).child(String(s.requests))))
        .child(num(cell(44, div())).font_bold().child(tokens(s.output)))
        .when(showShare, (el) => el.child(showBar
          ? h_flex().flex_none().w(84).gap(6).items_center()
            .child(this.bar(t, [[share - crewShare, TRACE], [crewShare, PAPAYA]], 7))
            .child(num(cell(32, div())).text_size(11).child(percent(share)))
          : num(cell(34, div())).text_size(11).child(percent(share))));
    });
    return { head, rows };
  }

  tower(t, num, d, width) {
    const calls = d.tools.reduce((n, tool) => n + tool.calls, 0);
    return {
      key: "tower",
      title: "TIMING TOWER",
      short: "TOWER",
      count: d.tools.length,
      note: `${calls} calls · ${d.tools.length} tools`,
      body: () => this.towerRows(t, num, d, width),
    };
  }

  towerRows(t, num, d, width) {
    // Columns go as the pane narrows: MAX, LAST, then AVG and the position.
    const showMax = width >= 370;
    const showLast = width >= 310;
    const showAvg = width >= 250;
    const cell = (w, el) => el.flex_none().w(w).text_right().whitespace_nowrap();
    const head = h_flex().flex_none().h(18).px(10).gap(6).items_center().text_size(9.5).text_color(t.dim)
      .when(showAvg, (el) => el.child(cell(16, div()).child("P")))
      .child(div().flex_1().min_w(0).truncate().child("TOOL"))
      .child(cell(38, div()).child("CALLS"))
      .child(cell(26, div()).child("ERR"))
      .when(showLast, (el) => el.child(cell(50, div()).child("LAST")))
      .when(showAvg, (el) => el.child(cell(50, div()).child("AVG")))
      .when(showMax, (el) => el.child(cell(50, div()).child("MAX")));
    const rows = d.tools.map((tool, i) => {
      const running = tool.in_flight > 0;
      return h_flex().flex_none().h(20).px(10).gap(6).items_center()
        .when(i % 2 === 1, (el) => el.bg(t.foreground + "08"))
        .when(showAvg, (el) => el.child(num(cell(16, div()).text_size(11).text_color(t.dim)).child(String(i + 1))))
        .child(h_flex().flex_1().min_w(0).gap(4).items_center()
          .when(running, (el) => el.child(div().flex_none().text_size(9).text_color(YELLOW).child("▶")))
          .child(div().min_w(0).truncate().font_semibold().text_color(running ? YELLOW : t.foreground).child(toolLabel(tool.name))))
        .child(num(cell(38, div())).child(String(tool.calls)))
        .child(num(cell(26, div())).text_color(tool.errors > 0 ? RED : t.dim).when(tool.errors > 0, (el) => el.font_bold()).child(String(tool.errors)))
        .when(showLast, (el) => el.child(num(cell(50, div())).text_color(tool.last_ms == null ? t.dim : sector(tool)).child(lapTime(tool.last_ms))))
        .when(showAvg, (el) => el.child(num(cell(50, div())).child(lapTime(tool.avg_ms))))
        .when(showMax, (el) => el.child(num(cell(50, div())).text_color(t.muted).child(lapTime(tool.max_ms))));
    });
    return { head, rows };
  }

  radio(t, num, d, width) {
    return {
      key: "radio",
      title: "TEAM RADIO",
      short: "RADIO",
      count: null,
      note: "tool calls · newest first",
      empty: "Radio silence",
      body: () => this.radioRows(t, num, d, width),
    };
  }

  radioRows(t, num, d, width) {
    // The time goes first as the pane narrows, then the duration.
    const showTime = width >= 330;
    const showDuration = width >= 250;
    // As wide as the longest tool name shown, about 7 units a letter.
    const longest = Math.max(0, ...d.radio.map((call) => toolLabel(call.tool).length));
    const toolWidth = Math.min(96, Math.max(36, longest * 7 + 4));
    const rows = d.radio.map((call, i) => {
      const status = RADIO[call.status] ?? RADIO.dnf;
      const running = call.status === "in_flight";
      return h_flex().flex_none().h(20).px(10).gap(6).items_center()
        .when(i % 2 === 1, (el) => el.bg(t.foreground + "08"))
        .when(showTime, (el) => el.child(num(div().flex_none().w(56).text_size(11).text_color(t.dim)).child(call.ts.slice(11, 19))))
        .child(div().flex_none().w(toolWidth).truncate().font_semibold().child(toolLabel(call.tool)))
        .child(div().flex_1().min_w(0).truncate().text_color(t.muted).child(call.summary || "·"))
        .child(div().flex_none().w(28).text_right().text_size(10.5).font_bold().text_color(status.color ?? t.dim).child(status.label))
        .when(showDuration, (el) => el.child(num(div().flex_none().w(50).text_right().whitespace_nowrap().text_size(11.5)).text_color(running ? YELLOW : t.foreground).child(lapTime(call.duration_ms))));
    });
    return { head: null, rows };
  }
}
