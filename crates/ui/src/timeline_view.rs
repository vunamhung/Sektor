use std::ops::Range;

use gpui::{
    Context, Div, FontWeight, IntoElement, ParentElement as _, Styled as _, div, uniform_list,
};
use rust_i18n::t;
use sektor_core::{
    ScanRecord, SizeUnit, format_bytes, format_signed_delta, format_unix_timestamp,
    saturating_signed_diff,
};

use crate::primitives::badge;
use crate::theme::{ThemeColors, theme};
use crate::timeline_rows::{delta_color, render_delta_row, render_scan_row};
use crate::workspace_view::WorkspaceView;

/// Renders the Storage Timeline & Growth Diff view.
pub fn render_timeline(
    view: &WorkspaceView,
    cx: &mut Context<'_, WorkspaceView>,
) -> impl IntoElement {
    let colors = theme(cx);
    let unit = view.config.size_unit;

    let summary = match (&view.timeline.prev_scan, &view.timeline.curr_scan) {
        (Some(prev), Some(curr)) => render_summary_card(prev, curr, unit, colors),
        _ => div()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.surface)
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(t!("timeline.empty").into_owned()),
    };

    let deltas_section = section_box(
        "Directory Growth Deltas",
        render_deltas_list(view.timeline.deltas.len(), colors, cx),
        colors,
    );
    let history_section = section_box(
        t!("timeline.history").into_owned(),
        render_history_list(view.timeline.history.len(), colors, cx),
        colors,
    );

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_3()
        .child(
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.foreground)
                .child(t!("timeline.title").into_owned()),
        )
        .child(summary)
        .child(deltas_section)
        .child(history_section)
}

fn section_box(title: impl Into<gpui::SharedString>, body: Div, colors: ThemeColors) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_1p5()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.muted_foreground)
                .child(title.into()),
        )
        .child(body)
}

fn render_summary_card(
    prev: &ScanRecord,
    curr: &ScanRecord,
    unit: SizeUnit,
    colors: ThemeColors,
) -> Div {
    let net = saturating_signed_diff(curr.total_physical_bytes, prev.total_physical_bytes);
    let span = format!(
        "{} → {}",
        format_unix_timestamp(prev.scanned_at),
        format_unix_timestamp(curr.scanned_at)
    );
    let sizes = format!(
        "{} → {}",
        format_bytes(prev.total_physical_bytes, unit),
        format_bytes(curr.total_physical_bytes, unit)
    );

    div()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(curr.root_path.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(span),
                ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .gap_2()
                .child(div().text_xs().text_color(colors.foreground).child(sizes))
                .child(badge(
                    format_signed_delta(net, unit),
                    delta_color(net, colors),
                )),
        )
}

fn list_shell(colors: ThemeColors) -> Div {
    div()
        .flex_1()
        .min_h_0()
        .rounded_lg()
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface)
        .p_2()
        .flex()
        .flex_col()
}

fn render_deltas_list(
    count: usize,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let shell = list_shell(colors);
    if count == 0 {
        return shell.items_center().justify_center().child(
            div()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child("No directory size changes recorded yet."),
        );
    }
    shell.child(
        uniform_list(
            "diff-list",
            count,
            cx.processor(|this, range: Range<usize>, _window, cx| {
                let colors = theme(cx);
                let unit = this.config.size_unit;
                this.timeline.deltas[range]
                    .iter()
                    .map(|d| render_delta_row(d, unit, colors))
                    .collect()
            }),
        )
        .flex_1()
        .size_full(),
    )
}

fn render_history_list(
    count: usize,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let shell = list_shell(colors);
    if count == 0 {
        return shell.items_center().justify_center().child(
            div()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child("No scans recorded in history yet."),
        );
    }
    shell.child(
        uniform_list(
            "scans-list",
            count,
            cx.processor(|this, range: Range<usize>, _window, cx| {
                let colors = theme(cx);
                let unit = this.config.size_unit;
                this.timeline.history[range]
                    .iter()
                    .map(|scan| render_scan_row(scan, unit, colors, cx))
                    .collect()
            }),
        )
        .flex_1()
        .size_full(),
    )
}
