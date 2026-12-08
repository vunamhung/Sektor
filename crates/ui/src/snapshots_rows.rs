use gpui::{
    Context, Div, FontWeight, ParentElement as _, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, div,
};
use sektor_core::ApfsSnapshotInfo;

use crate::primitives::{ButtonVariant, badge, button};
use crate::theme::ThemeColors;
use crate::workspace_view::WorkspaceView;

/// Renders a single local APFS snapshot row with 2-step delete confirmation for Time Machine items.
pub(crate) fn render_snapshot_row(
    view: &WorkspaceView,
    snap: &ApfsSnapshotInfo,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let name = snap.name.clone();
    let is_deleting = view.pro.deleting_snapshot.as_deref() == Some(name.as_str());
    let is_armed = view.pro.confirm_delete_snapshot.as_deref() == Some(name.as_str());
    let (kind_lbl, kind_col) = if snap.is_time_machine {
        ("Time Machine", colors.accent)
    } else {
        ("System", colors.muted_foreground)
    };

    let info = div()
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
                .child(snap.display_label()),
        )
        .child(
            div()
                .truncate()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(format!("{} • {}", snap.volume_path.display(), snap.name)),
        );

    let mut actions = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap_2()
        .child(badge(kind_lbl, kind_col));

    if snap.time_machine_date().is_some() {
        if is_deleting {
            actions = actions.child(badge("Deleting...", colors.warning));
        } else if is_armed {
            let confirm_name = name.clone();
            actions = actions
                .child(
                    mini_btn(
                        format!("snap-cancel-{name}"),
                        "Cancel",
                        ButtonVariant::Ghost,
                        colors,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.cancel_delete_snapshot(cx))),
                )
                .child(
                    mini_btn(
                        format!("snap-confirm-{name}"),
                        "Confirm Delete",
                        ButtonVariant::Danger,
                        colors,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.confirm_delete_snapshot(confirm_name.clone(), cx);
                    })),
                );
        } else {
            let arm_name = name.clone();
            actions = actions.child(
                mini_btn(
                    format!("snap-del-{name}"),
                    "Delete",
                    ButtonVariant::Secondary,
                    colors,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.arm_delete_snapshot(arm_name.clone(), cx);
                })),
            );
        }
    }

    div()
        .w_full()
        .px_2p5()
        .py_2()
        .rounded_md()
        .bg(colors.surface_elevated)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(info)
        .child(actions)
}

fn mini_btn(
    id: String,
    label: &'static str,
    variant: ButtonVariant,
    colors: ThemeColors,
) -> Stateful<Div> {
    button(SharedString::from(id), label, variant, false, colors)
        .px_2()
        .py_0p5()
        .text_xs()
}
