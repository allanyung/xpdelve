use super::*;

#[test]
fn filter_matches_are_highlighted_in_rows_and_field_filters_only_mark_their_field() {
    let draw = |filter: &str| {
        let mut app = app();
        app.filter = filter.into();
        let area = Rect::new(0, 0, 100, 16);
        let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
        terminal
            .draw(|frame| render_tree(frame, area, &app))
            .unwrap();
        (app, terminal.backend().buffer().clone())
    };
    let cells = |buffer: &ratatui::buffer::Buffer, symbol: &str| {
        (0..100)
            .filter(|x| buffer.cell((*x, 3)).unwrap().symbol() == symbol)
            .collect::<Vec<_>>()
    };

    let (app, buffer) = draw("child");
    let yellow = app.theme.palette.yellow();
    for column in cells(&buffer, "C").into_iter().chain(cells(&buffer, "h")) {
        assert_eq!(buffer.cell((column, 3)).unwrap().fg, yellow);
    }
    assert!(!cells(&buffer, "C").is_empty());
    assert_ne!(buffer.cell((1, 2)).unwrap().fg, yellow);

    let (app, buffer) = draw("kind:chi");
    let uppercase = cells(&buffer, "C")[0];
    assert_eq!(
        buffer.cell((uppercase, 3)).unwrap().fg,
        app.theme.palette.yellow()
    );
    let lowercase = *cells(&buffer, "c").last().unwrap();
    assert_ne!(
        buffer.cell((lowercase, 3)).unwrap().fg,
        app.theme.palette.yellow()
    );
}

#[test]
fn table_title_fits_drops_in_rank_order_and_marks_the_drop() {
    let parts = sample_parts();
    let full = " Resources [3/8] · /query · Kind: XDb · Health: Unhealthy · Upgradable · Excluded: a · Find: x · 2 marked ";
    assert_eq!(table_title(&parts, full.width()), full);
    let expected = [(
        full.width() - 1,
        " Resources [3/8] · /query · Kind: XDb · Health: Unhealthy · Upgradable · Find: x · 2 marked … ",
    )];
    for (width, text) in expected {
        let title = table_title(&parts, width);
        assert!(title.width() <= width, "{title:?}");
        assert!(title.starts_with(" Resources [3/8]"), "{title:?}");
        assert!(title.ends_with("… ") || title == text, "{title:?}");
    }
    let mut drops = Vec::new();
    let mut last = String::new();
    for width in (1..=full.width()).rev() {
        let title = table_title(&parts, width);
        assert!(title.width() <= width, "{width}: {title:?}");
        if title != last {
            drops.push(title.clone());
            last = title;
        }
    }
    let after_first = &drops[1];
    assert!(!after_first.contains("Excluded") && after_first.contains("Find: x"));
    let after_second = &drops[2];
    assert!(!after_second.contains("Find: x") && after_second.contains("Kind: XDb"));
    let essential = table_title(&parts, " Resources [3/8] … ".width());
    assert_eq!(essential, " Resources [3/8] … ");
}

#[test]
fn space_marks_without_moving_and_esc_clears_marks_before_filters() {
    let mut app = app();
    app.filter = "root".into();
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.marked.len(), 1);
    assert_eq!(app.selection.visible_index, 0);
    key(&mut app, KeyCode::Char(' '));
    assert!(app.marked.is_empty());
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Esc);
    assert!(app.marked.is_empty());
    assert_eq!(app.filter, "root");
    key(&mut app, KeyCode::Esc);
    assert!(app.filter.is_empty());
}

