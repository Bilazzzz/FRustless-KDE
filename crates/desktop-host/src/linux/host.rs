//! Linux desktop host: one Wayland wallpaper window per monitor plus event reconciliation.
//!
//! [`DesktopHost::new`] checks the desktop and opens the Plasma plugin’s private socket **before**
//! any Wayland window exists, because an unadopted wallpaper toplevel would show up as an
//! ordinary application window. It then creates one [`WallpaperWindow`] per output and waits for
//! each first configure. [`DesktopHost::poll_events`] dispatches Wayland events, diffs the
//! outputs against the host's own output-derived monitor cache (never against `window.monitor()`),
//! maps pointer events to snapshots, and reports `quit_requested` when a toplevel
//! was closed or the connection died. [`DesktopHost::wait_for_events`] waits in short sleeps with
//! non-blocking reads, never blocking on the shared socket, so it cannot starve the Vulkan
//! presenter that reads the same `wl_display`.
//! Pause states come from cached window state (KWin or foreign toplevels), logind and
//! UPower, evaluated by the shared [`evaluate_pause_states`].

use super::backend::PlasmaBackend;
use std::cell::Cell;
use std::collections::HashMap;
use std::os::fd::BorrowedFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use wayland_client::{Connection, EventQueue};

use super::monitor::monitors_from_state;
use super::pointer::focused_cursor_snapshot;
use super::signals::{self, AppIdentity, ShellState};
use super::system::SystemWatch;
use super::wayland::{self, WaylandState};
use super::window::WallpaperWindow;
use super::{DesktopEmbedTarget, DesktopHierarchySnapshot, EmbeddingMode, NativeWindowHandle};
use crate::pause::evaluate_pause_states_with_fullscreen;
use crate::{
    CursorSnapshot, DesktopHostConfig, DesktopHostError, HostFrameEvents, MonitorInfo,
    MonitorTopologyDiff, PauseReason, Result, evaluate_app_rule_mute,
};

/// How long startup (and window re-creation) waits for the first Wayland configure of each window.
const CONFIGURE_TIMEOUT: Duration = Duration::from_secs(5);
/// Longest sleep between non-blocking socket checks in [`DesktopHost::wait_for_events`] and
/// longest single sleep of [`DesktopHost::wait_for_frame`]. It bounds both how late a pause or a
/// monitor change is noticed and how often an idle worker wakes the CPU.
const WAIT_SLICE: Duration = Duration::from_millis(50);

/// Set once any host's Wayland connection has failed.
static CONNECTION_LOST: AtomicBool = AtomicBool::new(false);

/// Returns `true` when a [`DesktopHost`] lost its connection to the compositor.
///
/// The host reports this as `quit_requested`; a worker reads this to tell it apart from a
/// requested quit and exit with an error.
#[must_use]
pub fn compositor_connection_lost() -> bool {
    CONNECTION_LOST.load(Ordering::Relaxed)
}

/// Multi-monitor Wayland desktop host owning one wallpaper window per monitor.
pub struct DesktopHost {
    config: DesktopHostConfig,
    target: DesktopEmbedTarget,
    windows: Vec<WallpaperWindow>,
    pointer_enabled: Cell<bool>,
    /// Windows of removed monitors, kept alive until the next [`Self::poll_events`] so the
    /// caller can drop its renderer surfaces first.
    retired: Vec<WallpaperWindow>,
    /// Monitors as last derived from the live outputs (the topology-diff baseline).
    monitors_cache: Vec<MonitorInfo>,
    last_cursor: Option<CursorSnapshot>,
    pause_states: Arc<HashMap<String, PauseReason>>,
    app_rule_mute: bool,
    /// Names of the last focused application, so `/proc` is read once per focus change.
    foreground_names: Option<(AppIdentity, Vec<String>)>,
    system: SystemWatch,
    connection_dead: bool,
    backend: PlasmaBackend,
    // The Wayland objects come last so they are dropped after the windows.
    queue: EventQueue<WaylandState>,
    state: WaylandState,
    conn: Connection,
}

