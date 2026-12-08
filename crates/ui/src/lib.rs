//! Pure GPUI presentation layer: embedded assets, localization, theme, primitives, and views.

rust_i18n::i18n!("../../assets/locales", fallback = "en");

pub mod assets;
pub mod command_palette;
pub mod i18n;
pub mod panels;
pub mod primitives;
pub mod text_input;
pub mod theme;
pub mod workspace_view;

pub use assets::EmbeddedAssets;
pub use i18n::init_i18n;
pub use theme::apply_theme;
pub use workspace_view::WorkspaceView;
