use gpui::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px, rgba,
};
use rust_i18n::t;

use crate::primitives::{ButtonVariant, button};
use crate::state::ActiveSection;
use crate::theme::{ThemeColors, theme};
use crate::workspace_view::WorkspaceView;

/// Renders the top workspace subtitle and quick action buttons (`Commands` & `Toggle Theme`).
pub(crate) fn render_workspace_header(
    view: &WorkspaceView,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let subtitle = view.tree.as_ref().map_or_else(
        || t!("app.subtitle").into_owned(),
        |t| t.root_path.display().to_string(),
    );
    let palette_btn = button(
        "cmd-palette-btn",
        t!("command.open_palette").into_owned(),
        ButtonVariant::Ghost,
        false,
        colors,
    )
    .on_click(cx.listener(|this, _, _, cx| this.toggle_palette(cx)));
    let theme_btn = button(
        "theme-toggle-btn",
        t!("theme.toggle").into_owned(),
        ButtonVariant::Ghost,
        false,
        colors,
    )
    .on_click(cx.listener(|this, _, _, cx| this.toggle_theme(cx)));
    div()
        .w_full()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(colors.border)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(subtitle),
        )
        .child(
            div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .gap_2()
                .child(palette_btn)
                .child(theme_btn),
        )
}

/// Renders the pure-GPUI Sektor Command Palette modal overlay (`Cmd/Ctrl+K`).
pub fn render_command_palette(cx: &mut Context<'_, WorkspaceView>) -> impl IntoElement {
    let colors = theme(cx);
    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.foreground)
                .child(t!("command.palette_title").into_owned()),
        )
        .child(
            button("cmd-close", "✕", ButtonVariant::Ghost, false, colors)
                .on_click(cx.listener(|this, _, _, cx| this.close_palette(cx))),
        );

    div()
        .id("command-palette-backdrop")
        .absolute()
        .inset_0()
        .bg(rgba(0x0000_0080))
        .flex()
        .items_center()
        .justify_center()
        .on_click(cx.listener(|this, _, _, cx| this.close_palette(cx)))
        .child(
            div()
                .id("command-palette-card")
                .w(px(420.0))
                .p_4()
                .rounded_lg()
                .border_1()
                .border_color(colors.border)
                .bg(colors.surface)
                .flex()
                .flex_col()
                .gap_3()
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(header)
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(t!("command.palette_hint").into_owned()),
                )
                .child(render_palette_actions(colors, cx)),
        )
}

fn render_palette_actions(colors: ThemeColors, cx: &mut Context<'_, WorkspaceView>) -> Div {
    let nav_items = [
        (
            "cmd-explorer",
            t!("sidebar.explorer").into_owned(),
            ActiveSection::Explorer,
        ),
        (
            "cmd-cleanup",
            t!("sidebar.cleanup").into_owned(),
            ActiveSection::Cleanup,
        ),
        (
            "cmd-snapshots",
            t!("sidebar.snapshots").into_owned(),
            ActiveSection::Snapshots,
        ),
        (
            "cmd-timeline",
            t!("sidebar.timeline").into_owned(),
            ActiveSection::Timeline,
        ),
        (
            "cmd-settings",
            t!("sidebar.settings").into_owned(),
            ActiveSection::Settings,
        ),
    ];

    div()
        .flex()
        .flex_col()
        .gap_1()
        .children(nav_items.into_iter().map(|(id, label, sec)| {
            button(id, label, ButtonVariant::Ghost, false, colors)
                .w_full()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.set_section(sec, window, cx);
                    this.close_palette(cx);
                }))
        }))
        .child(
            button(
                "cmd-scan-folder",
                t!("sidebar.choose_folder").into_owned(),
                ButtonVariant::Ghost,
                false,
                colors,
            )
            .w_full()
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_palette(cx);
                this.choose_folder_and_scan(cx);
            })),
        )
        .child(
            button(
                "cmd-rescan",
                "Rescan Current Folder",
                ButtonVariant::Ghost,
                false,
                colors,
            )
            .w_full()
            .on_click(cx.listener(|this, _, _, cx| {
                this.close_palette(cx);
                this.rescan_active(cx);
            })),
        )
        .child(
            button(
                "cmd-theme",
                t!("theme.toggle").into_owned(),
                ButtonVariant::Ghost,
                false,
                colors,
            )
            .w_full()
            .on_click(cx.listener(|this, _, _, cx| {
                this.toggle_theme(cx);
                this.close_palette(cx);
            })),
        )
}