impl DesktopHost {
    /// Connects to the compositor, selects and verifies the shell backend, and creates one
    /// wallpaper window per monitor (or only `config.target_monitor`).
    ///
    /// `start_hidden` needs no work: a Wayland window is not mapped before the renderer's first
    /// present, so it appears with that frame. `span_all_monitors` is not implemented: each
    /// monitor keeps its own window, showing its own copy of the wallpaper, and a warning is
    /// logged. A Wayland client cannot position its own windows across outputs.
    ///
    /// # Errors
    ///
    /// `Unsupported` outside Plasma
    /// (before any window is created), `Wayland(..)` for connection problems and
    /// `NoMonitorsFound` when no (matching) output exists.
    pub fn new(config: DesktopHostConfig) -> Result<Self> {
        let mut backend = PlasmaBackend::connect()?;
        let (conn, mut queue, mut state) =
            wayland::connect_plasma(config.target_monitor.as_deref())?;
        let monitors = monitors_from_state(&state);
        let monitors = filter_target(monitors, config.target_monitor.as_deref());
        if monitors.is_empty() {
            return Err(DesktopHostError::NoMonitorsFound);
        }
        if config.span_all_monitors && config.target_monitor.is_none() && monitors.len() > 1 {
            tracing::warn!(
                "span mode is not implemented on Linux yet; each monitor shows its own copy"
            );
        }

        let qh = queue.handle();
        let mut windows = Vec::with_capacity(monitors.len());
        for monitor in &monitors {
            windows.push(WallpaperWindow::create(
                &mut state,
                &qh,
                &conn,
                monitor.clone(),
            )?);
        }
        wait_configured(&conn, &mut queue, &mut state, &windows)?;
        for window in &mut windows {
            window.sync();
        }

        backend.watch_windows(&config.pause_policy);
        let target = DesktopEmbedTarget {
            mode: EmbeddingMode::Plasma,
            private_display: state.private_display.clone(),
            parent_hwnd: NativeWindowHandle(std::ptr::null_mut()),
            insert_after_hwnd: None,
            snapshot: DesktopHierarchySnapshot::new("KDE Plasma wallpaper plugin"),
        };
        let mut host = Self {
            backend,
            config,
            target,
            windows,
            pointer_enabled: Cell::new(false),
            retired: Vec::new(),
            pause_states: Arc::default(),
            app_rule_mute: false,
            foreground_names: None,
            system: SystemWatch::start(),
            monitors_cache: monitors,
            last_cursor: None,
            connection_dead: false,
            queue,
            state,
            conn,
        };
        if host.config.enable_raw_mouse_input {
            host.enable_raw_mouse_input_now()?;
        }
        host.refresh_pause_states();
        Ok(host)
    }

    /// Returns the slice of active per-monitor wallpaper windows.
    #[must_use]
    pub fn windows(&self) -> &[WallpaperWindow] {
        &self.windows
    }

    /// No-op on Linux: a window is mapped by its first present, already showing that frame.
    pub fn reveal_windows(&self) {}

    /// Returns the active embedding target metadata.
    #[must_use]
    pub const fn embed_target(&self) -> &DesktopEmbedTarget {
        &self.target
    }

    /// Returns the last evaluated per-monitor pause states.
    #[must_use]
    pub fn pause_states(&self) -> &HashMap<String, PauseReason> {
        &self.pause_states
    }

    /// Returns the last cursor snapshot, if any.
    #[must_use]
    pub const fn last_cursor(&self) -> Option<&CursorSnapshot> {
        self.last_cursor.as_ref()
    }

    /// Returns the latest cursor snapshot.
    pub fn sample_cursor_now(&mut self) -> Option<&CursorSnapshot> {
        self.refresh_cursor();
        self.last_cursor.as_ref()
    }

    /// Enables pointer input on Plasma wallpaper surfaces.
    pub fn enable_raw_mouse_input_now(&self) -> Result<()> {
        if !self.pointer_enabled.replace(true) {
            for window in &self.windows {
                window.enable_pointer_input();
            }
        }
        Ok(())
    }

    /// Polls state and latched presses received by this wallpaper host.
    #[must_use]
    pub fn poll_left_mouse_button(&self) -> (bool, bool) {
        self.state.pointer_input.poll_left()
    }

    /// Drains primary-button edges delivered to this wallpaper host.
    #[must_use]
    pub fn take_raw_left_button_events(&self) -> (u32, u32) {
        self.state.pointer_input.take_events()
    }

    fn focused_pointer_window(&self) -> Option<(&WallpaperWindow, (f64, f64))> {
        let (id, position) = self.state.pointer_input.focus()?;
        let window = self
            .windows
            .iter()
            .find(|window| window.pointer_surface_id() == Some(id))?;
        Some((window, position))
    }

    fn focused_pointer_cursor(&self) -> Option<CursorSnapshot> {
        let (window, position) = self.focused_pointer_window()?;
        Some(focused_cursor_snapshot(
            position,
            window.logical_size(),
            window.monitor(),
        ))
    }

    fn sanitize_pointer_input(&mut self) {
        if self.connection_dead || self.focused_pointer_window().is_none() {
            self.state.pointer_input.clear();
        } else if self.focused_pointer_window().is_some_and(|(window, _)| {
            self.pause_states
                .get(&window.monitor().device_name)
                .is_some_and(|reason| reason.is_paused())
        }) {
            self.state.pointer_input.clear_buttons();
        }
    }

