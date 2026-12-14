use super::*;

#[test]
fn input_stays_in_filter_mode_until_submitted() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    press(&mut app, KeyCode::Char('/'), area);
    press(&mut app, KeyCode::Char('c'), area);
    press(&mut app, KeyCode::Enter, area);
    assert_eq!(app.filter, "c");
    assert_eq!(app.mode, InputMode::Normal);
}

#[test]
fn kind_filtered_rows_are_rendered_without_tree_prefixes() {
    let mut app = app();
    app.kind_filter = Some(resource_kind("", "Child"));

    let rendered = rendered_tree(&app, Rect::new(0, 0, 100, 16)).unwrap();

    assert!(rendered.lines[1].starts_with("  Child/child"));
    assert!(!rendered.lines[1].contains("╰─"));
}

#[test]
fn exclude_picker_applies_hidden_kinds_to_the_tree_and_later_snapshots() {
    let mut app = app_with_usage_snapshot();
    let area = Rect::new(0, 0, 100, 24);
    app.open_exclude_picker();
    let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();

    press(&mut app, KeyCode::Char(' '), area);
    terminal.draw(|frame| render(frame, &app)).unwrap();
    assert!(
        terminal
            .backend()
            .to_string()
            .contains("[x] Usage.protection.crossplane.io")
    );
    press(&mut app, KeyCode::Enter, area);

    assert!(app.modal.is_none());
    assert!(app.excluded_kinds.contains(&ResourceKind {
        group: "protection.crossplane.io".into(),
        kind: "Usage".into(),
    }));
    assert_eq!(
        app.visible_shared()
            .iter()
            .map(|&index| app.snapshot.as_ref().unwrap().nodes[index]
                .identity
                .kind
                .as_str())
            .collect::<Vec<_>>(),
        ["Root", "Deployment"]
    );

    app.apply_snapshot(
            Snapshot::parse(
                br#"{"object":{"apiVersion":"example.io/v1","kind":"Root","metadata":{"name":"root"}},"children":[{"object":{"apiVersion":"protection.crossplane.io/v1beta1","kind":"Usage","metadata":{"name":"new-usage"}}},{"object":{"apiVersion":"v1","kind":"Service","metadata":{"name":"new-kind"}}}]}"#,
            )
            .unwrap(),
        );
    assert_eq!(*app.visible_shared(), vec![0, 2]);
    press(&mut app, KeyCode::Esc, area);
    assert_eq!(app.excluded_kinds.len(), 1);

    app.apply_snapshot(
            Snapshot::parse(
                br#"{"object":{"apiVersion":"example.io/v1","kind":"Root","metadata":{"name":"root"}}}"#,
            )
            .unwrap(),
        );
    assert_eq!(
        app.exclusion_kinds()[0].to_string(),
        "Usage.protection.crossplane.io"
    );
}

#[test]
fn exclude_picker_can_cancel_show_all_hide_all_and_show_only() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 24);

    app.open_exclude_picker();
    press(&mut app, KeyCode::Char(' '), area);
    press(&mut app, KeyCode::Char('q'), area);
    assert!(app.excluded_kinds.is_empty());

    app.open_exclude_picker();
    press(&mut app, KeyCode::Char('x'), area);
    press(&mut app, KeyCode::Enter, area);
    assert!(app.visible_shared().is_empty());

    app.open_exclude_picker();
    press(&mut app, KeyCode::Char('a'), area);
    press(&mut app, KeyCode::Enter, area);
    assert_eq!(*app.visible_shared(), vec![0, 1]);

    app.open_exclude_picker();
    press(&mut app, KeyCode::Down, area);
    press(&mut app, KeyCode::Char('o'), area);
    press(&mut app, KeyCode::Enter, area);
    assert_eq!(*app.visible_shared(), vec![0]);
}

#[test]
fn filter_applies_as_you_type_and_escape_restores_the_previous_filter() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    app.filter = "root".into();
    press(&mut app, KeyCode::Char('/'), area);
    for _ in 0..4 {
        press(&mut app, KeyCode::Backspace, area);
    }
    assert_eq!(app.filter, "");
    type_keys(&mut app, "child", area);
    assert_eq!(app.filter, "child");
    assert_eq!(app.mode, InputMode::Filter);
    let names = |app: &App| {
        let snapshot = app.snapshot.as_ref().unwrap();
        app.visible_shared()
            .iter()
            .map(|index| snapshot.nodes[*index].identity.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&app), ["root", "child"]);
    type_keys(&mut app, "x", area);
    assert!(names(&app).is_empty());

    press(&mut app, KeyCode::Esc, area);
    assert_eq!(app.mode, InputMode::Normal);
    assert_eq!(app.filter, "root");

    press(&mut app, KeyCode::Char('/'), area);
    type_keys(&mut app, "s", area);
    press(&mut app, KeyCode::Enter, area);
    assert_eq!(app.mode, InputMode::Normal);
    assert_eq!(app.filter, "roots");
}

