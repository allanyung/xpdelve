use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XrType {
    pub group: String,
    pub version: String,
    pub kind: String,
    pub plural: String,
    pub namespaced: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveredResource {
    pub group: String,
    pub version: String,
    pub kind: String,
    pub plural: String,
    pub namespaced: bool,
    pub categories: Vec<String>,
}

/// Picks the composite resource types out of API discovery output.
pub fn select_xr_types(resources: impl IntoIterator<Item = DiscoveredResource>) -> Vec<XrType> {
    let mut selected = BTreeMap::new();
    for resource in resources {
        if resource.group.is_empty()
            || resource.plural.contains('/')
            || !resource.categories.iter().any(|name| name == "composite")
        {
            continue;
        }
        selected
            .entry((resource.group.clone(), resource.kind.clone()))
            .or_insert(XrType {
                group: resource.group,
                version: resource.version,
                kind: resource.kind,
                plural: resource.plural,
                namespaced: resource.namespaced,
            });
    }
    selected.into_values().collect()
}

/// A kind the cluster serves, with what listing it needs. Managed resource kinds use the
/// same shape as composite types.
pub type ManagedKind = XrType;

/// Every resource type the cluster serves, core group included, from the same discovery
/// responses that find the composite types. The first version listed for a kind is its
/// preferred one.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Catalog {
    kinds: BTreeMap<(String, String), ManagedKind>,
    /// `/api` discovery failed, so a core kind missing here is unknown, not unserved.
    core_failed: bool,
}

impl Catalog {
    pub fn from_resources(resources: &[DiscoveredResource]) -> Self {
        let mut kinds = BTreeMap::new();
        for resource in resources {
            if resource.plural.contains('/') {
                continue;
            }
            kinds
                .entry((resource.group.clone(), resource.kind.clone()))
                .or_insert_with(|| ManagedKind {
                    group: resource.group.clone(),
                    version: resource.version.clone(),
                    kind: resource.kind.clone(),
                    plural: resource.plural.clone(),
                    namespaced: resource.namespaced,
                });
        }
        Self {
            kinds,
            core_failed: false,
        }
    }

    /// Marks that core group discovery failed.
    pub fn with_core_failed(mut self) -> Self {
        self.core_failed = true;
        self
    }

    pub fn core_failed(&self) -> bool {
        self.core_failed
    }

    pub fn get(&self, group: &str, kind: &str) -> Option<&ManagedKind> {
        self.kinds.get(&(group.to_owned(), kind.to_owned()))
    }

    pub fn len(&self) -> usize {
        self.kinds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }
}

/// The result of one aggregated discovery request.
#[derive(Clone, Debug, Default)]
pub struct OverviewDiscovery {
    pub xr_types: Vec<XrType>,
    pub catalog: Catalog,
}

impl OverviewDiscovery {
    pub fn from_resources(resources: Vec<DiscoveredResource>) -> Self {
        let catalog = Catalog::from_resources(&resources);
        Self {
            xr_types: select_xr_types(resources),
            catalog,
        }
    }

    /// Records that `/api` discovery failed, so core kinds are skipped as unknown rather
    /// than reported as unserved.
    pub fn with_core_failed(mut self) -> Self {
        self.catalog = self.catalog.with_core_failed();
        self
    }
}

/// Kinds that composites reference but that are not managed resources: usages only record
/// that one resource depends on another.
pub(super) const EXCLUDED_MANAGED_KINDS: [&str; 2] = ["Usage", "ClusterUsage"];

pub(super) fn api_group(api_version: &str) -> &str {
    api_version.split_once('/').map_or("", |(group, _)| group)
}

