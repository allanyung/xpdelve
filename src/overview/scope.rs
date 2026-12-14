use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;

use serde_json::Value;

use super::*;

/// Why a list of scope entries was rejected.
#[derive(Clone, Debug, Eq, PartialEq, thiserror::Error)]
pub enum ScopeError {
    #[error("entry cannot be empty")]
    Empty,
    #[error("entry {0:?} cannot contain whitespace or '/'")]
    BadCharacter(String),
    #[error("\"*\" means no limit and cannot be combined with other entries")]
    StarWithOthers,
    #[error("entry {0:?} already matches subgroups; drop the \"*.\"")]
    RedundantStar(String),
    #[error("entry {0:?} uses a wildcard; use \"*\" alone for no limit")]
    Wildcard(String),
}

/// The API groups whose roots the overview shows. Empty means every group. Entries are
/// lowercase, and each also matches every subgroup of itself.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Scope {
    pub groups: Vec<String>,
}

impl Scope {
    /// Builds a scope from raw entries, the one place that validates them for the command
    /// line and the configuration alike. A single `*`, or a single empty entry such as
    /// `--scope=`, means no limit. Callers add where the entries came from.
    pub fn parse(entries: &[String]) -> Result<Self, ScopeError> {
        let trimmed: Vec<&str> = entries.iter().map(|entry| entry.trim()).collect();
        if matches!(trimmed.as_slice(), [] | [""] | ["*"]) {
            return Ok(Self::default());
        }
        let mut groups: Vec<String> = Vec::new();
        for entry in trimmed {
            if entry.is_empty() {
                return Err(ScopeError::Empty);
            }
            if entry.contains('/') || entry.chars().any(char::is_whitespace) {
                return Err(ScopeError::BadCharacter(entry.to_owned()));
            }
            if entry == "*" {
                return Err(ScopeError::StarWithOthers);
            }
            if entry.starts_with("*.") {
                return Err(ScopeError::RedundantStar(entry.to_owned()));
            }
            if entry.contains('*') {
                return Err(ScopeError::Wildcard(entry.to_owned()));
            }
            let entry = entry.to_lowercase();
            if !groups.contains(&entry) {
                groups.push(entry);
            }
        }
        Ok(Self { groups })
    }

    pub fn is_unlimited(&self) -> bool {
        self.groups.is_empty()
    }

    /// An entry matches the group itself and any group that ends in `.` and the entry.
    pub fn includes(&self, group: &str) -> bool {
        self.groups.is_empty() || self.groups.iter().any(|entry| covers(entry, group))
    }
}

/// Whether the lowercase scope `entry` covers `group`: the group itself, or a subgroup on a
/// dot boundary. Case-insensitive in `group`.
pub fn covers(entry: &str, group: &str) -> bool {
    let group = group.to_lowercase();
    group == entry
        || group
            .strip_suffix(entry)
            .is_some_and(|rest| rest.ends_with('.'))
}

/// One API group that has composite resource types, whatever the current scope.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GroupSummary {
    pub group: String,
    /// XR types in the group.
    pub types: usize,
    /// XR objects of those types. Only known when the load fetched every type of the group,
    /// so a group outside the scope has none.
    pub xrs: Option<usize>,
}

