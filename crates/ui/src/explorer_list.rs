use std::ops::Range;

use gpui::{AnyElement, Context, IntoElement, ParentElement as _, Styled as _, div, uniform_list};
use rust_i18n::t;

use sektor_core::SizeUnit;

use crate::explorer_row::render_entry_row;
use crate::theme::{ThemeColors, theme};
use crate::workspace_view::WorkspaceView;

/// Display flags for a single virtualized Explorer list row.
#[derive(Debug, Clone, Copy)]
pub struct RowRenderState {
    pub row_idx: usize,
    pub unit: SizeUnit,
    pub staged: bool,
    pub is_hovered: bool,
    pub is_selected: bool,
}

/// Renders the virtualized Explorer item list (or empty-match hint).
pub fn render_explorer_list(
    view: &WorkspaceView,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> AnyElement {
    let entry_count = view.visible_entries.len();
    let card = div()
        .flex_1()
        .h_full()
        .min_w_0()
        .min_h_0()
        .rounded_lg()
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface)
        .flex();

    if entry_count == 0 {
        return card
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(t!("explorer.no_matches").into_owned())
            .into_any_element();
    }

    card.p_2()
        .flex_col()
        .child(
            uniform_list(
                "explorer-list",
                entry_count,
                cx.processor(|this, range: Range<usize>, _window, cx| {
                    let colors = theme(cx);
                    let unit = this.config.size_unit;
                    let hovered = this.hovered_node;
                    let selected_idx = this.pro.selected_list_idx;
                    let start = range.start;
                    this.visible_entries
                        .get(range)
                        .unwrap_or(&[])
                        .iter()
                        .enumerate()
                        .map(|(offset, e)| {
                            let row_idx = start + offset;
                            let state = RowRenderState {
                                row_idx,
                                unit,
                                staged: this.is_collected(e.node_id),
                                is_hovered: hovered == Some(e.node_id),
                                is_selected: selected_idx == Some(row_idx),
                            };
                            render_entry_row(e, state, colors, cx)
                        })
                        .collect()
                }),
            )
            .track_scroll(view.pro.explorer_scroll.clone())
            .flex_1()
            .size_full(),
        )
        .into_any_element()
}
