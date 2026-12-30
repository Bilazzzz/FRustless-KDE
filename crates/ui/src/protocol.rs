//! Custom `https://frameui.localhost/` (Linux: `frameui://localhost/`) protocol serving embedded UI assets and
//! allow-listed local wallpaper preview images (`preview.gif`, `preview.jpg`, `preview.png`).

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::io::Read;

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::PoisonError;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageReader, Rgb, RgbImage};

use wry::http::{Request, Response, StatusCode, header};

/// Returns `true` when `url` is a page of the embedded UI, the only origin allowed to send
/// IPC requests or be navigated to. The trailing slash is part of the comparison, so
/// `frameui://localhost.example/` does not pass.
#[must_use]
pub fn is_trusted_ui_url(url: &str) -> bool {
    url.strip_prefix(UI_ORIGIN)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Custom scheme registered with `wry` (`https://frameui.localhost/`).
pub const UI_PROTOCOL_SCHEME: &str = "frameui";

/// Origin of every UI asset and preview URL, in the form WebKitGTK exposes custom schemes.
pub const UI_ORIGIN: &str = "frameui://localhost";

/// Root URL loaded by the desktop UI WebKitGTK instance.
pub const UI_ENTRY_URL: &str = "frameui://localhost/index.html";

const INDEX_HTML: &str = include_str!("../assets/index.html");
const PICKER_JS: &str = include_str!("../assets/picker.js");
const PICKER_CSS: &str = include_str!("../assets/picker.css");
const STYLES_CSS: &str = include_str!("../assets/styles.css");
const APP_JS: &str = include_str!("../assets/app.js");
const PREVIEWS_JS: &str = include_str!("../assets/previews.js");
const YOUTUBE_JS: &str = include_str!("../assets/youtube.js");
const MUSIC_JS: &str = include_str!("../assets/music.js");

/// Embedded Simplified Chinese translation catalog (served only when `zh-CN` is selected).
pub const ZH_CN_JSON: &str = include_str!("../assets/i18n/zh-CN.json");

/// Embedded Turkish translation catalog (served only when `tr` is selected).
pub const TR_JSON: &str = include_str!("../assets/i18n/tr.json");

/// Embedded Spanish translation catalog (served only when `es` is selected).
pub const ES_JSON: &str = include_str!("../assets/i18n/es.json");

/// Embedded Arabic translation catalog (served only when `ar` is selected).
pub const AR_JSON: &str = include_str!("../assets/i18n/ar.json");

/// Embedded Persian translation catalog (served only when `fa` is selected).
pub const FA_JSON: &str = include_str!("../assets/i18n/fa.json");

/// Embedded Russian translation catalog (served only when `ru` is selected).
pub const RU_JSON: &str = include_str!("../assets/i18n/ru.json");

/// Embedded `frustless-kde` application logo PNG (used in the UI header and taskbar).
pub const APP_LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");

/// Embedded cropped bold copper-`F` icon PNG for the 16x16 Windows system tray notification area.
pub const TRAY_LOGO_PNG: &[u8] = include_bytes!("../assets/tray.png");

/// Thread-safe allow-list mapping wallpaper preview IDs to validated on-disk image paths.
///
/// Serving previews strictly through this ID lookup table eliminates arbitrary filesystem read
/// or path traversal risks from WebView requests.
#[derive(Debug, Clone, Default)]
pub struct PreviewRegistry {
    map: Arc<RwLock<HashMap<String, PathBuf>>>,
    /// Files of the open Browse Folder picker, served under `browse/`.
    pub browse: crate::browse::BrowseRegistry,
}

impl PreviewRegistry {
    /// Replaces the registry with the latest scanned `(id -> preview_path)` mapping.
    pub fn replace_all(&self, entries: HashMap<String, PathBuf>) {
        if let Ok(mut guard) = self.map.write() {
            *guard = entries;
        }
    }

    /// Resolves a registered preview path by wallpaper key.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<PathBuf> {
        self.map.read().ok()?.get(key).cloned()
    }
}

