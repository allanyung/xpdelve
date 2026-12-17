use super::cache::FrameCache;
use super::inspector::{HeaderRow, InspectorHeader, Tone};
use super::render::{fuzzy_score, health_filter_label, resource_kind_label};
use super::*;
use crate::model::Health;

pub(super) const ACTION_IN_PROGRESS: &str = "Kubernetes operation in progress...";

fn maybe_add_command(
    entries: &mut Vec<(usize, PaletteEntry)>,
    query: &str,
    label: &str,
    action: PaletteAction,
) {
    if !query.is_empty()
        && let Some(score) = fuzzy_score(label, query)
    {
        entries.push((
            score,
            PaletteEntry {
                label: label.into(),
                action,
            },
        ));
    }
}

impl ProjectedNode {
    /// `None` for synthetic header rows and out-of-scope context rows, which are never actionable.
    /// Every action builds its target here.
    pub(super) fn target(&self) -> Option<Target> {
        (self.role == NodeRole::Resource).then(|| Target {
            identity: self.identity.clone(),
            expected_uid: self.uid.clone(),
        })
    }
}

/// A change xpdelve can make, named for the read-only refusal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Change {
    Delete,
    Edit,
    Pause,
    Reconcile,
    RemoveFinalizers,
    Upgrade,
}

impl Change {
    /// A noun phrase that reads right before `is disabled in read-only mode`.
    pub(super) const fn phrase(self) -> &'static str {
        match self {
            Self::Delete => "Deleting",
            Self::Edit => "Editing",
            Self::Pause => "Pausing",
            Self::Reconcile => "Requesting a reconcile",
            Self::RemoveFinalizers => "Removing finalizers",
            Self::Upgrade => "Upgrading",
        }
    }
}

impl ActionKind {
    pub(super) fn label(&self, count: usize) -> String {
        let label = match self {
            Self::Describe(identity) => return format!("Describe: {identity}"),
            Self::Yaml(identity) => return format!("YAML: {identity}"),
            Self::Events(identity) => return format!("Events: {identity}"),
            Self::Delete(propagation) => format!("Delete ({propagation})"),
            Self::SetPaused(true) => "Pause".into(),
            Self::SetPaused(false) => "Unpause".into(),
            Self::Reconcile => "Request reconcile".into(),
            Self::RemoveFinalizers => "Remove finalizers".into(),
            Self::UpgradeRevision => "Upgrade revision".into(),
        };
        if count > 1 {
            format!("{label} {count} resources")
        } else {
            label
        }
    }

    /// The resource an inspection shows.
    pub(super) fn view_identity(&self) -> Option<&Identity> {
        match self {
            Self::Yaml(identity) | Self::Events(identity) | Self::Describe(identity) => {
                Some(identity)
            }
            _ => None,
        }
    }

    /// The modal title and content kind of an inspection, such as `Kind.group/name — YAML`.
    pub(super) fn view(&self) -> Option<(String, ContentKind)> {
        match self {
            Self::Yaml(identity) => Some((format!("{identity} — YAML"), ContentKind::Yaml)),
            Self::Events(identity) => Some((format!("{identity} — events"), ContentKind::Events)),
            Self::Describe(identity) => {
                Some((format!("{identity} — describe"), ContentKind::Describe))
            }
            _ => None,
        }
    }
}

/// Unique finalizer names across the targets with the number of targets holding each.
pub(super) fn finalizer_names(targets: &[FinalizerTarget]) -> Vec<(String, usize)> {
    let mut counts = std::collections::BTreeMap::new();
    for target in targets {
        for name in target.finalizers.iter().collect::<HashSet<_>>() {
            *counts.entry(name.clone()).or_insert(0usize) += 1;
        }
    }
    counts.into_iter().collect()
}

pub(super) fn chosen_finalizers(
    names: &[(String, usize)],
    selected: &HashSet<usize>,
) -> HashSet<String> {
    selected
        .iter()
        .filter_map(|index| names.get(*index))
        .map(|(name, _)| name.clone())
        .collect()
}

/// Targets that hold at least one chosen finalizer, with the exact list that was reviewed.
pub(super) fn finalizer_removals(
    targets: &[FinalizerTarget],
    chosen: &HashSet<String>,
) -> Vec<FinalizerRemoval> {
    targets
        .iter()
        .filter_map(|entry| {
            let remove: Vec<_> = entry
                .finalizers
                .iter()
                .filter(|name| chosen.contains(*name))
                .cloned()
                .collect();
            (!remove.is_empty()).then(|| FinalizerRemoval {
                target: entry.target.clone(),
                expected: entry.finalizers.clone(),
                remove,
            })
        })
        .collect()
}

impl App {
    pub(super) fn new(
        resource: String,
        config: Config,
        config_path: PathBuf,
        cli: &Cli,
        theme: Theme,
    ) -> Self {
        Self {
            screen: Screen::Trace,
            overview: None,
            revision_task: None,
            connection: contexts::Connection::default(),
            trace_namespace: cli.namespace.clone(),
            resource,
            snapshot: None,
            selection: Selection::empty(),
            resource_scroll: 0,
            resource_horizontal_scroll: 0,
            show_logical_name: config.ui.show_logical_name,
            show_external_name: config.ui.show_external_name,
            show_management_policies: config.ui.show_management_policies,
            collapsed: HashSet::new(),
            excluded_kinds: HashSet::new(),
            mode: InputMode::Normal,
            help: None,
            input: String::new(),
            filter: String::new(),
            kind_filter: None,
            health_filter: HealthFilter::All,
            upgradable_only: false,
            palette_selected: 0,
            find: String::new(),
            prompt_before: String::new(),
            loading: false,
            trace_failed: false,
            spinner_frame: 0,
            paused: false,
            generation: 0,
            last_refresh: None,
            status: String::new(),
            quit: false,
            config,
            config_path,
            cli: cli.clone(),
            theme,
            kubernetes: None,
            kubernetes_status: "Kubernetes client initializing".into(),
            kube_context: cli
                .context
                .clone()
                .unwrap_or_else(|| super::screen::UNKNOWN_CONTEXT.into()),
            modal: None,
            active_mutations: HashSet::new(),
            marked: HashMap::new(),
            upgrade_view: false,
            upgrade_marked: HashMap::new(),
            revisions: RevisionDiscovery::default(),
            inspector_generation: 0,
            refresh_pending: false,
            retry_delay: Duration::from_secs(1),
            resource_missing: false,
            toast: None,
            tree_selection: None,
            text_drag: None,
            deferred_snapshot: None,
            last_tree_click: None,
            latest_release: None,
            updating: false,
            installed_update: None,
            frame_cache: FrameCache::default(),
        }
    }

