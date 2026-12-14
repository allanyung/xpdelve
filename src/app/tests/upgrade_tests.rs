use super::*;

#[test]
fn upgrade_info_goes_to_the_highest_revision_of_the_same_composition() {
    use upgrade::{UpgradeState, upgrade_info};
    let app = app_for_upgrades();
    let nodes = &app.snapshot.as_ref().unwrap().nodes;
    let state = |index: usize| upgrade_info(&nodes[index], &app.revisions);
    let old = state(0);
    assert_eq!(old.state, UpgradeState::Available);
    assert_eq!((old.current, old.latest), (Some(1), Some(3)));
    let plan = old.plan.unwrap();
    assert_eq!(
        (plan.from_name.as_str(), plan.to_name.as_str()),
        ("db-1", "db-3")
    );
    assert_eq!(state(1).state, UpgradeState::UpToDate);
    assert!(state(1).plan.is_none());
    assert_eq!(state(2).state, UpgradeState::Automatic);
    assert_eq!(state(3).state, UpgradeState::NotApplicable);
    assert_eq!(
        upgrade_info(&nodes[0], &RevisionDiscovery::loading()).state,
        UpgradeState::Checking
    );
    assert_eq!(
        upgrade_info(&nodes[0], &RevisionDiscovery::failed()).state,
        UpgradeState::Failed
    );
}

#[test]
fn upgrade_info_handles_missing_unknown_and_crossplane_v2_layouts() {
    use upgrade::{UpgradeState, upgrade_info};
    let mut app = app_for_upgrades();
    let trace = format!(
        r#"{},"children":[{}}},{}}}]}}"#,
        xr(
            "none",
            "XDb",
            r#"{"crossplane":{"compositionRef":{"name":"db"},"compositionUpdatePolicy":"Manual"}}"#
        ),
        xr(
            "unknown",
            "XDb",
            r#"{"compositionRef":{"name":"db"},"compositionUpdatePolicy":"Manual","compositionRevisionRef":{"name":"gone"}}"#
        ),
        xr(
            "v2",
            "XDb",
            r#"{"crossplane":{"compositionRef":{"name":"db"},"compositionUpdatePolicy":"Manual","compositionRevisionRef":{"name":"db-2"}}}"#
        ),
    );
    app.apply_snapshot(Snapshot::parse(trace.as_bytes()).unwrap());
    let nodes = &app.snapshot.as_ref().unwrap().nodes;
    let state = |index: usize| upgrade_info(&nodes[index], &app.revisions);
    assert_eq!(state(0).state, UpgradeState::NoRevision);
    assert_eq!(state(1).state, UpgradeState::UnknownRevision);
    assert_eq!(state(2).state, UpgradeState::Available);
    assert_eq!(state(2).plan.unwrap().to_number, 3);
}

#[test]
fn u_opens_the_upgrade_view_and_renders_colored_states() {
    let mut app = app_for_upgrades();
    let mut terminal = Terminal::new(TestBackend::new(140, 20)).unwrap();
    assert!(matches!(
        open_upgrade(&mut app),
        UiAction::DiscoverRevisions
    ));
    assert!(app.upgrade_view);
    let generation = app.revisions.begin_refresh();
    app.apply_revisions(
        generation,
        Ok(vec![
            revision("db-1", "db", 1, "XDb"),
            revision("db-3", "db", 3, "XDb"),
        ]),
    );
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let rendered = terminal.backend().to_string();
    assert!(
        rendered.contains("Upgrade revisions [4/4] · 1 available"),
        "{rendered}"
    );
    for header in ["CURRENT", "LATEST", "UPGRADE"] {
        assert!(rendered.contains(header));
    }
    assert!(!rendered.contains("SYNCED"));
    assert!(rendered.contains("Available ↑"));
    assert!(rendered.contains("Up to date"));
    assert!(rendered.contains("Automatic"));
    assert!(rendered.contains("Space:mark"));

    let tree = resource_tree_area(Rect::new(0, 0, 140, 20)).unwrap();
    let rendered_tree = rendered_tree(&app, tree).unwrap();
    let (start, _) = rendered_tree.upgrade_range.unwrap();
    let offset = rendered_tree.horizontal.offset;
    let cell = |terminal: &Terminal<TestBackend>, row: u16| {
        terminal
            .backend()
            .buffer()
            .cell((1 + (start - offset) as u16, 3 + row))
            .unwrap()
            .clone()
    };
    // Row 0 is selected and keeps the selection colours; the others use theme colours.
    assert_eq!(cell(&terminal, 0).fg, app.theme.palette.base());
    assert_eq!(cell(&terminal, 1).symbol(), "U");
    assert_eq!(cell(&terminal, 1).fg, app.theme.palette.green());
    assert_eq!(cell(&terminal, 2).fg, app.theme.palette.overlay1());
    app.set_selection(1);
    terminal.draw(|frame| render(frame, &app)).unwrap();
    assert_eq!(cell(&terminal, 0).symbol(), "A");
    assert_eq!(cell(&terminal, 0).fg, app.theme.palette.peach());
}

