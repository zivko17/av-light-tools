//! `avlt.toml` configuration, read from the directory that holds the executable.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::{Error, Result};

/// Name of the config file next to the executable.
pub const CONFIG_FILE: &str = "avlt.toml";
/// Portable output folder next to the executable.
pub const PORTABLE_OUTPUT_DIR: &str = "_OUTPUT";
/// City used by `util weather` when none is configured.
pub const DEFAULT_WEATHER_CITY: &str = "Madrid";

/// User configuration. Every field is optional.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Network interface used by `net setip` and friends.
    pub iface: Option<String>,
    /// City for `util weather` (default: [`DEFAULT_WEATHER_CITY`]).
    pub weather_city: Option<String>,
    /// Output folder override; relative paths are resolved against the exe folder.
    pub output_dir: Option<PathBuf>,
    /// Named IP profiles for `net setip <name>`.
    pub ip_profiles: BTreeMap<String, IpProfile>,
    /// Settings of the terminal UI (`[tui]`).
    pub tui: TuiConfig,
}

/// Latency target used when `[tui] watch` is unset.
pub const DEFAULT_WATCH: &str = "1.1.1.1";

/// Settings of the terminal UI.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TuiConfig {
    /// Latency targets shown on Home (unset: gateway + 1.1.1.1; empty: gateway only).
    pub watch: Option<Vec<String>>,
    /// Graph style override (default: braille in Windows Terminal, block elsewhere).
    pub graphs: Option<GraphStyle>,
    /// Which Home panels are shown.
    pub home: HomePanels,
    /// Which tabs are shown.
    pub tabs: TabSet,
    /// Which tools are shown on the Tools tab.
    pub tools: ToolSet,
}

impl TuiConfig {
    /// The configured latency targets, trimmed and without blanks
    /// (unset: [`DEFAULT_WATCH`]).
    pub fn watch_list(&self) -> Vec<String> {
        match &self.watch {
            None => vec![DEFAULT_WATCH.to_string()],
            Some(v) => v
                .iter()
                .map(|h| h.trim().to_string())
                .filter(|h| !h.is_empty())
                .collect(),
        }
    }
}

/// Defines a table of on/off switches with `KEYS`, `get` and `set`.
macro_rules! switches {
    ($(#[$meta:meta])* $name:ident { $($field:ident: $default:expr),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        pub struct $name {
            $(pub $field: bool,)+
        }

        impl Default for $name {
            fn default() -> Self {
                $name { $($field: $default,)+ }
            }
        }

        impl $name {
            /// Field names in declaration order.
            pub const KEYS: &'static [&'static str] = &[$(stringify!($field)),+];

            /// Value of the switch `key` (`None` for an unknown key).
            pub fn get(&self, key: &str) -> Option<bool> {
                match key {
                    $(stringify!($field) => Some(self.$field),)+
                    _ => None,
                }
            }

            /// Sets the switch `key`; returns false for an unknown key.
            pub fn set(&mut self, key: &str, on: bool) -> bool {
                match key {
                    $(stringify!($field) => self.$field = on,)+
                    _ => return false,
                }
                true
            }
        }
    };
}

switches! {
    /// Panels of the Home screen.
    HomePanels {
        network: true, latency: true, system: true, audio: true,
        video: true, traffic: true, edid: true,
    }
}

switches! {
    /// Tabs of the TUI.
    TabSet {
        network: true, scan: true, system: true, audio: true,
        video: true, edid: true, tools: true,
    }
}

switches! {
    /// Tools of the Tools tab.
    ToolSet {
        subnet: false, screen: false, ledwall: false, bitrate: false, avoip: false,
        projector: false, pixelpitch: false, brightness: false, viewangle: false,
        camera: false, audiobw: false, speaker: false, cable: false, dsp: false,
        media: true, ndi: false, backup: true, search: true, weather: true, timer: true,
    }
}

/// How the TUI draws its graphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GraphStyle {
    Braille,
    Block,
}

impl GraphStyle {
    /// The value used in `avlt.toml`.
    pub fn as_str(self) -> &'static str {
        match self {
            GraphStyle::Braille => "braille",
            GraphStyle::Block => "block",
        }
    }
}

