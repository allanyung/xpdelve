use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::Value;
use tokio::time::Instant;

use super::*;

/// Upper bound on in-flight list requests while fetching every XR type.
pub const OVERVIEW_CONCURRENCY: usize = 8;
pub const OVERVIEW_REFRESH_INTERVAL: Duration = Duration::from_secs(30);
/// The longest one discovery request or one page of a list may take. A type or kind with a
/// page that exceeds it is skipped, however many pages came before.
pub const OVERVIEW_REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// The longest a connection may take to be made, API discovery included. A switch to an
/// unreachable cluster fails after this instead of waiting on the network.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// The longest a whole load (discovery, XR listing, managed listing) may take.
pub const OVERVIEW_LOAD_DEADLINE: Duration = Duration::from_secs(25);
/// Extra overview refreshes after a successful action, measured from when it finished. The
/// first read often lands while Crossplane is still reconciling, so these catch the result
/// without waiting for [`OVERVIEW_REFRESH_INTERVAL`].
pub const OVERVIEW_SETTLE_FIRST_DELAY: Duration = Duration::from_secs(3);
pub const OVERVIEW_SETTLE_SECOND_DELAY: Duration = Duration::from_secs(8);
pub const OVERVIEW_SETTLE_DELAYS: [Duration; 2] =
    [OVERVIEW_SETTLE_FIRST_DELAY, OVERVIEW_SETTLE_SECOND_DELAY];

/// Why a kind was not listed in a load.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SkipReason {
    /// The API answered 403. RBAC forbids it, so it never heals by waiting.
    NotReadable,
    /// The cluster does not serve the kind.
    NotServed,
    /// A page took longer than [`OVERVIEW_REQUEST_TIMEOUT`].
    TimedOut,
    /// The load deadline passed first.
    DeadlineReached,
    /// The scope closure ran out of rounds or time before reaching the kind.
    ClosureTruncated,
    /// `/api` discovery failed, so core kinds could not be resolved.
    CoreDiscoveryFailed,
    /// 5xx, 408, 429, or a connection error. It can heal.
    Server(String),
    /// 404 or 410 on a list: the kind is gone.
    Gone(String),
    /// 401.
    Unauthorized(String),
    /// Anything else.
    Other(String),
}

impl SkipReason {
    /// Whether waiting can fix it, so earlier objects may stand in meanwhile.
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::TimedOut
                | Self::DeadlineReached
                | Self::ClosureTruncated
                | Self::CoreDiscoveryFailed
                | Self::Server(_)
        )
    }

    /// What `:skipped` shows.
    pub fn text(&self) -> String {
        match self {
            Self::NotReadable => "not readable".to_owned(),
            Self::NotServed => "kind not served".to_owned(),
            Self::TimedOut => request_timeout_reason(OVERVIEW_REQUEST_TIMEOUT),
            Self::DeadlineReached => "load deadline reached".to_owned(),
            Self::ClosureTruncated => "scope closure truncated".to_owned(),
            Self::CoreDiscoveryFailed => "core API discovery failed".to_owned(),
            Self::Server(text)
            | Self::Gone(text)
            | Self::Unauthorized(text)
            | Self::Other(text) => text.clone(),
        }
    }
}

/// A type whose instances could not be listed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SkippedType {
    pub kind: String,
    pub group: String,
    pub reason: SkipReason,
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

/// How many consecutive loads a kind may be served from [`Retained`] before it is reported as
/// a plain skip and its objects are dropped.
pub const RETAINED_MAX_STALE_LOADS: u32 = 10;

#[derive(Clone, Debug)]
struct RetainedKind {
    objects: Vec<Arc<Value>>,
    /// Consecutive loads that served this kind from here instead of listing it.
    stale_loads: u32,
}

