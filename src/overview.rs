use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::future::Future;
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::Value;
use tokio::time::Instant;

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

/// A kind the cluster serves, with what listing it needs. Managed resource kinds use the
/// same shape as composite types.
pub type ManagedKind = XrType;

/// Every named-group resource type the cluster serves, from the same discovery response
/// that finds the composite types. The first version listed for a kind is its preferred one.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Catalog {
    kinds: BTreeMap<(String, String), ManagedKind>,
}

impl Catalog {
    pub fn from_resources(resources: &[DiscoveredResource]) -> Self {
        let mut kinds = BTreeMap::new();
        for resource in resources {
            if resource.group.is_empty() || resource.plural.contains('/') {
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
        Self { kinds }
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
}

/// Kinds that composites reference but that are not managed resources: usages only record
/// that one resource depends on another.
const EXCLUDED_MANAGED_KINDS: [&str; 2] = ["Usage", "ClusterUsage"];

fn api_group(api_version: &str) -> &str {
    api_version.split_once('/').map_or("", |(group, _)| group)
}

/// The distinct kinds referenced from the composites' `spec.crossplane.resourceRefs` that
/// are worth listing, resolved through `catalog`. `Usage` and `ClusterUsage` and the
/// composite types themselves are left out, and a kind the cluster does not serve is
/// reported as skipped. Core group kinds such as `Secret` are never listed, on purpose, and
/// are not reported either: they are no anomaly. Both lists are sorted by kind, then group.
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
            if group.is_empty() {
                continue;
            }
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
                kind,
                group,
                reason: "kind not served".into(),
            }),
        }
    }
    (kinds, skipped)
}

/// Label selector for managed resource lists. Crossplane puts this label on every composed
/// resource, and on the live cluster used to design the overview the selected lists held
/// exactly the objects that XRs reference, with about 70% of the objects.
pub const MANAGED_LABEL_SELECTOR: Option<&str> = Some("crossplane.io/composite");

/// Upper bound on in-flight list requests while fetching every XR type.
pub const OVERVIEW_CONCURRENCY: usize = 8;
pub const OVERVIEW_REFRESH_INTERVAL: Duration = Duration::from_secs(30);
/// The longest one list or discovery request may take, paging included. A type or kind that
/// exceeds it is skipped.
pub const OVERVIEW_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// The longest a whole load (discovery, XR listing, managed listing) may take.
pub const OVERVIEW_LOAD_DEADLINE: Duration = Duration::from_secs(25);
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
    /// The load deadline passed before every request finished. The unfinished ones are in
    /// `skipped`.
    pub deadline_hit: bool,
}

/// Why a request that outlived [`OVERVIEW_REQUEST_TIMEOUT`] was skipped.
pub fn request_timeout_reason(timeout: Duration) -> String {
    format!("timed out after {}s", timeout.as_secs())
}

pub const DEADLINE_REASON: &str = "load deadline reached";

/// Lists every type with at most [`OVERVIEW_CONCURRENCY`] requests in flight. `list` returns
/// one type's objects or an error text. A request that takes longer than `request_timeout`
/// is dropped, which cancels it, and the type is skipped. When `deadline` passes, every
/// request still running or waiting is dropped and skipped with [`DEADLINE_REASON`], and
/// what finished stays. Objects follow the order of `types`.
pub async fn list_bounded<F, Fut>(
    types: &[XrType],
    request_timeout: Duration,
    deadline: Option<Instant>,
    list: F,
) -> OverviewFetch
where
    F: Fn(XrType) -> Fut,
    Fut: Future<Output = Result<Vec<Value>, String>>,
{
    // Futures are built up front because a closure-mapped stream of borrowed items does not
    // satisfy the higher-ranked bounds of `tokio::spawn`. The request timer starts when a
    // request is first polled, not when it is built, so waiting for a slot costs nothing.
    let requests: Vec<_> = types
        .iter()
        .enumerate()
        .map(|(index, xr_type)| {
            let request = list(xr_type.clone());
            async move { (index, tokio::time::timeout(request_timeout, request).await) }
        })
        .collect();
    let mut stream = futures_util::stream::iter(requests).buffer_unordered(OVERVIEW_CONCURRENCY);
    let mut results: Vec<Option<Result<Vec<Value>, String>>> = vec![None; types.len()];
    let mut deadline_hit = false;
    loop {
        let next = match deadline {
            Some(deadline) => match tokio::time::timeout_at(deadline, stream.next()).await {
                Ok(next) => next,
                Err(_) => {
                    deadline_hit = true;
                    break;
                }
            },
            None => stream.next().await,
        };
        let Some((index, result)) = next else { break };
        results[index] = Some(match result {
            Ok(result) => result,
            Err(_) => Err(request_timeout_reason(request_timeout)),
        });
    }
    drop(stream);

    let mut fetch = OverviewFetch {
        deadline_hit,
        ..OverviewFetch::default()
    };
    for (result, xr_type) in results.into_iter().zip(types) {
        match result {
            Some(Ok(objects)) => fetch.objects.extend(objects),
            outcome => fetch.skipped.push(SkippedType {
                kind: xr_type.kind.clone(),
                group: xr_type.group.clone(),
                reason: match outcome {
                    Some(Err(reason)) => reason,
                    _ => DEADLINE_REASON.to_owned(),
                },
            }),
        }
    }
    fetch
}

