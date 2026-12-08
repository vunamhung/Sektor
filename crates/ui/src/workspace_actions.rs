use std::path::PathBuf;
use std::time::Duration;

use async_channel::Receiver;
use gpui::{Context, Window};
use rust_i18n::t;
use sektor_core::{CoreError, NodeId, SizeUnit, ThemePreference};
use sektor_infra::Database;
use sektor_platform::{
    open_full_disk_access_settings, pick_folder_dialog, preview_quick_look, reveal_in_file_manager,
};

use crate::state::{ActiveSection, ExplorerMode, TimelineState};
use crate::theme::{apply_theme, next_theme_preference};
use crate::workspace_view::WorkspaceView;

impl WorkspaceView {
    /// Cycles between Light and Dark themes and persists the updated preference.
    pub fn toggle_theme(&mut self, cx: &mut Context<'_, Self>) {
        let next = next_theme_preference(self.config.theme);
        self.set_theme(next, cx);
    }

    /// Switches the active sidebar section.
    pub(crate) fn set_section(
        &mut self,
        section: ActiveSection,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.section = section;
        self.focus_handle.focus(window);
        self.pro.context_menu = None;
        self.pro.confirm_permanent_delete = false;
        self.pro.confirm_delete_snapshot = None;
        match section {
            ActiveSection::Timeline => {
                let root = self
                    .tree
                    .as_ref()
                    .map(|t| t.root_path.to_string_lossy().into_owned());
                self.refresh_timeline(root, cx);
            }
            ActiveSection::Snapshots => self.load_system_info(cx),
            ActiveSection::Settings => {
                self.load_system_info(cx);
                self.refresh_index_cache_stats(cx);
            }
            ActiveSection::Explorer | ActiveSection::Cleanup => {}
        }
        cx.notify();
    }

    /// Switches between Sunburst, Treemap, and List views inside Explorer.
    pub(crate) fn set_explorer_mode(&mut self, mode: ExplorerMode, cx: &mut Context<'_, Self>) {
        self.explorer_mode = mode;
        cx.notify();
    }

    /// Toggles the Command Palette overlay.
    pub(crate) fn toggle_palette(&mut self, cx: &mut Context<'_, Self>) {
        self.palette_open = !self.palette_open;
        cx.notify();
    }

    /// Closes the Command Palette overlay.
    pub(crate) fn close_palette(&mut self, cx: &mut Context<'_, Self>) {
        self.palette_open = false;
        cx.notify();
    }

    /// Applies and persists a theme preference asynchronously.
    pub(crate) fn set_theme(&mut self, pref: ThemePreference, cx: &mut Context<'_, Self>) {
        self.config.theme = pref;
        apply_theme(pref, cx);
        self.save_config_async();
        cx.notify();
    }

    /// Applies and persists the byte size unit preference and refreshes charts.
    pub(crate) fn set_size_unit(&mut self, unit: SizeUnit, cx: &mut Context<'_, Self>) {
        self.config.size_unit = unit;
        self.sync_visuals(cx);
        self.save_config_async();
        self.show_toast(t!("settings.save_toast").into_owned(), false, cx);
    }

