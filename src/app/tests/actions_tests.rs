use super::*;

fn assert_paused_row_styles(app: &mut App) {
    let area = Rect::new(0, 0, 100, 12);
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    terminal
        .draw(|frame| render_tree(frame, area, app))
        .unwrap();
    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("Paused"));
    assert!(!rendered.contains("(paused)"));
    assert!(!rendered.contains("Error"));
    let buffer = terminal.backend().buffer();
    // The first resource is selected; the paused child is the next row.
    let child_row = 3;
    let expected = if app.theme.colors_enabled {
        app.theme.palette.peach()
    } else {
        Color::Reset
    };
    let label = (1..area.width)
        .find(|x| buffer.cell((*x, child_row)).unwrap().symbol() == "C")
        .unwrap();
    assert_eq!(buffer.cell((label, child_row)).unwrap().fg, expected);
    // The tree connector keeps the subtle style instead of the row colour.
    let guide = buffer.cell((1, child_row)).unwrap();
    assert_eq!(guide.fg, app.theme.subtle().fg.unwrap_or(Color::Reset));
    let status_column = rendered_tree(app, area).unwrap().lines[0]
        .find("STATUS")
        .unwrap();
    // Find the status cell by display width rather than UTF-8 byte offset.
    let status_column = rendered_tree(app, area).unwrap().lines[0][..status_column].width();
    assert_eq!(
        buffer
            .cell((1 + status_column as u16, child_row))
            .unwrap()
            .fg,
        expected
    );

    app.selection.visible_index = 1;
    terminal
        .draw(|frame| render_tree(frame, area, app))
        .unwrap();
    let selected = terminal.backend().buffer().cell((1, child_row)).unwrap();
    if app.theme.colors_enabled {
        assert_eq!(selected.fg, app.theme.palette.base());
        assert_eq!(selected.bg, app.theme.palette.lavender());
    } else {
        assert!(selected.modifier.contains(Modifier::REVERSED));
    }
}

#[test]
fn paused_resources_show_paused_status_and_theme_orange_without_name_suffix() {
    for name in crate::theme::BUILTIN_NAMES {
        for color in [
            crate::config::ColorMode::Always,
            crate::config::ColorMode::Never,
        ] {
            let mut app = app_with_theme(name, color);
            app.apply_snapshot(
                Snapshot::parse(
                    br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}},"children":[{"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"child","annotations":{"crossplane.io/paused":"true"}},"status":{"conditions":[{"type":"Synced","status":"False","reason":"ReconcilePaused"}]}},"error":{"message":"reconciliation paused"}}]}"#,
                )
                .unwrap(),
            );
            let snapshot = app.snapshot.as_ref().unwrap();
            let child = &snapshot.nodes[1];
            assert!(child.paused);
            assert_eq!(child.health, crate::model::Health::Unhealthy);
            assert_eq!(child.status, "Error");
            assert!(object_cell(snapshot, child, false).ends_with("Child/child"));

            assert_paused_row_styles(&mut app);
        }
    }
}

#[test]
fn mutation_error_view_is_large_and_centered() {
    let area = Rect::new(0, 0, 100, 40);

    assert_eq!(
        content_modal_area(area, ContentKind::Error),
        Rect::new(5, 4, 90, 32)
    );
}

fn finalizer_review(app: &App, finalizers: usize, scroll: u16) -> Modal {
    Modal::FinalizerReview {
        targets: vec![FinalizerTarget {
            target: app.selected_target().unwrap(),
            finalizers: (0..finalizers)
                .map(|index| format!("f{index}.io/x"))
                .collect(),
        }],
        names: (0..finalizers)
            .map(|index| (format!("f{index}.io/x"), 1))
            .collect(),
        selected: HashSet::from([0, 1]),
        cursor: 0,
        scroll,
    }
}

