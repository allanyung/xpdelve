use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::kubernetes::fake::{FakeApi, Reply};
use crate::overview::{Retained, Scope};
use serde_json::json;

fn cluster(bucket_hangs: Arc<AtomicBool>, xr_references_bucket: Arc<AtomicBool>) -> FakeApi {
    let discovery = json!({"kind": "APIGroupDiscoveryList", "items": [
        {"metadata": {"name": "x.io"}, "versions": [{"version": "v1", "resources": [
            {"resource": "tops", "responseKind": {"kind": "Top"}, "scope": "Namespaced",
             "categories": ["composite"]}]}]},
        {"metadata": {"name": "m.io"}, "versions": [{"version": "v1", "resources": [
            {"resource": "buckets", "responseKind": {"kind": "Bucket"}, "scope": "Namespaced"}]}]},
    ]});
    FakeApi::new(move |uri, _| match uri.path() {
        "/apis" => Reply::Json(200, discovery.clone()),
        "/apis/x.io/v1/tops" => {
            let refs = if xr_references_bucket.load(Ordering::SeqCst) {
                json!([{"apiVersion": "m.io/v1", "kind": "Bucket", "name": "b", "namespace": "ns"}])
            } else {
                json!([])
            };
            Reply::Json(
                200,
                json!({"apiVersion": "x.io/v1", "kind": "TopList", "metadata": {}, "items": [{
                    "metadata": {"name": "t", "namespace": "ns", "uid": "t-uid"},
                    "spec": {"compositionRef": {"name": "c"}, "crossplane": {"resourceRefs": refs}},
                    "status": {"conditions": [
                        {"type": "Ready", "status": "True"}, {"type": "Synced", "status": "True"}]},
                }]}),
            )
        }
        "/apis/m.io/v1/buckets" if bucket_hangs.load(Ordering::SeqCst) => Reply::Hang,
        "/apis/m.io/v1/buckets" => Reply::Json(
            200,
            json!({"apiVersion": "m.io/v1", "kind": "BucketList", "metadata": {}, "items": [{
                "metadata": {"name": "b", "namespace": "ns", "uid": "b-uid"},
                "status": {"conditions": [
                    {"type": "Ready", "status": "True"}, {"type": "Synced", "status": "True"}]},
            }]}),
        ),
        _ => Reply::Json(404, json!({})),
    })
}

