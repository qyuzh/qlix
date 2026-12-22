//! Stateless rendering for a single launcher result row.

use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _,
    component::{ActiveTheme as _, StyledExt as _, h_flex, v_flex},
    div,
    prelude::FluentBuilder as _,
    px,
};

use super::LauncherView;
use crate::domain::{model::SearchItem, theme::SELECTION_BACKGROUND};

/// Renders one search result with its current selection state.
pub(super) fn render_row(
    index: usize,
    item: &SearchItem,
    selected: bool,
    cx: &mut Context<LauncherView>,
) -> AnyElement {
    let initial = item
        .title
        .chars()
        .next()
        .map(|character| character.to_uppercase().to_string())
        .unwrap_or_else(|| "?".to_string());
    let kind_label = item.kind().label();

    h_flex()
        .id(("result-row", index))
        .w_full()
        .h(px(58.))
        .px_3()
        .gap_3()
        .items_center()
        .rounded(px(8.))
        .when(selected, |this| {
            this.bg(gpui_kit::rgb(SELECTION_BACKGROUND))
        })
        .on_click(cx.listener(move |this, _, window, cx| {
            this.state.selected = index;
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
