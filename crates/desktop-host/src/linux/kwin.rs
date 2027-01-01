//! KWin window signals with infrequent snapshots to recover missed changes.
//! The worker's own `wl_display` is a private server and cannot enumerate desktop windows.
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::signals::{AppIdentity, FocusedWindow, MonitorWindows, ShellState};
use zbus::blocking::{Connection, connection::Builder, fdo::DBusProxy};

const KWIN: &str = "org.kde.KWin";
const SCRIPTING: &str = "org.kde.kwin.Scripting";
type Snapshot = (Vec<(String, bool, bool)>, Option<(String, bool, bool, u32)>);

#[derive(Default)]
struct Latest {
    data: Mutex<((u64, u64), Option<ShellState>)>,
    changed: AtomicBool,
    pulse: Mutex<Option<(u64, Instant)>>,
}

impl Latest {
    fn update(&self, sequence: (u64, u64), (monitors, focus): Snapshot) {
        let mut current = self
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // zbus may schedule two method calls in reverse order.
        if sequence <= current.0 {
            return;
        }
        let state = ShellState {
            locked: false,
            monitors: monitors
                .into_iter()
                .map(|(connector, fullscreen, maximized)| MonitorWindows {
                    connector,
                    fullscreen,
                    maximized,
                })
                .collect(),
            focus: focus.map(|(connector, fullscreen, maximized, pid)| FocusedWindow {
                connector,
                fullscreen,
                maximized,
                covers: fullscreen,
                app: AppIdentity::Pid(pid),
            }),
        };
        *self
            .pulse
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some((sequence.0, Instant::now()));
        if current.1.as_ref() == Some(&state) {
            current.0 = sequence;
            return;
        }
        *current = (sequence, Some(state));
        self.changed.store(true, Ordering::Release);
    }
}

struct Receiver {
    owner: String,
    generation: u64,
    latest: Arc<Latest>,
}

#[zbus::interface(name = "io.github.Bilazzzz.FRUSTless.Coverage")]
impl Receiver {
    // KWin JS does not expose timers on all supported Plasma versions. Keep one
    // asynchronous request pending instead of polling from the render thread.
    // The JS continuation audits actual coverage even after a missed signal.
    async fn refresh(&self, #[zbus(header)] header: zbus::message::Header<'_>) -> bool {
        if header.sender().is_none_or(|s| s.as_str() != self.owner) {
            return false;
        }
        async_io::Timer::after(Duration::from_secs(10)).await;
        true
    }

    fn changed(
        &self,
        sequence: &str,
        payload: &str,
        #[zbus(header)] header: zbus::message::Header<'_>,
    ) {
        if header.sender().is_some_and(|s| s.as_str() == self.owner)
            && let Ok(n) = sequence.parse()
            && let Ok(snapshot) = serde_json::from_str(payload)
        {
            self.latest.update((self.generation, n), snapshot);
        }
    }
}

pub(super) struct Watch {
    latest: Arc<Latest>,
    stop: Sender<()>,
    thread: Option<JoinHandle<()>>,
}

impl Watch {
    pub(super) fn start(focus: bool) -> Option<Self> {
        let latest = Arc::new(Latest::default());
        // Keep the initial snapshot on the original startup path: starting with a
        // fullscreen window must not present a burst of frames before pausing.
        let mut script = Script::install(focus, 1, &latest);
        let shared = latest.clone();
        let (stop, rx) = channel();
        let thread = thread::Builder::new()
            .name("fr-kwin-watch".into())
            .spawn(move || {
                let mut generation = 1;
                let mut retry = 1;
                loop {
                    // Supervise outside of the render thread, including during pause.
                    let interval = if script.is_some() { 4 } else { retry };
                    if rx.recv_timeout(Duration::from_secs(interval))
                        != Err(RecvTimeoutError::Timeout)
                    {
                        break;
                    }
                    if script
                        .as_ref()
                        .is_some_and(|s| s.healthy(generation, &shared))
                    {
                        continue;
                    }
                    drop(script.take());
                    generation += 1;
                    script = Script::install(focus, generation, &shared);
                    if script.is_some() {
                        tracing::info!("KWin pause observer restored");
                        retry = 1;
                    } else {
                        retry = (retry * 2).min(30);
                    }
                }
            })
            .map_err(|e| tracing::warn!("Cannot supervise KWin pause observer: {e}"))
            .ok()?;
        Some(Self {
            latest,
            stop,
            thread: Some(thread),
        })
    }