#[test]
fn checkboxes_appear_for_all_rows_once_anything_is_marked_and_stay_pinned() {
    let mut app = app();
    let area = Rect::new(0, 0, 50, 16);
    let tree = resource_tree_area(area).unwrap();
    let before = rendered_tree(&app, tree).unwrap();
    assert!(before.lines[0].starts_with("OBJECT"));
    assert!(before.lines.iter().all(|line| !line.contains("[ ]")));
    key(&mut app, KeyCode::Char(' '));
    let one = rendered_tree(&app, tree).unwrap();
    assert!(one.lines[0].starts_with("    OBJECT"));
    assert!(one.lines[1].starts_with("[x] "));
    assert!(one.lines[2].starts_with("[ ] "));
    for (before, after) in before.lines.iter().zip(&one.lines) {
        assert_eq!(before.width(), after.width());
    }
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(rendered_tree(&app, tree).unwrap().lines[2].starts_with("[x] "));
    press(&mut app, KeyCode::Char('l'), area);
    let scrolled = rendered_tree(&app, tree).unwrap();
    assert!(scrolled.lines[1].starts_with("[x] "));
    let mut terminal = Terminal::new(TestBackend::new(100, 16)).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("2 marked"));
    assert!(rendered.contains("[x]"));
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Left);
    terminal.draw(|frame| render(frame, &app)).unwrap();
    assert!(
        terminal
            .backend()
            .to_string()
            .contains("2 marked (1 hidden)")
    );
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    app.resource_horizontal_scroll = 0;
    assert!(app.marked.is_empty());
    assert_eq!(rendered_tree(&app, tree).unwrap().lines, before.lines);
}

#[test]
fn marks_are_dropped_when_a_resource_is_recreated_or_removed() {
    let mut app = app();
    let with_uid = |child_uid: &str| {
        Snapshot::parse(
            format!(
                r#"{{"object":{{"apiVersion":"v1","kind":"Root","metadata":{{"name":"root","uid":"r"}}}},"children":[{{"object":{{"apiVersion":"v1","kind":"Child","metadata":{{"name":"child","uid":"{child_uid}"}}}}}}]}}"#
            )
            .as_bytes(),
        )
        .unwrap()
    };
    app.apply_snapshot(with_uid("a"));
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.marked.len(), 2);
    app.apply_snapshot(with_uid("b"));
    assert_eq!(app.marked.len(), 1);
    assert!(app.marked.keys().all(|identity| identity.kind == "Root"));
    app.apply_resource_not_found();
    assert!(app.marked.is_empty());
}

#[test]
fn ctrl_d_lists_every_marked_resource_and_enter_deletes_them_all() {
    let mut app = app();
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Up);
    ctrl(&mut app, 'd', Rect::new(0, 0, 100, 20));
    let rendered = render_to_string(&app, 120, 24);
    assert!(rendered.contains("Delete 2 resources"));
    assert!(rendered.contains("Root/root"));
    assert!(rendered.contains("Child/child"));
    let UiAction::Delete(targets, DeletePropagation::Foreground) = key(&mut app, KeyCode::Enter)
    else {
        panic!("expected batch delete");
    };
    assert_eq!(
        targets
            .iter()
            .map(|target| target.identity.kind.as_str())
            .collect::<Vec<_>>(),
        ["Root", "Child"]
    );
}

#[test]
fn ctrl_d_without_marks_targets_only_the_highlighted_resource() {
    let mut app = app();
    key(&mut app, KeyCode::Down);
    ctrl(&mut app, 'd', Rect::new(0, 0, 100, 20));
    let Some(Modal::Delete { targets, .. }) = &app.modal else {
        panic!("expected delete confirmation");
    };
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].identity.kind, "Child");
}

#[test]
fn p_on_uniform_marks_applies_one_direction_and_mixed_marks_ask() {
    let mut app = app_with_paused_child(true);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    let UiAction::SetPaused(targets, false) = key(&mut app, KeyCode::Char('p')) else {
        panic!("all paused should unpause");
    };
    assert_eq!(targets.len(), 2);

    let mut app = app_with_paused_child(false);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(matches!(key(&mut app, KeyCode::Char('p')), UiAction::None));
    assert!(matches!(
        app.modal,
        Some(Modal::PauseChoice {
            paused: 1,
            pause: true,
            ..
        })
    ));
    let rendered = render_to_string(&app, 100, 20);
    assert!(rendered.contains("1 paused, 1 not paused"));
    assert!(rendered.contains("Pause all"));
    key(&mut app, KeyCode::Down);
    let UiAction::SetPaused(targets, false) = key(&mut app, KeyCode::Enter) else {
        panic!("expected unpause all");
    };
    assert_eq!(targets.len(), 2);
}

