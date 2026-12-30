//! Power-efficiency pause/throttle detection: per-monitor fullscreen apps,
//! Windows Battery Saver, and locked desktop sessions.

use crate::monitor::{MonitorInfo, PixelRect};

/// Controls whether a fullscreen window pauses only its own monitor or all monitors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FullscreenPauseScope {
    /// Pause only the monitor covered by the fullscreen app (optimal for multi-monitor).
    PerMonitor,
    /// Pause every monitor whenever any display has a fullscreen app.
    AllMonitors,
}

/// Per-application foreground override behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppRuleBehavior {
    /// Pause rendering while this `.exe` is in the foreground.
    Pause,
    /// Keep rendering active even when this `.exe` is maximized or fullscreen.
    KeepRunning,
    /// Keep rendering active but mute wallpaper audio while this `.exe` is focused.
    Mute,
}

/// Per-application foreground rule matched case-insensitively against the `.exe` basename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPauseRule {
    /// Lowercase `.exe` basename (e.g. `"chrome.exe"`, `"obs64.exe"`).
    pub exe_name: String,
    /// Behavior applied when this application is in the foreground.
    pub behavior: AppRuleBehavior,
}

/// Configuration for automatic rendering pause to minimize idle/gaming resource usage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PausePolicy {
    /// Pause when a fullscreen app covers the monitor(s).
    pub pause_on_fullscreen: bool,
    /// Pause when any normal application window is maximized on the monitor(s)
    /// (matches Wallpaper Engine's default "Other application maximized: Pause").
    pub pause_on_maximized: bool,
    /// Fullscreen / maximized pause scope.
    pub fullscreen_scope: FullscreenPauseScope,
    /// Pause rendering when Windows Battery Saver is active.
    pub pause_on_battery_saver: bool,
    /// Pause rendering while Windows 11's Energy Saver is on. Off unless asked for: Windows turns
    /// it on by itself on a low battery, and many people leave it on (#244).
    pub pause_on_energy_saver: bool,
    /// Pause rendering whenever running on laptop battery (`ACLineStatus == 0`).
    pub pause_on_battery: bool,
    /// Pause rendering when the user session is locked (`Win+L`).
    pub pause_on_session_lock: bool,
    /// Pixel tolerance when checking if a borderless window covers a monitor.
    pub fullscreen_tolerance_px: i32,
    /// Optional per-application foreground overrides (`Pause` / `KeepRunning` / `Mute`).
    pub app_rules: Vec<AppPauseRule>,
}

impl Default for PausePolicy {
    fn default() -> Self {
        Self {
            pause_on_fullscreen: true,
            pause_on_maximized: true,
            fullscreen_scope: FullscreenPauseScope::PerMonitor,
            pause_on_battery_saver: true,
            pause_on_energy_saver: false,
            pause_on_battery: false,
            pause_on_session_lock: true,
            fullscreen_tolerance_px: 2,
            app_rules: Vec::new(),
        }
    }
}

impl PausePolicy {
    /// Disables all automatic pause triggers (useful for diagnostics and benchmarks).
    #[must_use]
    pub const fn disabled() -> Self {
        Self {
            pause_on_fullscreen: false,
            pause_on_maximized: false,
            fullscreen_scope: FullscreenPauseScope::PerMonitor,
            pause_on_battery_saver: false,
            pause_on_energy_saver: false,
            pause_on_battery: false,
            pause_on_session_lock: false,
            fullscreen_tolerance_px: 2,
            app_rules: Vec::new(),
        }
    }
}

/// Reason a monitor is currently paused (or active).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseReason {
    /// Not paused; actively rendering.
    Active,
    /// Windows session is locked.
    SessionLocked,
    /// Windows Battery Saver is enabled.
    BatterySaver,
    /// Laptop is running on battery power (`ACLineStatus == 0`).
    OnBattery,
    /// User-defined per-application rule requested pause for the foreground executable.
    AppRulePause,
    /// Exclusive D3D/presentation fullscreen app detected via `SHQueryUserNotificationState`.
    ExclusiveFullscreen,
    /// Foreground window covers this monitor's bounds (borderless fullscreen).
    BorderlessFullscreen,
    /// A visible non-shell window is maximized (`IsZoomed` or covers work area) on this monitor.
    MaximizedWindow,
}

impl PauseReason {
    /// Returns `true` if rendering should be paused.
    #[must_use]
    pub const fn is_paused(self) -> bool {
        !matches!(self, Self::Active)
    }
}

