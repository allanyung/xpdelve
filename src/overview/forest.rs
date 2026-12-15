use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde_json::Value;

use super::*;
use crate::model::TraceNode;

pub struct Forest {
    pub roots: Vec<TraceNode>,
    /// Distinct valid XR objects in the input, counted before scope filtering.
    pub total: usize,
    /// Distinct managed resources placed under an XR, counted before scope filtering.
    pub managed: usize,
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(super) struct Key {
    group: String,
    kind: String,
    namespace: Option<String>,
    name: String,
}

impl Key {
    pub(super) fn group(&self) -> &str {
        &self.group
    }

    pub(super) fn namespace(&self) -> Option<&str> {
        self.namespace.as_deref()
    }
}

pub(super) fn key_of(
    api_version: Option<&str>,
    kind: Option<&str>,
    namespace: Option<&str>,
    name: Option<&str>,
) -> Option<Key> {
    Some(Key {
        group: api_group(api_version?).to_owned(),
        kind: kind.filter(|value| !value.is_empty())?.to_owned(),
        namespace: namespace
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
        name: name.filter(|value| !value.is_empty())?.to_owned(),
    })
}

pub(super) fn object_key(object: &Value) -> Option<Key> {
    key_of(
        object.get("apiVersion").and_then(Value::as_str),
        object.get("kind").and_then(Value::as_str),
        object
            .pointer("/metadata/namespace")
            .and_then(Value::as_str),
        object.pointer("/metadata/name").and_then(Value::as_str),
    )
}

/// The keys a reference can mean, most specific first. A namespace on the reference is
/// exact. Without one the parent's namespace is tried, then no namespace at all, because a
/// cluster-scoped kind has none and a namespace must never be invented for it.
pub(super) fn ref_keys(reference: &Value, parent_namespace: Option<&str>) -> Vec<Key> {
    let build = |namespace: Option<&str>| {
        key_of(
            reference.get("apiVersion").and_then(Value::as_str),
            reference.get("kind").and_then(Value::as_str),
            namespace,
            reference.get("name").and_then(Value::as_str),
        )
    };
    let explicit = reference
        .get("namespace")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    match explicit {
        Some(namespace) => build(Some(namespace)).into_iter().collect(),
        None => [parent_namespace, None]
            .into_iter()
            .filter_map(build)
            .collect(),
    }
}

/// Where an object in the forest came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Source {
    Xr,
    /// An out-of-scope parent of a listed XR, shown above it for orientation only.
    Context,
    Managed,
}

impl Source {
    const fn is_xr(self) -> bool {
        matches!(self, Self::Xr | Self::Context)
    }
}

