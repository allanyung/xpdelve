use super::runtime::ensure_trace_executable;
use super::*;
use crate::model::Health;
use crate::overview::{GroupSummary, Retained, Scope, SkippedType};

pub(super) const UNKNOWN_CONTEXT: &str = "current context";

pub(super) const OVERVIEW_TRACE_HINT: &str = "Open the trace from an XR row";
pub(super) const OVERVIEW_CONTEXT_HINT: &str = "Context rows are outside the scope and read-only";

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
    /// Only the kind header rows show.
    Kinds,
    /// Kind headers are open and every root XR, context row included, shows with its children
    /// hidden. The top of an in-scope branch under a context row counts as a root.
    #[default]
    Roots,
    /// Root XRs are open, and nested XRs with children are closed.
    Nested,
    /// Nothing is collapsed.
    Everything,
}

impl Expansion {
    /// Whether `node` is collapsed at this level. Headers are `NodeRole::Header`, root XRs sit
    /// at depth 1, and nested XRs and managed resources below them are deeper.
    pub(super) fn collapses(self, node: &ProjectedNode) -> bool {
        node.child_count > 0
            && match self {
                Self::Kinds => true,
                Self::Roots => node.role != NodeRole::Header,
                Self::Nested => {
                    node.role == NodeRole::Resource && node.depth >= 2 && !node.under_context
                }
                Self::Everything => false,
            }
    }

    fn stepped(self, delta: i8) -> Self {
        match (self, delta.signum()) {
            (Self::Kinds, 1) | (Self::Nested, -1) => Self::Roots,
            (Self::Roots, 1) | (Self::Everything, -1) => Self::Nested,
            (Self::Nested, 1) => Self::Everything,
            (Self::Roots, -1) => Self::Kinds,
            (level, _) => level,
        }
    }

