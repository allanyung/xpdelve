use super::*;

#[test]
fn uppercase_e_opens_events_and_lowercase_bindings_remain_distinct() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    for modifiers in [KeyModifiers::NONE, KeyModifiers::SHIFT] {
        assert!(
            matches!(app.handle_key(KeyEvent::new(KeyCode::Char('E'), modifiers), area), UiAction::Events(target) if target.identity == app.selected_node().unwrap().identity)
        );
    }
    assert!(matches!(
        press(&mut app, KeyCode::Char('e'), area),
        UiAction::Edit(_)
    ));
}

#[test]
fn status_shortcut_opens_selected_resource_status() {
    let mut app = app();
    app.apply_snapshot(
            Snapshot::parse(
                br#"{"object":{"apiVersion":"example.io/v1","kind":"Root","metadata":{"name":"root"},"status":{"conditions":[{"type":"Ready","status":"True"}],"replicas":2}}}"#,
            )
            .unwrap(),
        );
    let area = Rect::new(0, 0, 100, 20);

    let action = press(&mut app, KeyCode::Char('s'), area);

    assert!(matches!(action, UiAction::None));
    let Some(Modal::Text {
        title,
        content,
        kind,
        ..
    }) = &app.modal
    else {
        panic!("expected status text modal");
    };
    assert_eq!(title, "Root.example.io/root — status");
    assert_eq!(*kind, ContentKind::Yaml);
    assert!(content.contains("conditions:"));
    assert!(content.contains("type: Ready"));
    assert!(content.contains("replicas: 2"));
    assert!(!content.contains("apiVersion"));
}

#[test]
fn yaml_matches_keep_their_syntax_colors() {
    let theme = app().theme;
    let line = styled_content_line("kind: Widget", ContentKind::Yaml, "wid", &theme);
    let key = &line.spans[0];
    assert_eq!(key.content, "kind");
    assert_eq!(key.style.fg, theme.syntax_key().fg);
    let matched = line
        .spans
        .iter()
        .find(|span| span.style.bg == Some(theme.palette.yellow()))
        .unwrap();
    assert_eq!(matched.content, "Wid");
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(text, "kind: Widget");

    let crossing = styled_content_line("kind: Widget", ContentKind::Yaml, "d: w", &theme);
    assert_eq!(crossing.spans[0].content, "kin");
    assert_eq!(crossing.spans[0].style.fg, theme.syntax_key().fg);
    let marked: String = crossing
        .spans
        .iter()
        .filter(|span| span.style.bg == Some(theme.palette.yellow()))
        .map(|span| span.content.as_ref())
        .collect();
    assert_eq!(marked, "d: W");
}

#[test]
fn status_rendering_is_single_line_and_zero_middle_space_cannot_scroll() {
    let mut app = app();
    let mut snapshot = app.snapshot.as_ref().unwrap().as_ref().clone();
    Arc::make_mut(&mut snapshot.nodes)[0].status = "first\nsecond\tline".into();
    app.apply_snapshot(snapshot);
    let tree = resource_tree_area(Rect::new(0, 0, 100, 16)).unwrap();
    let rendered = rendered_tree(&app, tree).unwrap();
    assert!(rendered.lines[1].ends_with("first second line "));
    assert!(!rendered.lines[1].contains(['\n', '\t']));
    let plan = TablePlan::new(
        app.snapshot.as_ref().unwrap(),
        &app.visible_shared(),
        4,
        false,
        false,
        false,
    );
    let horizontal = plan.horizontal_layout(usize::MAX);
    assert_eq!(horizontal.viewport_width, 0);
    assert_eq!(horizontal.max_offset(), 0);
    assert_eq!(horizontal.offset, 0);
}

