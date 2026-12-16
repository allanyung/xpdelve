use super::*;

#[test]
fn resuming_rows_render_the_label_in_the_unknown_colour() {
    let mut app = app_with_theme("catppuccin-mocha", crate::config::ColorMode::Always);
    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}},"children":[{"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"child"},"status":{"conditions":[{"type":"Ready","status":"True"},{"type":"Synced","status":"False","reason":"ReconcilePaused"}]}}}]}"#,
        )
        .unwrap(),
    );
    let child = app.snapshot.as_ref().unwrap().nodes[1].clone();
    assert_eq!(child.status, "Resuming");
    assert_eq!(child.health, crate::model::Health::Unknown);

    let area = Rect::new(0, 0, 100, 12);
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    terminal
        .draw(|frame| render_tree(frame, area, &app))
        .unwrap();
    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("Resuming"));
    assert!(!rendered.contains("Error"));
    let buffer = terminal.backend().buffer();
    let child_row = 3;
    let label = (1..area.width)
        .find(|x| buffer.cell((*x, child_row)).unwrap().symbol() == "C")
        .unwrap();
    let fg = buffer.cell((label, child_row)).unwrap().fg;
    assert_eq!(
        fg,
        app.theme
            .health(crate::model::Health::Unknown)
            .fg
            .unwrap_or(Color::Reset)
    );
    assert_ne!(fg, app.theme.palette.red());
}

#[test]
fn successful_snapshot_recovers_from_resource_not_found() {
    let mut app = app();
    app.apply_resource_not_found();
    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}}}"#,
        )
        .unwrap(),
    );
    assert!(!app.resource_missing);
    assert!(app.snapshot.is_some());
}

#[test]
fn missing_state_can_show_a_distinct_manual_retry_failure() {
    let mut app = app();
    app.apply_resource_not_found();
    app.status = "trace command timed out".into();
    let rendered = render_to_string(&app, 100, 20);
    assert!(rendered.contains("trace command timed out"));
}

#[test]
fn placeholder_dashes_are_dimmed_but_other_text_is_not() {
    let mut app = app();
    app.show_management_policies = true;
    let trace = serde_json::json!({"object": {
        "apiVersion": "example.io/v1", "kind": "Root", "metadata": {"name": "root"}
    }, "children": [{"object": {
        "apiVersion": "v1", "kind": "ConfigMap", "metadata": {"name": "a"},
        "spec": {"managementPolicies": ["*"]}
    }}]});
    app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap());
    app.selection.visible_index = 1;
    let area = Rect::new(0, 0, 240, 16);
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    terminal
        .draw(|frame| render_tree(frame, area, &app))
        .unwrap();
    let buffer = terminal.backend().buffer();
    let pinned = rendered_tree(&app, area).unwrap().horizontal.pinned_width as u16 + 1;
    let find = |row: u16, symbol: &str| {
        (pinned..area.width).find(|x| buffer.cell((*x, row)).unwrap().symbol() == symbol)
    };
    let subtle = app.theme.subtle();
    let dash = buffer.cell((find(2, "-").unwrap(), 2)).unwrap();
    assert_eq!(dash.fg, subtle.fg.unwrap_or(dash.fg));
    assert!(subtle.fg.is_some() || dash.modifier.contains(Modifier::DIM));
    let star = buffer.cell((find(3, "*").unwrap(), 3)).unwrap();
    assert_ne!(star.fg, subtle.fg.unwrap_or(Color::Reset));
    assert!(!star.modifier.contains(Modifier::DIM));
}

#[test]
fn prompts_use_sofka_colors_and_a_block_cursor() {
    for (mode, expected) in [
        (InputMode::Filter, "teal"),
        (InputMode::Find, "teal"),
        (InputMode::Command, "mauve"),
    ] {
        let mut app = app();
        app.mode = mode;
        app.input = "abc".into();
        let mut terminal = Terminal::new(TestBackend::new(100, 20)).unwrap();
        terminal.draw(|frame| render(frame, &app)).unwrap();
        let buffer = terminal.backend().buffer();
        let row = 18;
        let color = if expected == "teal" {
            app.theme.palette.teal()
        } else {
            app.theme.palette.mauve()
        };
        let cursor = (0..100)
            .find(|x| buffer.cell((*x, row)).unwrap().symbol() == "█")
            .unwrap();
        assert_eq!(buffer.cell((cursor, row)).unwrap().fg, color);
        let text = buffer.cell((cursor - 1, row)).unwrap();
        assert_eq!(text.symbol(), "c");
        assert_eq!(text.fg, app.theme.palette.text());
        let sigil = (0..cursor)
            .find(|x| buffer.cell((*x, row)).unwrap().fg == color)
            .unwrap();
        assert!(
            buffer
                .cell((sigil, row))
                .unwrap()
                .modifier
                .contains(Modifier::BOLD)
        );
    }
}

