//! CPUI launcher backend.
//!
//! The backend is compiled when the `ui-cpui` feature is enabled. It reuses the
//! shared search, index, and launch services while using CPUI's CPU renderer and
//! the same on-demand D-Bus lifecycle as the GPUI backend.

mod render;
mod worker;

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};

use cpui::{App, AppControl, Appearance, Color, Options, Theme, Ui, Waker, Window};

use crate::{
    domain::{
        event::{AppEvent, ControlEvent},
        identity,
        launcher_state::LauncherState,
        model::IndexStatus,
    },
    services::launcher::LauncherService,
};
use worker::{SearchRequest, WorkerHandle, run_search_worker};

/// Builds the transparent full-work-area CPUI window options.
///
/// The same options are used once for the application-wide theme and whenever
/// the launcher window is reopened after a hide.
pub fn window_options() -> Options {
    let mut theme = Theme::dark();
    theme.background = Color::hex(0x18181b);
    theme.surface = Color::hex(0x232326);
    theme.muted = Color::hex(0x27272a);
    theme.secondary = Color::hex(0x333337);
    theme.border = Color::hex(0x303036);
    theme.foreground = Color::hex(0xf4f4f5);
    theme.muted_foreground = Color::hex(0xa1a1aa);
    // CPUI paints the text caret with the accent token. Match GPUI's neutral
    // caret color instead of the blue selection accent.
    theme.accent = Color::hex(0xfafafa);
    theme.accent_hover = Color::hex(0xe5e5e5);
    theme.accent_active = Color::hex(0xd4d4d4);
    theme.accent_foreground = Color::hex(0xffffff);
    theme.danger = Color::hex(0xef4444);
    theme.ring = Color::hex(0x3b82f6).alpha(0.4);
    theme.selection = Color::hex(0x3b82f6).alpha(0.38);

    Options::new("Qlix")
        .maximized(true)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .focused(true)
        .skip_taskbar(true)
        .app_id(identity::APP_ID)
        .appearance(Appearance::Dark)
        .themes(theme, theme)
}

/// State and services owned by one CPUI UI process.
pub struct CpuiApplication {
    /// Current search-box text.
    query: String,
    /// Pure search, expansion, and selection state.
    state: LauncherState,
    /// Current index status shown in the footer.
    status: IndexStatus,
    /// Last non-fatal search or launch error.
    error: Option<String>,
    /// Service used to launch applications, files, and session actions.
    launcher: LauncherService,
    /// Path to the SQLite index opened by the background worker.
    index_path: PathBuf,
    /// Maximum number of merged search results.
    max_results: usize,
    /// Background search worker, created during the first update pass.
    worker: Option<WorkerHandle>,
    /// Whether search-worker startup has already been attempted.
    worker_started: bool,
    /// Original D-Bus control receiver, moved to the bridge thread once.
    control_source: Option<flume::Receiver<ControlEvent>>,
    /// Local control receiver fed by the bridge thread.
    control_events: Option<flume::Receiver<ControlEvent>>,
    /// Whether the control bridge thread has already been started.
    control_bridge_started: bool,
    /// Whether the launcher window is currently visible.
    visible: bool,
    /// Whether the first update pass should open the window immediately.
    initial_visible: bool,
    /// Whether the initial update pass has already run.
    started: bool,
    /// Optional grace period before an empty standalone UI process exits.
    ///
    /// `None` keeps the resident single-process CPUI daemon alive while its
    /// window is hidden.
    warm_exit: Option<Duration>,
    /// Tokio handle used to schedule warm-timeout expiry tasks.
    timer_runtime: tokio::runtime::Handle,
    /// Monotonic hide generation used to invalidate stale warm timers.
    hide_epoch: Arc<AtomicU64>,
    /// Hide generation whose warm timeout has expired.
    expired_epoch: Arc<AtomicU64>,
}

