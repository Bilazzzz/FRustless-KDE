//! One Qt WebEngine web view in its own Qt Wayland window: the Linux [`WebWallpaperView`].

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::path::PathBuf;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::server::{AssetServer, random_token};
use super::store::{self, Store};
use super::{pump_events_for, require_isolated_audio};
use crate::error::{Result, WebError};
use crate::host::{WebIpcMessage, WebWallpaperConfig};
use crate::shim::{
    MediaPlaybackState, MediaPropertiesEvent, MediaThumbnailEvent, MediaTimelineEvent,
    build_apply_general_properties_js, build_apply_user_properties_js, build_audio_dispatch_js,
    build_directory_files_js, build_media_properties_js, build_media_thumbnail_js,
    build_preload_shim_js_with_options, build_resolve_random_file_js, build_set_paused_js,
    project_properties_to_js_map,
};
use raw_window_handle::HasWindowHandle;
use serde_json::Value;

/// Runs before the shim: reports the `devicePixelRatio` the shim is about to capture, keeps the
/// unpaced `requestAnimationFrame`, and pauses media that starts while the host has paused.
const HOST_PRELOAD_JS: &str = r#"
(function() {
  if (window.__frameNativeRaf) return;
  var nativeRaf = window.requestAnimationFrame.bind(window);
  window.__frameNativeRaf = nativeRaf;
  window.ipc.postMessage(JSON.stringify({ type: "frameHost", dpr: window.devicePixelRatio }));
  window.__frameReportPresented = function() {
    nativeRaf(function() {
      nativeRaf(function() {
        window.ipc.postMessage(JSON.stringify({ type: "frameHost", presented: true }));
      });
    });
  };
  document.addEventListener("play", function(e) {
    if (window.__frameHostPaused && e.target && e.target.pause) {
      e.target.dataset.__frameWasPlaying = "1";
      e.target.pause();
    }
  }, true);
})();
"#;

/// Asks the page to report once it has drawn a frame.
const PRESENTED_PROBE_JS: &str =
    "window.__frameReportPresented && window.__frameReportPresented();";

/// Largest IPC message accepted: a whole `localStorage`, JSON-escaped.
const MAX_MESSAGE_BYTES: usize = 32 * 1024 * 1024;

/// What the page reports about itself.
#[derive(Debug, Default)]
struct PageState {
    /// Native `devicePixelRatio` of the current document, times 1000; 0 until reported.
    dpr_milli: AtomicU32,
    presented: AtomicBool,
    closed: AtomicBool,
}

impl PageState {
    /// Consumes a `frameHost` message; returns `false` for anything else.
    fn record(&self, body: &str) -> bool {
        let Ok(val) = serde_json::from_str::<Value>(body) else {
            return false;
        };
        if val.get("type").and_then(Value::as_str) != Some("frameHost") {
            return false;
        }
        if let Some(dpr) = val.get("dpr").and_then(Value::as_f64) {
            let milli = (dpr.clamp(0.1, 16.0) * 1000.0).round() as u32;
            self.dpr_milli.store(milli, Ordering::Release);
        }
        if val.get("presented").and_then(Value::as_bool) == Some(true) {
            self.presented.store(true, Ordering::Release);
        }
        true
    }
}

/// The script that pauses or resumes a page, including `<audio>` elements.
fn pause_js(paused: bool) -> String {
    let audio = if paused {
        r#"if (!a.paused) { a.dataset.__frameWasPlaying = "1"; a.pause(); }"#
    } else {
        r#"if (a.dataset.__frameWasPlaying === "1") { delete a.dataset.__frameWasPlaying; a.play().catch(function() {}); }"#
    };
    format!(
        "window.__frameHostPaused = {paused}; {} document.querySelectorAll(\"audio\").forEach(function(a) {{ {audio} }});",
        build_set_paused_js(paused)
    )
}

/// Limits `js` to documents of `origin`, so host data never reaches a page navigated elsewhere.
fn only_on_origin(origin: &str, js: &str) -> String {
    format!("if (window.location.origin === \"{origin}\") {{\n{js}\n}}")
}