#[test]
fn header_shows_app_and_version_at_right() {
    let app = app();
    let width = 100;
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    let backend = TestBackend::new(width, 16);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();

    let app_start = width - u16::try_from("xpdelve ".width() + version.width()).unwrap();
    let version_start = width - u16::try_from(version.width()).unwrap();
    let buffer = terminal.backend().buffer();
    assert_eq!(buffer.cell((app_start, 0)).unwrap().symbol(), "x");
    assert_eq!(
        buffer.cell((app_start, 0)).unwrap().fg,
        app.theme.palette.teal()
    );
    assert_eq!(buffer.cell((version_start, 0)).unwrap().symbol(), "v");
    assert_eq!(
        buffer.cell((version_start, 0)).unwrap().fg,
        app.theme.palette.overlay1()
    );
}

#[test]
fn popups_always_fill_their_whole_area_with_the_overlay_background() {
    let kind = ContentKind::Error;
    let modal = Modal::text("Overlay", "Resource: Widget/example\n\nboom", kind);
    let mut terminal = Terminal::new(TestBackend::new(60, 20)).unwrap();
    let theme = app().theme;
    assert!(!theme.background);
    let area = content_modal_area(Rect::new(0, 0, 60, 20), kind);
    terminal
        .draw(|frame| render_modal(frame, area, &modal, &theme, false))
        .unwrap();
    let buffer = terminal.backend().buffer();
    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            assert_eq!(buffer.cell((x, y)).unwrap().bg, theme.palette.mantle());
        }
    }
}

#[test]
fn replacing_a_text_document_is_an_input_view_boundary() {
    let mut app = app();
    app.finish_action(
        &ActionKind::Yaml(root_identity()),
        None,
        Ok(Some("key: old".into())),
    );
    let old_view = events::InputView::of(&app);
    app.finish_action(
        &ActionKind::Yaml(root_identity()),
        None,
        Ok(Some("key: new".into())),
    );
    assert_ne!(old_view, events::InputView::of(&app));
}

#[test]
fn p_toggles_the_highlighted_resource() {
    let mut app = app();
    let UiAction::SetPaused(targets, true) = key(&mut app, KeyCode::Char('p')) else {
        panic!("expected pause");
    };
    assert_eq!(targets.len(), 1);

    let mut app = app_with_paused_child(false);
    key(&mut app, KeyCode::Down);
    let UiAction::SetPaused(targets, false) = key(&mut app, KeyCode::Char('p')) else {
        panic!("expected unpause");
    };
    assert_eq!(targets[0].identity.kind, "Child");
}

#[test]
fn stale_discovery_results_are_ignored() {
    let mut app = app_for_upgrades();
    app.revisions = RevisionDiscovery::default();
    let old = app.revisions.begin_refresh();
    let new = app.revisions.begin_refresh();
    app.apply_revisions(old, Ok(vec![revision("db-1", "db", 1, "XDb")]));
    assert!(app.revisions.is_refreshing());
    assert!(!app.revisions.has_cache());
    app.apply_revisions(new, Ok(vec![revision("db-1", "db", 1, "XDb")]));
    assert!(!app.revisions.is_refreshing());
    assert!(app.revisions.has_cache());
}