/// Links objects through `spec.crossplane.resourceRefs` into a forest in which every
/// object appears exactly once. Cycles and multi-parent nodes are broken deterministically.
///
/// Only XRs start a tree and only XRs contribute edges. A managed resource appears only
/// under the XR that references it, so one nobody references is dropped. Children keep the
/// order of the parent's `resourceRefs`, so nested XRs and managed resources interleave as
/// Crossplane lists them. An XR and a managed resource with the same key resolve to the XR.
///
/// `context` holds out-of-scope parents of listed XRs. They are roots whatever the scope, link
/// only to XRs so that none of their own managed resources shows, and count in neither `total`
/// nor `managed`. One that ends up with no child is dropped. A listed XR with the same key wins.
pub fn build_forest(
    xrs: Vec<Value>,
    managed: Vec<Value>,
    context: Vec<Value>,
    scope: &Scope,
) -> Forest {
    let mut by_key = BTreeMap::new();
    for (source, objects) in [
        (Source::Xr, xrs),
        (Source::Context, context),
        (Source::Managed, managed),
    ] {
        for object in objects {
            if let Some(key) = object_key(&object) {
                by_key.entry(key).or_insert((object, source));
            }
        }
    }

    let keys: Vec<Key> = by_key.keys().cloned().collect();
    let index: BTreeMap<&Key, usize> = keys.iter().enumerate().map(|(i, k)| (k, i)).collect();
    let (objects, sources): (Vec<Option<Value>>, Vec<Source>) = by_key
        .into_values()
        .map(|(object, source)| (Some(object), source))
        .unzip();
    let is_xr: Vec<bool> = sources.iter().map(|source| source.is_xr()).collect();
    let total = sources
        .iter()
        .filter(|source| **source == Source::Xr)
        .count();

    let mut edges: Vec<Vec<usize>> = Vec::with_capacity(objects.len());
    let mut referenced = BTreeSet::new();
    for (parent, object) in objects.iter().enumerate() {
        if !is_xr[parent] {
            edges.push(Vec::new());
            continue;
        }
        let object = object.as_ref().expect("objects are taken only after edges");
        let namespace = keys[parent].namespace.as_deref();
        let targets: Vec<usize> = object
            .pointer("/spec/crossplane/resourceRefs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|reference| {
                ref_keys(reference, namespace)
                    .iter()
                    .find_map(|key| index.get(key).copied())
            })
            .filter(|&child| child != parent)
            .filter(|&child| sources[parent] != Source::Context || is_xr[child])
            .collect();
        referenced.extend(targets.iter().copied());
        edges.push(targets);
    }

    let composites = || (0..keys.len()).filter(|&node| is_xr[node]);
    let seeds: Vec<usize> = composites()
        .filter(|node| !referenced.contains(node))
        .chain(composites())
        .collect();
    let mut objects = objects;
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
    let managed = order
        .iter()
        .filter(|&&node| sources[node] == Source::Managed)
        .count();

    // A child is always placed after its parent, so reverse placement order builds bottom-up.
    let mut built: Vec<Option<TraceNode>> = (0..keys.len()).map(|_| None).collect();
    for &node in order.iter().rev() {
        let kids = children[node]
            .iter()
            .filter_map(|&child| built[child].take())
            .collect();
        built[node] = Some(TraceNode {
            object: objects[node].take().expect("each node is built once"),
            error: None,
            children: kids,
            composite: Some(is_xr[node]),
            context: sources[node] == Source::Context,
        });
    }

    let mut roots: Vec<(&Key, TraceNode)> = seed_roots
        .into_iter()
        .filter(|&node| scope.includes(&keys[node].group) || sources[node] == Source::Context)
        .filter_map(|node| Some((&keys[node], built[node].take()?)))
        .filter(|(_, node)| !node.context || !node.children.is_empty())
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
        total,
        managed,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use std::collections::HashSet;

    use super::*;
    use crate::model::{NodeRole, Snapshot};
    use crate::overview::test_helpers::*;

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
    fn simple_tree() {
        let forest = build(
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
        let forest = build(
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
        let forest = build(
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
        let forest = build(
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
        let forest = build(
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
        let forest = build(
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
    fn duplicate_keys_keep_first() {
        let mut first = xr("a.io", "Root", None, "r", &[]);
        first["marker"] = json!(1);
        let mut second = xr("a.io", "Root", None, "r", &[]);
        second["marker"] = json!(2);
        let forest = build(vec![first, second], &Scope::default());
        assert_eq!(forest.total, 1);
        assert_eq!(forest.roots[0].object["marker"], 1);
    }

    #[test]
    fn malformed_objects_are_skipped() {
        let forest = build(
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
        let forest = build(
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
        let forest = build(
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
            composite: None,
            context: false,
        };
        let snapshot = Snapshot::project(root).unwrap();
        assert_eq!(snapshot.nodes.len(), 4);
    }

    #[test]
    fn core_group_objects_appear_under_their_xr_and_read_as_healthy() {
        let core = |kind: &str, name: &str| json!({"apiVersion": "v1", "kind": kind, "metadata": {"name": name, "namespace": "ns"}});
        let refs: Vec<Value> = ["ConfigMap", "Service", "ServiceAccount", "Secret"]
            .iter()
            .map(|kind| json!({"apiVersion": "v1", "kind": kind, "name": "x", "namespace": "ns"}))
            .collect();
        let mut root = xr("a.io", "Root", Some("ns"), "r", &refs);
        root["status"] = json!({"conditions": [
            {"type": "Ready", "status": "True"}, {"type": "Synced", "status": "True"}
        ]});
        let managed = ["ConfigMap", "Service", "ServiceAccount", "Secret"]
            .iter()
            .map(|kind| core(kind, "x"))
            .collect();
        let forest = build_forest(vec![root], managed, Vec::new(), &Scope::default());
        assert_eq!((forest.total, forest.managed), (1, 4));
        let snapshot = projected(forest);
        let kinds: Vec<_> = snapshot
            .nodes
            .iter()
            .skip(2)
            .map(|n| n.identity.kind.as_str())
            .collect();
        assert_eq!(kinds, ["ConfigMap", "Service", "ServiceAccount", "Secret"]);
        for node in snapshot.nodes.iter().skip(2) {
            assert!(node.identity.group.is_empty() && !node.is_composite());
            assert_eq!(
                node.health,
                crate::model::Health::Healthy,
                "{}",
                node.identity.kind
            );
            assert_eq!(node.status, "-");
        }
    }

    #[test]
    fn managed_resources_hang_under_their_xr_in_reference_order() {
        let forest = build_forest(
            vec![
                xr(
                    "a.io",
                    "Root",
                    Some("ns"),
                    "r",
                    &[
                        reference("mr.io", "Bucket", None, "b"),
                        reference("a.io", "Nested", None, "n"),
                        reference("mr.io", "Role", None, "role"),
                    ],
                ),
                xr(
                    "a.io",
                    "Nested",
                    Some("ns"),
                    "n",
                    &[reference("mr.io", "Bucket", None, "inner")],
                ),
            ],
            vec![
                mr("mr.io", "Role", None, "role"),
                mr("mr.io", "Bucket", Some("ns"), "b"),
                mr("mr.io", "Bucket", Some("ns"), "inner"),
            ],
            Vec::new(),
            &Scope::default(),
        );
        assert_eq!((forest.total, forest.managed), (2, 3));
        assert_eq!(names(&forest.roots), ["r"]);
        assert_eq!(names(&forest.roots[0].children), ["b", "n", "role"]);
        assert_eq!(names(&forest.roots[0].children[1].children), ["inner"]);
        assert_unique(&forest);
    }

    #[test]
    fn a_managed_resource_shared_by_two_xrs_appears_once_under_the_first() {
        let shared = reference("mr.io", "Bucket", None, "b");
        let forest = build_forest(
            vec![
                xr("a.io", "Root", None, "p2", std::slice::from_ref(&shared)),
                xr("a.io", "Root", None, "p1", std::slice::from_ref(&shared)),
            ],
            vec![mr("mr.io", "Bucket", None, "b")],
            Vec::new(),
            &Scope::default(),
        );
        assert_eq!(forest.managed, 1);
        assert_eq!(names(&forest.roots[0].children), ["b"]);
        assert!(forest.roots[1].children.is_empty());
        assert_unique(&forest);
    }

    #[test]
    fn unreferenced_and_unlisted_managed_resources_never_become_roots() {
        let forest = build_forest(
            vec![xr(
                "a.io",
                "Root",
                None,
                "r",
                &[reference("mr.io", "Bucket", None, "missing")],
            )],
            vec![mr("mr.io", "Bucket", None, "orphan")],
            Vec::new(),
            &Scope::default(),
        );
        assert_eq!((forest.total, forest.managed), (1, 0));
        assert_eq!(names(&forest.roots), ["r"]);
        assert!(forest.roots[0].children.is_empty());
    }

    fn projected(forest: Forest) -> Snapshot {
        Snapshot::project_forest(forest.roots).unwrap()
    }

    #[test]
    fn composites_are_the_objects_that_came_from_the_xr_list() {
        let bare_xr = xr(
            "a.io",
            "X",
            None,
            "bare",
            &[reference("m.io", "M", None, "mr")],
        );
        let mut managed = xr("m.io", "M", None, "mr", &[]);
        managed["spec"]["compositionRef"] = json!({"name": "looks-like-an-xr"});
        let forest = build_forest(vec![bare_xr], vec![managed], Vec::new(), &Scope::default());
        let snapshot = projected(forest);
        let flag = |name: &str| {
            snapshot
                .nodes
                .iter()
                .find(|node| node.identity.name == name)
                .map(|node| node.is_composite())
        };
        assert_eq!(
            flag("bare"),
            Some(true),
            "an XR with no composition is still an XR"
        );
        assert_eq!(
            flag("mr"),
            Some(false),
            "a managed resource is not, whatever its spec says"
        );
        assert!(!snapshot.nodes[0].is_composite(), "headers never are");
    }

    #[test]
    fn trace_built_nodes_still_infer_the_composite_from_the_composition_ref() {
        let node = |object: Value| TraceNode {
            object,
            error: None,
            children: Vec::new(),
            composite: None,
            context: false,
        };
        let with_ref = node(json!({
            "apiVersion": "a.io/v1", "kind": "X", "metadata": {"name": "x"},
            "spec": {"compositionRef": {"name": "c"}}
        }));
        let without = node(json!({
            "apiVersion": "a.io/v1", "kind": "M", "metadata": {"name": "m"}
        }));
        assert!(Snapshot::project(with_ref).unwrap().nodes[0].is_composite());
        assert!(!Snapshot::project(without).unwrap().nodes[0].is_composite());
    }

    fn child_ref() -> Value {
        reference("in.io", "Child", Some("ns"), "c")
    }

    #[test]
    fn a_context_parent_is_a_root_outside_the_scope_with_only_the_in_scope_branch() {
        let child = xr("in.io", "Child", Some("ns"), "c", &[]);
        let parent = xr(
            "out.io",
            "Parent",
            Some("ns"),
            "p",
            &[
                child_ref(),
                reference("in.io", "Child", Some("ns"), "unlisted"),
                reference("mr.io", "Bucket", Some("ns"), "b"),
            ],
        );
        let forest = build_forest(
            vec![child],
            vec![mr("mr.io", "Bucket", Some("ns"), "b")],
            vec![parent],
            &scope(&["in.io"]),
        );
        assert_eq!(names(&forest.roots), ["p"]);
        assert!(forest.roots[0].context && !forest.roots[0].children[0].context);
        assert_eq!(names(&forest.roots[0].children), ["c"]);
        assert_eq!(
            (forest.total, forest.managed),
            (1, 0),
            "context counts as neither XR nor managed, and its managed refs are not linked"
        );
        let snapshot = Snapshot::project_forest(forest.roots).unwrap();
        let roles: Vec<_> = snapshot.nodes.iter().map(|node| node.role).collect();
        assert_eq!(
            roles,
            [NodeRole::Header, NodeRole::Context, NodeRole::Resource]
        );
    }

    #[test]
    fn a_context_chain_nests_and_a_context_without_a_listed_child_is_dropped() {
        let child = xr("in.io", "Child", Some("ns"), "c", &[]);
        let parent = xr("mid.io", "Mid", Some("ns"), "m", &[child_ref()]);
        let top = xr(
            "top.io",
            "Top",
            Some("ns"),
            "t",
            &[reference("mid.io", "Mid", Some("ns"), "m")],
        );
        let stray = xr("top.io", "Top", Some("ns"), "stray", &[]);
        let forest = build_forest(
            vec![child],
            Vec::new(),
            vec![parent, top, stray],
            &scope(&["in.io"]),
        );
        assert_eq!(names(&forest.roots), ["t"]);
        assert_eq!(names(&forest.roots[0].children), ["m"]);
        assert_eq!(names(&forest.roots[0].children[0].children), ["c"]);
    }

    #[test]
    fn a_listed_xr_wins_over_a_context_copy_of_the_same_object() {
        let listed = xr("in.io", "Child", Some("ns"), "c", &[]);
        let copy = xr("in.io", "Child", Some("ns"), "c", &[]);
        let forest = build_forest(vec![listed], Vec::new(), vec![copy], &scope(&["in.io"]));
        assert_eq!(forest.total, 1);
        assert!(!forest.roots[0].context);
    }
}