    /// Waits up to `timeout_ms` for Wayland events, returning early once events are queued or a
    /// pause signal changed.
    ///
    /// Returns immediately when events are already queued. Arrived data is read into the queue
    /// and dispatched by the next [`Self::poll_events`].
    ///
    /// The wait never blocks on the shared socket. The Vulkan WSI (Mesa) reads the same
    /// `wl_display` from its own threads to receive presentation feedback and buffer releases, and
    /// a host thread that polls the socket and then takes a read guard contends with them: the
    /// swapchain's acquire then times out about once per second and the frame rate collapses.
    /// So the wait sleeps in short slices and, after each one, only does a non-blocking read.
    pub fn wait_for_events(&self, timeout_ms: u32) {
        if let Err(err) = self.conn.flush() {
            tracing::warn!(error = %err, "flushing the Wayland connection failed");
        }
        let deadline = Instant::now() + Duration::from_millis(u64::from(timeout_ms));
        loop {
            if self.system.pending() || self.backend.window_state_pending() {
                return;
            }
            // Errors resurface in the next dispatch, which reports them as `quit_requested`.
            let _ = wait_and_read(&self.conn, &self.queue, Some(Duration::ZERO));
            // `prepare_read` fails exactly when events are already queued for the host.
            if self.queue.prepare_read().is_none() || self.state.toplevels.pending() {
                return;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return;
            }
            std::thread::sleep(remaining.min(WAIT_SLICE));
        }
    }

    /// Sleeps until the next frame is due, in one go: `timeout`, or 50 ms if that is shorter.
    ///
    /// Events that arrive meanwhile are handled by the [`Self::poll_events`] of that frame. Unlike
    /// [`Self::wait_for_events`] this does not look at the socket, so a frame costs one wake-up.
    pub fn wait_for_frame(&self, timeout: Duration) {
        if let Err(err) = self.conn.flush() {
            tracing::warn!(error = %err, "flushing the Wayland connection failed");
        }
        std::thread::sleep(timeout.min(WAIT_SLICE));
    }

    /// Dispatches pending Wayland events, reconciles monitors, and reads the cursor.
    ///
    /// **Removed-window contract:** a window whose monitor appears in `topology_diff.removed`
    /// stays alive (it only leaves [`Self::windows`]) until the *next* `poll_events` call, so the
    /// caller can drop its `wgpu::Surface` for that window before the Wayland surface is
    /// destroyed.
    ///
    /// Every window is [`WallpaperWindow::sync`]ed after dispatch, so `win.monitor()` always
    /// reflects the configured physical size. A window whose configured physical size changed
    /// (a new compositor configure or preferred scale, not necessarily an output change) is
    /// reported in `topology_diff.updated` with its synced [`MonitorInfo`], so renderers can
    /// resize; the host's output-derived monitor cache is not affected. Pause states are
    /// re-evaluated from cached signals when one changed, the topology changed or
    /// `check_pause_now` is set; no IPC happens here.
    ///
    /// # Errors
    ///
    /// Window creation for a newly connected output can fail; a dead connection is reported as
    /// `quit_requested` instead.
    pub fn poll_events(&mut self, check_pause_now: bool) -> Result<HostFrameEvents> {
        if self.pointer_enabled.get() && !self.connection_dead {
            self.state.request_pointer(&self.queue.handle());
        }
        // Windows retired by the previous poll: the caller has had a full frame to drop them.
        self.retired.clear();
        if !self.connection_dead
            && let Err(err) = pump(
                &self.conn,
                &mut self.queue,
                &mut self.state,
                Some(Duration::ZERO),
            )
        {
            tracing::warn!(error = %err, "the Wayland connection failed; requesting quit");
            self.connection_dead = true;
            CONNECTION_LOST.store(true, Ordering::Relaxed);
        }
        let sizes_before: Vec<(String, (u32, u32))> = self
            .windows
            .iter()
            .map(|w| (w.monitor().device_name.clone(), monitor_size(w.monitor())))
            .collect();
        for window in &mut self.windows {
            window.sync();
        }
        let resized = resized_monitors(
            &sizes_before,
            self.windows.iter().map(WallpaperWindow::monitor),
        );

        let mut out = HostFrameEvents::default();
        if self.state.take_outputs_dirty() && !self.connection_dead {
            out.topology_diff = self.reconcile()?;
        }
        merge_resized(&mut out.topology_diff, resized);
        // Take every flag (no short-circuit), or a stale one would end the next wait at once.
        let signals_changed = self.system.take_changed()
            | self.backend.take_window_state_changed()
            | self.state.toplevels.take_changed();
        // Discard input arriving while the previous policy was paused, including
        // the poll that resumes rendering.
        self.sanitize_pointer_input();
        if check_pause_now || signals_changed || !out.topology_diff.is_empty() {
            self.refresh_pause_states();
        }
        self.sanitize_pointer_input();
        out.cursor = self.refresh_cursor();
        out.pause_states = Arc::clone(&self.pause_states);
        out.app_rule_mute = self.app_rule_mute;
        out.quit_requested = quit_requested(
            self.windows.iter().map(WallpaperWindow::close_requested),
            self.connection_dead,
        );
        Ok(out)
    }

