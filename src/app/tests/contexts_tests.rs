use super::*;

#[test]
fn unicode_tree_uses_disconnected_xpdig_indentation() {
    let mut app = app();
    let snapshot = app.snapshot.as_ref().unwrap();
    let child = &snapshot.nodes[1];
    let cell = object_cell_with_state(snapshot, child, false);
    assert!(cell.starts_with("╰─── Child/child"));

    let root = &snapshot.nodes[0];
    let cell = object_cell_with_state(snapshot, root, false);
    assert!(cell.starts_with("▾ Root/root"));

    app.collapse_or_parent();
    let rendered = rendered_tree(&app, Rect::new(0, 0, 100, 16)).unwrap();
    assert!(rendered.lines[1].starts_with("▸ Root/root"));
    assert_eq!(
        cell.split_once("Root/root").unwrap().0.width(),
        rendered.lines[1].split_once("Root/root").unwrap().0.width(),
        "collapse state must not move the resource name"
    );
}

#[test]
fn tree_right_click_opens_context_menu_for_clicked_resource() {
    let mut app = app();
    let area = Rect::new(0, 0, 80, 12);
    let body = tree_body(area);
    let mouse = mouse_at(
        MouseEventKind::Down(MouseButton::Right),
        body.x + 4,
        body.y + 2,
    );

    assert!(app.handle_mouse(mouse, area).is_none());
    let Some(Modal::ContextMenu {
        target,
        column,
        row,
        ..
    }) = &app.modal
    else {
        panic!("expected context menu");
    };
    assert_eq!(target.identity.kind, "Child");
    assert_eq!((*column, *row), (mouse.column, mouse.row));
    assert_eq!(app.selection.visible_index, 1);
}

#[test]
fn context_menu_options_dispatch_matching_actions() {
    let area = Rect::new(0, 0, 80, 14);
    for (item, paused, expected) in [
        (0, false, "yaml"),
        (2, false, "events"),
        (3, false, "describe"),
        (4, false, "edit"),
        (5, false, "pause"),
        (5, true, "unpause"),
        (6, false, "reconcile"),
    ] {
        let mut app = app();
        open_context_menu(&mut app, paused);
        let action = click_context_item(&mut app, area, item);
        let (actual, target) = match action {
            Some(UiAction::Yaml(target)) => ("yaml", target),
            Some(UiAction::Edit(target)) => ("edit", target),
            Some(UiAction::Events(target)) => ("events", target),
            Some(UiAction::Describe(target)) => ("describe", target),
            Some(UiAction::SetPaused(mut targets, pause)) => {
                assert_eq!(pause, !paused);
                assert_eq!(targets.len(), 1);
                (if pause { "pause" } else { "unpause" }, targets.remove(0))
            }
            Some(UiAction::Reconcile(mut targets)) => {
                assert_eq!(targets.len(), 1);
                ("reconcile", targets.remove(0))
            }
            _ => panic!("expected context menu action"),
        };
        assert_eq!(actual, expected);
        assert_eq!(target.identity.kind, "Root");
        assert!(app.modal.is_none());
    }
}

#[test]
fn context_menu_lists_inspection_before_actions_with_a_state_aware_pause_label() {
    for (paused, label) in [(false, "Pause"), (true, "Unpause")] {
        let mut app = app();
        open_context_menu(&mut app, paused);
        let rendered = render_to_string(&app, 80, 16);
        let position = |text: &str| rendered.find(text).unwrap_or_else(|| panic!("{text}"));
        assert!(position("YAML") < position("Status"));
        assert!(position("Status") < position("Events"));
        assert!(position("Events") < position("Describe"));
        assert!(position("Describe") < position("Edit"));
        assert!(position("Edit") < position(label));
        assert!(position(label) < position("Reconcile"));
    }
}

