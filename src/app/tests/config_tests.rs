use super::*;

fn app_from_config_file(source: &str) -> (tempfile::TempDir, PathBuf, App) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    std::fs::write(&path, source).unwrap();
    let cli = Cli::parse_from(["xpdelve", "--config", path.to_str().unwrap(), "Root/root"]);
    let config = Config::load(&cli).unwrap();
    let theme = Theme::resolve(&config.skin, config.ui.color).unwrap();
    let app = App::new("Root/root".into(), config, path.clone(), &cli, theme);
    (directory, path, app)
}

fn skin_picker_fixture(source: &str) -> (tempfile::TempDir, PathBuf, App) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("xpdelve/config.toml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, source).unwrap();
    let mut app = app();
    app.config_path = path.clone();
    app.modal = Some(Modal::SkinPicker {
        selected: 0,
        original: app.theme.clone(),
    });
    (directory, path, app)
}

fn assert_header_matches_layout(plan: &TablePlan) {
    let layout = plan.horizontal_layout(0);
    assert_eq!(
        plan.header().width() + 1,
        layout.pinned_width + layout.content_width + layout.right_pinned_width
    );
}

#[test]
fn ascii_tree_uses_fixed_width_disclosure_indicators() {
    let mut app = app();
    app.config.ui.ascii = true;

    let expanded = rendered_tree(&app, Rect::new(0, 0, 100, 16)).unwrap();
    assert!(expanded.lines[1].starts_with("- Root/root"));
    assert!(expanded.lines[2].starts_with("`--- Child/child"));

    app.collapse_or_parent();
    let collapsed = rendered_tree(&app, Rect::new(0, 0, 100, 16)).unwrap();
    assert!(collapsed.lines[1].starts_with("+ Root/root"));
    assert_eq!(
        expanded.lines[1].find("Root/root"),
        collapsed.lines[1].find("Root/root")
    );
}

#[test]
fn reload_configuration_preserves_command_line_overrides_and_filters() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    std::fs::write(&path, "[skin]\nname = 'nord'\n").unwrap();
    let cli = Cli::parse_from([
        "xpdelve",
        "--config",
        path.to_str().unwrap(),
        "--readonly",
        "--short",
        "--cmd",
        "custom-trace --json",
        "--trace-interval",
        "8",
        "--no-watch",
        "Root/root",
    ]);
    let config = Config::load(&cli).unwrap();
    let theme = Theme::resolve(&config.skin, config.ui.color).unwrap();
    let mut app = App::new("Root/root".into(), config, path.clone(), &cli, theme);
    app.filter = "child".into();
    app.kind_filter = Some(resource_kind("", "Child"));
    app.health_filter = HealthFilter::Unhealthy;
    app.show_logical_name = false;
    std::fs::write(
        path,
        "read_only = false\n[trace]\nprogram = 'other-trace'\ninterval_seconds = 20\n[ui]\nshort = false\n[skin]\nname = 'nord'\n",
    )
    .unwrap();

    app.reload_config();

    assert_eq!(app.status, "Configuration reloaded");
    assert!(app.config.read_only);
    assert!(app.config.ui.short);
    assert_eq!(app.config.trace.program, "custom-trace");
    assert_eq!(app.config.trace.args, ["--json"]);
    assert_eq!(app.config.interval(), Duration::from_secs(8));
    assert!(app.cli.no_watch);
    assert_eq!(app.filter, "child");
    assert_eq!(app.kind_filter, Some(resource_kind("", "Child")));
    assert_eq!(app.health_filter, HealthFilter::Unhealthy);
    assert!(!app.show_logical_name);
}

#[test]
fn reload_configuration_rejects_invalid_or_missing_files_without_changing_settings() {
    let directory = tempfile::tempdir().unwrap();
    let mut app = app();
    app.config_path = directory.path().join("config.toml");
    for source in [
        "invalid toml",
        "schema_version = 2",
        "[trace]\ninterval_seconds = 0",
        "[ui]\nascii = true\n[skin]\nname = 'unknown-theme'",
        "[[extra_columns.Root]]\nname = 'NAME'\npath = 'invalid'",
    ] {
        std::fs::write(&app.config_path, source).unwrap();
        app.reload_config();
        assert_eq!(app.status, "Could not reload configuration");
        assert!(matches!(app.modal, Some(Modal::Text {
            kind: ContentKind::SmallError,
            ref content,
            ..
        }) if !content.is_empty()));
        assert_eq!(app.config.interval(), Duration::from_secs(5));
        assert!(!app.config.ui.ascii);
        assert_eq!(app.theme.resolved_name, "catppuccin-mocha");
        assert!(app.config.extra_columns.is_empty());
    }
    app.config_path = directory.path().join("missing.toml");
    app.reload_config();
    assert!(matches!(app.modal, Some(Modal::Text {
        kind: ContentKind::SmallError,
        ref content,
        ..
    }) if content.contains("configuration file does not exist")));
    assert_eq!(app.theme.resolved_name, "catppuccin-mocha");
}

