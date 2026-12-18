# avlt TUI Settings, monitoring-only Home and line graphs — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Settings screen that hides Home panels, tabs and tools (calculators and NDI off by default, saved to `avlt.toml`), a Home without Scan that reflows around hidden panels, and style-A braille line graphs on Home.

**Architecture:** Core owns the settings model (`TuiConfig` with typed `[tui.home]`, `[tui.tabs]`, `[tui.tools]` tables, string-key accessors) and a comment-preserving `save_tui` (toml_edit). The TUI keeps one `TuiConfig` in `App`; `App::apply_config` pushes it to the screens, feeds and palette; a `visibility` module answers "is this tab/panel/tool/target shown". Graphs are one custom `LineGraph` widget (braille 2×4 dots, or half-block 1×2 when `graphs = "block"`).

**Tech Stack:** Rust 2024 workspace, ratatui 0.30.2 (crossterm), serde/toml 1.x, new dep `toml_edit 0.25` (resolves offline from the registry cache).

**Spec:** `docs/superpowers/specs/2026-12-03-avlt-tui-settings-design.md` (+ mockup `…-settings-mockup/A-lineas.png`). Earlier context: `docs/superpowers/specs/2026-11-29-avlt-tui-design.md`.

## Global Constraints

- `crates/avlt` keeps `#![forbid(unsafe_code)]`; no unsafe anywhere in this plan.
- UI text in English. Spanish only in docs/spec status lines.
- `[tui]` tables keep `deny_unknown_fields`; missing keys = defaults.
- Defaults: every Home panel and tab on; the 14 calculators off; `ndi` off; `media`, `backup`, `search`, `weather`, `timer` on.
- Home tab and the Settings screen can never be hidden.
- Settings affect the TUI only; CLI subcommands are unchanged.
- Settings key `,` (not while a text field has focus); palette entry titled `Settings`.
- Graph window 5 minutes: `TRAFFIC_HISTORY = 300`, `PING_HISTORY = 300` (both sampled every 1 s).
- Scales round up in 1-2-5 steps. Latency scale = `nice_ceil(p95 × 1.6)`, minimum 2 ms.
- Notices (exact copy): `Settings not saved: <error>` (Bad); `avlt.toml has an error — fix it before changing settings` (Bad); `<Tab title> tab is hidden — press , to show it` (Info); first save that creates the file: `Created avlt.toml next to avlt.exe (portable mode: output goes to _OUTPUT)` (Info).
- Empty states (exact copy): Home `All panels are hidden — press , to choose`; Tools `No tools enabled — press , to choose`; Latency `No targets — press , to add one`.
- Every task ends green on: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo clippy --workspace --all-targets --target x86_64-pc-windows-gnu -- -D warnings`, `cargo test --workspace`.

## Review Focus

1. Hand-written `avlt.toml` with comments, `[ip_profiles]` and other keys → saving from Settings keeps all of them byte-for-byte outside the `[tui…]` keys it sets (Task 1 test `save_keeps_comments_and_other_tables`).
2. `avlt.toml` broken (syntax error) at startup or edited badly while the app runs → Settings never overwrites it (Task 1 `save_refuses_unparsable_file`, Task 7 `settings_do_not_save_when_config_broken`).
3. The current tab, the focused Home panel or the selected tool gets hidden → the app moves to Home / first visible panel / first visible tool instead of drawing a hidden thing or panicking on an index (Tasks 2, 3, 4 tests named `hiding_current_*`).
4. Digits after hiding tabs: with Audio hidden, `5` opens Video and `8` does nothing; clicks on the header still hit the right tab (Task 2 `digits_follow_visible_tabs`, `click_on_renumbered_tab`).
5. A lost ping (timeout) inside the window → shows as a red `╎` column and counts in `loss %`, and never breaks min/avg/max (NaN must not leak into stats or scales) (Task 5 `history_ignores_nan_in_max`, Task 6 `latency_panel_shows_loss_column`).

---

### Task 1: Core settings model and comment-preserving save

**Files:**
- Modify: `crates/avlt-core/src/config.rs` (TuiConfig ~L33–50, tests)
- Modify: `crates/avlt-core/Cargo.toml`, `Cargo.toml` (workspace dep `toml_edit = "0.25"`), `Cargo.lock`
- Modify: `crates/avlt/src/tui/feeds.rs:155` (`watch_targets` for `Option`)

**Interfaces:**
- Produces:
  - `pub struct TuiConfig { pub watch: Option<Vec<String>>, pub graphs: Option<GraphStyle>, pub home: HomePanels, pub tabs: TabSet, pub tools: ToolSet }` (`#[serde(default, deny_unknown_fields)]`, derives as today + `Serialize` not needed).
  - `pub struct HomePanels { network, latency, system, audio, video, traffic, edid: bool }` — Default all `true`.
  - `pub struct TabSet { network, scan, system, audio, video, edid, tools: bool }` — Default all `true`.
  - `pub struct ToolSet { subnet, screen, ledwall, bitrate, avoip, projector, pixelpitch, brightness, viewangle, camera, audiobw, speaker, cable, dsp, media, ndi, backup, search, weather, timer: bool }` — Default per Global Constraints.
  - Each of the three: `pub const KEYS: &'static [&'static str]` (field names, declaration order), `pub fn get(&self, key: &str) -> Option<bool>`, `pub fn set(&mut self, key: &str, on: bool) -> bool` (false = unknown key). All `#[serde(default, deny_unknown_fields)]`.
  - `pub const DEFAULT_WATCH: &str = "1.1.1.1";` and `impl TuiConfig { pub fn watch_list(&self) -> Vec<String> }` (unset → `["1.1.1.1"]`, `Some(v)` → trimmed non-empty `v`).
  - `pub fn save_tui(exe_dir: &Path, tui: &TuiConfig) -> Result<SaveOutcome>`; `pub enum SaveOutcome { Updated, Created }`.
  - `watch_targets(cfg, gateway)` now uses `cfg.watch_list()` (gateway first, deduped); `Some(vec![])` + gateway → `[gateway]`; `Some(vec![])` + no gateway → `[]`.

