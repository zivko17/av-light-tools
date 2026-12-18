# avlt TUI — Fase 2: plan de implementación

> **Para agentes:** SUB-SKILL OBLIGATORIA: usa superpowers:subagent-driven-development (recomendado) o
> superpowers:executing-plans para ejecutar este plan tarea a tarea. Los pasos usan casillas (`- [ ]`).

**Objetivo:** el TUI cubre todo lo que hoy hace la GUI (Network, Audio, Video/NDI, Tools: calculadoras, media,
utilidades) y la GUI y `eframe` se eliminan.

**Arquitectura:** las pantallas nuevas siguen exactamente los patrones de la fase 1, que ya están en
`crates/avlt/src/tui/`:

- cada pantalla es un struct de estado con `handle`, `on_mouse`, `on_tick`, `poll`, `leave` y `render`, e implementa
  el trait `Screen`;
- la selección se mantiene por identidad, no por índice;
- toda llamada a la plataforma corre en el `Runner`;
- los diálogos son `Confirm`, que necesita haberse dibujado una vez antes de aceptar;
- los textos de error salen de `feeds::error_text`.

Antes de las pantallas, una tarea añade los widgets que faltan: pestañas internas, formulario, filas de resultado,
progreso y texto con scroll.

**Stack:** igual que la fase 1 (ratatui 0.30 vía `ratatui::crossterm`, Tokio, API `windows`).

**Spec:** `docs/superpowers/specs/2026-11-29-avlt-tui-design.md`, secciones "Pantallas" (2 Network, 5 Audio, 6 Video,
8 Tools), "Trabajo nuevo en el motor (fases 1 y 2)" y "Fases".

**Plan anterior (contexto y convenciones):** `docs/superpowers/plans/2026-11-29-avlt-tui-phase1.md`.

## Restricciones globales

Siguen vigentes todas las de la fase 1. Repaso:

- Un solo `avlt.exe` Windows x64, sin DLLs. `#![forbid(unsafe_code)]` en `crates/avlt`; el `unsafe` solo en
  `avlt-platform`, con `// SAFETY:`.
- Sin `unwrap()` ni `expect()` fuera de tests.
- El CI debe quedar en verde en Linux y en Windows:
  - `cargo fmt --all --check`
  - `cargo clippy --workspace --all-targets --locked -- -D warnings`
  - `cargo test --workspace --locked`

  Ningún test toca estado real del sistema en Windows: portapapeles, red, WMI, procesos, servicios, pantallas o
  archivos fuera de un directorio temporal. Esos tests se marcan con `#[cfg(not(windows))]` o se hacen neutrales.
- El CLI no cambia: mismos subcomandos y mismo texto. En `--json` solo se admiten **claves nuevas** con
  `#[serde(skip_serializing_if = ...)]`, como `cpu_per_core` en la fase 1. Nunca se renombra ni se quita una clave.
- La UI nunca espera a la plataforma. La terminal siempre se restaura.
- Seguridad:
  - Todo lo que cambia el sistema pasa por `Confirm`. Esto incluye setip, reset NIC, reiniciar un servicio y cambiar
    el modo de pantalla. Flush DNS no, igual que en el CLI.
  - Lo que exige admin ofrece "Relaunch as administrator" (`Effect::RelaunchAdmin`).
  - Nunca se sobrescriben archivos (`non_colliding` / `unique_path`).
- Textos de la app, código y comentarios en inglés. Tamaño mínimo 100×30, layout completo desde 140 columnas.
- Las pantallas leen la configuración de `cli::env::load_config()` **en el runner**, nunca en el hilo de UI.
- Commits pequeños en `claude/vigilant-galileo-duu4jy`, con las líneas de atribución que dé la sesión.

## Foco de revisión

1. **IP config en un PC de show.** Comprobar:
   - un destino inválido (`192.168.1.300/24`, prefijo `/33`, perfil inexistente) marca el campo en rojo y no abre el
     diálogo;
   - sin admin, el diálogo ofrece el relanzamiento y nunca aplica;
   - el adaptador por defecto es el de `setip_adapter`, que nunca elige Wi-Fi a ciegas; si falla, se ve su mensaje;
   - `Enter` repetido no aplica dos veces.

   (Task 6)
2. **Calculadoras con entradas absurdas:** vacío, negativo, `0`, `abc`, `16:0`, CIDR mal formado. El campo se marca
   en rojo, el panel de resultado dice el error y **no** muestra el resultado anterior como si fuera el actual; nunca
   hay pánico. (Task 9)
3. **Media con rutas reales:**
   - comillas pegadas al soltar un archivo, espacios, acentos;
   - carpeta sin audio → mensaje;
   - ffmpeg ausente → aviso con el comando `winget install`;
   - cancelar a mitad no deja archivos parciales;
   - nunca sobrescribe.

   (Task 10)
4. **Teclas dentro de formularios y campos:** `q`, `1`–`8`, `k`, `s`, `r`, `?` y `Ctrl+P` dentro de un campo de texto
   se escriben o se ignoran según su regla. Nunca salen, cambian de pestaña ni lanzan acciones. Lo mismo en todos los
   formularios nuevos. (Tasks 4 y 9)
5. **Retirada de la GUI:**
   - el doble clic sigue abriendo el TUI;
   - `avlt gui` abre el TUI, oculto en `--help`;
   - los accesos directos y las tareas programadas con subcomandos no cambian;
   - el CLI ya no nombra la GUI en ningún texto.

   (Task 14)

---

### Task 1: Formato de dispositivos de audio y volumen por dispositivo (motor)

**Archivos:** `crates/avlt-core/src/sys/model.rs`, `crates/avlt-platform/src/sys/audio.rs`,
`crates/avlt-platform/Cargo.toml` (solo las features de `windows` que pida el compilador),
`crates/avlt/src/cli/sys.rs` (solo si hace falta para compilar; la salida de texto no cambia).