#[test]
fn tree_horizontal_scroll_clamps_after_content_changes() {
    let mut app = app();
    let area = Rect::new(0, 0, 50, 16);
    let mut snapshot = app.snapshot.as_ref().unwrap().as_ref().clone();
    Arc::make_mut(&mut snapshot.nodes)[1].status = format!("{}TAIL", "x".repeat(100));
    app.apply_snapshot(snapshot.clone());
    app.resource_horizontal_scroll = usize::MAX;
    app.clamp_tree_horizontal_scroll(area);
    let wide_offset = app.resource_horizontal_scroll;
    let rendered = rendered_tree(&app, resource_tree_area(area).unwrap()).unwrap();
    assert!(rendered.lines[2].trim_end().ends_with('…'));
    app.apply_snapshot(snapshot);
    app.clamp_tree_horizontal_scroll(area);
    assert_eq!(app.resource_horizontal_scroll, wide_offset);
    app.collapsed
        .insert(app.snapshot.as_ref().unwrap().nodes[0].identity.clone());
    app.clamp_tree_horizontal_scroll(area);
    assert!(app.resource_horizontal_scroll < wide_offset);
    let narrow_offset = app.resource_horizontal_scroll;
    app.collapsed.clear();
    app.clamp_tree_horizontal_scroll(area);
    assert_eq!(app.resource_horizontal_scroll, narrow_offset);
    app.filter = "does-not-exist".into();
    app.clamp_tree_horizontal_scroll(area);
    let filtered_offset = app.resource_horizontal_scroll;
    assert!(filtered_offset <= narrow_offset);
    app.filter.clear();
    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}}}"#,
        )
        .unwrap(),
    );
    app.clamp_tree_horizontal_scroll(area);
    assert!(app.resource_horizontal_scroll <= filtered_offset);
}

#[test]
fn inspection_content_views_use_the_full_terminal() {
    let area = Rect::new(0, 0, 100, 40);
    assert_eq!(content_modal_area(area, ContentKind::Yaml), area);
    assert_eq!(content_modal_area(area, ContentKind::Describe), area);
    assert_eq!(content_modal_area(area, ContentKind::Events), area);
}

#[test]
fn yaml_key_legend_uses_sofka_subtle_color() {
    let modal = Modal::text("YAML: Widget/example", "kind: Widget", ContentKind::Yaml);
    let backend = TestBackend::new(100, 20);
    let mut terminal = Terminal::new(backend).unwrap();
    let theme = app().theme;
    terminal
        .draw(|frame| render_modal(frame, frame.area(), &modal, &theme, false))
        .unwrap();
    assert_eq!(
        terminal.backend().buffer().cell((0, 19)).unwrap().fg,
        theme.palette.overlay1()
    );
}

#[test]
fn content_mouse_wheel_scrolls_visual_rows_and_clamps() {
    let area = Rect::new(0, 0, 40, 10);
    for kind in [
        ContentKind::Yaml,
        ContentKind::Describe,
        ContentKind::Events,
        ContentKind::Error,
        ContentKind::SmallError,
    ] {
        for wrapped in [false, true] {
            let mut app = app();
            let content = (0..20)
                .map(|index| format!("line {index}: {}", "word ".repeat(20)))
                .collect::<Vec<_>>()
                .join("\n");
            let body = content_layout(area, kind, 0).body;
            let max_scroll = visual_rows(&content, body.width, wrapped)
                .len()
                .saturating_sub(usize::from(body.height)) as u16;
            app.modal = Some(Modal::Text {
                title: "content".into(),
                content: content.into(),
                kind,
                state: {
                    let mut state = TextModalState::new();
                    state.wrapped = wrapped;
                    state
                },
                selection: None,
                summary: None,
            });
            let event = mouse_at(MouseEventKind::ScrollDown, body.x, body.y);
            app.handle_mouse(
                MouseEvent {
                    row: area.bottom(),
                    ..event
                },
                area,
            );
            assert!(matches!(
                &app.modal,
                Some(Modal::Text { state, .. }) if state.vertical_scroll == 0
            ));
            app.handle_mouse(
                MouseEvent {
                    kind: MouseEventKind::Down(MouseButton::Left),
                    ..event
                },
                area,
            );
            assert!(matches!(
                app.modal,
                Some(Modal::Text {
                    selection: Some(_),
                    ..
                })
            ));
            assert!(app.handle_mouse(event, area).is_none());
            assert!(matches!(
                &app.modal,
                Some(Modal::Text { state, selection: None, .. }) if state.vertical_scroll == 3
            ));
            app.handle_mouse(
                MouseEvent {
                    modifiers: KeyModifiers::SHIFT,
                    ..event
                },
                area,
            );
            assert!(matches!(
                &app.modal,
                Some(Modal::Text { state, .. }) if state.vertical_scroll == 3
            ));
            for _ in 0..100 {
                app.handle_mouse(event, area);
            }
            assert!(
                matches!(&app.modal, Some(Modal::Text { state, .. }) if state.vertical_scroll == max_scroll)
            );
            for _ in 0..100 {
                app.handle_mouse(
                    MouseEvent {
                        kind: MouseEventKind::ScrollUp,
                        ..event
                    },
                    area,
                );
            }
            assert!(matches!(
                &app.modal,
                Some(Modal::Text { state, .. }) if state.vertical_scroll == 0 && state.horizontal_scroll == 0
            ));
            assert_eq!(app.selection.visible_index, 0);
        }
    }
}