#[test]
fn batch_completion_clears_marks_and_reports_partial_failures() {
    let mut app = app();
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    let identities: Vec<_> = app.marked.keys().cloned().collect();
    app.active_mutations.extend(identities.iter().cloned());
    assert!(app.finish_batch(&ActionKind::SetPaused(true), &identities, &[], Ok(None)));
    assert!(app.marked.is_empty());
    assert!(app.active_mutations.is_empty());

    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Char(' '));
    let identities: Vec<_> = app.marked.keys().cloned().collect();
    let failed: Vec<_> = identities
        .iter()
        .filter(|identity| identity.kind == "Root")
        .cloned()
        .collect();
    app.active_mutations.extend(identities.iter().cloned());
    assert!(!app.finish_batch(
        &ActionKind::Delete(DeletePropagation::Foreground),
        &identities,
        &failed,
        Err("1 of 2 resources failed".into())
    ));
    assert_eq!(app.marked.keys().cloned().collect::<Vec<_>>(), failed);
    assert!(app.active_mutations.is_empty());
    assert!(matches!(
        app.modal,
        Some(Modal::Text {
            kind: ContentKind::Error,
            ..
        })
    ));
}

#[test]
fn finalizer_review_can_be_cancelled_and_targets_highlighted_without_marks() {
    let mut app = app_with_finalizers();
    ctrl(&mut app, 'x', Rect::new(0, 0, 100, 40));
    let Some(Modal::Finalizers { targets, .. }) = &app.modal else {
        panic!("expected picker");
    };
    assert_eq!(targets.len(), 1);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Enter);
    assert!(matches!(app.modal, Some(Modal::FinalizerReview { .. })));
    key(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
}

#[test]
fn upgrade_view_marks_only_eligible_visible_resources() {
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    with_full_revisions(&mut app);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(app.upgrade_marked.is_empty());
    assert!(app.status.contains("No revision upgrade"));
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.upgrade_marked.len(), 1);
    assert!(app.marked.is_empty());
    key(&mut app, KeyCode::Char(' '));
    assert!(app.upgrade_marked.is_empty());

    // `a` marks visible eligible rows only: collapsing hides the children.
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.upgrade_marked.len(), 1);
    app.upgrade_marked.clear();
    app.apply_snapshot(
        Snapshot::parse(
            format!(
                r#"{},"children":[{}}}]}}"#,
                xr(
                    "top",
                    "XDb",
                    r#"{"compositionRef":{"name":"db"},"compositionUpdatePolicy":"Manual","compositionRevisionRef":{"name":"db-1"}}"#
                ),
                xr(
                    "inner",
                    "XDb",
                    r#"{"compositionRef":{"name":"db"},"compositionUpdatePolicy":"Manual","compositionRevisionRef":{"name":"db-2"}}"#
                ),
            )
            .as_bytes(),
        )
        .unwrap(),
    );
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.upgrade_marked.len(), 1);
    assert!(
        app.upgrade_marked
            .keys()
            .all(|identity| identity.name == "top")
    );
}

#[test]
fn upgrade_completion_clears_only_upgrade_marks() {
    let mut app = app_for_upgrades();
    key(&mut app, KeyCode::Char(' '));
    let identity = app.marked.keys().next().cloned().unwrap();
    app.upgrade_marked.insert(identity.clone(), None);
    app.active_mutations.insert(identity.clone());
    assert!(app.finish_action(
        &ActionKind::UpgradeRevision,
        Some(identity.clone()),
        Ok(None)
    ));
    assert!(app.upgrade_marked.is_empty());
    assert_eq!(app.marked.len(), 1);
    app.finish_action(&ActionKind::SetPaused(true), Some(identity), Ok(None));
    assert!(app.marked.is_empty());
}

#[test]
fn f_requests_reconcile_for_every_marked_resource() {
    let mut app = app_for_upgrades();
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    let UiAction::Reconcile(targets) = key(&mut app, KeyCode::Char('f')) else {
        panic!("expected reconcile");
    };
    assert_eq!(targets.len(), 2);
}

