# avlt TUI: Settings screen, monitoring-only Home, line graphs

Estado: diseño aprobado en conversación (pendiente de revisión del documento).
Rama: `claude/vigilant-galileo-duu4jy` (PR zivko17/av-light-tools#3).
Builds on: `2026-11-29-avlt-tui-design.md` (phases 1–2 done).

## Why

The user tried the TUI on Windows (v0.2.0-beta.1) and wants it trimmed to what each
person actually uses:

- Home is for **monitoring only**. The Scan panel goes (scanning stays in tab 3).
- The Network and Latency graphs look poor: 1–2-row block sparklines, each series
  auto-scaled with no reference, so a 7 kb/s blip fills the bar and a 25 ms ping is
  a flat yellow wall. They want clearer, nicer graphs; they picked **style A (thin
  braille lines)** from the mockup (`2026-12-03-avlt-tui-settings-mockup/A-lineas.png`).
- Everything someone does not use should be hideable: Home panels, whole tabs and
  individual tools — from a **Settings screen** in the app, not only by editing a file.
- Off by default: the **calculators** and **NDI**.

Success: a fresh avlt.exe opens on a Home with only live monitoring, Tools without
calculators or NDI, and the user can switch anything on or off in a few keystrokes,
with the choice remembered next launch.

## Goals

1. Settings screen (approach 1 below) with sections: Home panels, Tabs, Tools,
   Latency targets, Appearance. Changes apply live and are saved to `avlt.toml`.
2. Home: no Scan panel; the panels reflow around whatever is hidden.
3. New line graphs (style A) on Home's Network, Latency and Traffic panels.
4. Defaults: calculators hidden, NDI hidden everywhere.

## Non-goals

- Reordering panels or tabs (hide/show only; order is fixed).
- Hiding things from the CLI: `avlt calc …`, `avlt ndi …` etc. keep working. Settings
  affect the TUI only.
- Themes/colours, new monitoring panels (audio meters, event log — discussed, later).
- Hiding the Settings screen itself or the Home tab.

## Anti-goals

- Losing a user's hand-written comments or other keys in `avlt.toml` when saving.
- A hidden item that can only be brought back by editing a file.
- Settings that silently fail to persist (an unwritable exe folder must be reported).

## Approaches considered

1. **Dedicated Settings screen** (chosen). Opened with `,` or `Ctrl+P → Settings`;
   not a numbered tab, so it can never hide itself. Sections on the left, checkboxes on
   the right, `Space` toggles, saved immediately. Everything hidden is still listed
   there, so it is always recoverable.
2. Edit in place (`h` on a panel/tool hides it). Fast, but hidden things vanish from
   every screen and are hard to find again.
3. Only `avlt.toml`, opened in Notepad from the app. Cheapest; not what was asked.

## Design

### Settings model (`avlt-core::config::TuiConfig`)

New tables under `[tui]`; every key optional, missing = default. Booleans, so a
hand-edited file stays readable and new items added later default sensibly.

```toml
[tui]
watch  = ["192.168.1.20"]   # existing
graphs = "braille"          # existing: "braille" | "block"; unset = auto

[tui.home]                  # default: all true
network = true
latency = true
system  = true
audio   = true
video   = true
traffic = true
edid    = true

[tui.tabs]                  # default: all true; Home cannot be hidden
network = true
scan    = true
system  = true
audio   = true
video   = true
edid    = true
tools   = true

[tui.tools]                 # keys = the CLI names; default true except below
subnet = false              # the 14 calculators default to false
# screen, ledwall, bitrate, avoip, projector, pixelpitch, brightness, viewangle,
# camera, audiobw, speaker, cable, dsp = false
media   = true
ndi     = false             # NDI hidden everywhere (see below)
backup  = true
search  = true
weather = true
timer   = true
```

`deny_unknown_fields` stays on (typos are still caught). Accessors such as
`TuiConfig::panel_visible(HomePanel)`, `tab_visible(Tab)`, `tool_visible(Tool)`,
`ndi_enabled()` keep the defaults in one place (core holds string keys; the TUI maps
its enums to them).

**NDI off** means: no NDI entry in Tools, no NDI block in the Video tab (the DISPLAYS
table takes the whole tab), no `NDI …` line in Home's Video panel, no NDI entries in
the command palette, and the NDI services feed is not polled.

### Saving

- Written to `avlt.toml` next to the exe with `toml_edit` (already in the registry
  cache; ~small), editing only the `[tui]` tables so comments and other keys survive.
  The file is created if missing. Note: creating it turns on portable mode (output to
  `<exe>\_OUTPUT`); the Settings screen says so in one line before the first save
  creates the file, and saves anyway.
- Saved on every change (no "Save" button). Read-modify-write each time so an
  external edit made meanwhile is not clobbered outside `[tui]`.
- Write failure (e.g. exe in Program Files): red notice `Settings not saved: <error>`;
  the change still applies for this session.

### Settings screen

Opened with `,` from any tab (not while a text field has focus) and from the palette
("Settings"). Full-screen overlay over the tab area, `Esc` closes.

```
╭ SETTINGS ───────────────────────────────────────────────────────────╮
│  Home panels      │  Tabs                                           │
│▸ Tabs             │   [x] Network                                   │
│  Tools            │   [x] Scan                                      │
│  Latency targets  │   [x] System                                    │
│  Appearance       │   [ ] Audio                                     │
│                   │   [x] Video                                     │
│                   │   [x] EDID                                      │
│                   │   [x] Tools                                     │
╰─ Space toggle · Tab/←→ section · ↑↓ move · Esc close · avlt.toml ───╯
```

- **Home panels**: Network, Latency, System, Audio, Video, Traffic, EDID.
- **Tabs**: Network … Tools (Home fixed, shown greyed). Hidden tabs leave the tab bar
  and the `1–8` numbers renumber over the visible ones; their palette entries go too.
- **Tools**: grouped like the Tools side list. A group row (`Calc (0/14)`) toggles the
  whole group; item rows toggle one tool. NDI row notes "also Video tab and Home".
  If every tool is hidden, the Tools tab shows "No tools enabled — press , to choose".
- **Latency targets**: the gateway (always first, not removable) then the `watch`
  list; `a` add (text input, host or IP), `d` delete, `Enter` edit. Applying restarts
  the ping feed.
- **Appearance**: Graphs: Auto / Lines (braille) / Blocks.
- Mouse: click a row to toggle it, click a section to select it (as elsewhere).

Changes apply at once: tab bar, Home layout, Tools list, Video tab, palette.
If the current tab is hidden, the app moves to Home. If the focused Home panel or
selected tool is hidden, focus moves to the first visible one.

### Home layout (monitoring only)

Scan panel removed (`s` on Home no longer scans; the Home footer loses `s scan`).
Panels sit in fixed rows; hidden panels drop out, the rest of the row shares its
width, empty rows disappear, and the last visible row takes the remaining height.

- Wide (≥ 140 cols): row 1 Network | Latency; row 2 System | Audio | Video;
  row 3 Traffic (62 %) | EDID (38 %).
- Narrow: row 1 Network | Latency; row 2 System | Audio; row 3 Video | EDID;
  row 4 Traffic (full width). (Today Traffic is missing below 140 cols, which is what
  the user's screenshot showed.)
- All panels hidden: Home shows "All panels are hidden — press , to choose".

### Graphs (style A)

As in `A-lineas.png`:

- One braille line per series (Chart with `Marker::Braille`, or the block marker when
  `graphs = "block"` / non-Windows-Terminal auto), faint dotted grid at top and half.
- **Window: last 5 minutes** everywhere; when the graph is narrower than the samples,
  each column shows the max of its bucket so short spikes survive.
- **Scale**: rounded up to 1-2-5 steps (`1, 2, 5, 10, 20, 50 … Mb/s`) from the window's
  peak, so even low traffic uses the height; label at top right (small panels) or a
  0 / half / top axis (Traffic).
- **Network panel**: text on the left (adapter, status, IPv4, `▼ RX now · peak`,
  `▲ TX now · peak`), RX (green) + TX (magenta) lines on the right, one scale.
- **Latency panel**: per target: name + current ms (coloured by `latency_level`),
  address, `min · avg · max`, `loss %`; line coloured per point by level; scale from
  the 95th percentile × 1.6 (1-2-5, min 2 ms) so one spike doesn't flatten the rest —
  spikes clip at the top; lost pings drawn as a dim red `╎` column.
- **Traffic panel**: big RX/TX lines with y axis, legend top right.

Histories become 300 samples (traffic 1/s, ping at its existing rate scaled to 5 min).

### Decisions settled after the builder check (designer's calls)

- **Palette and hidden things.** Hidden = gone from the TUI: a hidden tab drops every
  palette entry whose target lives in that tab (e.g. Network hidden → all `net …`
  entries that open a Network pane; actions such as `net flushdns` that run without
  the tab stay); a hidden tool drops its entry (so the default-off calculators are not
  in the palette until enabled). The palette always keeps "Settings".
- **Home panel whose tab is hidden** stays allowed (independent switches). `Enter` on
  it shows an info notice "<Tab> tab is hidden — press , to show it" instead of
  switching.
- **Feeds**: visibility is a rendering filter only; feeds keep running (they are
  cheap). Exception: NDI off stops the NDI services feed.
- **Latency targets**: `watch` becomes `Option<Vec<String>>`. Unset = `["1.1.1.1"]`
  (today's default). Settings shows 1.1.1.1 as a normal, deletable row; deleting every
  row saves `watch = []`, meaning gateway only. No gateway either → the Latency panel
  says "No targets — press , to add one".
- **History length**: shared histories go to 5 minutes (300 samples). Only Home's
  three panels are redrawn in style A; Network → Traffic keeps its chart but now spans
  5 min (title updated to "last 5 min"); other sparklines show their newest samples
  that fit, as today.
- **Broken `avlt.toml`**: if it failed to load at startup (or fails on re-read before a
  save), Settings still opens with the defaults but does not save; it shows a red
  notice "avlt.toml has an error — fix it before changing settings".

## Left to the builder

- Exact widget composition (custom braille raster vs `Chart`), as long as it looks like
  the mockup and respects the `graphs` setting.
- Text input reuse for Latency targets (the existing `widgets::input`).
- Test strategy follows the project: core unit tests for config parse/defaults/
  save round-trip (comments preserved); TestBackend snapshots for Settings, Home
  reflow and the graphs; README + `avlt.example.toml` updated; screenshots refreshed.