**Interfaces (produce):**
- `pub struct AudioFormat { pub sample_rate_hz: u32, pub bits: u16, pub channels: u16 }` (`Serialize`, `Clone`,
  `PartialEq`).
- Campos nuevos en `AudioDevice`, todos con `#[serde(skip_serializing_if = "Option::is_none")]`:
  - `pub format: Option<AudioFormat>`: formato del motor compartido; se lee con `PKEY_AudioEngine_DeviceFormat` o con
    `IAudioClient::GetMixFormat`, lo que compile con menos features;
  - `pub volume_pct: Option<f64>`;
  - `pub muted: Option<bool>`.
- `AudioReport` no cambia. `default_volume_pct` y `default_muted` siguen igual.

- [ ] **Paso 1:** Test en core `audio_device_json_omits_missing_fields`: un `AudioDevice` sin formato ni volumen
  serializa exactamente las claves de antes (`name`, `flow`, `default`, `id`); con formato, incluye `format` con
  `sample_rate_hz`, `bits` y `channels`.
- [ ] **Paso 2:** Implementa en el `imp` de Windows, dentro del bucle de endpoints que ya existe. Un fallo al leer el
  formato o el volumen de un dispositivo deja ese campo en `None`; no hace fallar el informe.
- [ ] **Paso 3:** Verifica:
  - `cargo test -p avlt-core`, `cargo test -p avlt --test cli_sys`, clippy en Linux y en windows-gnu;
  - la salida de texto de `sys audio` es idéntica: el test existente o uno nuevo con `sys audio` en un sistema no
    soportado.
- [ ] **Paso 4:** Commit `audio: per-device format and volume`.

### Task 2: Conector de cada pantalla (motor)

**Archivos:** `crates/avlt-core/src/sys/model.rs`, `crates/avlt-platform/src/sys/monitors.rs` y features de
`windows` (`Win32_Devices_Display` y las que pida `QueryDisplayConfig`).

**Interfaces (produce):**
- `pub enum Connector { Hdmi, DisplayPort, Dvi, Vga, Internal, Usb, Other }` (`Serialize` en minúsculas), con
  `label(self) -> &'static str` ("HDMI", "DP", "DVI", "VGA", "Internal", "USB", "Other").
- Campo `pub connector: Option<Connector>` en `Display`, con `skip_serializing_if`.
- `pub fn connector_from_output_technology(v: i32) -> Connector` en `avlt-core` (pura). Recibe los valores de
  `DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY` que se pasan como `i32` desde la plataforma. Asignación:

  | Valor | Conector |
  |---|---|
  | 5 | Hdmi |
  | 10, 11 | DisplayPort (el 11 es DP embebido) |
  | 4 | Dvi |
  | 0 | Vga |
  | 0x8000_0000 | Internal |
  | 13, 16 | Usb (USB-C / indirecto) |
  | resto | Other |

- En la plataforma, `QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS)` empareja cada ruta con su `\\.\DISPLAYn` mediante
  `DisplayConfigGetDeviceInfo(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME)`. Si algo falla, `connector` queda en `None`
  y `displays()` no falla.

- [ ] **Paso 1:** Test en core `connector_mapping`: comprueba cada fila de la tabla, más el `i32` de `0x8000_0000` →
  Internal y `99` → Other.
- [ ] **Paso 2:** Implementa. Type-check con clippy en windows-gnu.
- [ ] **Paso 3:** `cargo test --workspace` y los dos clippies en verde.
- [ ] **Paso 4:** Commit `monitors: connector type per display`.

### Task 3: Informe EDID y tablas de reloj en avlt-core

Resuelve la duplicación que señaló la revisión de la fase 1 (T12): el texto que copia `c` en la pestaña EDID y las
tablas de pixel clock VIC/DMT viven en el TUI, y el texto ya difiere del de `avlt edid info`.

**Archivos:**
- Crear: `crates/avlt-core/src/edid/text.rs` y `crates/avlt-core/src/edid/clocks.rs`.
- Modificar: `crates/avlt/src/cli/edid.rs` (`print_info` pasa a usar `edid::text`),
  `crates/avlt/src/tui/screens/edid/{report.rs,modes.rs}`.

**Interfaces (produce):**
- `avlt_core::edid::text::info_lines(edid: &Edid) -> Vec<String>`: exactamente las líneas que hoy imprime
  `avlt edid info` en modo texto, sin colores.
- `avlt_core::edid::clocks::{vic_clock_mhz(vic: u8) -> Option<f64>, dmt_clock_mhz(w: u32, h: u32, hz: u32) -> Option<f64>}`.

**Regla:** la salida de `avlt edid info` (texto) no cambia en ningún byte. El texto que copia `c` en el TUI pasa a ser
`info_lines(..).join("\n")` más los hints de cada finding (el formato del TUI se adapta al del CLI, no al revés).

- [ ] **Paso 1:** Antes de mover nada, test golden en `crates/avlt/tests/cli_edid.rs`: captura la salida de
  `edid info <archivo de prueba>` (texto) con 2 EDID de prueba y fíjala.
- [ ] **Paso 2:** Mueve la lógica a core. Los tests unitarios del TUI sobre modos y el informe siguen pasando: ajusta
  solo el formato esperado del informe copiado.
- [ ] **Paso 3:** Verifica:
  - el test golden pasa sin cambios;
  - `cargo test --workspace`;
  - no quedan tablas de reloj ni formateo de identidad en `tui/screens/edid` (compruébalo con un `grep` de las
    constantes).
- [ ] **Paso 4:** Commit `edid: info text and clock tables in avlt-core`.

### Task 4: Widgets nuevos

