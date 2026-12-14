use super::*;

fn matches_query(node: &ProjectedNode, query: &str) -> bool {
    NodeQuery::parse(&query.to_lowercase()).matches(node)
}

const TRACE: &str = r#"{
  "object": {"apiVersion":"example.io/v1","kind":"Root","metadata":{"name":"root"}},
  "children": [{"object": {"apiVersion":"v1","kind":"Secret","metadata":{"name":"child","namespace":"default"},"status":{"conditions":[{"type":"Ready","status":"False","reason":"Waiting"},{"type":"Synced","status":"True"}]}}}]
}"#;

fn condition_object(kind: &str, name: &str, status: &str, reason: Option<&str>) -> Value {
    serde_json::json!({
        "apiVersion": "example.io/v1",
        "kind": kind,
        "metadata": {"name": name},
        "status": {"conditions": [{"type": "Ready", "status": status, "reason": reason}]}
    })
}

fn healthy_object(kind: &str, name: &str) -> Value {
    condition_object(kind, name, "True", None)
}

#[test]
#[ignore = "timing benchmark; run with --release -- --ignored --nocapture"]
fn visible_indices_timing_on_large_snapshot() {
    let root = crate::test_support::synthetic_trace(5, 7, false);
    let snapshot = Snapshot::project(serde_json::from_value::<TraceNode>(root).unwrap()).unwrap();
    println!("nodes: {}", snapshot.nodes.len());
    let collapsed = HashSet::new();
    let excluded = HashSet::new();
    for (label, filter) in [
        ("no filter", None),
        ("~1% text", Some("hit-")),
        ("~50% text", Some("unready")),
    ] {
        let mut visible = 0;
        crate::test_support::bench_avg(label, 20, || {
            visible = snapshot
                .visible_indices(&collapsed, &excluded, filter, None, HealthFilter::All, None)
                .len();
        });
        println!("  visible {visible}");
    }
}

#[test]
fn projects_depth_first_with_core_identity() {
    let snapshot = Snapshot::parse(TRACE.as_bytes()).unwrap();
    assert_eq!(snapshot.nodes.len(), 2);
    assert_eq!(snapshot.nodes[1].depth, 1);
    assert_eq!(snapshot.nodes[1].identity.to_string(), "Secret/child");
    assert_eq!(snapshot.nodes[1].health, Health::Unhealthy);
    assert_eq!(snapshot.nodes[1].status, "Unready");
    assert_eq!(
        snapshot.nodes[1].status_details.as_deref(),
        Some("Ready=False\nWaiting")
    );
}

#[test]
fn filter_retains_ancestors() {
    let snapshot = Snapshot::parse(TRACE.as_bytes()).unwrap();
    let visible = snapshot.visible_indices(
        &HashSet::new(),
        &HashSet::new(),
        Some("kind:secret"),
        None,
        HealthFilter::All,
        None,
    );
    assert_eq!(visible, vec![0, 1]);
}

#[test]
fn kind_filter_only_retains_exact_kind_matches() {
    let snapshot = Snapshot::parse(TRACE.as_bytes()).unwrap();
    let kind = ResourceKind {
        group: String::new(),
        kind: "Secret".into(),
    };
    let visible = snapshot.visible_indices(
        &HashSet::new(),
        &HashSet::new(),
        None,
        Some(&kind),
        HealthFilter::All,
        None,
    );
    assert_eq!(visible, vec![1]);
}

#[test]
fn kind_filter_does_not_restore_non_matching_text_filter_ancestors() {
    let snapshot = Snapshot::parse(TRACE.as_bytes()).unwrap();
    let kind = ResourceKind {
        group: String::new(),
        kind: "Secret".into(),
    };
    let visible = snapshot.visible_indices(
        &HashSet::new(),
        &HashSet::new(),
        Some("kind:secret"),
        Some(&kind),
        HealthFilter::All,
        None,
    );
    assert_eq!(visible, vec![1]);
}

#[test]
fn health_filter_retains_ancestors_and_treats_nonhealthy_states_as_unhealthy() {
    let trace = serde_json::json!({
        "object": healthy_object("Root", "root"),
        "children": [
            {
                "object": healthy_object("Branch", "branch"),
                "children": [{
                    "object": condition_object("Broken", "broken", "False", None)
                }]
            },
            {"object": condition_object("Warning", "warning", "False", Some("Warning"))},
            {"object": {"apiVersion":"example.io/v1","kind":"Unknown","metadata":{"name":"unknown"}}},
            {"object": healthy_object("Healthy", "healthy")}
        ]
    });
    let snapshot = Snapshot::parse(trace.to_string().as_bytes()).unwrap();
    let collapsed = HashSet::from([snapshot.nodes[0].identity.clone()]);

    let unhealthy = snapshot.visible_indices(
        &collapsed,
        &HashSet::new(),
        None,
        None,
        HealthFilter::Unhealthy,
        None,
    );
    let healthy = snapshot.visible_indices(
        &HashSet::new(),
        &HashSet::new(),
        None,
        None,
        HealthFilter::Healthy,
        None,
    );

    assert_eq!(unhealthy, vec![0, 1, 2, 3, 4]);
    assert_eq!(healthy, vec![0, 1, 5]);
}

#[test]
fn health_filter_combines_with_kind_before_retaining_ancestors() {
    let snapshot = Snapshot::parse(TRACE.as_bytes()).unwrap();
    let kind = ResourceKind {
        group: String::new(),
        kind: "Secret".into(),
    };

    let visible = snapshot.visible_indices(
        &HashSet::new(),
        &HashSet::new(),
        None,
        Some(&kind),
        HealthFilter::Unhealthy,
        None,
    );

    assert_eq!(visible, vec![0, 1]);
}

