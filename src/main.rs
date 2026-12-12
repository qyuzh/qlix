//! Binary entry point for `qlix`.

use std::{
    env,
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use qlix::{
    app,
    domain::{
        event::{AppEvent, ControlEvent},
        model::IndexStatus,
    },
    services::{
        config::ConfigStore,
        file_index::FileIndexer,
        hotkey::HotkeyService,
        single_instance::{AcquireResult, SingleInstance, UiAcquireResult, UiInstance},
        watcher::FileWatcher,
    },
    storage::db::IndexDatabase,
};
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

/// Number of Tokio worker threads used by the lightweight resident daemon.
const DAEMON_WORKER_THREADS: usize = 4;
/// Number of Tokio worker threads used by the short-lived UI process.
const UI_WORKER_THREADS: usize = 2;
/// Maximum time spent waiting for a newly spawned daemon to accept requests.
const DAEMON_START_TIMEOUT: Duration = Duration::from_secs(5);
/// Delay between daemon startup probes.
const DAEMON_START_POLL_INTERVAL: Duration = Duration::from_millis(50);
/// Command-line arguments.
#[derive(Debug, Default)]
struct Args {
    /// Run the lightweight resident daemon without starting GPUI.
    hidden: bool,
    /// Run the internal on-demand GPUI process.
    ui: bool,
    /// Toggle an existing launcher, starting the daemon if necessary.
    toggle: bool,
    /// Rebuild the file index from scratch.
    rebuild_index: bool,
    /// Print usage and exit.
    help: bool,
}

/// Daemon action requested by the public command-line interface.
#[derive(Debug, Clone, Copy)]
enum DaemonAction {
    /// Show the launcher.
    Show,
    /// Toggle the launcher.
    Toggle,
}

/// Action applied to an existing on-demand UI process.
#[derive(Debug, Clone, Copy)]
enum UiAction {
    /// Show the existing launcher window.
    Show,
    /// Toggle the existing launcher window.
    Toggle,
}

impl Args {
    /// Parses supported command-line arguments.
    fn parse() -> Self {
        let mut args = Self::default();
        for argument in env::args().skip(1) {
            match argument.as_str() {
                "--hidden" => args.hidden = true,
                "--ui" => args.ui = true,
                "--toggle" => args.toggle = true,
                "--rebuild-index" => args.rebuild_index = true,
                "--help" | "-h" => args.help = true,
                _ => warn!(argument, "ignoring unknown argument"),
            }
        }
        args
    }
}

/// Prints command-line help.
fn print_help() {
    println!(
        "qlix\n\n\
         Usage: qlix [--toggle] [--rebuild-index]\n\
         Internal: qlix --hidden | --ui\n\n\
         Options:\n\
           --hidden          Run only the resident background daemon\n\
           --ui              Run the short-lived launcher UI process\n\
           --toggle          Toggle the launcher\n\
           --rebuild-index   Rebuild the file index when starting the daemon\n\
           -h, --help        Show this help"
    );
}

/// Initializes tracing and returns the non-blocking writer guard.
fn init_logging(log_file: PathBuf) -> Result<tracing_appender::non_blocking::WorkerGuard> {
    let file_appender = tracing_appender::rolling::never(
        log_file
            .parent()
            .unwrap_or_else(|| std::path::Path::new(".")),
        log_file
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("launcher.log"),
    );
    let (writer, guard) = tracing_appender::non_blocking(file_appender);
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_target(false)
        .init();
    Ok(guard)
}

/// Builds a bounded Tokio runtime for the selected process mode.
fn build_runtime(worker_threads: usize) -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(worker_threads)
        .enable_all()
        .build()
        .context("cannot build Tokio runtime")
}

/// Runs the requested public command.
fn run() -> Result<()> {
    let args = Args::parse();
    if args.help {
        print_help();
        return Ok(());
    }

    if args.ui {
        if args.hidden || args.toggle {
            bail!("--ui cannot be combined with --hidden or --toggle");
        }
        return run_ui();
    }

    if args.hidden {
        if args.toggle {
            bail!("--hidden cannot be combined with --toggle");
        }
        return run_daemon(args.rebuild_index);
    }

    let action = if args.toggle {
        DaemonAction::Toggle
    } else {
        DaemonAction::Show
    };
    dispatch_daemon_action(action, args.rebuild_index)
}