    /// The newer release to advertise in the header, if any.
    pub(super) fn available_update(&self) -> Option<&crate::update::Release> {
        self.latest_release
            .as_ref()
            .filter(|release| release.is_newer())
            .filter(|release| self.installed_update.as_ref() != Some(&release.version))
    }

    pub(super) fn show_toast(&mut self, message: impl Into<String>) {
        self.toast = Some(Toast {
            message: message.into(),
            expires_at: Instant::now() + TOAST_DURATION,
        });
    }

    pub(super) fn palette_entries(&self) -> Vec<PaletteEntry> {
        let mut seen = HashSet::new();
        let mut kinds = self
            .all_nodes()
            .map(|node| &node.resource_kind)
            .filter(|kind| seen.insert(*kind))
            .cloned()
            .collect::<Vec<_>>();
        kinds.sort_by(|left, right| {
            left.kind
                .to_lowercase()
                .cmp(&right.kind.to_lowercase())
                .then_with(|| left.group.to_lowercase().cmp(&right.group.to_lowercase()))
        });
        kinds.dedup();
        let kind_counts = kinds.iter().fold(HashMap::new(), |mut counts, kind| {
            *counts.entry(kind.kind.clone()).or_insert(0usize) += 1;
            counts
        });
        let query = self.input.trim();
        let mut entries = kinds
            .into_iter()
            .filter_map(|kind| {
                let qualified = kind_counts.get(kind.kind.as_str()).copied().unwrap_or(0) > 1;
                let label = resource_kind_label(&kind, qualified);
                fuzzy_score(&label, query).map(|score| {
                    (
                        score,
                        PaletteEntry {
                            label,
                            action: PaletteAction::FilterKind(kind),
                        },
                    )
                })
            })
            .collect::<Vec<_>>();
        maybe_add_command(&mut entries, query, "clear", PaletteAction::ClearKindFilter);
        maybe_add_command(
            &mut entries,
            query,
            "exclude",
            PaletteAction::OpenExcludePicker,
        );
        maybe_add_command(
            &mut entries,
            query,
            "health",
            PaletteAction::OpenHealthPicker,
        );
        maybe_add_command(&mut entries, query, "ctx", PaletteAction::SwitchContext);
        maybe_add_command(&mut entries, query, "scope", PaletteAction::ChangeScope);
        maybe_add_command(&mut entries, query, "skipped", PaletteAction::ShowSkipped);
        maybe_add_command(
            &mut entries,
            query,
            "upgradable",
            PaletteAction::ToggleUpgradable,
        );
        maybe_add_command(&mut entries, query, "skin", PaletteAction::OpenSkinPicker);
        maybe_add_command(
            &mut entries,
            query,
            "upgrade",
            PaletteAction::OpenUpgradeView,
        );
        maybe_add_command(
            &mut entries,
            query,
            "composition",
            PaletteAction::OpenComposition,
        );
        maybe_add_command(&mut entries, query, "xrd", PaletteAction::OpenXrd);
        maybe_add_command(&mut entries, query, "reload", PaletteAction::ReloadConfig);
        if self.available_update().is_some() {
            maybe_add_command(
                &mut entries,
                query,
                "self-update",
                PaletteAction::SelfUpdate,
            );
        }
        maybe_add_command(&mut entries, query, "quit", PaletteAction::Quit);
        let screen = self.help_screen();
        entries.retain(|(_, entry)| entry.action.available_on(screen));
        entries.sort_by(|(left_score, left), (right_score, right)| {
            right_score
                .cmp(left_score)
                .then_with(|| left.label.to_lowercase().cmp(&right.label.to_lowercase()))
        });
        entries.into_iter().map(|(_, entry)| entry).collect()
    }

    pub(super) fn kind_filter_label(&self, kind: &ResourceKind) -> String {
        let groups = self
            .all_nodes()
            .filter(|node| node.resource_kind.kind == kind.kind)
            .map(|node| node.resource_kind.group.as_str())
            .collect::<HashSet<_>>();
        resource_kind_label(kind, groups.len() > 1)
    }

    pub(super) fn help_context(&self) -> HelpScreen {
        match &self.modal {
            Some(Modal::Inspector { .. }) => HelpScreen::Inspector,
            Some(Modal::Text { kind, .. }) if kind.is_full_screen() => HelpScreen::Viewer,
            _ => self.help_screen(),
        }
    }

    pub(super) fn open_help(&mut self) {
        self.help = Some(HelpView::new(self.help_context()));
    }

    pub(super) fn can_open_help(&self) -> bool {
        match &self.modal {
            Some(Modal::Inspector { state, .. }) => state.search_input.is_none(),
            Some(Modal::Text { kind, state, .. }) => {
                kind.is_full_screen() && state.search_input.is_none()
            }
            Some(_) => false,
            None => self.mode == InputMode::Normal,
        }
    }

    pub(super) fn help_screen(&self) -> HelpScreen {
        if self.screen == Screen::Overview {
            HelpScreen::Overview
        } else if self.upgrade_view {
            HelpScreen::UpgradeView
        } else {
            HelpScreen::Trace
        }
    }

    /// Whether a finished action should be shown. A read-only content result (describe, YAML,
    /// events) belongs to the connection it was issued on; a mutation always reports.
    pub(super) fn accepts_action_result(
        &self,
        kind: &ActionKind,
        content: contexts::ContentEpoch,
    ) -> bool {
        kind.view().is_none() || content == self.connection.content
    }

