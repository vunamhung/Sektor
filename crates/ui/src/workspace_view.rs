use std::time::Duration;

use app_core::{
    AppConfig, CoreError, NewNote, Note, ThemePreference, WindowGeometry, fuzzy_filter,
};
use app_infra::{AsyncRuntime, ConfigStore, Database};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, px,
};
use rust_i18n::t;

use crate::command_palette::render_command_palette;
use crate::panels::{render_notes, render_settings, render_sidebar};
use crate::primitives::{ButtonVariant, button};
use crate::text_input::{TextInput, TextInputEvent};
use crate::theme::{apply_theme, next_theme_preference, theme};

/// Active navigation section inside the main workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveSection {
    Notes,
    Settings,
}

/// Main desktop workspace view built with pure GPUI, async SQLite CRUD, and theme persistence.
pub struct WorkspaceView {
    config: AppConfig,
    config_store: ConfigStore,
    db: Database,
    runtime: AsyncRuntime,
    focus_handle: FocusHandle,
    section: ActiveSection,
    palette_open: bool,
    toast: Option<String>,
    notes: Vec<Note>,
    filtered_notes: Vec<Note>,
    search_query: String,
    note_input: Entity<TextInput>,
    search_input: Entity<TextInput>,
    _subscriptions: Vec<Subscription>,
}

impl WorkspaceView {
    /// Constructs the workspace view and triggers the initial async notes load.
    pub fn new(
        config: AppConfig,
        config_store: ConfigStore,
        db: Database,
        runtime: AsyncRuntime,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let placeholder = t!("notes.placeholder").into_owned();
        let note_input = cx.new(|cx| TextInput::new(placeholder, cx));
        let input_sub = cx.subscribe(&note_input, |this, _, event, cx| {
            if matches!(event, TextInputEvent::Submit) {
                this.submit_note(cx);
            }
        });

        let search_placeholder = t!("notes.search_placeholder").into_owned();
        let search_input = cx.new(|cx| TextInput::new(search_placeholder, cx));
        let search_sub = cx.subscribe(&search_input, |this, state, event, cx| {
            if matches!(event, TextInputEvent::Change) {
                state.read(cx).value().clone_into(&mut this.search_query);
                this.recompute_filter();
                cx.notify();
            }
        });

        let bounds_sub = cx.observe_window_bounds(window, |this, window, _| {
            let size = window.bounds().size;
            let next = WindowGeometry {
                width: f32::from(size.width),
                height: f32::from(size.height),
            }
            .clamped();
            if (this.config.window.width - next.width).abs() >= 4.0
                || (this.config.window.height - next.height).abs() >= 4.0
            {
                this.config.window = next;
                this.save_config_async();
            }
        });

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window);

