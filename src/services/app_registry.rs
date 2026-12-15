//! In-memory registry of installed desktop applications.

use crate::platform::linux::desktop;

pub use crate::platform::linux::desktop::AppEntry;

/// In-memory registry of installed desktop applications.
#[derive(Debug, Clone, Default)]
pub struct AppRegistry {
    /// Applications sorted by display name.
    entries: Vec<AppEntry>,
}

impl AppRegistry {
    /// Discovers applications from XDG, Flatpak, and Snap desktop directories.
    pub fn discover() -> Self {
        Self {
            entries: desktop::discover_apps(),
        }
    }

    /// Returns all discovered applications.
    pub fn entries(&self) -> &[AppEntry] {
        &self.entries
    }
}
