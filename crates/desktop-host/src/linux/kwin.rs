//! Observe windows through KWin signals without polling windows or editing KWin settings.
//! The worker's own `wl_display` is a private server and cannot enumerate desktop windows.
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::signals::{AppIdentity, FocusedWindow, MonitorWindows, ShellState};
use zbus::blocking::{Connection, connection::Builder, fdo::DBusProxy};

const KWIN: &str = "org.kde.KWin";
const SCRIPTING: &str = "org.kde.kwin.Scripting";
type Snapshot = (Vec<(String, bool, bool)>, Option<(String, bool, bool, u32)>);

#[derive(Default)]
struct Latest {
    data: Mutex<((u64, u64), Option<ShellState>)>,
    changed: AtomicBool,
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
                    // Check only our own registration. No window enumeration, frame-thread
                    // IPC or permanent loss of coverage after a KWin restart/script unload.
                    let interval = if script.is_some() { 4 } else { retry };
                    if rx.recv_timeout(Duration::from_secs(interval))
                        != Err(RecvTimeoutError::Timeout)
                    {
                        break;
                    }
                    if script.as_ref().is_some_and(Script::loaded) {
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
}

impl Script {
    fn loaded(&self) -> bool {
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
            .replace("@PLUGIN@", &serde_json::to_string(&plugin)?)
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
            file.write_all(js.as_bytes())?;
            let id: i32 = bus
                .call_method(
                    Some(KWIN),
                    "/Scripting",
                    Some(SCRIPTING),
                    "loadScript",
                    &(path.to_str().ok_or("invalid runtime directory")?, &plugin),
                )?
                .body()
                .deserialize()?;
            if id < 0 {
                return Err("KWin rejected window observer".into());
            }
            let watch = Self { bus, plugin };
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