- [ ] **Step 1: Write the failing tests** (in `config.rs` tests)

```rust
#[test] fn tui_defaults_hide_calculators_and_ndi() {
    let t = TuiConfig::default();
    assert!(t.home.traffic && t.tabs.audio && t.tools.media && t.tools.timer);
    assert!(!t.tools.subnet && !t.tools.dsp && !t.tools.ndi);
    assert_eq!(t.watch_list(), ["1.1.1.1"]);
}
#[test] fn tui_tables_parse_and_reject_typos() {
    let c: Config = toml::from_str("[tui.tabs]\naudio = false\n[tui.tools]\nndi = true\n").unwrap();
    assert!(!c.tui.tabs.audio && c.tui.tools.ndi && c.tui.tabs.video);
    assert!(toml::from_str::<Config>("[tui.tabs]\naudoi = false\n").is_err());
}
#[test] fn empty_watch_means_gateway_only() {
    let c: Config = toml::from_str("[tui]\nwatch = []\n").unwrap();
    assert!(c.tui.watch_list().is_empty());
}
#[test] fn keys_get_set_roundtrip() {
    let mut t = ToolSet::default();
    assert_eq!(ToolSet::KEYS.len(), 20);
    assert!(t.set("ndi", true)); assert_eq!(t.get("ndi"), Some(true));
    assert!(!t.set("nope", true)); assert_eq!(t.get("nope"), None);
}
#[test] fn save_creates_file_and_loads_back() { /* tempdir; tui with tabs.audio=false, watch=Some(["10.0.0.1"]), graphs=Some(Block); save_tui → Created; Config::load → equal tui */ }
#[test] fn save_keeps_comments_and_other_tables() {
    // file: "# my notes\niface = \"Ethernet 2\"  # wired\n\n[ip_profiles.\"stage\"]\naddress = \"10.10.0.50/16\"\n"
    // save_tui → Updated; text still contains "# my notes", "# wired", "[ip_profiles.\"stage\"]";
    // Config::load works and has iface Some("Ethernet 2") and the new tui values.
}
#[test] fn save_unset_watch_and_graphs_removes_keys() { /* file has [tui] watch=["a"] graphs="block"; save with None/None → loaded watch None, graphs None */ }
#[test] fn save_refuses_unparsable_file() { /* file "iface = \n"; save_tui → Err; file bytes unchanged */ }
```

