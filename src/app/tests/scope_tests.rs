use super::*;

#[test]
fn scope_is_a_palette_command_and_opens_from_the_overview_only() {
    let mut scoped = scope_app();
    scoped.open_palette();
    scoped.input = "scope".into();
    assert!(
        scoped
            .palette_entries()
            .iter()
            .any(|entry| entry.action == PaletteAction::ChangeScope && entry.label == "scope")
    );
    open_scope(&mut scoped);
    assert!(matches!(scoped.modal, Some(Modal::ScopePicker { .. })));

    let mut trace = app();
    assert!(matches!(
        trace.execute_palette_action(PaletteAction::ChangeScope),
        UiAction::None
    ));
    assert!(trace.modal.is_none() && trace.status.is_empty());
}

#[test]
fn the_picker_starts_from_the_current_scope() {
    let mut app = scope_app();
    open_scope(&mut app);
    let (selection, _, _) = scope_modal(&app);
    assert!(selection.all && selection.entries.is_empty());

    app.modal = None;
    app.overview.as_mut().unwrap().scope =
        crate::overview::Scope::parse(&["databricks.azure.dai.nn.nl".into()]).unwrap();
    open_scope(&mut app);
    let rendered = render_to_string(&app, 150, 40);
    let line = |needle: &str| {
        rendered
            .lines()
            .find(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("{needle}: {rendered}"))
            .to_owned()
    };
    assert!(line("All groups (no limit)").contains("[ ]"));
    assert!(line("allan.databricks.azure.dai.nn.nl").contains("[x]"));
    assert!(line("pieter.databricks.azure.dai.nn.nl").contains("[x]"));
    assert!(line("cpt.nn.nl").contains("[ ]"));
    assert!(
        line("databricks.azure.nn.nl  ").contains("[ ]"),
        "a sibling name is not covered"
    );
    assert!(line("allan.databricks.azure.dai.nn.nl").contains("3 types · 10 XRs"));
    assert!(rendered.contains("2 groups selected · 6 XR types"));
}

#[tokio::test]
async fn applying_the_scope_minimises_it_restarts_the_load_and_keeps_the_view() {
    let mut app = scope_app();
    let load = tokio::spawn(std::future::pending::<()>());
    let before_generation = {
        let overview = app.overview.as_mut().unwrap();
        overview.load = Some(screen::RunningLoad {
            generation: overview.generation,
            task: Some(load.abort_handle()),
        });
        overview.generation
    };
    app.filter = "keep".into();
    open_scope(&mut app);
    type_text(&mut app, "allan.dat");
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    for _ in 0..9 {
        key(&mut app, KeyCode::Backspace);
    }
    type_text(&mut app, "databricks.azure.dai.nn.nl");
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(scope_modal(&app).0.entries.len(), 2);
    let snapshot_before = app.snapshot.clone().unwrap();
    assert!(matches!(key(&mut app, KeyCode::Enter), UiAction::Refresh));

    assert!(load.await.unwrap_err().is_cancelled());
    let overview = app.overview.as_ref().unwrap();
    assert_eq!(overview.scope.groups, ["databricks.azure.dai.nn.nl"]);
    assert!(overview.generation > before_generation);
    assert!(!overview.in_flight() && !overview.pending);
    assert_eq!(app.status, "Scope: databricks.azure.dai.nn.nl");
    assert!(Arc::ptr_eq(
        app.snapshot.as_ref().unwrap(),
        &snapshot_before
    ));
    assert_eq!(app.filter, "keep");
    assert!(app.modal.is_none());
    app.apply_overview(
        before_generation,
        Ok(overview_load(&[("zzz", "XDb", "db-1")])),
    );
    assert!(Arc::ptr_eq(
        app.snapshot.as_ref().unwrap(),
        &snapshot_before
    ));
}

#[test]
fn choosing_all_groups_clears_the_scope_and_the_manual_row_needs_a_valid_new_entry() {
    let mut app = scope_app();
    app.overview.as_mut().unwrap().scope =
        crate::overview::Scope::parse(&["cpt.nn.nl".into()]).unwrap();
    open_scope(&mut app);
    key(&mut app, KeyCode::Char(' '));
    assert!(matches!(key(&mut app, KeyCode::Enter), UiAction::Refresh));
    assert!(app.overview.as_ref().unwrap().scope.is_unlimited());
    assert_eq!(app.status, "Scope: all groups");

    open_scope(&mut app);
    for text in ["cpt.nn.nl", "a/b", "*.x.io"] {
        type_text(&mut app, text);
        assert!(!render_to_string(&app, 120, 30).contains("+ use"), "{text}");
        for _ in 0..text.len() {
            key(&mut app, KeyCode::Backspace);
        }
    }
    type_text(&mut app, "brand.new");
    assert!(render_to_string(&app, 120, 30).contains("+ use \"brand.new\" (and subgroups)"));
}