        let mut view = Self {
            config,
            config_store,
            db,
            runtime,
            focus_handle,
            section: ActiveSection::Notes,
            palette_open: false,
            toast: None,
            notes: Vec::new(),
            filtered_notes: Vec::new(),
            search_query: String::new(),
            note_input,
            search_input,
            _subscriptions: vec![input_sub, search_sub, bounds_sub],
        };
        view.refresh_notes(cx);
        view
    }

    /// Returns the filtered notes slice for virtualized rendering.
    #[must_use]
    pub fn filtered_notes(&self) -> &[Note] {
        &self.filtered_notes
    }

    /// Switches the active sidebar section.
    pub fn set_section(&mut self, section: ActiveSection, cx: &mut Context<'_, Self>) {
        self.section = section;
        cx.notify();
    }

    /// Closes the command palette overlay.
    pub fn close_palette(&mut self, cx: &mut Context<'_, Self>) {
        self.palette_open = false;
        cx.notify();
    }

    /// Cycles between light and dark themes and saves the preference.
    pub fn toggle_theme(&mut self, cx: &mut Context<'_, Self>) {
        let next = next_theme_preference(self.config.theme);
        self.set_theme(next, cx);
    }

    /// Applies and persists a theme preference asynchronously.
    pub fn set_theme(&mut self, pref: ThemePreference, cx: &mut Context<'_, Self>) {
        self.config.theme = pref;
        apply_theme(pref, cx);
        self.save_config_async();
        cx.notify();
    }

    /// Validates and persists a new note from the input field.
    pub fn submit_note(&mut self, cx: &mut Context<'_, Self>) {
        let raw = self.note_input.read(cx).value().to_owned();
        let Ok(valid) = NewNote::try_new(raw) else {
            self.show_toast(t!("notes.empty_error").into_owned(), cx);
            return;
        };

        self.note_input
            .update(cx, |state, cx| state.set_value("", cx));
        let db = self.db.clone();
        self.spawn_db_task(
            cx,
            move || db.create_note(&valid),
            |view, note, cx| {
                view.notes.insert(0, note);
                view.recompute_filter();
                cx.notify();
            },
        );
    }

    /// Toggles a note's completed state in SQLite.
    pub fn toggle_note(&mut self, id: i64, cx: &mut Context<'_, Self>) {
        let db = self.db.clone();
        self.spawn_db_task(
            cx,
            move || db.toggle_note(id),
            |view, updated, cx| {
                if let Some(item) = view.notes.iter_mut().find(|n| n.id == updated.id) {
                    *item = updated;
                }
                view.recompute_filter();
                cx.notify();
            },
        );
    }

    /// Deletes a note from SQLite.
    pub fn delete_note(&mut self, id: i64, cx: &mut Context<'_, Self>) {
        let db = self.db.clone();
        self.spawn_db_task(
            cx,
            move || db.delete_note(id),
            move |view, (), cx| {
                view.notes.retain(|n| n.id != id);
                view.recompute_filter();
                cx.notify();
            },
        );
    }

    fn show_toast(&mut self, message: String, cx: &mut Context<'_, Self>) {
        self.toast = Some(message);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let _ = this.update(cx, |view, cx| {
                view.toast = None;
                cx.notify();
            });
        })
        .detach();
    }

    fn recompute_filter(&mut self) {
        self.filtered_notes = fuzzy_filter(&self.notes, &self.search_query, |n| &n.title)
            .into_iter()
            .cloned()
            .collect();
    }

    fn refresh_notes(&mut self, cx: &mut Context<'_, Self>) {
        let db = self.db.clone();
        self.spawn_db_task(
            cx,
            move || db.list_notes(),
            |view, notes, cx| {
                view.notes = notes;
                view.recompute_filter();
                cx.notify();
            },
        );
    }

    fn save_config_async(&self) {
        let store = self.config_store.clone();
        let cfg = self.config.clone();
        self.runtime.spawn_blocking(move || {
            if let Err(err) = store.save(&cfg) {
                tracing::warn!(%err, "failed to persist config");
            }
        });
    }

    fn spawn_db_task<T, F, H>(&self, cx: &mut Context<'_, Self>, work: F, on_ok: H)
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T, CoreError> + Send + 'static,
        H: FnOnce(&mut Self, T, &mut Context<'_, Self>) + 'static,
    {
        let (tx, rx) = async_channel::bounded(1);
        self.runtime.spawn_blocking(move || {
            let _ = tx.send_blocking(work());
        });

        cx.spawn(async move |this, cx| match rx.recv().await {
            Ok(Ok(value)) => {
                let _ = this.update(cx, |view, cx| on_ok(view, value, cx));
            }
            Ok(Err(err)) => {
                tracing::error!(%err, "database operation failed");
                let _ = this.update(cx, |view, cx| view.show_toast(err.to_string(), cx));
            }
            Err(_) => {
                tracing::warn!("background database task channel closed");
            }
        })
        .detach();
    }

    fn render_header(
        colors: crate::theme::ThemeColors,
        cx: &mut Context<'_, Self>,
    ) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_sm()
                    .text_color(colors.muted_foreground)
                    .child(t!("app.subtitle").into_owned()),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        button(
                            "cmd-palette-btn",
                            t!("command.open_palette").into_owned(),
                            ButtonVariant::Ghost,
                            false,
                            colors,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.palette_open = true;
                            cx.notify();
                        })),
                    )
                    .child(
                        button(
                            "theme-toggle-btn",
                            t!("theme.toggle").into_owned(),
                            ButtonVariant::Ghost,
                            false,
                            colors,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_theme(cx))),
                    ),
            )
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let colors = theme(cx);
        let content = match self.section {
            ActiveSection::Notes => render_notes(
                self.notes.is_empty(),
                self.filtered_notes.len(),
                &self.note_input,
                &self.search_input,
                cx,
            )
            .into_any_element(),
            ActiveSection::Settings => render_settings(self.config.theme, cx).into_any_element(),
        };

        div()
            .id("workspace-root")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .flex()
            .bg(colors.background)
            .text_color(colors.foreground)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let cmd_or_ctrl =
                    event.keystroke.modifiers.platform || event.keystroke.modifiers.control;
                if cmd_or_ctrl && event.keystroke.key == "k" {
                    this.palette_open = !this.palette_open;
                    cx.notify();
                } else if event.keystroke.key == "escape" && this.palette_open {
                    this.close_palette(cx);
                }
            }))
            .child(render_sidebar(self.section, cx))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .p_4()
                    .gap_4()
                    .child(Self::render_header(colors, cx))
                    .child(content),
            )
            .when(self.palette_open, |el| el.child(render_command_palette(cx)))
            .when_some(self.toast.as_ref(), |el, msg| {
                el.child(
                    div()
                        .absolute()
                        .bottom(px(16.0))
                        .right(px(16.0))
                        .px_4()
                        .py_2()
                        .rounded_md()
                        .bg(colors.danger)
                        .text_sm()
                        .text_color(colors.accent_foreground)
                        .child(msg.clone()),
                )
            })
    }
}