#[test]
fn finalizer_review_draws_a_scrollbar_thumb_only_when_overflowing() {
    let screen = Rect::new(0, 0, 80, 24);
    let app = app_with_finalizers();
    let area = centered(screen, 100, 24);
    let body_height = area.height - 2 - 2 - 1;
    let x = area.x + area.width - 1;
    let max = 1 + 2 + 28 - usize::from(body_height);
    let columns = [0, max / 2, max].map(|scroll| {
        let modal = finalizer_review(&app, 30, u16::try_from(scroll).unwrap());
        let rows = modal_rows(&app, &modal, screen, area, false);
        for y in [area.y, area.y + area.height - 1] {
            assert_ne!(rows[usize::from(y)].chars().nth(usize::from(x)), Some('┃'));
        }
        column_symbols(&rows, x, area.y + 1, body_height)
    });
    assert_thumb_progression(&columns[0], &columns[1], &columns[2], '┃');

    let rows = modal_rows(&app, &finalizer_review(&app, 3, 0), screen, area, false);
    assert!(rows.iter().all(|row| !row.contains('┃')));
}

#[test]
fn batch_delete_respects_read_only_mode() {
    let mut app = app();
    app.config.read_only = true;
    key(&mut app, KeyCode::Char(' '));
    ctrl(&mut app, 'd', Rect::new(0, 0, 100, 20));
    assert!(app.modal.is_none());
    assert!(matches!(key(&mut app, KeyCode::Char('p')), UiAction::None));
    assert!(app.status.contains("read-only"));
}

#[test]
fn finalizer_picker_combines_names_with_counts_and_selects_nothing() {
    let mut app = app_with_finalizers();
    for _ in 0..3 {
        key(&mut app, KeyCode::Char(' '));
        key(&mut app, KeyCode::Down);
    }
    ctrl(&mut app, 'x', Rect::new(0, 0, 100, 40));
    let Some(Modal::Finalizers {
        targets,
        names,
        selected,
        ..
    }) = &app.modal
    else {
        panic!("expected finalizer picker");
    };
    assert_eq!(targets.len(), 3);
    assert_eq!(
        names,
        &vec![("a.io/one".to_owned(), 2), ("b.io/two".to_owned(), 1)]
    );
    assert!(selected.is_empty());
    let rendered = render_to_string(&app, 120, 30);
    assert!(rendered.contains("Remove finalizers · 3 resources"));
    assert!(rendered.contains("1 without finalizers will be skipped"));
    assert!(rendered.contains("a.io/one  (2 resources)"));
    assert!(rendered.contains("b.io/two  (1 resource)"));
}

#[test]
fn finalizer_review_is_required_and_lists_exact_changes() {
    let mut app = app_with_finalizers();
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    ctrl(&mut app, 'x', Rect::new(0, 0, 100, 40));
    assert!(matches!(key(&mut app, KeyCode::Enter), UiAction::None));
    assert!(matches!(app.modal, Some(Modal::Finalizers { .. })));
    key(&mut app, KeyCode::Char(' '));
    assert!(matches!(key(&mut app, KeyCode::Enter), UiAction::None));
    assert!(matches!(app.modal, Some(Modal::FinalizerReview { .. })));
    let rendered = render_to_string(&app, 120, 30);
    assert!(rendered.contains("Review finalizer removal"));
    assert!(rendered.contains("Remove: a.io/one"));
    assert!(rendered.contains("Keep:   b.io/two"));
    assert!(rendered.contains("No matching finalizers; skipped"));
    key(&mut app, KeyCode::Backspace);
    assert!(matches!(
        &app.modal,
        Some(Modal::Finalizers { selected, .. }) if selected.len() == 1
    ));
    key(&mut app, KeyCode::Enter);
    let UiAction::RemoveFinalizers(removals) = key(&mut app, KeyCode::Enter) else {
        panic!("expected removals");
    };
    assert_eq!(removals.len(), 2);
    assert_eq!(removals[0].remove, ["a.io/one"]);
    assert_eq!(removals[0].expected, ["a.io/one", "b.io/two"]);
    assert_eq!(removals[1].target.identity.name, "first");
    assert!(app.modal.is_none());
}

