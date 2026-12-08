use std::sync::Arc;
use std::sync::atomic::Ordering;

use gpui::{Context, Entity, Focusable as _, KeyDownEvent, Subscription, Window};
use sektor_core::{
    NodeId, NodeKind, WindowGeometry, compute_sunburst, compute_treemap, format_bytes,
};

use crate::state::{ActiveSection, build_direct_entries, search_subtree_entries};
use crate::sunburst_canvas::{SunburstEvent, SunburstView};
use crate::text_input::{TextInput, TextInputEvent};
use crate::treemap_canvas::{TreemapEvent, TreemapView};
use crate::workspace_view::WorkspaceView;

const SEARCH_RESULT_LIMIT: usize = 200;
const SUNBURST_MAX_DEPTH: u8 = 4;

/// Wires child entity and window-bounds subscriptions for [`WorkspaceView`].
pub(crate) fn wire_subscriptions(
    search_input: &Entity<TextInput>,
    sunburst_view: &Entity<SunburstView>,
    treemap_view: &Entity<TreemapView>,
    window: &mut Window,
    cx: &mut Context<'_, WorkspaceView>,
) -> Vec<Subscription> {
    let search_sub = cx.subscribe(search_input, |this, _, event, cx| {
        if matches!(event, TextInputEvent::Change) {
            this.on_search_change(cx);
        }
    });
    let sunburst_sub = cx.subscribe(sunburst_view, |this, _, event, cx| match *event {
        SunburstEvent::Hover(node) if this.hovered_node != node => {
            this.hovered_node = node;
            cx.notify();
        }
        SunburstEvent::Hover(_) => {}
        SunburstEvent::DrillDown(id) => this.drill_into_chart_node(id, cx),
        SunburstEvent::NavigateUp => this.navigate_up(cx),
    });
    let treemap_sub = cx.subscribe(treemap_view, |this, _, event, cx| match *event {
        TreemapEvent::Hover(node) if this.hovered_node != node => {
            this.hovered_node = node;
            cx.notify();
        }
        TreemapEvent::Hover(_) => {}
        TreemapEvent::DrillDown(id) => this.drill_into_chart_node(id, cx),
    });
    let bounds_sub = cx.observe_window_bounds(window, |this, window, cx| {
        let size = window.bounds().size;
        let next = WindowGeometry {
            width: f32::from(size.width),
            height: f32::from(size.height),
        }
        .clamped();
        if (this.config.window.width - next.width).abs() >= 4.0
            || (this.config.window.height - next.height).abs() >= 4.0
        {
            this.config.window = next;
            this.schedule_config_save(cx);
        }
    });
    vec![search_sub, sunburst_sub, treemap_sub, bounds_sub]
}

