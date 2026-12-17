use super::*;

#[test]
fn logical_name_toggle_does_not_intercept_text_inputs_or_help() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 16);
    for (key, modifiers) in [
        ('/', KeyModifiers::NONE),
        ('f', KeyModifiers::CONTROL),
        (':', KeyModifiers::NONE),
    ] {
        app.handle_key(KeyEvent::new(KeyCode::Char(key), modifiers), area);
        shift(&mut app, 'L', area);
        assert!(!app.show_logical_name);
        assert_eq!(app.input, "L");
        press(&mut app, KeyCode::Esc, area);
    }
    press(&mut app, KeyCode::Char('?'), area);
    shift(&mut app, 'L', area);
    assert!(!app.show_logical_name);
    assert!(app.help.is_some());
}

#[test]
fn external_name_toggle_clamps_scroll_and_does_not_intercept_text_inputs_or_help() {
    let mut app = app();
    let area = Rect::new(0, 0, 50, 16);
    shift(&mut app, 'X', area);
    app.resource_horizontal_scroll = usize::MAX;
    app.clamp_tree_horizontal_scroll(area);
    let before = app.resource_horizontal_scroll;
    let selected = app.selected_node().unwrap().identity.clone();
    shift(&mut app, 'X', area);
    assert!(app.resource_horizontal_scroll < before);
    let rendered = rendered_tree(&app, resource_tree_area(area).unwrap()).unwrap();
    assert_eq!(
        app.resource_horizontal_scroll,
        rendered.horizontal.max_offset()
    );
    assert_eq!(app.selected_node().unwrap().identity, selected);
    for (key, modifiers) in [
        ('/', KeyModifiers::NONE),
        ('f', KeyModifiers::CONTROL),
        (':', KeyModifiers::NONE),
    ] {
        app.handle_key(KeyEvent::new(KeyCode::Char(key), modifiers), area);
        shift(&mut app, 'X', area);
        assert!(!app.show_external_name);
        assert_eq!(app.input, "X");
        press(&mut app, KeyCode::Esc, area);
    }
    press(&mut app, KeyCode::Char('?'), area);
    shift(&mut app, 'X', area);
    assert!(!app.show_external_name);
    assert!(app.help.is_some());
}

fn open_help(app: &mut App, area: Rect) {
    press(app, KeyCode::Char('?'), area);
    assert!(app.help.is_some());
}

fn help_scroll(app: &App) -> u16 {
    app.help.as_ref().unwrap().state.vertical_scroll
}

#[test]
fn help_scrolls_to_actions_on_a_standard_terminal() {
    let mut app = app();
    let area = Rect::new(0, 0, 80, 24);
    open_help(&mut app, area);

    let rendered = render_to_string(&app, 80, 24);
    assert!(rendered.contains("Move and expand"));
    assert!(!rendered.contains("Session"));
    assert!(rendered.contains("j/k:scroll"));
    assert!(rendered.contains("Esc/q/?:close"));

    press(&mut app, KeyCode::End, area);
    let rendered = render_to_string(&app, 80, 24);
    assert!(rendered.contains("Session"));
    assert!(rendered.contains("refresh now"));
    assert!(rendered.contains("show help"));
    assert!(!rendered.contains("Move and expand"));

    press(&mut app, KeyCode::PageUp, area);
    let rendered = render_to_string(&app, 80, 24);
    assert!(rendered.contains("Mark and change"));
    assert!(rendered.contains("mark / unmark resource for bulk actions"));
}

#[test]
fn help_replaces_the_table_and_keeps_the_header_summary_and_status() {
    let mut app = overview_app();
    let area = Rect::new(0, 0, 100, 30);
    let before = render_to_string(&app, 100, 30);
    assert!(before.contains("OBJECT"));
    open_help(&mut app, area);

    let rendered = render_to_string(&app, 100, 30);
    let rows: Vec<&str> = rendered.lines().collect();
    assert!(rows[0].contains("Overview"), "{rendered}");
    assert!(rendered.contains("Summary"), "{rendered}");
    assert!(!rendered.contains("OBJECT"), "{rendered}");
    let layout = app.screen_layout(area).unwrap();
    assert!(
        rows[usize::from(layout.table.y)].contains("Help"),
        "{rendered}"
    );
    assert!(
        rows[usize::from(layout.prompt.y)].contains("Esc/q/?:close"),
        "{rendered}"
    );
    assert_eq!(
        app.help_area(area),
        Rect::new(
            0,
            layout.table.y,
            100,
            layout.table.height + layout.prompt.height
        )
    );
    press(&mut app, KeyCode::Esc, area);
    assert!(app.help.is_none());
    assert!(render_to_string(&app, 100, 30).contains("OBJECT"));
}