#[test]
fn finalizer_removal_reports_missing_finalizers_and_respects_read_only() {
    let mut app = app();
    ctrl(&mut app, 'x', Rect::new(0, 0, 100, 40));
    assert!(app.modal.is_none());
    assert_eq!(app.status, "Selected resource has no finalizers");
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    ctrl(&mut app, 'x', Rect::new(0, 0, 100, 40));
    assert_eq!(app.status, "The selected resources have no finalizers");
    let mut app = app_with_finalizers();
    app.config.read_only = true;
    ctrl(&mut app, 'x', Rect::new(0, 0, 100, 40));
    assert!(app.modal.is_none());
    assert!(app.status.contains("read-only"));
}

#[test]
fn f_requests_reconcile_for_the_selected_resource() {
    let mut app = app();
    key(&mut app, KeyCode::Down);
    let UiAction::Reconcile(targets) = key(&mut app, KeyCode::Char('f')) else {
        panic!("expected reconcile");
    };
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].identity.kind, "Child");
}

#[test]
fn sync_indicator_replaces_the_activity_and_paused_tags_and_status_survives_refresh() {
    let mut app = app();
    app.loading = true;
    app.paused = true;
    app.status = "Deleted Child/child succeeded".into();
    let rendered = render_to_string(&app, 100, 20);
    assert!(!rendered.contains("[refreshing]"));
    assert!(!rendered.contains("[paused]"));
    assert_eq!(sync_indicator(&app).unwrap().1, "paused");
    let status_row = rendered
        .lines()
        .find(|line| line.contains("Deleted Child/child succeeded"))
        .unwrap();
    assert!(status_row.contains("paused"));
}

#[test]
fn overview_settle_is_ignored_when_refresh_is_paused_or_disabled() {
    let mut app = overview_app();
    let epoch = app.begin_overview_settle().unwrap();
    app.paused = true;
    assert!(!app.overview_settle_allowed(epoch));
    app.paused = false;
    assert!(app.overview_settle_allowed(epoch));
    app.cli.no_watch = true;
    assert!(!app.overview_settle_allowed(epoch));
}

#[test]
fn p_capital_pauses_the_overview_screen_only() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('P'));
    assert!(app.paused);
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char('t'));
    assert!(!app.paused);
    key(&mut app, KeyCode::Esc);
    assert!(app.paused);
}

#[test]
fn content_results_from_before_a_switch_are_dropped_but_mutations_still_report() {
    let mut app = connected_overview_app();
    let before = app.connection.content;
    let identity = app.snapshot.as_ref().unwrap().nodes[1].identity.clone();
    let content_kinds = [
        ActionKind::Describe(identity.clone()),
        ActionKind::Yaml(identity.clone()),
        ActionKind::Events(identity.clone()),
    ];
    let mutations = [
        ActionKind::Delete(DeletePropagation::Foreground),
        ActionKind::SetPaused(true),
        ActionKind::Reconcile,
        ActionKind::RemoveFinalizers,
        ActionKind::UpgradeRevision,
    ];
    for kind in content_kinds.iter().chain(&mutations) {
        assert!(app.accepts_action_result(kind, before));
    }

    app.connection.begin_switch("dev".into());
    for kind in &content_kinds {
        assert!(
            app.accepts_action_result(kind, before),
            "a switch that has not committed drops nothing"
        );
    }
    app.commit_context_switch();
    for kind in &content_kinds {
        assert!(!app.accepts_action_result(kind, before), "{kind:?}");
        assert!(app.accepts_action_result(kind, app.connection.content));
    }
    for kind in &mutations {
        assert!(app.accepts_action_result(kind, before), "{kind:?}");
    }
    app.finish_action(
        &ActionKind::SetPaused(true),
        Some(identity),
        Err("boom".into()),
    );
    assert!(
        app.modal.is_some(),
        "the mutation error still opens its modal"
    );
}