#[tokio::test]
async fn configuration_reload_updates_the_refresh_timer_only_when_interval_changes() {
    let mut refresh = time::interval(Duration::from_secs(5));
    crate::app::runtime::update_refresh_interval(&mut refresh, Duration::from_secs(12));
    assert_eq!(refresh.period(), Duration::from_secs(12));
    assert_eq!(
        refresh.missed_tick_behavior(),
        time::MissedTickBehavior::Skip
    );
    // An unchanged interval must not postpone the existing refresh deadline.
    refresh.reset_at(time::Instant::now());
    crate::app::runtime::update_refresh_interval(&mut refresh, Duration::from_secs(12));
    assert!(
        time::timeout(Duration::from_millis(100), refresh.tick())
            .await
            .is_ok()
    );
}

#[test]
fn skin_picker_opens_on_the_current_skin() {
    let mut app = app();
    let index = crate::theme::BUILTIN_NAMES.len() - 1;
    app.preview_skin(crate::theme::BUILTIN_NAMES[index]);
    app.open_palette();
    app.input = "skin".into();
    press(&mut app, KeyCode::Enter, Rect::new(0, 0, 100, 24));
    assert!(matches!(app.modal, Some(Modal::SkinPicker { selected, .. }) if selected == index));
}

#[test]
fn selecting_a_skin_applies_and_persists_it() {
    let (_directory, path, mut app) = skin_picker_fixture(
        "# preserved\nschema_version = 1\n\n[skin]\nname = 'catppuccin-mocha'\n",
    );
    let area = Rect::new(0, 0, 100, 24);

    press(&mut app, KeyCode::Down, area);
    assert_eq!(app.theme.resolved_name, "catppuccin-latte");
    assert_eq!(app.config.skin.name.as_deref(), Some("catppuccin-mocha"));
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("catppuccin-mocha")
    );
    press(&mut app, KeyCode::Enter, area);

    assert!(app.modal.is_none());
    assert_eq!(app.theme.resolved_name, "catppuccin-latte");
    assert_eq!(app.config.skin.name.as_deref(), Some("catppuccin-latte"));
    assert_eq!(app.status, "Skin: catppuccin-latte");
    let saved = std::fs::read_to_string(path).unwrap();
    assert!(saved.contains("# preserved"));
    assert!(saved.contains("name = \"catppuccin-latte\""));
}

#[test]
fn cancelling_a_skin_preview_restores_the_original_theme_without_saving() {
    let source = "schema_version = 1\n\n[skin]\nname = 'catppuccin-mocha'\n";
    let (_directory, path, mut app) = skin_picker_fixture(source);
    let original = app.theme.resolved_name.clone();
    let area = Rect::new(0, 0, 100, 24);

    press(&mut app, KeyCode::Down, area);
    assert_ne!(app.theme.resolved_name, original);
    press(&mut app, KeyCode::Esc, area);

    assert!(app.modal.is_none());
    assert_eq!(app.theme.resolved_name, original);
    assert_eq!(std::fs::read_to_string(path).unwrap(), source);
}

#[test]
fn extra_columns_union_is_aligned_before_status_in_both_table_modes() {
    let mut app = app_with_extra_columns();
    for short in [false, true] {
        app.config.ui.short = short;
        let area = Rect::new(0, 0, 240, 20);
        let rendered = rendered_tree(&app, resource_tree_area(area).unwrap()).unwrap();
        let header = &rendered.lines[0];
        let value = header[..header.find("VALUE").unwrap()].width();
        let child = header[..header.find("CHILD ONLY").unwrap()].width();
        let flag = header[..header.find("FLAG").unwrap()].width();
        let status = header[..header.find("STATUS").unwrap()].width();
        assert!(value < child && child < flag && flag < status);
        assert_eq!(child - value, 14);
        assert_eq!(
            horizontal_slice(&rendered.lines[1], value, 12).trim(),
            "workspace"
        );
        assert_eq!(
            horizontal_slice(&rendered.lines[2], value, 12).trim(),
            "child"
        );
        assert_eq!(horizontal_slice(&rendered.lines[1], child, 10).trim(), "-");
        assert_eq!(horizontal_slice(&rendered.lines[2], flag, 4).trim(), "-");
        assert_eq!(header.contains("LAST"), !short);
        let plan = tree_table_plan(
            &app,
            resource_tree_area(area).unwrap(),
            &app.visible_shared(),
        )
        .unwrap();
        assert_header_matches_layout(&plan);
        let backend = TestBackend::new(240, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| render(frame, &app)).unwrap();
        assert!(terminal.backend().to_string().contains("workspace"));
    }
}