/// The objects of the last load that listed each kind, by (group, kind). A kind a later load
/// skips for a transient reason falls back to these, for at most
/// [`RETAINED_MAX_STALE_LOADS`] loads in a row, so one flapping kind does not empty the screen.
#[derive(Clone, Debug, Default)]
pub struct Retained {
    kinds: HashMap<(String, String), RetainedKind>,
}

impl Retained {
    pub fn is_empty(&self) -> bool {
        self.kinds.is_empty()
    }

    pub fn len(&self) -> usize {
        self.kinds.len()
    }

    pub fn contains(&self, group: &str, kind: &str) -> bool {
        self.kinds
            .contains_key(&(group.to_owned(), kind.to_owned()))
    }

    pub fn objects(&self, group: &str, kind: &str) -> Option<&[Arc<Value>]> {
        self.kinds
            .get(&(group.to_owned(), kind.to_owned()))
            .map(|entry| entry.objects.as_slice())
    }

    pub fn stale_loads(&self, group: &str, kind: &str) -> Option<u32> {
        self.kinds
            .get(&(group.to_owned(), kind.to_owned()))
            .map(|entry| entry.stale_loads)
    }
}

/// Puts the retained objects of every transiently skipped kind back into `objects` and
/// returns those kinds as stale, so they leave `skipped`. A skipped kind stays skipped when
/// its reason is not transient (a deleted CRD must not linger), when nothing is retained, or
/// when it has already been served stale [`RETAINED_MAX_STALE_LOADS`] times in a row.
pub fn reuse_stale(
    skipped: &mut Vec<SkippedType>,
    objects: &mut Vec<Value>,
    retained: &Retained,
) -> Vec<SkippedType> {
    let mut stale = Vec::new();
    let mut unresolved = Vec::new();
    for entry in std::mem::take(skipped) {
        let key = (entry.group.clone(), entry.kind.clone());
        match retained.kinds.get(&key).filter(|kept| {
            entry.reason.is_transient() && kept.stale_loads < RETAINED_MAX_STALE_LOADS
        }) {
            Some(kept) => {
                objects.extend(kept.objects.iter().map(|object| Value::clone(object)));
                stale.push(entry);
            }
            None => unresolved.push(entry),
        }
    }
    *skipped = unresolved;
    stale
}

impl Retained {
    /// What the next load keeps: the objects of the kinds in `keep` (the kinds this load listed
    /// or restored, so everything no longer referenced and everything skipped for good is
    /// pruned). A kind in `keep` with no objects still gets an empty entry, so it can be
    /// restored later. A kind in `stale` was restored from `previous`, so its age goes up by
    /// one load. Every other kind was listed fresh and starts at zero.
    pub fn build(
        items: impl IntoIterator<Item = ((String, String), Arc<Value>)>,
        keep: &BTreeSet<(String, String)>,
        stale: &[SkippedType],
        previous: &Retained,
    ) -> Self {
        let mut by_kind: HashMap<(String, String), Vec<Arc<Value>>> = HashMap::new();
        for (key, object) in items {
            if keep.contains(&key) {
                by_kind.entry(key).or_default().push(object);
            }
        }
        for key in keep {
            by_kind.entry(key.clone()).or_default();
        }
        let stale_keys: BTreeSet<(&str, &str)> = stale
            .iter()
            .map(|entry| (entry.group.as_str(), entry.kind.as_str()))
            .collect();
        Self {
            kinds: by_kind
                .into_iter()
                .map(|(key, objects)| {
                    let stale_loads = if stale_keys.contains(&(key.0.as_str(), key.1.as_str())) {
                        previous
                            .kinds
                            .get(&key)
                            .map_or(0, |kept| kept.stale_loads + 1)
                    } else {
                        0
                    };
                    (
                        key,
                        RetainedKind {
                            objects,
                            stale_loads,
                        },
                    )
                })
                .collect(),
        }
    }

