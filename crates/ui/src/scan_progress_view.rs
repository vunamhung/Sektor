use gpui::{
    Context, Div, FontWeight, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    div, px,
};
use rust_i18n::t;
use sektor_core::{SizeUnit, format_bytes, format_count};

use crate::primitives::{ButtonVariant, badge, button, progress_bar};
use crate::state::ScanProgress;
use crate::theme::ThemeColors;
use crate::workspace_view::WorkspaceView;

/// Renders a compact top scanning banner with completion percentage and progress bar.
pub(crate) fn render_scanning_banner(
    progress: &ScanProgress,
    unit: SizeUnit,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let pct = progress.percent();
    let title = format!("Scanning {}...", progress.root.display());
    let counters = format_progress_counters(progress, unit);
    let current = active_path_label(progress);

    let header = div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.foreground)
                .truncate()
                .child(title),
        )
        .child(badge(format!("{pct}%"), colors.accent))
        .child(
            div()
                .text_xs()
                .text_color(colors.muted_foreground)
                .whitespace_nowrap()
                .child(counters),
        );

    let info = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_1p5()
        .child(header)
        .child(progress_bar(
            progress.progress_ratio,
            colors.accent,
            colors.border,
            6.0,
        ))
        .child(
            div()
                .w_full()
                .truncate()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(current),
        );

    div()
        .w_full()
        .px_3()
        .py_2()
        .rounded_lg()
        .border_1()
        .border_color(colors.accent)
        .bg(colors.surface_elevated)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(info)
        .child(cancel_button(colors, cx))
}

/// Renders a centered live scan progress card when no previous tree is loaded yet.
pub(crate) fn render_scanning_card(
    progress: &ScanProgress,
    unit: SizeUnit,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let pct = progress.percent();
    let title = format!("Scanning {}", progress.root.display());
    let counters = format_progress_counters(progress, unit);
    let current = active_path_label(progress);

    let card = div()
        .w(px(520.0))
        .max_w_full()
        .p_6()
        .rounded_lg()
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface)
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(title),
                )
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::BOLD)
                        .text_color(colors.accent)
                        .whitespace_nowrap()
                        .child(format!("{pct}%")),
                ),
        )
        .child(progress_bar(
            progress.progress_ratio,
            colors.accent,
            colors.border,
            8.0,
        ))
        .child(
            div()
                .text_xs()
                .text_color(colors.foreground)
                .child(counters),
        )
        .child(
            div()
                .w_full()
                .truncate()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(current),
        )
        .child(
            div()
                .pt_1()
                .flex()
                .justify_end()
                .child(cancel_button(colors, cx)),
        );

    div()
        .flex_1()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(card)
}

fn format_progress_counters(progress: &ScanProgress, unit: SizeUnit) -> String {
    let bytes_text = match progress.expected_bytes {
        Some(expected) if expected > 0 => format!(
            "{} / ~{}",
            format_bytes(progress.bytes, unit),
            format_bytes(expected, unit),
        ),
        _ => format_bytes(progress.bytes, unit),
    };
    format!(
        "{} files • {} dirs • {bytes_text}",
        format_count(progress.files),
        format_count(progress.dirs),
    )
}

fn active_path_label(progress: &ScanProgress) -> String {
    if progress.current_path.is_empty() {
        t!("explorer.scanning").into_owned()
    } else {
        progress.current_path.clone()
    }
}

fn cancel_button(colors: ThemeColors, cx: &mut Context<'_, WorkspaceView>) -> gpui::Stateful<Div> {
    button(
        "scan-cancel-btn",
        t!("explorer.cancel").into_owned(),
        ButtonVariant::Danger,
        false,
        colors,
    )
    .on_click(cx.listener(|this, _, _, cx| this.cancel_scan(cx)))
}