#[test]
fn every_read_only_refusal_reads_as_a_sentence() {
    let press = |app: &mut App, code: KeyCode, modifiers: KeyModifiers| {
        press_with(app, code, modifiers);
    };
    let cases = [
        (KeyCode::Char('d'), KeyModifiers::CONTROL, "Deleting"),
        (
            KeyCode::Char('x'),
            KeyModifiers::CONTROL,
            "Removing finalizers",
        ),
        (
            KeyCode::Char('f'),
            KeyModifiers::NONE,
            "Requesting a reconcile",
        ),
        (KeyCode::Char('p'), KeyModifiers::NONE, "Pausing"),
        (KeyCode::Char('e'), KeyModifiers::NONE, "Editing"),
    ];
    for (code, modifiers, phrase) in cases {
        let mut app = app();
        app.config.read_only = true;
        press(&mut app, code, modifiers);
        assert_eq!(
            app.status,
            format!("{phrase} is disabled in read-only mode")
        );
    }
    let mut overview = overview_app();
    overview.config.read_only = true;
    key(&mut overview, KeyCode::Char('u'));
    assert_eq!(overview.status, "Upgrading is disabled in read-only mode");
    for change in [
        state::Change::Delete,
        state::Change::Edit,
        state::Change::Pause,
        state::Change::Reconcile,
        state::Change::RemoveFinalizers,
        state::Change::Upgrade,
    ] {
        assert!(change.phrase().chars().next().unwrap().is_uppercase());
    }
}

#[test]
fn exclusion_and_finalizer_counts_use_the_right_number() {
    let mut app = app();
    app.open_exclude_picker();
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.status, "1 resource kind excluded");
    app.open_exclude_picker();
    key(&mut app, KeyCode::Char('x'));
    key(&mut app, KeyCode::Enter);
    assert!(
        app.status.ends_with("resource kinds excluded"),
        "{}",
        app.status
    );
    app.open_exclude_picker();
    key(&mut app, KeyCode::Char('a'));
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.status, "All resource kinds shown");
}

#[test]
fn overview_ctrl_x_reaches_the_finalizer_check_for_the_highlighted_row() {
    let mut app = overview_app();
    select_named(&mut app, "old");
    press_with(&mut app, KeyCode::Char('x'), KeyModifiers::CONTROL);
    assert!(app.modal.is_none());
    assert_eq!(app.status, "Selected resource has no finalizers");
}

#[test]
fn overview_edit_targets_the_highlighted_row_and_ignores_marks() {
    let mut app = overview_app();
    select_named(&mut app, "old");
    let highlighted = app.selected_target().unwrap();
    app.marked.insert(
        highlighted.identity.clone(),
        highlighted.expected_uid.clone(),
    );
    key(&mut app, KeyCode::Down);
    let UiAction::Edit(target) = key(&mut app, KeyCode::Char('e')) else {
        panic!("expected edit");
    };
    assert_eq!(target.identity, app.selected_target().unwrap().identity);
}

#[test]
fn overview_ctrl_d_confirms_the_marked_rows_or_the_highlighted_one() {
    let mut app = overview_app();
    select_named(&mut app, "old");
    let highlighted = app.selected_target().unwrap();
    press_with(&mut app, KeyCode::Char('d'), KeyModifiers::CONTROL);
    let Some(Modal::Delete { targets, .. }) = &app.modal else {
        panic!("expected delete confirmation");
    };
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].identity, highlighted.identity);

    app.modal = None;
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    press_with(&mut app, KeyCode::Char('d'), KeyModifiers::CONTROL);
    let Some(Modal::Delete { targets, .. }) = &app.modal else {
        panic!("expected delete confirmation");
    };
    assert_eq!(targets.len(), 2);
}