#[test]
fn extra_columns_follow_collapse_kind_filter_and_refresh() {
    let mut app = app_with_extra_columns();
    let area = Rect::new(0, 0, 240, 20);
    let tree = resource_tree_area(area).unwrap();
    press(&mut app, KeyCode::Left, area);
    assert!(!rendered_tree(&app, tree).unwrap().lines[0].contains("CHILD ONLY"));
    press(&mut app, KeyCode::Right, area);
    assert!(rendered_tree(&app, tree).unwrap().lines[0].contains("CHILD ONLY"));
    type_keys(&mut app, ":ch", area);
    press(&mut app, KeyCode::Enter, area);
    let filtered = rendered_tree(&app, tree).unwrap();
    assert!(filtered.lines[0].contains("CHILD ONLY"));
    assert!(!filtered.lines[0].contains("FLAG"));
    press(&mut app, KeyCode::Esc, area);
    app.apply_snapshot(Snapshot::parse(br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"},"status":{"value":"updated","enabled":false}}}"#).unwrap());
    let refreshed = rendered_tree(&app, tree).unwrap();
    assert!(refreshed.lines[1].contains("updated"));
    assert!(refreshed.lines[1].contains("false"));
    assert!(!refreshed.lines[0].contains("CHILD ONLY"));
}

#[test]
fn extra_columns_scroll_with_the_table_while_objects_remain_pinned() {
    let mut app = app_with_extra_columns();
    let area = Rect::new(0, 0, 60, 20);
    let tree = resource_tree_area(area).unwrap();
    let before = rendered_tree(&app, tree).unwrap();
    for _ in 0..100 {
        press(&mut app, KeyCode::Char('l'), area);
    }
    let after = rendered_tree(&app, tree).unwrap();
    assert_eq!(after.horizontal.offset, after.horizontal.max_offset());
    assert!(after.lines[0].contains("STATUS"));
    assert!(after.lines[0].contains("FLAG"));
    assert_eq!(
        horizontal_slice(&before.lines[1], 0, before.horizontal.pinned_width),
        horizontal_slice(&after.lines[1], 0, after.horizontal.pinned_width)
    );
}

#[test]
fn extra_columns_work_in_package_tables() {
    let mut app = app();
    app.config.extra_columns = toml::from_str::<Config>(
        "[[extra_columns.\"Provider.pkg.crossplane.io\"]]\nname='PACKAGE'\npath='/spec/package'",
    )
    .unwrap()
    .extra_columns;
    app.apply_snapshot(Snapshot::parse(br#"{"object":{"apiVersion":"pkg.crossplane.io/v1","kind":"Provider","metadata":{"name":"provider"},"spec":{"package":"example:v1"}}}"#).unwrap());
    for short in [false, true] {
        app.config.ui.short = short;
        let area = Rect::new(0, 0, 240, 20);
        let rendered = rendered_tree(&app, resource_tree_area(area).unwrap()).unwrap();
        let header = &rendered.lines[0];
        assert!(header.find("PACKAGE").unwrap() < header.find("STATUS").unwrap());
        assert!(rendered.lines[1].contains("example:v1"));
        assert!(header.contains("INSTALLED"));
        assert!(header.contains("HEALTHY"));
        assert!(!header.contains("GROUP"));
        let plan = tree_table_plan(
            &app,
            resource_tree_area(area).unwrap(),
            &app.visible_shared(),
        )
        .unwrap();
        assert_header_matches_layout(&plan);
    }
}

#[test]
fn extra_columns_follow_exclusions_and_do_not_change_when_scrolling_vertically() {
    let mut app = app_with_extra_columns();
    let mut trace = serde_json::json!({
        "object": {"apiVersion":"v1", "kind":"Root", "metadata":{"name":"root"}},
        "children": []
    });
    let children = trace["children"].as_array_mut().unwrap();
    for index in 0..15 {
        children.push(serde_json::json!({"object":{"apiVersion":"v1", "kind":"Other", "metadata":{"name":format!("other-{index}")}}}));
    }
    children.push(serde_json::json!({"object":{"apiVersion":"v1", "kind":"Child", "metadata":{"name":"child"}}}));
    app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap());
    let area = Rect::new(0, 0, 240, 12);
    let tree = resource_tree_area(area).unwrap();
    let before = rendered_tree(&app, tree).unwrap();
    assert!(before.lines[0].contains("CHILD ONLY"));
    assert!(
        !before
            .lines
            .iter()
            .skip(1)
            .any(|line| line.contains("Child/child"))
    );
    for _ in 0..20 {
        press(&mut app, KeyCode::Char('j'), area);
    }
    let after = rendered_tree(&app, tree).unwrap();
    assert_eq!(before.lines[0], after.lines[0]);
    assert!(after.lines.iter().any(|line| line.contains("Child/child")));
    type_keys(&mut app, ":exclude", area);
    press(&mut app, KeyCode::Enter, area);
    press(&mut app, KeyCode::Char(' '), area);
    press(&mut app, KeyCode::Enter, area);
    assert!(app.excluded_kinds.contains(&resource_kind("", "Child")));
    let excluded = rendered_tree(&app, tree).unwrap();
    assert!(!excluded.lines[0].contains("CHILD ONLY"));
    assert!(excluded.lines[0].contains("FLAG"));
}

#[test]
fn extra_columns_truncate_unicode_by_display_width() {
    let mut app = app();
    app.config.extra_columns = toml::from_str::<Config>("[[extra_columns.Root]]\nname='文字'\npath='/status/value'\nwidth=6\n[[extra_columns.Root]]\nname='NEXT'\npath='/metadata/name'").unwrap().extra_columns;
    app.apply_snapshot(Snapshot::parse("{\"object\":{\"apiVersion\":\"v1\",\"kind\":\"Root\",\"metadata\":{\"name\":\"root\"},\"status\":{\"value\":\"界界界界\"}}}".as_bytes()).unwrap());
    let area = Rect::new(0, 0, 240, 20);
    let rendered = rendered_tree(&app, resource_tree_area(area).unwrap()).unwrap();
    let header = &rendered.lines[0];
    let value = header[..header.find("文字").unwrap()].width();
    let next = header[..header.find("NEXT").unwrap()].width();
    assert_eq!(next - value, 8);
    assert_eq!(horizontal_slice(&rendered.lines[1], value, 6), "界界… ");
    assert_eq!(horizontal_slice(&rendered.lines[1], next, 4), "root");
}

#[test]
fn unmatched_extra_columns_preserve_existing_table_rendering() {
    let mut app = app();
    let area = Rect::new(0, 0, 240, 20);
    let tree = resource_tree_area(area).unwrap();
    let before = rendered_tree(&app, tree).unwrap();
    app.config.extra_columns = toml::from_str::<Config>(
        "[[extra_columns.\"Widget.example.org\"]]\nname='VALUE'\npath='/status/value'",
    )
    .unwrap()
    .extra_columns;
    let after = rendered_tree(&app, tree).unwrap();
    assert_eq!(before.lines, after.lines);
    assert_eq!(
        before.horizontal.content_width,
        after.horizontal.content_width
    );
}

#[test]
fn logical_name_is_the_first_scrollable_column_in_all_table_modes() {
    for (api_version, kind) in [
        ("example.io/v1", "Root"),
        ("pkg.crossplane.io/v1", "Provider"),
    ] {
        let mut app = app();
        app.show_logical_name = true;
        let logical_name = "composed-界界-resource";
        let trace = serde_json::json!({
            "object": {
                "apiVersion": api_version,
                "kind": kind,
                "metadata": {"name": "root"}
            },
            "children": [{"object": {
                "apiVersion": "v1",
                "kind": "Child",
                "metadata": {
                    "name": "child",
                    "annotations": {"crossplane.io/composition-resource-name": logical_name}
                }
            }}]
        });
        app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap());
        for short in [false, true] {
            app.config.ui.short = short;
            for ascii in [false, true] {
                app.config.ui.ascii = ascii;
                let tree = resource_tree_area(Rect::new(0, 0, 240, 16)).unwrap();
                let rendered = rendered_tree(&app, tree).unwrap();
                let start = rendered.horizontal.pinned_width;
                assert_eq!(
                    horizontal_slice(&rendered.lines[0], start, "LOGICAL NAME".len()),
                    "LOGICAL NAME"
                );
                assert_eq!(
                    horizontal_slice(&rendered.lines[1], start, logical_name.width()).trim(),
                    "-"
                );
                assert_eq!(
                    horizontal_slice(&rendered.lines[2], start, logical_name.width()),
                    logical_name
                );
                let plan = tree_table_plan(&app, tree, &app.visible_shared()).unwrap();
                assert_header_matches_layout(&plan);
                let narrow = resource_tree_area(Rect::new(0, 0, 50, 16)).unwrap();
                let before = rendered_tree(&app, narrow).unwrap();
                app.resource_horizontal_scroll = 4;
                let after = rendered_tree(&app, narrow).unwrap();
                assert_eq!(
                    horizontal_slice(&after.lines[0], after.horizontal.pinned_width, 7),
                    "CAL NAM"
                );
                assert_eq!(
                    horizontal_slice(&before.lines[2], 0, before.horizontal.pinned_width),
                    horizontal_slice(&after.lines[2], 0, after.horizontal.pinned_width)
                );
                app.resource_horizontal_scroll = 0;
            }
        }
    }
}

#[test]
fn logical_name_visibility_uses_config_and_reload_applies_changed_values() {
    let (_directory, path, mut app) = app_from_config_file("[ui]\nshow_logical_name = false\n");
    let trace = br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}}}"#;
    app.apply_snapshot(Snapshot::parse(trace).unwrap());
    let area = Rect::new(0, 0, 240, 16);
    let tree = resource_tree_area(area).unwrap();
    assert!(!app.show_logical_name);
    assert!(!rendered_tree(&app, tree).unwrap().lines[0].contains("LOGICAL NAME"));

    shift(&mut app, 'L', area);
    assert!(app.show_logical_name);
    app.reload_config();
    assert!(app.show_logical_name);
    assert!(!app.config.ui.show_logical_name);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[ui]\nshow_logical_name = false\n"
    );

    std::fs::write(&path, "[ui]\nshow_logical_name = true\n").unwrap();
    app.reload_config();
    assert!(app.show_logical_name);

    // Reloading a changed setting takes precedence over the session toggle.
    std::fs::write(&path, "[ui]\nshow_logical_name = false\n").unwrap();
    app.reload_config();
    assert!(!app.show_logical_name);
    shift(&mut app, 'L', area);
    assert!(app.show_logical_name);
    std::fs::write(&path, "[ui]\nshow_logical_name = true\n").unwrap();
    app.reload_config();
    assert!(app.show_logical_name);

    std::fs::write(&path, "[ui]\nshow_logical_name = false\n").unwrap();
    app.reload_config();
    assert!(!app.show_logical_name);
    std::fs::write(&path, "[ui]\nshort = true\n").unwrap();
    app.reload_config();
    assert!(!app.show_logical_name);
    assert!(!rendered_tree(&app, tree).unwrap().lines[0].contains("LOGICAL NAME"));
}