#[test]
fn excluded_kind_hides_its_entire_subtree() {
    let snapshot = Snapshot::parse(
        br#"{
            "object":{"apiVersion":"example.io/v1","kind":"Root","metadata":{"name":"root"}},
            "children":[
                {"object":{"apiVersion":"protection.crossplane.io/v1beta1","kind":"Usage","metadata":{"name":"usage"}},"children":[
                    {"object":{"apiVersion":"v1","kind":"Secret","metadata":{"name":"hidden-child"}}}
                ]},
                {"object":{"apiVersion":"v1","kind":"ConfigMap","metadata":{"name":"visible-sibling"}}}
            ]
        }"#,
    )
    .unwrap();
    let excluded = HashSet::from([ResourceKind {
        group: "protection.crossplane.io".into(),
        kind: "Usage".into(),
    }]);

    let visible = snapshot.visible_indices(
        &HashSet::new(),
        &excluded,
        None,
        None,
        HealthFilter::All,
        None,
    );

    assert_eq!(visible, vec![0, 3]);
}

#[test]
fn excluded_kind_is_scoped_by_api_group() {
    let snapshot = Snapshot::parse(
        br#"{
            "object":{"apiVersion":"example.io/v1","kind":"Root","metadata":{"name":"root"}},
            "children":[
                {"object":{"apiVersion":"protection.crossplane.io/v1beta1","kind":"Usage","metadata":{"name":"hidden"}}},
                {"object":{"apiVersion":"other.example.io/v1","kind":"Usage","metadata":{"name":"visible"}}}
            ]
        }"#,
    )
    .unwrap();
    let excluded = HashSet::from([ResourceKind {
        group: "protection.crossplane.io".into(),
        kind: "Usage".into(),
    }]);

    let visible = snapshot.visible_indices(
        &HashSet::new(),
        &excluded,
        None,
        None,
        HealthFilter::All,
        None,
    );

    assert_eq!(visible, vec![0, 2]);
}

#[test]
fn synced_failure_takes_priority_over_ready_failure() {
    let snapshot = Snapshot::parse(
        br#"{"object":{"apiVersion":"example.io/v1","kind":"Root","metadata":{"name":"root"},"status":{"conditions":[{"type":"Synced","status":"False","reason":"SyncFailed","message":"cannot connect"},{"type":"Ready","status":"False","reason":"NotReady"}]}}}"#,
    )
    .unwrap();
    assert_eq!(snapshot.nodes[0].status, "Error");
    assert_eq!(
        snapshot.nodes[0].status_details.as_deref(),
        Some("Synced=False\nSyncFailed: cannot connect\n\nReady=False\nNotReady")
    );
}

#[test]
fn problem_labels_and_details_cover_missing_messages_and_package_conditions() {
    for (kind, conditions, expected_status, expected_details) in [
        (
            "Resource",
            serde_json::json!([{"type":"Ready","status":"False"}]),
            "Unready",
            "Ready=False\nNo reason or message reported.",
        ),
        (
            "Resource",
            serde_json::json!([{"type":"Synced","status":"Unknown"}]),
            "Unknown",
            "Synced=Unknown\nNo reason or message reported.",
        ),
        (
            "Provider",
            serde_json::json!([{"type":"Installed","status":"False","reason":"InstallFailed"},{"type":"Healthy","status":"False","reason":"UnhealthyPackage"}]),
            "Error",
            "Installed=False\nInstallFailed\n\nHealthy=False\nUnhealthyPackage",
        ),
        (
            "ProviderRevision",
            serde_json::json!([{"type":"RevisionHealthy","status":"False","message":"runtime failed"}]),
            "Unready",
            "RevisionHealthy=False\nruntime failed",
        ),
        (
            "ConfigurationRevision",
            serde_json::json!([{"type":"Healthy","status":"False","reason":"UnhealthyPackageRevision"}]),
            "Unready",
            "Healthy=False\nUnhealthyPackageRevision",
        ),
    ] {
        let group = if kind == "Resource" {
            "example.io/v1"
        } else {
            "pkg.crossplane.io/v1"
        };
        let trace = serde_json::json!({"object":{"apiVersion":group,"kind":kind,"metadata":{"name":"example"},"status":{"conditions":conditions}}});
        let snapshot = Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap();
        assert_eq!(snapshot.nodes[0].status, expected_status);
        assert_eq!(
            snapshot.nodes[0].status_details.as_deref(),
            Some(expected_details)
        );
    }
}

#[test]
fn missing_conditions_are_not_errors_and_healthy_details_stay_in_status() {
    let snapshot = Snapshot::parse(TRACE.as_bytes()).unwrap();
    assert_eq!(snapshot.nodes[0].status, "-");
    assert!(snapshot.nodes[0].status_details.is_none());
    let trace = serde_json::json!({"object": healthy_object("Resource", "example")});
    let snapshot = Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap();
    assert_eq!(snapshot.nodes[0].status, "Ready");
    assert!(snapshot.nodes[0].status_details.is_none());
}

#[test]
fn deleting_keeps_trace_and_condition_details_searchable_and_safe() {
    let trace = serde_json::json!({
        "object":{"apiVersion":"v1","kind":"ConfigMap","metadata":{"name":"example","deletionTimestamp":"2026-09-20T08:49:00Z"},"status":{"conditions":[{"type":"Ready","status":"False","reason":"Waiting","message":"first line\nsecond line\u{1b}[31m\u{202e}"}]}},
        "error":{"message":"access denied"}
    });
    let snapshot = Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap();
    let node = &snapshot.nodes[0];
    assert_eq!(node.status, "Deleting");
    let details = node.status_details.as_deref().unwrap();
    assert!(details.contains("Error: access denied"));
    assert!(details.contains("Waiting: first line\nsecond line\\x1b[31m\\u{202E}"));
    for query in ["access denied", "status:waiting", "status:deleting"] {
        assert!(matches_query(node, query));
    }
    assert!(!matches_query(node, "status:absent"));
}