#[test]
fn find_applies_as_you_type_and_escape_restores_the_previous_find() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    ctrl(&mut app, 'f', area);
    type_keys(&mut app, "chi", area);
    assert_eq!(app.find, "chi");
    press(&mut app, KeyCode::Esc, area);
    assert!(app.find.is_empty());
    assert_eq!(app.mode, InputMode::Normal);
}

#[test]
fn title_shows_the_filter_in_teal_next_to_the_yellow_count() {
    let mut app = app();
    app.filter = "child".into();
    let area = Rect::new(0, 0, 100, 16);
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    terminal
        .draw(|frame| render_tree(frame, area, &app))
        .unwrap();
    let buffer = terminal.backend().buffer();
    let find = |symbol: &str, after: u16| {
        (after..area.width)
            .find(|x| buffer.cell((*x, 0)).unwrap().symbol() == symbol)
            .unwrap()
    };
    let slash = find("/", find("]", 0));
    assert_eq!(
        buffer.cell((slash, 0)).unwrap().fg,
        app.theme.palette.teal()
    );
    assert!(
        !buffer
            .cell((slash, 0))
            .unwrap()
            .modifier
            .contains(Modifier::BOLD)
    );
    assert_eq!(
        buffer.cell((find("[", 0), 0)).unwrap().fg,
        app.theme.palette.yellow()
    );
}

#[test]
fn narrow_titles_drop_filter_parts_in_the_documented_order() {
    let mut app = overview_app();
    for (filter, _) in FILTER_TITLES {
        apply_filter(&mut app, filter);
    }
    app.marked.insert(
        app.snapshot.as_ref().unwrap().nodes[1].identity.clone(),
        None,
    );
    let order = [
        "Excluded",
        "Find: zz",
        "Kind: XDb",
        "Health: Unhealthy",
        "/old",
        "Upgradable",
        "1 marked",
    ];
    let area_title = |width: u16| title_row(&app, width);
    let mut previous_missing = 0;
    for width in (40..=200).rev() {
        let title = area_title(width);
        assert!(title.contains("Resources ["), "{width}: {title}");
        let missing = order
            .iter()
            .take_while(|part| !title.contains(**part))
            .count();
        for (index, part) in order.iter().enumerate() {
            assert_eq!(
                title.contains(part),
                index >= missing,
                "{width} {part}: {title}"
            );
        }
        assert!(missing >= previous_missing, "{width}");
        if missing > 0 {
            assert!(title.contains('…'), "{width}: {title}");
        }
        previous_missing = missing;
    }
    for width in [100, 90] {
        let title = area_title(width);
        assert!(title.contains("Resources [") && title.contains('…') || !title.contains('…'));
    }
}

#[test]
fn table_title_never_panics_or_overflows_at_tiny_or_wide_widths() {
    let parts = sample_parts();
    for width in 0..40 {
        let title = table_title(&parts, width);
        assert!(title.width() <= width, "{width}: {title:?}");
    }
    let wide = vec![
        part(" ", "界界界界", None),
        part(" ", "[1/1]", None),
        part(" · ", "/日本語のフィルタ", Some(5)),
        part(" · ", "Find: 検索", Some(2)),
    ];
    for width in 0..40 {
        let title = table_title(&wide, width);
        assert!(title.width() <= width, "{width}: {title:?}");
    }
    assert_eq!(
        table_title(&wide, 100),
        " 界界界界 [1/1] · /日本語のフィルタ · Find: 検索 "
    );
}

fn exclude_picker(count: usize, scroll: usize) -> Modal {
    Modal::ExcludePicker {
        kinds: (0..count)
            .map(|index| resource_kind("example.io", &format!("Kind{index:02}")))
            .collect(),
        excluded: HashSet::new(),
        cursor: scroll,
        scroll,
    }
}

