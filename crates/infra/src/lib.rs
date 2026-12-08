//! Infrastructure services: configuration, SQLite scan history, logging, runtime, and scanner.

pub mod config;
pub mod db;
mod db_schema;
pub mod logging;
pub mod runtime;
pub mod scanner;
mod scanner_context;
mod scanner_guards;
mod scanner_walker;

pub use config::ConfigStore;
pub use db::Database;
pub use logging::init_logging;
pub use runtime::AsyncRuntime;
pub use scanner::{ScanEvent, ScanHandle, scan_blocking, start_scan};

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<ConfigStore>();
    assert_send_sync::<Database>();
    assert_send_sync::<AsyncRuntime>();
    assert_send_sync::<ScanHandle>();
    assert_send_sync::<ScanEvent>();
};