#[test]
fn upgrade_review_applies_only_after_enter_and_respects_read_only() {
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    with_full_revisions(&mut app);
    // Nothing marked: the highlighted upgrade is reviewed.
    assert!(matches!(key(&mut app, KeyCode::Enter), UiAction::None));
    let Some(Modal::UpgradeReview { plans, .. }) = &app.modal else {
        panic!("expected review");
    };
    assert_eq!(plans.len(), 1);
    let rendered = render_to_string(&app, 120, 24);
    assert!(rendered.contains("Apply revision update"));
    assert!(rendered.contains("XDb/old"));
    assert!(rendered.contains("1 -> 3  db"));
    assert!(rendered.contains("Only compositionRevisionRef changes"));
    key(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
    assert!(app.upgrade_view);
    key(&mut app, KeyCode::Enter);
    let UiAction::UpgradeRevisions(plans) = key(&mut app, KeyCode::Enter) else {
        panic!("expected upgrade action");
    };
    assert_eq!(plans[0].to_name, "db-3");

    app.config.read_only = true;
    key(&mut app, KeyCode::Enter);
    assert!(app.modal.is_none());
    assert!(app.status.contains("read-only"));
}

#[test]
fn upgrade_view_blocks_other_mutations_and_exits_with_esc() {
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    for code in [KeyCode::Char('p'), KeyCode::Char('e')] {
        assert!(matches!(key(&mut app, code), UiAction::None));
        assert!(app.status.contains("Not available in the upgrade view"));
    }
    ctrl(&mut app, 'd', Rect::new(0, 0, 100, 20));
    assert!(app.modal.is_none());
    // Navigation and `r` still work.
    key(&mut app, KeyCode::Down);
    assert_eq!(app.selection.visible_index, 1);
    assert!(matches!(
        key(&mut app, KeyCode::Char('r')),
        UiAction::Refresh
    ));
    key(&mut app, KeyCode::Esc);
    assert!(!app.upgrade_view);

    open_upgrade(&mut app);
    with_full_revisions(&mut app);
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Esc);
    assert!(app.upgrade_view && app.upgrade_marked.is_empty());
    key(&mut app, KeyCode::Esc);
    assert!(!app.upgrade_view);
}

#[test]
fn upgrade_checkbox_click_toggles_only_eligible_rows() {
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    with_full_revisions(&mut app);
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.upgrade_marked.len(), 1);
    let area = Rect::new(0, 0, 100, 20);
    let body = tree_body(area);
    for row in [2, 1] {
        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Left),
        ] {
            app.handle_mouse(mouse_at(kind, body.x + 1, body.y + row), area);
        }
        // Row 2 is not eligible, so the mark count only changes for row 1.
        assert_eq!(app.upgrade_marked.len(), usize::from(row == 2));
    }
}

