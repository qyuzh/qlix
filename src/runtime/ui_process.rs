//! On-demand GPUI launcher process startup.

use std::time::Duration;

use anyhow::Result;
use qlix::{
    app,
    domain::{
        event::{AppEvent, ControlEvent},
        model::IndexStatus,
    },
    services::{
        config::ConfigStore,
        single_instance::{UiAcquireResult, UiInstance},
    },
    storage::db::IndexDatabase,
};
use tracing::info;

use super::{build_runtime, init_logging};

/// Tokio worker count used by the short-lived UI process.
const UI_WORKER_THREADS: usize = 2;

/// Runs the short-lived GPUI launcher process.
pub(crate) fn run() -> Result<()> {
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
    let warm_timeout = Duration::from_secs(config.ui_warm_timeout_secs);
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
                warm_timeout,
            );
        });

    drop(runtime);
    Ok(())
}