/// Runs a discovery request under the request timeout and what is left of the load deadline.
pub async fn discover_within<T, E: std::fmt::Display>(
    discovery: impl Future<Output = Result<T, E>>,
    deadline: Instant,
) -> Result<T, String> {
    let limit = OVERVIEW_REQUEST_TIMEOUT.min(deadline.saturating_duration_since(Instant::now()));
    match tokio::time::timeout(limit, discovery).await {
        Ok(result) => result.map_err(|error| error.to_string()),
        Err(_) => Err(format!(
            "API discovery {}",
            request_timeout_reason(OVERVIEW_REQUEST_TIMEOUT)
        )),
    }
}

/// The XR list is all or nothing: without it nothing can be placed, so a deadline during it
/// fails the load and the previous snapshot stays.
pub fn xr_fetch_or_timeout(fetch: OverviewFetch) -> Result<OverviewFetch, String> {
    if fetch.deadline_hit {
        Err("overview load timed out".into())
    } else {
        Ok(fetch)
    }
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
    /// XR objects of those types.
    pub xrs: usize,
}

/// Every XR group on the cluster with its type and XR counts, sorted by group name. XR
/// objects are counted before any scope filter.
pub fn group_summaries(types: &[XrType], xrs: &[Value]) -> Vec<GroupSummary> {
    let mut groups: BTreeMap<String, GroupSummary> = BTreeMap::new();
    for ty in types {
        groups
            .entry(ty.group.clone())
            .or_insert_with(|| GroupSummary {
                group: ty.group.clone(),
                types: 0,
                xrs: 0,
            })
            .types += 1;
    }
    for object in xrs {
        let group = object
            .get("apiVersion")
            .and_then(Value::as_str)
            .map_or("", api_group);
        if let Some(summary) = groups.get_mut(group) {
            summary.xrs += 1;
        }
    }
    groups.into_values().collect()
}