#[test]
fn overview_counts_split_roots_from_nested_and_count_attention_and_paused() {
    let nested = xr_json("nested", "XApp", false, false, &[]);
    let roots = vec![
        xr_json("a", "XDb", true, false, &[nested]),
        xr_json("b", "XDb", false, true, &[]),
        xr_json("c", "XApp", true, false, &[]),
    ];
    let roots = roots
        .into_iter()
        .map(|root| serde_json::from_value(root).unwrap())
        .collect();
    let snapshot = Snapshot::project_forest(roots).unwrap();
    assert_eq!(
        screen::overview_counts(&snapshot),
        screen::OverviewCounts {
            xrs: 4,
            managed: 0,
            roots: 3,
            kinds: 2,
            need_attention: 2,
            paused: 1,
        }
    );
    assert_eq!(
        screen::overview_counts(&Snapshot::project_forest(Vec::new()).unwrap()),
        screen::OverviewCounts::default()
    );
}

#[tokio::test]
async fn every_mutation_and_the_trace_are_refused_while_a_switch_is_pending() {
    let refused = contexts::SWITCHING_STATUS;
    for (code, modifiers) in [
        (KeyCode::Char('p'), KeyModifiers::NONE),
        (KeyCode::Char('f'), KeyModifiers::NONE),
        (KeyCode::Char('u'), KeyModifiers::NONE),
        (KeyCode::Char('t'), KeyModifiers::NONE),
    ] {
        let mut app = switching_app();
        select_named(&mut app, "old");
        let action = press_with(&mut app, code, modifiers);
        assert!(matches!(action, UiAction::None), "{code:?}");
        assert_eq!(app.status, refused, "{code:?}");
        assert!(
            app.modal.is_none() && app.screen == Screen::Overview,
            "{code:?}"
        );
    }
    for (code, modifiers) in [
        (KeyCode::Char('d'), KeyModifiers::CONTROL),
        (KeyCode::Char('x'), KeyModifiers::CONTROL),
        (KeyCode::Char('p'), KeyModifiers::NONE),
        (KeyCode::Char('f'), KeyModifiers::NONE),
        (KeyCode::Char('e'), KeyModifiers::NONE),
    ] {
        let mut trace = app();
        trace.connection.begin_switch("dev".into());
        let action = press_with(&mut trace, code, modifiers);
        assert!(matches!(action, UiAction::None), "{code:?}");
        assert_eq!(trace.status, refused, "{code:?}");
        assert!(trace.modal.is_none(), "{code:?}");
    }
    let mut upgrade = app_for_upgrades();
    open_upgrade(&mut upgrade);
    with_full_revisions(&mut upgrade);
    upgrade.connection.begin_switch("dev".into());
    key(&mut upgrade, KeyCode::Char('u'));
    assert_eq!(upgrade.status, refused);
    assert!(upgrade.modal.is_none());
}

#[test]
fn a_confirmed_pause_over_a_mix_still_asks_which_way() {
    let mut app = hidden_marks_app();
    let identity = app.snapshot.as_ref().unwrap().nodes[1].identity.clone();
    let mut snapshot = (**app.snapshot.as_ref().unwrap()).clone();
    let index = snapshot.by_identity[&identity];
    let mut nodes = snapshot.nodes.to_vec();
    nodes[index].paused = true;
    snapshot.nodes = nodes.into();
    app.snapshot = Some(Arc::new(snapshot));
    key(&mut app, KeyCode::Char('p'));
    assert_eq!(confirm_modal(&app), (1, 2));
    key(&mut app, KeyCode::Enter);
    assert!(matches!(
        app.modal,
        Some(Modal::PauseChoice { paused: 1, .. })
    ));
}

#[test]
fn rows_under_a_collapsed_header_count_as_hidden() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('a'));
    let header = app.snapshot.as_ref().unwrap().nodes[0].identity.clone();
    app.collapsed.insert(header);
    key(&mut app, KeyCode::Char('f'));
    let (hidden, total) = confirm_modal(&app);
    assert!(hidden >= 1 && hidden <= total, "{hidden} of {total}");
}

#[test]
fn read_only_refuses_before_the_confirmation_is_offered() {
    let mut app = hidden_marks_app();
    app.config.read_only = true;
    key(&mut app, KeyCode::Char('f'));
    assert!(app.modal.is_none() && app.status.contains("read-only"));
}