#[test]
fn the_scope_picker_renders_at_100_and_150_columns() {
    for width in [100u16, 150] {
        let mut app = scope_app();
        open_scope(&mut app);
        let rendered = render_to_string(&app, width, 36);
        for needle in [
            "Scope",
            "filter:",
            "[x] All groups (no limit)",
            "allan.databricks.azure.dai.nn.nl",
            "4 groups selected · 9 XR types",
            "Space:toggle",
        ] {
            if needle == "[x] All groups (no limit)" {
                assert!(rendered.contains("[x] All groups"), "{width}: {rendered}");
            } else {
                assert!(rendered.contains(needle), "{width} {needle}: {rendered}");
            }
        }
    }
}

#[test]
fn the_scope_row_counts_types_in_the_right_number() {
    for (types, scoped, expected) in [
        (0, 0, "Scope all groups"),
        (1, 1, "Scope all groups · 1 type"),
        (2, 2, "Scope all groups · 2 types"),
    ] {
        let mut app = overview_app();
        let overview = app.overview.as_mut().unwrap();
        overview.type_count = types;
        overview.scope_types = scoped;
        assert_eq!(panel_lines(&app, Some(80))[0].0, expected);
    }
    let mut limited = overview_app();
    let overview = limited.overview.as_mut().unwrap();
    overview.scope = crate::overview::Scope::parse(&["a.io".into()]).unwrap();
    overview.type_count = 1;
    overview.scope_types = 1;
    assert_eq!(
        panel_lines(&limited, Some(80))[0].0,
        "Scope a.io (+ subgroups) · 1 of 1 type"
    );
    limited.overview.as_mut().unwrap().type_count = 80;
    assert_eq!(
        panel_lines(&limited, Some(80))[0].0,
        "Scope a.io (+ subgroups) · 1 of 80 types"
    );
}

#[test]
fn the_scope_picker_counts_use_the_singular_for_exactly_one() {
    let mut app = scope_app();
    app.overview.as_mut().unwrap().groups = vec![
        crate::overview::GroupSummary {
            group: "one.io".into(),
            types: 1,
            xrs: Some(1),
        },
        crate::overview::GroupSummary {
            group: "two.io".into(),
            types: 2,
            xrs: Some(0),
        },
        crate::overview::GroupSummary {
            group: "three.io".into(),
            types: 3,
            xrs: None,
        },
    ];
    app.overview.as_mut().unwrap().scope =
        crate::overview::Scope::parse(&["one.io".into()]).unwrap();
    open_scope(&mut app);
    let rendered = render_to_string(&app, 120, 30);
    assert!(rendered.contains("1 type · 1 XR"), "{rendered}");
    assert!(rendered.contains("2 types · 0 XRs"), "{rendered}");
    assert!(
        rendered.contains("3 types") && !rendered.contains("3 types ·"),
        "an unfetched group shows no XR count: {rendered}"
    );
    assert!(
        rendered.contains("1 group selected · 1 XR type"),
        "{rendered}"
    );
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(render_to_string(&app, 120, 30).contains("2 groups selected · 4 XR types"));
}

fn session_with_state() -> screen::OverviewSession {
    use crate::overview::{GroupSummary, Retained, SkipReason, SkippedType, retain_listed};
    let mut session = screen::OverviewSession::new(crate::overview::Scope::default());
    let skipped = SkippedType {
        kind: "K".into(),
        group: "g.io".into(),
        reason: SkipReason::TimedOut,
    };
    session.skipped = vec![skipped.clone()];
    session.stale = vec![skipped];
    session.retained = retain_listed(
        &[serde_json::json!({"apiVersion": "g.io/v1", "kind": "K", "metadata": {"name": "k"}})],
        &std::iter::once(("g.io".to_owned(), "K".to_owned())).collect(),
        &[],
        &Retained::default(),
    );
    session.groups = vec![GroupSummary {
        group: "g.io".into(),
        types: 1,
        xrs: Some(1),
    }];
    session.groups_loaded = true;
    session.type_count = 4;
    session.total = 9;
    session
}

#[test]
fn a_scope_change_clears_the_skip_state_but_keeps_cluster_data() {
    let mut session = session_with_state();
    session.restart_for_scope(crate::overview::Scope::parse(&["g.io".into()]).unwrap());
    assert!(session.skipped.is_empty() && session.stale.is_empty());
    assert!(
        session.retained.contains("g.io", "K"),
        "cluster data is keyed by kind, not scope"
    );
    assert!(session.groups_loaded && session.groups.len() == 1);
    assert_eq!((session.type_count, session.total), (4, 9));
    assert!(!session.scope.is_unlimited());
}

#[test]
fn a_new_cluster_clears_everything_learned_from_the_old_one() {
    let mut session = session_with_state();
    session.reset_for_new_cluster();
    assert!(session.skipped.is_empty() && session.stale.is_empty());
    assert!(session.retained.is_empty());
    assert!(session.groups.is_empty() && !session.groups_loaded);
    assert_eq!((session.type_count, session.total), (0, 0));
}