#[test]
fn deleting_resource_shows_full_status_even_without_problem_conditions() {
    let snapshot = Snapshot::parse(
        br#"{"object":{"apiVersion":"protection.crossplane.io/v1beta1","kind":"Usage","metadata":{"name":"example","deletionTimestamp":"2026-10-19T07:44:28Z"},"status":{"conditions":[{"type":"Terminating","status":"True","reason":"InUse","message":"Blocking deletion while usages still exist","lastTransitionTime":"2026-10-19T07:44:28Z"}],"users":2}}}"#,
    )
    .unwrap();
    let node = &snapshot.nodes[0];
    assert_eq!(node.status, "Deleting");
    let details = node.status_details.as_deref().unwrap();
    assert!(details.starts_with("Deleting since 2026-10-19T07:44:28Z\nStatus:\n"));
    assert!(details.contains("Blocking deletion while usages still exist"));
    assert!(details.contains("type: Terminating"));
    assert!(details.contains("users: 2"));
}

#[test]
fn deleting_resource_without_status_still_has_details() {
    let snapshot = Snapshot::parse(
        br#"{"object":{"apiVersion":"v1","kind":"ConfigMap","metadata":{"name":"example","deletionTimestamp":"2026-10-19T07:44:28Z"}}}"#,
    )
    .unwrap();
    assert_eq!(
        snapshot.nodes[0].status_details.as_deref(),
        Some("Deleting since 2026-10-19T07:44:28Z\nNo status reported.")
    );
}

#[test]
fn generic_resource_with_ready_true_and_no_synced_is_healthy() {
    let snapshot = Snapshot::parse(
        br#"{"object":{"apiVersion":"external-secrets.io/v1beta1","kind":"ExternalSecret","metadata":{"name":"credentials"},"status":{"conditions":[{"type":"Ready","status":"True","reason":"SecretSynced","message":"Secret was synced"}]}}}"#,
    )
    .unwrap();
    let node = &snapshot.nodes[0];
    assert_eq!(node.health, Health::Healthy);
    assert_eq!(node.ready, Some(true));
    assert_eq!(node.synced, None);
    assert_eq!(node.status, "SecretSynced: Secret was synced");
}

#[test]
fn generic_resource_with_synced_true_and_no_ready_is_healthy() {
    let snapshot = Snapshot::parse(
        br#"{"object":{"apiVersion":"example.io/v1","kind":"SyncOnly","metadata":{"name":"example"},"status":{"conditions":[{"type":"Synced","status":"True","reason":"ReconcileSuccess"}]}}}"#,
    )
    .unwrap();
    assert_eq!(snapshot.nodes[0].health, Health::Healthy);
    assert_eq!(snapshot.nodes[0].status, "ReconcileSuccess");
}

#[test]
fn warning_reason_uses_warning_health() {
    let snapshot = Snapshot::parse(
        br#"{"object":{"apiVersion":"example.io/v1","kind":"Resource","metadata":{"name":"example"},"status":{"conditions":[{"type":"Ready","status":"False","reason":"Warning","message":"Needs attention"}]}}}"#,
    )
    .unwrap();
    let node = &snapshot.nodes[0];
    assert_eq!(node.health, Health::Warning);
    assert_eq!(node.status, "Warning");
    assert_eq!(
        node.status_details.as_deref(),
        Some("Ready=False\nWarning: Needs attention")
    );
}

#[test]
fn unknown_reason_uses_neutral_health() {
    let snapshot = Snapshot::parse(
        br#"{"object":{"apiVersion":"example.io/v1","kind":"Resource","metadata":{"name":"example"},"status":{"conditions":[{"type":"Ready","status":"False","reason":"Unknown","message":"State unavailable"}]}}}"#,
    )
    .unwrap();
    let node = &snapshot.nodes[0];
    assert_eq!(node.health, Health::Unknown);
    assert_eq!(node.status, "Unknown");
    assert_eq!(
        node.status_details.as_deref(),
        Some("Ready=False\nUnknown: State unavailable")
    );
}

#[test]
fn deleting_resource_is_unhealthy_even_when_conditions_are_true() {
    let snapshot = Snapshot::parse(
        br#"{"object":{"apiVersion":"protection.crossplane.io/v1beta1","kind":"Usage","metadata":{"name":"example","deletionTimestamp":"2026-09-20T08:49:00Z"},"status":{"conditions":[{"type":"Ready","status":"True","reason":"Available"}]}}}"#,
    )
    .unwrap();
    let node = &snapshot.nodes[0];
    assert_eq!(node.health, Health::Unhealthy);
    assert_eq!(node.status, "Deleting");
}

#[test]
fn trace_error_is_unhealthy_even_when_conditions_are_true() {
    let snapshot = Snapshot::parse(
        br#"{"object":{"apiVersion":"v1","kind":"ConfigMap","metadata":{"name":"example"},"status":{"conditions":[{"type":"Ready","status":"True"}]}},"error":{"ErrStatus":{"message":"not found"}}}"#,
    )
    .unwrap();
    let node = &snapshot.nodes[0];
    assert_eq!(node.health, Health::Unhealthy);
    assert_eq!(node.status, "Error");
    assert_eq!(node.status_details.as_deref(), Some("Error: not found"));
}

#[test]
fn not_found_trace_error_is_neutral_during_disappearance() {
    let snapshot = Snapshot::parse(
        br#"{"object":{"apiVersion":"v1","kind":"ConfigMap","metadata":{"name":"example"}},"error":{"ErrStatus":{"code":404,"reason":"NotFound","message":"configmaps \"example\" not found"}}}"#,
    )
    .unwrap();
    let node = &snapshot.nodes[0];
    assert_eq!(node.health, Health::Unknown);
    assert_eq!(node.status, "Deleted");
    assert_eq!(
        node.status_details.as_deref(),
        Some("Error: configmaps \"example\" not found")
    );
}

