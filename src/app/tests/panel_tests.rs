use super::*;

#[test]
fn resource_not_found_renders_empty_panel_and_retry_legend() {
    let mut app = app();
    app.resource = "Widget/example".into();
    app.trace_namespace = Some("apps".into());
    app.cli.context = Some("development".into());
    app.apply_resource_not_found();
    let rendered = render_to_string(&app, 100, 20);
    assert!(rendered.contains("Resource not found"));
    assert!(rendered.contains("Widget/example could not be found in namespace apps."));
    assert!(rendered.contains("It may have been deleted"));
    assert!(rendered.contains("Context: development"));
    assert!(rendered.contains("r:retry  ?:help  q:quit"));
    assert!(!rendered.contains("Root/root"));
}

#[test]
fn content_syntax_colors_are_distinct_from_panel_titles() {
    let theme = app().theme;
    let yaml = styled_content_line("kind: Widget", ContentKind::Yaml, "", &theme);
    let yaml_heading = styled_content_line("metadata:", ContentKind::Yaml, "", &theme);
    let describe_heading = styled_content_line("Containers:", ContentKind::Describe, "", &theme);

    assert_eq!(theme.title().fg, Some(theme.palette.teal()));
    assert_eq!(yaml.spans[0].style.fg, Some(theme.palette.sky()));
    assert_ne!(yaml.spans[0].style.fg, theme.title().fg);
    assert_eq!(yaml_heading.style.fg, Some(theme.palette.mauve()));
    assert_eq!(describe_heading.style.fg, Some(theme.palette.mauve()));
}

#[test]
fn managed_resources_are_counted_apart_and_shown_in_the_resources_row() {
    let app = managed_overview_app();
    let rendered = render_to_string(&app, 150, 30);
    assert!(
        rendered.contains("3 XRs · 4 managed · 2 roots · 2 kinds"),
        "{rendered}"
    );
    assert!(rendered.contains("1 need attention"), "{rendered}");
    let plain = overview_app();
    assert!(!render_to_string(&plain, 150, 30).contains("managed"));
}

fn counts_app(xrs: usize, managed: usize, roots: usize, kinds: usize) -> App {
    let mut app = overview_app();
    let overview = app.overview.as_mut().unwrap();
    overview.counts = screen::OverviewCounts {
        xrs,
        managed,
        roots,
        kinds,
        need_attention: 0,
        paused: 0,
    };
    overview.total = xrs;
    app
}

#[test]
fn panel_counts_use_the_singular_for_exactly_one() {
    for (n, xrs, roots, kinds) in [
        (0, "0 XRs", "0 roots", "0 kinds"),
        (1, "1 XR", "1 root", "1 kind"),
        (2, "2 XRs", "2 roots", "2 kinds"),
    ] {
        let app = counts_app(n, 0, n, n);
        let text = panel_lines(&app, Some(80))[0].1.clone().unwrap();
        assert_eq!(text, format!("Resources {xrs} · {roots} · {kinds}"));
    }
    let app = counts_app(1, 1, 1, 1);
    assert_eq!(
        panel_lines(&app, Some(80))[0].1.as_deref(),
        Some("Resources 1 XR · 1 managed · 1 root · 1 kind")
    );
    let mut some_hidden = counts_app(1, 0, 1, 1);
    some_hidden.overview.as_mut().unwrap().total = 3;
    assert!(
        panel_lines(&some_hidden, Some(80))[0]
            .1
            .as_deref()
            .unwrap()
            .starts_with("Resources 1 of 3 XRs")
    );
    some_hidden.overview.as_mut().unwrap().counts.xrs = 0;
    some_hidden.overview.as_mut().unwrap().total = 1;
    assert!(
        panel_lines(&some_hidden, Some(80))[0]
            .1
            .as_deref()
            .unwrap()
            .starts_with("Resources 0 of 1 XR ·")
    );
}

