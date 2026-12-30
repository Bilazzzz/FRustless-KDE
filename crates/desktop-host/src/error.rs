//! Error types for `frame-desktop-host`.

use std::fmt;

/// Errors returned by desktop host Wayland and embedding operations.
#[derive(Debug)]
pub enum DesktopHostError {
    /// No active display monitors were enumerated.
    NoMonitorsFound,
    /// The named feature has no implementation on this operating system yet.
    Unsupported(&'static str),
    /// A Wayland connection, protocol or dispatch step failed.
    Wayland(String),
}

impl fmt::Display for DesktopHostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoMonitorsFound => write!(f, "No active display monitors found"),
            Self::Unsupported(feature) => write!(f, "{feature} is not supported on Linux yet"),
            Self::Wayland(reason) => write!(f, "Wayland error: {reason}"),
        }
    }
}

impl std::error::Error for DesktopHostError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        None
    }
}

/// Convenience result alias for `frame-desktop-host`.
pub type Result<T> = std::result::Result<T, DesktopHostError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_displays_linux_message() {
        assert_eq!(
            DesktopHostError::Unsupported("desktop host").to_string(),
            "desktop host is not supported on Linux yet"
        );
    }

    #[test]
    fn wayland_error_displays_the_reason() {
        assert_eq!(
            DesktopHostError::Wayland("no compositor".to_owned()).to_string(),
            "Wayland error: no compositor"
        );
    }
}
