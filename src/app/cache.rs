use std::sync::{Mutex, MutexGuard, PoisonError};

use std::collections::BTreeMap;

use super::render::{ColumnSet, TablePlan};
use super::upgrade::{UpgradeInfos, upgrade_infos};
use super::*;
use crate::config::ExtraColumnConfig;

/// Memoized whole-tree derivations, so a frame costs work proportional to the viewport.
/// Each entry holds the inputs it was built from and is reused only while all still match.
#[derive(Default)]
pub(super) struct FrameCache {
    visible: Mutex<Option<VisibleEntry>>,
    plan: Mutex<Option<PlanEntry>>,
    upgrades: Mutex<Option<UpgradeEntry>>,
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Every app input that changes the built `TablePlan` besides the snapshot,
/// the visible rows and the extra column config.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct PlanFlags {
    pub(super) available: usize,
    pub(super) package: bool,
    pub(super) short: bool,
    pub(super) ascii: bool,
    pub(super) columns: ColumnSet,
    pub(super) checkboxes: bool,
    pub(super) logical_name: bool,
    pub(super) external_name: bool,
    pub(super) management_policies: bool,
}

impl PlanFlags {
    pub(super) fn of(app: &App, snapshot: &Snapshot, area: Rect) -> Self {
        Self {
            available: area.width.saturating_sub(2) as usize,
            package: snapshot.nodes.first().is_some_and(|node| node.is_package)
                && app.column_set() == ColumnSet::Trace,
            short: app.config.ui.short,
            ascii: app.config.ui.ascii,
            columns: app.column_set(),
            checkboxes: !app.active_marks().is_empty(),
            logical_name: app.show_logical_name,
            external_name: app.show_external_name,
            management_policies: app.show_management_policies,
        }
    }
}

/// A built `TablePlan` with every input it depends on. The visible rows are keyed
/// by the shared `Arc` from `visible_shared`, which is replaced whenever they change.
struct PlanEntry {
    snapshot: Arc<Snapshot>,
    visible: Arc<Vec<usize>>,
    flags: PlanFlags,
    extra_columns: BTreeMap<String, Vec<ExtraColumnConfig>>,
    plan: Arc<TablePlan>,
}

impl FrameCache {
    pub(super) fn plan(
        &self,
        snapshot: &Arc<Snapshot>,
        visible: &Arc<Vec<usize>>,
        flags: PlanFlags,
        extra_columns: &BTreeMap<String, Vec<ExtraColumnConfig>>,
    ) -> Arc<TablePlan> {
        let mut slot = lock(&self.plan);
        if let Some(entry) = slot.as_ref()
            && Arc::ptr_eq(&entry.snapshot, snapshot)
            && Arc::ptr_eq(&entry.visible, visible)
            && entry.flags == flags
            && entry.extra_columns == *extra_columns
        {
            return Arc::clone(&entry.plan);
        }
        let plan = Arc::new(TablePlan::from_flags(
            snapshot,
            visible,
            &flags,
            extra_columns,
        ));
        *slot = Some(PlanEntry {
            snapshot: Arc::clone(snapshot),
            visible: Arc::clone(visible),
            flags,
            extra_columns: extra_columns.clone(),
            plan: Arc::clone(&plan),
        });
        plan
    }
}

struct VisibleEntry {
    snapshot: Arc<Snapshot>,
    collapsed: HashSet<Identity>,
    excluded: HashSet<ResourceKind>,
    filter: String,
    kind: Option<ResourceKind>,
    health: HealthFilter,
    upgradable: bool,
    /// Revision state the upgradable predicate was built from; `None` while the filter is off,
    /// so a revision refresh never recomputes an unaffected list.
    revisions: Option<upgrade::Stamp>,
    visible: Arc<Vec<usize>>,
}

impl VisibleEntry {
    fn matches(&self, app: &App, snapshot: &Arc<Snapshot>) -> bool {
        Arc::ptr_eq(&self.snapshot, snapshot)
            && self.health == app.health_filter
            && self.upgradable == app.upgradable_only
            && self.revisions == app.upgradable_stamp()
            && self.filter == app.filter
            && self.kind == app.kind_filter
            && self.collapsed == app.collapsed
            && self.excluded == app.excluded_kinds
    }
}

struct UpgradeEntry {
    snapshot: Arc<Snapshot>,
    stamp: upgrade::Stamp,
    infos: Arc<UpgradeInfos>,
}

impl App {
    /// Visible node indices in tree order, recomputed only when the snapshot or a
    /// filter, collapse or exclusion input changes.
    pub(super) fn visible_shared(&self) -> Arc<Vec<usize>> {
        let Some(snapshot) = &self.snapshot else {
            return Arc::default();
        };
        let mut slot = lock(&self.frame_cache.visible);
        if let Some(entry) = slot.as_ref()
            && entry.matches(self, snapshot)
        {
            return Arc::clone(&entry.visible);
        }
        let flags = self.upgradable_flags();
        let visible = Arc::new(snapshot.visible_indices(
            &self.collapsed,
            &self.excluded_kinds,
            (!self.filter.is_empty()).then_some(self.filter.as_str()),
            self.kind_filter.as_ref(),
            self.health_filter,
            flags.as_deref(),
        ));
        *slot = Some(VisibleEntry {
            snapshot: Arc::clone(snapshot),
            collapsed: self.collapsed.clone(),
            excluded: self.excluded_kinds.clone(),
            filter: self.filter.clone(),
            kind: self.kind_filter.clone(),
            health: self.health_filter,
            upgradable: self.upgradable_only,
            revisions: self.upgradable_stamp(),
            visible: Arc::clone(&visible),
        });
        visible
    }

    /// The revision stamp the visible list depends on, only while the upgradable filter is on.
    pub(super) fn upgradable_stamp(&self) -> Option<upgrade::Stamp> {
        self.upgradable_only.then(|| self.revisions.stamp())
    }

    /// Per-node "has an upgrade available" flags, only while the upgradable filter is on.
    fn upgradable_flags(&self) -> Option<Vec<bool>> {
        if !self.upgradable_only {
            return None;
        }
        Some(self.upgrade_infos().map_or_else(Vec::new, |infos| {
            infos
                .by_node
                .iter()
                .map(upgrade::UpgradeInfo::listed)
                .collect()
        }))
    }

    /// Upgrade projection of every node, recomputed only when the snapshot or the
    /// revision inventory changes.
    pub(super) fn upgrade_infos(&self) -> Option<Arc<UpgradeInfos>> {
        let snapshot = self.snapshot.as_ref()?;
        let mut slot = lock(&self.frame_cache.upgrades);
        if let Some(entry) = slot.as_ref()
            && Arc::ptr_eq(&entry.snapshot, snapshot)
            && entry.stamp == self.revisions.stamp()
        {
            return Some(Arc::clone(&entry.infos));
        }
        let infos = Arc::new(upgrade_infos(snapshot, &self.revisions));
        *slot = Some(UpgradeEntry {
            snapshot: Arc::clone(snapshot),
            stamp: self.revisions.stamp(),
            infos: Arc::clone(&infos),
        });
        Some(infos)
    }
}
