use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use serde_json::Value;

use crate::model::TraceNode;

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

/// Upper bound on in-flight list requests while fetching every XR type.
pub const OVERVIEW_CONCURRENCY: usize = 8;
pub const OVERVIEW_REFRESH_INTERVAL: Duration = Duration::from_secs(30);
/// Extra overview refreshes after a successful action, measured from when it finished. The
/// first read often lands while Crossplane is still reconciling, so these catch the result
/// without waiting for [`OVERVIEW_REFRESH_INTERVAL`].
pub const OVERVIEW_SETTLE_FIRST_DELAY: Duration = Duration::from_secs(3);
pub const OVERVIEW_SETTLE_SECOND_DELAY: Duration = Duration::from_secs(8);
pub const OVERVIEW_SETTLE_DELAYS: [Duration; 2] =
    [OVERVIEW_SETTLE_FIRST_DELAY, OVERVIEW_SETTLE_SECOND_DELAY];

/// A type whose instances could not be listed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SkippedType {
    pub kind: String,
    pub group: String,
    pub reason: String,
}

#[derive(Clone, Debug, Default)]
pub struct OverviewFetch {
    pub objects: Vec<Value>,
    pub skipped: Vec<SkippedType>,
}

/// Reads an `APIGroupDiscoveryList` (aggregated discovery v2). Malformed entries are skipped.
pub fn parse_aggregated_discovery(list: &Value) -> Vec<DiscoveredResource> {
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(str::to_owned);
    let mut resources = Vec::new();
    for group in list
        .get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(group_name) = group.pointer("/metadata/name").and_then(Value::as_str) else {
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

/// API groups whose roots are shown. Empty means every group.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Scope {
    pub groups: Vec<String>,
}

impl Scope {
    /// An entry `*.suffix` matches groups ending in `.suffix`, not `suffix` itself.
    pub fn includes(&self, group: &str) -> bool {
        self.groups.is_empty()
            || self
                .groups
                .iter()
                .any(|entry| match entry.strip_prefix('*') {
                    Some(suffix) if suffix.starts_with('.') => group.ends_with(suffix),
                    _ => entry == group,
                })
    }
}

pub struct Forest {
    pub roots: Vec<TraceNode>,
    /// Distinct valid XR objects in the input, counted before scope filtering.
    pub total: usize,
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
struct Key {
    group: String,
    kind: String,
    namespace: Option<String>,
    name: String,
}

fn key_of(
    api_version: Option<&str>,
    kind: Option<&str>,
    namespace: Option<&str>,
    name: Option<&str>,
) -> Option<Key> {
    let group = api_version?.split_once('/').map_or("", |(group, _)| group);
    Some(Key {
        group: group.to_owned(),
        kind: kind.filter(|value| !value.is_empty())?.to_owned(),
        namespace: namespace
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
        name: name.filter(|value| !value.is_empty())?.to_owned(),
    })
}

fn object_key(object: &Value) -> Option<Key> {
    key_of(
        object.get("apiVersion").and_then(Value::as_str),
        object.get("kind").and_then(Value::as_str),
        object
            .pointer("/metadata/namespace")
            .and_then(Value::as_str),
        object.pointer("/metadata/name").and_then(Value::as_str),
    )
}

fn ref_key(reference: &Value, parent_namespace: Option<&str>) -> Option<Key> {
    key_of(
        reference.get("apiVersion").and_then(Value::as_str),
        reference.get("kind").and_then(Value::as_str),
        reference
            .get("namespace")
            .and_then(Value::as_str)
            .or(parent_namespace),
        reference.get("name").and_then(Value::as_str),
    )
}

/// Links XR objects through `spec.crossplane.resourceRefs` into a forest in which every
/// object appears exactly once. Cycles and multi-parent nodes are broken deterministically.
pub fn build_forest(objects: Vec<Value>, scope: &Scope) -> Forest {
    let mut by_key = BTreeMap::new();
    for object in objects {
        if let Some(key) = object_key(&object) {
            by_key.entry(key).or_insert(object);
        }
    }

    let keys: Vec<Key> = by_key.keys().cloned().collect();
    let index: BTreeMap<&Key, usize> = keys.iter().enumerate().map(|(i, k)| (k, i)).collect();
    let mut objects: Vec<Option<Value>> = by_key.into_values().map(Some).collect();

    let mut edges: Vec<Vec<usize>> = Vec::with_capacity(objects.len());
    let mut referenced = BTreeSet::new();
    for (parent, object) in objects.iter().enumerate() {
        let object = object.as_ref().expect("objects are taken only after edges");
        let namespace = keys[parent].namespace.as_deref();
        let targets: Vec<usize> = object
            .pointer("/spec/crossplane/resourceRefs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|reference| ref_key(reference, namespace))
            .filter_map(|key| index.get(&key).copied())
            .filter(|&child| child != parent)
            .collect();
        referenced.extend(targets.iter().copied());
        edges.push(targets);
    }

    let seeds: Vec<usize> = (0..keys.len())
        .filter(|node| !referenced.contains(node))
        .chain(0..keys.len())
        .collect();
    let mut placed = vec![false; keys.len()];
    let mut order = Vec::with_capacity(keys.len());
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); keys.len()];
    let mut seed_roots = Vec::new();
    for seed in seeds {
        if std::mem::replace(&mut placed[seed], true) {
            continue;
        }
        seed_roots.push(seed);
        let mut queue = VecDeque::from([seed]);
        while let Some(parent) = queue.pop_front() {
            order.push(parent);
            for &child in &edges[parent] {
                if !std::mem::replace(&mut placed[child], true) {
                    children[parent].push(child);
                    queue.push_back(child);
                }
            }
        }
    }

    // A child is always placed after its parent, so reverse placement order builds bottom-up.
    let mut built: Vec<Option<TraceNode>> = (0..keys.len()).map(|_| None).collect();
    for &node in order.iter().rev() {
        let kids = children[node]
            .iter()
            .filter_map(|&child| built[child].take())
            .collect();
        built[node] = Some(TraceNode {
            object: objects[node].take().unwrap_or(Value::Null),
            error: None,
            children: kids,
        });
    }

    let mut roots: Vec<(&Key, TraceNode)> = seed_roots
        .into_iter()
        .filter(|&node| scope.includes(&keys[node].group))
        .filter_map(|node| Some((&keys[node], built[node].take()?)))
        .collect();
    roots.sort_by_cached_key(|(key, _)| {
        (
            key.kind.to_lowercase(),
            key.group.to_lowercase(),
            key.namespace.clone(),
            key.name.clone(),
        )
    });

    Forest {
        roots: roots.into_iter().map(|(_, node)| node).collect(),
        total: keys.len(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use serde_json::json;

    use super::*;
    use crate::model::Snapshot;

    fn resource(group: &str, kind: &str, version: &str, categories: &[&str]) -> DiscoveredResource {
        DiscoveredResource {
            group: group.into(),
            version: version.into(),
            kind: kind.into(),
            plural: format!("{}s", kind.to_lowercase()),
            namespaced: true,
            categories: categories.iter().map(|name| (*name).into()).collect(),
        }
    }

    fn xr(group: &str, kind: &str, namespace: Option<&str>, name: &str, refs: &[Value]) -> Value {
        let mut metadata = json!({ "name": name });
        if let Some(namespace) = namespace {
            metadata["namespace"] = json!(namespace);
        }
        json!({
            "apiVersion": format!("{group}/v1"),
            "kind": kind,
            "metadata": metadata,
            "spec": { "crossplane": { "resourceRefs": refs } },
        })
    }

    fn reference(group: &str, kind: &str, namespace: Option<&str>, name: &str) -> Value {
        let mut value = json!({ "apiVersion": format!("{group}/v1"), "kind": kind, "name": name });
        if let Some(namespace) = namespace {
            value["namespace"] = json!(namespace);
        }
        value
    }

    fn name(node: &TraceNode) -> &str {
        node.object["metadata"]["name"].as_str().unwrap()
    }

    fn names(nodes: &[TraceNode]) -> Vec<&str> {
        nodes.iter().map(name).collect()
    }

    fn collect_keys(nodes: &[TraceNode], keys: &mut Vec<Key>) {
        for node in nodes {
            keys.push(object_key(&node.object).unwrap());
            collect_keys(&node.children, keys);
        }
    }

    fn assert_unique(forest: &Forest) {
        let mut keys = Vec::new();
        collect_keys(&forest.roots, &mut keys);
        let unique: HashSet<_> = keys.iter().collect();
        assert_eq!(unique.len(), keys.len());
    }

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
    fn scope_matching() {
        assert!(Scope::default().includes("anything.io"));
        let exact = Scope {
            groups: vec!["a.io".into()],
        };
        assert!(exact.includes("a.io"));
        assert!(!exact.includes("b.a.io"));
        let wild = Scope {
            groups: vec!["*.a.io".into()],
        };
        assert!(wild.includes("b.a.io"));
        assert!(!wild.includes("a.io"));
        assert!(!wild.includes("xa.io"));
    }

    #[test]
    fn simple_tree() {
        let forest = build_forest(
            vec![
                xr("a.io", "Child", Some("ns"), "c2", &[]),
                xr(
                    "a.io",
                    "Root",
                    Some("ns"),
                    "r",
                    &[
                        reference("a.io", "Child", Some("ns"), "c2"),
                        reference("a.io", "Child", Some("ns"), "c1"),
                    ],
                ),
                xr("a.io", "Child", Some("ns"), "c1", &[]),
            ],
            &Scope::default(),
        );
        assert_eq!(forest.total, 3);
        assert_eq!(names(&forest.roots), ["r"]);
        assert_eq!(names(&forest.roots[0].children), ["c2", "c1"]);
    }

    #[test]
    fn refs_inherit_parent_namespace() {
        let forest = build_forest(
            vec![
                xr(
                    "a.io",
                    "Root",
                    Some("ns"),
                    "r",
                    &[reference("a.io", "Child", None, "c")],
                ),
                xr("a.io", "Child", Some("ns"), "c", &[]),
                xr("a.io", "Child", Some("other"), "c", &[]),
            ],
            &Scope::default(),
        );
        assert_eq!(forest.roots.len(), 2);
        let root = forest.roots.iter().find(|n| name(n) == "r").unwrap();
        assert_eq!(root.children.len(), 1);
        assert_eq!(root.children[0].object["metadata"]["namespace"], "ns");
    }

    #[test]
    fn unlisted_refs_are_ignored() {
        let forest = build_forest(
            vec![xr(
                "a.io",
                "Root",
                None,
                "r",
                &[reference("mr.io", "Bucket", None, "b")],
            )],
            &Scope::default(),
        );
        assert_eq!(forest.total, 1);
        assert!(forest.roots[0].children.is_empty());
    }

    #[test]
    fn two_parents_attach_under_first() {
        let child = reference("a.io", "Child", None, "c");
        let forest = build_forest(
            vec![
                xr("a.io", "Root", None, "p2", std::slice::from_ref(&child)),
                xr("a.io", "Root", None, "p1", std::slice::from_ref(&child)),
                xr("a.io", "Child", None, "c", &[]),
            ],
            &Scope::default(),
        );
        assert_eq!(names(&forest.roots), ["p1", "p2"]);
        assert_eq!(names(&forest.roots[0].children), ["c"]);
        assert!(forest.roots[1].children.is_empty());
        assert_unique(&forest);
    }

    #[test]
    fn pure_cycle_yields_one_root() {
        let forest = build_forest(
            vec![
                xr("a.io", "X", None, "b", &[reference("a.io", "X", None, "a")]),
                xr("a.io", "X", None, "a", &[reference("a.io", "X", None, "b")]),
            ],
            &Scope::default(),
        );
        assert_eq!(forest.total, 2);
        assert_eq!(names(&forest.roots), ["a"]);
        assert_eq!(names(&forest.roots[0].children), ["b"]);
        assert_unique(&forest);
    }

    #[test]
    fn cycle_hanging_off_root() {
        let forest = build_forest(
            vec![
                xr(
                    "a.io",
                    "Root",
                    None,
                    "r",
                    &[reference("a.io", "X", None, "b")],
                ),
                xr("a.io", "X", None, "a", &[reference("a.io", "X", None, "b")]),
                xr("a.io", "X", None, "b", &[reference("a.io", "X", None, "a")]),
            ],
            &Scope::default(),
        );
        assert_eq!(forest.total, 3);
        assert_eq!(names(&forest.roots), ["r"]);
        assert_eq!(names(&forest.roots[0].children), ["b"]);
        assert_eq!(names(&forest.roots[0].children[0].children), ["a"]);
        assert_unique(&forest);
    }

    #[test]
    fn scope_drops_roots_but_keeps_nested_groups() {
        let forest = build_forest(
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
            &Scope {
                groups: vec!["keep.io".into()],
            },
        );
        assert_eq!(forest.total, 4);
        assert_eq!(names(&forest.roots), ["k"]);
        assert_eq!(names(&forest.roots[0].children), ["n"]);
    }

    #[test]
    fn duplicate_keys_keep_first() {
        let mut first = xr("a.io", "Root", None, "r", &[]);
        first["marker"] = json!(1);
        let mut second = xr("a.io", "Root", None, "r", &[]);
        second["marker"] = json!(2);
        let forest = build_forest(vec![first, second], &Scope::default());
        assert_eq!(forest.total, 1);
        assert_eq!(forest.roots[0].object["marker"], 1);
    }

    #[test]
    fn malformed_objects_are_skipped() {
        let forest = build_forest(
            vec![
                json!(null),
                json!({ "kind": "X", "metadata": { "name": "a" } }),
                json!({ "apiVersion": "a.io/v1", "metadata": { "name": "a" } }),
                json!({ "apiVersion": "a.io/v1", "kind": "X", "metadata": {} }),
                json!({
                    "apiVersion": "a.io/v1", "kind": "X", "metadata": { "name": "ok" },
                    "spec": { "crossplane": { "resourceRefs": [1, {}, { "name": "x" }] } },
                }),
            ],
            &Scope::default(),
        );
        assert_eq!(forest.total, 1);
        assert_eq!(names(&forest.roots), ["ok"]);
    }

    #[test]
    fn roots_sort_case_insensitively_by_kind_then_group() {
        let forest = build_forest(
            vec![
                xr("b.io", "alpha", None, "x", &[]),
                xr("a.io", "Beta", None, "x", &[]),
                xr("a.io", "Alpha", None, "y", &[]),
            ],
            &Scope::default(),
        );
        let got: Vec<_> = forest
            .roots
            .iter()
            .map(|n| (n.object["kind"].as_str().unwrap(), name(n)))
            .collect();
        assert_eq!(got, [("Alpha", "y"), ("alpha", "x"), ("Beta", "x")]);
    }

    #[test]
    fn projects_without_duplicate_identity() {
        let child = reference("a.io", "X", None, "c");
        let forest = build_forest(
            vec![
                xr("a.io", "X", None, "p", std::slice::from_ref(&child)),
                xr(
                    "a.io",
                    "X",
                    None,
                    "q",
                    &[child, reference("a.io", "X", None, "p")],
                ),
                xr("a.io", "X", None, "c", &[reference("a.io", "X", None, "q")]),
            ],
            &Scope::default(),
        );
        assert_eq!(forest.roots.len(), 1);
        assert_unique(&forest);
        let root = TraceNode {
            object: json!({
                "apiVersion": "overview.xpdelve.io/v1",
                "kind": "Overview",
                "metadata": { "name": "overview" },
            }),
            error: None,
            children: forest.roots,
        };
        let snapshot = Snapshot::project(root).unwrap();
        assert_eq!(snapshot.nodes.len(), 4);
    }

    fn discovery_fixture() -> Value {
        json!({
            "kind": "APIGroupDiscoveryList",
            "items": [
                {
                    "metadata": {"name": "example.org"},
                    "versions": [
                        {"version": "v1", "resources": [
                            {
                                "resource": "buckets",
                                "responseKind": {"group": "example.org", "version": "v1", "kind": "Bucket"},
                                "scope": "Namespaced",
                                "categories": ["composite"],
                                "subresources": [
                                    {"subresource": "status", "responseKind": {"kind": "Bucket"}, "categories": ["composite"]}
                                ]
                            },
                            {"resource": "broken"},
                            "not an object"
                        ]},
                        {"version": "v1beta1", "resources": [
                            {
                                "resource": "buckets",
                                "responseKind": {"kind": "Bucket"},
                                "scope": "Namespaced",
                                "categories": ["composite"]
                            }
                        ]}
                    ]
                },
                {
                    "metadata": {"name": "other.io"},
                    "versions": [{"version": "v1", "resources": [
                        {"resource": "things", "responseKind": {"kind": "Thing"}, "scope": "Cluster"}
                    ]}]
                },
                {"versions": []}
            ]
        })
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

    #[test]
    fn aggregated_discovery_feeds_type_selection_with_preferred_version() {
        let types = select_xr_types(parse_aggregated_discovery(&discovery_fixture()));
        assert_eq!(types.len(), 1);
        assert_eq!(types[0].version, "v1");
    }

    #[test]
    fn aggregated_discovery_tolerates_malformed_input() {
        assert!(parse_aggregated_discovery(&json!(null)).is_empty());
        assert!(parse_aggregated_discovery(&json!({"items": 3})).is_empty());
    }
}
