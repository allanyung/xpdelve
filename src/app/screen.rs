use super::runtime::ensure_trace_executable;
use super::*;
use crate::model::Health;
use crate::overview::{GroupSummary, Scope, SkippedType};

pub(super) const OVERVIEW_ONLY: &str = "Only available in the overview and the upgrade view";

pub(super) const UNKNOWN_CONTEXT: &str = "current context";

pub(super) const OVERVIEW_TRACE_HINT: &str = "Open the trace from an XR row";

pub(super) const OVERVIEW_UNAVAILABLE: &str =
    "Not available in the overview; press t on an XR to open the trace";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Screen {
    Overview,
    Trace,
}

/// How far the overview tree is expanded. `[` and `]` step through the levels, and the level
/// alone decides which rows start collapsed, both when it is applied and for rows new to a
/// refresh.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Expansion {
    /// Only the group header rows show.
    Collapsed,
    /// Groups and root XRs are open, and nested XRs with children are closed.
    #[default]
    Default,
    /// Nothing is collapsed.
    Expanded,
}

impl Expansion {
    /// Whether `node` is collapsed at this level.
    pub(super) fn collapses(self, node: &ProjectedNode) -> bool {
        node.child_count > 0
            && match self {
                Self::Collapsed => true,
                Self::Default => node.role == NodeRole::Resource && node.depth >= 2,
                Self::Expanded => false,
            }
    }

    fn stepped(self, delta: i8) -> Self {
        match (self, delta.signum()) {
            (Self::Expanded, -1) | (Self::Collapsed, 1) => Self::Default,
            (Self::Default, -1) | (Self::Collapsed, -1) => Self::Collapsed,
            (Self::Default, 1) | (Self::Expanded, 1) => Self::Expanded,
            (level, _) => level,
        }
    }

    fn applied_message(self) -> &'static str {
        match self {
            Self::Collapsed => "Collapsed to groups",
            Self::Default => "Default expansion",
            Self::Expanded => "Expanded all",
        }
    }

    fn limit_message(self) -> &'static str {
        match self {
            Self::Collapsed => "Already fully collapsed",
            Self::Default => "Default expansion",
            Self::Expanded => "Already fully expanded",
        }
    }
}

/// The result of one overview load, built off the input path.
pub(super) struct OverviewLoad {
    pub(super) snapshot: Snapshot,
    pub(super) type_count: usize,
    /// XR types whose group the scope includes.
    pub(super) scope_types: usize,
    /// Every XR group on the cluster, whatever the scope.
    pub(super) groups: Vec<GroupSummary>,
    /// Kinds the load tried to list, composite types and managed kinds together.
    pub(super) listed: usize,
    pub(super) total: usize,
    pub(super) skipped: Vec<SkippedType>,
}

/// What the overview summary panel reports about one load.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct OverviewCounts {
    pub(super) xrs: usize,
    pub(super) managed: usize,
    pub(super) roots: usize,
    pub(super) kinds: usize,
    pub(super) need_attention: usize,
    pub(super) paused: usize,
}

pub(super) fn overview_counts(snapshot: &Snapshot) -> OverviewCounts {
    let mut counts = OverviewCounts::default();
    for node in snapshot.nodes.iter() {
        match node.role {
            NodeRole::Header => counts.kinds += 1,
            NodeRole::Resource => {
                if node.is_composite() {
                    counts.xrs += 1;
                } else {
                    counts.managed += 1;
                }
                counts.roots += usize::from(node.depth == 1);
                counts.need_attention += usize::from(node.health != Health::Healthy);
                counts.paused += usize::from(node.paused);
            }
        }
    }
    counts
}

/// A spawned overview load: the generation its result will carry, and a handle to cancel it.
pub(super) struct RunningLoad {
    pub(super) generation: u64,
    pub(super) task: Option<tokio::task::AbortHandle>,
}