#[test]
fn logical_name_toggle_removes_the_column_and_preserves_pinned_regions() {
    for (api_version, kind) in [
        ("example.io/v1", "Root"),
        ("pkg.crossplane.io/v1", "Provider"),
    ] {
        for short in [false, true] {
            for ascii in [false, true] {
                let mut app = app();
                app.show_logical_name = true;
                let trace = serde_json::json!({"object": {
                    "apiVersion": api_version, "kind": kind,
                    "metadata": {"name": "root", "annotations": {
                        "crossplane.io/composition-resource-name": "logical-resource"
                    }}
                }});
                app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap());
                app.config.ui.short = short;
                app.config.ui.ascii = ascii;
                let area = Rect::new(0, 0, 240, 16);
                let tree = resource_tree_area(area).unwrap();
                let before = rendered_tree(&app, tree).unwrap();
                assert!(app.show_logical_name);
                assert!(before.lines[0].contains("LOGICAL NAME"));
                shift(&mut app, 'L', area);
                let hidden = rendered_tree(&app, tree).unwrap();
                assert!(!app.show_logical_name);
                assert!(!hidden.lines[0].contains("LOGICAL NAME"));
                assert!(!hidden.lines[1].contains("logical-resource"));
                assert_eq!(
                    before.horizontal.content_width - hidden.horizontal.content_width,
                    "logical-resource".len() + 2
                );
                let plan = tree_table_plan(&app, tree, &app.visible_shared()).unwrap();
                assert_header_matches_layout(&plan);
                let right = hidden.horizontal.pinned_width + hidden.horizontal.viewport_width;
                let pinned = hidden.horizontal.pinned_width;
                let right_pinned = hidden.horizontal.right_pinned_width;
                assert_pinned_regions_match(
                    &before.lines,
                    &hidden.lines,
                    pinned,
                    right,
                    right_pinned,
                );
                app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap());
                assert!(!app.show_logical_name);
                assert_eq!(rendered_tree(&app, tree).unwrap().lines, hidden.lines);
                press(&mut app, KeyCode::Char('L'), area);
                assert!(app.show_logical_name);
                assert_eq!(rendered_tree(&app, tree).unwrap().lines, before.lines);
            }
        }
    }
}

