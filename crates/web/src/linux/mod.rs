mod context;
pub(crate) mod paths;
mod server;
mod share;
mod store;
pub(crate) mod view;

use std::time::Duration;

use crate::error::{Result, WebError};

/// Wayland `app_id` of the wallpaper toplevels; must match the desktop host and the extension.
const APP_ID: &str = "io.github.Bilazzzz.frustless_kde.Wallpaper";

/// Properties of the sound streams Qt WebEngine opens. Without them they carry `media.role=Music`, so
/// the sound server would remember a muted wallpaper and mute the user's music player with it.
/// `state.restore-*` keeps WirePlumber from storing or restoring anything for our streams, and
/// `module-stream-restore.id` gives them their own entry on a PulseAudio server.
const STREAM_PROPERTIES: [(&str, &str); 4] = [
    ("application.id", APP_ID),
    ("module-stream-restore.id", APP_ID),
    ("state.restore-props", "false"),
    ("state.restore-target", "false"),
];

/// Appends [`STREAM_PROPERTIES`] to a `PULSE_PROP` value (`key=value` pairs, later ones win).
fn pulse_properties(current: &str) -> String {
    let ours = STREAM_PROPERTIES.map(|(k, v)| format!("{k}={v}")).join(" ");
    format!("{current} {ours}").trim_start().to_string()
}

/// Appends [`STREAM_PROPERTIES`] to a `PIPEWIRE_PROPS` value (an SPA-JSON object).
fn pipewire_properties(current: &str) -> String {
    let ours = STREAM_PROPERTIES
        .map(|(k, v)| format!("{k} = \"{v}\""))
        .join(" ");
    let inner = current.trim();
    let inner = inner.strip_prefix('{').unwrap_or(inner);
    let inner = inner.strip_suffix('}').unwrap_or(inner).trim();
    format!("{{ {inner} {ours} }}")
}

/// Keeps the wallpaper's mute and volume out of the sound server's memory, by setting
/// `PULSE_PROP` and `PIPEWIRE_PROPS` for the web processes to inherit. A view cannot be built
/// without it.
///
/// # Safety
///
/// Changes the environment: call it while the process has only one thread.
pub unsafe fn isolate_audio_streams() {
    let value = |name: &str| std::env::var(name).unwrap_or_default();
    let pulse = pulse_properties(&value("PULSE_PROP"));
    let pipewire = pipewire_properties(&value("PIPEWIRE_PROPS"));
    // SAFETY: the caller guarantees that no other thread reads the environment.
    unsafe {
        std::env::set_var("PULSE_PROP", pulse);
        std::env::set_var("PIPEWIRE_PROPS", pipewire);
    }
}

/// Fails unless [`isolate_audio_streams`] (or the same setting from outside) is in effect.
pub(crate) fn require_isolated_audio() -> Result<()> {
    if std::env::var("PULSE_PROP").is_ok_and(|p| p.contains("state.restore-props=false")) {
        return Ok(());
    }
    Err(WebError::WebView(
        "refusing to play web audio that the sound server would remember for other apps \
         (isolate_audio_streams was not called)"
            .to_string(),
    ))
}

/// Qt handles its own events. IPC is received on a separate blocking thread.
pub fn pump_events_for(duration: Duration) {
    if !duration.is_zero() {
        std::thread::sleep(duration);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_properties_extend_what_the_user_set() {
        let pulse = pulse_properties("a=1");
        assert!(
            pulse.starts_with("a=1 application.id=io.github.Bilazzzz.frustless_kde.Wallpaper ")
        );
        assert!(pulse.contains(" state.restore-props=false"));
        assert!(pulse_properties("").starts_with("application.id="));
        let pipewire = pipewire_properties("{ a = 1 }");
        assert!(pipewire.starts_with("{ a = 1 application.id = \""));
        assert!(pipewire.ends_with("state.restore-target = \"false\" }"));
    }
}