pub(super) struct OverviewSession {
    pub(super) generation: u64,
    /// Bumped by every action that schedules follow-up refreshes, so older ones go stale.
    pub(super) settle_epoch: u64,
    /// The load task that is running. It stays set after the overview screen is left, until
    /// that task's result arrives, so two loads on one cluster never overlap.
    pub(super) load: Option<RunningLoad>,
    pub(super) pending: bool,
    /// The overview screen's view while a trace is open.
    pub(super) stash: Option<ViewStash>,
    pub(super) skipped: Vec<SkippedType>,
    pub(super) type_count: usize,
    pub(super) scope_types: usize,
    /// Every XR group on the cluster, whatever the scope, once a load has delivered them.
    pub(super) groups: Vec<GroupSummary>,
    pub(super) groups_loaded: bool,
    pub(super) listed: usize,
    /// Distinct XRs in the cluster before the scope filtered them.
    pub(super) total: usize,
    pub(super) counts: OverviewCounts,
    pub(super) scope: Scope,
    /// Identities the user has already had the chance to expand or collapse. Nodes new to this
    /// set start collapsed when they are nested composites, so a refresh never undoes a
    /// choice and `]` stays expanded.
    pub(super) seen: HashSet<Identity>,
    /// The level `[` and `]` last applied. New rows follow it.
    pub(super) expansion: Expansion,
}

impl OverviewSession {
    /// Switches to `scope` and cancels the load running for the old one, as a context switch
    /// does, so the generation moves on and the next load is the first for the new scope.
    pub(super) fn restart_for_scope(&mut self, scope: Scope) {
        if let Some(RunningLoad {
            task: Some(task), ..
        }) = self.load.take()
        {
            task.abort();
        }
        self.scope = scope;
        self.pending = false;
        self.generation = self.generation.wrapping_add(1);
        self.settle_epoch = self.settle_epoch.wrapping_add(1);
    }

    pub(super) fn in_flight(&self) -> bool {
        self.load.is_some()
    }

    #[cfg(test)]
    pub(super) fn mark_in_flight(&mut self) {
        self.load = Some(RunningLoad {
            generation: self.generation,
            task: None,
        });
    }

    /// Forgets everything learned from the old cluster and cancels the load running against
    /// it, so the first load on the new cluster starts at once. The bumped `generation` and
    /// `settle_epoch` make a result that already left the cancelled task, and any follow-up
    /// refresh, stale.
    fn reset_for_new_cluster(&mut self) {
        let Self {
            generation,
            settle_epoch,
            load,
            pending,
            stash,
            skipped,
            type_count,
            scope_types,
            groups,
            groups_loaded,
            listed,
            total,
            counts,
            scope: _,
            seen,
            expansion,
        } = self;
        if let Some(RunningLoad {
            task: Some(task), ..
        }) = load.take()
        {
            task.abort();
        }
        *generation = generation.wrapping_add(1);
        *settle_epoch = settle_epoch.wrapping_add(1);
        *pending = false;
        *stash = None;
        skipped.clear();
        *type_count = 0;
        *scope_types = 0;
        groups.clear();
        *groups_loaded = false;
        *listed = 0;
        *total = 0;
        *counts = OverviewCounts::default();
        seen.clear();
        *expansion = Expansion::default();
    }

    pub(super) fn new(scope: Scope) -> Self {
        Self {
            generation: 0,
            settle_epoch: 0,
            load: None,
            pending: false,
            stash: None,
            skipped: Vec::new(),
            type_count: 0,
            scope_types: 0,
            groups: Vec::new(),
            groups_loaded: false,
            listed: 0,
            total: 0,
            counts: OverviewCounts::default(),
            scope,
            seen: HashSet::new(),
            expansion: Expansion::default(),
        }
    }
}

/// The per-screen view fields of `App`. Swapping with one moves each field, so the overview
/// view and a trace view never share or leak state.
pub(super) struct ViewStash {
    snapshot: Option<Arc<Snapshot>>,
    selection: Selection,
    resource_scroll: usize,
    resource_horizontal_scroll: usize,
    collapsed: HashSet<Identity>,
    excluded_kinds: HashSet<ResourceKind>,
    filter: String,
    find: String,
    kind_filter: Option<ResourceKind>,
    health_filter: HealthFilter,
    upgradable_only: bool,
    marked: HashMap<Identity, Option<String>>,
    status: String,
    trace_failed: bool,
    paused: bool,
}

impl Default for ViewStash {
    fn default() -> Self {
        Self {
            snapshot: None,
            selection: Selection::empty(),
            resource_scroll: 0,
            resource_horizontal_scroll: 0,
            collapsed: HashSet::new(),
            excluded_kinds: HashSet::new(),
            filter: String::new(),
            find: String::new(),
            kind_filter: None,
            health_filter: HealthFilter::All,
            upgradable_only: false,
            marked: HashMap::new(),
            status: String::new(),
            trace_failed: false,
            paused: false,
        }
    }
}

