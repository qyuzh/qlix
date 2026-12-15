//! Main launcher view.

use std::{rc::Rc, time::Duration};

use tracing::debug;

use gpui_kit::{
    AnyElement, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Render, ScrollStrategy,
    StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window,
    component::{
        ActiveTheme as _, StyledExt as _, Theme, ThemeMode, VirtualListScrollHandle, h_flex,
        input::{Input, InputEvent, InputState},
        v_flex, v_virtual_list,
    },
    div,
    prelude::FluentBuilder as _,
    px, size,
};

use crate::{
    domain::{
        event::{AppEvent, ControlEvent},
        model::{IndexStatus, SearchItem},
    },
    services::{launcher::LauncherService, search::SearchService},
    ui::actions::*,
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
    /// Current result set.
    results: Vec<SearchItem>,
    /// Selected result index.
    selected: usize,
    /// Current index status.
    status: IndexStatus,
    /// Last non-fatal error.
    error: Option<String>,
    /// Whether the result dropdown is expanded.
    expanded: bool,
    /// Whether a search is currently in flight.
    searching: bool,
    /// Current query generation used to discard stale results.
    generation: u64,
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
            results: Vec::new(),
            selected: 0,
            status: IndexStatus::Idle,
            error: None,
            expanded: false,
            searching: false,
            generation: generation_seed,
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
                if generation == self.generation {
                    self.searching = false;
                    self.results = results;
                    self.selected = 0;
                    self.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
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
        self.generation = self.generation.wrapping_add(1);
        self.expanded = !query.trim().is_empty();
        self.searching = self.expanded;
        self._search_task.take();
        let generation = self.generation;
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
                    let _ = events.send(AppEvent::LaunchFailed(error.to_string()));
                }
            }
        }));
        cx.notify();
    }

    /// Activates the selected result.
    fn activate_selected(&mut self, reveal: bool, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.results.get(self.selected).cloned() else {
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
        if self.results.is_empty() {
            return;
        }
        self.selected = (self.selected + 1).min(self.results.len() - 1);
        self.scroll_handle
            .scroll_to_item(self.selected, ScrollStrategy::Center);
        cx.notify();
    }

    /// Selects the previous result.
    fn select_prev(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.selected.saturating_sub(1);
        self.scroll_handle
            .scroll_to_item(self.selected, ScrollStrategy::Center);
        cx.notify();
    }

    /// Selects the first result.
    fn select_first(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.selected = 0;
        self.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    /// Selects the last result.
    fn select_last(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.results.len().saturating_sub(1);
        self.scroll_handle
            .scroll_to_item(self.selected, ScrollStrategy::Bottom);
        cx.notify();
    }

    /// Renders one result row.
    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(item) = self.results.get(index) else {
            return div().into_any_element();
        };
        let selected = index == self.selected;
        let initial = item
            .title
            .chars()
            .next()
            .map(|character| character.to_uppercase().to_string())
            .unwrap_or_else(|| "?".to_string());
        let kind_label = item.kind.label();

        h_flex()
            .id(("result-row", index))
            .w_full()
            .h(px(58.))
            .px_3()
            .gap_3()
            .items_center()
            .rounded(px(8.))
            .when(selected, |this| this.bg(cx.theme().accent))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.selected = index;
                this.activate_selected(false, window, cx);
            }))
            .child(
                div()
                    .size(px(32.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .bg(if selected {
                        cx.theme().accent_foreground.opacity(0.16)
                    } else {
                        cx.theme().secondary
                    })
                    .text_sm()
                    .font_semibold()
                    .child(initial),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(if selected {
                                cx.theme().accent_foreground
                            } else {
                                cx.theme().foreground
                            })
                            .truncate()
                            .child(item.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if selected {
                                cx.theme().accent_foreground.opacity(0.72)
                            } else {
                                cx.theme().muted_foreground
                            })
                            .truncate()
                            .child(item.subtitle.clone()),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(if selected {
                        cx.theme().accent_foreground.opacity(0.72)
                    } else {
                        cx.theme().muted_foreground
                    })
                    .child(kind_label),
            )
            .into_any_element()
    }
}

