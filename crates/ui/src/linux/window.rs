//! Qt Quick runs outside the supervisor. Only the manager pipe carries UI commands.
use crate::i18n::tr_or;
use crate::instance::ActivateEvent;
use crate::protocol::{PreviewRegistry, UI_ENTRY_URL, is_trusted_ui_url, serve_ui_request};
use serde::Serialize;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, Once, OnceLock, PoisonError, RwLock};
use std::time::Duration;

/// Wayland `app_id` of the manager window. It matches the packaged desktop file and deliberately
/// differs from the wallpaper surfaces' id, so KWin can distinguish the manager.
pub const APP_ID: &str = "io.github.Bilazzzz.frustless_kde.Manager";

/// Protocol requests served at once; an uncached video thumbnail can take seconds.
const PROTOCOL_THREADS: usize = 6;

/// Accent color palette for the dark UI.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccentPalette {
    /// Primary dark-mode accent hex (e.g. `#60cdff`).
    pub base: String,
    /// Hover / pressed accent hex.
    pub hover: String,
    /// Subtle translucent background tint (`rgba(...)`).
    pub subtle: String,
    /// High-contrast foreground text color on filled accent buttons.
    pub text_on_accent: String,
}

static MAIN: OnceLock<std::thread::Thread> = OnceLock::new();
pub(crate) fn wake_main_loop() {
    if let Some(t) = MAIN.get() {
        t.unpark();
    }
}

pub fn wait_for_ui_messages_or_event(timeout_ms: u32, wake_event: Option<ActivateEvent>) -> bool {
    let signaled = || {
        wake_event
            .as_ref()
            .is_some_and(|f| f.swap(false, Ordering::AcqRel))
    };
    MAIN.get_or_init(std::thread::current);
    if signaled() {
        return true;
    }
    std::thread::park_timeout(Duration::from_millis(u64::from(timeout_ms)));
    signaled()
}

#[derive(Default)]
struct State {
    closed: AtomicBool,
    active: AtomicBool,
    minimized: AtomicBool,
    dialog: Mutex<Option<Sender<Option<PathBuf>>>>,
}
fn token() -> Option<String> {
    crate::instance::take_activation_token().or_else(frame_desktop_host::take_tray_activation_token)
}

pub struct UiWindow {
    host: frame_qt::Host,
    state: Arc<State>,
}
impl UiWindow {
    pub(crate) fn new(
        previews: PreviewRegistry,
        language: Arc<RwLock<String>>,
        receive: impl Fn(Value) + Send + 'static,
    ) -> Result<Self, String> {
        let state = Arc::new(State::default());
        let incoming = Arc::clone(&state);
        let end = Arc::clone(&state);
        let config = json!({
            "manager": true,
            "title": concat!("FRustless-KDE ",env!("CARGO_PKG_VERSION")),
            "storage": frame_scene::linux_paths::cache_home().map(|dir| dir.join("frustless-kde/ui-qt")),
        });
        let incoming_event = move |msg: Value, reply: &frame_qt::Sender| {
            if let (Some(id), Some(url)) = (msg["resource"].as_u64(), msg["url"].as_str()) {
                let code = language
                    .read()
                    .map_or_else(|_| "en".to_string(), |g| g.clone());
                let registry = previews.clone();
                let out = reply.clone();
                let url = url.to_owned();
                let _ = protocol_pool().send(Box::new(move || {
                    let Ok(request) = http::Request::get(&url).body(Vec::new()) else {
                        return out.answer(id, "", false, vec![]);
                    };
                    if !is_trusted_ui_url(&url) {
                        return out.answer(id, "", false, vec![]);
                    }
                    let r = serve_ui_request(&registry, &code, &request);
                    let mime = r
                        .headers()
                        .get(http::header::CONTENT_TYPE)
                        .and_then(|h| h.to_str().ok())
                        .unwrap_or("application/octet-stream")
                        .to_owned();
                    out.answer(
                        id,
                        &mime,
                        r.status().is_success(),
                        r.into_body().into_owned(),
                    );
                }));
                return;
            }
            if let Some(active) = msg["active"].as_bool() {
                incoming.active.store(active, Ordering::Release);
                incoming.minimized.store(
                    msg["minimized"].as_bool().unwrap_or(false),
                    Ordering::Release,
                );
            } else if msg.get("picked").is_some() {
                if let Some(tx) = incoming
                    .dialog
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                {
                    let _ = tx.send(
                        msg["picked"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .map(PathBuf::from),
                    );
                }
            } else if msg["drop"].is_array() || msg["origin"].as_str() == Some(UI_ENTRY_URL) {
                receive(msg);
            }
            wake_main_loop();
        };
        let host = frame_qt::Host::launch(
            None,
            token().as_deref(),
            config,
            incoming_event,
            move || {
                end.closed.store(true, Ordering::Release);
                end.dialog
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take();
                wake_main_loop();
            },
        )
        .map_err(|e| e.to_string())?;
        Ok(Self { host, state })
    }
    /// Qt Quick receives data, never source code.
    pub(crate) fn event(&self, name: &str, value: &impl Serialize) {
        let Ok(data) = serde_json::to_string(value) else {
            return;
        };
        let _ = self.host.send(json!({"event":name,"data":data}));
    }
    pub fn focus(&self) {
        let _ = self.host.send(json!({"focus":true,"token":token()}));
    }
    pub fn active_for_metrics(&self) -> bool {
        self.state.active.load(Ordering::Acquire) && !self.is_minimized()
    }
    pub fn is_minimized(&self) -> bool {
        self.state.minimized.load(Ordering::Acquire)
    }
    pub fn take_close_requested(&self) -> bool {
        self.state.closed.swap(false, Ordering::AcqRel)
    }
    fn pick(&self, title: &str, filters: Vec<String>) -> Option<PathBuf> {
        let (tx, rx) = mpsc::channel();
        *self.state.dialog.lock().ok()? = Some(tx);
        if self.state.closed.load(Ordering::Acquire) {
            return None;
        }
        self.host
            .send(json!({"dialog":title,"filters":filters}))
            .ok()?;
        rx.recv().ok().flatten()
    }
}

type Job = Box<dyn FnOnce() + Send>;

fn protocol_pool() -> &'static Sender<Job> {
    static POOL: OnceLock<Sender<Job>> = OnceLock::new();
    POOL.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<Job>();
        let receiver = Arc::new(Mutex::new(receiver));
        for _ in 0..PROTOCOL_THREADS {
            let receiver = Arc::clone(&receiver);
            let spawned = std::thread::Builder::new()
                .name("frame-protocol".into())
                .spawn(move || {
                    loop {
                        let job = receiver
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .recv();
                        let Ok(job) = job else {
                            break;
                        };
                        job();
                    }
                });
            if let Err(err) = spawned {
                tracing::warn!("could not start a protocol thread: {err}");
            }
        }
        sender
    })
}

