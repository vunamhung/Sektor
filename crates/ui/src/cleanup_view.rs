use std::ops::Range;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px, uniform_list,
};
use rust_i18n::t;
use sektor_core::{BloatFinding, BloatSafety, SizeUnit, format_bytes};

use crate::primitives::{ButtonVariant, badge, button, checkbox, stat_chip};
use crate::theme::{ThemeColors, theme};
use crate::workspace_view::WorkspaceView;

/// Renders the Dev & AI Bloat Intelligence cleanup view.
pub fn render_cleanup(
    view: &WorkspaceView,
    cx: &mut Context<'_, WorkspaceView>,
) -> impl IntoElement {
    let colors = theme(cx);
    if view.tree.is_none() || view.bloat_findings.is_empty() {
        let msg = if view.tree.is_none() {
            t!("cleanup.empty").into_owned()
        } else {
            t!("cleanup.no_findings").into_owned()
        };
        return surface_card(colors)
            .size_full()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(msg);
    }

    let unit = view.config.size_unit;
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_3()
        .child(render_header(view.selected_bloat.len(), colors, cx))
        .child(render_summary_chips(&view.bloat_findings, unit, colors))
        .child(render_list(view.bloat_findings.len(), colors, cx))
}

fn render_header(sel: usize, colors: ThemeColors, cx: &mut Context<'_, WorkspaceView>) -> Div {
    let safe_lbl = t!("cleanup.stage_safe").into_owned();
    let sel_lbl = if sel > 0 {
        format!("{} ({sel})", t!("cleanup.stage_selected"))
    } else {
        t!("cleanup.stage_selected").into_owned()
    };
    let safe_btn = button(
        "cleanup-stage-safe",
        safe_lbl,
        ButtonVariant::Primary,
        false,
        colors,
    )
    .on_click(cx.listener(|this, _, _, cx| this.stage_all_safe_bloat(cx)));
    let sel_btn = button(
        "cleanup-stage-selected",
        sel_lbl,
        ButtonVariant::Secondary,
        sel > 0,
        colors,
    )
    .on_click(cx.listener(|this, _, _, cx| this.stage_selected_bloat(cx)));

    let title = div()
        .text_base()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(colors.foreground)
        .child(t!("cleanup.title").into_owned());
    let btns = div()
        .flex()
        .items_center()
        .gap_2()
        .child(safe_btn)
        .child(sel_btn);
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(title)
        .child(btns)
}

fn render_summary_chips(findings: &[BloatFinding], unit: SizeUnit, colors: ThemeColors) -> Div {
    let (mut total, mut safe, mut caution, mut review) = (0u64, (0usize, 0u64), (0, 0), (0, 0));
    for f in findings {
        total = total.saturating_add(f.reclaimable_bytes);
        let b = match f.safety {
            BloatSafety::Safe => &mut safe,
            BloatSafety::Caution => &mut caution,
            BloatSafety::Review => &mut review,
        };
        b.0 += 1;
        b.1 = b.1.saturating_add(f.reclaimable_bytes);
    }
    let specs = [
        ("Total Reclaimable".to_owned(), total),
        (format!("Safe ({})", safe.0), safe.1),
        (format!("Caution ({})", caution.0), caution.1),
        (format!("Review ({})", review.0), review.1),
    ];
    div().flex().items_center().flex_wrap().gap_2().children(
        specs
            .into_iter()
            .map(|(lbl, bytes)| stat_chip(lbl, format_bytes(bytes, unit), colors)),
    )
}

fn surface_card(colors: ThemeColors) -> Div {
    div()
        .flex_1()
        .min_h_0()
        .rounded_lg()
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface)
        .flex()
}

fn render_list(count: usize, colors: ThemeColors, cx: &mut Context<'_, WorkspaceView>) -> Div {
    let list = uniform_list(
        "bloat-list",
        count,
        cx.processor(|this, range: Range<usize>, _window, cx| {
            let colors = theme(cx);
            let unit = this.config.size_unit;
            this.bloat_findings[range]
                .iter()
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
    let reveal_lbl = t!("explorer.reveal").into_owned();
    let reveal = button(
        ("bloat-reveal", nid),
        reveal_lbl,
        ButtonVariant::Ghost,
        false,
        colors,
    )
    .px_2()
    .py_0p5()
    .text_xs()
    .on_click(cx.listener(move |this, _, _, cx| this.reveal_path(path.clone(), cx)));

    let safety_col = colors.safety_color(finding.safety);
    let right = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap_2()
        .child(badge(finding.safety.label(), safety_col))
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
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(left)
            .child(right),
    )
}
