use super::runtime::ensure_trace_executable;
use super::*;
use crate::model::Health;
use crate::overview::{Scope, SkippedType};

pub(super) const OVERVIEW_ONLY: &str = "Only available in the overview";

pub(super) const UNKNOWN_CONTEXT: &str = "current context";

pub(super) const OVERVIEW_TRACE_HINT: &str = "Open the trace from an XR row";

pub(super) const OVERVIEW_UNAVAILABLE: &str =
    "Not available in the overview; press t on an XR to open the trace";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Screen {
    Overview,
    Trace,
}

/// The result of one overview load, built off the input path.
pub(super) struct OverviewLoad {
    pub(super) snapshot: Snapshot,
    pub(super) type_count: usize,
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

pub(super) struct OverviewSession {
    pub(super) generation: u64,
    /// Bumped by every action that schedules follow-up refreshes, so older ones go stale.
    pub(super) settle_epoch: u64,
    /// A load task is running. It stays set after the overview screen is left, until that task's
    /// result arrives, so two loads never overlap.
    pub(super) in_flight: bool,
    pub(super) pending: bool,
    /// The overview screen's view while a trace is open.
    pub(super) stash: Option<ViewStash>,
    pub(super) skipped: Vec<SkippedType>,
    pub(super) type_count: usize,
    pub(super) listed: usize,
    /// Distinct XRs in the cluster before the scope filtered them.
    pub(super) total: usize,
    pub(super) counts: OverviewCounts,
    pub(super) scope: Scope,
    /// Identities the user has already had the chance to expand or collapse. Nodes new to this
    /// set start collapsed when they are nested composites, so a refresh never undoes a
    /// choice and `]` stays expanded.
    pub(super) seen: HashSet<Identity>,
}

impl OverviewSession {
    pub(super) fn new(scope: Scope) -> Self {
        Self {
            generation: 0,
            settle_epoch: 0,
            in_flight: false,
            pending: false,
            stash: None,
            skipped: Vec::new(),
            type_count: 0,
            listed: 0,
            total: 0,
            counts: OverviewCounts::default(),
            scope,
            seen: HashSet::new(),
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

    pub(super) fn overview_auto_refresh_enabled(&self) -> bool {
        self.screen == Screen::Overview && !self.loading && !self.paused && !self.cli.no_watch
    }

    /// Claims the single overview load slot. `None` means nothing starts now: a load is
    /// already running, or Kubernetes is not connected yet; either way one run follows.
    pub(super) fn begin_overview_refresh(&mut self) -> Option<(u64, Arc<Kubernetes>)> {
        let kubernetes = self.kubernetes.clone();
        let overview = self.overview.as_mut()?;
        let Some(kubernetes) = kubernetes.filter(|_| !overview.in_flight) else {
            overview.pending = true;
            self.loading |= self.screen == Screen::Overview;
            return None;
        };
        overview.in_flight = true;
        overview.pending = false;
        overview.generation = overview.generation.wrapping_add(1);
        self.loading = true;
        Some((overview.generation, kubernetes))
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
                .is_some_and(|overview| overview.pending && !overview.in_flight)
    }

    pub(super) fn apply_overview(&mut self, generation: u64, result: Result<OverviewLoad, String>) {
        let Some(overview) = self.overview.as_mut() else {
            return;
        };
        overview.in_flight = false;
        if generation != overview.generation {
            return;
        }
        match result {
            Ok(load) => {
                let was_failed = self.trace_failed;
                overview.type_count = load.type_count;
                overview.listed = load.listed;
                overview.total = load.total;
                overview.counts = overview_counts(&load.snapshot);
                overview.skipped = load.skipped;
                let summary = skipped_summary(&overview.skipped, overview.listed);
                apply_default_collapse(&load.snapshot, &mut overview.seen, &mut self.collapsed);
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

/// Nested composites (depth 2 or more, with children) that were not in `seen` start
/// collapsed. Afterwards `seen` is exactly the identities in `snapshot`, which prunes
/// resources that are gone.
fn apply_default_collapse(
    snapshot: &Snapshot,
    seen: &mut HashSet<Identity>,
    collapsed: &mut HashSet<Identity>,
) {
    let mut now = HashSet::with_capacity(snapshot.nodes.len());
    for node in snapshot.nodes.iter() {
        if node.role != NodeRole::Resource {
            continue;
        }
        if node.depth >= 2 && node.child_count > 0 && !seen.contains(&node.identity) {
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
