//! Infrastructure services: configuration, SQLite scan history, binary index cache, logging,
//! runtime, scanner, and incremental filesystem synchronization.

pub mod config;
pub mod db;
mod db_schema;
pub mod duplicates;
mod duplicates_io;
pub mod incremental;
mod incremental_patch;
mod incremental_plan;
mod incremental_rollup;
mod incremental_watch;
pub mod index_store;
mod index_store_cache;
pub mod logging;
pub mod runtime;
pub mod scanner;
mod scanner_context;
mod scanner_guards;
mod scanner_walker;

pub use config::ConfigStore;
pub use db::Database;
pub use duplicates::find_duplicate_files;
pub use incremental::{
    CacheSyncOutcome, DirtyPreview, IncrementalResult, LiveWatchHandle, LiveWatchReceiver,
    PatchSummary, apply_dirty_dirs, preview_dirty_dirs, start_live_watcher, sync_cached_index,
};
pub use index_store::{DEFAULT_MAX_CACHE_BYTES, IndexCacheStats, IndexStore};
pub use logging::init_logging;
pub use runtime::AsyncRuntime;
pub use scanner::{
    ScanEvent, ScanHandle, make_index_meta, scan_blocking, scan_blocking_with_cursor, start_scan,
};

const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<ConfigStore>();
    assert_send_sync::<Database>();
    assert_send_sync::<IndexCacheStats>();
    assert_send_sync::<IndexStore>();
    assert_send_sync::<AsyncRuntime>();
    assert_send_sync::<ScanHandle>();
    assert_send_sync::<ScanEvent>();
    assert_send_sync::<PatchSummary>();
    assert_send_sync::<DirtyPreview>();
    assert_send_sync::<IncrementalResult>();
    assert_send_sync::<CacheSyncOutcome>();
    assert_send_sync::<LiveWatchHandle>();
    assert_send_sync::<LiveWatchReceiver>();
};