#[test]
fn upgrade_review_keeps_revisions_visible_for_long_names() {
    let long_name = format!("e2e-persistent-{}-tail", "dashboard-".repeat(8));
    let composition = format!("fdc-{}.dai-platform.nn.nl", "account-usage-".repeat(4));
    let plan = upgrade::UpgradePlan {
        target: Target {
            identity: Identity {
                group: "dai-platform.nn.nl".into(),
                version: "v1".into(),
                kind: "XFinOpsDashboardContent".into(),
                namespace: None,
                name: long_name,
            },
            expected_uid: None,
        },
        composition,
        from_name: "a".into(),
        from_number: 10,
        to_name: "b".into(),
        to_number: 11,
    };
    let mut app = app();
    app.modal = Some(Modal::UpgradeReview {
        plans: vec![plan.clone(), plan],
        skipped: 0,
    });
    let rendered = render_to_string(&app, 120, 30);
    assert!(rendered.contains("10 -> 11"), "{rendered}");
    assert!(
        rendered.contains("XFinOpsDashboardContent/e2e-"),
        "{rendered}"
    );
    assert!(rendered.contains("-tail"), "{rendered}");
    assert!(rendered.contains("dai-platform.nn.nl"), "{rendered}");
    assert!(rendered.contains('…'));
}

#[test]
fn upgrade_view_uses_a_peach_border_and_normal_view_keeps_lavender() {
    let mut app = app_for_upgrades();
    let mut terminal = Terminal::new(TestBackend::new(100, 16)).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    assert_eq!(
        terminal.backend().buffer().cell((0, 1)).unwrap().fg,
        app.theme.palette.lavender()
    );
    open_upgrade(&mut app);
    terminal.draw(|frame| render(frame, &app)).unwrap();
    assert_eq!(
        terminal.backend().buffer().cell((0, 1)).unwrap().fg,
        app.theme.palette.peach()
    );
    key(&mut app, KeyCode::Esc);
    terminal.draw(|frame| render(frame, &app)).unwrap();
    assert_eq!(
        terminal.backend().buffer().cell((0, 1)).unwrap().fg,
        app.theme.palette.lavender()
    );
}

#[test]
fn reentering_the_upgrade_view_shows_cached_results_while_refreshing() {
    use upgrade::UpgradeState;
    let mut app = app_for_upgrades();
    app.revisions = RevisionDiscovery::default();
    assert!(matches!(
        open_upgrade(&mut app),
        UiAction::DiscoverRevisions
    ));
    assert_eq!(first_state(&app), UpgradeState::Checking);
    discovered(&mut app);
    assert_eq!(first_state(&app), UpgradeState::Available);
    key(&mut app, KeyCode::Esc);
    assert!(!app.upgrade_view);

    assert!(matches!(
        open_upgrade(&mut app),
        UiAction::DiscoverRevisions
    ));
    // The refresh has not returned yet, but the previous result is still used.
    app.revisions.begin_refresh();
    assert!(app.revisions.is_refreshing());
    assert_eq!(first_state(&app), UpgradeState::Available);
    let rendered = render_to_string(&app, 140, 20);
    assert!(rendered.contains("1 available · refreshing"), "{rendered}");
    assert!(rendered.contains("Available ↑"));
    assert!(!rendered.contains("Checking"));
}

#[test]
fn a_failed_upgrade_returns_to_available() {
    use upgrade::UpgradeState;
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    let plan = upgrade_plan_for_first(&app);
    let identity = plan.target.identity.clone();
    app.begin_upgrades(std::slice::from_ref(&plan));
    app.active_mutations.insert(identity.clone());
    assert!(!app.finish_action(
        &ActionKind::UpgradeRevision,
        Some(identity.clone()),
        Err("boom".into())
    ));
    assert_eq!(first_state(&app), UpgradeState::Available);

    // In a batch only the failed resources go back to Available.
    let other = app.snapshot.as_ref().unwrap().nodes[1].identity.clone();
    let mut second = plan.clone();
    second.target.identity = other.clone();
    app.begin_upgrades(&[plan, second]);
    let identities = [identity, other.clone()];
    app.active_mutations.extend(identities.iter().cloned());
    app.finish_batch(
        &ActionKind::UpgradeRevision,
        &identities,
        &identities[..1],
        Err("1 of 2 failed".into()),
    );
    assert_eq!(first_state(&app), UpgradeState::Available);
    assert!(app.revisions.pending_contains(&other));
}

