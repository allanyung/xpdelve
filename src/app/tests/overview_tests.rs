use super::*;

#[test]
fn enter_and_space_never_toggle_tree_expansion() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    for collapsed in [false, true] {
        for key in [KeyCode::Enter, KeyCode::Char(' ')] {
            press(&mut app, key, area);
            assert_eq!(app.visible_shared().len(), if collapsed { 1 } else { 2 });
            assert!(app.modal.is_none());
        }
        press(&mut app, KeyCode::Left, area);
    }
}

#[test]
fn problematic_parent_opens_details_without_changing_expansion() {
    let mut app = app();
    app.apply_snapshot(Snapshot::parse(br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}},"error":{"message":"trace failed"},"children":[{"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"child"}}}]}"#).unwrap());
    let area = Rect::new(0, 0, 100, 20);
    for collapsed in [false, true] {
        let before = app.collapsed.clone();
        press(&mut app, KeyCode::Char(' '), area);
        assert!(app.modal.is_none());
        press(&mut app, KeyCode::Enter, area);
        assert!(matches!(app.modal, Some(Modal::Text { .. })));
        assert_eq!(app.collapsed, before);
        assert_eq!(app.visible_shared().len(), if collapsed { 1 } else { 2 });
        press(&mut app, KeyCode::Esc, area);
        press(&mut app, KeyCode::Left, area);
    }
}

#[test]
fn a_stash_round_trip_restores_the_overview_view_exactly() {
    let mut app = overview_app();
    select_named(&mut app, "new");
    key(&mut app, KeyCode::Char(' '));
    select_named(&mut app, "old");
    app.filter = "o".into();
    app.find = "ol".into();
    app.health_filter = HealthFilter::Healthy;
    app.collapsed
        .insert(app.snapshot.as_ref().unwrap().nodes[0].identity.clone());
    app.resource_scroll = 1;
    app.resource_horizontal_scroll = 4;
    app.status = "overview status".into();
    app.paused = true;
    let snapshot = app.snapshot.clone().unwrap();
    let identity = app.selection.identity.clone();
    let visible_index = app.selection.visible_index;
    let marked = app.marked.clone();
    let collapsed = app.collapsed.clone();

    app.enter_trace("XDb.example.io/old".into(), Some("apps".into()));
    assert_eq!(app.screen, Screen::Trace);
    assert!(app.snapshot.is_none());
    assert!(app.marked.is_empty() && app.filter.is_empty() && app.collapsed.is_empty());
    assert!(!app.paused && app.status.is_empty());
    assert_eq!(app.resource, "XDb.example.io/old");
    assert_eq!(app.trace_namespace.as_deref(), Some("apps"));

    assert!(matches!(app.return_to_overview(), UiAction::LeaveTrace));
    assert_eq!(app.screen, Screen::Overview);
    assert!(Arc::ptr_eq(app.snapshot.as_ref().unwrap(), &snapshot));
    assert_eq!(app.selection.identity, identity);
    assert_eq!(app.selection.visible_index, visible_index);
    assert_eq!(app.marked, marked);
    assert_eq!(app.collapsed, collapsed);
    assert_eq!((app.filter.as_str(), app.find.as_str()), ("o", "ol"));
    assert_eq!(app.health_filter, HealthFilter::Healthy);
    assert_eq!(
        (app.resource_scroll, app.resource_horizontal_scroll),
        (1, 4)
    );
    assert_eq!(app.status, "overview status");
    assert!(app.paused);
}

#[test]
fn apply_overview_drops_stale_generations_and_keeps_the_snapshot_on_error() {
    let mut app = overview_app();
    let generation = app.overview.as_ref().unwrap().generation;
    let before = app.snapshot.clone().unwrap();

    app.overview.as_mut().unwrap().mark_in_flight();
    app.apply_overview(generation - 1, Err("old".into()));
    assert!(
        app.overview.as_ref().unwrap().in_flight(),
        "a stale result never frees another load's slot"
    );
    assert!(!app.trace_failed && app.status.is_empty());

    app.apply_overview(generation, Err("boom".into()));
    assert!(!app.overview.as_ref().unwrap().in_flight());
    assert!(app.trace_failed);
    assert_eq!(app.status, "boom");
    assert!(Arc::ptr_eq(app.snapshot.as_ref().unwrap(), &before));
    assert_eq!(sync_indicator(&app).unwrap().1, "stale");

    app.apply_overview(generation, Ok(overview_load(&[("old", "XDb", "db-1")])));
    assert!(!app.trace_failed);
    assert!(app.status.is_empty());
}

#[test]
fn overview_refresh_coalesces_and_waits_for_kubernetes() {
    let mut app = overview_app();
    assert!(app.begin_overview_refresh().is_none());
    assert!(app.loading && app.overview_refresh_due());
    let overview = app.overview.as_mut().unwrap();
    overview.mark_in_flight();
    overview.pending = false;
    assert!(app.begin_overview_refresh().is_none());
    assert!(!app.overview_refresh_due());
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(generation, Err("x".into()));
    assert!(app.overview_refresh_due());
}

#[test]
fn overview_settle_runs_for_the_latest_epoch_on_the_overview_screen() {
    let mut app = overview_app();
    let epoch = app.begin_overview_settle().unwrap();
    assert!(app.overview_settle_allowed(epoch));
    app.overview.as_mut().unwrap().mark_in_flight();
    assert!(app.overview_settle_allowed(epoch));
    assert!(app.begin_overview_refresh().is_none());
    assert!(app.overview.as_ref().unwrap().pending);
}

#[test]
fn overview_settle_is_superseded_by_a_newer_action() {
    let mut app = overview_app();
    let first = app.begin_overview_settle().unwrap();
    let second = app.begin_overview_settle().unwrap();
    assert_ne!(first, second);
    assert!(!app.overview_settle_allowed(first));
    assert!(app.overview_settle_allowed(second));
    assert!(!app.overview_settle_allowed(second.wrapping_add(7)));
}

#[test]
fn overview_settle_is_ignored_on_the_trace_screen() {
    let mut app = overview_app();
    let epoch = app.begin_overview_settle().unwrap();
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char('t'));
    assert_eq!(app.screen, Screen::Trace);
    assert!(!app.overview_settle_allowed(epoch));
    assert!(app.begin_overview_settle().is_none());
}

#[test]
fn overview_settle_delays_are_fixed_and_increasing() {
    use crate::overview::{OVERVIEW_REFRESH_INTERVAL, OVERVIEW_SETTLE_DELAYS};
    assert!(
        OVERVIEW_SETTLE_DELAYS
            .windows(2)
            .all(|pair| pair[0] < pair[1])
    );
    assert!(
        OVERVIEW_SETTLE_DELAYS
            .iter()
            .all(|delay| *delay < OVERVIEW_REFRESH_INTERVAL)
    );
}

#[test]
fn entering_a_trace_discards_the_in_flight_overview_load() {
    let mut app = overview_app();
    app.overview.as_mut().unwrap().mark_in_flight();
    let generation = app.overview.as_ref().unwrap().generation;
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char('t'));
    assert_eq!(app.screen, Screen::Trace);
    app.apply_overview(generation, Ok(overview_load(&[("old", "XDb", "db-1")])));
    assert!(app.snapshot.is_none());
    assert!(!app.overview.as_ref().unwrap().in_flight());
}