impl App {
    pub(super) fn new_overview(
        config: Config,
        config_path: PathBuf,
        cli: &Cli,
        theme: Theme,
    ) -> Self {
        let scope = config.overview_scope();
        let mut app = Self::new(String::new(), config, config_path, cli, theme);
        app.screen = Screen::Overview;
        app.overview = Some(OverviewSession::new(scope));
        app
    }

    /// Exchanges the active view with `stash`. Applying it twice restores the original, and
    /// the exhaustive destructuring makes a forgotten field a compile error.
    fn swap_view(&mut self, stash: &mut ViewStash) {
        let ViewStash {
            snapshot,
            selection,
            resource_scroll,
            resource_horizontal_scroll,
            collapsed,
            excluded_kinds,
            filter,
            find,
            kind_filter,
            health_filter,
            upgradable_only,
            marked,
            status,
            trace_failed,
            paused,
        } = stash;
        std::mem::swap(&mut self.snapshot, snapshot);
        std::mem::swap(&mut self.selection, selection);
        std::mem::swap(&mut self.resource_scroll, resource_scroll);
        std::mem::swap(
            &mut self.resource_horizontal_scroll,
            resource_horizontal_scroll,
        );
        std::mem::swap(&mut self.collapsed, collapsed);
        std::mem::swap(&mut self.excluded_kinds, excluded_kinds);
        std::mem::swap(&mut self.filter, filter);
        std::mem::swap(&mut self.find, find);
        std::mem::swap(&mut self.kind_filter, kind_filter);
        std::mem::swap(&mut self.health_filter, health_filter);
        std::mem::swap(&mut self.upgradable_only, upgradable_only);
        std::mem::swap(&mut self.marked, marked);
        std::mem::swap(&mut self.status, status);
        std::mem::swap(&mut self.trace_failed, trace_failed);
        std::mem::swap(&mut self.paused, paused);
        self.deferred_snapshot = None;
        self.clear_tree_interaction();
    }

    /// Whether Esc in this trace goes back to the overview once there is nothing left to clear.
    pub(super) fn trace_from_overview(&self) -> bool {
        self.screen == Screen::Trace && self.overview.is_some()
    }

    pub(super) fn has_view_filters(&self) -> bool {
        !self.filter.is_empty()
            || !self.find.is_empty()
            || self.kind_filter.is_some()
            || self.health_filter != HealthFilter::All
            || self.upgradable_only
    }

    /// Opens the highlighted composite resource's trace. Headers and managed resources only
    /// set a status, since a trace starts at an XR.
    pub(super) fn open_selected_trace(&mut self) -> UiAction {
        let Some(node) = self.selected_node().filter(|node| node.is_composite()) else {
            self.status = OVERVIEW_TRACE_HINT.into();
            return UiAction::None;
        };
        let resource = node.identity.to_string();
        let namespace = node.identity.namespace.clone();
        if let Err(error) = ensure_trace_executable(&self.config.trace.program) {
            self.status = error.to_string();
            return UiAction::None;
        }
        self.enter_trace(resource, namespace);
        UiAction::Refresh
    }

    /// Inverse of `return_to_overview`: parks the overview and opens a fresh trace view.
    pub(super) fn enter_trace(&mut self, resource: String, namespace: Option<String>) {
        let Some(overview) = self.overview.as_mut() else {
            return;
        };
        overview.generation = overview.generation.wrapping_add(1);
        let mut parked = ViewStash::default();
        self.swap_view(&mut parked);
        if let Some(overview) = self.overview.as_mut() {
            overview.stash = Some(parked);
        }
        self.screen = Screen::Trace;
        self.resource = resource;
        self.trace_namespace = namespace;
        self.upgrade_view = false;
        self.upgrade_marked.clear();
        self.resource_missing = false;
        self.refresh_pending = false;
        self.loading = false;
        self.retry_delay = Duration::from_secs(1);
    }

    /// Inverse of `enter_trace`. The caller cancels any running trace and starts an overview
    /// refresh; the parked, possibly stale, view stays on screen until that lands.
    pub(super) fn return_to_overview(&mut self) -> UiAction {
        let Some(mut parked) = self
            .overview
            .as_mut()
            .and_then(|overview| overview.stash.take())
        else {
            return UiAction::None;
        };
        self.swap_view(&mut parked);
        self.screen = Screen::Overview;
        self.resource = String::new();
        self.trace_namespace = self.cli.namespace.clone();
        self.upgrade_view = false;
        self.upgrade_marked.clear();
        self.resource_missing = false;
        self.refresh_pending = false;
        self.loading = false;
        self.generation = self.generation.wrapping_add(1);
        UiAction::LeaveTrace
    }