#[test]
fn reconcile_is_blocked_in_read_only_and_the_upgrade_view() {
    let mut app = app();
    app.config.read_only = true;
    assert!(matches!(key(&mut app, KeyCode::Char('f')), UiAction::None));
    assert!(app.status.contains("read-only"));

    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    assert!(matches!(key(&mut app, KeyCode::Char('f')), UiAction::None));
    assert!(app.status.contains("Not available in the upgrade view"));
}

#[test]
fn upgrade_view_menu_has_only_inspection_and_upgrade_actions() {
    let area = Rect::new(0, 0, 100, 20);
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    // Row 1 is the first resource, which has an upgrade available.
    right_click(&mut app, area, 1);
    assert_eq!(
        menu_labels(&app),
        [
            "YAML",
            "Status",
            "Events",
            "Describe",
            "────────────",
            "Mark upgrade",
            "Review upgrade"
        ]
    );
    for removed in ["Edit", "Pause", "Unpause", "Reconcile"] {
        assert!(!menu_labels(&app).contains(&removed));
    }
    let rendered = render_to_string(&app, 100, 20);
    assert!(rendered.contains("Review upgrade"));

    // Without an available upgrade (up to date) only inspection remains.
    app.modal = None;
    right_click(&mut app, area, 2);
    assert_eq!(menu_labels(&app), ["YAML", "Status", "Events", "Describe"]);
    // The separator never dispatches anything.
    app.modal = None;
    right_click(&mut app, area, 1);
    assert!(click_menu_label(&mut app, area, "────────────").is_none());
    assert!(app.modal.is_none());
}

#[test]
fn normal_view_menu_is_unchanged_by_the_upgrade_menu() {
    let area = Rect::new(0, 0, 100, 20);
    let mut app = app_for_upgrades();
    right_click(&mut app, area, 1);
    assert_eq!(
        menu_labels(&app),
        [
            "YAML",
            "Status",
            "Events",
            "Describe",
            "Composition",
            "XRD",
            "Edit",
            "Pause",
            "Reconcile"
        ]
    );
}

#[test]
fn upgrade_command_opens_the_view() {
    let mut app = app_for_upgrades();

    // The command shows in the palette and matches by prefix.
    key(&mut app, KeyCode::Char(':'));
    key(&mut app, KeyCode::Char('u'));
    key(&mut app, KeyCode::Char('p'));
    let entries = app.palette_entries();
    assert!(entries.iter().any(|entry| entry.label == "upgrade"));
    key(&mut app, KeyCode::Esc);

    assert!(matches!(
        open_upgrade(&mut app),
        UiAction::DiscoverRevisions
    ));
    assert!(app.upgrade_view);
    assert_eq!(app.mode, InputMode::Normal);
}

#[test]
fn u_reviews_in_the_upgrade_view_exactly_like_enter_and_is_unused_outside_it() {
    let mut app = app_for_upgrades();
    assert!(matches!(key(&mut app, KeyCode::Char('u')), UiAction::None));
    assert!(app.modal.is_none() && app.status.is_empty());
    assert!(matches!(key(&mut app, KeyCode::Char('v')), UiAction::None));
    assert!(!app.upgradable_only && app.status.is_empty());

    open_upgrade(&mut app);
    with_full_revisions(&mut app);
    key(&mut app, KeyCode::Char('u'));
    let Some(Modal::UpgradeReview { plans: by_u, .. }) = app.modal.take() else {
        panic!("u opens the review");
    };
    key(&mut app, KeyCode::Enter);
    let Some(Modal::UpgradeReview {
        plans: by_enter, ..
    }) = app.modal.take()
    else {
        panic!("Enter opens the review");
    };
    assert_eq!(by_u.len(), by_enter.len());
    app.config.read_only = true;
    key(&mut app, KeyCode::Char('u'));
    assert!(app.modal.is_none() && app.status.contains("read-only"));
}

fn upgrade_view_names(app: &App) -> Vec<String> {
    let snapshot = app.snapshot.as_ref().unwrap();
    app.visible_shared()
        .iter()
        .map(|index| snapshot.nodes[*index].identity.name.clone())
        .collect()
}