/// Handles a WebKitGTK custom-protocol request for `https://frameui.localhost/...`.
pub fn serve_ui_request(
    previews: &PreviewRegistry,
    language: &str,
    request: &Request<Vec<u8>>,
) -> Response<Cow<'static, [u8]>> {
    let raw_path = request.uri().path();
    let trimmed = raw_path.trim_start_matches('/');

    match trimmed {
        "" | "index.html" => text_response(StatusCode::OK, "text/html; charset=utf-8", INDEX_HTML),
        "styles.css" => text_response(StatusCode::OK, "text/css; charset=utf-8", STYLES_CSS),
        "app.js" => text_response(
            StatusCode::OK,
            "application/javascript; charset=utf-8",
            APP_JS,
        ),
        "previews.js" => text_response(
            StatusCode::OK,
            "application/javascript; charset=utf-8",
            PREVIEWS_JS,
        ),
        "picker.js" => text_response(
            StatusCode::OK,
            "application/javascript; charset=utf-8",
            PICKER_JS,
        ),
        "picker.css" => text_response(StatusCode::OK, "text/css; charset=utf-8", PICKER_CSS),
        "youtube.js" => text_response(
            StatusCode::OK,
            "application/javascript; charset=utf-8",
            YOUTUBE_JS,
        ),
        "music.js" => text_response(
            StatusCode::OK,
            "application/javascript; charset=utf-8",
            MUSIC_JS,
        ),
        "i18n/zh-CN.json" if language == "zh-CN" => text_response(
            StatusCode::OK,
            "application/json; charset=utf-8",
            ZH_CN_JSON,
        ),
        "i18n/tr.json" if language == "tr" => {
            text_response(StatusCode::OK, "application/json; charset=utf-8", TR_JSON)
        }
        "i18n/es.json" if language == "es" => {
            text_response(StatusCode::OK, "application/json; charset=utf-8", ES_JSON)
        }
        "i18n/ar.json" if language == "ar" => {
            text_response(StatusCode::OK, "application/json; charset=utf-8", AR_JSON)
        }
        "i18n/fa.json" if language == "fa" => {
            text_response(StatusCode::OK, "application/json; charset=utf-8", FA_JSON)
        }
        "i18n/ru.json" if language == "ru" => {
            text_response(StatusCode::OK, "application/json; charset=utf-8", RU_JSON)
        }
        "logo.png" => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/png")
            .header(header::CACHE_CONTROL, "public, max-age=86400")
            .body(Cow::Borrowed(APP_LOGO_PNG))
            .unwrap_or_else(|_| Response::new(Cow::Borrowed(b"".as_slice()))),
        other => {
            if let Some(rest) = other.strip_prefix("browse/") {
                return crate::browse::serve(&previews.browse, rest);
            }
            if let Some(encoded_key) = other.strip_prefix("preview/") {
                serve_preview(previews, encoded_key, request.uri().query())
            } else {
                not_found("Resource not found")
            }
        }
    }
}

/// Directory storing on-disk static JPEG grid thumbnails (`%LOCALAPPDATA%\frustless-kde\thumbs`).
///
/// Linux sibling: the XDG base directory.
fn thumbnail_cache_dir() -> PathBuf {
    // Tests must never touch the user's cache: they inject a private folder.
    #[cfg(test)]
    return test_env::cache_dir();
    #[cfg_attr(test, allow(unreachable_code))]
    let base = frame_scene::linux_paths::cache_home().unwrap_or_else(std::env::temp_dir);
    base.join("frustless-kde").join("thumbs")
}

/// Computes a compact `<len>_<mtime_secs>` fingerprint for an on-disk preview image.
fn file_stamp(path: &Path) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    Some(format!("{}_{}", meta.len(), mtime))
}

/// Returns `true` when `path` is a local video file whose cover thumbnail should be extracted
/// as a static JPEG frame rather than decoded with an image reader.
#[must_use]
pub fn is_video_preview_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "wmv"
            )
        })
}

