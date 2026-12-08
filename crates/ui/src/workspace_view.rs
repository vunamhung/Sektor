use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU64;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, Styled as _, Subscription, Window, div,
};
use rust_i18n::t;
use sektor_core::{AppConfig, BloatFinding, FullDiskAccessStatus, NodeId, ScanTree, VolumeInfo};
use sektor_infra::{AsyncRuntime, ConfigStore, Database, IndexStore, ScanHandle};

use crate::cleanup_view::render_cleanup;
use crate::collector_bar::render_collector_bar;
use crate::command_palette::{render_command_palette, render_workspace_header};
use crate::context_menu::render_context_menu;
use crate::explorer_view::render_explorer;
use crate::live_state::LiveIndexContext;
use crate::primitives::toast_overlay;
use crate::pro_state::ProViewState;
use crate::settings_view::render_settings;
use crate::sidebar::render_sidebar;
use crate::snapshots_view::render_snapshots;
use crate::state::{
    ActiveSection, CollectorItem, ExplorerMode, ListEntry, ScanProgress, TimelineState,
};
use crate::sunburst_canvas::SunburstView;
use crate::text_input::TextInput;
use crate::theme::theme;
use crate::timeline_view::render_timeline;
use crate::treemap_canvas::TreemapView;
use crate::workspace_nav::wire_subscriptions;

/// Main Sektor desktop workspace coordinating Explorer, Cleanup, Storage, Timeline, and Settings.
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
    pub(crate) live: LiveIndexContext,
    pub(crate) pro: ProViewState,
    _subscriptions: Vec<Subscription>,
}

impl WorkspaceView {
    /// Constructs the Sektor workspace view and kicks off initial off-thread volume & history loads.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        config: AppConfig,
        config_store: ConfigStore,
        db: Database,
        index_store: IndexStore,
        app_data_dir: PathBuf,
        runtime: AsyncRuntime,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Self {
        let placeholder = t!("explorer.search_placeholder").into_owned();
        let search_input = cx.new(|cx| TextInput::new(placeholder, cx));
        let cleanup_input =
            cx.new(|cx| TextInput::new("Filter bloat by name, path, or tool...", cx));
        let sunburst_view = cx.new(|_| SunburstView::new());
        let treemap_view = cx.new(|_| TreemapView::new());
        let subs = wire_subscriptions(
            &search_input,
            &cleanup_input,
            &sunburst_view,
            &treemap_view,
            window,
            cx,
        );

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
            live: LiveIndexContext::new(index_store, app_data_dir),
            pro: ProViewState::new(cleanup_input),
            _subscriptions: subs,
        };
        view.load_system_info(cx);
        view.refresh_index_cache_stats(cx);
        view.refresh_timeline(None, cx);
        if let Some(last) = view.config.last_root.as_deref().filter(|s| !s.is_empty()) {
            view.auto_hydrate_startup(PathBuf::from(last), cx);
        }
        view
    }
}

impl Render for WorkspaceView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let colors = theme(cx);
        let content = match self.section {
            ActiveSection::Explorer => render_explorer(self, cx).into_any_element(),
            ActiveSection::Cleanup => render_cleanup(self, cx).into_any_element(),
            ActiveSection::Snapshots => render_snapshots(self, cx).into_any_element(),
            ActiveSection::Timeline => render_timeline(self, cx).into_any_element(),
            ActiveSection::Settings => render_settings(self, cx).into_any_element(),
        };

        let main_column = div()
            .flex_1()
            .h_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(render_workspace_header(self, colors, cx))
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
            .child(render_collector_bar(self, cx));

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
            .child(main_column)
            .when(self.palette_open, |el| el.child(render_command_palette(cx)))
            .when_some(self.pro.context_menu, |el, menu| {
                el.child(render_context_menu(self, menu, cx))
            })
            .when_some(self.toast.as_ref(), |el, (msg, is_err)| {
                el.child(toast_overlay(msg.clone(), *is_err, colors))
            })
    }
}
