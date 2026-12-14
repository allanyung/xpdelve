use super::*;

#[test]
fn collapse_all_keeps_root_expanded() {
    let mut app = app();
    app.apply_snapshot(
            Snapshot::parse(
                br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}},"children":[{"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"child"}},"children":[{"object":{"apiVersion":"v1","kind":"Grandchild","metadata":{"name":"grandchild"}}}]}]}"#,
            )
            .unwrap(),
        );
    let root = app.snapshot.as_ref().unwrap().nodes[0].identity.clone();
    let child = app.snapshot.as_ref().unwrap().nodes[1].identity.clone();
    app.collapsed.insert(root.clone());

    press(&mut app, KeyCode::Char('['), Rect::new(0, 0, 100, 20));

    assert!(!app.collapsed.contains(&root));
    assert!(app.collapsed.contains(&child));
    assert_eq!(*app.visible_shared(), vec![0, 1]);
    assert_eq!(app.selection.visible_index, 0);
}

#[test]
fn right_expands_a_collapsed_node() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    app.collapse_or_parent();

    press(&mut app, KeyCode::Right, area);

    assert_eq!(app.visible_shared().len(), 2);
    assert_eq!(app.selection.visible_index, 0);
}

#[test]
fn right_selects_the_first_child_of_an_expanded_node() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);

    press(&mut app, KeyCode::Right, area);

    assert_eq!(app.selection.visible_index, 1);
    assert_eq!(app.selected_node().unwrap().identity.kind, "Child");
}

#[test]
fn moving_up_only_scrolls_after_selection_leaves_viewport() {
    let mut app = app();
    let children = (0..8)
        .map(|index| {
            serde_json::json!({
                "object": {
                    "apiVersion": "v1",
                    "kind": "Child",
                    "metadata": { "name": format!("child-{index}") }
                }
            })
        })
        .collect::<Vec<_>>();
    let trace = serde_json::json!({
        "object": {
            "apiVersion": "v1",
            "kind": "Root",
            "metadata": { "name": "root" }
        },
        "children": children
    });
    app.apply_snapshot(Snapshot::parse(trace.to_string().as_bytes()).unwrap());
    let area = Rect::new(0, 0, 100, 9);

    press(&mut app, KeyCode::End, area);
    assert_eq!(app.resource_scroll, 6);

    press(&mut app, KeyCode::Up, area);
    press(&mut app, KeyCode::Up, area);
    assert_eq!(app.selection.visible_index, 6);
    assert_eq!(app.resource_scroll, 6);

    press(&mut app, KeyCode::Up, area);
    assert_eq!(app.selection.visible_index, 5);
    assert_eq!(app.resource_scroll, 5);
}

#[test]
fn selection_falls_back_to_surviving_parent() {
    let mut app = app();
    app.set_selection(1);
    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}}}"#,
        )
        .unwrap(),
    );
    assert_eq!(
        app.selected_node().map(|node| node.identity.to_string()),
        Some("Root/root".into())
    );
}

#[test]
fn resource_not_found_clears_stale_trace_state() {
    let mut app = app();
    app.collapsed
        .insert(app.snapshot.as_ref().unwrap().nodes[0].identity.clone());
    app.modal = Some(Modal::text("YAML", "kind: Root", ContentKind::Yaml));

    app.apply_resource_not_found();

    assert!(app.resource_missing);
    assert!(app.snapshot.is_none());
    assert!(app.selection.identity.is_none());
    assert!(app.collapsed.is_empty());
    assert!(app.modal.is_none());
    assert!(!app.loading);
    assert!(app.status.is_empty());
}

#[test]
fn resource_not_found_allows_only_retry_and_quit() {
    let mut app = app();
    app.apply_resource_not_found();
    let area = Rect::new(0, 0, 100, 20);
    assert!(matches!(
        press(&mut app, KeyCode::Char('r'), area),
        UiAction::Refresh
    ));
    assert!(matches!(
        press(&mut app, KeyCode::Char('d'), area),
        UiAction::None
    ));
    assert!(app.modal.is_none());
}

#[test]
fn name_column_annotations_are_sanitized_and_non_string_values_use_dash() {
    type Enable = fn(&mut App);
    let columns: [(&str, &str, Enable); 2] = [
        ("crossplane.io/composition-resource-name", "Root", |app| {
            app.show_logical_name = true
        }),
        ("crossplane.io/external-name", "Secret", |app| {
            app.show_external_name = true
        }),
    ];
    for (annotation_key, kind, enable) in columns {
        for (annotation, expected) in [
            (
                serde_json::json!("first\nsecond\t\u{1b}[31m"),
                "first second \\x1b[31m",
            ),
            (serde_json::Value::Null, "-"),
            (serde_json::json!(42), "-"),
        ] {
            let mut app = app();
            enable(&mut app);
            let trace = serde_json::json!({"object": {
                "apiVersion": "v1", "kind": kind,
                "metadata": {"name": "root", "annotations": {annotation_key: annotation}}
            }});
            app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap());
            let rendered =
                rendered_tree(&app, resource_tree_area(Rect::new(0, 0, 240, 16)).unwrap()).unwrap();
            assert_eq!(
                horizontal_slice(
                    &rendered.lines[1],
                    rendered.horizontal.pinned_width,
                    expected.width()
                ),
                expected,
                "{annotation_key}"
            );
            assert!(!rendered.lines[1].contains(['\n', '\t', '\u{1b}']));
        }
    }
}