    /// Replaces the window of the monitor with connector name `name` by a new one, for a surface
    /// the compositor stopped updating. Unknown names are ignored.
    ///
    /// A compositor can leave a `wl_surface` with a `wp_fifo_v1` commit that it never
    /// applies after a monitor layout change. Later commits queue behind it, so a new swapchain on
    /// the same surface does not help; a new `wl_surface` does.
    ///
    /// The old window stays alive until the next [`Self::poll_events`], so the caller can drop
    /// its renderer surface first and then make one for the new window in [`Self::windows`].
    ///
    /// # Errors
    ///
    /// Window creation or the wait for the first configure can fail.
    pub fn recreate_window(&mut self, name: &str) -> Result<()> {
        let Some(index) = self
            .windows
            .iter()
            .position(|w| w.monitor().device_name == name)
        else {
            return Ok(());
        };
        let Some(monitor) = self.monitors_cache.iter().find(|m| m.device_name == name) else {
            return Ok(());
        };
        let qh = self.queue.handle();
        let window = WallpaperWindow::create(&mut self.state, &qh, &self.conn, monitor.clone())?;
        wait_configured(
            &self.conn,
            &mut self.queue,
            &mut self.state,
            std::slice::from_ref(&window),
        )?;
        if self.pointer_enabled.get() {
            window.enable_pointer_input();
        }
        self.retired
            .push(std::mem::replace(&mut self.windows[index], window));
        self.sanitize_pointer_input();
        self.windows[index].sync();
        Ok(())
    }

    fn reconcile(&mut self) -> Result<MonitorTopologyDiff> {
        let current = monitors_from_state(&self.state);
        let (current, diff) = topology_diff(
            &self.monitors_cache,
            current,
            self.config.target_monitor.as_deref(),
        );

        if !diff.is_empty() {
            tracing::info!(
                added = diff.added.len(),
                updated = diff.updated.len(),
                removed = diff.removed.len(),
                "reconciling monitor topology change"
            );
            let windows = std::mem::take(&mut self.windows);
            let (kept, retired) =
                split_removed(windows, &diff.removed, |w| w.monitor().device_name.as_str());
            self.windows = kept;
            self.retired.extend(retired);
            for updated in &diff.updated {
                if let Some(window) = self
                    .windows
                    .iter_mut()
                    .find(|w| w.monitor().device_name == updated.device_name)
                {
                    window.update_monitor(updated.clone());
                }
            }
            let first_new = self.windows.len();
            let qh = self.queue.handle();
            for added in &diff.added {
                let window =
                    WallpaperWindow::create(&mut self.state, &qh, &self.conn, added.clone())?;
                if self.pointer_enabled.get() {
                    window.enable_pointer_input();
                }
                self.windows.push(window);
            }
            wait_configured(
                &self.conn,
                &mut self.queue,
                &mut self.state,
                &self.windows[first_new..],
            )?;
            for window in &mut self.windows {
                window.sync();
            }
        }
        self.monitors_cache = current;
        Ok(diff)
    }

    /// Returns the window state of whichever source this compositor has.
    fn window_state(&self) -> (Option<ShellState>, bool) {
        let shell = self.backend.window_state();
        if shell.is_some() || !self.state.toplevels.available {
            return (shell, true);
        }
        let outputs = self.state.output_state();
        let shell = self.state.toplevels.shell_state(|output| {
            let info = outputs.info(output)?;
            Some(info.name.unwrap_or_else(|| format!("output-{}", info.id)))
        });
        (Some(shell), false)
    }

