//! Common entry points for the native and WebKit wallpaper executables.
#[cfg(any(windows, target_os = "linux"))]
use frame_desktop_host::{AppPauseRule, AppRuleBehavior, FullscreenPauseScope, PausePolicy};
use std::process::ExitCode;
#[cfg(any(windows, target_os = "linux"))]
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(crate) fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown".to_string());
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
            .unwrap_or("unexpected panic");
        eprintln!("Worker panic at {loc}: {msg}");
    }));
}

pub(crate) fn finish(result: Result<(), String>) -> ExitCode {
    // The host turns a dead compositor into a quit request, and renderers fail in various ways;
    // report either as the one real cause.
    #[cfg(target_os = "linux")]
    let result = if frame_desktop_host::compositor_connection_lost() {
        Err("lost connection to the compositor".to_owned())
    } else {
        result
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            #[cfg(target_os = "linux")]
            linux::mute_log();
            eprintln!("Error: {err}");
            ExitCode::FAILURE
        }
    }
}

pub(crate) fn parse_u64_flag(args: &[String], flag: &str, default_val: u64) -> u64 {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == flag
            && let Some(val) = iter.next()
            && let Ok(parsed) = val.parse::<u64>()
        {
            return parsed;
        }
    }
    default_val
}

#[cfg(any(windows, target_os = "linux", test))]
pub(crate) fn parse_opt_u64_flag(args: &[String], flag: &str) -> Option<u64> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == flag
            && let Some(val) = iter.next()
            && let Ok(parsed) = val.parse::<u64>()
        {
            return Some(parsed);
        }
    }
    None
}

pub(crate) fn parse_str_flag<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == flag
            && let Some(val) = iter.next()
        {
            return Some(val.as_str());
        }
    }
    None
}

pub(crate) fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn install_ctrlc_flag() -> Result<Arc<AtomicBool>, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_handler = Arc::clone(&stop);
    ctrlc::set_handler(move || {
        stop_handler.store(true, Ordering::Release);
    })
    .map_err(|e| format!("failed to install Ctrl-C handler: {e}"))?;
    Ok(stop)
}

/// Formats a desktop host error for the terminal; `target` is the `--monitor` argument.
#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn host_error(
    err: frame_desktop_host::DesktopHostError,
    target: Option<&str>,
) -> String {
    #[cfg(target_os = "linux")]
    {
        linux::host_error(&err, target)
    }
    #[cfg(windows)]
    {
        let _ = target;
        err.to_string()
    }
}

/// Starts the "mute when another app plays audio" monitor, exempting apps the user gave a
/// `Keep Running` rule.
#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn start_other_audio_monitor() -> frame_audio::OtherAudioMonitor {
    let settings =
        frame_scene::AppSettings::load_or_default(&frame_scene::AppSettings::default_path())
            .unwrap_or_default();
    let exempt = settings
        .app_rules
        .into_iter()
        .filter(|r| r.action == frame_scene::AppRuleAction::KeepRunning)
        .map(|r| r.exe_name)
        .collect();
    frame_audio::OtherAudioMonitor::start_ignoring(exempt)
}

#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn build_pause_policy(
    settings: &frame_scene::AppSettings,
    fullscreen_scope: FullscreenPauseScope,
) -> PausePolicy {
    let app_rules = settings
        .app_rules
        .iter()
        .map(|r| AppPauseRule {
            exe_name: r.exe_name.clone(),
            behavior: match r.action {
                frame_scene::AppRuleAction::Pause => AppRuleBehavior::Pause,
                frame_scene::AppRuleAction::KeepRunning => AppRuleBehavior::KeepRunning,
                frame_scene::AppRuleAction::Mute => AppRuleBehavior::Mute,
            },
        })
        .collect();
    PausePolicy {
        pause_on_fullscreen: settings.pause_on_fullscreen,
        pause_on_maximized: settings.pause_on_maximized,
        pause_on_battery_saver: settings.pause_on_battery_saver,
        pause_on_energy_saver: settings.pause_on_energy_saver,
        pause_on_battery: settings.pause_on_battery,
        fullscreen_scope,
        app_rules,
        ..PausePolicy::default()
    }
}

#[cfg(target_os = "linux")]
pub(crate) mod linux;
