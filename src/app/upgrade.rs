use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

use super::state::Change;
use super::*;
use crate::inspect::{spec_field, spec_name};
use crate::kubernetes::CompositionRevisionInfo;

#[derive(Clone, Debug, Default)]
pub(super) struct RevisionIndex {
    by_name: HashMap<String, CompositionRevisionInfo>,
    by_composition: HashMap<String, Vec<CompositionRevisionInfo>>,
}

impl RevisionIndex {
    pub(super) fn new(revisions: Vec<CompositionRevisionInfo>) -> Self {
        let mut index = Self::default();
        for revision in revisions {
            index
                .by_composition
                .entry(revision.composition.clone())
                .or_default()
                .push(revision.clone());
            index.by_name.insert(revision.name.clone(), revision);
        }
        index
    }
}

static NEXT_STAMP: AtomicU64 = AtomicU64::new(1);

/// Identifies one state of a `RevisionDiscovery`. Every new value and every mutation draws a
/// fresh stamp, so equal stamps mean equal contents.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Stamp(u64);

impl Stamp {
    fn next() -> Self {
        Self(NEXT_STAMP.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for Stamp {
    fn default() -> Self {
        Self::next()
    }
}

/// The session's CompositionRevision inventory. The last successful result is kept while a
/// refresh runs or after one fails, so re-entering the upgrade view is instant.
#[derive(Clone, Debug, Default)]
pub(super) struct RevisionDiscovery {
    index: Option<Arc<RevisionIndex>>,
    refreshing: bool,
    error: Option<String>,
    generation: u64,
    /// Resources being upgraded, with the revision they were pointed at. They show as
    /// upgrading from the moment the action starts until a trace reflects the change.
    pending: HashMap<Identity, String>,
    /// Resources a trace has shown on their new revision. They stay listed as upgraded until
    /// the upgrade view closes.
    done: HashSet<Identity>,
    stamp: Stamp,
}

impl RevisionDiscovery {
    pub(super) fn stamp(&self) -> Stamp {
        self.stamp
    }

    #[cfg(test)]
    pub(super) fn loaded(index: RevisionIndex) -> Self {
        Self {
            index: Some(Arc::new(index)),
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(super) fn loading() -> Self {
        Self {
            refreshing: true,
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub(super) fn failed() -> Self {
        Self {
            error: Some("discovery failed".into()),
            ..Self::default()
        }
    }

    /// Forgets the inventory of another cluster. The generation moves on so a discovery that
    /// is still running against the old cluster is ignored when it lands.
    pub(super) fn reset(&mut self) {
        let Self {
            index,
            refreshing,
            error,
            generation,
            pending,
            done,
            stamp,
        } = self;
        *index = None;
        *refreshing = false;
        *error = None;
        *generation += 1;
        pending.clear();
        done.clear();
        *stamp = Stamp::next();
    }

    pub(super) fn clear_done(&mut self) {
        if !self.done.is_empty() {
            self.done.clear();
            self.stamp = Stamp::next();
        }
    }

    pub(super) fn finish_pending(&mut self, identity: &Identity, gone: bool) {
        if self.pending.remove(identity).is_some() {
            if !gone {
                self.done.insert(identity.clone());
            }
            self.stamp = Stamp::next();
        }
    }

    pub(super) fn mark_pending(&mut self, identity: Identity, revision: String) {
        self.done.remove(&identity);
        self.pending.insert(identity, revision);
        self.stamp = Stamp::next();
    }

    pub(super) fn clear_pending(&mut self, identity: &Identity) {
        if self.pending.remove(identity).is_some() {
            self.stamp = Stamp::next();
        }
    }

    #[cfg(test)]
    pub(super) fn pending_contains(&self, identity: &Identity) -> bool {
        self.pending.contains_key(identity)
    }

    pub(super) fn is_refreshing(&self) -> bool {
        self.refreshing
    }

    pub(super) fn has_cache(&self) -> bool {
        self.index.is_some()
    }

    pub(super) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// Starts a refresh, keeping any cached index. Returns the generation its result
    /// must carry to be accepted.
    pub(super) fn begin_refresh(&mut self) -> u64 {
        self.refreshing = true;
        self.error = None;
        self.generation += 1;
        self.stamp = Stamp::next();
        self.generation
    }

    /// Applies a refresh result unless a newer refresh has superseded it.
    pub(super) fn finish(
        &mut self,
        generation: u64,
        result: Result<Vec<CompositionRevisionInfo>, String>,
    ) -> bool {
        if generation != self.generation {
            return false;
        }
        self.refreshing = false;
        self.stamp = Stamp::next();
        match result {
            Ok(revisions) => {
                self.index = Some(Arc::new(RevisionIndex::new(revisions)));
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
        true
    }
}

#[derive(Clone, Debug)]
pub(super) struct UpgradePlan {
    pub(super) target: Target,
    pub(super) composition: String,
    pub(super) from_name: String,
    pub(super) from_number: i64,
    pub(super) to_name: String,
    pub(super) to_number: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum UpgradeState {
    UpToDate,
    Available,
    Automatic,
    NotApplicable,
    NoRevision,
    UnknownRevision,
    Checking,
    Upgrading,
    Upgraded,
    Failed,
}

impl UpgradeState {
    pub(super) fn label(self, ascii: bool) -> &'static str {
        match (self, ascii) {
            (Self::UpToDate, _) => "Up to date",
            (Self::Available, true) => "Available ^",
            (Self::Available, false) => "Available ↑",
            (Self::Automatic, _) => "Automatic",
            (Self::NotApplicable, _) => "-",
            (Self::NoRevision, _) => "No revision",
            (Self::UnknownRevision, _) => "Unknown",
            (Self::Checking, true) => "Checking...",
            (Self::Checking, false) => "Checking…",
            (Self::Upgrading, true) => "Upgrading...",
            (Self::Upgrading, false) => "Upgrading…",
            (Self::Upgraded, true) => "Upgraded OK",
            (Self::Upgraded, false) => "Upgraded ✓",
            (Self::Failed, _) => "Unavailable",
        }
    }

    pub(super) fn style(self, theme: &Theme) -> Style {
        match self {
            Self::UpToDate | Self::Upgraded => theme.fg(theme.palette.green()),
            Self::Available => theme.fg(theme.palette.peach()),
            Self::Failed => theme.fg(theme.palette.red()),
            Self::Automatic | Self::NotApplicable | Self::NoRevision | Self::UnknownRevision => {
                theme.subtle()
            }
            Self::Checking | Self::Upgrading => theme.activity(),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct UpgradeInfo {
    pub(super) state: UpgradeState,
    pub(super) current: Option<i64>,
    pub(super) latest: Option<i64>,
    pub(super) plan: Option<UpgradePlan>,
}

impl UpgradeInfo {
    fn of(state: UpgradeState) -> Self {
        Self {
            state,
            current: None,
            latest: None,
            plan: None,
        }
    }

    /// Whether the upgradable filter lists the row: an upgrade is available, running or done.
    pub(super) fn listed(&self) -> bool {
        self.plan.is_some()
            || matches!(self.state, UpgradeState::Upgrading | UpgradeState::Upgraded)
    }
}

/// Pure projection of one resource against the discovered revisions. The only upgrade
/// offered is to the highest revision number of the Composition the resource already uses.
pub(super) fn upgrade_info(node: &ProjectedNode, discovery: &RevisionDiscovery) -> UpgradeInfo {
    let mut info = projected_upgrade_info(node, discovery);
    if discovery.pending.contains_key(&node.identity) {
        info.state = UpgradeState::Upgrading;
        info.plan = None;
    } else if discovery.done.contains(&node.identity) && info.plan.is_none() {
        info.state = UpgradeState::Upgraded;
    }
    info
}

fn projected_upgrade_info(node: &ProjectedNode, discovery: &RevisionDiscovery) -> UpgradeInfo {
    if node.role != NodeRole::Resource {
        return UpgradeInfo::of(UpgradeState::NotApplicable);
    }
    let object = node.object.as_ref();
    let Some(composition) = spec_name(object, "compositionRef") else {
        return UpgradeInfo::of(UpgradeState::NotApplicable);
    };
    let Some(index) = &discovery.index else {
        return UpgradeInfo::of(if discovery.error.is_some() {
            UpgradeState::Failed
        } else {
            UpgradeState::Checking
        });
    };
    if spec_field(object, "compositionUpdatePolicy").and_then(Value::as_str) != Some("Manual") {
        return UpgradeInfo::of(UpgradeState::Automatic);
    }
    let Some(current_name) = spec_name(object, "compositionRevisionRef") else {
        return UpgradeInfo::of(UpgradeState::NoRevision);
    };
    let Some(current) = index
        .by_name
        .get(current_name)
        .filter(|revision| revision.composition == composition)
    else {
        return UpgradeInfo::of(UpgradeState::UnknownRevision);
    };
    let Some(latest) = index
        .by_composition
        .get(composition)
        .into_iter()
        .flatten()
        .filter(|revision| {
            revision.composite_kind == node.identity.kind
                && revision.composite_group == node.identity.group
        })
        .max_by_key(|revision| revision.number)
    else {
        return UpgradeInfo::of(UpgradeState::NotApplicable);
    };
    let mut info = UpgradeInfo {
        state: UpgradeState::UpToDate,
        current: Some(current.number),
        latest: Some(latest.number),
        plan: None,
    };
    if latest.number > current.number {
        info.state = UpgradeState::Available;
        info.plan = node.target().map(|target| UpgradePlan {
            target,
            composition: composition.to_owned(),
            from_name: current.name.clone(),
            from_number: current.number,
            to_name: latest.name.clone(),
            to_number: latest.number,
        });
    }
    info
}

/// Upgrade projection of every snapshot node, indexed like `Snapshot::nodes`.
pub(super) struct UpgradeInfos {
    pub(super) by_node: Vec<UpgradeInfo>,
    pub(super) available: usize,
    pub(super) listed: usize,
    /// Upgradable descendants of each node, indexed like `by_node`.
    pub(super) below: Vec<usize>,
}

pub(super) fn upgrade_infos(snapshot: &Snapshot, discovery: &RevisionDiscovery) -> UpgradeInfos {
    let by_node: Vec<UpgradeInfo> = snapshot
        .nodes
        .iter()
        .map(|node| upgrade_info(node, discovery))
        .collect();
    let available = by_node.iter().filter(|info| info.plan.is_some()).count();
    let listed = by_node.iter().filter(|info| info.listed()).count();
    let mut below = vec![0; by_node.len()];
    for (index, node) in snapshot.nodes.iter().enumerate().rev() {
        if let Some(parent) = node.parent {
            below[parent] += below[index] + usize::from(by_node[index].plan.is_some());
        }
    }
    UpgradeInfos {
        by_node,
        available,
        listed,
        below,
    }
}

/// The UPGRADE cell of a collapsed row that hides `count` upgradable descendants. The
/// count tops out at `99+`.
pub(super) fn below_label(count: usize, ascii: bool) -> String {
    let count = if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    };
    format!("{count} {}", if ascii { "^" } else { "↑" })
}

impl App {
    pub(super) fn active_marks(&self) -> &HashMap<Identity, Option<String>> {
        if self.upgrade_view {
            &self.upgrade_marked
        } else {
            &self.marked
        }
    }

    pub(super) fn active_marks_mut(&mut self) -> &mut HashMap<Identity, Option<String>> {
        if self.upgrade_view {
            &mut self.upgrade_marked
        } else {
            &mut self.marked
        }
    }

    /// Marks the targets as upgrading so the view reflects it before any refresh.
    pub(super) fn begin_upgrades(&mut self, plans: &[UpgradePlan]) {
        for plan in plans {
            self.revisions
                .mark_pending(plan.target.identity.clone(), plan.to_name.clone());
        }
    }

    /// Moves a resource from upgrading to upgraded once a trace shows the new revision
    /// reference, or forgets it when the resource is gone.
    pub(super) fn prune_pending_upgrades(&mut self) {
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let finished: Vec<(Identity, bool)> = self
            .revisions
            .pending
            .iter()
            .filter_map(
                |(identity, target)| match snapshot.by_identity.get(identity) {
                    None => Some((identity.clone(), true)),
                    Some(index) => (spec_name(
                        snapshot.nodes[*index].object.as_ref(),
                        "compositionRevisionRef",
                    ) == Some(target.as_str()))
                    .then(|| (identity.clone(), false)),
                },
            )
            .collect();
        for (identity, gone) in &finished {
            self.revisions.finish_pending(identity, *gone);
        }
    }

    pub(super) fn upgrade_info_at(&self, index: usize) -> Option<UpgradeInfo> {
        self.upgrade_infos()?.by_node.get(index).cloned()
    }

    /// Why the table is empty while the upgradable filter is on, when the filter itself is
    /// the reason: revisions still loading, discovery failed, or nothing to upgrade.
    pub(super) fn upgradable_empty_message(&self) -> Option<&'static str> {
        if !self.upgradable_only {
            return None;
        }
        if !self.revisions.has_cache() {
            return Some(if self.revisions.error().is_some() {
                "Revision discovery failed"
            } else {
                "Checking Composition revisions..."
            });
        }
        (self.upgrade_infos().is_none_or(|infos| infos.listed == 0))
            .then_some("No resources with upgrades available")
    }

    pub(super) fn upgrade_available_count(&self) -> usize {
        self.upgrade_infos().map_or(0, |infos| infos.available)
    }

    pub(super) fn enter_upgrade_view(&mut self) -> UiAction {
        self.upgrade_view = true;
        self.upgradable_only = false;
        self.upgrade_marked.clear();
        self.revisions.clear_done();
        self.clear_tree_interaction();
        // Cached results stay visible while the refresh runs.
        self.status = if self.revisions.has_cache() {
            "Refreshing Composition revisions (showing cached results)...".into()
        } else {
            "Discovering Composition revisions...".into()
        };
        UiAction::DiscoverRevisions
    }

    pub(super) fn leave_upgrade_view(&mut self) {
        self.upgrade_view = false;
        self.upgradable_only = false;
        self.upgrade_marked.clear();
        self.revisions.clear_done();
        self.clear_tree_interaction();
        self.resource_horizontal_scroll = 0;
        self.set_selection(self.selection.visible_index);
    }

    pub(super) fn apply_revisions(
        &mut self,
        generation: u64,
        result: Result<Vec<CompositionRevisionInfo>, String>,
    ) {
        let error = result.as_ref().err().cloned();
        if !self.revisions.finish(generation, result) {
            return;
        }
        match error {
            None if self.upgrade_view => {
                self.status = format!(
                    "{} available",
                    crate::text::counted(self.upgrade_available_count(), "revision upgrade")
                );
            }
            None => {}
            Some(error) => {
                let cached = if self.revisions.has_cache() {
                    "; showing cached results"
                } else {
                    ""
                };
                self.status =
                    text::sanitize(&format!("Revision discovery failed{cached}: {error}"));
            }
        }
    }

    pub(super) fn mark_available_upgrades(&mut self) {
        let Some(snapshot) = self.snapshot.clone() else {
            return;
        };
        let Some(infos) = self.upgrade_infos() else {
            return;
        };
        let mut added = 0;
        for index in self.visible_shared().iter().copied() {
            let node = &snapshot.nodes[index];
            if infos.by_node[index].plan.is_some()
                && self
                    .active_marks_mut()
                    .insert(node.identity.clone(), node.uid.clone())
                    .is_none()
            {
                added += 1;
            }
        }
        self.status = format!(
            "Marked {added} visible {}",
            crate::text::plural(added, "upgrade")
        );
    }

    fn upgrade_plan_for(&self, target: &Target) -> Option<UpgradePlan> {
        let index = *self.snapshot.as_ref()?.by_identity.get(&target.identity)?;
        self.upgrade_info_at(index)?.plan
    }

    /// Context-menu mark/unmark of one resource.
    pub(super) fn mark_upgrade(&mut self, target: &Target, mark: bool) {
        if !mark {
            self.upgrade_marked.remove(&target.identity);
        } else if self.upgrade_plan_for(target).is_some() {
            self.upgrade_marked
                .insert(target.identity.clone(), target.expected_uid.clone());
        } else {
            self.status = "No revision upgrade available for this resource".into();
        }
    }

    /// Context-menu review of exactly the clicked resource, ignoring other marks.
    pub(super) fn review_upgrade_for(&mut self, target: &Target) {
        let indices = self
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.by_identity.get(&target.identity))
            .copied()
            .into_iter()
            .collect();
        self.review_upgrades(indices, "No revision upgrade available for this resource");
    }

    pub(super) fn request_upgrade_review(&mut self) {
        let indices = if self.active_marks().is_empty() {
            self.selected_index().into_iter().collect()
        } else {
            self.marked_nodes(self.active_marks())
                .map(|(index, _)| index)
                .collect()
        };
        self.review_upgrades(
            indices,
            "No revision upgrades available for the selected resources",
        );
    }

    fn review_upgrades(&mut self, indices: Vec<usize>, none_available: &str) {
        if !self.ensure_writable(Change::Upgrade) {
            return;
        }
        let selected = indices.len();
        let plans: Vec<_> = indices
            .into_iter()
            .filter_map(|index| self.upgrade_info_at(index)?.plan)
            .collect();
        if plans.is_empty() {
            self.status = none_available.into();
        } else {
            let skipped = selected - plans.len();
            self.modal = Some(Modal::UpgradeReview { plans, skipped });
        }
    }

    /// Handles keys with a different meaning in the upgrade view. `false` falls through to
    /// the ordinary navigation, filtering, and help keys.
    pub(super) fn handle_upgrade_key(&mut self, key: KeyEvent) -> bool {
        match (key.code, key.modifiers) {
            (KeyCode::Esc, _) => {
                if !self.upgrade_marked.is_empty() {
                    self.upgrade_marked.clear();
                } else if self.upgradable_only {
                    self.upgradable_only = false;
                    self.revisions.clear_done();
                    self.status = "Showing all resources".into();
                    self.reselect_after_filter();
                } else {
                    self.leave_upgrade_view();
                }
            }
            (KeyCode::Char(' '), KeyModifiers::NONE) => self.toggle_mark(),
            (KeyCode::Char('a'), KeyModifiers::NONE) => self.mark_available_upgrades(),
            (KeyCode::Enter, _) | (KeyCode::Char('u'), KeyModifiers::NONE) => {
                self.request_upgrade_review();
            }
            (KeyCode::Char('v'), KeyModifiers::NONE) => self.toggle_upgradable_only(),
            (KeyCode::Char('d' | 'x'), KeyModifiers::CONTROL)
            | (KeyCode::Char('p' | 'e' | 'f'), KeyModifiers::NONE) => {
                self.status = "Not available in the upgrade view; press Esc to go back".into();
            }
            _ => return false,
        }
        true
    }
}
