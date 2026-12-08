use std::ops::Range;

use gpui::{
    Context, Div, FontWeight, InteractiveElement as _, MouseButton, MouseDownEvent,
    ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled as _, div, px,
    uniform_list,
};
use rust_i18n::t;
use sektor_core::{LargestFileEntry, SizeUnit, format_bytes};

use crate::cleanup_view::surface_card;
use crate::primitives::{ButtonVariant, badge, button, stat_chip};
use crate::theme::{ThemeColors, theme};
use crate::workspace_view::WorkspaceView;

/// Renders the `Largest Files` sub-tab inside Smart Cleanup with a virtualized `uniform_list`.
pub(crate) fn render_largest_tab(
    view: &WorkspaceView,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let count = view.pro.largest_files.len();
    if count == 0 {
        return centered_card(
            "No locally resident files >= 50 MB found in this scan.",
            colors,
        );
    }
    let unit = view.config.size_unit;
    let total: u64 = view
        .pro
        .largest_files
        .iter()
        .fold(0u64, |acc, e| acc.saturating_add(e.physical_size));
    let summary = div()
        .flex()
        .items_center()
        .flex_wrap()
        .gap_2()
        .child(stat_chip("Files (>= 50 MB)", count.to_string(), colors))
        .child(stat_chip(
            "Combined Size",
            format_bytes(total, unit),
            colors,
        ));

    let list = uniform_list(
        "largest-list",
        count,
        cx.processor(|this, range: Range<usize>, _window, cx| {
            let colors = theme(cx);
            let unit = this.config.size_unit;
            this.pro
                .largest_files
                .get(range)
                .unwrap_or(&[])
                .iter()
                .map(|entry| {
                    let staged = this.is_collected(entry.node_id);
                    render_largest_row(entry, unit, staged, colors, cx)
                })
                .collect()
        }),
    )
    .flex_1()
    .size_full();

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_3()
        .child(summary)
        .child(surface_card(colors).p_2().flex_col().child(list))
}

fn render_largest_row(
    entry: &LargestFileEntry,
    unit: SizeUnit,
    staged: bool,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let node_id = entry.node_id;
    let nid = u64::from(node_id.0);
    let info = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.foreground)
                .child(entry.name.clone()),
        )
        .child(
            div()
                .truncate()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(entry.relative_path.clone()),
        );

    let (collect_lbl, collect_var) = collect_label_variant(staged);
    let right = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap_1p5()
        .child(badge(
            entry.category.label(),
            colors.category_color(entry.category),
        ))
        .child(
            div()
                .w(px(76.0))
                .text_right()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.foreground)
                .whitespace_nowrap()
                .child(format_bytes(entry.physical_size, unit)),
        )
        .child(
            tiny_btn(
                ("largest-reveal", nid),
                t!("explorer.reveal").into_owned(),
                ButtonVariant::Ghost,
                false,
                colors,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.reveal_node(node_id, cx))),
        )
        .child(
            tiny_btn(
                ("largest-preview", nid),
                t!("explorer.preview").into_owned(),
                ButtonVariant::Ghost,
                false,
                colors,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.preview_node(node_id, cx))),
        )
        .child(
            tiny_btn(
                ("largest-collect", nid),
                collect_lbl,
                collect_var,
                staged,
                colors,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_collect_node(node_id, cx))),
        );

    div().pb_1().child(
        div()
            .id(("largest-row", nid))
            .w_full()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .bg(colors.surface)
            .hover(move |s| s.bg(colors.surface_hover))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    this.open_context_menu(node_id, ev.position, cx);
                }),
            )
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(info)
            .child(right),
    )
}

pub(crate) fn collect_label_variant(staged: bool) -> (String, ButtonVariant) {
    if staged {
        (
            t!("explorer.collected").into_owned(),
            ButtonVariant::Primary,
        )
    } else {
        (
            t!("explorer.collect").into_owned(),
            ButtonVariant::Secondary,
        )
    }
}

pub(crate) fn centered_card(msg: impl Into<gpui::SharedString>, colors: ThemeColors) -> Div {
    surface_card(colors)
        .size_full()
        .items_center()
        .justify_center()
        .text_sm()
        .text_color(colors.muted_foreground)
        .child(msg.into())
}

pub(crate) fn tiny_btn(
    id: (&'static str, u64),
    label: String,
    variant: ButtonVariant,
    selected: bool,
    colors: ThemeColors,
) -> Stateful<Div> {
    button(id, label, variant, selected, colors)
        .px_2()
        .py_0p5()
        .text_xs()
}