#[test]
fn narrow_table_keeps_timestamp_columns_scrollable_unless_short_is_enabled() {
    let app = app();
    let snapshot = app.snapshot.as_ref().unwrap();
    let visible = app.visible_shared();
    let plan = TablePlan::new(snapshot, &visible, 50, false, false, false);
    let header = plan.header();
    assert!(header.contains("SYNCED LAST"));
    assert!(header.contains("READY LAST"));
    assert!(plan.horizontal_layout(0).max_offset() > 0);
    let short = TablePlan::new(snapshot, &visible, 50, false, true, false);
    let header = short.header();
    assert!(!header.contains("LAST"));
    assert!(header.contains("SYNCED"));
    assert!(header.contains("READY"));
}

#[test]
fn management_policies_column_toggles_and_formats_values() {
    let mut app = app();
    let trace = serde_json::json!({"object": {
        "apiVersion": "example.io/v1", "kind": "Root",
        "metadata": {"name": "root"},
        "spec": {"managementPolicies": ["*"]}
    }, "children": [
        {"object": {
            "apiVersion": "v1", "kind": "ConfigMap", "metadata": {"name": "a"},
            "spec": {"managementPolicies": ["Observe", "Create"]}
        }},
        {"object": {"apiVersion": "v1", "kind": "ConfigMap", "metadata": {"name": "b"}}}
    ]});
    app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap());
    let area = Rect::new(0, 0, 240, 16);
    let tree = resource_tree_area(area).unwrap();
    assert!(!rendered_tree(&app, tree).unwrap().lines[0].contains("MANAGEMENT POLICIES"));
    shift(&mut app, 'M', area);
    assert!(app.show_management_policies);
    shift(&mut app, 'X', area);
    let shown = rendered_tree(&app, tree).unwrap();
    let start = shown.horizontal.pinned_width;
    let external_width = "EXTERNAL NAME".width() + 2;
    let start = start + external_width;
    assert_eq!(
        horizontal_slice(&shown.lines[0], start, 19),
        "MANAGEMENT POLICIES"
    );
    assert_eq!(horizontal_slice(&shown.lines[1], start, 1), "*");
    assert_eq!(
        horizontal_slice(&shown.lines[2], start, 14),
        "Observe,Create"
    );
    assert_eq!(horizontal_slice(&shown.lines[3], start, 1), "-");
    press(&mut app, KeyCode::Char('M'), area);
    assert!(!app.show_management_policies);
}

#[test]
fn tree_horizontal_keys_scroll_columns_but_keep_objects_pinned() {
    let mut app = app();
    let area = Rect::new(0, 0, 50, 16);
    let tree = resource_tree_area(area).unwrap();
    let before = rendered_tree(&app, tree).unwrap();
    app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT), area);
    let after = rendered_tree(&app, tree).unwrap();
    let pinned = before.horizontal.pinned_width;
    assert_eq!(after.horizontal.offset, 4);
    assert_ne!(before.lines[0], after.lines[0]);
    assert_pinned_regions_match(&before.lines[..2], &after.lines[..2], pinned, pinned, 0);
    assert_eq!(horizontal_slice(&after.lines[0], pinned, 1), "P");
    assert_eq!(app.selection.visible_index, 0);
    press(&mut app, KeyCode::Char('h'), area);
    assert_eq!(rendered_tree(&app, tree).unwrap().lines, before.lines);
}

#[test]
fn object_and_status_are_pinned_while_only_middle_columns_scroll() {
    for (api_version, kind) in [
        ("example.io/v1", "Root"),
        ("pkg.crossplane.io/v1", "Provider"),
    ] {
        for short in [false, true] {
            let mut app = app_with_extra_columns();
            let trace = serde_json::json!({"object":{"apiVersion":api_version,"kind":kind,"metadata":{"name":"root"},"status":{"conditions":[{"type":"Ready","status":"False","reason":"Creating"},{"type":"Healthy","status":"False","reason":"Creating"}]}}});
            app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap());
            app.config.ui.short = short;
            for width in [32, 50, 100, 240] {
                let tree = resource_tree_area(Rect::new(0, 0, width, 16)).unwrap();
                app.resource_horizontal_scroll = 0;
                let before = rendered_tree(&app, tree).unwrap();
                let horizontal = before.horizontal;
                let right = horizontal.pinned_width + horizontal.viewport_width;
                assert_eq!(before.lines[0].matches("STATUS").count(), 1);
                assert_eq!(
                    right + horizontal.right_pinned_width,
                    usize::from(width - 2)
                );
                assert_eq!(
                    horizontal_slice(
                        &before.lines[0],
                        right + 2,
                        horizontal.right_pinned_width - 3
                    )
                    .trim(),
                    "STATUS"
                );
                assert_eq!(
                    horizontal_slice(
                        &before.lines[1],
                        right + 2,
                        horizontal.right_pinned_width - 3
                    )
                    .trim(),
                    "Creating"
                );
                for offset in [4, usize::MAX] {
                    app.resource_horizontal_scroll = offset;
                    let after = rendered_tree(&app, tree).unwrap();
                    for (before, after) in before.lines.iter().zip(&after.lines) {
                        assert_eq!(
                            horizontal_slice(before, 0, horizontal.pinned_width),
                            horizontal_slice(after, 0, horizontal.pinned_width)
                        );
                        assert_eq!(
                            horizontal_slice(before, right, horizontal.right_pinned_width),
                            horizontal_slice(after, right, horizontal.right_pinned_width)
                        );
                        assert_eq!(after.width(), usize::from(width - 2));
                    }
                }
            }
        }
    }
}