#[test]
fn content_mouse_drag_copies_selected_source_text() {
    let area = Rect::new(0, 0, 40, 10);
    for content_kind in [
        ContentKind::Describe,
        ContentKind::Yaml,
        ContentKind::Events,
        ContentKind::Error,
    ] {
        let mut app = app();
        app.modal = Some(Modal::text(
            "Content",
            "kind: Widget\nmetadata: {}",
            content_kind,
        ));
        let body = content_layout(area, content_kind, 0).body;
        let mouse = |kind, column| mouse_at(kind, body.x + column, body.y);

        assert_eq!(
            copied_mouse_text(
                app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), 0), area)
            ),
            None
        );
        assert_eq!(
            copied_mouse_text(
                app.handle_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), 3), area)
            ),
            None
        );
        assert_eq!(
            copied_mouse_text(
                app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), 3), area)
            ),
            Some("kind".into())
        );
        assert!(matches!(
            &app.modal,
            Some(Modal::Text {
                selection: Some(_),
                ..
            })
        ));

        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), 0), area);
        app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), 0), area);
        assert!(matches!(
            &app.modal,
            Some(Modal::Text {
                selection: None,
                ..
            })
        ));
    }
}

#[test]
fn content_drag_auto_scrolls_both_directions_and_copies_offscreen_text() {
    let area = Rect::new(0, 0, 40, 10);
    for kind in [
        ContentKind::Yaml,
        ContentKind::Describe,
        ContentKind::Events,
        ContentKind::Error,
        ContentKind::SmallError,
    ] {
        for wrapped in [false, true] {
            for upwards in [false, true] {
                let mut app = app();
                let source = (0..30)
                    .map(|index| format!("{index:02}: 界e\u{301} {}", "word ".repeat(12)))
                    .collect::<Vec<_>>()
                    .join("\n");
                let body = content_layout(area, kind, 0).body;
                let content = content::TextContent::from(source.clone());
                let max_scroll = content.scroll_bounds(body.width, body.height, wrapped).0;
                let mut state = TextModalState::new();
                state.wrapped = wrapped;
                state.vertical_scroll = if upwards { max_scroll } else { 0 };
                app.modal = Some(Modal::Text {
                    title: "Content".into(),
                    content,
                    kind,
                    state,
                    selection: None,
                    summary: None,
                });
                let mouse = |kind, row| mouse_at(kind, body.x, row);
                let start_row = body.y + body.height / 2;
                // Drag beyond the body, then hold still: no further mouse events.
                let edge = if upwards { body.y - 1 } else { body.bottom() };
                app.handle_mouse(
                    mouse(MouseEventKind::Down(MouseButton::Left), start_row),
                    area,
                );
                app.handle_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), edge), area);
                let Some(Modal::Text {
                    selection: Some(initial),
                    ..
                }) = &app.modal
                else {
                    panic!("expected selection");
                };
                let anchor = initial.anchor;
                let first_tick = app.text_drag.unwrap().next_scroll;
                assert!(!app.scroll_text_drag(area, first_tick - Duration::from_millis(1)));
                for step in 0..max_scroll {
                    assert!(app.scroll_text_drag(
                        area,
                        first_tick + SELECTION_SCROLL_INTERVAL * u32::from(step)
                    ));
                }
                assert!(!app.scroll_text_drag(
                    area,
                    first_tick + SELECTION_SCROLL_INTERVAL * u32::from(max_scroll)
                ));
                let Some(Modal::Text {
                    state,
                    selection: Some(active),
                    ..
                }) = &app.modal
                else {
                    panic!("expected selection");
                };
                assert_eq!(state.vertical_scroll, if upwards { 0 } else { max_scroll });
                assert_eq!(active.anchor, anchor);
                let expected_focus = reference_selection_point(
                    &source,
                    body,
                    (body.x, edge),
                    Viewport {
                        vertical: state.vertical_scroll,
                        horizontal: 0,
                        wrapped,
                    },
                    true,
                )
                .unwrap();
                assert_eq!(active.focus, expected_focus);
                let expected = source[active.range()].to_owned();
                assert!(expected.lines().count() > usize::from(body.height));
                assert_eq!(
                    copied_mouse_text(
                        app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), edge), area)
                    ),
                    Some(expected)
                );
                assert!(app.text_drag.is_none());
                assert!(!app.scroll_text_drag(area, first_tick + Duration::from_secs(60)));
            }
        }
    }
}