    /// Re-evaluates the pause states and the app-rule mute from the cached signals.
    fn refresh_pause_states(&mut self) {
        let (shell, workspace_aware) = self.window_state();
        let app = shell
            .as_ref()
            .and_then(|s| s.focus.as_ref())
            .map(|focus| focus.app.clone());
        let rules = &self.config.pause_policy.app_rules;
        let foreground_exe = app.filter(|_| !rules.is_empty()).and_then(|app| {
            if self.foreground_names.as_ref().map(|(last, _)| last) != Some(&app) {
                self.foreground_names = Some((app.clone(), signals::app_names(&app)));
            }
            let (_, names) = self.foreground_names.as_ref()?;
            signals::match_exe_name(names, rules)
        });
        // A manager worker can target a single output, but AllMonitors policy still
        // depends on coverage and foreground overrides from the other outputs.
        let all_monitors;
        let signal_monitors = if workspace_aware {
            all_monitors = monitors_from_state(&self.state);
            &all_monitors
        } else {
            &self.monitors_cache
        };
        let signals = signals::pause_signals(
            signal_monitors,
            shell.as_ref(),
            self.system.state(),
            foreground_exe,
        );
        let fullscreen = if workspace_aware {
            shell.as_ref().map_or_else(Vec::new, |state| {
                signals::fullscreen_monitors(signal_monitors, state)
            })
        } else {
            Vec::new()
        };
        let policy = &self.config.pause_policy;
        self.app_rule_mute = evaluate_app_rule_mute(&signals, policy);
        let evaluated: HashMap<_, _> = evaluate_pause_states_with_fullscreen(
            &self.monitors_cache,
            &signals,
            policy,
            &fullscreen,
        )
        .into_iter()
        .collect();
        if *self.pause_states != evaluated {
            tracing::info!(states = ?evaluated, "wallpaper pause states changed");
            self.pause_states = Arc::new(evaluated);
        }
    }

    /// Projects the backend's latest cursor report; returns the snapshot only when it changed.
    fn refresh_cursor(&mut self) -> Option<CursorSnapshot> {
        let snapshot = self.focused_pointer_cursor();
        if self.last_cursor == snapshot {
            return None;
        }
        self.last_cursor.clone_from(&snapshot);
        snapshot
    }
}

impl Drop for DesktopHost {
    /// Destroys the windows (live and retired) first, then flushes so the compositor sees the
    /// teardown.
    fn drop(&mut self) {
        self.windows.clear();
        self.retired.clear();
        let _ = self.conn.flush();
    }
}

/// Keeps only the monitor named `target` (connector, case-insensitive) when one is set.
fn filter_target(mut monitors: Vec<MonitorInfo>, target: Option<&str>) -> Vec<MonitorInfo> {
    if let Some(target) = target {
        monitors.retain(|m| m.device_name.eq_ignore_ascii_case(target));
    }
    monitors
}

/// Filters `current` to the target monitor and diffs it against `previous`, returning both the
/// filtered list (the next baseline) and the diff.
fn topology_diff(
    previous: &[MonitorInfo],
    current: Vec<MonitorInfo>,
    target: Option<&str>,
) -> (Vec<MonitorInfo>, MonitorTopologyDiff) {
    let current = filter_target(current, target);
    let diff = MonitorTopologyDiff::compute(previous, &current);
    (current, diff)
}

/// Splits `items` into those to keep and those whose name (per `name`) is in `removed`,
/// preserving order within each group.
fn split_removed<T>(
    items: Vec<T>,
    removed: &[String],
    name: impl Fn(&T) -> &str,
) -> (Vec<T>, Vec<T>) {
    items
        .into_iter()
        .partition(|item| !removed.iter().any(|r| r == name(item)))
}

/// Returns a monitor's physical size in pixels.
fn monitor_size(monitor: &MonitorInfo) -> (u32, u32) {
    (monitor.bounds.width(), monitor.bounds.height())
}

/// Returns the monitors (from `after`) whose physical size differs from the `before` snapshot of
/// the same connector. Monitors without a `before` entry are new and not reported.
fn resized_monitors<'a>(
    before: &[(String, (u32, u32))],
    after: impl IntoIterator<Item = &'a MonitorInfo>,
) -> Vec<MonitorInfo> {
    after
        .into_iter()
        .filter(|monitor| {
            before
                .iter()
                .find(|(name, _)| *name == monitor.device_name)
                .is_some_and(|(_, size)| *size != monitor_size(monitor))
        })
        .cloned()
        .collect()
}

/// Adds `resized` monitors to `diff.updated` unless the diff already mentions their connector.
fn merge_resized(diff: &mut MonitorTopologyDiff, resized: Vec<MonitorInfo>) {
    for monitor in resized {
        let known = |name: &String| *name == monitor.device_name;
        let mentioned = diff.removed.iter().any(known)
            || diff
                .added
                .iter()
                .chain(&diff.updated)
                .any(|m| m.device_name == monitor.device_name);
        if !mentioned {
            diff.updated.push(monitor);
        }
    }
}

/// Returns `true` when any toplevel asked to close or the connection is gone.
fn quit_requested(close_flags: impl IntoIterator<Item = bool>, connection_dead: bool) -> bool {
    connection_dead || close_flags.into_iter().any(|closed| closed)
}

