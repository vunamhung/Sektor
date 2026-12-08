use std::ops::Range;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px, uniform_list,
};
use sektor_core::{SizeUnit, format_bytes};

use crate::primitives::{ButtonVariant, button};
use crate::state::CollectorItem;
use crate::theme::{ThemeColors, theme};
use crate::workspace_view::WorkspaceView;

/// Renders the expandable virtualized drawer listing staged Collector items.
pub(crate) fn render_collector_drawer(
    count: usize,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    div()
        .w_full()
        .h(px(160.0))
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(colors.border)
        .bg(colors.surface_elevated)
        .flex()
        .flex_col()
        .child(
            uniform_list(
                "collector-list",
                count,
                cx.processor(|this, range: Range<usize>, _window, cx| {
                    let colors = theme(cx);
                    let unit = this.config.size_unit;
                    let trashing = this.trashing;
                    this.collector
                        .get(range)
                        .unwrap_or(&[])
                        .iter()
                        .map(|item| render_collector_row(item, unit, trashing, colors, cx))
                        .collect()
                }),
            )
            .flex_1()
            .size_full(),
        )
}

fn render_collector_row(
    item: &CollectorItem,
    unit: SizeUnit,
    trashing: bool,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let node_id = item.node_id;
    let nid = u64::from(node_id.0);
    let info = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.foreground)
                .child(item.label.clone()),
        )
        .child(
            div()
                .truncate()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(item.path.display().to_string()),
        );
    let right = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.foreground)
                .whitespace_nowrap()
                .child(format_bytes(item.physical_size, unit)),
        )
        .when(!trashing, |el| {
            el.child(
                button(
                    ("collector-rm", nid),
                    "✕",
                    ButtonVariant::Ghost,
                    false,
                    colors,
                )
                .px_2()
                .py_0p5()
                .text_xs()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.remove_collector_item(node_id, cx);
                })),
            )
        });

    div().pb_1().child(
        div()
            .id(("collector-item", nid))
            .w_full()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(colors.surface)
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(info)
            .child(right),
    )
}
