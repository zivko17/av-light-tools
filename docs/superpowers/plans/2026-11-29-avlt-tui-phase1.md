# avlt TUI — Fase 1: plan de implementación

> **Para agentes:** SUB-SKILL OBLIGATORIA: usa superpowers:subagent-driven-development (recomendado) o
> superpowers:executing-plans para ejecutar este plan tarea a tarea. Los pasos usan casillas (`- [ ]`).

**Objetivo:** `avlt` sin argumentos abre un TUI estilo netwatch con las pestañas Home, Scan, System y EDID
funcionando con datos reales, la paleta `Ctrl+P` y el resto de pestañas como "Coming soon". La GUI sigue en
`avlt gui`.

**Arquitectura:** módulo nuevo `crates/avlt/src/tui/` sobre las mismas funciones de `avlt-core`/`avlt-platform` que
usan el CLI y la GUI. El runner de trabajos de la GUI (`gui/task.rs`) se mueve a `crates/avlt/src/jobs.rs` con un
`Waker` genérico y lo comparten GUI y TUI. Cada pantalla es un struct de estado con métodos puros (testeados sin
terminal) más una función `render`. Lo que solo el bucle principal puede hacer (salir, portapapeles, abrir URL,
relanzar como admin) se devuelve como `Effect`.

**Stack:** Rust estable (edition 2024), `ratatui 0.30` con su backend crossterm, que ya trae
(`ratatui::crossterm`, sin dependencia directa de `crossterm`), Tokio (ya en el árbol) y la API `windows` para
portapapeles y ventana.

**Spec:** `docs/superpowers/specs/2026-11-29-avlt-tui-design.md` (léela entera). La referencia visual es
`docs/superpowers/specs/2026-11-29-avlt-tui-mockup/*.png`. `mockup.rs`, en esa misma carpeta, enseña cómo se dibujó
cada panel con ratatui (layouts, `Chart` braille, `Sparkline`, barras `━`), pero está escrito para ratatui 0.29 con
datos ficticios: se copia la forma, no el código.

## Restricciones globales

- Un solo `avlt.exe` Windows x64, sin DLLs. `#![forbid(unsafe_code)]` sigue en `crates/avlt`; el `unsafe` va solo
  en `avlt-platform`, con comentario `// SAFETY:` como el resto del crate.
- Lints del workspace: sin `unwrap()`/`expect()` fuera de tests. CI: `cargo fmt --all --check`,
  `cargo clippy --workspace --all-targets --locked -- -D warnings` y `cargo test --workspace --locked`, en Linux y
  Windows.
- Toda lógica de pantalla se testea en Linux. Allí las funciones de plataforma devuelven `Error::Unsupported`, y cada
  panel que dependa de una dibuja `Not supported on this system` sin entrar en pánico.
- Textos de la app, código y comentarios en inglés.
- El CLI no cambia: mismos subcomandos, `--json` y códigos de salida. `avlt net scan` produce la misma salida que hoy.
- Seguridad, igual que el CLI: confirmación para todo lo que cambia el sistema; comprobación de admin; los procesos
  `critical` o `is_protected_process` no se cierran nunca desde el TUI; EDID solo lectura; nunca sobrescribir
  archivos (sufijo `_1`, `_2`…).
- La UI nunca espera a la plataforma: toda llamada a `avlt-platform` corre en el `Runner`.
- La terminal se restaura siempre al salir: `q`, `Ctrl+C`, error o pánico (el release usa `panic = "abort"`).
- Tamaño mínimo 100×30, layout completo desde 140 columnas, referencia visual 170×48 (terminal maximizada).
- Paleta de colores (hex exactos de la spec): fondo `#0A0D13`, borde `#2C3644`, texto `#D0D8E2`, apagado `#6C7888`,
  tenue `#34404C`, cian `#56D6E8`, verde `#76DE80`, ámbar `#F2C052`, rojo `#F66666`, magenta `#C884F4`, azul
  `#689CFC`, selección `#14303C`.
- Commits pequeños, al menos uno por tarea, en `claude/vigilant-galileo-duu4jy`. Sin PR salvo que el usuario la pida.
  Los mensajes de commit acaban con las líneas de atribución que dé la sesión.

## Foco de revisión

Las cinco situaciones que la spec implica y que más probablemente fallen en uso real. Cada una tiene su test en la
tarea indicada.

1. **PC sin red o adaptador sin IPv4:** Home y Scan muestran "No network adapter with IPv4", el escaneo no arranca y
   no hay pánico. (Tareas 9 y 10)
2. **Terminal redimensionada por debajo de 100×30 a mitad de uso, o diálogo/paleta abiertos en una terminal pequeña:**
   se ve el aviso de tamaño y al volver a agrandarla el estado sigue intacto. Los diálogos se recortan al área y no
   desbordan el buffer. (Tareas 7 y 8)
3. **Teclas mientras un campo de texto tiene el foco:** escribir `q`, `1`–`8`, `k` o `s` dentro del filtro, del rango
   de escaneo o de la paleta escribe la letra; no sale, no cambia de pestaña, no cierra procesos ni escanea. (Tareas 7,
   8 y 11)
4. **Lista vacía o que cambia bajo la selección** (proceso que desaparece entre muestras, filtro sin resultados,
   escaneo nuevo con menos hosts): la selección se ajusta al último elemento o a ninguno y `k`/`Enter` no actúan sobre
   un elemento distinto del que se ve. (Tareas 6 y 11)
5. **EDID truncado o sin bloque base** (proyector con EDID roto, `.bin` de 100 bytes): la pestaña EDID muestra lo que
   haya, los problemas de `edid.problems` y el hex anotado sin pánico. (Tareas 4 y 12)

---

### Task 1: Runner de trabajos compartido (`jobs.rs`)

**Archivos:**
- Mover: `crates/avlt/src/gui/task.rs` → `crates/avlt/src/jobs.rs` (con `git mv`, para conservar el historial)
- Modificar: `crates/avlt/src/main.rs` (`mod jobs;`), `crates/avlt/src/gui/mod.rs`, y los `use super::task::…` de
  `gui/{edid,media,ndi,net,sys,widgets}.rs`

**Interfaces:**
- Produce (en `crate::jobs`):
  - `pub trait Wake: Send + Sync + 'static { fn wake(&self); }`
  - `pub type Waker = std::sync::Arc<dyn Wake>`
  - `pub struct NoWake;` (implementa `Wake` sin hacer nada; para tests)
  - `Runner::new(waker: Waker, thread_name: &'static str) -> Result<Runner>`
  - El resto sin cambios de nombre ni firma: `Sender<M>`, `Job<M>`, `Runner::{spawn, spawn_blocking, run,
    cancel_all}`, `Status<T>`, `Msg<T>`, `Task<T>`, `LiveMsg<S>`, `Live<S>`, `EXIT_GRACE`.
- La GUI implementa `Wake` para un `struct EguiWake(egui::Context)` en `gui/mod.rs`, que llama a
  `ctx.request_repaint()`.

- [ ] **Paso 1:** `git mv crates/avlt/src/gui/task.rs crates/avlt/src/jobs.rs`. Sustituye `Repaint` por
  `Waker`/`Wake`. `Sender::send` llama a `self.waker.wake()` donde antes llamaba a `repaint.request()`. El nombre del
  hilo pasa a ser el parámetro `thread_name`. Quita `use eframe::egui` del archivo.
