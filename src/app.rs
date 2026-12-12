//! Application wiring shared by the binary entry point.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Bounds, KeyBinding, Task,
    WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowKind, WindowOptions,
};
use tracing::{error, info};

use crate::{
    domain::{
        config::AppConfig,
        event::{AppEvent, ControlEvent},
    },
    services::{app_registry::AppRegistry, launcher::LauncherService, search::SearchService},
    storage::db::IndexDatabase,
    ui::{
        actions::{Hide, Quit, SelectFirst, SelectLast, SelectNext, SelectPrev},
        launcher::{LauncherView, LauncherViewInit},
    },
};

/// Runtime services consumed by the launcher view.
#[derive(Debug, Clone)]
pub struct LauncherServices {
    /// Combined search service.
    pub search: SearchService,
    /// Launch service.
    pub launcher: LauncherService,
}

/// Builds runtime services from configuration and an opened index.
pub fn build_services(config: &AppConfig, database: IndexDatabase) -> LauncherServices {
    let registry = Arc::new(AppRegistry::discover(config));
    LauncherServices {
        search: SearchService::new(registry, database, config.max_results),
        launcher: LauncherService::new(),
    }
}

/// Binds launcher keyboard actions.
pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, Some("Launcher")),
        KeyBinding::new("up", SelectPrev, Some("Launcher")),
        KeyBinding::new("home", SelectFirst, Some("Launcher")),
        KeyBinding::new("end", SelectLast, Some("Launcher")),
        KeyBinding::new("escape", Hide, Some("Launcher")),
        KeyBinding::new("ctrl-q", Quit, Some("Launcher")),
    ]);
}

/// Starts the short-lived launcher UI controller.
///
/// The process owns a single visible window. Any hide or quit request removes
/// that window and exits the UI process, leaving the lightweight daemon alive.
pub fn start_ui(
    cx: &mut App,
    services: LauncherServices,
    ui_events: flume::Sender<AppEvent>,
    ui_event_rx: flume::Receiver<AppEvent>,
    control_events: flume::Sender<ControlEvent>,
    control_rx: flume::Receiver<ControlEvent>,
    warm_timeout: Duration,
) {
    cx.spawn(async move |cx| {
        let mut generation_seed = 0_u64;
        let mut window = open_launcher_window(
            cx,
            services.clone(),
            ui_events.clone(),
            ui_event_rx.clone(),
            control_events.clone(),
            generation_seed,
        )
        .await;
        generation_seed = generation_seed.wrapping_add(1_000_000);
        let mut idle_exit = None;

        while let Ok(event) = control_rx.recv_async().await {
            match event {
                ControlEvent::Toggle => {
                    if window.is_some() {
                        info!(
                            timeout_secs = warm_timeout.as_secs(),
                            "hiding launcher window"
                        );
                        remove_window(cx, &mut window);
                        idle_exit = Some(schedule_ui_exit(cx, warm_timeout));
                    } else {
                        info!("showing launcher from warm UI process");
                        idle_exit.take();
                        window = open_launcher_window(
                            cx,
                            services.clone(),
                            ui_events.clone(),
                            ui_event_rx.clone(),
                            control_events.clone(),
                            generation_seed,
                        )
                        .await;
                        generation_seed = generation_seed.wrapping_add(1_000_000);
                    }
                }
                ControlEvent::Show => {
                    idle_exit.take();
                    if let Some(handle) = window
                        && cx
                            .update_window(handle, |_, window, _| window.activate_window())
                            .is_err()
                    {
                        window = None;
                    }
                    if window.is_none() {
                        window = open_launcher_window(
                            cx,
                            services.clone(),
                            ui_events.clone(),
                            ui_event_rx.clone(),
                            control_events.clone(),
                            generation_seed,
                        )
                        .await;
                        generation_seed = generation_seed.wrapping_add(1_000_000);
                    }
                }
                ControlEvent::Hide => {
                    info!(
                        timeout_secs = warm_timeout.as_secs(),
                        "hiding launcher window"
                    );
                    remove_window(cx, &mut window);
                    if warm_timeout.is_zero() {
                        idle_exit.take();
                        cx.update(|cx| cx.quit());
                        break;
                    }
                    idle_exit = Some(schedule_ui_exit(cx, warm_timeout));
                }
                ControlEvent::Quit => {
                    info!("quitting launcher UI process");
                    idle_exit.take();
                    remove_window(cx, &mut window);
                    cx.update(|cx| cx.quit());
                    break;
                }
            }
        }
    })
    .detach();
}

/// Removes the visible launcher window while retaining the warm GPUI process.
fn remove_window(cx: &mut AsyncApp, window: &mut Option<AnyWindowHandle>) {
    if let Some(handle) = window.take() {
        let _ = cx.update_window(handle, |_, window, _| window.remove_window());
    }
}

/// Schedules the warm UI process to exit after the configured idle timeout.
fn schedule_ui_exit(cx: &mut AsyncApp, timeout: Duration) -> Task<()> {
    cx.spawn(async move |cx| {
        cx.background_executor().timer(timeout).await;
        info!("launcher UI warm timeout elapsed");
        cx.update(|cx| cx.quit());
    })
}

/// Opens a fresh launcher window and returns its handle.
async fn open_launcher_window(
    cx: &mut AsyncApp,
    services: LauncherServices,
    ui_events: flume::Sender<AppEvent>,
    ui_event_rx: flume::Receiver<AppEvent>,
    control_events: flume::Sender<ControlEvent>,
    generation_seed: u64,
) -> Option<AnyWindowHandle> {
    while ui_event_rx.try_recv().is_ok() {}

    let started_at = Instant::now();
    let options = cx.update(launcher_window_options);
    let task = cx.open_window(options, move |window, cx| {
        window.set_window_title("Qlix");
        cx.new(|cx| {
            LauncherView::new(
                window,
                cx,
                LauncherViewInit {
                    search: services.search,
                    launcher: services.launcher,
                    events: ui_events,
                    event_rx: ui_event_rx,
                    control_events,
                    generation_seed,
                    opaque_background: false,
                },
            )
        })
    });

    match task.await {
        Ok(handle) => {
            info!(
                elapsed_ms = started_at.elapsed().as_millis() as u64,
                "launcher window ready"
            );
            Some(handle.into())
        }
        Err(error) => {
            error!(%error, "failed to open launcher window");
            None
        }
    }
}

/// Returns the transparent full-work-area launcher window options.
fn launcher_window_options(cx: &mut App) -> WindowOptions {
    let display = cx
        .active_display()
        .or_else(|| cx.primary_display())
        .map(|display| display.visible_bounds())
        .unwrap_or_else(|| {
            Bounds::new(
                gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.)),
                gpui_kit::size(gpui_kit::px(1920.), gpui_kit::px(1080.)),
            )
        });
    let bounds = Bounds::new(display.origin, display.size);

    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: true,
        show: true,
        kind: WindowKind::Normal,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("com.qyuzh.qlix".to_string()),
        window_decorations: Some(WindowDecorations::Client),
        ..Default::default()
    }
}