fn filter(name: &str, patterns: &str) -> String {
    format!(
        "{} ({})",
        name.split(" (*").next().unwrap_or(name),
        patterns.replace(';', " ")
    )
}

pub fn pick_wallpaper_file_dialog(owner: Option<&UiWindow>, language: &str) -> Option<PathBuf> {
    let mut filters = Vec::new();
    for (key, fallback, patterns) in [
        (
            "dialog.filter.all",
            "All Supported Wallpapers",
            "*.mp4;*.mkv;*.webm;*.mov;*.avi;*.m4v;*.wmv;*.gif;*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.html;*.htm;*.pkg;*.json;*.zip;*.7z",
        ),
        (
            "dialog.filter.video",
            "Video & GIF (*.mp4, *.mkv, *.webm, *.gif)",
            "*.mp4;*.mkv;*.webm;*.mov;*.avi;*.m4v;*.wmv;*.gif",
        ),
        (
            "dialog.filter.images",
            "Images (*.png, *.jpg, *.webp)",
            "*.png;*.jpg;*.jpeg;*.webp;*.bmp",
        ),
        (
            "dialog.filter.scene",
            "Wallpaper Engine Scene (project.json, *.pkg)",
            "project.json;*.pkg;scene.json",
        ),
        (
            "dialog.filter.live2d",
            "Live2D Cubism Model (*.model3.json)",
            "*.model3.json",
        ),
        (
            "dialog.filter.archives",
            "Wallpaper & Live2D Archives (*.zip, *.7z)",
            "*.zip;*.7z",
        ),
    ] {
        filters.push(filter(tr_or(language, key, fallback), patterns));
    }
    owner?.pick(
        tr_or(language, "dialog.importFileTitle", "Import Wallpaper File"),
        filters,
    )
}

pub fn pick_music_file_dialog(owner: Option<&UiWindow>, language: &str) -> Option<PathBuf> {
    owner?.pick(
        tr_or(language, "dialog.musicTitle", "Choose Music"),
        vec![filter(
            tr_or(language, "dialog.filter.music", "Music"),
            "*.mp3;*.ogg;*.wav;*.flac",
        )],
    )
}
pub fn pick_folder_dialog(owner: Option<&UiWindow>, title: &str) -> Option<PathBuf> {
    owner?.pick(title, Vec::new())
}