    pub(super) fn open_palette(&mut self) {
        self.mode = InputMode::Command;
        self.input.clear();
        self.palette_selected = 0;
    }

    pub(super) fn exclusion_kinds(&self) -> Vec<ResourceKind> {
        let mut kinds = self.excluded_kinds.clone();
        kinds.extend(self.all_nodes().map(|node| node.resource_kind.clone()));
        let mut kinds = kinds.into_iter().collect::<Vec<_>>();
        kinds.sort_by(|left, right| {
            (left.kind != "Usage")
                .cmp(&(right.kind != "Usage"))
                .then_with(|| left.kind.to_lowercase().cmp(&right.kind.to_lowercase()))
                .then_with(|| left.group.to_lowercase().cmp(&right.group.to_lowercase()))
        });
        kinds
    }

    /// Opens the scope picker on the overview. It starts from the session's current scope
    /// and shows `Loading API groups...` until the first load has delivered the groups.
    pub(super) fn open_scope_picker(&mut self) {
        let Some(overview) = &self.overview else {
            return;
        };
        self.modal = Some(Modal::ScopePicker {
            groups: overview.groups.clone(),
            loaded: overview.groups_loaded,
            selection: scope_picker::ScopeSelection::from_scope(&overview.scope),
            filter: String::new(),
            cursor: 0,
            scroll: 0,
        });
    }

    /// Makes `scope` the session's scope and starts a load for it. The load running for the
    /// old scope is cancelled and its result goes stale, so the next load uses the new one.
    /// The previous snapshot stays on screen until that load lands, and nothing is saved.
    pub(super) fn apply_scope(&mut self, scope: crate::overview::Scope) -> UiAction {
        let Some(overview) = self.overview.as_mut() else {
            return UiAction::None;
        };
        let text = if scope.is_unlimited() {
            "all groups".to_owned()
        } else {
            scope.groups.join(", ")
        };
        overview.restart_for_scope(scope);
        self.status = text::sanitize(&format!("Scope: {text}"));
        UiAction::Refresh
    }

    /// Opens the context picker on the overview, or says why it cannot open.
    pub(super) fn open_context_picker(&mut self) {
        if let Some(reason) = self.context_switch_refusal() {
            self.status = reason.into();
            return;
        }
        let kubeconfig = contexts::load(self.cli.kubeconfig.as_deref());
        let entries = kubeconfig
            .as_ref()
            .map(contexts::entries)
            .unwrap_or_default();
        let current = self
            .overview_context()
            .or_else(|| kubeconfig.and_then(|config| config.current_context));
        self.open_context_picker_with(entries, current);
    }

    pub(super) fn open_context_picker_with(
        &mut self,
        entries: Vec<contexts::ContextEntry>,
        current: Option<String>,
    ) {
        if entries.is_empty() {
            self.status = "No contexts in the kubeconfig".into();
            return;
        }
        self.modal = Some(Modal::ContextPicker {
            entries,
            current,
            filter: String::new(),
            cursor: 0,
            scroll: 0,
        });
    }

