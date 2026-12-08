use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, Div, FontWeight, InteractiveElement as _, MouseButton, MouseDownEvent,
    ParentElement as _, Stateful, StatefulInteractiveElement as _, Styled, div, px,
    transparent_black,
};
use rust_i18n::t;
use sektor_core::{NodeKind, SizeUnit, format_bytes, format_percent};

use crate::cleanup_tabs::{collect_label_variant, tiny_btn};
use crate::explorer_list::RowRenderState;
use crate::primitives::{ButtonVariant, badge};
use crate::state::ListEntry;
use crate::theme::ThemeColors;
use crate::workspace_view::WorkspaceView;

/// Renders a single virtualized Explorer list row keyed by stable [`sektor_core::NodeId`].
pub fn render_entry_row(
    entry: &ListEntry,
    state: RowRenderState,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let node_id = entry.node_id;
    let nid = u64::from(node_id.0);
    let row_idx = state.row_idx;
    let row_bg = if state.is_selected || state.is_hovered {
        colors.surface_hover
    } else {
        colors.surface
    };
    let border_col = if state.is_selected {
        colors.accent
    } else {
        transparent_black()
    };

    div().pb_1().child(
        div()
            .id(("entry-row", nid))
            .w_full()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .border_1()
            .border_color(border_col)
            .bg(row_bg)
            .hover(move |s| s.bg(colors.surface_hover))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    this.focus_handle.focus(window);
                    this.pro.selected_list_idx = Some(row_idx);
                    this.open_context_menu(node_id, ev.position, cx);
                }),
            )
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(render_entry_open_area(entry, row_idx, colors, cx))
            .child(render_entry_actions(
                entry,
                state.unit,
                state.staged,
                colors,
                cx,
            )),
    )
}

fn render_entry_open_area(
    entry: &ListEntry,
    row_idx: usize,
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
        .on_click(cx.listener(move |this, _, window, cx| {
            this.focus_handle.focus(window);
            if is_dir {
                this.focus_node(node_id, cx);
            } else if is_search_hit {
                this.focus_parent_of(node_id, cx);
            } else {
                this.pro.selected_list_idx = Some(row_idx);
                cx.notify();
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
    let (collect_lbl, collect_var) = collect_label_variant(staged);

    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap_1p5()
        .child(badge(entry.category.label(), cat_color))
        .child(num_cell(
            76.0,
            true,
            colors.foreground,
            format_bytes(entry.physical_size, unit),
        ))
        .child(num_cell(
            40.0,
            false,
            colors.muted_foreground,
            format_percent(entry.physical_size, entry.share_parent),
        ))
        .child(
            tiny_btn(
                ("entry-reveal", nid),
                t!("explorer.reveal").into_owned(),
                ButtonVariant::Ghost,
                false,
                colors,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.reveal_node(node_id, cx))),
        )
        .child(
            tiny_btn(
                ("entry-preview", nid),
                t!("explorer.preview").into_owned(),
                ButtonVariant::Ghost,
                false,
                colors,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.preview_node(node_id, cx))),
        )
        .child(
            tiny_btn(
                ("entry-collect", nid),
                collect_lbl,
                collect_var,
                staged,
                colors,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_collect_node(node_id, cx))),
        )
}

fn num_cell(w: f32, bold: bool, color: gpui::Hsla, text: String) -> Div {
    let weight = if bold {
        FontWeight::SEMIBOLD
    } else {
        FontWeight::NORMAL
    };
    div()
        .w(px(w))
        .text_right()
        .text_xs()
        .font_weight(weight)
        .text_color(color)
        .whitespace_nowrap()
        .child(text)
}
