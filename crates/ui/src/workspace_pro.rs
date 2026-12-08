use std::path::PathBuf;

use gpui::{ClipboardItem, Context, Pixels, Point};
use sektor_core::NodeId;
use sektor_platform::{delete_apfs_snapshot, empty_trash, open_in_terminal};

use crate::collector_helpers::is_node_live;
use crate::pro_state::ContextMenuState;
use crate::workspace_view::WorkspaceView;

const MENU_WIDTH: f32 = 224.0;
const MENU_HEIGHT: f32 = 228.0;
const MENU_MARGIN: f32 = 12.0;

impl WorkspaceView {
    /// Returns the full filesystem path for `id` only if `id` and all its ancestors are live.
    #[must_use]
    pub(crate) fn live_node_path(&self, id: NodeId) -> Option<PathBuf> {
        let tree = self.tree.as_deref()?;
        is_node_live(tree, id).then(|| tree.full_path(id))
    }

    /// Opens the floating right-click context menu for `node_id` at window position `pos`.
    pub(crate) fn open_context_menu(
        &mut self,
        node_id: NodeId,
        pos: Point<Pixels>,
        cx: &mut Context<'_, Self>,
    ) {
        if !self
            .tree
            .as_deref()
            .is_some_and(|t| is_node_live(t, node_id))
        {
            return;
        }
        let max_x = (self.config.window.width - MENU_WIDTH - MENU_MARGIN).max(MENU_MARGIN);
        let max_y = (self.config.window.height - MENU_HEIGHT - MENU_MARGIN).max(MENU_MARGIN);
        let x = f32::from(pos.x).clamp(MENU_MARGIN, max_x);
        let y = f32::from(pos.y).clamp(MENU_MARGIN, max_y);
        self.pro.context_menu = Some(ContextMenuState { node_id, x, y });
        cx.notify();
    }

    /// Closes the floating context menu if open.
    pub(crate) fn close_context_menu(&mut self, cx: &mut Context<'_, Self>) {
        if self.pro.context_menu.take().is_some() {
            cx.notify();
        }
    }

    /// Opens the native terminal at the node's directory (or parent directory for files).
    pub(crate) fn open_node_in_terminal(&mut self, id: NodeId, cx: &mut Context<'_, Self>) {
        let Some(path) = self.live_node_path(id) else {
            return;
        };
        self.run_platform_op(cx, move || open_in_terminal(&path));
    }

    /// Copies the node's full path string to the system clipboard and displays a toast.
    pub(crate) fn copy_node_path(&mut self, id: NodeId, cx: &mut Context<'_, Self>) {
        let Some(path) = self.live_node_path(id) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
        self.show_toast("Copied path to clipboard".to_owned(), false, cx);
    }

    /// Arms 2-step deletion confirmation for the named APFS Time Machine snapshot.
    pub(crate) fn arm_delete_snapshot(&mut self, name: String, cx: &mut Context<'_, Self>) {
        if self.pro.deleting_snapshot.is_some() {
            return;
        }
        self.pro.confirm_delete_snapshot = Some(name);
        cx.notify();
    }

    /// Cancels armed snapshot deletion confirmation.
    pub(crate) fn cancel_delete_snapshot(&mut self, cx: &mut Context<'_, Self>) {
        if self.pro.confirm_delete_snapshot.take().is_some() {
            cx.notify();
        }
    }

    /// Executes APFS local snapshot deletion off-thread and refreshes system info on completion.
    pub(crate) fn confirm_delete_snapshot(&mut self, name: String, cx: &mut Context<'_, Self>) {
        if self.pro.deleting_snapshot.is_some() {
            return;
        }
        self.pro.confirm_delete_snapshot = None;
        self.pro.deleting_snapshot = Some(name.clone());
        cx.notify();

        let target = name.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let _ = tx.send_blocking(delete_apfs_snapshot(&target));
        });

        cx.spawn(async move |this, cx| {
            let outcome = rx.recv().await;
            let _ = this.update(cx, |view, cx| {
                view.pro.deleting_snapshot = None;
                match outcome {
                    Ok(Ok(())) => {
                        view.load_system_info(cx);
                        view.show_toast(format!("Deleted APFS snapshot {name}"), false, cx);
                    }
                    Ok(Err(err)) => view.show_toast(err.to_string(), true, cx),
                    Err(_) => view.show_toast("Snapshot delete interrupted".to_owned(), true, cx),
                }
            });
        })
        .detach();
    }

    /// Empties the OS Trash off-thread and refreshes mounted volume capacity on success.
    pub(crate) fn empty_os_trash(&mut self, cx: &mut Context<'_, Self>) {
        if self.trashing || self.pro.emptying_trash {
            return;
        }
        self.pro.emptying_trash = true;
        cx.notify();
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let _ = tx.send_blocking(empty_trash());
        });
        cx.spawn(async move |this, cx| {
            let outcome = rx.recv().await;
            let _ = this.update(cx, |view, cx| {
                view.pro.emptying_trash = false;
                match outcome {
                    Ok(Ok(())) => {
                        view.load_system_info(cx);
                        view.show_toast("Trash emptied".to_owned(), false, cx);
                    }
                    Ok(Err(err)) => view.show_toast(err.to_string(), true, cx),
                    Err(_) => view.show_toast("Empty Trash interrupted".to_owned(), true, cx),
                }
            });
        })
        .detach();
    }

    /// Queries `.skt` binary index cache statistics off-thread.
    pub(crate) fn refresh_index_cache_stats(&mut self, cx: &mut Context<'_, Self>) {
        let store = self.live.index_store.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let _ = tx.send_blocking(store.stats());
        });
        cx.spawn(async move |this, cx| {
            if let Ok(stats) = rx.recv().await {
                let _ = this.update(cx, |view, cx| {
                    view.pro.index_cache_stats = stats;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Clears all persisted `.skt` index files off-thread and refreshes cache statistics.
    pub(crate) fn clear_index_cache(&mut self, cx: &mut Context<'_, Self>) {
        let store = self.live.index_store.clone();
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let res = store.clear();
            let stats = store.stats();
            let _ = tx.send_blocking((res, stats));
        });
        cx.spawn(async move |this, cx| {
            if let Ok((res, stats)) = rx.recv().await {
                let _ = this.update(cx, |view, cx| {
                    view.pro.index_cache_stats = stats;
                    match res {
                        Ok(0) => {
                            view.show_toast("Index cache is already empty".to_owned(), false, cx);
                        }
                        Ok(n) => {
                            let plural = if n == 1 { "" } else { "es" };
                            view.show_toast(format!("Cleared {n} cached index{plural}"), false, cx);
                        }
                        Err(err) => view.show_toast(err.to_string(), true, cx),
                    }
                });
            }
        })
        .detach();
    }
}
