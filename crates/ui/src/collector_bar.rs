use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, Div, FontWeight, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, div,
};
use rust_i18n::t;
use sektor_core::format_bytes;

use crate::collector_drawer::render_collector_drawer;
use crate::primitives::{ButtonVariant, badge, button};
use crate::theme::{ThemeColors, theme};
use crate::workspace_view::WorkspaceView;

/// Renders the bottom Collector staging bar and expandable staged-items drawer.
pub fn render_collector_bar(
    view: &WorkspaceView,
    cx: &mut Context<'_, WorkspaceView>,
) -> impl IntoElement {
    let colors = theme(cx);
    let unit = view.config.size_unit;
    let count = view.collector.len();
    let total = view.collector_total_bytes();
    let expanded = view.collector_expanded && count > 0;

    let left = if count == 0 {
        div()
            .text_xs()
            .text_color(colors.muted_foreground)
            .child(t!("collector.empty").into_owned())
    } else {
        let plural = if count == 1 { "" } else { "s" };
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(badge(format!("{count} item{plural}"), colors.accent))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.foreground)
                    .child(format!("{} reclaimable", format_bytes(total, unit))),
            )
    };

    let actions = render_collector_actions(view, count, expanded, colors, cx);
    let summary = div()
        .w_full()
        .px_4()
        .py_2()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(left)
        .child(actions);

    div()
        .w_full()
        .flex_shrink_0()
        .border_t_1()
        .border_color(colors.border)
        .bg(colors.surface)
        .flex()
        .flex_col()
        .when(expanded, |el| {
            el.child(render_collector_drawer(count, colors, cx))
        })
        .child(summary)
}

fn render_collector_actions(
    view: &WorkspaceView,
    count: usize,
    expanded: bool,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let trashing = view.trashing;
    let armed = view.pro.confirm_permanent_delete;
    let toggle_lbl = if expanded {
        t!("collector.collapse").into_owned()
    } else {
        t!("collector.expand").into_owned()
    };
    let trash_lbl = if trashing {
        "Deleting...".to_owned()
    } else {
        t!("collector.move_to_trash").into_owned()
    };

    let mut row = div().flex().items_center().gap_2();
    if count > 0 {
        row = row.child(
            button(
                "collector-toggle",
                toggle_lbl,
                ButtonVariant::Ghost,
                expanded,
                colors,
            )
            .on_click(cx.listener(|this, _, _, cx| this.toggle_collector_expanded(cx))),
        );
        if !trashing {
            row = row.child(
                button(
                    "collector-clear",
                    t!("collector.clear").into_owned(),
                    ButtonVariant::Ghost,
                    false,
                    colors,
                )
                .on_click(cx.listener(|this, _, _, cx| this.clear_collector(cx))),
            );
            row = if armed {
                row.child(
                    button(
                        "collector-perm-cancel",
                        "Cancel",
                        ButtonVariant::Ghost,
                        false,
                        colors,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_permanent_delete(cx))),
                )
                .child(
                    button(
                        "collector-perm-confirm",
                        "Confirm Permanent Delete",
                        ButtonVariant::Danger,
                        false,
                        colors,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.confirm_permanent_delete(cx))),
                )
            } else {
                row.child(
                    button(
                        "collector-perm-arm",
                        "Delete Permanently",
                        ButtonVariant::Secondary,
                        false,
                        colors,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.arm_permanent_delete(cx))),
                )
            };
        }
        row = row.child(
            button(
                "collector-trash",
                trash_lbl,
                ButtonVariant::Primary,
                false,
                colors,
            )
            .when(trashing, |b| b.opacity(0.6).cursor_default())
            .on_click(cx.listener(|this, _, _, cx| this.trash_collector_items(cx))),
        );
    }

    if !trashing {
        row = row.child(render_empty_trash_btn(view.pro.emptying_trash, colors, cx));
    }
    row
}

fn render_empty_trash_btn(
    emptying: bool,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> gpui::Stateful<Div> {
    let label = if emptying {
        "Emptying..."
    } else {
        "Empty Trash"
    };
    button(
        "collector-empty-trash",
        label,
        ButtonVariant::Ghost,
        false,
        colors,
    )
    .when(emptying, |b| b.opacity(0.6).cursor_default())
    .on_click(cx.listener(|this, _, _, cx| this.empty_os_trash(cx)))
}