#[test]
fn content_drag_stops_scrolling_inside_body_and_on_key_or_document_change() {
    let mut app = app();
    let area = Rect::new(0, 0, 40, 10);
    let kind = ContentKind::Yaml;
    let source = "line\n".repeat(30);
    app.modal = Some(Modal::text("Content", source.clone(), kind));
    let body = content_layout(area, kind, 0).body;
    let mouse = |kind, row| mouse_at(kind, body.x, row);
    app.handle_mouse(
        mouse(MouseEventKind::Down(MouseButton::Left), body.y + 1),
        area,
    );
    app.handle_mouse(
        mouse(MouseEventKind::Drag(MouseButton::Left), body.bottom()),
        area,
    );
    let tick = app.text_drag.unwrap().next_scroll;
    assert!(app.scroll_text_drag(area, tick));
    app.handle_mouse(
        mouse(MouseEventKind::Drag(MouseButton::Left), body.y + 2),
        area,
    );
    assert!(!app.scroll_text_drag(area, tick + Duration::from_secs(1)));
    app.handle_mouse(
        mouse(MouseEventKind::Drag(MouseButton::Left), body.bottom()),
        area,
    );
    press(&mut app, KeyCode::Down, area);
    assert!(app.text_drag.is_none());
    app.handle_mouse(
        mouse(MouseEventKind::Drag(MouseButton::Left), body.bottom()),
        area,
    );
    if let Some(Modal::Text { content, .. }) = &mut app.modal {
        *content = source.into();
    }
    assert!(!app.scroll_text_drag(area, tick + Duration::from_secs(2)));
    assert!(app.text_drag.is_none());
}

#[test]
fn content_wheel_preserves_drag_anchor_and_extends_copied_text() {
    let mut app = app();
    let area = Rect::new(0, 0, 40, 10);
    let kind = ContentKind::Yaml;
    let source = (0..30)
        .map(|index| format!("line {index}\n"))
        .collect::<String>();
    app.modal = Some(Modal::text("Content", source.clone(), kind));
    let body = content_layout(area, kind, 0).body;
    let mouse = |kind, row| mouse_at(kind, body.x, row);
    app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), body.y), area);
    app.handle_mouse(
        mouse(MouseEventKind::Drag(MouseButton::Left), body.y + 2),
        area,
    );
    app.handle_mouse_events(mouse(MouseEventKind::ScrollDown, body.y + 2), 3, area);
    let Some(Modal::Text {
        state,
        selection: Some(active),
        ..
    }) = &app.modal
    else {
        panic!("expected selection");
    };
    assert_eq!(state.vertical_scroll, 9);
    assert_eq!(active.anchor.start, 0);
    let expected = format!(
        "{}l",
        (0..11)
            .map(|index| format!("line {index}\n"))
            .collect::<String>()
    );
    assert_eq!(
        copied_mouse_text(app.handle_mouse(
            mouse(MouseEventKind::Up(MouseButton::Left), body.y + 2),
            area
        )),
        Some(expected)
    );
    app.handle_mouse(mouse(MouseEventKind::ScrollDown, body.y + 2), area);
    assert!(matches!(
        &app.modal,
        Some(Modal::Text {
            selection: None,
            ..
        })
    ));
}