#[test]
fn logical_name_toggle_clamps_horizontal_scroll_without_changing_selection() {
    let mut app = app();
    app.show_logical_name = true;
    let area = Rect::new(0, 0, 50, 16);
    let tree = resource_tree_area(area).unwrap();
    press(&mut app, KeyCode::Char('j'), area);
    let selected = app.selected_node().unwrap().identity.clone();
    app.resource_horizontal_scroll = usize::MAX;
    app.clamp_tree_horizontal_scroll(area);
    let before = app.resource_horizontal_scroll;
    shift(&mut app, 'L', area);
    let hidden = rendered_tree(&app, tree).unwrap();
    assert_eq!(
        app.resource_horizontal_scroll,
        hidden.horizontal.max_offset()
    );
    assert!(app.resource_horizontal_scroll < before);
    assert_eq!(app.selected_node().unwrap().identity, selected);
    let offset = app.resource_horizontal_scroll;
    shift(&mut app, 'L', area);
    assert_eq!(app.resource_horizontal_scroll, offset);
    press(&mut app, KeyCode::Char('l'), area);
    assert!(app.show_logical_name);
    assert_eq!(app.resource_horizontal_scroll, offset + 4);
}

#[test]
fn external_name_column_order_and_toggle_preserve_pinned_regions_in_all_modes() {
    for (api_version, kind) in [
        ("example.io/v1", "Root"),
        ("pkg.crossplane.io/v1", "Provider"),
    ] {
        for short in [false, true] {
            for ascii in [false, true] {
                let mut app = app();
                let external = "external-界界-resource";
                let trace = serde_json::json!({"object": {
                    "apiVersion": api_version, "kind": kind,
                    "metadata": {"name": "root", "annotations": {
                        "crossplane.io/composition-resource-name": "logical-resource",
                        "crossplane.io/external-name": external
                    }}
                }, "children": [{"object": {
                    "apiVersion": "v1", "kind": "Secret", "metadata": {"name": "child"}
                }}]});
                let bytes = serde_json::to_vec(&trace).unwrap();
                app.apply_snapshot(Snapshot::parse(&bytes).unwrap());
                app.config.ui.short = short;
                app.config.ui.ascii = ascii;
                let area = Rect::new(0, 0, 240, 16);
                let tree = resource_tree_area(area).unwrap();
                let hidden = rendered_tree(&app, tree).unwrap();
                assert!(!hidden.lines[0].contains("LOGICAL NAME"));
                assert!(!hidden.lines[0].contains("EXTERNAL NAME"));
                shift(&mut app, 'X', area);
                assert!(app.show_external_name);
                assert!(!app.show_logical_name);
                let shown = rendered_tree(&app, tree).unwrap();
                let start = shown.horizontal.pinned_width;
                assert_eq!(
                    horizontal_slice(&shown.lines[0], start, 13),
                    "EXTERNAL NAME"
                );
                assert_eq!(
                    horizontal_slice(&shown.lines[1], start, external.width()),
                    external
                );
                assert_eq!(
                    horizontal_slice(&shown.lines[2], start, external.width()).trim(),
                    "-"
                );
                assert_eq!(
                    shown.horizontal.content_width - hidden.horizontal.content_width,
                    external.width() + 2
                );
                let right = start + shown.horizontal.viewport_width;
                assert_pinned_regions_match(&hidden.lines, &shown.lines, start, right, 9);
                app.apply_snapshot(Snapshot::parse(&bytes).unwrap());
                assert_eq!(rendered_tree(&app, tree).unwrap().lines, shown.lines);
                shift(&mut app, 'L', area);
                let plan = tree_table_plan(&app, tree, &app.visible_shared()).unwrap();
                let header = plan.header();
                assert!(
                    header.find("LOGICAL NAME").unwrap() < header.find("EXTERNAL NAME").unwrap()
                );
                assert_header_matches_layout(&plan);
                press(&mut app, KeyCode::Char('X'), area);
                assert!(!app.show_external_name);
                assert!(app.show_logical_name);
            }
        }
    }
}