/// Pure-logic evaluator of pause state given snapshots of system signals.
#[derive(Debug, Clone)]
pub struct PauseSignals {
    /// Whether the Windows session is locked.
    pub session_locked: bool,
    /// Whether Windows Battery Saver is active.
    pub battery_saver_active: bool,
    /// Windows 11's Energy Saver is on (Windows only).
    pub energy_saver_active: bool,
    /// Whether the system is running on laptop battery power (`ACLineStatus == 0`).
    pub on_battery_power: bool,
    /// Whether Windows reports global exclusive fullscreen (`QUNS_RUNNING_D3D_FULL_SCREEN` etc.).
    pub exclusive_fullscreen: bool,
    /// Optional foreground window `(HMONITOR as isize, window_rect)` if non-shell & uncloaked.
    pub foreground_window: Option<(isize, PixelRect)>,
    /// Lowercase `.exe` basename of the current foreground application window, if known.
    pub foreground_exe: Option<String>,
    /// Monitor handles (`HMONITOR as isize`) that currently host a visible maximized window.
    pub maximized_monitors: Vec<isize>,
}

fn match_foreground_rule(signals: &PauseSignals, policy: &PausePolicy) -> Option<AppRuleBehavior> {
    let fg_exe = signals.foreground_exe.as_deref()?;
    policy
        .app_rules
        .iter()
        .find(|r| r.exe_name.eq_ignore_ascii_case(fg_exe))
        .map(|r| r.behavior)
}

/// Returns `true` if a user-defined per-application rule requests muting audio for the current
/// foreground application.
#[must_use]
pub fn evaluate_app_rule_mute(signals: &PauseSignals, policy: &PausePolicy) -> bool {
    matches!(
        match_foreground_rule(signals, policy),
        Some(AppRuleBehavior::Mute)
    )
}

/// Evaluates per-monitor `PauseReason` from collected `PauseSignals` and `PausePolicy`.
#[must_use]
pub fn evaluate_pause_states(
    monitors: &[MonitorInfo],
    signals: &PauseSignals,
    policy: &PausePolicy,
) -> Vec<(String, PauseReason)> {
    evaluate_pause_states_with_fullscreen(monitors, signals, policy, &[])
}