/// Pauses or resumes `<video>` and `<audio>` of a page without the shim; carries no host data.
fn remote_media_js(paused: bool) -> String {
    let action = if paused {
        r#"if (!m.paused) { m.dataset.frameResume = "1"; m.pause(); }"#
    } else {
        r#"if (m.dataset.frameResume) { delete m.dataset.frameResume; m.play().catch(function() {}); }"#
    };
    format!("document.querySelectorAll(\"video,audio\").forEach(function(m) {{ {action} }});")
}

/// The monitor a Linux web wallpaper window is placed on.
#[derive(Debug, Clone)]
pub struct LinuxMonitorTarget {
    /// Connector name (for example `DP-1`); Plasma identifies the output by window title.
    pub connector: String,
    /// Private Wayland socket for a nested wallpaper compositor.
    pub private_display: Option<String>,
    /// Allow pointer input on the exposed Plasma wallpaper.
    pub interactive: bool,
    /// Lets the wallpaper navigate itself to an `https://` website
    /// (`AppSettings::allow_web_redirects`). The remote page gets no IPC, host data or assets.
    pub allow_web_redirects: bool,
}

/// Converts physical pixels to logical window units for a monitor scale factor.
fn logical_extent(physical: u32, dpi_scale: f32) -> i32 {
    ((physical as f32 / dpi_scale.max(0.5)).round() as i32).max(1)
}

/// Maps a monitor-local physical coordinate to what the shim expects: it divides by the
/// `devicePixelRatio` the document started with, which differs from the physical scale under
/// fractional scaling and after a scale change.
fn shim_coordinate(physical: i32, physical_extent: u32, css_extent: i32, page_dpr: f64) -> i32 {
    let fraction = f64::from(physical) / f64::from(physical_extent.max(1));
    (fraction * f64::from(css_extent) * page_dpr).round() as i32
}

/// Authenticate messages with a top-level-only secret. Our scripts get
/// a private `__frameIpc` in place of `window.ipc`. `shim_js` must not contain `window.ipc` in
/// its data (see [`hide_ipc_name`]).
fn guarded_preload(secret: &str, shim_js: &str) -> String {
    let scripts = format!("{}{HOST_PRELOAD_JS}{shim_js}", store::PRELOAD_JS)
        .replace("window.ipc", "__frameIpc");
    format!(
        r#"const __frameIpc = (function() {{
  const post = __framePost;
  return {{ postMessage: function(body) {{ post("{secret}" + body); }} }};
}})();
{scripts}"#
    )
}

/// Apply only the requested overrides. The root's box can be shorter than the
/// viewport (e.g. fixed-position canvas), so mirror about the viewport centre.
fn display_style_js(filter: Option<&str>, transform: Option<&str>) -> String {
    if filter.is_none() && transform.is_none() {
        return String::new();
    }
    format!(
        r#"
(function(filter, transform) {{
  const apply = function() {{
    if (!document.documentElement) return;
    const style = document.documentElement.style;
    if (filter) style.filter = filter;
    if (transform) {{
      style.transformOrigin = '50vw 50vh';
      // Keep author transforms on Chromium versions with individual scale.
      const scale = {{'scaleX(-1)': '-1 1', 'scaleY(-1)': '1 -1', 'scale(-1, -1)': '-1 -1'}}[transform];
      if (scale && 'scale' in style) style.scale = scale;
      else style.transform = transform;
    }}
  }};
  apply();
  document.addEventListener("DOMContentLoaded", apply, {{ once: true }});
}})({}, {});
"#,
        Value::from(filter),
        Value::from(transform)
    )
}

/// Spells `window.ipc` inside JSON data so that [`guarded_preload`] leaves it alone.
fn hide_ipc_name(json: &str) -> String {
    json.replace("window.ipc", "window\\u002eipc")
}

/// Parses one `window.ipc.postMessage` body from the shim.
fn parse_ipc_message(body: &str) -> Vec<WebIpcMessage> {
    let Ok(val) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let text = |key: &str| {
        val.get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    match val.get("type").and_then(Value::as_str) {
        Some("domReady") => {
            let cross_origin = val
                .get("hasCrossOriginIframe")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let mut out = Vec::new();
            if cross_origin {
                out.push(WebIpcMessage::CrossOriginIframe);
            }
            out.push(WebIpcMessage::DomReady);
            out
        }
        Some("crossOriginIframe") => vec![WebIpcMessage::CrossOriginIframe],
        Some("listenerRegistered") => {
            vec![WebIpcMessage::ListenerRegistered { kind: text("kind") }]
        }
        Some("requestRandomFile") => vec![WebIpcMessage::RequestRandomFile {
            id: val.get("id").and_then(Value::as_u64).unwrap_or(0),
            property_name: text("propertyName"),
        }],
        _ => Vec::new(),
    }
}

/// Returns the message our own script sent, if `raw` carries the view's `secret`.
fn authentic_body<'a>(raw: &'a str, secret: &str) -> Option<&'a str> {
    if raw.len() > MAX_MESSAGE_BYTES {
        return None;
    }
    raw.strip_prefix(secret)
}

