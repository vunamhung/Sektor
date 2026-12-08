use std::ops::Range;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, Div, FontWeight, InteractiveElement as _, MouseButton, MouseDownEvent,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, div, px, uniform_list,
};
use rust_i18n::t;
use sektor_core::{BloatFinding, SizeUnit, format_bytes};

use crate::cleanup_view::surface_card;
use crate::primitives::{ButtonVariant, badge, button, checkbox};
use crate::theme::{ThemeColors, theme};
use crate::workspace_view::WorkspaceView;

/// Renders the virtualized Dev & AI Bloat list for pre-filtered finding indices.
pub(crate) fn render_bloat_list(
    filtered: Vec<usize>,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let count = filtered.len();
    let list = uniform_list(
        "bloat-list",
        count,
        cx.processor(move |this, range: Range<usize>, _window, cx| {
            let colors = theme(cx);
            let unit = this.config.size_unit;
            filtered
                .get(range)
                .unwrap_or(&[])
                .iter()
                .filter_map(|&idx| this.bloat_findings.get(idx))
                .map(|f| {
                    let checked = this.selected_bloat.contains(&f.node_id);
                    let staged = this.is_collected(f.node_id);
                    render_bloat_row(f, unit, checked, staged, colors, cx)
                })
                .collect()
        }),
    )
    .flex_1()
    .size_full();
    surface_card(colors).p_2().flex_col().child(list)
}

fn render_bloat_row(
    finding: &BloatFinding,
    unit: SizeUnit,
    checked: bool,
    staged: bool,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let node_id = finding.node_id;
    let nid = u64::from(node_id.0);
    let path = finding.path.clone();

    let info = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .w_full()
                .truncate()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.foreground)
                .child(finding.rule_name.clone()),
        )
        .child(
            div()
                .w_full()
                .truncate()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(finding.relative_path.clone()),
        );

    let size_col = div()
        .w(px(80.0))
        .text_right()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(colors.foreground)
        .whitespace_nowrap()
        .child(format_bytes(finding.reclaimable_bytes, unit));

    let reveal = button(
        ("bloat-reveal", nid),
        t!("explorer.reveal").into_owned(),
        ButtonVariant::Ghost,
        false,
        colors,
    )
    .px_2()
    .py_0p5()
    .text_xs()
    .on_click(cx.listener(move |this, _, _, cx| this.reveal_path(path.clone(), cx)));

    let right = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap_2()
        .child(badge(
            finding.safety.label(),
            colors.safety_color(finding.safety),
        ))
        .child(badge(finding.category.label(), colors.muted_foreground))
        .child(size_col)
        .when(staged, |el| {
            el.child(badge(t!("explorer.collected").into_owned(), colors.accent))
        })
        .child(reveal);

    let chk = checkbox(("bloat-chk", nid), checked, "", colors)
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_bloat_selection(node_id, cx)));
    let left = div()
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .gap_2()
        .child(chk)
        .child(info);

    div().pb_1().child(
        div()
            .id(("bloat-row", nid))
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
            .child(left)
            .child(right),
    )
}
