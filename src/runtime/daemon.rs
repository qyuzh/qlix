//! Resident launcher lifecycle for single-process CPUI and split-process GPUI builds.

use std::time::{Duration, Instant};

use anyhow::Result;
#[cfg(feature = "ui-gpui")]
use qlix::services::single_instance::UiInstance;
use qlix::{
    domain::event::ControlEvent,
    services::{
        config::ConfigStore,
        hotkey::HotkeyService,
        indexing::{initial::FileIndexer, watcher::FileWatcher},
        single_instance::{AcquireResult, SingleInstance},
    },
    storage::db::IndexDatabase,
};
use tracing::{debug, info, warn};

use super::{build_runtime, init_logging, process::spawn_qlix_process};

/// Tokio worker count used by the lightweight resident daemon.
const DAEMON_WORKER_THREADS: usize = 4;
/// Worker count used while dispatching a short-lived CLI request.
const DISPATCH_WORKER_THREADS: usize = 2;
/// Maximum time spent waiting for a newly spawned daemon to accept requests.
const DAEMON_START_TIMEOUT: Duration = Duration::from_secs(5);
/// Delay between daemon startup probes.
const DAEMON_START_POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Daemon action requested by the public command-line interface.
#[derive(Debug, Clone, Copy)]
pub(crate) enum DaemonAction {
    /// Show the launcher.
    Show,
    /// Toggle the launcher.
    Toggle,
}

/// Action applied to an existing on-demand UI process.
#[cfg(feature = "ui-gpui")]
#[derive(Debug, Clone, Copy)]
enum UiAction {
    /// Show the existing launcher window.
    Show,
    /// Toggle the existing launcher window.
    Toggle,
}

/// Sends an action to the daemon, starting it first when necessary.
pub(crate) fn dispatch(action: DaemonAction, rebuild_index: bool) -> Result<()> {
    let runtime = build_runtime(DISPATCH_WORKER_THREADS)?;
    if runtime.block_on(request_daemon_action(action)).is_ok() {
        return Ok(());
    }

    let daemon_arguments: &[&str] = if rebuild_index {
        &["--hidden", "--rebuild-index"]
    } else {
        &["--hidden"]
    };
    spawn_qlix_process(daemon_arguments)?;

    let deadline = Instant::now() + DAEMON_START_TIMEOUT;
    let mut last_error = None;
    while Instant::now() < deadline {
        match runtime.block_on(request_daemon_action(action)) {
            Ok(()) => return Ok(()),
            Err(error) => last_error = Some(error),
        }
        std::thread::sleep(DAEMON_START_POLL_INTERVAL);
    }

    Err(last_error
        .unwrap_or_else(|| anyhow::anyhow!("daemon did not accept the request"))
        .context("timed out waiting for the Qlix daemon"))
}

/// Requests an action from the resident daemon.
async fn request_daemon_action(action: DaemonAction) -> Result<()> {
    match action {
        DaemonAction::Show => SingleInstance::show_existing().await,
        DaemonAction::Toggle => SingleInstance::toggle_existing().await,
    }
}

/// Runs the resident launcher for the compiled UI backend.
///
/// The default single-process CPUI build includes the CPUI event loop here;
/// optional GPUI builds run a lightweight daemon and hand off to a separate UI
/// process on demand.
pub(crate) fn run(rebuild_index: bool) -> Result<()> {
    let config_store = ConfigStore::new()?;
    let config = config_store.load();
    let _log_guard = init_logging(config_store.paths.log_file())?;
    info!(config = %config_store.config_path().display(), "starting Qlix daemon");

    let runtime = build_runtime(DAEMON_WORKER_THREADS)?;
    let (control_events, control_rx) = flume::unbounded::<ControlEvent>();
    let _instance = match runtime.block_on(SingleInstance::acquire(control_events.clone()))? {
        AcquireResult::Owner(instance) => instance,
        AcquireResult::AlreadyRunning => {
            info!("resident daemon already running");
            return Ok(());
        }
    };

    let database = runtime.block_on(IndexDatabase::open(&config_store.paths.index_file()))?;
    let hotkey = HotkeyService::new(config.hotkey.clone(), control_events);
    hotkey.spawn(runtime.handle());

    let indexer = FileIndexer::new(config.index.clone(), database.clone());
    let watcher = FileWatcher::new(config.index.clone(), database);
    runtime.spawn(async move {
        match indexer.run(rebuild_index).await {
            Ok(report) => debug!(
                entries = report.entries,
                processed = report.processed,
                "file index ready"
            ),
            Err(error) => {
                warn!(%error, "file indexing failed");
                return;
            }
        }
        if let Err(error) = watcher.run().await {
            warn!(%error, "file watcher stopped");
        }
    });

    #[cfg(all(feature = "ui-gpui", feature = "ui-cpui"))]
    if super::cpui_selected() {
        return run_cpui_resident(
            config.max_results,
            config_store.paths.index_file(),
            control_rx,
            &runtime,
        );
    }

    #[cfg(all(feature = "ui-cpui", not(feature = "ui-gpui")))]
    return run_cpui_resident(
        config.max_results,
        config_store.paths.index_file(),
        control_rx,
        &runtime,
    );

    #[cfg(feature = "ui-gpui")]
    return runtime.block_on(run_daemon_loop(control_rx));
}

/// Runs the resident CPUI application in the single-process CPUI variant.
#[cfg(feature = "ui-cpui")]
fn run_cpui_resident(
    max_results: usize,
    index_path: std::path::PathBuf,
    control_rx: flume::Receiver<ControlEvent>,
    runtime: &tokio::runtime::Runtime,
) -> Result<()> {
    info!("Qlix CPUI resident launcher ready");
    let app = qlix::cpui::CpuiApplication::new(
        max_results,
        index_path,
        control_rx,
        false,
        None,
        runtime.handle().clone(),
    );
    cpui::run_in_background(qlix::cpui::window_options(), app)
        .map_err(|error| anyhow::anyhow!("CPUI launcher failed: {error}"))
}

/// Runs the daemon event loop until the process is explicitly stopped.
#[cfg(feature = "ui-gpui")]
async fn run_daemon_loop(control_rx: flume::Receiver<ControlEvent>) -> Result<()> {
    info!("Qlix daemon ready");
    while let Ok(event) = control_rx.recv_async().await {
        match event {
            ControlEvent::Toggle => request_ui(UiAction::Toggle).await,
            ControlEvent::Show => request_ui(UiAction::Show).await,
            ControlEvent::Hide => {
                let _ = UiInstance::hide_existing().await;
            }
            ControlEvent::Quit => break,
        }
    }
    Ok(())
}

/// Applies an action to the visible UI or starts a new UI process.
#[cfg(feature = "ui-gpui")]
async fn request_ui(action: UiAction) {
    let result = match action {
        UiAction::Show => UiInstance::show_existing().await,
        UiAction::Toggle => UiInstance::toggle_existing().await,
    };
    if result.is_ok() {
        return;
    }

    if let Err(error) = spawn_qlix_process(&["--ui"]) {
        warn!(%error, "failed to start launcher UI");
    }
}
