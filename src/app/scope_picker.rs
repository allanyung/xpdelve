use std::collections::BTreeSet;

use crate::overview::{GroupSummary, Scope, covers};

/// One row of the scope picker.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum ScopeRow {
    /// No limit.
    All,
    /// A discovered API group, by index into the group list.
    Group(usize),
    /// A selected entry that is not exactly a discovered group, such as an earlier manual one.
    Entry(String),
    /// The typed filter text offered as a new entry.
    Manual(String),
}

/// `N types · M XRs` for a group the load fetched, `N types` for the rest.
pub(super) fn group_counts(summary: &GroupSummary) -> String {
    let types = crate::text::counted(summary.types, "type");
    match summary.xrs {
        Some(xrs) => format!("{types} · {}", crate::text::counted(xrs, "XR")),
        None => types,
    }
}

/// What is checked in the picker. Every entry also covers its subgroups.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct ScopeSelection {
    pub(super) all: bool,
    pub(super) entries: BTreeSet<String>,
}

impl ScopeSelection {
    pub(super) fn from_scope(scope: &Scope) -> Self {
        Self {
            all: scope.is_unlimited(),
            entries: scope.groups.iter().cloned().collect(),
        }
    }

    fn covers(&self, group: &str) -> bool {
        !self.all && self.entries.iter().any(|entry| covers(entry, group))
    }

    pub(super) fn checked(&self, row: &ScopeRow, groups: &[GroupSummary]) -> bool {
        match row {
            ScopeRow::All => self.all,
            ScopeRow::Group(index) => self.covers(&groups[*index].group),
            ScopeRow::Entry(entry) | ScopeRow::Manual(entry) => {
                !self.all && self.entries.contains(entry)
            }
        }
    }

    /// Checking a group clears `All groups`, and checking `All groups` clears the rest.
    /// Unchecking a group that a broader entry covers splits that entry into the other
    /// discovered groups it covered.
    pub(super) fn toggle(&mut self, row: &ScopeRow, groups: &[GroupSummary]) {
        match row {
            ScopeRow::All => {
                self.all = true;
                self.entries.clear();
            }
            ScopeRow::Group(index) => {
                let group = groups[*index].group.clone();
                if self.covers(&group) {
                    let covering: Vec<String> = self
                        .entries
                        .iter()
                        .filter(|entry| covers(entry, &group))
                        .cloned()
                        .collect();
                    for entry in covering {
                        self.entries.remove(&entry);
                        for other in groups {
                            if other.group != group && covers(&entry, &other.group) {
                                self.entries.insert(other.group.clone());
                            }
                        }
                    }
                } else {
                    self.all = false;
                    self.entries.insert(group);
                }
            }
            ScopeRow::Entry(entry) | ScopeRow::Manual(entry) => {
                self.all = false;
                if !self.entries.remove(entry) {
                    self.entries.insert(entry.clone());
                }
            }
        }
    }

    /// Discovered groups the selection includes and the XR types in them.
    pub(super) fn preview(&self, groups: &[GroupSummary]) -> (usize, usize) {
        groups
            .iter()
            .filter(|summary| self.all || self.covers(&summary.group))
            .fold((0, 0), |(count, types), summary| {
                (count + 1, types + summary.types)
            })
    }

    /// The entries without those another entry already covers.
    pub(super) fn minimised(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|entry| {
                !self
                    .entries
                    .iter()
                    .any(|other| other != *entry && covers(other, entry))
            })
            .cloned()
            .collect()
    }

    /// The scope to apply. With nothing checked, the highlighted row alone.
    pub(super) fn applied(
        &self,
        highlighted: Option<&ScopeRow>,
        groups: &[GroupSummary],
    ) -> Result<Scope, crate::overview::ScopeError> {
        if self.all {
            return Ok(Scope::default());
        }
        let entries = if self.entries.is_empty() {
            match highlighted {
                Some(ScopeRow::Group(index)) => vec![groups[*index].group.clone()],
                Some(ScopeRow::Entry(entry) | ScopeRow::Manual(entry)) => vec![entry.clone()],
                Some(ScopeRow::All) | None => Vec::new(),
            }
        } else {
            self.minimised()
        };
        Scope::parse(&entries)
    }
}