    pub(super) fn state(&self) -> Option<ShellState> {
        self.latest
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .1
            .clone()
    }
    pub(super) fn pending(&self) -> bool {
        self.latest.changed.load(Ordering::Acquire)
    }
    pub(super) fn take_changed(&self) -> bool {
        self.latest.changed.swap(false, Ordering::AcqRel)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Script {
    bus: Connection,
    plugin: String,
    started: Instant,
}

impl Script {
    fn healthy(&self, generation: u64, latest: &Latest) -> bool {
        let pulse = *latest
            .pulse
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let last = pulse
            .filter(|(g, _)| *g == generation)
            .map_or(self.started, |(_, t)| t);
        let grace = if last == self.started { 3 } else { 26 };
        if last.elapsed() > Duration::from_secs(grace) {
            tracing::warn!(
                generation,
                "KWin pause observer stopped responding; replacing it"
            );
            return false;
        }

        self.bus
            .call_method(
                Some(KWIN),
                "/Scripting",
                Some(SCRIPTING),
                "isScriptLoaded",
                &self.plugin,
            )
            .and_then(|reply| reply.body().deserialize::<bool>())
            .unwrap_or(false)
    }

    fn install(focus: bool, generation: u64, latest: &Arc<Latest>) -> Option<Self> {
        Self::connect(focus, generation, latest)
            .map_err(|error| {
                tracing::warn!(%error, "KWin pause observer unavailable; will retry");
            })
            .ok()
    }

    fn connect(
        focus: bool,
        generation: u64,
        latest: &Arc<Latest>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let bus = Builder::session()?
            .method_timeout(Duration::from_secs(2))
            .build()?;
        let owner = DBusProxy::new(&bus)?
            .get_name_owner(KWIN.try_into()?)?
            .to_string();
        bus.object_server().at(
            "/Coverage",
            Receiver {
                owner,
                generation,
                latest: latest.clone(),
            },
        )?;
        let name = bus.unique_name().ok_or("missing session bus ID")?.as_str();
        let plugin = format!("frustless-kde-{}-{name}", std::process::id());
        let js = include_str!("kwin.js")
            .replace("@BUS@", &serde_json::to_string(name)?)
            .replace("@FOCUS@", if focus { "true" } else { "false" });
        // loadScript requires a path. Create a private file only for the synchronous
        // load + run, never use a wallpaper-provided path or put code in a package.
        let path =
            PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").ok_or("missing runtime directory")?)
                .join(format!("{plugin}.js"));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        let result = (|| -> Result<Self, Box<dyn std::error::Error>> {
            // KWin reads the script at run time. Write the final plugin name
            // before run so the orphan cleanup always targets this instance.
            // Some KWin versions allocate ScriptN using the number of scripts,
            // not a free number. After a script is removed, run() on that path
            // can silently address another live script. Never run an occupied
            // path. Hold only our unstarted registrations until we find a free
            // one. Their Drop unloads by unique name on success *and* error.
            let mut collisions = Vec::new();
            let (watch, id) = loop {
                let paths: String = bus
                    .call_method(
                        Some(KWIN),
                        "/Scripting",
                        Some("org.freedesktop.DBus.Introspectable"),
                        "Introspect",
                        &(),
                    )?
                    .body()
                    .deserialize()?;
                let registration = if collisions.is_empty() {
                    plugin.clone()
                } else {
                    format!("{plugin}-{}", collisions.len())
                };
                let id: i32 = bus
                    .call_method(
                        Some(KWIN),
                        "/Scripting",
                        Some(SCRIPTING),
                        "loadScript",
                        &(
                            path.to_str().ok_or("invalid runtime directory")?,
                            &registration,
                        ),
                    )?
                    .body()
                    .deserialize()?;
                if id < 0 {
                    return Err("KWin rejected window observer".into());
                }
                let watch = Self {
                    bus: bus.clone(),
                    plugin: registration,
                    started: Instant::now(),
                };
                if !paths.contains(&format!("name=\"Script{id}\"")) {
                    break (watch, id);
                }
                tracing::debug!(id, "KWin observer path already occupied");
                collisions.push(watch);
                if collisions.len() >= 16 {
                    return Err("Too many occupied KWin observer paths".into());
                }
            };
            file.write_all(
                js.replace("@PLUGIN@", &serde_json::to_string(&watch.plugin)?)
                    .as_bytes(),
            )?;
            watch.bus.call_method(
                Some(KWIN),
                format!("/Scripting/Script{id}").as_str(),
                Some("org.kde.kwin.Script"),
                "run",
                &(),
            )?;
            Ok(watch)
        })();
        let _ = fs::remove_file(path);
        result
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        let _ = self.bus.call_method(
            Some(KWIN),
            "/Scripting",
            Some(SCRIPTING),
            "unloadScript",
            &self.plugin,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn periodic_resync_does_not_wake_the_renderer_or_accept_late_events() {
        let latest = Latest::default();
        latest.update((1, 1), (vec![], None));
        assert!(latest.changed.swap(false, Ordering::AcqRel));
        latest.update((1, 3), (vec![], None));
        latest.update((1, 2), (vec![("DP-1".into(), true, true)], None));
        assert!(!latest.changed.load(Ordering::Acquire));
        assert_eq!(latest.data.lock().unwrap().0, (1, 3));
    }

    #[test]
    #[ignore = "requires a real Plasma session with KWin scripting"]
    fn live_coverage_resynchronizes_without_window_events() {
        let watch = Watch::start(false).unwrap();
        let sequence = || watch.latest.data.lock().unwrap().0;
        let pulse = || *watch.latest.pulse.lock().unwrap();
        std::thread::sleep(Duration::from_secs(1));
        let first = sequence();
        let started = pulse();
        eprintln!("initial {first:?} pulse={started:?}");
        assert_eq!(first.0, 1);
        assert!(started.is_some());
        std::thread::sleep(Duration::from_secs(12));
        assert!(pulse() > started);
        assert!(sequence().1 > first.1);
        assert_eq!(sequence().0, first.0);
    }

    #[test]
    #[ignore = "requires a real Plasma session with KWin scripting"]
    fn live_coverage_recovers_from_a_silent_registered_script() {
        let watch = Watch::start(false).unwrap();
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(watch.latest.data.lock().unwrap().0.0, 1);
        // Model a registered script that has stopped delivering snapshots.
        // Only this test watch is affected; do not unload the user's observer.
        let mut pulse = watch.latest.pulse.lock().unwrap();
        *pulse = Some((1, Instant::now() - Duration::from_secs(40)));
        drop(pulse);
        std::thread::sleep(Duration::from_secs(5));
        assert_eq!(watch.latest.data.lock().unwrap().0.0, 2);
    }

    #[test]
    fn a_late_event_cannot_resume_a_covered_desktop() {
        let latest = Latest::default();
        latest.update(
            (1, 3),
            serde_json::from_str(
                r#"[[["DP-2",true,false],["DP-1",false,true]],["DP-1",false,true,123]]"#,
            )
            .unwrap(),
        );
        latest.update((1, 2), (Vec::new(), None));
        let state = latest.data.lock().unwrap().1.clone().unwrap();
        assert!(state.monitors[0].fullscreen && state.monitors[1].maximized);
        assert_eq!(state.focus.unwrap().app, AppIdentity::Pid(123));
        // A newly installed script starts at one. An in-flight message
        // from the old connection must not replace its snapshot.
        latest.update((2, 1), (Vec::new(), None));
        latest.update((1, 7), (vec![("DP-2".into(), true, true)], None));
        assert_eq!(latest.data.lock().unwrap().1, Some(ShellState::default()));
    }
}