/// Consumes a `frameStorage` message; returns `false` for anything else.
fn save_storage(store: Option<&Store>, body: &str) -> bool {
    // Cheap test first: every other message is parsed by `parse_ipc_message`.
    if !body.starts_with(r#"{"type":"frameStorage""#) {
        return false;
    }
    let ops = serde_json::from_str::<Value>(body).ok();
    if let Some(store) = store
        && let Some(ops) = ops.as_ref().and_then(|v| v.get("ops")?.as_array())
        && let Err(err) = store.apply(ops)
    {
        tracing::warn!(error = %err, "cannot save the wallpaper's localStorage");
        eprintln!("Warning: cannot save the web wallpaper's localStorage: {err}");
    }
    true
}

/// Returns whether the top-level page may navigate to `uri`: the wallpaper's own `origin` (which
/// ends in `/`), and any `https://` website when the user allows redirects.
fn navigation_allowed(uri: &str, origin: &str, allow_redirects: bool) -> bool {
    uri.starts_with(origin)
        || uri == "about:blank"
        || (allow_redirects && uri.starts_with("https://"))
}

/// Hosted Qt WebEngine view rendering a Wallpaper Engine HTML/JS wallpaper on one monitor.
pub struct WebWallpaperView {
    webview: frame_qt::Host,
    _assets: Arc<AssetServer>,
    native_pointer_input: bool,
    pointer: Arc<AtomicBool>,
    #[cfg(test)]
    answers: std::sync::mpsc::Receiver<String>,
    /// Physical size of the monitor, the space cursor positions are in.
    width: Cell<u32>,
    height: Cell<u32>,
    dpi_scale: f32,
    paused: bool,
    muted: bool,
    wants_audio: bool,
    wants_media: bool,
    needs_media_resync: bool,
    ipc_inbox: Arc<Mutex<Vec<WebIpcMessage>>>,
    directory_bindings: BTreeMap<String, PathBuf>,
    random_counter: usize,
    page: Arc<PageState>,
    /// Properties applied after creation, sent again when the page reloads.
    user_properties: RefCell<BTreeMap<String, Value>>,
    general_properties: RefCell<Option<(u32, String)>>,
}

// Only an unmodified, stateless clock with no custom filters. Never select a
// fast path from an untrusted project's title, workshop ID or supplied digest.
fn digital_clock(config: &WebWallpaperConfig) -> bool {
    if config.devtools
        || config.css_filter.is_some()
        || config.css_transform.is_some()
        || config.preset_dir.is_some()
        || config.entry_file != "index.html"
        || config.render_scale_percent != 100
        || std::env::var_os("FRUSTLESS_FORCE_WEBENGINE").is_some()
    {
        return false;
    }
    let files = [
        (
            "index.html",
            "a9c354070917b0a9160342ea785563fb5cd843688798cbda7f113f85aad6cf21",
        ),
        (
            "style.css",
            "d2d3c2f5b4ce80a9ad3c511fdc2eff263a43d31168836e81ec742fd08c01a51f",
        ),
        (
            "script.js",
            "d9181fce60c7abe7058f9f229ca4c946d1c93bf6685e4dcf90b0e3c1f5b6f257",
        ),
    ];
    matches_template(&config.root_dir, &files)
}

fn matches_template(root: &std::path::Path, files: &[(&str, &str)]) -> bool {
    use sha2::{Digest, Sha256};
    files.iter().all(|(name, expected)| {
        let file = root.join(name);
        !file.is_symlink()
            && file.is_file()
            && frame_scene::read_file(&file, 1024).is_ok_and(|data| {
                const HEX: &[u8; 16] = b"0123456789abcdef";
                Sha256::digest(data)
                    .iter()
                    .flat_map(|&b| [HEX[usize::from(b >> 4)], HEX[usize::from(b & 15)]])
                    .eq(expected.bytes())
            })
    })
}