    fn context_switch_refusal(&self) -> Option<&'static str> {
        contexts::switch_refusal(
            !self.active_mutations.is_empty(),
            self.connection.initial_done,
        )
    }

    /// Starts connecting to `context` unless it is the one in use or a guard refuses. The
    /// current view and client stay fully usable until the new connection commits.
    pub(super) fn begin_context_switch(
        &mut self,
        context: &str,
        current: Option<&str>,
    ) -> UiAction {
        if let Some(reason) = self.context_switch_refusal() {
            self.status = reason.into();
            return UiAction::None;
        }
        if current == Some(context) {
            if self.connection.cancel_switch_if_pending() {
                self.status = "Switch cancelled".into();
                return UiAction::None;
            }
            if self.kubernetes.is_none() {
                return self.begin_reconnect(Some(context.to_owned()));
            }
            return UiAction::None;
        }
        let epoch = self.connection.begin_switch(context.to_owned());
        self.status = text::sanitize(&format!("Connecting to {context}..."));
        UiAction::ConnectContext {
            epoch,
            context: context.to_owned(),
        }
    }

    /// `r` and `:ctx` on the current context when no client exists: connect again under a
    /// new epoch, so the failed attempt can no longer land.
    pub(super) fn begin_reconnect(&mut self, context: Option<String>) -> UiAction {
        let epoch = self.connection.begin_reconnect();
        let label = context
            .clone()
            .or_else(|| self.overview_context())
            .unwrap_or_else(|| "the cluster".to_owned());
        self.status = text::sanitize(&format!("Connecting to {label}..."));
        self.kubernetes_status = "Connecting to Kubernetes".into();
        if let Some(overview) = self.overview.as_mut() {
            overview.pending = true;
        }
        self.loading = self.screen == Screen::Overview;
        UiAction::Reconnect { epoch, context }
    }

    /// `r`: refresh, or reconnect when the overview has no client to refresh with.
    pub(super) fn refresh_or_reconnect(&mut self) -> UiAction {
        if self.screen == Screen::Overview
            && self.kubernetes.is_none()
            && self.connection.initial_done
            && !self.connection.is_switching()
        {
            return self.begin_reconnect(None);
        }
        UiAction::Refresh
    }

    /// `:skipped`: lists the kinds the last overview load left out, with the reasons.
    pub(super) fn show_skipped(&mut self) {
        let Some(overview) = &self.overview else {
            return;
        };
        let report = text::sanitize(&overview.skipped_report());
        self.modal = Some(Modal::text("Skipped kinds", report, ContentKind::Describe));
    }

    pub(super) fn open_exclude_picker(&mut self) {
        self.leave_prompt();
        self.modal = Some(Modal::ExcludePicker {
            kinds: self.exclusion_kinds(),
            excluded: self.excluded_kinds.clone(),
            cursor: 0,
            scroll: 0,
        });
    }

    pub(super) fn apply_health_filter(&mut self, filter: HealthFilter) {
        self.health_filter = filter;
        self.status = format!("Health filter: {}", health_filter_label(filter));
        self.set_selection(0);
    }

    pub(super) fn cycle_health_filter(&mut self) {
        let current = HEALTH_FILTERS
            .iter()
            .position(|filter| *filter == self.health_filter)
            .unwrap_or_default();
        self.apply_health_filter(HEALTH_FILTERS[(current + 1) % HEALTH_FILTERS.len()]);
    }

    pub(super) fn execute_palette_action(&mut self, action: PaletteAction) -> UiAction {
        if !action.available_on(self.help_screen()) {
            self.leave_prompt();
            return UiAction::None;
        }
        match action {
            PaletteAction::FilterKind(kind) => self.kind_filter = Some(kind),
            PaletteAction::ClearKindFilter => self.kind_filter = None,
            PaletteAction::OpenExcludePicker => {
                self.open_exclude_picker();
                return UiAction::None;
            }
            PaletteAction::OpenHealthPicker => {
                self.leave_prompt();
                let selected = HEALTH_FILTERS
                    .iter()
                    .position(|filter| *filter == self.health_filter)
                    .unwrap_or_default();
                self.modal = Some(Modal::HealthPicker { selected });
                return UiAction::None;
            }
            PaletteAction::ChangeScope => {
                self.leave_prompt();
                self.open_scope_picker();
                return UiAction::None;
            }
            PaletteAction::SwitchContext => {
                self.leave_prompt();
                self.open_context_picker();
                return UiAction::None;
            }
            PaletteAction::ShowSkipped => {
                self.leave_prompt();
                self.show_skipped();
                return UiAction::None;
            }
            PaletteAction::ToggleUpgradable => {
                self.leave_prompt();
                self.toggle_upgradable_only();
                return UiAction::None;
            }
            PaletteAction::OpenSkinPicker => {
                self.leave_prompt();
                let selected = crate::theme::BUILTIN_NAMES
                    .iter()
                    .position(|name| *name == self.theme.resolved_name)
                    .unwrap_or_default();
                self.modal = Some(Modal::SkinPicker {
                    selected,
                    original: self.theme.clone(),
                });
                return UiAction::None;
            }
            PaletteAction::ReloadConfig => {
                self.leave_prompt();
                self.reload_config();
                return UiAction::None;
            }
            PaletteAction::SelfUpdate => {
                self.leave_prompt();
                return self.confirm_self_update();
            }
            PaletteAction::OpenUpgradeView => {
                self.leave_prompt();
                return self.enter_upgrade_view();
            }
            PaletteAction::OpenComposition => {
                self.leave_prompt();
                return self.request_inspector(InspectorTab::Composition);
            }
            PaletteAction::OpenXrd => {
                self.leave_prompt();
                return self.request_inspector(InspectorTab::Xrd);
            }
            PaletteAction::Quit => self.quit = true,
        }
        self.leave_prompt();
        self.set_selection(0);
        UiAction::None
    }

    fn confirm_self_update(&mut self) -> UiAction {
        if self.updating {
            self.status = "An update is already downloading".into();
        } else if let Some(release) = self.available_update().cloned() {
            self.modal = Some(Modal::SelfUpdate { release });
        } else {
            self.status = "xpdelve is up to date".into();
        }
        UiAction::None
    }

    /// Starts the download the confirmation asked for.
    pub(super) fn begin_self_update(&mut self, release: &crate::update::Release) {
        self.updating = true;
        self.status = format!("Downloading xpdelve v{}...", release.version);
    }

    pub(super) fn finish_self_update(&mut self, result: Result<String, String>) {
        self.updating = false;
        match result {
            Ok(version) => {
                self.status = format!("Updated to v{version}; restart xpdelve to use it");
                self.installed_update = Some(version);
            }
            Err(error) => {
                self.status = "Could not update xpdelve".into();
                self.modal = Some(Modal::text(
                    "Update failed",
                    text::sanitize(&error),
                    ContentKind::SmallError,
                ));
            }
        }
    }

    pub(super) fn reload_config(&mut self) {
        let mut cli = self.cli.clone();
        cli.config = Some(self.config_path.clone());
        let result = Config::load(&cli).and_then(|config| {
            let theme = Theme::resolve(&config.skin, config.ui.color)?;
            Ok((config, theme))
        });
        match result {
            Ok((config, theme)) => {
                if config.ui.show_logical_name != self.config.ui.show_logical_name {
                    self.show_logical_name = config.ui.show_logical_name;
                }
                if config.ui.show_external_name != self.config.ui.show_external_name {
                    self.show_external_name = config.ui.show_external_name;
                }
                if config.ui.show_management_policies != self.config.ui.show_management_policies {
                    self.show_management_policies = config.ui.show_management_policies;
                }
                self.config = config;
                self.theme = theme;
                self.retry_delay = self.retry_delay.min(self.retry_backoff_max());
                self.clear_tree_interaction();
                self.status = "Configuration reloaded".into();
            }
            Err(error) => {
                self.status = "Could not reload configuration".into();
                self.modal = Some(Modal::text(
                    "Configuration reload failed",
                    text::sanitize(&format!("{error:#}")),
                    ContentKind::SmallError,
                ));
            }
        }
    }

    /// Applies a skin for display only; nothing is written to the config.
    pub(super) fn preview_skin(&mut self, name: &str) {
        let mut skin = self.config.skin.clone();
        skin.name = Some(name.to_owned());
        if let Ok(theme) = Theme::resolve(&skin, self.config.ui.color) {
            self.theme = theme;
        }
    }

    pub(super) fn apply_skin(&mut self, name: &str) {
        let mut skin = self.config.skin.clone();
        skin.name = Some(name.to_owned());
        let theme = match Theme::resolve(&skin, self.config.ui.color) {
            Ok(theme) => theme,
            Err(error) => {
                self.status = format!("Could not apply skin: {error}");
                return;
            }
        };
        if let Err(error) = config::persist_skin(&self.config_path, name) {
            self.status = format!("Could not save skin: {error:#}");
            return;
        }
        self.config.skin = skin;
        self.theme = theme;
        self.status = format!("Skin: {name}");
    }

    pub(super) fn auto_refresh_enabled(&self) -> bool {
        self.screen == Screen::Trace && !self.cli.no_watch && !self.paused && !self.resource_missing
    }

    pub(super) fn retry_backoff_max(&self) -> Duration {
        Duration::from_secs(self.config.trace.retry_backoff_max_seconds)
    }

    pub(super) fn selected_index(&self) -> Option<usize> {
        self.visible_shared()
            .get(self.selection.visible_index)
            .copied()
    }

    pub(super) fn selected_node(&self) -> Option<&ProjectedNode> {
        self.snapshot.as_ref()?.nodes.get(self.selected_index()?)
    }

    pub(super) fn selected_target(&self) -> Option<Target> {
        self.selected_node().and_then(ProjectedNode::target)
    }

    pub(super) fn toggle_mark(&mut self) {
        self.toggle_mark_at(self.selection.visible_index);
    }

    pub(super) fn toggle_mark_at(&mut self, position: usize) {
        let visible = self.visible_shared();
        let Some((index, node)) = visible
            .get(position)
            .and_then(|index| Some((*index, self.snapshot.as_ref()?.nodes.get(*index)?)))
        else {
            return;
        };
        if node.target().is_none() {
            return;
        }
        let identity = node.identity.clone();
        let uid = node.uid.clone();
        let eligible = !self.upgrade_view
            || self
                .upgrade_info_at(index)
                .is_some_and(|info| info.plan.is_some());
        let marks = if self.upgrade_view {
            &mut self.upgrade_marked
        } else {
            &mut self.marked
        };
        if marks.remove(&identity).is_some() {
            return;
        }
        if eligible {
            marks.insert(identity, uid);
        } else {
            self.status = "No revision upgrade available for this resource".into();
        }
    }

    /// `visible` is the sorted visible index list from `visible_shared`.
    pub(super) fn hidden_marked_count(&self, visible: &[usize]) -> usize {
        let Some(snapshot) = &self.snapshot else {
            return 0;
        };
        self.active_marks()
            .keys()
            .filter(|identity| {
                !snapshot
                    .by_identity
                    .get(*identity)
                    .is_some_and(|index| visible.binary_search(index).is_ok())
            })
            .count()
    }

    /// Marked resources in tree order, or the highlighted resource when none are marked.
    pub(super) fn action_nodes(&self) -> Vec<&ProjectedNode> {
        if self.marked.is_empty() {
            return self
                .selected_node()
                .filter(|node| node.role == NodeRole::Resource)
                .into_iter()
                .collect();
        }
        self.marked_nodes(&self.marked)
            .map(|(_, node)| node)
            .collect()
    }

    pub(super) fn all_nodes(&self) -> impl Iterator<Item = &ProjectedNode> {
        self.snapshot
            .iter()
            .flat_map(|snapshot| snapshot.nodes.iter())
    }

    /// The nodes whose identity is in `marks`, with their snapshot index, in tree order.
    pub(super) fn marked_nodes<'a>(
        &'a self,
        marks: &'a HashMap<Identity, Option<String>>,
    ) -> impl Iterator<Item = (usize, &'a ProjectedNode)> {
        self.all_nodes()
            .enumerate()
            .filter(|(_, node)| marks.contains_key(&node.identity))
    }

    pub(super) fn action_targets(&self) -> Vec<(Target, bool)> {
        self.action_nodes()
            .into_iter()
            .filter_map(|node| Some((node.target()?, node.paused)))
            .collect()
    }

    pub(super) fn ensure_writable(&mut self, change: Change) -> bool {
        if self.config.read_only {
            self.status = format!("{} is disabled in read-only mode", change.phrase());
            return false;
        }
        if self.connection.is_switching() {
            self.status = contexts::SWITCHING_STATUS.into();
            return false;
        }
        true
    }

    pub(super) fn request_finalizers(&mut self) {
        if !self.ensure_writable(Change::RemoveFinalizers) {
            return;
        }
        let targets: Vec<FinalizerTarget> = self
            .action_nodes()
            .into_iter()
            .filter_map(|node| Some((node.target()?, node)))
            .map(|(target, node)| FinalizerTarget {
                target,
                finalizers: node
                    .object
                    .pointer("/metadata/finalizers")
                    .and_then(serde_json::Value::as_array)
                    .map(|values| {
                        values
                            .iter()
                            .filter_map(serde_json::Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default(),
            })
            .collect();
        if targets.is_empty() {
            return;
        }
        let names = finalizer_names(&targets);
        if names.is_empty() {
            self.status = if targets.len() == 1 {
                "Selected resource has no finalizers".into()
            } else {
                "The selected resources have no finalizers".into()
            };
            return;
        }
        // Nothing is preselected: choosing a name removes it from every target that has it.
        self.modal = Some(Modal::Finalizers {
            targets,
            names,
            selected: HashSet::new(),
            cursor: 0,
        });
    }

    pub(super) fn request_delete(&mut self) {
        if !self.ensure_writable(Change::Delete) {
            return;
        }
        let targets: Vec<_> = self
            .action_targets()
            .into_iter()
            .map(|(target, _)| target)
            .collect();
        if !targets.is_empty() {
            self.modal = Some(Modal::Delete {
                targets,
                propagation: DeletePropagation::Foreground,
            });
        }
    }

    pub(super) fn request_reconcile(&mut self) -> UiAction {
        if !self.ensure_writable(Change::Reconcile) {
            return UiAction::None;
        }
        let targets: Vec<_> = self
            .action_targets()
            .into_iter()
            .map(|(target, _)| target)
            .collect();
        if targets.is_empty() {
            return UiAction::None;
        }
        self.confirm_hidden_or(BulkChange::Reconcile(targets))
    }

    /// Asks first when the marked resources include ones the view hides, because the user
    /// cannot see everything that is about to change. A highlighted resource with no marks
    /// never asks.
    fn confirm_hidden_or(&mut self, bulk: BulkChange) -> UiAction {
        let hidden = if self.marked.is_empty() {
            0
        } else {
            self.hidden_marked_count(&self.visible_shared())
        };
        if hidden == 0 {
            return self.apply_bulk(bulk);
        }
        self.modal = Some(Modal::HiddenMarks { bulk, hidden });
        UiAction::None
    }

    /// Runs a bulk change that is confirmed or needs no confirmation. A pause over a mix of
    /// paused and unpaused resources still asks which way to go.
    pub(super) fn apply_bulk(&mut self, bulk: BulkChange) -> UiAction {
        match bulk {
            BulkChange::Reconcile(targets) => UiAction::Reconcile(targets),
            BulkChange::Pause(targets, paused) => {
                if paused == 0 {
                    UiAction::SetPaused(targets, true)
                } else if paused == targets.len() {
                    UiAction::SetPaused(targets, false)
                } else {
                    self.modal = Some(Modal::PauseChoice {
                        targets,
                        paused,
                        pause: true,
                    });
                    UiAction::None
                }
            }
        }
    }

    pub(super) fn request_pause_toggle(&mut self) -> UiAction {
        if !self.ensure_writable(Change::Pause) {
            return UiAction::None;
        }
        let entries = self.action_targets();
        let paused = entries.iter().filter(|(_, paused)| *paused).count();
        let targets: Vec<_> = entries.into_iter().map(|(target, _)| target).collect();
        if targets.is_empty() {
            return UiAction::None;
        }
        self.confirm_hidden_or(BulkChange::Pause(targets, paused))
    }

    pub(super) fn show_status(&mut self, identity: &Identity) {
        let Some(node) = self.snapshot.as_ref().and_then(|snapshot| {
            snapshot
                .by_identity
                .get(identity)
                .map(|index| &snapshot.nodes[*index])
        }) else {
            return;
        };
        if node.role == NodeRole::Header {
            return;
        }
        let title = format!("{} — status", node.identity);
        let content = node.object.get("status").map_or_else(
            || "No status reported.\n".to_owned(),
            |status| {
                serde_yaml::to_string(status)
                    .map(|yaml| text::sanitize(&yaml))
                    .unwrap_or_else(|error| {
                        text::sanitize(&format!("Could not render status: {error}\n"))
                    })
            },
        );
        let summary = self.resource_summary(identity, ContentKind::Yaml);
        self.modal = Some(Modal::text(title, content, ContentKind::Yaml).with_summary(summary));
    }

    /// The facts pinned above a YAML, events or describe view of `identity`, when the
    /// current snapshot still holds it.
    fn resource_summary(&self, identity: &Identity, kind: ContentKind) -> Option<InspectorHeader> {
        let snapshot = self.snapshot.as_ref()?;
        let node = &snapshot.nodes[*snapshot.by_identity.get(identity)?];
        let content_title = match kind {
            ContentKind::Yaml => "YAML",
            ContentKind::Events => "Events",
            _ => "Describe",
        };
        let status_tone = match node.health {
            Health::Healthy => Tone::Healthy,
            Health::Unhealthy => Tone::Unhealthy,
            Health::Warning => Tone::Lag,
            Health::Unknown => Tone::Subtle,
        };
        let mut rows = vec![
            HeaderRow::new(
                "Resource",
                text::sanitize(&identity.to_string()),
                Tone::Resource,
            ),
            match identity.namespace.as_deref() {
                Some(namespace) => {
                    HeaderRow::new("Namespace", text::sanitize(namespace), Tone::Mode)
                }
                None => HeaderRow::new("Namespace", "<cluster>", Tone::Subtle),
            },
            HeaderRow::new("Status", text::sanitize(&node.status), status_tone),
        ];
        if let Some(composition) = crate::inspect::spec_name(&node.object, "compositionRef") {
            rows.push(HeaderRow::new(
                "Composition",
                text::sanitize(composition),
                Tone::Composition,
            ));
        }
        Some(InspectorHeader {
            content_title: content_title.into(),
            rows,
        })
    }

    pub(super) fn show_resource_details(&mut self) {
        let Some(node) = self.selected_node() else {
            return;
        };
        let Some(content) = &node.status_details else {
            return;
        };
        self.modal = Some(Modal::error(
            format!("{} — details", node.identity),
            content.clone(),
        ));
    }

    pub(super) fn show_error(&mut self, title: String, content: &str) {
        self.status.clone_from(&title);
        self.modal = Some(Modal::error(title, text::sanitize(content)));
    }

    pub(super) fn finish_action(
        &mut self,
        kind: &ActionKind,
        identity: Option<Identity>,
        result: Result<Option<String>, String>,
    ) -> bool {
        let label = kind.label(1);
        if let Some(identity) = &identity {
            self.active_mutations.remove(identity);
        }
        match result {
            Ok(Some(content)) => {
                if self.status == ACTION_IN_PROGRESS {
                    self.status.clear();
                }
                if let Some((title, content_kind)) = kind.view() {
                    let summary = kind
                        .view_identity()
                        .and_then(|identity| self.resource_summary(identity, content_kind));
                    self.modal =
                        Some(Modal::text(title, content, content_kind).with_summary(summary));
                }
                true
            }
            Ok(None) => {
                if let Some(identity) = &identity {
                    self.clear_mark(kind, identity);
                }
                self.status = format!("{label} succeeded");
                true
            }
            Err(error) => {
                if let Some(identity) = identity {
                    if matches!(kind, ActionKind::UpgradeRevision) {
                        self.revisions.clear_pending(&identity);
                    }
                    self.status = format!("{label} failed");
                    self.modal = Some(Modal::error(
                        format!("{label} failed"),
                        text::sanitize(&format!("Resource: {identity}\n\n{error}\n")),
                    ));
                } else if kind.view().is_some() {
                    self.show_error(format!("{label} failed"), &format!("{error}\n"));
                } else {
                    self.status = text::sanitize(&format!("{label} failed: {error}"));
                }
                false
            }
        }
    }

    /// Upgrade actions use their own marks, so they never clear another action's targets.
    fn clear_mark(&mut self, kind: &ActionKind, identity: &Identity) {
        if matches!(kind, ActionKind::UpgradeRevision) {
            self.upgrade_marked.remove(identity);
        } else {
            self.marked.remove(identity);
        }
    }

    pub(super) fn finish_batch(
        &mut self,
        kind: &ActionKind,
        identities: &[Identity],
        failed: &[Identity],
        result: Result<Option<String>, String>,
    ) -> bool {
        let label = kind.label(identities.len());
        for identity in identities {
            self.active_mutations.remove(identity);
            if !failed.contains(identity) {
                self.clear_mark(kind, identity);
            } else if matches!(kind, ActionKind::UpgradeRevision) {
                self.revisions.clear_pending(identity);
            }
        }
        match result {
            Ok(_) => {
                self.status = format!("{label} succeeded");
                true
            }
            Err(error) => {
                self.status = format!("{label} failed");
                self.modal = Some(Modal::error(
                    format!("{label} failed"),
                    text::sanitize(&format!("{error}\n")),
                ));
                false
            }
        }
    }

    pub(super) fn apply_snapshot(&mut self, snapshot: Snapshot) {
        self.trace_failed = false;
        if self
            .tree_selection
            .as_ref()
            .is_some_and(|selection| selection.selecting)
        {
            self.deferred_snapshot = Some(snapshot);
            self.loading = false;
            return;
        }
        self.last_tree_click = None;
        let selection_chain = self.selection_chain();
        let snapshot = Arc::new(snapshot);
        self.snapshot = Some(Arc::clone(&snapshot));
        self.prune_pending_upgrades();
        self.collapsed
            .retain(|identity| snapshot.by_identity.contains_key(identity));
        for marks in [&mut self.marked, &mut self.upgrade_marked] {
            marks.retain(|identity, uid| {
                snapshot
                    .by_identity
                    .get(identity)
                    .is_some_and(|index| snapshot.nodes[*index].uid == *uid)
            });
        }
        let visible = self.visible_shared();
        let visible_index = selection_chain
            .iter()
            .find_map(|identity| snapshot.by_identity.get(identity))
            .and_then(|index| {
                visible
                    .iter()
                    .position(|visible_index| visible_index == index)
            })
            .unwrap_or_else(|| {
                self.selection
                    .visible_index
                    .min(visible.len().saturating_sub(1))
            });
        self.selection = Selection::new(visible_index, &snapshot.nodes, &visible);
        if let Some(selection) = &self.tree_selection
            && super::render::rendered_tree(self, selection.area)
                .is_none_or(|rendered| rendered.content != selection.content)
        {
            self.tree_selection = None;
        }
        self.loading = false;
        self.resource_missing = false;
        self.last_refresh = Some(Instant::now());
        self.retry_delay = Duration::from_secs(1);
    }

    pub(super) fn apply_deferred_snapshot(&mut self) {
        if !self
            .tree_selection
            .as_ref()
            .is_some_and(|selection| selection.selecting)
            && let Some(snapshot) = self.deferred_snapshot.take()
        {
            self.apply_snapshot(snapshot);
        }
    }

    pub(super) fn apply_resource_not_found(&mut self) {
        self.deferred_snapshot = None;
        self.snapshot = None;
        self.selection = Selection::empty();
        self.resource_scroll = 0;
        self.resource_horizontal_scroll = 0;
        self.collapsed.clear();
        self.marked.clear();
        self.upgrade_marked.clear();
        if !matches!(&self.modal, Some(Modal::Text { kind, .. }) if kind.is_error()) {
            if let Some(Modal::SkinPicker { original, .. }) = self.modal.take() {
                self.theme = original;
            }
            self.modal = None;
        }
        self.refresh_pending = false;
        self.loading = false;
        self.trace_failed = false;
        self.resource_missing = true;
        self.status.clear();
        self.clear_tree_interaction();
        self.retry_delay = Duration::from_secs(1);
    }

    pub(super) fn selection_chain(&self) -> Vec<Identity> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        let visible = self.visible_shared();
        let Some(mut index) = visible.get(self.selection.visible_index).copied() else {
            return Vec::new();
        };
        let mut identities = Vec::new();
        loop {
            let node = &snapshot.nodes[index];
            identities.push(node.identity.clone());
            let Some(parent) = node.parent else {
                break;
            };
            index = parent;
        }
        identities
    }

    pub(super) fn move_selection(&mut self, delta: isize) {
        let Some(snapshot) = &self.snapshot else {
            self.selection = Selection::empty();
            return;
        };
        let visible = self.visible_shared();
        if visible.is_empty() {
            self.selection = Selection::empty();
            return;
        }
        let visible_index = self
            .selection
            .visible_index
            .saturating_add_signed(delta)
            .min(visible.len().saturating_sub(1));
        self.selection = Selection::new(visible_index, &snapshot.nodes, &visible);
    }

    pub(super) fn set_selection(&mut self, index: usize) {
        let Some(snapshot) = &self.snapshot else {
            self.selection = Selection::empty();
            return;
        };
        let visible = self.visible_shared();
        let visible_index = index.min(visible.len().saturating_sub(1));
        self.selection = Selection::new(visible_index, &snapshot.nodes, &visible);
    }

    pub(super) fn ensure_selection_visible(&mut self, viewport: usize) {
        self.resource_scroll = self.resource_view_start(viewport);
    }

    pub(super) fn resource_view_start(&self, viewport: usize) -> usize {
        self.view_start(self.visible_shared().len(), viewport)
    }

    pub(super) fn view_start(&self, len: usize, viewport: usize) -> usize {
        let max = len.saturating_sub(viewport);
        Scroller::with_offset(self.resource_scroll, max)
            .ensure_visible(self.selection.visible_index, viewport)
            .offset()
    }

    /// `[` in a trace: collapse every subtree below the root and select the first row. The
    /// overview steps through expansion levels instead, see `step_expansion`.
    pub(super) fn collapse_all(&mut self) {
        if self.screen == Screen::Overview {
            self.step_expansion(-1);
            return;
        }
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        self.collapsed = snapshot
            .nodes
            .iter()
            .filter(|node| node.child_count > 0 && node.parent.is_some())
            .map(|node| node.identity.clone())
            .collect();
        self.set_selection(0);
    }

    /// `]`: the overview steps toward fully expanded, a trace expands everything.
    pub(super) fn expand_all(&mut self) {
        if self.screen == Screen::Overview {
            self.step_expansion(1);
        } else {
            self.collapsed.clear();
        }
    }

    /// Whether collapsed rows hide their children right now, by the same rule as
    /// `visible_shared`.
    pub(super) fn collapse_applies(&self) -> bool {
        crate::model::collapse_applies(
            !self.filter.trim().is_empty(),
            self.health_filter,
            self.upgradable_only,
        )
    }

    pub(super) fn expand_or_child(&mut self) {
        let applies = self.collapse_applies();
        let visible = self.visible_shared();
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let Some(index) = visible.get(self.selection.visible_index).copied() else {
            return;
        };
        let node = &snapshot.nodes[index];
        if node.child_count == 0 {
            return;
        }
        if applies && self.collapsed.remove(&node.identity) {
            return;
        }
        if let Some(position) = visible
            .iter()
            .position(|child| snapshot.nodes[*child].parent == Some(index))
        {
            self.set_selection(position);
        }
    }

    /// While a filter ignores collapse state a row cannot be collapsed, so Left only moves to
    /// the parent and Right only to the first visible child, leaving hidden state alone.
    pub(super) fn collapse_or_parent(&mut self) {
        let applies = self.collapse_applies();
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let visible = self.visible_shared();
        let Some(index) = visible.get(self.selection.visible_index).copied() else {
            return;
        };
        let node = &snapshot.nodes[index];
        if applies && node.child_count > 0 && !self.collapsed.contains(&node.identity) {
            self.collapsed.insert(node.identity.clone());
            return;
        }
        if let Some(parent) = node.parent
            && let Some(position) = visible.iter().position(|index| *index == parent)
        {
            self.set_selection(position);
        }
    }

    pub(super) fn find_next(&mut self, reverse: bool) {
        if self.find.is_empty() {
            return;
        }
        let visible = self.visible_shared();
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let needle = self.find.to_lowercase();
        let matches: Vec<usize> = visible
            .iter()
            .enumerate()
            .filter_map(|(position, index)| {
                let node = &snapshot.nodes[*index];
                node.matches_text(&needle).then_some(position)
            })
            .collect();
        if matches.is_empty() {
            self.status = format!("No matches for {:?}", self.find);
            return;
        }
        let next = if reverse {
            matches
                .iter()
                .rev()
                .copied()
                .find(|position| *position < self.selection.visible_index)
                .unwrap_or_else(|| *matches.last().expect("matches is not empty"))
        } else {
            matches
                .iter()
                .copied()
                .find(|position| *position > self.selection.visible_index)
                .unwrap_or(matches[0])
        };
        self.set_selection(next);
    }

    fn prompt_slot(&mut self) -> Option<&mut String> {
        match self.mode {
            InputMode::Filter => Some(&mut self.filter),
            InputMode::Find => Some(&mut self.find),
            InputMode::Normal | InputMode::Command => None,
        }
    }

    pub(super) fn begin_prompt(&mut self, mode: InputMode, value: String) {
        self.mode = mode;
        self.input.clone_from(&value);
        self.prompt_before = value;
    }

    pub(super) fn leave_prompt(&mut self) {
        self.mode = InputMode::Normal;
        self.input.clear();
    }

    fn set_prompt_value(&mut self, value: String) {
        let Some(slot) = self.prompt_slot() else {
            return;
        };
        *slot = value;
        if self.mode == InputMode::Filter {
            self.reselect_after_filter();
        }
    }

    /// Applies the prompt text immediately so results update as you type.
    pub(super) fn apply_prompt_value(&mut self) {
        let value = self.input.trim().to_owned();
        self.set_prompt_value(value);
    }

    /// Cancels a prompt edit, putting back the value from before it opened.
    pub(super) fn restore_prompt_value(&mut self) {
        let before = std::mem::take(&mut self.prompt_before);
        self.set_prompt_value(before);
    }

    /// Toggles the overview's upgrades-available-only filter, keeping the selection when it
    /// survives.
    pub(super) fn toggle_upgradable_only(&mut self) {
        self.upgradable_only = !self.upgradable_only;
        self.revisions.clear_done();
        self.status = if self.upgradable_only {
            "Showing only resources with upgrades available".into()
        } else {
            "Showing all resources".into()
        };
        self.reselect_after_filter();
    }

    /// Keeps the selected resource when it survives the filter, else selects the first row.
    pub(super) fn reselect_after_filter(&mut self) {
        let visible = self.visible_shared();
        let position = self.snapshot.as_ref().and_then(|snapshot| {
            let identity = self.selection.identity.as_ref()?;
            visible
                .iter()
                .position(|index| &snapshot.nodes[*index].identity == identity)
        });
        self.set_selection(position.unwrap_or(0));
    }

    pub(super) fn submit_input(&mut self) {
        let value = self.input.trim().to_owned();
        if let Some(slot) = self.prompt_slot() {
            *slot = value;
        }
        if self.mode == InputMode::Find {
            self.find_next(false);
        }
        self.leave_prompt();
        self.set_selection(self.selection.visible_index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspection_view_titles_use_the_full_identity_and_a_lowercase_view() {
        let identity = |group: &str, kind: &str, name: &str| Identity {
            group: group.into(),
            version: "v1".into(),
            kind: kind.into(),
            namespace: None,
            name: name.into(),
        };
        assert_eq!(
            ActionKind::Yaml(identity("example.io", "Root", "root"))
                .view()
                .unwrap()
                .0,
            "Root.example.io/root — YAML"
        );
        assert_eq!(
            ActionKind::Events(identity("", "Root", "root"))
                .view()
                .unwrap()
                .0,
            "Root/root — events"
        );
        assert_eq!(
            ActionKind::Describe(identity("example.io", "Widget", "a-b"))
                .view()
                .unwrap()
                .0,
            "Widget.example.io/a-b — describe"
        );
        assert!(
            ActionKind::Delete(DeletePropagation::Foreground)
                .view()
                .is_none()
        );
    }
}
