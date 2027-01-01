//! Wayland surfaces, input and lifecycle for the Plasma wallpaper plugin.

mod backend;
mod event;
mod host;
mod kwin;
mod monitor;
mod pointer;
mod process;
mod signals;
mod system;
mod threads;
mod toplevel;
mod tray;
mod wayland;
mod window;

use std::fmt;

pub use event::{NamedEvent, signal_named_event};
pub use host::{DesktopHost, compositor_connection_lost};
pub use monitor::{enumerate_monitors, watch_outputs};
pub use process::{
    lower_process_priority_below_normal, lower_process_tree_priority_below_normal,
    trim_process_tree_working_sets, trim_process_working_set,
};
pub use tray::{SystemTrayIcon, set_tray_wake_handler, take_tray_activation_token};
pub use window::WallpaperWindow;

// A full AF_UNIX listen backlog is a failed connection attempt, not a reason to stall startup.
fn connect_unix(path: &std::path::Path) -> std::io::Result<std::os::unix::net::UnixStream> {
    use rustix::net::{self, AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
    use std::os::unix::net::UnixStream;

    let fd = net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::NONBLOCK | SocketFlags::CLOEXEC,
        None,
    )?;
    net::connect(&fd, &SocketAddrUnix::new(path)?)?;
    let socket = UnixStream::from(fd);
    socket.set_nonblocking(false)?;
    Ok(socket)
}

/// Embedding strategy a Linux desktop host can use to place wallpaper windows behind the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbeddingMode {
    /// A private Wayland display inside the Plasma wallpaper plugin.
    Plasma,
}

/// Resolved target where wallpaper windows are placed on Linux, created by [`DesktopHost`].
#[derive(Debug, Clone)]
pub struct DesktopEmbedTarget {
    /// Selected strategy.
    pub mode: EmbeddingMode,
    /// Wayland socket for web views when the shell hosts a private compositor.
    pub private_display: Option<String>,
    /// Diagnostic snapshot captured during probe.
    pub snapshot: DesktopHierarchySnapshot,
}

/// Diagnostic description of how the Linux host places wallpaper windows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopHierarchySnapshot {
    /// Human-readable name of the selected backend.
    backend: String,
}

impl DesktopHierarchySnapshot {
    /// Creates a snapshot naming the selected backend.
    pub(crate) fn new(backend: impl Into<String>) -> Self {
        Self {
            backend: backend.into(),
        }
    }
}

impl fmt::Display for DesktopHierarchySnapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Wayland desktop host, backend: {}", self.backend)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_names_the_backend() {
        assert_eq!(
            DesktopHierarchySnapshot::new("KDE Plasma wallpaper plugin").to_string(),
            "Wayland desktop host, backend: KDE Plasma wallpaper plugin"
        );
    }
}