#[test]
fn skipped_lists_every_left_out_kind_with_its_reason_and_only_on_the_overview() {
    let mut app = overview_app();
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(
        generation,
        Ok(load_with(
            vec![
                skip("Zed", "g.io", "timed out after 15s"),
                skip("Secret", "", "not readable"),
                skip("Alpha", "a.io", "load deadline reached"),
            ],
            vec![skip("Beta", "b.io", "timed out after 15s\u{1b}[31m")],
        )),
    );
    app.execute_palette_action(PaletteAction::ShowSkipped);
    let Some(Modal::Text { title, content, .. }) = &app.modal else {
        panic!("expected the skipped report");
    };
    assert_eq!(title, "Skipped kinds");
    let text: String = content.to_string();
    let order = [
        "4 of 40 kinds left out of the last load.",
        "Skipped, nothing from an earlier load to show:",
        "  Alpha.a.io: load deadline reached",
        "  Zed.g.io: timed out after 15s",
        "Stale, objects from an earlier load are shown:",
        "  Beta.b.io: timed out after 15s\\x1b[31m",
        "Not readable, RBAC forbids listing them:",
        "  Secret: not readable",
    ];
    let mut at = 0;
    for line in order {
        let found = text[at..]
            .find(line)
            .unwrap_or_else(|| panic!("{line:?} in {text}"));
        at += found + line.len();
    }
    assert!(!text.contains('\u{1b}'));

    let mut clean = overview_app();
    clean.execute_palette_action(PaletteAction::ShowSkipped);
    let Some(Modal::Text { content, .. }) = &clean.modal else {
        panic!("expected a report");
    };
    assert_eq!(&**content, "The last load listed every kind.\n");

    for screen in [HelpScreen::Trace, HelpScreen::UpgradeView] {
        assert!(!PaletteAction::ShowSkipped.available_on(screen));
    }
    let mut trace = crate::app::tests::app();
    trace.execute_palette_action(PaletteAction::ShowSkipped);
    assert!(trace.modal.is_none());
}

#[test]
fn expansion_survives_a_load_that_skipped_a_kind_and_is_pruned_after_a_clean_one() {
    let mut app = managed_overview_app();
    let generation = app.overview.as_ref().unwrap().generation;
    let nodes = app.snapshot.as_ref().unwrap().nodes.clone();
    let child = nodes
        .iter()
        .find(|n| n.identity.name == "role-deep")
        .unwrap()
        .identity
        .clone();
    app.collapsed.insert(child.clone());
    app.overview.as_mut().unwrap().seen.insert(child.clone());
    let partial = |reason: &str| {
        let mut load = managed_load(false);
        load.snapshot = Snapshot::project_forest(Vec::new()).unwrap_or(load.snapshot);
        load.skipped = vec![skip("Gone", "g.io", reason)];
        load
    };
    let mut load = partial("timed out after 15s");
    let empty = overview_load(&[("old", "XDb", "db-1")]);
    load.snapshot = empty.snapshot;
    app.apply_overview(generation, Ok(load));
    assert!(
        app.collapsed.contains(&child),
        "the manual collapse survives a partial load"
    );
    assert!(app.overview.as_ref().unwrap().seen.contains(&child));

    let mut forbidden = overview_load(&[("old", "XDb", "db-1")]);
    forbidden.skipped = vec![skip("Secret", "", "not readable")];
    app.apply_overview(generation, Ok(forbidden));
    assert!(
        !app.collapsed.contains(&child),
        "an unreadable kind is not a reason to keep state"
    );
    assert!(!app.overview.as_ref().unwrap().seen.contains(&child));

    let mut again = overview_load(&[("old", "XDb", "db-1")]);
    again.stale = vec![skip("Gone", "g.io", "boom")];
    app.collapsed.insert(child.clone());
    app.overview.as_mut().unwrap().seen.insert(child.clone());
    app.apply_overview(generation, Ok(again));
    assert!(
        app.collapsed.contains(&child),
        "stale kinds count as partial too"
    );
    app.apply_overview(generation, Ok(overview_load(&[("old", "XDb", "db-1")])));
    assert!(!app.collapsed.contains(&child));
}

#[test]
fn screen_layout_shows_the_panel_only_on_tall_terminals_and_caps_it_at_a_third() {
    let area = |width, height| Rect::new(0, 0, width, height);
    let none = screen_layout(area(150, 23), 4).unwrap();
    assert!(none.panel.is_none());
    assert_eq!(none.table, Rect::new(0, 1, 150, 20));

    let shown = screen_layout(area(150, 24), 4).unwrap();
    assert_eq!(shown.panel, Some(Rect::new(0, 1, 150, 6)));
    assert_eq!(shown.table, Rect::new(0, 7, 150, 15));
    assert_eq!((shown.prompt.y, shown.status.y), (22, 23));

    let capped = screen_layout(area(150, 30), 20).unwrap();
    assert_eq!(capped.panel.unwrap().height, 10);
    assert_eq!(capped.table.height, 30 - 3 - 10);
}