- [ ] **Step 2: Run to see them fail**
Run: `cargo test -p avlt-core config::` — Expected: compile errors (`HomePanels`, `save_tui` missing).

- [ ] **Step 3: Implement** the types and `save_tui` in `config.rs`. Approach for `save_tui`: read file (NotFound → empty `toml_edit::DocumentMut`, outcome `Created`), parse with `toml_edit` (error → `Error::InvalidInput("<path>: <e>")`, nothing written); ensure `[tui]` table; set or remove `watch` (array of strings) and `graphs` (`"braille"`/`"block"`); for `home`/`tabs`/`tools` write every key of `KEYS` as a sub-table `tui.home` etc. (implicit-free real tables); write to `avlt.toml.tmp` then `std::fs::rename` over the file. Add `GraphStyle::as_str()`. Update `feeds.rs::watch_targets` and its tests to `watch_list()`.

- [ ] **Step 4: Run tests**
Run: `cargo test --workspace` — Expected: all pass (feeds watch tests updated: unset watch + gateway → `["192.168.1.1","1.1.1.1"]`).

- [ ] **Step 5: Commit** — `git commit -m "core: TUI visibility settings and comment-preserving save_tui"`

---

### Task 2: Visibility in the app — tabs, digits, header, palette, `apply_config`

**Files:**
- Create: `crates/avlt/src/tui/visibility.rs`
- Modify: `crates/avlt/src/tui/mod.rs` (module, pass `config_error.is_some()` to App), `app.rs` (App fields, `set_tab`, digits, `palette_entries`, `go_to`), `chrome.rs:47–105` (header from visible tabs)

**Interfaces:**
- Consumes: Task 1 `TuiConfig`, `TabSet`, `ToolSet`.
- Produces:
  - `visibility::tab_visible(cfg: &TuiConfig, tab: Tab) -> bool` (Home always true).
  - `visibility::visible_tabs(cfg: &TuiConfig) -> Vec<Tab>` (Tab::ALL order).
  - `visibility::tool_visible(cfg: &TuiConfig, tool: Tool) -> bool` (`Tool::Calc(k)` → key `k.cli_name()`; others `media`/`ndi`/`backup`/`search`/`weather`/`timer`).
  - `visibility::ndi_on(cfg: &TuiConfig) -> bool`.
  - `visibility::target_tab(t: &Target) -> Option<Tab>` — the tab `App::go_to` switches to for that target (`None` for targets that act in place, e.g. `Action::FlushDns`).
  - `visibility::target_visible(cfg: &TuiConfig, t: &Target) -> bool` — false if `target_tab` is hidden, if a `Target::Tool` tool is hidden, or if it is NDI-related (`Target::Video(VideoPane::Ndi*)`, `Action::LaunchNdi(_)`, `Target::Tool(Tool::Ndi)`) and NDI is off.
  - `App` fields `config: TuiConfig`, `config_broken: bool`, `config_dir: Option<PathBuf>` (None in tests unless set); `App::new(runner, config, admin, config_broken: bool)`.
  - `pub fn apply_config(&mut self, cfg: TuiConfig)` — stores, recomputes `marker` (`graph_marker(cfg.graphs, wt)`), moves to Home if the current tab is now hidden; later tasks add their screens/feeds here.
  - `pub fn config(&self) -> &TuiConfig`.
  - `fn tab_for_digit(&self, c: char) -> Option<Tab>` replaces `Tab::from_digit` in key handling; `chrome::header` takes `&[Tab]` and numbers by position.
  - `set_tab(tab)` on a hidden tab: posts Info notice `<Title> tab is hidden — press , to show it` and stays (covers Home `Enter`).