    /// Records the projected snapshot's own `Arc<Value>`s, so retaining costs one pointer per
    /// object and no deep copy.
    pub fn from_snapshot(
        snapshot: &crate::model::Snapshot,
        keep: &BTreeSet<(String, String)>,
        stale: &[SkippedType],
        previous: &Retained,
    ) -> Self {
        Self::build(
            snapshot
                .nodes
                .iter()
                .filter(|node| node.role == crate::model::NodeRole::Resource)
                .map(|node| {
                    (
                        (node.identity.group.clone(), node.identity.kind.clone()),
                        Arc::clone(&node.object),
                    )
                }),
            keep,
            stale,
            previous,
        )
    }
}

/// Test shorthand for [`Retained::build`] over plain values.
#[cfg(test)]
pub fn retain_listed(
    objects: &[Value],
    keep: &BTreeSet<(String, String)>,
    stale: &[SkippedType],
    previous: &Retained,
) -> Retained {
    Retained::build(
        objects.iter().filter_map(|object| {
            let api_version = object.get("apiVersion")?.as_str()?;
            let kind = object.get("kind")?.as_str()?;
            Some((
                (api_group(api_version).to_owned(), kind.to_owned()),
                Arc::new(object.clone()),
            ))
        }),
        keep,
        stale,
        previous,
    )
}

/// The metadata fields a Secret row keeps. Everything else is dropped, because annotations
/// such as `kubectl.kubernetes.io/last-applied-configuration` hold the whole applied manifest,
/// `data` included.
const SECRET_METADATA_KEYS: [&str; 9] = [
    "name",
    "namespace",
    "uid",
    "resourceVersion",
    "generation",
    "creationTimestamp",
    "deletionTimestamp",
    "labels",
    "ownerReferences",
];

/// The only annotations a Secret row keeps: Crossplane's own, which the overview reads for
/// pause state and names.
const SECRET_ANNOTATION_PREFIX: &str = "crossplane.io/";

/// What a Secret listing may contribute: `{"metadata": ...}` built from a whitelist. No
/// top-level field (`data`, `stringData`, `type`) and no foreign annotation survives.
pub fn scrub_secret_metadata(object: &Value) -> Value {
    let mut metadata = serde_json::Map::new();
    if let Some(source) = object.get("metadata").and_then(Value::as_object) {
        for key in SECRET_METADATA_KEYS
            .iter()
            .chain(std::iter::once(&"finalizers"))
        {
            if let Some(value) = source.get(*key) {
                metadata.insert((*key).to_owned(), value.clone());
            }
        }
        let annotations: serde_json::Map<String, Value> = source
            .get("annotations")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter(|(key, _)| key.starts_with(SECRET_ANNOTATION_PREFIX))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        if !annotations.is_empty() {
            metadata.insert("annotations".into(), Value::Object(annotations));
        }
    }
    serde_json::json!({ "metadata": metadata })
}

/// Secrets are listed metadata only, so no `data` ever reaches this process.
pub fn lists_metadata_only(kind: &ManagedKind) -> bool {
    kind.group.is_empty() && kind.kind == "Secret"
}