**Archivos:** crear en `crates/avlt/src/tui/widgets/`:
- `tabs.rs`: pestañas internas.
- `form.rs`: formulario.
- `rows.rs`: filas de resultado.
- `progress.rs`: barra de progreso.
- `scroll_text.rs`: texto con scroll.

Exporta todo desde `widgets/mod.rs`.

**Interfaces (produce):**
- `SubTabs { titles: &'static [&'static str], selected: usize }`:
  - `handle(key) -> bool`: `←` y `→`, `[` y `]` cambian de pestaña; devuelve `true` si cambió;
  - `on_mouse(ev) -> bool`;
  - `render(f, area, color)`: estilo de la cabecera de la app, con la activa sobre `SEL`.
- `Form` con `fields: Vec<Field>` y `focus: usize`. Cada `Field` tiene `label: &'static str`, `unit: &'static str`,
  `kind: FieldKind` y `error: Option<String>`.
  - Tipos de campo:
    - `FieldKind::Text(TextInput)`;
    - `FieldKind::Number { input: TextInput, min: Option<f64> }`;
    - `FieldKind::Int { input: TextInput, min: Option<u32> }`;
    - `FieldKind::Choice { options: Vec<&'static str>, selected: usize }`;
    - `FieldKind::Toggle(bool)`.
  - Métodos:
    - `handle(key) -> FormOutcome { Changed, Submit, Ignored }`. `Tab`/`Shift+Tab` y `↑↓` mueven el foco; los campos
      de texto y número editan; `←→` cambian una Choice y `Space` un Toggle;
    - `text_focus() -> bool`: siempre `true` mientras el formulario tenga el foco, para que las teclas globales no
      actúen;
    - `number(i) -> Result<f64, String>`, `int(i) -> Result<u32, String>`, `text(i) -> &str`, `choice(i) -> usize`,
      `toggle(i) -> bool`;
    - `set_error(i, Option<String>)`;
    - `on_mouse` (el clic enfoca un campo) y `render(f, area)`, con el campo con error en `RED` y su mensaje debajo
      en `DIM`.
  - Un número vacío devuelve `Err("required")` si no tiene valor por defecto. `abc` devuelve `Err("not a number")`.
- `Rows`: `render_rows(f, area, headline: &[(String, String)], rows: &[(String, String, Option<Level>)])`. Los
  valores del titular van en negrita `CYAN`, con el doble de separación; las filas van como clave/valor coloreadas por
  `Level`.
- `progress_line(done: usize, total: usize, note: &str, width: u16) -> Line<'static>`: `bar` + `n/m` + nota.
- `ScrollText { lines: Vec<Line<'static>>, offset: usize }` con `handle(key)` (`↑↓`, `PgUp/PgDn`, `Home/End`),
  `on_mouse` (rueda) y `render`.

- [ ] **Paso 1: Tests que fallan:**
  - `subtabs_cycle`: `→` desde la última vuelve a la 0; `[` retrocede.
  - `form_keys_are_text`: con el foco en un campo Text, `q`, `1`, `?` y `r` se escriben y `handle` devuelve
    `Changed`.
  - `form_number_validation`: `""` da `Err("required")`, `"abc"` da `Err("not a number")`, `"-1"` con `min: Some(0.0)`
    da `Err("must be at least 0")`, `"2,5"` da `Ok(2.5)` (se acepta la coma decimal).
  - `form_choice_and_toggle`: `→` avanza la Choice con vuelta; `Space` alterna el Toggle.
  - `form_error_renders`: un campo con `set_error(Some("must be positive"))` dibuja ese texto.
  - `scroll_text_clamps`: con 5 líneas en un área de 3, `End` deja `offset == 2`.
  - `renders_tiny`: todos los widgets en áreas de 0×0, 1×1 y 10×3, sin pánico.
- [ ] **Paso 2:** Implementa.
- [ ] **Paso 3:** `cargo test -p avlt tui::widgets` y clippy en verde.
- [ ] **Paso 4:** Commit `tui: sub-tabs, form, rows, progress and scroll text widgets`.

### Task 5: Pantalla Network (I): estructura, Info, Traffic, Ping, Connections

**Archivos:** crear `crates/avlt/src/tui/screens/network/{mod.rs,info.rs,traffic.rs,ping.rs,connections.rs,tests.rs}`;
modificar `app.rs` y `screen.rs` (pestaña 2 → `NetworkScreen`).

**Interfaces:**
- Consume:
  - `SubTabs` y `Form` (Task 4);
  - `Feeds::{adapter, traffic, rx_hist, tx_hist}`;
  - `pnet::{active_adapters, public_ip, TrafficMeter, ping_targets, ping_round, connections}`;
  - `avlt_core::net::{target::split_hosts, format::{LatencyStats, format_bps, format_link_speed}}`.
- Produce:
  - `NetworkScreen`, con
    `sub: SubTabs(["Info","Traffic","Ping","Ports","Who is on","Connections","Speed test","IP config"])`;
  - `pub enum NetPane { Info, Traffic, Ping, Ports, WhoIsOn, Connections, Speedtest, IpConfig }`;
  - `NetworkScreen::open(pane: NetPane)`, para la paleta y para Home.

**Contenido:**
- **Izquierda:** lista de adaptadores de `active_adapters`, con el de `feeds.adapter` marcado ●. La selección se
  mantiene por nombre.
- **Info:** ficha del adaptador seleccionado: IP/prefijo, gateway (o "(none)"), DNS (o "(automatic)"), DHCP o
  Manual, MAC, velocidad e IP pública.
- **Traffic:** gráfica grande RX/TX del adaptador seleccionado.
  - Si es el de `feeds`, reutiliza su historia.
  - Si no, arranca un `TrafficMeter` propio, que se para al cambiar de adaptador o de pestaña.