- [ ] **Step 1: Failing tests** (app.rs tests / visibility.rs tests)

```rust
#[test] fn digits_follow_visible_tabs() { /* cfg.tabs.audio=false; apply_config; key '5' → Tab::Video; key '8' → tab unchanged */ }
#[test] fn hiding_current_tab_goes_home() { /* set_tab(Audio); apply_config(audio hidden) → tab()==Home */ }
#[test] fn hidden_tab_is_not_entered_and_explains() { /* audio hidden; set_tab(Audio) → tab unchanged, notice text "Audio tab is hidden — press , to show it" */ }
#[test] fn header_lists_only_visible_tabs() { /* render 160x48, row 0 contains "5 Video" and not "Audio" */ }
#[test] fn click_on_renumbered_tab() { /* audio hidden; click on the drawn "Video" area → Tab::Video */ }
#[test] fn palette_drops_hidden_targets() {
    // defaults: no entry with Target::Tool(Tool::Calc(_)), none with group "ndi";
    // tabs.network=false: no entry whose target_tab == Some(Tab::Network); "net flushdns" entry still present
}
#[test] fn target_tab_matches_go_to() { /* for every palette entry with default-all-visible config (tools/ndi forced on): if target_tab(&e.target)==Some(t) then after go_to the app's tab()==t */ }
```

- [ ] **Step 2: Run** `cargo test -p avlt tui::` — Expected: compile failures.
- [ ] **Step 3: Implement** as in Interfaces. `palette_entries()` filters with `target_visible`. The existing `palette_lists_every_tool_and_ndi_app` test turns on all tools + NDI in its config first.
- [ ] **Step 4: Run** `cargo test --workspace` — PASS.
- [ ] **Step 5: Commit** — `tui: visible tabs, renumbered digits and header, palette filtered by settings`

---

### Task 3: Tools list and NDI follow the settings

**Files:**
- Modify: `crates/avlt/src/tui/screens/tools/mod.rs` (selection over visible tools ~L145–420, side list ~L577)
- Modify: `crates/avlt/src/tui/screens/video/mod.rs` (NDI block hidden), `screens/home/panels.rs:480–510` (NDI line), `feeds.rs` (NDI feed on/off), `app.rs::apply_config`

**Interfaces:**
- Consumes: Task 2 `tool_visible`, `ndi_on`, `App::apply_config`.
- Produces:
  - `ToolsScreen::set_visible(&mut self, tools: Vec<Tool>)` (the visible subset of `Tool::ALL`, in order); `sel` indexes this list; hidden selected tool → first visible.
  - `VideoScreen::set_ndi(&mut self, on: bool)` — off: DISPLAYS table fills the tab, `Tab` focus switch and NDI keys/footer/help entries gone, `open(VideoPane::Ndi*)` falls back to `Displays`.
  - `Feeds::set_ndi(&mut self, on: bool, runner: &Runner)` — off: stop polling and set `ndi` slot to `Slot::Loading`-free "off" (Home Video panel checks `ndi_on` and omits the line).
  - Home Video panel draws the NDI line only when `ndi_on`.

- [ ] **Step 1: Failing tests**