/// Final fallback video cover extractor via short-lived `frame-tools video-thumb` (`libmpv`).
///
/// Handles containers and codecs that Windows Shell and Media Foundation reject — notably open-GOP
/// MP4 files with an empty `stss` sync-sample table (`stss count=0`), `.webm` (VP8/VP9/AV1),
/// `.mkv`, and HEVC without Microsoft's paid codec extension — without mapping `libmpv-2.dll` into
/// the long-lived `frame-ui` process.
fn extract_video_frame_worker(path: &Path) -> Option<RgbImage> {
    static WORKER_THUMB_LOCK: Mutex<()> = Mutex::new(());
    static SEQ: AtomicU64 = AtomicU64::new(0);

    let worker = {
        WORKER_REJECTED_FILE.set(false);
        thumbnail_worker()
    };
    if !worker.is_file() {
        return None;
    }

    struct TempFileGuard(PathBuf);
    impl Drop for TempFileGuard {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    let _guard = WORKER_THUMB_LOCK.lock().ok()?;
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);

    // Not the shared `/tmp`: a predictable name there could be pre-planted as a symlink.
    let tmp_dir = {
        let dir = thumbnail_cache_dir();
        fs::create_dir_all(&dir).ok()?;
        dir
    };
    let tmp =
        TempFileGuard(tmp_dir.join(format!("frame_ui_vthumb_{}_{seq}.jpg", std::process::id())));

    let mut command = Command::new(&worker);

    command
        .arg("video-thumb")
        .arg(path)
        .arg(&tmp.0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Linux reads the worker's error to tell a bad file from a broken setup.
    command.stderr(Stdio::piped());
    let started = Instant::now();
    let mut child = command.spawn().ok()?;
    let report = child.stderr.take().map(|mut pipe| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        })
    });

    let deadline = Instant::now() + Duration::from_secs(6);
    let succeeded = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
                thread::sleep(Duration::from_millis(25));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    {
        let report = report.and_then(|r| r.join().ok()).unwrap_or_default();
        WORKER_REJECTED_FILE.set(
            !succeeded
                && started.elapsed() < WORKER_DECODE_DEADLINE
                && DECODE_FAILURES.iter().any(|m| report.contains(m)),
        );
    }
    if !succeeded {
        return None;
    }

    let bytes = fs::read(&tmp.0).ok()?;
    ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()
        .map(DynamicImage::into_rgb8)
}

fn build_video_thumbnail_jpeg(path: &Path) -> Option<Vec<u8>> {
    let rgb = extract_video_frame_worker(path)?;
    let dyn_img = DynamicImage::ImageRgb8(rgb);
    let resized = if dyn_img.width() > 480 || dyn_img.height() > 270 {
        dyn_img.thumbnail(480, 270).to_rgb8()
    } else {
        dyn_img.to_rgb8()
    };
    let mut out = Vec::with_capacity(16 * 1024);
    let mut enc = JpegEncoder::new_with_quality(Cursor::new(&mut out), 84);
    enc.encode_image(&resized).ok()?;
    Some(out)
}

/// Encodes the first frame of `path` (image or local video) into a compact static JPEG thumbnail
/// composited over the dark card background (`#171a20`).
pub fn build_static_thumbnail_jpeg(path: &Path) -> Option<Vec<u8>> {
    if is_video_preview_path(path) {
        return build_video_thumbnail_jpeg(path);
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext == "svg" {
        return None;
    }
    let decoded: DynamicImage = ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?;
    let thumb = if decoded.width() > 384 || decoded.height() > 216 {
        decoded.thumbnail(384, 216)
    } else {
        decoded
    };
    let rgba = thumb.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut rgb = RgbImage::new(w, h);
    const BG: [u16; 3] = [0x17, 0x1a, 0x20];
    for (x, y, px) in rgba.enumerate_pixels() {
        let a = u16::from(px[3]);
        if a == 255 {
            rgb.put_pixel(x, y, Rgb([px[0], px[1], px[2]]));
        } else if a == 0 {
            rgb.put_pixel(x, y, Rgb([BG[0] as u8, BG[1] as u8, BG[2] as u8]));
        } else {
            let inv = 255 - a;
            let r = ((u16::from(px[0]) * a + BG[0] * inv + 127) / 255) as u8;
            let g = ((u16::from(px[1]) * a + BG[1] * inv + 127) / 255) as u8;
            let b = ((u16::from(px[2]) * a + BG[2] * inv + 127) / 255) as u8;
            rgb.put_pixel(x, y, Rgb([r, g, b]));
        }
    }
    let mut out = Vec::with_capacity(12 * 1024);
    let mut enc = JpegEncoder::new_with_quality(Cursor::new(&mut out), 82);
    enc.encode_image(&rgb).ok()?;
    Some(out)
}

/// Temporary sibling of `cache_file`, unique per call: several protocol threads may build
/// the same thumbnail at once.
fn unique_tmp_path(cache_file: &Path) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    cache_file.with_extension(format!("{}.{seq}.tmp", std::process::id()))
}

/// Errors of `frame-tools video-thumb` that mean the video itself could not be decoded.
const DECODE_FAILURES: [&str; 2] = [
    "libmpv produced no cover image frame",
    "generated cover frame is not a valid JPEG",
];