#[test]
fn long_unicode_statuses_are_capped_without_changing_model_text() {
    let mut app = app();
    let mut snapshot = app.snapshot.as_ref().unwrap().as_ref().clone();
    let status = format!("{}tail", "界".repeat(50));
    Arc::make_mut(&mut snapshot.nodes)[0].status = status.clone();
    app.apply_snapshot(snapshot);
    let middle_width = tree_table_plan(
        &app,
        resource_tree_area(Rect::new(0, 0, 100, 16)).unwrap(),
        &app.visible_shared(),
    )
    .unwrap()
    .horizontal_layout(0)
    .content_width;
    for width in [32, 50, 100, 240] {
        let tree = resource_tree_area(Rect::new(0, 0, width, 16)).unwrap();
        let rendered = rendered_tree(&app, tree).unwrap();
        let horizontal = rendered.horizontal;
        let status_width = horizontal.right_pinned_width - 3;
        assert!((6..=24).contains(&status_width));
        assert!(rendered.lines[1].trim_end().ends_with('…'));
        assert_eq!(rendered.lines[1].width(), usize::from(width - 2));
        assert_eq!(horizontal.content_width, middle_width);
    }
    assert_eq!(app.snapshot.as_ref().unwrap().nodes[0].status, status);
}

#[test]
fn tree_thumbwheel_and_shift_wheel_scroll_columns() {
    let mut app = app();
    let area = Rect::new(0, 0, 50, 16);
    let tree = resource_tree_area(area).unwrap();
    let before = rendered_tree(&app, tree).unwrap().lines;
    let event = mouse_at(MouseEventKind::ScrollRight, 20, 3);
    app.handle_mouse(event, area);
    let after = rendered_tree(&app, tree).unwrap().lines;
    assert_ne!(after, before);
    app.handle_mouse(
        MouseEvent {
            kind: MouseEventKind::ScrollUp,
            modifiers: KeyModifiers::SHIFT,
            ..event
        },
        area,
    );
    assert_eq!(rendered_tree(&app, tree).unwrap().lines, before);
}

#[test]
fn tree_horizontal_scroll_is_always_available() {
    let mut app = app();
    let area = Rect::new(0, 0, 50, 16);
    let tree = resource_tree_area(area).unwrap();
    press(&mut app, KeyCode::Char('l'), area);
    assert_eq!(app.resource_horizontal_scroll, 4);
    for _ in 0..100 {
        press(&mut app, KeyCode::Char('l'), area);
    }
    let rendered = rendered_tree(&app, tree).unwrap();
    assert_eq!(
        app.resource_horizontal_scroll,
        rendered.horizontal.max_offset()
    );
    assert!(rendered.lines[0].ends_with("STATUS "));
    assert!(rendered.lines[1].contains("Root/root"));
    for _ in 0..100 {
        app.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT), area);
    }
    assert_eq!(app.resource_horizontal_scroll, 0);
    // Unmodified arrows still navigate the tree.
    press(&mut app, KeyCode::Right, area);
    assert_eq!(app.selection.visible_index, 1);
    press(&mut app, KeyCode::Left, area);
    assert_eq!(app.selection.visible_index, 0);
}

#[test]
fn tree_horizontal_scroll_preserves_and_clamps_position_on_resize() {
    let mut app = app();
    let area = Rect::new(0, 0, 50, 16);
    press(&mut app, KeyCode::Char('l'), area);
    app.clamp_tree_horizontal_scroll(Rect::new(0, 0, 60, 16));
    assert_eq!(app.resource_horizontal_scroll, 4);
    app.resource_horizontal_scroll = usize::MAX;
    app.clamp_tree_horizontal_scroll(area);
    let old_offset = app.resource_horizontal_scroll;
    app.clamp_tree_horizontal_scroll(Rect::new(0, 0, 70, 16));
    assert!(app.resource_horizontal_scroll < old_offset);
    app.clamp_tree_horizontal_scroll(Rect::new(0, 0, 20, 5));
    assert!(app.resource_horizontal_scroll > 0);
    app.clamp_tree_horizontal_scroll(Rect::new(0, 0, 140, 16));
    assert_eq!(app.resource_horizontal_scroll, 0);
}