#[test]
fn failed_refresh_keeps_cached_results_and_says_so() {
    use upgrade::UpgradeState;
    let mut app = app_for_upgrades();
    app.revisions = RevisionDiscovery::default();
    open_upgrade(&mut app);
    discovered(&mut app);
    let generation = app.revisions.begin_refresh();
    app.apply_revisions(generation, Err("connection refused".into()));
    assert_eq!(first_state(&app), UpgradeState::Available);
    assert!(!app.revisions.is_refreshing());
    assert_eq!(app.revisions.error(), Some("connection refused"));
    assert!(app.status.contains("showing cached results"));
    let rendered = render_to_string(&app, 140, 20);
    assert!(rendered.contains("cached, refresh failed"));

    let mut app = app_for_upgrades();
    app.revisions = RevisionDiscovery::default();
    let generation = app.revisions.begin_refresh();
    app.apply_revisions(generation, Err("boom".into()));
    assert_eq!(first_state(&app), UpgradeState::Failed);
}

#[test]
fn an_open_review_is_not_changed_by_a_background_refresh() {
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    key(&mut app, KeyCode::Enter);
    let Some(Modal::UpgradeReview { plans, .. }) = &app.modal else {
        panic!("expected review");
    };
    assert_eq!(plans[0].to_name, "db-3");
    let generation = app.revisions.begin_refresh();
    app.apply_revisions(
        generation,
        Ok(vec![
            revision("db-1", "db", 1, "XDb"),
            revision("db-3", "db", 3, "XDb"),
            revision("db-4", "db", 4, "XDb"),
        ]),
    );
    let UiAction::UpgradeRevisions(plans) = key(&mut app, KeyCode::Enter) else {
        panic!("expected upgrade action");
    };
    assert_eq!(plans[0].to_name, "db-3");
}

#[test]
fn upgrading_shows_immediately_and_stays_as_upgraded_once_a_trace_reflects_it() {
    use upgrade::UpgradeState;
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    let plan = upgrade_plan_for_first(&app);
    app.begin_upgrades(std::slice::from_ref(&plan));
    assert_eq!(first_state(&app), UpgradeState::Upgrading);
    let info = app.upgrade_info_at(0).unwrap();
    assert_eq!((info.current, info.latest), (Some(1), Some(3)));
    assert!(info.plan.is_none());
    key(&mut app, KeyCode::Char(' '));
    assert!(app.upgrade_marked.is_empty());

    let mut terminal = Terminal::new(TestBackend::new(140, 20)).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("Upgrading…"), "{rendered}");
    assert!(rendered.contains("0 available"), "{rendered}");
    app.set_selection(1);
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let tree = resource_tree_area(Rect::new(0, 0, 140, 20)).unwrap();
    let (start, _) = rendered_tree(&app, tree).unwrap().upgrade_range.unwrap();
    let offset = rendered_tree(&app, tree).unwrap().horizontal.offset;
    let cell = terminal
        .backend()
        .buffer()
        .cell((1 + (start - offset) as u16, 3))
        .unwrap();
    assert_eq!(cell.symbol(), "U");
    assert_eq!(cell.fg, app.theme.palette.sky());

    app.active_mutations.insert(plan.target.identity.clone());
    assert!(app.finish_action(
        &ActionKind::UpgradeRevision,
        Some(plan.target.identity.clone()),
        Ok(None)
    ));
    assert_eq!(first_state(&app), UpgradeState::Upgrading);
    let trace = format!(r#"{}}}"#, xr("old", "XDb", &manual_ref("db-1")));
    app.apply_snapshot(Snapshot::parse(trace.as_bytes()).unwrap());
    assert_eq!(first_state(&app), UpgradeState::Upgrading);
    let trace = format!(r#"{}}}"#, xr("old", "XDb", &manual_ref("db-3")));
    app.apply_snapshot(Snapshot::parse(trace.as_bytes()).unwrap());
    assert_eq!(first_state(&app), UpgradeState::Upgraded);
    assert!(app.upgrade_info_at(0).unwrap().plan.is_none());

    app.leave_upgrade_view();
    assert_eq!(first_state(&app), UpgradeState::UpToDate);
}

#[test]
fn the_upgradable_filter_keeps_upgrading_and_upgraded_rows_listed() {
    use upgrade::UpgradeState;
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    key(&mut app, KeyCode::Char('v'));
    assert!(app.upgradable_only);
    let before = visible_names(&app);
    assert_eq!(before, ["old"]);

    let plan = upgrade_plan_for_first(&app);
    app.begin_upgrades(std::slice::from_ref(&plan));
    assert_eq!(visible_names(&app), before);
    assert_eq!(app.upgradable_empty_message(), None);

    let trace = format!(r#"{}}}"#, xr("old", "XDb", &manual_ref("db-3")));
    app.apply_snapshot(Snapshot::parse(trace.as_bytes()).unwrap());
    assert_eq!(visible_names(&app), before);
    assert_eq!(app.upgradable_empty_message(), None);
    let mut terminal = Terminal::new(TestBackend::new(140, 20)).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("Upgraded ✓"), "{rendered}");

    key(&mut app, KeyCode::Char('v'));
    assert!(!app.upgradable_only);
    assert_eq!(first_state(&app), UpgradeState::UpToDate);
    key(&mut app, KeyCode::Char('v'));
    assert_eq!(visible_names(&app), Vec::<String>::new());
}

#[test]
fn removed_keybindings_stay_unbound() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);

    assert!(matches!(shift(&mut app, 'F', area), UiAction::None));
    assert!(matches!(key(&mut app, KeyCode::Char('u')), UiAction::None));
    assert_eq!(app.selection.visible_index, 0);

    ctrl(&mut app, 'f', area);
    assert_eq!(app.mode, InputMode::Find);
    assert_eq!(app.selection.visible_index, 0);
    app.mode = InputMode::Normal;
    press(&mut app, KeyCode::PageDown, area);
    assert_eq!(app.selection.visible_index, 1);

    ctrl(&mut app, 'b', area);
    assert_eq!(app.selection.visible_index, 1);

    let mut upgrades = app_for_upgrades();
    assert!(matches!(
        key(&mut upgrades, KeyCode::Char('u')),
        UiAction::None
    ));
    assert!(!upgrades.upgrade_view);

    assert!(
        !help::help_lines(HelpScreen::Trace)
            .iter()
            .any(|line| line.contains("p / u"))
    );
    assert!(!render_to_string(&app, 240, 16).contains("u:unpause"));
}