#[test]
fn reconcile_completion_clears_only_the_normal_marks() {
    let mut app = app();
    key(&mut app, KeyCode::Char(' '));
    let identity = app.marked.keys().next().cloned().unwrap();
    app.active_mutations.insert(identity.clone());
    assert!(app.finish_action(&ActionKind::Reconcile, Some(identity), Ok(None)));
    assert!(app.marked.is_empty());
    assert_eq!(app.status, "Request reconcile succeeded");
}

#[test]
fn upgrade_menu_marks_unmarks_and_reviews_only_the_clicked_resource() {
    let area = Rect::new(0, 0, 100, 20);
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    right_click(&mut app, area, 1);
    assert!(click_menu_label(&mut app, area, "Mark upgrade").is_none());
    assert_eq!(app.upgrade_marked.len(), 1);
    assert!(app.modal.is_none());

    right_click(&mut app, area, 1);
    assert!(menu_labels(&app).contains(&"Unmark upgrade"));
    assert!(!menu_labels(&app).contains(&"Mark upgrade"));
    assert!(click_menu_label(&mut app, area, "Unmark upgrade").is_none());
    assert!(app.upgrade_marked.is_empty());

    // Review applies to the clicked resource even when others are marked.
    key(&mut app, KeyCode::Char('a'));
    right_click(&mut app, area, 1);
    assert!(click_menu_label(&mut app, area, "Review upgrade").is_none());
    let Some(Modal::UpgradeReview { plans, .. }) = &app.modal else {
        panic!("expected review");
    };
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].target.identity.name, "old");
}

#[test]
fn upgrade_menu_omits_review_in_read_only_mode_but_keeps_marking() {
    let area = Rect::new(0, 0, 100, 20);
    let mut app = app_for_upgrades();
    app.config.read_only = true;
    open_upgrade(&mut app);
    right_click(&mut app, area, 1);
    let labels = menu_labels(&app);
    assert!(labels.contains(&"Mark upgrade"));
    assert!(!labels.contains(&"Review upgrade"));
    // A menu opened earlier still refuses to review once read-only applies.
    app.modal = None;
    app.config.read_only = false;
    right_click(&mut app, area, 1);
    app.config.read_only = true;
    click_menu_label(&mut app, area, "Review upgrade");
    assert!(app.modal.is_none());
    assert!(app.status.contains("read-only"));
}

#[test]
fn header_rows_cannot_be_marked() {
    let mut app = app_with_header_selected();
    key(&mut app, KeyCode::Char(' '));
    assert!(app.marked.is_empty());
    app.toggle_mark_at(0);
    assert!(app.marked.is_empty());
    app.upgrade_view = true;
    key(&mut app, KeyCode::Char(' '));
    assert!(app.upgrade_marked.is_empty());
    key(&mut app, KeyCode::Char('a'));
    let marked: Vec<_> = app
        .upgrade_marked
        .keys()
        .map(|id| id.name.as_str())
        .collect();
    assert_eq!(marked, ["old"]);
    assert!(app.action_nodes().is_empty());
    assert!(app.action_targets().is_empty());
    assert!(app.selected_target().is_none());
}

#[test]
fn apply_overview_reconciles_selection_and_marks_by_identity() {
    let mut app = overview_app();
    select_named(&mut app, "new");
    key(&mut app, KeyCode::Char(' '));
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.marked.len(), 2);
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(
        generation,
        Ok(overview_load(&[
            ("other", "XApp", "db-1"),
            ("old", "XDb", "db-1"),
        ])),
    );
    assert_eq!(app.marked.len(), 1);
    assert!(app.marked.keys().all(|identity| identity.name == "old"));
    assert_eq!(app.selected_node().unwrap().identity.name, "old");

    let mut skipped = overview_load(&[("old", "XDb", "db-1")]);
    skipped.skipped = vec![crate::overview::SkippedType {
        kind: "Gone".into(),
        group: "example.io".into(),
        reason: crate::overview::SkipReason::NotReadable,
    }];
    app.apply_overview(generation, Ok(skipped));
    assert_eq!(
        app.status, "",
        "a skipped kind no longer writes to the status line"
    );
    assert!(app.modal.is_none());
}

