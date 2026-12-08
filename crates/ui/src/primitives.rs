use gpui::{
    Div, ElementId, FontWeight, Hsla, InteractiveElement as _, ParentElement as _, SharedString,
    Stateful, Styled as _, div, px, relative, transparent_black,
};

use crate::theme::ThemeColors;

/// Visual style variants for [`button`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

/// Builds a styled clickable button element.
pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    variant: ButtonVariant,
    selected: bool,
    colors: ThemeColors,
) -> Stateful<Div> {
    let clear = transparent_black();
    let (bg, fg, border) = match variant {
        ButtonVariant::Primary => (colors.accent, colors.accent_foreground, clear),
        ButtonVariant::Danger => (colors.danger, colors.accent_foreground, clear),
        ButtonVariant::Secondary if selected => {
            (colors.surface_hover, colors.foreground, colors.accent)
        }
        ButtonVariant::Secondary => (colors.surface_elevated, colors.foreground, colors.border),
        ButtonVariant::Ghost if selected => (colors.surface_hover, colors.foreground, clear),
        ButtonVariant::Ghost => (clear, colors.foreground, clear),
    };

    div()
        .id(id)
        .px_3()
        .py_1p5()
        .rounded_md()
        .border_1()
        .border_color(border)
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .bg(bg)
        .text_color(fg)
        .hover(move |s| {
            let hover_bg = match variant {
                ButtonVariant::Ghost | ButtonVariant::Secondary => colors.surface_hover,
                ButtonVariant::Primary | ButtonVariant::Danger => bg.opacity(0.9),
            };
            s.bg(hover_bg)
        })
        .child(label.into())
}

/// Builds a checkbox row with a tick indicator and label.
pub fn checkbox(
    id: impl Into<ElementId>,
    checked: bool,
    label: impl Into<SharedString>,
    colors: ThemeColors,
) -> Stateful<Div> {
    let (box_bg, box_border, text_color) = if checked {
        (colors.accent, colors.accent, colors.muted_foreground)
    } else {
        (colors.surface, colors.border, colors.foreground)
    };

    let tick = div()
        .w(px(16.0))
        .h(px(16.0))
        .rounded_sm()
        .border_1()
        .border_color(box_border)
        .bg(box_bg)
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .text_color(colors.accent_foreground)
        .child(if checked { "✓" } else { "" });

    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .child(tick)
        .child(div().text_sm().text_color(text_color).child(label.into()))
}

/// Builds a selectable radio option row.
pub fn radio_option(
    id: impl Into<ElementId>,
    selected: bool,
    label: impl Into<SharedString>,
    colors: ThemeColors,
) -> Stateful<Div> {
    let (ring_border, dot_bg) = if selected {
        (colors.accent, colors.accent)
    } else {
        (colors.border, colors.surface)
    };

    let indicator = div()
        .w(px(14.0))
        .h(px(14.0))
        .rounded_full()
        .border_2()
        .border_color(ring_border)
        .flex()
        .items_center()
        .justify_center()
        .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(dot_bg));

    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(ring_border)
        .bg(colors.surface)
        .cursor_pointer()
        .child(indicator)
        .child(
            div()
                .text_sm()
                .text_color(colors.foreground)
                .child(label.into()),
        )
}

/// Builds a compact rounded pill badge with a translucent tinted background.
pub fn badge(label: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(color.opacity(0.16))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .whitespace_nowrap()
        .child(label.into())
}

/// Builds a clamped horizontal rounded progress bar.
#[must_use]
pub fn progress_bar(ratio: f32, fill_color: Hsla, track_color: Hsla, height_px: f32) -> Div {
    let clamped = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let bar_h = if height_px.is_finite() {
        height_px.max(2.0)
    } else {
        6.0
    };
    let fill = div()
        .h_full()
        .w(relative(clamped))
        .rounded_full()
        .bg(fill_color);

    div()
        .w_full()
        .h(px(bar_h))
        .rounded_full()
        .overflow_hidden()
        .bg(track_color)
        .child(fill)
}

/// Builds a compact metric box for summary headers (Total, Files, Hidden, Scan Time).
pub fn stat_chip(
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
    colors: ThemeColors,
) -> Div {
    let label_el = div()
        .text_xs()
        .text_color(colors.muted_foreground)
        .whitespace_nowrap()
        .child(label.into());
    let value_el = div()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(colors.foreground)
        .whitespace_nowrap()
        .child(value.into());

    div()
        .flex()
        .flex_col()
        .gap_0p5()
        .px_3()
        .py_1p5()
        .rounded_md()
        .border_1()
        .border_color(colors.border)
        .bg(colors.surface_elevated)
        .child(label_el)
        .child(value_el)
}

/// Builds a floating toast notification pill positioned above the bottom collector bar.
pub fn toast_overlay(message: impl Into<SharedString>, is_err: bool, colors: ThemeColors) -> Div {
    let bg = if is_err {
        colors.danger
    } else {
        colors.success
    };
    div()
        .absolute()
        .bottom(px(58.0))
        .right(px(16.0))
        .max_w(px(460.0))
        .px_4()
        .py_2()
        .rounded_md()
        .bg(bg)
        .text_sm()
        .text_color(colors.accent_foreground)
        .child(message.into())
}