#[test]
fn context_menu_mutations_respect_read_only() {
    let area = Rect::new(0, 0, 80, 14);
    for (item, message) in [
        (4, "Editing is disabled in read-only mode"),
        (5, "Pausing is disabled in read-only mode"),
        (6, "Requesting a reconcile is disabled in read-only mode"),
    ] {
        let mut app = app();
        app.config.read_only = true;
        open_context_menu(&mut app, false);
        assert!(click_context_item(&mut app, area, item).is_none());
        assert!(app.status.contains(message), "{}", app.status);
        open_context_menu(&mut app, false);
        assert!(matches!(
            click_context_item(&mut app, area, 0),
            Some(UiAction::Yaml(_))
        ));
    }
}

#[test]
fn clicking_outside_context_menu_only_dismisses_it() {
    let mut app = app();
    let area = Rect::new(0, 0, 80, 12);
    app.modal = Some(Modal::ContextMenu {
        target: app.selected_target().unwrap(),
        paused: false,
        items: context_menu_items(false, false, false),
        column: 20,
        row: 3,
        pressed: None,
    });
    let outside = |kind| mouse_at(kind, 0, 0);

    assert!(
        app.handle_mouse(outside(MouseEventKind::Down(MouseButton::Left)), area)
            .is_none()
    );
    assert!(app.modal.is_none());
    assert!(!app.quit);
    assert!(
        app.handle_mouse(outside(MouseEventKind::Up(MouseButton::Left)), area)
            .is_none()
    );
    assert!(!app.quit);
}

#[test]
fn context_menu_is_placed_clear_of_clicked_row() {
    let area = Rect::new(0, 0, 80, 24);

    let below = context_menu_area(area, 10, 5);
    assert!(below.y > 5);

    let above = context_menu_area(area, 10, 22);
    assert!(above.bottom() <= 22);
}

#[test]
fn context_menu_uses_normal_text_and_selected_option_styles() {
    let theme = app().theme;

    let normal = context_menu_item_style(&theme, 0, None);
    assert_eq!(normal.fg, Some(theme.palette.text()));
    assert_ne!(normal.fg, theme.title().fg);
    assert_eq!(
        context_menu_item_style(&theme, 1, Some(1)),
        theme.selected_option()
    );
}

#[test]
fn context_menu_pads_the_longest_label_on_both_sides() {
    let area = Rect::new(0, 0, 100, 20);
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    right_click(&mut app, area, 1);
    let Some(Modal::ContextMenu {
        column, row, items, ..
    }) = &app.modal
    else {
        panic!("expected context menu");
    };
    let menu = context_menu_area_with(area, *column, *row, items);
    let inner = Block::default().borders(Borders::ALL).inner(menu);
    let widest = items.iter().map(|(_, label)| label.width()).max().unwrap();
    // One leading and one trailing space around the longest label.
    assert_eq!(usize::from(inner.width), widest + 2);
    let mut terminal = Terminal::new(TestBackend::new(100, 20)).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let buffer = terminal.backend().buffer();
    let index = items
        .iter()
        .position(|(_, label)| *label == "Review upgrade")
        .unwrap();
    let y = inner.y + index as u16;
    assert_eq!(buffer.cell((inner.right() - 1, y)).unwrap().symbol(), " ");
    assert_eq!(buffer.cell((inner.right() - 2, y)).unwrap().symbol(), "e");
}

#[test]
fn a_context_switch_resets_the_level() {
    let mut app = connected_overview_app();
    app.overview.as_mut().unwrap().expansion = screen::Expansion::Everything;
    app.connection.begin_switch("dev".into());
    app.commit_context_switch();
    assert_eq!(
        app.overview.as_ref().unwrap().expansion,
        screen::Expansion::Roots
    );
}

