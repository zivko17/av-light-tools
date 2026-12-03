//! What `[tui]` settings show: which tabs, tools and palette entries exist. Hidden means
//! gone from the TUI (feeds keep running; only NDI off stops its job).

use avlt_core::config::TuiConfig;

use super::app::Tab;
use super::palette::{Action, Target};
use super::screens::home::HomePanel;
use super::screens::tools::Tool;
use super::screens::video::VideoPane;

/// The `[tui.tabs]` key of a tab (`None` for Home, which is always shown).
pub fn tab_key(tab: Tab) -> Option<&'static str> {
    Some(match tab {
        Tab::Home => return None,
        Tab::Network => "network",
        Tab::Scan => "scan",
        Tab::System => "system",
        Tab::Audio => "audio",
        Tab::Video => "video",
        Tab::Edid => "edid",
        Tab::Tools => "tools",
    })
}

/// Whether `tab` is shown. Home always is.
pub fn tab_visible(cfg: &TuiConfig, tab: Tab) -> bool {
    tab_key(tab).is_none_or(|k| cfg.tabs.get(k).unwrap_or(true))
}

/// The shown tabs, in header order.
pub fn visible_tabs(cfg: &TuiConfig) -> Vec<Tab> {
    Tab::ALL
        .into_iter()
        .filter(|&t| tab_visible(cfg, t))
        .collect()
}

/// The key of `tab` (`1`-based position among the shown tabs); `None` when hidden.
pub fn tab_number(cfg: &TuiConfig, tab: Tab) -> Option<usize> {
    visible_tabs(cfg)
        .iter()
        .position(|&t| t == tab)
        .map(|i| i + 1)
}

/// Whether the Home panel `p` is shown (`[tui.home]`).
pub fn panel_visible(cfg: &TuiConfig, p: HomePanel) -> bool {
    cfg.home.get(p.key()).unwrap_or(true)
}

/// The Home panels shown (`[tui.home]`), in focus order.
pub fn visible_home(cfg: &TuiConfig) -> Vec<HomePanel> {
    HomePanel::ALL
        .into_iter()
        .filter(|&p| panel_visible(cfg, p))
        .collect()
}

/// Whether `tool` is enabled (`[tui.tools]`).
pub fn tool_visible(cfg: &TuiConfig, tool: Tool) -> bool {
    cfg.tools.get(tool_key(tool)).unwrap_or(false)
}

/// The `[tui.tools]` key of a tool (the CLI name).
pub fn tool_key(tool: Tool) -> &'static str {
    match tool {
        Tool::Calc(k) => k.cli_name(),
        Tool::Media => "media",
        Tool::Ndi => "ndi",
        Tool::Backup => "backup",
        Tool::Search => "search",
        Tool::Weather => "weather",
        Tool::Timer => "timer",
    }
}

/// The enabled tools, in list order.
pub fn visible_tools(cfg: &TuiConfig) -> Vec<Tool> {
    Tool::ALL
        .into_iter()
        .filter(|&t| tool_visible(cfg, t))
        .collect()
}

/// Whether the NDI tools (and their feed) are on.
pub fn ndi_on(cfg: &TuiConfig) -> bool {
    cfg.tools.ndi
}

/// The tab `App::go_to` switches to for `t`; `None` for targets that act in place
/// (Settings).
pub fn target_tab(t: &Target) -> Option<Tab> {
    Some(match t {
        Target::Settings => return None,
        Target::Tab(tab) => *tab,
        Target::Tool(_) => Tab::Tools,
        Target::Net(_) => Tab::Network,
        Target::Video(_) => Tab::Video,
        Target::Report(_) => Tab::System,
        Target::Edid(_) | Target::Display(_) => Tab::Edid,
        Target::Host(_) => Tab::Scan,
        Target::Action(a) => match a {
            Action::Scan => Tab::Scan,
            Action::Kill | Action::Cleanup | Action::Reports | Action::Telemetry => Tab::System,
            Action::ExportEdid => Tab::Edid,
            Action::RestartAdapter | Action::FlushDns => Tab::Network,
            Action::AudioDevices | Action::AudioServices => Tab::Audio,
            Action::DisplayMode | Action::LaunchNdi(_) => Tab::Video,
        },
    })
}

/// Whether the palette offers `t`: its tab and tool are shown, and NDI is on for NDI
/// targets.
pub fn target_visible(cfg: &TuiConfig, t: &Target) -> bool {
    if target_tab(t).is_some_and(|tab| !tab_visible(cfg, tab)) {
        return false;
    }
    match t {
        Target::Tool(tool) if !tool_visible(cfg, *tool) => return false,
        Target::Video(VideoPane::NdiCheck | VideoPane::NdiServices)
        | Target::Video(VideoPane::NdiAccess | VideoPane::NdiLaunch)
        | Target::Action(Action::LaunchNdi(_)) => return ndi_on(cfg),
        _ => {}
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_is_always_visible_and_defaults_show_every_tab() {
        let mut cfg = TuiConfig::default();
        assert_eq!(visible_tabs(&cfg), Tab::ALL.to_vec());
        cfg.tabs.audio = false;
        cfg.tabs.tools = false;
        assert!(tab_visible(&cfg, Tab::Home));
        assert!(!tab_visible(&cfg, Tab::Audio));
        assert_eq!(visible_tabs(&cfg).len(), 6);
    }

    #[test]
    fn tool_defaults() {
        let cfg = TuiConfig::default();
        for tool in Tool::ALL {
            let on = matches!(
                tool,
                Tool::Media | Tool::Backup | Tool::Search | Tool::Weather | Tool::Timer
            );
            assert_eq!(tool_visible(&cfg, tool), on, "{tool:?}");
        }
        assert!(!ndi_on(&cfg));
    }

    #[test]
    fn ndi_targets_follow_the_switch() {
        let mut cfg = TuiConfig::default();
        let t = Target::Video(VideoPane::NdiCheck);
        assert!(!target_visible(&cfg, &t));
        assert!(target_visible(&cfg, &Target::Video(VideoPane::Displays)));
        cfg.tools.ndi = true;
        assert!(target_visible(&cfg, &t));
    }
}