/// Polls `fd` for readability; `None` waits forever. Interruptions count as "not ready".
fn wait_readable(fd: BorrowedFd<'_>, timeout: Option<Duration>) -> bool {
    let timespec = timeout.map(|d| Timespec {
        tv_sec: i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
        tv_nsec: d.subsec_nanos().into(),
    });
    let mut fds = [PollFd::new(&fd, PollFlags::IN)];
    matches!(poll(&mut fds, timespec.as_ref()), Ok(n) if n > 0)
}

/// Waits up to `timeout` for socket data and reads it into the queue (no handlers run).
///
/// Returns at once when events are already queued. The socket is polled **before** taking the
/// read guard, so a thread blocked here never holds up other threads reading the shared
/// `wl_display` (the Vulkan WSI does).
fn wait_and_read(
    conn: &Connection,
    queue: &EventQueue<WaylandState>,
    timeout: Option<Duration>,
) -> std::result::Result<(), wayland_client::backend::WaylandError> {
    if queue.prepare_read().is_none() {
        return Ok(());
    }
    if !wait_readable(conn.backend().poll_fd(), timeout) {
        return Ok(());
    }
    let Some(guard) = queue.prepare_read() else {
        return Ok(());
    };
    match guard.read() {
        Ok(_) => Ok(()),
        Err(wayland_client::backend::WaylandError::Io(err))
            if err.kind() == std::io::ErrorKind::WouldBlock =>
        {
            Ok(())
        }
        Err(err) => Err(err),
    }
}

/// Dispatches pending events, then waits up to `timeout` for more and dispatches those.
fn pump(
    conn: &Connection,
    queue: &mut EventQueue<WaylandState>,
    state: &mut WaylandState,
    timeout: Option<Duration>,
) -> Result<()> {
    let wayland_err = |what: &str, err: &dyn std::fmt::Display| {
        DesktopHostError::Wayland(format!("{what}: {err}"))
    };
    queue
        .dispatch_pending(state)
        .map_err(|err| wayland_err("dispatch failed", &err))?;
    match conn.flush() {
        Ok(()) => {}
        Err(wayland_client::backend::WaylandError::Io(err))
            if err.kind() == std::io::ErrorKind::WouldBlock => {}
        Err(err) => return Err(wayland_err("flush failed", &err)),
    }
    wait_and_read(conn, queue, timeout).map_err(|err| wayland_err("read failed", &err))?;
    queue
        .dispatch_pending(state)
        .map_err(|err| wayland_err("dispatch failed", &err))?;
    Ok(())
}

