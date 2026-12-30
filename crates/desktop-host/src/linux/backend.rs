//! Only the Plasma plugin's private display can host a wallpaper. KWin supplies
//! window coverage separately; it is not needed when every pause rule is off.

use super::{kwin, signals::ShellState};
use crate::{DesktopHostError, Result};

/// KWin can stack a background layer above the Plasma desktop, including its icons.
/// Only create Plasma toplevels on the wallpaper plugin's private display.
pub(crate) fn is_plasma(desktop: Option<&str>) -> bool {
    desktop.is_some_and(|list| {
        list.split(':').any(|token| {
            ["KDE", "Plasma"]
                .iter()
                .any(|name| token.trim().eq_ignore_ascii_case(name))
        })
    })
}

pub(crate) struct PlasmaBackend(Option<kwin::Watch>);
impl PlasmaBackend {
    pub(crate) fn connect() -> Result<Self> {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP")
            .ok()
            .filter(|s| !s.is_empty())
            .or_else(|| std::env::var("XDG_SESSION_DESKTOP").ok())
            .or_else(|| std::env::var_os("KDE_FULL_SESSION").map(|_| "KDE".to_owned()));
        if !is_plasma(desktop.as_deref()) {
            return Err(DesktopHostError::Unsupported(
                "this desktop (requires KDE Plasma 6 Wayland)",
            ));
        }
        Ok(Self(None))
    }
    pub(crate) fn watch_windows(&mut self, policy: &crate::PausePolicy) {
        if policy.pause_on_fullscreen || policy.pause_on_maximized || !policy.app_rules.is_empty() {
            self.0 = kwin::Watch::start(!policy.app_rules.is_empty());
        }
    }
    pub(crate) fn window_state(&self) -> Option<ShellState> {
        self.0.as_ref()?.state()
    }
    pub(crate) fn window_state_pending(&self) -> bool {
        self.0.as_ref().is_some_and(kwin::Watch::pending)
    }
    pub(crate) fn take_window_state_changed(&self) -> bool {
        self.0.as_ref().is_some_and(kwin::Watch::take_changed)
    }
}
#[test]
fn use_only_the_plasma_host() {
    assert!(is_plasma(Some("KDE")));
    assert!(is_plasma(Some("other:plasma")));
    assert!(!is_plasma(Some("notKDE")));
    assert!(!is_plasma(None));
}