#[test]
fn v_filters_the_upgrade_view_to_upgradable_rows_and_never_leaks_out_of_it() {
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    with_full_revisions(&mut app);
    let all = upgrade_view_names(&app);
    assert!(all.len() > 2);
    key(&mut app, KeyCode::Char('v'));
    assert!(app.upgradable_only);
    assert_eq!(upgrade_view_names(&app), ["old"]);
    assert!(render_to_string(&app, 120, 20).contains(" upgradable"));
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.upgrade_marked.len(), 1, "a marks only what is shown");

    key(&mut app, KeyCode::Esc);
    assert!(app.upgrade_marked.is_empty() && app.upgradable_only && app.upgrade_view);
    key(&mut app, KeyCode::Esc);
    assert!(!app.upgradable_only && app.upgrade_view);
    assert_eq!(upgrade_view_names(&app), all);
    key(&mut app, KeyCode::Char('v'));
    key(&mut app, KeyCode::Char('v'));
    assert!(!app.upgradable_only);
    key(&mut app, KeyCode::Char('v'));
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Esc);
    assert!(
        !app.upgrade_view && !app.upgradable_only,
        "leaving clears the filter"
    );
    assert_eq!(upgrade_view_names(&app), all);
    assert!(matches!(key(&mut app, KeyCode::Char('v')), UiAction::None));
    assert!(!app.upgradable_only);
}

#[test]
fn executing_upgrade_inside_the_view_changes_nothing_and_u_still_reviews() {
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    with_full_revisions(&mut app);
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.upgrade_marked.len(), 1);
    assert!(matches!(
        app.execute_palette_action(PaletteAction::OpenUpgradeView),
        UiAction::None
    ));
    assert!(app.upgrade_view);
    assert_eq!(app.upgrade_marked.len(), 1);
    assert!(matches!(key(&mut app, KeyCode::Char('u')), UiAction::None));
    assert!(matches!(app.modal, Some(Modal::UpgradeReview { .. })));
    key(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
    key(&mut app, KeyCode::Esc);
    assert!(app.upgrade_view && app.upgrade_marked.is_empty());
    key(&mut app, KeyCode::Esc);
    assert!(!app.upgrade_view);
}

#[test]
fn upgrade_projection_cache_follows_revision_changes() {
    let mut app = app_for_upgrades();
    assert_eq!(app.upgrade_available_count(), 1);
    let identity = app.snapshot.as_ref().unwrap().nodes[0].identity.clone();
    app.revisions.mark_pending(identity.clone(), "db-3".into());
    assert_eq!(app.upgrade_available_count(), 0);
    app.revisions.clear_pending(&identity);
    assert_eq!(app.upgrade_available_count(), 1);
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::default());
    assert_eq!(app.upgrade_available_count(), 0);
}

#[test]
fn upgrade_projection_cache_drops_a_replaced_snapshot() {
    let mut app = app_for_upgrades();
    assert_eq!(app.upgrade_available_count(), 1);
    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Plain","metadata":{"name":"plain"}}}"#,
        )
        .unwrap(),
    );
    assert_eq!(app.upgrade_available_count(), 0);
}

const PLAN_AREA: Rect = Rect::new(0, 0, 100, 16);

fn cached_plan(app: &App, area: Rect) -> Arc<TablePlan> {
    tree_table_plan(app, area, &app.visible_shared()).unwrap()
}

#[test]
fn plan_cache_reuses_the_plan_while_inputs_are_unchanged() {
    let app = app();
    assert!(Arc::ptr_eq(
        &cached_plan(&app, PLAN_AREA),
        &cached_plan(&app, PLAN_AREA)
    ));
    assert!(Arc::ptr_eq(&app.visible_shared(), &app.visible_shared()));
}