#[tokio::test]
async fn enter_switches_to_the_highlighted_context_and_the_current_one_does_nothing() {
    let mut app = connected_overview_app();
    app.open_context_picker_with(context_entries(), Some("dev".into()));
    key(&mut app, KeyCode::Down);
    let UiAction::ConnectContext { epoch, context } = key(&mut app, KeyCode::Enter) else {
        panic!("expected a connect");
    };
    assert_eq!((epoch, context.as_str()), (1, "prod"));
    assert!(app.modal.is_none());
    assert_eq!(app.status, "Connecting to prod...");
    assert_eq!(app.connection.pending.as_deref(), Some("prod"));

    let mut app = connected_overview_app();
    app.open_context_picker_with(context_entries(), Some("prod".into()));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    let UiAction::ConnectContext { context, .. } = key(&mut app, KeyCode::Enter) else {
        panic!("expected a connect");
    };
    assert_eq!(context, "staging");

    let mut same = connected_overview_app();
    same.kubernetes = Some(fake_kubernetes());
    same.open_context_picker_with(context_entries(), Some("dev".into()));
    assert!(matches!(key(&mut same, KeyCode::Enter), UiAction::None));
    assert!(same.modal.is_none());
    assert_eq!(same.connection.epoch, 0);
    assert!(same.connection.pending.is_none());
}

#[test]
fn context_switching_is_refused_during_changes_and_before_connecting() {
    let mut trace = app();
    trace.connection.initial_done = true;
    assert!(matches!(
        trace.execute_palette_action(PaletteAction::SwitchContext),
        UiAction::None
    ));
    assert!(trace.modal.is_none() && trace.status.is_empty());

    let mut busy = connected_overview_app();
    busy.active_mutations
        .insert(busy.snapshot.as_ref().unwrap().nodes[1].identity.clone());
    busy.execute_palette_action(PaletteAction::SwitchContext);
    assert!(busy.modal.is_none());
    assert!(busy.status.contains("running changes"), "{}", busy.status);
    assert!(matches!(
        busy.begin_context_switch("dev", None),
        UiAction::None
    ));
    assert_eq!(busy.connection.epoch, 0);

    let mut early = overview_app();
    early.execute_palette_action(PaletteAction::SwitchContext);
    assert!(early.status.contains("Still connecting"));

    let mut empty = connected_overview_app();
    empty.open_context_picker_with(Vec::new(), None);
    assert!(empty.modal.is_none());
    assert_eq!(empty.status, "No contexts in the kubeconfig");
}

#[test]
fn only_the_latest_connect_result_commits_and_a_failure_changes_nothing() {
    let mut app = connected_overview_app();
    let UiAction::ConnectContext { epoch: first, .. } =
        app.begin_context_switch("dev", Some("prod"))
    else {
        panic!("expected a connect");
    };
    let UiAction::ConnectContext { epoch: second, .. } =
        app.begin_context_switch("staging", Some("prod"))
    else {
        panic!("expected a connect");
    };
    assert_eq!(
        app.connection.classify(first, true),
        contexts::ConnectionEvent::Stale
    );
    assert_eq!(app.connection.pending.as_deref(), Some("staging"));

    let before = visible_names(&app);
    let selection = app.selection.visible_index;
    app.filter = "x".into();
    assert_eq!(
        app.connection.classify(second, false),
        contexts::ConnectionEvent::SwitchFailed("staging".into())
    );
    app.fail_context_switch("staging", "refused");
    assert_eq!(app.status, "Could not connect to staging: refused");
    assert_eq!(app.cli.context, None);
    assert_eq!(app.kube_context, "prod");
    assert_eq!(app.filter, "x");
    assert_eq!(app.selection.visible_index, selection);
    app.filter.clear();
    assert_eq!(visible_names(&app), before);
    assert!(app.overview.as_ref().unwrap().counts.xrs > 0);
}

