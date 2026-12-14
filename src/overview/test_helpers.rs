use serde_json::{Value, json};

use super::*;
use crate::model::TraceNode;

pub(in crate::overview) fn build(objects: Vec<Value>, scope: &Scope) -> Forest {
    build_forest(objects, Vec::new(), Vec::new(), scope)
}

pub(in crate::overview) fn resource(
    group: &str,
    kind: &str,
    version: &str,
    categories: &[&str],
) -> DiscoveredResource {
    DiscoveredResource {
        group: group.into(),
        version: version.into(),
        kind: kind.into(),
        plural: format!("{}s", kind.to_lowercase()),
        namespaced: true,
        categories: categories.iter().map(|name| (*name).into()).collect(),
    }
}

pub(in crate::overview) fn xr(
    group: &str,
    kind: &str,
    namespace: Option<&str>,
    name: &str,
    refs: &[Value],
) -> Value {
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

pub(in crate::overview) fn reference(
    group: &str,
    kind: &str,
    namespace: Option<&str>,
    name: &str,
) -> Value {
    let mut value = json!({ "apiVersion": format!("{group}/v1"), "kind": kind, "name": name });
    if let Some(namespace) = namespace {
        value["namespace"] = json!(namespace);
    }
    value
}

pub(in crate::overview) fn name(node: &TraceNode) -> &str {
    node.object["metadata"]["name"].as_str().unwrap()
}

pub(in crate::overview) fn names(nodes: &[TraceNode]) -> Vec<&str> {
    nodes.iter().map(name).collect()
}

pub(in crate::overview) fn scope(entries: &[&str]) -> Scope {
    Scope::parse(
        &entries
            .iter()
            .map(|entry| (*entry).to_owned())
            .collect::<Vec<_>>(),
    )
    .unwrap()
}

pub(in crate::overview) fn discovery_fixture() -> Value {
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

pub(in crate::overview) fn mr(
    group: &str,
    kind: &str,
    namespace: Option<&str>,
    name: &str,
) -> Value {
    let mut metadata = json!({ "name": name });
    if let Some(namespace) = namespace {
        metadata["namespace"] = json!(namespace);
    }
    json!({ "apiVersion": format!("{group}/v1"), "kind": kind, "metadata": metadata })
}

pub(in crate::overview) fn xr_type(group: &str, kind: &str) -> XrType {
    XrType {
        group: group.into(),
        version: "v1".into(),
        kind: kind.into(),
        plural: format!("{}s", kind.to_lowercase()),
        namespaced: true,
    }
}