    /// The kube context for the header badge: the resolved name once connected, else the
    /// `--context` value, else nothing.
    pub(super) fn overview_context(&self) -> Option<String> {
        (!self.kube_context.is_empty() && self.kube_context != UNKNOWN_CONTEXT)
            .then(|| self.kube_context.clone())
            .or_else(|| {
                self.cli
                    .context
                    .clone()
                    .filter(|context| !context.is_empty())
            })
    }

    /// `[` (`delta` < 0) and `]` (`delta` > 0) on the overview. The target level is applied
    /// every time, so a press at either end resets rows toggled by hand. The highlighted
    /// resource stays highlighted when it remains visible, else its nearest visible
    /// ancestor does.
    pub(super) fn step_expansion(&mut self, delta: i8) {
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let chain = self.selection_chain();
        let before = self.visible_shared();
        let Some(overview) = self.overview.as_mut() else {
            return;
        };
        let level = overview.expansion.stepped(delta);
        let unchanged = level == overview.expansion;
        overview.expansion = level;
        overview.seen = snapshot
            .nodes
            .iter()
            .map(|node| node.identity.clone())
            .collect();
        self.collapsed = snapshot
            .nodes
            .iter()
            .filter(|node| level.collapses(node))
            .map(|node| node.identity.clone())
            .collect();
        let visible = self.visible_shared();
        let position = chain.iter().find_map(|identity| {
            let index = snapshot.by_identity.get(identity)?;
            visible.iter().position(|visible| visible == index)
        });
        self.set_selection(position.unwrap_or(0));
        self.status = if unchanged && *before == *visible {
            level.limit_message()
        } else {
            level.applied_message()
        }
        .into();
    }

    /// Commits a finished context switch as a fresh start on the new cluster. The caller has
    /// already stored the new client. Per-cluster state resets; theme, column toggles, ASCII,
    /// and the refresh pause stay.
    pub(super) fn commit_context_switch(&mut self) {
        let Some(context) = self.connection.pending.take() else {
            return;
        };
        self.cli.context = Some(context.clone());
        self.kube_context = context.clone();
        let paused = self.paused;
        let mut fresh = ViewStash::default();
        self.swap_view(&mut fresh);
        self.paused = paused;
        if let Some(task) = self.revision_task.take() {
            task.abort();
        }
        self.revisions.reset();
        self.connection.advance_content();
        self.upgrade_marked.clear();
        self.upgrade_view = false;
        self.modal = None;
        self.resource_missing = false;
        self.loading = false;
        if let Some(overview) = self.overview.as_mut() {
            overview.reset_for_new_cluster();
        }
        self.kubernetes_status = "Kubernetes client ready".into();
        self.status = text::sanitize(&format!("Switched to {context}"));
    }

    /// A switch failed: say so and change nothing else.
    pub(super) fn fail_context_switch(&mut self, context: &str, error: &str) {
        self.status = text::sanitize(&format!("Could not connect to {context}: {error}"));
    }

    /// Takes the startup context name once it is known, so the title badge and the `:ctx`
    /// marker show it even while the connect is slow or fails. A name for an older connect
    /// attempt is ignored.
    pub(super) fn apply_context_resolved(&mut self, epoch: u64, name: Option<String>) {
        if epoch != self.connection.epoch || self.connection.pending.is_some() {
            return;
        }
        if let Some(name) = name {
            self.kube_context = name;
        }
    }

    /// The scope is limited and none of the cluster's XR types falls inside it.
    pub(super) fn scope_matches_nothing(&self) -> bool {
        self.overview.as_ref().is_some_and(|overview| {
            overview.type_count > 0 && !overview.scope.is_unlimited() && overview.scope_types == 0
        })
    }

    pub(super) fn overview_auto_refresh_enabled(&self) -> bool {
        self.screen == Screen::Overview && !self.loading && !self.paused && !self.cli.no_watch
    }

    /// Claims the single overview load slot. `None` means nothing starts now: a load is
    /// already running, or Kubernetes is not connected yet; either way one run follows.
    pub(super) fn begin_overview_refresh(&mut self) -> Option<(u64, Arc<Kubernetes>)> {
        let kubernetes = self.kubernetes.clone();
        let overview = self.overview.as_mut()?;
        let Some(kubernetes) = kubernetes.filter(|_| !overview.in_flight()) else {
            overview.pending = true;
            self.loading |= self.screen == Screen::Overview;
            return None;
        };
        overview.pending = false;
        overview.generation = overview.generation.wrapping_add(1);
        overview.load = Some(RunningLoad {
            generation: overview.generation,
            task: None,
        });
        self.loading = true;
        Some((overview.generation, kubernetes))
    }