#[test]
fn committing_a_switch_resets_cluster_state_and_keeps_ui_preferences() {
    let mut app = connected_overview_app();
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![revision(
        "db-1", "db", 1, "XDb",
    )]));
    app.revisions.mark_pending(
        app.snapshot.as_ref().unwrap().nodes[1].identity.clone(),
        "db-3".into(),
    );
    let revisions_before = app.revisions.stamp();
    select_named(&mut app, "old");
    app.filter = "o".into();
    app.find = "f".into();
    app.kind_filter = Some(resource_kind("example.io", "XDb"));
    app.health_filter = HealthFilter::Unhealthy;
    app.upgradable_only = true;
    app.excluded_kinds
        .insert(resource_kind("example.io", "XApp"));
    app.marked.insert(
        app.snapshot.as_ref().unwrap().nodes[1].identity.clone(),
        None,
    );
    app.upgrade_marked.insert(
        app.snapshot.as_ref().unwrap().nodes[1].identity.clone(),
        None,
    );
    app.collapsed
        .insert(app.snapshot.as_ref().unwrap().nodes[0].identity.clone());
    app.resource_scroll = 3;
    app.resource_horizontal_scroll = 5;
    app.status = "old status".into();
    app.trace_failed = true;
    app.paused = true;
    app.show_logical_name = true;
    app.show_external_name = true;
    app.show_management_policies = true;
    app.config.ui.ascii = true;
    app.config.read_only = true;
    let theme_name = app.theme.resolved_name.clone();
    let generation = app.overview.as_ref().unwrap().generation;
    let settle = app.overview.as_ref().unwrap().settle_epoch;
    {
        let overview = app.overview.as_mut().unwrap();
        overview.mark_in_flight();
        overview.total = 9;
        overview.type_count = 3;
        overview.listed = 4;
        overview.skipped.push(crate::overview::SkippedType {
            kind: "K".into(),
            group: "g".into(),
            reason: crate::overview::SkipReason::Other("r".into()),
        });
    }
    app.connection.begin_switch("dev".into());

    app.commit_context_switch();

    assert_eq!(app.cli.context.as_deref(), Some("dev"));
    assert_eq!(app.kube_context, "dev");
    assert_eq!(app.overview_context().as_deref(), Some("dev"));
    assert!(header_line(&app, 100).contains("ctx:dev"));
    assert!(app.snapshot.is_none());
    assert_eq!(app.selection.visible_index, 0);
    assert_eq!(
        (app.resource_scroll, app.resource_horizontal_scroll),
        (0, 0)
    );
    assert!(app.collapsed.is_empty() && app.marked.is_empty() && app.upgrade_marked.is_empty());
    assert!(app.filter.is_empty() && app.find.is_empty());
    assert!(app.kind_filter.is_none() && app.excluded_kinds.is_empty());
    assert_eq!(app.health_filter, HealthFilter::All);
    assert!(!app.upgradable_only && !app.trace_failed);
    assert!(!app.revisions.has_cache() && app.revisions.stamp() != revisions_before);
    assert!(!app.revisions.pending_contains(&crate::model::Identity {
        group: "example.io".into(),
        version: String::new(),
        kind: "XDb".into(),
        namespace: Some("apps".into()),
        name: "old".into(),
    }));
    assert_eq!(app.status, "Switched to dev");
    assert!(app.connection.pending.is_none());
    let overview = app.overview.as_ref().unwrap();
    assert_eq!(overview.generation, generation + 1);
    assert_eq!(overview.settle_epoch, settle + 1);
    assert!(
        !overview.in_flight(),
        "the old cluster's load was cancelled"
    );
    assert!(!overview.pending);
    assert_eq!(overview.counts, screen::OverviewCounts::default());
    assert_eq!(
        (overview.total, overview.type_count, overview.listed),
        (0, 0, 0)
    );
    assert!(overview.skipped.is_empty() && overview.seen.is_empty() && overview.stash.is_none());

    assert!(app.paused && app.show_logical_name && app.show_external_name);
    assert!(app.show_management_policies && app.config.ui.ascii && app.config.read_only);
    assert_eq!(app.theme.resolved_name, theme_name);

    let stale = overview.generation.wrapping_sub(1);
    app.apply_overview(stale, Ok(overview_load(&[("old", "XDb", "db-1")])));
    assert!(
        app.snapshot.is_none(),
        "the old cluster's load is discarded"
    );
    assert!(!app.overview.as_ref().unwrap().in_flight());
    assert!(render_to_string(&app, 100, 30).contains("Loading composite resources"));
    assert_eq!(app.tree_area(Rect::new(0, 0, 150, 30)).unwrap().y, 6);
}