#[test]
fn tree_pins_and_caps_long_unicode_objects_for_both_schemas() {
    for (api_version, kind) in [
        ("example.io/v1", "Root"),
        ("pkg.crossplane.io/v1", "Provider"),
    ] {
        let mut app = app();
        let trace = serde_json::json!({"object": {"apiVersion": api_version, "kind": kind, "metadata": {"name": "界".repeat(80)}}});
        app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap());
        let area = resource_tree_area(Rect::new(0, 0, 50, 16)).unwrap();
        let before = rendered_tree(&app, area).unwrap();
        assert_eq!(before.horizontal.pinned_width, 24); // Object shares space remaining after status/dividers.
        assert!(before.lines[1].contains('…'));
        assert!(before.lines.iter().all(|line| line.width() <= 48));
        app.resource_horizontal_scroll = usize::MAX;
        let after = rendered_tree(&app, area).unwrap();
        assert_eq!(
            horizontal_slice(&before.lines[1], 0, before.horizontal.pinned_width),
            horizontal_slice(&after.lines[1], 0, after.horizontal.pinned_width)
        );
        assert!(after.lines[0].trim_end().ends_with("STATUS"));
        assert!(after.lines.iter().all(|line| line.width() <= 48));
        let plan = tree_table_plan(&app, area, &app.visible_shared()).unwrap();
        assert_eq!(
            plan.header().width() + 1
                - after.horizontal.pinned_width
                - after.horizontal.right_pinned_width,
            after.horizontal.content_width
        );
    }
}

#[test]
fn tree_vertical_wheel_moves_selection_scrolls_and_clamps() {
    let mut app = app();
    let children: Vec<_> = (0..20)
        .map(|index| {
            serde_json::json!({"object": {
                "apiVersion": "v1", "kind": "Child", "metadata": {"name": format!("child-{index}")}
            }})
        })
        .collect();
    let trace = serde_json::json!({
        "object": {"apiVersion": "v1", "kind": "Root", "metadata": {"name": "root"}},
        "children": children
    });
    app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap());
    let area = Rect::new(0, 0, 50, 10);
    let tree_area = resource_tree_area(area).unwrap();
    let event = mouse_at(MouseEventKind::ScrollDown, tree_area.x + 1, tree_area.y + 2);
    app.handle_mouse(
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            ..event
        },
        area,
    );
    assert!(app.tree_selection.is_some());
    app.last_tree_click = Some(TreeClick {
        identity: app.selection.identity.clone().unwrap(),
        at: Instant::now(),
    });
    assert!(app.handle_mouse(event, area).is_none());
    assert_eq!(app.selection.visible_index, 3);
    assert!(app.tree_selection.is_none());
    assert!(app.last_tree_click.is_none());
    app.handle_mouse(event, area);
    assert_eq!(app.selection.visible_index, 6);
    assert!(app.resource_scroll > 0);
    assert_eq!(
        app.selection.identity,
        Some(app.selected_node().unwrap().identity.clone())
    );
    let rendered = rendered_tree(&app, tree_area).unwrap();
    assert!(rendered.start <= app.selection.visible_index);
    assert!(app.selection.visible_index < rendered.start + rendered.row_count);
    for _ in 0..20 {
        app.handle_mouse(event, area);
    }
    assert_eq!(app.selection.visible_index, 20);
    for _ in 0..20 {
        app.handle_mouse(
            MouseEvent {
                kind: MouseEventKind::ScrollUp,
                ..event
            },
            area,
        );
    }
    assert_eq!(app.selection.visible_index, 0);
    assert_eq!(app.resource_scroll, 0);
    assert_eq!(app.resource_horizontal_scroll, 0);
}

#[test]
fn tree_vertical_wheel_ignores_outside_pointer_and_blocked_views() {
    let mut app = app();
    let area = Rect::new(0, 0, 50, 16);
    let event = mouse_at(MouseEventKind::ScrollDown, 20, 3);
    app.handle_mouse(MouseEvent { row: 0, ..event }, area);
    app.handle_mouse(
        MouseEvent {
            column: area.right(),
            ..event
        },
        area,
    );
    app.mode = InputMode::Command;
    app.handle_mouse(event, area);
    app.mode = InputMode::Normal;
    app.resource_missing = true;
    app.handle_mouse(event, area);
    app.resource_missing = false;
    app.snapshot = None;
    app.handle_mouse(event, area);
    assert_eq!(app.selection.visible_index, 0);
    assert_eq!(app.resource_scroll, 0);
}

#[test]
fn tree_horizontal_wheel_ignores_other_views_and_outside_pointer() {
    let mut app = app();
    let area = Rect::new(0, 0, 50, 16);
    let event = mouse_at(MouseEventKind::ScrollRight, 20, 3);
    app.handle_mouse(MouseEvent { row: 0, ..event }, area);
    app.handle_mouse(
        MouseEvent {
            kind: MouseEventKind::ScrollDown,
            ..event
        },
        area,
    );
    app.mode = InputMode::Help;
    app.handle_mouse(event, area);
    app.mode = InputMode::Command;
    app.handle_mouse(event, area);
    app.mode = InputMode::Normal;
    assert_eq!(app.resource_horizontal_scroll, 0);
    app.handle_mouse(
        MouseEvent {
            kind: MouseEventKind::ScrollDown,
            modifiers: KeyModifiers::SHIFT,
            ..event
        },
        area,
    );
    assert_eq!(app.resource_horizontal_scroll, 4);
    app.handle_mouse(
        MouseEvent {
            kind: MouseEventKind::ScrollLeft,
            ..event
        },
        area,
    );
    assert_eq!(app.resource_horizontal_scroll, 0);
}

