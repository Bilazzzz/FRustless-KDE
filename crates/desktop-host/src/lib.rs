//! Plasma wallpaper surfaces, monitor lifecycle, pause policy and input forwarding.

mod egl;
pub use egl::{prepare_egl_process, prepare_webkit_process};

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
    DesktopEmbedTarget, DesktopHierarchySnapshot, DesktopHost, EmbeddedAppWallpaper, EmbeddingMode,
    NamedEvent, NativeWindowHandle, Synthetic24h2Host, SystemTrayIcon, WallpaperWindow,
    compositor_connection_lost, enumerate_monitors, inspect_desktop_hierarchy,
    list_top_level_shell_windows, lower_process_priority_below_normal,
    lower_process_tree_priority_below_normal, poll_left_mouse_button, probe_and_prepare_desktop,
    refresh_desktop_surface, set_tray_wake_handler, signal_named_event, take_tray_activation_token,
    trim_process_tree_working_sets, trim_process_working_set,
};

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// High-level events produced by [`DesktopHost::poll_events`].
#[derive(Debug, Default)]
pub struct HostFrameEvents {
    /// Monitor topology diff (if displays were added, resized, DPI-changed, or removed).
    pub topology_diff: MonitorTopologyDiff,
    /// `true` if `explorer.exe` restarted and all wallpaper windows were re-embedded.
    pub explorer_reattached: bool,
    /// Latest cursor snapshot if the cursor moved or changed monitor.
    pub cursor: Option<CursorSnapshot>,
    /// Current per-monitor pause reasons keyed by monitor device name.
    pub pause_states: Arc<HashMap<String, PauseReason>>,
    /// `true` if a user-defined per-app rule requests muting audio while the current foreground
    /// application is active.
    pub app_rule_mute: bool,
    /// `true` if `WM_QUIT` was received.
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
#[derive(Debug, Clone)]
pub struct DesktopHostConfig {
    /// Composition style applied to child wallpaper windows on Windows 11 24H2.
    pub composition_hint: SurfaceCompositionHint,
    /// Fullscreen / battery saver / lock-screen pause policy.
    pub pause_policy: PausePolicy,
    /// Enable primary-button input (background Raw Input on Windows, exposed layer-shell surfaces on Linux).
    pub enable_raw_mouse_input: bool,
    /// Use a synthetic 24H2 host window instead of live Explorer `Progman` (for tests/sandboxes).
    pub synthetic_host: bool,
    /// Optional Windows display device name (e.g. `\\.\DISPLAY1`) to bind only one monitor
    /// when running independent per-monitor wallpaper workers.
    pub target_monitor: Option<String>,
    /// Keep newly created embedded windows hidden until [`DesktopHost::reveal_windows`] is called
    /// after frame 1 presents, eliminating empty desktop flashes during wallpaper transitions.
    pub start_hidden: bool,
    /// Stretch a single virtual-desktop-spanning wallpaper window across all connected displays.
    pub span_all_monitors: bool,
}

impl Default for DesktopHostConfig {
    fn default() -> Self {
        Self {
            composition_hint: SurfaceCompositionHint::DirectCompositionChild,
            pause_policy: PausePolicy::default(),
            enable_raw_mouse_input: false,
            synthetic_host: false,
            target_monitor: None,
            start_hidden: false,
            span_all_monitors: false,
        }
    }
}

/// Presentation surface hint controlling extended styles when embedding a child HWND.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceCompositionHint {
    /// Classic GDI or `DxgiFromHwnd` swapchain; adds `WS_EX_LAYERED` + opaque alpha on 24H2.
    LayeredChild,
    /// DirectComposition (`wgpu` `DxgiFromVisual` / `CreateSwapChainForComposition`);
    /// uses `WS_EX_NOREDIRECTIONBITMAP` (or `WS_EX_LAYERED` fallback if requested).
    DirectCompositionChild,
}

/// User action triggered from the Windows system tray icon menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    /// User clicked "Open FRustless-KDE" or double-clicked the tray icon in UI mode.
    OpenUi,
    /// User clicked "Next Wallpaper" in UI mode.
    NextWallpaper,
    /// User clicked "Next Playlist" (offered once a playlist has wallpapers).
    NextPlaylist,
    /// User clicked "Pause Wallpaper" / "Resume Wallpaper".
    TogglePause,
    /// User clicked "Mute Audio" / "Unmute Audio".
    ToggleMute,
    /// User clicked "Reload Wallpaper".
    Reload,
    /// User clicked "Exit frustless-kde".
    Exit,
}

/// Live Win32 verification state of an embedded `WallpaperWindow`.
#[derive(Debug, Clone)]
pub struct EmbeddedWindowInspection {
    /// Window handle.
    pub hwnd: isize,
    /// Reported parent HWND (`Progman` or `WorkerW`).
    pub parent: Option<isize>,
    /// Sibling window immediately in front in Z-order (expected: `SHELLDLL_DefView` on 24H2).
    pub prev_in_z_order: Option<isize>,
    /// Actual screen bounds reported by `GetWindowRect`.
    pub screen_rect: Option<PixelRect>,
}

/// Configuration for launching and embedding an Application wallpaper executable.
#[derive(Debug, Clone)]
pub struct AppWallpaperConfig {
    /// Path to the executable (`.exe`).
    pub executable: PathBuf,
    /// Optional working directory (defaults to executable's parent directory).
    pub working_dir: Option<PathBuf>,
    /// Optional command-line arguments passed to the application.
    pub args: Vec<String>,
    /// Maximum time to wait for the child process to create a visible top-level window.
    pub window_discover_timeout: Duration,
}

impl AppWallpaperConfig {
    /// Creates a config targeting `executable` with a 5-second window discovery timeout.
    #[must_use]
    pub fn new(executable: PathBuf) -> Self {
        Self {
            working_dir: executable.parent().map(Path::to_path_buf),
            executable,
            args: Vec::new(),
            window_discover_timeout: Duration::from_secs(5),
        }
    }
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
