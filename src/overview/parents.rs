use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;

use futures_util::StreamExt;
use serde_json::Value;
use tokio::time::Instant;

use super::forest::{Key, key_of, object_key, ref_keys};
use super::*;

/// The most levels of out-of-scope parents shown above an in-scope XR.
pub const PARENT_CHAIN_MAX_LEVELS: usize = 8;

/// One parent XR to read: what the controller owner reference of a fetched XR names.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ParentRequest {
    pub kind: ManagedKind,
    /// The child's namespace for a namespaced kind, `None` for a cluster-scoped one.
    pub namespace: Option<String>,
    pub name: String,
    uid: String,
    /// The fetched XRs that name this parent as their controller.
    children: Vec<Key>,
}

/// The out-of-scope parents found for a scoped load.
#[derive(Clone, Debug, Default)]
pub struct Parents {
    /// Accepted parents, nearest level first. They are context only.
    pub objects: Vec<Value>,
    /// Parent kinds that could not be read or did not match, for `:skipped`.
    pub skipped: Vec<SkippedType>,
}

fn skip(skipped: &mut Vec<SkippedType>, group: &str, kind: &str, reason: SkipReason) {
    let entry = SkippedType {
        kind: kind.to_owned(),
        group: group.to_owned(),
        reason,
    };
    if !skipped.contains(&entry) {
        skipped.push(entry);
    }
}

struct Owner<'a> {
    api_version: &'a str,
    kind: &'a str,
    name: &'a str,
    uid: &'a str,
}

fn controller_owner(object: &Value) -> Option<Owner<'_>> {
    let owner = object
        .pointer("/metadata/ownerReferences")?
        .as_array()?
        .iter()
        .find(|owner| owner.get("controller").and_then(Value::as_bool) == Some(true))?;
    let text = |field: &str| owner.get(field).and_then(Value::as_str);
    Some(Owner {
        api_version: text("apiVersion")?,
        kind: text("kind")?,
        name: text("name")?,
        uid: text("uid")?,
    })
}

/// The parents that `children` name and that are not `known` yet, which are then marked
/// known. An owner kind the catalog does not serve goes to `skipped`.
fn wanted<'a>(
    children: impl IntoIterator<Item = &'a Value>,
    catalog: &Catalog,
    known: &mut BTreeSet<Key>,
    skipped: &mut Vec<SkippedType>,
) -> Vec<ParentRequest> {
    let mut requests: BTreeMap<Key, ParentRequest> = BTreeMap::new();
    for child in children {
        let (Some(owner), Some(child_key)) = (controller_owner(child), object_key(child)) else {
            continue;
        };
        let group = api_group(owner.api_version);
        let Some(served) = catalog.get(group, owner.kind) else {
            skip(skipped, group, owner.kind, SkipReason::NotServed);
            continue;
        };
        let namespace = child_key.namespace().filter(|_| served.namespaced);
        if served.namespaced && namespace.is_none() {
            continue;
        }
        let Some(key) = key_of(
            Some(owner.api_version),
            Some(owner.kind),
            namespace,
            Some(owner.name),
        ) else {
            continue;
        };
        if known.contains(&key) {
            continue;
        }
        requests
            .entry(key)
            .or_insert_with(|| ParentRequest {
                kind: served.clone(),
                namespace: namespace.map(str::to_owned),
                name: owner.name.to_owned(),
                uid: owner.uid.to_owned(),
                children: Vec::new(),
            })
            .children
            .push(child_key);
    }
    known.extend(requests.keys().cloned());
    requests.into_values().collect()
}

/// The XRs in scope and the XRs they reference, directly or not. The closure fetch lists
/// whole nested types, so other XRs of those types come along and must not get parents.
fn reachable<'a>(xrs: &'a [Value], scope: &Scope) -> Vec<&'a Value> {
    let keys: Vec<Option<Key>> = xrs.iter().map(object_key).collect();
    let index: BTreeMap<&Key, usize> = keys
        .iter()
        .enumerate()
        .filter_map(|(position, key)| Some((key.as_ref()?, position)))
        .collect();
    let mut seen = vec![false; xrs.len()];
    let mut queue: Vec<usize> = Vec::new();
    for (position, key) in keys.iter().enumerate() {
        if key.as_ref().is_some_and(|key| scope.includes(key.group())) {
            seen[position] = true;
            queue.push(position);
        }
    }
    while let Some(position) = queue.pop() {
        let namespace = keys[position].as_ref().and_then(Key::namespace);
        for reference in xrs[position]
            .pointer("/spec/crossplane/resourceRefs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let found = ref_keys(reference, namespace)
                .iter()
                .find_map(|key| index.get(key).copied());
            if let Some(child) = found.filter(|&child| !seen[child]) {
                seen[child] = true;
                queue.push(child);
            }
        }
    }
    xrs.iter()
        .zip(seen)
        .filter_map(|(xr, seen)| seen.then_some(xr))
        .collect()
}

