//! Layered virtual filesystem for resolving Wallpaper Engine scene assets at runtime:
//! 1. Scene `scene.pkg` archive (if present)
//! 2. Loose scene wallpaper directory (if present)
//! 3. User's local Steam Wallpaper Engine `assets/` directory (auto-detected or `--we-assets`)
//!
//! Never bundles or copies WE stock assets; reads strictly from the user's installation at runtime.

use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};

use frame_pkg::PkgArchive;
use frame_scene::{
    MAX_ASSET_BYTES, MAX_PACKAGE_BYTES, read_file, read_text_file, resolve_we_assets_dir,
};

use crate::error::{RenderError, Result};

/// Layered read-only virtual asset resolver for a Wallpaper Engine scene.
pub struct SceneAssetSource {
    pkg: Option<PkgArchive>,
    package_path: Option<PathBuf>,
    scene_dir: Option<PathBuf>,
    we_assets_dir: Option<PathBuf>,
    preset_dir: Option<PathBuf>,
    property_overrides: std::collections::BTreeMap<String, serde_json::Value>,
}

/// Retain only the locations of font files, not a whole scene.pkg or all its fonts.
/// Scripts can register assets after startup, including dynamically built names.
pub(crate) struct FontAssets {
    roots: [Option<PathBuf>; 2],
    package: Option<PathBuf>,
    ranges: std::collections::BTreeMap<String, (usize, usize)>,
}

fn is_font(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc"))
}

impl SceneAssetSource {
    pub(crate) fn font_assets(&self) -> FontAssets {
        FontAssets {
            roots: [self.scene_dir.clone(), self.we_assets_dir.clone()],
            package: self.package_path.clone(),
            ranges: self
                .pkg
                .iter()
                .flat_map(|pkg| pkg.entries())
                .filter(|e| is_font(&e.normalized_path))
                .map(|e| {
                    (
                        e.normalized_path.to_ascii_lowercase(),
                        (e.absolute_offset, e.length),
                    )
                })
                .collect(),
        }
    }
}

impl FontAssets {
    pub(crate) fn read(&self, path: &str) -> Option<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};
        const LIMIT: u64 = 64 * 1024 * 1024;
        let name = normalize_virtual_path(path)?;
        if !is_font(&name) {
            return None;
        }
        if let Some(&(offset, len)) = self.ranges.get(&name.to_ascii_lowercase()) {
            let mut file = fs::File::open(self.package.as_ref()?).ok()?;
            if len as u64 > LIMIT || !file.metadata().ok()?.is_file() {
                return None;
            }
            file.seek(SeekFrom::Start(offset as u64)).ok()?;
            let mut bytes = vec![0; len];
            file.read_exact(&mut bytes).ok()?;
            return Some(bytes);
        }
        self.roots.iter().flatten().find_map(|root| {
            let full = find_asset_file(root, &name)?.canonicalize().ok()?;
            if !full.starts_with(root.canonicalize().ok()?) {
                return None;
            }
            read_file(&full, LIMIT).ok()
        })
    }
}

fn open_package(path: &Path) -> std::result::Result<PkgArchive, String> {
    let bytes = read_file(path, MAX_PACKAGE_BYTES).map_err(|e| e.to_string())?;
    PkgArchive::from_bytes(bytes).map_err(|e| e.to_string())
}

