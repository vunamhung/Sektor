use std::path::PathBuf;

use gpui::Context;

use crate::live_sync_worker::load_cached_with_bloat;
use crate::state::ActiveSection;
use crate::workspace_view::WorkspaceView;

impl WorkspaceView {
    /// Stops any active live watcher, cancels pending debounced index saves, and resets status.
    pub(crate) fn stop_live_watcher(&mut self) {
        self.live.stop();
    }

    /// Opens `root` instantaneously from binary index cache when available, then syncs via OS events.
    pub(crate) fn open_root_smart(&mut self, root: PathBuf, cx: &mut Context<'_, Self>) {
        self.open_root_with_mode(root, true, cx);
    }

    /// Hydrates `root` on startup only when a valid `.skt` cache exists, without scanning on miss.
    pub(crate) fn auto_hydrate_startup(&mut self, root: PathBuf, cx: &mut Context<'_, Self>) {
        self.open_root_with_mode(root, false, cx);
    }

    fn open_root_with_mode(
        &mut self,
        root: PathBuf,
        allow_auto_scan: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(prev) = self.active_scan.take() {
            prev.cancel();
        }
        self.scan_seq = self.scan_seq.wrapping_add(1);
        self.scan_progress = None;
        self.stop_live_watcher();
        self.pro.reset_for_root_switch();

        let open_seq = self.live.watch_seq;
        let scan_seq = self.scan_seq;
        if allow_auto_scan {
            self.section = ActiveSection::Explorer;
            cx.notify();
        }

        let store = self.live.index_store.clone();
        let lookup_root = root.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let _ = tx.send_blocking(load_cached_with_bloat(&store, &lookup_root));
        });

        cx.spawn(async move |this, cx| {
            let Ok(cached) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |view, cx| {
                if view.live.watch_seq != open_seq || view.scan_seq != scan_seq {
                    return;
                }
                if let Some(bundle) = cached {
                    view.hydrate_cached_and_sync(open_seq, bundle, allow_auto_scan, cx);
                } else if allow_auto_scan {
                    view.start_scan_path(root, cx);
                }
            });
        })
        .detach();
    }
}