#[test]
fn esc_in_a_overview_trace_clears_before_it_returns() {
    let mut app = overview_app();
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char('t'));
    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}},"children":[{"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"child"}}}]}"#,
        )
        .unwrap(),
    );
    app.modal = Some(Modal::error("Oops", "details"));
    key(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
    assert_eq!(app.screen, Screen::Trace);

    app.marked.insert(root_identity(), None);
    key(&mut app, KeyCode::Esc);
    assert!(app.marked.is_empty());
    assert_eq!(app.screen, Screen::Trace);

    app.filter = "child".into();
    key(&mut app, KeyCode::Esc);
    assert!(app.filter.is_empty());
    assert_eq!(app.screen, Screen::Trace);

    assert!(matches!(key(&mut app, KeyCode::Esc), UiAction::LeaveTrace));
    assert_eq!(app.screen, Screen::Overview);
    assert!(app.snapshot.as_ref().unwrap().nodes.len() > 2);
}

fn rendered_overview_table(app: &App) -> String {
    let area = Rect::new(0, 0, 150, 16);
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    terminal
        .draw(|frame| render_tree(frame, area, app))
        .unwrap();
    terminal.backend().to_string()
}

#[test]
fn overview_v_shows_upgradable_rows_with_their_ancestors_and_hides_siblings() {
    let mut app = overview_app();
    assert_eq!(
        visible_names(&app),
        ["[XApp]", "other", "[XDb]", "old", "new"]
    );
    key(&mut app, KeyCode::Char('v'));
    assert!(app.upgradable_only);
    assert_eq!(visible_names(&app), ["[XApp]", "other", "[XDb]", "old"]);
    assert!(rendered_overview_table(&app).contains("Upgradable"));
    key(&mut app, KeyCode::Char('v'));
    assert!(!app.upgradable_only);
    assert_eq!(visible_names(&app).len(), 5);
}