```rust
#[test] fn tools_default_list_has_no_calculators_or_ndi() { /* default cfg; render Tools tab; no "Subnet", no "NDI tools"; "Media jobs" and "Timer" present */ }
#[test] fn all_tools_hidden_shows_hint() { /* every ToolSet key false → "No tools enabled — press , to choose" */ }
#[test] fn hiding_current_tool_selects_first_visible() { /* select Timer; hide timer → selected is first visible tool */ }
#[test] fn ndi_off_hides_video_ndi_block_and_home_line() { /* default cfg: Video tab text lacks "Access Manager"; Home Video panel lacks "NDI" */ }
#[test] fn ndi_on_restores_it() { /* tools.ndi=true → both visible again */ }
```

- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test --workspace` — PASS.
- [ ] **Step 5: Commit** — `tui: tools list and NDI follow settings (calculators and NDI off by default)`

---

### Task 4: Home is monitoring only and reflows

**Files:**
- Modify: `crates/avlt/src/tui/screens/home/mod.rs` (drop `HomePanel::Scan`, `s` key, footer; new `layout`), `panels.rs` (remove `scan`), `home/tests.rs`, `app.rs` (Home render no longer needs `ScanState`; `apply_config` passes visibility)

**Interfaces:**
- Consumes: Task 1 `HomePanels`, Task 2 `apply_config`.
- Produces:
  - `HomePanel` = `Network, Latency, System, Audio, Video, Traffic, Edid` with `fn key(self) -> &'static str` (the `[tui.home]` key).
  - `HomeScreen::set_visible(&mut self, panels: Vec<HomePanel>)`; focus moves to the first visible if hidden; `Tab` cycles visible ones only.
  - `fn layout(area: Rect, visible: &[HomePanel]) -> Vec<(Rect, HomePanel)>`: rows wide (≥ `FULL_COLS`): `[Network, Latency]`, `[System, Audio, Video]`, `[Traffic 62, Edid 38]`; narrow: `[Network, Latency]`, `[System, Audio]`, `[Video, Edid]`, `[Traffic]`. Hidden panels drop out, remaining split the row evenly (Traffic/Edid keep 62/38 when both shown), empty rows vanish, rows before the last get `min(ROW_H, available/rows)` and the last row fills.
  - Empty: `All panels are hidden — press , to choose`.

- [ ] **Step 1: Failing tests**

```rust
#[test] fn home_has_no_scan() { /* render: no "SCAN"; key 's' → no Effect, scan not running */ }
#[test] fn narrow_home_shows_traffic() { /* 130x40: a "TRAFFIC" title is drawn */ }
#[test] fn layout_reflows_hidden_panels() {
    // wide 180x50, hide audio: System and Video each ~half of row 2;
    // hide traffic+edid: only 2 rows, the second fills to the bottom
}
#[test] fn hiding_current_panel_moves_focus() { /* focus Audio; hide audio → focus Network */ }
#[test] fn all_panels_hidden_message() { /* "All panels are hidden — press , to choose" */ }
```

- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** — PASS (update existing Home snapshots/tests that referenced Scan).
- [ ] **Step 5: Commit** — `tui: Home without Scan, panels reflow around hidden ones`

---

### Task 5: Graph primitives — 5-minute histories, lost pings, `LineGraph`

**Files:**
- Create: `crates/avlt/src/tui/widgets/line_graph.rs`
- Modify: `widgets/history.rs`, `widgets/mod.rs`, `feeds.rs` (constants, `PingTrack` pushes `f64::NAN` on timeout), `screens/network/ping.rs` and any reader of ping `hist` stats (skip NaN)