#[test]
fn tree_scrolled_drag_copies_object_middle_and_status_text() {
    let mut app = app();
    app.apply_snapshot(Snapshot::parse(br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}},"error":{"code":404,"message":"object missing"},"children":[{"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"child"}}}]}"#).unwrap());
    let area = Rect::new(0, 0, 50, 16);
    press(&mut app, KeyCode::Char('l'), area);
    let tree_area = resource_tree_area(area).unwrap();
    let body = tree_body(area);
    let rendered = rendered_tree(&app, tree_area).unwrap();
    assert!(rendered.lines[1].trim_end().ends_with("Deleted"));
    let mouse = |kind, column| mouse_at(kind, column, body.y + 1);
    app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), body.x), area);
    app.handle_mouse(
        mouse(MouseEventKind::Drag(MouseButton::Left), body.right() - 1),
        area,
    );
    assert_eq!(
        copied_mouse_text(app.handle_mouse(
            mouse(MouseEventKind::Up(MouseButton::Left), body.right() - 1),
            area
        )),
        Some(rendered.lines[1].clone())
    );
    app.handle_mouse(mouse_at(MouseEventKind::ScrollRight, body.x, body.y), area);
    assert!(app.tree_selection.is_none());
}

#[test]
fn tree_divider_separates_pinned_objects_without_changing_column_widths() {
    for ascii in [false, true] {
        let mut app = app();
        app.config.ui.ascii = ascii;
        let area = Rect::new(0, 0, 50, 16);
        let tree = resource_tree_area(area).unwrap();
        let before = rendered_tree(&app, tree).unwrap();
        let divider = before.horizontal.pinned_width - 2;
        for line in &before.lines {
            assert_eq!(
                horizontal_slice(line, divider, 2),
                if ascii { "| " } else { "│ " }
            );
            assert_eq!(line.width(), usize::from(tree.width - 2));
        }
        assert_eq!(horizontal_slice(&before.lines[0], divider + 2, 5), "GROUP");
        press(&mut app, KeyCode::Char('l'), area);
        let after = rendered_tree(&app, tree).unwrap();
        for (before, after) in before.lines.iter().zip(&after.lines) {
            assert_eq!(
                horizontal_slice(before, 0, divider + 2),
                horizontal_slice(after, 0, divider + 2)
            );
        }
        let mut terminal = Terminal::new(TestBackend::new(50, 16)).unwrap();
        terminal.draw(|frame| render(frame, &app)).unwrap();
        for row in 2..=4 {
            assert_eq!(
                terminal
                    .backend()
                    .buffer()
                    .cell((divider as u16 + 1, row))
                    .unwrap()
                    .symbol(),
                if ascii { "|" } else { "│" }
            );
        }
    }
}

#[test]
fn tree_scrollbar_has_static_square_thumb_and_left_arrow_in_separator_gap() {
    for color in [
        crate::config::ColorMode::Always,
        crate::config::ColorMode::Never,
    ] {
        for ascii in [false, true] {
            let mut app = app_with_theme("catppuccin-mocha", color);
            app.config.ui.ascii = ascii;
            let tree = resource_tree_area(Rect::new(0, 0, 50, 16)).unwrap();
            let layout = rendered_tree(&app, tree).unwrap().horizontal;
            let mut terminal = Terminal::new(TestBackend::new(50, 16)).unwrap();
            let left = tree.x + layout.pinned_width as u16;
            let right = left + layout.viewport_width as u16;
            let bottom = tree.bottom() - 1;
            for offset in [0, 4, layout.max_offset()] {
                app.resource_horizontal_scroll = offset;
                terminal.draw(|frame| render(frame, &app)).unwrap();
                let buffer = terminal.backend().buffer();
                let start = buffer.cell((left, bottom)).unwrap();
                let end = buffer.cell((right, bottom)).unwrap();
                assert_eq!(start.symbol(), if ascii { "<" } else { "◀" });
                assert_eq!(end.symbol(), if ascii { ">" } else { "▶" });
                assert_eq!(start.modifier.contains(Modifier::DIM), offset == 0);
                assert_eq!(
                    end.modifier.contains(Modifier::DIM),
                    offset == layout.max_offset()
                );
                let thumb = (left + 1..right)
                    .map(|x| buffer.cell((x, bottom)).unwrap())
                    .find(|cell| cell.symbol() == if ascii { "-" } else { "▪" })
                    .unwrap();
                let track = (left + 1..right)
                    .map(|x| buffer.cell((x, bottom)).unwrap())
                    .find(|cell| cell.symbol() == if ascii { "." } else { "·" })
                    .unwrap();
                assert!(!thumb.modifier.contains(Modifier::BOLD));
                if app.theme.colors_enabled {
                    assert_eq!(thumb.fg, app.theme.palette.subtext1());
                    assert_eq!(track.fg, app.theme.palette.overlay1());
                    assert_ne!(thumb.fg, track.fg);
                } else {
                    assert!(track.modifier.contains(Modifier::DIM));
                }
                let unchanged = buffer.clone();
                terminal.draw(|frame| render(frame, &app)).unwrap();
                assert_eq!(terminal.backend().buffer(), &unchanged);
            }
            let mut wide_terminal = Terminal::new(TestBackend::new(140, 16)).unwrap();
            wide_terminal.draw(|frame| render(frame, &app)).unwrap();
            let wide = wide_terminal.backend().to_string();
            assert!(!wide.contains(['▪', '◀', '▶']));
            // The header row may show `ns:<cluster>`; only the tree rows are checked.
            assert!(wide.lines().skip(1).all(|line| !line.contains('<')));
        }
    }
}

