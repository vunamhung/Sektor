//! Infrastructure services: configuration persistence, SQLite storage, logging, and async runtime.

pub mod config;
pub mod db;
pub mod logging;
pub mod runtime;

pub use config::ConfigStore;
pub use db::Database;
pub use logging::init_logging;
pub use runtime::AsyncRuntime;

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<ConfigStore>();
    assert_send_sync::<Database>();
    assert_send_sync::<AsyncRuntime>();
};
