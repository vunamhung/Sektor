use gpui::{
    Context, Div, FontWeight, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, div, px,
};
use rust_i18n::t;
use sektor_core::{FullDiskAccessStatus, SizeUnit, ThemePreference, format_bytes};
use sektor_infra::IndexCacheStats;

use crate::primitives::{ButtonVariant, badge, button, radio_option};
use crate::theme::{ThemeColors, theme};
use crate::workspace_view::WorkspaceView;

/// Renders the Preferences view (Appearance, Size Units, and macOS Full Disk Access).
pub fn render_settings(
    view: &WorkspaceView,
    cx: &mut Context<'_, WorkspaceView>,
) -> impl IntoElement {
    let colors = theme(cx);
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .gap_5()
        .child(
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(colors.foreground)
                .child(t!("settings.title").into_owned()),
        )
        .child(render_appearance_group(view.config.theme, colors, cx))
        .child(render_units_group(view.config.size_unit, colors, cx))
        .child(render_permissions_group(view.fda_status, colors, cx))
        .child(render_cache_group(
            view.pro.index_cache_stats,
            view.config.size_unit,
            colors,
            cx,
        ))
}

fn group_title(label: String, colors: ThemeColors) -> Div {
    div()
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .text_color(colors.muted_foreground)
        .child(label)
}

fn render_appearance_group(
    pref: ThemePreference,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let opts = [
        (
            "theme-system",
            ThemePreference::System,
            t!("theme.system").into_owned(),
        ),
        (
            "theme-light",
            ThemePreference::Light,
            t!("theme.light").into_owned(),
        ),
        (
            "theme-dark",
            ThemePreference::Dark,
            t!("theme.dark").into_owned(),
        ),
    ];
    div()
        .flex()
        .flex_col()
        .gap_2()
        .max_w(px(360.0))
        .child(group_title(t!("settings.theme_label").into_owned(), colors))
        .children(opts.into_iter().map(|(id, value, label)| {
            radio_option(id, pref == value, label, colors)
                .on_click(cx.listener(move |this, _, _, cx| this.set_theme(value, cx)))
        }))
}

fn render_units_group(
    unit: SizeUnit,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let opts = [
        (
            "unit-decimal",
            SizeUnit::Decimal,
            t!("settings.unit_decimal").into_owned(),
        ),
        (
            "unit-binary",
            SizeUnit::Binary,
            t!("settings.unit_binary").into_owned(),
        ),
    ];
    div()
        .flex()
        .flex_col()
        .gap_2()
        .max_w(px(360.0))
        .child(group_title(
            t!("settings.size_unit_label").into_owned(),
            colors,
        ))
        .children(opts.into_iter().map(|(id, value, label)| {
            radio_option(id, unit == value, label, colors)
                .on_click(cx.listener(move |this, _, _, cx| this.set_size_unit(value, cx)))
        }))
}

fn render_permissions_group(
    fda: FullDiskAccessStatus,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let (fda_label, fda_color) = match fda {
        FullDiskAccessStatus::Granted => (t!("sidebar.fda_granted").into_owned(), colors.success),
        FullDiskAccessStatus::Limited => (t!("sidebar.fda_limited").into_owned(), colors.warning),
        FullDiskAccessStatus::NotApplicable => (
            "Full Disk Access: Not Applicable".to_owned(),
            colors.muted_foreground,
        ),
    };
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap_2()
        .max_w(px(360.0))
        .child(group_title(t!("settings.fda_label").into_owned(), colors))
        .child(badge(fda_label, fda_color))
        .child(
            button(
                "settings-open-fda",
                t!("settings.fda_open").into_owned(),
                ButtonVariant::Secondary,
                false,
                colors,
            )
            .on_click(cx.listener(|this, _, _, cx| this.open_fda_settings(cx))),
        )
}

fn render_cache_group(
    stats: IndexCacheStats,
    unit: SizeUnit,
    colors: ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let plural = if stats.file_count == 1 { "" } else { "es" };
    let summary = format!(
        "{} cached index{plural} • {}",
        stats.file_count,
        format_bytes(stats.total_bytes, unit)
    );
    div()
        .flex()
        .flex_col()
        .items_start()
        .gap_2()
        .max_w(px(360.0))
        .child(group_title(t!("settings.cache_label").into_owned(), colors))
        .child(
            div()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(summary),
        )
        .child(
            button(
                "settings-clear-cache",
                t!("settings.cache_clear").into_owned(),
                ButtonVariant::Secondary,
                false,
                colors,
            )
            .on_click(cx.listener(|this, _, _, cx| this.clear_index_cache(cx))),
        )
}
