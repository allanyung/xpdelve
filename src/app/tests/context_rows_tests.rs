use super::*;

/// An overview with one out-of-scope parent above two in-scope XRs, one upgradable.
fn context_app() -> App {
    let mut parent = xr_json("parent", "XParent", true, false, &[]);
    parent["object"]["spec"] = serde_json::from_str(&manual_ref("db-1")).unwrap();
    parent["children"] = serde_json::json!([
        overview_root_json("old", "db-1"),
        overview_root_json("new", "db-3"),
    ]);
    let mut root: crate::model::TraceNode = serde_json::from_value(parent).unwrap();
    root.context = true;
    let mut app = overview_app();
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(
        generation,
        Ok(OverviewLoad {
            snapshot: Snapshot::project_forest(vec![root]).unwrap(),
            total: 2,
            ..overview_load(&[])
        }),
    );
    app.collapsed.clear();
    app
}

fn overview_root_json(name: &str, revision: &str) -> serde_json::Value {
    let mut node = xr_json(name, "XDb", true, false, &[]);
    node["object"]["spec"] = serde_json::from_str(&manual_ref(revision)).unwrap();
    node
}

#[test]
fn a_context_parent_sits_above_its_children_dimmed_and_marked() {
    let mut app = context_app();
    assert_eq!(visible_names(&app), ["[XParent]", "(parent)", "old", "new"]);
    let screen = render_to_string(&app, 130, 30);
    assert!(screen.contains("XParent/parent (context)"), "{screen}");
    assert!(!screen.contains("XDb/old (context)"));

    let node = app
        .snapshot
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.role == NodeRole::Context)
        .unwrap()
        .clone();
    assert_eq!(tree_row_style(&app.theme, &node, false), app.theme.subtle());
    assert_eq!(
        tree_row_style(&app.theme, &node, true),
        app.theme.selected_row()
    );
    select_named(&mut app, "parent");
    assert!(app.selected_target().is_none());
}

#[test]
fn context_rows_are_not_counted() {
    let app = context_app();
    let counts = app.overview.as_ref().unwrap().counts;
    assert_eq!(
        (counts.xrs, counts.roots, counts.kinds, counts.managed),
        (2, 2, 1, 0),
        "the parent is neither an XR nor a root, its children are the roots"
    );
    let panel = panel_lines(&app, Some(60));
    assert!(
        panel
            .iter()
            .filter_map(|(_, right)| right.as_deref())
            .any(|right| right.contains("2 XRs · 2 roots")),
        "{panel:?}"
    );
}

#[test]
fn context_rows_cannot_be_marked_upgraded_or_opened() {
    let mut app = context_app();
    select_named(&mut app, "parent");
    key(&mut app, KeyCode::Char(' '));
    assert!(app.marked.is_empty() && app.upgrade_marked.is_empty());

    key(&mut app, KeyCode::Char('a'));
    let marked: Vec<_> = app.marked.keys().map(|id| id.name.as_str()).collect();
    assert_eq!(marked, ["old"], "only the in-scope upgradable XR is marked");

    app.marked.clear();
    select_named(&mut app, "parent");
    key(&mut app, KeyCode::Char('u'));
    assert!(app.modal.is_none(), "no upgrade review for a context row");
    assert!(app.action_targets().is_empty());

    assert!(matches!(key(&mut app, KeyCode::Char('t')), UiAction::None));
    assert_eq!(app.status, screen::OVERVIEW_CONTEXT_HINT);
    assert_eq!(app.screen, Screen::Overview);
}

#[test]
fn context_rows_are_never_upgradable() {
    let app = context_app();
    let infos = app.upgrade_infos().unwrap();
    assert_eq!(infos.available, 1, "only `old` has an upgrade");
}

#[test]
fn the_top_of_an_in_scope_branch_follows_the_level_like_a_root() {
    let kid = xr_json("kid", "XDb", true, false, &[]);
    let mut top = xr_json("top", "XDb", true, false, &[kid]);
    top["object"]["spec"] = serde_json::from_str(&manual_ref("db-3")).unwrap();
    let mut parent = xr_json("parent", "XParent", true, false, &[top]);
    parent["object"]["spec"] = serde_json::from_str(&manual_ref("db-3")).unwrap();
    let mut root: crate::model::TraceNode = serde_json::from_value(parent).unwrap();
    root.context = true;
    let mut app = overview_app();
    let generation = app.overview.as_ref().unwrap().generation;
    app.collapsed.clear();
    app.apply_overview(
        generation,
        Ok(OverviewLoad {
            snapshot: Snapshot::project_forest(vec![root]).unwrap(),
            total: 2,
            ..overview_load(&[])
        }),
    );
    assert_eq!(
        visible_names(&app),
        ["[XParent]", "(parent)"],
        "a context row is collapsed at the roots level like any root"
    );
    key(&mut app, KeyCode::Char(']'));
    assert_eq!(
        visible_names(&app),
        ["[XParent]", "(parent)", "top", "kid"],
        "`top` is not collapsed at the nested level although it sits under the context row"
    );
}