#[test]
fn screen_layout_without_panel_rows_leaves_the_table_the_whole_body() {
    for (width, height) in [(32, 8), (80, 24), (150, 42)] {
        let area = Rect::new(0, 0, width, height);
        let layout = screen_layout(area, 0).unwrap();
        assert!(layout.panel.is_none());
        assert_eq!(layout.table, Rect::new(0, 1, width, height - 3));
    }
    assert!(screen_layout(Rect::new(0, 0, 31, 20), 0).is_none());
    assert!(screen_layout(Rect::new(0, 0, 80, 7), 4).is_none());
}

#[test]
fn the_overview_screen_alone_reserves_a_panel_and_tree_consumers_follow_it() {
    let area = Rect::new(0, 0, 150, 42);
    let overview = overview_app();
    let table = overview.tree_area(area).unwrap();
    assert_eq!(table.y, 6);
    assert_eq!(overview.tree_viewport(area), usize::from(table.height) - 3);
    assert_eq!(
        overview.screen_layout(area).unwrap().panel,
        Some(Rect::new(0, 1, 150, 5))
    );
    let narrow = Rect::new(0, 0, 99, 42);
    assert_eq!(
        overview.screen_layout(narrow).unwrap().panel,
        Some(Rect::new(0, 1, 99, 6))
    );
    assert_eq!(overview.tree_area(narrow).unwrap().y, 7);
    assert_eq!(panel::overview_panel_row_count(100), 3);
    assert_eq!(panel::overview_panel_row_count(99), 4);
    assert!(overview.tree_area(Rect::new(0, 0, 150, 20)).unwrap().y == 1);

    let trace = app();
    assert_eq!(
        trace.screen_layout(area).unwrap().panel,
        Some(Rect::new(0, 1, 150, 4))
    );
    assert_eq!(trace.tree_area(area).unwrap().y, 5);
    assert_eq!(
        trace.screen_layout(narrow).unwrap().panel,
        Some(Rect::new(0, 1, 99, 5))
    );
    assert_eq!(panel::trace_panel_row_count(100), 2);
    assert_eq!(panel::trace_panel_row_count(99), 3);
    assert!(trace.tree_area(Rect::new(0, 0, 150, 20)).unwrap().y == 1);
}

#[test]
fn panel_rows_while_loading_fill_only_scope_and_a_resources_placeholder() {
    let cli = Cli::parse_from(["xpdelve", "--context", "prod"]);
    let template = app();
    let app = App::new_overview(
        template.config.clone(),
        config::default_path(),
        &cli,
        template.theme.clone(),
    );
    assert_eq!(
        panel_lines(&app, Some(40)),
        [(
            "Scope all groups".to_owned(),
            Some("Resources loading...".to_owned())
        )]
    );
    assert_eq!(
        panel_lines(&app, None),
        [("Resources loading...".to_owned(), None)]
    );
    let area = Rect::new(0, 0, 150, 30);
    assert_eq!(app.tree_area(area).unwrap().y, 6, "the table does not jump");
}

#[test]
fn panel_rows_once_loaded_report_resources_health_upgrades_and_the_selection() {
    let mut app = overview_app();
    app.set_selection(0);
    let rows = panel_lines(&app, Some(40));
    assert_eq!(
        rows,
        [
            (
                "Scope all groups · 2 types".to_owned(),
                Some("Resources 3 XRs · 3 roots · 2 kinds".to_owned())
            ),
            (
                "Upgrades 2 available · 0 marked".to_owned(),
                Some("Health all healthy".to_owned())
            ),
            ("Selected XApp.example.io  1 resource".to_owned(), None),
        ]
    );
    assert_eq!(
        panel_lines(&app, None),
        [
            ("Resources 3 XRs · 3 roots · 2 kinds".to_owned(), None),
            ("Upgrades 2 available · 0 marked".to_owned(), None),
            ("Health all healthy".to_owned(), None),
            ("Selected XApp.example.io  1 resource".to_owned(), None),
        ]
    );
}

