//! In-memory registry of installed desktop applications.

use std::{
    path::PathBuf,
    sync::{Arc, RwLock},
};

use crate::platform::linux::desktop;

pub use crate::platform::linux::desktop::AppEntry;

/// Mutable application snapshot shared by cloned registries.
#[derive(Debug)]
struct RegistryState {
    /// Sorted application entries currently visible to search.
    entries: Arc<[AppEntry]>,
    /// Fingerprint of the desktop files that produced `entries`.
    fingerprint: desktop::DesktopAppsFingerprint,
}

/// In-memory registry of installed desktop applications.
///
/// Clones share the same snapshot. Background searches refresh the registry
/// when desktop files change, so applications installed after process startup
/// become searchable without a restart.
#[derive(Debug, Clone)]
pub struct AppRegistry {
    /// Application directories captured when the registry was created.
    directories: Arc<[PathBuf]>,
    /// Shared, replaceable application snapshot.
    state: Arc<RwLock<RegistryState>>,
}

impl Default for AppRegistry {
    /// Creates an empty registry that does not scan any directories.
    fn default() -> Self {
        Self {
            directories: Arc::from([]),
            state: Arc::new(RwLock::new(RegistryState {
                entries: Arc::from([]),
                fingerprint: Vec::new(),
            })),
        }
    }
}

impl AppRegistry {
    /// Discovers applications from XDG, Flatpak, and Snap desktop directories.
    pub fn discover() -> Self {
        Self::from_directories(desktop::desktop_dirs())
    }

    /// Creates a registry backed by explicit application directories.
    ///
    /// This test-only constructor avoids mutating process-wide XDG
    /// environment variables in parallel unit tests.
    #[cfg(test)]
    pub(crate) fn discover_from_dirs(directories: Vec<PathBuf>) -> Self {
        Self::from_directories(directories)
    }

    /// Creates a registry from a fixed list of application directories.
    fn from_directories(directories: Vec<PathBuf>) -> Self {
        let directories: Arc<[PathBuf]> = directories.into();
        let fingerprint = desktop::desktop_apps_fingerprint(&directories);
        let entries: Arc<[AppEntry]> = desktop::discover_apps_from_dirs(&directories).into();
        Self {
            directories,
            state: Arc::new(RwLock::new(RegistryState {
                entries,
                fingerprint,
            })),
        }
    }

    /// Rescans desktop directories only when the application files changed.
    ///
    /// This lightweight check is intended for background worker threads; calls
    /// made when nothing changed perform directory metadata reads without
    /// reparsing desktop entries or resolving icons.
    pub(crate) fn refresh_if_changed(&self) {
        let initial = desktop::desktop_apps_fingerprint(&self.directories);
        {
            let state = self
                .state
                .read()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if state.fingerprint == initial {
                return;
            }
        }

        let mut state = self
            .state
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let current = desktop::desktop_apps_fingerprint(&self.directories);
        if state.fingerprint == current {
            return;
        }

        state.entries = desktop::discover_apps_from_dirs(&self.directories).into();
        state.fingerprint = current;
    }

    /// Returns a cheap snapshot of the currently discovered applications.
    pub fn snapshot(&self) -> Arc<[AppEntry]> {
        let state = self
            .state
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Arc::clone(&state.entries)
    }
}