/// The distinct kinds referenced from the composites' `spec.crossplane.resourceRefs` that
/// are worth listing, resolved through `catalog`. `Usage` and `ClusterUsage` and the
/// composite types themselves are left out, and a kind the cluster does not serve is
/// reported as skipped (as [`SkipReason::CoreDiscoveryFailed`] for a core kind when `/api`
/// discovery failed). Core group kinds such as `ConfigMap` are listed like any other.
/// Both lists are sorted by kind, then group.
pub fn managed_kinds(
    xrs: &[Value],
    xr_types: &[XrType],
    catalog: &Catalog,
) -> (Vec<ManagedKind>, Vec<SkippedType>) {
    let composite: BTreeSet<(&str, &str)> = xr_types
        .iter()
        .map(|ty| (ty.group.as_str(), ty.kind.as_str()))
        .collect();
    let mut referenced = BTreeSet::new();
    for xr in xrs {
        for reference in xr
            .pointer("/spec/crossplane/resourceRefs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let (Some(api_version), Some(kind)) = (
                reference.get("apiVersion").and_then(Value::as_str),
                reference.get("kind").and_then(Value::as_str),
            ) else {
                continue;
            };
            if kind.is_empty() || EXCLUDED_MANAGED_KINDS.contains(&kind) {
                continue;
            }
            let group = api_group(api_version);
            if !composite.contains(&(group, kind)) {
                referenced.insert((kind.to_owned(), group.to_owned()));
            }
        }
    }
    let mut kinds = Vec::new();
    let mut skipped = Vec::new();
    for (kind, group) in referenced {
        match catalog.get(&group, &kind) {
            Some(found) => kinds.push(found.clone()),
            None => skipped.push(SkippedType {
                reason: if group.is_empty() && catalog.core_failed() {
                    SkipReason::CoreDiscoveryFailed
                } else {
                    SkipReason::NotServed
                },
                kind,
                group,
            }),
        }
    }
    (kinds, skipped)
}

/// Label selector for managed resource lists. Crossplane puts this label on every composed
/// resource, and on the live cluster used to design the overview the selected lists held
/// exactly the objects that XRs reference, with about 70% of the objects.
pub const MANAGED_LABEL_SELECTOR: Option<&str> = Some("crossplane.io/composite");

pub const KIND_NOT_SERVED_REASON: &str = "kind not served";

/// Reads the `/apis` `APIGroupDiscoveryList` (aggregated discovery v2). Malformed entries,
/// including a group without a name, are skipped.
pub fn parse_aggregated_discovery(list: &Value) -> Vec<DiscoveredResource> {
    parse_discovery(list, None)
}

/// Reads the `/api` list, whose one group is the core group and has no name.
pub fn parse_core_discovery(list: &Value) -> Vec<DiscoveredResource> {
    parse_discovery(list, Some(""))
}

