use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _, Stateful,
    StatefulInteractiveElement as _, Styled, div, px,
};
use rust_i18n::t;
use sektor_core::{NodeKind, SizeUnit, format_bytes, format_percent};

use crate::primitives::{ButtonVariant, badge, button};
use crate::state::ListEntry;
use crate::theme::ThemeColors;
use crate::workspace_view::WorkspaceView;

/// Renders a single virtualized Explorer list row keyed by stable [`sektor_core::NodeId`].
pub fn render_entry_row(
    entry: &ListEntry,
    unit: SizeUnit,
    staged: bool,
    is_hovered: bool,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let nid = u64::from(entry.node_id.0);
    let row_bg = if is_hovered {
        colors.surface_hover
    } else {
        colors.surface
    };

    div().pb_1().child(
        div()
            .id(("entry-row", nid))
            .w_full()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .bg(row_bg)
            .hover(move |s| s.bg(colors.surface_hover))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(render_entry_open_area(entry, colors, cx))
            .child(render_entry_actions(entry, unit, staged, colors, cx)),
    )
}

fn render_entry_open_area(
    entry: &ListEntry,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Stateful<Div> {
    let node_id = entry.node_id;
    let nid = u64::from(node_id.0);
    let is_dir = entry.kind == NodeKind::Directory;
    let is_search_hit = entry.subtitle.is_some();
    let cat_color = colors.category_color(entry.category);

    let title_block = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_weight(if is_dir {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(colors.foreground)
                        .child(entry.name.clone()),
                )
                .when(entry.permission_denied, |el| {
                    el.child(badge("Restricted", colors.warning))
                }),
        )
        .when_some(entry.subtitle.as_ref(), |el, sub| {
            el.child(
                div()
                    .w_full()
                    .truncate()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(sub.clone()),
            )
        });

    div()
        .id(("entry-open", nid))
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_2()
        .when(is_dir || is_search_hit, Styled::cursor_pointer)
        .on_click(cx.listener(move |this, _, _, cx| {
            if is_dir {
                this.focus_node(node_id, cx);
            } else if is_search_hit {
                this.focus_parent_of(node_id, cx);
            }
        }))
        .child(
            div()
                .w(px(8.0))
                .h(px(8.0))
                .flex_shrink_0()
                .rounded_full()
                .bg(cat_color),
        )
        .child(
            div()
                .w(px(12.0))
                .flex_shrink_0()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(if is_dir { "▸" } else { "·" }),
        )
        .child(title_block)
}

fn render_entry_actions(
    entry: &ListEntry,
    unit: SizeUnit,
    staged: bool,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let node_id = entry.node_id;
    let nid = u64::from(node_id.0);
    let cat_color = colors.category_color(entry.category);
    let (collect_lbl, collect_var) = if staged {
        (
            t!("explorer.collected").into_owned(),
            ButtonVariant::Primary,
        )
    } else {
        (
            t!("explorer.collect").into_owned(),
            ButtonVariant::Secondary,
        )
    };
    let reveal_lbl = t!("explorer.reveal").into_owned();
    let preview_lbl = t!("explorer.preview").into_owned();

    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap_1p5()
        .child(badge(entry.category.label(), cat_color))
        .child(
            div()
                .w(px(76.0))
                .text_right()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.foreground)
                .whitespace_nowrap()
                .child(format_bytes(entry.physical_size, unit)),
        )
        .child(
            div()
                .w(px(40.0))
                .text_right()
                .text_xs()
                .text_color(colors.muted_foreground)
                .whitespace_nowrap()
                .child(format_percent(entry.physical_size, entry.share_parent)),
        )
        .child(
            row_btn(
                ("entry-reveal", nid),
                reveal_lbl,
                ButtonVariant::Ghost,
                false,
                colors,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.reveal_node(node_id, cx))),
        )
        .child(
            row_btn(
                ("entry-preview", nid),
                preview_lbl,
                ButtonVariant::Ghost,
                false,
                colors,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.preview_node(node_id, cx))),
        )
        .child(
            row_btn(
                ("entry-collect", nid),
                collect_lbl,
                collect_var,
                staged,
                colors,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_collect_node(node_id, cx))),
        )
}

fn row_btn(
    id: (&'static str, u64),
    label: String,
    variant: ButtonVariant,
    selected: bool,
    colors: ThemeColors,
) -> Stateful<Div> {
    button(id, label, variant, selected, colors)
        .px_2()
        .py_0p5()
        .text_xs()
}