#[test]
fn external_name_visibility_uses_config_and_reload_applies_only_changed_values() {
    let (_directory, path, mut app) = app_from_config_file("[ui]\nshow_external_name = true\n");
    let area = Rect::new(0, 0, 100, 16);
    assert!(app.show_external_name);
    assert!(!app.show_logical_name);
    shift(&mut app, 'X', area);
    assert!(!app.show_external_name);
    app.reload_config();
    assert!(!app.show_external_name);
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[ui]\nshow_external_name = true\n"
    );
    std::fs::write(&path, "[ui]\nshow_external_name = false\n").unwrap();
    app.reload_config();
    assert!(!app.show_external_name);
    std::fs::write(&path, "[ui]\nshow_external_name = true\n").unwrap();
    app.reload_config();
    assert!(app.show_external_name);
    std::fs::write(&path, "[ui]\nshort = true\n").unwrap();
    app.reload_config();
    assert!(!app.show_external_name);
}

#[test]
fn status_has_one_reserved_space_before_the_right_border() {
    for (api_version, kind, status) in [
        ("example.io/v1", "Root", "Creating"),
        ("pkg.crossplane.io/v1", "Provider", "HealthyPackageRevision"),
        (
            "example.io/v1",
            "Root",
            "A very long successful status that needs truncation",
        ),
    ] {
        let mut app = app();
        let trace = serde_json::json!({"object":{"apiVersion":api_version,"kind":kind,"metadata":{"name":"root"}}});
        let mut snapshot = Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap();
        Arc::make_mut(&mut snapshot.nodes)[0].status = status.into();
        app.apply_snapshot(snapshot);
        for width in [32, 50, 100, 240] {
            let mut terminal = Terminal::new(TestBackend::new(width, 16)).unwrap();
            terminal.draw(|frame| render(frame, &app)).unwrap();
            let buffer = terminal.backend().buffer();
            assert_eq!(buffer.cell((width - 2, 3)).unwrap().symbol(), " ");
            assert_ne!(buffer.cell((width - 3, 3)).unwrap().symbol(), " ");
            let rendered = rendered_tree(
                &app,
                resource_tree_area(Rect::new(0, 0, width, 16)).unwrap(),
            )
            .unwrap();
            assert_eq!(rendered.lines[1].width(), usize::from(width - 2));
            assert!(rendered.lines[0].ends_with(' '));
            assert!(rendered.lines[1].ends_with(' '));
        }
    }
}