impl SceneAssetSource {
    /// Opens a scene directory (containing `scene.pkg`, `<project.file>.pkg` such as `gifscene.pkg`,
    /// or loose `scene.json`) or a direct `.pkg` file.
    ///
    /// Automatically detects the user's local Steam Wallpaper Engine `assets/` directory
    /// unless overridden by `we_assets_override`.
    pub fn open(scene_path: &Path, we_assets_override: Option<&Path>) -> Result<Self> {
        let mut pkg = None;
        let mut package_path = None;
        let scene_dir = if scene_path.is_dir() {
            if let Some(pkg_path) = find_scene_pkg_in_dir(scene_path) {
                pkg = Some(open_package(&pkg_path).map_err(|e| {
                    RenderError::SceneAsset(format!("open {}: {e}", pkg_path.display()))
                })?);
                package_path = Some(pkg_path);
            }
            Some(scene_path.to_path_buf())
        } else if scene_path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pkg"))
        {
            package_path = Some(scene_path.to_path_buf());
            pkg = Some(
                open_package(scene_path)
                    .map_err(|e| RenderError::SceneAsset(format!("open pkg: {e}")))?,
            );
            scene_path.parent().map(Path::to_path_buf)
        } else {
            scene_path.parent().map(Path::to_path_buf)
        };

        let we_assets_dir = resolve_we_assets_dir(we_assets_override);
        Ok(Self {
            package_path,
            pkg,
            scene_dir,
            we_assets_dir,
            preset_dir: None,
            property_overrides: std::collections::BTreeMap::new(),
        })
    }