impl WebWallpaperView {
    /// Always fails on Linux: a Wayland surface cannot parent the web view. Use
    /// [`Self::build_for_monitor`].
    pub fn build_for_window<W: HasWindowHandle>(
        parent_window: &W,
        config: WebWallpaperConfig,
    ) -> Result<Self> {
        let _ = (parent_window, config);
        Err(WebError::Unsupported(
            "embedding a web view in another window on Linux",
        ))
    }

    /// Creates the wallpaper window for `target` and loads the wallpaper in it.
    pub fn build_for_monitor(
        target: &LinuxMonitorTarget,
        config: WebWallpaperConfig,
    ) -> Result<Self> {
        let entry_disk = config.root_dir.join(&config.entry_file);
        if !entry_disk.is_file() {
            return Err(WebError::EntryNotFound(entry_disk));
        }
        require_isolated_audio()?;
        let user_props = config
            .project
            .as_ref()
            .map(project_properties_to_js_map)
            .unwrap_or_default();
        let user_json = serde_json::to_string(&Value::Object(user_props))
            .map_err(|e| WebError::Serialization(e.to_string()))?;
        let general_json = serde_json::to_string(&serde_json::json!({
            "fps": config.target_fps,
            "language": config.language,
            "__frameMuted": config.muted,
        }))
        .map_err(|e| WebError::Serialization(e.to_string()))?;
        let mut shim_js = build_preload_shim_js_with_options(
            &hide_ipc_name(&user_json),
            &general_json,
            f32::from(config.render_scale_percent.clamp(50, 100)) / 100.0,
            !config.high_perf_gpu,
        );
        shim_js.push_str(&display_style_js(
            config.css_filter.as_deref(),
            config.css_transform.as_deref(),
        ));

        let assets = if let (Some(dir), Some(project)) = (&config.preset_dir, &config.project) {
            let images = project
                .general
                .properties
                .values()
                .filter(|p| p.property_type.eq_ignore_ascii_case("file"))
                .filter_map(|p| p.value.as_str());
            AssetServer::with_images(&config.root_dir, dir, images)?
        } else {
            AssetServer::shared(&config.root_dir)?
        };
        let dpi_scale = config.dpi_scale.max(0.5);
        let origin = assets.origin();
        let secret = random_token()
            .map_err(|e| WebError::WebView(format!("cannot read random bytes: {e}")))?;
        let preload_js = only_on_origin(
            origin.trim_end_matches('/'),
            &guarded_preload(&secret, &shim_js),
        );
        let page: Arc<PageState> = Arc::default();
        let page_sink = Arc::clone(&page);
        let on_close = Arc::clone(&page);
        let ipc_origin = origin.clone();
        let store = assets.store().cloned();

        let ipc_inbox: Arc<Mutex<Vec<WebIpcMessage>>> = Arc::default();
        let ipc_sink = Arc::clone(&ipc_inbox);
        let native_pointer_input = target.private_display.is_some() && target.interactive;
        let pointer = Arc::new(AtomicBool::new(false));
        let entered = Arc::clone(&pointer);
        #[cfg(test)]
        let (answer_tx, answers) = std::sync::mpsc::channel();
        let target_redirects = target.allow_web_redirects;
        let clock = digital_clock(&config);
        let initial = serde_json::json!({
            "clockFps": if clock {config.target_fps.max(1)} else {0},
            "url":assets.entry_url(&config.entry_file),"origin":origin,"preload":preload_js,
            "title":format!("frustless-kde-wallpaper@{}",target.connector),"interactive":native_pointer_input,
            "width": logical_extent(config.width,dpi_scale), "height":logical_extent(config.height,dpi_scale),
            "muted":config.muted, "redirects":target.allow_web_redirects,"devtools":config.devtools
        });
        let incoming = move |req: Value, _: &frame_qt::Sender| {
            #[cfg(test)]
            if let Some(value) = req["answer"].as_str() {
                let _ = answer_tx.send(value.to_string());
                return;
            }
            if clock && req["clockPresented"] == true {
                page_sink.presented.store(true, Ordering::Release);
                tracing::info!("presented native Qt digital clock");
                return;
            }
            if let Some(inside) = req["pointer"].as_bool() {
                entered.store(inside, Ordering::Release);
                return;
            }
            if req["remote"]
                .as_str()
                .is_some_and(|url| navigation_allowed(url, &ipc_origin, target_redirects))
            {
                page_sink.presented.store(true, Ordering::Release);
                return;
            }
            if req["origin"].as_str() != Some(ipc_origin.as_str()) {
                return;
            }
            let Some(body) = req["ipc"]
                .as_str()
                .and_then(|raw| authentic_body(raw, &secret))
            else {
                return;
            };
            if page_sink.record(body) || save_storage(store.as_ref(), body) {
                return;
            }
            if let Ok(mut guard) = ipc_sink.lock() {
                guard.extend(parse_ipc_message(body));
            }
        };
        let webview = frame_qt::Host::launch(
            target.private_display.as_deref(),
            None,
            initial,
            incoming,
            move || on_close.closed.store(true, Ordering::Release),
        )
        .map_err(|e| WebError::WebView(e.to_string()))?;

        tracing::info!(
            origin = %assets.origin(), folder = %assets.id(),
            entry = %config.entry_file,
            connector = %target.connector,
            width = config.width,
            height = config.height,
            clock, "initialized Qt web wallpaper"
        );

        Ok(Self {
            webview,
            #[cfg(test)]
            answers,
            _assets: assets,

            native_pointer_input,
            pointer,
            width: Cell::new(config.width.max(1)),
            height: Cell::new(config.height.max(1)),
            dpi_scale,
            paused: false,
            muted: config.muted,
            wants_audio: false,
            wants_media: false,
            needs_media_resync: false,
            ipc_inbox,
            directory_bindings: BTreeMap::new(),
            random_counter: 0,
            page,
            user_properties: RefCell::default(),
            general_properties: RefCell::default(),
        })
    }

