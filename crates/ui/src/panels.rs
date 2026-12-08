use app_core::{ThemePreference, format_unix_timestamp};
use gpui::{
    Context, Div, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, div, px, uniform_list,
};
use rust_i18n::t;

use crate::primitives::{ButtonVariant, button, checkbox, radio_option};
use crate::text_input::TextInput;
use crate::theme::theme;
use crate::workspace_view::{ActiveSection, WorkspaceView};

/// Renders the left navigation sidebar.
pub fn render_sidebar(
    section: ActiveSection,
    cx: &mut Context<'_, WorkspaceView>,
) -> impl IntoElement {
    let colors = theme(cx);
    div()
        .w(px(210.0))
        .h_full()
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .border_r_1()
        .border_color(colors.border)
        .bg(colors.surface)
        .child(
            div()
                .px_2()
                .py_2()
                .text_base()
                .text_color(colors.foreground)
                .child(t!("app.title").into_owned()),
        )
        .child(
            button(
                "nav-notes",
                t!("sidebar.notes").into_owned(),
                ButtonVariant::Ghost,
                section == ActiveSection::Notes,
                colors,
            )
            .on_click(cx.listener(|this, _, _, cx| this.set_section(ActiveSection::Notes, cx))),
        )
        .child(
            button(
                "nav-settings",
                t!("sidebar.settings").into_owned(),
                ButtonVariant::Ghost,
                section == ActiveSection::Settings,
                colors,
            )
            .on_click(cx.listener(|this, _, _, cx| this.set_section(ActiveSection::Settings, cx))),
        )
}

/// Renders the notes input bar, fuzzy search bar, and virtualized notes list.
pub fn render_notes(
    all_empty: bool,
    filtered_count: usize,
    note_input: &Entity<TextInput>,
    search_input: &Entity<TextInput>,
    cx: &mut Context<'_, WorkspaceView>,
) -> impl IntoElement {
    let colors = theme(cx);
    let list_body = if all_empty {
        div()
            .py_6()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(t!("notes.empty").into_owned())
            .into_any_element()
    } else if filtered_count == 0 {
        div()
            .py_6()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(t!("notes.no_matches").into_owned())
            .into_any_element()
    } else {
        uniform_list(
            "notes-list",
            filtered_count,
            cx.processor(|this, range: std::ops::Range<usize>, _window, cx| {
                let colors = theme(cx);
                let slice = &this.filtered_notes()[range];
                let mut rows = Vec::with_capacity(slice.len());
                for note in slice {
                    rows.push(render_note_row(note, colors, cx));
                }
                rows
            }),
        )
        .flex_1()
        .size_full()
        .into_any_element()
    };

    div()
        .flex()
        .flex_col()
        .gap_3()
        .flex_1()
        .min_h_0()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().child(note_input.clone()))
                .child(
                    button(
                        "add-note",
                        t!("notes.add").into_owned(),
                        ButtonVariant::Primary,
                        false,
                        colors,
                    )
                    .on_click(cx.listener(|this, _, _, cx| this.submit_note(cx))),
                ),
        )
        .child(search_input.clone())
        .child(list_body)
}

fn render_note_row(
    note: &app_core::Note,
    colors: crate::theme::ThemeColors,
    cx: &mut Context<'_, WorkspaceView>,
) -> Div {
    let id = note.id;
    let uid = u64::try_from(id).unwrap_or_default();
    let timestamp = format_unix_timestamp(note.created_at);
    div().pb_2().child(
        div()
            .id(("note-row", uid))
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(colors.border)
            .bg(colors.surface)
            .child(
                checkbox(
                    ("note-chk", uid),
                    note.completed,
                    note.title.clone(),
                    colors,
                )
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_note(id, cx))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(timestamp),
                    )
                    .child(
                        button(("note-del", uid), "✕", ButtonVariant::Ghost, false, colors)
                            .on_click(cx.listener(move |this, _, _, cx| this.delete_note(id, cx))),
                    ),
            ),
    )
}

/// Renders the preferences panel.
pub fn render_settings(
    pref: ThemePreference,
    cx: &mut Context<'_, WorkspaceView>,
) -> impl IntoElement {
    let colors = theme(cx);
    div()
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .text_base()
                .text_color(colors.foreground)
                .child(t!("settings.title").into_owned()),
        )
        .child(
            div()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(t!("settings.theme_label").into_owned()),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .max_w(px(260.0))
                .child(
                    radio_option(
                        "theme-system",
                        pref == ThemePreference::System,
                        t!("theme.system").into_owned(),
                        colors,
                    )
                    .on_click(
                        cx.listener(|this, _, _, cx| this.set_theme(ThemePreference::System, cx)),
                    ),
                )
                .child(
                    radio_option(
                        "theme-light",
                        pref == ThemePreference::Light,
                        t!("theme.light").into_owned(),
                        colors,
                    )
                    .on_click(
                        cx.listener(|this, _, _, cx| this.set_theme(ThemePreference::Light, cx)),
                    ),
                )
                .child(
                    radio_option(
                        "theme-dark",
                        pref == ThemePreference::Dark,
                        t!("theme.dark").into_owned(),
                        colors,
                    )
                    .on_click(
                        cx.listener(|this, _, _, cx| this.set_theme(ThemePreference::Dark, cx)),
                    ),
                ),
        )
}