fn ns_header_text(app: &App, width: u16) -> String {
    let buffer = header_buffer(app, width);
    (0..width).map(|x| buffer[(x, 0)].symbol()).collect()
}

#[test]
fn header_shows_namespace_badge() {
    let app = header_app(Some("prod"), true);
    let text = ns_header_text(&app, 100);
    assert!(text.contains("Root/root  ns:prod [read-only]"), "{text}");

    let app = header_app(None, false);
    let text = ns_header_text(&app, 100);
    assert!(text.contains("ns:<cluster>"), "{text}");
    assert!(!text.contains("read-only"), "{text}");

    let app = header_app(Some("prod"), true);
    let text = ns_header_text(&app, 40);
    assert!(!text.contains("ns:"), "{text}");
    assert!(text.contains("[read-only]"), "{text}");

    let mut app = header_app(Some("prod"), false);
    app.snapshot = None;
    assert!(!ns_header_text(&app, 100).contains("ns:"));
}

#[test]
fn header_namespace_falls_back_to_cli_before_the_first_snapshot() {
    let mut app = header_app(Some("prod"), false);
    app.snapshot = None;
    app.trace_namespace = Some("requested".into());
    assert!(ns_header_text(&app, 100).contains("ns:requested"));

    let interstitial = render_to_string(&app, 100, 20);
    let first_row = interstitial.lines().next().unwrap();
    assert!(first_row.contains("ns:requested"), "{first_row}");
    assert!(interstitial.contains("Waiting for the first complete trace"));

    app.trace_namespace = None;
    let interstitial = render_to_string(&app, 100, 20);
    assert!(!interstitial.lines().next().unwrap().contains("ns:"));
}

#[test]
fn header_namespace_prefers_the_snapshot_over_cli() {
    let mut app = header_app(Some("prod"), false);
    app.trace_namespace = Some("requested".into());
    let text = ns_header_text(&app, 100);
    assert!(text.contains("ns:prod"), "{text}");
    assert!(!text.contains("requested"), "{text}");

    let mut app = header_app(None, false);
    app.trace_namespace = Some("requested".into());
    assert!(ns_header_text(&app, 100).contains("ns:<cluster>"));
}

#[test]
fn header_namespace_badge_without_colors_keeps_prefix() {
    let mut app = header_app(Some("prod"), true);
    app.theme.colors_enabled = false;
    assert!(ns_header_text(&app, 100).contains("ns:prod"));
}