#[tokio::test]
async fn committing_a_switch_cancels_the_old_loads_and_frees_the_slot_at_once() {
    let mut app = connected_overview_app();
    let load = tokio::spawn(std::future::pending::<()>());
    let discovery = tokio::spawn(std::future::pending::<()>());
    {
        let overview = app.overview.as_mut().unwrap();
        overview.load = Some(screen::RunningLoad {
            generation: overview.generation,
            task: Some(load.abort_handle()),
        });
        overview.pending = true;
    }
    app.revision_task = Some(discovery.abort_handle());
    let _ = app.revisions.begin_refresh();
    assert!(app.revisions.is_refreshing());

    app.connection.begin_switch("dev".into());
    app.commit_context_switch();

    assert!(load.await.unwrap_err().is_cancelled());
    assert!(discovery.await.unwrap_err().is_cancelled());
    let overview = app.overview.as_ref().unwrap();
    assert!(!overview.in_flight() && !overview.pending);
    assert!(
        !app.revisions.is_refreshing(),
        "discovery may start at once"
    );
    assert!(app.revision_task.is_none());
}

#[test]
fn a_context_switch_keeps_the_session_scope_but_forgets_the_groups() {
    let mut app = scope_app();
    app.connection.initial_done = true;
    app.overview.as_mut().unwrap().scope =
        crate::overview::Scope::parse(&["cpt.nn.nl".into()]).unwrap();
    app.connection.begin_switch("dev".into());
    app.commit_context_switch();
    let overview = app.overview.as_ref().unwrap();
    assert_eq!(overview.scope.groups, ["cpt.nn.nl"]);
    assert!(overview.groups.is_empty() && !overview.groups_loaded);
}

fn header_line(app: &App, width: u16) -> String {
    render_to_string(app, width, 30)
        .lines()
        .next()
        .unwrap()
        .trim_matches('"')
        .to_owned()
}

#[test]
fn the_overview_header_shows_the_context_badge_like_a_trace_shows_its_namespace() {
    let mut app = overview_app();
    app.config.read_only = true;
    app.kube_context = "prod".into();
    let line = header_line(&app, 100);
    assert!(
        line.starts_with(" Overview  ctx:prod [read-only]"),
        "{line}"
    );
    assert!(
        line.trim_end()
            .ends_with(concat!("xpdelve v", env!("CARGO_PKG_VERSION")))
    );
    app.config.read_only = false;
    assert!(header_line(&app, 100).starts_with(" Overview  ctx:prod "));
    assert!(!header_line(&app, 100).contains("[read-only]"));
}

#[test]
fn the_startup_context_name_shows_in_the_badge_before_any_connect_succeeds() {
    let template = app();
    let build = |args: &[&str]| {
        let cli = Cli::parse_from(args);
        App::new_overview(
            template.config.clone(),
            config::default_path(),
            &cli,
            template.theme.clone(),
        )
    };
    let mut unknown = build(&["xpdelve"]);
    assert!(!header_line(&unknown, 100).contains("ctx:"));
    unknown.apply_context_resolved(0, None);
    assert!(
        !header_line(&unknown, 100).contains("ctx:"),
        "no name stays no badge"
    );
    assert_eq!(unknown.overview_context(), None);

    unknown.apply_context_resolved(0, Some("from-kubeconfig".into()));
    assert!(header_line(&unknown, 100).starts_with(" Overview  ctx:from-kubeconfig"));
    assert_eq!(
        unknown.overview_context().as_deref(),
        Some("from-kubeconfig")
    );
    assert!(!unknown.connection.initial_done, "still connecting");

    let mut given = build(&["xpdelve", "--context", "from-flag"]);
    assert!(header_line(&given, 100).contains("ctx:from-flag"));
    given.apply_context_resolved(0, Some("from-flag".into()));
    assert!(header_line(&given, 100).contains("ctx:from-flag"));
}

#[test]
fn a_name_for_an_older_connect_attempt_is_ignored() {
    let mut app = connected_overview_app();
    app.kube_context = "prod".into();
    app.connection.begin_switch("dev".into());
    app.apply_context_resolved(0, Some("stale".into()));
    assert_eq!(app.kube_context, "prod");
    app.apply_context_resolved(1, Some("during-switch".into()));
    assert_eq!(
        app.kube_context, "prod",
        "a switch already names its context"
    );
}