pub(super) fn parse_discovery(
    list: &Value,
    unnamed_group: Option<&str>,
) -> Vec<DiscoveredResource> {
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    let mut resources = Vec::new();
    for group in list
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(group_name) = group
            .pointer("/metadata/name")
            .and_then(Value::as_str)
            .or(unnamed_group)
        else {
            continue;
        };
        for version in group
            .get("versions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(version_name) = text(version, "version") else {
                continue;
            };
            for entry in version
                .get("resources")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let (Some(plural), Some(kind)) = (
                    text(entry, "resource"),
                    entry.pointer("/responseKind/kind").and_then(Value::as_str),
                ) else {
                    continue;
                };
                resources.push(DiscoveredResource {
                    group: group_name.to_owned(),
                    version: version_name.clone(),
                    kind: kind.to_owned(),
                    plural,
                    namespaced: entry.get("scope").and_then(Value::as_str) == Some("Namespaced"),
                    categories: entry
                        .get("categories")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect(),
                });
            }
        }
    }
    resources
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::overview::test_helpers::*;

    #[test]
    fn select_filters_dedupes_and_sorts() {
        let selected = select_xr_types([
            resource("z.io", "Zed", "v1", &["composite"]),
            resource("a.io", "Alpha", "v2", &["composite", "crossplane"]),
            resource("a.io", "Alpha", "v1", &["composite"]),
            resource("a.io", "Managed", "v1", &["managed"]),
            resource("", "Core", "v1", &["composite"]),
            DiscoveredResource {
                plural: "alphas/status".into(),
                ..resource("b.io", "Sub", "v1", &["composite"])
            },
        ]);
        let got: Vec<_> = selected
            .iter()
            .map(|t| (t.group.as_str(), t.kind.as_str(), t.version.as_str()))
            .collect();
        assert_eq!(got, [("a.io", "Alpha", "v2"), ("z.io", "Zed", "v1")]);
    }

    #[test]
    fn aggregated_discovery_lists_resources_without_subresources() {
        let found = parse_aggregated_discovery(&discovery_fixture());
        let names: Vec<_> = found
            .iter()
            .map(|r| (r.group.as_str(), r.version.as_str(), r.plural.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("example.org", "v1", "buckets"),
                ("example.org", "v1beta1", "buckets"),
                ("other.io", "v1", "things"),
            ]
        );
        assert_eq!(found[0].kind, "Bucket");
        assert!(found[0].namespaced);
        assert_eq!(found[0].categories, ["composite"]);
        assert!(!found[2].namespaced);
        assert!(found[2].categories.is_empty());
    }

    fn core_discovery_fixture() -> Value {
        json!({
            "kind": "APIGroupDiscoveryList",
            "items": [{
                "metadata": {"creationTimestamp": null},
                "versions": [{"version": "v1", "resources": [
                    {"resource": "configmaps", "responseKind": {"kind": "ConfigMap"}, "scope": "Namespaced"},
                    {"resource": "secrets", "responseKind": {"kind": "Secret"}, "scope": "Namespaced"},
                    {"resource": "namespaces", "responseKind": {"kind": "Namespace"}, "scope": "Cluster",
                     "subresources": [{"subresource": "status", "responseKind": {"kind": "Namespace"}}]}
                ]}]
            }]
        })
    }

    #[test]
    fn the_core_list_has_one_unnamed_group_and_the_named_list_skips_unnamed_ones() {
        let core = parse_core_discovery(&core_discovery_fixture());
        let got: Vec<_> = core
            .iter()
            .map(|r| (r.group.as_str(), r.kind.as_str(), r.version.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("", "ConfigMap", "v1"),
                ("", "Secret", "v1"),
                ("", "Namespace", "v1")
            ]
        );
        assert!(parse_aggregated_discovery(&core_discovery_fixture()).is_empty());
    }

    #[test]
    fn the_catalog_merges_the_core_group_and_xr_selection_still_ignores_it() {
        let mut resources = parse_aggregated_discovery(&discovery_fixture());
        resources.extend(parse_core_discovery(&core_discovery_fixture()));
        let found = OverviewDiscovery::from_resources(resources);
        assert_eq!(found.catalog.len(), 5);
        let configmap = found.catalog.get("", "ConfigMap").unwrap();
        assert_eq!(
            (configmap.version.as_str(), configmap.plural.as_str()),
            ("v1", "configmaps")
        );
        assert!(!found.catalog.get("", "Namespace").unwrap().namespaced);
        assert_eq!(found.xr_types.len(), 1, "core kinds are never XR types");
        assert!(found.xr_types.iter().all(|ty| !ty.group.is_empty()));
    }

    #[test]
    fn catalog_keeps_the_first_version_and_skips_subresources() {
        let catalog = Catalog::from_resources(&parse_aggregated_discovery(&discovery_fixture()));
        assert_eq!(catalog.len(), 2);
        let bucket = catalog.get("example.org", "Bucket").unwrap();
        assert_eq!(
            (bucket.version.as_str(), bucket.plural.as_str()),
            ("v1", "buckets")
        );
        assert!(bucket.namespaced);
        let thing = catalog.get("other.io", "Thing").unwrap();
        assert!(!thing.namespaced);
        assert!(catalog.get("example.org", "Missing").is_none());
        assert!(!catalog.is_empty());
    }

    #[test]
    fn one_discovery_response_yields_both_xr_types_and_the_catalog() {
        let found =
            OverviewDiscovery::from_resources(parse_aggregated_discovery(&discovery_fixture()));
        assert_eq!(found.xr_types.len(), 1);
        assert_eq!(found.catalog.len(), 2);
    }

    #[test]
    fn managed_kinds_skip_usages_and_composite_types_and_report_unserved_kinds() {
        let xrs = vec![xr(
            "a.io",
            "Root",
            Some("ns"),
            "r",
            &[
                reference("a.io", "Nested", None, "n"),
                reference("mr.io", "Bucket", None, "b1"),
                reference("mr.io", "Bucket", None, "b2"),
                reference("mr.io", "Role", None, "r1"),
                reference("protection.crossplane.io", "Usage", None, "u"),
                reference("protection.crossplane.io", "ClusterUsage", None, "cu"),
                reference("gone.io", "Vanished", None, "v"),
                json!({"kind": "NoVersion", "name": "x"}),
            ],
        )];
        let catalog = Catalog::from_resources(&[
            resource("mr.io", "Bucket", "v1", &["managed"]),
            resource("mr.io", "Role", "v1", &[]),
            resource("a.io", "Nested", "v1", &["composite"]),
            resource("protection.crossplane.io", "Usage", "v1", &[]),
        ]);
        let (kinds, skipped) = managed_kinds(&xrs, &[xr_type("a.io", "Nested")], &catalog);
        let got: Vec<_> = kinds
            .iter()
            .map(|k| (k.group.as_str(), k.kind.as_str()))
            .collect();
        assert_eq!(got, [("mr.io", "Bucket"), ("mr.io", "Role")]);
        let skipped: Vec<_> = skipped
            .iter()
            .map(|s| (s.kind.as_str(), s.group.as_str(), s.reason.text()))
            .collect();
        assert_eq!(
            skipped,
            [("Vanished", "gone.io", "kind not served".to_owned())]
        );
    }

    #[test]
    fn a_failed_core_discovery_reports_core_kinds_as_unknown_not_unserved() {
        let xrs = vec![xr(
            "a.io",
            "Root",
            None,
            "r",
            &[
                json!({"apiVersion": "v1", "kind": "ConfigMap", "name": "c"}),
                reference("gone.io", "Vanished", None, "v"),
            ],
        )];
        let catalog = Catalog::default().with_core_failed();
        let (kinds, skipped) = managed_kinds(&xrs, &[], &catalog);
        assert!(kinds.is_empty());
        let reasons: Vec<_> = skipped
            .iter()
            .map(|s| (s.kind.as_str(), s.reason.clone()))
            .collect();
        assert_eq!(
            reasons,
            [
                ("ConfigMap", SkipReason::CoreDiscoveryFailed),
                ("Vanished", SkipReason::NotServed)
            ]
        );
    }

    #[test]
    fn core_group_kinds_are_listed_like_any_other_and_unserved_ones_are_reported() {
        let core_ref = |kind: &str| json!({"apiVersion": "v1", "kind": kind, "name": "x"});
        let xrs = vec![xr(
            "a.io",
            "Root",
            None,
            "r",
            &[
                core_ref("Secret"),
                core_ref("ConfigMap"),
                core_ref("ConfigMap"),
                core_ref("Ghost"),
            ],
        )];
        let catalog = Catalog::from_resources(&parse_core_discovery(&core_discovery_fixture()));
        let (kinds, skipped) = managed_kinds(&xrs, &[], &catalog);
        let got: Vec<_> = kinds
            .iter()
            .map(|k| (k.group.as_str(), k.kind.as_str()))
            .collect();
        assert_eq!(got, [("", "ConfigMap"), ("", "Secret")]);
        assert_eq!(skipped.len(), 1);
        assert_eq!(
            (skipped[0].kind.as_str(), &skipped[0].reason),
            ("Ghost", &SkipReason::NotServed)
        );
        assert!(lists_metadata_only(&kinds[1]) && !lists_metadata_only(&kinds[0]));
        let named_secret = ManagedKind {
            group: "x.io".into(),
            ..kinds[1].clone()
        };
        assert!(!lists_metadata_only(&named_secret));
    }

    #[test]
    fn aggregated_discovery_tolerates_malformed_input() {
        assert!(parse_aggregated_discovery(&json!(null)).is_empty());
        assert!(parse_aggregated_discovery(&json!({"items": 3})).is_empty());
    }
}
