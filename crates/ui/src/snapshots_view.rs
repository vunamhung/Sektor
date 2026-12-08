use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div,
};
use sektor_core::{HiddenSpaceBreakdown, SizeUnit, format_bytes, format_count};

use crate::primitives::{ButtonVariant, button, stat_chip};
use crate::snapshots_rows::render_snapshot_row;
use crate::theme::{ThemeColors, theme};
use crate::workspace_view::WorkspaceView;

/// Renders the Storage Health, Hidden Space Breakdown, and APFS Local Snapshots inspector.
pub fn render_snapshots(
    view: &WorkspaceView,
    cx: &mut Context<'_, WorkspaceView>,
) -> impl IntoElement {
    let colors = theme(cx);
    let unit = view.config.size_unit;
    let refresh = button(
        "snapshots-refresh",
        "Refresh",
        ButtonVariant::Secondary,
        false,
        colors,
    )
    .on_click(cx.listener(|this, _, _, cx| this.load_system_info(cx)));

    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.foreground)
                .child("Storage Health & APFS Snapshots"),
        )
        .child(refresh);

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_3()
        .child(header)
        .child(render_hidden_space_section(view, unit, colors))
        .child(render_snapshots_list(view, colors, cx))
}

fn render_hidden_space_section(view: &WorkspaceView, unit: SizeUnit, colors: ThemeColors) -> Div {
    let snap_count = view.pro.apfs_snapshots.len();
    let title = div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(colors.muted_foreground)
        .child("Hidden Space Breakdown");

    let body = if let Some(tree) = view.tree.as_deref() {
        let b = HiddenSpaceBreakdown::from_stats(&tree.stats, snap_count);
        let purgeable = b
            .purgeable_bytes
            .map_or_else(|| "N/A".to_owned(), |v| format_bytes(v, unit));
        let cloud = format!(
            "{} • {}",
            format_count(b.dataless_file_count),
            format_bytes(b.dataless_logical_bytes, unit)
        );
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(stat_chip(
                "Hidden Space",
                format_bytes(b.hidden_bytes, unit),
                colors,
            ))
            .child(stat_chip("Purgeable Space", purgeable, colors))
            .when_some(b.clone_overlap_bytes.filter(|&v| v > 0), |el, overlap| {
                el.child(stat_chip(
                    "APFS Clone Overlap",
                    format_bytes(overlap, unit),
                    colors,
                ))
            })
            .child(stat_chip("Cloud Dataless Stubs", cloud, colors))
            .child(stat_chip(
                "Permission Denied",
                format_count(b.permission_denied_count),
                colors,
            ))
            .child(stat_chip(
                "Local Snapshots",
                b.snapshot_count.to_string(),
                colors,
            ))
    } else {
        let hint =
            "Scan a volume or folder to compute hidden space, purgeable space, and cloud stubs.";
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(hint),
            )
            .child(stat_chip("Local Snapshots", snap_count.to_string(), colors))
    };

    div()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface)
        .flex()
        .flex_col()
        .gap_2()
        .child(title)
        .child(body)
}

fn render_snapshots_list(
    view: &WorkspaceView,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let count = view.pro.apfs_snapshots.len();
    let heading = div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(colors.muted_foreground)
        .child(format!("APFS Local Snapshots ({count})"));

    let card = div()
        .flex_1()
        .min_h_0()
        .rounded_lg()
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface)
        .p_2()
        .flex()
        .flex_col();

    let body = if count == 0 {
        card.items_center().justify_center().child(
            div()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child("No local APFS snapshots found."),
        )
    } else {
        let rows = view
            .pro
            .apfs_snapshots
            .iter()
            .map(|snap| render_snapshot_row(view, snap, colors, cx));
        card.child(
            div()
                .id("snapshots-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap_1p5()
                .children(rows),
        )
    };

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_1p5()
        .child(heading)
        .child(body)
}
