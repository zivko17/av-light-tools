# avlt TUI — diseño

Fecha: 2026-11-29 · Estado: fases 1 y 2 hechas (la fase 3 sigue pendiente)

## Por qué

El autor no está contento con la GUI actual (`avlt gui`, egui/eframe): le parece "cutre y poco funcional".
Al revisar el código se ven tres causas:

- Casi todo resultado se muestra con un visor genérico de JSON (`gui/widgets.rs`, `show_value`/`table`). Ninguna
  herramienta tiene una vista pensada para ella.
- Llegar a una herramienta cuesta varios pasos: barra lateral, pestaña, formulario y botón "Run".
- Nada está en vivo salvo dentro de pestañas concretas. No hay una pantalla que de un vistazo diga cómo está el rig.

El motor (`avlt-core`, `avlt-platform`) funciona y tiene tests. El problema está solo en la capa de presentación.

Se aprobó una maqueta (ratatui, datos ficticios) con 5 pantallas: Inicio, Escaneo, Sistema, EDID y paleta de comandos.
Esa maqueta es la referencia visual de este diseño. Captura de cada pantalla en
`docs/superpowers/specs/2026-11-29-avlt-tui-mockup/` y el código desechable que la generó en
`docs/superpowers/specs/2026-11-29-avlt-tui-mockup/mockup.rs`. Ese archivo no se compila ni se reutiliza.

## Qué es

Una interfaz de terminal a pantalla completa, de estilo netwatch: fondo oscuro, paneles con borde redondeado, gráficas
braille, todo con teclado y ratón. Vive dentro del mismo `avlt.exe` y **sustituye a la GUI**.

Lo que el autor mira siempre en un bolo, y por tanto lo que va en la pantalla de inicio: **red, escaneo de IPs,
sistema, audio, vídeo y EDID**.

## Objetivos

1. `avlt` sin argumentos abre el TUI: doble clic en el Explorador, o desde una terminal. `avlt <grupo> <comando>` no
   cambia: mismos nombres, `--json` y códigos de salida.
2. La pantalla de Inicio muestra en vivo las 6 áreas de arriba, sin pulsar nada.
3. Cada herramienta tiene una vista propia: tablas ordenables y filtrables, valores en grande, avisos con color y
   explicación. Nunca un volcado genérico de JSON.
4. Cualquier herramienta está a dos teclas como máximo: número de pestaña o `Ctrl+P` (paleta con búsqueda difusa).
5. Al terminar la fase 2, el TUI cubre todo lo que hoy hace la GUI, y la GUI y `eframe` se eliminan.
6. Las mismas garantías de seguridad que el CLI: confirmación para acciones que cambian el sistema, comprobación de
   administrador, procesos protegidos intocables, EDID de solo lectura y nunca sobrescribir archivos.

## No objetivos

- No se cambia la lógica de `avlt-core`/`avlt-platform` salvo para añadir lo que una vista necesite (p. ej. portapapeles).
- No se cambia el CLI. Tampoco se cambian los `.ps1`, `.ahk`, `.bat`, `AVToolbox/` ni `NetMaint/`.
- Vúmetros de audio, descubrimiento de fuentes NDI en vivo, clasificación de equipos/servicios en el escaneo y cruce
  de EDID con el modo activo de Windows son fase 3 y llevarán su propio diseño. En fases 1 y 2, los paneles que en la
  maqueta mostraban eso enseñan lo que hay: dispositivos de audio y volumen, servicios NDI y procesos, puertos abiertos
  vía `portscan` bajo demanda, y avisos de `edid check`. Las pocas funciones de plataforma nuevas que sí entran en
  fases 1 y 2 están listadas en "Trabajo nuevo en el motor".
- No es multiplataforma. Fuera de Windows el TUI debe arrancar y mostrar "Not supported on this system" en cada panel
  que dependa de la plataforma (esto sirve para los tests en Linux), pero no es un producto para Linux.

## Anti-objetivos (fallaría aunque funcione)

- Que se vea como la GUI actual pasada a texto: formularios con botón "Run" y resultados en clave/valor.
- Que la interfaz se congele mientras escanea, hace ping o lee WMI. La UI nunca espera a la plataforma.
- Que deje la terminal rota al salir, tanto por error como por pánico: cursor oculto, modo raw activo o pantalla
  alternativa sin cerrar.
- Que una acción peligrosa se dispare con una sola tecla sin confirmación.

## Restricciones

