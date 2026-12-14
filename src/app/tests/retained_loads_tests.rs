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

    let first = runtime::load_overview(&kubernetes, Scope::default(), Retained::new())
        .await
        .unwrap();
    assert_eq!(names(&first), ["t", "b"]);
    assert!(first.skipped.is_empty() && first.stale.is_empty());
    assert!(
        first
            .retained
            .contains_key(&("m.io".to_owned(), "Bucket".to_owned()))
    );
    assert!(
        first
            .retained
            .contains_key(&("x.io".to_owned(), "Top".to_owned()))
    );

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
        (stale.kind.as_str(), stale.reason.as_str()),
        ("Bucket", "timed out after 15s")
    );
    assert!(
        second
            .retained
            .contains_key(&("m.io".to_owned(), "Bucket".to_owned()))
    );

    let cold = runtime::load_overview(&kubernetes, Scope::default(), Retained::new())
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
    assert!(
        !pruned
            .retained
            .contains_key(&("m.io".to_owned(), "Bucket".to_owned()))
    );
    assert!(
        pruned
            .retained
            .contains_key(&("x.io".to_owned(), "Top".to_owned()))
    );
}