pub struct Forest {
    pub roots: Vec<TraceNode>,
    /// Distinct valid XR objects in the input, counted before scope filtering.
    pub total: usize,
    /// Distinct managed resources placed under an XR, counted before scope filtering.
    pub managed: usize,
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

/// The keys a reference can mean, most specific first. A namespace on the reference is
/// exact. Without one the parent's namespace is tried, then no namespace at all, because a
/// cluster-scoped kind has none and a namespace must never be invented for it.
fn ref_keys(reference: &Value, parent_namespace: Option<&str>) -> Vec<Key> {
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

/// Links objects through `spec.crossplane.resourceRefs` into a forest in which every
/// object appears exactly once. Cycles and multi-parent nodes are broken deterministically.
///
/// Only XRs start a tree and only XRs contribute edges. A managed resource appears only
/// under the XR that references it, so one nobody references is dropped. Children keep the
/// order of the parent's `resourceRefs`, so nested XRs and managed resources interleave as
/// Crossplane lists them. An XR and a managed resource with the same key resolve to the XR.
pub fn build_forest(xrs: Vec<Value>, managed: Vec<Value>, scope: &Scope) -> Forest {
    let mut by_key = BTreeMap::new();
    for (is_xr, objects) in [(true, xrs), (false, managed)] {
        for object in objects {
            if let Some(key) = object_key(&object) {
                by_key.entry(key).or_insert((object, is_xr));
            }
        }
    }

    let keys: Vec<Key> = by_key.keys().cloned().collect();
    let index: BTreeMap<&Key, usize> = keys.iter().enumerate().map(|(i, k)| (k, i)).collect();
    let (objects, is_xr): (Vec<Option<Value>>, Vec<bool>) = by_key
        .into_values()
        .map(|(object, is_xr)| (Some(object), is_xr))
        .unzip();
    let total = is_xr.iter().filter(|is_xr| **is_xr).count();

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
    let managed = order.iter().filter(|&&node| !is_xr[node]).count();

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
        total,
        managed,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use serde_json::json;

    use super::*;
    use crate::model::Snapshot;

    fn build(objects: Vec<Value>, scope: &Scope) -> Forest {
        build_forest(objects, Vec::new(), scope)
    }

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

    fn scope(entries: &[&str]) -> Scope {
        Scope::parse(
            &entries
                .iter()
                .map(|entry| (*entry).to_owned())
                .collect::<Vec<_>>(),
        )
        .unwrap()
    }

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

    fn mr(group: &str, kind: &str, namespace: Option<&str>, name: &str) -> Value {
        let mut metadata = json!({ "name": name });
        if let Some(namespace) = namespace {
            metadata["namespace"] = json!(namespace);
        }
        json!({ "apiVersion": format!("{group}/v1"), "kind": kind, "metadata": metadata })
    }

    fn xr_type(group: &str, kind: &str) -> XrType {
        XrType {
            group: group.into(),
            version: "v1".into(),
            kind: kind.into(),
            plural: format!("{}s", kind.to_lowercase()),
            namespaced: true,
        }
    }

    #[test]
    fn catalog_keeps_the_first_version_and_skips_subresources_and_core() {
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
                reference("", "Secret", None, "s"),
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
            .map(|s| (s.kind.as_str(), s.group.as_str(), s.reason.as_str()))
            .collect();
        assert_eq!(skipped, [("Vanished", "gone.io", "kind not served"),]);
    }

    #[test]
    fn core_group_kinds_are_neither_listed_nor_reported_as_skipped() {
        let xrs = vec![xr(
            "a.io",
            "Root",
            None,
            "r",
            &[
                reference("", "Secret", None, "s"),
                json!({"apiVersion": "v1", "kind": "ServiceAccount", "name": "sa"}),
            ],
        )];
        let (kinds, skipped) = managed_kinds(&xrs, &[], &Catalog::default());
        assert!(kinds.is_empty() && skipped.is_empty());

        let mixed = vec![xr(
            "a.io",
            "Root",
            None,
            "r",
            &[
                reference("", "Secret", None, "s"),
                reference("gone.io", "Vanished", None, "v"),
            ],
        )];
        let (_, skipped) = managed_kinds(&mixed, &[], &Catalog::default());
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].reason, "kind not served");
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
            &Scope::default(),
        );
        assert_eq!((forest.total, forest.managed), (2, 3));
        assert_eq!(names(&forest.roots), ["r"]);
        assert_eq!(names(&forest.roots[0].children), ["b", "n", "role"]);
        assert_eq!(names(&forest.roots[0].children[1].children), ["inner"]);
        assert_unique(&forest);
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
    fn a_managed_resource_shared_by_two_xrs_appears_once_under_the_first() {
        let shared = reference("mr.io", "Bucket", None, "b");
        let forest = build_forest(
            vec![
                xr("a.io", "Root", None, "p2", std::slice::from_ref(&shared)),
                xr("a.io", "Root", None, "p1", std::slice::from_ref(&shared)),
            ],
            vec![mr("mr.io", "Bucket", None, "b")],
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
            &Scope::default(),
        );
        assert_eq!((forest.total, forest.managed), (1, 0));
        assert_eq!(names(&forest.roots), ["r"]);
        assert!(forest.roots[0].children.is_empty());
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

    fn typed(kind: &str) -> XrType {
        xr_type("a.io", kind)
    }

    fn object_named(name: &str) -> Value {
        json!({ "metadata": { "name": name } })
    }

    #[test]
    fn group_summaries_count_types_and_xrs_per_group_whatever_the_scope() {
        let types = [
            xr_type("b.io", "Two"),
            xr_type("a.io", "One"),
            xr_type("a.io", "Uno"),
        ];
        let xrs = vec![
            xr("a.io", "One", None, "x", &[]),
            xr("a.io", "Uno", None, "y", &[]),
            xr("b.io", "Two", Some("ns"), "z", &[]),
            xr("other.io", "Unknown", None, "w", &[]),
        ];
        let summaries = group_summaries(&types, &xrs);
        let got: Vec<_> = summaries
            .iter()
            .map(|s| (s.group.as_str(), s.types, s.xrs))
            .collect();
        assert_eq!(got, [("a.io", 2, 2), ("b.io", 1, 1)]);
        assert!(group_summaries(&[], &xrs).is_empty());
    }

    #[test]
    fn the_time_limits_are_ordered_below_the_refresh_interval() {
        assert_eq!(OVERVIEW_REQUEST_TIMEOUT, Duration::from_secs(15));
        assert_eq!(OVERVIEW_LOAD_DEADLINE, Duration::from_secs(25));
        assert!(OVERVIEW_REQUEST_TIMEOUT < OVERVIEW_LOAD_DEADLINE);
        assert!(OVERVIEW_LOAD_DEADLINE < OVERVIEW_REFRESH_INTERVAL);
    }

    async fn fake_list(xr_type: XrType, delays: &[(&str, u64)]) -> Result<Vec<Value>, String> {
        let delay = delays
            .iter()
            .find(|(kind, _)| *kind == xr_type.kind)
            .map_or(0, |(_, seconds)| *seconds);
        tokio::time::sleep(Duration::from_secs(delay)).await;
        match xr_type.kind.as_str() {
            "Broken" => Err("forbidden".into()),
            kind => Ok(vec![object_named(kind)]),
        }
    }

    fn fetched_names(fetch: &OverviewFetch) -> Vec<&str> {
        fetch
            .objects
            .iter()
            .map(|object| object["metadata"]["name"].as_str().unwrap())
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn one_slow_type_is_skipped_while_the_others_succeed() {
        let types = [typed("A"), typed("Slow"), typed("Broken"), typed("B")];
        let fetch = list_bounded(&types, OVERVIEW_REQUEST_TIMEOUT, None, |ty| {
            fake_list(ty, &[("Slow", 60)])
        })
        .await;
        assert_eq!(fetched_names(&fetch), ["A", "B"]);
        let skipped: Vec<_> = fetch
            .skipped
            .iter()
            .map(|s| (s.kind.as_str(), s.reason.as_str()))
            .collect();
        assert_eq!(
            skipped,
            [("Slow", "timed out after 15s"), ("Broken", "forbidden")]
        );
        assert!(!fetch.deadline_hit);
    }

    #[tokio::test(start_paused = true)]
    async fn the_request_timer_starts_when_a_request_runs_not_when_it_queues() {
        let types: Vec<_> = (0..20).map(|i| typed(&format!("K{i}"))).collect();
        let started = Instant::now();
        let fetch = list_bounded(&types, OVERVIEW_REQUEST_TIMEOUT, None, |ty| async move {
            tokio::time::sleep(Duration::from_secs(10)).await;
            Ok(vec![object_named(&ty.kind)])
        })
        .await;
        assert!(fetch.skipped.is_empty(), "{:?}", fetch.skipped);
        assert_eq!(fetch.objects.len(), 20);
        assert!(started.elapsed() >= Duration::from_secs(30));
    }

    #[tokio::test(start_paused = true)]
    async fn a_deadline_during_listing_keeps_what_finished_and_skips_the_rest() {
        let types = [typed("Fast"), typed("Late1"), typed("Late2")];
        let deadline = Instant::now() + Duration::from_secs(5);
        let fetch = list_bounded(&types, OVERVIEW_REQUEST_TIMEOUT, Some(deadline), |ty| {
            fake_list(ty, &[("Late1", 12), ("Late2", 12)])
        })
        .await;
        assert!(fetch.deadline_hit);
        assert_eq!(fetched_names(&fetch), ["Fast"]);
        let skipped: Vec<_> = fetch
            .skipped
            .iter()
            .map(|s| (s.kind.as_str(), s.reason.as_str()))
            .collect();
        assert_eq!(
            skipped,
            [("Late1", DEADLINE_REASON), ("Late2", DEADLINE_REASON)]
        );
        assert_eq!(DEADLINE_REASON, "load deadline reached");
    }

    #[tokio::test(start_paused = true)]
    async fn a_deadline_during_the_xr_list_fails_the_load() {
        let types = [typed("Fast"), typed("Late")];
        let deadline = Instant::now() + Duration::from_secs(5);
        let fetch = list_bounded(&types, OVERVIEW_REQUEST_TIMEOUT, Some(deadline), |ty| {
            fake_list(ty, &[("Late", 12)])
        })
        .await;
        assert_eq!(
            xr_fetch_or_timeout(fetch).unwrap_err(),
            "overview load timed out"
        );
        let complete = list_bounded(&types, OVERVIEW_REQUEST_TIMEOUT, None, |ty| {
            fake_list(ty, &[])
        })
        .await;
        assert_eq!(xr_fetch_or_timeout(complete).unwrap().objects.len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn discovery_that_hangs_times_out_with_a_clear_error() {
        let deadline = Instant::now() + OVERVIEW_LOAD_DEADLINE;
        let error = discover_within(
            async {
                tokio::time::sleep(Duration::from_secs(3600)).await;
                Ok::<_, String>(1)
            },
            deadline,
        )
        .await
        .unwrap_err();
        assert_eq!(error, "API discovery timed out after 15s");
        assert_eq!(
            discover_within(async { Ok::<_, String>(7) }, deadline)
                .await
                .unwrap(),
            7
        );
        assert_eq!(
            discover_within(async { Err::<i32, _>("denied".to_owned()) }, deadline)
                .await
                .unwrap_err(),
            "denied"
        );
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
