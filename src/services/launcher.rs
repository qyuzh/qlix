//! Application and file launch operations.

use std::{
    env,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail};
use tracing::{debug, warn};

use crate::domain::model::{ItemKind, SearchItem};

/// Launches desktop applications and opens files.
#[derive(Debug, Clone)]
pub struct LauncherService {
    /// Resolved `gio` executable.
    gio: Option<PathBuf>,
    /// Resolved terminal executable.
    terminal: Option<PathBuf>,
}

impl LauncherService {
    /// Creates a launcher service and resolves optional helper executables.
    pub fn new() -> Self {
        Self {
            gio: command_path("gio"),
            terminal: env::var_os("TERMINAL")
                .map(PathBuf::from)
                .filter(|path| path.is_file())
                .or_else(|| command_path("xdg-terminal-exec"))
                .or_else(|| command_path("gnome-terminal"))
                .or_else(|| command_path("konsole"))
                .or_else(|| command_path("xterm")),
        }
    }

    /// Launches a search result.
    pub fn launch_item(&self, item: &SearchItem) -> Result<()> {
        match item.kind {
            ItemKind::Application => self.launch_desktop_path(&item.target),
            ItemKind::File | ItemKind::Directory => self.open_path(&item.target),
        }
    }

    /// Reveals a search result in the file manager.
    pub fn reveal_item(&self, item: &SearchItem) -> Result<()> {
        if item.kind == ItemKind::Application {
            return self.open_path(item.target.parent().unwrap_or(Path::new("/")));
        }
        self.open_path(item.target.parent().unwrap_or(Path::new("/")))
    }

    /// Launches a desktop file through `gio`, falling back to its `Exec` value.
    pub fn launch_desktop_path(&self, desktop_path: &Path) -> Result<()> {
        if let Some(gio) = &self.gio {
            let mut command = Command::new(gio);
            command.arg("launch").arg(desktop_path);
            return spawn_detached(command)
                .with_context(|| format!("gio launch {}", desktop_path.display()));
        }

        let contents = std::fs::read_to_string(desktop_path)
            .with_context(|| format!("cannot read {}", desktop_path.display()))?;
        let app = crate::services::app_registry::parse_desktop_entry(desktop_path, &contents)
            .with_context(|| format!("cannot parse {}", desktop_path.display()))?;
        self.launch_exec(&app)
    }

    /// Opens a file or directory using the desktop's default handler.
    pub fn open_path(&self, path: &Path) -> Result<()> {
        if let Some(gio) = &self.gio {
            let mut command = Command::new(gio);
            command.arg("open").arg(path);
            return spawn_detached(command).with_context(|| format!("gio open {}", path.display()));
        }

        let xdg_open = command_path("xdg-open").context("neither gio nor xdg-open is available")?;
        let mut command = Command::new(xdg_open);
        command.arg(path);
        spawn_detached(command).with_context(|| format!("xdg-open {}", path.display()))
    }

    /// Launches a parsed desktop entry without using a shell.
    fn launch_exec(&self, app: &crate::services::app_registry::AppEntry) -> Result<()> {
        let Some(exec) = app.exec.as_deref() else {
            bail!("desktop entry has no Exec field");
        };
        let mut parts = shlex::split(exec).context("invalid Exec field")?;
        if parts.is_empty() {
            bail!("desktop entry has an empty Exec field");
        }

        let program = parts.remove(0);
        let expanded = expand_field_codes(parts, app);
        if app.terminal {
            return self.launch_in_terminal(&program, &expanded);
        }

        let mut command = Command::new(program);
        command.args(expanded);
        spawn_detached(command)
    }

    /// Launches a command inside a terminal.
    fn launch_in_terminal(&self, program: &str, args: &[String]) -> Result<()> {
        let terminal = self
            .terminal
            .as_ref()
            .context("desktop entry requires a terminal but none was found")?;
        let terminal_name = terminal
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let mut command = Command::new(terminal);
        match terminal_name {
            "xdg-terminal-exec" => {
                command.arg(program).args(args);
            }
            "gnome-terminal" => {
                command.arg("--").arg(program).args(args);
            }
            "konsole" | "xterm" => {
                command.arg("-e").arg(program).args(args);
            }
            _ => {
                command.arg("-e").arg(program).args(args);
            }
        }
        spawn_detached(command)
    }
}

impl Default for LauncherService {
    /// Creates a launcher service with default executable discovery.
    fn default() -> Self {
        Self::new()
    }
}

/// Expands the subset of desktop-entry field codes needed by the fallback
/// launcher.
fn expand_field_codes(
    args: Vec<String>,
    app: &crate::services::app_registry::AppEntry,
) -> Vec<String> {
    let mut expanded = Vec::new();
    for arg in args {
        let arg = arg
            .replace("%c", &app.name)
            .replace("%k", &app.desktop_path.to_string_lossy())
            .replace("%i", "")
            .replace("%f", "")
            .replace("%F", "")
            .replace("%u", "")
            .replace("%U", "");
        if !arg.is_empty() {
            expanded.push(arg);
        }
    }
    expanded
}

/// Spawns a child process in its own process group and reaps it asynchronously.
fn spawn_detached(mut command: Command) -> Result<()> {
    command.process_group(0);
    let mut child = command.spawn()?;
    std::thread::spawn(move || {
        if let Err(error) = child.wait() {
            warn!(%error, "failed to reap launched process");
        }
    });
    debug!("spawned detached process");
    Ok(())
}

/// Resolves a command in `PATH`.
fn command_path(command: &str) -> Option<PathBuf> {
    env::var_os("PATH").and_then(|paths| {
        env::split_paths(&paths)
            .map(|directory| directory.join(command))
            .find(|candidate| candidate.is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::app_registry::AppEntry;

    /// Verifies common desktop-entry field-code expansion.
    #[test]
    fn expands_common_field_codes() {
        let app = AppEntry {
            id: "firefox".to_string(),
            name: "Firefox".to_string(),
            comment: String::new(),
            icon_name: None,
            icon: None,
            desktop_path: PathBuf::from("/tmp/firefox.desktop"),
            exec: Some("firefox %u".to_string()),
            terminal: false,
            keywords: Vec::new(),
        };
        let expanded = expand_field_codes(vec!["%c".to_string(), "%k".to_string()], &app);
        assert_eq!(expanded, vec!["Firefox", "/tmp/firefox.desktop"]);
    }
}
