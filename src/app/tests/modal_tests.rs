use super::*;

#[test]
fn mutation_failure_opens_persistent_error_modal() {
    let mut app = app();
    let identity = app.selected_node().unwrap().identity.clone();
    app.active_mutations.insert(identity.clone());

    let succeeded = app.finish_action(
        &ActionKind::Delete(DeletePropagation::Foreground),
        Some(identity.clone()),
        Err("API request failed: admission webhook denied the request".into()),
    );

    assert!(!succeeded);
    assert!(!app.active_mutations.contains(&identity));
    assert_eq!(app.status, "Delete (Foreground) failed");
    let Some(Modal::Text {
        title,
        content,
        kind,
        state,
        ..
    }) = &app.modal
    else {
        panic!("expected persistent mutation error modal");
    };
    assert_eq!(title, "Delete (Foreground) failed");
    assert!(content.contains(&format!("Resource: {identity}")));
    assert!(content.contains("admission webhook denied the request"));
    assert_eq!(*kind, ContentKind::Error);
    assert!(state.wrapped);

    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}}}"#,
        )
        .unwrap(),
    );
    assert!(matches!(
        app.modal,
        Some(Modal::Text {
            kind: ContentKind::Error,
            ..
        })
    ));

    app.apply_resource_not_found();
    assert!(matches!(
        app.modal,
        Some(Modal::Text {
            kind: ContentKind::Error,
            ..
        })
    ));
    press(&mut app, KeyCode::Esc, Rect::new(0, 0, 80, 20));
    assert!(app.modal.is_none());
}

#[test]
fn inspection_failure_opens_error_modal() {
    let mut app = app();

    let succeeded = app.finish_action(
        &ActionKind::Events(root_identity()),
        None,
        Err("request was forbidden".into()),
    );

    assert!(!succeeded);
    assert_eq!(app.status, "Events: Root/root failed");
    let Some(Modal::Text {
        title,
        content,
        kind,
        ..
    }) = &app.modal
    else {
        panic!("expected error modal");
    };
    assert_eq!(title, "Events: Root/root failed");
    assert!(content.contains("request was forbidden"));
    assert_eq!(*kind, ContentKind::Error);
}

#[test]
fn resource_details_support_long_safe_text_scrolling_and_search() {
    let mut app = app();
    let message = format!(
        "{}\nneedle\u{1b}[31m\u{202e}",
        "long diagnostic\n".repeat(60)
    );
    let trace = serde_json::json!({"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}},"error":{"message":message}});
    app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap());
    let area = Rect::new(0, 0, 100, 20);
    let tree = rendered_tree(&app, resource_tree_area(area).unwrap()).unwrap();
    assert!(tree.lines[1].contains("Error"));
    assert!(!tree.lines[1].contains("diagnostic"));
    press(&mut app, KeyCode::Enter, area);
    press(&mut app, KeyCode::PageDown, area);
    assert!(
        matches!(&app.modal, Some(Modal::Text { content, state, .. }) if state.vertical_scroll > 0 && content.contains("needle\\x1b[31m\\u{202E}") && !content.contains('\u{1b}') && !content.contains('\u{202e}'))
    );
    press(&mut app, KeyCode::Char('/'), area);
    type_keys(&mut app, "needle", area);
    press(&mut app, KeyCode::Enter, area);
    assert!(
        matches!(&app.modal, Some(Modal::Text { state, .. }) if state.query == "needle" && state.vertical_scroll > 40)
    );
    let rendered = render_to_string(&app, 100, 20);
    assert!(rendered.contains("needle"));
}

#[test]
fn enter_opens_wrapped_problem_details_that_survive_refresh() {
    let mut app = app();
    let trace = serde_json::json!({
        "object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}},
        "children":[{"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"child"},"status":{"conditions":[{"type":"Ready","status":"False","reason":"Waiting","message":"a long diagnostic"}]}},"error":{"message":"cannot connect"}}]
    });
    app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap());
    let area = Rect::new(0, 0, 100, 20);
    app.find = "cannot connect".into();
    app.find_next(false);
    assert_eq!(app.selection.visible_index, 1);
    press(&mut app, KeyCode::Enter, area);
    let Some(Modal::Text {
        title,
        content,
        kind,
        state,
        ..
    }) = &app.modal
    else {
        panic!("expected resource problem details");
    };
    assert_eq!(title, "Child/child — details");
    assert!(content.contains("Error: cannot connect"));
    assert!(content.contains("Ready=False\nWaiting: a long diagnostic"));
    assert_eq!(*kind, ContentKind::Error);
    assert!(state.wrapped);
    let original = content.clone();
    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}}}"#,
        )
        .unwrap(),
    );
    assert!(matches!(&app.modal, Some(Modal::Text { content, .. }) if content == &original));
    press(&mut app, KeyCode::Esc, area);
    assert!(app.modal.is_none());
}