- Un solo ejecutable Windows x64, sin DLLs. Rust estable, `edition = 2024` y lints del workspace (`unwrap_used` y
  `expect_used` dan aviso, `-D warnings` en CI). `#![forbid(unsafe_code)]` sigue en el binario.
- CI en Linux (fmt, clippy, test) y Windows (clippy, test, build release). Todo lo del TUI que no sea plataforma se
  testea en Linux.
- Terminales objetivo: Windows Terminal (el predeterminado en Windows 11) y la consola clásica (conhost) de Windows 10.
  El objetivo visual es Windows Terminal. En conhost puede verse más sencillo, pero tiene que funcionar.
- Código, comentarios y textos de la app en **inglés**, como el resto del repo y el CLI (confirmado por el autor). La
  maqueta estaba en español solo para enseñarla.
- **Tamaño de referencia: terminal maximizada** (la maqueta es 170×48, confirmado por el autor). El layout completo es
  el principal y el más cuidado. Los más pequeños son para que no se rompa, no para el uso diario.

## Enfoques considerados

1. **El TUI sustituye a la GUI** — *elegido por el autor.* Se construye en fases. Mientras el TUI no cubra todo, la
   GUI sigue disponible con `avlt gui`, y al final de la fase 2 se borra. Una sola interfaz que mantener, `.exe` más
   pequeño y sin dependencia de OpenGL. Se pierde soltar archivos sobre la ventana, pero Windows Terminal pega la
   ruta al soltar un archivo, así que funciona casi igual.
2. Conviven TUI y GUI para siempre. Descartado: tres interfaces sobre las mismas funciones, todo se hace dos veces, y
   la GUI que no gusta sigue ahí.
3. TUI en un ejecutable aparte. Descartado: rompe el "un solo `.exe` portable".

## Diseño

### Arranque y ciclo de vida

- `avlt` sin subcomando → TUI, tanto si la consola es propia (doble clic) como si se lanza desde una terminal. Esto
  sustituye la rama actual de `main.rs`, que abre la GUI con doble clic e imprime la ayuda desde terminal. La ayuda
  sigue en `avlt --help`.
- Nuevo subcomando explícito `avlt tui`. `avlt gui` abre la GUI durante las fases 1 y 2. Cuando la GUI se elimina,
  `avlt gui` queda como alias oculto de `avlt tui` durante una versión, para no romper accesos directos.
- Si stdout no es una terminal (redirigido), `avlt` sin argumentos imprime la ayuda como hoy, en vez de abrir el TUI.
- Entrada en pantalla alternativa + modo raw + captura de ratón. Al salir (`q`, `Ctrl+C`, error o pánico) se restaura
  siempre la terminal. El release usa `panic = "abort"`, así que la restauración va en un panic hook (que se ejecuta
  antes del abort) y en un guard `Drop` para la salida normal.
- Al arrancar con consola propia (doble clic), avlt intenta maximizar la ventana
  (`ShowWindow(GetConsoleWindow(), SW_MAXIMIZE)` u otro equivalente que funcione también en Windows Terminal). Es un
  intento: si la terminal no lo permite, no pasa nada y el layout se adapta. Desde una terminal ya abierta no se toca
  el tamaño. Es una función nueva y pequeña en `avlt_platform::console`, de fase 1.
- Tamaño mínimo 100×30. Por debajo se muestra un aviso centrado "Enlarge the window (100×30 min)" en lugar de un layout
  roto. Entre 100 y 140 columnas, Inicio pasa a 2 columnas (ver Layout adaptable).
- Admin: la cabecera muestra si el proceso es administrador. Para una acción que lo exige, un diálogo ofrece
  "Relaunch as administrator", que llama a `avlt_platform::admin::relaunch_elevated(&["tui"])` y cierra la instancia
  actual si tiene éxito. Si falla, el error aparece en la barra de estado.

### Estructura visual (común a todas las pantallas)

- **Cabecera (1 línea):** insignia `◆ avlt`, pestañas numeradas `1 Home 2 Network 3 Scan 4 System 5 Audio 6 Video
  7 EDID 8 Tools`, y a la derecha el nombre del equipo, el estado de admin y la hora.
- **Cuerpo:** paneles con borde redondeado, título en color de su área y una pista abajo a la derecha (p. ej.
  `2 detail`, `last 2 min`).
- **Pie (1 línea):** las teclas de la pantalla actual como insignias y `Ctrl+P commands` a la derecha. Los mensajes
  temporales ("Copied 192.168.1.71", errores) sustituyen al pie durante 4 s.
