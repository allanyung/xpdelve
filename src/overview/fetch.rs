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

/// The objects of the last load that listed each kind, by (group, kind). A kind a later load
/// skips falls back to these, so one flapping kind does not empty the screen.
pub type Retained = HashMap<(String, String), Arc<Vec<Value>>>;

/// A skip that can heal on its own, as opposed to a kind that is forbidden, not served, or a
/// truncation note.
pub fn is_transient(reason: &str) -> bool {
    reason != NOT_READABLE_REASON
        && reason != KIND_NOT_SERVED_REASON
        && reason != CLOSURE_TRUNCATED_REASON
}

/// Puts the retained objects of every transiently skipped kind back into `fetch.objects` and
/// returns those kinds as stale, so they are no longer in `fetch.skipped`. A skipped kind
/// with nothing retained stays skipped.
pub fn reuse_stale(fetch: &mut OverviewFetch, retained: &Retained) -> Vec<SkippedType> {
    let mut stale = Vec::new();
    let mut unresolved = Vec::new();
    for skipped in std::mem::take(&mut fetch.skipped) {
        let key = (skipped.group.clone(), skipped.kind.clone());
        match retained.get(&key).filter(|_| is_transient(&skipped.reason)) {
            Some(objects) => {
                fetch.objects.extend(objects.iter().cloned());
                stale.push(skipped);
            }
            None => unresolved.push(skipped),
        }
    }
    fetch.skipped = unresolved;
    stale
}

/// Groups `objects` by (group, kind) for the kinds in `keep`, which prunes everything no
/// longer referenced.
pub fn retain_listed(objects: &[Value], keep: &BTreeSet<(String, String)>) -> Retained {
    let mut by_kind: HashMap<(String, String), Vec<Value>> = HashMap::new();
    for object in objects {
        let (Some(api_version), Some(kind)) = (
            object.get("apiVersion").and_then(Value::as_str),
            object.get("kind").and_then(Value::as_str),
        ) else {
            continue;
        };
        let key = (api_group(api_version).to_owned(), kind.to_owned());
        if keep.contains(&key) {
            by_kind.entry(key).or_default().push(object.clone());
        }
    }
    by_kind
        .into_iter()
        .map(|(key, objects)| (key, Arc::new(objects)))
        .collect()
}

/// Why a kind that the API refused to list (HTTP 403) is skipped.
pub const NOT_READABLE_REASON: &str = "not readable";

/// Secrets are listed metadata only, so no `data` ever reaches this process.
pub fn lists_metadata_only(kind: &ManagedKind) -> bool {
    kind.group.is_empty() && kind.kind == "Secret"
}

/// Lists every type with at most [`OVERVIEW_CONCURRENCY`] requests in flight. `list` returns
/// one type's objects or an error text, and bounds its own requests (see
/// [`OVERVIEW_REQUEST_TIMEOUT`]). When `deadline` passes, every request still running or
/// waiting is dropped and skipped with [`DEADLINE_REASON`], and what finished stays.
/// Objects follow the order of `types`.
pub async fn list_bounded<F, Fut>(
    types: &[XrType],
    deadline: Option<Instant>,
    list: F,
) -> OverviewFetch
where
    F: Fn(XrType) -> Fut,
    Fut: Future<Output = Result<Vec<Value>, String>>,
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

/// Runs the connect under [`CONNECT_TIMEOUT`].
pub async fn connect_within<T>(
    connect: impl Future<Output = anyhow::Result<T>>,
) -> anyhow::Result<T> {
    tokio::time::timeout(CONNECT_TIMEOUT, connect)
        .await
        .unwrap_or_else(|_| {
            Err(anyhow::anyhow!(
                "timed out connecting after {}s",
                CONNECT_TIMEOUT.as_secs()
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
        items
            .iter()
            .map(|(group, kind, names)| {
                (
                    ((*group).to_owned(), (*kind).to_owned()),
                    Arc::new(names.iter().map(|name| kinded(group, kind, name)).collect()),
                )
            })
            .collect()
    }

    #[test]
    fn a_transiently_skipped_kind_falls_back_to_its_retained_objects_and_is_flagged_stale() {
        let skip = |kind: &str, group: &str, reason: &str| SkippedType {
            kind: kind.into(),
            group: group.into(),
            reason: reason.into(),
        };
        let mut fetch = OverviewFetch {
            objects: vec![kinded("a.io", "Fresh", "f")],
            skipped: vec![
                skip("Slow", "a.io", "timed out after 15s"),
                skip("Late", "a.io", DEADLINE_REASON),
                skip("Broken", "a.io", "500 internal"),
                skip("Never", "a.io", "timed out after 15s"),
                skip("Secret", "", NOT_READABLE_REASON),
                skip("Ghost", "a.io", KIND_NOT_SERVED_REASON),
            ],
            deadline_hit: false,
        };
        let retained = retained_of(&[
            ("a.io", "Slow", &["s1", "s2"]),
            ("a.io", "Late", &["l1"]),
            ("a.io", "Broken", &["b1"]),
            ("", "Secret", &["old-secret"]),
            ("a.io", "Ghost", &["g1"]),
        ]);
        let stale = reuse_stale(&mut fetch, &retained);
        let stale_names: Vec<_> = stale.iter().map(|s| s.kind.as_str()).collect();
        assert_eq!(stale_names, ["Slow", "Late", "Broken"]);
        let left: Vec<_> = fetch.skipped.iter().map(|s| s.kind.as_str()).collect();
        assert_eq!(
            left,
            ["Never", "Secret", "Ghost"],
            "no data, forbidden, or not served stay skipped"
        );
        let names: BTreeSet<_> = fetch
            .objects
            .iter()
            .filter_map(|o| o.pointer("/metadata/name").and_then(Value::as_str))
            .collect();
        assert_eq!(names, BTreeSet::from(["f", "s1", "s2", "l1", "b1"]));
        assert!(!is_transient(NOT_READABLE_REASON) && !is_transient(CLOSURE_TRUNCATED_REASON));
        assert!(is_transient("timed out after 15s") && is_transient(DEADLINE_REASON));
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
        let retained = retain_listed(&objects, &keep);
        assert_eq!(retained.len(), 2);
        assert_eq!(retained[&("a.io".to_owned(), "Keep".to_owned())].len(), 2);
        assert!(!retained.contains_key(&("a.io".to_owned(), "Dropped".to_owned())));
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
        let error = connect_within::<()>(std::future::pending())
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "timed out connecting after 20s");
        assert_eq!(started.elapsed(), CONNECT_TIMEOUT);
        assert_eq!(connect_within(async { Ok(3) }).await.unwrap(), 3);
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
    async fn a_failing_type_is_skipped_while_the_others_succeed() {
        let types = [typed("A"), typed("Broken"), typed("B")];
        let fetch = list_bounded(&types, None, |ty| fake_list(ty, &[])).await;
        assert_eq!(fetched_names(&fetch), ["A", "B"]);
        let skipped: Vec<_> = fetch
            .skipped
            .iter()
            .map(|s| (s.kind.as_str(), s.reason.as_str()))
            .collect();
        assert_eq!(skipped, [("Broken", "forbidden")]);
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
