//! Configuration models.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Top-level launcher configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// Global shortcut trigger in XDG shortcuts syntax.
    pub hotkey: String,
    /// Maximum number of results returned by a query.
    pub max_results: usize,
    /// Whether the launcher hides when the window loses focus.
    pub hide_on_focus_lost: bool,
    /// Seconds to keep a separate UI process warm after the launcher hides.
    ///
    /// This applies to GPUI builds and the standalone CPUI `--ui` process. The
    /// default single-process CPUI build keeps its resident process alive and
    /// only closes the window, releasing the software framebuffer.
    pub ui_warm_timeout_secs: u64,
    /// File indexing settings.
    pub index: IndexConfig,
}

impl Default for AppConfig {
    /// Returns the default launcher configuration.
    fn default() -> Self {
        Self {
            hotkey: "<Super>space".to_string(),
            max_results: 80,
            hide_on_focus_lost: true,
            ui_warm_timeout_secs: 30,
            index: IndexConfig::default(),
        }
    }
}

/// Filesystem indexing settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct IndexConfig {
    /// Roots scanned by the file indexer.
    pub roots: Vec<PathBuf>,
    /// Path-component exclusions.
    pub exclude: Vec<String>,
    /// Whether the walker should respect Git ignore files.
    pub respect_gitignore: bool,
    /// Whether symbolic links should be followed.
    pub follow_symlinks: bool,
    /// Maximum directory depth relative to each root.
    pub max_depth: usize,
}

impl Default for IndexConfig {
    /// Returns the default index configuration.
    fn default() -> Self {
        Self {
            roots: default_roots(),
            exclude: default_excludes(),
            respect_gitignore: false,
            follow_symlinks: false,
            max_depth: 64,
        }
    }
}

/// Returns the default index roots.
pub fn default_roots() -> Vec<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .into_iter()
        .collect()
}

/// Returns the built-in exclusion list.
pub fn default_excludes() -> Vec<String> {
    [
        ".git",
        ".hg",
        ".svn",
        "target",
        "node_modules",
        ".cache",
        ".local/share/Trash",
        ".npm",
        ".yarn",
        ".pnpm-store",
        ".local/share/pnpm/store",
        ".bun",
        ".deno",
        ".next",
        ".nuxt",
        ".turbo",
        ".parcel-cache",
        ".vite",
        ".vscode",
        ".idea",
        "__pycache__",
        ".venv",
        "venv",
        ".pytest_cache",
        ".mypy_cache",
        ".ruff_cache",
        ".tox",
        ".nox",
        "dist",
        "build",
        ".gradle",
        ".m2",
        ".cargo/registry",
        ".cargo/git",
        ".rustup",
        "go/pkg/mod",
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::domain::query::path_has_excluded_component;

    /// Verifies that common package-manager caches are excluded from the default index.
    #[test]
    fn default_excludes_package_manager_caches() {
        let excludes = default_excludes();
        for path in [
            "/home/user/.npm/_cacache/index-v5/cache",
            "/home/user/.yarn/cache/pkg.zip",
            "/home/user/.cargo/git/checkouts/project",
            "/home/user/go/pkg/mod/example.com/module",
            "/home/user/.vscode/settings.json",
            "/home/user/.idea/workspace.xml",
        ] {
            assert!(
                path_has_excluded_component(Path::new(path), &excludes),
                "{path} should be excluded"
            );
        }
    }
}