/// The worker gives up decoding after this long and then reports the same errors, so a
/// later failure says nothing about the file.
const WORKER_DECODE_DEADLINE: Duration = Duration::from_secs(5);

thread_local! {
    /// Whether this thread's last worker run rejected the video itself.
    static WORKER_REJECTED_FILE: Cell<bool> = const { Cell::new(false) };
}

fn thumbnail_worker() -> PathBuf {
    #[cfg(test)]
    if let Some(fake) = test_env::worker() {
        return fake;
    }
    crate::linux::process::resolve_worker_executable()
}

/// Builds and caches the thumbnail `cache_file`. Videos are built one at a time, and whoever
/// waited for a build takes over its result, success or failure, instead of repeating it.
///
/// A file that cannot be decoded is remembered until it changes (and so gets a new
/// `cache_file` name) or the UI restarts. Other failures (no worker, no libmpv, timeout)
/// are retried by the next request.
fn build_unless_known_broken(cache_file: &Path, path: &Path) -> Option<Vec<u8>> {
    static BROKEN: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    static FAILED_AT: Mutex<BTreeMap<PathBuf, Instant>> = Mutex::new(BTreeMap::new());
    static VIDEO_TURN: Mutex<()> = Mutex::new(());

    let is_video = is_video_preview_path(path);
    let asked = Instant::now();
    let _turn = is_video.then(|| VIDEO_TURN.lock().unwrap_or_else(PoisonError::into_inner));
    if let Ok(cached) = fs::read(cache_file)
        && !cached.is_empty()
    {
        return Some(cached);
    }
    if BROKEN.lock().is_ok_and(|set| set.contains(cache_file))
        || FAILED_AT
            .lock()
            .is_ok_and(|map| map.get(cache_file).is_some_and(|at| *at >= asked))
    {
        return None;
    }
    let Some(jpeg) = build_static_thumbnail_jpeg(path) else {
        if !is_video || WORKER_REJECTED_FILE.get() {
            if let Ok(mut set) = BROKEN.lock() {
                set.insert(cache_file.to_path_buf());
            }
        } else if let Ok(mut map) = FAILED_AT.lock() {
            map.insert(cache_file.to_path_buf(), Instant::now());
        }
        return None;
    };
    if cache_file
        .parent()
        .is_some_and(|dir| fs::create_dir_all(dir).is_ok())
    {
        let tmp = unique_tmp_path(cache_file);
        if fs::write(&tmp, &jpeg).is_ok() {
            let _ = fs::rename(&tmp, cache_file);
        }
    }
    Some(jpeg)
}

pub(crate) fn load_or_build_thumbnail(key: &str, path: &Path) -> Option<Vec<u8>> {
    let stamp = file_stamp(path)?;
    let cache_dir = thumbnail_cache_dir();
    let cache_file = cache_dir.join(format!("{key}_{stamp}.jpg"));
    if let Ok(cached) = fs::read(&cache_file)
        && !cached.is_empty()
    {
        return Some(cached);
    }
    build_unless_known_broken(&cache_file, path)
}

fn serve_preview(
    previews: &PreviewRegistry,
    encoded_key: &str,
    query: Option<&str>,
) -> Response<Cow<'static, [u8]>> {
    let key = percent_decode(encoded_key);
    if key.is_empty() || key.contains('/') || key.contains('\\') || key.contains("..") {
        return Response::builder()
            .status(StatusCode::BAD_REQUEST)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
            .body(Cow::Borrowed(b"Invalid preview key".as_slice()))
            .unwrap_or_else(|_| Response::new(Cow::Borrowed(b"".as_slice())));
    }

    let Some(path) = previews.get(&key) else {
        return not_found("Preview not registered");
    };

    let want_thumb =
        query.is_some_and(|q| q.split('&').any(|kv| kv.eq_ignore_ascii_case("mode=thumb")));
    let has_version = query.is_some_and(|q| q.split('&').any(|kv| kv.starts_with("v=")));
    let cache_control = if has_version {
        "public, max-age=31536000, immutable"
    } else {
        "no-store"
    };

    let is_video = is_video_preview_path(&path);
    if (want_thumb || is_video)
        && let Some(jpeg) = load_or_build_thumbnail(&key, &path)
    {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "image/jpeg")
            .header(header::CACHE_CONTROL, cache_control)
            .body(Cow::Owned(jpeg))
            .unwrap_or_else(|_| Response::new(Cow::Borrowed(b"".as_slice())));
    }
    if is_video {
        return not_found("Video preview unavailable");
    }

    let Ok(bytes) = fs::read(&path) else {
        return not_found("Preview file missing");
    };

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, mime_for_image(&path))
        .header(header::CACHE_CONTROL, cache_control)
        .body(Cow::Owned(bytes))
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(b"".as_slice())))
}

