//! Persistent host-side storage. The isolated Qt browser profile is memory only.
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

/// Returns `base/frustless-kde/webview-wallpaper/<id>`, falling back to the temporary directory.
fn storage_dir(base: Option<PathBuf>, id: &str) -> PathBuf {
    base.unwrap_or_else(std::env::temp_dir)
        .join("frustless-kde")
        .join("webview-wallpaper")
        .join(id)
}

/// Returns the data directory of wallpaper `id`, creating it.
pub(super) fn data_dir(id: &str) -> PathBuf {
    let dir = storage_dir(frame_scene::linux_paths::data_home(), id);
    private_dir(&dir);
    dir
}

/// Creates `dir` (and parents) readable by this user only.
pub(super) fn private_dir(dir: &Path) {
    if let Err(err) = fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
    {
        tracing::warn!(error = %err, dir = %dir.display(), "cannot create a web storage directory");
    }
}