#[test]
fn sync_indicator_reflects_trace_state() {
    let mut app = app();
    assert_eq!(sync_indicator(&app).unwrap().0, "●");
    assert_eq!(sync_indicator(&app).unwrap().1, "live");
    assert!(render_to_string(&app, 100, 20).contains("● live"));

    app.loading = true;
    app.spinner_frame = 1;
    let (glyph, label, _) = sync_indicator(&app).unwrap();
    assert_eq!((glyph, label), ("⣽", "live"));
    app.spinner_frame = 2;
    assert_eq!(sync_indicator(&app).unwrap().0, "⣻");
    assert!(render_to_string(&app, 100, 20).contains("⣻ live"));
    app.loading = false;

    app.paused = true;
    assert_eq!(sync_indicator(&app).unwrap().1, "paused");
    app.paused = false;
    app.cli.no_watch = true;
    assert_eq!(sync_indicator(&app).unwrap().1, "static");
    app.cli.no_watch = false;

    app.trace_failed = true;
    assert_eq!(sync_indicator(&app).unwrap().1, "stale");
    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}}}"#,
        )
        .unwrap(),
    );
    assert_eq!(sync_indicator(&app).unwrap().1, "live");
}

#[test]
fn sync_indicator_shows_syncing_before_first_snapshot_and_hides_when_missing() {
    let cli = Cli::parse_from(["xpdelve", "Root/root"]);
    let config = Config::default();
    let theme = Theme::resolve_for_mode(
        &config.skin,
        crate::config::ColorMode::Always,
        false,
        Some(crate::theme::TerminalColors::DARK),
    )
    .unwrap();
    let mut app = App::new(
        "Root/root".into(),
        config,
        config::default_path(),
        &cli,
        theme,
    );
    app.loading = true;
    assert_eq!(sync_indicator(&app).unwrap().1, "syncing");
    app.apply_resource_not_found();
    assert!(sync_indicator(&app).is_none());
}

fn header_text(app: &App, width: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, 1)).unwrap();
    terminal
        .draw(|frame| render_header(frame, frame.area(), app))
        .unwrap();
    terminal.backend().to_string()
}

#[test]
fn header_advertises_only_a_newer_release() {
    let mut app = app();
    assert!(!header_text(&app, 100).contains("available"));
    app.latest_release = Some(release(env!("CARGO_PKG_VERSION")));
    assert!(!header_text(&app, 100).contains("available"));
    app.latest_release = Some(release("999.0.0"));
    let header = header_text(&app, 100);
    assert!(header.contains("v999.0.0 available · xpdelve v"));
    app.config.ui.ascii = true;
    assert!(header_text(&app, 100).contains("v999.0.0 available | xpdelve v"));
}

#[test]
fn header_drops_the_update_notice_before_squeezing_the_resource() {
    let mut app = app();
    app.latest_release = Some(release("999.0.0"));
    let header = header_text(&app, 40);
    assert!(!header.contains("available"));
    assert!(header.contains("Root/root"));
    assert!(header.contains("xpdelve v"));
}

