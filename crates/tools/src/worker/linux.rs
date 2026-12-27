//! Worker logging, allocation policy and monitor diagnostics, shared with the web runner.
use frame_desktop_host::{DesktopHostError, enumerate_monitors};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use tracing_subscriber::filter::{LevelFilter, Targets};
use tracing_subscriber::layer::{Layer, SubscriberExt};
use tracing_subscriber::util::SubscriberInitExt;

/// Formats a desktop host error, naming the available connectors when `--monitor` is unknown.
pub(crate) fn host_error(err: &DesktopHostError, target: Option<&str>) -> String {
    if matches!(err, DesktopHostError::NoMonitorsFound)
        && let Some(name) = target
        && let Ok(monitors) = enumerate_monitors()
        && monitors.iter().all(|m| m.device_name != name)
    {
        let names: Vec<&str> = monitors.iter().map(|m| m.device_name.as_str()).collect();
        return unknown_monitor_message(name, &names);
    }
    err.to_string()
}

pub(crate) fn unknown_monitor_message(name: &str, available: &[&str]) -> String {
    let list = if available.is_empty() {
        "none".to_string()
    } else {
        available.join(", ")
    };
    format!("unknown monitor `{name}` (connected monitors: {list})")
}

/// Set just before the final error line is printed, so no later log line can follow it.
static LOG_MUTED: AtomicBool = AtomicBool::new(false);

/// Where log lines go: stderr, or nowhere once [`mute_log`] was called.
fn log_writer() -> Box<dyn io::Write> {
    if LOG_MUTED.load(Ordering::Acquire) {
        Box::new(io::sink())
    } else {
        Box::new(io::stderr())
    }
}

/// Parses a `tracing` filter such as `debug` or `frame_video=trace`. Targets the filter does not
/// name stay at `warn` unless it sets a default level itself; an unusable filter means `warn`.
pub(crate) fn log_filter(spec: Option<&str>) -> Targets {
    let filter: Option<Targets> = spec.and_then(|s| s.parse().ok());
    match filter {
        Some(filter) if filter.default_level().is_some() => filter,
        Some(filter) if filter.iter().next().is_some() => filter.with_default(LevelFilter::WARN),
        // `zbus` warns about its own match rules whenever a worker disconnects at exit.
        _ => Targets::new()
            .with_default(LevelFilter::WARN)
            .with_target("zbus", LevelFilter::ERROR),
    }
}

/// Has glibc give every buffer of 128 KiB or more a mapping of its own, returned to the kernel
/// when freed (`mallopt(3)`; a no-op with other C libraries).
///
/// Left alone, glibc raises that threshold up to 32 MB as large buffers are freed, and video
/// frames then pile up in the heap arenas: a scene with a 1080p video grew by 60 MB over three
/// pauses and kept most of its memory while paused.
fn release_large_buffers() {
    #[cfg(target_env = "gnu")]
    {
        /// `M_MMAP_THRESHOLD` of `<malloc.h>`.
        const M_MMAP_THRESHOLD: std::ffi::c_int = -3;
        // SAFETY: this is the glibc prototype `int mallopt(int, int)`, which may be called at
        // any time.
        unsafe extern "C" {
            safe fn mallopt(param: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
        }
        // The starting value; setting it stops glibc from moving it.
        let _ = mallopt(M_MMAP_THRESHOLD, 128 * 1024);
    }
}

/// Prints worker warnings to stderr (stdout carries telemetry). `FRAME_LOG`, then `RUST_LOG`,
/// override the default `warn` level.
///
/// This is the first call of every worker, so the allocator is set up here too.
pub(crate) fn init_logging() {
    release_large_buffers();
    let spec = std::env::var("FRAME_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .ok();
    let layer = tracing_subscriber::fmt::layer()
        .with_writer(log_writer)
        .with_ansi(false)
        .without_time()
        .with_filter(log_filter(spec.as_deref()));
    // Fails only if a subscriber already exists, which this process never installs elsewhere.
    let _ = tracing_subscriber::registry().with(layer).try_init();
}

/// Stops logging, so that the error printed next stays the last line of stderr.
pub(crate) fn mute_log() {
    LOG_MUTED.store(true, Ordering::Release);
}