#[test]
fn panel_selected_row_words_lag_like_the_composition_inspector() {
    use inspector::Tone;
    let mut app = overview_app();
    let selected = |app: &App| panel::overview_panel_rows(app, None).pop().unwrap().left;
    select_named(&mut app, "old");
    let row = selected(&app);
    assert_eq!(
        panel_text(&panel::PanelRow {
            left: row.clone(),
            right: None
        })
        .0,
        "Selected old  db  rev 1 (2 behind latest 3)"
    );
    assert_eq!(panel_tones(&row)[4..], [Tone::Revision, Tone::Lag]);

    select_named(&mut app, "new");
    let row = selected(&app);
    assert_eq!(
        panel_text(&panel::PanelRow {
            left: row.clone(),
            right: None
        })
        .0,
        "Selected new  db  rev 3 (latest)"
    );
    assert_eq!(panel_tones(&row)[4..], [Tone::Revision, Tone::Current]);

    app.revisions = RevisionDiscovery::default();
    assert!(
        panel_text(&panel::PanelRow {
            left: selected(&app),
            right: None
        })
        .0
        .ends_with("Checking…")
    );
    app.filter = "no-such-row".into();
    assert_eq!(selected(&app).spans, [("-".to_owned(), Tone::Subtle)]);
}

#[test]
fn panel_scope_row_reads_unlimited_limited_and_no_match() {
    use inspector::Tone;
    let mut app = overview_app();
    assert_eq!(
        panel_lines(&app, Some(60))[0].0,
        "Scope all groups · 2 types"
    );
    {
        let overview = app.overview.as_mut().unwrap();
        overview.scope =
            crate::overview::Scope::parse(&["a.example.io".into(), "b.example.io".into()]).unwrap();
        overview.scope_types = 1;
    }
    let limited = panel_lines(&app, Some(80));
    assert_eq!(
        limited[0].0,
        "Scope a.example.io, b.example.io (+ subgroups) · 1 of 2 types"
    );
    let tight = panel_lines(&app, Some(40));
    let scope = tight[0].0.as_str();
    assert!(
        scope.contains('…') && scope.ends_with("(+ subgroups) · 1 of 2 types"),
        "{scope}"
    );

    app.overview.as_mut().unwrap().scope_types = 0;
    let rows = panel::overview_panel_rows(&app, Some(80));
    assert_eq!(
        panel_text(&rows[0]).0,
        "Scope a.example.io, b.example.io (+ subgroups) · no API groups match"
    );
    assert!(
        panel_tones(&rows[0].left)
            .iter()
            .all(|tone| *tone == Tone::Lag)
    );
    assert!(app.scope_matches_nothing());
    app.filter = "zzz".into();
    let rendered = render_to_string(&app, 150, 30);
    assert!(
        rendered.contains("No API groups match the scope; use :scope to change it"),
        "{rendered}"
    );
}

#[test]
fn panel_health_and_paused_use_warning_tones_only_when_they_apply() {
    use inspector::Tone;
    let mut app = overview_app();
    let healthy = xr_json("h", "XDb", true, false, &[]);
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(
        generation,
        Ok(OverviewLoad {
            snapshot: Snapshot::project_forest(vec![serde_json::from_value(healthy).unwrap()])
                .unwrap(),
            type_count: 1,
            listed: 1,
            scope_types: 1,
            groups: Vec::new(),
            total: 1,
            skipped: Vec::new(),
            stale: Vec::new(),
            retained: Default::default(),
        }),
    );
    let rows = panel::overview_panel_rows(&app, Some(40));
    let health = rows[1].right.as_ref().unwrap();
    assert_eq!(panel_text(&rows[1]).1.unwrap(), "Health all healthy");
    assert_eq!(panel_tones(health), [Tone::Healthy]);

    let paused = xr_json("p", "XDb", false, true, &[]);
    app.apply_overview(
        generation,
        Ok(OverviewLoad {
            snapshot: Snapshot::project_forest(vec![serde_json::from_value(paused).unwrap()])
                .unwrap(),
            type_count: 1,
            listed: 1,
            scope_types: 1,
            groups: Vec::new(),
            total: 3,
            skipped: Vec::new(),
            stale: Vec::new(),
            retained: Default::default(),
        }),
    );
    let rows = panel::overview_panel_rows(&app, Some(40));
    assert_eq!(panel_text(&rows[0]).0, "Scope all groups · 1 type");
    assert_eq!(
        panel_text(&rows[0]).1.unwrap(),
        "Resources 1 of 3 XRs · 1 root · 1 kind"
    );
    assert_eq!(
        panel_text(&rows[1]).1.unwrap(),
        "Health 1 need attention · 1 paused"
    );
    assert_eq!(
        panel_tones(rows[1].right.as_ref().unwrap()),
        [Tone::Lag, Tone::Resource]
    );
    let narrow = panel::overview_panel_rows(&app, None);
    assert_eq!(
        panel_text(&narrow[2]).0,
        "Health 1 need attention · 1 paused"
    );
}