fn assert_divider_style(
    app: &App,
    buffer: &Buffer,
    divider: u16,
    status_divider: u16,
    rows: std::ops::RangeInclusive<u16>,
) {
    let ascii = app.config.ui.ascii;
    for row in rows {
        let cell = buffer.cell((divider, row)).unwrap();
        let status_cell = buffer.cell((status_divider, row)).unwrap();
        assert_eq!(cell.symbol(), if ascii { "|" } else { "│" });
        assert_eq!(status_cell.symbol(), cell.symbol());
        assert_eq!(status_cell.fg, cell.fg);
        assert_eq!(status_cell.bg, cell.bg);
        assert_eq!(status_cell.modifier, cell.modifier);
        if app.theme.colors_enabled {
            assert_eq!(cell.fg, app.theme.palette.overlay1());
        } else {
            assert_eq!(cell.fg, Color::Reset);
            assert!(cell.modifier.contains(Modifier::DIM));
        }
    }
}

#[test]
fn tree_divider_uses_subtle_style_and_follows_row_and_text_selection() {
    for color in [
        crate::config::ColorMode::Always,
        crate::config::ColorMode::Never,
    ] {
        for ascii in [false, true] {
            let mut app = app_with_theme("catppuccin-mocha", color);
            app.config.ui.ascii = ascii;
            let mut snapshot = app.snapshot.as_ref().unwrap().as_ref().clone();
            Arc::make_mut(&mut snapshot.nodes)[1].health = crate::model::Health::Unhealthy;
            app.apply_snapshot(snapshot);
            let tree = resource_tree_area(Rect::new(0, 0, 50, 16)).unwrap();
            let layout = rendered_tree(&app, tree).unwrap().horizontal;
            let divider = tree.x + 1 + layout.pinned_width as u16 - 2;
            let status_divider = tree.x + 1 + (layout.pinned_width + layout.viewport_width) as u16;
            let mut terminal = Terminal::new(TestBackend::new(50, 16)).unwrap();
            terminal.draw(|frame| render(frame, &app)).unwrap();
            let buffer = terminal.backend().buffer();
            assert_divider_style(&app, buffer, divider, status_divider, 2..=4);
            let selected = buffer.cell((divider, 3)).unwrap();
            assert_eq!(selected.bg, buffer.cell((divider - 1, 3)).unwrap().bg);
            assert_eq!(
                selected.modifier.contains(Modifier::REVERSED),
                !app.theme.colors_enabled
            );
            assert_eq!(
                buffer.cell((divider - 1, 4)).unwrap().fg,
                app.theme
                    .health(crate::model::Health::Unhealthy)
                    .fg
                    .unwrap_or(Color::Reset)
            );
            let rendered = rendered_tree(&app, tree).unwrap();
            let symbol = if ascii { "|" } else { "│" };
            let start = rendered.lines[0].len() + 1 + rendered.lines[1].find(symbol).unwrap();
            let point = SelectionPoint {
                start,
                end: start + symbol.len(),
            };
            app.tree_selection = Some(TreeSelection {
                text: TextSelection {
                    anchor: point,
                    focus: point,
                    dragged: true,
                },
                content: rendered.content,
                area: tree,
                selecting: false,
            });
            terminal.draw(|frame| render(frame, &app)).unwrap();
            let highlighted = terminal.backend().buffer().cell((divider, 3)).unwrap();
            if app.theme.colors_enabled {
                assert_eq!(highlighted.bg, app.theme.palette.surface2());
                assert_eq!(highlighted.fg, app.theme.palette.text());
            } else {
                assert!(!highlighted.modifier.contains(Modifier::REVERSED));
                assert!(highlighted.modifier.contains(Modifier::UNDERLINED));
            }
        }
    }
}