#[test]
fn reload_failure_modal_is_compact_error_styled_and_dismissible() {
    let directory = tempfile::tempdir().unwrap();
    let mut app = app();
    app.config_path = directory.path().join("missing.toml");
    app.mode = InputMode::Command;
    app.input = "reload".into();
    let area = Rect::new(0, 0, 100, 30);
    press(&mut app, KeyCode::Enter, area);

    assert_eq!(app.mode, InputMode::Normal);
    let popup = content_modal_area(area, ContentKind::SmallError);
    assert_eq!(popup, Rect::new(14, 9, 72, 12));
    let backend = TestBackend::new(area.width, area.height);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let buffer = terminal.backend().buffer();
    assert_eq!(
        buffer.cell((popup.x, popup.y)).unwrap().fg,
        app.theme.palette.red()
    );
    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("Configuration reload failed"));
    assert!(rendered.contains("configuration file does not exist"));
    assert!(rendered.contains("Esc/q:close"));

    app.apply_resource_not_found();
    assert!(matches!(
        app.modal,
        Some(Modal::Text {
            kind: ContentKind::SmallError,
            ..
        })
    ));
    press(&mut app, KeyCode::Esc, area);
    assert!(app.modal.is_none());
    app.reload_config();
    press(&mut app, KeyCode::Char('q'), area);
    assert!(app.modal.is_none());
    assert!(!app.quit);
}

#[test]
fn reload_error_modal_wraps_scrolls_and_fits_small_terminals() {
    let directory = tempfile::tempdir().unwrap();
    let mut app = app();
    app.config_path = directory.path().join("config.toml");
    std::fs::write(&app.config_path, "unknown_field = true\n".repeat(30)).unwrap();
    app.reload_config();
    let area = Rect::new(0, 0, 40, 10);
    assert_eq!(
        content_modal_area(area, ContentKind::SmallError),
        Rect::new(1, 1, 38, 8)
    );
    let Some(Modal::Text { content, state, .. }) = &app.modal else {
        panic!("expected error modal");
    };
    assert!(state.wrapped);
    assert!(!content.contains('\u{1b}'));
    press(&mut app, KeyCode::Down, area);
    assert!(matches!(
        app.modal,
        Some(Modal::Text { ref state, .. }) if state.vertical_scroll == 1
    ));
    render_to_string(&app, area.width, area.height);
}

#[test]
fn list_picker_wraps_lines_and_clamps_pages_at_the_boundaries() {
    let mut picker = ListPicker::with_cursor(99, 4);
    assert_eq!(picker.cursor(), 3);
    picker.handle_key(KeyCode::Down.into(), 2);
    assert_eq!(picker.cursor(), 0);
    picker.handle_key(KeyCode::Up.into(), 2);
    assert_eq!(picker.cursor(), 3);
    picker.handle_key(KeyCode::Home.into(), 2);
    picker.handle_key(KeyCode::PageDown.into(), 2);
    assert_eq!(picker.cursor(), 2);
    picker.handle_key(KeyCode::PageDown.into(), 2);
    assert_eq!(picker.cursor(), 3);
    picker.handle_key(KeyCode::PageUp.into(), 9);
    assert_eq!(picker.cursor(), 0);
    picker.handle_key(KeyCode::End.into(), 2);
    assert_eq!(picker.cursor(), 3);

    let mut single = ListPicker::with_cursor(0, 1);
    single.handle_key(KeyCode::Down.into(), 1);
    assert_eq!(single.cursor(), 0);
    single.handle_key(KeyCode::Up.into(), 1);
    assert_eq!(single.cursor(), 0);
}

