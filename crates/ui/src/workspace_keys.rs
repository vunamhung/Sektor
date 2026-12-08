use gpui::{Context, Focusable as _, KeyDownEvent, ScrollStrategy, Window};
use sektor_core::NodeKind;

use crate::pro_state::{CleanupTab, move_selection};
use crate::state::ActiveSection;
use crate::workspace_view::WorkspaceView;

impl WorkspaceView {
    /// Handles global shortcuts (`Cmd/Ctrl+K/F/R`, `Escape`) and Explorer list keyboard navigation.
    pub(crate) fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let mods = &event.keystroke.modifiers;
        let cmd_or_ctrl = mods.platform || mods.control;
        let key = event.keystroke.key.as_str();
        let explorer_focused = self
            .search_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let cleanup_focused = self
            .pro
            .cleanup_search_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let any_input_focused = explorer_focused || cleanup_focused;

        if cmd_or_ctrl && key == "k" {
            self.close_context_menu(cx);
            self.toggle_palette(cx);
            return;
        }
        if cmd_or_ctrl && key == "f" {
            self.close_context_menu(cx);
            if self.section == ActiveSection::Cleanup && self.pro.cleanup_tab == CleanupTab::Bloat {
                self.pro.cleanup_search_input.read(cx).focus(window);
            } else {
                if self.section != ActiveSection::Explorer {
                    self.set_section(ActiveSection::Explorer, window, cx);
                }
                self.search_input.read(cx).focus(window);
            }
            return;
        }
        if cmd_or_ctrl && key == "r" {
            self.close_context_menu(cx);
            self.rescan_active(cx);
            return;
        }
        if key == "escape" {
            self.handle_escape(any_input_focused, window, cx);
            return;
        }

        if self.section != ActiveSection::Explorer
            || self.palette_open
            || explorer_focused
            || self.pro.context_menu.is_some()
        {
            return;
        }

        self.handle_explorer_key(key, cmd_or_ctrl, mods.alt || mods.shift, cx);
    }

    fn handle_escape(
        &mut self,
        input_focused: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.pro.context_menu.is_some() {
            self.close_context_menu(cx);
        } else if self.palette_open {
            self.close_palette(cx);
        } else if input_focused {
            self.focus_handle.focus(window);
            cx.notify();
        } else if self.pro.confirm_permanent_delete {
            self.cancel_permanent_delete(cx);
        } else if self.pro.confirm_delete_snapshot.is_some() {
            self.cancel_delete_snapshot(cx);
        } else if self.pro.selected_list_idx.take().is_some() {
            cx.notify();
        }
    }

    fn handle_explorer_key(
        &mut self,
        key: &str,
        cmd_or_ctrl: bool,
        other_mod: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let len = self.visible_entries.len();
        match key {
            "up" | "down" if !cmd_or_ctrl && !other_mod => {
                let (delta, strategy) = if key == "up" {
                    (-1, ScrollStrategy::Top)
                } else {
                    (1, ScrollStrategy::Bottom)
                };
                self.pro.selected_list_idx = move_selection(self.pro.selected_list_idx, len, delta);
                if let Some(idx) = self.pro.selected_list_idx {
                    self.pro.explorer_scroll.scroll_to_item(idx, strategy);
                }
                cx.notify();
            }
            "enter" if !cmd_or_ctrl && !other_mod => {
                if let Some(entry) = self.selected_visible_entry() {
                    let (id, kind) = (entry.node_id, entry.kind);
                    if kind == NodeKind::Directory {
                        self.focus_node(id, cx);
                    } else {
                        self.preview_node(id, cx);
                    }
                }
            }
            "backspace" if cmd_or_ctrl => {
                if let Some(id) = self.selected_visible_entry().map(|e| e.node_id) {
                    self.toggle_collect_node(id, cx);
                }
            }
            "backspace" if !other_mod => {
                self.navigate_up(cx);
            }
            "space" if !cmd_or_ctrl && !other_mod => {
                if let Some(id) = self.selected_visible_entry().map(|e| e.node_id) {
                    self.preview_node(id, cx);
                }
            }
            _ => {}
        }
    }

    fn selected_visible_entry(&self) -> Option<&crate::state::ListEntry> {
        let idx = self.pro.selected_list_idx?;
        self.visible_entries.get(idx)
    }
}