#[test]
fn overview_upgradable_survives_a_refresh() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('v'));
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(
        generation,
        Ok(overview_load(&[
            ("old", "XDb", "db-1"),
            ("new", "XDb", "db-3"),
            ("other", "XApp", "db-1"),
        ])),
    );
    assert!(app.upgradable_only);
    assert_eq!(visible_names(&app), ["[XApp]", "other", "[XDb]", "old"]);
}

#[test]
fn overview_upgradable_empty_states_say_why() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('v'));
    for (revisions, message) in [
        (
            RevisionDiscovery::loading(),
            "Checking Composition revisions...",
        ),
        (RevisionDiscovery::failed(), "Revision discovery failed"),
        (
            RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![])),
            "No resources with upgrades available",
        ),
    ] {
        app.revisions = revisions;
        assert_eq!(visible_names(&app), Vec::<String>::new());
        assert!(rendered_overview_table(&app).contains(message), "{message}");
    }
}

#[test]
fn the_overview_opens_at_roots() {
    let app = overview_app();
    assert_eq!(
        app.overview.as_ref().unwrap().expansion,
        screen::Expansion::Roots
    );
}

#[test]
fn overview_brackets_step_through_four_levels_in_both_directions() {
    let mut app = nested_overview_app();
    let all = ["[XApp]", "solo", "[XDb]", "top", "mid", "leaf"];
    assert_eq!(visible_names(&app), all);
    let level = |app: &App| app.overview.as_ref().unwrap().expansion;
    let steps = [
        (
            '[',
            screen::Expansion::Kinds,
            "Showing kinds",
            vec!["[XApp]", "[XDb]"],
        ),
        (
            ']',
            screen::Expansion::Roots,
            "Showing roots",
            vec!["[XApp]", "solo", "[XDb]", "top"],
        ),
        (
            ']',
            screen::Expansion::Nested,
            "Showing nested XRs",
            vec!["[XApp]", "solo", "[XDb]", "top", "mid"],
        ),
        (
            ']',
            screen::Expansion::Everything,
            "Showing everything",
            all.to_vec(),
        ),
    ];
    for (code, expected, status, names) in steps {
        key(&mut app, KeyCode::Char(code));
        assert_eq!(level(&app), expected);
        assert_eq!(visible_names(&app), names, "{expected:?}");
        assert_eq!(app.status, status);
    }
    key(&mut app, KeyCode::Char(']'));
    assert_eq!(level(&app), screen::Expansion::Everything);
    assert_eq!(app.status, "Already showing everything");

    let steps = [
        (
            screen::Expansion::Nested,
            "Showing nested XRs",
            vec!["[XApp]", "solo", "[XDb]", "top", "mid"],
        ),
        (
            screen::Expansion::Roots,
            "Showing roots",
            vec!["[XApp]", "solo", "[XDb]", "top"],
        ),
        (
            screen::Expansion::Kinds,
            "Showing kinds",
            vec!["[XApp]", "[XDb]"],
        ),
    ];
    for (expected, status, names) in steps {
        key(&mut app, KeyCode::Char('['));
        assert_eq!(level(&app), expected);
        assert_eq!(visible_names(&app), names, "{expected:?}");
        assert_eq!(app.status, status);
    }
    key(&mut app, KeyCode::Char('['));
    assert_eq!(level(&app), screen::Expansion::Kinds);
    assert_eq!(app.status, "Already showing kinds");
}

