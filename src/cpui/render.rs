//! CPUI rendering and keyboard handling for the launcher window.

use cpui::{Key, KeyCode, Theme, Ui};

use super::CpuiApplication;
use crate::domain::theme::SELECTION_BACKGROUND;

/// Width of the launcher panel in logical pixels.
const PANEL_WIDTH: f32 = 760.0;
/// Height of the collapsed launcher panel.
const COLLAPSED_HEIGHT: f32 = 56.0;
/// Height of the expanded launcher panel, including results and footer.
const EXPANDED_HEIGHT: f32 = 520.0;
/// Height of the search row while results are expanded.
const EXPANDED_SEARCH_HEIGHT: f32 = 56.0;
/// Fixed height of each result row.
const RESULT_ROW_HEIGHT: f32 = 58.0;
/// Fixed height of the footer row.
const FOOTER_HEIGHT: f32 = 30.0;
/// Horizontal viewport margin used when the viewport is narrower than the panel.
const VIEWPORT_MARGIN: f32 = 48.0;
/// Fraction of the viewport height kept above the panel.
const TOP_FRACTION: f32 = 0.18;
/// Minimum space kept below the expanded panel.
const BOTTOM_MARGIN: f32 = 24.0;
/// Outer panel corner radius in logical pixels.
const PANEL_RADIUS: f32 = 16.0;

/// Renders one frame and handles keyboard actions for the launcher window.
pub(super) fn render(app: &mut CpuiApplication, ui: &mut Ui<'_>) {
    app.drain_search_events();

    let shortcuts = ui.input().shortcuts.clone();
    let shift_enter = shortcuts.iter().any(|shortcut| {
        shortcut.key == KeyCode::Named(Key::Enter)
            && shortcut.mods.shift
            && !shortcut.mods.ctrl
            && !shortcut.mods.alt
    });
    let quit_shortcut = shortcuts.iter().any(|shortcut| {
        shortcut.key == KeyCode::Char('q') && shortcut.mods.ctrl && !shortcut.mods.alt
    });
    let escape = ui.take_key(Key::Escape);
    let enter = ui.take_key(Key::Enter);
    let up = ui.take_key(Key::Up);
    let down = ui.take_key(Key::Down);
    let home = ui.take_key(Key::Home);
    let end = ui.take_key(Key::End);

    if quit_shortcut {
        ui.quit();
        return;
    }
    if escape {
        ui.close_window();
        return;
    }
    if up {
        app.state.select_prev();
    }
    if down {
        app.state.select_next();
    }
    if home {
        app.state.select_first();
    }
    if end {
        app.state.select_last();
    }

    let (viewport_width, viewport_height) = ui.window_size();
    let top = viewport_height * TOP_FRACTION;
    let expanded = app.state.expanded;
    let panel_width = PANEL_WIDTH.min((viewport_width - VIEWPORT_MARGIN).max(480.0));
    let requested_height = if expanded {
        EXPANDED_HEIGHT
    } else {
        COLLAPSED_HEIGHT
    };
    let panel_height =
        requested_height.min((viewport_height - top - BOTTOM_MARGIN).max(COLLAPSED_HEIGHT));
    let search_height = if expanded {
        EXPANDED_SEARCH_HEIGHT
    } else {
        panel_height
    };
    let theme = ui.theme();
    let panel_x = (viewport_width - panel_width) * 0.5;
    let panel_bottom = top + panel_height;
    let mut query_changed = false;
    let mut clicked_result = None;

    let (_, root_response) = ui
        .column()
        .fill()
        .items_center()
        .pt(top)
        .children_with_response(|ui| {
            ui.column()
                .w(panel_width)
                .h(panel_height)
                .bg(theme.background)
                .border(1.0, theme.border)
                .rounded(PANEL_RADIUS)
                .overflow_hidden()
                .children(|ui| {
                    query_changed = render_search_bar(app, ui, theme, expanded, search_height);

                    if expanded {
                        ui.separator();
                        clicked_result = render_results(app, ui, theme);
                        ui.separator();
                        render_footer(app, ui, theme);
                    }
                });
        });

    if query_changed {
        app.query_changed();
        ui.request_repaint();
    }

    if root_response.clicked()
        && let Some((x, y)) = ui.pointer()
        && (x < panel_x || x > panel_x + panel_width || y < top || y > panel_bottom)
    {
        ui.close_window();
        return;
    }

    if let Some(index) = clicked_result {
        app.state.selected = index;
        if app.activate_selected(false) {
            ui.close_window();
        } else {
            ui.request_repaint();
        }
        return;
    }

    if enter {
        if app.activate_selected(shift_enter) {
            ui.close_window();
        } else {
            ui.request_repaint();
        }
    }
}