/// Every XR group on the cluster with its type count, sorted by group name. Types come from
/// discovery for every group, but XR objects exist only for the types in `listed` (listed
/// fresh or restored from earlier objects), so a group gets an XR count only when every one of
/// its types is in it.
pub fn group_summaries(
    types: &[XrType],
    listed: &BTreeSet<(String, String)>,
    xrs: &[Value],
) -> Vec<GroupSummary> {
    let mut groups: BTreeMap<String, (GroupSummary, bool)> = BTreeMap::new();
    for ty in types {
        let (summary, complete) = groups.entry(ty.group.clone()).or_insert_with(|| {
            (
                GroupSummary {
                    group: ty.group.clone(),
                    types: 0,
                    xrs: None,
                },
                true,
            )
        });
        summary.types += 1;
        *complete &= listed.contains(&(ty.group.clone(), ty.kind.clone()));
    }
    for (summary, complete) in groups.values_mut() {
        summary.xrs = complete.then_some(0);
    }
    for object in xrs {
        let group = object
            .get("apiVersion")
            .and_then(Value::as_str)
            .map_or("", api_group);
        if let Some(count) = groups
            .get_mut(group)
            .and_then(|(summary, _)| summary.xrs.as_mut())
        {
            *count += 1;
        }
    }
    groups.into_values().map(|(summary, _)| summary).collect()
}

/// The most rounds of XR listing one load runs: the scope's types first, then the nested XR
/// types they reference, and so on.
pub const SCOPE_CLOSURE_MAX_ROUNDS: usize = 8;

/// The XR types that `xrs` reference through `spec.crossplane.resourceRefs` and that are not
/// in `fetched` yet, in the order of `all`.
pub fn closure_step(
    xrs: &[Value],
    all: &[XrType],
    fetched: &BTreeSet<(String, String)>,
) -> Vec<XrType> {
    let mut referenced: BTreeSet<(&str, &str)> = BTreeSet::new();
    for xr in xrs {
        for reference in xr
            .pointer("/spec/crossplane/resourceRefs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let (Some(api_version), Some(kind)) = (
                reference.get("apiVersion").and_then(Value::as_str),
                reference.get("kind").and_then(Value::as_str),
            ) {
                referenced.insert((api_group(api_version), kind));
            }
        }
    }
    all.iter()
        .filter(|ty| {
            referenced.contains(&(ty.group.as_str(), ty.kind.as_str()))
                && !fetched.contains(&(ty.group.clone(), ty.kind.clone()))
        })
        .cloned()
        .collect()
}

/// What the scoped XR listing fetched.
#[derive(Clone, Debug, Default)]
pub struct ScopedFetch {
    pub fetch: OverviewFetch,
    /// Every XR type that was asked for, as (group, kind).
    pub attempted: BTreeSet<(String, String)>,
}

/// The attempted types that listed, or are about to be restored from earlier objects:
/// everything attempted except the kinds still in `skipped`. Only these may give a group an
/// XR count.
pub fn listed_types(
    attempted: &BTreeSet<(String, String)>,
    skipped: &[SkippedType],
) -> BTreeSet<(String, String)> {
    let failed: BTreeSet<(&str, &str)> = skipped
        .iter()
        .map(|entry| (entry.group.as_str(), entry.kind.as_str()))
        .collect();
    attempted
        .iter()
        .filter(|(group, kind)| !failed.contains(&(group.as_str(), kind.as_str())))
        .cloned()
        .collect()
}

