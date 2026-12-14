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
    assert_eq!(app.mode, InputMode::Help);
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
    assert_eq!(app.mode, InputMode::Help);
}

#[test]
fn help_modal_scrolls_to_actions_on_a_standard_terminal() {
    let mut app = app();
    app.mode = InputMode::Help;
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend).unwrap();

    terminal.draw(|frame| render(frame, &app)).unwrap();

    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("Move and expand"));
    assert!(!rendered.contains("Session"));
    assert!(rendered.contains("j/k:scroll"));

    press(&mut app, KeyCode::End, Rect::new(0, 0, 80, 24));
    terminal.draw(|frame| render(frame, &app)).unwrap();

    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("Session"));
    assert!(rendered.contains("refresh now"));
    assert!(rendered.contains("show help"));
    assert!(!rendered.contains("Move and expand"));
    assert!(!rendered.contains("Move and expand"));
    assert!(rendered.contains("Esc/q/?:close"));

    press(&mut app, KeyCode::PageUp, Rect::new(0, 0, 80, 24));
    terminal.draw(|frame| render(frame, &app)).unwrap();

    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("Mark and change"));
    assert!(rendered.contains("mark / unmark resource for bulk actions"));
    assert!(rendered.contains("select finalizers to remove"));
}

#[test]
fn help_modal_styles_headings_keys_and_descriptions() {
    let mut app = app();
    app.mode = InputMode::Help;
    let backend = TestBackend::new(80, 24);
    let mut terminal = Terminal::new(backend).unwrap();

    terminal.draw(|frame| render(frame, &app)).unwrap();

    let buffer = terminal.backend().buffer();
    assert_eq!(buffer.cell((7, 4)).unwrap().fg, app.theme.palette.teal());
    assert_eq!(buffer.cell((7, 5)).unwrap().fg, app.theme.palette.yellow());
    assert_eq!(
        buffer.cell((25, 5)).unwrap().fg,
        app.theme.palette.overlay1()
    );
}

#[test]
fn help_navigation_keys_scroll_without_closing() {
    let mut app = app();
    app.mode = InputMode::Help;
    let area = Rect::new(0, 0, 80, 24);

    press(&mut app, KeyCode::Down, area);
    assert_eq!(app.mode, InputMode::Help);
    assert_eq!(app.help_scroll, 1);

    press(&mut app, KeyCode::Esc, area);
    assert_eq!(app.mode, InputMode::Normal);
}

#[test]
fn help_mouse_wheel_scrolls_and_clamps_without_a_snapshot() {
    let mut app = app();
    app.snapshot = None;
    app.mode = InputMode::Help;
    assert!(app.captures_mouse());
    let area = Rect::new(0, 0, 100, 24);
    let help_area = centered(area, 72, 20);
    let event = mouse_at(MouseEventKind::ScrollDown, help_area.x + 1, help_area.y + 1);
    app.handle_mouse(
        MouseEvent {
            column: 0,
            row: 0,
            ..event
        },
        area,
    );
    assert_eq!(app.help_scroll, 0);
    app.handle_mouse(event, area);
    assert_eq!(app.help_scroll, 3);
    app.handle_mouse(
        MouseEvent {
            modifiers: KeyModifiers::SHIFT,
            ..event
        },
        area,
    );
    assert_eq!(app.help_scroll, 3);
    for _ in 0..30 {
        app.handle_mouse(event, area);
    }
    assert_eq!(
        app.help_scroll,
        help_max_scroll(help_area, HelpScreen::Trace)
    );
    for _ in 0..30 {
        app.handle_mouse(
            MouseEvent {
                kind: MouseEventKind::ScrollUp,
                ..event
            },
            area,
        );
    }
    assert_eq!(app.help_scroll, 0);
    assert_eq!(app.mode, InputMode::Help);
}

fn help_frame(screen: Rect, area: Rect, scroll: u16) -> Vec<String> {
    help_frame_with(screen, area, scroll, false)
}

fn help_frame_with(screen: Rect, area: Rect, scroll: u16, ascii: bool) -> Vec<String> {
    let app = app();
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(
        screen.width,
        screen.height,
    ))
    .unwrap();
    terminal
        .draw(|frame| render_help(frame, area, scroll, HelpScreen::Trace, &app.theme, ascii))
        .unwrap();
    buffer_rows(terminal.backend().buffer())
}

fn help_inner(row: &str, area: Rect) -> String {
    row.chars()
        .skip(usize::from(area.x) + 1)
        .take(usize::from(area.width) - 2)
        .collect::<String>()
        .trim()
        .to_string()
}

