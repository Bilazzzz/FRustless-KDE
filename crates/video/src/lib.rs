//! Hardware-accelerated video wallpaper playback backed by dynamically loaded
//! LGPL-2.1 `libmpv` on Linux Wayland with EGL and hardware decoding.

pub mod error;
mod linux;
pub mod mpv_ffi;
pub mod player;
pub mod scaling;
mod stream_options;

pub use error::{Result, VideoError};
pub use linux::{
    ShmBuffers, ShmTarget, SoftwareFrame, SoftwareVideo, StillPicture, render_still_picture,
    texture_vaapi_node,
};
pub use mpv_ffi::MpvLibrary;
pub use mpv_ffi::{
    MPV_END_FILE_REASON_EOF, MPV_END_FILE_REASON_ERROR, MPV_END_FILE_REASON_QUIT,
    MPV_END_FILE_REASON_REDIRECT, MPV_END_FILE_REASON_STOP, MpvEventEndFile, MpvEventKind,
    MpvHandle, candidate_mpv_dll_paths,
};
pub use player::{
    MpvRenderBackend, StreamLoadOptions, VideoPlaybackStats, VideoPlayer, VideoPlayerConfig,
    VideoScalingQuality,
};
pub use scaling::{MpvScalingOptions, VideoScaleMode};

/// Says whether the user asked for the discrete GPU, for players created afterwards.
///
/// On Linux, video is otherwise decoded on the GPU that renders it, so that a hybrid laptop's
/// NVIDIA GPU stays unused; with `true` NVDEC is preferred. No-op elsewhere (the Windows player
/// takes its adapter from [`VideoPlayerConfig::d3d11_adapter`]).
pub fn set_high_performance(enabled: bool) {
    linux::set_high_performance(enabled);
}

/// Returns the crate identifier for smoke testing the workspace layout.
#[must_use]
pub const fn crate_name() -> &'static str {
    "frame-video"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_smoke_test() {
        assert_eq!(crate_name(), "frame-video");
    }
}
