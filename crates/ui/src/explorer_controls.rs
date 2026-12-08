use gpui::prelude::FluentBuilder as _;
use gpui::{Context, Div, ParentElement as _, StatefulInteractiveElement as _, Styled as _, div};
use rust_i18n::t;
use sektor_core::{ScanTree, SizeUnit, format_bytes, format_count};

use crate::live_state::LiveSyncStatus;
use crate::primitives::{ButtonVariant, badge, button, stat_chip};
use crate::state::{ExplorerMode, format_duration_ms};
use crate::theme::ThemeColors;
use crate::workspace_view::WorkspaceView;

/// Renders the breadcrumb trail, visualization mode switcher, and Rescan button.
pub fn render_top_controls(
    tree: &ScanTree,
    view: &WorkspaceView,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let can_go_up = view.focused_node != tree.root_id();
    let crumbs = tree.breadcrumbs(view.focused_node);

    let mut trail = div()
        .flex()
        .items_center()
        .flex_wrap()
        .gap_1()
        .flex_1()
        .min_w_0();
    if can_go_up {
        trail = trail.child(
            button("crumb-up", "↑ Up", ButtonVariant::Secondary, false, colors)
                .px_2()
                .py_0p5()
                .text_xs()
                .on_click(cx.listener(|this, _, _, cx| this.navigate_up(cx))),
        );
    }
    for (idx, &cid) in crumbs.iter().enumerate() {
        if idx > 0 {
            trail = trail.child(
                div()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child("›"),
            );
        }
        let label = if idx == 0 {
            tree.root_path.display().to_string()
        } else {
            tree.name(cid).to_owned()
        };
        trail = trail.child(
            button(
                ("crumb", u64::from(cid.0)),
                label,
                ButtonVariant::Ghost,
                cid == view.focused_node,
                colors,
            )
            .px_2()
            .py_0p5()
            .text_xs()
            .on_click(cx.listener(move |this, _, _, cx| this.focus_node(cid, cx))),
        );
    }

    let modes = [
        (
            "mode-sunburst",
            t!("explorer.view_sunburst").into_owned(),
            ExplorerMode::Sunburst,
        ),
        (
            "mode-treemap",
            t!("explorer.view_treemap").into_owned(),
            ExplorerMode::Treemap,
        ),
        (
            "mode-list",
            t!("explorer.view_list").into_owned(),
            ExplorerMode::List,
        ),
    ];
    let switcher = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .gap_1()
        .children(modes.into_iter().map(|(id, label, mode)| {
            button(
                id,
                label,
                ButtonVariant::Secondary,
                view.explorer_mode == mode,
                colors,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.set_explorer_mode(mode, cx)))
        }))
        .child(
            button(
                "explorer-rescan",
                t!("explorer.rescan").into_owned(),
                ButtonVariant::Secondary,
                false,
                colors,
            )
            .on_click(cx.listener(|this, _, _, cx| this.rescan_active(cx))),
        );

    div()
        .w_full()
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(trail)
        .child(switcher)
}

/// Renders the summary metric chips strip and optional live sync status badge.
#[must_use]
pub fn render_stats_strip(
    tree: &ScanTree,
    unit: SizeUnit,
    live_status: &LiveSyncStatus,
    colors: ThemeColors,
) -> Div {
    let stats = &tree.stats;
    div()
        .flex()
        .items_center()
        .flex_wrap()
        .gap_2()
        .child(stat_chip(
            "Scanned",
            format_bytes(stats.total_physical_bytes, unit),
            colors,
        ))
        .child(stat_chip("Files", format_count(stats.file_count), colors))
        .child(stat_chip("Dirs", format_count(stats.dir_count), colors))
        .child(stat_chip(
            "Duration",
            format_duration_ms(stats.duration_ms),
            colors,
        ))
        .when_some(stats.hidden_space_bytes.filter(|&b| b > 0), |el, hidden| {
            el.child(stat_chip(
                t!("explorer.hidden_space").into_owned(),
                format_bytes(hidden, unit),
                colors,
            ))
        })
        .when(stats.hardlink_saved_bytes > 0, |el| {
            el.child(stat_chip(
                "Hardlinks Saved",
                format_bytes(stats.hardlink_saved_bytes, unit),
                colors,
            ))
        })
        .when_some(stats.purgeable_bytes.filter(|&b| b > 0), |el, purgeable| {
            el.child(stat_chip(
                "Purgeable",
                format_bytes(purgeable, unit),
                colors,
            ))
        })
        .when(stats.dataless_file_count > 0, |el| {
            el.child(stat_chip(
                "Cloud Only",
                format!(
                    "{} • {}",
                    format_count(stats.dataless_file_count),
                    format_bytes(stats.dataless_logical_bytes, unit)
                ),
                colors,
            ))
        })
        .when_some(
            stats.clone_overlap_bytes.filter(|&b| b > 0),
            |el, overlap| {
                el.child(stat_chip(
                    "Clone Overlap",
                    format_bytes(overlap, unit),
                    colors,
                ))
            },
        )
        .when_some(live_status_badge(live_status, colors), |el, pill| {
            el.child(pill)
        })
}

fn live_status_badge(status: &LiveSyncStatus, colors: ThemeColors) -> Option<Div> {
    match status {
        LiveSyncStatus::Idle => None,
        LiveSyncStatus::HydratedSyncing => Some(badge("Instant Cache · Syncing...", colors.accent)),
        LiveSyncStatus::Patching { dirs } => {
            let plural = if *dirs == 1 { "" } else { "s" };
            Some(badge(
                format!("Syncing {dirs} dir{plural}..."),
                colors.accent,
            ))
        }
        LiveSyncStatus::Live { detail } => {
            Some(badge(format!("● Live · {detail}"), colors.success))
        }
        LiveSyncStatus::NeedsRescan => Some(badge("Out of sync · Rescan", colors.warning)),
        LiveSyncStatus::Cached => Some(badge("Instant Cache", colors.muted_foreground)),
    }
}
