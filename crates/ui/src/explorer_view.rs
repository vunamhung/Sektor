use gpui::{
    AnyElement, Context, Div, FontWeight, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px,
};
use rust_i18n::t;
use sektor_core::{SizeUnit, format_bytes, format_count};

use crate::explorer_controls::{render_stats_strip, render_top_controls};
use crate::explorer_list::render_explorer_list;
use crate::primitives::{ButtonVariant, button};
use crate::state::{ExplorerMode, ScanProgress};
use crate::theme::{ThemeColors, theme};
use crate::workspace_view::WorkspaceView;

/// Renders the main Explorer workspace (onboarding, live scan banner, controls, charts, list).
pub fn render_explorer(
    view: &WorkspaceView,
    cx: &mut Context<'_, WorkspaceView>,
) -> impl IntoElement {
    let colors = theme(cx);
    let unit = view.config.size_unit;
    let mut root = div().flex().flex_col().flex_1().min_h_0().min_w_0().gap_3();

    if let Some(progress) = &view.scan_progress {
        root = root.child(render_scanning_banner(progress, unit, colors, cx));
    }

    let Some(tree) = view.tree.as_deref() else {
        if view.scan_progress.is_none() {
            root = root.child(render_onboarding(view, colors, cx));
        }
        return root;
    };

    let list_pane = render_explorer_list(view.visible_entries.len(), colors, cx);
    let main_body = render_main_split(view, list_pane, colors);

    root.child(render_top_controls(tree, view, colors, cx))
        .child(render_stats_strip(tree, unit, colors))
        .child(view.search_input.clone())
        .child(main_body)
}

fn render_main_split(
    view: &WorkspaceView,
    list_pane: AnyElement,
    colors: ThemeColors,
) -> AnyElement {
    let split = div().flex().flex_1().min_h_0().min_w_0().gap_3();
    match view.explorer_mode {
        ExplorerMode::Sunburst => split
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .min_h_0()
                    .p_3()
                    .rounded_lg()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface)
                    .child(view.sunburst_view.clone()),
            )
            .child(list_pane)
            .into_any_element(),
        ExplorerMode::Treemap => split
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .min_h_0()
                    .child(view.treemap_view.clone()),
            )
            .child(list_pane)
            .into_any_element(),
        ExplorerMode::List => div()
            .flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(list_pane)
            .into_any_element(),
    }
}

fn render_onboarding(
    view: &WorkspaceView,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let mut actions = div().flex().items_center().justify_center().gap_2();
    if let Some(home_path) = dirs::home_dir() {
        actions = actions.child(
            button(
                "onboard-scan-home",
                "Scan Home Folder",
                ButtonVariant::Primary,
                false,
                colors,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.start_scan_path(home_path.clone(), cx);
            })),
        );
    }
    if let Some(vol) = view.volumes.first().cloned() {
        let mount = vol.mount_point;
        actions = actions.child(
            button(
                "onboard-scan-vol",
                format!("Scan {}", vol.name),
                ButtonVariant::Secondary,
                false,
                colors,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.start_scan_path(mount.clone(), cx))),
        );
    }
    actions = actions.child(
        button(
            "onboard-choose-folder",
            t!("sidebar.choose_folder").into_owned(),
            ButtonVariant::Secondary,
            false,
            colors,
        )
        .on_click(cx.listener(|this, _, _, cx| this.choose_folder_and_scan(cx))),
    );

    let card = div()
        .max_w(px(520.0))
        .p_6()
        .rounded_lg()
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface)
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .text_center()
        .child(
            div()
                .text_lg()
                .font_weight(FontWeight::BOLD)
                .text_color(colors.foreground)
                .child(t!("app.title").into_owned()),
        )
        .child(
            div()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(t!("explorer.empty").into_owned()),
        )
        .child(actions);

    div()
        .flex_1()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(card)
}

fn render_scanning_banner(
    progress: &ScanProgress,
    unit: SizeUnit,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let title = format!("Scanning {}...", progress.root.display());
    let counters = format!(
        "{} files • {} dirs • {}",
        format_count(progress.files),
        format_count(progress.dirs),
        format_bytes(progress.bytes, unit),
    );
    let current = if progress.current_path.is_empty() {
        t!("explorer.scanning").into_owned()
    } else {
        progress.current_path.clone()
    };

    let info = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.accent)
                        .whitespace_nowrap()
                        .child(counters),
                ),
        )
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
        .child(
            button(
                "scan-cancel-btn",
                t!("explorer.cancel").into_owned(),
                ButtonVariant::Danger,
                false,
                colors,
            )
            .on_click(cx.listener(|this, _, _, cx| this.cancel_scan(cx))),
        )
}
