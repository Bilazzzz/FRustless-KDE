//! WASAPI loopback audio capture and FFT spectrum extraction matching
//! Wallpaper Engine's 128-band stereo audio array format.

mod cover;
pub mod fft;
mod linux;
mod media_types;
pub mod sound;

pub use cover::{CoverColors, MediaCover, without_player_frame};
pub use fft::{AudioSpectrumSnapshot, BANDS_PER_CHANNEL, FFT_SIZE, SpectrumAnalyzer};
pub use linux::{OtherAudioMonitor, SmtcMediaMonitor, WasapiLoopbackCapture};

pub use media_types::{
    MediaMetadataSnapshot, MediaPlaybackState, MediaSourceFilter, MediaTransportCommand,
};
pub use sound::{SceneSoundPlayer, SoundLayerSpec, SoundPlaybackMode};

/// Returns the crate identifier for smoke testing the workspace layout.
#[must_use]
pub const fn crate_name() -> &'static str {
    "frame-audio"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholder_smoke_test() {
        assert_eq!(crate_name(), "frame-audio");
    }
}
