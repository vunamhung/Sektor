use std::ops::Range;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px, uniform_list,
};
use rust_i18n::t;
use sektor_core::{SizeUnit, format_bytes};

use crate::primitives::{ButtonVariant, badge, button};
use crate::state::CollectorItem;
use crate::theme::{ThemeColors, theme};
use crate::workspace_view::WorkspaceView;

/// Renders the bottom Collector staging bar and expandable staged-items drawer.
pub fn render_collector_bar(
    view: &WorkspaceView,
    cx: &mut Context<'_, WorkspaceView>,
) -> impl IntoElement {
    let colors = theme(cx);
    let unit = view.config.size_unit;
    let count = view.collector.len();
    let total = view.collector_total_bytes();
    let expanded = view.collector_expanded && count > 0;

    let left = if count == 0 {
        div()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(t!("collector.empty").into_owned())
    } else {
        let plural = if count == 1 { "" } else { "s" };
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(badge(format!("{count} item{plural}"), colors.accent))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.foreground)
                    .child(format!("{} reclaimable", format_bytes(total, unit))),
            )
    };

    let toggle_label = if expanded {
        t!("collector.collapse").into_owned()
    } else {
        t!("collector.expand").into_owned()
    };
    let trash_label = if view.trashing {
        "Moving to Trash...".to_owned()
    } else {
        t!("collector.move_to_trash").into_owned()
    };

    let trashing = view.trashing;
    let actions = div().flex().items_center().gap_2().when(count > 0, |el| {
        el.child(
            button(
                "collector-toggle",
                toggle_label,
                ButtonVariant::Ghost,
                expanded,
                colors,
            )
            .on_click(cx.listener(|this, _, _, cx| this.toggle_collector_expanded(cx))),
        )
        .when(!trashing, |el| {
            el.child(
                button(
                    "collector-clear",
                    t!("collector.clear").into_owned(),
                    ButtonVariant::Ghost,
                    false,
                    colors,
                )
                .on_click(cx.listener(|this, _, _, cx| this.clear_collector(cx))),
            )
        })
        .child(
            button(
                "collector-trash",
                trash_label,
                ButtonVariant::Danger,
                false,
                colors,
            )
            .when(trashing, |b| b.opacity(0.6).cursor_default())
            .on_click(cx.listener(|this, _, _, cx| this.trash_collector_items(cx))),
        )
    });

    let summary = div()
        .w_full()
        .px_4()
        .py_2()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(left)
        .child(actions);

    div()
        .w_full()
        .flex_shrink_0()
        .border_t_1()
        .border_color(colors.border)
        .bg(colors.surface)
        .flex()
        .flex_col()
        .when(expanded, |el| el.child(render_drawer(count, colors, cx)))
        .child(summary)
}

fn render_drawer(count: usize, colors: ThemeColors, cx: &mut Context<'_, WorkspaceView>) -> Div {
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
                    this.collector[range]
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
            .child(
                div()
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
                    ),
            )
            .child(
                div()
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
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.remove_collector_item(node_id, cx);
                                },
                            )),
                        )
                    }),
            ),
    )
}
