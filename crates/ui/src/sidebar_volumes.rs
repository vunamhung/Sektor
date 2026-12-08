use gpui::{
    Context, Div, FontWeight, InteractiveElement as _, ParentElement as _, SharedString, Stateful,
    StatefulInteractiveElement as _, Styled as _, div,
};
use rust_i18n::t;
use sektor_core::{FullDiskAccessStatus, SizeUnit, VolumeInfo, format_bytes};

use crate::primitives::{ButtonVariant, badge, button, progress_bar};
use crate::state::ActiveSection;
use crate::theme::ThemeColors;
use crate::workspace_view::WorkspaceView;

/// Renders the scrollable mounted Volumes list and `Scan Folder...` button.
pub fn render_volumes_section(
    view: &WorkspaceView,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let active_root = view.tree.as_ref().map(|t| t.root_path.as_path());
    let vol_rows: Vec<_> = view
        .volumes
        .iter()
        .map(|vol| {
            let selected = active_root == Some(vol.mount_point.as_path());
            render_volume_card(vol, view.config.size_unit, selected, colors, cx)
        })
        .collect();

    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_2()
        .pt_2()
        .border_t_1()
        .border_color(colors.border)
        .child(
            div()
                .px_2()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.muted_foreground)
                .child(t!("sidebar.volumes").into_owned()),
        )
        .child(
            div()
                .id("sidebar-volumes-list")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap_1p5()
                .children(vol_rows),
        )
        .child(
            button(
                "sidebar-choose-folder",
                t!("sidebar.choose_folder").into_owned(),
                ButtonVariant::Secondary,
                false,
                colors,
            )
            .w_full()
            .text_center()
            .on_click(cx.listener(|this, _, _, cx| this.choose_folder_and_scan(cx))),
        )
}

fn render_volume_card(
    vol: &VolumeInfo,
    unit: SizeUnit,
    selected: bool,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Stateful<Div> {
    let ratio = vol.used_ratio();
    let bar_color = if ratio > 0.90 {
        colors.danger
    } else if ratio > 0.75 {
        colors.warning
    } else {
        colors.accent
    };
    let subtitle = format!(
        "{} free of {}",
        format_bytes(vol.available_bytes, unit),
        format_bytes(vol.total_bytes, unit)
    );
    let mount = vol.mount_point.clone();
    let card_id = SharedString::from(format!("vol-{}", vol.mount_point.display()));
    let border = if selected {
        colors.accent
    } else {
        colors.border
    };

    div()
        .id(card_id)
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(border)
        .bg(colors.surface_elevated)
        .cursor_pointer()
        .hover(move |s| s.bg(colors.surface_hover))
        .flex()
        .flex_col()
        .gap_1()
        .on_click(cx.listener(move |this, _, _, cx| this.open_root_smart(mount.clone(), cx)))
        .child(
            div()
                .w_full()
                .truncate()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.foreground)
                .child(vol.name.clone()),
        )
        .child(
            div()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(subtitle),
        )
        .child(progress_bar(ratio, bar_color, colors.border, 5.0))
}

/// Renders the sidebar footer showing Full Disk Access and APFS snapshot pills.
pub fn render_footer(
    fda: FullDiskAccessStatus,
    snapshot_count: usize,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let mut footer = div()
        .pt_2()
        .border_t_1()
        .border_color(colors.border)
        .flex()
        .flex_col()
        .gap_1p5();

    match fda {
        FullDiskAccessStatus::Granted => {
            footer = footer.child(badge(
                t!("sidebar.fda_granted").into_owned(),
                colors.success,
            ));
        }
        FullDiskAccessStatus::Limited => {
            footer = footer.child(
                div()
                    .id("sidebar-fda-limited")
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.open_fda_settings(cx)))
                    .child(badge(
                        t!("sidebar.fda_limited").into_owned(),
                        colors.warning,
                    )),
            );
        }
        FullDiskAccessStatus::NotApplicable => {}
    }

    if snapshot_count > 0 {
        let plural = if snapshot_count == 1 { "" } else { "s" };
        footer = footer.child(
            div()
                .id("sidebar-apfs-snapshots")
                .cursor_pointer()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.set_section(ActiveSection::Snapshots, window, cx);
                }))
                .child(badge(
                    format!("{snapshot_count} APFS snapshot{plural}"),
                    colors.accent,
                )),
        );
    }
    footer
}
