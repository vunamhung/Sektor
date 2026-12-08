//! Pure GPUI presentation layer: embedded assets, localization, theme, primitives, and views.

rust_i18n::i18n!("../../assets/locales", fallback = "en");

pub mod assets;
pub mod cleanup_view;
pub mod collector_bar;
mod collector_helpers;
pub mod command_palette;
pub mod explorer_controls;
pub mod explorer_list;
pub mod explorer_row;
pub mod explorer_search;
pub mod explorer_view;
pub mod i18n;
pub mod live_state;
mod live_sync_worker;
pub mod primitives;
mod scan_progress_view;
pub mod settings_view;
pub mod sidebar;
pub mod sidebar_volumes;
pub mod state;
pub mod sunburst_canvas;
pub mod text_input;
pub mod theme;
pub mod timeline_rows;
pub mod timeline_view;
pub mod treemap_canvas;
pub mod workspace_actions;
pub mod workspace_collector;
pub mod workspace_live;
pub mod workspace_nav;
pub mod workspace_scan;
pub mod workspace_view;
mod workspace_watch;

pub use assets::EmbeddedAssets;
pub use i18n::init_i18n;
pub use theme::apply_theme;
pub use workspace_view::WorkspaceView;