fn find_cell(app: &App, text: &str) -> (u16, u16) {
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| render(frame, app)).unwrap();
    let rows = buffer_rows(terminal.backend().buffer());
    rows.iter()
        .enumerate()
        .find_map(|(y, row)| {
            row.find(text).map(|byte| {
                let x = row[..byte].chars().count();
                (u16::try_from(x).unwrap(), u16::try_from(y).unwrap())
            })
        })
        .unwrap_or_else(|| panic!("{text:?} not drawn: {rows:#?}"))
}

#[test]
fn help_styles_headings_keys_and_descriptions() {
    let mut app = app();
    open_help(&mut app, Rect::new(0, 0, 80, 24));
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let buffer = terminal.backend().buffer();

    let (x, y) = find_cell(&app, "Move and expand");
    assert_eq!(buffer.cell((x, y)).unwrap().fg, app.theme.palette.teal());
    let (x, y) = find_cell(&app, "j/k, Up/Down");
    assert_eq!(buffer.cell((x, y)).unwrap().fg, app.theme.palette.yellow());
    let (x, y) = find_cell(&app, "move selection");
    assert_eq!(
        buffer.cell((x, y)).unwrap().fg,
        app.theme.palette.overlay1()
    );
}

#[test]
fn help_navigation_keys_scroll_without_closing() {
    let mut app = app();
    let area = Rect::new(0, 0, 80, 24);
    open_help(&mut app, area);

    press(&mut app, KeyCode::Down, area);
    assert_eq!(help_scroll(&app), 1);
    press(&mut app, KeyCode::Char('k'), area);
    assert_eq!(help_scroll(&app), 0);

    press(&mut app, KeyCode::Esc, area);
    assert!(app.help.is_none());
    for close in [KeyCode::Char('q'), KeyCode::Char('?')] {
        open_help(&mut app, area);
        press(&mut app, close, area);
        assert!(app.help.is_none(), "{close:?}");
    }
    assert!(!app.quit);
}

#[test]
fn help_mouse_wheel_scrolls_and_clamps_without_a_snapshot() {
    let mut app = app();
    app.snapshot = None;
    let area = Rect::new(0, 0, 100, 24);
    open_help(&mut app, area);
    assert!(app.captures_mouse());
    let help_area = app.help_area(area);
    let event = mouse_at(MouseEventKind::ScrollDown, help_area.x + 1, help_area.y + 1);
    app.handle_mouse(
        MouseEvent {
            column: 0,
            row: 0,
            ..event
        },
        area,
    );
    assert_eq!(help_scroll(&app), 0);
    app.handle_mouse(event, area);
    assert_eq!(help_scroll(&app), 3);
    app.handle_mouse(
        MouseEvent {
            modifiers: KeyModifiers::SHIFT,
            ..event
        },
        area,
    );
    assert_eq!(help_scroll(&app), 3);
    for _ in 0..60 {
        app.handle_mouse(event, area);
    }
    let help = app.help.as_ref().unwrap();
    let body = ContentLayout::new(help_area, ContentKind::Help, 0).body;
    let (max, _) = help
        .content
        .scroll_bounds(body.width, body.height, help.state.wrapped);
    assert!(max > 3);
    assert_eq!(help_scroll(&app), max);
    for _ in 0..60 {
        app.handle_mouse(
            MouseEvent {
                kind: MouseEventKind::ScrollUp,
                ..event
            },
            area,
        );
    }
    assert_eq!(help_scroll(&app), 0);
    assert!(app.help.is_some());
}

