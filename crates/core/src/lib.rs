//! Pure domain models, settings, and typed errors independent of UI and I/O.

pub mod error;
pub mod models;
pub mod search;
pub mod settings;
pub mod time;

pub use error::CoreError;
pub use models::{MAX_TITLE_LEN, NewNote, Note};
pub use search::fuzzy_filter;
pub use settings::{AppConfig, ThemePreference, WindowGeometry};
pub use time::{format_unix_timestamp, format_utc_timestamp};
