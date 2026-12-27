//! Observe the real KWin session without polling or changing the user's KWin configuration.
//! The worker's own `wl_display` is a private server and cannot enumerate desktop windows.
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::signals::{AppIdentity, FocusedWindow, MonitorWindows, ShellState};
use zbus::blocking::{Connection, connection::Builder, fdo::DBusProxy};

const KWIN: &str = "org.kde.KWin";
const SCRIPTING: &str = "org.kde.kwin.Scripting";
type Snapshot = (Vec<(String, bool, bool)>, Option<(String, bool, bool, u32)>);

#[derive(Default)]
struct Latest {
    data: Mutex<(u64, Option<ShellState>)>,
    changed: AtomicBool,
}

impl Latest {
    fn update(&self, sequence: u64, (monitors, focus): Snapshot) {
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
            self.latest.update(n, snapshot);
        }
    }
}

pub(super) struct Watch {
    bus: Connection,
    plugin: String,
    latest: Arc<Latest>,
}

impl Watch {
    pub(super) fn start(focus: bool) -> Option<Self> {
        match Self::connect(focus) {
            Ok(watch) => Some(watch),
            Err(error) => {
                tracing::warn!(%error, "KWin window state unavailable; fullscreen and maximized pause inactive");
                None
            }
        }
    }

    fn connect(focus: bool) -> Result<Self, Box<dyn std::error::Error>> {
        let bus = Builder::session()?
            .method_timeout(Duration::from_secs(2))
            .build()?;
        let owner = DBusProxy::new(&bus)?
            .get_name_owner(KWIN.try_into()?)?
            .to_string();
        let latest = Arc::new(Latest::default());
        bus.object_server().at(
            "/Coverage",
            Receiver {
                owner,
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
            let watch = Self {
                bus,
                plugin,
                latest,
            };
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
            3,
            serde_json::from_str(
                r#"[[["DP-2",true,false],["DP-1",false,true]],["DP-1",false,true,123]]"#,
            )
            .unwrap(),
        );
        latest.update(2, (Vec::new(), None));
        let state = latest.data.lock().unwrap().1.clone().unwrap();
        assert!(state.monitors[0].fullscreen && state.monitors[1].maximized);
        assert_eq!(state.focus.unwrap().app, AppIdentity::Pid(123));
        latest.update(4, (Vec::new(), None));
        assert_eq!(latest.data.lock().unwrap().1, Some(ShellState::default()));
    }
}