    /// Constructs a `SceneAssetSource` directly from components (useful for synthetic unit tests).
    #[must_use]
    pub const fn from_parts(
        pkg: Option<PkgArchive>,
        scene_dir: Option<PathBuf>,
        we_assets_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            package_path: None,
            pkg,
            scene_dir,
            we_assets_dir,
            preset_dir: None,
            property_overrides: std::collections::BTreeMap::new(),
        }
    }

    /// A Workshop preset owns its imported files, but never overrides scene code or shaders.
    #[must_use]
    pub fn with_preset(mut self, dir: &Path) -> Self {
        if let Ok(project) = frame_scene::WallpaperProject::load_from_dir(dir) {
            self.preset_dir = Some(dir.to_owned());
            self.property_overrides.extend(project.preset_overrides());
        }
        self
    }

    /// A property is data supplied by an untrusted project, not permission to open host files.
    pub(crate) fn read_property_image(&self, path: &str) -> Option<Vec<u8>> {
        const MAX_ENCODED: u64 = 128 * 1024 * 1024;
        if path.trim_start().starts_with(['/', '\\']) {
            return None;
        }
        let name = normalize_virtual_path(path)?;
        let read_in = |root: &Path| {
            let file = find_asset_file(root, &name)?.canonicalize().ok()?;
            if !file.starts_with(root.canonicalize().ok()?) {
                return None;
            }
            read_file(&file, MAX_ENCODED).ok()
        };
        if let Some(data) = self.preset_dir.as_deref().and_then(read_in) {
            return Some(data);
        }
        if let Some(bytes) = self.pkg.as_ref().and_then(|pkg| pkg.get_bytes(&name)) {
            return (bytes.len() as u64 <= MAX_ENCODED).then(|| bytes.to_vec());
        }
        self.scene_dir.as_deref().and_then(read_in)
    }

    /// Applies persistent or UI-edited `project.json` user property overrides on top of defaults.
    #[must_use]
    pub fn with_user_property_overrides(
        mut self,
        overrides: std::collections::BTreeMap<String, serde_json::Value>,
    ) -> Self {
        self.property_overrides.extend(overrides);
        self
    }

    /// Returns the resolved user Wallpaper Engine `assets/` directory, if found.
    #[must_use]
    pub fn we_assets_dir(&self) -> Option<&Path> {
        self.we_assets_dir.as_deref()
    }

    /// Loads default user property values from `project.json` merged with any runtime overrides.
    #[must_use]
    pub fn load_user_property_defaults(
        &self,
    ) -> std::collections::BTreeMap<String, serde_json::Value> {
        let mut props = std::collections::BTreeMap::new();
        if let Some(dir) = &self.scene_dir
            && let Ok(proj) = frame_scene::WallpaperProject::load_from_dir(dir)
        {
            for (k, prop) in proj.all_properties() {
                if !prop.value.is_null() {
                    props.insert(k.clone(), prop.value.clone());
                }
            }
        }
        for (k, v) in &self.property_overrides {
            props.insert(k.clone(), v.clone());
        }
        props
    }

    /// Reads raw bytes for a virtual path (e.g. `"scene.json"`, `"materials/bg.tex"`).
    ///
    /// Rejects path traversal segments (`..`) to prevent escaping the scene or WE asset roots.
    #[must_use]
    pub fn read_bytes(&self, virtual_path: &str) -> Option<Vec<u8>> {
        self.asset_bytes(virtual_path).map(Cow::into_owned)
    }

    /// The loader drops the whole archive after building the scene. Borrow its
    /// payloads while decoding so each parallel job only owns decoded storage.
    pub(crate) fn asset_bytes(&self, virtual_path: &str) -> Option<Cow<'_, [u8]>> {
        let norm = normalize_virtual_path(virtual_path)?;

        // 1. Scene .pkg archive (case-insensitive match as Windows/WE paths can vary in case).
        if let Some(pkg) = &self.pkg {
            if let Some(bytes) = pkg.get_bytes(&norm) {
                return Some(Cow::Borrowed(bytes));
            }
            if let Some(entry) = pkg
                .entries()
                .iter()
                .find(|e| e.normalized_path.eq_ignore_ascii_case(&norm))
            {
                return Some(Cow::Borrowed(pkg.entry_bytes(entry)));
            }
        }

        // 2. Loose scene directory.
        if let Some(dir) = &self.scene_dir
            && let Some(full) = find_asset_file(dir, &norm)
            && let Ok(bytes) = read_file(&full, MAX_ASSET_BYTES)
        {
            return Some(Cow::Owned(bytes));
        }

        // 3. User's local Steam WE assets/ directory.
        if let Some(we_dir) = &self.we_assets_dir
            && let Some(full) = find_asset_file(we_dir, &norm)
            && let Ok(bytes) = read_file(&full, MAX_ASSET_BYTES)
        {
            return Some(Cow::Owned(bytes));
        }

        None
    }

    /// Reads a UTF-8 text asset (strips optional UTF-8 BOM).
    #[must_use]
    pub fn read_text(&self, virtual_path: &str) -> Option<String> {
        let bytes = self.read_bytes(virtual_path)?;
        let s = String::from_utf8_lossy(&bytes);
        Some(s.trim_start_matches('\u{feff}').to_string())
    }

    /// Reads the root scene JSON document, honoring `project.json`'s `"file"` field
    /// when it specifies a custom `.json` filename (e.g. `"fantasticcar.json"`), and
    /// falling back to `"scene.json"`.
    #[must_use]
    pub fn read_scene_json(&self) -> Option<String> {
        if let Some(dir) = &self.scene_dir
            && let Ok(proj) = frame_scene::WallpaperProject::load_from_dir(dir)
        {
            let file_trimmed = proj.file.trim();
            if file_trimmed.to_ascii_lowercase().ends_with(".json")
                && let Some(text) = self.read_text(file_trimmed)
            {
                return Some(text);
            }
        }
        if let Some(text) = self.read_text("scene.json") {
            return Some(text);
        }
        // Fallback: if a custom-named .pkg (e.g. `gifscene.pkg`) contains a root-level scene `.json`
        // (such as `gifscene.json`), load it when `project.json` was missing or didn't match.
        if let Some(pkg) = &self.pkg {
            for entry in pkg.entries() {
                let p = entry.normalized_path.as_str();
                if !p.contains('/')
                    && p.to_ascii_lowercase().ends_with(".json")
                    && !p.eq_ignore_ascii_case("project.json")
                    && let Some(text) = self.read_text(p)
                {
                    return Some(text);
                }
            }
        }
        None
    }

    /// Resolves a shader `#include "..."` path against `shaders/`, top-level asset roots,
    /// and effect-local `effects/<name>/shaders/` directories (e.g. `effects/fluidsimulation_cursor.h`).
    #[must_use]
    pub fn read_shader_include(&self, include_name: &str) -> Option<String> {
        let clean = include_name.trim().replace('\\', "/");
        for candidate in [format!("shaders/{clean}"), clean.clone()] {
            if let Some(text) = self.read_text(&candidate) {
                return Some(text);
            }
        }
        let clean = normalize_virtual_path(&clean)?;
        if let Some(we_dir) = &self.we_assets_dir {
            let effects_root = we_dir.join("effects");
            if let Ok(entries) = fs::read_dir(&effects_root) {
                for entry in entries.flatten() {
                    let cand = entry.path().join("shaders").join(&clean);
                    if cand.is_file()
                        && let Ok(text) = read_text_file(&cand, MAX_ASSET_BYTES)
                    {
                        return Some(text.trim_start_matches('\u{feff}').to_string());
                    }
                }
            }
        }
        None
    }

    /// Returns true if the wallpaper's own `.pkg` archive or loose scene directory provides
    /// a custom `shaders/<name>.{vert,frag}` override (ignoring global WE stock `assets/shaders/`).
    #[must_use]
    pub fn has_project_shader(&self, shader_name: &str) -> bool {
        let base = shader_name
            .trim()
            .replace('\\', "/")
            .trim_start_matches('/')
            .trim_end_matches(".vert")
            .trim_end_matches(".frag")
            .to_string();
        if base.is_empty() {
            return false;
        }
        let candidates = [
            format!("shaders/{base}"),
            format!("shaders/effects/{base}"),
            base,
        ];
        for prefix in candidates {
            let v = format!("{prefix}.vert");
            let f = format!("{prefix}.frag");
            let in_pkg = self.pkg.as_ref().is_some_and(|p| {
                let has_v = p.get_bytes(&v).is_some()
                    || p.entries()
                        .iter()
                        .any(|e| e.normalized_path.eq_ignore_ascii_case(&v));
                let has_f = p.get_bytes(&f).is_some()
                    || p.entries()
                        .iter()
                        .any(|e| e.normalized_path.eq_ignore_ascii_case(&f));
                has_v && has_f
            });
            if in_pkg {
                return true;
            }
            if let Some(dir) = &self.scene_dir
                && find_asset_file(dir, &v).is_some()
                && find_asset_file(dir, &f).is_some()
            {
                return true;
            }
        }
        false
    }

    /// Resolves a WE shader pair (`<name>.vert` and `<name>.frag`).
    ///
    /// Handles stock names like `"genericimage2"` (`shaders/genericimage2.{vert,frag}`),
    /// effect shaders like `"effects/shine_cast"`, and custom workshop shaders.
    #[must_use]
    pub fn read_shader_pair(&self, shader_name: &str) -> Option<(String, String)> {
        let clean = shader_name.trim().replace('\\', "/");
        let base = clean
            .strip_suffix(".vert")
            .or_else(|| clean.strip_suffix(".frag"))
            .unwrap_or(&clean);

        let candidates = [
            format!("shaders/{base}"),
            base.to_string(),
            format!("effects/{base}"),
        ];
        for prefix in candidates {
            let vert_path = format!("{prefix}.vert");
            let frag_path = format!("{prefix}.frag");
            if let (Some(v), Some(f)) = (self.read_text(&vert_path), self.read_text(&frag_path)) {
                return Some((v, f));
            }
        }

        // Also search `effects/<effect_name>/shaders/<base>.{vert,frag}` inside WE assets.
        let base = normalize_virtual_path(base)?;
        if let Some(we_dir) = &self.we_assets_dir {
            let effects_root = we_dir.join("effects");
            if let Ok(entries) = fs::read_dir(&effects_root) {
                for entry in entries.flatten() {
                    let eff_shaders = entry.path().join("shaders");
                    let v = eff_shaders.join(format!("{base}.vert"));
                    let f = eff_shaders.join(format!("{base}.frag"));
                    if v.is_file()
                        && f.is_file()
                        && let (Ok(vs), Ok(fs)) = (
                            read_text_file(&v, MAX_ASSET_BYTES),
                            read_text_file(&f, MAX_ASSET_BYTES),
                        )
                    {
                        return Some((
                            vs.trim_start_matches('\u{feff}').to_string(),
                            fs.trim_start_matches('\u{feff}').to_string(),
                        ));
                    }
                }
            }
        }

        None
    }

    /// Resolves a material JSON referenced by an effect pass, checking the scene `.pkg`
    /// first and then the effect's directory inside Steam WE `assets/` (e.g.
    /// `effects/shine/materials/effects/shine_cast.json`).
    #[must_use]
    pub fn read_effect_material_text(&self, effect_file: &str, mat_path: &str) -> Option<String> {
        if let Some(txt) = self.read_text(mat_path) {
            return Some(txt);
        }
        let eff_norm = normalize_virtual_path(effect_file)?;
        if let Some((eff_dir, _)) = eff_norm.rsplit_once('/') {
            let scoped = format!("{eff_dir}/{mat_path}");
            if let Some(txt) = self.read_text(&scoped) {
                return Some(txt);
            }
        }
        None
    }

    /// Resolves a `.tex` texture referenced by a material pass (e.g. `"bg"` -> `"materials/bg.tex"`).
    ///
    /// Preserves meaningful leading/trailing spaces in texture stems (e.g. `"FPE Sunny School Day "`
    /// -> `"materials/FPE Sunny School Day .tex"`), falling back to a trimmed lookup if needed.
    #[must_use]
    pub fn read_texture_bytes(&self, tex_ref: &str) -> Option<(String, Vec<u8>)> {
        self.texture_bytes(tex_ref)
            .map(|(name, data)| (name, data.into_owned()))
    }

    pub(crate) fn texture_bytes(&self, tex_ref: &str) -> Option<(String, Cow<'_, [u8]>)> {
        texture_candidates(tex_ref)
            .into_iter()
            .find_map(|candidate| self.asset_bytes(&candidate).map(|bytes| (candidate, bytes)))
    }

    /// Resolves a `.tex` texture reference to the first virtual path that exists without reading
    /// its bytes, so callers can deduplicate references and stream payloads one at a time.
    #[must_use]
    pub fn resolve_texture_path(&self, tex_ref: &str) -> Option<String> {
        texture_candidates(tex_ref)
            .into_iter()
            .find(|candidate| self.has_bytes(candidate))
    }

    /// Returns whether `virtual_path` is servable from the `.pkg`, scene directory, or WE assets
    /// directory, mirroring [`Self::read_bytes`] without copying any payload.
    pub(crate) fn has_bytes(&self, virtual_path: &str) -> bool {
        let Some(norm) = normalize_virtual_path(virtual_path) else {
            return false;
        };
        if let Some(pkg) = &self.pkg
            && (pkg.get_bytes(&norm).is_some()
                || pkg
                    .entries()
                    .iter()
                    .any(|e| e.normalized_path.eq_ignore_ascii_case(&norm)))
        {
            return true;
        }
        if let Some(dir) = &self.scene_dir
            && find_asset_file(dir, &norm).is_some()
        {
            return true;
        }
        if let Some(dir) = &self.we_assets_dir
            && find_asset_file(dir, &norm).is_some()
        {
            return true;
        }
        false
    }
}

