//! Process-spawning helpers for the Qlix runtime.

use anyhow::Result;
use qlix::platform::linux::process::spawn_current_executable;
use tracing::info;

/// Spawns another Qlix process with the supplied internal arguments.
pub(crate) fn spawn_qlix_process(arguments: &[&str]) -> Result<()> {
    spawn_current_executable(arguments)?;
    info!(arguments = ?arguments, "spawned Qlix process");
    Ok(())
}