#[test]
fn help_search_finds_lines_like_the_yaml_view() {
    let mut app = app();
    let area = Rect::new(0, 0, 80, 24);
    open_help(&mut app, area);
    press(&mut app, KeyCode::Char('/'), area);
    assert!(app.help.as_ref().unwrap().state.search_input.is_some());
    assert!(render_to_string(&app, 80, 24).contains("search /"));
    for character in "kubectl".chars() {
        press(&mut app, KeyCode::Char(character), area);
    }
    press(&mut app, KeyCode::Enter, area);
    let state = &app.help.as_ref().unwrap().state;
    assert_eq!(state.query, "kubectl");
    assert!(state.search_input.is_none());
    assert!(help_scroll(&app) > 0);
    let rendered = render_to_string(&app, 80, 24);
    assert!(rendered.contains("kubectl edit"), "{rendered}");
    assert!(rendered.contains("/kubectl [1/"), "{rendered}");

    let first = help_scroll(&app);
    press(&mut app, KeyCode::Char('n'), area);
    press(&mut app, KeyCode::Char('N'), area);
    assert_eq!(help_scroll(&app), first);
    assert!(app.help.is_some());

    press(&mut app, KeyCode::Char('/'), area);
    press(&mut app, KeyCode::Char('q'), area);
    press(&mut app, KeyCode::Char('?'), area);
    assert!(app.help.is_some(), "q and ? are search text while typing");
    assert!(
        app.help
            .as_ref()
            .unwrap()
            .state
            .search_input
            .as_deref()
            .unwrap()
            .ends_with("q?")
    );
    press(&mut app, KeyCode::Esc, area);
    assert!(app.help.is_some(), "Esc cancels the search first");
    press(&mut app, KeyCode::Esc, area);
    assert!(app.help.is_none());
}

#[test]
fn help_highlights_matches_over_the_binding_and_description_colours() {
    let mut app = app();
    let area = Rect::new(0, 0, 80, 24);
    open_help(&mut app, area);
    press(&mut app, KeyCode::Char('/'), area);
    for character in "move selection".chars() {
        press(&mut app, KeyCode::Char(character), area);
    }
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let (x, y) = find_cell(&app, "move selection");
    let cell = terminal.backend().buffer().cell((x, y)).unwrap();
    assert_ne!(cell.fg, app.theme.palette.overlay1());
    assert_ne!(cell.bg, app.theme.palette.base());
}

#[test]
fn coalesced_wheels_match_individual_wheels_in_tree_help_and_yaml() {
    let area = Rect::new(0, 0, 50, 16);
    for view in 0..3 {
        let mut individual = app();
        let mut batched = app();
        for app in [&mut individual, &mut batched] {
            if view == 1 {
                app.open_help();
            } else if view == 2 {
                app.finish_action(
                    &ActionKind::Yaml(root_identity()),
                    None,
                    Ok(Some("key: value\n".repeat(200))),
                );
            }
        }
        for (kind, modifiers) in [
            (MouseEventKind::ScrollDown, KeyModifiers::NONE),
            (MouseEventKind::ScrollUp, KeyModifiers::NONE),
            (MouseEventKind::ScrollDown, KeyModifiers::SHIFT),
            (MouseEventKind::ScrollRight, KeyModifiers::NONE),
            (MouseEventKind::ScrollLeft, KeyModifiers::NONE),
        ] {
            let mouse = MouseEvent {
                kind,
                modifiers,
                column: 20,
                row: 3,
            };
            for _ in 0..30 {
                individual.handle_mouse(mouse, area);
            }
            batched.handle_mouse_events(mouse, 30, area);
            assert_eq!(
                individual.selection.visible_index,
                batched.selection.visible_index
            );
            assert_eq!(individual.resource_scroll, batched.resource_scroll);
            assert_eq!(
                individual.resource_horizontal_scroll,
                batched.resource_horizontal_scroll
            );
            assert_eq!(
                individual
                    .help
                    .as_ref()
                    .map(|help| help.state.vertical_scroll),
                batched.help.as_ref().map(|help| help.state.vertical_scroll)
            );
            if let (Some(Modal::Text { state: a, .. }), Some(Modal::Text { state: b, .. })) =
                (&individual.modal, &batched.modal)
            {
                assert_eq!(a.vertical_scroll, b.vertical_scroll);
            }
        }
    }
}

#[test]
fn paused_footer_and_help_describe_space_and_p_only() {
    assert!(
        help::help_lines(HelpScreen::Trace)
            .iter()
            .any(|line| line.contains("Space"))
    );
    let app = app();
    let rendered = render_to_string(&app, 240, 16);
    assert!(rendered.contains("Space:mark"));
    assert!(rendered.contains("p:pause"));
    let footer = rendered.find("ctrl-d:delete").unwrap();
    assert!(footer < rendered.find("p:pause").unwrap());
    assert!(rendered.find("p:pause").unwrap() < rendered.find("f:reconcile").unwrap());
    assert!(!rendered.contains("u:upgrade"));
    assert!(rendered.find("::command").unwrap() < rendered.find(":upgrade").unwrap());
    assert!(rendered.find("f:reconcile").unwrap() < rendered.find("d:describe").unwrap());
    assert!(
        help::help_lines(HelpScreen::Trace)
            .iter()
            .any(|line| line.contains("request immediate reconcile"))
    );
}