/// Lists the XR types the scope covers, then repeatedly the XR types that the fetched XRs
/// reference and that are not fetched yet, up to [`SCOPE_CLOSURE_MAX_ROUNDS`] rounds. The
/// unlimited scope covers every type, so it is one round. A deadline in the first round (the
/// in-scope types) sets `deadline_hit`, which fails the load. A deadline in a later round, or
/// types still pending after the last round, keeps everything fetched so far and skips each
/// unfinished type as [`SkipReason::ClosureTruncated`], so the load succeeds with a partial marker.
pub async fn fetch_scoped_xrs<F, Fut>(all: &[XrType], scope: &Scope, mut list: F) -> ScopedFetch
where
    F: FnMut(Vec<XrType>) -> Fut,
    Fut: Future<Output = OverviewFetch>,
{
    let mut result = ScopedFetch::default();
    let mut next: Vec<XrType> = all
        .iter()
        .filter(|ty| scope.includes(&ty.group))
        .cloned()
        .collect();
    let truncated = |ty: &XrType| SkippedType {
        kind: ty.kind.clone(),
        group: ty.group.clone(),
        reason: SkipReason::ClosureTruncated,
    };
    for round in 0..SCOPE_CLOSURE_MAX_ROUNDS {
        if next.is_empty() {
            return result;
        }
        result
            .attempted
            .extend(next.iter().map(|ty| (ty.group.clone(), ty.kind.clone())));
        let fetch = list(std::mem::take(&mut next)).await;
        let fresh_from = result.fetch.objects.len();
        result.fetch.objects.extend(fetch.objects);
        if fetch.deadline_hit {
            if round == 0 {
                result.fetch.skipped.extend(fetch.skipped);
                result.fetch.deadline_hit = true;
                return result;
            }
            for mut skipped in fetch.skipped {
                if skipped.reason == SkipReason::DeadlineReached {
                    skipped.reason = SkipReason::ClosureTruncated;
                }
                result.fetch.skipped.push(skipped);
            }
            let pending = closure_step(&result.fetch.objects[fresh_from..], all, &result.attempted);
            result.fetch.skipped.extend(pending.iter().map(truncated));
            return result;
        }
        result.fetch.skipped.extend(fetch.skipped);
        next = closure_step(&result.fetch.objects[fresh_from..], all, &result.attempted);
        if round + 1 == SCOPE_CLOSURE_MAX_ROUNDS {
            result.fetch.skipped.extend(next.iter().map(truncated));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::overview::test_helpers::*;

    #[test]
    fn every_scope_entry_matches_itself_and_its_subgroups_on_a_dot_boundary() {
        assert!(Scope::default().includes("anything.io"));
        let one = scope(&["databricks.azure.dai.nn.nl"]);
        for (group, expected) in [
            ("databricks.azure.dai.nn.nl", true),
            ("allan.databricks.azure.dai.nn.nl", true),
            ("x.y.databricks.azure.dai.nn.nl", true),
            ("notdatabricks.azure.dai.nn.nl", false),
            ("azure.dai.nn.nl", false),
            ("DATABRICKS.Azure.dai.nn.nl", true),
            ("databricks.azure.dai.nn.nl.evil", false),
        ] {
            assert_eq!(one.includes(group), expected, "{group}");
        }
        let several = scope(&["a.io", "B.example.org"]);
        assert!(several.includes("x.a.io") && several.includes("b.example.org"));
        assert!(several.includes("deep.b.example.org") && !several.includes("c.example.org"));
        assert_eq!(
            several.groups,
            ["a.io", "b.example.org"],
            "entries are lowercased"
        );
    }

    #[test]
    fn parse_accepts_no_limit_and_rejects_bad_entries() {
        let parse = |entries: &[&str]| {
            Scope::parse(&entries.iter().map(|e| (*e).to_owned()).collect::<Vec<_>>())
        };
        for unlimited in [vec![], vec!["*"], vec![""], vec![" * "]] {
            assert!(parse(&unlimited).unwrap().is_unlimited(), "{unlimited:?}");
        }
        assert_eq!(
            parse(&["a.io", "a.io", " b.io "]).unwrap().groups,
            ["a.io", "b.io"]
        );
        let message = |entries: &[&str]| parse(entries).unwrap_err().to_string();
        assert_eq!(
            message(&["*.x.io"]),
            "entry \"*.x.io\" already matches subgroups; drop the \"*.\""
        );
        assert_eq!(
            message(&["a*"]),
            "entry \"a*\" uses a wildcard; use \"*\" alone for no limit"
        );
        assert!(message(&["*io"]).contains("uses a wildcard"));
        assert_eq!(
            message(&["*", "a.io"]),
            "\"*\" means no limit and cannot be combined with other entries"
        );
        assert_eq!(message(&["a.io", ""]), "entry cannot be empty");
        assert_eq!(
            message(&["a b"]),
            "entry \"a b\" cannot contain whitespace or '/'"
        );
        assert!(message(&["a/b"]).contains("whitespace or '/'"));
        assert!(
            !message(&["*.x.io"]).contains("scope"),
            "the message does not repeat the word"
        );
    }

    #[test]
    fn scope_drops_roots_but_keeps_nested_groups() {
        let forest = build(
            vec![
                xr(
                    "keep.io",
                    "Root",
                    None,
                    "k",
                    &[reference("other.io", "Nested", None, "n")],
                ),
                xr("other.io", "Nested", None, "n", &[]),
                xr(
                    "drop.io",
                    "Root",
                    None,
                    "d",
                    &[reference("drop.io", "Nested", None, "dn")],
                ),
                xr("drop.io", "Nested", None, "dn", &[]),
            ],
            &scope(&["keep.io"]),
        );
        assert_eq!(forest.total, 4);
        assert_eq!(names(&forest.roots), ["k"]);
        assert_eq!(names(&forest.roots[0].children), ["n"]);
    }

    #[test]
    fn managed_refs_resolve_namespaced_and_cluster_scoped_kinds_without_inventing_a_namespace() {
        let forest = build_forest(
            vec![xr(
                "a.io",
                "Root",
                Some("ns"),
                "r",
                &[
                    reference("mr.io", "Namespaced", None, "same"),
                    reference("mr.io", "Cluster", None, "global"),
                    reference("mr.io", "Namespaced", Some("elsewhere"), "away"),
                ],
            )],
            vec![
                mr("mr.io", "Namespaced", Some("ns"), "same"),
                mr("mr.io", "Namespaced", Some("other"), "same"),
                mr("mr.io", "Cluster", None, "global"),
                mr("mr.io", "Namespaced", Some("elsewhere"), "away"),
            ],
            &Scope::default(),
        );
        let children = &forest.roots[0].children;
        assert_eq!(names(children), ["same", "global", "away"]);
        assert_eq!(children[0].object["metadata"]["namespace"], "ns");
        assert!(children[1].object["metadata"].get("namespace").is_none());
        assert_eq!(children[2].object["metadata"]["namespace"], "elsewhere");
        assert_eq!(forest.managed, 3);
    }

    #[test]
    fn scope_filters_roots_but_keeps_their_managed_children_counted() {
        let forest = build_forest(
            vec![
                xr(
                    "keep.io",
                    "Root",
                    None,
                    "k",
                    &[reference("mr.io", "Bucket", None, "kb")],
                ),
                xr(
                    "drop.io",
                    "Root",
                    None,
                    "d",
                    &[reference("mr.io", "Bucket", None, "db")],
                ),
            ],
            vec![
                mr("mr.io", "Bucket", None, "kb"),
                mr("mr.io", "Bucket", None, "db"),
            ],
            &scope(&["keep.io"]),
        );
        assert_eq!((forest.total, forest.managed), (2, 2));
        assert_eq!(names(&forest.roots), ["k"]);
        assert_eq!(names(&forest.roots[0].children), ["kb"]);
    }

    fn fetched_set(types: &[&XrType]) -> BTreeSet<(String, String)> {
        types
            .iter()
            .map(|ty| (ty.group.clone(), ty.kind.clone()))
            .collect()
    }

    #[test]
    fn a_group_with_a_type_that_failed_shows_types_only() {
        let (one, uno) = (xr_type("a.io", "One"), xr_type("a.io", "Uno"));
        let types = [one.clone(), uno.clone()];
        let attempted = fetched_set(&[&one, &uno]);
        let xrs = vec![xr("a.io", "One", None, "x", &[])];
        let failed = vec![SkippedType {
            kind: "Uno".into(),
            group: "a.io".into(),
            reason: SkipReason::TimedOut,
        }];
        let listed = listed_types(&attempted, &failed);
        assert_eq!(listed, fetched_set(&[&one]));
        let summaries = group_summaries(&types, &listed, &xrs);
        assert_eq!((summaries[0].types, summaries[0].xrs), (2, None));

        let restored = listed_types(&attempted, &[]);
        let summaries = group_summaries(&types, &restored, &xrs);
        assert_eq!((summaries[0].types, summaries[0].xrs), (2, Some(1)));
    }

    #[test]
    fn group_summaries_count_types_for_every_group_and_xrs_only_for_fetched_ones() {
        let (two, one, uno) = (
            xr_type("b.io", "Two"),
            xr_type("a.io", "One"),
            xr_type("a.io", "Uno"),
        );
        let types = [two.clone(), one.clone(), uno.clone()];
        let xrs = vec![
            xr("a.io", "One", None, "x", &[]),
            xr("a.io", "Uno", None, "y", &[]),
            xr("b.io", "Two", Some("ns"), "z", &[]),
            xr("other.io", "Unknown", None, "w", &[]),
        ];
        let got = |fetched: &BTreeSet<(String, String)>| -> Vec<(String, usize, Option<usize>)> {
            group_summaries(&types, fetched, &xrs)
                .into_iter()
                .map(|s| (s.group, s.types, s.xrs))
                .collect()
        };
        assert_eq!(
            got(&fetched_set(&[&one, &uno, &two])),
            [("a.io".into(), 2, Some(2)), ("b.io".into(), 1, Some(1))]
        );
        assert_eq!(
            got(&fetched_set(&[&one, &uno])),
            [("a.io".into(), 2, Some(2)), ("b.io".into(), 1, None)],
            "an unfetched group still has its type count"
        );
        assert_eq!(
            got(&fetched_set(&[&one, &two])),
            [("a.io".into(), 2, None), ("b.io".into(), 1, Some(1))],
            "a half-fetched group has no honest XR count"
        );
        assert!(group_summaries(&[], &BTreeSet::new(), &xrs).is_empty());
    }

    fn nested(group: &str, kind: &str, name: &str, children: &[(&str, &str)]) -> Value {
        let refs: Vec<Value> = children
            .iter()
            .map(|(g, k)| reference(g, k, None, "child"))
            .collect();
        xr(group, kind, None, name, &refs)
    }

    /// Lists from a table of objects per kind and records each round's kinds.
    async fn closure(
        all: &[XrType],
        scope: &Scope,
        objects: &[(&str, Vec<Value>)],
    ) -> (ScopedFetch, Vec<Vec<String>>) {
        let rounds = std::cell::RefCell::new(Vec::new());
        let scoped = fetch_scoped_xrs(all, scope, |types| {
            rounds
                .borrow_mut()
                .push(types.iter().map(|ty| ty.kind.clone()).collect::<Vec<_>>());
            let found: Vec<Value> = types
                .iter()
                .flat_map(|ty| {
                    objects
                        .iter()
                        .filter(|(kind, _)| *kind == ty.kind)
                        .flat_map(|(_, objects)| objects.clone())
                })
                .collect();
            async move {
                OverviewFetch {
                    objects: found,
                    ..OverviewFetch::default()
                }
            }
        })
        .await;
        (scoped, rounds.into_inner())
    }

    fn scope_of(entries: &[&str]) -> Scope {
        Scope::parse(&entries.iter().map(|e| (*e).to_owned()).collect::<Vec<_>>()).unwrap()
    }

    #[tokio::test]
    async fn the_unlimited_scope_lists_every_type_in_one_round() {
        let all = [xr_type("a.io", "A"), xr_type("b.io", "B")];
        let objects = [
            ("A", vec![nested("a.io", "A", "a", &[("b.io", "B")])]),
            ("B", vec![]),
        ];
        let (scoped, rounds) = closure(&all, &Scope::default(), &objects).await;
        assert_eq!(rounds, [["A", "B"]]);
        assert_eq!(scoped.attempted.len(), 2);
        assert_eq!(scoped.fetch.objects.len(), 1);
    }

    #[tokio::test]
    async fn a_scope_fetches_only_its_groups_and_the_nested_types_they_reference() {
        let all = [
            xr_type("in.io", "Top"),
            xr_type("out.io", "Mid"),
            xr_type("deep.io", "Leaf"),
            xr_type("far.io", "Unrelated"),
        ];
        let objects = [
            (
                "Top",
                vec![nested("in.io", "Top", "top", &[("out.io", "Mid")])],
            ),
            (
                "Mid",
                vec![nested("out.io", "Mid", "mid", &[("deep.io", "Leaf")])],
            ),
            ("Leaf", vec![nested("deep.io", "Leaf", "leaf", &[])]),
            ("Unrelated", vec![nested("far.io", "Unrelated", "u", &[])]),
        ];
        let (scoped, rounds) = closure(&all, &scope_of(&["in.io"]), &objects).await;
        assert_eq!(rounds, [vec!["Top"], vec!["Mid"], vec!["Leaf"]]);
        let names: Vec<_> = scoped
            .fetch
            .objects
            .iter()
            .filter_map(|o| o.pointer("/metadata/name").and_then(Value::as_str))
            .collect();
        assert_eq!(names, ["top", "mid", "leaf"]);
        assert!(
            !scoped
                .attempted
                .contains(&("far.io".into(), "Unrelated".into()))
        );
        assert!(scoped.fetch.skipped.is_empty());
    }

    #[tokio::test]
    async fn a_cycle_between_types_ends_and_each_type_is_fetched_once() {
        let all = [xr_type("a.io", "A"), xr_type("b.io", "B")];
        let objects = [
            ("A", vec![nested("a.io", "A", "a", &[("b.io", "B")])]),
            ("B", vec![nested("b.io", "B", "b", &[("a.io", "A")])]),
        ];
        let (scoped, rounds) = closure(&all, &scope_of(&["a.io"]), &objects).await;
        assert_eq!(rounds, [vec!["A"], vec!["B"]]);
        assert_eq!(scoped.attempted.len(), 2);
        assert!(scoped.fetch.skipped.is_empty());
    }

    #[tokio::test]
    async fn the_closure_stops_at_the_round_cap_and_says_so() {
        let count = SCOPE_CLOSURE_MAX_ROUNDS + 4;
        let group = |index: usize| {
            if index == 0 {
                "a.io".to_owned()
            } else {
                format!("g{index}.io")
            }
        };
        let kind = |index: usize| format!("K{index}");
        let all: Vec<XrType> = (0..count)
            .map(|index| xr_type(&group(index), &kind(index)))
            .collect();
        let owned: Vec<(String, Vec<Value>)> = (0..count)
            .map(|index| {
                let next = (index + 1 < count).then(|| (group(index + 1), kind(index + 1)));
                let children: Vec<(&str, &str)> =
                    next.iter().map(|(g, k)| (g.as_str(), k.as_str())).collect();
                (
                    kind(index),
                    vec![nested(&group(index), &kind(index), "n", &children)],
                )
            })
            .collect();
        let objects: Vec<(&str, Vec<Value>)> = owned
            .iter()
            .map(|(kind, objects)| (kind.as_str(), objects.clone()))
            .collect();
        let (scoped, rounds) = closure(&all, &scope_of(&["a.io"]), &objects).await;
        assert_eq!(rounds.len(), SCOPE_CLOSURE_MAX_ROUNDS);
        assert_eq!(scoped.attempted.len(), SCOPE_CLOSURE_MAX_ROUNDS);
        let pending: Vec<_> = scoped
            .fetch
            .skipped
            .iter()
            .map(|s| (s.kind.as_str(), s.reason.clone()))
            .collect();
        assert_eq!(
            pending,
            [(
                kind(SCOPE_CLOSURE_MAX_ROUNDS).as_str(),
                SkipReason::ClosureTruncated
            )],
            "the next unfetched type is skipped by name"
        );

        let (scoped, rounds) = closure(&all, &scope_of(&["none.example"]), &objects).await;
        assert!(rounds.is_empty() && scoped.attempted.is_empty());
        let (scoped, rounds) = closure(&all, &Scope::default(), &objects).await;
        assert_eq!(rounds.len(), 1, "unlimited never needs the closure");
        assert!(scoped.fetch.skipped.is_empty());
    }

    #[tokio::test]
    async fn a_deadline_in_a_later_round_keeps_the_earlier_rounds_and_skips_the_unfinished_types() {
        let all = [
            xr_type("a.io", "A"),
            xr_type("b.io", "B"),
            xr_type("c.io", "C"),
        ];
        let calls = std::cell::Cell::new(0);
        let scoped = fetch_scoped_xrs(&all, &scope_of(&["a.io"]), |types| {
            calls.set(calls.get() + 1);
            let round = calls.get();
            async move {
                if round == 1 {
                    OverviewFetch {
                        objects: vec![nested("a.io", "A", "a", &[("b.io", "B")])],
                        ..OverviewFetch::default()
                    }
                } else {
                    OverviewFetch {
                        objects: vec![nested("b.io", "B", "b", &[("c.io", "C")])],
                        skipped: vec![SkippedType {
                            kind: types[0].kind.clone(),
                            group: types[0].group.clone(),
                            reason: SkipReason::DeadlineReached,
                        }],
                        deadline_hit: true,
                    }
                }
            }
        })
        .await;
        assert!(!scoped.fetch.deadline_hit, "the load still succeeds");
        assert_eq!(
            scoped.fetch.objects.len(),
            2,
            "round one and the partial round two stay"
        );
        let skipped: Vec<_> = scoped
            .fetch
            .skipped
            .iter()
            .map(|s| (s.kind.as_str(), s.reason.clone()))
            .collect();
        assert_eq!(
            skipped,
            [
                ("B", SkipReason::ClosureTruncated),
                ("C", SkipReason::ClosureTruncated)
            ]
        );
        assert_eq!(calls.get(), 2);
    }

    #[tokio::test]
    async fn a_deadline_in_the_first_round_still_fails_the_load() {
        let all = [xr_type("a.io", "A"), xr_type("b.io", "B")];
        let scoped = fetch_scoped_xrs(&all, &scope_of(&["a.io"]), |types| async move {
            OverviewFetch {
                objects: vec![nested("a.io", "A", "a", &[("b.io", "B")])],
                skipped: vec![SkippedType {
                    kind: types[0].kind.clone(),
                    group: types[0].group.clone(),
                    reason: SkipReason::DeadlineReached,
                }],
                deadline_hit: true,
            }
        })
        .await;
        assert!(scoped.fetch.deadline_hit);
        assert_eq!(
            xr_fetch_or_timeout(scoped.fetch).unwrap_err(),
            "overview load timed out"
        );
        assert_eq!(
            scoped.attempted.len(),
            1,
            "no further round after the deadline"
        );
    }

    #[test]
    fn type_selection_by_scope_uses_the_group_and_its_subgroups() {
        let all = [
            xr_type("db.nn.nl", "A"),
            xr_type("x.db.nn.nl", "B"),
            xr_type("other.io", "C"),
        ];
        let scope = scope_of(&["db.nn.nl"]);
        let chosen: Vec<_> = all
            .iter()
            .filter(|ty| scope.includes(&ty.group))
            .map(|ty| ty.kind.as_str())
            .collect();
        assert_eq!(chosen, ["A", "B"]);
    }

    #[test]
    fn aggregated_discovery_feeds_type_selection_with_preferred_version() {
        let types = select_xr_types(parse_aggregated_discovery(&discovery_fixture()));
        assert_eq!(types.len(), 1);
        assert_eq!(types[0].version, "v1");
    }
}