/// Sends an action to the daemon, starting it first when necessary.
fn dispatch_daemon_action(action: DaemonAction, rebuild_index: bool) -> Result<()> {
    let runtime = build_runtime(UI_WORKER_THREADS)?;
    if runtime.block_on(request_daemon_action(action)).is_ok() {
        return Ok(());
    }

    let daemon_arguments: &[&str] = if rebuild_index {
        &["--hidden", "--rebuild-index"]
    } else {
        &["--hidden"]
    };
    spawn_qlix_process(daemon_arguments)?;

    let deadline = std::time::Instant::now() + DAEMON_START_TIMEOUT;
    let mut last_error = None;
    while std::time::Instant::now() < deadline {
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

/// Runs the lightweight resident daemon without initializing GPUI.
fn run_daemon(rebuild_index: bool) -> Result<()> {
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

    let (status_events, status_rx) = flume::unbounded::<AppEvent>();
    drop(status_rx);
    let indexer = FileIndexer::new(
        config.index.clone(),
        database.clone(),
        status_events.clone(),
    );
    let watcher = FileWatcher::new(config.index.clone(), database);
    runtime.spawn(async move {
        if let Err(error) = indexer.run(rebuild_index).await {
            warn!(%error, "file indexing failed");
            return;
        }
        if let Err(error) = watcher.run().await {
            warn!(%error, "file watcher stopped");
        }
    });

    runtime.block_on(run_daemon_loop(control_rx))
}

/// Runs the daemon event loop until the process is explicitly stopped.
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

/// Runs the short-lived GPUI launcher process.
fn run_ui() -> Result<()> {
    let config_store = ConfigStore::new()?;
    let config = config_store.load();
    let _log_guard = init_logging(config_store.paths.log_file())?;
    info!("starting Qlix UI");

    let runtime = build_runtime(UI_WORKER_THREADS)?;
    let (control_events, control_rx) = flume::unbounded::<ControlEvent>();
    let _ui_instance = match runtime.block_on(UiInstance::acquire(control_events.clone()))? {
        UiAcquireResult::Owner(instance) => instance,
        UiAcquireResult::AlreadyRunning => {
            runtime.block_on(UiInstance::toggle_existing())?;
            return Ok(());
        }
    };

    let database = runtime.block_on(IndexDatabase::open(&config_store.paths.index_file()))?;
    let count_database = database.clone();
    let services = app::build_services(&config, database);
    let (ui_events, ui_event_rx) = flume::unbounded::<AppEvent>();
    let entries = runtime.block_on(count_database.count()).unwrap_or(0);
    let _ = ui_events.send(AppEvent::IndexStatus(IndexStatus::Ready { entries }));

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .with_quit_mode(gpui_kit::QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            app::bind_keys(cx);
            app::start_ui(
                cx,
                services,
                ui_events,
                ui_event_rx,
                control_events,
                control_rx,
                Duration::from_secs(config.ui_warm_timeout_secs),
            );
        });

    drop(runtime);
    Ok(())
}

/// Spawns another Qlix process detached from the caller's stdio and process group.
fn spawn_qlix_process(arguments: &[&str]) -> Result<()> {
    let executable = env::current_exe().context("cannot resolve current Qlix executable")?;
    let mut command = Command::new(&executable);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command.process_group(0);
    let mut child = command
        .spawn()
        .with_context(|| format!("cannot start {}", executable.display()))?;
    std::thread::spawn(move || {
        if let Err(error) = child.wait() {
            warn!(%error, "failed to reap Qlix child process");
        }
    });
    info!(arguments = ?arguments, "spawned Qlix process");
    Ok(())
}

/// Runs the binary and reports startup errors to the caller.
fn main() -> Result<()> {
    run()
}
