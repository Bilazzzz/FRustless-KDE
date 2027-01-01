//! Per-monitor Qt WebEngine host: configuration, IPC and project resolution.

use std::path::{Path, PathBuf};

use frame_scene::WallpaperProject;

use crate::error::{Result, WebError};

pub use crate::linux::view::{LinuxMonitorTarget, WebWallpaperView};

/// IPC message emitted by the Wallpaper Engine JS shim back to the Rust host.
#[derive(Debug, Clone)]
pub enum WebIpcMessage {
    /// Page finished parsing and `window.__frameBridge` is ready.
    DomReady,
    /// Wallpaper contains a cross-origin `<iframe>` that requires native pointer routing.
    CrossOriginIframe,
    /// Wallpaper registered a Wallpaper Engine audio (`"audio"`) or media (`"media"`) listener.
    ListenerRegistered {
        /// Listener family (`"audio"` or `"media"`).
        kind: String,
    },
    /// Wallpaper called `window.wallpaperRequestRandomFileForProperty(propertyName, cb)`.
    RequestRandomFile {
        /// Internal request ID to match the JS callback.
        id: u64,
        /// Directory property key from `project.json`.
        property_name: String,
    },
}

/// Configuration for creating a [`WebWallpaperView`].
#[derive(Debug, Clone)]
pub struct WebWallpaperConfig {
    /// Root folder of the web wallpaper on disk.
    pub root_dir: PathBuf,
    /// Optional Workshop preset, not a second document root.
    pub preset_dir: Option<PathBuf>,
    /// Relative entry HTML path (e.g. `"index.html"`).
    pub entry_file: String,
    /// Initial physical viewport width.
    pub width: u32,
    /// Initial physical viewport height.
    pub height: u32,
    /// Target FPS reported via `applyGeneralProperties({ fps })`.
    pub target_fps: u32,
    /// UI language reported via `applyGeneralProperties({ language })`.
    pub language: String,
    /// Optional parsed `project.json` for initial `applyUserProperties`.
    pub project: Option<WallpaperProject>,
    /// Enable Qt WebEngine DevTools (default `false` for lower memory/overhead).
    pub devtools: bool,
    /// Mute Qt WebEngine audio playback for this web wallpaper.
    pub muted: bool,
    /// Quality render resolution scale percentage (`50..=100`, default `100`).
    pub render_scale_percent: u8,
    /// Prefer high-performance discrete GPU for WebGL instead of integrated `low-power` GPU.
    pub high_perf_gpu: bool,
    /// Monitor DPI scale factor (`dpi_x / 96.0`, e.g. `1.0`, `1.25`, `1.5`, `2.0`) used to
    /// convert physical monitor pixels into Chromium CSS viewport coordinates for native CDP input.
    pub dpi_scale: f32,
    /// Optional CSS `filter` string for per-wallpaper color/tone adjustments (#11).
    pub css_filter: Option<String>,
    /// Optional CSS `transform` string for per-wallpaper horizontal/vertical flip (#93).
    pub css_transform: Option<String>,
}

/// Resolves either a WE web wallpaper folder (with `project.json`) or a direct `.html` file
/// into `(root_dir, relative_entry, optional_project)`.
pub fn resolve_web_wallpaper_input(
    input: &Path,
) -> Result<(PathBuf, String, Option<WallpaperProject>)> {
    if input.is_dir() {
        let proj_path = input.join("project.json");
        if proj_path.is_file() {
            let project = WallpaperProject::load_from_dir(input)
                .map_err(|e| WebError::WebView(e.to_string()))?;
            let entry_abs = project
                .resolve_entry_path(input)
                .map_err(|e| WebError::WebView(e.to_string()))?;
            // Windows-authored `file` values may differ in case or use backslashes.
            if !entry_abs.is_file()
                && let Some(found) = crate::linux::paths::find_in_root(input, &project.file)
                && found.is_file()
                && let Ok(relative) = found.strip_prefix(input)
            {
                let entry = relative.to_string_lossy().into_owned();
                return Ok((input.to_path_buf(), entry, Some(project)));
            }
            if !entry_abs.is_file() {
                return Err(WebError::EntryNotFound(entry_abs));
            }
            return Ok((input.to_path_buf(), project.file.clone(), Some(project)));
        }
        let default_index = input.join("index.html");
        if default_index.is_file() {
            return Ok((input.to_path_buf(), "index.html".to_string(), None));
        }
        return Err(WebError::EntryNotFound(default_index));
    }

    if input.is_file() {
        let root = input
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        let file_name = input
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("index.html")
            .to_string();
        return Ok((root, file_name, None));
    }

    Err(WebError::EntryNotFound(input.to_path_buf()))
}