#[test]
fn exclude_picker_draws_a_scrollbar_thumb_only_when_overflowing() {
    let screen = Rect::new(0, 0, 80, 24);
    let app = app();
    let area = exclude_picker_area(screen, 40);
    let height = area.height - 3;
    let max = 40 - usize::from(height);
    let x = area.x + area.width - 1;
    let columns = [0, max / 2, max].map(|scroll| {
        let rows = modal_rows(&app, &exclude_picker(40, scroll), screen, area, false);
        for y in [area.y, area.y + area.height - 2, area.y + area.height - 1] {
            assert_ne!(rows[usize::from(y)].chars().nth(usize::from(x)), Some('┃'));
        }
        column_symbols(&rows, x, area.y + 1, height)
    });
    assert_thumb_progression(&columns[0], &columns[1], &columns[2], '┃');

    let area = exclude_picker_area(screen, 3);
    let rows = modal_rows(&app, &exclude_picker(3, 0), screen, area, false);
    assert!(rows.iter().all(|row| !row.contains('┃')));
}

#[test]
fn package_table_shows_health_columns_instead_of_group() {
    let snapshot = Snapshot::parse(
            br#"{"object":{"apiVersion":"pkg.crossplane.io/v1","kind":"Provider","metadata":{"name":"provider"}}}"#,
        )
        .unwrap();
    assert!(snapshot.nodes[0].is_package);
    let plan = TablePlan::new(&snapshot, &[0], 100, true, false, false);
    let header = plan.header();
    assert!(header.contains("INSTALLED"));
    assert!(header.contains("HEALTHY"));
    assert!(!header.contains("GROUP"));
}

#[test]
fn narrow_package_table_keeps_health_columns_reachable() {
    let snapshot = Snapshot::parse(
            br#"{"object":{"apiVersion":"pkg.crossplane.io/v1","kind":"Provider","metadata":{"name":"provider"}}}"#,
        )
        .unwrap();
    let plan = TablePlan::new(&snapshot, &[0], 30, true, false, false);
    let header = plan.header();
    assert!(header.width() > 30);
    assert!(plan.horizontal_layout(0).max_offset() > 0);
    assert!(header.contains("INSTALLED"));
    assert!(header.contains("HEALTHY"));
    assert!(header.contains("INSTALLED LAST"));
    assert!(header.contains("HEALTHY LAST"));
    assert!(header.contains("VERSION"));
    assert!(header.contains("STATE"));
}

#[test]
fn ctrl_f_starts_find() {
    let mut app = app();
    let action = ctrl(&mut app, 'f', DEFAULT_AREA);
    assert!(matches!(action, UiAction::None));
    assert_eq!(app.mode, InputMode::Find);
}

#[test]
fn header_resource_is_bold_default_foreground_and_leaves_box_titles_teal() {
    let app = header_app(Some("prod"), true);
    let buffer = header_buffer(&app, 100);
    let palette = &app.theme.palette;
    let resource = &buffer[(1, 0)];
    assert_eq!(resource.fg, Color::Reset);
    assert_ne!(resource.fg, palette.teal());
    assert!(resource.modifier.contains(Modifier::BOLD));
    assert_eq!(buffer[(15, 0)].fg, palette.mauve());
    assert_eq!(app.theme.title().fg, Some(palette.teal()));
}

#[test]
fn overview_screen_titles_itself_and_prints_headers_without_a_slash() {
    let app = overview_app();
    assert_eq!(app.screen, Screen::Overview);
    assert_eq!(app.selected_node().unwrap().role, NodeRole::Header);
    let rendered = render_to_string(&app, 120, 16);
    assert!(rendered.contains("Overview"), "{rendered}");
    assert!(rendered.contains("XApp.example.io |"), "{rendered}");
    assert!(!rendered.contains("XApp.example.io/ |"), "{rendered}");
    assert!(!rendered.contains("ns:"), "{rendered}");
}

#[test]
fn overview_upgradable_composes_with_text_kind_and_health_filters() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('v'));
    app.filter = "oth".into();
    assert_eq!(visible_names(&app), ["[XApp]", "other"]);
    app.filter.clear();
    app.kind_filter = Some(resource_kind("example.io", "XDb"));
    assert_eq!(visible_names(&app), ["[XDb]", "old"]);
    app.kind_filter = None;
    let unhealthy_rows = {
        app.health_filter = HealthFilter::Unhealthy;
        visible_names(&app)
    };
    app.health_filter = HealthFilter::Healthy;
    let healthy_rows = visible_names(&app);
    let direct = |names: &[String]| names.iter().filter(|n| !n.starts_with('[')).count();
    assert_eq!(
        direct(&unhealthy_rows) + direct(&healthy_rows),
        2 - unknown_health_upgradables(&app)
    );
}

fn unknown_health_upgradables(app: &App) -> usize {
    let snapshot = app.snapshot.as_ref().unwrap();
    let infos = app.upgrade_infos().unwrap();
    snapshot
        .nodes
        .iter()
        .enumerate()
        .filter(|(index, node)| {
            infos.by_node[*index].plan.is_some()
                && !HealthFilter::Healthy.matches(node.health)
                && !HealthFilter::Unhealthy.matches(node.health)
        })
        .count()
}

