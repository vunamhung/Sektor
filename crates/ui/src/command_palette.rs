use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px, rgba,
};
use rust_i18n::t;

use crate::primitives::{ButtonVariant, button};
use crate::theme::theme;
use crate::workspace_view::{ActiveSection, WorkspaceView};

/// Renders the pure-GPUI Command Palette modal overlay (`Cmd/Ctrl+K`).
pub fn render_command_palette(cx: &mut Context<'_, WorkspaceView>) -> impl IntoElement {
    let colors = theme(cx);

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
                .w(px(400.0))
                .p_4()
                .rounded_lg()
                .border_1()
                .border_color(colors.border)
                .bg(colors.surface)
                .flex()
                .flex_col()
                .gap_3()
                .on_click(|_, _, _| {})
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_base()
                                .text_color(colors.foreground)
                                .child(t!("command.palette_title").into_owned()),
                        )
                        .child(
                            button("cmd-close", "✕", ButtonVariant::Ghost, false, colors)
                                .on_click(cx.listener(|this, _, _, cx| this.close_palette(cx))),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(t!("command.palette_hint").into_owned()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            button(
                                "cmd-notes",
                                t!("sidebar.notes").into_owned(),
                                ButtonVariant::Ghost,
                                false,
                                colors,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_section(ActiveSection::Notes, cx);
                                this.close_palette(cx);
                            })),
                        )
                        .child(
                            button(
                                "cmd-settings",
                                t!("sidebar.settings").into_owned(),
                                ButtonVariant::Ghost,
                                false,
                                colors,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_section(ActiveSection::Settings, cx);
                                this.close_palette(cx);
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
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.toggle_theme(cx);
                                this.close_palette(cx);
                            })),
                        ),
                ),
        )
}