#[test]
fn the_panel_renders_above_the_table_and_collapses_with_the_terminal() {
    let app = overview_app();
    let wide = render_to_string(&app, 150, 30);
    let lines: Vec<_> = wide.lines().map(|line| line.trim_matches('"')).collect();
    assert!(lines[1].starts_with("╭ Summary "), "{wide}");
    for label in ["Scope", "Resources", "Upgrades", "Health", "Selected"] {
        assert!(wide.contains(label), "{label}: {wide}");
    }
    for gone in ["Context", "Paused"] {
        assert!(!wide.contains(gone), "{gone}: {wide}");
    }
    assert!(lines[6].contains("Resources [5/5]"), "{wide}");
    let column = |line: &str, label: &str| line[..line.find(label).unwrap()].chars().count();
    assert_eq!(column(lines[2], "Resources"), column(lines[3], "Health"));
    assert!(lines[2].contains("Scope") && lines[3].contains("Upgrades"));
    assert!(lines[4].contains("Selected"));

    let narrow = render_to_string(&app, 99, 30);
    let lines: Vec<_> = narrow.lines().map(|line| line.trim_matches('"')).collect();
    for (row, label) in ["Resources", "Upgrades", "Health", "Selected"]
        .iter()
        .enumerate()
    {
        assert!(lines[2 + row].contains(label), "{label}: {narrow}");
    }
    assert!(!narrow.contains("Scope"), "{narrow}");
    assert!(lines[7].contains("Resources [5/5]"), "{narrow}");
    let short = render_to_string(&app, 150, 23);
    assert!(
        !short.contains("Summary") && short.contains("Resources [5/5]"),
        "{short}"
    );
}

#[test]
fn the_trace_screen_shows_a_summary_panel_without_scope_or_upgrades() {
    let wide = render_to_string(&app(), 150, 30);
    for label in ["Summary", "Resources", "Health", "Selected"] {
        assert!(wide.contains(label), "{label}: {wide}");
    }
    for label in ["Scope", "Upgrades"] {
        assert!(!wide.contains(label), "{label}: {wide}");
    }
    let rows: Vec<_> = panel::trace_panel_rows(&app(), Some(40))
        .iter()
        .map(panel_text)
        .collect();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].0.starts_with("Resources "), "{rows:?}");
    assert!(rows[0].1.as_deref().unwrap().starts_with("Health "));
    assert_eq!(panel::trace_panel_rows(&app(), None).len(), 3);
    let short = render_to_string(&app(), 150, 23);
    assert!(!short.contains("Summary"), "{short}");
}

#[test]
fn the_trace_panel_waits_for_the_first_snapshot() {
    let mut waiting = app();
    waiting.snapshot = None;
    let rows = panel::trace_panel_rows(&waiting, Some(40));
    assert_eq!(rows.len(), 1);
    assert_eq!(panel_text(&rows[0]).0, "Resources loading...");
}

fn overview_click(app: &mut App, area: Rect, kind: MouseEventKind, column: u16, row: u16) {
    assert!(
        app.handle_mouse(mouse_at(kind, column, row), area)
            .is_none()
    );
}