- [ ] **Paso 2:** Los tests que ya tenía `task.rs` usan `Runner::new(Arc::new(NoWake), "test")` y deben seguir
  pasando sin más cambios. Añade `wake_is_called_on_send`: un `Wake` de test con un `AtomicUsize` comprueba que
  `send` lo incrementa.
- [ ] **Paso 3:** Adapta `gui/` (`EguiWake`; `Runner::new(Arc::new(EguiWake(cc.egui_ctx.clone())),
  "avlt-gui-worker")`).
- [ ] **Paso 4:** `cargo test -p avlt` y `cargo clippy --workspace --all-targets -- -D warnings` → todo verde.
- [ ] **Paso 5:** Commit `jobs: move the GUI task runner to a shared module with a generic waker`.

### Task 2: Configuración `[tui]` y nivel de latencia (avlt-core)

**Archivos:**
- Modificar: `crates/avlt-core/src/config.rs`, `crates/avlt-core/src/net/format.rs`, `avlt.example.toml`

**Interfaces:**
- Produce:
  - `pub struct TuiConfig { pub watch: Vec<String>, pub graphs: Option<GraphStyle> }` (`Default`, `Deserialize`,
    `#[serde(default, deny_unknown_fields)]`)
  - `pub enum GraphStyle { Braille, Block }` (`#[serde(rename_all = "lowercase")]`)
  - campo `pub tui: TuiConfig` en `Config`
  - `avlt_core::net::format::latency_level(ms: f64) -> avlt_core::sys::format::Level` (> 1.5 → `Warn`,
    > 30 → `Bad`, si no `Good`)

- [ ] **Paso 1: Tests que fallan** en `config.rs`:
  - `tui_section_parses`: `"[tui]\nwatch = [\"192.168.1.20\", \"resolume\"]\ngraphs = \"block\"\n"` da
    `watch == ["192.168.1.20", "resolume"]` y `graphs == Some(GraphStyle::Block)`.
  - `tui_section_is_optional`: un TOML sin `[tui]` da `TuiConfig::default()` (watch vacío, graphs `None`).
  - `tui_rejects_unknown_key`: `"[tui]\ncolour = 1\n"` es error.

  En `net/format.rs`: `latency_level_thresholds`, que comprueba 0.6 → Good, 1.5 → Good, 1.6 → Warn, 30.0 → Warn,
  30.1 → Bad.
- [ ] **Paso 2:** `cargo test -p avlt-core tui_ latency_level` → falla (no compila).
- [ ] **Paso 3:** Implementa. En `avlt.example.toml`, añade la sección comentada:

  ```toml
  # [tui]
  # watch = ["192.168.1.20", "1.1.1.1"]   # latency targets on Home (default: gateway + 1.1.1.1)
  # graphs = "braille"                   # or "block"; default: braille in Windows Terminal, block elsewhere
  ```
- [ ] **Paso 4:** `cargo test -p avlt-core` → verde.
- [ ] **Paso 5:** Commit `core: [tui] config section and latency level`.

### Task 3: Carga por núcleo en la telemetría

**Archivos:**
- Modificar: `crates/avlt-core/src/sys/model.rs` (`Telemetry`), `crates/avlt-platform/src/sys/telemetry.rs`, y los
  sitios que construyen `Telemetry` en tests (`grep -rn "Telemetry {" crates`)

**Interfaces:**
- Produce: campo `pub cpu_per_core: Vec<f64>` en `Telemetry`. Es la carga 0–100 de cada CPU lógica en el orden de
  `sysinfo::System::cpus()`. Va con `#[serde(skip_serializing_if = "Vec::is_empty")]`, para que
  `avlt sys tele --json` solo cambie en Windows, donde añade la clave.

- [ ] **Paso 1:** Test en `avlt-core` (`telemetry_json_omits_empty_cores`): un `Telemetry` con `cpu_per_core` vacío
  serializa sin la clave `cpu_per_core`; con `vec![10.0, 20.0]`, la incluye.
- [ ] **Paso 2:** Implementa el campo. En `Sampler::sample` (Windows) se rellena desde `self.sys.cpus()` con
  `cpu_usage()` limitado a 0–100. La versión fuera de Windows no cambia (`Unsupported`).
- [ ] **Paso 3:** `cargo test --workspace` en verde, más `cargo check --target x86_64-pc-windows-gnu -p avlt-platform`
  si el target está instalado. Si no lo está, lo comprueba el CI de Windows.
- [ ] **Paso 4:** Commit `telemetry: per-core CPU load`.

### Task 4: Hex anotado del EDID (avlt-core)

**Archivos:**
- Crear: `crates/avlt-core/src/edid/annotate.rs` (y `pub mod annotate;` en `edid/mod.rs`)

**Interfaces:**
- Produce:
  - `pub struct Span { pub offset: usize, pub len: usize, pub label: String }`
  - `pub fn annotate(edid: &Edid) -> Vec<Span>`, ordenado por `offset`, sin solapes y sin salirse de `edid.raw.len()`.

Etiquetas del bloque base: `header` (0, 8), `manufacturer <ID> product <hex4>` (8, 4), `serial` (12, 4),
`week <w> <year>` (16, 2), `EDID <ver>` (18, 2), `input` (20, 5), `chromaticity` (25, 10), `established timings`
(35, 3), `standard timings` (38, 16). Para cada descriptor (54, 72, 90 y 108, de 18 bytes): `DTD <n> <w>×<h> @ <hz>`
si es una temporización, `range <min>-<max> Hz` (0xFD), `name "<texto>"` (0xFC), `serial "<texto>"` (0xFF) o
`descriptor` en otro caso. Luego `extensions <n>` (126, 1) y `checksum <✓|✗>` (127, 1). Cada bloque de extensión
lleva una sola etiqueta `<kind> extension` (offset `128*i`, 127 bytes) más su `checksum` (1 byte).

- [ ] **Paso 1: Tests que fallan** (usa los EDID de prueba que ya hay en `edid/` o `tests/`; busca con
  `grep -rn "fn sample_edid\|include_bytes" crates/avlt-core/src/edid`):
  - `annotate_base_block_labels`: el span en 0 es `header` con len 8; el span en 127 empieza por `checksum`.
  - `annotate_first_dtd_has_resolution`: el span en 54 contiene la resolución nativa de ese EDID.
  - `annotate_truncated_is_safe`: `decode(&raw[..100])` da spans que cumplen `offset + len <= 100`, sin pánico.
  - `annotate_empty`: `decode(&[])` da un `Vec` vacío.
  - `annotate_spans_do_not_overlap`: en un EDID con extensión CTA, cada `offset` es mayor o igual que el
    `offset + len` del anterior.
- [ ] **Paso 2:** `cargo test -p avlt-core annotate` → falla.
- [ ] **Paso 3:** Implementa con los datos ya decodificados de `edid.base` (`timings`, `range`, `monitor_name`,
  `serial_text`), sin volver a parsear bytes salvo para el tag de cada descriptor.
