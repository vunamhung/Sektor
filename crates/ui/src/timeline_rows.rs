use std::path::PathBuf;

use gpui::{
    Context, Div, FontWeight, Hsla, InteractiveElement as _, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use sektor_core::{
    DirDelta, ScanRecord, SizeUnit, format_bytes, format_count, format_signed_delta,
    format_unix_timestamp,
};

use crate::primitives::badge;
use crate::state::format_duration_ms;
use crate::theme::ThemeColors;
use crate::workspace_view::WorkspaceView;

/// Renders a single directory growth delta row inside the Timeline diff list.
#[must_use]
pub fn render_delta_row(delta: &DirDelta, unit: SizeUnit, colors: ThemeColors) -> Div {
    let row_id = SharedString::from(format!("diff-{}", delta.rel_path));
    let range_txt = format!(
        "{} → {}",
        format_bytes(delta.prev_bytes, unit),
        format_bytes(delta.curr_bytes, unit)
    );
    let color = delta_color(delta.delta_bytes, colors);

    div().pb_1().child(
        div()
            .id(row_id)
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
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(colors.foreground)
                    .child(delta.rel_path.clone()),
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
                            .text_color(colors.muted_foreground)
                            .whitespace_nowrap()
                            .child(range_txt),
                    )
                    .child(badge(format_signed_delta(delta.delta_bytes, unit), color)),
            ),
    )
}

/// Renders one historical scan record row; clicking rescans that root.
pub fn render_scan_row(
    scan: &ScanRecord,
    unit: SizeUnit,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let uid = u64::try_from(scan.id).unwrap_or_default();
    let root = PathBuf::from(&scan.root_path);
    let meta = format!(
        "{} • {} files • {}",
        format_unix_timestamp(scan.scanned_at),
        format_count(scan.file_count),
        format_duration_ms(scan.duration_ms),
    );

    div().pb_1().child(
        div()
            .id(("scan-row", uid))
            .w_full()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .bg(colors.surface)
            .cursor_pointer()
            .hover(move |s| s.bg(colors.surface_hover))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .on_click(cx.listener(move |this, _, _, cx| this.start_scan_path(root.clone(), cx)))
            .child(
                div()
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
                            .child(scan.root_path.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(meta),
                    ),
            )
            .child(
                div()
                    .w(px(84.0))
                    .text_right()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.foreground)
                    .whitespace_nowrap()
                    .child(format_bytes(scan.total_physical_bytes, unit)),
            ),
    )
}

/// Maps a signed byte delta to a semantic growth/shrink color.
#[must_use]
pub fn delta_color(delta: i64, colors: ThemeColors) -> Hsla {
    match delta.cmp(&0) {
        std::cmp::Ordering::Greater => colors.danger,
        std::cmp::Ordering::Less => colors.success,
        std::cmp::Ordering::Equal => colors.muted_foreground,
    }
}