/// A static IPv4 profile.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IpProfile {
    /// Address in CIDR form, e.g. `"192.168.0.99/24"`.
    pub address: String,
    /// Optional default gateway.
    pub gateway: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            iface: None,
            weather_city: None,
            output_dir: None,
            ip_profiles: default_ip_profiles(),
            tui: TuiConfig::default(),
        }
    }
}

/// The predefined profiles of `SetIP.ps1` (`$profiles`), used when the config defines none.
/// `dhcp` is not a profile here: `net setip dhcp` is a keyword of its own.
fn default_ip_profiles() -> BTreeMap<String, IpProfile> {
    [
        ("0", "192.168.0.99/24", "192.168.0.1"),
        ("1", "192.168.1.99/24", "192.168.1.1"),
    ]
    .into_iter()
    .map(|(name, address, gateway)| {
        (
            name.to_string(),
            IpProfile {
                address: address.to_string(),
                gateway: Some(gateway.to_string()),
            },
        )
    })
    .collect()
}

impl Config {
    /// Loads `exe_dir/avlt.toml`; returns the default config if the file does not exist.
    pub fn load(exe_dir: &Path) -> Result<Config> {
        let path = exe_dir.join(CONFIG_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
            Err(e) => return Err(e.into()),
        };
        toml::from_str(&text).map_err(|e| Error::InvalidInput(format!("{}: {e}", path.display())))
    }

    /// City for `util weather`.
    pub fn weather_city(&self) -> &str {
        self.weather_city.as_deref().unwrap_or(DEFAULT_WEATHER_CITY)
    }

    /// Folder where avlt writes its output files.
    ///
    /// Order: the configured `output_dir` (relative to `exe_dir`), then
    /// `<exe_dir>/_OUTPUT` in portable mode, then `<user_dir>/AVLT`, where `user_dir`
    /// is the user's resolved known folder (Documents, Music, ...). Without one it falls
    /// back to `<exe_dir>/_OUTPUT`.
    pub fn output_dir(&self, exe_dir: &Path, portable: bool, user_dir: Option<&Path>) -> PathBuf {
        if let Some(dir) = &self.output_dir {
            return exe_dir.join(dir);
        }
        if portable {
            return exe_dir.join(PORTABLE_OUTPUT_DIR);
        }
        match user_dir {
            Some(dir) => dir.join("AVLT"),
            None => exe_dir.join(PORTABLE_OUTPUT_DIR),
        }
    }
}

/// Result of [`save_tui`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveOutcome {
    /// An existing `avlt.toml` was updated.
    Updated,
    /// `avlt.toml` did not exist and was created.
    Created,
}

/// Sets `table[key]` to `new`, keeping the decor (comments, spacing) of an existing value.
fn set_value(table: &mut toml_edit::Table, key: &str, mut new: toml_edit::Value) {
    if let Some(old) = table.get(key).and_then(toml_edit::Item::as_value) {
        *new.decor_mut() = old.decor().clone();
    }
    table[key] = toml_edit::Item::Value(new);
}

/// Why [`save_tui`] wrote nothing.
#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    /// The existing `avlt.toml` does not parse, or does not load as a [`Config`].
    #[error("{0}")]
    Broken(String),
    /// Anything else (the file could not be read or written, `tui` is not a table).
    #[error(transparent)]
    Other(#[from] Error),
}

impl From<std::io::Error> for SaveError {
    fn from(e: std::io::Error) -> Self {
        SaveError::Other(e.into())
    }
}

/// UTF-8 byte order mark (Windows Notepad may start a file with one).
const BOM: char = '\u{feff}';