#[test]
fn help_lines_group_headings_appear_in_order() {
    let headings: Vec<&str> = help::help_lines(HelpScreen::Trace)
        .iter()
        .copied()
        .filter(|line| !line.is_empty() && !line.starts_with(' '))
        .collect();
    assert_eq!(
        headings,
        [
            "Move and expand",
            "Columns",
            "Find and filter",
            "View",
            "Mark and change",
            "Palette commands",
            "Session",
        ]
    );
}

#[test]
fn ctrl_j_and_ctrl_k_page_text_viewer_and_help_like_page_keys() {
    let mut app = app();
    let message = "long diagnostic\n".repeat(80);
    let trace = serde_json::json!({"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}},"error":{"message":message}});
    app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap());
    let area = Rect::new(0, 0, 100, 20);
    let scroll = |app: &App| match &app.modal {
        Some(Modal::Text { state, .. }) => state.vertical_scroll,
        _ => panic!("expected text modal"),
    };
    press(&mut app, KeyCode::Enter, area);
    press(&mut app, KeyCode::Char('j'), area);
    assert_eq!(scroll(&app), 1);
    press(&mut app, KeyCode::Char('k'), area);
    assert_eq!(scroll(&app), 0);
    press(&mut app, KeyCode::PageDown, area);
    let page = scroll(&app);
    assert!(page > 1);
    press(&mut app, KeyCode::PageUp, area);
    assert_eq!(scroll(&app), 0);
    ctrl(&mut app, 'j', area);
    assert_eq!(scroll(&app), page);
    ctrl(&mut app, 'k', area);
    assert_eq!(scroll(&app), 0);
    press(&mut app, KeyCode::Esc, area);

    press(&mut app, KeyCode::Char('?'), area);
    press(&mut app, KeyCode::PageDown, area);
    let help_page = help_scroll(&app);
    assert!(help_page > 1);
    press(&mut app, KeyCode::PageUp, area);
    ctrl(&mut app, 'j', area);
    assert_eq!(help_scroll(&app), help_page);
    ctrl(&mut app, 'k', area);
    assert_eq!(help_scroll(&app), 0);
}

#[test]
fn help_documents_the_upgradable_filter() {
    let help = help::help_lines(HelpScreen::Overview).join("\n");
    assert!(help.contains("  v                 show only resources with upgrades"));
    assert!(help.contains(":upgradable"));
}

#[test]
fn overview_footer_keeps_help_and_the_floor_hints_at_every_width() {
    let groups = overview_footer_groups(false);
    for width in 8..=240 {
        let line = fit_hints(&groups, width);
        assert!(line.contains("?:help"), "{width}: {line:?}");
        if width >= 60 {
            assert!(line.width() <= width, "{width}: {line:?}");
        }
    }
    for width in [SLOT_REGION_MIN_TERMINAL_WIDTH, 100, 120] {
        let budget = usize::from(width - SLOT_REGION_WIDTH);
        let line = fit_hints(&groups, budget);
        for floor in LEFT_FLOOR_HINTS {
            assert!(line.contains(floor), "{width}: {floor} in {line:?}");
        }
    }
}

fn help_text(screen: HelpScreen) -> String {
    help::help_lines(screen).join("\n")
}

fn has_key(help: &str, key_text: &str) -> bool {
    help.lines()
        .any(|line| line.starts_with(&format!("  {key_text} ")))
}

#[test]
fn every_help_screen_keeps_the_same_seven_groups_and_no_screen_prefixes() {
    for screen in [
        HelpScreen::Trace,
        HelpScreen::Overview,
        HelpScreen::UpgradeView,
    ] {
        let lines = help::help_lines(screen);
        let headings: Vec<_> = lines
            .iter()
            .filter(|line| !line.is_empty() && !line.starts_with(' '))
            .collect();
        assert_eq!(
            headings,
            [
                &"Move and expand",
                &"Columns",
                &"Find and filter",
                &"View",
                &"Mark and change",
                &"Palette commands",
                &"Session"
            ],
            "{screen:?}"
        );
        let help = lines.join("\n");
        for prefix in ["overview:", "trace:", "Overview:", "Trace:"] {
            assert!(!help.contains(prefix), "{screen:?}: {prefix}");
        }
    }
}

#[test]
fn the_trace_help_lists_trace_keys_and_no_overview_only_keys() {
    let help = help_text(HelpScreen::Trace);
    for key in [
        "Ctrl+D", "Ctrl+X", "e", "p", "f", ":upgrade", "Space", "[", "]", ":xrd",
    ] {
        assert!(has_key(&help, key), "{key}");
    }
    for key in ["t", "v", "a", "u", ":ctx", ":upgradable"] {
        assert!(!has_key(&help, key), "{key}");
    }
    assert!(help.contains("collapse all below the root"));
    assert!(help.contains("then go back to it"));
    assert!(help.contains("problem details"));
}

#[test]
fn the_overview_help_lists_overview_keys_and_no_trace_only_keys() {
    let help = help_text(HelpScreen::Overview);
    for key in [
        "t",
        "v",
        "a",
        "u",
        ":ctx",
        ":upgradable",
        "[",
        "]",
        "p",
        "f",
        "Space",
    ] {
        assert!(has_key(&help, key), "{key}");
    }
    for key in ["Ctrl+D", "Ctrl+X", "e", ":upgrade"] {
        assert!(!has_key(&help, key), "{key}");
    }
    assert!(help.contains("less open (everything, nested, roots, kinds)"));
    assert!(help.contains("more open (kinds, roots, nested, everything)"));
    assert!(help.contains("open the trace of the highlighted XR"));
    assert!(!help.contains("go back to it"));
}

#[test]
fn the_upgrade_view_help_lists_only_the_upgrade_keys() {
    let help = help_text(HelpScreen::UpgradeView);
    for key in ["Space", "a", "u", "v", "Enter", "Esc", ":upgradable"] {
        assert!(has_key(&help, key), "{key}");
    }
    for key in ["Ctrl+D", "Ctrl+X", "e", "p", "f", "t", ":upgrade", ":ctx"] {
        assert!(!has_key(&help, key), "{key}");
    }
    assert!(help.contains("review upgrades for the marked or highlighted rows"));
    assert!(help.contains("then leave the upgrade view"));
}

#[test]
fn the_help_follows_the_active_screen() {
    let mut overview = overview_app();
    assert_eq!(overview.help_context(), HelpScreen::Overview);
    let mut trace = app();
    assert_eq!(trace.help_context(), HelpScreen::Trace);
    trace.upgrade_view = true;
    assert_eq!(trace.help_context(), HelpScreen::UpgradeView);
    trace.upgrade_view = false;

    let area = Rect::new(0, 0, 100, 90);
    let drawn = |app: &mut App| {
        open_help(app, area);
        let rendered = render_to_string(app, 100, 90);
        press(app, KeyCode::Esc, area);
        rendered
    };
    let overview_help = drawn(&mut overview);
    assert!(overview_help.contains("kube context"));
    assert!(!overview_help.contains("kubectl edit"));
    let trace_help = drawn(&mut trace);
    assert!(trace_help.contains("kubectl edit"));
    assert!(!trace_help.contains("kube context"));
    trace.upgrade_view = true;
    assert!(!drawn(&mut trace).contains("kubectl edit"));
}

#[test]
fn every_screen_help_lists_the_health_cycle_key() {
    for screen in [
        HelpScreen::Trace,
        HelpScreen::Overview,
        HelpScreen::UpgradeView,
    ] {
        assert!(has_key(&help_text(screen), "H"), "{screen:?}");
    }
}

fn open_view(app: &mut App, kind: fn(Identity) -> ActionKind) {
    app.finish_action(
        &kind(root_identity()),
        None,
        Ok(Some("key: value\n".repeat(200))),
    );
    assert!(app.modal.is_some());
}

#[test]
fn question_mark_opens_help_over_the_text_views_and_esc_returns_to_them() {
    let area = Rect::new(0, 0, 100, 24);
    for (kind, title) in [
        (ActionKind::Yaml as fn(Identity) -> ActionKind, "YAML"),
        (ActionKind::Events, "Events"),
        (ActionKind::Describe, "Describe"),
    ] {
        let mut app = app();
        open_view(&mut app, kind);
        press(&mut app, KeyCode::Char('j'), area);
        press(&mut app, KeyCode::Char('j'), area);
        let before = match &app.modal {
            Some(Modal::Text { state, .. }) => state.vertical_scroll,
            _ => panic!("expected a text view"),
        };
        assert_eq!(before, 2);

        open_help(&mut app, area);
        let rendered = render_to_string(&app, 100, 24);
        assert!(rendered.contains("Summary"), "{title}: {rendered}");
        assert!(
            rendered.contains("Resource    Root/root"),
            "{title}: {rendered}"
        );
        assert!(rendered.contains(" Help "), "{title}: {rendered}");
        assert!(rendered.contains("Mouse drag"), "{title}: {rendered}");
        assert!(!rendered.contains("key: value"), "{title}: {rendered}");
        assert!(!rendered.contains("kubectl edit"), "{title}: {rendered}");

        press(&mut app, KeyCode::Char('j'), area);
        assert_eq!(help_scroll(&app), 1);
        assert!(matches!(
            &app.modal,
            Some(Modal::Text { state, .. }) if state.vertical_scroll == before
        ));
        press(&mut app, KeyCode::Esc, area);
        assert!(app.help.is_none());
        let rendered = render_to_string(&app, 100, 24);
        assert!(rendered.contains("key: value"), "{title}: {rendered}");
        assert!(rendered.contains("?:help"), "{title}: {rendered}");
        assert!(matches!(
            &app.modal,
            Some(Modal::Text { state, .. }) if state.vertical_scroll == before
        ));

        open_help(&mut app, area);
        press(&mut app, KeyCode::Char('?'), area);
        assert!(app.help.is_none() && app.modal.is_some());
    }
}

#[test]
fn help_without_a_summary_box_covers_the_whole_text_view() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 24);
    app.modal = Some(Modal::text(
        "Skipped kinds",
        "none\n",
        ContentKind::Describe,
    ));
    open_help(&mut app, area);
    assert_eq!(app.help_area(area), area);
    let rendered = render_to_string(&app, 100, 24);
    assert!(rendered.lines().next().unwrap().contains("Help"));
}

