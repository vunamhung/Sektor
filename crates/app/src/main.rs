#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod panic_hook;
mod tray;

use std::path::PathBuf;

use anyhow::Context as _;
use gpui::{
    AppContext as _, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use sektor_infra::{AsyncRuntime, ConfigStore, Database, IndexStore, init_logging};
use sektor_ui::{EmbeddedAssets, WorkspaceView, apply_theme, init_i18n};

use crate::tray::{SystemTray, TrayAction};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const APP_ID: &str = "sektor";

fn data_dir() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_ID)
}

fn run() -> anyhow::Result<()> {
    let base_data = data_dir();
    let log_dir = base_data.join("logs");

    let _log_guard = init_logging(&log_dir).context("failed to initialize logging")?;
    panic_hook::install_panic_hook(log_dir);

    let config_store = ConfigStore::new(ConfigStore::default_config_path(APP_ID));
    let config = match config_store.load() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::warn!(%err, "failed to load config; using defaults");
            sektor_core::AppConfig::default()
        }
    };

    init_i18n(&config.locale);

    let db = Database::open(&base_data.join("app.db")).context("failed to open sqlite database")?;
    let index_store = IndexStore::new(base_data.join("indexes"));
    let runtime = AsyncRuntime::new().context("failed to start async runtime")?;

    let initial_theme = config.theme;
    let initial_unit = config.size_unit;
    let initial_window = config.window.clamped();

    Application::new()
        .with_assets(EmbeddedAssets)
        .run(move |cx| {
            apply_theme(initial_theme, cx);

            let bounds = Bounds::centered(
                None,
                size(px(initial_window.width), px(initial_window.height)),
                cx,
            );
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Sektor".into()),
                    ..TitlebarOptions::default()
                }),
                ..WindowOptions::default()
            };

            let mut view_entity = None;
            if let Err(err) = cx.open_window(options, |window, cx| {
                let entity = cx.new(|cx| {
                    WorkspaceView::new(
                        config.clone(),
                        config_store.clone(),
                        db.clone(),
                        index_store.clone(),
                        base_data.clone(),
                        runtime.clone(),
                        window,
                        cx,
                    )
                });
                view_entity = Some(entity.clone());
                entity
            }) {
                tracing::error!(?err, "failed to open main window");
            }

            match SystemTray::new(initial_unit) {
                Ok((tray, tray_rx)) => {
                    cx.spawn(async move |cx| {
                        let _tray = tray;
                        while let Ok(action) = tray_rx.recv().await {
                            match action {
                                TrayAction::ShowWindow => {
                                    let _ = cx.update(|cx| cx.activate(true));
                                }
                                TrayAction::Rescan => {
                                    if let Some(ref view) = view_entity {
                                        let _ = view.update(cx, WorkspaceView::rescan_active);
                                    }
                                }
                                TrayAction::ToggleTheme => {
                                    if let Some(ref view) = view_entity {
                                        let _ = view.update(cx, WorkspaceView::toggle_theme);
                                    }
                                }
                                TrayAction::Quit => {
                                    let _ = cx.update(|cx| cx.quit());
                                    break;
                                }
                            }
                        }
                    })
                    .detach();
                }
                Err(err) => tracing::warn!(%err, "failed to initialize system tray"),
            }
        });

    Ok(())
}

fn main() {
    if let Err(err) = run() {
        tracing::error!(?err, "fatal startup error");
        std::process::exit(1);
    }
}