impl WorkspaceView {
    /// Handles global keyboard shortcuts (`Cmd/Ctrl+K/F/R`, `Escape`, `Backspace`).
    pub(crate) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let cmd_or_ctrl = event.keystroke.modifiers.platform || event.keystroke.modifiers.control;
        let key = event.keystroke.key.as_str();
        let search_focused = self
            .search_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);

        if cmd_or_ctrl && key == "k" {
            self.toggle_palette(cx);
        } else if cmd_or_ctrl && key == "f" {
            if self.section != ActiveSection::Explorer {
                self.set_section(ActiveSection::Explorer, cx);
            }
            self.search_input.read(cx).focus(window);
        } else if cmd_or_ctrl && key == "r" {
            self.rescan_active(cx);
        } else if key == "escape" && self.palette_open {
            self.close_palette(cx);
        } else if key == "backspace"
            && !search_focused
            && !self.palette_open
            && self.section == ActiveSection::Explorer
        {
            self.navigate_up(cx);
        }
    }

    /// Recomputes and pushes Sunburst and Treemap geometry for the current focused directory.
    pub(crate) fn sync_visuals(&mut self, cx: &mut Context<'_, Self>) {
        let unit = self.config.size_unit;
        let Some(tree) = self.tree.as_deref() else {
            self.sunburst_view.update(cx, |v, cx| {
                v.set_data(Vec::new(), String::new(), String::new(), false, unit, cx);
            });
            self.treemap_view
                .update(cx, |v, cx| v.set_data(Vec::new(), unit, cx));
            return;
        };

        let focused = self.focused_node;
        let arcs = compute_sunburst(tree, focused, SUNBURST_MAX_DEPTH);
        let rects = compute_treemap(tree, focused);
        let can_go_up = focused != tree.root_id();
        let center_title = if focused == tree.root_id() {
            tree.root_path.file_name().map_or_else(
                || tree.root_path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
        } else {
            tree.name(focused).to_owned()
        };
        let focused_bytes = tree.node(focused).map_or(0, |n| n.physical_size);
        let center_sub = format_bytes(focused_bytes, unit);

        self.sunburst_view.update(cx, |v, cx| {
            v.set_data(arcs, center_title, center_sub, can_go_up, unit, cx);
        });
        self.treemap_view
            .update(cx, |v, cx| v.set_data(rects, unit, cx));
    }

    /// Focuses a directory node, resets search query, and updates charts and list rows.
    pub(crate) fn focus_node(&mut self, id: NodeId, cx: &mut Context<'_, Self>) {
        let Some(tree) = self.tree.clone() else {
            return;
        };
        let Some(node) = tree.node(id) else {
            return;
        };
        if node.deleted || node.kind != NodeKind::Directory {
            return;
        }
        self.focused_node = id;
        self.hovered_node = None;
        self.clear_search_query(cx);
        self.visible_entries = build_direct_entries(&tree, id);
        self.sync_visuals(cx);
        cx.notify();
    }

    /// Handles clicking a Sunburst or Treemap segment (drills into dirs, or opens parent dir).
    pub(crate) fn drill_into_chart_node(&mut self, id: NodeId, cx: &mut Context<'_, Self>) {
        let Some(node) = self.tree.as_deref().and_then(|t| t.node(id)) else {
            return;
        };
        if node.kind == NodeKind::Directory {
            self.focus_node(id, cx);
        } else if let Some(parent) = node.parent
            && parent != self.focused_node
        {
            self.focus_node(parent, cx);
        }
    }

    /// Jumps to the parent directory of a file search result.
    pub(crate) fn focus_parent_of(&mut self, id: NodeId, cx: &mut Context<'_, Self>) {
        let Some(tree) = self.tree.as_deref() else {
            return;
        };
        let parent = tree
            .node(id)
            .and_then(|n| n.parent)
            .unwrap_or_else(|| tree.root_id());
        self.focus_node(parent, cx);
    }

    /// Navigates one level up toward the scan root.
    pub(crate) fn navigate_up(&mut self, cx: &mut Context<'_, Self>) {
        let parent = self
            .tree
            .as_deref()
            .and_then(|t| t.node(self.focused_node))
            .and_then(|n| n.parent);
        if let Some(pid) = parent {
            self.focus_node(pid, cx);
        }
    }

    /// Responds to edits in the Explorer search box, offloading fuzzy search off the UI thread.
    pub(crate) fn on_search_change(&mut self, cx: &mut Context<'_, Self>) {
        let query = self.search_input.read(cx).value().to_owned();
        if query == self.search_query {
            return;
        }
        self.search_query = query;
        self.refresh_visible_entries(cx);
    }

    /// Recomputes `visible_entries` synchronously for direct children or asynchronously for search.
    pub(crate) fn refresh_visible_entries(&mut self, cx: &mut Context<'_, Self>) {
        let seq = self
            .search_seq
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        let Some(tree) = self.tree.clone() else {
            self.visible_entries.clear();
            cx.notify();
            return;
        };
        if self.search_query.trim().is_empty() {
            self.visible_entries = build_direct_entries(&tree, self.focused_node);
            cx.notify();
            return;
        }

        let focused = self.focused_node;
        let query = self.search_query.clone();
        let cancel = Arc::clone(&self.search_seq);
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let hits =
                search_subtree_entries(&tree, focused, &query, SEARCH_RESULT_LIMIT, &cancel, seq);
            let _ = tx.send_blocking(hits);
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Some(hits)) = rx.recv().await {
                let _ = this.update(cx, |view, cx| {
                    if view.search_seq.load(Ordering::Acquire) == seq {
                        view.visible_entries = hits;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    /// Resets the search box and bumps the search generation counter.
    pub(crate) fn clear_search_query(&mut self, cx: &mut Context<'_, Self>) {
        self.search_seq.fetch_add(1, Ordering::AcqRel);
        if !self.search_query.is_empty() || !self.search_input.read(cx).value().is_empty() {
            self.search_query.clear();
            self.search_input
                .update(cx, |input, cx| input.set_value("", cx));
        }
    }
}