#[test]
fn overview_bracket_moves_the_selection_to_the_header_of_the_selected_row() {
    for (name, header) in [("leaf", "[XDb]"), ("mid", "[XDb]"), ("solo", "[XApp]")] {
        let mut app = nested_overview_app();
        select_named(&mut app, name);
        key(&mut app, KeyCode::Char('['));
        assert_eq!(visible_names(&app), ["[XApp]", "[XDb]"]);
        let selected = app.selected_node().unwrap();
        assert_eq!(selected.role, NodeRole::Header);
        assert_eq!(
            format!("[{}]", selected.resource_kind.kind),
            header,
            "{name}"
        );
    }
    let mut app = nested_overview_app();
    app.set_selection(2);
    assert_eq!(app.selected_node().unwrap().resource_kind.kind, "XDb");
    key(&mut app, KeyCode::Char('['));
    assert_eq!(app.selection.visible_index, 1);
    assert_eq!(app.selected_node().unwrap().role, NodeRole::Header);
}

#[test]
fn trace_bracket_still_keeps_the_root_expanded() {
    let mut app = app();
    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}},"children":[{"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"child"}},"children":[{"object":{"apiVersion":"v1","kind":"Grandchild","metadata":{"name":"grandchild"}}}]}]}"#,
        )
        .unwrap(),
    );
    app.set_selection(2);
    key(&mut app, KeyCode::Char('['));
    assert_eq!(*app.visible_shared(), vec![0, 1]);
    assert_eq!(app.selection.visible_index, 0);
}

fn header_and_resource_nodes() -> (ProjectedNode, ProjectedNode) {
    let app = nested_overview_app();
    let nodes = &app.snapshot.as_ref().unwrap().nodes;
    let header = nodes.iter().find(|n| n.role == NodeRole::Header).unwrap();
    let resource = nodes.iter().find(|n| n.role == NodeRole::Resource).unwrap();
    (header.clone(), resource.clone())
}

#[test]
fn header_rows_use_the_group_colour_unless_a_problem_needs_to_show() {
    let theme = app().theme;
    let (mut header, resource) = header_and_resource_nodes();
    let group = theme.group_row();
    assert_eq!(group.fg, Some(theme.palette.mauve()));
    assert!(group.add_modifier.contains(Modifier::BOLD));
    for health in [Health::Healthy, Health::Unknown] {
        header.health = health;
        assert_eq!(tree_row_style(&theme, &header, false), group, "{health:?}");
    }
    for health in [Health::Warning, Health::Unhealthy] {
        header.health = health;
        let style = tree_row_style(&theme, &header, false);
        assert_eq!(style.fg, theme.health(health).fg);
        assert!(style.add_modifier.contains(Modifier::BOLD));
    }
    header.health = Health::Healthy;
    header.paused = true;
    assert_eq!(tree_row_style(&theme, &header, false), group);
    assert_eq!(tree_row_style(&theme, &header, true), theme.selected_row());
    assert_eq!(
        tree_row_style(&theme, &resource, false),
        theme.health(resource.health)
    );
    assert_ne!(group.fg, theme.health(Health::Healthy).fg);
}