    fn applied_message(self) -> &'static str {
        match self {
            Self::Kinds => "Showing kinds",
            Self::Roots => "Showing roots",
            Self::Nested => "Showing nested XRs",
            Self::Everything => "Showing everything",
        }
    }

    fn limit_message(self) -> &'static str {
        match self {
            Self::Kinds => "Already showing kinds",
            Self::Roots => "Already showing roots",
            Self::Nested => "Already showing nested XRs",
            Self::Everything => "Already showing everything",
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
    /// Kinds that could not be listed and have no earlier objects to show.
    pub(super) skipped: Vec<SkippedType>,
    /// Kinds that could not be listed whose objects from an earlier load are shown instead.
    pub(super) stale: Vec<SkippedType>,
    /// The objects of every kind this load listed, for the next load to fall back to.
    pub(super) retained: Retained,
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
            NodeRole::Context => {}
            NodeRole::Resource => {
                if node.is_composite() {
                    counts.xrs += 1;
                } else {
                    counts.managed += 1;
                }
                counts.roots += usize::from(node.depth == 1 || node.under_context);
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
    /// The load task that is running. Opening a trace aborts it and frees the slot, so a load
    /// starts at once when the overview returns. Two loads on one cluster never overlap.
    pub(super) load: Option<RunningLoad>,
    pub(super) pending: bool,
    /// The overview screen's view while a trace is open.
    pub(super) stash: Option<ViewStash>,
    pub(super) skipped: Vec<SkippedType>,
    pub(super) stale: Vec<SkippedType>,
    pub(super) retained: Retained,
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
        self.cancel_load();
        self.skipped.clear();
        self.stale.clear();
        self.scope = scope;
        self.pending = false;
        self.generation = self.generation.wrapping_add(1);
        self.settle_epoch = self.settle_epoch.wrapping_add(1);
    }

    /// Aborts the running load and frees its slot, so the next load can start at once.
    pub(super) fn cancel_load(&mut self) {
        if let Some(RunningLoad {
            task: Some(task), ..
        }) = self.load.take()
        {
            task.abort();
        }
    }

    pub(super) fn in_flight(&self) -> bool {
        self.load.is_some()
    }

    /// The text of the `:skipped` modal: every kind the last load did not list fresh, with
    /// its reason, in three groups.
    pub(super) fn skipped_report(&self) -> String {
        let section = |title: &str, kinds: Vec<&SkippedType>| -> String {
            if kinds.is_empty() {
                return String::new();
            }
            let mut kinds = kinds;
            kinds.sort_by_key(|kind| (kind.kind.to_lowercase(), kind.group.to_lowercase()));
            let mut text = format!("{title}\n");
            for kind in kinds {
                let label = if kind.group.is_empty() {
                    kind.kind.clone()
                } else {
                    format!("{}.{}", kind.kind, kind.group)
                };
                text.push_str(&format!("  {label}: {}\n", kind.reason.text()));
            }
            text.push('\n');
            text
        };
        let unreadable =
            |kind: &&SkippedType| kind.reason == crate::overview::SkipReason::NotReadable;
        let missing: Vec<&SkippedType> = self.skipped.iter().filter(|k| !unreadable(k)).collect();
        let forbidden: Vec<&SkippedType> = self.skipped.iter().filter(unreadable).collect();
        let stale: Vec<&SkippedType> = self.stale.iter().collect();
        let count = missing.len() + forbidden.len() + stale.len();
        if count == 0 {
            return "The last load listed every kind.\n".to_owned();
        }
        let mut text = format!(
            "{count} of {} left out of the last load.\n\n",
            crate::text::counted(self.listed, "kind")
        );
        text += &section("Skipped, nothing from an earlier load to show:", missing);
        text += &section("Stale, objects from an earlier load are shown:", stale);
        text += &section("Not readable, RBAC forbids listing them:", forbidden);
        text.trim_end().to_owned() + "\n"
    }

    /// The last load left something out for a reason that can heal, so rows may be missing
    /// that will come back. Kinds RBAC forbids do not count: they never come back.
    pub(super) fn is_partial(&self) -> bool {
        self.skipped
            .iter()
            .chain(&self.stale)
            .any(|kind| kind.reason.is_transient())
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
    pub(super) fn reset_for_new_cluster(&mut self) {
        self.cancel_load();
        let Self {
            generation,
            settle_epoch,
            load: _,
            pending,
            stash,
            skipped,
            stale,
            retained,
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
        *generation = generation.wrapping_add(1);
        *settle_epoch = settle_epoch.wrapping_add(1);
        *pending = false;
        *stash = None;
        skipped.clear();
        stale.clear();
        *retained = Retained::default();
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
            stale: Vec::new(),
            retained: Retained::default(),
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
        if self.connection.is_switching() {
            self.status = contexts::SWITCHING_STATUS.into();
            return UiAction::None;
        }
        let Some(node) = self.selected_node().filter(|node| node.is_composite()) else {
            self.status = if self
                .selected_node()
                .is_some_and(|node| node.role == NodeRole::Context)
            {
                OVERVIEW_CONTEXT_HINT
            } else {
                OVERVIEW_TRACE_HINT
            }
            .into();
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
        overview.cancel_load();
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
    pub(super) fn commit_context_switch(&mut self) -> bool {
        let Some(context) = self.connection.pending.take() else {
            return false;
        };
        if self.screen != Screen::Overview {
            self.status = text::sanitize(&format!(
                "Switch to {context} abandoned: it can only finish on the overview"
            ));
            return false;
        }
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
        true
    }

    /// The startup or a retried connect failed. On the overview the reason stays in the
    /// status line with the way out, and nothing is left loading.
    pub(super) fn apply_connect_failure(&mut self, error: &str) {
        if self.screen != Screen::Overview {
            return;
        }
        self.status = text::sanitize(&format!("Not connected: {error}. Press r to retry."));
        self.loading = false;
        if let Some(overview) = self.overview.as_mut() {
            overview.pending = false;
        }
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
            let failed_connect = self.kubernetes.is_none() && self.connection.initial_done;
            if !failed_connect {
                overview.pending = true;
                self.loading |= self.screen == Screen::Overview;
            }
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
                overview.stale = load.stale;
                overview.retained = load.retained;
                let partial = overview.is_partial();
                let previously_collapsed = self.collapsed.clone();
                apply_default_collapse(
                    &load.snapshot,
                    overview.expansion,
                    &mut overview.seen,
                    &mut self.collapsed,
                    partial,
                );
                self.apply_snapshot(load.snapshot);
                if partial {
                    self.collapsed.extend(previously_collapsed);
                }
                if was_failed {
                    self.status.clear();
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
/// After a clean load `seen` is exactly the identities in `snapshot`, which prunes rows that
/// are gone. After a `partial` load, rows missing only because a kind failed to list stay in
/// `seen`, so a row the user opened comes back as they left it. A row the user opened or
/// closed keeps that state, because it is already seen.
fn apply_default_collapse(
    snapshot: &Snapshot,
    level: Expansion,
    seen: &mut HashSet<Identity>,
    collapsed: &mut HashSet<Identity>,
    partial: bool,
) {
    let mut now = HashSet::with_capacity(snapshot.nodes.len());
    for node in snapshot.nodes.iter() {
        if level.collapses(node) && !seen.contains(&node.identity) {
            collapsed.insert(node.identity.clone());
        }
        now.insert(node.identity.clone());
    }
    if partial {
        seen.extend(now);
    } else {
        *seen = now;
    }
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