#[test]
fn help_modal_pads_content_from_border_and_footer() {
    let screen = Rect::new(0, 0, 80, 24);
    let area = centered(screen, 72, 20);
    let rows = help_rows(HelpScreen::Trace, area.width - 2);
    let first = rows.first().unwrap().1.trim().to_string();
    let last = rows.last().unwrap().1.trim().to_string();
    let top_y = usize::from(area.y);
    let bottom_y = usize::from(area.y + area.height - 1);

    let frame = help_frame(screen, area, 0);
    assert!(help_inner(&frame[top_y + 1], area).is_empty());
    assert!(help_inner(&frame[top_y + 2], area).contains(&first));

    let frame = help_frame(screen, area, help_max_scroll(area, HelpScreen::Trace));
    assert!(help_inner(&frame[bottom_y - 1], area).contains("close"));
    assert!(help_inner(&frame[bottom_y - 2], area).is_empty());
    assert!(help_inner(&frame[bottom_y - 3], area).contains(&last));
}

fn help_scrollbar_column(frame: &[String], area: Rect) -> Vec<char> {
    column_symbols(
        frame,
        area.x + area.width - 1,
        area.y + 2,
        help_body_height(area),
    )
}

#[test]
fn help_modal_shows_scrollbar_only_when_content_overflows() {
    let screen = Rect::new(0, 0, 80, 24);
    let area = centered(screen, 72, 20);
    let title_y = usize::from(area.y);
    let max = help_max_scroll(area, HelpScreen::Trace);
    assert!(max > 2);

    let top = help_frame(screen, area, 0);
    let mid = help_frame(screen, area, max / 2);
    let end = help_frame(screen, area, max);
    for frame in [&top, &mid, &end] {
        assert!(frame[title_y].contains(" Help "));
        assert!(!frame[title_y].contains('/'));
    }
    assert!(top[usize::from(area.y + area.height - 2)].contains("j/k:scroll"));

    let track_len = usize::from(help_body_height(area));
    let top_col = help_scrollbar_column(&top, area);
    let mid_col = help_scrollbar_column(&mid, area);
    let end_col = help_scrollbar_column(&end, area);
    let top_thumb = thumb_rows(&top_col, '┃');
    let mid_thumb = thumb_rows(&mid_col, '┃');
    let end_thumb = thumb_rows(&end_col, '┃');
    assert!(!top_thumb.is_empty());
    assert_eq!(top_thumb[0], 0);
    assert_eq!(*end_thumb.last().unwrap(), track_len - 1);
    assert!(mid_thumb[0] > top_thumb[0]);
    assert!(mid_thumb[0] < end_thumb[0]);
    assert_eq!(top_thumb.len(), end_thumb.len());
    for (col, thumb) in [
        (&top_col, &top_thumb),
        (&mid_col, &mid_thumb),
        (&end_col, &end_thumb),
    ] {
        for (row, symbol) in col.iter().enumerate() {
            if !thumb.contains(&row) {
                assert_eq!(*symbol, '│');
            }
        }
    }

    let corner_x = usize::from(area.x + area.width - 1);
    let edge = |frame: &[String], y: u16| frame[usize::from(y)].chars().nth(corner_x).unwrap();
    assert_eq!(edge(&top, area.y), '╮');
    assert_eq!(edge(&end, area.y + area.height - 1), '╯');
    for frame in [&top, &mid, &end] {
        assert_eq!(edge(frame, area.y + 1), '│');
        assert_eq!(edge(frame, area.y + area.height - 3), '│');
        assert_eq!(edge(frame, area.y + area.height - 2), '│');
    }

    let tall_screen = Rect::new(0, 0, 80, 100);
    let tall = Rect::new(4, 0, 72, 100);
    let frame = help_frame(tall_screen, tall, 0);
    assert!(frame[0].contains("Help"));
    assert!(!frame[0].contains('/'));
    assert!(frame.iter().all(|row| !row.contains('┃')));
    assert!(!frame[98].contains("j/k:scroll"));
    assert!(frame[98].contains("close"));
}

#[test]
fn help_modal_scrollbar_uses_ascii_glyphs() {
    let screen = Rect::new(0, 0, 80, 24);
    let area = centered(screen, 72, 20);
    let top = help_frame_with(screen, area, 0, true);
    let end = help_frame_with(screen, area, help_max_scroll(area, HelpScreen::Trace), true);
    let top_col = help_scrollbar_column(&top, area);
    let end_col = help_scrollbar_column(&end, area);
    let top_thumb = thumb_rows(&top_col, '#');
    let end_thumb = thumb_rows(&end_col, '#');
    assert_eq!(top_thumb[0], 0);
    assert_eq!(*end_thumb.last().unwrap(), top_col.len() - 1);
    for (col, thumb) in [(&top_col, &top_thumb), (&end_col, &end_thumb)] {
        for (row, symbol) in col.iter().enumerate() {
            if !thumb.contains(&row) {
                assert_eq!(*symbol, '│');
            }
        }
    }
    assert!(top.iter().all(|row| !row.contains(['▪', '·', '┃'])));
}