/// Whether `parent` is the object `request` named and lists one of its children.
fn accepts(request: &ParentRequest, parent: &Value) -> bool {
    let namespace = parent
        .pointer("/metadata/namespace")
        .and_then(Value::as_str);
    parent.pointer("/metadata/uid").and_then(Value::as_str) == Some(request.uid.as_str())
        && parent
            .pointer("/spec/crossplane/resourceRefs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .flat_map(|reference| ref_keys(reference, namespace))
            .any(|key| request.children.contains(&key))
}

/// Reads the out-of-scope parents of the fetched XRs, level by level up to
/// [`PARENT_CHAIN_MAX_LEVELS`]. An unlimited scope already fetched every XR, so it reads none.
/// `get` reads one parent and bounds its own request, with at most [`OVERVIEW_CONCURRENCY`]
/// running at once. When `deadline` passes, the parents still unread are skipped. A parent that
/// cannot be read, or whose UID or `resourceRefs` do not match, is skipped and its child stays
/// a root.
pub async fn fetch_parents<F, Fut>(
    xrs: &[Value],
    catalog: &Catalog,
    scope: &Scope,
    deadline: Option<Instant>,
    get: F,
) -> Parents
where
    F: Fn(ParentRequest) -> Fut,
    Fut: Future<Output = Result<Value, SkipReason>>,
{
    let mut found = Parents::default();
    if scope.is_unlimited() {
        return found;
    }
    let mut known: BTreeSet<Key> = xrs.iter().filter_map(object_key).collect();
    let mut level_start = 0;
    for level in 0..=PARENT_CHAIN_MAX_LEVELS {
        let requests = if level == 0 {
            wanted(
                reachable(xrs, scope),
                catalog,
                &mut known,
                &mut found.skipped,
            )
        } else {
            wanted(
                &found.objects[level_start..],
                catalog,
                &mut known,
                &mut found.skipped,
            )
        };
        if requests.is_empty() {
            break;
        }
        if level == PARENT_CHAIN_MAX_LEVELS {
            for request in &requests {
                skip(
                    &mut found.skipped,
                    &request.kind.group,
                    &request.kind.kind,
                    SkipReason::ClosureTruncated,
                );
            }
            break;
        }
        let outcomes = read_level(&requests, deadline, &get).await;
        level_start = found.objects.len();
        for (request, outcome) in requests.iter().zip(outcomes) {
            let reason = match outcome {
                Some(Ok(parent)) if accepts(request, &parent) => {
                    found.objects.push(parent);
                    continue;
                }
                Some(Ok(_)) => SkipReason::Other("parent does not match its child".to_owned()),
                Some(Err(reason)) => reason,
                None => SkipReason::DeadlineReached,
            };
            skip(
                &mut found.skipped,
                &request.kind.group,
                &request.kind.kind,
                reason,
            );
        }
    }
    found
}

/// One outcome per request, in order. `None` means the deadline passed first.
async fn read_level<F, Fut>(
    requests: &[ParentRequest],
    deadline: Option<Instant>,
    get: &F,
) -> Vec<Option<Result<Value, SkipReason>>>
where
    F: Fn(ParentRequest) -> Fut,
    Fut: Future<Output = Result<Value, SkipReason>>,
{
    let reads: Vec<_> = requests
        .iter()
        .enumerate()
        .map(|(index, request)| {
            let read = get(request.clone());
            async move { (index, read.await) }
        })
        .collect();
    let mut stream = futures_util::stream::iter(reads).buffer_unordered(OVERVIEW_CONCURRENCY);
    let mut outcomes: Vec<Option<Result<Value, SkipReason>>> =
        (0..requests.len()).map(|_| None).collect();
    loop {
        let next = match deadline {
            Some(deadline) => match tokio::time::timeout_at(deadline, stream.next()).await {
                Ok(next) => next,
                Err(_) => break,
            },
            None => stream.next().await,
        };
        let Some((index, outcome)) = next else { break };
        outcomes[index] = Some(outcome);
    }
    outcomes
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use serde_json::json;

    use super::*;
    use crate::overview::test_helpers::*;

    fn catalog() -> Catalog {
        let mut cluster = resource("p.io", "XCluster", "v1", &["composite"]);
        cluster.namespaced = false;
        Catalog::from_resources(&[
            resource("in.io", "XChild", "v1", &["composite"]),
            resource("p.io", "XParent", "v1", &["composite"]),
            resource("p.io", "XTop", "v1", &["composite"]),
            cluster,
        ])
    }

    /// An XR whose controller owner is `owner` (kind, name) and that lists `children`.
    fn node(
        group: &str,
        kind: &str,
        name: &str,
        owner: Option<(&str, &str)>,
        children: &[(&str, &str, &str)],
    ) -> Value {
        let mut object = xr(
            group,
            kind,
            Some("ns"),
            name,
            &children
                .iter()
                .map(|(group, kind, name)| reference(group, kind, Some("ns"), name))
                .collect::<Vec<_>>(),
        );
        object["metadata"]["uid"] = json!(format!("{name}-uid"));
        if let Some((kind, owner_name)) = owner {
            object["metadata"]["ownerReferences"] = json!([
                {"apiVersion": "p.io/v1", "kind": kind, "name": owner_name,
                 "uid": format!("{owner_name}-uid"), "controller": false},
                {"apiVersion": "p.io/v1", "kind": kind, "name": owner_name,
                 "uid": format!("{owner_name}-uid"), "controller": true},
            ]);
        }
        object
    }

    type Store = HashMap<&'static str, Result<Value, SkipReason>>;

    async fn run(xrs: &[Value], scope: &Scope, store: &Store) -> (Parents, Vec<String>) {
        let calls = RefCell::new(Vec::new());
        let parents = fetch_parents(xrs, &catalog(), scope, None, |request| {
            calls.borrow_mut().push(request.name.clone());
            let answer = store
                .get(request.name.as_str())
                .cloned()
                .unwrap_or(Err(SkipReason::Gone("404".into())));
            async move { answer }
        })
        .await;
        (parents, calls.into_inner())
    }

    fn child() -> Value {
        node("in.io", "XChild", "c", Some(("XParent", "pa")), &[])
    }

    fn parent_of_c() -> Value {
        node("p.io", "XParent", "pa", None, &[("in.io", "XChild", "c")])
    }

    fn names(parents: &Parents) -> Vec<&str> {
        parents
            .objects
            .iter()
            .map(|object| object["metadata"]["name"].as_str().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn a_parent_is_read_once_for_all_children_that_name_it() {
        let second = node("in.io", "XChild", "d", Some(("XParent", "pa")), &[]);
        let mut parent = parent_of_c();
        parent["spec"]["crossplane"]["resourceRefs"]
            .as_array_mut()
            .unwrap()
            .push(reference("in.io", "XChild", Some("ns"), "d"));
        let store = Store::from([("pa", Ok(parent))]);
        let (parents, calls) = run(&[child(), second], &scope(&["in.io"]), &store).await;
        assert_eq!(names(&parents), ["pa"]);
        assert_eq!(calls, ["pa"]);
        assert!(parents.skipped.is_empty());
    }

    #[tokio::test]
    async fn a_parent_with_another_uid_is_rejected_and_skipped() {
        let mut parent = parent_of_c();
        parent["metadata"]["uid"] = json!("someone-else");
        let store = Store::from([("pa", Ok(parent))]);
        let (parents, _) = run(&[child()], &scope(&["in.io"]), &store).await;
        assert!(parents.objects.is_empty());
        assert_eq!(parents.skipped.len(), 1);
        assert_eq!(parents.skipped[0].kind, "XParent");
        assert!(matches!(parents.skipped[0].reason, SkipReason::Other(_)));
    }

    #[tokio::test]
    async fn a_parent_that_does_not_list_the_child_is_rejected() {
        let parent = node(
            "p.io",
            "XParent",
            "pa",
            None,
            &[("in.io", "XChild", "other")],
        );
        let store = Store::from([("pa", Ok(parent))]);
        let (parents, _) = run(&[child()], &scope(&["in.io"]), &store).await;
        assert!(parents.objects.is_empty());
        assert_eq!(parents.skipped.len(), 1);
    }

    #[tokio::test]
    async fn the_chain_is_followed_upwards_level_by_level() {
        let parent = node(
            "p.io",
            "XParent",
            "pa",
            Some(("XTop", "top")),
            &[("in.io", "XChild", "c")],
        );
        let top = node("p.io", "XTop", "top", None, &[("p.io", "XParent", "pa")]);
        let store = Store::from([("pa", Ok(parent)), ("top", Ok(top))]);
        let (parents, calls) = run(&[child()], &scope(&["in.io"]), &store).await;
        assert_eq!(names(&parents), ["pa", "top"]);
        assert_eq!(calls, ["pa", "top"]);
    }

    #[tokio::test]
    async fn the_chain_stops_at_the_level_cap_and_says_so() {
        let mut store = Store::new();
        let mut xrs = Vec::new();
        let names: Vec<&'static str> = (0..12)
            .map(|level| &*Box::leak(format!("l{level}").into_boxed_str()))
            .collect();
        for (level, name) in names.iter().enumerate() {
            let owner = names.get(level + 1).map(|owner| ("XParent", *owner));
            let below = level
                .checked_sub(1)
                .map(|below| ("p.io", "XParent", names[below]));
            let object = node("p.io", "XParent", name, owner, below.as_slice());
            if level == 0 {
                xrs.push(object);
            } else {
                store.insert(*name, Ok(object));
            }
        }
        let (parents, calls) = run(&xrs, &scope(&["p.io"]), &store).await;
        assert_eq!(parents.objects.len(), PARENT_CHAIN_MAX_LEVELS);
        assert_eq!(calls.len(), PARENT_CHAIN_MAX_LEVELS);
        assert!(
            parents
                .skipped
                .iter()
                .any(|entry| entry.reason == SkipReason::ClosureTruncated)
        );
    }

    #[tokio::test]
    async fn a_failed_read_is_skipped_with_its_reason() {
        for reason in [
            SkipReason::NotReadable,
            SkipReason::Gone("404".into()),
            SkipReason::TimedOut,
        ] {
            let store = Store::from([("pa", Err(reason.clone()))]);
            let (parents, _) = run(&[child()], &scope(&["in.io"]), &store).await;
            assert!(parents.objects.is_empty());
            assert_eq!(parents.skipped.len(), 1);
            assert_eq!(parents.skipped[0].reason, reason);
        }
    }

    #[tokio::test]
    async fn an_owner_that_is_already_fetched_is_not_read() {
        let store = Store::new();
        let (parents, calls) = run(
            &[child(), parent_of_c()],
            &scope(&["in.io", "p.io"]),
            &store,
        )
        .await;
        assert!(calls.is_empty() && parents.objects.is_empty());
    }

    #[tokio::test]
    async fn an_xr_that_no_in_scope_xr_references_gets_no_parent() {
        let stray = node("p.io", "XTop", "stray", Some(("XParent", "pa")), &[]);
        let store = Store::from([("pa", Ok(parent_of_c()))]);
        let (parents, calls) = run(&[stray], &scope(&["in.io"]), &store).await;
        assert!(calls.is_empty() && parents.objects.is_empty() && parents.skipped.is_empty());
    }

    #[tokio::test]
    async fn an_unlimited_scope_reads_no_parents() {
        let store = Store::from([("pa", Ok(parent_of_c()))]);
        let (parents, calls) = run(&[child()], &Scope::default(), &store).await;
        assert!(calls.is_empty() && parents.objects.is_empty() && parents.skipped.is_empty());
    }

    #[tokio::test]
    async fn an_owner_kind_the_cluster_does_not_serve_is_skipped() {
        let lost = node("in.io", "XChild", "c", Some(("XGone", "x")), &[]);
        let (parents, calls) = run(&[lost], &scope(&["in.io"]), &Store::new()).await;
        assert!(calls.is_empty());
        assert_eq!(parents.skipped[0].reason, SkipReason::NotServed);
    }

    #[tokio::test]
    async fn a_cluster_scoped_owner_is_read_without_a_namespace() {
        let owned = node("in.io", "XChild", "c", Some(("XCluster", "cl")), &[]);
        let requested = RefCell::new(Vec::new());
        let parents = fetch_parents(&[owned], &catalog(), &scope(&["in.io"]), None, |request| {
            requested.borrow_mut().push(request.namespace.clone());
            async move { Err(SkipReason::NotReadable) }
        })
        .await;
        assert_eq!(requested.into_inner(), [None]);
        assert_eq!(parents.skipped.len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_deadline_skips_the_parents_still_unread() {
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        let parents = fetch_parents(
            &[child()],
            &catalog(),
            &scope(&["in.io"]),
            Some(deadline),
            |_| std::future::pending::<Result<Value, SkipReason>>(),
        )
        .await;
        assert_eq!(parents.skipped[0].reason, SkipReason::DeadlineReached);
    }
}