#[test]
fn access_denied_trace_errors_are_warnings_with_readable_details() {
    for (error, status, summary) in [
        (
            serde_json::json!({"ErrStatus":{"code":403,"reason":"Forbidden","message":"secrets \"x\" is forbidden"}}),
            "Forbidden",
            "Access denied: you are not permitted to read this Secret in namespace ns.",
        ),
        (
            serde_json::json!({"reason":"Forbidden","message":"secrets \"x\" is forbidden"}),
            "Forbidden",
            "Access denied: you are not permitted to read this Secret in namespace ns.",
        ),
        (
            serde_json::json!({"errStatus":{"code":401,"message":"secrets \"x\" is forbidden"}}),
            "Unauthorized",
            "Authentication failed: credentials were rejected reading this Secret in namespace ns.",
        ),
    ] {
        let trace = serde_json::json!({"object":{"apiVersion":"v1","kind":"Secret","metadata":{"name":"x","namespace":"ns"}},"error":error});
        let snapshot = Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap();
        let node = &snapshot.nodes[0];
        assert_eq!(node.status, status);
        assert_eq!(node.health, Health::Warning);
        assert_eq!(
            node.status_details.as_deref(),
            Some(format!("{summary}\n\nsecrets \"x\" is forbidden").as_str())
        );
        assert!(matches_query(
            node,
            &format!("status:{}", status.to_lowercase())
        ));
    }
}

#[test]
fn trace_status_error_displays_its_message_or_reason_instead_of_json() {
    for (error, expected) in [
        (
            r#"{"ErrStatus":{"apiVersion":"v1","code":404,"message":"configmaps \"missing\" not found","reason":"NotFound","status":"Failure"}}"#,
            "Error: configmaps \"missing\" not found",
        ),
        (
            r#"{"ErrStatus":{"code":404,"reason":"NotFound"}}"#,
            "Error: NotFound",
        ),
    ] {
        let trace = format!(
            r#"{{"object":{{"apiVersion":"v1","kind":"ConfigMap","metadata":{{"name":"missing"}}}},"error":{error}}}"#
        );
        let snapshot = Snapshot::parse(trace.as_bytes()).unwrap();
        assert_eq!(snapshot.nodes[0].status, "Deleted");
        assert_eq!(snapshot.nodes[0].status_details.as_deref(), Some(expected));
    }
}

#[test]
fn deleted_status_uses_structured_errors_and_preserves_deleting_precedence() {
    for error in [
        serde_json::json!({"code":404,"message":"object missing"}),
        serde_json::json!({"reason":"NotFound","message":"object missing"}),
        serde_json::json!({"ErrStatus":{"code":404,"message":"object missing"}}),
        serde_json::json!({"ErrStatus":{"reason":"NotFound","message":"object missing"}}),
        serde_json::json!({"errStatus":{"code":404,"message":"object missing"}}),
        serde_json::json!({"errStatus":{"reason":"NotFound","message":"object missing"}}),
    ] {
        let mut trace = serde_json::json!({"object":{"apiVersion":"v1","kind":"ConfigMap","metadata":{"name":"example"}},"error":error});
        let snapshot = Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap();
        let node = &snapshot.nodes[0];
        assert_eq!(node.status, "Deleted");
        assert_eq!(node.health, Health::Unknown);
        assert_eq!(
            node.status_details.as_deref(),
            Some("Error: object missing")
        );
        assert!(matches_query(node, "status:deleted"));
        assert!(matches_query(node, "status:object missing"));

        trace["object"]["metadata"]["deletionTimestamp"] =
            serde_json::json!("2026-09-20T08:49:00Z");
        let snapshot = Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap();
        assert_eq!(snapshot.nodes[0].status, "Deleting");
        assert_eq!(snapshot.nodes[0].health, Health::Unhealthy);
        let details = snapshot.nodes[0].status_details.as_deref().unwrap();
        assert!(details.starts_with("Error: object missing\n\nDeleting since "));
    }
}

#[test]
fn creating_status_uses_false_readiness_reason_without_hiding_failures() {
    for (ready, reason, synced, trace_error, expected) in [
        ("False", "Creating", None, false, "Creating"),
        ("False", "Creating", Some("True"), false, "Creating"),
        ("False", "Creating", Some("False"), false, "Error"),
        ("False", "Creating", None, true, "Error"),
        ("False", "Waiting", None, false, "Unready"),
        ("Unknown", "Creating", None, false, "Unknown"),
        (
            "True",
            "Creating",
            None,
            false,
            "Creating: Unready resources: child",
        ),
    ] {
        let mut conditions = vec![
            serde_json::json!({"type":"Ready","status":ready,"reason":reason,"message":"Unready resources: child"}),
        ];
        if let Some(synced) = synced {
            conditions.push(serde_json::json!({"type":"Synced","status":synced,"reason":"ReconcileError","message":"cannot connect"}));
        }
        let mut trace = serde_json::json!({"object":{"apiVersion":"example.io/v1","kind":"Resource","metadata":{"name":"example"},"status":{"conditions":conditions}}});
        if trace_error {
            trace["error"] = serde_json::json!({"message":"access denied"});
        }
        let snapshot = Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap();
        let node = &snapshot.nodes[0];
        assert_eq!(node.status, expected);
        if ready == "False" {
            assert_eq!(node.health, Health::Unhealthy);
            assert!(
                node.status_details
                    .as_deref()
                    .unwrap()
                    .contains(&format!("Ready=False\n{reason}: Unready resources: child"))
            );
            assert!(matches_query(node, "status:unready resources: child"));
        } else if ready == "True" {
            assert_eq!(node.health, Health::Healthy);
            assert!(node.status_details.is_none());
        }
    }
}