#[test]
fn plan_cache_rebuilds_when_any_plan_input_changes() {
    let mutations: [Mutation; 8] = [
        ("checkboxes", |app| {
            let identity = app.selected_node().unwrap().identity.clone();
            app.marked.insert(identity, None);
        }),
        ("logical name", |app| app.show_logical_name = true),
        ("external name", |app| app.show_external_name = true),
        ("management policies", |app| {
            app.show_management_policies = true;
        }),
        ("short", |app| app.config.ui.short = true),
        ("ascii", |app| app.config.ui.ascii = true),
        ("upgrade view", |app| app.upgrade_view = true),
        ("extra columns", |app| {
            app.config.extra_columns = toml::from_str::<Config>(
                "[[extra_columns.Root]]\nname = \"VALUE\"\npath = \"/status/value\"\n",
            )
            .unwrap()
            .extra_columns;
        }),
    ];
    for (name, mutate) in mutations {
        let mut app = app();
        let before = cached_plan(&app, PLAN_AREA);
        mutate(&mut app);
        let after = cached_plan(&app, PLAN_AREA);
        assert!(!Arc::ptr_eq(&before, &after), "{name} did not rebuild");
        assert!(Arc::ptr_eq(&after, &cached_plan(&app, PLAN_AREA)));
    }

    let app = app();
    let before = cached_plan(&app, PLAN_AREA);
    assert!(!Arc::ptr_eq(
        &before,
        &cached_plan(&app, Rect::new(0, 0, 80, 16))
    ));
}

#[test]
fn plan_cache_rebuilds_when_the_visible_rows_change() {
    let mut app = app();
    let before = cached_plan(&app, PLAN_AREA);
    app.filter = "child".into();
    assert!(!Arc::ptr_eq(&before, &cached_plan(&app, PLAN_AREA)));
}

#[test]
fn upgrade_info_on_a_header_is_not_applicable() {
    use upgrade::{UpgradeState, upgrade_info};
    let app = app_with_header_selected();
    let nodes = &app.snapshot.as_ref().unwrap().nodes;
    let info = upgrade_info(&nodes[0], &app.revisions);
    assert_eq!(info.state, UpgradeState::NotApplicable);
    assert!(info.plan.is_none());
    assert_eq!(
        upgrade_info(&nodes[1], &app.revisions).state,
        UpgradeState::Available
    );
}

#[test]
fn overview_upgrade_review_skips_rows_without_an_upgrade() {
    let mut app = overview_app();
    for name in ["old", "new"] {
        select_named(&mut app, name);
        key(&mut app, KeyCode::Char(' '));
    }
    key(&mut app, KeyCode::Char('u'));
    let Some(Modal::UpgradeReview { plans, skipped }) = &app.modal else {
        panic!("expected review");
    };
    assert_eq!((plans.len(), *skipped), (1, 1));
    assert!(!app.upgrade_view);
    assert!(
        render_to_string(&app, 120, 24)
            .contains("1 selected has no available upgrade and is skipped.")
    );
    assert!(matches!(
        key(&mut app, KeyCode::Enter),
        UiAction::UpgradeRevisions(_)
    ));

    app.marked.clear();
    select_named(&mut app, "new");
    key(&mut app, KeyCode::Char('u'));
    assert!(app.modal.is_none());
    assert!(app.status.contains("No revision upgrades"));
}

#[test]
fn upgradable_visible_cache_follows_the_flag_and_revision_stamp_only() {
    let mut app = overview_app();
    let base = app.visible_shared();
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![
        revision("db-1", "db", 1, "XDb"),
        revision("db-3", "db", 3, "XDb"),
        revision("db-2", "db", 2, "XApp"),
    ]));
    assert!(
        Arc::ptr_eq(&base, &app.visible_shared()),
        "revisions do not matter while the filter is off"
    );
    app.status = "unrelated".into();
    app.marked.clear();
    assert!(Arc::ptr_eq(&base, &app.visible_shared()));

    app.upgradable_only = true;
    let on = app.visible_shared();
    assert!(!Arc::ptr_eq(&base, &on));
    assert!(Arc::ptr_eq(&on, &app.visible_shared()));
    app.status = "still unrelated".into();
    assert!(Arc::ptr_eq(&on, &app.visible_shared()));

    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![]));
    let refreshed = app.visible_shared();
    assert!(!Arc::ptr_eq(&on, &refreshed));
    assert!(refreshed.is_empty());
}

