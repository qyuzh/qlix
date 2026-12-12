//! Configuration and XDG path discovery.

use std::{fs, path::PathBuf};

use anyhow::{Context, Result};
use directories::ProjectDirs;
use tracing::{info, warn};

use crate::domain::config::AppConfig;

/// Resolved XDG paths used by the launcher.
#[derive(Debug, Clone)]
pub struct AppPaths {
    /// Directory containing `config.toml`.
    pub config_dir: PathBuf,
    /// Directory containing the rebuildable SQLite index.
    pub cache_dir: PathBuf,
    /// Directory containing logs.
    pub state_dir: PathBuf,
}

impl AppPaths {
    /// Discovers the platform-specific application directories.
    pub fn discover() -> Result<Self> {
        let project = ProjectDirs::from("io", "github", "ubuntu-launcher")
            .context("cannot determine XDG application directories")?;
        Ok(Self {
            config_dir: project.config_dir().to_path_buf(),
            cache_dir: project.cache_dir().to_path_buf(),
            state_dir: project
                .state_dir()
                .map(PathBuf::from)
                .unwrap_or_else(|| project.data_dir().join("state")),
        })
    }

    /// Returns the configuration file path.
    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    /// Returns the SQLite index path.
    pub fn index_file(&self) -> PathBuf {
        self.cache_dir.join("index.sqlite3")
    }

    /// Returns the log file path.
    pub fn log_file(&self) -> PathBuf {
        self.state_dir.join("launcher.log")
    }

    /// Ensures all application directories exist.
    pub fn ensure_directories(&self) -> Result<()> {
        for directory in [&self.config_dir, &self.cache_dir, &self.state_dir] {
            fs::create_dir_all(directory)
                .with_context(|| format!("cannot create {}", directory.display()))?;
        }
        Ok(())
    }
}

/// Loads and persists [`AppConfig`].
#[derive(Debug, Clone)]
pub struct ConfigStore {
    /// Resolved XDG paths.
    pub paths: AppPaths,
}

impl ConfigStore {
    /// Creates a configuration store using the current user's XDG paths.
    pub fn new() -> Result<Self> {
        let paths = AppPaths::discover()?;
        paths.ensure_directories()?;
        Ok(Self { paths })
    }

    /// Loads configuration, creating a default file when it does not exist.
    ///
    /// Invalid TOML falls back to defaults so a broken configuration cannot
    /// prevent the launcher from starting.
    pub fn load(&self) -> AppConfig {
        let path = self.paths.config_file();
        if !path.exists() {
            let config = AppConfig::default();
            if let Err(error) = self.write(&config) {
                warn!(%error, path = %path.display(), "failed to write default config");
            }
            return config;
        }

        match fs::read_to_string(&path) {
            Ok(contents) => match toml::from_str::<AppConfig>(&contents) {
                Ok(config) => {
                    info!(path = %path.display(), "loaded configuration");
                    config
                }
                Err(error) => {
                    warn!(%error, path = %path.display(), "invalid configuration; using defaults");
                    AppConfig::default()
                }
            },
            Err(error) => {
                warn!(%error, path = %path.display(), "cannot read configuration; using defaults");
                AppConfig::default()
            }
        }
    }

    /// Writes configuration as pretty TOML.
    pub fn write(&self, config: &AppConfig) -> Result<()> {
        let path = self.paths.config_file();
        let contents = toml::to_string_pretty(config).context("cannot serialize configuration")?;
        fs::write(&path, contents).with_context(|| format!("cannot write {}", path.display()))
    }

    /// Returns the configuration path.
    pub fn config_path(&self) -> PathBuf {
        self.paths.config_file()
    }
}