/// Builds the ordered candidate virtual paths for a `.tex` reference, preserving meaningful
/// leading/trailing spaces in texture stems.
fn texture_candidates(tex_ref: &str) -> Vec<String> {
    let raw = tex_ref
        .trim_matches(|c| matches!(c, '\r' | '\n' | '\t'))
        .replace('\\', "/");
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("_rt_") || trimmed.starts_with("_alias_") {
        return Vec::new();
    }
    let mut variants = Vec::with_capacity(2);
    variants.push(raw.as_str());
    if trimmed != raw.as_str() {
        variants.push(trimmed);
    }
    let mut candidates = Vec::with_capacity(8);
    for v in variants {
        if v.to_ascii_lowercase().ends_with(".tex") {
            candidates.push(v.to_string());
            if !v.to_ascii_lowercase().starts_with("materials/") {
                candidates.push(format!("materials/{v}"));
            }
        } else {
            candidates.push(format!("materials/{v}.tex"));
            candidates.push(format!("{v}.tex"));
            candidates.push(v.to_string());
        }
    }
    candidates
}

/// Resolve virtual WE asset filenames without changing the native scene or Steam root path.
fn find_asset_file(root: &Path, relative: &str) -> Option<PathBuf> {
    let normalized = normalize_virtual_path(relative)?;
    let exact = root.join(&normalized);
    if exact.is_file() {
        return Some(exact);
    }

    #[cfg(target_os = "linux")]
    {
        // WE assets were authored on case-insensitive Windows filesystems. Only inspect
        // the immediate directory when an exact component is missing; reject ambiguity.
        let mut path = root.to_path_buf();
        for component in normalized.split('/') {
            let exact = path.join(component);
            if exact.exists() {
                path = exact;
                continue;
            }
            let mut matches = fs::read_dir(&path).ok()?.flatten().filter(|entry| {
                entry
                    .file_name()
                    .as_encoded_bytes()
                    .eq_ignore_ascii_case(component.as_bytes())
            });
            let matched = matches.next()?.path();
            if matches.next().is_some() {
                return None;
            }
            path = matched;
        }
        path.is_file().then_some(path)
    }
    #[cfg(not(target_os = "linux"))]
    None
}