fn names(load: &OverviewLoad) -> Vec<String> {
    load.snapshot
        .nodes
        .iter()
        .filter(|node| node.role == crate::model::NodeRole::Resource)
        .map(|node| node.identity.name.clone())
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_kind_that_times_out_shows_its_previous_objects_as_stale_and_a_dropped_ref_prunes_them() {
    let hangs = Arc::new(AtomicBool::new(false));
    let referenced = Arc::new(AtomicBool::new(true));
    let kubernetes =
        Kubernetes::for_tests(cluster(hangs.clone(), referenced.clone()).client(), "c");

    let first = runtime::load_overview(&kubernetes, Scope::default(), Retained::default())
        .await
        .unwrap();
    assert_eq!(names(&first), ["t", "b"]);
    assert!(first.skipped.is_empty() && first.stale.is_empty());
    assert!(first.retained.contains("m.io", "Bucket"));
    assert!(first.retained.contains("x.io", "Top"));

    hangs.store(true, Ordering::SeqCst);
    let second = runtime::load_overview(&kubernetes, Scope::default(), first.retained.clone())
        .await
        .unwrap();
    assert_eq!(
        names(&second),
        ["t", "b"],
        "the previous bucket is still shown"
    );
    assert!(second.skipped.is_empty());
    let [stale] = second.stale.as_slice() else {
        panic!("{:?}", second.stale);
    };
    assert_eq!(
        (stale.kind.as_str(), &stale.reason),
        ("Bucket", &crate::overview::SkipReason::TimedOut)
    );
    assert!(second.retained.contains("m.io", "Bucket"));

    let cold = runtime::load_overview(&kubernetes, Scope::default(), Retained::default())
        .await
        .unwrap();
    assert_eq!(
        names(&cold),
        ["t"],
        "with nothing retained the kind is simply missing"
    );
    assert_eq!(cold.skipped.len(), 1);
    assert!(cold.stale.is_empty());

    referenced.store(false, Ordering::SeqCst);
    hangs.store(false, Ordering::SeqCst);
    let pruned = runtime::load_overview(&kubernetes, Scope::default(), second.retained)
        .await
        .unwrap();
    assert!(!pruned.retained.contains("m.io", "Bucket"));
    assert!(pruned.retained.contains("x.io", "Top"));
}

/// A cluster whose bucket list answers per `bucket_status` (0 is fine) and whose `/api`
/// answers per `core_status` (0 is fine). The XR references a Bucket and a ConfigMap.
fn two_group_cluster(
    bucket_status: Arc<std::sync::atomic::AtomicU16>,
    core_status: Arc<std::sync::atomic::AtomicU16>,
) -> FakeApi {
    let named = json!({"kind": "APIGroupDiscoveryList", "items": [
        {"metadata": {"name": "x.io"}, "versions": [{"version": "v1", "resources": [
            {"resource": "tops", "responseKind": {"kind": "Top"}, "scope": "Namespaced",
             "categories": ["composite"]}]}]},
        {"metadata": {"name": "m.io"}, "versions": [{"version": "v1", "resources": [
            {"resource": "buckets", "responseKind": {"kind": "Bucket"}, "scope": "Namespaced"}]}]},
    ]});
    let core = json!({"kind": "APIGroupDiscoveryList", "items": [
        {"versions": [{"version": "v1", "resources": [
            {"resource": "configmaps", "responseKind": {"kind": "ConfigMap"}, "scope": "Namespaced"}]}]},
    ]});
    let failure = |code: u16| {
        Reply::Json(
            code,
            json!({"kind": "Status", "apiVersion": "v1", "status": "Failure",
            "message": "nope", "reason": "Failure", "code": code}),
        )
    };
    let conditions = json!({"conditions": [
        {"type": "Ready", "status": "True"}, {"type": "Synced", "status": "True"}]});
    FakeApi::new(move |uri, _| match uri.path() {
        "/apis" => Reply::Json(200, named.clone()),
        "/api" => match core_status.load(Ordering::SeqCst) {
            0 => Reply::Json(200, core.clone()),
            code => failure(code),
        },
        "/apis/x.io/v1/tops" => Reply::Json(
            200,
            json!({"apiVersion": "x.io/v1", "kind": "TopList", "metadata": {}, "items": [{
                "metadata": {"name": "t", "namespace": "ns", "uid": "t-uid"},
                "spec": {"compositionRef": {"name": "c"}, "crossplane": {"resourceRefs": [
                    {"apiVersion": "m.io/v1", "kind": "Bucket", "name": "b", "namespace": "ns"},
                    {"apiVersion": "v1", "kind": "ConfigMap", "name": "cm", "namespace": "ns"}]}},
                "status": conditions.clone(),
            }]}),
        ),
        "/apis/m.io/v1/buckets" => match bucket_status.load(Ordering::SeqCst) {
            0 => Reply::Json(
                200,
                json!({"apiVersion": "m.io/v1", "kind": "BucketList", "metadata": {}, "items": [{
                    "metadata": {"name": "b", "namespace": "ns", "uid": "b-uid"},
                    "status": conditions.clone()}]}),
            ),
            code => failure(code),
        },
        "/api/v1/configmaps" => Reply::Json(
            200,
            json!({"apiVersion": "v1", "kind": "ConfigMapList", "metadata": {}, "items": [{
                "metadata": {"name": "cm", "namespace": "ns", "uid": "cm-uid"}}]}),
        ),
        _ => failure(404),
    })
}

#[tokio::test(start_paused = true)]
async fn a_404_on_a_list_drops_the_retained_objects_instead_of_serving_them_stale() {
    let bucket = Arc::new(std::sync::atomic::AtomicU16::new(0));
    let core = Arc::new(std::sync::atomic::AtomicU16::new(0));
    let kubernetes = Kubernetes::for_tests(two_group_cluster(bucket.clone(), core).client(), "c");
    let first = runtime::load_overview(&kubernetes, Scope::default(), Retained::default())
        .await
        .unwrap();
    assert_eq!(names(&first), ["t", "b", "cm"]);
    assert!(first.retained.contains("m.io", "Bucket"));

    bucket.store(404, Ordering::SeqCst);
    let second = runtime::load_overview(&kubernetes, Scope::default(), first.retained)
        .await
        .unwrap();
    assert_eq!(
        names(&second),
        ["t", "cm"],
        "a deleted CRD's objects are gone"
    );
    assert!(second.stale.is_empty());
    let [skipped] = second.skipped.as_slice() else {
        panic!("{:?}", second.skipped);
    };
    assert!(matches!(
        skipped.reason,
        crate::overview::SkipReason::Gone(_)
    ));
    assert!(!second.retained.contains("m.io", "Bucket"));
}

#[tokio::test(start_paused = true)]
async fn a_flaky_core_discovery_keeps_the_core_children_of_the_previous_load() {
    let bucket = Arc::new(std::sync::atomic::AtomicU16::new(0));
    let core = Arc::new(std::sync::atomic::AtomicU16::new(0));
    let kubernetes = Kubernetes::for_tests(two_group_cluster(bucket, core.clone()).client(), "c");
    let first = runtime::load_overview(&kubernetes, Scope::default(), Retained::default())
        .await
        .unwrap();
    assert_eq!(names(&first), ["t", "b", "cm"]);

    core.store(500, Ordering::SeqCst);
    let second = runtime::load_overview(&kubernetes, Scope::default(), first.retained)
        .await
        .unwrap();
    assert_eq!(
        names(&second),
        ["t", "b", "cm"],
        "the ConfigMap does not vanish"
    );
    assert!(second.skipped.is_empty(), "{:?}", second.skipped);
    let [stale] = second.stale.as_slice() else {
        panic!("{:?}", second.stale);
    };
    assert_eq!(
        (stale.kind.as_str(), &stale.reason),
        (
            "ConfigMap",
            &crate::overview::SkipReason::CoreDiscoveryFailed
        )
    );
    assert_eq!(second.retained.stale_loads("", "ConfigMap"), Some(1));

    let cold = runtime::load_overview(&kubernetes, Scope::default(), Default::default())
        .await
        .unwrap();
    assert_eq!(names(&cold), ["t", "b"]);
    assert_eq!(cold.skipped.len(), 1);
    assert_eq!(
        cold.skipped[0].reason.text(),
        "core API discovery failed",
        "not misreported as kind not served"
    );
}

#[tokio::test(start_paused = true)]
async fn a_group_with_a_failed_type_gets_no_xr_count_but_a_restored_one_does() {
    let status = Arc::new(std::sync::atomic::AtomicU16::new(0));
    let discovery = json!({"kind": "APIGroupDiscoveryList", "items": [
        {"metadata": {"name": "x.io"}, "versions": [{"version": "v1", "resources": [
            {"resource": "tops", "responseKind": {"kind": "Top"}, "scope": "Namespaced",
             "categories": ["composite"]},
            {"resource": "others", "responseKind": {"kind": "Other"}, "scope": "Namespaced",
             "categories": ["composite"]}]}]},
    ]});
    let fake = {
        let status = status.clone();
        FakeApi::new(move |uri, _| match uri.path() {
            "/apis" => Reply::Json(200, discovery.clone()),
            "/apis/x.io/v1/tops" => Reply::Json(
                200,
                json!({"apiVersion": "x.io/v1", "kind": "TopList", "metadata": {}, "items": [{
                    "metadata": {"name": "t", "namespace": "ns", "uid": "t-uid"},
                    "spec": {"compositionRef": {"name": "c"}},
                    "status": {"conditions": [
                        {"type": "Ready", "status": "True"}, {"type": "Synced", "status": "True"}]}}]}),
            ),
            "/apis/x.io/v1/others" => match status.load(Ordering::SeqCst) {
                0 => Reply::Json(
                    200,
                    json!({"apiVersion": "x.io/v1", "kind": "OtherList", "metadata": {}, "items": []}),
                ),
                code => Reply::Json(
                    code,
                    json!({"kind": "Status", "code": code, "message": "x"}),
                ),
            },
            _ => Reply::Json(404, json!({})),
        })
    };
    let kubernetes = Kubernetes::for_tests(fake.client(), "c");
    let clean = runtime::load_overview(&kubernetes, Scope::default(), Retained::default())
        .await
        .unwrap();
    assert_eq!((clean.groups[0].types, clean.groups[0].xrs), (2, Some(1)));

    status.store(404, Ordering::SeqCst);
    let gone = runtime::load_overview(&kubernetes, Scope::default(), clean.retained.clone())
        .await
        .unwrap();
    assert_eq!(
        (gone.groups[0].types, gone.groups[0].xrs),
        (2, None),
        "a plausible undercount is worse than none"
    );

    status.store(503, Ordering::SeqCst);
    let restored = runtime::load_overview(&kubernetes, Scope::default(), clean.retained)
        .await
        .unwrap();
    assert_eq!(
        (restored.groups[0].types, restored.groups[0].xrs),
        (2, Some(1)),
        "a type restored from retained objects counts"
    );
}

#[tokio::test(start_paused = true)]
async fn retained_objects_are_the_snapshots_own_arcs_not_deep_copies() {
    let hangs = Arc::new(AtomicBool::new(false));
    let referenced = Arc::new(AtomicBool::new(true));
    let kubernetes = Kubernetes::for_tests(cluster(hangs, referenced).client(), "c");
    let load = runtime::load_overview(&kubernetes, Scope::default(), Retained::default())
        .await
        .unwrap();
    let node = load
        .snapshot
        .nodes
        .iter()
        .find(|node| node.identity.name == "b")
        .unwrap();
    let kept = load.retained.objects("m.io", "Bucket").unwrap();
    assert_eq!(kept.len(), 1);
    assert!(Arc::ptr_eq(&kept[0], &node.object), "no deep copy was made");
    assert_eq!(
        Arc::strong_count(&node.object),
        2,
        "the snapshot and Retained, nothing else"
    );
    for top in load.retained.objects("x.io", "Top").unwrap() {
        assert_eq!(Arc::strong_count(top), 2);
    }
}