#[test]
fn package_revision_uses_healthy_condition_and_image_tag() {
    let snapshot = Snapshot::parse(
        br#"{"object":{"apiVersion":"pkg.crossplane.io/v1","kind":"ProviderRevision","metadata":{"name":"provider-abc"},"spec":{"image":"xpkg.example/provider:v1.2.3","desiredState":"Active"},"status":{"conditions":[{"type":"RevisionHealthy","status":"True","reason":"HealthyPackageRevision"},{"type":"RuntimeHealthy","status":"True","reason":"Successful"},{"type":"RuntimeActive","status":"True","reason":"Active"}]}}}"#,
    )
    .unwrap();
    let node = &snapshot.nodes[0];
    assert_eq!(node.health, Health::Healthy);
    assert_eq!(node.status, "HealthyPackageRevision");
    assert_eq!(node.package.as_deref(), Some("xpkg.example/provider"));
    assert_eq!(node.version.as_deref(), Some("v1.2.3"));
    assert_eq!(node.state.as_deref(), Some("Active"));
}

#[test]
fn package_revision_accepts_legacy_healthy_condition() {
    let snapshot = Snapshot::parse(
        br#"{"object":{"apiVersion":"pkg.crossplane.io/v1","kind":"ConfigurationRevision","metadata":{"name":"configuration-abc"},"status":{"conditions":[{"type":"Healthy","status":"True","reason":"HealthyPackageRevision"}]}}}"#,
    )
    .unwrap();
    assert_eq!(snapshot.nodes[0].health, Health::Healthy);
}