impl CpuiApplication {
    /// Creates a CPUI application for a resident or standalone UI process.
    ///
    /// The first CPUI update pass starts the D-Bus control bridge and the
    /// background search worker. When `initial_visible` is true it also opens
    /// the launcher window immediately. `warm_exit` controls whether an empty
    /// standalone UI process exits after hiding; `None` keeps the resident
    /// single-process CPUI daemon alive while the window is hidden.
    pub fn new(
        max_results: usize,
        index_path: PathBuf,
        control_rx: flume::Receiver<ControlEvent>,
        initial_visible: bool,
        warm_exit: Option<Duration>,
        timer_runtime: tokio::runtime::Handle,
    ) -> Self {
        Self {
            query: String::new(),
            state: LauncherState::new(0),
            status: IndexStatus::Idle,
            error: None,
            launcher: LauncherService::new(),
            index_path,
            max_results,
            worker: None,
            worker_started: false,
            control_source: Some(control_rx),
            control_events: None,
            control_bridge_started: false,
            visible: false,
            initial_visible,
            started: false,
            warm_exit,
            timer_runtime,
            hide_epoch: Arc::new(AtomicU64::new(0)),
            expired_epoch: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Starts the background D-Bus control bridge once.
    fn ensure_control_bridge(&mut self, waker: Waker) {
        if self.control_bridge_started {
            return;
        }
        self.control_bridge_started = true;
        let Some(source) = self.control_source.take() else {
            return;
        };
        let (tx, rx) = flume::unbounded();
        self.control_events = Some(rx);
        let spawn_result = thread::Builder::new()
            .name("qlix-cpui-control".to_string())
            .spawn(move || {
                while let Ok(event) = source.recv() {
                    if tx.send(event).is_err() {
                        break;
                    }
                    waker.wake();
                }
            });
        if let Err(error) = spawn_result {
            self.error = Some(format!("cannot start control bridge: {error}"));
        }
    }

    /// Starts the background search worker once and retains its channels.
    fn ensure_worker(&mut self, waker: Waker) {
        if self.worker_started {
            return;
        }
        self.worker_started = true;

        let (command_tx, command_rx) = flume::unbounded();
        let (event_tx, event_rx) = flume::unbounded();
        let index_path = self.index_path.clone();
        let max_results = self.max_results;
        let spawn_result = thread::Builder::new()
            .name("qlix-cpui-search".to_string())
            .spawn(move || {
                run_search_worker(index_path, max_results, command_rx, event_tx, waker);
            });

        match spawn_result {
            Ok(_) => {
                self.worker = Some(WorkerHandle {
                    commands: command_tx,
                    events: event_rx,
                });
            }
            Err(error) => {
                let message = format!("cannot start search worker: {error}");
                self.status = IndexStatus::Error(message.clone());
                self.error = Some(message);
            }
        }
    }

    /// Drains all currently queued search and index events.
    pub(super) fn drain_search_events(&mut self) {
        let mut pending = Vec::new();
        if let Some(worker) = &self.worker {
            while let Ok(event) = worker.events.try_recv() {
                pending.push(event);
            }
        }
        for event in pending {
            self.apply_app_event(event);
        }
    }

    /// Drains all currently queued D-Bus control events.
    fn drain_control_events(&mut self) -> Vec<ControlEvent> {
        let mut pending = Vec::new();
        if let Some(events) = &self.control_events {
            while let Ok(event) = events.try_recv() {
                pending.push(event);
            }
        }
        pending
    }

    /// Applies one background search or index event.
    fn apply_app_event(&mut self, event: AppEvent) {
        match event {
            AppEvent::IndexStatus(status) => {
                if let IndexStatus::Error(message) = &status {
                    self.state.searching = false;
                    self.error = Some(message.clone());
                    self.worker = None;
                }
                self.status = status;
            }
            AppEvent::SearchCompleted {
                generation,
                results,
            } => {
                if self.state.apply_search(generation, results) {
                    self.error = None;
                }
            }
            AppEvent::SearchFailed {
                generation,
                message,
            } => {
                if generation == self.state.generation {
                    self.state.searching = false;
                    self.error = Some(message);
                }
            }
            AppEvent::LaunchFailed(message) => {
                self.error = Some(message);
            }
        }
    }

    /// Updates pure launcher state after a text edit and dispatches a search.
    pub(super) fn query_changed(&mut self) {
        let query = self.query.clone();
        let generation = self.state.begin_query(&query);
        self.error = None;

        if query.trim().is_empty() {
            self.state.searching = false;
            self.state.results.clear();
            self.state.selected = 0;
            return;
        }

        let Some(worker) = &self.worker else {
            self.state.searching = false;
            return;
        };
        let _ = worker.commands.send(SearchRequest { generation, query });
    }

    /// Activates the current selection and reports whether the window should close.
    pub(super) fn activate_selected(&mut self, reveal: bool) -> bool {
        let Some(item) = self.state.results.get(self.state.selected).cloned() else {
            return false;
        };

        let result = if reveal {
            self.launcher.reveal_item(&item)
        } else {
            self.launcher.launch_item(&item)
        };

        match result {
            Ok(()) => true,
            Err(error) => {
                self.error = Some(error.to_string());
                false
            }
        }
    }

    /// Clears the visible session while keeping services warm.
    fn reset_session(&mut self) {
        self.query.clear();
        let generation_seed = self.state.generation.wrapping_add(1);
        self.state = LauncherState::new(generation_seed);
        self.error = None;
    }

    /// Shows or reopens the launcher window after it was hidden.
    fn show_window(&mut self, app: &mut AppControl<'_>) {
        self.hide_epoch.fetch_add(1, Ordering::SeqCst);
        self.expired_epoch.store(0, Ordering::SeqCst);
        self.visible = true;
        self.reset_session();
        self.ensure_worker(app.waker());

        if app.windows().contains(&Window::MAIN) {
            app.focus_window(Window::MAIN);
        } else {
            app.open_window(Window::MAIN, window_options());
        }
    }

    /// Closes the launcher window and schedules the warm-process exit.
    fn hide_window(&mut self, app: &mut AppControl<'_>) {
        if !self.visible {
            return;
        }
        self.visible = false;
        self.reset_session();
        if app.windows().contains(&Window::MAIN) {
            app.close_window(Window::MAIN);
        }

        let Some(warm_exit) = self.warm_exit else {
            return;
        };

        let epoch = self.hide_epoch.fetch_add(1, Ordering::SeqCst) + 1;
        self.expired_epoch.store(0, Ordering::SeqCst);

        if warm_exit.is_zero() {
            self.expired_epoch.store(epoch, Ordering::SeqCst);
            app.quit();
            return;
        }

        let hide_epoch = Arc::clone(&self.hide_epoch);
        let expired_epoch = Arc::clone(&self.expired_epoch);
        let waker = app.waker();
        let timeout = warm_exit;
        self.timer_runtime.spawn(async move {
            tokio::time::sleep(timeout).await;
            if hide_epoch.load(Ordering::SeqCst) == epoch {
                expired_epoch.store(epoch, Ordering::SeqCst);
                waker.wake();
            }
        });
    }

    /// Applies one D-Bus window-controller event.
    fn apply_control_event(&mut self, app: &mut AppControl<'_>, event: ControlEvent) {
        match event {
            ControlEvent::Toggle => {
                if self.visible {
                    self.hide_window(app);
                } else {
                    self.show_window(app);
                }
            }
            ControlEvent::Show => {
                if self.visible {
                    if app.windows().contains(&Window::MAIN) {
                        app.focus_window(Window::MAIN);
                    }
                } else {
                    self.show_window(app);
                }
            }
            ControlEvent::Hide => self.hide_window(app),
            ControlEvent::Quit => app.quit(),
        }
    }
}

impl App for CpuiApplication {
    /// Renders the launcher window for one CPUI frame.
    fn ui(&mut self, ui: &mut Ui<'_>) {
        render::render(self, ui);
    }

    /// Processes D-Bus control events, window closure, and warm-timeout expiry.
    fn update(&mut self, app: &mut AppControl<'_>) {
        if self.visible && !app.windows().contains(&Window::MAIN) {
            self.hide_window(app);
        }

        self.ensure_control_bridge(app.waker());

        if !self.started {
            self.started = true;
            if self.initial_visible {
                self.show_window(app);
            }
        }

        self.drain_search_events();
        for event in self.drain_control_events() {
            if matches!(&event, ControlEvent::Quit) {
                app.quit();
                return;
            }
            self.apply_control_event(app, event);
        }

        if self.warm_exit.is_some() {
            let epoch = self.hide_epoch.load(Ordering::SeqCst);
            if !self.visible && epoch != 0 && self.expired_epoch.load(Ordering::SeqCst) == epoch {
                app.quit();
            }
        }
    }
}