/// The same policy evaluator with extra visible fullscreen monitors reported by the compositor.
pub(crate) fn evaluate_pause_states_with_fullscreen(
    monitors: &[MonitorInfo],
    signals: &PauseSignals,
    policy: &PausePolicy,
    fullscreen_monitors: &[isize],
) -> Vec<(String, PauseReason)> {
    if policy.pause_on_session_lock && signals.session_locked {
        return monitors
            .iter()
            .map(|m| (m.device_name.clone(), PauseReason::SessionLocked))
            .collect();
    }

    if policy.pause_on_battery_saver && signals.battery_saver_active
        || policy.pause_on_energy_saver && signals.energy_saver_active
    {
        return monitors
            .iter()
            .map(|m| (m.device_name.clone(), PauseReason::BatterySaver))
            .collect();
    }

    if policy.pause_on_battery && signals.on_battery_power {
        return monitors
            .iter()
            .map(|m| (m.device_name.clone(), PauseReason::OnBattery))
            .collect();
    }

    let fg_rule = match_foreground_rule(signals, policy);
    if matches!(fg_rule, Some(AppRuleBehavior::Pause)) {
        return monitors
            .iter()
            .map(|m| (m.device_name.clone(), PauseReason::AppRulePause))
            .collect();
    }
    let keep_running_fg_mon = if matches!(fg_rule, Some(AppRuleBehavior::KeepRunning)) {
        signals.foreground_window.map(|(hmon, _)| hmon)
    } else {
        None
    };

    let covers_monitor = |m: &MonitorInfo| {
        fullscreen_monitors.contains(&m.handle)
            || signals.foreground_window.is_some_and(|(fg_mon, fg_rect)| {
                fg_mon == m.handle
                    && m.bounds
                        .is_covered_by(fg_rect, policy.fullscreen_tolerance_px)
            })
    };
    let any_borderless = policy.pause_on_fullscreen
        && (fullscreen_monitors
            .iter()
            .any(|h| Some(*h) != keep_running_fg_mon)
            || (keep_running_fg_mon.is_none() && monitors.iter().any(covers_monitor)));
    let any_maximized = policy.pause_on_maximized
        && signals
            .maximized_monitors
            .iter()
            .any(|h| Some(*h) != keep_running_fg_mon);

    monitors
        .iter()
        .map(|m| {
            let fg_keep_here = keep_running_fg_mon == Some(m.handle);
            let reason = if fg_keep_here {
                PauseReason::Active
            } else if policy.pause_on_fullscreen
                && signals.exclusive_fullscreen
                && keep_running_fg_mon.is_none()
            {
                match policy.fullscreen_scope {
                    FullscreenPauseScope::AllMonitors => PauseReason::ExclusiveFullscreen,
                    FullscreenPauseScope::PerMonitor => {
                        if let Some((fg_mon, _)) = signals.foreground_window {
                            if fg_mon == m.handle {
                                PauseReason::ExclusiveFullscreen
                            } else {
                                PauseReason::Active
                            }
                        } else {
                            PauseReason::ExclusiveFullscreen
                        }
                    }
                }
            } else if any_borderless {
                match policy.fullscreen_scope {
                    FullscreenPauseScope::AllMonitors => PauseReason::BorderlessFullscreen,
                    FullscreenPauseScope::PerMonitor => {
                        if covers_monitor(m) {
                            PauseReason::BorderlessFullscreen
                        } else if policy.pause_on_maximized
                            && signals.maximized_monitors.contains(&m.handle)
                        {
                            PauseReason::MaximizedWindow
                        } else {
                            PauseReason::Active
                        }
                    }
                }
            } else if any_maximized {
                match policy.fullscreen_scope {
                    FullscreenPauseScope::AllMonitors => PauseReason::MaximizedWindow,
                    FullscreenPauseScope::PerMonitor => {
                        if signals.maximized_monitors.contains(&m.handle) {
                            PauseReason::MaximizedWindow
                        } else {
                            PauseReason::Active
                        }
                    }
                }
            } else {
                PauseReason::Active
            };
            (m.device_name.clone(), reason)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mon(name: &str, handle: isize, rect: PixelRect) -> MonitorInfo {
        MonitorInfo {
            device_name: name.to_string(),
            handle,
            bounds: rect,
            work_area: rect,
            dpi_x: 96,
            dpi_y: 96,
            is_primary: handle == 1,
        }
    }

    #[test]
    fn per_monitor_borderless_pauses_only_covered_display() {
        let monitors = vec![
            mon("DISPLAY1", 1, PixelRect::new(0, 0, 1920, 1080)),
            mon("DISPLAY2", 2, PixelRect::new(1920, 0, 3840, 1080)),
        ];
        let signals = PauseSignals {
            session_locked: false,
            battery_saver_active: false,
            energy_saver_active: false,
            on_battery_power: false,
            exclusive_fullscreen: false,
            foreground_window: Some((1, PixelRect::new(0, 0, 1920, 1080))),
            foreground_exe: None,
            maximized_monitors: vec![],
        };
        let states = evaluate_pause_states(&monitors, &signals, &PausePolicy::default());
        assert_eq!(states[0].1, PauseReason::BorderlessFullscreen);
        assert_eq!(states[1].1, PauseReason::Active);
    }

    #[test]
    fn per_monitor_maximized_window_pauses_only_that_monitor() {
        let monitors = vec![
            mon("DISPLAY1", 1, PixelRect::new(0, 0, 1920, 1080)),
            mon("DISPLAY2", 2, PixelRect::new(1920, 0, 3840, 1080)),
        ];
        let signals = PauseSignals {
            session_locked: false,
            battery_saver_active: false,
            energy_saver_active: false,
            on_battery_power: false,
            exclusive_fullscreen: false,
            foreground_window: None,
            foreground_exe: None,
            maximized_monitors: vec![1],
        };
        let states = evaluate_pause_states(&monitors, &signals, &PausePolicy::default());
        assert_eq!(states[0].1, PauseReason::MaximizedWindow);
        assert_eq!(states[1].1, PauseReason::Active);

        let all_policy = PausePolicy {
            fullscreen_scope: FullscreenPauseScope::AllMonitors,
            ..PausePolicy::default()
        };
        let all_states = evaluate_pause_states(&monitors, &signals, &all_policy);
        assert!(
            all_states
                .iter()
                .all(|(_, r)| *r == PauseReason::MaximizedWindow)
        );
    }

    #[test]
    fn energy_saver_pauses_only_when_asked_for() {
        let monitors = [mon("DISPLAY1", 1, PixelRect::new(0, 0, 1920, 1080))];
        let signals = PauseSignals {
            session_locked: false,
            battery_saver_active: false,
            energy_saver_active: true,
            on_battery_power: false,
            exclusive_fullscreen: false,
            foreground_window: None,
            foreground_exe: None,
            maximized_monitors: vec![],
        };
        let states = evaluate_pause_states(&monitors, &signals, &PausePolicy::default());
        assert!(states.iter().all(|(_, r)| *r == PauseReason::Active));
        let asked = PausePolicy {
            pause_on_energy_saver: true,
            ..PausePolicy::default()
        };
        let states = evaluate_pause_states(&monitors, &signals, &asked);
        assert!(states.iter().all(|(_, r)| *r == PauseReason::BatterySaver));
    }

    #[test]
    fn battery_saver_on_battery_and_session_lock_pause_all_monitors() {
        let monitors = vec![
            mon("DISPLAY1", 1, PixelRect::new(0, 0, 1920, 1080)),
            mon("DISPLAY2", 2, PixelRect::new(1920, 0, 3840, 1080)),
        ];
        let battery = PauseSignals {
            session_locked: false,
            battery_saver_active: true,
            energy_saver_active: false,
            on_battery_power: false,
            exclusive_fullscreen: false,
            foreground_window: None,
            foreground_exe: None,
            maximized_monitors: vec![],
        };
        let states = evaluate_pause_states(&monitors, &battery, &PausePolicy::default());
        assert!(states.iter().all(|(_, r)| *r == PauseReason::BatterySaver));

        let on_batt_signals = PauseSignals {
            session_locked: false,
            battery_saver_active: false,
            energy_saver_active: false,
            on_battery_power: true,
            exclusive_fullscreen: false,
            foreground_window: None,
            foreground_exe: None,
            maximized_monitors: vec![],
        };
        let batt_policy = PausePolicy {
            pause_on_battery: true,
            ..PausePolicy::default()
        };
        let batt_states = evaluate_pause_states(&monitors, &on_batt_signals, &batt_policy);
        assert!(
            batt_states
                .iter()
                .all(|(_, r)| *r == PauseReason::OnBattery)
        );

        let locked = PauseSignals {
            session_locked: true,
            battery_saver_active: false,
            energy_saver_active: false,
            on_battery_power: false,
            exclusive_fullscreen: false,
            foreground_window: None,
            foreground_exe: None,
            maximized_monitors: vec![],
        };
        let states = evaluate_pause_states(&monitors, &locked, &PausePolicy::default());
        assert!(states.iter().all(|(_, r)| *r == PauseReason::SessionLocked));
    }

    #[test]
    fn app_rules_support_pause_keep_running_and_mute() {
        let monitors = vec![mon("DISPLAY1", 1, PixelRect::new(0, 0, 1920, 1080))];
        let policy = PausePolicy {
            app_rules: vec![
                AppPauseRule {
                    exe_name: "obs64.exe".to_string(),
                    behavior: AppRuleBehavior::Pause,
                },
                AppPauseRule {
                    exe_name: "chrome.exe".to_string(),
                    behavior: AppRuleBehavior::KeepRunning,
                },
                AppPauseRule {
                    exe_name: "vlc.exe".to_string(),
                    behavior: AppRuleBehavior::Mute,
                },
            ],
            ..PausePolicy::default()
        };

        let obs = PauseSignals {
            session_locked: false,
            battery_saver_active: false,
            energy_saver_active: false,
            on_battery_power: false,
            exclusive_fullscreen: false,
            foreground_window: Some((1, PixelRect::new(100, 100, 800, 600))),
            foreground_exe: Some("obs64.exe".to_string()),
            maximized_monitors: vec![],
        };
        assert_eq!(
            evaluate_pause_states(&monitors, &obs, &policy)[0].1,
            PauseReason::AppRulePause
        );
        assert!(!evaluate_app_rule_mute(&obs, &policy));

        let chrome_max = PauseSignals {
            session_locked: false,
            battery_saver_active: false,
            energy_saver_active: false,
            on_battery_power: false,
            exclusive_fullscreen: false,
            foreground_window: Some((1, PixelRect::new(0, 0, 1920, 1080))),
            foreground_exe: Some("chrome.exe".to_string()),
            maximized_monitors: vec![1],
        };
        assert_eq!(
            evaluate_pause_states(&monitors, &chrome_max, &policy)[0].1,
            PauseReason::Active
        );

        let vlc = PauseSignals {
            session_locked: false,
            battery_saver_active: false,
            energy_saver_active: false,
            on_battery_power: false,
            exclusive_fullscreen: false,
            foreground_window: Some((1, PixelRect::new(100, 100, 900, 600))),
            foreground_exe: Some("vlc.exe".to_string()),
            maximized_monitors: vec![],
        };
        assert_eq!(
            evaluate_pause_states(&monitors, &vlc, &policy)[0].1,
            PauseReason::Active
        );
        assert!(evaluate_app_rule_mute(&vlc, &policy));
    }
}