#[test]
fn healthy_package_revision_ignores_installed_failure() {
    let snapshot = Snapshot::parse(br#"{"object":{"apiVersion":"pkg.crossplane.io/v1","kind":"ProviderRevision","metadata":{"name":"example"},"status":{"conditions":[{"type":"RevisionHealthy","status":"True","reason":"HealthyPackageRevision"},{"type":"Installed","status":"False","reason":"Irrelevant"}]}}}"#).unwrap();
    assert_eq!(snapshot.nodes[0].health, Health::Healthy);
    assert_eq!(snapshot.nodes[0].status, "HealthyPackageRevision");
    assert!(snapshot.nodes[0].status_details.is_none());
}

#[test]
fn explicit_unknown_conditions_are_unhealthy() {
    let snapshot = Snapshot::parse(
        br#"{"object":{"apiVersion":"example.io/v1","kind":"Root","metadata":{"name":"root"},"status":{"conditions":[{"type":"Ready","status":"Unknown"},{"type":"Synced","status":"Unknown"}]}}}"#,
    )
    .unwrap();
    assert_eq!(snapshot.nodes[0].health, Health::Unhealthy);
}

#[test]
fn api_version_is_not_part_of_stable_identity() {
    let one = Identity {
        group: "example.io".into(),
        version: "v1".into(),
        kind: "Widget".into(),
        namespace: Some("default".into()),
        name: "example".into(),
    };
    let two = Identity {
        version: "v2".into(),
        ..one.clone()
    };
    assert_eq!(one, two);
    let identities = HashSet::from([one]);
    assert!(identities.contains(&two));
}

#[test]
fn transition_time_omits_timezone() {
    let snapshot = Snapshot::parse(
        br#"{"object":{"apiVersion":"example.io/v1","kind":"Root","metadata":{"name":"root"},"status":{"conditions":[{"type":"Ready","status":"True","lastTransitionTime":"2026-09-19T14:04:00Z"},{"type":"Synced","status":"True"}]}}}"#,
    )
    .unwrap();
    let timestamp = snapshot.nodes[0].ready_last.as_deref().unwrap();
    assert!(chrono::NaiveDateTime::parse_from_str(timestamp, "%d %b %y %H:%M").is_ok());
    assert!(!timestamp.ends_with("UTC"));
}

fn root_node(api_version: &str, kind: &str, name: &str, ready: &str) -> TraceNode {
    TraceNode {
        object: serde_json::json!({
            "apiVersion": api_version,
            "kind": kind,
            "metadata": {"name": name},
            "status": {"conditions": [{"type": "Ready", "status": ready}]}
        }),
        error: None,
        children: Vec::new(),
        composite: None,
        context: false,
    }
}

fn forest() -> Snapshot {
    let mut parent = root_node("example.io/v1", "XDb", "db-b", "True");
    parent
        .children
        .push(root_node("example.io/v1", "Bucket", "child", "False"));
    Snapshot::project_forest(vec![
        root_node("example.io/v1", "XDb", "db-a", "True"),
        root_node("alpha.io/v1", "xcache", "cache", "True"),
        parent,
    ])
    .unwrap()
}

#[test]
fn forest_groups_roots_under_headers_ordered_by_kind_then_group() {
    let snapshot = forest();
    let shape: Vec<_> = snapshot
        .nodes
        .iter()
        .map(|node| {
            (
                node.role,
                node.identity.to_string(),
                node.depth,
                node.parent,
            )
        })
        .collect();
    assert_eq!(
        shape,
        [
            (NodeRole::Header, "xcache.alpha.io/".into(), 0, None),
            (
                NodeRole::Resource,
                "xcache.alpha.io/cache".into(),
                1,
                Some(0)
            ),
            (NodeRole::Header, "XDb.example.io/".into(), 0, None),
            (NodeRole::Resource, "XDb.example.io/db-a".into(), 1, Some(2)),
            (NodeRole::Resource, "XDb.example.io/db-b".into(), 1, Some(2)),
            (
                NodeRole::Resource,
                "Bucket.example.io/child".into(),
                2,
                Some(4)
            ),
        ]
    );
}

#[test]
fn forest_sets_sibling_flags_and_child_counts() {
    let snapshot = forest();
    let flags: Vec<_> = snapshot
        .nodes
        .iter()
        .map(|node| (node.is_last_child, node.child_count))
        .collect();
    assert_eq!(
        flags,
        [
            (false, 1),
            (true, 0),
            (true, 2),
            (false, 0),
            (true, 1),
            (true, 0)
        ]
    );
}

#[test]
fn forest_header_has_no_object_uid_or_status_and_rolls_up_worst_health() {
    let snapshot = forest();
    let header = &snapshot.nodes[2];
    assert_eq!(header.uid, None);
    assert!(header.object.is_null());
    assert!(header.status.is_empty());
    assert_eq!(header.identity.version, "");
    assert_eq!(header.resource_kind.to_string(), "XDb.example.io");
    assert_eq!(snapshot.nodes[0].health, Health::Healthy);
    assert_eq!(header.health, Health::Unhealthy);
    assert!(
        snapshot
            .nodes
            .iter()
            .filter(|node| node.role == NodeRole::Resource)
            .all(|node| node.uid.is_none() || node.depth > 0)
    );
}

#[test]
fn forest_duplicate_identity_is_rejected_across_the_forest() {
    let duplicate = Snapshot::project_forest(vec![
        root_node("example.io/v1", "XDb", "db", "True"),
        root_node("example.io/v2", "XDb", "db", "True"),
    ]);
    assert!(matches!(duplicate, Err(ModelError::DuplicateIdentity(_))));
}

#[test]
fn empty_forest_projects_an_empty_snapshot() {
    let snapshot = Snapshot::project_forest(Vec::new()).unwrap();
    assert!(snapshot.nodes.is_empty());
    assert!(snapshot.by_identity.is_empty());
}

#[test]
fn forest_header_matches_kind_and_group_text_only() {
    let snapshot = forest();
    let header = &snapshot.nodes[2];
    assert!(header.matches_text("xdb.example.io"));
    assert!(header.matches_text("example"));
    assert!(!header.matches_text("db-a"));
    assert!(!header.matches_text("ready"));
}

#[test]
fn forest_headers_collapse_and_stay_as_ancestors_of_health_matches() {
    let snapshot = forest();
    let excluded = HashSet::new();
    let collapsed = HashSet::from([snapshot.nodes[2].identity.clone()]);
    assert_eq!(
        snapshot.visible_indices(&collapsed, &excluded, None, None, HealthFilter::All, None),
        [0, 1, 2]
    );
    assert_eq!(
        snapshot.visible_indices(
            &HashSet::new(),
            &excluded,
            None,
            None,
            HealthFilter::Unhealthy,
            None
        ),
        [2, 4, 5]
    );
}

fn resuming_probe(
    kind: &str,
    api_version: &str,
    annotations: Value,
    conditions: Value,
    deleting: bool,
    trace_error: bool,
) -> ProjectedNode {
    let mut object = serde_json::json!({
        "apiVersion": api_version,
        "kind": kind,
        "metadata": {"name": "example", "annotations": annotations},
        "status": {"conditions": conditions}
    });
    if deleting {
        object["metadata"]["deletionTimestamp"] = serde_json::json!("2026-09-20T08:49:00Z");
    }
    let mut trace = serde_json::json!({ "object": object });
    if trace_error {
        trace["error"] = serde_json::json!({"message": "boom"});
    }
    Snapshot::parse(trace.to_string().as_bytes()).unwrap().nodes[0].clone()
}

fn synced_paused_reason() -> Value {
    serde_json::json!({"type":"Synced","status":"False","reason":"ReconcilePaused","message":"Reconciliation is paused"})
}

#[test]
fn unpaused_resource_with_reconcile_paused_reason_is_resuming_and_unknown() {
    let ready = serde_json::json!({"type":"Ready","status":"True"});
    for annotations in [
        serde_json::json!({}),
        serde_json::json!({"crossplane.io/paused": "false"}),
    ] {
        let node = resuming_probe(
            "Resource",
            "example.io/v1",
            annotations,
            serde_json::json!([synced_paused_reason(), ready]),
            false,
            false,
        );
        assert_eq!(node.status, "Resuming");
        assert_eq!(node.health, Health::Unknown);
        assert_eq!(node.synced, Some(false));
        assert!(!node.paused);
        assert!(matches_query(&node, "status:resuming"));
        assert!(
            node.status_details
                .as_deref()
                .unwrap()
                .contains("ReconcilePaused")
        );
    }
    let missing_ready = resuming_probe(
        "Resource",
        "example.io/v1",
        serde_json::json!({}),
        serde_json::json!([synced_paused_reason()]),
        false,
        false,
    );
    assert_eq!(missing_ready.status, "Resuming");
}

#[test]
fn resuming_rows_are_in_the_unhealthy_filter_with_other_unknown_rows() {
    let trace = serde_json::json!({
        "object": healthy_object("Root", "root"),
        "children": [{"object": {
            "apiVersion":"example.io/v1","kind":"Child","metadata":{"name":"child"},
            "status":{"conditions":[synced_paused_reason()]}
        }}]
    });
    let snapshot = Snapshot::parse(trace.to_string().as_bytes()).unwrap();
    let visible = |filter| {
        snapshot.visible_indices(&HashSet::new(), &HashSet::new(), None, None, filter, None)
    };
    assert_eq!(visible(HealthFilter::Unhealthy), vec![0, 1]);
    assert_eq!(visible(HealthFilter::Healthy), vec![0]);
}

#[test]
fn paused_resource_with_reconcile_paused_reason_keeps_its_error_status() {
    let node = resuming_probe(
        "Resource",
        "example.io/v1",
        serde_json::json!({"crossplane.io/paused": "true"}),
        serde_json::json!([synced_paused_reason(), {"type":"Ready","status":"True"}]),
        false,
        false,
    );
    assert!(node.paused);
    assert_eq!(node.status, "Error");
    assert_eq!(node.health, Health::Unhealthy);
}

#[test]
fn resuming_needs_reconcile_paused_to_be_the_only_problem() {
    let probe = |conditions: Value| {
        resuming_probe(
            "Resource",
            "example.io/v1",
            serde_json::json!({}),
            conditions,
            false,
            false,
        )
    };
    let failing_ready = probe(serde_json::json!([
        synced_paused_reason(),
        {"type":"Ready","status":"False","reason":"Waiting"}
    ]));
    assert_eq!(failing_ready.status, "Error");
    assert_eq!(failing_ready.health, Health::Unhealthy);

    let warning = probe(serde_json::json!([
        synced_paused_reason(),
        {"type":"Ready","status":"True","reason":"Warning"}
    ]));
    assert_eq!(warning.status, "Warning");
    assert_eq!(warning.health, Health::Warning);

    let other_reason = probe(serde_json::json!([
        {"type":"Synced","status":"False","reason":"ReconcileError"},
        {"type":"Ready","status":"True"}
    ]));
    assert_eq!(other_reason.status, "Error");
    assert_eq!(other_reason.health, Health::Unhealthy);

    let near_miss = probe(serde_json::json!([
        {"type":"Synced","status":"False","reason":"reconcilepaused"},
        {"type":"Ready","status":"True"}
    ]));
    assert_eq!(near_miss.status, "Error");
}

#[test]
fn resuming_does_not_override_deletion_trace_errors_or_packages() {
    let conditions = serde_json::json!([synced_paused_reason(), {"type":"Ready","status":"True"}]);
    let deleting = resuming_probe(
        "Resource",
        "example.io/v1",
        serde_json::json!({}),
        conditions.clone(),
        true,
        false,
    );
    assert_eq!(deleting.status, "Deleting");
    assert_eq!(deleting.health, Health::Unhealthy);

    let errored = resuming_probe(
        "Resource",
        "example.io/v1",
        serde_json::json!({}),
        conditions.clone(),
        false,
        true,
    );
    assert_eq!(errored.status, "Error");
    assert_eq!(errored.health, Health::Unhealthy);

    let package = resuming_probe(
        "Provider",
        "pkg.crossplane.io/v1",
        serde_json::json!({}),
        serde_json::json!([
            {"type":"Installed","status":"False","reason":"ReconcilePaused"},
            {"type":"Healthy","status":"True"}
        ]),
        false,
        false,
    );
    assert_eq!(package.status, "Error");
    assert_eq!(package.health, Health::Unhealthy);
}

#[test]
fn upgradable_predicate_keeps_matches_and_ancestors_and_composes_with_other_filters() {
    let trace = serde_json::json!({
        "object": healthy_object("Root", "root"),
        "children": [
            {
                "object": healthy_object("Branch", "branch"),
                "children": [
                    {"object": healthy_object("Leaf", "wanted")},
                    {"object": healthy_object("Leaf", "sibling")}
                ]
            },
            {"object": healthy_object("Other", "other")}
        ]
    });
    let snapshot = Snapshot::parse(trace.to_string().as_bytes()).unwrap();
    let names: Vec<_> = snapshot
        .nodes
        .iter()
        .map(|node| node.identity.name.as_str())
        .collect();
    assert_eq!(names, ["root", "branch", "wanted", "sibling", "other"]);
    let flags = [false, false, true, false, false];
    let visible = |collapsed: &HashSet<Identity>, text, kind, health| {
        snapshot.visible_indices(collapsed, &HashSet::new(), text, kind, health, Some(&flags))
    };

    assert_eq!(
        visible(&HashSet::new(), None, None, HealthFilter::All),
        vec![0, 1, 2]
    );
    let collapsed = HashSet::from([snapshot.nodes[1].identity.clone()]);
    assert_eq!(
        visible(&collapsed, None, None, HealthFilter::All),
        vec![0, 1, 2],
        "collapse state is ignored while filtering"
    );
    assert_eq!(
        visible(&HashSet::new(), Some("wanted"), None, HealthFilter::All),
        vec![0, 1, 2]
    );
    assert!(visible(&HashSet::new(), Some("sibling"), None, HealthFilter::All).is_empty());
    let leaf = snapshot.nodes[2].resource_kind.clone();
    let other = snapshot.nodes[4].resource_kind.clone();
    assert_eq!(
        visible(&HashSet::new(), None, Some(&leaf), HealthFilter::All),
        vec![0, 1, 2]
    );
    assert!(visible(&HashSet::new(), None, Some(&other), HealthFilter::All).is_empty());
    assert_eq!(
        visible(&HashSet::new(), None, None, HealthFilter::Healthy),
        vec![0, 1, 2]
    );
    assert!(visible(&HashSet::new(), None, None, HealthFilter::Unhealthy).is_empty());
    assert!(
        snapshot
            .visible_indices(
                &HashSet::new(),
                &HashSet::new(),
                None,
                None,
                HealthFilter::All,
                Some(&[]),
            )
            .is_empty(),
        "no flags means nothing matches"
    );
}

#[test]
fn a_trace_keeps_unknown_health_for_resources_without_conditions() {
    let trace = serde_json::json!({
        "object": healthy_object("Root", "root"),
        "children": [
            {"object": {"apiVersion":"aws.upbound.io/v1beta1","kind":"ProviderConfig","metadata":{"name":"default"}}},
            {"object": condition_object("Waiting", "waiting", "Unknown", None)}
        ]
    });
    let snapshot = Snapshot::parse(trace.to_string().as_bytes()).unwrap();
    assert_eq!(snapshot.nodes[1].status, "-");
    assert_eq!(snapshot.nodes[1].health, Health::Unknown);
    assert!(HealthFilter::Unhealthy.matches(snapshot.nodes[1].health));
    assert_eq!(snapshot.nodes[2].health, Health::Unhealthy);
}

#[test]
fn package_kinds_without_conditions_keep_their_unknown_health() {
    let node = {
        let trace = serde_json::json!({"object": {
            "apiVersion": "pkg.crossplane.io/v1", "kind": "Provider", "metadata": {"name": "p"}
        }});
        Snapshot::parse(trace.to_string().as_bytes()).unwrap().nodes[0].clone()
    };
    assert_eq!(node.health, Health::Unknown);
}

mod overview_health {
    use super::*;

    fn node(
        api_version: &str,
        kind: &str,
        name: &str,
        composite: bool,
        spec: serde_json::Value,
        ready: Option<&str>,
    ) -> TraceNode {
        let mut object = serde_json::json!({
            "apiVersion": api_version, "kind": kind, "metadata": {"name": name}, "spec": spec,
        });
        if let Some(ready) = ready {
            object["status"] = serde_json::json!({"conditions": [
                {"type": "Ready", "status": ready}, {"type": "Synced", "status": "True"}
            ]});
        }
        TraceNode {
            object,
            error: None,
            children: Vec::new(),
            composite: Some(composite),
            context: false,
        }
    }

    fn health_of(roots: Vec<TraceNode>, name: &str) -> Health {
        let snapshot = Snapshot::project_forest(roots).unwrap();
        snapshot
            .nodes
            .iter()
            .find(|node| node.identity.name == name)
            .unwrap()
            .health
    }

    fn under(mut parent: TraceNode, children: Vec<TraceNode>) -> TraceNode {
        parent.children = children;
        parent
    }

    fn mr(name: &str, ready: Option<&str>) -> TraceNode {
        node(
            "s3.aws.io/v1",
            "Bucket",
            name,
            false,
            serde_json::json!({"providerConfigRef": {"name": "default"}}),
            ready,
        )
    }

    fn xr(children: Vec<TraceNode>) -> TraceNode {
        under(
            node(
                "x.io/v1",
                "XDb",
                "xr",
                true,
                serde_json::json!({}),
                Some("True"),
            ),
            children,
        )
    }

    #[test]
    fn a_resource_that_reports_nothing_is_healthy_unless_it_is_expected_to_report() {
        let plain = |kind: &str| node("c.io/v1", kind, "r", false, serde_json::json!({}), None);
        let cases: [(&str, Vec<TraceNode>, &str, Health); 8] = [
            (
                "provider config",
                vec![plain("ProviderConfig")],
                "r",
                Health::Healthy,
            ),
            (
                "environment config",
                vec![plain("EnvironmentConfig")],
                "r",
                Health::Healthy,
            ),
            ("config map", vec![plain("ConfigMap")], "r", Health::Healthy),
            (
                "managed resource with a provider config, siblings report",
                vec![mr("quiet", None), mr("loud", Some("True"))],
                "quiet",
                Health::Unknown,
            ),
            (
                "managed resource with a provider config, nobody reports",
                vec![mr("quiet", None)],
                "quiet",
                Health::Unknown,
            ),
            (
                "same kind reports without a provider config",
                vec![
                    node(
                        "c.io/v1",
                        "Thing",
                        "quiet",
                        false,
                        serde_json::json!({}),
                        None,
                    ),
                    node(
                        "c.io/v1",
                        "Thing",
                        "loud",
                        false,
                        serde_json::json!({}),
                        Some("True"),
                    ),
                ],
                "quiet",
                Health::Unknown,
            ),
            (
                "composite without conditions",
                vec![node(
                    "x.io/v1",
                    "XDb",
                    "quiet",
                    true,
                    serde_json::json!({}),
                    None,
                )],
                "quiet",
                Health::Unknown,
            ),
            (
                "a reported Ready=False stays unhealthy",
                vec![node(
                    "c.io/v1",
                    "Thing",
                    "bad",
                    false,
                    serde_json::json!({}),
                    Some("False"),
                )],
                "bad",
                Health::Unhealthy,
            ),
        ];
        for (label, children, name, expected) in cases {
            let roots = vec![xr(children)];
            assert_eq!(health_of(roots, name), expected, "{label}");
        }
    }

    #[test]
    fn counts_the_header_roll_up_and_the_health_filter_use_the_settled_health() {
        let quiet_config = node(
            "c.io/v1",
            "ProviderConfig",
            "default",
            false,
            serde_json::json!({}),
            None,
        );
        let quiet_mr = mr("quiet", None);
        let snapshot = Snapshot::project_forest(vec![xr(vec![quiet_config, quiet_mr])]).unwrap();
        let by_name = |name: &str| {
            snapshot
                .nodes
                .iter()
                .find(|node| node.identity.name == name)
                .unwrap()
        };
        assert_eq!(by_name("default").health, Health::Healthy);
        assert_eq!(by_name("quiet").health, Health::Unknown);
        assert_eq!(
            snapshot.nodes[0].health,
            Health::Unknown,
            "the header takes the worst"
        );
        let unhealthy: Vec<_> = snapshot
            .visible_indices(
                &HashSet::new(),
                &HashSet::new(),
                None,
                None,
                HealthFilter::Unhealthy,
                None,
            )
            .into_iter()
            .map(|index| snapshot.nodes[index].identity.name.clone())
            .collect();
        assert!(unhealthy.contains(&"quiet".to_owned()), "{unhealthy:?}");
        assert!(!unhealthy.contains(&"default".to_owned()), "{unhealthy:?}");
    }

    #[test]
    fn two_groups_roll_up_separately() {
        let other = node(
            "y.io/v1",
            "YApp",
            "y",
            true,
            serde_json::json!({}),
            Some("True"),
        );
        let snapshot = Snapshot::project_forest(vec![xr(vec![mr("quiet", None)]), other]).unwrap();
        let headers: Vec<_> = snapshot
            .nodes
            .iter()
            .filter(|node| node.role == NodeRole::Header)
            .map(|node| (node.identity.kind.clone(), node.health))
            .collect();
        assert_eq!(
            headers,
            [
                ("XDb".to_owned(), Health::Unknown),
                ("YApp".to_owned(), Health::Healthy)
            ]
        );
    }
}