    /// Records the task of the load that `begin_overview_refresh` just claimed.
    pub(super) fn attach_overview_load(&mut self, task: tokio::task::AbortHandle) {
        if let Some(load) = self
            .overview
            .as_mut()
            .and_then(|overview| overview.load.as_mut())
        {
            load.task = Some(task);
        }
    }

    /// Starts a new settle burst and returns its epoch, which supersedes any earlier burst.
    /// `None` when the overview is not the active screen.
    pub(super) fn begin_overview_settle(&mut self) -> Option<u64> {
        if self.screen != Screen::Overview {
            return None;
        }
        let overview = self.overview.as_mut()?;
        overview.settle_epoch = overview.settle_epoch.wrapping_add(1);
        Some(overview.settle_epoch)
    }

    /// Whether a settle event should trigger an overview refresh right now.
    pub(super) fn overview_settle_allowed(&self, epoch: u64) -> bool {
        let latest = self.overview.as_ref().map(|overview| overview.settle_epoch);
        settle_allowed(latest, epoch, self.screen, self.paused, self.cli.no_watch)
    }

    pub(super) fn overview_refresh_due(&self) -> bool {
        self.screen == Screen::Overview
            && self
                .overview
                .as_ref()
                .is_some_and(|overview| overview.pending && !overview.in_flight())
    }

    pub(super) fn apply_overview(&mut self, generation: u64, result: Result<OverviewLoad, String>) {
        let Some(overview) = self.overview.as_mut() else {
            return;
        };
        if overview
            .load
            .as_ref()
            .is_some_and(|load| load.generation == generation)
        {
            overview.load = None;
        }
        if generation != overview.generation {
            return;
        }
        match result {
            Ok(load) => {
                let was_failed = self.trace_failed;
                overview.type_count = load.type_count;
                overview.scope_types = load.scope_types;
                overview.groups_loaded = true;
                if let Some(Modal::ScopePicker { groups, loaded, .. }) = &mut self.modal {
                    groups.clone_from(&load.groups);
                    *loaded = true;
                }
                overview.groups = load.groups;
                overview.listed = load.listed;
                overview.total = load.total;
                overview.counts = overview_counts(&load.snapshot);
                overview.skipped = load.skipped;
                let summary = skipped_summary(&overview.skipped, overview.listed);
                apply_default_collapse(
                    &load.snapshot,
                    overview.expansion,
                    &mut overview.seen,
                    &mut self.collapsed,
                );
                self.apply_snapshot(load.snapshot);
                match summary {
                    Some(summary) => self.status = summary,
                    None if was_failed => self.status.clear(),
                    None => {}
                }
            }
            Err(error) => {
                self.loading = false;
                self.status = text::sanitize(&error);
                self.trace_failed = true;
            }
        }
    }
}

/// Rows that were not in `seen` start collapsed when the current `level` collapses them.
/// Afterwards `seen` is exactly the identities in `snapshot`, which prunes rows that are
/// gone. A row the user opened or closed keeps that state, because it is already seen.
fn apply_default_collapse(
    snapshot: &Snapshot,
    level: Expansion,
    seen: &mut HashSet<Identity>,
    collapsed: &mut HashSet<Identity>,
) {
    let mut now = HashSet::with_capacity(snapshot.nodes.len());
    for node in snapshot.nodes.iter() {
        if level.collapses(node) && !seen.contains(&node.identity) {
            collapsed.insert(node.identity.clone());
        }
        now.insert(node.identity.clone());
    }
    *seen = now;
}

/// A settle event runs only if it belongs to the latest action and automatic refresh is
/// active on the overview screen. It is deliberately independent of whether a load is running:
/// the single-flight rule in `begin_overview_refresh` coalesces that case.
fn settle_allowed(
    latest_epoch: Option<u64>,
    epoch: u64,
    screen: Screen,
    paused: bool,
    no_watch: bool,
) -> bool {
    latest_epoch == Some(epoch) && screen == Screen::Overview && !paused && !no_watch
}

fn skipped_summary(skipped: &[SkippedType], type_count: usize) -> Option<String> {
    let first = skipped.first()?;
    Some(text::sanitize(&format!(
        "{} of {} types skipped: {}",
        skipped.len(),
        type_count,
        first.reason
    )))
}
