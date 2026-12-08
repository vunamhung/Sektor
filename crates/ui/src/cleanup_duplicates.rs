use gpui::{
    Context, Div, FontWeight, InteractiveElement as _, MouseButton, MouseDownEvent,
    ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled as _, div,
};
use rust_i18n::t;
use sektor_core::{DuplicateGroup, NodeId, SizeUnit, format_bytes};

use crate::cleanup_tabs::{centered_card, collect_label_variant, tiny_btn};
use crate::cleanup_view::surface_card;
use crate::primitives::{ButtonVariant, badge, button};
use crate::theme::ThemeColors;
use crate::workspace_view::WorkspaceView;

/// Renders the lazy on-demand `Duplicates` sub-tab inside Smart Cleanup.
pub(crate) fn render_duplicates_tab(
    view: &WorkspaceView,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let unit = view.config.size_unit;
    let total_reclaim: u64 = view
        .pro
        .duplicates
        .iter()
        .fold(0u64, |acc, g| acc.saturating_add(g.reclaimable_bytes));
    let summary_text = if view.pro.dupes_scanning {
        "Scanning for exact duplicate files (>= 1 MB)...".to_owned()
    } else if view.pro.dupes_scanned {
        let n = view.pro.duplicates.len();
        let plural = if n == 1 { "" } else { "s" };
        format!(
            "{n} group{plural} • {} reclaimable",
            format_bytes(total_reclaim, unit)
        )
    } else {
        "Find exact content-identical duplicates (>= 1 MB) on demand.".to_owned()
    };

    let action_btn = if view.pro.dupes_scanning {
        button(
            "dupes-cancel",
            "Cancel",
            ButtonVariant::Danger,
            false,
            colors,
        )
        .on_click(cx.listener(|this, _, _, cx| this.cancel_duplicates_scan(cx)))
    } else {
        let lbl = if view.pro.dupes_scanned {
            "Rescan Duplicates"
        } else {
            "Scan Duplicates"
        };
        button("dupes-scan", lbl, ButtonVariant::Primary, false, colors)
            .on_click(cx.listener(|this, _, _, cx| this.start_duplicates_scan(cx)))
    };

    let bar = div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(summary_text),
        )
        .child(action_btn);

    let body = if view.pro.dupes_scanning {
        centered_card("Hashing candidate files off-thread...", colors)
    } else if !view.pro.dupes_scanned {
        centered_card(
            "Click Scan Duplicates to search for exact duplicate files (>= 1 MB).",
            colors,
        )
    } else if view.pro.duplicates.is_empty() {
        centered_card("No exact duplicate files (>= 1 MB) found.", colors)
    } else {
        let cards = view
            .pro
            .duplicates
            .iter()
            .enumerate()
            .map(|(idx, grp)| render_duplicate_group(view, idx, grp, unit, colors, cx));
        surface_card(colors).p_2().flex_col().child(
            div()
                .id("dupes-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_2()
                .children(cards),
        )
    };

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_3()
        .child(bar)
        .child(body)
}

fn render_duplicate_group(
    view: &WorkspaceView,
    group_idx: usize,
    group: &DuplicateGroup,
    unit: SizeUnit,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let header_title = format!(
        "{} copies • {} each • {} reclaimable",
        group.files.len(),
        format_bytes(group.size_bytes, unit),
        format_bytes(group.reclaimable_bytes, unit)
    );
    let stage_btn = tiny_btn(
        ("dupe-stage-extras", group_idx as u64),
        "Stage Extra Copies".to_owned(),
        ButtonVariant::Secondary,
        false,
        colors,
    )
    .on_click(cx.listener(move |this, _, _, cx| this.stage_duplicate_extras(group_idx, cx)));

    let rows = group.files.iter().enumerate().map(|(file_idx, file)| {
        render_duplicate_file_row(
            file.node_id,
            &file.relative_path,
            file_idx == 0,
            view.is_collected(file.node_id),
            colors,
            cx,
        )
    });

    div()
        .p_2p5()
        .rounded_md()
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface_elevated)
        .flex()
        .flex_col()
        .gap_1p5()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(header_title),
                )
                .child(stage_btn),
        )
        .children(rows)
}

fn render_duplicate_file_row(
    node_id: NodeId,
    rel_path: &str,
    is_newest: bool,
    staged: bool,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Stateful<Div> {
    let nid = u64::from(node_id.0);
    let (collect_lbl, collect_var) = collect_label_variant(staged);
    let mut left = div()
        .flex()
        .items_center()
        .flex_1()
        .min_w_0()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(colors.foreground)
                .child(rel_path.to_owned()),
        );
    if is_newest {
        left = left.child(badge("Newest · Keep", colors.success));
    }

    let right = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap_1p5()
        .child(
            tiny_btn(
                ("dupe-reveal", nid),
                t!("explorer.reveal").into_owned(),
                ButtonVariant::Ghost,
                false,
                colors,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.reveal_node(node_id, cx))),
        )
        .child(
            tiny_btn(
                ("dupe-collect", nid),
                collect_lbl,
                collect_var,
                staged,
                colors,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_collect_node(node_id, cx))),
        );

    div()
        .id(("dupe-file-row", nid))
        .w_full()
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                this.open_context_menu(node_id, ev.position, cx);
            }),
        )
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(left)
        .child(right)
}