- **Paleta de colores** (la de la maqueta): fondo `#0A0D13`, bordes `#2C3644`, texto `#D0D8E2`, apagado `#6C7888`,
  cian `#56D6E8` (acento y red), verde `#76DE80` (ok), ámbar `#F2C052` (aviso), rojo `#F66666` (error), magenta
  `#C884F4` (audio y TX), azul `#689CFC` (sistema), selección `#14303C`. Va en un único módulo `theme`.
- **Semáforo fijo:** verde = bien, ámbar = mirar, rojo = problema. Se usa igual en latencias, cargas, discos y
  comprobaciones EDID. Los umbrales viven junto a cada vista y se testean.

### Pestaña "Tools" (8)

Las calculadoras ocupaban una pestaña en la maqueta. Para que todo quepa en 8 teclas, la pestaña 8 es **Tools** y
tiene una lista lateral agrupada:

- **Calc** (14 calculadoras)
- **Media**
- **NDI**
- **Utilities**

Todo se alcanza también desde la paleta.

### Pantallas

Cada pantalla indica de dónde salen los datos (todo ya existe en `avlt-platform` o `avlt-core` salvo lo marcado
como **nuevo**).

**1 Home** (maqueta `1-inicio.png`). Paneles en vivo:

| Panel | Datos | Refresco |
|---|---|---|
| Network | `net::default_adapter`/`adapters` (nombre, estado, velocidad, IPv4, gateway, DNS, MAC); IP pública vía `public_ip` una vez al abrir; sparklines RX/TX vía `traffic` | 1 s (IP pública: al abrir y con `r`) |
| Traffic | gráfica braille RX/TX de los últimos 120 s del adaptador por defecto | 1 s |
| Latency | ping a gateway + destinos configurados (`[tui] watch = [...]` en `avlt.toml`; por defecto gateway y 1.1.1.1), valor actual y sparkline | 1 s |
| System | CPU/RAM/GPU/disco del sistema vía telemetría; top 4 procesos por CPU | 2 s |
| Audio | salida y entrada predeterminadas (nombre) vía `audio_devices` y volumen/silencio de la salida predeterminada vía `AudioReport`; estado de servicios de audio vía `audio_services`. Formato y volumen de entrada: fase 2 (nuevo) | 5 s |
| Video | monitores conectados (nombre, resolución y Hz, principal) vía `monitors`/`displays`; servicios y procesos NDI vía `ndi::services`. Columna de puerto (HDMI/DP): fase 2 (nuevo) | 5 s |
| Scan | resultado del último escaneo (de esta sesión) en tabla compacta; `s` lanza uno nuevo | bajo demanda |
| EDID | por pantalla: nombre, ID del fabricante y año, y el resumen de `edid check` (✓/⚠/✗) | al abrir y con `r` |

`Tab`/`Shift+Tab` mueven el foco entre paneles y `Enter` abre la pestaña de detalle del panel enfocado. El escaneo
no se lanza solo al abrir, porque hace ruido en la red y tarda. La primera vez el panel muestra "Press s to scan
192.168.1.0/24".

**2 Network.** Columna izquierda con la lista de adaptadores (el predeterminado marcado). A la derecha, en pestañas
internas: `Info` (todo `net info` del adaptador), `Traffic` (gráfica grande), `Ping` (pingmulti con tabla: destino,
último, mín/med/máx, jitter, pérdida y sparkline; añadir y quitar destinos con `a`/`d`), `Ports` (portcheck/portscan
a un host), `Connections`, `Speedtest`, `IP config` (setip estática/DHCP/perfil de `avlt.toml`, flushdns y reset NIC,
todo con confirmación y admin).

**3 Scan** (maqueta `2-escaneo.png`). Barra superior con rango, interfaz, progreso (`hosts probed/total`), recuento por
color y filtro activo. Tabla: estado, IP, nombre, MAC, fabricante (OUI), latencia con barra y "servicios". En fases 1
y 2, "servicios" se rellena con los puertos abiertos solo cuando el usuario ha lanzado `t` (portscan) sobre ese host;
la clasificación automática es fase 3. El panel derecho muestra el detalle del host seleccionado, su ping de los
últimos 60 s (empieza a medirse al seleccionarlo) y acciones:

- `p` ping continuo
- `w` abrir `http://<ip>` en el navegador
- `t` escanear puertos
- `c` copiar IP (`C` copia la MAC)