#[test]
#[ignore = "timing benchmark; run with --release -- --ignored --nocapture"]
fn draw_timing_on_large_snapshot() {
    fn time_draws(label: &str, app: &mut App, terminal: &mut Terminal<TestBackend>) {
        crate::test_support::bench_avg(label, 20, || {
            terminal
                .draw(|frame| {
                    app.clamp_tree_horizontal_scroll(frame.area());
                    render(frame, app);
                })
                .unwrap();
        });
        println!(
            "  visible {}, h-scroll {}",
            app.visible_shared().len(),
            app.resource_horizontal_scroll
        );
    }

    let root = crate::test_support::synthetic_trace(5, 7, true);
    let mut app = app();
    app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&root).unwrap()).unwrap());
    println!("nodes: {}", app.snapshot.as_ref().unwrap().nodes.len());
    let mut terminal = Terminal::new(TestBackend::new(200, 50)).unwrap();

    time_draws("no filter", &mut app, &mut terminal);

    app.filter = "res-1".into();
    app.set_selection(0);
    time_draws("text filter", &mut app, &mut terminal);
    app.filter.clear();
    app.set_selection(0);

    app.show_logical_name = true;
    app.show_external_name = true;
    app.show_management_policies = true;
    app.config.extra_columns = (0..12)
        .map(|kind| {
            let columns = (0..4)
                .map(|column| crate::config::ExtraColumnConfig {
                    name: format!("EXTRA{column}"),
                    path: "/metadata/annotations/crossplane.io~1external-name".into(),
                    width: (column % 2 == 0).then_some(40),
                })
                .collect();
            (format!("Kind{kind}.example.io"), columns)
        })
        .collect();
    app.resource_horizontal_scroll = 60;
    time_draws("horizontal scroll", &mut app, &mut terminal);
    app.config.extra_columns.clear();
    app.show_logical_name = false;
    app.show_external_name = false;
    app.show_management_policies = false;
    app.resource_horizontal_scroll = 0;

    app.upgrade_view = true;
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(
        (0..12)
            .flat_map(|kind| {
                let name = format!("Kind{kind}");
                let composition = format!("comp-{kind}");
                [
                    revision(&format!("comp-{kind}-1"), &composition, 1, &name),
                    revision(&format!("comp-{kind}-2"), &composition, 2, &name),
                ]
            })
            .collect(),
    ));
    time_draws("upgrade view", &mut app, &mut terminal);
}

#[test]
fn visible_cache_rebuilds_when_any_visibility_input_changes() {
    let mutations: [Mutation; 5] = [
        ("filter", |app| app.filter = "child".into()),
        ("kind", |app| {
            app.kind_filter = Some(resource_kind("", "Child"));
        }),
        ("health", |app| app.health_filter = HealthFilter::Unhealthy),
        ("collapse", |app| {
            let identity = app.selected_node().unwrap().identity.clone();
            app.collapsed.insert(identity);
        }),
        ("exclusions", |app| {
            app.excluded_kinds.insert(resource_kind("", "Child"));
        }),
    ];
    for (name, mutate) in mutations {
        let mut app = app();
        let before = app.visible_shared();
        mutate(&mut app);
        let after = app.visible_shared();
        assert!(!Arc::ptr_eq(&before, &after), "{name} did not rebuild");
        assert!(Arc::ptr_eq(&after, &app.visible_shared()));
    }
}

#[test]
fn contains_lowercase_matches_lowercasing_the_haystack() {
    for (haystack, needle) in [
        ("Root/Child  True", "child"),
        ("Root/Child", "missing"),
        ("Root", ""),
        ("Ünïcode/Row", "ünï"),
        ("Root/Row", "ünï"),
        ("İstanbul", "i̇stanbul"),
    ] {
        assert_eq!(
            contains_lowercase(haystack, needle),
            haystack.to_lowercase().contains(needle),
            "{haystack:?} / {needle:?}"
        );
    }
}

#[test]
fn actions_on_a_selected_header_do_nothing() {
    let mut app = app_with_header_selected();
    for event in [
        KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL),
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL),
        KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('E'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE),
    ] {
        let action = app.handle_key(event, DEFAULT_AREA);
        assert!(matches!(action, UiAction::None), "{event:?}");
        assert!(app.modal.is_none(), "{event:?}");
        assert!(app.marked.is_empty());
    }
}

#[test]
fn bare_launch_selects_the_mode() {
    assert_eq!(Mode::select(None, true), Some(Mode::Overview));
    assert_eq!(Mode::select(None, false), None);
    assert_eq!(
        Mode::select(Some("Bucket/x".into()), false),
        Some(Mode::Trace("Bucket/x".into()))
    );
}

#[test]
fn auto_refresh_predicates_follow_the_active_screen() {
    let mut overview = overview_app();
    overview.loading = false;
    assert!(overview.overview_auto_refresh_enabled());
    assert!(!overview.auto_refresh_enabled());
    overview.loading = true;
    assert!(!overview.overview_auto_refresh_enabled());
    overview.loading = false;
    overview.paused = true;
    assert!(!overview.overview_auto_refresh_enabled());
    overview.paused = false;
    overview.cli.no_watch = true;
    assert!(!overview.overview_auto_refresh_enabled());
    overview.cli.no_watch = false;
    select_named(&mut overview, "old");
    key(&mut overview, KeyCode::Char('t'));
    assert!(!overview.overview_auto_refresh_enabled());
    assert!(overview.auto_refresh_enabled());

    let direct = app();
    assert!(direct.auto_refresh_enabled());
    assert!(!direct.overview_auto_refresh_enabled());
}

