//! Plasma wallpaper surfaces, monitor lifecycle, pause policy and input forwarding.

mod egl;
pub use egl::{only_mesa_video_device, prepare_browser_process, prepare_egl_process};

/// A worker lost the Plasma wallpaper socket after a successful connection.
/// Only this status permits the manager to retry outside its startup window.
pub const PLASMA_DISCONNECTED: u8 = 75;

pub mod error;

pub mod input;
pub mod monitor;
pub mod pause;

mod linux;

pub use error::{DesktopHostError, Result};

pub use input::{CursorSnapshot, project_cursor_to_monitors};

pub use monitor::{DEFAULT_DPI, MonitorInfo, MonitorTopologyDiff, PixelRect};

pub use pause::{
    AppPauseRule, AppRuleBehavior, FullscreenPauseScope, PausePolicy, PauseReason, PauseSignals,
    evaluate_app_rule_mute, evaluate_pause_states,
};

pub use linux::{
    DesktopEmbedTarget, DesktopHierarchySnapshot, DesktopHost, EmbeddingMode, NamedEvent,
    SystemTrayIcon, WallpaperWindow, compositor_connection_lost, enumerate_monitors,
    lower_process_priority_below_normal, lower_process_tree_priority_below_normal,
    set_tray_wake_handler, signal_named_event, take_tray_activation_token,
    trim_process_tree_working_sets, trim_process_working_set, watch_outputs,
};

use std::collections::HashMap;
use std::sync::Arc;

/// High-level events produced by [`DesktopHost::poll_events`].
#[derive(Debug, Default)]
pub struct HostFrameEvents {
    /// Monitor topology diff (if displays were added, resized, DPI-changed, or removed).
    pub topology_diff: MonitorTopologyDiff,
    /// Latest cursor snapshot if the cursor moved or changed monitor.
    pub cursor: Option<CursorSnapshot>,
    /// Current per-monitor pause reasons keyed by monitor device name.
    pub pause_states: Arc<HashMap<String, PauseReason>>,
    /// `true` if a user-defined per-app rule requests muting audio while the current foreground
    /// application is active.
    pub app_rule_mute: bool,
    /// `true` if the compositor requested shutdown.
    pub quit_requested: bool,
}

impl HostFrameEvents {
    /// Returns `true` if every monitor in `pause_states` is currently paused.
    #[must_use]
    pub fn all_monitors_paused(&self) -> bool {
        !self.pause_states.is_empty() && self.pause_states.values().all(|r| r.is_paused())
    }
}

/// Configuration for [`DesktopHost`].
#[derive(Debug, Clone, Default)]
pub struct DesktopHostConfig {
    /// Fullscreen / battery saver / lock-screen pause policy.
    pub pause_policy: PausePolicy,
    /// Enable primary-button input (routed by the Plasma plugin).
    pub enable_raw_mouse_input: bool,
    /// Optional Wayland connector for independent per-monitor wallpaper workers.
    pub target_monitor: Option<String>,
    /// Keep newly created embedded windows hidden until [`DesktopHost::reveal_windows`] is called
    /// after frame 1 presents, eliminating empty desktop flashes during wallpaper transitions.
    pub start_hidden: bool,
    /// Stretch a single virtual-desktop-spanning wallpaper window across all connected displays.
    pub span_all_monitors: bool,
}

/// User action triggered from the Plasma system tray icon menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrayCommand {
    /// User clicked "Open FRustless-KDE" or double-clicked the tray icon in UI mode.
    OpenUi,
    /// User clicked "Next Wallpaper" in UI mode.
    NextWallpaper,
    /// User clicked "Next Playlist" (offered once a playlist has wallpapers).
    NextPlaylist,
    /// Return to the preceding wallpaper on the rotation display.
    PreviousWallpaper,
    /// A path resolved by the tray from a stable submenu ID.
    OpenRecent(std::path::PathBuf),
    /// User clicked "Pause Wallpaper" / "Resume Wallpaper".
    TogglePause,
    /// User clicked "Mute Audio" / "Unmute Audio".
    ToggleMute,
    /// User clicked "Reload Wallpaper".
    Reload,
    /// User clicked "Exit frustless-kde".
    Exit,
}

/// User-visible native tray menu labels. English defaults match the historical menu text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayLabels {
    /// Primary menu item reopening the UI window.
    pub open_ui: String,
    /// Pause toggle label when playback is running.
    pub pause: String,
    /// Pause toggle label when playback is paused.
    pub resume: String,
    /// Mute toggle label when audio is unmuted.
    pub mute: String,
    /// Mute toggle label when audio is muted.
    pub unmute: String,
    /// Advance to the next playlist/library wallpaper.
    pub next_wallpaper: String,
    /// Switch the rotation to the next playlist.
    pub next_playlist: String,
    /// Go back to the preceding wallpaper.
    pub previous_wallpaper: String,
    /// Recent wallpaper submenu title.
    pub recents: String,
    /// Reload the active wallpaper.
    pub reload: String,
    /// Exit the application.
    pub exit: String,
}

impl Default for TrayLabels {
    fn default() -> Self {
        Self {
            open_ui: "Open FRustless-KDE".to_string(),
            pause: "Pause".to_string(),
            resume: "Resume".to_string(),
            mute: "Mute".to_string(),
            unmute: "Unmute".to_string(),
            next_wallpaper: "Next Wallpaper".to_string(),
            next_playlist: "Next Playlist".to_string(),
            previous_wallpaper: "Previous Wallpaper".into(),
            recents: "Recent Wallpapers".into(),
            reload: "Reload".to_string(),
            exit: "Exit".to_string(),
        }
    }
}

/// Returns the crate identifier for smoke testing the workspace layout.
#[must_use]
pub const fn crate_name() -> &'static str {
    "frame-desktop-host"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_smoke_test() {
        assert_eq!(crate_name(), "frame-desktop-host");
    }
}