#[test]
fn tree_horizontal_layout_matches_formatted_columns_across_schemas() {
    for (api_version, kind) in [
        ("example.io/v1", "Root"),
        ("pkg.crossplane.io/v1", "Provider"),
    ] {
        let mut app = app();
        let trace = serde_json::json!({"object": {"apiVersion": api_version, "kind": kind, "metadata": {"name": "a-long-resource-name"}}});
        app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap());
        for short in [false, true] {
            app.config.ui.short = short;
            for width in 32..160 {
                let tree = resource_tree_area(Rect::new(0, 0, width, 16)).unwrap();
                let plan = tree_table_plan(&app, tree, &app.visible_shared()).unwrap();
                let layout = plan.horizontal_layout(usize::MAX);
                assert!(layout.pinned_width - 2 <= usize::from(width - 2) * 3 / 5);
                let header = plan.header();
                assert_eq!(
                    header.width() + 1,
                    layout.pinned_width + layout.content_width + layout.right_pinned_width
                );
                for label in ["OBJECT", "STATUS"] {
                    assert!(header.contains(label));
                }
                for label in ["SYNCED LAST", "READY LAST"] {
                    assert_eq!(header.contains(label), !short && kind == "Root");
                }
                app.resource_horizontal_scroll = usize::MAX;
                let rendered = rendered_tree(&app, tree).unwrap();
                assert!(
                    rendered
                        .lines
                        .iter()
                        .all(|line| line.width() <= usize::from(width - 2))
                );
            }
        }
    }
}

#[test]
fn tree_mouse_drag_copies_displayed_text() {
    let mut app = app();
    let area = Rect::new(0, 0, 80, 12);
    let body = tree_body(area);
    let mouse = |kind, column| mouse_at(kind, body.x + column, body.y + 1);

    assert_eq!(
        copied_mouse_text(
            app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), 2), area)
        ),
        None
    );
    assert_eq!(
        copied_mouse_text(
            app.handle_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), 5), area)
        ),
        None
    );
    assert_eq!(
        copied_mouse_text(app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), 5), area)),
        Some("Root".into())
    );
    assert!(app.tree_selection.is_some());
}

#[test]
fn tree_refresh_does_not_interrupt_mouse_selection() {
    for changed in [false, true] {
        let mut app = app();
        let area = Rect::new(0, 0, 80, 12);
        let tree_area = resource_tree_area(area).unwrap();
        let body = tree_body(area);
        let original = rendered_tree(&app, tree_area).unwrap().content;
        let mouse = |kind, column| mouse_at(kind, body.x + column, body.y + 1);
        let snapshot = app.snapshot.as_ref().unwrap().as_ref().clone();

        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), 2), area);
        app.apply_snapshot(snapshot.clone());
        assert!(app.tree_selection.is_some());
        app.handle_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), 5), area);

        let latest = if changed {
            Snapshot::parse(
                br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"renamed"}}}"#,
            )
            .unwrap()
        } else {
            snapshot
        };
        let latest_count = latest.nodes.len();
        app.apply_snapshot(latest);
        assert_eq!(rendered_tree(&app, tree_area).unwrap().content, original);
        let mut terminal = Terminal::new(TestBackend::new(80, 12)).unwrap();
        terminal.draw(|frame| render(frame, &app)).unwrap();
        assert_eq!(
            terminal
                .backend()
                .buffer()
                .cell((body.x + 2, body.y + 1))
                .unwrap()
                .bg,
            app.theme.palette.surface2()
        );

        assert_eq!(
            copied_mouse_text(
                app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), 5), area)
            ),
            Some("Root".into())
        );
        assert!(app.deferred_snapshot.is_none());
        assert_eq!(app.snapshot.as_ref().unwrap().nodes.len(), latest_count);
        assert_eq!(app.tree_selection.is_some(), !changed);
    }
}

#[test]
fn completed_tree_selection_survives_unchanged_refresh() {
    let mut app = app();
    let area = Rect::new(0, 0, 80, 12);
    let body = tree_body(area);
    let mouse = |kind, column| mouse_at(kind, body.x + column, body.y + 1);
    app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), 2), area);
    app.handle_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), 5), area);
    app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), 5), area);
    let selection = app.tree_selection.clone();

    app.apply_snapshot(app.snapshot.as_ref().unwrap().as_ref().clone());

    assert_eq!(app.tree_selection, selection);
    assert!(app.deferred_snapshot.is_none());
}