**Interfaces:**
- Produces:
  - `TRAFFIC_HISTORY = 300`, `PING_HISTORY = 300`.
  - `History`: `max()`/`as_u64()`/`spark()` ignore NaN (as_u64 maps NaN→0 already); new `pub fn values(&self) -> Vec<f64>` (oldest first, NaN kept); `pub fn stats(&self) -> Option<Stats>` with `pub struct Stats { pub min: f64, pub avg: f64, pub max: f64, pub p95: f64, pub loss_pct: f64 }` (over the window; `loss_pct` = NaN count / len × 100; `None` when empty or all NaN).
  - `pub fn nice_ceil(v: f64) -> f64` — smallest of 1,2,5×10ⁿ ≥ v (v ≤ 0 → 1).
  - `pub fn latency_top(s: &Stats) -> f64` = `nice_ceil(s.p95 * 1.6).max(2.0)`.
  - `pub enum SeriesColor { Fixed(Color), ByLatency }` (ByLatency: `latency_level` → GREEN/AMBER/RED from theme).
  - `pub struct Series<'a> { pub values: &'a [f64], pub color: SeriesColor }`
  - `pub struct LineGraph<'a> { pub series: Vec<Series<'a>>, pub top: f64, pub marker: Marker, pub grid: bool }` implementing `Widget`. Dot grid: braille 2×4 per cell when `marker == Marker::Braille`, else half-block 1×2 (`▀ ▄ █`). Newest sample at the right edge. When values > dot columns, each column = max of its bucket (a bucket with any NaN = lost). Each column joins vertically to the previous point (continuous line). Lost columns: `╎` in dim red over the full height. `grid`: faint `┈` on the top row and the middle row where no dot is drawn. Values clamp to `top`.

- [ ] **Step 1: Failing tests**

```rust
#[test] fn nice_ceil_steps() { assert_eq!(nice_ceil(0.0),1.0); assert_eq!(nice_ceil(3.0),5.0); assert_eq!(nice_ceil(43e6),50e6); assert_eq!(nice_ceil(10.0),10.0); }
#[test] fn history_ignores_nan_in_max() { /* push 1, NaN, 3 → max 3; stats min 1 max 3 avg 2 loss_pct ≈ 33.3 */ }
#[test] fn latency_top_from_p95() { /* values 20..=30 and one 84 → top 50 (p95≈30 ×1.6=48 → 50) */ }
#[test] fn line_graph_braille_newest_at_right() { /* 10x4 area, values [0, top] → rightmost cell non-blank braille, leftmost blank */ }
#[test] fn line_graph_bucket_keeps_spikes() { /* 600 values all 1 except one 100, area 10 wide braille → some cell in top row has dots */ }
#[test] fn line_graph_lost_column() { /* values with NaN last → rightmost column symbol "╎" */ }
#[test] fn line_graph_block_marker_uses_half_blocks() { /* Marker::Block → only " ▀▄█┈╎" symbols */ }
#[test] fn ping_timeout_pushes_nan() { /* PingTrack handling a timeout → hist.values().last() is NaN, lost+1 */ }
```

- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** `cargo test --workspace` — PASS (fix Network ping tab / scan track readers so NaN never reaches labels).
- [ ] **Step 5: Commit** — `tui: 5-minute histories, lost pings in history, LineGraph widget`

---

### Task 6: Home graphs in style A

**Files:**
- Modify: `crates/avlt/src/tui/screens/home/panels.rs` (`network`, `latency`, `traffic`), `screens/network/traffic.rs` (title "last 5 min"), `home/tests.rs`

**Interfaces:**
- Consumes: Task 5 `LineGraph`, `Series`, `SeriesColor`, `nice_ceil`, `latency_top`, `History::values/stats`; existing `rate_text`, `ping_value`.
- Produces (per spec "Graphs (style A)" and `A-lineas.png`):
  - **Network**: left text column 34 wide: Adapter, Status, IPv4, blank, `▼ RX <now>   peak <peak>`, `▲ TX <now>   peak <peak>`; right: `LineGraph` RX GREEN + TX MAGENTA, one `top = nice_ceil(max(rx_peak, tx_peak)).max(1e4)` (bit/s), `grid: true`, scale label (`rate_short`, e.g. `50 Mb/s`) top-right. Graph omitted when narrower than 16 cols.
  - **Latency**: per target block: `● <Gateway|host>  <now> ms`, address, `min · avg · max`, `loss %` (red when > 0); right: `LineGraph` `ByLatency`, `top = latency_top`, label `<top> ms`. Title hint `last 5 min · continuous ping`. No targets → `No targets — press , to add one`.
  - **Traffic**: legend `▼ RX <now>  ▲ TX <now>` right-aligned on the first row; y labels `0`, half, top (`rate_short`) in a 9-col gutter; `grid: true`; hint `last 5 min`.