/// Writes `tui` into `exe_dir/avlt.toml` as the `[tui]` section, keeping comments, line
/// endings, a leading BOM and every other part of the file. Refuses (writing nothing)
/// with [`SaveError::Broken`] when the file does not load as a [`Config`].
pub fn save_tui(exe_dir: &Path, tui: &TuiConfig) -> std::result::Result<SaveOutcome, SaveError> {
    use toml_edit::{Array, DocumentMut, Item, Table};

    let path = exe_dir.join(CONFIG_FILE);
    let mut bom = false;
    let mut crlf = false;
    let (mut doc, outcome) = match std::fs::read_to_string(&path) {
        Ok(text) => {
            bom = text.starts_with(BOM);
            crlf = text.contains("\r\n");
            let text = text.strip_prefix(BOM).unwrap_or(&text);
            let broken =
                |e: &dyn std::fmt::Display| SaveError::Broken(format!("{}: {e}", path.display()));
            let doc = text.parse::<DocumentMut>().map_err(|e| broken(&e))?;
            toml::from_str::<Config>(text).map_err(|e| broken(&e))?;
            (doc, SaveOutcome::Updated)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            (DocumentMut::new(), SaveOutcome::Created)
        }
        Err(e) => return Err(e.into()),
    };
    let bad = || Error::InvalidInput(format!("{}: `tui` is not a table", path.display()));

    let created = !doc.contains_key("tui");
    if created {
        doc["tui"] = Item::Table(Table::new());
    }
    let table = doc["tui"].as_table_mut().ok_or_else(bad)?;
    // A new `[tui]` gets a header only when it holds keys of its own; a header the user
    // wrote stays.
    let has_keys = tui.watch.is_some() || tui.graphs.is_some();
    if created || has_keys {
        table.set_implicit(!has_keys);
    }

    match &tui.watch {
        Some(list) => {
            let arr: Array = list.iter().map(String::as_str).collect();
            set_value(table, "watch", arr.into());
        }
        None => {
            table.remove("watch");
        }
    }
    match tui.graphs {
        Some(g) => set_value(table, "graphs", g.as_str().into()),
        None => {
            table.remove("graphs");
        }
    }

    let sections: [(&str, &[&str], Vec<bool>); 3] = [
        (
            "home",
            HomePanels::KEYS,
            HomePanels::KEYS
                .iter()
                .map(|k| tui.home.get(k) == Some(true))
                .collect(),
        ),
        (
            "tabs",
            TabSet::KEYS,
            TabSet::KEYS
                .iter()
                .map(|k| tui.tabs.get(k) == Some(true))
                .collect(),
        ),
        (
            "tools",
            ToolSet::KEYS,
            ToolSet::KEYS
                .iter()
                .map(|k| tui.tools.get(k) == Some(true))
                .collect(),
        ),
    ];
    for (name, keys, values) in sections {
        if !table.get(name).is_some_and(Item::is_table) {
            table.insert(name, Item::Table(Table::new()));
        }
        let sub = table[name].as_table_mut().ok_or_else(bad)?;
        for (k, v) in keys.iter().zip(values) {
            set_value(sub, k, v.into());
        }
    }

    let mut out = doc.to_string();
    if crlf {
        out = out.replace("\r\n", "\n").replace('\n', "\r\n");
    }
    if bom {
        out.insert(0, BOM);
    }
    let tmp = exe_dir.join(format!("{CONFIG_FILE}.tmp"));
    std::fs::write(&tmp, out)?;
    if let Err(e) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(outcome)
}

/// Portable mode: `avlt.toml` or an `_OUTPUT` folder exists next to the executable.
pub fn is_portable(exe_dir: &Path) -> bool {
    exe_dir.join(CONFIG_FILE).is_file() || exe_dir.join(PORTABLE_OUTPUT_DIR).is_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(address: &str, gateway: &str) -> IpProfile {
        IpProfile {
            address: address.into(),
            gateway: Some(gateway.into()),
        }
    }

    #[test]
    fn load_without_file_returns_default() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = Config::load(dir.path()).unwrap();
        assert_eq!(cfg.iface, None);
        assert_eq!(cfg.weather_city, None);
        assert_eq!(cfg.weather_city(), "Madrid");
        assert_eq!(cfg.output_dir, None);
        assert_eq!(cfg.ip_profiles, Config::default().ip_profiles);
    }

    #[test]
    fn default_profiles_match_setip_ps1() {
        let cfg = Config::default();
        assert_eq!(cfg.ip_profiles.len(), 2);
        assert_eq!(
            cfg.ip_profiles["0"],
            profile("192.168.0.99/24", "192.168.0.1")
        );
        assert_eq!(
            cfg.ip_profiles["1"],
            profile("192.168.1.99/24", "192.168.1.1")
        );
    }

    #[test]
    fn load_reads_weather_city_and_profile() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(CONFIG_FILE),
            r#"
