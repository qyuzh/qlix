//! Main launcher view.

mod render;
mod row;

use std::time::Duration;

use tracing::debug;

use gpui_kit::{
    AppContext as _, Context, Entity, Focusable as _, ScrollStrategy, Subscription, Task, Window,
    component::{
        Theme, ThemeMode, VirtualListScrollHandle,
        input::{InputEvent, InputState},
    },
    px,
};

use crate::{
    domain::{
        event::{AppEvent, ControlEvent},
        launcher_state::LauncherState,
        model::IndexStatus,
    },
    services::{launcher::LauncherService, search::SearchService},
};

/// Dependencies and initial state for a launcher window.
pub struct LauncherViewInit {
    /// Combined search service.
    pub search: SearchService,
    /// Launch service.
    pub launcher: LauncherService,
    /// UI event sender.
    pub events: flume::Sender<AppEvent>,
    /// UI event receiver.
    pub event_rx: flume::Receiver<AppEvent>,
    /// Window-controller event sender.
    pub control_events: flume::Sender<ControlEvent>,
    /// Generation seed used to reject events from previous windows.
    pub generation_seed: u64,
    /// Whether to paint an opaque demo background.
    pub opaque_background: bool,
}

/// Launcher panel width.
pub const LAUNCHER_PANEL_WIDTH: f32 = 760.0;
/// Collapsed launcher panel height.
pub const LAUNCHER_COLLAPSED_PANEL_HEIGHT: f32 = 56.0;
/// Expanded launcher panel height.
pub const LAUNCHER_EXPANDED_PANEL_HEIGHT: f32 = 520.0;
/// Delay before starting a background search after the query changes.
pub const SEARCH_DEBOUNCE: Duration = Duration::from_millis(40);

/// Main launcher view.
pub struct LauncherView {
    /// Search input state.
    input: Entity<InputState>,
    /// Pure search and selection state.
    state: LauncherState,
    /// Current index status.
    status: IndexStatus,
    /// Last non-fatal error.
    error: Option<String>,
    /// Whether to paint an opaque demo background.
    opaque_background: bool,
    /// Combined search service.
    search: SearchService,
    /// Launch service.
    launcher: LauncherService,
    /// Event channel to background services.
    events: flume::Sender<AppEvent>,
    /// Window-controller event channel.
    control_events: flume::Sender<ControlEvent>,
    /// Virtual list scroll handle.
    scroll_handle: VirtualListScrollHandle,
    /// Input event subscriptions.
    _subscriptions: Vec<Subscription>,
    /// Background debounced search task, cancelled when a newer query starts.
    _search_task: Option<Task<()>>,
    /// Event pump task.
    _event_task: Task<()>,
}

impl LauncherView {
    /// Creates the launcher view.
    pub fn new(window: &mut Window, cx: &mut Context<Self>, init: LauncherViewInit) -> Self {
        Theme::change(ThemeMode::Dark, Some(window), cx);
        Theme::update(cx, |theme| theme.window_radius = px(16.));
        let LauncherViewInit {
            search,
            launcher,
            events,
            event_rx,
            control_events,
            generation_seed,
            opaque_background,
        } = init;
        let input = cx
            .new(|cx| InputState::new(window, cx).placeholder("Search applications and files..."));
        input.focus_handle(cx).focus(window, cx);
        cx.spawn_in(window, async move |this, window| {
            window
                .background_executor()
                .timer(Duration::from_millis(50))
                .await;
            let _ = this.update_in(window, |this, window, cx| {
                window.activate_window();
                let focus = this.input.focus_handle(cx);
                focus.focus(window, cx);
                debug!(
                    focused = focus.is_focused(window),
                    bounds = ?window.window_bounds(),
                    "launcher input focus applied"
                );
            });
        })
        .detach();

        let subscription = cx.subscribe_in(&input, window, {
            let input = input.clone();
            move |this, _, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().to_string();
                    this.query_changed(query, cx);
                }
                InputEvent::PressEnter { shift, .. } => {
                    this.activate_selected(*shift, window, cx);
                }
                _ => {}
            }
        });

        let event_task = cx.spawn_in(window, async move |this, window| {
            while let Ok(event) = event_rx.recv_async().await {
                let result = this.update_in(window, |this, window, cx| {
                    this.handle_event(event, window, cx);
                });
                if result.is_err() {
                    break;
                }
            }
        });

        Self {
            input,
            state: LauncherState::new(generation_seed),
            status: IndexStatus::Idle,
            error: None,
            opaque_background,
            search,
            launcher,
            events,
            control_events,
            scroll_handle: VirtualListScrollHandle::new(),
            _subscriptions: vec![subscription],
            _search_task: None,
            _event_task: event_task,
        }
    }

    /// Handles a background event.
    fn handle_event(&mut self, event: AppEvent, _window: &mut Window, cx: &mut Context<Self>) {
        match event {
            AppEvent::SearchCompleted {
                generation,
                results,
            } => {
                if self.state.apply_search(generation, results) {
                    self.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            }
            AppEvent::SearchFailed {
                generation,
                message,
            } => {
                if generation == self.state.generation {
                    self.state.searching = false;
                    self.error = Some(message);
                    cx.notify();
                }
            }
            AppEvent::IndexStatus(status) => {
                self.status = status;
                cx.notify();
            }
            AppEvent::LaunchFailed(error) => {
                self.error = Some(error);
                cx.notify();
            }
        }
    }

    /// Starts a debounced search for a new query.
    fn query_changed(&mut self, query: String, cx: &mut Context<Self>) {
        let generation = self.state.begin_query(&query);
        self._search_task.take();
        let search = self.search.clone();
        let events = self.events.clone();
        let executor = cx.background_executor().clone();

        self._search_task = Some(cx.background_spawn(async move {
            executor.timer(SEARCH_DEBOUNCE).await;

            match search.search(&query).await {
                Ok(results) => {
                    let _ = events.send(AppEvent::SearchCompleted {
                        generation,
                        results,
                    });
                }
                Err(error) => {
                    let _ = events.send(AppEvent::SearchFailed {
                        generation,
                        message: error.to_string(),
                    });
                }
            }
        }));
        cx.notify();
    }

    /// Activates the selected result.
    fn activate_selected(&mut self, reveal: bool, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.state.results.get(self.state.selected).cloned() else {
            return;
        };

        let result = if reveal {
            self.launcher.reveal_item(&item)
        } else {
            self.launcher.launch_item(&item)
        };

        match result {
            Ok(()) => {
                let _ = self.control_events.send(ControlEvent::Hide);
            }
            Err(error) => {
                self.error = Some(error.to_string());
                cx.notify();
            }
        }
    }

    /// Selects the next result.
    fn select_next(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.select_next() {
            return;
        }
        self.scroll_handle
            .scroll_to_item(self.state.selected, ScrollStrategy::Center);
        cx.notify();
    }

    /// Selects the previous result.
    fn select_prev(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.select_prev();
        self.scroll_handle
            .scroll_to_item(self.state.selected, ScrollStrategy::Center);
        cx.notify();
    }

    /// Selects the first result.
    fn select_first(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.select_first();
        self.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    /// Selects the last result.
    fn select_last(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.state.select_last();
        self.scroll_handle
            .scroll_to_item(self.state.selected, ScrollStrategy::Bottom);
        cx.notify();
    }
}
