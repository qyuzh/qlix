//! Rendering for the launcher view.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, Context, Entity, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    ParentElement as _, Pixels, Render, Styled as _, Window,
    component::{
        ActiveTheme as _, h_flex,
        input::{Input, InputState},
        v_flex, v_virtual_list,
    },
    div,
    prelude::FluentBuilder as _,
    px, size,
};
use tracing::debug;

use super::{
    LAUNCHER_COLLAPSED_PANEL_HEIGHT, LAUNCHER_EXPANDED_PANEL_HEIGHT, LAUNCHER_PANEL_WIDTH,
    LauncherView, row,
};
use crate::{domain::event::ControlEvent, ui::actions::*};

impl LauncherView {
    /// Renders one result row, returning an empty element if the index is stale.
    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(item) = self.state.results.get(index) else {
            return div().into_any_element();
        };
        let selected = index == self.state.selected;
        row::render_row(index, item, selected, cx)
    }
}

/// Renders the search bar with the same compact/expanded corner treatment.
fn render_search_bar(
    input: &Entity<InputState>,
    expanded: bool,
    search_height: Pixels,
    cx: &mut Context<LauncherView>,
) -> impl IntoElement {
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
            Input::new(input)
                .appearance(false)
                .bordered(false)
                .cleanable(true)
                .h(px(44.))
                .flex_1()
                .min_w_0(),
        )
}

/// Renders the footer with index status, optional error, and keyboard hints.
fn render_footer(
    status: String,
    error: Option<String>,
    cx: &mut Context<LauncherView>,
) -> impl IntoElement {
    h_flex()
        .h(px(30.))
        .flex_none()
        .px_4()
        .gap_4()
        .items_center()
        .bg(cx.theme().background)
        .rounded_bl(px(16.))
        .rounded_br(px(16.))
        .border_t_1()
        .border_color(cx.theme().border)
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(status)
        .when_some(error, |this, error| {
            this.child(div().text_color(cx.theme().red).truncate().child(error))
        })
        .child(div().flex_1())
        .child("↑↓ Select   Enter Open   Shift+Enter Reveal   Esc Hide")
}

impl Render for LauncherView {
    /// Renders the compact search box and the optional result dropdown.
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.status.summary();
        let error = self.error.clone();
        let expanded = self.state.expanded;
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
        let row_sizes = Rc::new(vec![size(panel_width, px(58.)); self.state.results.len()]);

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
                    .border_1()
                    .border_color(cx.theme().border)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(render_search_bar(&self.input, expanded, search_height, cx))
                    .when(expanded, |this| {
                        this.child(
                            v_flex()
                                .flex_1()
                                .min_h_0()
                                .p_2()
                                .bg(cx.theme().background)
                                .when(self.state.results.is_empty(), |this| {
                                    this.items_center().justify_center().child(
                                        div()
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(if self.state.searching {
                                                "Searching..."
                                            } else {
                                                "No results"
                                            }),
                                    )
                                })
                                .when(!self.state.results.is_empty(), |this| {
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
                        .child(render_footer(status, error, cx))
                    }),
            )
    }
}