fn wide_name_snapshot(count: usize) -> Snapshot {
    let children: Vec<_> = (0..count)
        .map(|index| {
            serde_json::json!({"object": {
                "apiVersion": "v1", "kind": "Child", "metadata": {"name": format!("界界-{index}")}
            }})
        })
        .collect();
    let trace = serde_json::json!({
        "object": {"apiVersion": "v1", "kind": "Root", "metadata": {"name": "root"}},
        "children": children
    });
    Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap()
}

fn highlighted_cells(app: &App, area: Rect, row: u16) -> Vec<(u16, String)> {
    let selected = app.theme.text_selection(Style::default());
    let buffer = drawn_buffer(app, area);
    (0..area.width)
        .filter_map(|column| {
            let cell = buffer.cell((column, row)).unwrap();
            (cell.bg == selected.bg.unwrap()).then(|| (column, cell.symbol().to_owned()))
        })
        .collect()
}

#[test]
fn tree_selection_over_wide_characters_survives_refresh_and_clears_on_wheel() {
    let mut app = app();
    app.apply_snapshot(wide_name_snapshot(20));
    let area = Rect::new(0, 0, 80, 10);
    let body = tree_body(area);
    let row = body.y + 2;
    let select_wide_name = |app: &mut App, last_offset: u16| {
        let buffer = drawn_buffer(app, area);
        let first = (body.x..body.right())
            .find(|column| buffer.cell((*column, row)).unwrap().symbol() == "界")
            .unwrap();
        let mouse = |kind, column| mouse_at(kind, column, row);
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), first), area);
        app.handle_mouse(
            mouse(MouseEventKind::Drag(MouseButton::Left), first + last_offset),
            area,
        );
        let copied = copied_mouse_text(app.handle_mouse(
            mouse(MouseEventKind::Up(MouseButton::Left), first + last_offset),
            area,
        ));
        (first, copied)
    };

    let (first, copied) = select_wide_name(&mut app, 3);
    assert_eq!(copied.as_deref(), Some("界界"));
    let both_cells = vec![(first, "界".to_owned()), (first + 2, "界".to_owned())];
    assert_eq!(highlighted_cells(&app, area, row), both_cells);

    let (_, copied) = select_wide_name(&mut app, 1);
    assert_eq!(copied.as_deref(), Some("界"));
    assert_eq!(
        highlighted_cells(&app, area, row),
        vec![(first, "界".to_owned())]
    );

    let (_, copied) = select_wide_name(&mut app, 3);
    assert_eq!(copied.as_deref(), Some("界界"));
    let selection = app.tree_selection.clone();
    app.apply_snapshot(app.snapshot.as_ref().unwrap().as_ref().clone());
    assert_eq!(app.tree_selection, selection);
    assert_eq!(highlighted_cells(&app, area, row), both_cells);

    let wheel = mouse_at(MouseEventKind::ScrollDown, body.x, row);
    app.handle_mouse_events(wheel, 8, area);
    assert!(app.tree_selection.is_none());
    assert!(app.resource_scroll > 0);
    assert!(highlighted_cells(&app, area, row).is_empty());

    let (first, copied) = select_wide_name(&mut app, 3);
    assert_eq!(copied.as_deref(), Some("界界"));
    assert_eq!(
        highlighted_cells(&app, area, row),
        vec![(first, "界".to_owned()), (first + 2, "界".to_owned())]
    );

    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"renamed"}}}"#,
        )
        .unwrap(),
    );
    assert!(app.tree_selection.is_none());
    assert!(highlighted_cells(&app, area, row).is_empty());
}

#[test]
fn clicking_a_checkbox_toggles_that_resource_without_moving_the_cursor() {
    let mut app = app();
    let area = Rect::new(0, 0, 80, 12);
    let body = tree_body(area);
    let click = |app: &mut App, column: u16, row: u16| {
        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Left),
        ] {
            assert!(
                app.handle_mouse(mouse_at(kind, column, row), area,)
                    .is_none()
            );
        }
    };
    // Without marks there is no checkbox column; the click only selects the row.
    click(&mut app, body.x + 1, body.y + 2);
    assert!(app.marked.is_empty());
    assert_eq!(app.selection.visible_index, 1);
    app.set_selection(0);

    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.marked.len(), 1);
    click(&mut app, body.x + 1, body.y + 2);
    assert_eq!(app.marked.len(), 2);
    assert_eq!(app.selection.visible_index, 0);
    assert!(app.tree_selection.is_none());
    click(&mut app, body.x + 1, body.y + 2);
    assert_eq!(app.marked.len(), 1);
    click(&mut app, body.x + 1, body.y + 1);
    assert!(app.marked.is_empty());

    // Outside the checkbox cells a click still just selects the row.
    key(&mut app, KeyCode::Char(' '));
    click(&mut app, body.x + 6, body.y + 2);
    assert_eq!(app.marked.len(), 1);
    assert_eq!(app.selection.visible_index, 1);
}