- [ ] **Step 1: Failing tests**

```rust
#[test] fn network_panel_shows_now_peak_and_scale() { /* sample feeds rx peak 43e6 → text has "peak 43 Mb/s" and "50 Mb/s" */ }
#[test] fn latency_panel_shows_stats() { /* track with values → "min", "avg", "max", "loss 0.0 %" */ }
#[test] fn latency_panel_shows_loss_column() { /* last sample NaN → a "╎" in the panel; "loss" value red */ }
#[test] fn traffic_panel_axis_labels() { /* "0", top label and half label present */ }
```

- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** — `tui: Home Network, Latency and Traffic in braille line style`

---

### Task 7: Settings screen — sections, toggles, appearance, saving

**Files:**
- Create: `crates/avlt/src/tui/screens/settings.rs` (+ `settings/tests.rs` if > ~400 lines)
- Modify: `app.rs` (`,` key, overlay routing like `help`, render, palette entry, `go_to`), `palette.rs` (`Target::Settings`), `chrome.rs`/help text (`,  settings`), `mod.rs` (`config_dir = Some(cli::env::exe_dir())`)

**Interfaces:**
- Consumes: Task 1 `KEYS/get/set`, `save_tui`, `SaveOutcome`; Task 2 `apply_config`, `config_broken`; Task 3/4 tab/tool/panel titles.
- Produces:
  - `pub enum Section { HomePanels, Tabs, Tools, Latency, Appearance }` (that order; titles `Home panels`, `Tabs`, `Tools`, `Latency targets`, `Appearance`).
  - `pub struct SettingsScreen` with `pub fn open(&mut self)`, `pub fn is_open(&self) -> bool`, `pub fn handle(&mut self, k: KeyEvent, cfg: &mut TuiConfig) -> SettingsOutcome`, `pub fn on_mouse(&mut self, m: MouseEvent, cfg: &mut TuiConfig) -> SettingsOutcome`, `pub fn render(&mut self, f: &mut Frame, area: Rect, cfg: &TuiConfig)`, `pub fn text_focus(&self) -> bool`.
  - `pub enum SettingsOutcome { None, Changed, Close }`.
  - Keys: `↑↓` row, `Tab`/`←→` section, `Space`/`Enter` toggle, `Esc` close. Rows show `[x]`/`[ ]` + title; Home tab row greyed `[x] Home (always shown)`. Tools: group rows `Calc (n/14)`, `Media`, `NDI — also Video tab and Home`, `Utilities (n/4)` toggle the whole group; item rows indented. Appearance: one row `Graphs: Auto | Lines (braille) | Blocks`, `Space` cycles (Auto = `graphs` unset).
  - Footer: `Space toggle · Tab section · ↑↓ move · Esc close · saved to avlt.toml`.
  - App on `Changed`: `apply_config(cfg.clone())`; then if `config_broken` → notice `avlt.toml has an error — fix it before changing settings` (no write); else if `config_dir` is Some → `save_tui` → `Created` notice once / `Err(e)` → `Settings not saved: <e>`.

- [ ] **Step 1: Failing tests**