#[test]
fn header_rows_are_bold_only_without_colours() {
    let theme = app_with_theme("catppuccin-mocha", crate::config::ColorMode::Never).theme;
    let (header, _) = header_and_resource_nodes();
    let style = tree_row_style(&theme, &header, false);
    assert_eq!(style.fg, None);
    assert!(style.add_modifier.contains(Modifier::BOLD));
}

#[test]
fn overview_header_and_resource_rows_render_in_different_foreground_colours() {
    let mut app = nested_overview_app();
    select_named(&mut app, "top");
    let area = Rect::new(0, 0, 150, 16);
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
    let cell = |needle: &str| {
        let (column, row) = find(needle).unwrap();
        buffer.cell((column, row)).unwrap().clone()
    };
    let header = cell("XApp.example.io");
    assert_eq!(header.fg, app.theme.palette.mauve());
    assert!(header.modifier.contains(Modifier::BOLD));
    let resource = cell("XApp/solo");
    assert_eq!(resource.fg, app.theme.health(Health::Healthy).fg.unwrap());
    assert_ne!(header.fg, resource.fg);
    let selected = cell("XDb/top");
    assert_eq!(selected.fg, app.theme.palette.base());
}

const BRANCH_GROUPS: [(&str, &str); 4] = [
    ("NNAIPWorkspaceTenant", "allan.databricks.azure.dai.nn.nl"),
    ("NNAIPWorkspaceTenant", "pieter.databricks.azure.dai.nn.nl"),
    ("NNAIPWorkspaceTenant", "richard.databricks.azure.dai.nn.nl"),
    ("NNAIPDBXUseCase", "pieter.databricks.azure.dai.nn.nl"),
];

fn branch_groups_overview_app() -> App {
    let mut app = overview_app();
    let roots = BRANCH_GROUPS
        .iter()
        .map(|(kind, group)| {
            let name = format!("{}-{}", kind.to_lowercase(), group.split('.').next().unwrap());
            serde_json::from_value(serde_json::json!({"object": {
                "apiVersion": format!("{group}/v1"),
                "kind": kind,
                "metadata": {"name": name, "uid": format!("{name}-uid"), "namespace": "dai-platform"},
                "spec": {"compositionRef": {"name": "tenant"}},
                "status": {"conditions": [
                    {"type": "Ready", "status": "True"},
                    {"type": "Synced", "status": "True"},
                ]},
            }}))
            .unwrap()
        })
        .collect();
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(
        generation,
        Ok(OverviewLoad {
            snapshot: Snapshot::project_forest(roots).unwrap(),
            type_count: 4,
            listed: 4,
            scope_types: 4,
            groups: Vec::new(),
            total: 4,
            skipped: Vec::new(),
            stale: Vec::new(),
            retained: Default::default(),
        }),
    );
    app
}

#[test]
fn expanded_overview_decision_columns_are_unchanged_at_100_and_120_columns() {
    let app = branch_groups_overview_app();
    // NAMESPACE starts here, so OBJECT took the same room as before the header cap rose.
    for (width, namespace_column) in [(100u16, 31), (120, 51)] {
        let area = Rect::new(0, 0, width, 30);
        let tree = app.tree_area(area).unwrap();
        let plan = tree_table_plan(&app, tree, &app.visible_shared()).unwrap();
        assert_eq!(plan.header().find("NAMESPACE"), Some(namespace_column));
        let header = plan.header();
        for column in ["UPGRADE", "CURRENT", "LATEST", "READY", "SYNCED"] {
            assert!(header.contains(column), "{width}: {column}");
        }
        let layout = plan.horizontal_layout(0);
        let synced_end = header.find("SYNCED").unwrap() + "SYNCED".len();
        assert!(
            synced_end <= layout.pinned_width + layout.viewport_width,
            "{width}: SYNCED must fit without scrolling"
        );
    }
}