#[test]
fn ctrl_j_and_ctrl_k_page_while_plain_j_and_k_move_one_row() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    press(&mut app, KeyCode::Char('j'), area);
    assert_eq!(app.selection.visible_index, 1);
    press(&mut app, KeyCode::Char('k'), area);
    assert_eq!(app.selection.visible_index, 0);
    // A page is larger than this two-row tree, so paging reaches the last/first row.
    ctrl(&mut app, 'j', area);
    assert_eq!(app.selection.visible_index, 1);
    ctrl(&mut app, 'k', area);
    assert_eq!(app.selection.visible_index, 0);
    // Ctrl+J is not Enter: no details or modal opens.
    assert!(app.modal.is_none());
}

#[test]
fn ctrl_j_and_ctrl_k_page_a_longer_tree_by_the_page_size() {
    let mut app = app();
    let children = (0..40)
        .map(|index| {
            format!(
                r#"{{"object":{{"apiVersion":"v1","kind":"Child","metadata":{{"name":"c{index}"}}}}}}"#
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let trace = format!(
        r#"{{"object":{{"apiVersion":"v1","kind":"Root","metadata":{{"name":"root"}}}},"children":[{children}]}}"#
    );
    app.apply_snapshot(Snapshot::parse(trace.as_bytes()).unwrap());
    let area = Rect::new(0, 0, 100, 20);
    let page = usize::from(area.height - 6);
    ctrl(&mut app, 'j', area);
    assert_eq!(app.selection.visible_index, page);
    ctrl(&mut app, 'k', area);
    assert_eq!(app.selection.visible_index, 0);
}

#[test]
fn drill_in_without_the_trace_executable_reports_and_stays() {
    let mut app = overview_app();
    app.config.trace.program = "definitely-not-a-crossplane-binary".into();
    select_named(&mut app, "old");
    assert!(matches!(key(&mut app, KeyCode::Char('t')), UiAction::None));
    assert_eq!(app.screen, Screen::Overview);
    assert!(
        app.status.contains("was not found in PATH"),
        "{}",
        app.status
    );
}

#[test]
fn toggling_upgradable_keeps_a_surviving_selection_else_selects_the_first_row() {
    let mut app = overview_app();
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char('v'));
    assert_eq!(app.selected_node().unwrap().identity.name, "old");
    key(&mut app, KeyCode::Char('v'));
    select_named(&mut app, "new");
    key(&mut app, KeyCode::Char('v'));
    assert_eq!(app.selection.visible_index, 0);
}

#[test]
fn rows_new_to_a_refresh_follow_the_current_level() {
    let cases = [
        (screen::Expansion::Default, false),
        (screen::Expansion::Expanded, true),
    ];
    for (level, fresh_children_visible) in cases {
        let mut app = managed_overview_app();
        app.overview.as_mut().unwrap().expansion = level;
        app.collapsed.clear();
        reload_managed(&mut app, true);
        let names = visible_names(&app);
        assert!(names.contains(&"fresh".to_owned()), "{level:?}");
        assert_eq!(
            names.contains(&"fresh-mr".to_owned()),
            fresh_children_visible,
            "{level:?}"
        );
    }
    let mut app = managed_overview_app();
    app.overview.as_mut().unwrap().expansion = screen::Expansion::Collapsed;
    app.collapsed.clear();
    app.overview.as_mut().unwrap().seen.clear();
    reload_managed(&mut app, true);
    assert_eq!(visible_names(&app), ["[XApp]", "[XDb]"]);
    reload_managed(&mut app, false);
    assert_eq!(
        visible_names(&app),
        ["[XApp]", "[XDb]"],
        "a refresh keeps the level"
    );
}

#[test]
fn a_node_the_user_expanded_stays_expanded_across_refreshes_and_new_nodes_collapse() {
    let mut app = managed_overview_app();
    select_named(&mut app, "mid");
    key(&mut app, KeyCode::Right);
    assert!(visible_names(&app).contains(&"bucket-deep".to_owned()));
    reload_managed(&mut app, false);
    assert!(visible_names(&app).contains(&"bucket-deep".to_owned()));
    reload_managed(&mut app, true);
    let names = visible_names(&app);
    assert!(names.contains(&"bucket-deep".to_owned()));
    assert!(names.contains(&"fresh".to_owned()));
    assert!(
        !names.contains(&"fresh-mr".to_owned()),
        "new nested nodes collapse"
    );
}

#[test]
fn the_plan_cache_keys_on_the_column_set() {
    let mut app = overview_app();
    let area = Rect::new(0, 0, 150, 30);
    let visible = app.visible_shared();
    let tree = app.tree_area(area).unwrap();
    let overview = tree_table_plan(&app, tree, &visible).unwrap();
    assert!(overview.header().contains("NAMESPACE"));
    app.screen = Screen::Trace;
    let trace = tree_table_plan(&app, tree, &visible).unwrap();
    assert!(!Arc::ptr_eq(&overview, &trace));
    assert!(trace.header().contains("GROUP"));
}