/// Dispatches until every window in `windows` has acked its first configure.
fn wait_configured(
    conn: &Connection,
    queue: &mut EventQueue<WaylandState>,
    state: &mut WaylandState,
    windows: &[WallpaperWindow],
) -> Result<()> {
    let deadline = Instant::now() + CONFIGURE_TIMEOUT;
    loop {
        if windows.iter().any(WallpaperWindow::close_requested) {
            return Err(DesktopHostError::Wayland(
                "wallpaper surface closed during configuration".to_owned(),
            ));
        }
        if windows.iter().all(|window| window.is_configured()) {
            return Ok(());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(DesktopHostError::Wayland(
                "timed out waiting for the first Wayland configure".to_owned(),
            ));
        }
        pump(conn, queue, state, Some(remaining))?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PixelRect;

    #[test]
    fn quit_is_requested_by_a_close_or_a_dead_connection() {
        assert!(!quit_requested([false, false], false));
        assert!(quit_requested([false, true], false));
        assert!(quit_requested([], true));
        assert!(!quit_requested([], false));
    }

    fn monitor(name: &str, left: i32, right: i32) -> MonitorInfo {
        let bounds = PixelRect::new(left, 0, right, 1080);
        MonitorInfo {
            device_name: name.to_owned(),
            handle: 0,
            bounds,
            work_area: bounds,
            dpi_x: 96,
            dpi_y: 96,
            is_primary: false,
        }
    }

    #[test]
    fn topology_diff_reports_added_and_removed_connectors() {
        let previous = [monitor("DP-1", 0, 1920), monitor("DP-2", 1920, 3840)];
        let current = [monitor("DP-1", 0, 1920), monitor("HDMI-1", 1920, 3840)];
        let (kept, diff) = topology_diff(&previous, current.to_vec(), None);
        assert_eq!(kept.len(), 2);
        let added: Vec<&str> = diff.added.iter().map(|m| m.device_name.as_str()).collect();
        assert_eq!(added, ["HDMI-1"]);
        assert_eq!(diff.removed, ["DP-2"]);
        assert!(diff.updated.is_empty());
    }

    #[test]
    fn topology_diff_only_follows_the_target_monitor() {
        let previous = [monitor("DP-1", 0, 1920)];
        let current = [monitor("DP-1", 0, 2560), monitor("DP-2", 2560, 4480)];
        let (kept, diff) = topology_diff(&previous, current.to_vec(), Some("dp-1"));
        assert_eq!(kept.len(), 1);
        assert!(diff.added.is_empty());
        assert_eq!(diff.updated.len(), 1);
        assert_eq!(diff.updated[0].device_name, "DP-1");
    }

    #[test]
    fn removed_connectors_are_split_out_for_retirement() {
        let windows = vec!["DP-1", "DP-2", "HDMI-1"];
        let (kept, retired) =
            split_removed(windows, &["DP-2".to_owned(), "Gone-9".to_owned()], |w| w);
        assert_eq!(kept, ["DP-1", "HDMI-1"]);
        assert_eq!(retired, ["DP-2"]);
        let (kept, retired) = split_removed(vec!["DP-1"], &[], |w| w);
        assert_eq!((kept.len(), retired.len()), (1, 0));
    }

    #[test]
    fn window_size_changes_are_reported_as_updates() {
        let before = [
            ("DP-1".to_owned(), (1920, 1080)),
            ("DP-2".to_owned(), (1280, 720)),
        ];
        let after = [monitor("DP-1", 0, 1920), monitor("DP-2", 1920, 3200 + 640)];
        let resized = resized_monitors(&before, &after);
        let names: Vec<&str> = resized.iter().map(|m| m.device_name.as_str()).collect();
        assert_eq!(names, ["DP-2"]);
        // A connector without a before-entry is new and never reported here.
        assert!(resized_monitors(&[], &after).is_empty());
    }

    #[test]
    fn resized_windows_merge_into_the_diff_once() {
        let mut diff = MonitorTopologyDiff {
            updated: vec![monitor("DP-1", 0, 1920)],
            removed: vec!["DP-3".to_owned()],
            ..MonitorTopologyDiff::default()
        };
        merge_resized(
            &mut diff,
            vec![
                monitor("DP-1", 0, 1920),
                monitor("DP-2", 1920, 3840),
                monitor("DP-3", 0, 1920),
            ],
        );
        let names: Vec<&str> = diff
            .updated
            .iter()
            .map(|m| m.device_name.as_str())
            .collect();
        assert_eq!(names, ["DP-1", "DP-2"]);
    }

    /// Protocol smoke test, without attaching a renderer or mapping the wallpaper.
    #[test]
    #[ignore = "needs a running Plasma wallpaper plugin (WAYLAND_DISPLAY)"]
    fn plasma_host_configures_target_and_restarts() {
        let monitors = crate::enumerate_monitors().expect("enumerate outputs");
        assert!(!monitors.is_empty(), "no outputs");
        for monitor in &monitors {
            let config = DesktopHostConfig {
                target_monitor: Some(monitor.device_name.clone()),
                ..DesktopHostConfig::default()
            };
            for _ in 0..2 {
                let mut host = DesktopHost::new(config.clone()).expect("host");
                assert_eq!(host.embed_target().mode, EmbeddingMode::Plasma);
                assert_eq!(host.windows().len(), 1);
                let window = &host.windows()[0];
                assert_eq!(window.monitor().device_name, monitor.device_name);
                assert!(window.is_configured());
                assert!(!window.close_requested());
                let (width, height) = window.physical_size();
                assert!(width > 0 && height > 0);
                assert!(!host.poll_events(false).expect("poll").quit_requested);
            }
        }
    }

    /// Maps one temporary background surface. Click and release on the exposed blue
    /// wallpaper during the diagnostic; no foreground applications are targeted.
    #[test]
    #[ignore = "manual input on an isolated or live Plasma desktop"]
    fn plasma_pointer_click_and_release() {
        use crate::PausePolicy;
        use smithay_client_toolkit::shm::slot::SlotPool;
        use wayland_client::protocol::wl_shm;

        let monitor = crate::enumerate_monitors()
            .expect("enumerate outputs")
            .into_iter()
            .next()
            .expect("output");
        let mut host = DesktopHost::new(DesktopHostConfig {
            target_monitor: Some(monitor.device_name),
            enable_raw_mouse_input: true,
            pause_policy: PausePolicy::disabled(),
            ..DesktopHostConfig::default()
        })
        .expect("host");
        assert!(matches!(host.embed_target().mode, EmbeddingMode::Plasma));
        let window = &host.windows()[0];
        let (width, height) = window.physical_size();
        let mut pool = SlotPool::new(
            width as usize * height as usize * 4,
            host.state.shm.as_ref().expect("wl_shm"),
        )
        .expect("buffer pool");
        let (buffer, canvas) = pool
            .create_buffer(
                width as i32,
                height as i32,
                (width * 4) as i32,
                wl_shm::Format::Xrgb8888,
            )
            .expect("wallpaper buffer");
        for pixel in canvas.as_chunks_mut::<4>().0 {
            *pixel = 0xff224488_u32.to_ne_bytes();
        }
        let surface = window.test_surface();
        buffer.attach_to(surface).expect("attach");
        surface.damage(0, 0, i32::MAX, i32::MAX);
        surface.commit(); // The test owns this shm surface; no Vulkan renderer is involved.
        let seconds = std::env::var("FRAME_POINTER_SECONDS")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(15_u64);
        let deadline = Instant::now() + Duration::from_secs(seconds);
        let mut saw_down = false;
        let mut saw_up = false;
        let mut last_cursor = None;
        while Instant::now() < deadline {
            assert!(!host.poll_events(false).expect("poll").quit_requested);
            let (downs, ups) = host.take_raw_left_button_events();
            let (held, pressed) = host.poll_left_mouse_button();
            let cursor = host
                .sample_cursor_now()
                .filter(|cursor| cursor.over_desktop)
                .cloned();
            if downs != 0 || ups != 0 || last_cursor != cursor {
                println!("pointer {cursor:?}; down={downs} up={ups} held={held} pressed={pressed}");
            }
            last_cursor = cursor;
            saw_down |= downs > 0;
            saw_up |= ups > 0;
            if saw_down && saw_up {
                break;
            }
            host.wait_for_events(25);
        }
        assert!(
            saw_down && saw_up,
            "click/release did not reach the wallpaper"
        );
    }

    /// Diagnostic: prints every change of the pause states of a real host for
    /// `FRAME_PAUSE_SECONDS` seconds (default 10). `FRAME_PAUSE_RULES` is a comma-separated
    /// list of `name=pause|keep|mute` app rules.
    #[test]
    #[ignore = "diagnostic: needs the Plasma wallpaper plugin"]
    fn print_pause_states() {
        use crate::{AppPauseRule, AppRuleBehavior, PausePolicy};
        let seconds = std::env::var("FRAME_PAUSE_SECONDS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(10);
        let app_rules = std::env::var("FRAME_PAUSE_RULES")
            .unwrap_or_default()
            .split(',')
            .filter_map(|rule| {
                let (name, behavior) = rule.split_once('=')?;
                let behavior = match behavior {
                    "pause" => AppRuleBehavior::Pause,
                    "keep" => AppRuleBehavior::KeepRunning,
                    _ => AppRuleBehavior::Mute,
                };
                Some(AppPauseRule {
                    exe_name: name.to_owned(),
                    behavior,
                })
            })
            .collect();
        let mut host = DesktopHost::new(DesktopHostConfig {
            pause_policy: PausePolicy {
                app_rules,
                ..PausePolicy::default()
            },
            ..DesktopHostConfig::default()
        })
        .expect("host");
        let started = Instant::now();
        let mut last = None;
        while started.elapsed() < Duration::from_secs(seconds) {
            let events = host.poll_events(false).expect("poll");
            let mut states: Vec<_> = events.pause_states.iter().collect();
            states.sort_by_key(|(name, _)| name.as_str());
            let line = format!("{states:?} mute={}", events.app_rule_mute);
            if last.as_ref() != Some(&line) {
                println!("{:7.2}s {line}", started.elapsed().as_secs_f32());
                last = Some(line);
            }
            host.wait_for_events(500);
        }
    }

    /// Manual check against a live compositor with a mock D-Bus service; see the task 18 report.
    #[test]
    #[ignore = "needs a Wayland compositor and the D-Bus extension (or a mock) on the session bus"]
    fn host_starts_and_polls_against_live_compositor() {
        let mut host = DesktopHost::new(DesktopHostConfig::default()).expect("host");
        println!("windows: {}", host.windows().len());
        for window in host.windows() {
            println!(
                "{:?} physical {:?}",
                window.monitor().device_name,
                window.local_rect()
            );
        }
        println!(
            "mode {:?}, {}",
            host.embed_target().mode,
            host.embed_target().snapshot
        );
        let started = std::time::Instant::now();
        host.wait_for_events(300);
        println!("waited {:?}", started.elapsed());
        let events = host.poll_events(true).expect("poll");
        println!(
            "quit {} diff_empty {} pause_states {:?} cursor {:?}",
            events.quit_requested,
            events.topology_diff.is_empty(),
            events.pause_states,
            events.cursor
        );
        println!("sampled cursor: {:?}", host.sample_cursor_now());
        assert!(!events.quit_requested);
    }
}
