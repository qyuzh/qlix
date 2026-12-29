//! Detached process spawning for Linux desktop helpers.

use std::{
    env,
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
};

use anyhow::{Context, Result};
use tracing::{debug, warn};

/// Resolves a command in `PATH`.
pub fn command_path(command: &str) -> Option<PathBuf> {
    env::var_os("PATH").and_then(|paths| {
        env::split_paths(&paths)
            .map(|directory| directory.join(command))
            .find(|candidate| candidate.is_file())
    })
}

/// Spawns a child process in its own process group and reaps it asynchronously.
pub fn spawn_detached(mut command: Command) -> Result<()> {
    command.process_group(0);
    // The resident daemon may itself have been launched from an editor or
    // terminal. Do not leak that parent desktop identity into newly launched
    // applications, or GLib-based single-instance apps may treat the child as
    // already belonging to the parent desktop entry.
    command.env_remove("GIO_LAUNCHED_DESKTOP_FILE");
    command.env_remove("GIO_LAUNCHED_DESKTOP_FILE_PID");
    let mut child = command.spawn()?;
    std::thread::spawn(move || {
        if let Err(error) = child.wait() {
            warn!(%error, "failed to reap launched process");
        }
    });
    debug!("spawned detached process");
    Ok(())
}

/// Spawns another instance of the current executable detached from stdio.
pub fn spawn_current_executable(arguments: &[&str]) -> Result<()> {
    let executable = env::current_exe().context("cannot resolve current Qlix executable")?;
    let mut command = Command::new(&executable);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    spawn_detached(command).with_context(|| format!("cannot start {}", executable.display()))
}