#[test]
fn overview_a_marks_only_visible_upgradable_rows() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('a'));
    let mut names: Vec<_> = app.marked.keys().map(|id| id.name.clone()).collect();
    names.sort();
    assert_eq!(names, ["old", "other"]);
    assert!(app.upgrade_marked.is_empty());

    app.marked.clear();
    app.filter = "oth".into();
    app.set_selection(0);
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.marked.len(), 1);
    assert!(app.marked.keys().all(|id| id.name == "other"));
}

#[test]
fn overview_f_requests_reconcile_for_marked_or_highlighted_resources_but_not_headers() {
    let mut app = overview_app();
    select_named(&mut app, "old");
    let UiAction::Reconcile(targets) = key(&mut app, KeyCode::Char('f')) else {
        panic!("expected reconcile");
    };
    let names: Vec<_> = targets.iter().map(|t| t.identity.name.as_str()).collect();
    assert_eq!(names, ["old"]);

    key(&mut app, KeyCode::Char('a'));
    let UiAction::Reconcile(targets) = key(&mut app, KeyCode::Char('f')) else {
        panic!("expected reconcile");
    };
    let mut names: Vec<_> = targets.iter().map(|t| t.identity.name.clone()).collect();
    names.sort();
    assert_eq!(names, ["old", "other"]);

    app.marked.clear();
    app.set_selection(0);
    assert!(
        app.selected_node()
            .is_some_and(|n| n.role == NodeRole::Header)
    );
    assert!(matches!(key(&mut app, KeyCode::Char('f')), UiAction::None));
}

#[test]
fn esc_clears_marks_then_upgradable_with_the_other_filters_then_returns_from_a_trace() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('v'));
    app.filter = "o".into();
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char(' '));
    assert!(!app.marked.is_empty());
    key(&mut app, KeyCode::Esc);
    assert!(app.marked.is_empty() && app.upgradable_only && !app.filter.is_empty());
    key(&mut app, KeyCode::Esc);
    assert!(!app.upgradable_only && app.filter.is_empty());
    assert_eq!(app.status, "Showing all resources");

    key(&mut app, KeyCode::Char('v'));
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char('t'));
    assert_eq!(app.screen, Screen::Trace);
    assert!(!app.upgradable_only);
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.screen, Screen::Overview);
    assert!(app.upgradable_only, "the stash restores the filter");
    key(&mut app, KeyCode::Esc);
    assert!(!app.upgradable_only);
    assert_eq!(app.screen, Screen::Overview);
}

#[test]
fn overview_footer_keeps_mark_and_pause_before_the_upgrade_hints() {
    let groups = overview_footer_groups(false);
    let typical = footer_text(&overview_app(), 150, 30);
    assert!(
        typical.contains("Space:mark") && typical.contains("p:pause"),
        "{typical}"
    );
    let order = [
        "?:help",
        "d:describe",
        "Space:mark",
        "p:pause",
        "u:upgrade",
        "a:mark upgradable",
        "f:reconcile",
        "s:status",
        "Left/Right",
        "t:trace",
        "v:upgradable",
    ];
    let mut previous_width = usize::MAX;
    for width in (30..=200).rev() {
        let line = fit_hints(&groups, width);
        let kept = order.iter().filter(|hint| line.contains(**hint)).count();
        let prefix = order.iter().take(kept).all(|hint| line.contains(*hint));
        assert!(prefix, "{width}: {line}");
        assert!(line.width() <= previous_width);
        previous_width = line.width();
    }
}

