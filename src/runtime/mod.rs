//! Runtime composition and process-mode dispatch for the Qlix binary.

mod cli;
#[cfg(feature = "ui-cpui")]
mod cpui_ui_process;
mod daemon;
#[cfg(feature = "ui-gpui")]
mod gpui_ui_process;
mod process;
mod ui_process;

use std::path::PathBuf;

use anyhow::{Context, Result};
use tracing_subscriber::EnvFilter;

use cli::Command;

/// Returns whether the compiled feature set selects the CPUI backend.
///
/// A CPUI-only build always selects CPUI. When both features are enabled for
/// development, `QLIX_UI_BACKEND=gpui` selects GPUI and otherwise CPUI is used.
pub(crate) fn cpui_selected() -> bool {
    #[cfg(all(feature = "ui-gpui", feature = "ui-cpui"))]
    {
        std::env::var_os("QLIX_UI_BACKEND").as_deref() != Some(std::ffi::OsStr::new("gpui"))
    }
    #[cfg(all(feature = "ui-cpui", not(feature = "ui-gpui")))]
    {
        true
    }
    #[cfg(not(feature = "ui-cpui"))]
    {
        false
    }
}

/// Runs the requested Qlix process mode.
pub fn run() -> Result<()> {
    match cli::parse()? {
        Command::Help => {
            cli::print_help();
            Ok(())
        }
        Command::Ui => ui_process::run(),
        Command::Daemon { rebuild_index } => daemon::run(rebuild_index),
        Command::Show { rebuild_index } => {
            daemon::dispatch(daemon::DaemonAction::Show, rebuild_index)
        }
        Command::Toggle { rebuild_index } => {
            daemon::dispatch(daemon::DaemonAction::Toggle, rebuild_index)
        }
    }
}

/// Builds a bounded Tokio runtime for the selected process mode.
pub(crate) fn build_runtime(worker_threads: usize) -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(worker_threads)
        .enable_all()
        .build()
        .context("cannot build Tokio runtime")
}

/// Initializes tracing and returns the non-blocking writer guard.
pub(crate) fn init_logging(
    log_file: PathBuf,
) -> Result<tracing_appender::non_blocking::WorkerGuard> {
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