fn text_response(
    status: StatusCode,
    content_type: &'static str,
    body: &'static str,
) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "no-store")
        .body(Cow::Borrowed(body.as_bytes()))
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(b"".as_slice())))
}

fn not_found(msg: &'static str) -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(StatusCode::NOT_FOUND)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Cow::Borrowed(msg.as_bytes()))
        .unwrap_or_else(|_| Response::new(Cow::Borrowed(b"".as_slice())))
}

/// Maps image file extensions to HTTP MIME types.
#[must_use]
pub fn mime_for_image(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "gif" => "image/gif",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

/// Minimal RFC 3986 percent-decoder for preview IDs in URL paths.
#[must_use]
pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Per-thread test stand-ins for the user's thumbnail cache and the installed worker.
#[cfg(test)]
mod test_env {
    use std::cell::RefCell;
    use std::fs;
    use std::path::{Path, PathBuf};

    thread_local! {
        static CACHE: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
        static WORKER: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    }

    pub(super) fn cache_dir() -> PathBuf {
        CACHE
            .with_borrow(Clone::clone)
            .expect("tests that build thumbnails must hold a `TempCache`")
    }

    pub(super) fn worker() -> Option<PathBuf> {
        WORKER.with_borrow(Clone::clone)
    }

    /// Points the current thread at `cache` and `worker`.
    pub(super) fn inject(cache: &Path, worker: Option<&Path>) {
        CACHE.set(Some(cache.to_path_buf()));
        WORKER.set(worker.map(Path::to_path_buf));
    }

    /// A private cache folder for the current thread, removed on drop.
    pub(super) struct TempCache(pub PathBuf);

    impl TempCache {
        pub(super) fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("frame-ui-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            inject(&dir, None);
            Self(dir)
        }
    }

    impl Drop for TempCache {
        fn drop(&mut self) {
            CACHE.set(None);
            WORKER.set(None);
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes an executable `/bin/sh` script standing in for `frame-tools`; `$3` is the
    /// output path and every run is counted in `runs`.
    fn fake_worker(dir: &Path, name: &str, body: &str) -> PathBuf {
        let script = dir.join(name);
        // Written by a child, so no thread of this process ever holds it open for writing
        // (which would make `exec` fail with `ETXTBSY`).
        let status = Command::new("/bin/sh")
            .args([
                "-c",
                r#"printf '#!/bin/sh\necho >> "$0.runs"\n%s\n' "$2" > "$1" && chmod +x "$1""#,
                "-",
            ])
            .arg(&script)
            .arg(body)
            .status()
            .unwrap();
        assert!(status.success());
        script
    }

    fn runs(worker: &Path) -> usize {
        let mut log = worker.as_os_str().to_os_string();
        log.push(".runs");
        fs::read_to_string(log).map_or(0, |s| s.lines().count())
    }

    #[test]
    fn only_files_that_fail_to_decode_are_remembered_as_broken() {
        let cache = test_env::TempCache::new("broken");
        let dir = cache.0.clone();
        let video = dir.join("clip.mp4");
        fs::write(&video, b"x").unwrap();
        let cache_file = dir.join("clip.jpg");
        let attempt = |worker: &Path| {
            test_env::inject(&dir, Some(worker));
            assert!(build_unless_known_broken(&cache_file, &video).is_none());
        };

        // Retried: no worker, a worker that cannot start, no libmpv, a crash.
        attempt(&dir.join("absent"));
        let no_start = dir.join("no-start");
        fs::write(&no_start, b"not executable").unwrap();
        attempt(&no_start);
        let no_mpv = fake_worker(
            &dir,
            "no-mpv",
            "echo 'Error: failed to load libmpv: missing' >&2; exit 1",
        );
        attempt(&no_mpv);
        attempt(&no_mpv);
        assert_eq!(runs(&no_mpv), 2);
        let crash = fake_worker(&dir, "crash", "kill -SEGV $$");
        attempt(&crash);
        attempt(&crash);
        assert_eq!(runs(&crash), 2);

        // Remembered: the decoder rejected the file.
        let bad_file = fake_worker(
            &dir,
            "bad-file",
            "echo 'Error: libmpv produced no cover image frame' >&2; exit 1",
        );
        attempt(&bad_file);
        attempt(&bad_file);
        attempt(&no_mpv);
        assert_eq!((runs(&bad_file), runs(&no_mpv)), (1, 2));

        // The markers must stay in step with the worker's messages.
        let tools = include_str!("../../tools/src/main.rs");
        assert!(DECODE_FAILURES.iter().all(|m| tools.contains(m)));
    }

    #[test]
    fn simultaneous_requests_share_one_build_even_when_it_hangs() {
        let cache = test_env::TempCache::new("turns");
        let dir = cache.0.clone();
        let video = dir.join("clip.mp4");
        fs::write(&video, b"x").unwrap();
        let jpeg = dir.join("frame.src");
        RgbImage::new(8, 8)
            .save_with_format(&jpeg, image::ImageFormat::Jpeg)
            .unwrap();
        // Hangs the first time, delivers a frame afterwards.
        let worker = fake_worker(
            &dir,
            "hang-once",
            &format!(
                r#"if [ -e "$0.hung" ]; then sleep 0.3; cp '{}' "$3"; else : > "$0.hung"; exec sleep 30; fi"#,
                jpeg.display()
            ),
        );
        let request = |cache_file: &Path| {
            std::thread::scope(|scope| {
                let threads: Vec<_> = (0..3)
                    .map(|_| {
                        scope.spawn(|| {
                            test_env::inject(&dir, Some(&worker));
                            build_unless_known_broken(cache_file, &video).is_some()
                        })
                    })
                    .collect();
                threads
                    .into_iter()
                    .map(|t| t.join().unwrap())
                    .collect::<Vec<_>>()
            })
        };
        let cache_file = dir.join("clip.jpg");
        let started = Instant::now();
        assert_eq!(request(&cache_file), [false; 3]);
        assert!(started.elapsed() < Duration::from_secs(11));
        assert_eq!(runs(&worker), 1);
        // A timeout is not remembered, and a success is shared through the cache.
        assert_eq!(request(&cache_file), [true; 3]);
        assert_eq!(runs(&worker), 2);
    }

    #[test]
    fn only_the_embedded_origin_is_trusted() {
        assert!(is_trusted_ui_url(UI_ENTRY_URL));
        assert!(is_trusted_ui_url("frameui://localhost/"));
        for url in [
            "frameui://localhost",
            "frameui://localhost.evil/",
            "frameui://localhost@evil/",
            "https://frameui.localhost/",
            "https://example.org/?frameui://localhost/",
            "about:blank",
            "file:///etc/passwd",
        ] {
            assert!(!is_trusted_ui_url(url), "{url}");
        }
    }

    /// The UI shell serves requests from worker threads.
    #[test]
    fn requests_can_be_served_concurrently_off_the_main_thread() {
        let dir = std::env::temp_dir().join(format!("frame-ui-threads-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let broken = dir.join("broken.png");
        fs::write(&broken, b"not an image").unwrap();
        let registry = PreviewRegistry::default();
        registry.replace_all(HashMap::from([("broken".to_string(), broken)]));
        std::thread::scope(|scope| {
            for _ in 0..4 {
                let registry = registry.clone();
                scope.spawn(move || {
                    let request = Request::builder()
                        .uri(format!("{UI_ORIGIN}/app.js"))
                        .body(Vec::new())
                        .unwrap();
                    let response = serve_ui_request(&registry, "en", &request);
                    assert_eq!(response.status(), StatusCode::OK);
                });
            }
        });
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn serves_requests_addressed_to_the_webkit_origin() {
        let registry = PreviewRegistry::default();
        for (path, status) in [
            ("index.html", StatusCode::OK),
            ("app.js", StatusCode::OK),
            ("previews.js", StatusCode::OK),
            ("preview/..%2F..%2Fetc%2Fpasswd", StatusCode::BAD_REQUEST),
            ("preview/unknown?mode=thumb", StatusCode::NOT_FOUND),
            ("../Cargo.toml", StatusCode::NOT_FOUND),
        ] {
            let request = Request::builder()
                .uri(format!("{UI_ORIGIN}/{path}"))
                .body(Vec::new())
                .unwrap();
            assert_eq!(
                serve_ui_request(&registry, "en", &request).status(),
                status,
                "{path}"
            );
        }
        // Root-relative asset references work under both custom-protocol origins.
        assert!(!INDEX_HTML.contains("frameui.localhost"));
        assert!(!APP_JS.contains("frameui.localhost"));
    }

    #[test]
    fn maps_image_mime_types_and_blocks_preview_traversal() {
        assert_eq!(mime_for_image(Path::new("preview.gif")), "image/gif");
        assert_eq!(mime_for_image(Path::new("preview.JPG")), "image/jpeg");
        assert_eq!(mime_for_image(Path::new("preview.png")), "image/png");
        assert_eq!(mime_for_image(Path::new("preview.webp")), "image/webp");

        let registry = PreviewRegistry::default();
        let bad_req = Request::builder()
            .uri("https://frameui.localhost/preview/..%2Fsecret.png")
            .body(Vec::new())
            .unwrap();
        let resp = serve_ui_request(&registry, "en", &bad_req);
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

        let missing_req = Request::builder()
            .uri("https://frameui.localhost/preview/nonexistent")
            .body(Vec::new())
            .unwrap();
        let resp2 = serve_ui_request(&registry, "en", &missing_req);
        assert_eq!(resp2.status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn serves_embedded_ui_assets_and_registered_preview() {
        let _cache = test_env::TempCache::new("assets");
        let dir = std::env::temp_dir().join("frame_ui_proto_test");
        let _ = fs::create_dir_all(&dir);
        let gif = dir.join("preview.gif");
        let sample = b"GIF89a";
        fs::write(&gif, sample).unwrap();

        let registry = PreviewRegistry::default();
        let mut map = HashMap::new();
        map.insert("item_0".to_string(), gif.clone());
        registry.replace_all(map);

        let html_req = Request::builder()
            .uri("https://frameui.localhost/index.html")
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            serve_ui_request(&registry, "en", &html_req).status(),
            StatusCode::OK
        );

        let i18n_req = Request::builder()
            .uri("https://frameui.localhost/i18n/zh-CN.json")
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            serve_ui_request(&registry, "en", &i18n_req).status(),
            StatusCode::NOT_FOUND
        );
        let i18n_resp = serve_ui_request(&registry, "zh-CN", &i18n_req);
        assert_eq!(i18n_resp.status(), StatusCode::OK);
        assert_eq!(
            i18n_resp.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/json; charset=utf-8"
        );
        let value: serde_json::Value = serde_json::from_slice(i18n_resp.body()).unwrap();
        assert_eq!(
            value.get("tray.exit").and_then(serde_json::Value::as_str),
            Some("退出")
        );

        let tr_req = Request::builder()
            .uri("https://frameui.localhost/i18n/tr.json")
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            serve_ui_request(&registry, "en", &tr_req).status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            serve_ui_request(&registry, "zh-CN", &tr_req).status(),
            StatusCode::NOT_FOUND
        );
        let tr_resp = serve_ui_request(&registry, "tr", &tr_req);
        assert_eq!(tr_resp.status(), StatusCode::OK);
        assert_eq!(
            tr_resp.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/json; charset=utf-8"
        );
        let tr_value: serde_json::Value = serde_json::from_slice(tr_resp.body()).unwrap();
        assert_eq!(
            tr_value
                .get("tray.exit")
                .and_then(serde_json::Value::as_str),
            Some("Çıkış")
        );

        let ru_req = Request::builder()
            .uri("https://frameui.localhost/i18n/ru.json")
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            serve_ui_request(&registry, "en", &ru_req).status(),
            StatusCode::NOT_FOUND
        );
        let ru_resp = serve_ui_request(&registry, "ru", &ru_req);
        assert_eq!(ru_resp.status(), StatusCode::OK);
        let ru_value: serde_json::Value = serde_json::from_slice(ru_resp.body()).unwrap();
        assert_eq!(
            ru_value
                .get("tray.exit")
                .and_then(serde_json::Value::as_str),
            Some("Выход")
        );

        let es_req = Request::builder()
            .uri("https://frameui.localhost/i18n/es.json")
            .body(Vec::new())
            .unwrap();
        for language in ["en", "tr", "zh-CN"] {
            assert_eq!(
                serve_ui_request(&registry, language, &es_req).status(),
                StatusCode::NOT_FOUND
            );
        }
        let es_resp = serve_ui_request(&registry, "es", &es_req);
        assert_eq!(es_resp.status(), StatusCode::OK);
        assert_eq!(
            es_resp.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/json; charset=utf-8"
        );
        let es_value: serde_json::Value = serde_json::from_slice(es_resp.body()).unwrap();
        assert_eq!(
            es_value
                .get("tray.exit")
                .and_then(serde_json::Value::as_str),
            Some("Salir")
        );

        let fa_req = Request::builder()
            .uri("https://frameui.localhost/i18n/fa.json")
            .body(Vec::new())
            .unwrap();
        for language in ["en", "ar", "tr", "zh-CN"] {
            assert_eq!(
                serve_ui_request(&registry, language, &fa_req).status(),
                StatusCode::NOT_FOUND
            );
        }
        let fa_resp = serve_ui_request(&registry, "fa", &fa_req);
        assert_eq!(fa_resp.status(), StatusCode::OK);
        assert_eq!(
            fa_resp.headers().get(header::CONTENT_TYPE).unwrap(),
            "application/json; charset=utf-8"
        );
        let fa_value: serde_json::Value = serde_json::from_slice(fa_resp.body()).unwrap();
        assert_eq!(
            fa_value
                .get("tray.exit")
                .and_then(serde_json::Value::as_str),
            Some("خروج")
        );

        let prev_req = Request::builder()
            .uri("https://frameui.localhost/preview/item_0")
            .body(Vec::new())
            .unwrap();
        let prev_resp = serve_ui_request(&registry, "en", &prev_req);
        assert_eq!(prev_resp.status(), StatusCode::OK);
        assert_eq!(
            prev_resp.headers().get(header::CONTENT_TYPE).unwrap(),
            "image/gif"
        );
        assert_eq!(&prev_resp.body()[..], sample);

        // Verify `?mode=thumb&v=...` downscales a real PNG into a compact static JPEG with immutable caching.
        let png_path = dir.join("big.png");
        let img = RgbImage::from_fn(800, 450, |x, y| {
            Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        });
        img.save(&png_path).unwrap();
        let mut map2 = HashMap::new();
        map2.insert("thumb_test".to_string(), png_path.clone());
        registry.replace_all(map2);

        let thumb_req = Request::builder()
            .uri("https://frameui.localhost/preview/thumb_test?mode=thumb&v=1_1")
            .body(Vec::new())
            .unwrap();
        let thumb_resp = serve_ui_request(&registry, "en", &thumb_req);
        assert_eq!(thumb_resp.status(), StatusCode::OK);
        assert_eq!(
            thumb_resp.headers().get(header::CONTENT_TYPE).unwrap(),
            "image/jpeg"
        );
        assert_eq!(
            thumb_resp.headers().get(header::CACHE_CONTROL).unwrap(),
            "public, max-age=31536000, immutable"
        );
        assert!(thumb_resp.body().starts_with(&[0xFF, 0xD8, 0xFF]));

        assert!(is_video_preview_path(Path::new("clip.mp4")));
        assert!(is_video_preview_path(Path::new("LOOP.WEBM")));
        assert!(!is_video_preview_path(Path::new("preview.jpg")));

        // Verify corrupt/empty `.mp4` returns `None` + 404 without dumping raw bytes as image.
        let fake_mp4 = dir.join("corrupt.mp4");
        fs::write(&fake_mp4, b"not-a-valid-mp4").unwrap();
        assert!(build_static_thumbnail_jpeg(&fake_mp4).is_none());
        let mut map3 = HashMap::new();
        map3.insert("vid_bad".to_string(), fake_mp4);
        registry.replace_all(map3);
        let bad_vid_req = Request::builder()
            .uri("https://frameui.localhost/preview/vid_bad?mode=thumb&v=1_1")
            .body(Vec::new())
            .unwrap();
        assert_eq!(
            serve_ui_request(&registry, "en", &bad_vid_req).status(),
            StatusCode::NOT_FOUND
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extracts_jpeg_cover_from_local_mp4_when_available() {
        let Some(sample_str) = std::env::var_os("FRAME_TEST_VIDEO") else {
            return;
        };
        let sample = PathBuf::from(sample_str);
        if !sample.is_file() {
            return;
        }
        let _cache = test_env::TempCache::new("sample");
        let jpeg = build_static_thumbnail_jpeg(&sample)
            .unwrap_or_else(|| panic!("video cover extraction failed for {}", sample.display()));
        assert!(jpeg.starts_with(&[0xFF, 0xD8, 0xFF]));
        assert!(jpeg.len() > 2048);
    }
}