/// Finds the `.pkg` archive inside a scene wallpaper directory.
///
/// Wallpaper Engine templates and custom scenes often name their package after `project.json`'s
/// `"file"` entry (e.g. `"file": "gifscene.json"` -> `gifscene.pkg`) rather than `scene.pkg`.
fn find_scene_pkg_in_dir(scene_dir: &Path) -> Option<PathBuf> {
    if let Ok(proj) = frame_scene::WallpaperProject::load_from_dir(scene_dir) {
        // A name outside the wallpaper's folder counts as not found.
        if let Some(name) = normalize_virtual_path(proj.file.trim()) {
            let p = Path::new(&name);
            if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pkg")) {
                let candidate = scene_dir.join(p);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
            if let Some(stem) = p.file_stem() {
                let mut pkg_name = stem.to_os_string();
                pkg_name.push(".pkg");
                let candidate = scene_dir.join(pkg_name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    let default_pkg = scene_dir.join("scene.pkg");
    if default_pkg.is_file() {
        return Some(default_pkg);
    }
    let mut pkgs: Vec<PathBuf> = fs::read_dir(scene_dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pkg")))
        .collect();
    pkgs.sort();
    pkgs.into_iter().next()
}

/// Normalizes a virtual scene path to forward slashes and rejects directory traversal (`..`).
///
/// Preserves spaces in filenames/stems (e.g. `materials/My Layer .tex`).
pub(crate) fn normalize_virtual_path(path: &str) -> Option<String> {
    let replaced = path
        .trim_matches(|c| matches!(c, '\r' | '\n' | '\t'))
        .replace('\\', "/");
    let stripped = replaced.trim_start_matches('/');
    if stripped.trim().is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for seg in stripped.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." || seg.contains(':') {
            return None;
        }
        parts.push(seg);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_pkg::build_synthetic_pkg;

    #[test]
    fn imported_images_are_relative_to_the_preset_not_the_host() {
        let root = std::env::temp_dir().join(format!("frustless-preset-{}", std::process::id()));
        let scene = root.join("base");
        let preset = root.join("preset");
        for (dir, data) in [(&scene, "base"), (&preset, "preset")] {
            fs::create_dir_all(dir.join("files")).unwrap();
            fs::write(dir.join("files/image.jpg"), data).unwrap();
        }
        fs::write(
            preset.join("project.json"),
            r#"{"preset":{"photo":"files/image.jpg","scale":1}}"#,
        )
        .unwrap();
        let assets = SceneAssetSource::from_parts(None, Some(scene), None)
            .with_preset(&preset)
            .with_user_property_overrides([("scale".into(), 2.into())].into());
        let props = assets.load_user_property_defaults();
        assert_eq!(props["scale"], 2);
        assert_eq!(props["photo"], "files/image.jpg");
        assert_eq!(
            assets.read_property_image(r"files\image.jpg").unwrap(),
            b"preset"
        );
        assert_eq!(assets.read_bytes("files/image.jpg").unwrap(), b"base");
        fs::write(root.join("outside.jpg"), "outside").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("outside.jpg"), preset.join("link.jpg")).unwrap();
        for bad in [
            "/files/image.jpg",
            "../outside.jpg",
            r"..\outside.jpg",
            "link.jpg",
            "file:///files/image.jpg",
            r"C:\files\image.jpg",
        ] {
            assert!(assets.read_property_image(bad).is_none(), "{bad}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn names_from_a_wallpaper_stay_inside_the_asset_folders() {
        let dir = std::env::temp_dir().join(format!("frame-assets-{}", std::process::id()));
        let effect = dir.join("we/effects/blur/shaders");
        let scene = dir.join("scene");
        fs::create_dir_all(effect.join("sub")).unwrap();
        fs::create_dir_all(&scene).unwrap();
        for file in ["blur.vert", "blur.frag", "sub/common.h"] {
            fs::write(effect.join(file), "in").unwrap();
        }
        for file in ["out.vert", "out.frag", "out.h", "out.pkg"] {
            fs::write(dir.join(file), "out").unwrap();
        }
        let source = SceneAssetSource::from_parts(None, Some(scene.clone()), Some(dir.join("we")));
        assert!(source.read_shader_pair("blur").is_some());
        assert!(source.read_shader_include("sub/common.h").is_some());
        assert!(source.read_shader_include("sub\\common.h").is_some());
        let absolute = dir.join("out").display().to_string();
        for name in ["../../../../out", "..\\..\\..\\..\\out", &absolute] {
            assert!(source.read_shader_pair(name).is_none(), "{name}");
            assert!(
                source.read_shader_include(&format!("{name}.h")).is_none(),
                "{name}"
            );
            assert!(!source.has_project_shader(name), "{name}");
            assert!(
                find_asset_file(&scene, &format!("{name}.h")).is_none(),
                "{name}"
            );
        }

        fs::write(scene.join("Mixed Case.pkg"), "in").unwrap();
        let find = |file: &str| {
            let json = serde_json::json!({ "type": "scene", "file": file }).to_string();
            fs::write(scene.join("project.json"), json).unwrap();
            find_scene_pkg_in_dir(&scene)
        };
        let own = Some(scene.join("Mixed Case.pkg"));
        assert_eq!(find("Mixed Case.pkg"), own);
        assert_eq!(find("Mixed Case.json"), own);
        // The only package of the folder is used instead.
        assert_eq!(find("../out.pkg"), own);
        assert_eq!(find(&format!("{absolute}.pkg")), own);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn resolves_pkg_over_scene_dir_and_blocks_traversal() {
        let pkg_bytes = build_synthetic_pkg(
            "PKGV0002",
            &[
                ("scene.json", br#"{"objects":[]}"#),
                ("materials/bg.tex", b"TEXDATA"),
            ],
        );
        let pkg = PkgArchive::from_bytes(pkg_bytes).unwrap();
        let src = SceneAssetSource::from_parts(Some(pkg), None, None);

        assert_eq!(
            src.read_text("scene.json").as_deref(),
            Some(r#"{"objects":[]}"#)
        );
        assert_eq!(
            src.read_text("SCENE.JSON").as_deref(),
            Some(r#"{"objects":[]}"#)
        );
        let (path, bytes) = src.read_texture_bytes("bg").unwrap();
        assert_eq!(path, "materials/bg.tex");
        assert_eq!(bytes, b"TEXDATA");
        let (_, packed) = src.texture_bytes("BG").unwrap();
        assert!(matches!(packed, Cow::Borrowed(_)));
        assert_eq!(packed.as_ref(), bytes);
        assert_eq!(
            src.resolve_texture_path("bg").as_deref(),
            Some("materials/bg.tex")
        );
        assert_eq!(src.resolve_texture_path("missing"), None);
        assert_eq!(src.resolve_texture_path("../secret"), None);
        assert!(src.read_bytes("../secret.txt").is_none());
        assert!(src.read_bytes("C:/Windows/win.ini").is_none());
    }

    #[test]
    fn opens_custom_named_pkg_matching_project_json_file() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!("frustless_kde_gifscene_{unique}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("project.json"),
            r#"{"title":"Cable Car","type":"scene","file":"gifscene.json"}"#,
        )
        .unwrap();
        let pkg_bytes = build_synthetic_pkg("PKGV0002", &[("gifscene.json", br#"{"objects":[]}"#)]);
        fs::write(dir.join("gifscene.pkg"), pkg_bytes).unwrap();

        let src = SceneAssetSource::open(&dir, None).expect("open custom gifscene.pkg");
        assert_eq!(src.read_scene_json().as_deref(), Some(r#"{"objects":[]}"#));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn preserves_trailing_spaces_in_texture_and_model_filenames() {
        let pkg_bytes = build_synthetic_pkg(
            "PKGV0002",
            &[
                (
                    "models/Layer Name .json",
                    br#"{"material":"materials/Layer Name .json"}"#,
                ),
                ("materials/Layer Name .tex", b"SPACEDTEX"),
            ],
        );
        let pkg = PkgArchive::from_bytes(pkg_bytes).unwrap();
        let src = SceneAssetSource::from_parts(Some(pkg), None, None);

        assert!(src.read_text("models/Layer Name .json").is_some());
        let (path, bytes) = src
            .read_texture_bytes("Layer Name ")
            .expect("trailing space in texture stem must resolve");
        assert_eq!(path, "materials/Layer Name .tex");
        assert_eq!(bytes, b"SPACEDTEX");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn loose_assets_match_case_insensitively_without_discarding_exact_paths() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("frustless_kde_case_{unique}"));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("Materials")).unwrap();
        fs::create_dir(dir.join("Shaders")).unwrap();
        fs::write(dir.join("Materials/Wall Tile.tex"), b"original").unwrap();
        fs::write(dir.join("Shaders/Custom.vert"), b"vertex").unwrap();
        fs::write(dir.join("Shaders/Custom.frag"), b"fragment").unwrap();
        let src = SceneAssetSource::from_parts(None, Some(dir.clone()), None);
        let original = src.read_texture_bytes("wall tile");
        assert!(matches!(
            src.texture_bytes("wall tile"),
            Some((_, Cow::Owned(_)))
        ));
        let custom_shader = src.has_project_shader("custom");
        let pair = src.read_shader_pair("custom");

        fs::write(dir.join("Materials/wall tile.tex"), b"other").unwrap();
        let exact = src.read_bytes("Materials/Wall Tile.tex");
        let ambiguous = src.read_bytes("materials/WALL TILE.tex");
        let _ = fs::remove_dir_all(dir);

        assert_eq!(
            original,
            Some(("materials/wall tile.tex".into(), b"original".to_vec()))
        );
        assert!(custom_shader);
        assert_eq!(pair, Some(("vertex".into(), "fragment".into())));
        assert_eq!(exact, Some(b"original".to_vec()));
        assert_eq!(ambiguous, None);
    }
}
