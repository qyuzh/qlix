//! Binary entry point for `ubuntu-launcher`.

use std::path::PathBuf;

use anyhow::{Context, Result};
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;
use ubuntu_launcher::{
    app,
    domain::event::{AppEvent, ControlEvent},
    services::{
        config::ConfigStore,
        file_index::FileIndexer,
        hotkey::HotkeyService,
        single_instance::{AcquireResult, SingleInstance},
        watcher::FileWatcher,
    },
    storage::db::IndexDatabase,
};

/// Command-line arguments.
#[derive(Debug, Default)]
struct Args {
    /// Start with the launcher window hidden.
    hidden: bool,
    /// Toggle an existing instance, or start one if none exists.
    toggle: bool,
    /// Rebuild the file index from scratch.
    rebuild_index: bool,
    /// Print usage and exit.
    help: bool,
}

impl Args {
    /// Parses supported command-line arguments.
    fn parse() -> Self {
        let mut args = Self::default();
        for argument in std::env::args().skip(1) {
            match argument.as_str() {
                "--hidden" => args.hidden = true,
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
        "ubuntu-launcher\n\n\
         Usage: ubuntu-launcher [--hidden] [--toggle]\n\n\
         Options:\n\
           --hidden   Start with the launcher hidden\n\
           --toggle   Toggle an existing launcher instance\n\
           --rebuild-index Rebuild the file index from scratch\n\
           -h, --help Show this help"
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

/// Runs the resident launcher.
fn run() -> Result<()> {
    let args = Args::parse();
    if args.help {
        print_help();
        return Ok(());
    }

    let config_store = ConfigStore::new()?;
    let config = config_store.load();
    let _log_guard = init_logging(config_store.paths.log_file())?;
    info!(config = %config_store.config_path().display(), "starting ubuntu-launcher");

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .context("cannot build Tokio runtime")?;
    let (ui_events, ui_event_rx) = flume::unbounded::<AppEvent>();
    let (control_events, control_rx) = flume::unbounded::<ControlEvent>();

    let instance = match runtime.block_on(SingleInstance::acquire(control_events.clone())) {
        Ok(AcquireResult::Owner(instance)) => Some(instance),
        Ok(AcquireResult::AlreadyRunning) => {
            if args.toggle {
                runtime.block_on(SingleInstance::toggle_existing())?;
            }
            return Ok(());
        }
        Err(error) => {
            warn!(%error, "D-Bus single-instance service unavailable");
            None
        }
    };

    let database = runtime.block_on(IndexDatabase::open(&config_store.paths.index_file()))?;
    let services = app::build_services(&config, database.clone());

    let hotkey = HotkeyService::new(config.hotkey.clone(), control_events.clone());
    hotkey.spawn(runtime.handle());

    let indexer = FileIndexer::new(config.index.clone(), database.clone(), ui_events.clone());
    let watcher = FileWatcher::new(config.index.clone(), database, ui_events.clone());
    let rebuild_index = args.rebuild_index;
    runtime.spawn(async move {
        if let Err(error) = indexer.run(rebuild_index).await {
            warn!(%error, "file indexing failed");
            return;
        }
        if let Err(error) = watcher.run().await {
            warn!(%error, "file watcher stopped");
        }
    });

    let initially_visible = !args.hidden || args.toggle;
    let _instance = instance;
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .with_quit_mode(gpui_kit::QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            app::bind_keys(cx);
            app::start_controller(
                cx,
                services,
                ui_events,
                ui_event_rx,
                control_events,
                control_rx,
                initially_visible,
            );
        });

    drop(runtime);
    Ok(())
}

/// Runs the binary and reports startup errors to the caller.
fn main() -> Result<()> {
    run()
}