#[test]
fn exclude_picker_scroll_follows_the_cursor_through_wraps() {
    let mut app = app();
    let kinds = (0..30)
        .map(|index| crate::model::ResourceKind {
            group: "example.io".into(),
            kind: format!("Kind{index:02}"),
        })
        .collect::<Vec<_>>();
    app.modal = Some(Modal::ExcludePicker {
        kinds,
        excluded: HashSet::new(),
        cursor: 0,
        scroll: 0,
    });
    let area = Rect::new(0, 0, 100, 24);
    let viewport = usize::from(exclude_picker_area(area, 30).height.saturating_sub(3));
    let state = |app: &App| match &app.modal {
        Some(Modal::ExcludePicker { cursor, scroll, .. }) => (*cursor, *scroll),
        _ => panic!("expected exclusion picker"),
    };

    for step in 1..viewport {
        press(&mut app, KeyCode::Down, area);
        assert_eq!(state(&app), (step, 0));
    }
    press(&mut app, KeyCode::Down, area);
    assert_eq!(state(&app), (viewport, 1));
    press(&mut app, KeyCode::End, area);
    assert_eq!(state(&app), (29, 30 - viewport));
    press(&mut app, KeyCode::Down, area);
    assert_eq!(state(&app), (0, 0));
    press(&mut app, KeyCode::Up, area);
    assert_eq!(state(&app), (29, 30 - viewport));
    press(&mut app, KeyCode::Home, area);
    assert_eq!(state(&app), (0, 0));
    press(&mut app, KeyCode::PageDown, area);
    press(&mut app, KeyCode::Up, area);
    let (cursor, scroll) = state(&app);
    assert!(cursor >= scroll && cursor < scroll + viewport);
}

#[test]
fn modal_find_highlights_while_typing() {
    let mut state = TextModalState::new();
    state.query = "old".into();
    assert_eq!(state.highlight_query(), "old");
    state.search_input = Some(" new ".into());
    assert_eq!(state.highlight_query(), "new");
}

fn yaml_modal(app: &mut App, content: String) {
    app.modal = Some(Modal::text("demo — YAML", content, ContentKind::Yaml));
}