#[test]
fn the_overview_header_falls_back_to_the_cli_context_and_then_to_no_badge() {
    let template = app();
    let build = |args: &[&str]| {
        let cli = Cli::parse_from(args);
        App::new_overview(
            template.config.clone(),
            config::default_path(),
            &cli,
            template.theme.clone(),
        )
    };
    let given = build(&["xpdelve", "--context", "dev"]);
    assert!(header_line(&given, 100).starts_with(" Overview  ctx:dev"));
    let bare = build(&["xpdelve"]);
    let line = header_line(&bare, 100);
    assert!(!line.contains("ctx:"), "{line}");
    assert!(line.starts_with(" Overview"), "{line}");
    let mut resolved = build(&["xpdelve", "--context", "dev"]);
    resolved.kube_context = "resolved".into();
    assert!(header_line(&resolved, 100).contains("ctx:resolved"));
    let mut tiny = build(&["xpdelve", "--context", "a-very-long-context-name-indeed"]);
    tiny.config.read_only = true;
    assert!(!header_line(&tiny, 50).contains("ctx:"));
}

#[tokio::test]
async fn read_only_wording_wins_over_the_switching_wording() {
    let mut app = switching_app();
    app.config.read_only = true;
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char('p'));
    assert_eq!(app.status, "Pausing is disabled in read-only mode");
}

#[tokio::test]
async fn read_only_content_actions_still_work_while_switching() {
    let mut app = switching_app();
    select_named(&mut app, "old");
    assert!(matches!(
        key(&mut app, KeyCode::Char('y')),
        UiAction::Yaml(_)
    ));
    assert!(matches!(
        key(&mut app, KeyCode::Char('d')),
        UiAction::Describe(_)
    ));
}

#[tokio::test]
async fn a_commit_off_the_overview_is_refused_and_touches_nothing() {
    let mut app = switching_app();
    select_named(&mut app, "old");
    app.connection.pending = None;
    app.connection.begin_switch("dev".into());
    app.enter_trace("XDb/old".into(), None);
    let content = app.connection.content;
    let (screen, resource, stash) = (
        app.screen,
        app.resource.clone(),
        app.overview.as_ref().unwrap().stash.is_some(),
    );
    assert!(stash);
    assert!(!app.commit_context_switch());
    assert_eq!((app.screen, app.resource.clone()), (screen, resource));
    assert!(app.overview.as_ref().unwrap().stash.is_some());
    assert_eq!(app.connection.content, content);
    assert!(!app.connection.is_switching());
    assert!(app.status.contains("abandoned"), "{}", app.status);
    assert_ne!(app.cli.context.as_deref(), Some("dev"));
}

#[tokio::test]
async fn choosing_the_current_context_cancels_a_pending_switch() {
    let mut app = switching_app();
    let stale = app.connection.epoch;
    app.open_context_picker_with(context_entries(), Some("prod".into()));
    key(&mut app, KeyCode::Down);
    assert!(matches!(key(&mut app, KeyCode::Enter), UiAction::None));
    assert_eq!(app.status, "Switch cancelled");
    assert!(!app.connection.is_switching());
    assert_ne!(app.connection.epoch, stale);
    assert_eq!(
        app.connection.classify(stale, true),
        contexts::ConnectionEvent::Stale
    );
    assert!(app.kubernetes.is_some());
}

#[tokio::test]
async fn choosing_the_current_context_with_a_client_stays_a_no_op() {
    let mut app = connected_overview_app();
    app.kubernetes = Some(fake_kubernetes());
    let epoch = app.connection.epoch;
    assert!(matches!(
        app.begin_context_switch("prod", Some("prod")),
        UiAction::None
    ));
    assert_eq!(app.connection.epoch, epoch);
    assert!(app.status.is_empty());
}

fn failed_connect_app() -> App {
    let mut app = connected_overview_app();
    app.connection.initial_done = true;
    app.apply_connect_failure("connection refused");
    app
}