#[test]
fn help_modal_drops_padding_on_tiny_terminals() {
    let screen = Rect::new(0, 0, 80, 5);
    let area = Rect::new(4, 0, 72, 5);
    assert_eq!(help_body_height(area), 2);
    let frame = help_frame(screen, area, 0);
    assert!(!help_inner(&frame[1], area).is_empty());
    let frame = help_frame(screen, area, help_max_scroll(area, HelpScreen::Trace));
    let last = help_rows(HelpScreen::Trace, area.width - 2)
        .last()
        .unwrap()
        .1
        .trim()
        .to_string();
    assert!(help_inner(&frame[2], area).contains(&last));
}

#[test]
fn coalesced_wheels_match_individual_wheels_in_tree_help_and_yaml() {
    let area = Rect::new(0, 0, 50, 16);
    for view in 0..3 {
        let mut individual = app();
        let mut batched = app();
        for app in [&mut individual, &mut batched] {
            if view == 1 {
                app.mode = InputMode::Help;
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
            assert_eq!(individual.help_scroll, batched.help_scroll);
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
    let help_page = app.help_scroll;
    assert!(help_page > 1);
    press(&mut app, KeyCode::PageUp, area);
    ctrl(&mut app, 'j', area);
    assert_eq!(app.help_scroll, help_page);
    ctrl(&mut app, 'k', area);
    assert_eq!(app.help_scroll, 0);
}

#[test]
fn help_descriptions_wrap_instead_of_being_cut_off() {
    let rows = help_rows(HelpScreen::Trace, 40);
    assert!(rows.len() > help::help_lines(HelpScreen::Trace).len());
    for (binding, text, _) in &rows {
        if binding.is_some() {
            assert!(text.chars().count() <= 20, "{text:?}");
        }
    }
    let joined = rows
        .iter()
        .filter(|(binding, _, _)| binding.is_some())
        .map(|(_, text, _)| text.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(joined.contains("also Ctrl+K / Ctrl+J)"));
}

#[test]
fn help_footer_is_indented_one_space() {
    let screen = Rect::new(0, 0, 80, 24);
    let area = centered(screen, 72, 20);
    let frame = help_frame(screen, area, 0);
    let footer: String = frame[usize::from(area.y + area.height - 2)]
        .chars()
        .skip(usize::from(area.x))
        .collect();
    assert!(footer.starts_with("│ j/k:scroll"), "{footer:?}");
}

#[test]
fn help_descriptions_leave_a_blank_cell_before_the_right_border() {
    for (binding, text, _) in help_rows(HelpScreen::Trace, 70) {
        if binding.is_some() {
            assert!(20 + text.chars().count() < 70, "{text:?}");
        }
    }
    let screen = Rect::new(0, 0, 80, 80);
    let area = centered(screen, 72, 78);
    let frame = help_frame(screen, area, 0);
    let upgrade = frame
        .iter()
        .find(|line| line.contains(":upgrade"))
        .expect("upgrade row");
    let right: String = upgrade
        .chars()
        .skip(usize::from(area.x + area.width - 2))
        .take(2)
        .collect();
    assert_eq!(right, " │", "{upgrade:?}");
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
fn the_help_overlay_follows_the_active_screen() {
    let mut overview = overview_app();
    assert_eq!(overview.help_screen(), HelpScreen::Overview);
    let mut trace = app();
    assert_eq!(trace.help_screen(), HelpScreen::Trace);
    trace.upgrade_view = true;
    assert_eq!(trace.help_screen(), HelpScreen::UpgradeView);
    let screen = Rect::new(0, 0, 100, 90);
    let area = centered(screen, 72, 80);
    let draw = |screen_kind: HelpScreen| {
        let mut terminal = Terminal::new(TestBackend::new(100, 90)).unwrap();
        let theme = overview.theme.clone();
        terminal
            .draw(|frame| render_help(frame, area, 0, screen_kind, &theme, false))
            .unwrap();
        terminal.backend().to_string()
    };
    assert!(draw(HelpScreen::Overview).contains("kube context"));
    assert!(!draw(HelpScreen::Trace).contains("kube context"));
    assert!(draw(HelpScreen::Trace).contains("kubectl edit"));
    assert!(!draw(HelpScreen::UpgradeView).contains("kubectl edit"));
    overview.mode = InputMode::Help;
    overview.help_scroll = help_max_scroll(
        centered(Rect::new(0, 0, 100, 40), 72, 20),
        HelpScreen::Overview,
    );
    assert!(render_to_string(&overview, 100, 40).contains("kube context"));
}

#[test]
fn help_scroll_limits_differ_by_screen_but_always_fit_their_content() {
    let area = centered(Rect::new(0, 0, 80, 24), 72, 20);
    for screen in [
        HelpScreen::Trace,
        HelpScreen::Overview,
        HelpScreen::UpgradeView,
    ] {
        let rows = help_rows(screen, area.width - 2).len() as u16;
        assert_eq!(
            help_max_scroll(area, screen),
            rows.saturating_sub(help_body_height(area)),
            "{screen:?}"
        );
    }
    assert!(
        help_row_count(area, HelpScreen::UpgradeView) < help_row_count(area, HelpScreen::Trace)
    );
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
