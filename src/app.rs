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
        identity,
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
    let registry = Arc::new(AppRegistry::discover());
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

/// Shared handles needed whenever a launcher window is opened.
#[derive(Clone)]
struct UiResources {
    /// Search and launch services.
    services: LauncherServices,
    /// Sender for UI events.
    ui_events: flume::Sender<AppEvent>,
    /// Receiver for UI events.
    ui_event_rx: flume::Receiver<AppEvent>,
    /// Sender for window-controller events.
    control_events: flume::Sender<ControlEvent>,
}

/// Owns the optional launcher window and its warm-exit timer.
struct UiLifecycle {
    /// Currently visible launcher window, if any.
    window: Option<AnyWindowHandle>,
    /// Seed used to make result generations unique across windows.
    generation_seed: u64,
    /// Pending warm-process exit task.
    idle_exit: Option<Task<()>>,
    /// Grace period before an empty UI process exits.
    warm_timeout: Duration,
}

impl UiLifecycle {
    /// Creates an empty lifecycle with no launcher window.
    fn new(warm_timeout: Duration) -> Self {
        Self {
            window: None,
            generation_seed: 0,
            idle_exit: None,
            warm_timeout,
        }
    }

    /// Shows the launcher, opening a fresh window when needed.
    async fn show(&mut self, cx: &mut AsyncApp, resources: &UiResources) {
        self.idle_exit.take();
        if let Some(handle) = self.window
            && cx
                .update_window(handle, |_, window, _| window.activate_window())
                .is_err()
        {
            self.window = None;
        }
        if self.window.is_none() {
            self.window = open_launcher_window(cx, resources, self.generation_seed).await;
            self.generation_seed = self.generation_seed.wrapping_add(1_000_000);
        }
    }

    /// Hides the launcher and schedules process exit.
    ///
    /// Returns `true` when the UI process should exit immediately.
    fn hide(&mut self, cx: &mut AsyncApp) -> bool {
        info!(
            timeout_secs = self.warm_timeout.as_secs(),
            "hiding launcher window"
        );
        remove_window(cx, &mut self.window);
        if self.warm_timeout.is_zero() {
            self.idle_exit.take();
            true
        } else {
            self.idle_exit = Some(schedule_ui_exit(cx, self.warm_timeout));
            false
        }
    }

    /// Toggles visibility and reports whether the UI process should exit.
    async fn toggle(&mut self, cx: &mut AsyncApp, resources: &UiResources) -> bool {
        if self.window.is_some() {
            self.hide(cx)
        } else {
            info!("showing launcher from warm UI process");
            self.show(cx, resources).await;
            false
        }
    }

    /// Removes the window and exits the UI process immediately.
    fn quit(&mut self, cx: &mut AsyncApp) {
        self.idle_exit.take();
        remove_window(cx, &mut self.window);
        cx.update(|cx| cx.quit());
    }
}

/// Starts the short-lived launcher UI controller.
///
/// The process owns a single visible window. Hiding removes the window and
/// starts the warm grace timer; after the timeout the UI process exits while
/// the lightweight daemon remains alive.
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
        let resources = UiResources {
            services,
            ui_events,
            ui_event_rx,
            control_events,
        };
        let mut lifecycle = UiLifecycle::new(warm_timeout);
        lifecycle.show(cx, &resources).await;

        while let Ok(event) = control_rx.recv_async().await {
            let should_quit = match event {
                ControlEvent::Toggle => lifecycle.toggle(cx, &resources).await,
                ControlEvent::Show => {
                    lifecycle.show(cx, &resources).await;
                    false
                }
                ControlEvent::Hide => lifecycle.hide(cx),
                ControlEvent::Quit => {
                    info!("quitting launcher UI process");
                    lifecycle.quit(cx);
                    true
                }
            };
            if should_quit {
                break;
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
    resources: &UiResources,
    generation_seed: u64,
) -> Option<AnyWindowHandle> {
    while resources.ui_event_rx.try_recv().is_ok() {}

    let started_at = Instant::now();
    let options = cx.update(launcher_window_options);
    let resources = resources.clone();
    let task = cx.open_window(options, move |window, cx| {
        window.set_window_title("Qlix");
        cx.new(|cx| {
            LauncherView::new(
                window,
                cx,
                LauncherViewInit {
                    search: resources.services.search,
                    launcher: resources.services.launcher,
                    events: resources.ui_events,
                    event_rx: resources.ui_event_rx,
                    control_events: resources.control_events,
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
        app_id: Some(identity::APP_ID.to_string()),
        window_decorations: Some(WindowDecorations::Client),
        ..Default::default()
    }
}