weather_city = "Ibiza"

[ip_profiles."0"]
address = "10.0.0.5/16"
gateway = "10.0.0.1"
"#,
        )
        .unwrap();
        let cfg = Config::load(dir.path()).unwrap();
        assert_eq!(cfg.weather_city.as_deref(), Some("Ibiza"));
        assert_eq!(cfg.weather_city(), "Ibiza");
        assert_eq!(cfg.ip_profiles.len(), 1);
        assert_eq!(cfg.ip_profiles["0"], profile("10.0.0.5/16", "10.0.0.1"));
    }

    #[test]
    fn load_rejects_malformed_toml() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(CONFIG_FILE), "weather_city = ").unwrap();
        let err = Config::load(dir.path()).unwrap_err();
        assert_eq!(err.exit_code(), 2);
        assert!(err.to_string().contains("avlt.toml"), "{err}");
    }

    #[test]
    fn tui_section_parses() {
        let cfg: Config =
            toml::from_str("[tui]\nwatch = [\"192.168.1.20\", \"resolume\"]\ngraphs = \"block\"\n")
                .unwrap();
        assert_eq!(
            cfg.tui.watch,
            Some(vec!["192.168.1.20".to_string(), "resolume".to_string()])
        );
        assert_eq!(cfg.tui.graphs, Some(GraphStyle::Block));
    }

    #[test]
    fn tui_section_is_optional() {
        let cfg: Config = toml::from_str("weather_city = \"Ibiza\"\n").unwrap();
        assert_eq!(cfg.tui, TuiConfig::default());
        assert_eq!(cfg.tui.watch, None);
        assert_eq!(cfg.tui.graphs, None);
    }

    #[test]
    fn tui_rejects_unknown_key() {
        assert!(toml::from_str::<Config>("[tui]\ncolour = 1\n").is_err());
    }

    #[test]
    fn portable_detection() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!is_portable(dir.path()));
        std::fs::create_dir(dir.path().join(PORTABLE_OUTPUT_DIR)).unwrap();
        assert!(is_portable(dir.path()));

        let dir2 = tempfile::tempdir().unwrap();
        std::fs::write(dir2.path().join(CONFIG_FILE), "").unwrap();
        assert!(is_portable(dir2.path()));
    }

    #[test]
    fn output_dir_portable_and_override() {
        let exe = Path::new("exe_dir");
        let docs = Path::new("docs");
        let cfg = Config::default();
        assert_eq!(cfg.output_dir(exe, true, Some(docs)), exe.join("_OUTPUT"));
        assert_eq!(cfg.output_dir(exe, false, Some(docs)), docs.join("AVLT"));
        assert_eq!(cfg.output_dir(exe, false, None), exe.join("_OUTPUT"));

        let rel = Config {
            output_dir: Some(PathBuf::from("out")),
            ..Config::default()
        };
        assert_eq!(rel.output_dir(exe, false, Some(docs)), exe.join("out"));
        assert_eq!(rel.output_dir(exe, true, None), exe.join("out"));
    }

    #[test]
    fn tui_defaults_hide_calculators_and_ndi() {
        let t = TuiConfig::default();
        assert!(t.home.traffic && t.tabs.audio && t.tools.media && t.tools.timer);
        assert!(!t.tools.subnet && !t.tools.dsp && !t.tools.ndi);
        assert_eq!(t.watch_list(), ["1.1.1.1"]);
    }

    #[test]
    fn example_config_tui_section_parses() {
        let example = include_str!("../../../avlt.example.toml");
        let start = example
            .find("# [tui]")
            .expect("example has a [tui] section");
        let tui = &example[start..];
        let live = |line: &str| -> Option<String> {
            let body = line.strip_prefix("# ")?;
            let key = body.split(" = ").next().unwrap_or("");
            let is_key = !key.is_empty()
                && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && body.contains(" = ");
            (body.starts_with('[') || is_key).then(|| body.to_string())
        };
        let uncommented: String = tui
            .lines()
            .map(|l| live(l).unwrap_or_else(|| l.to_string()) + "\n")
            .collect();
        let cfg: Config = toml::from_str(&uncommented).expect("uncommented [tui] parses");
        assert_eq!(cfg.tui.watch.as_deref().map(<[String]>::len), Some(2));
        assert_eq!(cfg.tui.graphs, Some(GraphStyle::Braille));
        // The documented defaults match the real ones (except `watch`/`graphs`).
        assert_eq!(cfg.tui.home, HomePanels::default());
        assert_eq!(cfg.tui.tabs, TabSet::default());
        assert_eq!(cfg.tui.tools, ToolSet::default());
        // The whole file stays valid with the [tui] part commented out.
        toml::from_str::<Config>(example).expect("example parses as shipped");
    }

    #[test]
    fn tui_tables_parse_and_reject_typos() {
        let c: Config =
            toml::from_str("[tui.tabs]\naudio = false\n[tui.tools]\nndi = true\n").unwrap();
        assert!(!c.tui.tabs.audio && c.tui.tools.ndi && c.tui.tabs.video);
        assert!(toml::from_str::<Config>("[tui.tabs]\naudoi = false\n").is_err());
    }

    #[test]
    fn empty_watch_means_gateway_only() {
        let c: Config = toml::from_str("[tui]\nwatch = []\n").unwrap();
        assert!(c.tui.watch_list().is_empty());
    }

    #[test]
    fn watch_list_trims_and_drops_blanks() {
        let t = TuiConfig {
            watch: Some(vec![" a ".into(), "  ".into(), "b".into()]),
            ..TuiConfig::default()
        };
        assert_eq!(t.watch_list(), ["a", "b"]);
    }

    #[test]
    fn keys_get_set_roundtrip() {
        let mut t = ToolSet::default();
        assert_eq!(ToolSet::KEYS.len(), 20);
        assert_eq!(HomePanels::KEYS.len(), 7);
        assert_eq!(TabSet::KEYS.len(), 7);
        assert!(t.set("ndi", true));
        assert_eq!(t.get("ndi"), Some(true));
        assert!(!t.set("nope", true));
        assert_eq!(t.get("nope"), None);
        for k in ToolSet::KEYS {
            assert!(t.get(k).is_some(), "{k}");
        }
    }

    fn sample_tui() -> TuiConfig {
        let mut t = TuiConfig {
            watch: Some(vec!["10.0.0.1".into()]),
            graphs: Some(GraphStyle::Block),
            ..TuiConfig::default()
        };
        t.tabs.audio = false;
        t.tools.dsp = true;
        t.home.edid = false;
        t
    }

    #[test]
    fn save_creates_file_and_loads_back() {
        let dir = tempfile::tempdir().unwrap();
        let tui = sample_tui();
        assert_eq!(save_tui(dir.path(), &tui).unwrap(), SaveOutcome::Created);
        assert_eq!(Config::load(dir.path()).unwrap().tui, tui);
        assert_eq!(save_tui(dir.path(), &tui).unwrap(), SaveOutcome::Updated);
        assert!(!dir.path().join("avlt.toml.tmp").exists());
    }

    #[test]
    fn save_keeps_comments_and_other_tables() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(CONFIG_FILE),
            "# my notes\niface = \"Ethernet 2\"  # wired\n\n[ip_profiles.\"stage\"]\naddress = \"10.10.0.50/16\"\n",
        )
        .unwrap();
        let tui = sample_tui();
        assert_eq!(save_tui(dir.path(), &tui).unwrap(), SaveOutcome::Updated);
        let text = std::fs::read_to_string(dir.path().join(CONFIG_FILE)).unwrap();
        assert!(text.contains("# my notes"), "{text}");
        assert!(text.contains("# wired"), "{text}");
        assert!(text.contains("[ip_profiles.\"stage\"]"), "{text}");
        let cfg = Config::load(dir.path()).unwrap();
        assert_eq!(cfg.iface.as_deref(), Some("Ethernet 2"));
        assert_eq!(cfg.tui, tui);
    }

    #[test]
    fn save_keeps_trailing_comments_on_rewritten_keys() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(CONFIG_FILE),
            "[tui]\nwatch = [\"a\"] # trail\n\n[tui.tabs]\naudio = true # no audio\n",
        )
        .unwrap();
        let tui = sample_tui();
        save_tui(dir.path(), &tui).unwrap();
        let text = std::fs::read_to_string(dir.path().join(CONFIG_FILE)).unwrap();
        assert!(text.contains("# trail"), "{text}");
        assert!(text.contains("audio = false # no audio"), "{text}");
        assert_eq!(Config::load(dir.path()).unwrap().tui, tui);
    }

    #[test]
    fn save_unset_watch_and_graphs_removes_keys() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(CONFIG_FILE),
            "[tui]\nwatch = [\"a\"]\ngraphs = \"block\"\n",
        )
        .unwrap();
        save_tui(dir.path(), &TuiConfig::default()).unwrap();
        let cfg = Config::load(dir.path()).unwrap();
        assert_eq!(cfg.tui.watch, None);
        assert_eq!(cfg.tui.graphs, None);
    }

    #[test]
    fn save_refuses_unparsable_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILE);
        std::fs::write(&path, "iface = \n").unwrap();
        let err = save_tui(dir.path(), &TuiConfig::default()).unwrap_err();
        assert!(matches!(err, SaveError::Broken(_)), "{err:?}");
        assert_eq!(std::fs::read(&path).unwrap(), b"iface = \n");
    }

    #[test]
    fn save_refuses_schema_invalid_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILE);
        for text in ["iface = 5\n", "[tui.tabs]\naudoi = false\n"] {
            std::fs::write(&path, text).unwrap();
            let err = save_tui(dir.path(), &sample_tui()).unwrap_err();
            assert!(matches!(err, SaveError::Broken(_)), "{text}: {err:?}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
    }

    #[test]
    fn save_inline_tui_is_not_broken() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(CONFIG_FILE),
            "tui = { graphs = \"block\" }\n",
        )
        .unwrap();
        let err = save_tui(dir.path(), &sample_tui()).unwrap_err();
        assert!(matches!(err, SaveError::Other(_)), "{err:?}");
    }

    #[test]
    fn save_keeps_crlf_and_bom() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CONFIG_FILE);
        let mut tui = sample_tui();
        save_tui(dir.path(), &tui).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        // A Notepad-style file: BOM, comments, CRLF everywhere.
        let lf = format!("# my notes\niface = \"Ethernet 2\"  # wired\n\n{saved}");
        let original = format!("\u{feff}{}", lf.replace('\n', "\r\n"));
        std::fs::write(&path, &original).unwrap();
        tui.tabs.video = false;
        save_tui(dir.path(), &tui).unwrap();
        let after = std::fs::read_to_string(&path).unwrap();
        let at = original.find("[tui.tabs]").unwrap();
        let want = format!(
            "{}{}",
            &original[..at],
            original[at..].replacen("video = true", "video = false", 1)
        );
        assert_ne!(want, original);
        assert_eq!(after, want);
        let cfg = Config::load(dir.path()).unwrap();
        assert_eq!(cfg.iface.as_deref(), Some("Ethernet 2"));
        assert_eq!(cfg.tui, tui);
    }

    #[test]
    fn save_defaults_writes_no_bare_tui_header() {
        let dir = tempfile::tempdir().unwrap();
        save_tui(dir.path(), &TuiConfig::default()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(CONFIG_FILE)).unwrap();
        assert!(!text.lines().any(|l| l.trim() == "[tui]"), "{text}");
        assert!(text.contains("[tui.tabs]"), "{text}");
        assert_eq!(Config::load(dir.path()).unwrap().tui, TuiConfig::default());
        // A header the user wrote stays.
        std::fs::write(dir.path().join(CONFIG_FILE), "[tui]\n").unwrap();
        save_tui(dir.path(), &TuiConfig::default()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(CONFIG_FILE)).unwrap();
        assert!(text.lines().any(|l| l.trim() == "[tui]"), "{text}");
    }
}