    /// Resizes the window to the monitor's physical size (at the current DPI scale).
    pub fn resize(&self, width: u32, height: u32) -> Result<()> {
        self.width.set(width.max(1));
        self.height.set(height.max(1));
        let size = serde_json::json!({
            "width": logical_extent(width, self.dpi_scale),
            "height": logical_extent(height, self.dpi_scale),
        });
        self.webview
            .send(size)
            .map_err(|e| WebError::WebView(e.to_string()))
    }

    /// Updates the monitor DPI scale factor after a display scaling change.
    pub fn set_dpi_scale(&mut self, dpi_scale: f32) {
        self.dpi_scale = dpi_scale.max(0.5);
    }

    /// Pauses or resumes the wallpaper through the shim (`setPaused`, `requestAnimationFrame`,
    /// timers, media and CSS animations); the last frame stays on screen.
    pub fn set_paused(&mut self, paused: bool) -> Result<()> {
        if self.paused == paused {
            return Ok(());
        }
        // Carries no host data, so it may also reach a redirected page to pause its audio.
        if paused {
            self.run_script(&pause_js(true))?;
            self.run_script(&remote_media_js(true))?;
        }
        self.webview
            .send(serde_json::json!({"paused":paused}))
            .map_err(|e| WebError::WebView(e.to_string()))?;
        if !paused {
            self.run_script(&pause_js(false))?;
            self.run_script(&remote_media_js(false))?;
        }
        self.paused = paused;
        if !paused {
            self.needs_media_resync = true;
        }
        Ok(())
    }

    /// Returns whether this web wallpaper is currently paused.
    #[must_use]
    pub const fn is_paused(&self) -> bool {
        self.paused
    }

    /// Returns `true` if the web page called `window.wallpaperRegisterAudioListener`.
    #[must_use]
    pub const fn wants_audio(&self) -> bool {
        self.wants_audio
    }

    /// Returns `true` if the web page called any `window.wallpaperRegisterMedia*Listener`.
    #[must_use]
    pub const fn wants_media(&self) -> bool {
        self.wants_media
    }

    /// Returns `true` once after `DomReady`, late media listener registration, or unpausing.
    pub const fn take_media_resync_needed(&mut self) -> bool {
        let flag = self.needs_media_resync;
        self.needs_media_resync = false;
        flag
    }