/// Lists every type with at most [`OVERVIEW_CONCURRENCY`] requests in flight. `list` returns
/// one type's objects or why it was skipped, and bounds its own requests (see
/// [`OVERVIEW_REQUEST_TIMEOUT`]). When `deadline` passes, every request still running or
/// waiting is dropped and skipped as [`SkipReason::DeadlineReached`], and what finished stays.
/// Objects follow the order of `types`.
pub async fn list_bounded<F, Fut>(
    types: &[XrType],
    deadline: Option<Instant>,
    list: F,
) -> OverviewFetch
where
    F: Fn(XrType) -> Fut,
    Fut: Future<Output = Result<Vec<Value>, SkipReason>>,
{
    // Futures are built up front because a closure-mapped stream of borrowed items does not
    // satisfy the higher-ranked bounds of `tokio::spawn`.
    let requests: Vec<_> = types
        .iter()
        .enumerate()
        .map(|(index, xr_type)| {
            let request = list(xr_type.clone());
            async move { (index, request.await) }
        })
        .collect();
    let mut stream = futures_util::stream::iter(requests).buffer_unordered(OVERVIEW_CONCURRENCY);
    let mut results: Vec<Option<Result<Vec<Value>, SkipReason>>> = vec![None; types.len()];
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
        results[index] = Some(result);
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
                    _ => SkipReason::DeadlineReached,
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

/// Runs the connect under `limit`, or with no limit when it is `None`.
pub async fn connect_within<T>(
    limit: Option<Duration>,
    connect: impl Future<Output = anyhow::Result<T>>,
) -> anyhow::Result<T> {
    let Some(limit) = limit else {
        return connect.await;
    };
    tokio::time::timeout(limit, connect)
        .await
        .unwrap_or_else(|_| {
            Err(anyhow::anyhow!(
                "timed out connecting after {}s",
                limit.as_secs()
            ))
        })
}

/// Runs the CompositionRevision discovery under [`OVERVIEW_REQUEST_TIMEOUT`], so its
/// refreshing flag is always released.
pub async fn revisions_within<T>(
    discovery: impl Future<Output = anyhow::Result<T>>,
) -> anyhow::Result<T> {
    tokio::time::timeout(OVERVIEW_REQUEST_TIMEOUT, discovery)
        .await
        .unwrap_or_else(|_| {
            Err(anyhow::anyhow!(
                "revision discovery {}",
                request_timeout_reason(OVERVIEW_REQUEST_TIMEOUT)
            ))
        })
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

#[cfg(test)]
mod tests {
    use serde_json::json;
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn secret_metadata_is_rebuilt_from_a_whitelist() {
        let applied = r#"{"data":{"password":"aHVudGVyMg=="}}"#;
        let object = json!({
            "apiVersion": "v1", "kind": "Secret", "type": "Opaque",
            "data": {"password": "aHVudGVyMg=="},
            "stringData": {"password": "hunter2"},
            "metadata": {
                "name": "db", "namespace": "ns", "uid": "u", "resourceVersion": "7",
                "generation": 2, "creationTimestamp": "2026-01-01T00:00:00Z",
                "deletionTimestamp": "2026-01-02T00:00:00Z",
                "labels": {"crossplane.io/composite": "xr"},
                "ownerReferences": [{"name": "owner"}],
                "finalizers": ["f"],
                "managedFields": [{"manager": "kubectl"}],
                "selfLink": "/x", "generateName": "db-",
                "annotations": {
                    "kubectl.kubernetes.io/last-applied-configuration": applied,
                    "crossplane.io/paused": "true",
                    "crossplane.io/composition-resource-name": "secret",
                    "crossplane.io/external-name": "db",
                    "example.com/other": "x",
                },
            },
        });
        let scrubbed = scrub_secret_metadata(&object);
        let keys: Vec<_> = scrubbed.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["metadata"], "no top-level field survives");
        let metadata = scrubbed["metadata"].as_object().unwrap();
        let mut kept: Vec<_> = metadata.keys().map(String::as_str).collect();
        kept.sort_unstable();
        assert_eq!(
            kept,
            [
                "annotations",
                "creationTimestamp",
                "deletionTimestamp",
                "finalizers",
                "generation",
                "labels",
                "name",
                "namespace",
                "ownerReferences",
                "resourceVersion",
                "uid"
            ]
        );
        let mut annotations: Vec<_> = metadata["annotations"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        annotations.sort_unstable();
        assert_eq!(
            annotations,
            [
                "crossplane.io/composition-resource-name",
                "crossplane.io/external-name",
                "crossplane.io/paused"
            ]
        );
        assert!(!scrubbed.to_string().contains("aHVudGVyMg"));
    }

    #[test]
    fn secret_metadata_without_crossplane_annotations_has_no_annotations_and_tolerates_junk() {
        let only_foreign =
            json!({"metadata": {"name": "a", "annotations": {"kubectl.kubernetes.io/x": "y"}}});
        assert_eq!(
            scrub_secret_metadata(&only_foreign),
            json!({"metadata": {"name": "a"}})
        );
        assert_eq!(scrub_secret_metadata(&json!(null)), json!({"metadata": {}}));
        assert_eq!(
            scrub_secret_metadata(&json!({"metadata": "x"})),
            json!({"metadata": {}})
        );
    }
    use crate::overview::test_helpers::*;

    fn typed(kind: &str) -> XrType {
        xr_type("a.io", kind)
    }

    fn object_named(name: &str) -> Value {
        json!({ "metadata": { "name": name } })
    }

    fn kinded(group: &str, kind: &str, name: &str) -> Value {
        json!({"apiVersion": format!("{group}/v1"), "kind": kind, "metadata": {"name": name}})
    }

    fn retained_of(items: &[(&str, &str, &[&str])]) -> Retained {
        let objects: Vec<Value> = items
            .iter()
            .flat_map(|(group, kind, names)| names.iter().map(|name| kinded(group, kind, name)))
            .collect();
        let keep = items
            .iter()
            .map(|(group, kind, _)| ((*group).to_owned(), (*kind).to_owned()))
            .collect();
        retain_listed(&objects, &keep, &[], &Retained::default())
    }

    fn skip(kind: &str, group: &str, reason: SkipReason) -> SkippedType {
        SkippedType {
            kind: kind.into(),
            group: group.into(),
            reason,
        }
    }

    #[test]
    fn every_reason_knows_whether_waiting_can_fix_it_and_what_it_says() {
        let table = [
            (SkipReason::TimedOut, true, "timed out after 15s"),
            (SkipReason::DeadlineReached, true, "load deadline reached"),
            (
                SkipReason::ClosureTruncated,
                true,
                "scope closure truncated",
            ),
            (
                SkipReason::CoreDiscoveryFailed,
                true,
                "core API discovery failed",
            ),
            (SkipReason::Server("500 boom".into()), true, "500 boom"),
            (SkipReason::NotReadable, false, "not readable"),
            (SkipReason::NotServed, false, "kind not served"),
            (SkipReason::Unauthorized("401".into()), false, "401"),
            (SkipReason::Gone("404 gone".into()), false, "404 gone"),
            (SkipReason::Other("odd".into()), false, "odd"),
        ];
        for (reason, transient, text) in table {
            assert_eq!(reason.is_transient(), transient, "{reason:?}");
            assert_eq!(reason.text(), text, "{reason:?}");
        }
    }

    #[test]
    fn a_transiently_skipped_kind_falls_back_to_its_retained_objects_and_is_flagged_stale() {
        let mut fetch = OverviewFetch {
            objects: vec![kinded("a.io", "Fresh", "f")],
            skipped: vec![
                skip("Slow", "a.io", SkipReason::TimedOut),
                skip("Late", "a.io", SkipReason::DeadlineReached),
                skip("Broken", "a.io", SkipReason::Server("500".into())),
                skip("Never", "a.io", SkipReason::TimedOut),
                skip("Secret", "", SkipReason::NotReadable),
                skip("Ghost", "a.io", SkipReason::NotServed),
                skip("Deleted", "a.io", SkipReason::Gone("404".into())),
                skip("Denied", "a.io", SkipReason::Unauthorized("401".into())),
            ],
            deadline_hit: false,
        };
        let retained = retained_of(&[
            ("a.io", "Slow", &["s1", "s2"]),
            ("a.io", "Late", &["l1"]),
            ("a.io", "Broken", &["b1"]),
            ("", "Secret", &["old-secret"]),
            ("a.io", "Ghost", &["g1"]),
            ("a.io", "Deleted", &["d1"]),
            ("a.io", "Denied", &["x1"]),
        ]);
        let stale = reuse_stale(&mut fetch.skipped, &mut fetch.objects, &retained);
        let stale_names: Vec<_> = stale.iter().map(|s| s.kind.as_str()).collect();
        assert_eq!(stale_names, ["Slow", "Late", "Broken"]);
        let left: Vec<_> = fetch.skipped.iter().map(|s| s.kind.as_str()).collect();
        assert_eq!(
            left,
            ["Never", "Secret", "Ghost", "Deleted", "Denied"],
            "no data, forbidden, not served, gone, or unauthorized stay skipped"
        );
        let names: BTreeSet<_> = fetch
            .objects
            .iter()
            .filter_map(|o| o.pointer("/metadata/name").and_then(Value::as_str))
            .collect();
        assert_eq!(names, BTreeSet::from(["f", "s1", "s2", "l1", "b1"]));
    }

    #[test]
    fn a_kind_is_served_stale_for_a_bounded_number_of_loads() {
        let keep: BTreeSet<(String, String)> =
            BTreeSet::from([("a.io".to_owned(), "Flaky".to_owned())]);
        let mut retained = retained_of(&[("a.io", "Flaky", &["f1"])]);
        assert_eq!(retained.stale_loads("a.io", "Flaky"), Some(0));
        for load in 1..=RETAINED_MAX_STALE_LOADS {
            let mut skipped = vec![skip("Flaky", "a.io", SkipReason::TimedOut)];
            let mut objects = Vec::new();
            let stale = reuse_stale(&mut skipped, &mut objects, &retained);
            assert_eq!((stale.len(), objects.len()), (1, 1), "load {load}");
            assert!(skipped.is_empty());
            retained = retain_listed(&objects, &keep, &stale, &retained);
            assert_eq!(retained.stale_loads("a.io", "Flaky"), Some(load));
        }
        let mut skipped = vec![skip("Flaky", "a.io", SkipReason::TimedOut)];
        let mut objects = Vec::new();
        let stale = reuse_stale(&mut skipped, &mut objects, &retained);
        assert!(
            stale.is_empty() && objects.is_empty(),
            "the age limit is reached"
        );
        assert_eq!(skipped.len(), 1, "now a plain skip");
        let still_listed = BTreeSet::new();
        let next = retain_listed(&objects, &still_listed, &stale, &retained);
        assert!(!next.contains("a.io", "Flaky"), "its objects are dropped");

        let fresh = retain_listed(&[kinded("a.io", "Flaky", "f2")], &keep, &[], &retained);
        assert_eq!(
            fresh.stale_loads("a.io", "Flaky"),
            Some(0),
            "a good load resets the age"
        );
    }

    #[test]
    fn retained_objects_are_pruned_to_the_kinds_still_referenced() {
        let objects = vec![
            kinded("a.io", "Keep", "k1"),
            kinded("a.io", "Keep", "k2"),
            kinded("a.io", "Dropped", "d"),
            json!({"kind": "NoVersion"}),
            kinded("", "Secret", "s"),
        ];
        let keep: BTreeSet<(String, String)> = [("a.io", "Keep"), ("", "Secret")]
            .iter()
            .map(|(g, k)| ((*g).to_owned(), (*k).to_owned()))
            .collect();
        let retained = retain_listed(&objects, &keep, &[], &Retained::default());
        assert_eq!(retained.len(), 2);
        assert_eq!(retained.objects("a.io", "Keep").unwrap().len(), 2);
        assert!(!retained.contains("a.io", "Dropped"));
    }

    #[test]
    fn the_time_limits_are_ordered_below_the_refresh_interval() {
        assert_eq!(OVERVIEW_REQUEST_TIMEOUT, Duration::from_secs(15));
        assert_eq!(OVERVIEW_LOAD_DEADLINE, Duration::from_secs(25));
        assert!(OVERVIEW_REQUEST_TIMEOUT < OVERVIEW_LOAD_DEADLINE);
        assert!(OVERVIEW_LOAD_DEADLINE < OVERVIEW_REFRESH_INTERVAL);
        assert_eq!(CONNECT_TIMEOUT, Duration::from_secs(20));
    }

    #[tokio::test(start_paused = true)]
    async fn a_connect_that_never_answers_fails_after_the_connect_timeout() {
        let started = Instant::now();
        let error = connect_within::<()>(Some(CONNECT_TIMEOUT), std::future::pending())
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "timed out connecting after 20s");
        assert_eq!(started.elapsed(), CONNECT_TIMEOUT);
        assert_eq!(
            connect_within(Some(CONNECT_TIMEOUT), async { Ok(3) })
                .await
                .unwrap(),
            3
        );

        let slow = connect_within(None, async {
            tokio::time::sleep(CONNECT_TIMEOUT * 3).await;
            Ok(7)
        });
        assert_eq!(slow.await.unwrap(), 7, "no limit waits as long as it takes");
    }

    #[tokio::test(start_paused = true)]
    async fn revision_discovery_times_out_with_its_own_message() {
        let error = revisions_within::<()>(std::future::pending())
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "revision discovery timed out after 15s");
        let failed = revisions_within::<()>(async { Err(anyhow::anyhow!("boom")) })
            .await
            .unwrap_err();
        assert_eq!(failed.to_string(), "boom");
    }

    async fn fake_list(xr_type: XrType, delays: &[(&str, u64)]) -> Result<Vec<Value>, SkipReason> {
        let delay = delays
            .iter()
            .find(|(kind, _)| *kind == xr_type.kind)
            .map_or(0, |(_, seconds)| *seconds);
        tokio::time::sleep(Duration::from_secs(delay)).await;
        match xr_type.kind.as_str() {
            "Broken" => Err(SkipReason::NotReadable),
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
    async fn a_failing_type_is_skipped_while_the_others_succeed() {
        let types = [typed("A"), typed("Broken"), typed("B")];
        let fetch = list_bounded(&types, None, |ty| fake_list(ty, &[])).await;
        assert_eq!(fetched_names(&fetch), ["A", "B"]);
        let skipped: Vec<_> = fetch
            .skipped
            .iter()
            .map(|s| (s.kind.as_str(), s.reason.clone()))
            .collect();
        assert_eq!(skipped, [("Broken", SkipReason::NotReadable)]);
        assert!(!fetch.deadline_hit);
    }

    #[tokio::test(start_paused = true)]
    async fn a_deadline_during_listing_keeps_what_finished_and_skips_the_rest() {
        let types = [typed("Fast"), typed("Late1"), typed("Late2")];
        let deadline = Instant::now() + Duration::from_secs(5);
        let fetch = list_bounded(&types, Some(deadline), |ty| {
            fake_list(ty, &[("Late1", 12), ("Late2", 12)])
        })
        .await;
        assert!(fetch.deadline_hit);
        assert_eq!(fetched_names(&fetch), ["Fast"]);
        let skipped: Vec<_> = fetch
            .skipped
            .iter()
            .map(|s| (s.kind.as_str(), s.reason.clone()))
            .collect();
        assert_eq!(
            skipped,
            [
                ("Late1", SkipReason::DeadlineReached),
                ("Late2", SkipReason::DeadlineReached)
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_deadline_during_the_xr_list_fails_the_load() {
        let types = [typed("Fast"), typed("Late")];
        let deadline = Instant::now() + Duration::from_secs(5);
        let fetch = list_bounded(&types, Some(deadline), |ty| fake_list(ty, &[("Late", 12)])).await;
        assert_eq!(
            xr_fetch_or_timeout(fetch).unwrap_err(),
            "overview load timed out"
        );
        let complete = list_bounded(&types, None, |ty| fake_list(ty, &[])).await;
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
}