#[test]
fn collapsed_overview_at_150_columns_keeps_similar_group_rows_distinct() {
    let mut app = branch_groups_overview_app();
    key(&mut app, KeyCode::Char('['));
    let rendered = render_to_string(&app, 150, 30);
    let rows: Vec<&str> = rendered
        .lines()
        .filter(|line| line.contains("NNAIP") && line.contains("(1)"))
        .collect();
    assert_eq!(rows.len(), 4, "{rendered}");
    let labels: HashSet<String> = rows
        .iter()
        .map(|row| {
            let start = row.find("NNAIP").unwrap();
            let end = row.find("(1)").unwrap();
            row[start..end].trim().to_owned()
        })
        .collect();
    assert_eq!(labels.len(), 4, "{rows:#?}");
    for branch in ["allan", "pieter", "richard"] {
        assert!(rows.iter().any(|row| row.contains(branch)), "{branch}");
    }
    assert!(rows.iter().all(|row| !row.contains('…')), "{rows:#?}");
}

#[test]
fn roots_start_collapsed_under_open_kind_headers() {
    let mut app = managed_overview_app();
    assert_eq!(visible_names(&app), ["[XApp]", "solo", "[XDb]", "top"]);
    key(&mut app, KeyCode::Char(']'));
    assert_eq!(
        visible_names(&app),
        [
            "[XApp]",
            "solo",
            "solo-mr",
            "[XDb]",
            "top",
            "bucket-top",
            "mid"
        ]
    );
    let counts = app.overview.as_ref().unwrap().counts;
    assert_eq!((counts.xrs, counts.managed, counts.roots), (3, 4, 2));
}

#[test]
fn right_bracket_stays_expanded_after_a_refresh_and_left_bracket_stays_collapsed() {
    let mut app = managed_overview_app();
    key(&mut app, KeyCode::Char(']'));
    key(&mut app, KeyCode::Char(']'));
    assert!(visible_names(&app).contains(&"role-deep".to_owned()));
    reload_managed(&mut app, false);
    assert!(visible_names(&app).contains(&"role-deep".to_owned()));
    key(&mut app, KeyCode::Char('['));
    key(&mut app, KeyCode::Char('['));
    key(&mut app, KeyCode::Char('['));
    reload_managed(&mut app, false);
    assert_eq!(visible_names(&app), ["[XApp]", "[XDb]"]);
}

#[test]
fn managed_resources_without_conditions_do_not_need_attention_or_colour_the_group() {
    let mut app = overview_app();
    let config = serde_json::json!({"object": {
        "apiVersion": "mr.example.io/v1", "kind": "ProviderConfig",
        "metadata": {"name": "default", "uid": "pc-uid"}
    }});
    let waiting = serde_json::json!({"object": {
        "apiVersion": "mr.example.io/v1", "kind": "Bucket",
        "metadata": {"name": "waiting", "uid": "w-uid", "namespace": "apps"},
        "status": {"conditions": [{"type": "Ready", "status": "Unknown"}]}
    }});
    let load = |children: Vec<serde_json::Value>| {
        let top = xr_json("top", "XDb", true, false, &children);
        OverviewLoad {
            snapshot: Snapshot::project_forest(vec![serde_json::from_value(top).unwrap()]).unwrap(),
            type_count: 1,
            listed: 1,
            scope_types: 1,
            groups: Vec::new(),
            total: 1,
            skipped: Vec::new(),
            stale: Vec::new(),
            retained: Default::default(),
        }
    };
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(generation, Ok(load(vec![config.clone()])));
    assert_eq!(app.overview.as_ref().unwrap().counts.need_attention, 0);
    let header = &app.snapshot.as_ref().unwrap().nodes[0];
    assert_eq!(header.health, Health::Healthy);
    app.apply_overview(generation, Ok(load(vec![config, waiting])));
    assert_eq!(app.overview.as_ref().unwrap().counts.need_attention, 1);
}

