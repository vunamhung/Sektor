use gpui::{
    Context, Div, FontWeight, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, div,
};
use rust_i18n::t;
use sektor_core::{BloatFinding, BloatSafety, SizeUnit, format_bytes};

use crate::cleanup_bloat_rows::render_bloat_list;
use crate::cleanup_duplicates::render_duplicates_tab;
use crate::cleanup_tabs::{centered_card, render_largest_tab};
use crate::primitives::{ButtonVariant, button, stat_chip};
use crate::pro_state::{CleanupTab, filter_bloat_indices};
use crate::theme::{ThemeColors, theme};
use crate::workspace_view::WorkspaceView;

/// Renders the Smart Cleanup workspace with `Dev & AI Bloat`, `Largest Files`, and `Duplicates`.
pub fn render_cleanup(
    view: &WorkspaceView,
    cx: &mut Context<'_, WorkspaceView>,
) -> impl IntoElement {
    let colors = theme(cx);
    if view.tree.is_none() {
        return centered_card(t!("cleanup.empty").into_owned(), colors);
    }

    let body = match view.pro.cleanup_tab {
        CleanupTab::Bloat => render_bloat_tab(view, colors, cx),
        CleanupTab::Largest => render_largest_tab(view, colors, cx),
        CleanupTab::Duplicates => render_duplicates_tab(view, colors, cx),
    };

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_3()
        .child(render_tab_bar(view, colors, cx))
        .child(body)
}

fn render_tab_bar(
    view: &WorkspaceView,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let dupes_lbl = if view.pro.dupes_scanned {
        format!("Duplicates ({})", view.pro.duplicates.len())
    } else {
        "Duplicates".to_owned()
    };
    let tabs = [
        (
            "cleanup-tab-bloat",
            format!("Dev & AI Bloat ({})", view.bloat_findings.len()),
            CleanupTab::Bloat,
        ),
        (
            "cleanup-tab-largest",
            format!("Largest Files ({})", view.pro.largest_files.len()),
            CleanupTab::Largest,
        ),
        ("cleanup-tab-dupes", dupes_lbl, CleanupTab::Duplicates),
    ];
    div()
        .flex()
        .items_center()
        .gap_2()
        .children(tabs.into_iter().map(|(id, lbl, tab)| {
            button(
                id,
                lbl,
                ButtonVariant::Secondary,
                view.pro.cleanup_tab == tab,
                colors,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.set_cleanup_tab(tab, cx)))
        }))
}

fn render_bloat_tab(
    view: &WorkspaceView,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    if view.bloat_findings.is_empty() {
        return centered_card(t!("cleanup.no_findings").into_owned(), colors);
    }

    let unit = view.config.size_unit;
    let filtered = filter_bloat_indices(
        &view.bloat_findings,
        view.pro.cleanup_safety_filter,
        &view.pro.cleanup_query,
    );
    let list_area = if filtered.is_empty() {
        centered_card("No findings match the current filter.", colors)
    } else {
        render_bloat_list(filtered, colors, cx)
    };

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_3()
        .child(render_header(view.selected_bloat.len(), colors, cx))
        .child(render_summary_chips(&view.bloat_findings, unit, colors))
        .child(render_filter_bar(view, colors, cx))
        .child(list_area)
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

    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.foreground)
                .child(t!("cleanup.title").into_owned()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(safe_btn)
                .child(sel_btn),
        )
}

fn render_filter_bar(
    view: &WorkspaceView,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let pills = [
        ("filter-all", "All", None),
        ("filter-safe", "Safe", Some(BloatSafety::Safe)),
        ("filter-caution", "Caution", Some(BloatSafety::Caution)),
        ("filter-review", "Review", Some(BloatSafety::Review)),
    ];
    let safety_group = div()
        .flex()
        .items_center()
        .gap_1()
        .children(pills.into_iter().map(|(id, lbl, filter)| {
            button(
                id,
                lbl,
                ButtonVariant::Secondary,
                view.pro.cleanup_safety_filter == filter,
                colors,
            )
            .px_2p5()
            .py_1()
            .text_xs()
            .on_click(cx.listener(move |this, _, _, cx| this.set_cleanup_safety_filter(filter, cx)))
        }));
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(safety_group)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(view.pro.cleanup_search_input.clone()),
        )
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

pub(crate) fn surface_card(colors: ThemeColors) -> Div {
    div()
        .flex_1()
        .min_h_0()
        .rounded_lg()
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface)
        .flex()
}