Ordenación con `o` (IP, nombre, fabricante, latencia) y filtro con `/` (texto libre sobre todas las columnas). Los hosts
aparecen en la tabla a medida que responden, no al final.

**4 System** (maqueta `3-sistema.png`). Carga por núcleo (**nuevo**, ver abajo), gráfica de CPU, memoria/GPU, discos y USB, y la tabla de
procesos ordenable y filtrable.

- `k` cierra **solo el proceso seleccionado** (ese PID, vía `avlt_platform::sys::kill(pid)`), nunca todas las
  instancias con ese nombre. El diálogo de confirmación muestra nombre, PID y memoria. Los procesos excluidos por el
  CLI y la GUI (`critical` y `is_protected_process`) van marcados con `◆` en gris, y `k` sobre ellos solo muestra
  "Protected system process". El TUI no ofrece `--include-critical`. Cerrar todas las instancias por nombre sigue en
  `avlt sys killp`. *(Decisión mía: en un PC de show, matar por nombre desde una fila es demasiado fácil de equivocar.)*
- `i` abre los informes (`info`, `usb`, `disks`, `monitors`, `battery`, `startup`).
- `x` abre la limpieza: primero el análisis, que dice cuánto se liberaría; luego la confirmación.
- `a` abre los servicios de audio (reinicio con confirmación).
- `m` cambia el modo de pantalla (resolución y Hz, con confirmación).

**5 Audio.** Lista de dispositivos de salida y entrada (predeterminado marcado, formato y volumen) y estado de los
servicios de audio con reinicio. Los vúmetros de la maqueta son fase 3; en su lugar va el volumen como barra.

**6 Video.** Monitores (nombre, puerto, modo actual, principal y posición), acceso a "change mode" (lo mismo que
System `m`) y el bloque NDI: `ndi check` (diagnóstico de red con ✓/⚠/✗), servicios y procesos, configuración de Access
Manager y lanzar apps de NDI Tools. Las fuentes NDI en vivo son fase 3.

**7 EDID** (maqueta `4-edid.png`). Lista de pantallas (en vivo + registro, desconectadas en gris) y, para la
seleccionada, ficha de identidad, comprobaciones de `edid check` con una línea de explicación cada una, tabla de modos
(nativo resaltado), y un panel hex comentado que se muestra u oculta con `h`.

- `e` exporta el `.bin`, igual que `edid dump`: nunca sobrescribe.
- `d` compara con otra pantalla o con un archivo (`edid diff`) y muestra las diferencias lado a lado.
- `o` abre un `.bin` desde una ruta.
- `c` copia el informe en texto.

**8 Tools.**

- **Calc:** formulario a la izquierda y resultado a la derecha, recalculado en cada tecla. No hay botón "Run". Los
  resultados principales van en grande. Los errores de entrada se marcan en el propio campo, en rojo.
- **Media:** campo de ruta (se puede pegar o soltar el archivo), preset u opciones, y una cola de trabajos con barra de
  progreso y cancelación. Si falta ffmpeg, un mensaje con el comando `winget install`.
- **NDI:** acceso a lo mismo que en 6 Video.
- **Utilities:** backup, search, weather y un timer que se muestra en grande.

**Hex comentado (EDID):** `avlt-core` solo tiene `edid::to_hex`. Las anotaciones por rango de bytes (cabecera,
fabricante, DTD n, descriptor de rango/nombre, extensión CTA, checksum) son **nuevas**: una función pura en
`avlt-core::edid` que devuelve `(offset, len, etiqueta)` para un EDID decodificado, testeada en Linux. Fase 1.

**Paleta `Ctrl+P`** (maqueta `5-paleta.png`). Búsqueda difusa sobre:

- todas las herramientas y acciones (nombre + descripción, las mismas que en el `--help` del CLI)
- los hosts del último escaneo
- las pantallas EDID

Además muestra las 5 últimas acciones usadas, solo en memoria, sin escribir nada a disco. `Enter` navega a la pantalla
o ejecuta la acción; las acciones peligrosas pasan igualmente por su diálogo de confirmación.

### Teclado y ratón

| Tecla | Acción |
|---|---|
| `1`–`8` | pestaña |
| `Ctrl+P` o `:` | paleta |
| `Tab` / `Shift+Tab` | panel siguiente / anterior |
| `↑↓` `PgUp/PgDn` `Home/End` | mover en listas |
| `Enter` | abrir / acciones |
| `Esc` | cerrar diálogo / volver |
| `/` | filtrar |
| `o` | ordenar |
| `r` | refrescar |
| `c` | copiar |
| `?` | ayuda con todas las teclas de la pantalla |
| `q` | salir (con confirmación si hay trabajos en marcha) |