#[test]
fn apply_overview_stores_the_counts_and_the_total() {
    let app = overview_app();
    let overview = app.overview.as_ref().unwrap();
    assert_eq!(
        (overview.counts.xrs, overview.counts.kinds, overview.total),
        (3, 2, 3)
    );
}

#[test]
fn overview_columns_follow_the_decided_order_and_drop_trace_only_columns() {
    let mut app = overview_app();
    let area = Rect::new(0, 0, 150, 30);
    let visible = app.visible_shared();
    let header = |app: &App| {
        tree_table_plan(app, app.tree_area(area).unwrap(), &visible)
            .unwrap()
            .header()
    };
    let text = header(&app);
    let positions: Vec<_> = [
        "OBJECT",
        "NAMESPACE",
        "UPGRADE",
        "CURRENT",
        "LATEST",
        "READY",
        "SYNCED",
        "COMPOSITION",
        "STATUS",
    ]
    .iter()
    .map(|label| {
        text.find(label)
            .unwrap_or_else(|| panic!("{label}: {text}"))
    })
    .collect();
    assert!(positions.windows(2).all(|pair| pair[0] < pair[1]), "{text}");
    for absent in ["GROUP", "SYNCED LAST", "READY LAST"] {
        assert!(!text.contains(absent), "{text}");
    }
    key(&mut app, KeyCode::Char('L'));
    let text = header(&app);
    assert!(text.find("LOGICAL NAME").unwrap() < text.find("NAMESPACE").unwrap());
}

#[test]
fn overview_cells_show_namespace_composition_and_cap_long_composition_names() {
    let long = "a-very-long-composition-name-that-exceeds-the-cap-by-a-lot";
    let mut root = xr_json("x", "XDb", true, false, &[]);
    root["object"]["spec"]["compositionRef"]["name"] = long.into();
    let mut bare = xr_json("y", "XDb", true, false, &[]);
    bare["object"]["spec"] = serde_json::json!({});
    bare["object"]["metadata"]
        .as_object_mut()
        .unwrap()
        .remove("namespace");
    let mut app = overview_app();
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(
        generation,
        Ok(OverviewLoad {
            snapshot: Snapshot::project_forest(
                [root, bare]
                    .into_iter()
                    .map(|root| serde_json::from_value(root).unwrap())
                    .collect(),
            )
            .unwrap(),
            type_count: 1,
            listed: 1,
            scope_types: 1,
            groups: Vec::new(),
            total: 2,
            skipped: Vec::new(),
            stale: Vec::new(),
            retained: Default::default(),
        }),
    );
    let rendered = render_to_string(&app, 150, 30);
    let row = |name: &str| {
        rendered
            .lines()
            .find(|line| line.contains(name))
            .unwrap_or_else(|| panic!("{name}: {rendered}"))
            .to_owned()
    };
    let x = row("XDb/x");
    assert!(x.contains("apps"), "{x}");
    assert!(x.contains(&long[..10]) && x.contains('…'), "{x}");
    assert!(!x.contains(long), "{x}");
    let y = row("XDb/y");
    let cells: Vec<_> = y.split_whitespace().collect();
    assert_eq!(cells[3..5], ["-", "-"], "{y}");
}