- [ ] **Paso 4:** `cargo test -p avlt-core` → verde.
- [ ] **Paso 5:** Commit `edid: annotate raw bytes for the hex view`.

### Task 5: Escaneo en streaming (avlt-platform)

**Archivos:**
- Modificar: `crates/avlt-platform/src/net/icmp.rs`, `crates/avlt-platform/src/net/mod.rs`

**Interfaces:**
- Produce:
  - `pub enum ScanEvent { Progress { done: usize, total: usize }, Alive { ip: Ipv4Addr, latency_ms: u64 },
    Resolved(ScanHost) }` en `avlt_platform::net`
  - `pub async fn scan_stream(network: Ipv4Addr, prefix: u8, on_event: impl FnMut(ScanEvent)) -> Result<ScanResult>`
  - `pub async fn sweep_each(targets: &[Ipv4Addr], timeout: Duration, concurrency: usize,
    on_reply: impl FnMut(usize, usize, Option<(Ipv4Addr, Duration)>)) -> Vec<(Ipv4Addr, Duration)>` en `icmp.rs`
- `sweep` pasa a llamar a `sweep_each`, y `scan` a `scan_stream` (que reenvía solo `Progress` a su `progress`). Ni
  sus firmas ni su salida cambian.

`scan_stream` emite un `Alive` por cada respuesta, en el momento en que llega. Al terminar el barrido lee la tabla de
vecinos una sola vez, lanza el DNS inverso y emite un `Resolved` por host, con todos los campos, cuando su nombre
llega o vence el timeout. Después devuelve el `ScanResult` completo, igual que `scan`.

- [ ] **Paso 1: Tests que fallan:**
  - `sweep_each_reports_every_target` (Linux; ahí `ping` devuelve siempre `None`): con 5 objetivos, `on_reply` se
    llama 5 veces, `done` va de 1 a 5, `total == 5` siempre y el resultado está vacío.
  - `scan_stream_is_unsupported_off_windows` (`#[cfg(not(windows))]`): devuelve `Err(Error::Unsupported)` y no
    llega a llamar a `on_event`.
- [ ] **Paso 2:** `cargo test -p avlt-platform sweep_each scan_stream` → falla.
- [ ] **Paso 3:** Implementa. Los tests que ya existían de `scan`/`sweep` deben seguir pasando.
- [ ] **Paso 4:** `cargo test --workspace` → verde. `cargo test -p avlt --test cli_net` (salida de `net scan` sin
  cambios) → verde.
- [ ] **Paso 5:** Commit `net: streaming scan events for live UIs`.

### Task 6: Portapapeles y maximizar consola (avlt-platform)

**Archivos:**
- Crear: `crates/avlt-platform/src/clipboard.rs` (`pub mod clipboard;` en `lib.rs`)
- Modificar: `crates/avlt-platform/src/console.rs`, `crates/avlt-platform/Cargo.toml` (features de `windows`:
  `Win32_System_DataExchange`, `Win32_System_Memory`, `Win32_System_Ole`; añade solo las que pida el compilador)

**Interfaces:**
- Produce:
  - `avlt_platform::clipboard::set_text(text: &str) -> Result<()>`. Usa `CF_UNICODETEXT`, terminado en NUL, y cierra
    siempre el portapapeles. Fuera de Windows devuelve `Err(Error::Unsupported)`.
  - `avlt_platform::console::maximize_window() -> bool`. Llama a `ShowWindow(GetConsoleWindow(), SW_MAXIMIZE)` y
    devuelve `false` si no hay ventana o falla. Fuera de Windows devuelve `false`. Nunca da error.

- [ ] **Paso 1:** Tests con `#[cfg(not(windows))]`: `set_text_unsupported_off_windows` y
  `maximize_is_false_off_windows`.
- [ ] **Paso 2:** Implementa las dos. Antes de `GetConsoleWindow`, la función comprueba `owns_console_alone()`, y el
  que la llama también, así que nunca toca una terminal que ya estaba abierta.
- [ ] **Paso 3:** `cargo test -p avlt-platform` en verde. El CI de Windows compila la versión real.
- [ ] **Paso 4:** Commit `platform: clipboard text and console maximize`.

### Task 7: Base del TUI: tema, widgets, terminal y bucle

**Archivos:**
- Modificar: `Cargo.toml` (workspace: `ratatui = "0.30.2"`), `crates/avlt/Cargo.toml` (`ratatui.workspace = true`),
  `crates/avlt/src/main.rs`, `crates/avlt/src/cli/mod.rs`
- Crear:
  - `crates/avlt/src/tui/mod.rs`: `run()`, la terminal y el bucle
  - `tui/event.rs`
  - `tui/theme.rs`
  - `tui/app.rs`: `App`, `Tab`, cabecera, pie, tamaño, ayuda y placeholders
  - `tui/widgets/mod.rs`, con un archivo por widget: `panel.rs`, `bar.rs`, `history.rs`, `input.rs`, `list.rs`