#[test]
fn mouse_hit_testing_follows_the_table_below_the_panel() {
    let mut app = overview_app();
    let area = Rect::new(0, 0, 150, 30);
    let body = Block::bordered().inner(app.tree_area(area).unwrap());
    assert_eq!(body.y, 7);
    for kind in [
        MouseEventKind::Down(MouseButton::Left),
        MouseEventKind::Up(MouseButton::Left),
    ] {
        overview_click(&mut app, area, kind, body.x + 10, body.y + 1 + 3);
    }
    assert_eq!(app.selected_node().unwrap().identity.name, "old");

    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.marked.len(), 1);
    for kind in [
        MouseEventKind::Down(MouseButton::Left),
        MouseEventKind::Up(MouseButton::Left),
    ] {
        overview_click(&mut app, area, kind, body.x + 1, body.y + 1 + 4);
    }
    let mut marked: Vec<_> = app.marked.keys().map(|id| id.name.as_str()).collect();
    marked.sort_unstable();
    assert_eq!(marked, ["new", "old"]);
    assert_eq!(app.selected_node().unwrap().identity.name, "old");

    overview_click(
        &mut app,
        area,
        MouseEventKind::Down(MouseButton::Right),
        body.x + 10,
        body.y + 1 + 1,
    );
    let Some(Modal::ContextMenu { target, .. }) = &app.modal else {
        panic!("expected a context menu");
    };
    assert_eq!(target.identity.name, "other");
}

#[test]
fn clicks_in_the_panel_do_not_select_rows() {
    let mut app = overview_app();
    let area = Rect::new(0, 0, 150, 30);
    for kind in [
        MouseEventKind::Down(MouseButton::Left),
        MouseEventKind::Up(MouseButton::Left),
    ] {
        overview_click(&mut app, area, kind, 5, 3);
    }
    assert_eq!(app.selection.visible_index, 0);
    assert!(app.tree_selection.is_none());
}

#[test]
fn horizontal_scroll_with_the_overview_columns_clamps_against_the_table_below_the_panel() {
    let mut app = overview_app();
    let area = Rect::new(0, 0, 60, 30);
    let layout = |app: &App| {
        tree_table_plan(app, app.tree_area(area).unwrap(), &app.visible_shared())
            .unwrap()
            .horizontal_layout(usize::MAX)
    };
    let max = layout(&app).max_offset();
    assert!(max > 0);
    press(&mut app, KeyCode::Char('l'), area);
    assert_eq!(app.resource_horizontal_scroll, 4.min(max));
    for _ in 0..max {
        press(&mut app, KeyCode::Char('l'), area);
    }
    assert_eq!(app.resource_horizontal_scroll, max);
    let rendered = render_to_string(&app, 60, 30);
    assert!(
        rendered.contains("COMPOSITION") && !rendered.contains("NAMESPACE"),
        "{rendered}"
    );
    press(&mut app, KeyCode::Char('h'), area);
    assert_eq!(app.resource_horizontal_scroll, max - 4);
}

#[test]
fn overview_page_size_matches_the_viewport_under_the_panel() {
    let mut app = overview_app();
    let load: Vec<_> = (0..40)
        .map(|index| (format!("n{index:02}"), "XDb".to_owned(), "db-1".to_owned()))
        .collect();
    let refs: Vec<_> = load
        .iter()
        .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str()))
        .collect();
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(generation, Ok(overview_load(&refs)));
    let area = Rect::new(0, 0, 120, 30);
    let viewport = app.tree_viewport(area);
    assert_eq!(viewport, 30 - 3 - 5 - 3);
    app.set_selection(0);
    press(&mut app, KeyCode::PageDown, area);
    assert_eq!(app.selection.visible_index, viewport);
    let start = app.resource_view_start(viewport);
    assert!(app.selection.visible_index < start + viewport);
}

#[test]
fn panel_health_row_names_an_active_health_filter() {
    let mut app = overview_app();
    let area = Rect::new(0, 0, 100, 30);
    let health = |app: &App| {
        panel_text(&panel::overview_panel_rows(app, Some(40))[1])
            .1
            .unwrap()
    };
    assert!(!health(&app).contains("showing"));
    shift(&mut app, 'H', area);
    assert!(
        health(&app).ends_with(" · showing Unhealthy"),
        "{}",
        health(&app)
    );
    shift(&mut app, 'H', area);
    assert!(
        health(&app).ends_with(" · showing Healthy"),
        "{}",
        health(&app)
    );
    shift(&mut app, 'H', area);
    assert!(!health(&app).contains("showing"));
}