    /// Mutes or unmutes the whole view (Qt audio mute) and the page's media.
    pub fn set_muted(&mut self, muted: bool) {
        if self.muted == muted {
            return;
        }
        self.muted = muted;
        let _ = self.webview.send(serde_json::json!({"muted":muted}));
        let _ = self.eval(&format!(
            "window.__frameBridge && window.__frameBridge.setMuted({muted});"
        ));
    }

    /// Binds a local folder to a `directory` user property (`ondemand` / `fetchall`).
    pub fn bind_directory_property(&mut self, property_name: impl Into<String>, dir: PathBuf) {
        self.directory_bindings.insert(property_name.into(), dir);
    }

    /// Drains queued IPC messages (answering `requestRandomFile`) and returns them.
    pub fn pump_ipc(&mut self) -> Vec<WebIpcMessage> {
        pump_events_for(Duration::ZERO);
        let messages = {
            let Ok(mut guard) = self.ipc_inbox.lock() else {
                return Vec::new();
            };
            std::mem::take(&mut *guard)
        };
        for msg in &messages {
            match msg {
                WebIpcMessage::DomReady => {
                    self.needs_media_resync = true;
                    self.restore_state();
                }
                WebIpcMessage::CrossOriginIframe => {}
                WebIpcMessage::ListenerRegistered { kind } => match kind.as_str() {
                    "audio" => self.wants_audio = true,
                    "media" => {
                        self.wants_media = true;
                        self.needs_media_resync = true;
                    }
                    _ => {}
                },
                WebIpcMessage::RequestRandomFile { id, property_name } => {
                    let picked = self.pick_random_file(property_name).unwrap_or_default();
                    if let Ok(js) = build_resolve_random_file_js(*id, property_name, &picked) {
                        let _ = self.eval(&js);
                    }
                }
            }
        }
        messages
    }