/// Renders the search bar and returns whether its text changed in this pass.
fn render_search_bar(
    app: &mut CpuiApplication,
    ui: &mut Ui<'_>,
    theme: Theme,
    expanded: bool,
    search_height: f32,
) -> bool {
    let mut search_bar = ui
        .row()
        .w_fill()
        .h(search_height)
        .px(16.0)
        .gap(12.0)
        .items_center()
        .bg(theme.surface)
        .text_size(theme.font_size);
    search_bar = if expanded {
        search_bar.rounded_t(PANEL_RADIUS)
    } else {
        search_bar.rounded(PANEL_RADIUS)
    };

    search_bar.children(|ui| {
        ui.icon(cpui::IconName::Search)
            .text_color(theme.muted_foreground);
        ui.text_input(&mut app.query)
            .placeholder("Search applications and files...")
            .unframed()
            .autofocus()
            .w_fill()
            .response()
            .changed()
    })
}

/// Renders the expanded results area and returns the clicked row, if any.
fn render_results(app: &mut CpuiApplication, ui: &mut Ui<'_>, theme: Theme) -> Option<usize> {
    let mut clicked = None;
    let result_count = app.state.results.len();

    if result_count == 0 {
        ui.column()
            .fill()
            .bg(theme.background)
            .items_center()
            .justify_center()
            .children(|ui| {
                let label = if app.state.searching {
                    "Searching..."
                } else {
                    "No results"
                };
                ui.text(label)
                    .text_size(12.0)
                    .text_color(theme.muted_foreground);
            });
        return None;
    }

    let selected = app.state.selected;
    ui.column()
        .fill()
        .p(8.0)
        .bg(theme.background)
        .children(|ui| {
            let list = ui
                .list(result_count)
                .row_height(RESULT_ROW_HEIGHT)
                .fill()
                .show(|ui, index| {
                    let Some(item) = app.state.results.get(index) else {
                        return;
                    };
                    let is_selected = index == selected;
                    let initial = item
                        .title
                        .chars()
                        .next()
                        .map(|character| character.to_uppercase().to_string())
                        .unwrap_or_else(|| "?".to_string());
                    let row_text = if is_selected {
                        theme.accent_foreground
                    } else {
                        theme.foreground
                    };
                    let subtitle_color = if is_selected {
                        theme.accent_foreground.alpha(0.72)
                    } else {
                        theme.muted_foreground
                    };
                    let badge_background = if is_selected {
                        theme.accent_foreground.alpha(0.16)
                    } else {
                        theme.secondary
                    };

                    let (_, response) = ui
                        .row()
                        .w_fill()
                        .h(RESULT_ROW_HEIGHT)
                        .px(12.0)
                        .gap(12.0)
                        .items_center()
                        .rounded(8.0)
                        .bg(if is_selected {
                            cpui::Color::hex(SELECTION_BACKGROUND)
                        } else {
                            theme.background
                        })
                        .text_color(row_text)
                        .children_with_response(|ui| {
                            ui.column()
                                .w(32.0)
                                .h(32.0)
                                .items_center()
                                .justify_center()
                                .rounded(8.0)
                                .bg(badge_background)
                                .text_size(12.0)
                                .font_semibold()
                                .children(|ui| {
                                    ui.text(initial);
                                });

                            ui.column().w_fill().gap(2.0).children(|ui| {
                                ui.text(item.title.clone())
                                    .w_fill()
                                    .text_size(13.0)
                                    .font_semibold()
                                    .truncate();
                                ui.text(item.subtitle.clone())
                                    .w_fill()
                                    .text_size(11.0)
                                    .text_color(subtitle_color)
                                    .truncate();
                            });

                            ui.text(item.kind().label())
                                .text_size(11.0)
                                .text_color(subtitle_color);
                        });

                    if response.clicked() {
                        clicked = Some(index);
                    }
                });

            ui.scroll_to_row(&list, app.state.selected);
        });
    clicked
}

/// Renders the footer with index status, errors, and keyboard hints.
fn render_footer(app: &CpuiApplication, ui: &mut Ui<'_>, theme: Theme) {
    ui.row()
        .w_fill()
        .h(FOOTER_HEIGHT)
        .px(16.0)
        .gap(12.0)
        .items_center()
        .bg(theme.background)
        .rounded_b(PANEL_RADIUS)
        .text_size(11.0)
        .children(|ui| {
            ui.text(app.status.summary())
                .text_color(theme.muted_foreground)
                .truncate();

            if let Some(error) = &app.error {
                ui.text(error.clone())
                    .w_fill()
                    .text_color(theme.danger)
                    .truncate();
            } else {
                ui.spacer();
            }

            ui.text("↑↓ Select   Enter Open   Shift+Enter Reveal   Esc Hide")
                .text_color(theme.muted_foreground);
        });
}