#[test]
fn upgradable_is_not_offered_on_the_trace_and_a_hidden_execution_does_nothing() {
    let mut trace = app();
    assert!(matches!(
        key(&mut trace, KeyCode::Char('v')),
        UiAction::None
    ));
    assert!(!trace.upgradable_only);
    assert!(matches!(
        trace.execute_palette_action(PaletteAction::ToggleUpgradable),
        UiAction::None
    ));
    assert!(!trace.upgradable_only && trace.status.is_empty());
}

#[test]
fn overview_bracket_with_an_active_filter_does_not_hide_matches() {
    let mut app = nested_overview_app();
    app.filter = "leaf".into();
    key(&mut app, KeyCode::Char('['));
    assert_eq!(visible_names(&app), ["[XDb]", "top", "mid", "leaf"]);
}

#[test]
fn headers_roll_up_the_health_of_managed_resources() {
    let mut app = managed_overview_app();
    key(&mut app, KeyCode::Char(']'));
    let nodes = &app.snapshot.as_ref().unwrap().nodes;
    let header = nodes
        .iter()
        .find(|n| n.role == NodeRole::Header && n.resource_kind.kind == "XDb")
        .unwrap();
    assert_ne!(header.health, Health::Healthy);
}

fn picker_state(app: &App) -> (String, usize) {
    let Some(Modal::ContextPicker { filter, cursor, .. }) = &app.modal else {
        panic!("expected the context picker");
    };
    (filter.clone(), *cursor)
}