#[test]
fn selected_row_style_follows_theme_and_color_mode() {
    for (name, color) in [
        ("catppuccin-mocha", crate::config::ColorMode::Always),
        ("catppuccin-latte", crate::config::ColorMode::Always),
        ("catppuccin-mocha", crate::config::ColorMode::Never),
    ] {
        let app = app_with_theme(name, color);
        let mut terminal = Terminal::new(TestBackend::new(100, 16)).unwrap();
        terminal.draw(|frame| render(frame, &app)).unwrap();
        assert!(!terminal.backend().to_string().contains(">-  Root/root"));
        let cell = terminal.backend().buffer().cell((1, 3)).unwrap();
        if app.theme.colors_enabled {
            assert_eq!(cell.fg, app.theme.palette.base());
            assert_eq!(cell.bg, app.theme.palette.lavender());
        } else {
            assert_eq!(cell.fg, Color::Reset);
            assert_eq!(cell.bg, Color::Reset);
            assert!(cell.modifier.contains(Modifier::REVERSED));
            assert!(cell.modifier.contains(Modifier::BOLD));
        }
    }
}

#[test]
fn borders_use_sofka_content_lavender() {
    let theme = app().theme;
    let block = bordered_block(" Test ", &theme);
    let backend = TestBackend::new(20, 4);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal
        .draw(|frame| frame.render_widget(block, frame.area()))
        .unwrap();
    assert_eq!(
        terminal.backend().buffer().cell((0, 0)).unwrap().symbol(),
        "╭"
    );
    assert_eq!(
        terminal.backend().buffer().cell((0, 0)).unwrap().fg,
        theme.palette.lavender()
    );
    assert_eq!(
        terminal.backend().buffer().cell((2, 0)).unwrap().fg,
        theme.palette.teal()
    );
}

#[test]
fn full_screen_views_and_main_screen_follow_skin_background() {
    for background in [false, true] {
        let mut app = app();
        app.theme.background = background;
        let expected = if background {
            app.theme.palette.base()
        } else {
            Color::Reset
        };
        for kind in [
            ContentKind::Yaml,
            ContentKind::Describe,
            ContentKind::Events,
        ] {
            let modal = Modal::text("View", "key: value", kind);
            let mut terminal = Terminal::new(TestBackend::new(60, 20)).unwrap();
            let area = Rect::new(0, 0, 60, 20);
            terminal
                .draw(|frame| render_modal(frame, area, &modal, &app.theme, false))
                .unwrap();
            let cell = terminal.backend().buffer().cell((30, 10)).unwrap();
            assert_eq!(cell.bg, expected, "{kind:?} background={background}");
        }
        let mut terminal = Terminal::new(TestBackend::new(60, 20)).unwrap();
        terminal.draw(|frame| render(frame, &app)).unwrap();
        let cell = terminal.backend().buffer().cell((59, 18)).unwrap();
        assert_eq!(cell.bg, expected, "main screen background={background}");
    }
}

#[test]
fn overlay_style_is_plain_without_colors() {
    let mut theme = app().theme;
    theme.colors_enabled = false;
    assert_eq!(theme.overlay(), Style::default());
}

#[test]
fn sync_indicator_uses_ascii_glyphs_when_configured() {
    let mut app = app();
    app.config.ui.ascii = true;
    assert_eq!(sync_indicator(&app).unwrap().0, "*");
    app.loading = true;
    app.spinner_frame = 5;
    assert_eq!(sync_indicator(&app).unwrap().0, "/");
}

#[test]
fn every_builtin_theme_gives_group_rows_a_colour_distinct_from_healthy_rows() {
    for name in crate::theme::BUILTIN_NAMES {
        let theme = app_with_theme(name, crate::config::ColorMode::Always).theme;
        assert_ne!(
            theme.group_row().fg,
            theme.health(Health::Healthy).fg,
            "{name}"
        );
    }
}

#[test]
fn the_selected_row_names_a_group_header_in_the_group_row_style_in_every_theme() {
    use inspector::Tone;
    for name in crate::theme::BUILTIN_NAMES {
        let mut app = overview_app();
        app.theme = app_with_theme(name, crate::config::ColorMode::Always).theme;
        app.set_selection(0);
        assert_eq!(app.selected_node().unwrap().role, NodeRole::Header);
        let row = panel::overview_panel_rows(&app, None).pop().unwrap().left;
        assert_eq!(row.label, "Selected");
        let (text, tone) = &row.spans[0];
        assert!(text.contains("example.io"), "{name}: {text}");
        assert_eq!(*tone, Tone::GroupRow, "{name}");
        let style = tone.style(&app.theme);
        assert_eq!(style, app.theme.group_row(), "{name}");
        assert_ne!(style.fg, app.theme.health(Health::Unhealthy).fg, "{name}");
        assert_ne!(style.fg, Some(app.theme.palette.red()), "{name}");
        assert_ne!(style.fg, Some(app.theme.palette.maroon()), "{name}");
        assert_eq!(style.fg, Some(app.theme.palette.mauve()), "{name}");
    }
}