/// The rows to show: `All groups`, the typed text as a new entry when it is a valid scope
/// entry that is not already a group, selected entries that are not discovered groups, then
/// the groups. The filter is a case-insensitive substring.
pub(super) fn rows(
    groups: &[GroupSummary],
    selection: &ScopeSelection,
    filter: &str,
) -> Vec<ScopeRow> {
    let needle = filter.trim().to_lowercase();
    let mut rows = vec![ScopeRow::All];
    let is_group = |text: &str| groups.iter().any(|summary| summary.group == text);
    if !needle.is_empty()
        && !is_group(&needle)
        && !selection.entries.contains(&needle)
        && Scope::parse(std::slice::from_ref(&needle)).is_ok_and(|scope| !scope.is_unlimited())
    {
        rows.push(ScopeRow::Manual(needle.clone()));
    }
    rows.extend(
        selection
            .entries
            .iter()
            .filter(|entry| !is_group(entry) && entry.contains(&needle))
            .map(|entry| ScopeRow::Entry(entry.clone())),
    );
    rows.extend(
        groups
            .iter()
            .enumerate()
            .filter(|(_, summary)| summary.group.contains(&needle))
            .map(|(index, _)| ScopeRow::Group(index)),
    );
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn groups() -> Vec<GroupSummary> {
        [
            ("allan.databricks.azure.dai.nn.nl", 3, 10),
            ("cpt.nn.nl", 2, 40),
            ("databricks.azure.nn.nl", 1, 2),
            ("pieter.databricks.azure.dai.nn.nl", 3, 12),
        ]
        .iter()
        .map(|(group, types, xrs)| GroupSummary {
            group: (*group).into(),
            types: *types,
            xrs: Some(*xrs),
        })
        .collect()
    }

    fn scope(entries: &[&str]) -> Scope {
        Scope::parse(&entries.iter().map(|e| (*e).to_owned()).collect::<Vec<_>>()).unwrap()
    }

    #[test]
    fn the_initial_selection_reflects_the_current_scope() {
        let all = ScopeSelection::from_scope(&Scope::default());
        assert!(all.checked(&ScopeRow::All, &groups()));
        assert!(!all.checked(&ScopeRow::Group(0), &groups()));

        let limited = ScopeSelection::from_scope(&scope(&["databricks.azure.dai.nn.nl"]));
        assert!(!limited.checked(&ScopeRow::All, &groups()));
        let checked: Vec<_> = (0..4)
            .filter(|index| limited.checked(&ScopeRow::Group(*index), &groups()))
            .collect();
        assert_eq!(checked, [0, 3], "subgroups of the entry are checked");
        assert_eq!(limited.preview(&groups()), (2, 6));
    }

    #[test]
    fn all_groups_and_groups_exclude_each_other() {
        let groups = groups();
        let mut selection = ScopeSelection::from_scope(&Scope::default());
        selection.toggle(&ScopeRow::Group(1), &groups);
        assert!(!selection.all && selection.checked(&ScopeRow::Group(1), &groups));
        selection.toggle(&ScopeRow::Group(0), &groups);
        assert_eq!(selection.preview(&groups), (2, 5));
        selection.toggle(&ScopeRow::All, &groups);
        assert!(selection.all && selection.entries.is_empty());
        assert_eq!(selection.preview(&groups), (4, 9));
        selection.toggle(&ScopeRow::Group(2), &groups);
        assert!(!selection.all);
        selection.toggle(&ScopeRow::Group(2), &groups);
        assert!(selection.entries.is_empty() && !selection.all);
    }

    #[test]
    fn unchecking_a_group_covered_by_a_broader_entry_keeps_the_others() {
        let groups = groups();
        let mut selection = ScopeSelection::from_scope(&scope(&["databricks.azure.dai.nn.nl"]));
        selection.toggle(&ScopeRow::Group(0), &groups);
        assert!(!selection.checked(&ScopeRow::Group(0), &groups));
        assert!(selection.checked(&ScopeRow::Group(3), &groups));
        assert_eq!(selection.minimised(), ["pieter.databricks.azure.dai.nn.nl"]);
    }

    #[test]
    fn rows_filter_and_offer_a_manual_entry_only_for_valid_new_text() {
        let groups = groups();
        let selection = ScopeSelection::from_scope(&Scope::default());
        assert_eq!(rows(&groups, &selection, "").len(), 5);
        let found = rows(&groups, &selection, "DATABRICKS");
        assert_eq!(
            found,
            [
                ScopeRow::All,
                ScopeRow::Manual("databricks".into()),
                ScopeRow::Group(0),
                ScopeRow::Group(2),
                ScopeRow::Group(3)
            ]
        );
        for no_manual in ["cpt.nn.nl", "a b", "*.x.io", "x/y", "*"] {
            assert!(
                !rows(&groups, &selection, no_manual)
                    .iter()
                    .any(|row| matches!(row, ScopeRow::Manual(_))),
                "{no_manual}"
            );
        }
        let with_entry = ScopeSelection::from_scope(&scope(&["custom.io"]));
        assert!(rows(&groups, &with_entry, "").contains(&ScopeRow::Entry("custom.io".into())));
        assert!(
            !rows(&groups, &with_entry, "pieter").contains(&ScopeRow::Entry("custom.io".into()))
        );
    }

    #[test]
    fn applying_minimises_covered_entries_and_falls_back_to_the_highlighted_row() {
        let groups = groups();
        let mut selection = ScopeSelection::default();
        for entry in [
            "databricks.azure.dai.nn.nl",
            "allan.databricks.azure.dai.nn.nl",
            "cpt.nn.nl",
        ] {
            selection.toggle(&ScopeRow::Manual(entry.into()), &groups);
        }
        let applied = selection.applied(None, &groups).unwrap();
        assert_eq!(applied.groups, ["cpt.nn.nl", "databricks.azure.dai.nn.nl"]);

        let empty = ScopeSelection::default();
        assert_eq!(
            empty
                .applied(Some(&ScopeRow::Group(1)), &groups)
                .unwrap()
                .groups,
            ["cpt.nn.nl"]
        );
        assert!(
            empty
                .applied(Some(&ScopeRow::All), &groups)
                .unwrap()
                .is_unlimited()
        );
        assert!(
            ScopeSelection::from_scope(&Scope::default())
                .applied(None, &groups)
                .unwrap()
                .is_unlimited()
        );
    }
}