    /// Opens the native folder picker off-thread and scans the chosen folder.
    pub(crate) fn choose_folder_and_scan(&mut self, cx: &mut Context<'_, Self>) {
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let _ = tx.send_blocking(pick_folder_dialog());
        });
        cx.spawn(async move |this, cx| {
            if let Ok(res) = rx.recv().await {
                let _ = this.update(cx, |view, cx| match res {
                    Ok(Some(path)) => view.open_root_smart(path, cx),
                    Ok(None) => {}
                    Err(err) => view.show_toast(err.to_string(), true, cx),
                });
            }
        })
        .detach();
    }

    /// Reveals a tree node in the OS file manager off the UI thread.
    pub(crate) fn reveal_node(&mut self, id: NodeId, cx: &mut Context<'_, Self>) {
        let Some(path) = self.live_node_path(id) else {
            return;
        };
        self.reveal_path(path, cx);
    }

    /// Reveals an arbitrary path in the OS file manager off the UI thread.
    pub(crate) fn reveal_path(&mut self, path: PathBuf, cx: &mut Context<'_, Self>) {
        self.run_platform_op(cx, move || reveal_in_file_manager(&path));
    }

    /// Launches macOS Quick Look preview for a tree node off the UI thread.
    pub(crate) fn preview_node(&mut self, id: NodeId, cx: &mut Context<'_, Self>) {
        let Some(path) = self.live_node_path(id) else {
            return;
        };
        self.run_platform_op(cx, move || preview_quick_look(&path));
    }

    /// Opens macOS Full Disk Access settings off the UI thread.
    pub(crate) fn open_fda_settings(&mut self, cx: &mut Context<'_, Self>) {
        self.run_platform_op(cx, open_full_disk_access_settings);
    }

    /// Displays an auto-dismissing toast notification.
    pub(crate) fn show_toast(
        &mut self,
        message: String,
        is_error: bool,
        cx: &mut Context<'_, Self>,
    ) {
        self.toast_seq = self.toast_seq.wrapping_add(1);
        let seq = self.toast_seq;
        self.toast = Some((message, is_error));
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(4)).await;
            let _ = this.update(cx, |view, cx| {
                if view.toast_seq == seq {
                    view.toast = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Debounces persisting `self.config` during rapid updates such as window resizing.
    pub(crate) fn schedule_config_save(&mut self, cx: &mut Context<'_, Self>) {
        self.config_save_seq = self.config_save_seq.wrapping_add(1);
        let seq = self.config_save_seq;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let _ = this.update(cx, |view, _| {
                if view.config_save_seq == seq {
                    view.save_config_async();
                }
            });
        })
        .detach();
    }

    /// Persists `self.config` atomically on the background runtime.
    pub(crate) fn save_config_async(&self) {
        let store = self.config_store.clone();
        let cfg = self.config.clone();
        self.runtime.spawn_blocking(move || {
            if let Err(err) = store.save(&cfg) {
                tracing::warn!(%err, "failed to persist config");
            }
        });
    }

    pub(crate) fn run_platform_op<F>(&self, cx: &mut Context<'_, Self>, op: F)
    where
        F: FnOnce() -> Result<(), CoreError> + Send + 'static,
    {
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let _ = tx.send_blocking(op());
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Err(err)) = rx.recv().await {
                let _ = this.update(cx, |view, cx| view.show_toast(err.to_string(), true, cx));
            }
        })
        .detach();
    }
}

pub(crate) fn spawn_timeline_apply(
    rx: Receiver<TimelineState>,
    timeline_seq: u64,
    cx: &mut Context<'_, WorkspaceView>,
) {
    cx.spawn(async move |this, cx| {
        if let Ok(timeline) = rx.recv().await {
            let _ = this.update(cx, |view, cx| {
                if view.timeline_seq == timeline_seq {
                    view.timeline = timeline;
                    cx.notify();
                }
            });
        }
    })
    .detach();
}

pub(crate) fn load_timeline_blocking(db: &Database, preferred_root: Option<&str>) -> TimelineState {
    let history = db.list_scans(None, 50).unwrap_or_else(|err| {
        tracing::warn!(%err, "failed to load scan history");
        Vec::new()
    });
    let diff_root = preferred_root
        .map(str::to_owned)
        .or_else(|| history.first().map(|s| s.root_path.clone()));
    let (prev_scan, curr_scan, deltas) = match diff_root
        .as_deref()
        .and_then(|root| db.latest_diff_for_root(root).transpose())
    {
        Some(Ok((prev, curr, deltas))) => (Some(prev), Some(curr), deltas),
        Some(Err(err)) => {
            tracing::warn!(%err, "failed to compute scan diff");
            (None, None, Vec::new())
        }
        None => (None, None, Vec::new()),
    };
    TimelineState {
        history,
        prev_scan,
        curr_scan,
        deltas,
    }
}
