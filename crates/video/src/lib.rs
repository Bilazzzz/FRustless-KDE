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

/// Whether to prefer a performance adapter. Preserve the default policy until
/// the host has both the actual local media and the GPU inventory.
pub fn set_high_performance(enabled: bool) {
    set_decoder_preference(if enabled {
        DecoderPreference::Performance
    } else {
        DecoderPreference::Renderer
    });
}

/// Worker-wide hardware decoding preference, independent of graphics adapter selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DecoderPreference {
    /// Follow the rendering GPU without waking a discrete adapter.
    Renderer,
    /// Preserve the NVDEC-first list, including CUDA interop on hybrid systems.
    Performance,
    /// Performance requested, but the host verified one AMD/Intel GPU and no overrides.
    MesaPerformance,
}

/// Sets the preference for players opened after this call.
pub fn set_decoder_preference(preference: DecoderPreference) {
    linux::set_decoder_preference(preference);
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
