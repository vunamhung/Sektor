use gpui::{
    Div, ElementId, InteractiveElement as _, ParentElement as _, SharedString, Stateful,
    Styled as _, div, px,
};

use crate::theme::ThemeColors;

/// Visual style variants for [`button`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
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
    let (bg, fg) = match variant {
        ButtonVariant::Primary => (colors.accent, colors.accent_foreground),
        ButtonVariant::Danger => (colors.danger, colors.accent_foreground),
        ButtonVariant::Ghost if selected => (colors.surface_hover, colors.foreground),
        ButtonVariant::Ghost => (colors.background, colors.foreground),
    };

    div()
        .id(id)
        .px_3()
        .py_1p5()
        .rounded_md()
        .text_sm()
        .cursor_pointer()
        .bg(bg)
        .text_color(fg)
        .hover(move |s| {
            let hover_bg = match variant {
                ButtonVariant::Ghost => colors.surface_hover,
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
    let box_bg = if checked {
        colors.accent
    } else {
        colors.surface
    };
    let box_border = if checked {
        colors.accent
    } else {
        colors.border
    };
    let text_color = if checked {
        colors.muted_foreground
    } else {
        colors.foreground
    };

    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .cursor_pointer()
        .child(
            div()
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
                .child(if checked { "✓" } else { "" }),
        )
        .child(div().text_sm().text_color(text_color).child(label.into()))
}

/// Builds a selectable radio option row.
pub fn radio_option(
    id: impl Into<ElementId>,
    selected: bool,
    label: impl Into<SharedString>,
    colors: ThemeColors,
) -> Stateful<Div> {
    let ring_border = if selected {
        colors.accent
    } else {
        colors.border
    };

    div()
        .id(id)
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .rounded_md()
        .border_1()
        .border_color(if selected {
            colors.accent
        } else {
            colors.border
        })
        .bg(colors.surface)
        .cursor_pointer()
        .child(
            div()
                .w(px(14.0))
                .h(px(14.0))
                .rounded_full()
                .border_2()
                .border_color(ring_border)
                .flex()
                .items_center()
                .justify_center()
                .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(if selected {
                    colors.accent
                } else {
                    colors.surface
                })),
        )
        .child(
            div()
                .text_sm()
                .text_color(colors.foreground)
                .child(label.into()),
        )
}