    /// A terminated host cannot reattach its surface. Do not report a running
    /// wallpaper or keep audio capture alive when its window no longer exists.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.page.closed.load(Ordering::Acquire)
    }

    /// Returns `true` once a page has loaded and drawn a frame (never while hidden).
    #[must_use]
    pub fn is_presented(&self) -> bool {
        self.page.presented.load(Ordering::Acquire)
    }

    /// Sends what a new document (first load, reload or crashed web process) does not know.
    fn restore_state(&self) {
        let result = (|| {
            let props = self.user_properties.borrow();
            if !props.is_empty() {
                self.eval(&build_apply_user_properties_js(&props)?)?;
            }
            if let Some((fps, language)) = self.general_properties.borrow().as_ref() {
                self.eval(&build_apply_general_properties_js(*fps, language)?)?;
            }
            self.eval(&format!(
                "window.__frameBridge && window.__frameBridge.setMuted({});",
                self.muted
            ))?;
            self.eval(PRESENTED_PROBE_JS)?;
            if self.paused {
                self.run_script(&pause_js(true))?;
                self.run_script(&remote_media_js(true))?;
            }
            Ok::<(), WebError>(())
        })();
        if let Err(err) = result {
            tracing::warn!(error = %err, "could not restore the wallpaper state");
        }
    }

    fn pick_random_file(&mut self, property_name: &str) -> Option<String> {
        let dir = self.directory_bindings.get(property_name)?;
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .ok()?
            .filter_map(|e| e.ok().map(|entry| entry.path()))
            .filter(|p| p.is_file())
            .collect();
        files.sort();
        if files.is_empty() {
            return None;
        }
        let idx = self.random_counter % files.len();
        self.random_counter = self.random_counter.wrapping_add(1);
        Some(files[idx].to_string_lossy().into_owned())
    }

    /// Runs `js` if the page is still the wallpaper's own.
    fn eval(&self, js: &str) -> Result<()> {
        let origin = self._assets.origin();
        self.run_script(&only_on_origin(origin.trim_end_matches('/'), js))
    }

    fn run_script(&self, js: &str) -> Result<()> {
        self.webview
            .evaluate_script(js)
            .map_err(|e| WebError::WebView(e.to_string()))
    }

    /// Sends updated user properties to `applyUserProperties`.
    pub fn apply_user_properties(&self, props: &BTreeMap<String, Value>) -> Result<()> {
        self.user_properties
            .borrow_mut()
            .extend(props.iter().map(|(k, v)| (k.clone(), v.clone())));
        self.eval(&build_apply_user_properties_js(props)?)
    }

    /// Sends general settings (`fps`, `language`) to `applyGeneralProperties`.
    pub fn apply_general_properties(&self, fps: u32, language: &str) -> Result<()> {
        *self.general_properties.borrow_mut() = Some((fps, language.to_string()));
        self.eval(&build_apply_general_properties_js(fps, language)?)
    }

    /// Pushes a 128-element stereo audio spectrum to registered listeners.
    pub fn push_audio_spectrum(&self, samples: &[f32; 128]) -> Result<()> {
        self.eval(&build_audio_dispatch_js(samples))
    }

    /// Notifies `wallpaperRegisterMediaStatusListener`.
    pub fn push_media_status(&self, enabled: bool) -> Result<()> {
        self.eval(&format!(
            "window.__frameBridge && window.__frameBridge.dispatchMediaStatus({enabled});"
        ))
    }

    /// Notifies `wallpaperRegisterMediaPropertiesListener`.
    pub fn push_media_properties(&self, ev: &MediaPropertiesEvent) -> Result<()> {
        self.eval(&build_media_properties_js(ev)?)
    }

    /// Notifies `wallpaperRegisterMediaPlaybackListener`.
    pub fn push_media_playback(&self, state: MediaPlaybackState) -> Result<()> {
        self.eval(&format!(
            "window.__frameBridge && window.__frameBridge.dispatchMediaPlayback({});",
            state as u8
        ))
    }

    /// Notifies `wallpaperRegisterMediaTimelineListener`.
    pub fn push_media_timeline(&self, ev: MediaTimelineEvent) -> Result<()> {
        let finite = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
        let (pos, dur) = (finite(ev.position), finite(ev.duration));
        self.eval(&format!(
            "window.__frameBridge && window.__frameBridge.dispatchMediaTimeline({pos:.3}, {dur:.3});"
        ))
    }

    /// Notifies `wallpaperRegisterMediaThumbnailListener`.
    pub fn push_media_thumbnail(&self, ev: &MediaThumbnailEvent) -> Result<()> {
        self.eval(&build_media_thumbnail_js(ev)?)
    }

    /// Notifies `userDirectoryFilesAddedOrChanged` or `userDirectoryFilesRemoved`.
    pub fn notify_directory_files(
        &self,
        property_name: &str,
        files: &[String],
        removed: bool,
    ) -> Result<()> {
        self.eval(&build_directory_files_js(property_name, files, removed)?)
    }

    /// Forwards a monitor-local mouse move (physical pixels) as synthetic DOM events.
    pub fn forward_mouse_move(&self, local_x: i32, local_y: i32) -> Result<()> {
        self.forward_mouse_move_with_buttons(local_x, local_y, 0)
    }

    /// Forwards a mouse move with button state (`1` = primary button held).
    pub fn forward_mouse_move_with_buttons(
        &self,
        local_x: i32,
        local_y: i32,
        buttons: u8,
    ) -> Result<()> {
        if self.native_pointer_input && self.native_pointer_owns_motion() {
            return Ok(());
        }
        let (x, y) = self.shim_position(local_x, local_y);
        self.eval(&format!(
            "window.__frameBridge && window.__frameBridge.dispatchMouseMove({x}, {y}, {buttons});"
        ))
    }

    /// Forwards a primary button press or release (plus `click` on release).
    pub fn forward_mouse_button(&self, local_x: i32, local_y: i32, is_down: bool) -> Result<()> {
        if self.native_pointer_input {
            return Ok(());
        }
        let (x, y) = self.shim_position(local_x, local_y);
        self.eval(&format!(
            "window.__frameBridge && window.__frameBridge.dispatchMouseButton({x}, {y}, {is_down});"
        ))
    }

    fn native_pointer_owns_motion(&self) -> bool {
        self.pointer.load(Ordering::Acquire)
    }

    fn shim_position(&self, local_x: i32, local_y: i32) -> (i32, i32) {
        let dpr = match self.page.dpr_milli.load(Ordering::Acquire) {
            0 => f64::from(self.dpi_scale),
            milli => f64::from(milli) / 1000.0,
        };
        let axis = |x, size| shim_coordinate(x, size, logical_extent(size, self.dpi_scale), dpr);
        (
            axis(local_x, self.width.get()),
            axis(local_y, self.height.get()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_requires_every_regular_template_file_unchanged() {
        use std::fs;
        use std::os::unix::fs::symlink;
        let root = std::env::temp_dir().join(format!("frustless-clock-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let hash = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let files = [("page", hash), ("style", hash), ("code", hash)];
        fs::write(root.join("page"), b"").unwrap();
        fs::write(root.join("style"), b"").unwrap();
        assert!(!matches_template(&root, &files));
        let code = root.join("code");
        fs::write(&code, b"").unwrap();
        assert!(matches_template(&root, &files));
        fs::write(&code, b" ").unwrap();
        assert!(!matches_template(&root, &files));
        fs::remove_file(&code).unwrap();
        symlink(root.join("page"), code).unwrap();
        assert!(!matches_template(&root, &files));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_messages_with_the_secret_count() {
        assert_eq!(authentic_body("abc{}", "abc"), Some("{}"));
        assert_eq!(authentic_body("{}", "abc"), None);
        let shim = build_preload_shim_js_with_options(
            &hide_ipc_name(r#"{"p":{"value":"window.ipc"}}"#),
            "{}",
            1.0,
            true,
        );
        let preload = guarded_preload("abc", &shim);
        // Only the captured handler posts, and the property text is left as it was.
        assert_eq!(preload.matches("window.ipc").count(), 0);
        assert!(preload.contains(r"window\u002eipc"));
        assert_eq!(preload.matches("\"abc\"").count(), 1);
        assert!(!HOST_PRELOAD_JS.contains("abc"));
    }

    #[test]
    fn logical_extent_divides_by_the_scale() {
        assert_eq!(logical_extent(1920, 1.0), 1920);
        assert_eq!(logical_extent(2880, 1.5), 1920);
        assert_eq!(logical_extent(0, 2.0), 1);
    }

    #[test]
    fn shim_coordinates_undo_integer_scaling() {
        // 100%: unchanged.
        assert_eq!(shim_coordinate(960, 1920, 1920, 1.0), 960);
        // 150% on 2880 px: 1920 logical, window scale 2; the shim divides by 2 -> 960 CSS px.
        assert_eq!(shim_coordinate(1440, 2880, 1920, 2.0), 1920);
    }

    #[test]
    fn page_reports_are_kept_out_of_the_shim_messages() {
        let page = PageState::default();
        assert!(page.record(r#"{"type":"frameHost","dpr":2}"#));
        assert!(page.record(r#"{"type":"frameHost","presented":true}"#));
        assert!(!page.record(r#"{"type":"domReady"}"#));
        assert_eq!(page.dpr_milli.load(Ordering::Acquire), 2000);
        assert!(page.presented.load(Ordering::Acquire));
    }

    #[test]
    fn redirects_reach_https_only_and_only_when_allowed() {
        let origin = "http://wa.localhost:4000/";
        for allow in [false, true] {
            assert!(navigation_allowed(
                "http://wa.localhost:4000/a/b.html",
                origin,
                allow
            ));
            assert!(navigation_allowed("about:blank", origin, allow));
            assert_eq!(
                navigation_allowed("https://example.com/", origin, allow),
                allow
            );
            for never in [
                "http://example.com/",
                "file:///etc/passwd",
                "data:text/html,x",
                "steam://run/1",
                "http://wa.localhost:40000/",
                "http://wb.localhost:4000/",
            ] {
                assert!(!navigation_allowed(never, origin, allow), "{never}");
            }
        }
    }

    #[test]
    fn parses_shim_ipc_messages() {
        let ready = parse_ipc_message(r#"{"type":"domReady","hasCrossOriginIframe":true}"#);
        assert!(matches!(
            ready[..],
            [WebIpcMessage::CrossOriginIframe, WebIpcMessage::DomReady]
        ));
        let random =
            parse_ipc_message(r#"{"type":"requestRandomFile","id":3,"propertyName":"dir"}"#);
        assert!(matches!(
            &random[..],
            [WebIpcMessage::RequestRandomFile { id: 3, property_name }] if property_name == "dir"
        ));
        assert!(parse_ipc_message("not json").is_empty());
        assert!(parse_ipc_message(r#"{"type":"other"}"#).is_empty());
    }
}

#[cfg(test)]
#[path = "live_tests.rs"]
mod live;