/// Reads `org.freedesktop.appearance accent-color` from the settings portal, as 0-255 RGB.
fn portal_accent_color() -> Option<(f32, f32, f32)> {
    let connection = zbus::blocking::connection::Builder::session()
        .ok()?
        .method_timeout(Duration::from_secs(2))
        .build()
        .ok()?;
    let reply = connection
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            "ReadOne",
            &("org.freedesktop.appearance", "accent-color"),
        )
        .ok()?;
    let value: zbus::zvariant::OwnedValue = reply.body().deserialize().ok()?;
    let (r, g, b): (f64, f64, f64) = value.try_into().ok()?;
    accent_from_unit_rgb(r, g, b)
}

/// The portal uses values outside `0..=1` for "no accent colour".
fn accent_from_unit_rgb(r: f64, g: f64, b: f64) -> Option<(f32, f32, f32)> {
    let unit = 0.0..=1.0;
    (unit.contains(&r) && unit.contains(&g) && unit.contains(&b)).then_some((
        (r * 255.0) as f32,
        (g * 255.0) as f32,
        (b * 255.0) as f32,
    ))
}

static PORTAL_ACCENT: Mutex<Option<AccentPalette>> = Mutex::new(None);
static ACCENT_CHANGED: AtomicBool = AtomicBool::new(false);
static ACCENT_QUERY: Once = Once::new();

/// The dark-mode palette of the desktop accent colour, `#60cdff` until the portal has answered.
/// The portal is asked on its own thread, so this never blocks.
#[must_use]
pub fn read_accent_palette() -> AccentPalette {
    ACCENT_QUERY.call_once(|| {
        let spawned = std::thread::Builder::new()
            .name("frame-accent".into())
            .spawn(|| {
                let Some(palette) = portal_accent_color().and_then(palette_for) else {
                    return;
                };
                *PORTAL_ACCENT.lock().unwrap_or_else(PoisonError::into_inner) = Some(palette);
                ACCENT_CHANGED.store(true, Ordering::Release);
                wake_main_loop();
            });
        if let Err(err) = spawned {
            tracing::debug!("accent colour unavailable: {err}");
        }
    });
    PORTAL_ACCENT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
        .unwrap_or_else(|| AccentPalette {
            base: "#60cdff".to_string(),
            hover: "#7ad6ff".to_string(),
            subtle: "rgba(96, 205, 255, 0.14)".to_string(),
            text_on_accent: "#081018".to_string(),
        })
}

/// Returns `true` once after the portal's answer arrived.
pub(crate) fn take_accent_update() -> bool {
    ACCENT_CHANGED.swap(false, Ordering::AcqRel)
}

/// Skips muddy near-gray or near-black accents so the dark UI remains crisp.
fn palette_for((r, g, b): (f32, f32, f32)) -> Option<AccentPalette> {
    let max_c = r.max(g).max(b);
    let min_c = r.min(g).min(b);
    (max_c - min_c >= 24.0 && max_c >= 48.0).then(|| build_dark_mode_accent(r, g, b))
}

fn build_dark_mode_accent(r: f32, g: f32, b: f32) -> AccentPalette {
    let luma = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;
    let lift = if luma < 0.58 {
        ((0.64 - luma) / (1.0 - luma).max(0.05)).clamp(0.0, 0.55)
    } else {
        0.0
    };
    let lr = (r + (255.0 - r) * lift).round().clamp(0.0, 255.0) as u8;
    let lg = (g + (255.0 - g) * lift).round().clamp(0.0, 255.0) as u8;
    let lb = (b + (255.0 - b) * lift).round().clamp(0.0, 255.0) as u8;

    let lighten = |c: u8| {
        (f32::from(c) + (255.0 - f32::from(c)) * 0.14)
            .round()
            .min(255.0) as u8
    };
    let (hr, hg, hb) = (lighten(lr), lighten(lg), lighten(lb));

    let final_luma =
        (0.2126 * f32::from(lr) + 0.7152 * f32::from(lg) + 0.0722 * f32::from(lb)) / 255.0;
    let text_on_accent = if final_luma > 0.52 {
        "#0b0d10"
    } else {
        "#ffffff"
    };

    AccentPalette {
        base: format!("#{lr:02x}{lg:02x}{lb:02x}"),
        hover: format!("#{hr:02x}{hg:02x}{hb:02x}"),
        subtle: format!("rgba({lr}, {lg}, {lb}, 0.15)"),
        text_on_accent: text_on_accent.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_readable_dark_mode_accent_palette() {
        let p = build_dark_mode_accent(0.0, 120.0, 212.0);
        assert!(p.base.starts_with('#') && p.base.len() == 7);
        assert!(p.subtle.starts_with("rgba("));
        assert_eq!(accent_from_unit_rgb(1.0, 0.0, 0.0), Some((255.0, 0.0, 0.0)));
        assert_eq!(accent_from_unit_rgb(-1.0, -1.0, -1.0), None);
    }
}