#[test]
fn a_failed_connect_says_how_to_retry_and_leaves_nothing_loading() {
    let mut app = overview_app();
    app.loading = true;
    app.connection.initial_done = true;
    app.apply_connect_failure("connection refused");
    assert_eq!(
        app.status,
        "Not connected: connection refused. Press r to retry."
    );
    assert!(!app.loading);
    assert!(app.begin_overview_refresh().is_none());
    assert!(
        !app.loading,
        "a refresh without a client must not stick loading"
    );
    assert!(!app.overview.as_ref().unwrap().pending);
    assert_eq!(
        app.status,
        "Not connected: connection refused. Press r to retry."
    );
}

#[test]
fn the_panel_says_not_connected_after_a_failed_connect() {
    let mut app = overview_app();
    app.snapshot = None;
    assert_eq!(
        panel_lines(&app, Some(80))[0].1.as_deref(),
        Some("Resources loading...")
    );
    app.connection.initial_done = true;
    assert_eq!(
        panel_lines(&app, Some(80))[0].1.as_deref(),
        Some("Resources not connected")
    );
}

#[test]
fn a_connect_that_has_not_finished_still_shows_loading() {
    let mut app = overview_app();
    assert!(app.begin_overview_refresh().is_none());
    assert!(app.loading && app.overview.as_ref().unwrap().pending);
}

#[test]
fn r_reconnects_when_the_overview_has_no_client() {
    let mut app = failed_connect_app();
    let UiAction::Reconnect { epoch, context } = key(&mut app, KeyCode::Char('r')) else {
        panic!("expected a reconnect");
    };
    assert_eq!(epoch, app.connection.epoch);
    assert_eq!(context, None);
    assert!(app.status.starts_with("Connecting to "), "{}", app.status);
    assert!(app.loading && app.overview.as_ref().unwrap().pending);
    assert!(!app.connection.initial_done);
    assert_eq!(
        app.connection.classify(epoch, false),
        contexts::ConnectionEvent::Initial
    );
}

#[test]
fn r_still_refreshes_while_the_first_connect_is_running() {
    let mut app = overview_app();
    assert!(matches!(
        key(&mut app, KeyCode::Char('r')),
        UiAction::Refresh
    ));
}

#[test]
fn choosing_the_current_context_without_a_client_reconnects_to_it() {
    let mut app = failed_connect_app();
    app.open_context_picker_with(context_entries(), Some("prod".into()));
    key(&mut app, KeyCode::Down);
    let UiAction::Reconnect { epoch, context } = key(&mut app, KeyCode::Enter) else {
        panic!("expected a reconnect");
    };
    assert_eq!(context.as_deref(), Some("prod"));
    assert_eq!(app.status, "Connecting to prod...");
    assert_eq!(epoch, app.connection.epoch);
    assert!(!app.connection.is_switching());
}

#[test]
fn a_stale_failed_connect_does_not_land_after_a_reconnect() {
    let mut app = failed_connect_app();
    let UiAction::Reconnect { epoch, .. } = app.refresh_or_reconnect() else {
        panic!("expected a reconnect");
    };
    assert_eq!(
        app.connection.classify(0, false),
        contexts::ConnectionEvent::Stale
    );
    assert_eq!(
        app.connection.classify(epoch, false),
        contexts::ConnectionEvent::Initial
    );
}

#[test]
fn only_the_overview_bounds_its_connects() {
    assert_eq!(
        runtime::connect_policy(&Mode::Overview),
        Some(crate::overview::CONNECT_TIMEOUT)
    );
    assert_eq!(runtime::connect_policy(&Mode::Trace("XDb/db".into())), None);
}

#[test]
fn context_menu_hides_mutations_in_read_only_mode() {
    let labels = |read_only| {
        context_menu_items(false, false, read_only)
            .into_iter()
            .map(|(_, label)| label)
            .collect::<Vec<_>>()
    };
    assert_eq!(labels(true), ["YAML", "Status", "Events", "Describe"]);
    assert!(labels(false).contains(&"Edit"));
}