- **Ping:** campo de destinos (por defecto `"8.8.8.8, 1.1.1.1"`; `a` lo edita) y una tabla con una fila por destino:
  - columnas: host, IP, último ms, mín/med/máx, jitter, pérdida % y sparkline;
  - estadísticas con `LatencyStats` por destino; un destino sin IP muestra `ERROR` en rojo;
  - una ronda por segundo mientras la pestaña está visible; `Space` pausa.
- **Connections:** tabla ordenable (proceso, PID, local y remoto), con filtro `/`; `r` refresca.

- [ ] **Paso 1: Tests que fallan** (con feeds en reposo; los que lanzan trabajos reales, con
  `#[cfg(not(windows))]`):
  - `subtab_keys_and_digits`: `→` cambia de pestaña interna; `2` sigue llevando a la pestaña Network (global).
  - `adapter_selection_by_name`: si la lista se reordena, la selección sigue en el mismo nombre.
  - `ping_stats_rows`: con 3 rondas de prueba aplicadas (helper puro `apply_round`), la fila muestra la pérdida
    `33 %`, y mín, med y máx correctos.
  - `ping_hosts_field_is_text`: con el campo abierto, `q` y `3` se escriben.
  - `traffic_stops_on_leave`: `leave()` cancela el medidor propio.
  - `renders_all_panes`: cada pestaña interna a 100×30 y a 170×48, con datos de ejemplo y con `Failed`, sin pánico.
- [ ] **Paso 2:** Implementa.
- [ ] **Paso 3:** `cargo test -p avlt tui::` y clippy en verde.
- [ ] **Paso 4:** Commit `tui: Network screen (info, traffic, ping, connections)`.

### Task 6: Pantalla Network (II): Ports, Who is on, Speed test, IP config

**Archivos:** crear `crates/avlt/src/tui/screens/network/{ports.rs,whois.rs,speedtest.rs,ipconfig.rs}` y ampliar
`tests.rs`.

**Interfaces (consume):**
- `pnet::{resolve_ipv4, tcp_open, port_scan, whoison, speedtest, setip_adapter, apply_ip_target, wait_for_change,
  restart_adapter, flush_dns}`;
- `avlt_core::net::{ports::COMMON_PORTS, target::parse_ip_target, model::IpChange}`;
- `Config.ip_profiles` (leído en el runner);
- `Confirm` y `Effect::RelaunchAdmin`.

**Contenido:**
- **Ports:** formulario con host y puerto (por defecto 80; entero de 1 a 65535).
  - `Enter` comprueba ese puerto ("OPEN" en verde o "CLOSED" en ámbar).
  - `s` escanea `COMMON_PORTS` y muestra una tabla puerto/servicio/estado.
- **Who is on:** formulario con host y Toggle "Offline (embedded OUI only)". El resultado muestra IP, MAC,
  fabricante y la fuente del fabricante. Sin MAC: "No ARP response…".
- **Speed test:** `Enter` lo inicia, con una línea de progreso "Running… (about 30 s)"; `Esc` lo cancela.
  - Resultado: Download y Upload en Mbps (`bandwidth*8/1e6`) en el titular, más ping, servidor e ISP como filas.
  - `MissingTool` muestra el aviso con el comando `winget install`.
- **IP config:**
  - **Formulario:**
    - destino: Text, por defecto `dhcp`; `←→` recorre los perfiles de `ip_profiles` y `dhcp`;
    - gateway: Text opcional;
    - adaptador: Text; si se deja vacío, se usa el de `setip_adapter`.
  - **Aplicar (`Enter`):**
    1. `parse_ip_target` en vivo: un error se muestra en el campo y no abre nada.
    2. `setip_adapter(None)` en el runner (o `find_adapter` si se escribió uno).
    3. Si no hay admin: `Confirm` "Relaunch as administrator?" que, al aceptar, devuelve `Effect::RelaunchAdmin`.
    4. Si hay admin: `Confirm` "Set {target} on '{adapter}'?"; al aceptar, `apply_ip_target` + `wait_for_change`.
       El resultado `IpChange` se muestra como filas; si no se puede volver a leer: "No IP yet, wait and press r".
  - **Reiniciar adaptador (`R`):** `Confirm` "Restart adapter '{n}'? Its connections drop for a few seconds.";
    exige admin.
  - **Flush DNS (`F`):** sin confirmación, igual que el CLI; un `Notice` con "DNS cache cleared".
  - Mientras un cambio está en curso no se puede lanzar otro: `busy()` lo cuenta.

- [ ] **Paso 1: Tests que fallan:**
  - `ipconfig_invalid_target_marks_field`: `192.168.1.300/24` + `Enter` → el campo tiene error y no hay `Confirm`.
  - `ipconfig_needs_admin`: con `cx.admin == false`, el diálogo ofrece el relanzamiento; al aceptar →
    `[Effect::RelaunchAdmin]` y nunca se llama a `apply`.
  - `ipconfig_double_enter_applies_once`: con admin, `Enter` → dibujo → `Enter`: un solo trabajo, y `busy()` es
    `true`. Un nuevo `Enter` mientras está ocupado no abre otro diálogo.
  - `ipconfig_profiles_cycle`: `←→` recorre `dhcp`, `0`, `1`.
  - `ports_field_validation`: puerto `0` o `70000` → error en el campo.
  - `speedtest_missing_tool_message`: un `Err(MissingTool)` simulado (helper puro de resultado) muestra el comando
    `winget install Ookla.Speedtest.CLI`.
  - `flush_dns_no_confirm`: `F` lanza el trabajo sin diálogo.
- [ ] **Paso 2:** Implementa.
- [ ] **Paso 3:** `cargo test -p avlt tui::` y clippy en verde.
- [ ] **Paso 4:** Commit `tui: Network screen (ports, who is on, speed test, IP config)`.