**Interfaces:**
- Consume: `jobs::{Runner, Wake, Waker}` (Task 1); `Config::tui` (Task 2); `console::maximize_window` (Task 6).
- Produce:
  - `tui::run() -> avlt_core::Result<()>`.
  - `tui::event::Event { Key(KeyEvent), Mouse(MouseEvent), Resize(u16, u16), Tick, Wake }`, y
    `struct ChannelWake(std::sync::mpsc::Sender<Event>)`, que implementa `Wake` enviando `Event::Wake`.
  - `tui::app::Tab { Home, Network, Scan, System, Audio, Video, Edid, Tools }` con `ALL: [Tab; 8]`,
    `title(self) -> &'static str` (`"Home"`, `"Network"`, `"Scan"`, `"System"`, `"Audio"`, `"Video"`, `"EDID"`,
    `"Tools"`) y `from_digit(c: char) -> Option<Tab>`.
  - `tui::app::Effect { Quit, Copy(String), OpenUrl(String), RelaunchAdmin }`.
  - `tui::app::Cx<'a> { pub runner: &'a Runner, pub admin: bool, pub effects: Vec<Effect>,
    pub notice: Option<Notice> }`.
  - `Notice { text: String, level: Level }`. El pie la muestra en lugar de las teclas durante 4 s.
  - `App::new(runner: Runner, config: TuiConfig, admin: bool) -> App`
  - `App::handle(&mut self, ev: Event) -> Vec<Effect>`
  - `App::render(&mut self, f: &mut Frame)`
  - `App::text_focus(&self) -> bool`: un campo de texto tiene el foco; entonces solo `Esc`, `Enter` y `Ctrl+…` son
    globales.
  - `theme`:
    - constantes `BG, BORDER, FG, DIM, FAINT, CYAN, GREEN, AMBER, RED, MAGENTA, BLUE, SEL` (hex de "Restricciones
      globales")
    - `level_color(Level) -> Color`
    - `graph_marker(style: Option<GraphStyle>, wt_session: bool) -> ratatui::symbols::Marker`: si
      `style == Some(Block)` → `HalfBlock`; si `Some(Braille)` → `Braille`; si `None`, `Braille` cuando
      `wt_session` y `HalfBlock` si no.
    - `MIN_SIZE: (u16, u16) = (100, 30)` y `FULL_COLS: u16 = 140`
  - `widgets`:
    - `panel(title: &str, color: Color, hint: Option<&str>) -> Block<'static>`: borde redondeado, título en negrita
      en su color, pista abajo a la derecha en `DIM`
    - `bar(ratio: f64, width: u16, color: Color) -> Vec<Span<'static>>`: `━` relleno + `━` en `FAINT`, ratio limitado
      a 0–1
    - `History { cap: usize, .. }` con `push(f64)`, `points() -> Vec<(f64, f64)>` y `as_u64() -> Vec<u64>`
    - `TextInput` con `value()`, `handle(KeyEvent) -> InputOutcome { Changed, Submit, Cancel, Ignored }` y cursor
    - `ListState` con `select_next/prev/page/home/end(len)` y `clamp(len)`

**Ciclo de vida** (en `tui/mod.rs`):

1. `ratatui::init()`: raw mode, pantalla alternativa y un panic hook que restaura.
2. `execute!(stdout, EnableMouseCapture)`.
3. Envuelve el panic hook que instaló ratatui para que antes ejecute `DisableMouseCapture`.
4. Un `TerminalGuard` con `Drop` llama a `restore_to(&mut io::stdout())` y a `ratatui::restore()`.
5. `pub(crate) fn restore_to(w: &mut impl Write) -> io::Result<()>` emite, en este orden, `DisableMouseCapture`,
   `LeaveAlternateScreen` y `cursor::Show`.

Un hilo lee `crossterm::event::read()` y lo envía al `mpsc::Sender<Event>`. Otro hilo envía `Tick` cada 250 ms. El
bucle bloquea en `recv()`, aplica el evento con `App::handle`, ejecuta los `Effect` y dibuja. Coalesce: si llegan
varios eventos seguidos, los aplica todos y dibuja una sola vez.

Efectos:

- `Quit`: sale del bucle.
- `Copy`: `clipboard::set_text` y luego un `Notice` "Copied …" o el error.
- `OpenUrl`: `avlt_platform::sys::open_path(Path::new(&url))`.
- `RelaunchAdmin`: `admin::relaunch_elevated(&["tui"])`. Si funciona, `Quit`; si falla, un `Notice`.

**Arranque** (en `main.rs`/`cli/mod.rs`):

- Nueva variante `Command::Tui` ("Open the terminal interface"); `cli::run` la envía a `crate::tui::run()`.
- Sin subcomando:
  - si `owns_console_alone()`: primero `maximize_window()` y después `tui::run()`;
  - si stdout es terminal (`IsTerminal`): `tui::run()`;
  - si no: la ayuda, como hoy.
- `avlt gui` no cambia.

**Teclas globales** (salvo con `text_focus()`):

| Tecla | Acción |
|---|---|
| `1`–`8` | pestaña |
| `Ctrl+P` o `:` | paleta (Task 8) |
| `?` | ayuda |
| `q` | salir (si hay trabajos en marcha pide confirmación con el diálogo de Task 8; hasta entonces sale directo) |
| `Ctrl+C` | salir siempre, en cualquier contexto |
| clic en el nombre de una pestaña | cambia a ella (el área de cada pestaña se recuerda al dibujar la cabecera) |

Ratón en las pantallas: `App` envía los `Event::Mouse` a la pantalla activa con
`fn on_mouse(&mut self, ev: MouseEvent, cx: &mut Cx)`. Cada pantalla recuerda en `render` el `Rect` de sus listas.
La rueda mueve la selección ±3; el clic izquierdo dentro de una lista selecciona la fila bajo el cursor (teniendo en
cuenta la cabecera y el desplazamiento); el clic en un botón de `Confirm` lo activa (Task 8).

**Placeholders:** las pestañas sin pantalla todavía (Network, Audio, Video y Tools; en esta tarea también Home, Scan,
System y EDID) dibujan un panel centrado con `"Coming soon in the terminal UI."`, `"Use avlt gui for now."` y el
comando CLI equivalente:

| Pestaña | Comando |
|---|---|
| Network | `avlt net --help` |
| Audio | `avlt sys audio` |
| Video | `avlt sys monitors` / `avlt ndi --help` |
| Tools | `avlt calc --help` / `avlt media --help` / `avlt util --help` |

Las Tasks 9–12 sustituyen los suyos.

- [ ] **Paso 1: Tests que fallan.** Pon en `tui/test_util.rs` (`#[cfg(test)]`) una función `draw(app, w, h) -> String`
  con `TestBackend` que devuelve el buffer como texto, una línea por fila.
  - `theme::graph_marker_rules`: cubre las 4 combinaciones descritas arriba.
  - `widgets::bar_clamps`: con `ratio` -0.5, 0, 0.5 y 1.7, y ancho 10, el número de `━` en color (sin `FAINT`) es
    0, 0, 5 y 10.
  - `widgets::history_caps`: con `cap` 3, empujar 1, 2, 3 y 4 da `points() == [(0,2),(1,3),(2,4)]`.
  - `widgets::list_clamp`: con `len` 0 la selección es `None`; con la selección en 9 y `len` 3, queda en 2.
  - `widgets::input_edits`: escribir "ab", Backspace y "c" da "ac"; `Enter` da `Submit`; `Esc` da `Cancel`.
  - `app::digits_switch_tabs`: `Key('3')` deja `Tab::Scan` activa.
  - `app::digits_ignored_with_text_focus`: con un `TextInput` enfocado (usa la ayuda de Task 8 o un campo de prueba
    del placeholder), `Key('3')` no cambia de pestaña.
  - `app::q_quits`: `Key('q')` devuelve `[Effect::Quit]`.
  - `app::ctrl_c_always_quits`: devuelve `[Effect::Quit]` también con el foco en un texto.
  - `app::header_and_footer_render`: `draw(app, 170, 48)` contiene `"◆ avlt"`, `"1 Home"`, `"8 Tools"` y
    `"Ctrl+P"`.
  - `app::small_terminal_warning`: `draw(app, 99, 30)` contiene `"Enlarge the window (100×30 min)"` y no contiene
    `"1 Home"`. Después, `draw(app, 170, 48)` vuelve a mostrar la cabecera con la misma pestaña activa.
  - `app::placeholder_shows_cli_hint`: en `Tab::Network` aparece `"avlt net --help"`.
  - `app::renders_at_all_sizes`: sin pánico a 100×30, 140×40, 170×48 y 200×60.
  - `mod::restore_sequence`: `restore_to(&mut Vec<u8>)` contiene `"\x1b[?1049l"` y `"\x1b[?25h"`.
- [ ] **Paso 2:** `cargo test -p avlt tui::` → falla.
- [ ] **Paso 3:** Implementa lo anterior. La cabecera sigue la maqueta: insignia `" ◆ avlt "` (texto `BG` sobre
  `CYAN`, negrita); la pestaña activa con fondo `SEL`; a la derecha `hostname · ● Administrator|Standard user · HH:MM:SS`
  (el hostname con `std::env::var("COMPUTERNAME")`, que en Linux da `-`).
- [ ] **Paso 4:** `cargo test -p avlt` y clippy → verde. Comprobación manual en Linux: `cargo run -p avlt` en una
  terminal abre el TUI, `1`–`8` cambian de pestaña, `q` sale y la terminal queda bien; `cargo run -p avlt | cat`
  imprime la ayuda.
- [ ] **Paso 5:** Commit `tui: terminal lifecycle, theme, widgets, tabs and placeholders`.

### Task 8: Diálogos, ayuda y paleta de comandos

**Archivos:**
- Crear: `crates/avlt/src/tui/widgets/dialog.rs`, `crates/avlt/src/tui/palette.rs`
- Modificar: `crates/avlt/src/tui/app.rs`

**Interfaces:**
- Consume: `TextInput`, `ListState` (Task 7).
- Produce:
  - `Confirm<A> { title, lines: Vec<Line<'static>>, confirm_label: String, action: A }`, con
    `handle(KeyEvent) -> Option<Option<A>>`: `None` sigue abierto, `Some(Some(a))` confirmado y `Some(None)` cancelado.
    `Enter` o `y` confirman, `Esc` o `n` cancelan, `←`/`→` mueven el foco y el foco empieza en **Cancel**. Lleva
    también `render(f, area)`.
  - `palette::fuzzy_score(query: &str, text: &str) -> Option<(i32, Vec<usize>)>`: sin distinguir mayúsculas; los
    caracteres de `query` deben aparecer en orden. Puntuación: +10 por carácter, +15 si es contiguo al anterior, +20
    si empieza palabra (inicio de texto, o detrás de espacio, `-` o `/`), −1 por cada carácter saltado. Devuelve los
    índices (en chars) que coinciden, para resaltarlos.
  - `palette::Entry { group: &'static str, title: String, detail: String, target: Target }`, con
    `Target::{ Tab(Tab), Host(Ipv4Addr), Display(usize), Action(Action) }`. `Action` es un enum que crece con cada
    pantalla (Task 9: `Scan`; Task 11: `Kill`, `Cleanup`, `Reports`; Task 12: `ExportEdid`).
  - `Palette` con `open()`, `handle(KeyEvent) -> Option<Target>` y `render`. Guarda las 5 últimas `Target`
    ejecutadas, solo en memoria.
  - `App::confirm_quit` (diálogo de salida) y `App::help` (superposición `?` con las teclas globales más
    `screen_keys()` de la pantalla activa).
  - Cada pantalla expone `fn palette_entries(&self) -> Vec<Entry>` y `fn screen_keys(&self) -> &'static [(&'static str,
    &'static str)]`. Esta última también alimenta el pie.

El índice base de la paleta tiene una entrada por pestaña. Además lleva una por cada subcomando del CLI, con su `about`
de clap tal cual (usa `crate::cli::Cli::command()` y recorre los subcomandos): el `group` es el grupo (`calc`, `net`…),
el `title` es `"<grupo> <sub>"` y el `target` es la pestaña que lo cubre (calc/media/util → Tools; net → Network;
sys → System; edid → EDID; ndi → Video). Los hosts y las pantallas las aportan las Tasks 10 y 12.

- [ ] **Paso 1: Tests que fallan:**
  - `fuzzy_prefers_word_start`: `"led"` puntúa más alto en `"calc ledwall"` que en `"calc cabled"`.
  - `fuzzy_requires_order`: `"lde"` sobre `"led"` da `None`.
  - `fuzzy_indices`: `fuzzy_score("sub", "calc subnet")` da los índices `[5, 6, 7]`.
  - `palette_lists_cli_commands`: al escribir `"subnet"`, la primera entrada es `"calc subnet"` con el detalle
    `"IPv4 subnet calculator (CIDR)"`.
  - `palette_typing_q_does_not_quit`: con la paleta abierta, `Key('q')` no devuelve `Effect::Quit` y deja `"q"` en
    la consulta.
  - `palette_enter_navigates`: escribir `"edid"` + `Enter` deja `Tab::Edid` activa y cierra la paleta.
  - `palette_recent`: tras dos ejecuciones, al abrirla vacía aparece la línea `"Recent"` con ambas, la más reciente
    primero.
  - `confirm_defaults_to_cancel`: un `Confirm` recién abierto + `Enter` sin mover el foco da `Some(None)`; con `→` +
    `Enter` (o con `y`) da `Some(Some(action))`.
  - `confirm_click_buttons`: un clic dentro del `Rect` del botón **Confirm** da `Some(Some(action))`.
  - `dialogs_fit_small_terminal`: con la paleta y un `Confirm` abiertos, `draw(app, 100, 30)` no entra en pánico.
  - `help_overlay`: `?` muestra `"Ctrl+P"` y las teclas de la pantalla activa; `Esc` la cierra.
- [ ] **Paso 2:** `cargo test -p avlt tui::` → falla.
- [ ] **Paso 3:** Implementa. Aspecto como `5-paleta.png`: el fondo se atenúa dividiendo el RGB entre 4, la caja mide
  84×18 (o menos si el área es menor), tiene borde `CYAN` y la entrada seleccionada lleva fondo `SEL` y `▌`. Las
  letras que coinciden van en `CYAN` negrita. El diálogo `Confirm` lleva borde `AMBER`, como el de `3-sistema.png`.
- [ ] **Paso 4:** `cargo test -p avlt` → verde.
- [ ] **Paso 5:** Commit `tui: confirm dialogs, help overlay and command palette`.

### Task 9: Datos en vivo compartidos (`feeds`)

**Archivos:**
- Crear: `crates/avlt/src/tui/feeds.rs`
- Modificar: `crates/avlt/src/tui/app.rs` (`App` posee un `Feeds`, llama a `feeds.poll()` en cada evento y a
  `feeds.on_tick(now)` en cada `Tick`)

**Interfaces:**
- Consume: `jobs::{Runner, Live, Task}`; `TelemetrySampler` (con `cpu_per_core`, Task 3); `TopSampler`;
  `net::{default_adapter, TrafficMeter, ping_targets, ping_round, public_ip}`; `sys::{audio_devices, audio_services,
  displays}`; `ndi::services`; `edid_source::all_displays(false)` + `edid::check::check`; `latency_level` (Task 2).
- Produce `pub struct Feeds` con campos de solo lectura para las pantallas:
  - `adapter: Slot<Adapter>`, donde `Slot<T>` es `enum Slot<T> { Loading, Ready(T), Failed(String) }`. `Failed`
    guarda el texto del error; `Unsupported` da `"Not supported on this system"`.
  - `public_ip: Slot<Option<String>>`.
  - `traffic: Option<SpeedSample>`, más `rx_hist` y `tx_hist: History` (cap 120).
  - `pings: Vec<PingTrack>`, con `PingTrack { host: String, ip: Option<Ipv4Addr>, last_ms: Option<f64>,
    hist: History /*cap 60*/, lost: u64, sent: u64 }`.
  - `telemetry: Slot<Telemetry>` y `cpu_hist: History` (cap 150).
  - `top: Slot<TopSample>`.
  - `audio: Slot<AudioReport>`, `audio_services: Slot<Vec<ServiceStatus>>`, `displays: Slot<Vec<Display>>` y
    `ndi: Slot<NdiServices>`.
  - `edid: Slot<Vec<EdidSummary>>`, con `EdidSummary { index: usize, name: String, active: bool,
    resolved: ResolvedEdid, findings: Vec<Finding> }`.
- Métodos:
  - `Feeds::start(runner: &Runner, cfg: &TuiConfig) -> Feeds`
  - `Feeds::poll(&mut self)`
  - `Feeds::on_tick(&mut self, now: Instant, runner: &Runner)`
  - `Feeds::refresh_all(&mut self, runner: &Runner)` (tecla `r`)
  - `Feeds::stop(&mut self)`
- `pub fn watch_targets(cfg: &TuiConfig, gateway: Option<Ipv4Addr>) -> Vec<String>`: si `cfg.watch` no está vacío,
  lo devuelve tal cual; si está vacío, `[gateway, "1.1.1.1"]` (sin el gateway si no lo hay).

Cadencias (las de la spec):

| Dato | Refresco |
|---|---|
| tráfico y pings | `Live`, 1 s |
| telemetría | `Live`, 1 s |
| top | `Live`, 2 s |
| audio, servicios, pantallas y NDI | `Task`, cada 5 s; solo se relanza si el anterior terminó |
| IP pública y EDID | al arrancar y en `refresh_all` |

Los `Live` corren aunque su pestaña no esté visible. `Feeds::stop` los cancela; `App` lo llama al salir.

- [ ] **Paso 1: Tests que fallan** (Linux; todo `Unsupported`):
  - `watch_targets_default`: un `cfg` vacío con el gateway 192.168.1.1 da `["192.168.1.1", "1.1.1.1"]`; sin
    gateway, `["1.1.1.1"]`; con `cfg.watch = ["a"]`, `["a"]`.
  - `ping_track_counts_loss`: tras aplicar 3 rondas de prueba con una respuesta y dos timeouts, `sent == 3`,
    `lost == 2` y `last_ms == None`.
  - `feeds_unsupported_become_failed`: `Feeds::start` con `Runner::new(Arc::new(NoWake), "t")`, luego `poll()` en
    bucle hasta 2 s. `telemetry`, `adapter` y `edid` acaban en `Slot::Failed("Not supported on this system")`, sin
    pánico.
- [ ] **Paso 2:** `cargo test -p avlt tui::feeds` → falla.
- [ ] **Paso 3:** Implementa, separando la lógica de actualización (`apply_ping_round`, `apply_traffic`, …) en
  funciones puras que se puedan testear sin el runner.
- [ ] **Paso 4:** `cargo test -p avlt` → verde.
- [ ] **Paso 5:** Commit `tui: shared live feeds`.

### Task 10: Pantallas Home y Scan

**Archivos:**
- Crear: `crates/avlt/src/tui/screens/mod.rs`, `screens/scan.rs`, `screens/home.rs`
- Modificar: `crates/avlt/src/tui/app.rs` (la pestaña 3 dibuja `ScanScreen` y la 1 `HomeScreen`)

**Interfaces:**
- Consume: `Feeds` (Task 9); `net::{scan_stream, ScanEvent, port_scan}`, `ping`, `parse_scan_target` (Task 5);
  `panel`, `bar`, `History`, `ListState`, `TextInput`, `Confirm` y `Entry`.
- Produce:
  - `ScanState` (en `screens/scan.rs`, compartido por las dos pantallas y propiedad de `App`):
    - `target: Option<(Ipv4Addr, u8)>`: por defecto, `parse_scan_target(&adapter.primary_ipv4().address.to_string())`;
      `None` si no hay adaptador con IPv4
    - `rows: Vec<HostRow>`, `progress: (usize, usize)`, `running: bool`, `finished: Option<Instant>`
    - `HostRow { host: ScanHost, ports: Option<Vec<u16>>, ping: Option<PingTrack> }`
    - `apply(&mut self, ev: ScanEvent)`: `Alive` inserta la fila en orden de IP sin duplicar; `Resolved` completa
      los campos; `Progress` actualiza el progreso
    - `start(&mut self, runner: &Runner)`: si ya hay un escaneo en marcha, lo cancela y vacía las filas
  - `ScanScreen` (filtro `TextInput`, orden `SortKey { Ip, Name, Vendor, Latency }`, `ListState`, ping del host
    seleccionado), con:
    - `handle(&mut self, key, state: &mut ScanState, cx: &mut Cx)`
    - `render(&self, f, area, state, feeds)`
    - `visible(&self, state) -> Vec<usize>`: índices tras filtrar y ordenar
    - `selected_ip(&self, state) -> Option<Ipv4Addr>`
  - `HomeScreen`, con `focus: HomePanel { Network, Traffic, Latency, System, Audio, Video, Scan, Edid }`,
    `handle(...)` y `render(...)`.

Teclas de Scan:

| Tecla | Acción |
|---|---|
| `s` | escanear |
| `R` | editar el rango (`TextInput`, se valida con `parse_scan_target`; el error se marca en rojo) |
| `/` | filtro sobre todas las columnas |
| `o` | rota el orden |
| `↑↓`, `PgUp/PgDn`, `Home/End` | mover |
| `p` | activa o desactiva el ping del seleccionado (cada 1 s, 60 muestras en el panel derecho) |
| `t` | portscan del seleccionado (`port_scan`) |
| `w` | `Effect::OpenUrl("http://<ip>")` |
| `c` / `C` | `Effect::Copy` de la IP / de la MAC |

Contenido de Scan (como `2-escaneo.png`):

- Barra superior: rango, interfaz, barra de progreso `done/total`, recuento por color con `latency_level` y filtro
  activo.
- Tabla con las columnas `● IP NAME MAC VENDOR LATENCY SERVICES`. La columna SERVICES muestra los puertos de
  `ports` si se escanearon, y si no, vacía.
- Panel derecho con el detalle, la gráfica de ping y las acciones.
- Antes del primer escaneo: `"Press s to scan <target>"`.
- Sin `target`: `"No network adapter with IPv4"`. En ese caso `s` no hace nada y muestra un `Notice` en ámbar.

Home sigue `1-inicio.png` a ≥ 140 columnas:

| Fila | Paneles |
|---|---|
| 1 | Network 34 %, Traffic 38 %, Latency 28 % |
| 2 | System 34 %, Audio 33 %, Video 33 % |
| 3 | Scan 62 %, EDID 38 % |

Las dos primeras filas miden 14 de alto cada una; la tercera ocupa el resto.

Entre 100 y 139 columnas: 2 columnas (Network+Latency, System+Audio, Video+EDID) y Scan a todo el ancho; Traffic se
pliega dentro de Network como sparklines. `Tab`/`Shift+Tab` mueven el foco entre paneles (el enfocado lleva el borde
en `CYAN`); `Enter` va a la pestaña del panel (Network→2, Traffic→2, Latency→2, System→4, Audio→5, Video→6, Scan→3,
EDID→7); `s` escanea; `r` es `feeds.refresh_all`.

Contenido por panel:

- **Network:** adaptador y descripción, estado y velocidad, IPv4/prefijo con estática o DHCP, gateway y su ping, DNS,
  MAC, IP pública, sparklines RX/TX.
- **Latency:** una línea por `PingTrack`, con nombre, ms coloreado por `latency_level` e IP, más su sparkline.
- **System:** barras CPU/RAM/GPU/disco con `load_level` y `disk_level`, y el top 4.
- **Audio:** la salida predeterminada con volumen (barra, y `muted` en ámbar), la entrada predeterminada y los
  servicios con ●.
- **Video:** pantallas con número en una insignia coloreada (verde activa), nombre, `w×h @ hz` y `primary`, más las
  líneas NDI: servicios y procesos con ●.
- **Scan:** las primeras filas de `ScanState`.
- **EDID:** por pantalla, nombre, fabricante y año, y los findings con ✓/⚠/✗.

Un `Slot::Failed(msg)` se dibuja dentro de su panel como `msg` en `DIM`. `Slot::Loading` se dibuja como `"…"`.

- [ ] **Paso 1: Tests que fallan:**
  - `scan_alive_inserts_sorted_without_dupes`: los `Alive` .20, .1, .20 dejan dos filas, en orden .1 y .20.
  - `scan_resolved_fills_fields`: un `Resolved` con MAC y vendor rellena esa fila y no añade otra.
  - `scan_restart_clears_rows`: llamar a `start` con filas previas las vacía.
  - `scan_filter_and_sort`: filtrar por `"pana"` deja solo las filas cuyo vendor contiene "Panasonic" (sin distinguir
    mayúsculas); ordenar por `Latency` las pone ascendentes.
  - `scan_selection_survives_shrink`: con la selección en la fila 10, un filtro que deja 3 filas pone la selección en
    2, y `selected_ip` es la IP de esa fila visible.
  - `scan_keys_in_filter_are_text`: con el filtro abierto, `s` añade "s" al filtro y no lanza un escaneo.
  - `scan_no_adapter_message`: con `target == None`, el render contiene `"No network adapter with IPv4"` y `s` deja
    un `Notice`.
  - `scan_copy_and_open`: con una fila seleccionada, `c` da `Effect::Copy("192.168.1.71")` y `w` da
    `Effect::OpenUrl("http://192.168.1.71")`.
  - `home_renders_with_failed_feeds`: un `Feeds` con todo en `Failed("Not supported on this system")` se dibuja a
    170×48 y a 100×30 con los títulos `NETWORK`, `LATENCY`, `SYSTEM`, `AUDIO`, `VIDEO`, `SCAN` y `EDID`, sin pánico.
  - `home_renders_sample_data`: un `Feeds` de ejemplo (Ready, valores de la maqueta) a 170×48 contiene
    `"192.168.1.42"`, `"Focusrite"` y `"3840×2160 @ 60"`.
  - `home_enter_opens_detail`: con el foco en System, `Enter` deja activa `Tab::System`.
  - `palette_lists_hosts`: tras dos `Alive`, `palette_entries()` contiene sus IPs con `Target::Host`.
  - `scan_mouse_select_and_wheel`: después de dibujar a 170×48, un clic izquierdo en la 3.ª fila de datos selecciona
    el host de esa fila; una rueda abajo mueve la selección +3 (limitada al final).
  - `scan_narrow_layout`: a 120×30 el panel de detalle se dibuja debajo de la tabla, no a la derecha (el render
    contiene la tabla y, debajo, la IP seleccionada como título).
- [ ] **Paso 2:** `cargo test -p avlt tui::screens` → falla.
- [ ] **Paso 3:** Implementa. `Target::Host(ip)` en la paleta abre Scan con esa IP seleccionada.
- [ ] **Paso 4:** `cargo test -p avlt` → verde.
- [ ] **Paso 5:** Commit `tui: Home and Scan screens`.

### Task 11: Pantalla System

**Archivos:**
- Crear: `crates/avlt/src/tui/screens/system.rs`
- Modificar: `crates/avlt/src/tui/app.rs`

**Interfaces:**
- Consume: `Feeds` (`telemetry`, `cpu_hist`, `top`, `displays`, `audio_services`); `sys::{kill, info, usb_devices,
  disks, monitors, battery, startup_entries, cleanup::analyze, cleanup, restart_service, set_mode, displays}`;
  `avlt_core::sys::process::{is_protected_process, is_critical_process}`; `Confirm`.
- Produce:
  - `pub enum KillRequest { Confirm { pid: u32, name: String, memory_bytes: u64 }, Protected }`
  - `pub fn kill_request(p: &ProcessInfo) -> KillRequest`: devuelve `Protected` si `p.critical`,
    `is_critical_process(&p.name)` o `is_protected_process(p.pid, &p.name)`.
  - `SystemScreen`, con `handle(&mut self, key, feeds, cx)` y `render(...)`.

Contenido (como `3-sistema.png`):

- **Izquierda:**
  - CPU por núcleo en dos columnas de barras, con `load_level`. Si `cpu_per_core` está vacío, solo la barra total.
  - Gráfica de CPU con el marcador de `theme::graph_marker`.
  - "MEMORY & GPU".
  - "DISKS & USB", con `fixed_volumes` coloreado por `disk_level`.
- **Derecha:** tabla de procesos (`ProcessInfo`) con las columnas `◆ NAME PID CPU MEMORY`. La columna DESCRIPTION de
  la maqueta no existe en el modelo y se omite. Los protegidos van con `◆` y en `DIM`. Se ordena por CPU/memoria/nombre
  con `o` y se filtra con `/`. La selección se mantiene por PID entre muestras (si el PID desaparece, se queda en la
  misma posición, limitada a la longitud de la lista).

Teclas:

| Tecla | Acción |
|---|---|
| `k` | `kill_request`. Si es `Protected`, `Notice` ámbar `"Protected system process"`. Si no, `Confirm` ("Close process?": nombre, PID y memoria); al confirmar, `sys::kill(pid)` en el runner y un `Notice` con el resultado. |
| `i` | Superposición de informes. Una lista (System info, USB devices, Disks, Monitors, Battery, Startup programs); `Enter` ejecuta la función y muestra el resultado en una tabla o una lista clave-valor dentro de la superposición. Es la única vista genérica que se admite en fase 1 y se sustituirá en fase 2. |
| `x` | Limpieza: primero `cleanup::analyze` muestra cuánto se liberaría por elemento; luego `Confirm` "Clean up"; luego la ejecución, con progreso y resultado (`freed_text`). Pide admin solo si la función lo exige. |
| `a` | Servicios de audio: lista con estado; `Enter` → `Confirm` "Restart <service>?" → `restart_service`. Si no es admin, el diálogo ofrece "Relaunch as administrator" (`Effect::RelaunchAdmin`). |
| `m` | Modo de pantalla: elegir pantalla → resolución → Hz entre `display.modes` → `Confirm` → `set_mode(device, mode, false)`. Es el mismo flujo que `sys monitors-arrange`. |

- [ ] **Paso 1: Tests que fallan:**
  - `protected_never_confirms`: `csrss.exe` (y cualquier `ProcessInfo` con `critical: true`) da `Protected`;
    `chrome.exe` da `Confirm` con su pid.
  - `kill_key_on_protected_shows_notice`: con un protegido seleccionado, `k` no abre `Confirm` y deja el `Notice`
    `"Protected system process"`.
  - `selection_follows_pid`: con la selección en el PID 10988 en la fila 5, una muestra nueva donde ese PID está en
    la fila 2 deja la selección en la fila 2.
  - `selection_when_pid_vanishes`: si el PID seleccionado desaparece, la selección queda en
    `min(old_row, len - 1)`, y `k` actúa sobre el proceso de esa fila, que es el que se ve.
  - `k_in_filter_is_text`: con el filtro abierto, `k` escribe "k".
  - `renders_without_per_core`: con `cpu_per_core` vacío se dibuja sin pánico y con la barra total.
  - `renders_failed`: todo en `Failed` → `"Not supported on this system"` en los paneles, a 100×30 y a 170×48.
- [ ] **Paso 2:** `cargo test -p avlt tui::screens::system` → falla.
- [ ] **Paso 3:** Implementa. Añade a la paleta `Action::Kill` (abre System y enfoca la tabla), `Action::Cleanup` y
  `Action::Reports`.
- [ ] **Paso 4:** `cargo test -p avlt` → verde.
- [ ] **Paso 5:** Commit `tui: System screen`.

### Task 12: Pantalla EDID

**Archivos:**
- Crear: `crates/avlt/src/tui/screens/edid.rs`
- Modificar: `crates/avlt/src/tui/app.rs`

**Interfaces:**
- Consume: `Feeds::edid` (`EdidSummary`); `edid::{annotate::annotate, check::check, diff, report, decode}`;
  `edid_source::{entries(true), resolve_file, dump_all}`; el directorio de salida que usa hoy `avlt edid dump`
  (`grep -n "fn dump" crates/avlt/src/cli/edid.rs`, reutiliza ese helper, no lo dupliques); `Confirm`, `TextInput`.
- Produce: `EdidScreen`, con `handle(&mut self, key, feeds, cx)` y `render(...)`, y
  `fn mode_rows(edid: &Edid, current: Option<DisplayMode>) -> Vec<ModeRow>` (pura), con
  `ModeRow { source: String, res: String, hz: String, clock: String, kind: String, note: ModeNote }` y
  `ModeNote { Native, Active, None }`.

Contenido (como `4-edid.png`):

- Lista de pantallas a la izquierda: activas y, en gris, las recordadas de `entries(true)`; con un resumen ✓/⚠ de los
  findings.
- Ficha de identidad.
- "CHECKS" con cada `Finding` (✓ verde Ok, ⚠ ámbar Warn, ✗ rojo Error).
- "MODES": tabla de `mode_rows`. `Native` es el DTD nativo; `Active` es el modo de `feeds.displays` cuyo nombre
  coincide con la pantalla, emparejando por índice de pantalla. Si no se puede emparejar, ninguna fila lleva `Active`;
  el cruce fino es de fase 3.
- "HEX": líneas de 16 bytes con el offset y la etiqueta de cada `Span` de `annotate` que empiece en esa línea; se
  muestra u oculta con `h`.
- Los `edid.problems`, si hay, en rojo encima de CHECKS.

Teclas:

| Tecla | Acción |
|---|---|
| `↑↓` | pantalla |
| `h` | mostrar u ocultar el hex |
| `e` | exportar el `.bin` de la seleccionada con `dump_all` (nunca sobrescribe); `Notice` con la ruta |
| `o` | abrir un `.bin`: `TextInput` con la ruta (se puede pegar o soltar); se añade a la lista como `file: <name>` |
| `d` | comparar: elegir la otra pantalla o archivo de la lista; muestra `diff` en una superposición de dos columnas |
| `c` | `Effect::Copy` del informe de texto de `edid::report` |

- [ ] **Paso 1: Tests que fallan:**
  - `mode_rows_marks_native`: con el EDID de prueba, la fila con `Native` tiene la resolución de
    `edid.base.native`.
  - `mode_rows_marks_active`: si `current` es igual a uno de los modos, esa fila lleva `Active`; con `current == None`
    no hay ninguna `Active`.
  - `truncated_edid_renders`: con un `EdidSummary` construido con `decode(&raw[..100])`, se dibuja a 170×48 con los
    `problems` visibles, sin pánico, y el hex muestra 100 bytes.
  - `hex_toggle`: `h` oculta y muestra el panel `"HEX"`.
  - `copy_report`: `c` da un `Effect::Copy` cuyo texto contiene el nombre del monitor.
  - `open_path_keys_are_text`: con el `TextInput` de `o` abierto, `q` y `3` se escriben en la ruta.
  - `palette_lists_displays`: `palette_entries()` contiene cada pantalla con `Target::Display(index)`.
  - `narrow_layout`: a 120×30, CHECKS y MODES van debajo de la ficha, en una sola columna, sin pánico.
- [ ] **Paso 2:** `cargo test -p avlt tui::screens::edid` → falla.
- [ ] **Paso 3:** Implementa.
- [ ] **Paso 4:** `cargo test -p avlt` → verde.
- [ ] **Paso 5:** Commit `tui: EDID screen`.

### Task 13: Documentación, CI y verificación final

**Archivos:**
- Modificar: `README.md` (sección "Use" de avlt y una subsección nueva "Terminal UI"), `.github/workflows/ci.yml`,
  `avlt.example.toml` (ya tocado en la Task 2: revisarlo)
- Añadir: `docs/tui/home.png`, `docs/tui/scan.png`, `docs/tui/system.png` y `docs/tui/edid.png`: capturas reales
  generadas desde `TestBackend` con datos de ejemplo, con el mismo exportador HTML + Playwright que `mockup.rs`
  (`to_html`)

- [ ] **Paso 1:** README:
  - `avlt` sin argumentos abre el TUI (doble clic o desde la terminal); `avlt tui`; `avlt gui` sigue hasta la fase 2.
  - Tabla de teclas globales.
  - Las capturas.
  - Nota: en la consola clásica de Windows 10 las gráficas usan bloques (`[tui] graphs`).
  - Aviso: un `avlt.exe` anterior rechaza un `avlt.toml` que tenga `[tui]`.
  - Actualiza la frase "The interactive menus … are replaced by the GUI" para que diga que los sustituye el TUI.
- [ ] **Paso 2:** CI de Windows: añade `target/release/avlt.exe --help` y `target/release/avlt.exe tui --help` al
  smoke test. No ejecutes el TUI en CI, porque no hay TTY.
- [ ] **Paso 3:** Verificación completa: `cargo fmt --all --check`,
  `cargo clippy --workspace --all-targets --locked -- -D warnings` y `cargo test --workspace --locked`. Todo verde.
  Pega la salida resumida en el mensaje final.
- [ ] **Paso 4:** Verificación manual en Linux, en una terminal real de 170×48 y de 100×30:
  - arranca;
  - las 8 pestañas dibujan;
  - `Ctrl+P` → "subnet" → `Enter` lleva a Tools (placeholder);
  - `?` muestra la ayuda;
  - redimensionar por debajo de 100×30 y volver mantiene el estado;
  - `q` sale y la terminal queda bien;
  - provocar un pánico de prueba (temporal, no se commitea) deja la terminal restaurada.

  Si hay un Windows disponible, repítelo allí: doble clic → ventana maximizada, `s` escanea y las filas aparecen a
  medida que responden, `k` sobre `csrss.exe` muestra el aviso. Si no lo hay, dilo explícitamente en el resumen final.
- [ ] **Paso 5:** Commit `docs: terminal UI in README, CI smoke test` y `git push -u origin claude/vigilant-galileo-duu4jy`.