#[test]
fn t_on_a_header_does_nothing_and_on_an_xr_row_opens_its_trace() {
    let mut app = overview_app();
    assert!(matches!(key(&mut app, KeyCode::Char('t')), UiAction::None));
    assert_eq!(app.screen, Screen::Overview);

    select_named(&mut app, "old");
    assert!(matches!(
        key(&mut app, KeyCode::Char('t')),
        UiAction::Refresh
    ));
    assert_eq!(app.screen, Screen::Trace);
    assert_eq!(app.resource, "XDb.example.io/old");
    assert_eq!(app.trace_namespace.as_deref(), Some("apps"));
    assert!(!app.resource_missing && !app.refresh_pending && !app.trace_failed);
}

#[test]
fn esc_in_a_directly_launched_trace_stays_in_the_trace() {
    let mut app = app();
    assert!(matches!(key(&mut app, KeyCode::Esc), UiAction::None));
    assert_eq!(app.screen, Screen::Trace);
    assert!(app.snapshot.is_some());
}

#[test]
fn the_ends_reapply_their_level_and_say_so_when_nothing_changes() {
    let mut app = nested_overview_app();
    key(&mut app, KeyCode::Char('['));
    key(&mut app, KeyCode::Char('['));
    assert_eq!(app.status, "Already showing kinds");
    app.set_selection(1);
    key(&mut app, KeyCode::Right);
    assert_eq!(visible_names(&app), ["[XApp]", "[XDb]", "top"]);
    key(&mut app, KeyCode::Char('['));
    assert_eq!(
        visible_names(&app),
        ["[XApp]", "[XDb]"],
        "hand-opened rows close again"
    );
    assert_eq!(app.status, "Showing kinds");

    for _ in 0..4 {
        key(&mut app, KeyCode::Char(']'));
    }
    assert_eq!(app.status, "Already showing everything");
    select_named(&mut app, "top");
    key(&mut app, KeyCode::Left);
    assert!(!visible_names(&app).contains(&"mid".to_owned()));
    key(&mut app, KeyCode::Char(']'));
    assert!(
        visible_names(&app).contains(&"leaf".to_owned()),
        "hand-closed rows open again"
    );
    assert_eq!(app.status, "Showing everything");
}

#[test]
fn hand_toggles_change_rows_but_not_the_level() {
    let mut app = nested_overview_app();
    select_named(&mut app, "mid");
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Left);
    assert_eq!(
        app.overview.as_ref().unwrap().expansion,
        screen::Expansion::Roots
    );
}

#[test]
fn the_highlighted_resource_survives_every_level_change() {
    let mut app = managed_overview_app();
    key(&mut app, KeyCode::Char(']'));
    key(&mut app, KeyCode::Char(']'));
    select_named(&mut app, "bucket-deep");
    let selected = |app: &App| {
        let node = app.selected_node().unwrap();
        match node.role {
            NodeRole::Header => format!("[{}]", node.resource_kind.kind),
            NodeRole::Resource | NodeRole::Context => node.identity.name.clone(),
        }
    };
    assert_eq!(selected(&app), "bucket-deep");
    key(&mut app, KeyCode::Char('['));
    assert_eq!(
        selected(&app),
        "mid",
        "a hidden row falls back to its parent"
    );
    key(&mut app, KeyCode::Char('['));
    assert_eq!(selected(&app), "top");
    key(&mut app, KeyCode::Char('['));
    assert_eq!(selected(&app), "[XDb]");
    key(&mut app, KeyCode::Char(']'));
    assert_eq!(
        selected(&app),
        "[XDb]",
        "the same row, though rows appeared above it"
    );
    assert!(app.selection.visible_index > 1);
    key(&mut app, KeyCode::Char(']'));
    key(&mut app, KeyCode::Char(']'));
    assert_eq!(selected(&app), "[XDb]");
    select_named(&mut app, "mid");
    key(&mut app, KeyCode::Char('['));
    assert_eq!(selected(&app), "mid");
    key(&mut app, KeyCode::Char(']'));
    key(&mut app, KeyCode::Char(']'));
    assert_eq!(selected(&app), "mid");
}