impl Render for LauncherView {
    /// Renders the compact search box and the optional result dropdown.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.summary();
        let error = self.error.clone();
        let expanded = self.expanded;
        let viewport = window.viewport_size();
        let top = viewport.height * 0.18;
        let panel_width = px(LAUNCHER_PANEL_WIDTH)
            .min(viewport.width - px(48.))
            .max(px(480.));
        let requested_height = if expanded {
            px(LAUNCHER_EXPANDED_PANEL_HEIGHT)
        } else {
            px(LAUNCHER_COLLAPSED_PANEL_HEIGHT)
        };
        let panel_height = requested_height
            .min(viewport.height - top - px(24.))
            .max(px(56.));
        let search_height = if expanded { px(56.) } else { panel_height };
        let row_sizes = Rc::new(vec![size(panel_width, px(58.)); self.results.len()]);

        v_flex()
            .key_context("Launcher")
            .size_full()
            .items_center()
            .pt(top)
            .when(self.opaque_background, |this| {
                this.bg(gpui_kit::rgb(0x20183a))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, _| {
                    let _ = this.control_events.send(ControlEvent::Hide);
                }),
            )
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(|this, _: &SelectNext, window, cx| this.select_next(window, cx)))
            .on_action(cx.listener(|this, _: &SelectPrev, window, cx| this.select_prev(window, cx)))
            .on_action(
                cx.listener(|this, _: &SelectFirst, window, cx| this.select_first(window, cx)),
            )
            .on_action(cx.listener(|this, _: &SelectLast, window, cx| this.select_last(window, cx)))
            .on_action(cx.listener(|this, _: &Hide, _, _| {
                let _ = this.control_events.send(ControlEvent::Hide);
            }))
            .on_action(cx.listener(|this, _: &Quit, _, _| {
                let _ = this.control_events.send(ControlEvent::Quit);
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "escape" | "esc") {
                    debug!("launcher escape handled");
                    let _ = this.control_events.send(ControlEvent::Hide);
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(
                v_flex()
                    .w(panel_width)
                    .h(panel_height)
                    .rounded(px(16.))
                    .overflow_hidden()
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(cx.theme().border)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        h_flex()
                            .h(search_height)
                            .flex_none()
                            .px_4()
                            .gap_3()
                            .items_center()
                            .bg(cx.theme().secondary)
                            .rounded_tl(px(16.))
                            .rounded_tr(px(16.))
                            .when(!expanded, |this| {
                                this.rounded_bl(px(16.)).rounded_br(px(16.))
                            })
                            .when(expanded, |this| {
                                this.border_b_1().border_color(cx.theme().border)
                            })
                            .child(
                                div()
                                    .text_lg()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("⌕"),
                            )
                            .child(
                                Input::new(&self.input)
                                    .appearance(false)
                                    .bordered(false)
                                    .cleanable(true)
                                    .h(px(44.))
                                    .flex_1()
                                    .min_w_0(),
                            ),
                    )
                    .when(expanded, |this| {
                        this.child(
                            v_flex()
                                .flex_1()
                                .min_h_0()
                                .p_2()
                                .when(self.results.is_empty(), |this| {
                                    this.items_center().justify_center().child(
                                        div()
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(if self.searching {
                                                "Searching..."
                                            } else {
                                                "No results"
                                            }),
                                    )
                                })
                                .when(!self.results.is_empty(), |this| {
                                    this.child(
                                        v_virtual_list(
                                            cx.entity(),
                                            "launcher-results",
                                            row_sizes,
                                            |this, range, _window, cx| {
                                                range
                                                    .map(|index| this.render_row(index, cx))
                                                    .collect::<Vec<_>>()
                                            },
                                        )
                                        .track_scroll(&self.scroll_handle)
                                        .size_full(),
                                    )
                                }),
                        )
                        .child(
                            h_flex()
                                .h(px(30.))
                                .flex_none()
                                .px_4()
                                .gap_4()
                                .items_center()
                                .rounded_bl(px(16.))
                                .rounded_br(px(16.))
                                .border_t_1()
                                .border_color(cx.theme().border)
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(status)
                                .when_some(error, |this, error| {
                                    this.child(
                                        div().text_color(cx.theme().red).truncate().child(error),
                                    )
                                })
                                .child(div().flex_1())
                                .child("↑↓ Select   Enter Open   Shift+Enter Reveal   Esc Hide"),
                        )
                    }),
            )
    }
}
