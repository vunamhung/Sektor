use gpui::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, div, px,
};
use sektor_core::format_bytes;

use crate::primitives::{ButtonVariant, button};
use crate::pro_state::ContextMenuState;
use crate::theme::{ThemeColors, theme};
use crate::workspace_view::WorkspaceView;

/// Renders the floating right-click context menu over a full-window transparent dismiss backdrop.
pub fn render_context_menu(
    view: &WorkspaceView,
    menu: ContextMenuState,
    cx: &mut Context<'_, WorkspaceView>,
) -> impl IntoElement {
    let colors = theme(cx);
    let node_id = menu.node_id;
    let staged = view.is_collected(node_id);
    let (title, size_str) = view.tree.as_deref().map_or_else(
        || ("Item".to_owned(), String::new()),
        |t| {
            let name = if node_id == t.root_id() {
                t.root_path.display().to_string()
            } else {
                t.name(node_id).to_owned()
            };
            let bytes = t.node(node_id).map_or(0, |n| n.physical_size);
            (name, format_bytes(bytes, view.config.size_unit))
        },
    );

    let collect_label = if staged {
        "Unstage from Collector"
    } else {
        "Stage to Collector"
    };

    #[cfg(target_os = "macos")]
    let reveal_label = "Reveal in Finder";
    #[cfg(not(target_os = "macos"))]
    let reveal_label = "Reveal in File Manager";

    let mut card = div()
        .id("context-menu-card")
        .absolute()
        .left(px(menu.x))
        .top(px(menu.y))
        .w(px(224.0))
        .p_1p5()
        .rounded_lg()
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface_elevated)
        .flex()
        .flex_col()
        .gap_0p5()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .child(render_menu_header(title, size_str, colors))
        .child(
            menu_btn("ctx-collect", collect_label, colors).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.close_context_menu(cx);
                    this.toggle_collect_node(node_id, cx);
                },
            )),
        )
        .child(
            menu_btn("ctx-reveal", reveal_label, colors).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.close_context_menu(cx);
                    this.reveal_node(node_id, cx);
                },
            )),
        );
    #[cfg(target_os = "macos")]
    {
        card = card.child(
            menu_btn("ctx-preview", "QuickLook Preview", colors).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.close_context_menu(cx);
                    this.preview_node(node_id, cx);
                },
            )),
        );
    }
    let card = card
        .child(
            menu_btn("ctx-terminal", "Open in Terminal", colors).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.close_context_menu(cx);
                    this.open_node_in_terminal(node_id, cx);
                },
            )),
        )
        .child(
            menu_btn("ctx-copy-path", "Copy Path", colors).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.close_context_menu(cx);
                    this.copy_node_path(node_id, cx);
                },
            )),
        );

    div()
        .id("context-menu-backdrop")
        .absolute()
        .inset_0()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| this.close_context_menu(cx)),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _, _, cx| this.close_context_menu(cx)),
        )
        .child(card)
}

fn render_menu_header(title: String, size_str: String, colors: ThemeColors) -> Div {
    div()
        .px_2p5()
        .py_1p5()
        .mb_1()
        .border_b_1()
        .border_color(colors.border)
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.foreground)
                .child(title),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_xs()
                .text_color(colors.muted_foreground)
                .whitespace_nowrap()
                .child(size_str),
        )
}

fn menu_btn(id: &'static str, label: &'static str, colors: ThemeColors) -> gpui::Stateful<Div> {
    button(id, label, ButtonVariant::Ghost, false, colors)
        .w_full()
        .px_2p5()
        .py_1()
        .text_xs()
}