### Task 7: Pantalla Audio

**Archivos:** crear `crates/avlt/src/tui/screens/audio/{mod.rs,view.rs,tests.rs}` y `crates/avlt/src/tui/screens/services.rs`;
modificar `screens/system/{mod.rs,overlays.rs}`, `app.rs` y `screen.rs`.

**Decisión:** la lógica de reiniciar servicios sale del overlay de System a `screens/services.rs`:
- `ServicesPane` con la selección por nombre, el diálogo con el aviso de Dante y el `Confirm` con admin;
- se mueve tal cual, con sus tests.

La pestaña Audio usa `ServicesPane`. En System, `a` lleva a la pestaña Audio con el foco en Services, y el overlay de
servicios desaparece de System.

**Interfaces:** consume `Feeds::{audio, audio_services}` y `AudioDevice.{format, volume_pct, muted}` (Task 1); produce
`AudioScreen` y `ServicesPane`.

**Contenido:**
- Dos tablas, OUTPUTS e INPUTS, con estas columnas:

  | Columna | Contenido |
  |---|---|
  | ● | predeterminado |
  | Nombre | |
  | Formato | `48 kHz · 24 bit · 2 ch`, o `—` |
  | Volumen | barra + %, y `muted` en ámbar |

- Debajo, el panel SERVICES (`ServicesPane`).
- `Tab` cambia el foco entre tablas y servicios; `c` copia el nombre del dispositivo seleccionado.
- Los vúmetros son fase 3: no se dibuja nada que lo parezca.

- [ ] **Paso 1: Tests que fallan:**
  - Los tests de servicios que ya existen en System pasan, movidos a `services.rs`.
  - `system_a_opens_audio_services`: en System, `a` deja activa `Tab::Audio` con el foco en servicios.
  - `audio_format_text`: el formato 48000/24/2 da `48 kHz · 24 bit · 2 ch`; 44100 da `44.1 kHz`.
  - `audio_renders`: a 100×30 y a 170×48, con `Ready` de ejemplo, con `Failed` y con dispositivos sin formato; sin
    pánico, y con `—`.
- [ ] **Paso 2:** Implementa.
- [ ] **Paso 3:** `cargo test -p avlt tui::` y clippy en verde.
- [ ] **Paso 4:** Commit `tui: Audio screen; services pane shared with System`.

### Task 8: Pantalla Video (pantallas + NDI)

**Archivos:** crear `crates/avlt/src/tui/screens/video/{mod.rs,displays.rs,ndi.rs,tests.rs}` y
`crates/avlt/src/tui/screens/display_mode.rs`; modificar `screens/system/*`, `app.rs` y `screen.rs`.

**Decisión:** igual que con los servicios, el flujo de cambio de modo (Display → Resolution → Rate → Confirm) sale del
overlay de System a `display_mode.rs` (`ModePane`) y se mueve tal cual, con sus tests. Video lo usa con `m`; en
System, `m` lleva a Video con el panel de modo abierto.

**Interfaces:**
- Consume:
  - `Feeds::{displays, ndi}` y `Display.connector` (Task 2);
  - `psys::monitors()`, para la posición y el área de trabajo;
  - `ndi::{check, services, config, install, launch, NdiApp::ALL}`.
- Produce: `VideoScreen` y `ModePane`.

**Contenido:**
- **DISPLAYS:** tabla con número (insignia), nombre, puerto (`connector.label()` o `—`), modo actual, primary y
  posición x,y de `monitors()`. Con `m`, el `ModePane`.
- **NDI**, en pestañas internas (`SubTabs`): Check, Services, Access Manager y Launch.
  - **Check** (`Enter` lo ejecuta): las notas, cada una con ✓/⚠/✗; los adaptadores con su `LinkGrade`; mDNS,
    firewall y puertos.
  - **Services:** desde `feeds.ndi`.
  - **Access Manager:** la ruta, si se encontró el archivo, grupos de envío/recepción, discovery e IPs.
  - **Launch:** lista de `NdiApp::ALL` con su descripción; `Enter` lanza la app en el runner. `MissingTool` muestra
    el aviso.
- Las fuentes NDI en vivo son fase 3.

- [ ] **Paso 1: Tests que fallan:**
  - Los tests del flujo de modo que ya existen en System pasan, movidos a `display_mode.rs`.
  - `system_m_opens_video_mode`.
  - `displays_connector_column`: un `Display` con `connector: Some(Hdmi)` muestra `HDMI`; con `None`, `—`.
  - `ndi_launch_runs_in_runner`: `Enter` sobre Monitor crea un trabajo y no bloquea (el resultado `Unsupported` en
    Linux se muestra como `Notice`).
  - `video_renders`: a 100×30 y a 170×48, con ejemplo y con `Failed`.
- [ ] **Paso 2:** Implementa.
- [ ] **Paso 3:** `cargo test -p avlt tui::` y clippy en verde.
- [ ] **Paso 4:** Commit `tui: Video screen (displays, mode, NDI)`.

### Task 9: Pestaña Tools y calculadoras

**Archivos:** crear `crates/avlt/src/tui/screens/tools/{mod.rs,calc/mod.rs,calc/forms.rs,calc/rows.rs,calc/tests.rs}`;
modificar `app.rs`, `screen.rs` y `palette.rs`.

**Interfaces:**
- Produce:
  - `pub enum Tool { Calc(CalcKind), Media, Ndi, Backup, Search, Weather, Timer }` (`Copy`);
  - `pub enum CalcKind` con las 14 calculadoras en el orden del CLI: `Subnet, Screen, Ledwall, Bitrate, Avoip,
    Projector, Pixelpitch, Brightness, Viewangle, Camera, Audiobw, Speaker, Cable, Dsp` (`Copy`, `ALL`, `title()`,
    `cli_name()`);
  - `ToolsScreen`, con la lista lateral agrupada (Calc / Media / NDI / Utilities) y `open(tool: Tool)`;
  - en la paleta, `Target::Tool(Tool)`. `cli_group` pasa a apuntar cada subcomando `calc X`, `media …` y `util X` a
    su `Target::Tool` concreto, no solo a la pestaña.