#[test]
fn ctx_is_a_palette_command_and_opens_the_picker_marking_the_current_context() {
    let mut app = connected_overview_app();
    app.open_palette();
    app.input = "ctx".into();
    assert!(
        app.palette_entries()
            .iter()
            .any(|entry| entry.action == PaletteAction::SwitchContext && entry.label == "ctx")
    );
    app.open_context_picker_with(context_entries(), Some("prod".into()));
    let rendered = render_to_string(&app, 100, 30);
    assert!(rendered.contains("Switch context"), "{rendered}");
    let row = |name: &str| {
        rendered
            .lines()
            .find(|line| {
                line.contains(name) && line.contains("eks")
                    || line.contains("kind-dev") && name == "dev"
            })
            .unwrap_or_else(|| panic!("{name}: {rendered}"))
            .to_owned()
    };
    assert!(row("prod").contains("● prod"), "{}", row("prod"));
    assert!(row("prod").contains("eks-prod"));
    assert!(!row("staging").contains('●'));
    assert!(row("dev").contains("kind-dev"));
    let order: Vec<_> = ["dev", "prod", "staging"]
        .iter()
        .map(|name| rendered.find(&format!(" {name}")).unwrap())
        .collect();
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{order:?}");
    app.config.ui.ascii = true;
    assert!(render_to_string(&app, 100, 30).contains("* prod"));
}

fn branch_row(app: &App) -> Option<String> {
    rendered_tree(app, Rect::new(0, 0, 100, 20))
        .unwrap()
        .lines
        .into_iter()
        .find(|line| line.contains("XDb/branch"))
}

#[test]
fn the_disclosure_marker_follows_collapse_state_only_while_it_applies() {
    let mut app = collapsed_branch_app();
    assert!(branch_row(&app).unwrap().contains("▸ XDb/branch"));
    assert!(!visible_names(&app).contains(&"leaf".to_owned()));
    assert!(app.collapse_applies());
    app.kind_filter = Some(resource_kind("example.io", "XDb"));
    assert!(
        app.collapse_applies(),
        "the kind filter keeps collapse state"
    );
    app.kind_filter = None;

    app.filter = "leaf".into();
    assert!(!app.collapse_applies());
    assert!(
        branch_row(&app).unwrap().contains("▾ XDb/branch"),
        "text filter"
    );
    app.filter.clear();

    app.health_filter = HealthFilter::Unhealthy;
    assert!(
        branch_row(&app).unwrap().contains("▾ XDb/branch"),
        "health filter"
    );
    assert!(visible_names(&app).contains(&"leaf".to_owned()));
    app.health_filter = HealthFilter::All;

    open_upgrade(&mut app);
    assert!(branch_row(&app).unwrap().contains("▸ XDb/branch"));
    key(&mut app, KeyCode::Char('v'));
    assert!(app.upgradable_only && !app.collapse_applies());
    assert!(
        branch_row(&app).unwrap().contains("▾ XDb/branch"),
        "upgradable filter"
    );
    key(&mut app, KeyCode::Char('v'));
    assert!(
        branch_row(&app).unwrap().contains("▸ XDb/branch"),
        "no filter again"
    );
}

#[test]
fn a_filtered_out_child_does_not_change_the_marker_rule() {
    let mut app = collapsed_branch_app();
    app.filter = "branch".into();
    assert!(!visible_names(&app).contains(&"leaf".to_owned()));
    assert!(
        branch_row(&app).unwrap().contains("▸ XDb/branch"),
        "no visible child: the marker follows collapsed as before"
    );
}

fn resources_row(app: &App) -> String {
    panel_lines(app, Some(80))[0].1.clone().unwrap()
}

#[test]
fn the_resources_row_carries_a_persistent_marker_for_skipped_stale_and_unreadable_kinds() {
    let timed_out = |kind: &str| skip(kind, "g.io", "timed out after 15s");
    let forbidden = |kind: &str| skip(kind, "g.io", "not readable");
    let cases = [
        (vec![], vec![], ""),
        (vec![timed_out("A")], vec![], " · ⚠ 1 kind skipped"),
        (
            vec![timed_out("A"), timed_out("B")],
            vec![],
            " · ⚠ 2 kinds skipped",
        ),
        (vec![], vec![timed_out("A")], " · ⚠ 1 kind stale"),
        (
            vec![],
            vec![timed_out("A"), timed_out("B")],
            " · ⚠ 2 kinds stale",
        ),
        (vec![forbidden("S")], vec![], " · 1 not readable"),
        (
            vec![timed_out("A"), forbidden("S"), forbidden("T")],
            vec![timed_out("C")],
            " · ⚠ 1 kind skipped · ⚠ 1 kind stale · 2 not readable",
        ),
    ];
    for (skipped, stale, marker) in cases {
        let mut app = overview_app();
        let generation = app.overview.as_ref().unwrap().generation;
        app.apply_overview(generation, Ok(load_with(skipped, stale)));
        let row = resources_row(&app);
        assert!(
            row.ends_with(&format!("1 kind{marker}")),
            "{marker:?}: {row}"
        );
    }
}

