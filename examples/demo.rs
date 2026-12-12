//! Fixed-size Qlix window used to record the README demo.

use std::{path::PathBuf, sync::Arc};

use gpui_kit::{
    AppContext as _, Bounds, WindowBackgroundAppearance, WindowBounds, WindowDecorations,
    WindowKind, WindowOptions, point, px, size,
};
use qlix::{
    app,
    domain::{
        config::AppConfig,
        event::AppEvent,
        model::{IndexStatus, ItemKind},
    },
    services::{app_registry::AppRegistry, launcher::LauncherService, search::SearchService},
    storage::db::{FileRecord, IndexDatabase},
    ui::launcher::{LauncherView, LauncherViewInit},
};

/// Runs the fixed-size demo window.
fn main() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Runtime::new()?;
    let database = runtime.block_on(async {
        let database = IndexDatabase::open_in_memory().await?;
        database
            .upsert_files(vec![
                FileRecord::new(
                    PathBuf::from("/home/demo/projects/demo/config.toml"),
                    ItemKind::File,
                    None,
                    Some(128),
                    0,
                ),
                FileRecord::new(
                    PathBuf::from("/home/demo/notes/config.md"),
                    ItemKind::File,
                    None,
                    Some(256),
                    0,
                ),
                FileRecord::new(
                    PathBuf::from("/home/demo/projects/demo/main.rs"),
                    ItemKind::File,
                    None,
                    Some(512),
                    0,
                ),
            ])
            .await?;
        Ok::<_, anyhow::Error>(database)
    })?;

    let config = AppConfig::default();
    let registry = Arc::new(AppRegistry::discover(&config));
    let search = SearchService::new(registry, database, 80);
    let launcher = LauncherService::new();
    let (ui_events, ui_event_rx) = flume::unbounded();
    let (control_events, control_rx) = flume::unbounded();
    let _ = ui_events.send(AppEvent::IndexStatus(IndexStatus::Ready { entries: 3 }));

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .with_quit_mode(gpui_kit::QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            app::bind_keys(cx);
            let _control_rx = control_rx;
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(920.), px(680.)),
                ))),
                titlebar: None,
                focus: true,
                show: true,
                kind: WindowKind::Normal,
                is_resizable: false,
                is_minimizable: false,
                window_background: WindowBackgroundAppearance::Opaque,
                app_id: Some("com.qyuzh.qlix.demo".to_string()),
                window_decorations: Some(WindowDecorations::Client),
                ..Default::default()
            };

            cx.open_window(options, move |window, cx| {
                window.set_window_title("Qlix Demo");
                cx.new(|cx| {
                    LauncherView::new(
                        window,
                        cx,
                        LauncherViewInit {
                            search,
                            launcher,
                            events: ui_events,
                            event_rx: ui_event_rx,
                            control_events,
                            generation_seed: 0,
                            opaque_background: true,
                        },
                    )
                })
            })
            .detach();
        });

    Ok(())
}
