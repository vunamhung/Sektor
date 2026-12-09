use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Stateful,
    StatefulInteractiveElement as _, Styled as _, div, px, transparent_black,
};
use rust_i18n::t;

use crate::primitives::badge;
use crate::sidebar_volumes::{render_footer, render_volumes_section};
use crate::state::ActiveSection;
use crate::theme::{ThemeColors, theme};
use crate::workspace_view::WorkspaceView;

/// Renders the 236px left navigation, volumes list, folder picker, and system status footer.
pub fn render_sidebar(
    view: &WorkspaceView,
    cx: &mut Context<'_, WorkspaceView>,
) -> impl IntoElement {
    let colors = theme(cx);
    let bloat_count = view.bloat_findings.len();
    let snap_count = view.pro.apfs_snapshots.len();

    let header = div()
        .px_2()
        .py_1()
        .flex()
        .items_baseline()
        .justify_between()
        .child(
            div()
                .text_base()
                .font_weight(FontWeight::BOLD)
                .text_color(colors.foreground)
                .child(t!("app.title").into_owned()),
        )
        .child(
            div()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(concat!("v", env!("CARGO_PKG_VERSION"))),
        );

    let nav_specs = [
        (
            "nav-explorer",
            t!("sidebar.explorer").into_owned(),
            None,
            ActiveSection::Explorer,
        ),
        (
            "nav-cleanup",
            t!("sidebar.cleanup").into_owned(),
            (bloat_count > 0).then_some(bloat_count),
            ActiveSection::Cleanup,
        ),
        (
            "nav-snapshots",
            t!("sidebar.snapshots").into_owned(),
            (snap_count > 0).then_some(snap_count),
            ActiveSection::Snapshots,
        ),
        (
            "nav-timeline",
            t!("sidebar.timeline").into_owned(),
            None,
            ActiveSection::Timeline,
        ),
        (
            "nav-settings",
            t!("sidebar.settings").into_owned(),
            None,
            ActiveSection::Settings,
        ),
    ];
    let nav = div()
        .flex()
        .flex_col()
        .gap_1()
        .children(nav_specs.into_iter().map(|(id, label, count, sec)| {
            nav_item(id, label, count, view.section == sec, colors)
                .on_click(cx.listener(move |this, _, window, cx| this.set_section(sec, window, cx)))
        }));

    div()
        .w(px(236.0))
        .h_full()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .gap_3()
        .p_3()
        .border_r_1()
        .border_color(colors.border)
        .bg(colors.surface)
        .child(header)
        .child(nav)
        .child(render_volumes_section(view, colors, cx))
        .child(render_footer(view.fda_status, snap_count, colors, cx))
}

fn nav_item(
    id: &'static str,
    label: String,
    badge_count: Option<usize>,
    selected: bool,
    colors: ThemeColors,
) -> Stateful<Div> {
    let bg = if selected {
        colors.surface_hover
    } else {
        transparent_black()
    };
    div()
        .id(id)
        .w_full()
        .px_3()
        .py_1p5()
        .rounded_md()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .text_color(colors.foreground)
        .bg(bg)
        .cursor_pointer()
        .hover(move |s| s.bg(colors.surface_hover))
        .child(label)
        .when_some(badge_count, |el, count| {
            el.child(badge(count.to_string(), colors.warning))
        })
}