- Por calculadora, `fn form(kind) -> Form` y `fn compute(kind, &Form) -> Result<CalcView, FieldErrors>`, con
  `CalcView { headline: Vec<(String,String)>, rows: Vec<(String,String,Option<Level>)> }`.

**Formularios:**
- Campos, valores por defecto y unidades: los de las estructuras `XInput` de core y los ejemplos de la GUI actual:
  - `subnet` `192.168.1.0/24`;
  - `screen` distancia 6;
  - `ledwall` 10×5 con el primer preset de `led_cabinets()`;
  - `projector` ancho 3 m y throw ratio 1.5;
  - `pixelpitch` 2.6;
  - `brightness` 300 lux;
  - `viewangle` 5;
  - `camera` 4 mm;
  - `speaker` techo 3 m y sala 10×8;
  - `cable` 20 m;
  - `dsp` dBu `4`.
- Los enums (`Content`, `CableType`, `Distribution`, `PowerBasis`, los presets y las tarjetas Nova) son `Choice`; los
  `bool`, `Toggle`.
- Para portar los valores por defecto y `compute`, la referencia es `gui/calc.rs` (`Inputs`, `Default`, `compute`).
  Ese archivo se borra en la Task 14.

**Cálculo y resultado:**
- Se recalcula en cada `Changed`; no hay botón "Run".
- Un error de entrada lo devuelve `Form::number/int` o la validación del core (`Error::InvalidInput(msg)`); se asigna
  al campo correspondiente cuando se sabe cuál es, o al panel de resultado si no.
- Con error, el panel de resultado muestra solo el error. **Nunca** el resultado anterior.
- Las filas las forman a mano funciones por calculadora en `rows.rs`, con unidades y los helpers de formato del core.
  Nada de volcar JSON.
- El titular muestra 2–4 valores clave:
  - subnet: rango y hosts utilizables;
  - ledwall: resolución, tamaño y consumo;
  - screen: diagonal;
  - etc.
- ledwall muestra además el mapa de señal de `led_group_map` como texto, igual que el CLI, en un `ScrollText` si no
  cabe.
- `c` copia el resultado como texto (headline + filas).

- [ ] **Paso 1: Tests que fallan:**
  - `every_default_form_computes`: para cada `CalcKind::ALL`, `compute(kind, &form(kind))` es `Ok` y el titular no
    está vacío. Es el mismo criterio que los tests de `gui/calc.rs`.
  - `invalid_inputs_never_show_stale_result`: en subnet, `192.168.1.0/33` → `Err` en el campo CIDR, y el render no
    contiene el rango anterior. En screen, el aspect `16:0` → error.
  - `bad_numbers_marked`: `abc`, vacío y `-5` en un campo de distancia → error en ese campo; sin pánico.
  - `form_keys_are_text_in_tools`: con un campo enfocado, `q`, `1` y `?` se escriben; la pestaña no cambia.
  - `palette_opens_calculator`: en la paleta, "calc subnet" + `Enter` → pestaña Tools con Subnet abierta.
  - `renders_each_calc`: cada calculadora a 100×30 y a 170×48, sin pánico.
- [ ] **Paso 2:** Implementa. Si `tools/calc/forms.rs` o `rows.rs` pasan de unas 600 líneas, divídelos por grupo
  (red/vídeo/audio/LED).
- [ ] **Paso 3:** `cargo test -p avlt tui::` y clippy en verde.
- [ ] **Paso 4:** Commit `tui: Tools tab and calculators`.

### Task 10: Tools → Media

**Archivos:** crear `crates/avlt/src/tui/screens/tools/media/{mod.rs,view.rs,tests.rs}`.

**Interfaces (consume):**
- `avlt_core::media::{op::MediaOp, presets::{Preset, Channels, ExtractFormat, SAMPLE_RATES}, collect_inputs}`;
- `pmedia::{ffmpeg, run_job, probe}`;
- `cli::env::output_dir(KnownFolder::Music)` (en el runner).

**Contenido:**
- **Formulario:**
  - Operación (Choice): Convert / Normalize / Trim / Extract / Resample / Channels / Probe.
  - Ruta: Text. Se quitan las comillas y los espacios alrededor, porque Windows Terminal pega la ruta entre comillas
    al soltar un archivo.
  - Las opciones de cada operación (las mismas que la GUI):
    - preset;
    - sample rate y canales opcionales;
    - inicio y fin del recorte;
    - formato de extracción;
    - rate (de `SAMPLE_RATES`);
    - mono/estéreo.
  - Carpeta de salida: Text; vacío = la de por defecto.
- **Lanzar (`Enter`):** pone un trabajo en la **cola**. Varios trabajos se ejecutan uno tras otro, nunca a la vez.
- **Cola:** cada trabajo con `progress_line` (`i/n` y el nombre del archivo); `x` cancela el seleccionado.
  Cancelar mata ffmpeg y `run_job` ya descarta las salidas parciales.
- **Al terminar:** "Done: N ok, M failed → dir", y los fallidos con su motivo.
- **Probe:** muestra duración `hh:mm:ss.cc`, kHz, kbps y bits; si no hay pista de audio, "no audio stream found".
- `busy()` es `true` mientras haya trabajos, para que `q` pida confirmación.

