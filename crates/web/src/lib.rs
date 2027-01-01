//! Web wallpaper host (Qt WebEngine on Plasma) and Wallpaper Engine
//! Web API compatibility layer.

pub mod error;
pub mod host;
mod linux;
pub mod protocol;
pub mod shim;

pub use error::{Result, WebError};
pub use host::LinuxMonitorTarget;
pub use host::{WebIpcMessage, WebWallpaperConfig, WebWallpaperView, resolve_web_wallpaper_input};
pub use linux::{isolate_audio_streams, pump_events_for};

pub use shim::{MediaPlaybackState, MediaPropertiesEvent, MediaThumbnailEvent, MediaTimelineEvent};

/// Returns the crate identifier for smoke testing the workspace layout.
#[must_use]
pub const fn crate_name() -> &'static str {
    "frame-web"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_smoke_test() {
        assert_eq!(crate_name(), "frame-web");
    }
}
