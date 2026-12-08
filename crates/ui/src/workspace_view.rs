use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, Div, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    div, px,
};
use rust_i18n::t;
use sektor_core::{AppConfig, BloatFinding, FullDiskAccessStatus, NodeId, ScanTree, VolumeInfo};
use sektor_infra::{AsyncRuntime, ConfigStore, Database, ScanHandle};

use crate::cleanup_view::render_cleanup;
use crate::collector_bar::render_collector_bar;
use crate::command_palette::render_command_palette;
use crate::explorer_view::render_explorer;
use crate::primitives::{ButtonVariant, button};
use crate::settings_view::render_settings;
use crate::sidebar::render_sidebar;
use crate::state::{
    ActiveSection, CollectorItem, ExplorerMode, ListEntry, ScanProgress, TimelineState,
};
use crate::sunburst_canvas::SunburstView;
use crate::text_input::TextInput;
use crate::theme::{ThemeColors, theme};
use crate::timeline_view::render_timeline;
use crate::treemap_canvas::TreemapView;
use crate::workspace_nav::wire_subscriptions;

/// Main Sektor desktop workspace coordinating Explorer, Cleanup, Timeline, Settings, and Collector.
pub struct WorkspaceView {
    pub(crate) config: AppConfig,
    pub(crate) config_store: ConfigStore,
    pub(crate) db: Database,
    pub(crate) runtime: AsyncRuntime,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) section: ActiveSection,
    pub(crate) explorer_mode: ExplorerMode,
    pub(crate) volumes: Vec<VolumeInfo>,
    pub(crate) fda_status: FullDiskAccessStatus,
    pub(crate) apfs_snapshot_count: usize,
    pub(crate) tree: Option<Arc<ScanTree>>,
    pub(crate) focused_node: NodeId,
    pub(crate) hovered_node: Option<NodeId>,
    pub(crate) visible_entries: Vec<ListEntry>,
    pub(crate) bloat_findings: Vec<BloatFinding>,
    pub(crate) selected_bloat: HashSet<NodeId>,
    pub(crate) timeline: TimelineState,
    pub(crate) collector: Vec<CollectorItem>,
    pub(crate) collector_expanded: bool,
    pub(crate) active_scan: Option<ScanHandle>,
    pub(crate) scan_progress: Option<ScanProgress>,
    pub(crate) scan_seq: u64,
    pub(crate) tree_seq: u64,
    pub(crate) timeline_seq: u64,
    pub(crate) config_save_seq: u64,
    pub(crate) search_seq: Arc<AtomicU64>,
    pub(crate) search_query: String,
    pub(crate) search_input: Entity<TextInput>,
    pub(crate) sunburst_view: Entity<SunburstView>,
    pub(crate) treemap_view: Entity<TreemapView>,
    pub(crate) palette_open: bool,
    pub(crate) trashing: bool,
    pub(crate) toast_seq: u64,
    pub(crate) toast: Option<(String, bool)>,
    _subscriptions: Vec<Subscription>,
}

impl WorkspaceView {
    /// Constructs the Sektor workspace view and kicks off initial off-thread volume & history loads.
    pub fn new(
        config: AppConfig,
        config_store: ConfigStore,
        db: Database,
        runtime: AsyncRuntime,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let placeholder = t!("explorer.search_placeholder").into_owned();
        let search_input = cx.new(|cx| TextInput::new(placeholder, cx));
        let sunburst_view = cx.new(|_| SunburstView::new());
        let treemap_view = cx.new(|_| TreemapView::new());
        let subs = wire_subscriptions(&search_input, &sunburst_view, &treemap_view, window, cx);

        let focus_handle = cx.focus_handle();
        focus_handle.focus(window);

        let mut view = Self {
            config,
            config_store,
            db,
            runtime,
            focus_handle,
            section: ActiveSection::Explorer,
            explorer_mode: ExplorerMode::Sunburst,
            volumes: Vec::new(),
            fda_status: FullDiskAccessStatus::NotApplicable,
            apfs_snapshot_count: 0,
            tree: None,
            focused_node: NodeId(0),
            hovered_node: None,
            visible_entries: Vec::new(),
            bloat_findings: Vec::new(),
            selected_bloat: HashSet::new(),
            timeline: TimelineState::default(),
            collector: Vec::new(),
            collector_expanded: false,
            active_scan: None,
            scan_progress: None,
            scan_seq: 0,
            tree_seq: 0,
            timeline_seq: 0,
            config_save_seq: 0,
            search_seq: Arc::new(AtomicU64::new(0)),
            search_query: String::new(),
            search_input,
            sunburst_view,
            treemap_view,
            palette_open: false,
            trashing: false,
            toast_seq: 0,
            toast: None,
            _subscriptions: subs,
        };
        view.load_system_info(cx);
        view.refresh_timeline(None, cx);
        view
    }

    fn render_header(&self, colors: ThemeColors, cx: &mut Context<'_, Self>) -> Div {
        let subtitle = self.tree.as_ref().map_or_else(
            || t!("app.subtitle").into_owned(),
            |t| t.root_path.display().to_string(),
        );
        let palette_lbl = t!("command.open_palette").into_owned();
        let theme_lbl = t!("theme.toggle").into_owned();
        let palette_btn = button(
            "cmd-palette-btn",
            palette_lbl,
            ButtonVariant::Ghost,
            false,
            colors,
        )
        .on_click(cx.listener(|this, _, _, cx| this.toggle_palette(cx)));
        let theme_btn = button(
            "theme-toggle-btn",
            theme_lbl,
            ButtonVariant::Ghost,
            false,
            colors,
        )
        .on_click(cx.listener(|this, _, _, cx| this.toggle_theme(cx)));
        div()
            .w_full()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(colors.border)
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(subtitle),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .gap_2()
                    .child(palette_btn)
                    .child(theme_btn),
            )
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let colors = theme(cx);
        let content = match self.section {
            ActiveSection::Explorer => render_explorer(self, cx).into_any_element(),
            ActiveSection::Cleanup => render_cleanup(self, cx).into_any_element(),
            ActiveSection::Timeline => render_timeline(self, cx).into_any_element(),
            ActiveSection::Settings => render_settings(self, cx).into_any_element(),
        };

        div()
            .id("workspace-root")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .flex()
            .bg(colors.background)
            .text_color(colors.foreground)
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(render_sidebar(self, cx))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(self.render_header(colors, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .p_4()
                            .flex()
                            .flex_col()
                            .child(content),
                    )
                    .child(render_collector_bar(self, cx)),
            )
            .when(self.palette_open, |el| el.child(render_command_palette(cx)))
            .when_some(self.toast.as_ref(), |el, (msg, is_err)| {
                let bg = if *is_err {
                    colors.danger
                } else {
                    colors.success
                };
                el.child(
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
                        .child(msg.clone()),
                )
            })
    }
}