- [ ] **Paso 1: Tests que fallan** (los que ejecutan ffmpeg, no; usan helpers puros y un directorio temporal):
  - `path_quotes_trimmed`: `"\"C:\\Show\\Música 1.wav\" "` → `C:\Show\Música 1.wav`.
  - `trim_rejects_folder`: Trim con una carpeta → error en el campo de ruta.
  - `empty_folder_message`: una carpeta temporal sin audio → el `Notice` o el error de `collect_inputs`, visible.
  - `missing_ffmpeg_hint` (`#[cfg(not(windows))]` o con un `MissingTool` simulado en el helper de resultado): el
    texto contiene `winget install Gyan.FFmpeg`.
  - `queue_runs_one_at_a_time`: dos `Enter` → dos trabajos en la cola y solo uno en marcha.
  - `cancel_marks_job`: `x` sobre el trabajo en marcha lo deja cancelado y `busy()` vuelve a `false` cuando termina.
  - `media_keys_are_text`.
- [ ] **Paso 2:** Implementa.
- [ ] **Paso 3:** `cargo test -p avlt tui::` y clippy en verde.
- [ ] **Paso 4:** Commit `tui: Tools media jobs`.

### Task 11: Tools → Utilidades y NDI

**Archivos:** crear `crates/avlt/src/tui/screens/tools/util/{backup.rs,search.rs,weather.rs,timer.rs,tests.rs}`.

**Interfaces (consume):**
- `avlt_core::sys::{fsops::{backup, search}, weather::{weather_url, WeatherFormat}, duration::{parse_duration,
  format_countdown}, format::countdown_level}`;
- `psys::{fetch_weather, open_path, beep}`;
- `Config::weather_city()` (en el runner).

**Contenido:**
- **Backup:** origen y destino (con las comillas quitadas). `Enter` ejecuta la copia en el runner con una línea "Copying…".
  El resultado muestra la carpeta creada, los archivos, el tamaño y los fallos. Nunca sobrescribe; ya lo garantiza
  `backup`.
- **Search:** patrón y carpeta (por defecto, la del usuario). Lista de resultados (ruta, tamaño, fecha). `Enter`
  abre el resultado con `open_path`; `c` copia la ruta.
- **Weather:** ciudad (por defecto la de `avlt.toml`) y formato (Choice Full/Short/Mini). Se pide **sin color**
  (`color = false`) y se muestra en `ScrollText`. Cualquier secuencia ANSI que quede se elimina antes de dibujar.
- **Timer:**
  - duración (Text: `5m`, `30s`, `1h30m`; un número solo son minutos) y etiqueta;
  - cuenta atrás en grande, coloreada con `countdown_level` y basada en el `Tick` de la app;
  - `Space` pausa, `x` para;
  - al llegar a cero, 3 pitidos con `beep(1000, 300)` en el runner, y la cuenta en rojo parpadea.
- **NDI:** la entrada de Tools lleva a la pestaña Video, pestaña interna Launch.

- [ ] **Paso 1: Tests que fallan:**
  - `timer_parse_and_count`: `"1m30s"` + 3 ticks simulados de 30 s cada uno → texto `00:00` y estado terminado. Se
    usa un reloj inyectable con `Instant` de prueba.
  - `timer_invalid_duration_marks_field`: `"5x"` → error en el campo.
  - `weather_strips_ansi`: `"\x1b[38;5;226mSunny\x1b[0m"` → `Sunny`.
  - `search_enter_opens_selected` (`#[cfg(not(windows))]`, carpeta temporal con 2 archivos): un `Enter` produce una
    sola llamada al trabajo de abrir, con la ruta de la fila seleccionada.
  - `backup_into_tempdir` (`#[cfg(not(windows))]`): copia una carpeta temporal y el resultado muestra 2 archivos.
  - `ndi_entry_goes_to_video`.
- [ ] **Paso 2:** Implementa.
- [ ] **Paso 3:** `cargo test -p avlt tui::` y clippy en verde.
- [ ] **Paso 4:** Commit `tui: Tools utilities (backup, search, weather, timer)`.

### Task 12: Informes de System con vistas propias y pulido de Home

**Archivos:** `crates/avlt/src/tui/screens/system/reports.rs` y `crates/avlt/src/tui/screens/home/panels.rs`.

**Contenido:**
- El overlay `i` deja de usar la vista genérica de `serde_json::Value`. Cada informe tiene sus filas formadas a mano
  con `Rows`:
  - **System info:** fabricante/modelo, SO y build, CPU, RAM, GPU con VRAM, almacenamiento.
  - **USB devices:** tabla de nombre, fabricante y estado.
  - **Disks:** tabla con modelo, tamaño, tipo, salud (coloreada) y volúmenes con su barra.
  - **Monitors:** pantallas con resolución y posición, y los físicos con fabricante, modelo y serie.
  - **Battery:** carga con su nivel, salud y estado, o "No battery (desktop PC)".
  - **Startup programs:** tabla de nombre, comando y origen.
- **Home, panel EDID:** los avisos largos se parten por palabras; nunca se cortan a media palabra. Si no caben, se
  añade "+N more".

- [ ] **Paso 1: Tests que fallan:**
  - `reports_no_json_keys`: cada informe con datos de ejemplo no contiene claves con guion bajo como
    `total_bytes` o `free_bytes`; contiene etiquetas legibles ("Total", "Free").
  - `battery_none_text`.
  - `home_edid_wraps`: con un aviso de 90 caracteres en un panel de 60 columnas, ninguna línea termina a media
    palabra, y si sobra texto aparece "+1 more".
- [ ] **Paso 2:** Implementa.
- [ ] **Paso 3:** `cargo test -p avlt tui::` y clippy en verde.
- [ ] **Paso 4:** Commit `tui: dedicated System report views; Home EDID wrapping`.

### Task 13: Paleta completa y retirada de los placeholders

**Archivos:** `crates/avlt/src/tui/{palette.rs,app.rs,screen.rs,chrome.rs}`.