fn numbered_matches() -> String {
    (0..60)
        .map(|line| {
            if line % 25 == 0 {
                format!("alpha {line}")
            } else {
                format!("other {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn modal_search_shows_prompt_term_and_current_match_count() {
    let mut app = app();
    let area = Rect::new(0, 0, 120, 20);
    yaml_modal(&mut app, numbered_matches());
    let draw = |app: &App| render_to_string(app, 120, 20);

    press(&mut app, KeyCode::Char('/'), area);
    type_keys(&mut app, "alpha", area);
    let typing = draw(&app);
    assert!(typing.contains("search /alpha█"));
    assert!(typing.contains("· /alpha [1/3]"));

    press(&mut app, KeyCode::Enter, area);
    assert!(draw(&app).contains("· /alpha [1/3]"));
    type_keys(&mut app, "n", area);
    assert!(draw(&app).contains("· /alpha [2/3]"));
    type_keys(&mut app, "N", area);
    assert!(draw(&app).contains("· /alpha [1/3]"));
    assert!(!draw(&app).contains("search /"));
    assert!(draw(&app).contains("/:search  n:next match  N:previous match"));
}

#[test]
fn modal_c_copies_the_whole_document() {
    let mut app = app();
    let area = Rect::new(0, 0, 120, 20);
    let text = numbered_matches();
    yaml_modal(&mut app, text.clone());
    let action = press(&mut app, KeyCode::Char('c'), area);
    assert!(matches!(action, UiAction::CopyWithToast(copied) if copied == text));
    assert!(app.modal.is_some());

    press(&mut app, KeyCode::Char('/'), area);
    let action = press(&mut app, KeyCode::Char('c'), area);
    assert!(matches!(action, UiAction::None));
    assert!(
        matches!(&app.modal, Some(Modal::Text { state, .. }) if state.search_input.as_deref() == Some("c"))
    );
}

#[test]
fn text_selection_is_visible_on_selected_row() {
    let mut app = app();
    let tree_area = resource_tree_area(Rect::new(0, 0, 100, 16)).unwrap();
    let rendered = rendered_tree(&app, tree_area).unwrap();
    let root_start = rendered.lines[0].len() + 1;
    app.tree_selection = Some(TreeSelection {
        text: TextSelection {
            anchor: SelectionPoint {
                start: root_start,
                end: root_start + 1,
            },
            focus: SelectionPoint {
                start: root_start + 3,
                end: root_start + 4,
            },
            dragged: true,
        },
        content: rendered.content,
        area: tree_area,
        selecting: false,
    });

    let backend = TestBackend::new(100, 16);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let buffer = terminal.backend().buffer();

    assert_eq!(
        buffer.cell((1, 3)).unwrap().bg,
        app.theme.palette.surface2()
    );
    assert_eq!(
        buffer.cell((5, 3)).unwrap().bg,
        app.theme.palette.lavender()
    );
}

#[test]
fn finalizer_confirmation_matches_destructive_modal_style() {
    let modal = Modal::Finalizers {
        targets: vec![FinalizerTarget {
            target: Target {
                identity: Identity {
                    group: "demo.xpdelve.io".into(),
                    version: "v1alpha1".into(),
                    kind: "DemoNetwork".into(),
                    namespace: Some("xpdelve-demo".into()),
                    name: "xpdelve-demo-network".into(),
                },
                expected_uid: Some("must-not-be-rendered".into()),
            },
            finalizers: vec![
                "demo.xpdelve.io/hold-for-recording".into(),
                "kubernetes.io/foregroundDeletion".into(),
            ],
        }],
        names: vec![
            ("demo.xpdelve.io/hold-for-recording".into(), 1),
            ("kubernetes.io/foregroundDeletion".into(), 1),
        ],
        selected: HashSet::from([0]),
        cursor: 1,
    };
    let backend = TestBackend::new(120, 20);
    let mut terminal = Terminal::new(backend).unwrap();
    let area = centered(Rect::new(0, 0, 120, 20), 100, 12);
    let theme = app().theme;
    terminal
        .draw(|frame| render_modal(frame, area, &modal, &theme, false))
        .unwrap();
    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("Remove finalizers"), "{rendered}");
    assert!(
        rendered.contains("DemoNetwork/xpdelve-demo-network"),
        "{rendered}"
    );
    assert!(
        rendered.contains("demo.xpdelve.io · namespace/xpdelve-demo"),
        "{rendered}"
    );
    assert!(
        rendered.contains("● demo.xpdelve.io/hold-for-recording"),
        "{rendered}"
    );
    assert!(
        rendered.contains("› ○ kubernetes.io/foregroundDeletion"),
        "{rendered}"
    );
    assert!(rendered.contains("Space:Toggle"), "{rendered}");
    assert!(rendered.contains("Enter:Review"), "{rendered}");
    assert!(!rendered.contains("must-not-be-rendered"));
    assert_destructive_modal_style(terminal.backend().buffer(), &theme);
}

#[test]
fn yaml_modal_wraps_long_lines() {
    let modal = Modal::text(
        "YAML: Widget/example",
        "value: abcdefghijklmnopqrstuvwxyz",
        ContentKind::Yaml,
    );
    let backend = TestBackend::new(20, 8);
    let mut terminal = Terminal::new(backend).unwrap();
    let theme = app().theme;

    terminal
        .draw(|frame| render_modal(frame, frame.area(), &modal, &theme, false))
        .unwrap();

    let rendered = terminal.backend().to_string();
    let rows: Vec<&str> = rendered.lines().collect();
    assert_eq!(rows[1], r#""│value:            │""#);
    assert_eq!(rows[2], r#""│abcdefghijklmnopqr│""#);
    assert_eq!(rows[3], r#""│stuvwxyz          │""#);
}

#[test]
fn mutation_error_modal_wraps_long_lines_and_uses_danger_border() {
    let modal = Modal::error(
        "Delete (Foreground) failed",
        "Resource: Widget/example\n\nadmission webhook rejected abcdefghijklmnopqrstuvwxyz",
    );
    let backend = TestBackend::new(24, 16);
    let mut terminal = Terminal::new(backend).unwrap();
    let theme = app().theme;

    terminal
        .draw(|frame| {
            let area = content_modal_area(frame.area(), ContentKind::Error);
            render_modal(frame, area, &modal, &theme, false);
        })
        .unwrap();

    let buffer = terminal.backend().buffer();
    let area = content_modal_area(Rect::new(0, 0, 24, 16), ContentKind::Error);
    assert_eq!(
        buffer.cell((area.x, area.y)).unwrap().fg,
        theme.palette.red()
    );
    assert!(terminal.backend().to_string().contains("uvwxyz"));
}

#[test]
fn yaml_modal_toggles_wrapping_and_scrolls_horizontally() {
    let mut app = app();
    app.modal = Some(Modal::text(
        "YAML: Widget/example",
        "value: abcdefghijklmnopqrstuvwxyz",
        ContentKind::Yaml,
    ));

    let area = Rect::new(0, 0, 20, 8);
    let steps = [
        (KeyCode::Right, true, 0),
        (KeyCode::Char('w'), false, 0),
        (KeyCode::Right, false, 4),
        (KeyCode::Right, false, 8),
        (KeyCode::Left, false, 4),
        (KeyCode::Char('l'), false, 8),
        (KeyCode::Char('l'), false, 12),
        (KeyCode::Char('h'), false, 8),
    ];
    for (key, wrapped, horizontal_scroll) in steps {
        press(&mut app, key, area);
        let Some(Modal::Text { state, .. }) = &app.modal else {
            panic!("expected text modal");
        };
        assert_eq!(
            (state.wrapped, state.horizontal_scroll),
            (wrapped, horizontal_scroll),
            "after {key:?}"
        );
    }
}

fn long_text(kind: ContentKind) -> Modal {
    let body = (0..80)
        .map(|index| format!("key{index}: value"))
        .collect::<Vec<_>>()
        .join("\n");
    Modal::text("Title", body, kind)
}

#[test]
fn text_views_draw_a_scrollbar_thumb_on_the_right_border_only_when_overflowing() {
    let screen = Rect::new(0, 0, 80, 24);
    let app = app();
    for kind in [
        ContentKind::Yaml,
        ContentKind::Describe,
        ContentKind::Events,
        ContentKind::Error,
        ContentKind::SmallError,
    ] {
        let area = content_modal_area(screen, kind);
        let layout = ContentLayout::new(area, kind, 0);
        let x = area.x + area.width - 1;
        let mut modal = long_text(kind);
        let max = text_max_scroll(&modal, layout.body);
        assert!(max > 2, "{kind:?}");
        for (ascii, thumb) in [(false, '┃'), (true, '#')] {
            let columns = [0, max / 2, max].map(|scroll| {
                set_text_scroll(&mut modal, scroll);
                let rows = modal_rows(&app, &modal, screen, area, ascii);
                for y in [area.y, area.y + area.height - 1, layout.footer.y] {
                    let symbol = rows[usize::from(y)].chars().nth(usize::from(x)).unwrap();
                    assert_ne!(symbol, thumb, "{kind:?} corner/footer row {y}");
                }
                column_symbols(&rows, x, layout.body.y, layout.body.height)
            });
            assert_thumb_progression(&columns[0], &columns[1], &columns[2], thumb);
        }

        let short = Modal::text("Title", "a: b", kind);
        let rows = modal_rows(&app, &short, screen, area, false);
        assert!(rows.iter().all(|row| !row.contains('┃')), "{kind:?}");
    }
}

#[test]
fn text_view_scrollbar_follows_wrapped_row_counts() {
    let screen = Rect::new(0, 0, 80, 24);
    let mut app = app();
    let body = (0..40)
        .map(|index| format!("key{index}: value"))
        .chain((0..20).map(|index| format!("long{index}: {}", "x".repeat(200))))
        .collect::<Vec<_>>()
        .join("\n");
    app.modal = Some(Modal::text("Title", body, ContentKind::Yaml));
    let layout = ContentLayout::new(screen, ContentKind::Yaml, 0);
    let x = screen.width - 1;
    let thumb_len = |app: &App| {
        let modal = app.modal.as_ref().unwrap();
        let rows = modal_rows(app, modal, screen, screen, false);
        let column = column_symbols(&rows, x, layout.body.y, layout.body.height);
        let thumb = thumb_rows(&column, '┃');
        assert_eq!(thumb[0], 0);
        thumb.len()
    };
    let wrapped = thumb_len(&app);
    press(&mut app, KeyCode::Char('w'), screen);
    let Some(Modal::Text { state, .. }) = &app.modal else {
        panic!("expected text modal");
    };
    assert!(!state.wrapped);
    let unwrapped = thumb_len(&app);
    assert!(unwrapped > wrapped, "{unwrapped} vs {wrapped}");
}

#[test]
fn context_menu_status_opens_the_status_modal() {
    let mut app = app();
    let area = Rect::new(0, 0, 80, 12);
    open_context_menu(&mut app, false);
    assert!(click_context_item(&mut app, area, 1).is_none());
    let Some(Modal::Text { title, content, .. }) = &app.modal else {
        panic!("expected status modal");
    };
    assert_eq!(title, "Root/root — status");
    assert_eq!(content, "No status reported.\n");
}

#[test]
fn clipboard_toast_is_rendered_as_a_popup() {
    let backend = TestBackend::new(40, 10);
    let mut terminal = Terminal::new(backend).unwrap();
    let theme = app().theme;
    let toast = Toast {
        message: "● Copied to clipboard".into(),
        expires_at: Instant::now() + TOAST_DURATION,
    };

    terminal
        .draw(|frame| render_toast(frame, frame.area(), &toast, &theme))
        .unwrap();

    assert!(
        terminal
            .backend()
            .to_string()
            .contains("Copied to clipboard")
    );
}

#[test]
fn selecting_every_wrapped_row_copies_the_original_text_without_added_newlines() {
    let content = "value: abcdefghijklmnopqrstuvwxyz\nnext: yes";
    let body = Rect::new(0, 0, 10, 10);
    let rows = visual_rows(content, body.width, true);
    assert!(rows.len() > content.lines().count());
    let last_row = rows.len() - 1;
    let last_column = rows[last_row]
        .graphemes
        .iter()
        .map(|grapheme| usize::from(grapheme.width.max(1)))
        .sum::<usize>()
        - 1;
    let wrapped = Viewport {
        vertical: 0,
        horizontal: 0,
        wrapped: true,
    };
    let text = content::TextContent::from(content);
    let first = text
        .selection_point_at(body, (0, 0), wrapped, false)
        .unwrap();
    let last = text
        .selection_point_at(body, (last_column as u16, last_row as u16), wrapped, false)
        .unwrap();
    let selection = TextSelection {
        anchor: first,
        focus: last,
        dragged: true,
    };

    assert_eq!(&content[selection.range()], content);
}

#[test]
fn modal_find_moves_between_matching_lines() {
    let content = content::TextContent::from("one\nmatch\nthree\nmatch");
    let mut scroll = 0;
    let forward = (false, false);
    move_modal_match(&content, "MATCH", &mut scroll, forward, 80, false);
    assert_eq!(scroll, 1);
    move_modal_match(&content, "MATCH", &mut scroll, forward, 80, false);
    assert_eq!(scroll, 3);
    move_modal_match(&content, "MATCH", &mut scroll, forward, 80, false);
    assert_eq!(scroll, 1);
}

fn wide_grapheme_find_source() -> String {
    [
        "界".repeat(7),
        "plain needle".into(),
        "界界 needle 界界界界 needle".into(),
        "x".into(),
        "needle".into(),
    ]
    .join("\n")
}

#[test]
fn modal_find_rows_match_hand_computed_rows_for_wide_graphemes() {
    let content = content::TextContent::from(wide_grapheme_find_source());
    for (width, wrapped, expected) in [
        (80, true, [1, 2, 4]),
        (80, false, [1, 2, 4]),
        (5, false, [1, 2, 4]),
        (5, true, [3, 6, 14]),
    ] {
        let rows = content.match_rows("NEEDLE", width, wrapped).unwrap();
        assert_eq!(&*rows, &expected, "width={width} wrapped={wrapped}");
    }
}

#[test]
fn modal_find_rows_follow_layout_for_wide_graphemes() {
    let source = wide_grapheme_find_source();
    let content = content::TextContent::from(source.clone());
    for width in [1_u16, 2, 3, 5, 8, 80] {
        for wrapped in [false, true] {
            let rows = content.match_rows("NEEDLE", width, wrapped).unwrap();
            let mut expected = Vec::new();
            let mut visual_row = 0;
            for line in source.lines() {
                if line.contains("needle") {
                    expected.push(visual_row);
                }
                visual_row += if wrapped {
                    visual_rows(line, width, true).len().max(1)
                } else {
                    1
                };
            }
            assert_eq!(
                &*rows,
                expected.as_slice(),
                "width={width} wrapped={wrapped}"
            );
        }
    }
}

#[test]
fn modal_find_rows_invalidate_for_query_width_and_wrap() {
    let content = content::TextContent::from("alpha beta gamma\nbeta\ngamma beta");
    assert_eq!(&*content.match_rows("beta", 80, true).unwrap(), &[0, 1, 2]);
    assert_eq!(&*content.match_rows("gamma", 80, true).unwrap(), &[0, 2]);
    assert_eq!(&*content.match_rows("gamma", 6, true).unwrap(), &[0, 4]);
    assert_eq!(&*content.match_rows("gamma", 6, false).unwrap(), &[0, 2]);
    assert!(content.match_rows("", 80, true).is_none());
}

#[test]
fn modal_find_rows_are_reused_for_an_unchanged_query_width_and_wrap() {
    let content = content::TextContent::from("alpha beta gamma\nbeta\ngamma beta");
    let first = content.match_rows("beta", 80, true).unwrap();
    assert!(Arc::ptr_eq(
        &first,
        &content.match_rows("beta", 80, true).unwrap()
    ));
}

fn reference_render_selection(
    frame: &mut ratatui::Frame<'_>,
    body: Rect,
    content: &str,
    selection: TextSelection,
    viewport: Viewport,
    theme: &Theme,
) {
    let range = selection.range();
    for (screen_row, row) in visual_rows(content, body.width, viewport.wrapped)
        .iter()
        .skip(usize::from(viewport.vertical))
        .take(usize::from(body.height))
        .enumerate()
    {
        paint_row(
            frame,
            body,
            screen_row as u16,
            row,
            &range,
            viewport.horizontal,
            theme,
        );
    }
}

#[test]
fn text_content_selection_matches_visual_rows_reference_everywhere() {
    let source = (0..6)
        .map(|index| {
            format!(
                "{index:02}: 界e\u{301} 👩\u{200d}💻 {}\r",
                "word ".repeat(index)
            )
        })
        .collect::<Vec<_>>()
        .join("\n");
    let content = content::TextContent::from(source.clone());
    let theme = app().theme;
    for width in [5_u16, 9, 40] {
        let body = Rect::new(1, 1, width, 4);
        for wrapped in [false, true] {
            let max = content.scroll_bounds(width, body.height, wrapped);
            for vertical in 0..=max.0 {
                for horizontal in [0, 2] {
                    let viewport = Viewport {
                        vertical,
                        horizontal,
                        wrapped,
                    };
                    for row in 0..=body.bottom() {
                        for column in 0..=body.right() {
                            for clamp in [false, true] {
                                assert_eq!(
                                    content.selection_point_at(
                                        body,
                                        (column, row),
                                        viewport,
                                        clamp
                                    ),
                                    reference_selection_point(
                                        &source,
                                        body,
                                        (column, row),
                                        viewport,
                                        clamp
                                    ),
                                );
                            }
                        }
                    }
                    let selection = TextSelection {
                        anchor: SelectionPoint { start: 30, end: 31 },
                        focus: SelectionPoint {
                            start: source.len() - 20,
                            end: source.len() - 19,
                        },
                        dragged: true,
                    };
                    let mut cached = Terminal::new(TestBackend::new(60, 8)).unwrap();
                    let mut reference = Terminal::new(TestBackend::new(60, 8)).unwrap();
                    cached
                        .draw(|frame| {
                            content.render_selection(frame, body, selection, viewport, &theme)
                        })
                        .unwrap();
                    reference
                        .draw(|frame| {
                            reference_render_selection(
                                frame, body, &source, selection, viewport, &theme,
                            );
                        })
                        .unwrap();
                    assert_eq!(cached.backend().buffer(), reference.backend().buffer());
                }
            }
        }
    }
}

#[test]
fn unicode_modal_matches_are_highlighted() {
    let theme = app().theme;
    let line = highlighted_line("CAFÉ", "café", Style::default(), &theme);
    assert_eq!(line.spans.len(), 1);
    assert_eq!(line.spans[0].content, "CAFÉ");
    assert_eq!(line.spans[0].style, theme.search(Style::default()));
    assert_ne!(line.spans[0].style, Style::default());
}

#[test]
#[ignore = "timing benchmark; run with --release -- --ignored --nocapture"]
fn text_modal_timing_on_large_document() {
    let source = (0..200_000)
        .map(|index| {
            if index % 1_000 == 0 {
                format!("long{index}: {}", "word ".repeat(1_000))
            } else if index % 7 == 0 {
                format!("wide{index}: {}", "界e\u{301}👩\u{200d}💻 ".repeat(8))
            } else {
                format!("key{index}: value {index} match")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let area = Rect::new(0, 0, 120, 40);
    let body = content_layout(area, ContentKind::Yaml, 0).body;
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    let draws = |label: &str, app: &App, terminal: &mut Terminal<TestBackend>| {
        crate::test_support::bench_avg(label, 20, || {
            terminal.draw(|frame| render(frame, app)).unwrap();
        });
    };

    for wrapped in [true, false] {
        let mut app = app();
        let mut state = TextModalState::new();
        state.wrapped = wrapped;
        state.vertical_scroll = 1_000;
        app.modal = Some(Modal::Text {
            title: "Content".into(),
            content: source.clone().into(),
            kind: ContentKind::Yaml,
            state,
            selection: None,
            summary: None,
        });
        println!("wrapped={wrapped}");
        draws("  plain scroll", &app, &mut terminal);

        let Some(Modal::Text { state, .. }) = &mut app.modal else {
            unreachable!()
        };
        state.query = "match".into();
        draws("  find query", &app, &mut terminal);

        let Some(Modal::Text { selection, .. }) = &mut app.modal else {
            unreachable!()
        };
        *selection = Some(TextSelection {
            anchor: SelectionPoint { start: 0, end: 1 },
            focus: SelectionPoint {
                start: source.len() - 1,
                end: source.len(),
            },
            dragged: true,
        });
        draws("  selection spanning document", &app, &mut terminal);

        let Some(Modal::Text { content, state, .. }) = &app.modal else {
            unreachable!()
        };
        let mut step = 0_u16;
        crate::test_support::bench_avg("  drag event (selection_point_at)", 20, || {
            std::hint::black_box(content.selection_point_at(
                body,
                (body.x + step, body.y + step % body.height),
                state.viewport(),
                true,
            ));
            step += 1;
        });
    }
}

#[test]
fn text_filters_ignore_the_default_collapse() {
    let mut app = managed_overview_app();
    app.filter = "role-deep".into();
    assert_eq!(visible_names(&app), ["[XDb]", "top", "mid", "role-deep"]);
}

#[test]
fn resource_views_pin_a_summary_box_when_the_terminal_has_room() {
    for (kind, title) in [
        (ActionKind::Yaml as fn(Identity) -> ActionKind, "YAML"),
        (ActionKind::Events, "Events"),
        (ActionKind::Describe, "Describe"),
    ] {
        let mut app = app();
        let identity = app.snapshot.as_ref().unwrap().nodes[0].identity.clone();
        app.finish_action(&kind(identity.clone()), None, Ok(Some("a: b\n".into())));
        assert_eq!(app.modal.as_ref().unwrap().header_rows(), 3);
        let tall = render_to_string(&app, 100, 30);
        assert!(tall.contains(" Summary "), "{tall}");
        assert!(tall.contains(&format!("Resource    {identity}")), "{tall}");
        assert!(tall.contains("Namespace   <cluster>"), "{tall}");
        assert!(tall.contains(&format!(" {title} ")), "{tall}");
        let short = render_to_string(&app, 100, 10);
        assert!(!short.contains(" Summary "), "{short}");
        assert!(short.contains(&format!("{identity} — ")), "{short}");
    }
}

#[test]
fn views_without_a_resource_have_no_summary_box() {
    let mut app = app();
    app.modal = Some(Modal::text(
        "Skipped kinds",
        "none\n",
        ContentKind::Describe,
    ));
    assert_eq!(app.modal.as_ref().unwrap().header_rows(), 0);
    assert!(!render_to_string(&app, 100, 30).contains(" Summary "));
}