Los números y las letras sueltas no actúan mientras un campo de texto tiene el foco.

Ratón: clic en pestañas, filas y botones de diálogo; rueda en listas.

### Gráficas en conhost

Consolas, la fuente de la consola clásica en Windows 10, no tiene caracteres braille. Si existe la variable `WT_SESSION`
(Windows Terminal), las gráficas usan braille; si no, usan medio bloque (`Marker::HalfBlock`). `avlt.toml` puede
forzarlo con `[tui] graphs = "braille" | "block"`.

### Layout adaptable

- **≥ 140 columnas:** el layout de la maqueta.
- **100–139 columnas:** Home en 2 columnas (Network+Latency, System+Audio, Video+EDID, Scan ocupa todo el ancho), y los
  paneles laterales de detalle (Scan, EDID) se pliegan bajo la tabla.
- **< 100×30:** el aviso de tamaño.

### Arquitectura

Nuevo módulo `crates/avlt/src/tui/`, hermano de `cli/` y `gui/`, con la misma regla que la GUI: ninguna lógica de
negocio, solo estado de pantalla y dibujo.

- `tui/mod.rs` — `run()`: preparar terminal, guard, panic hook, bucle principal.
- `tui/app.rs` — `App`: pestaña activa, foco, paleta, diálogos y notificaciones. Función
  `handle(event) -> Option<Effect>` sin E/S, testeable.
- `tui/theme.rs` — colores, estilos, semáforo y marcador de gráfica.
- `tui/widgets/` — piezas reutilizables: panel, barra segmentada, tabla ordenable y filtrable, diálogo de
  confirmación, campo de texto, gráfica con historia (ring buffer), insignias de teclas.
- `tui/screens/` — `home`, `network`, `scan`, `system`, `audio`, `video`, `edid`, `tools/{calc,media,ndi,util}`. Cada
  pantalla tiene un struct de estado con `update(msg)` (como `gui/`) y un `render(frame, area, &state)`.
- `tui/palette.rs` — índice de comandos y búsqueda difusa.

**Trabajo en segundo plano.** `gui/task.rs` ya resuelve esto: runtime Tokio propio, canal y cancelación, con `Task` y
`Live` testeados sin ventana. Solo depende de egui en `Repaint`. Se mueve a un módulo compartido `crates/avlt/src/jobs.rs`
con un `Waker` genérico. La GUI lo implementa con `ctx.request_repaint()` y el TUI enviando un evento `Wake` por el
canal del bucle principal. La GUI pasa a usar `jobs` hasta que se borra.

**Bucle principal.** Un hilo lee los eventos de crossterm y los manda a un canal `mpsc<Event>`. Al mismo canal llegan
los `Wake` de los trabajos y un `Tick` cada 250 ms (reloj y animaciones). El bucle bloquea en el canal, aplica los
eventos, sondea los trabajos (`poll()` en cada pantalla, como hoy en la GUI) y redibuja solo si algo cambió. Los
monitores en vivo corren como `Live` en el runner aunque su pestaña no esté visible, para que las gráficas tengan
historia. Se paran al salir.

**Dependencias nuevas:** `ratatui` y `crossterm` (última versión estable al añadirlos, fijada en `Cargo.lock`), y el
algoritmo de búsqueda difusa. Mi elección: escribirlo a mano (subsecuencia con puntuación por contigüidad e inicio de
palabra, < 100 líneas, testeado) en vez de añadir una dependencia. Al borrar la GUI se quitan `eframe` y sus features.

**Portapapeles (nuevo en plataforma):** `avlt_platform::clipboard::set_text(&str) -> Result<()>` con la API Win32
(`OpenClipboard`/`SetClipboardData`, `CF_UNICODETEXT`). Fuera de Windows devuelve `Unsupported`. Hay que añadir la
feature `Win32_System_DataExchange` (y las de memoria global que pida) al crate `windows`.

**Configuración:** sección nueva opcional `[tui]` en `avlt.toml` con `watch` (destinos de latencia: lista de IPs o
nombres) y `graphs`. `avlt_core::config::Config` usa `deny_unknown_fields`, así que hay que añadir el campo a `Config`
(en `avlt-core`), con tests de parseo. Consecuencia aceptada: un `avlt.exe` anterior rechaza un `avlt.toml` que tenga
`[tui]`; el README lo avisa. Se documenta en `avlt.example.toml` y en el README.