#[test]
fn question_mark_is_text_while_searching_and_does_nothing_in_pop_ups() {
    let area = Rect::new(0, 0, 100, 24);
    let mut app = app();
    open_view(&mut app, ActionKind::Yaml);
    press(&mut app, KeyCode::Char('/'), area);
    press(&mut app, KeyCode::Char('?'), area);
    assert!(app.help.is_none());
    assert!(matches!(
        &app.modal,
        Some(Modal::Text { state, .. }) if state.search_input.as_deref() == Some("?")
    ));

    let mut popup = app_with_error_popup();
    press(&mut popup, KeyCode::Char('?'), area);
    assert!(popup.help.is_none());
    let mut picker = self::app();
    picker.modal = Some(Modal::HealthPicker { selected: 0 });
    press(&mut picker, KeyCode::Char('?'), area);
    assert!(picker.help.is_none());
}

fn app_with_error_popup() -> App {
    let mut app = app();
    app.show_error("Failed".into(), "boom");
    app
}

#[test]
fn question_mark_opens_help_on_the_not_found_screen_too() {
    let mut app = app();
    app.apply_resource_not_found();
    let area = Rect::new(0, 0, 100, 24);
    open_help(&mut app, area);
    let rendered = render_to_string(&app, 100, 24);
    assert!(rendered.contains(" Help "), "{rendered}");
    press(&mut app, KeyCode::Char('?'), area);
    assert!(app.help.is_none());
    assert!(render_to_string(&app, 100, 24).contains("Resource not found"));
}

#[test]
fn help_text_is_indented_one_column_from_the_border() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 24);
    open_help(&mut app, area);
    let rendered = render_to_string(&app, 100, 24);
    assert!(rendered.contains("│ Move and expand"), "{rendered}");
    assert!(rendered.contains("│   j/k, Up/Down"), "{rendered}");
    let (x, _) = find_cell(&app, "Move and expand");
    assert_eq!(x, 2);
}

#[test]
fn every_help_line_aligns_descriptions_at_the_description_column() {
    for screen in [
        HelpScreen::Trace,
        HelpScreen::Overview,
        HelpScreen::UpgradeView,
        HelpScreen::Viewer,
        HelpScreen::Inspector,
    ] {
        for line in help::help_text(screen).lines() {
            if !line.starts_with("  ") {
                continue;
            }
            let (binding, description) = line.split_at(help::DESCRIPTION_COLUMN);
            assert!(
                binding.ends_with(' ') && !description.starts_with(' '),
                "{screen:?}: {line:?}"
            );
        }
    }
}
