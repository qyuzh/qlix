//! On-demand CPUI launcher process startup.

use std::time::Duration;

use anyhow::Result;
use qlix::{
    domain::event::ControlEvent,
    services::{
        config::ConfigStore,
        single_instance::{UiAcquireResult, UiInstance},
    },
};
use tracing::info;

use super::{build_runtime, init_logging};

/// Tokio worker count used by the short-lived UI process.
const UI_WORKER_THREADS: usize = 2;

/// Runs the short-lived CPUI launcher process.
pub(crate) fn run() -> Result<()> {
    let config_store = ConfigStore::new()?;
    let config = config_store.load();
    let _log_guard = init_logging(config_store.paths.log_file())?;
    info!("starting Qlix CPUI UI");

    let runtime = build_runtime(UI_WORKER_THREADS)?;
    let (control_events, control_rx) = flume::unbounded::<ControlEvent>();
    let _ui_instance = match runtime.block_on(UiInstance::acquire(control_events))? {
        UiAcquireResult::Owner(instance) => instance,
        UiAcquireResult::AlreadyRunning => {
            runtime.block_on(UiInstance::toggle_existing())?;
            return Ok(());
        }
    };

    let app = qlix::cpui::CpuiApplication::new(
        config.max_results,
        config_store.paths.index_file(),
        control_rx,
        true,
        Some(Duration::from_secs(config.ui_warm_timeout_secs)),
        runtime.handle().clone(),
    );

    cpui::run_in_background(qlix::cpui::window_options(), app)
        .map_err(|error| anyhow::anyhow!("CPUI launcher failed: {error}"))?;

    drop(runtime);
    Ok(())
}