#[test]
fn the_marker_is_ascii_without_the_warning_glyph_and_keeps_its_tones() {
    let mut app = overview_app();
    app.config.ui.ascii = true;
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(
        generation,
        Ok(load_with(
            vec![skip("A", "g.io", "boom"), skip("S", "g.io", "not readable")],
            vec![],
        )),
    );
    let row = resources_row(&app);
    assert!(
        row.ends_with("| ! 1 kind skipped | 1 not readable"),
        "{row}"
    );
    assert!(!row.contains('\u{26a0}'));
    let marker = panel::skip_marker(app.overview.as_ref().unwrap(), " · ", false);
    assert_eq!(
        marker.iter().map(|(_, tone)| *tone).collect::<Vec<_>>(),
        [inspector::Tone::Lag, inspector::Tone::Subtle]
    );
}

#[test]
fn the_marker_survives_a_narrow_resources_column_by_trimming_the_figures_first() {
    let mut app = overview_app();
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(
        generation,
        Ok(load_with(vec![skip("A", "g.io", "boom")], vec![])),
    );
    let rows = panel::overview_panel_rows(&app, Some(40));
    let resources = rows[0].right.as_ref().unwrap();
    let text: String = resources
        .spans
        .iter()
        .map(|(text, _)| text.as_str())
        .collect();
    assert!(text.ends_with("⚠ 1 kind skipped"), "{text}");
    assert!(text.width() <= 40, "{text}");
}

#[test]
fn a_clean_load_has_no_marker_and_a_skip_never_overwrites_the_status_line() {
    let mut app = overview_app();
    let generation = app.overview.as_ref().unwrap().generation;
    app.status = "Marked 2 visible upgrades".into();
    app.apply_overview(
        generation,
        Ok(load_with(vec![skip("A", "g.io", "boom")], vec![])),
    );
    assert_eq!(app.status, "Marked 2 visible upgrades");
    assert!(resources_row(&app).contains("skipped"));
    app.apply_overview(generation, Ok(load_with(vec![], vec![])));
    assert!(!resources_row(&app).contains('⚠'));
    assert_eq!(app.status, "Marked 2 visible upgrades");
}

#[test]
fn marking_and_discovery_statuses_use_the_right_number() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.status, "Marked 2 visible upgrades");
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.status, "Marked 0 visible upgrades");
    app.marked.clear();
    app.filter = "old".into();
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.status, "Marked 1 visible upgrade");

    let mut view = app_for_upgrades();
    open_upgrade(&mut view);
    let generation = view.revisions.begin_refresh();
    view.apply_revisions(generation, Ok(Vec::new()));
    assert_eq!(view.status, "0 revision upgrades available");
}

#[test]
fn overview_p_toggles_pause_on_marked_rows_and_read_only_blocks_it() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('a'));
    let UiAction::SetPaused(targets, true) = key(&mut app, KeyCode::Char('p')) else {
        panic!("expected pause");
    };
    assert_eq!(targets.len(), 2);

    app.config.read_only = true;
    assert!(matches!(key(&mut app, KeyCode::Char('p')), UiAction::None));
    assert!(app.status.contains("read-only"));
    key(&mut app, KeyCode::Char('u'));
    assert!(app.modal.is_none());
    assert!(app.status.contains("read-only"));
}

