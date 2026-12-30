//! Fading from the previous wallpaper (#181): the new worker shows the picture of the old one in
//! its windows, and lets it dissolve once its own first frame is there.

use frame_desktop_host::DesktopHost;

/// The argument that names the folder with the pictures.
pub(crate) const FADE_FROM: &str = "--fade-from";

/// Wayland and X11 have no window to lay the picture over.
pub(crate) struct Transition;

impl Transition {
    pub(crate) fn show(_args: &[String], _host: &DesktopHost) -> Self {
        Self
    }

    pub(crate) fn begin(&mut self) {}

    pub(crate) fn tick(&mut self) {}
}