```rust
#[test] fn comma_opens_settings_not_in_text_fields() { /* ',' on Home → is_open; with a focused text field ',' types into it */ }
#[test] fn toggle_tab_applies_live() { /* open, section Tabs, move to Audio, Space → header lacks "Audio" */ }
#[test] fn calc_group_row_toggles_all_calculators() { /* Tools section, Space on "Calc (0/14)" → 14 calc keys true, row reads "Calc (14/14)" */ }
#[test] fn appearance_cycles_graph_style() { /* Auto → Lines → Blocks → Auto; cfg.graphs None → Some(Braille) → Some(Block) → None */ }
#[test] fn settings_save_to_config_dir() { /* tempdir config_dir; toggle → avlt.toml exists with "[tui.tabs]"; first save notice "Created avlt.toml…" */ }
#[test] fn settings_do_not_save_when_config_broken() { /* config_broken=true; toggle → applied live, no file written, notice text exact */ }
#[test] fn palette_has_settings() { /* palette entries contain title "Settings"; selecting it opens the screen */ }
#[test] fn click_toggles_row_and_selects_section() { /* click a section title → that section; click a row → toggled */ }
#[test] fn settings_render_snapshot() { /* 160x48 contains "SETTINGS", "Home panels", "[x]" */ }
```

- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** — PASS (help/footer test `help_and_footer_list_every_pane_keys` covers the new keys).
- [ ] **Step 5: Commit** — `tui: Settings screen (panels, tabs, tools, appearance) saved to avlt.toml`

---

### Task 8: Latency targets section and live feed restart

**Files:**
- Modify: `screens/settings.rs` (Latency section), `feeds.rs` (`Feeds::set_watch`), `app.rs::apply_config`

**Interfaces:**
- Consumes: Task 7 screen/outcomes, `widgets::input` (existing text input), Task 1 `watch_list`.
- Produces:
  - Latency rows: `Gateway (<ip or "none">)` greyed, then each `watch_list()` entry. Keys: `a` add (opens input; `Enter` commits trimmed non-empty, `Esc` cancels), `Enter` edit selected, `d` delete selected. Commit writes `cfg.watch = Some(list)` (also when the list becomes empty → `Some(vec![])`). Footer for this section adds `a add · Enter edit · d delete`.
  - `Feeds::set_watch(&mut self, cfg: &TuiConfig, runner: &Runner)` — restarts the ping job with the new `watch_targets` only if the target list changed (histories of unchanged hosts are kept).
  - `text_focus()` true while the input is open (digits, `q`, `,` go to the input).

- [ ] **Step 1: Failing tests**

```rust
#[test] fn add_edit_delete_targets() { /* add "10.0.0.5" → watch Some(["1.1.1.1","10.0.0.5"]); edit → replaced; delete both → Some([]) */ }
#[test] fn typing_digits_in_target_input_stays_in_settings() { /* 'a', type "192.168.1.20" → tab unchanged, input holds text */ }
#[test] fn set_watch_keeps_unchanged_histories() { /* feeds with tracks [gw, a]; set_watch to [gw, a, b] → gw/a hist len preserved */ }
```

- [ ] **Step 2: Run** — FAIL. **Step 3: Implement.** **Step 4: Run** — PASS.
- [ ] **Step 5: Commit** — `tui: edit latency targets from Settings; pings follow live`

---

### Task 9: Docs, example config, screenshots, spec status

**Files:**
- Modify: `README.md` (Settings section, `,` key, Home description, defaults: calculators/NDI off and how to enable), `avlt.example.toml` (`[tui.home]`, `[tui.tabs]`, `[tui.tools]` commented examples with defaults; `watch` semantics incl. `[]`), `docs/tui/*.png` (re-export via the existing `export_readme_screenshots` test + Playwright), add `docs/tui/settings.png`, spec `Estado:` line → `implementado`.

- [ ] **Step 1:** Update README and example; `cargo test -p avlt-core example_config_parses` (or the existing test that parses `avlt.example.toml` uncommented, if any — else add one: uncomment the `[tui…]` lines in a copy and `toml::from_str::<Config>` succeeds).
- [ ] **Step 2:** Regenerate screenshots (Home, Tools, Video, Settings) at deviceScaleFactor 2; check them visually.
- [ ] **Step 3:** Full verification commands from Global Constraints — all green.
- [ ] **Step 4: Commit** — `docs: settings screen, monitoring Home and new graphs`