#[test]
fn upgrade_keys_and_the_filter_ignore_managed_resources_but_pause_works_on_them() {
    let mut app = managed_overview_app();
    key(&mut app, KeyCode::Char(']'));
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![]));
    let infos = app.upgrade_infos().unwrap();
    let nodes = &app.snapshot.as_ref().unwrap().nodes;
    for (index, node) in nodes.iter().enumerate() {
        if !node.is_composite() {
            assert!(
                infos.by_node[index].plan.is_none(),
                "{}",
                node.identity.name
            );
        }
    }
    key(&mut app, KeyCode::Char('a'));
    assert!(app.marked.is_empty());
    select_named(&mut app, "bucket-top");
    key(&mut app, KeyCode::Char('u'));
    assert!(app.modal.is_none());
    let UiAction::SetPaused(targets, true) = key(&mut app, KeyCode::Char('p')) else {
        panic!("expected pause on a managed resource");
    };
    assert_eq!(targets[0].identity.name, "bucket-top");
    key(&mut app, KeyCode::Char('v'));
    assert_eq!(visible_names(&app), Vec::<String>::new());
}

#[test]
fn the_upgrade_column_fits_every_state_label() {
    use upgrade::UpgradeState::*;
    for ascii in [false, true] {
        for state in [
            UpToDate,
            Available,
            Automatic,
            NotApplicable,
            NoRevision,
            UnknownRevision,
            Checking,
            Upgrading,
            Failed,
        ] {
            assert!(
                state.label(ascii).width() <= render::UPGRADE_WIDTH,
                "{state:?}"
            );
        }
    }
}

#[test]
fn trace_and_upgrade_screens_keep_their_own_column_sets() {
    let mut trace = app();
    let area = Rect::new(0, 0, 150, 30);
    let header = |app: &App| {
        tree_table_plan(app, app.tree_area(area).unwrap(), &app.visible_shared())
            .unwrap()
            .header()
    };
    let text = header(&trace);
    assert!(text.contains("GROUP") && text.contains("SYNCED LAST") && text.contains("READY LAST"));
    assert!(!text.contains("NAMESPACE") && !text.contains("CURRENT"));
    trace.upgrade_view = true;
    let text = header(&trace);
    assert!(text.contains("GROUP") && text.contains("UPGRADE") && !text.contains("READY"));
    assert_eq!(trace.column_set(), render::ColumnSet::Upgrade);
    assert_eq!(overview_app().column_set(), render::ColumnSet::Overview);
}

#[tokio::test(start_paused = true)]
async fn revision_discovery_that_hangs_times_out_and_releases_its_flag() {
    let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
    let mut app = overview_app();
    app.kubernetes = Some(hanging_kubernetes());
    runtime::start_revision_discovery(&mut app, &sender);
    assert!(app.revisions.is_refreshing());
    let Some(AppEvent::RevisionsLoaded { generation, result }) = receiver.recv().await else {
        panic!("expected the discovery result");
    };
    let error = result.clone().unwrap_err();
    assert!(error.contains("timed out after 15s"), "{error}");
    app.apply_revisions(generation, result);
    assert!(!app.revisions.is_refreshing());
    assert!(app.status.contains("timed out after 15s"), "{}", app.status);
}

#[tokio::test(start_paused = true)]
async fn settle_refreshes_skip_revision_discovery_and_regular_ones_start_it() {
    let (sender, _receiver) = tokio::sync::mpsc::channel(8);
    let mut settled = overview_app();
    settled.kubernetes = Some(hanging_kubernetes());
    runtime::request_overview_refresh(&mut settled, &sender, runtime::OverviewRefresh::Settle);
    assert!(settled.overview.as_ref().unwrap().in_flight());
    assert!(!settled.revisions.is_refreshing());

    let mut regular = overview_app();
    regular.kubernetes = Some(hanging_kubernetes());
    runtime::request_overview_refresh(&mut regular, &sender, runtime::OverviewRefresh::Regular);
    assert!(regular.overview.as_ref().unwrap().in_flight());
    assert!(regular.revisions.is_refreshing());
}