### Trabajo nuevo en el motor (fases 1 y 2)

El revisor comprobó el código y estas piezas no existen. Decisión mía sobre en qué fase entran:

| Pieza | Dónde | Fase | Hasta entonces |
|---|---|---|---|
| Escaneo en streaming: cada host vivo se emite al responder (IP + latencia); MAC/fabricante/nombre se completan después, cuando se lee la tabla de vecinos y el DNS inverso. Nueva función en `avlt_platform::net` con un callback por host, que la actual `scan` reutiliza para no duplicar código. | platform | 1 | — |
| Carga por núcleo en la telemetría (`sysinfo` ya la da): campo nuevo `cpu_per_core: Vec<f32>` en `Telemetry`. | core + platform | 1 | — |
| Hex comentado del EDID | core | 1 | — |
| Portapapeles | platform | 1 | — |
| Puerto del monitor (HDMI/DP/DVI/interno) vía `QueryDisplayConfig` (`outputTechnology`). | platform | 2 | sin columna de puerto |
| Formato (Hz/bits/canales) de cada dispositivo de audio, volumen de la entrada predeterminada y volumen por dispositivo (Core Audio). | platform | 2 | nombre + predeterminado; volumen solo de la salida predeterminada |

Todo lo de plataforma se prueba solo en Windows (CI `windows-latest`). Lo que sea lógica pura va en `avlt-core` con
tests en Linux. `avlt net scan` mantiene su salida y su `--json` actuales.

### Tests

- Estado: cada `update(msg)`/`handle(event)` con tests unitarios (navegación, filtros, ordenación, diálogos, la paleta
  y la regla de que un proceso protegido nunca llega a un `Effect::Kill`).
- Dibujo: tests con `ratatui::backend::TestBackend` que dibujan cada pantalla con datos de ejemplo y comprueban texto
  clave en el buffer (títulos, valores, avisos) y que nada entra en pánico a 100×30, 140×40 y 200×60. También el aviso
  de terminal pequeña.
- Plataforma no soportada: en Linux, cada pantalla dibuja "Not supported on this system" sin pánico.
- Restauración de terminal: el guard es una función testeable sobre un escritor de prueba que comprueba que se emiten
  las secuencias de salida.
- CI no cambia de forma: los tests nuevos corren en el job de Linux. El smoke test de Windows añade
  `avlt --help` (sin abrir el TUI, porque CI no tiene TTY).

### Fases

**Fase 1 — base + Home, Scan, System, EDID.**

- `jobs` compartido.
- Las piezas de fase 1 de "Trabajo nuevo en el motor".
- Esqueleto del TUI: terminal, bucle, cabecera y pie, pestañas, foco, ratón, diálogos, ayuda `?`, paleta.
- Las cuatro pantallas con datos reales.
- Portapapeles.
- `avlt` sin argumentos abre el TUI; `avlt tui`. La GUI sigue en `avlt gui`.
- Pestañas 2, 5, 6 y 8 visibles con un "Coming soon — use `avlt gui`" y el comando CLI equivalente.

**Fase 2 — paridad y retirada de la GUI. Hecha:** las ocho pestañas están completas, el README documenta el TUI con una
captura por pestaña y la GUI (`eframe`) se ha eliminado; `avlt gui` es un alias oculto del TUI. Texto original: Network, Audio, Video y Tools completos, con las piezas de fase 2 de
"Trabajo nuevo en el motor". README actualizado (sección de uso
con capturas del TUI). Se borra `gui/` y `eframe`, y `avlt gui` pasa a ser alias oculto. Se comprueba el tamaño del
`.exe` antes y después.

**Fase 3 — funciones nuevas** (diseño aparte): vúmetros, fuentes NDI en vivo, clasificación de equipos/servicios en el
escaneo, cruce EDID con el modo activo.

## Lo que queda a criterio de quien lo construya

- La distribución exacta de cada pantalla no mostrada en la maqueta (Network, Audio, Video, Tools), siguiendo el estilo
  de las que sí lo están.
- Los nombres internos de tipos y módulos más allá de los fijados aquí.
- Los umbrales concretos del semáforo, si se justifican y se testean (punto de partida: latencia > 1.5 ms ámbar y > 30 ms
  rojo en LAN; carga > 65 % ámbar y > 85 % rojo; disco libre < 15 % ámbar y < 8 % rojo).
- Cómo se reparte la fase 1 en tareas y commits.