#[test]
fn overview_enter_shows_problem_details_and_t_opens_the_trace_only_on_xr_rows() {
    let mut app = managed_overview_app();
    key(&mut app, KeyCode::Char(']'));
    key(&mut app, KeyCode::Char(']'));
    select_named(&mut app, "role-deep");
    assert!(matches!(key(&mut app, KeyCode::Enter), UiAction::None));
    assert!(
        app.modal.is_some(),
        "Enter shows the details of a failing resource"
    );
    key(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
    assert_eq!(app.screen, Screen::Overview);

    select_named(&mut app, "role-deep");
    assert!(matches!(key(&mut app, KeyCode::Char('t')), UiAction::None));
    assert_eq!(app.status, screen::OVERVIEW_TRACE_HINT);
    assert_eq!(app.screen, Screen::Overview);

    app.set_selection(0);
    app.status.clear();
    key(&mut app, KeyCode::Char('t'));
    assert_eq!(app.status, screen::OVERVIEW_TRACE_HINT);
    assert_eq!(app.screen, Screen::Overview);

    select_named(&mut app, "mid");
    app.config.trace.program = "/bin/sh".into();
    assert!(matches!(
        key(&mut app, KeyCode::Char('t')),
        UiAction::Refresh
    ));
    assert_eq!(app.screen, Screen::Trace);
}

#[test]
fn t_opens_the_trace_of_an_xr_that_has_no_composition_yet() {
    let xr = |name: &str| {
        serde_json::json!({
            "apiVersion": "example.io/v1", "kind": "XDb",
            "metadata": {"name": name, "uid": format!("{name}-uid")},
            "spec": {"crossplane": {"resourceRefs": [
                {"apiVersion": "m.io/v1", "kind": "Bucket", "name": "mr"}
            ]}},
        })
    };
    let managed = serde_json::json!({
        "apiVersion": "m.io/v1", "kind": "Bucket",
        "metadata": {"name": "mr", "uid": "mr-uid"},
        "spec": {"compositionRef": {"name": "pretends"}},
    });
    let forest = crate::overview::build_forest(
        vec![xr("unresolved")],
        vec![managed],
        Vec::new(),
        &crate::overview::Scope::default(),
    );
    let mut app = overview_app();
    let generation = app.overview.as_ref().unwrap().generation;
    let mut load = overview_load(&[]);
    load.snapshot = Snapshot::project_forest(forest.roots).unwrap();
    app.apply_overview(generation, Ok(load));
    app.collapsed.clear();
    let counts = app.overview.as_ref().unwrap().counts;
    assert_eq!((counts.xrs, counts.managed), (1, 1));
    select_named(&mut app, "mr");
    key(&mut app, KeyCode::Char('t'));
    assert_eq!(app.status, screen::OVERVIEW_TRACE_HINT);
    assert_eq!(app.screen, Screen::Overview);
    select_named(&mut app, "unresolved");
    assert!(matches!(
        key(&mut app, KeyCode::Char('t')),
        UiAction::Refresh
    ));
    assert_eq!(app.screen, Screen::Trace);
}

#[test]
fn overview_decision_columns_stay_visible_when_objects_and_namespaces_are_long() {
    let long = "a-very-long-object-name-that-would-claim-the-whole-table-width";
    let mut root = xr_json(long, "XDb", true, false, &[]);
    root["object"]["metadata"]["namespace"] = "a-namespace-longer-than-twenty-cells".into();
    let mut app = overview_app();
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(
        generation,
        Ok(OverviewLoad {
            snapshot: Snapshot::project_forest(vec![serde_json::from_value(root).unwrap()])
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
    key(&mut app, KeyCode::Char(' '));
    select_named(&mut app, long);
    key(&mut app, KeyCode::Char(' '));
    for (width, labels) in [
        (
            120,
            &[
                "NAMESPACE",
                "UPGRADE",
                "CURRENT",
                "LATEST",
                "READY",
                "SYNCED",
            ][..],
        ),
        (100, &["NAMESPACE", "UPGRADE", "CURRENT", "LATEST"][..]),
    ] {
        let rendered = render_to_string(&app, width, 30);
        let header = rendered
            .lines()
            .find(|line| line.contains("OBJECT"))
            .unwrap();
        for label in labels {
            assert!(header.contains(label), "{width}: {label}: {header}");
        }
        let row = rendered.lines().find(|line| line.contains("…")).unwrap();
        assert!(row.contains("a-namespac…nty-cells"), "{row}");
    }
}