**Contenido:**
- Se borran `Placeholder`, `chrome::render_placeholder` y `Tab::cli_hint` (o se dejan solo si algo más los usa).
- La paleta tiene, además de las pestañas:
  - **todas las herramientas:** las 14 calculadoras, Media, Backup, Search, Weather y Timer;
  - **las acciones nuevas:** Ping, Ports, Speed test, IP config, Flush DNS, Restart adapter, Audio services, Display
    mode, NDI check y Launch NDI app (una por app).

  Cada una con su `Target`. Las que cambian el sistema abren su pantalla o su diálogo, nunca ejecutan directamente.
- `?` (ayuda) y el pie muestran las teclas de cada pantalla nueva.

- [ ] **Paso 1: Tests que fallan:**
  - `palette_covers_every_cli_command`: cada subcomando de `Cli::command()` (salvo `gui` y `tui`) aparece en la
    paleta con un `Target` que no es solo una pestaña.
  - `palette_actions_never_execute_destructive`: "Flush DNS" abre Network en IP config sin lanzar nada; "Restart
    adapter" abre su `Confirm` y no ejecuta.
  - `no_placeholder_text`: ninguna pestaña dibuja "Coming soon".
- [ ] **Paso 2:** Implementa.
- [ ] **Paso 3:** `cargo test -p avlt tui::` y clippy en verde.
- [ ] **Paso 4:** Commit `tui: full palette; remove placeholders`.

### Task 14: Retirada de la GUI

**Archivos:**
- Borrar `crates/avlt/src/gui/`.
- Modificar:
  - `crates/avlt/src/main.rs`, `crates/avlt/src/cli/mod.rs`;
  - `crates/avlt/Cargo.toml` y el `Cargo.toml` del workspace (quitar `eframe`), y `Cargo.lock`;
  - `crates/avlt-platform/src/console.rs`: quitar `detach_console`, `show_error_dialog` y `startup_error_text` si ya
    nadie los usa, con sus tests;
  - `crates/avlt-platform/src/admin.rs`: el test usa `"tui"` en lugar de `"gui"`;
  - `crates/avlt/tests/cli.rs`;
  - `crates/avlt/src/jobs.rs`: comentarios;
  - los comentarios que nombran la GUI (lista en el inventario: `cli/ndi.rs`, `cli/media.rs`, `platform/ndi.rs`,
    `platform/media.rs`, `process.rs`, `cleanup.rs`, `monitor.rs`, `core/net/model.rs`, `format.rs`, `op.rs`,
    `sys/model.rs`, `sys/format.rs`, `edid/report.rs`, `tui/mod.rs`, `system/procs.rs`) y `avlt.example.toml`;
  - `.github/workflows/ci.yml`: un paso que imprime el tamaño de `avlt.exe` (`ls -l target/release/avlt.exe`).

**Contenido:**
- `Command::Gui` pasa a `#[command(hide = true)]`, con el about "Opens the terminal UI (the graphical interface was
  removed)", y ejecuta `tui::run()`. `avlt --help` ya no lista `gui`; `avlt gui` sigue funcionando una versión más.
- El doble clic y `avlt` sin argumentos no cambian.
- `serde_json` `preserve_order`: se mantiene si el TUI lo usa para algún orden visible; si no, se quita.
- Tamaño del `.exe`: anota en el informe el tamaño antes y después, con el `ls -l` del CI de los dos commits, más un
  `cargo build --release -p avlt` en Linux como referencia.

- [ ] **Paso 1: Tests que fallan:**
  - `cli.rs`: `help_lists_all_groups` ya no incluye `gui` en la ayuda.
  - `gui_alias_is_hidden_and_opens_tui`: `avlt gui --help` sale con código 0 y contiene "terminal UI".
  - El `grep` de verificación (Paso 3) da vacío.
- [ ] **Paso 2:** Implementa y regenera `Cargo.lock` con `cargo update -p avlt --offline` o un `cargo build`, sin
  subir otras versiones (`git diff Cargo.lock` solo debe mostrar crates quitados).
- [ ] **Paso 3:** Verifica:
  - `grep -rniE "egui|eframe|avlt gui|graphical" crates/ README.md avlt.example.toml` solo encuentra el alias oculto
    y su test;
  - `cargo test --workspace --locked`, los dos clippies y `fmt` en verde;
  - un `cargo build --release -p avlt` en Linux compila.
- [ ] **Paso 4:** Commit `Remove the egui GUI; avlt gui is a hidden alias of the terminal UI`.

### Task 15: README, capturas y verificación final

**Archivos:** `README.md`, `docs/tui/*.png` (regenerar con `export_readme_screenshots` y añadir network, audio, video
y tools), `docs/superpowers/specs/2026-11-29-avlt-tui-design.md` (marcar la fase 2 como hecha, sin reescribirla).

- [ ] **Paso 1:** README:
  - la sección del TUI describe las 8 pestañas;
  - se quitan "kept until phase 2" y todas las menciones a la GUI;
  - la línea de AVToolbox/NetMaint dice que los sustituye el TUI;
  - la tabla de teclas añade las de las pantallas nuevas;
  - las capturas: las 8, cada una con su leyenda.
- [ ] **Paso 2:** Regenera todas las capturas (incluye el cambio de gráficas alineadas a la derecha) y míralas una a
  una antes de commitear.
- [ ] **Paso 3:** Verificación completa (`fmt`, los dos clippies y tests) y un pty manual a 170×48 y a 100×30:
  - recorre las 8 pestañas;
  - abre una calculadora desde la paleta;
  - escribe en formularios (`q` dentro de un campo no sale);
  - `q` final, con la terminal restaurada.

  Di de forma explícita que Windows no se probó aquí.
- [ ] **Paso 4:** Commit `docs: terminal UI phase 2 in README`.