#[test]
fn content_mouse_click_does_not_copy_text() {
    let mut app = app();
    app.modal = Some(Modal::text("YAML", "kind: Widget", ContentKind::Yaml));
    let area = Rect::new(0, 0, 40, 10);
    let body = content_layout(area, ContentKind::Yaml, 0).body;
    let mouse = |kind| mouse_at(kind, body.x, body.y);

    assert_eq!(
        copied_mouse_text(app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left)), area)),
        None
    );
    assert_eq!(
        copied_mouse_text(app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left)), area)),
        None
    );
}

#[test]
fn tree_mouse_click_selects_resource_row_without_copying() {
    let mut app = app();
    let area = Rect::new(0, 0, 80, 12);
    let body = tree_body(area);
    let mouse = |kind| mouse_at(kind, body.x, body.y + 2);

    assert_eq!(app.selection.visible_index, 0);
    assert!(
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left)), area)
            .is_none()
    );
    assert!(
        app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left)), area)
            .is_none()
    );
    assert_eq!(app.selection.visible_index, 1);
    assert_eq!(app.selected_node().unwrap().identity.kind, "Child");
    assert!(app.tree_selection.is_none());
}

#[test]
fn tree_mouse_double_click_opens_yaml_for_clicked_resource() {
    let mut app = app();
    let area = Rect::new(0, 0, 80, 12);
    let body = tree_body(area);
    let mouse = |kind| mouse_at(kind, body.x, body.y + 2);

    for _ in 0..2 {
        assert!(
            app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left)), area)
                .is_none()
        );
        let action = app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left)), area);
        if let Some(UiAction::Yaml(target)) = action {
            assert_eq!(target.identity.kind, "Child");
            assert_eq!(target.identity.name, "child");
            return;
        }
    }
    panic!("second click did not open YAML");
}

#[test]
fn yaml_scroll_flood_escape_and_following_keys_do_not_scroll_the_tree() {
    use crate::app::events::{InputView, WheelInput};

    let mut app = app();
    app.finish_action(
        &ActionKind::Yaml(root_identity()),
        None,
        Ok(Some("key: value\n".repeat(2_000))),
    );
    let area = Rect::new(0, 0, 50, 16);
    let mouse = mouse_at(MouseEventKind::ScrollDown, 20, 3);
    let now = Instant::now();
    let mut input = WheelInput::default();
    for _ in 0..50_000 {
        let (batch, event) = input.push(TerminalEvent::Mouse(mouse), now);
        assert!(batch.is_none());
        assert!(event.is_none());
    }
    let before = InputView::of(&app);
    let (batch, event) = input.push(
        TerminalEvent::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
        now,
    );
    let batch = batch.unwrap();
    app.handle_mouse_events(batch.mouse, batch.count, area);
    let Some(TerminalEvent::Key(key)) = event else {
        panic!("lost Escape")
    };
    app.handle_key(key, area);
    assert!(app.modal.is_none());
    assert_ne!(before, InputView::of(&app));
    input.view_changed(now);
    for _ in 0..10_000 {
        let (batch, event) = input.push(TerminalEvent::Mouse(mouse), now);
        assert!(batch.is_none());
        assert!(event.is_none());
    }
    assert_eq!(app.selection.visible_index, 0);
    assert_eq!(app.resource_scroll, 0);
    for code in [KeyCode::Down, KeyCode::Char('q')] {
        let (batch, event) = input.push(
            TerminalEvent::Key(KeyEvent::new(code, KeyModifiers::NONE)),
            now,
        );
        assert!(batch.is_none());
        let Some(TerminalEvent::Key(key)) = event else {
            panic!("lost subsequent key")
        };
        app.handle_key(key, area);
    }
    assert_eq!(app.selection.visible_index, 1);
    assert!(app.quit);
}

#[test]
fn status_is_empty_at_startup_and_after_the_first_snapshot() {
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
    assert!(app.status.is_empty());
    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}}}"#,
        )
        .unwrap(),
    );
    assert!(app.status.is_empty());
}

#[test]
fn viewing_content_clears_the_in_progress_status() {
    let mut app = app();
    app.status = crate::app::state::ACTION_IN_PROGRESS.into();
    assert!(app.finish_action(
        &ActionKind::Yaml(root_identity()),
        None,
        Ok(Some("a: b\n".into()))
    ));
    assert!(app.status.is_empty());
    assert!(app.modal.is_some());
}
