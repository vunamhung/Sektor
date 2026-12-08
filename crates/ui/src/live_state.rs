use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use sektor_core::{NodeId, NodeKind, ScanTree};
use sektor_infra::{IndexStore, LiveWatchHandle};
use sektor_platform::FsEventCursor;

use crate::live_sync_worker::rel_path_under;
use crate::state::CollectorItem;

/// Live cache hydration and OS filesystem synchronization state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveSyncStatus {
    /// No active cached or live-watched tree.
    Idle,
    /// Cached index is visible while historical OS events replay off-thread.
    HydratedSyncing,
    /// Live filesystem watcher is active and synchronized.
    Live { detail: String },
    /// Incremental delta patch is rescanning modified directories.
    Patching { dirs: usize },
    /// OS change journal overflowed on a large tree; user can click Rescan when ready.
    NeedsRescan,
    /// Loaded from cached binary index without native OS watcher support.
    Cached,
}

/// Grouped live-sync state stored on [`crate::WorkspaceView`].
pub struct LiveIndexContext {
    pub index_store: IndexStore,
    pub ignore_prefixes: Vec<PathBuf>,
    pub status: LiveSyncStatus,
    pub watch_seq: u64,
    pub index_save_seq: u64,
    pub save_gen: Arc<AtomicU64>,
    pub needs_resync: bool,
    pub latest_cursor: Option<FsEventCursor>,
    pub watcher: Option<LiveWatchHandle>,
}

impl LiveIndexContext {
    /// Initializes live index storage and self-write ignore prefixes for `app_data_dir`.
    #[must_use]
    pub fn new(index_store: IndexStore, app_data_dir: PathBuf) -> Self {
        let mut ignore_prefixes = Vec::new();
        let index_dir = index_store.dir().to_path_buf();
        let separate_index = !index_dir.starts_with(&app_data_dir);
        push_ignore_prefix(&mut ignore_prefixes, app_data_dir);
        if separate_index {
            push_ignore_prefix(&mut ignore_prefixes, index_dir);
        }
        Self {
            index_store,
            ignore_prefixes,
            status: LiveSyncStatus::Idle,
            watch_seq: 0,
            index_save_seq: 0,
            save_gen: Arc::new(AtomicU64::new(0)),
            needs_resync: false,
            latest_cursor: None,
            watcher: None,
        }
    }

    /// Stops any active watcher, invalidates pending debounced saves, and resets status to `Idle`.
    pub fn stop(&mut self) {
        self.watch_seq = self.watch_seq.wrapping_add(1);
        self.index_save_seq = self.index_save_seq.wrapping_add(1);
        self.watcher = None;
        self.needs_resync = false;
        self.latest_cursor = None;
        self.status = LiveSyncStatus::Idle;
    }
}

/// Rebinds a previously focused relative directory path inside a patched [`ScanTree`].
///
/// Walks upward through surviving parent directories when the focused directory was deleted
/// or replaced by a non-directory, falling back to `new_tree.root_id()`.
#[must_use]
pub(crate) fn rebind_focused_node(new_tree: &ScanTree, old_rel: &str) -> NodeId {
    if old_rel.is_empty() {
        return new_tree.root_id();
    }
    if let Some(id) = find_live_dir(new_tree, old_rel) {
        return id;
    }
    let mut cur = old_rel;
    while let Some((parent, _)) = cur.rsplit_once('/') {
        if let Some(id) = find_live_dir(new_tree, parent) {
            return id;
        }
        cur = parent;
    }
    new_tree.root_id()
}

/// Rebinds staged Collector items against `new_tree`, dropping items removed externally.
pub(crate) fn rebind_collector_items(new_tree: &ScanTree, items: &mut Vec<CollectorItem>) {
    items.retain_mut(|item| {
        let Some(rel) = rel_path_under(&new_tree.root_path, &item.path) else {
            return false;
        };
        let Some(id) = new_tree.find_rel_path(&rel) else {
            return false;
        };
        let Some(node) = new_tree.node(id).filter(|n| !n.deleted) else {
            return false;
        };
        item.node_id = id;
        item.physical_size = node.physical_size;
        true
    });
}

fn push_ignore_prefix(out: &mut Vec<PathBuf>, path: PathBuf) {
    if path.as_os_str().is_empty() {
        return;
    }
    if let Ok(canon) = std::fs::canonicalize(&path)
        && !out.contains(&canon)
    {
        out.push(canon);
    }
    if !out.contains(&path) {
        out.push(path);
    }
}

fn find_live_dir(tree: &ScanTree, rel: &str) -> Option<NodeId> {
    let id = tree.find_rel_path(rel)?;
    tree.node(id)
        .filter(|n| !n.deleted && n.kind == NodeKind::Directory)
        .map(|_| id)
}

#[cfg(test)]
#[path = "live_state_tests.rs"]
mod tests;