#[test]
fn panel_upgrades_row_reports_checking_unavailable_and_marks() {
    use inspector::Tone;
    let mut app = overview_app();
    app.revisions = RevisionDiscovery::loading();
    assert_eq!(panel_lines(&app, None)[1].0, "Upgrades checking...");
    app.revisions = RevisionDiscovery::failed();
    assert_eq!(panel_lines(&app, None)[1].0, "Upgrades unavailable");
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![
        revision("db-1", "db", 1, "XDb"),
        revision("db-3", "db", 3, "XDb"),
        revision("db-2", "db", 2, "XApp"),
    ]));
    key(&mut app, KeyCode::Char('a'));
    let rows = panel::overview_panel_rows(&app, None);
    assert_eq!(panel_text(&rows[1]).0, "Upgrades 2 available · 2 marked");
    assert_eq!(panel_tones(&rows[1].left)[0], Tone::Resource);
    app.marked.clear();
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![
        revision("db-1", "db", 1, "XDb"),
        revision("db-1", "db", 1, "XApp"),
    ]));
    let rows = panel::overview_panel_rows(&app, None);
    assert_eq!(panel_tones(&rows[1].left)[0], Tone::Revision);
}

#[test]
fn p_and_f_ask_before_changing_marked_resources_the_view_hides() {
    let mut app = hidden_marks_app();
    assert!(matches!(key(&mut app, KeyCode::Char('f')), UiAction::None));
    assert_eq!(confirm_modal(&app), (1, 2));
    let shown = render_to_string(&app, 100, 30);
    assert!(
        shown.contains("1 of 2 marked resources is hidden. Apply to all 2?"),
        "{shown}"
    );
    assert!(
        shown.contains("Enter:apply") && shown.contains("Esc:cancel"),
        "{shown}"
    );
    let UiAction::Reconcile(targets) = key(&mut app, KeyCode::Enter) else {
        panic!("Enter applies to every marked resource");
    };
    assert_eq!(targets.len(), 2);
    assert!(app.modal.is_none());

    key(&mut app, KeyCode::Char('f'));
    assert!(matches!(key(&mut app, KeyCode::Esc), UiAction::None));
    assert!(app.modal.is_none() && app.marked.len() == 2);

    let UiAction::None = key(&mut app, KeyCode::Char('p')) else {
        panic!("pause asks first too");
    };
    assert_eq!(confirm_modal(&app), (1, 2));
    let UiAction::SetPaused(targets, true) = key(&mut app, KeyCode::Enter) else {
        panic!("every target is unpaused, so confirming pauses them");
    };
    assert_eq!(targets.len(), 2);
}

#[test]
fn no_confirmation_when_everything_marked_is_visible_or_nothing_is_marked() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('a'));
    assert!(matches!(
        key(&mut app, KeyCode::Char('f')),
        UiAction::Reconcile(_)
    ));
    assert!(app.modal.is_none());

    let mut single = overview_app();
    select_named(&mut single, "old");
    single.filter = "zzz-nothing".into();
    assert!(single.marked.is_empty());
    assert!(matches!(
        key(&mut single, KeyCode::Char('f')),
        UiAction::None
    ));
    assert!(
        single.modal.is_none(),
        "a lone highlighted resource never asks"
    );

    let mut highlighted = overview_app();
    select_named(&mut highlighted, "old");
    assert!(matches!(
        key(&mut highlighted, KeyCode::Char('f')),
        UiAction::Reconcile(_)
    ));
    assert!(matches!(
        key(&mut highlighted, KeyCode::Char('p')),
        UiAction::SetPaused(_, true)
    ));
}

#[test]
fn the_hidden_marks_modal_does_not_use_the_destructive_border() {
    let mut app = hidden_marks_app();
    key(&mut app, KeyCode::Char('p'));
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let buffer = terminal.backend().buffer();
    let corner = buffer.cell((20, 11)).unwrap();
    assert_eq!(corner.symbol(), "╭");
    assert_ne!(corner.fg, app.theme.palette.red());
    assert_eq!(Some(corner.fg), app.theme.border().fg);
}

#[test]
fn the_hidden_marks_modal_uses_the_singular_for_exactly_one() {
    let mut app = overview_app();
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char(' '));
    app.filter = "zzz".into();
    key(&mut app, KeyCode::Char('f'));
    assert_eq!(confirm_modal(&app), (1, 1));
    assert!(
        render_to_string(&app, 100, 30)
            .contains("1 of 1 marked resource is hidden. Apply to all 1?")
    );
}
