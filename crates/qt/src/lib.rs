//! Private transport to the Qt Quick and WebEngine hosts. One child per window;
//! the tray, scene and video processes do not link any browser or UI toolkit.
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

struct Packet {
    header: Value,
    data: Vec<u8>,
}

#[derive(Clone)]
pub struct Sender(SyncSender<Packet>);
impl Sender {
    /// The supervisor must never block waiting for a hung compositor.
    pub fn send(&self, header: Value) -> io::Result<()> {
        self.0
            .try_send(Packet {
                header,
                data: vec![],
            })
            .map_err(|_| io::Error::other("Qt host disconnected or not responding"))
    }
    /// Send a protocol response on the thumbnail worker, without base64 or JSON copies.
    pub fn answer(&self, id: u64, mime: &str, ok: bool, data: Vec<u8>) {
        let header = json!({"resource":id,"mime":mime,"ok":ok,"size":data.len()});
        let _ = self.0.send(Packet { header, data });
    }
}

pub struct Host {
    child: Child,
    tx: Sender,
}
impl Host {
    /// Resolve only beside the executable, never via PATH or the project directory.
    pub fn launch(
        display: Option<&str>,
        token: Option<&str>,
        config: Value,
        mut receive: impl FnMut(Value, &Sender) + Send + 'static,
        closed: impl FnOnce() + Send + 'static,
    ) -> io::Result<Self> {
        let helper = if config["manager"].as_bool() == Some(true) {
            "frustless-kde-quick"
        } else {
            "frustless-kde-qt"
        };
        let mut exe = std::env::current_exe()?;
        if exe
            .parent()
            .and_then(|p| p.file_name())
            .is_some_and(|name| name == "deps")
        {
            exe.pop();
            exe.pop();
            exe.push(helper);
        } else {
            exe.set_file_name(helper);
        }
        let mut cmd = Command::new(&exe);
        // The Qt host must not inherit a remote debugger, a custom subprocess or
        // Chromium arguments that could disable isolation for Workshop content.
        for var in [
            "QTWEBENGINE_DISABLE_SANDBOX",
            "QTWEBENGINE_CHROMIUM_FLAGS",
            "QTWEBENGINE_REMOTE_DEBUGGING",
            "QTWEBENGINEPROCESS_PATH",
            "QTWEBENGINE_ALLOW_ELEVATED_GPU_PROCESS",
        ] {
            cmd.env_remove(var);
        }
        cmd.env("QT_QPA_PLATFORM", "wayland");
        if let Some(name) = display {
            cmd.env("WAYLAND_DISPLAY", name)
                .env_remove("WAYLAND_SOCKET");
        }
        if let Some(value) = token {
            cmd.env("XDG_ACTIVATION_TOKEN", value);
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|e| io::Error::other(format!("{}: {e}", exe.display())))?;
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let mut writer = child.stdin.take().unwrap();
        let (tx, rx) = mpsc::sync_channel::<Packet>(64);
        let host = Self {
            child,
            tx: Sender(tx),
        };
        let reply = host.tx.clone();
        thread::Builder::new()
            .name("qt-output".into())
            .spawn(move || {
                for packet in rx {
                    let mut header = packet.header.to_string().into_bytes();
                    header.push(b'\n');
                    if writer
                        .write_all(&header)
                        .and_then(|()| writer.write_all(&packet.data))
                        .is_err()
                    {
                        break;
                    }
                }
            })?;
        thread::Builder::new()
            .name("qt-events".into())
            .spawn(move || {
                loop {
                    let mut line = Vec::new();
                    if reader
                        .by_ref()
                        .take(128 * 1024 * 1024)
                        .read_until(b'\n', &mut line)
                        .is_err()
                        || line.last() != Some(&b'\n')
                    {
                        break;
                    }
                    if let Ok(event) = serde_json::from_slice(&line) {
                        receive(event, &reply);
                    }
                }
                closed();
            })?;
        host.tx.send(json!({"init":config}))?;
        Ok(host)
    }
    pub fn send(&self, header: Value) -> io::Result<()> {
        self.tx.send(header)
    }
    pub fn evaluate_script(&self, js: &str) -> io::Result<()> {
        self.send(json!({"eval":js}))
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.send(json!({"exit":true}));
        let deadline = Instant::now() + Duration::from_millis(450);
        while Instant::now() < deadline {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
