use std::ops::Range;

use gpui::{AnyElement, Context, IntoElement, ParentElement as _, Styled as _, div, uniform_list};
use rust_i18n::t;

use crate::explorer_row::render_entry_row;
use crate::theme::{ThemeColors, theme};
use crate::workspace_view::WorkspaceView;

/// Renders the virtualized Explorer item list (or empty-match hint).
pub fn render_explorer_list(
    entry_count: usize,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> AnyElement {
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
                    this.visible_entries[range]
                        .iter()
                        .map(|e| {
                            let staged = this.is_collected(e.node_id);
                            render_entry_row(
                                e,
                                unit,
                                staged,
                                hovered == Some(e.node_id),
                                colors,
                                cx,
                            )
                        })
                        .collect()
                }),
            )
            .flex_1()
            .size_full(),
        )
        .into_any_element()
}