#[test]
fn a_late_result_from_the_old_cluster_never_frees_the_new_clusters_load() {
    let mut app = connected_overview_app();
    let old = app.overview.as_ref().unwrap().generation;
    app.connection.begin_switch("dev".into());
    app.commit_context_switch();
    {
        let overview = app.overview.as_mut().unwrap();
        overview.generation += 1;
        overview.mark_in_flight();
    }
    app.apply_overview(old, Ok(overview_load(&[("old", "XDb", "db-1")])));
    assert!(app.snapshot.is_none());
    assert!(
        app.overview.as_ref().unwrap().in_flight(),
        "two loads on one cluster never overlap"
    );
    let current = app.overview.as_ref().unwrap().generation;
    assert!(!app.overview_refresh_due());
    app.overview.as_mut().unwrap().pending = true;
    assert!(!app.overview_refresh_due());
    app.apply_overview(current, Err("done".into()));
    assert!(app.overview_refresh_due());
}

#[test]
fn the_picker_says_loading_until_a_load_delivers_the_groups() {
    let mut app = overview_app();
    {
        let overview = app.overview.as_mut().unwrap();
        overview.groups.clear();
        overview.groups_loaded = false;
    }
    open_scope(&mut app);
    let rendered = render_to_string(&app, 120, 30);
    assert!(rendered.contains("Loading API groups..."), "{rendered}");
    let generation = app.overview.as_ref().unwrap().generation;
    let mut load = overview_load(&[("old", "XDb", "db-1")]);
    load.groups = scope_groups();
    app.apply_overview(generation, Ok(load));
    let rendered = render_to_string(&app, 120, 30);
    assert!(!rendered.contains("Loading API groups..."));
    assert!(rendered.contains("cpt.nn.nl"), "{rendered}");
}

#[test]
fn enter_with_nothing_checked_applies_the_highlighted_row_alone() {
    let mut app = scope_app();
    app.overview.as_mut().unwrap().scope =
        crate::overview::Scope::parse(&["cpt.nn.nl".into()]).unwrap();
    open_scope(&mut app);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(scope_modal(&app).0.entries.is_empty() && !scope_modal(&app).0.all);
    key(&mut app, KeyCode::Down);
    assert!(matches!(key(&mut app, KeyCode::Enter), UiAction::Refresh));
    let scope = &app.overview.as_ref().unwrap().scope;
    assert_eq!(scope.groups, ["databricks.azure.nn.nl"]);
}

#[test]
fn the_selected_group_header_is_bold_only_without_colours() {
    let mut app = overview_app();
    app.theme = app_with_theme("catppuccin-mocha", crate::config::ColorMode::Never).theme;
    let style = inspector::Tone::GroupRow.style(&app.theme);
    assert_eq!(style.fg, None);
    assert!(style.add_modifier.contains(Modifier::BOLD));
}

#[tokio::test(start_paused = true)]
async fn opening_a_trace_aborts_the_running_load_and_returning_refreshes_at_once() {
    let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
    let mut app = overview_app();
    app.kubernetes = Some(hanging_kubernetes());
    runtime::request_overview_refresh(&mut app, &sender, runtime::OverviewRefresh::Regular);
    assert!(app.overview.as_ref().unwrap().in_flight());
    select_named(&mut app, "old");
    app.enter_trace("XDb/old".into(), None);
    assert!(
        !app.overview.as_ref().unwrap().in_flight(),
        "the aborted load no longer holds the slot"
    );
    assert!(matches!(app.return_to_overview(), UiAction::LeaveTrace));
    runtime::request_overview_refresh(&mut app, &sender, runtime::OverviewRefresh::Regular);
    assert!(app.overview.as_ref().unwrap().in_flight());
    assert!(app.loading);
    tokio::time::advance(Duration::from_secs(60)).await;
    while let Ok(event) = receiver.try_recv() {
        if let AppEvent::OverviewLoaded { generation, .. } = event {
            assert_eq!(generation, app.overview.as_ref().unwrap().generation);
        }
    }
}
