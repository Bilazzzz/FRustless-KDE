//! Desktop GUI application (`frame-ui`) with an on-demand Qt Quick window, Wallpaper Engine–inspired library browser, dynamic `project.json`
//! property inspector, multi-monitor display map, system tray integration, and an
//! isolated background wallpaper worker supervisor.

pub mod app;
pub mod archive;
#[path = "linux/autostart.rs"]
pub mod autostart;
pub mod browse;
pub mod catalog;
#[path = "linux/hotkeys.rs"]
pub mod hotkeys;
pub mod i18n;

#[path = "linux/instance.rs"]
pub mod instance;
pub mod ipc;
mod linux;
mod measure;
mod paste;
pub mod protocol;
mod recents;
mod shuffle;
pub mod sources;
pub mod supervisor;
pub mod trial;

pub mod updater;
/// Folders and playlists out of Wallpaper Engine.
pub mod we_import;
#[path = "linux/window.rs"]
pub mod window;
pub mod workshop;
pub mod youtube;

/// Returns the per-user diagnostics log directory (`$XDG_STATE_HOME/frustless-kde/logs`, default
/// `~/.local/state/frustless-kde/logs`).
#[must_use]
pub fn logs_dir() -> std::path::PathBuf {
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let base = absolute("XDG_STATE_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".local/state")))
        .unwrap_or_else(|| {
            eprintln!("warning: HOME is not set; writing logs under the temporary directory");
            std::env::temp_dir()
        });
    base.join("frustless-kde").join("logs")
}

pub use app::{UiApp, UiAppConfig};
pub use supervisor::{SupervisorStatus, WallpaperSupervisor};

/// Returns the crate identifier for smoke testing the workspace layout.
#[must_use]
pub const fn crate_name() -> &'static str {
    "frame-ui"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_smoke_test() {
        assert_eq!(crate_name(), "frame-ui");
    }
}