#[test]
fn the_picker_filters_by_typing_and_treats_q_j_k_as_text() {
    let mut app = connected_overview_app();
    app.open_context_picker_with(context_entries(), Some("prod".into()));
    type_text(&mut app, "EKS");
    assert_eq!(picker_state(&app), ("EKS".into(), 0));
    key(&mut app, KeyCode::Down);
    assert_eq!(picker_state(&app).1, 1);
    key(&mut app, KeyCode::Down);
    assert_eq!(picker_state(&app).1, 1, "clamped to the two matches");
    type_text(&mut app, "qjk");
    assert_eq!(picker_state(&app), ("EKSqjk".into(), 0));
    assert!(render_to_string(&app, 100, 30).contains("No matching contexts"));
    for _ in 0..3 {
        key(&mut app, KeyCode::Backspace);
    }
    assert_eq!(picker_state(&app).0, "EKS");
    press_with(&mut app, KeyCode::Char('j'), KeyModifiers::CONTROL);
    assert_eq!(picker_state(&app).1, 1);
    press_with(&mut app, KeyCode::Char('k'), KeyModifiers::CONTROL);
    assert_eq!(picker_state(&app).1, 0);
    key(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
    assert_eq!(app.connection.epoch, 0);
}

#[test]
fn left_and_right_only_navigate_while_a_filter_ignores_collapse_state() {
    let mut app = collapsed_branch_app();
    app.health_filter = HealthFilter::Unhealthy;
    let hidden_before = app.collapsed.clone();
    select_named(&mut app, "branch");
    key(&mut app, KeyCode::Right);
    assert_eq!(app.selected_node().unwrap().identity.name, "leaf");
    assert_eq!(
        app.collapsed, hidden_before,
        "Right did not open hidden state"
    );
    key(&mut app, KeyCode::Left);
    assert_eq!(app.selected_node().unwrap().identity.name, "branch");
    key(&mut app, KeyCode::Left);
    assert_eq!(app.selected_node().unwrap().identity.name, "top");
    assert_eq!(
        app.collapsed, hidden_before,
        "Left did not collapse hidden state"
    );

    app.health_filter = HealthFilter::All;
    select_named(&mut app, "branch");
    key(&mut app, KeyCode::Right);
    assert!(
        app.collapsed.is_empty(),
        "without a filter Right still expands"
    );
    key(&mut app, KeyCode::Left);
    assert_eq!(app.collapsed.len(), 1, "and Left still collapses");
}

#[test]
fn typing_filters_space_toggles_and_all_groups_is_exclusive() {
    let mut app = scope_app();
    open_scope(&mut app);
    type_text(&mut app, "DATABRICKS");
    let rendered = render_to_string(&app, 120, 30);
    assert!(
        rendered.contains("+ use \"databricks\" (and subgroups)"),
        "{rendered}"
    );
    assert!(!rendered.contains("cpt.nn.nl"));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    let (selection, filter, _) = scope_modal(&app);
    assert_eq!(filter, "DATABRICKS");
    assert!(!selection.all);
    assert_eq!(selection.entries.len(), 1);
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Char(' '));
    let (selection, _, _) = scope_modal(&app);
    assert!(selection.all && selection.entries.is_empty());
    for _ in 0..10 {
        key(&mut app, KeyCode::Backspace);
    }
    assert_eq!(scope_modal(&app).1, "");
    key(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
    assert!(app.overview.as_ref().unwrap().scope.is_unlimited());
}

#[test]
fn kind_header_rows_show_group_and_count_bold_in_group_colour_with_blank_cells() {
    let app = overview_app();
    let area = Rect::new(0, 0, 150, 30);
    let rendered = render_to_string(&app, 150, 30);
    let line = rendered
        .lines()
        .find(|line| line.contains("XDb.example.io (2)"))
        .unwrap();
    assert!(line.contains("▾ XDb.example.io (2)"), "{line}");
    assert!(
        !line.contains('-') && !line.contains("apps") && !line.contains("db"),
        "{line}"
    );

    let buffer = drawn_buffer(&app, area);
    let table = app.tree_area(area).unwrap();
    let find = |needle: &str| {
        (table.y..table.bottom()).find_map(|row| {
            let text: String = (0..area.width)
                .map(|column| buffer.cell((column, row)).unwrap().symbol())
                .collect();
            text.find(needle).map(|column| (column as u16, row))
        })
    };
    let (column, row) = find("XDb.example.io").unwrap();
    let kind_cell = buffer.cell((column, row)).unwrap();
    assert!(kind_cell.modifier.contains(Modifier::BOLD));
    assert_eq!(kind_cell.fg, app.theme.group_row().fg.unwrap_or_default());
    let (count_column, _) = find("(2)").unwrap();
    let count_cell = buffer.cell((count_column, row)).unwrap();
    assert_eq!(count_cell.fg, app.theme.subtle().fg.unwrap_or_default());
    let (resource_column, resource_row) = find("XDb/new").unwrap();
    assert!(
        !buffer
            .cell((resource_column, resource_row))
            .unwrap()
            .modifier
            .contains(Modifier::BOLD)
    );
}

#[test]
fn shift_h_cycles_the_health_filter_with_wraparound_on_both_screens() {
    let area = Rect::new(0, 0, 100, 20);
    for mut app in [app(), overview_app()] {
        let seen: Vec<_> = (0..4)
            .map(|_| {
                shift(&mut app, 'H', area);
                (app.health_filter, app.status.clone())
            })
            .collect();
        assert_eq!(
            seen,
            [
                (HealthFilter::Unhealthy, "Health filter: Unhealthy".into()),
                (HealthFilter::Healthy, "Health filter: Healthy".into()),
                (HealthFilter::All, "Health filter: All".into()),
                (HealthFilter::Unhealthy, "Health filter: Unhealthy".into()),
            ]
        );
        press(&mut app, KeyCode::Char('H'), area);
        assert_eq!(app.health_filter, HealthFilter::Healthy);
        press(&mut app, KeyCode::Esc, area);
        assert_eq!(app.health_filter, HealthFilter::All);
    }
}

#[test]
fn shift_h_is_text_in_prompts_and_ignored_by_help_and_modals() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    for (key, modifiers) in [
        ('/', KeyModifiers::NONE),
        ('f', KeyModifiers::CONTROL),
        (':', KeyModifiers::NONE),
    ] {
        app.handle_key(KeyEvent::new(KeyCode::Char(key), modifiers), area);
        shift(&mut app, 'H', area);
        assert_eq!(app.health_filter, HealthFilter::All);
        assert_eq!(app.input, "H");
        press(&mut app, KeyCode::Esc, area);
    }
    press(&mut app, KeyCode::Char('?'), area);
    shift(&mut app, 'H', area);
    assert_eq!(app.health_filter, HealthFilter::All);
    assert_eq!(app.mode, InputMode::Help);
    press(&mut app, KeyCode::Esc, area);

    app.modal = Some(Modal::HealthPicker { selected: 0 });
    shift(&mut app, 'H', area);
    assert_eq!(app.health_filter, HealthFilter::All);
    assert!(matches!(app.modal, Some(Modal::HealthPicker { .. })));
}

#[test]
fn the_health_picker_reports_the_same_status_as_shift_h() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    app.set_selection(1);
    app.execute_palette_action(PaletteAction::OpenHealthPicker);
    press(&mut app, KeyCode::Down, area);
    press(&mut app, KeyCode::Enter, area);
    assert_eq!(app.health_filter, HealthFilter::Unhealthy);
    assert_eq!(app.status, "Health filter: Unhealthy");
    assert!(app.modal.is_none());
}
