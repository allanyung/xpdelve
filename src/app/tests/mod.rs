use super::footer::*;
use super::overview_render::*;
use super::render::*;
use super::selection::*;
use super::*;
use crate::model::{Health, Snapshot};
use clap::Parser;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Color;

mod actions_tests;
mod below_tests;
mod config_tests;
mod content_tests;
mod context_rows_tests;
mod contexts_tests;
mod filters_tests;
mod footer_tests;
mod help_tests;
mod inspector_tests;
mod marks_tests;
mod modal_tests;
mod overview_tests;
mod palette_tests;
mod panel_tests;
mod retained_loads_tests;
mod scope_tests;
mod trace_tests;
mod tree_tests;
mod upgrade_tests;

fn app() -> App {
    app_with_theme("catppuccin-mocha", crate::config::ColorMode::Always)
}

fn resource_kind(group: &str, kind: &str) -> ResourceKind {
    ResourceKind {
        group: group.into(),
        kind: kind.into(),
    }
}

fn app_with_theme(name: &str, color: crate::config::ColorMode) -> App {
    let cli = Cli::parse_from(["xpdelve", "Root/root"]);
    let mut config = Config::default();
    config.skin.name = Some(name.into());
    let theme = Theme::resolve_for_mode(
        &config.skin,
        color,
        false,
        Some(terminal_colorsaurus::ThemeMode::Dark.into()),
    )
    .unwrap();
    let mut app = App::new(
        "Root/root".into(),
        config,
        config::default_path(),
        &cli,
        theme,
    );
    app.apply_snapshot(
            Snapshot::parse(
                br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}},"children":[{"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"child"}}}]}"#,
            )
            .unwrap(),
        );
    app
}

fn root_identity() -> Identity {
    Identity {
        group: String::new(),
        version: "v1".into(),
        kind: "Root".into(),
        namespace: None,
        name: "root".into(),
    }
}

fn copied_mouse_text(action: Option<UiAction>) -> Option<String> {
    match action {
        Some(UiAction::CopyWithToast(value)) => Some(value),
        Some(_) => panic!("expected no mouse action"),
        None => None,
    }
}

const DEFAULT_AREA: Rect = Rect::new(0, 0, 100, 20);

fn press(app: &mut App, code: KeyCode, area: Rect) -> UiAction {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE), area)
}

fn ctrl(app: &mut App, character: char, area: Rect) -> UiAction {
    app.handle_key(
        KeyEvent::new(KeyCode::Char(character), KeyModifiers::CONTROL),
        area,
    )
}

fn shift(app: &mut App, character: char, area: Rect) -> UiAction {
    app.handle_key(
        KeyEvent::new(KeyCode::Char(character), KeyModifiers::SHIFT),
        area,
    )
}

fn key(app: &mut App, code: KeyCode) -> UiAction {
    press(app, code, DEFAULT_AREA)
}

fn mouse_at(kind: MouseEventKind, column: u16, row: u16) -> MouseEvent {
    MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }
}

fn tree_body(area: Rect) -> Rect {
    Block::default()
        .borders(Borders::ALL)
        .inner(resource_tree_area(area).unwrap())
}

fn open_context_menu(app: &mut App, paused: bool) {
    app.modal = Some(Modal::ContextMenu {
        target: app.selected_target().unwrap(),
        paused,
        items: context_menu_items(paused, false),
        column: 10,
        row: 3,
        pressed: None,
    });
}

fn with_full_revisions(app: &mut App) {
    app.revisions = app_for_upgrades().revisions;
}

fn manual_ref(revision: &str) -> String {
    format!(
        r#"{{"compositionRef":{{"name":"db"}},"compositionUpdatePolicy":"Manual","compositionRevisionRef":{{"name":"{revision}"}}}}"#
    )
}

fn assert_pinned_regions_match(
    before: &[String],
    after: &[String],
    left: usize,
    right_start: usize,
    right_width: usize,
) {
    for (before, after) in before.iter().zip(after) {
        assert_eq!(
            horizontal_slice(before, 0, left),
            horizontal_slice(after, 0, left)
        );
        assert_eq!(
            horizontal_slice(before, right_start, right_width),
            horizontal_slice(after, right_start, right_width)
        );
    }
}

fn assert_destructive_modal_style(buffer: &Buffer, theme: &Theme) {
    assert_eq!(buffer.cell((10, 4)).unwrap().fg, theme.palette.red());
    assert_eq!(buffer.cell((12, 4)).unwrap().fg, theme.palette.red());
    assert_eq!(buffer.cell((11, 14)).unwrap().fg, theme.palette.yellow());
}

fn app_with_usage_snapshot() -> App {
    let mut app = app();
    app.apply_snapshot(
            Snapshot::parse(
                br#"{
                    "object":{"apiVersion":"example.io/v1","kind":"Root","metadata":{"name":"root"}},
                    "children":[
                        {"object":{"apiVersion":"apps/v1","kind":"Deployment","metadata":{"name":"app"}}},
                        {"object":{"apiVersion":"protection.crossplane.io/v1beta1","kind":"Usage","metadata":{"name":"usage"}}}
                    ]
                }"#,
            )
            .unwrap(),
        );
    app
}

fn app_with_extra_columns() -> App {
    let mut app = app();
    app.config.extra_columns = toml::from_str::<Config>(
        r#"
        [[extra_columns.Root]]
        name = "VALUE"
        path = "/status/value"
        width = 12
        [[extra_columns.Root]]
        name = "FLAG"
        path = "/status/enabled"
        [[extra_columns.Child]]
        name = "value"
        path = "/metadata/name"
        width = 8
        [[extra_columns.Child]]
        name = "CHILD ONLY"
        path = "/metadata/name"
        "#,
    )
    .unwrap()
    .extra_columns;
    app.apply_snapshot(Snapshot::parse(br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"},"status":{"value":"workspace","enabled":true}},"children":[{"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"child"}}}]}"#).unwrap());
    app
}

fn type_keys(app: &mut App, text: &str, area: Rect) {
    for character in text.chars() {
        press(app, KeyCode::Char(character), area);
    }
}

fn row_string(app: &App, width: u16, height: u16, row: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| render(frame, app)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..width)
        .map(|column| buffer.cell((column, row)).unwrap().symbol())
        .collect()
}

fn footer_text(app: &App, width: u16, height: u16) -> String {
    row_string(app, width, height, height - 2)
}

fn column_of(row: &str, needle: &str) -> Option<u16> {
    row.find(needle)
        .map(|byte| row[..byte].chars().count() as u16)
}

fn footer_app(
    root_spec: &str,
    root_ready: bool,
    child_ready: Option<bool>,
    read_only: bool,
) -> App {
    let condition = |ready: bool| {
        format!(
            r#""status":{{"conditions":[{{"type":"Ready","status":"{}"}}]}}"#,
            if ready { "True" } else { "False" }
        )
    };
    let child = child_ready
        .map(|ready| {
            format!(
                r#","children":[{{"object":{{"apiVersion":"v1","kind":"Child","metadata":{{"name":"child"}},{}}}}}]"#,
                condition(ready)
            )
        })
        .unwrap_or_default();
    let json = format!(
        r#"{{"object":{{"apiVersion":"v1","kind":"Root","metadata":{{"name":"root"}},"spec":{root_spec},{}}}{child}}}"#,
        condition(root_ready)
    );
    let mut app = app();
    app.config.read_only = read_only;
    app.apply_snapshot(Snapshot::parse(json.as_bytes()).unwrap());
    app
}

struct FooterSelection {
    name: &'static str,
    root_spec: &'static str,
    root_ready: bool,
    child_ready: Option<bool>,
    selected: usize,
    details: bool,
    inspect: bool,
}

impl FooterSelection {
    fn app(&self, read_only: bool) -> App {
        let mut app = footer_app(self.root_spec, self.root_ready, self.child_ready, read_only);
        app.set_selection(self.selected);
        app
    }
}

fn title_row(app: &App, width: u16) -> String {
    render_to_string(app, width, 36)
        .lines()
        .find(|line| line.contains("Resources [") || line.contains("Upgrade revisions ["))
        .unwrap_or_else(|| panic!("no title at {width}"))
        .to_owned()
}

fn apply_filter(app: &mut App, filter: &str) {
    match filter {
        "kind" => app.kind_filter = Some(resource_kind("example.io", "XDb")),
        "health" => app.health_filter = HealthFilter::Unhealthy,
        "upgradable" => app.upgradable_only = true,
        "excluded" => {
            app.excluded_kinds
                .insert(resource_kind("example.io", "XApp"));
        }
        "find" => app.find = "zz".into(),
        "text" => app.filter = "old".into(),
        other => panic!("{other}"),
    }
}

const FILTER_TITLES: [(&str, &str); 6] = [
    ("kind", "Kind: XDb"),
    ("health", "Health: Unhealthy"),
    ("upgradable", "Upgradable"),
    ("excluded", "Excluded: XApp.example.io"),
    ("find", "Find: zz"),
    ("text", "/old"),
];

fn part(lead: &'static str, text: &str, rank: Option<u8>) -> TitlePart {
    TitlePart {
        lead,
        text: text.into(),
        style: TitleStyle::Plain,
        rank,
    }
}

fn sample_parts() -> Vec<TitlePart> {
    vec![
        part(" ", "Resources", None),
        part(" ", "[3/8]", None),
        part(" · ", "/query", Some(5)),
        part(" · ", "Kind: XDb", Some(3)),
        part(" · ", "Health: Unhealthy", Some(4)),
        part(" · ", "Upgradable", Some(6)),
        part(" · ", "Excluded: a", Some(1)),
        part(" · ", "Find: x", Some(2)),
        part(" · ", "2 marked", Some(8)),
    ]
}

fn buffer_rows(buffer: &Buffer) -> Vec<String> {
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
        })
        .collect()
}

fn modal_rows(app: &App, modal: &Modal, screen: Rect, area: Rect, ascii: bool) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(screen.width, screen.height)).unwrap();
    terminal
        .draw(|frame| render_modal(frame, area, modal, &app.theme, ascii))
        .unwrap();
    buffer_rows(terminal.backend().buffer())
}

fn column_symbols(rows: &[String], x: u16, y: u16, height: u16) -> Vec<char> {
    rows[usize::from(y)..usize::from(y + height)]
        .iter()
        .map(|row| row.chars().nth(usize::from(x)).unwrap())
        .collect()
}

/// Top/mid/bottom thumb positions of a scrollbar drawn over a border column.
fn assert_thumb_progression(top: &[char], mid: &[char], end: &[char], thumb: char) {
    let top_thumb = thumb_rows(top, thumb);
    let mid_thumb = thumb_rows(mid, thumb);
    let end_thumb = thumb_rows(end, thumb);
    assert!(!top_thumb.is_empty() && !mid_thumb.is_empty() && !end_thumb.is_empty());
    assert_eq!(top_thumb[0], 0);
    assert_eq!(*end_thumb.last().unwrap(), top.len() - 1);
    assert!(mid_thumb[0] > top_thumb[0]);
    assert!(mid_thumb[0] < end_thumb[0]);
    for (column, thumb_at) in [(top, &top_thumb), (mid, &mid_thumb), (end, &end_thumb)] {
        for (row, symbol) in column.iter().enumerate() {
            if !thumb_at.contains(&row) {
                assert_eq!(*symbol, '│', "row {row}");
            }
        }
    }
}

fn thumb_rows(column: &[char], thumb: char) -> Vec<usize> {
    column
        .iter()
        .enumerate()
        .filter_map(|(row, symbol)| (*symbol == thumb).then_some(row))
        .collect()
}

fn set_text_scroll(modal: &mut Modal, scroll: u16) {
    match modal {
        Modal::Text { state, .. } | Modal::Inspector { state, .. } => {
            state.vertical_scroll = scroll;
        }
        _ => panic!("expected text modal"),
    }
}

fn text_max_scroll(modal: &Modal, body: Rect) -> u16 {
    match modal {
        Modal::Text { content, state, .. } | Modal::Inspector { content, state, .. } => {
            content
                .scroll_bounds(body.width, body.height, state.wrapped)
                .0
        }
        _ => panic!("expected text modal"),
    }
}

fn drawn_buffer(app: &App, area: Rect) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    terminal.draw(|frame| render(frame, app)).unwrap();
    terminal.backend().buffer().clone()
}

fn click_context_item(app: &mut App, area: Rect, item: usize) -> Option<UiAction> {
    let menu = context_menu_area(area, 10, 3);
    let inner = Block::default().borders(Borders::ALL).inner(menu);
    let click = |kind| mouse_at(kind, inner.x, inner.y + item as u16);
    assert!(
        app.handle_mouse(click(MouseEventKind::Down(MouseButton::Left)), area)
            .is_none()
    );
    app.handle_mouse(click(MouseEventKind::Up(MouseButton::Left)), area)
}

fn reference_selection_point(
    content: &str,
    body: Rect,
    (column, row): (u16, u16),
    viewport: Viewport,
    clamp: bool,
) -> Option<SelectionPoint> {
    let (column_offset, row_offset) = body_offset(body, column, row, clamp)?;
    let rows = visual_rows(content, body.width, viewport.wrapped);
    let visual_row = (usize::from(viewport.vertical) + usize::from(row_offset))
        .min(rows.len().saturating_sub(1));
    point_in_row(
        rows.get(visual_row)?,
        viewport.horizontal.saturating_add(column_offset),
        clamp,
    )
}

fn app_with_paused_child(root_paused: bool) -> App {
    let mut app = app();
    let root = if root_paused {
        r#","annotations":{"crossplane.io/paused":"true"}"#
    } else {
        ""
    };
    app.apply_snapshot(
        Snapshot::parse(
            format!(
                r#"{{"object":{{"apiVersion":"v1","kind":"Root","metadata":{{"name":"root"{root}}}}},"children":[{{"object":{{"apiVersion":"v1","kind":"Child","metadata":{{"name":"child","annotations":{{"crossplane.io/paused":"true"}}}}}}}}]}}"#
            )
            .as_bytes(),
        )
        .unwrap(),
    );
    app
}

fn app_with_finalizers() -> App {
    let mut app = app();
    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root","uid":"r","finalizers":["a.io/one","b.io/two"]}},"children":[
            {"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"first","uid":"c1","finalizers":["a.io/one"]}}},
            {"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"second","uid":"c2"}}}]}"#,
        )
        .unwrap(),
    );
    app
}

fn revision(name: &str, composition: &str, number: i64, kind: &str) -> CompositionRevisionInfo {
    CompositionRevisionInfo {
        name: name.into(),
        composition: composition.into(),
        number,
        composite_kind: kind.into(),
        composite_group: "example.io".into(),
    }
}

fn xr(name: &str, kind: &str, spec: &str) -> String {
    format!(
        r#"{{"object":{{"apiVersion":"example.io/v1","kind":"{kind}","metadata":{{"name":"{name}","uid":"{name}-uid"}},"spec":{spec}}}"#
    )
}

/// Root (manual, revision 1 of 3) with children: manual at latest, automatic, plain.
fn app_for_upgrades() -> App {
    let trace = format!(
        r#"{},"children":[{}}},{}}},{{"object":{{"apiVersion":"v1","kind":"Plain","metadata":{{"name":"plain","uid":"p"}}}}}}]}}"#,
        xr("old", "XDb", &manual_ref("db-1")),
        xr("current", "XDb", &manual_ref("db-3")),
        xr(
            "auto",
            "XDb",
            r#"{"compositionRef":{"name":"db"},"compositionRevisionRef":{"name":"db-1"}}"#
        ),
    );
    let mut app = app();
    app.apply_snapshot(Snapshot::parse(trace.as_bytes()).unwrap());
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![
        revision("db-1", "db", 1, "XDb"),
        revision("db-3", "db", 3, "XDb"),
        revision("db-2", "db", 2, "XDb"),
        revision("other-9", "db", 9, "Other"),
    ]));
    app
}

fn discovered(app: &mut App) {
    let generation = app.revisions.begin_refresh();
    app.apply_revisions(
        generation,
        Ok(vec![
            revision("db-1", "db", 1, "XDb"),
            revision("db-3", "db", 3, "XDb"),
        ]),
    );
}

fn first_state(app: &App) -> upgrade::UpgradeState {
    upgrade::upgrade_info(&app.snapshot.as_ref().unwrap().nodes[0], &app.revisions).state
}

fn upgrade_plan_for_first(app: &App) -> upgrade::UpgradePlan {
    app.upgrade_info_at(0).unwrap().plan.unwrap()
}

fn right_click(app: &mut App, area: Rect, row_offset: u16) {
    let body = tree_body(area);
    app.handle_mouse(
        mouse_at(
            MouseEventKind::Down(MouseButton::Right),
            body.x + 8,
            body.y + row_offset,
        ),
        area,
    );
}

fn menu_labels(app: &App) -> Vec<&'static str> {
    let Some(Modal::ContextMenu { items, .. }) = &app.modal else {
        panic!("expected context menu");
    };
    items.iter().map(|(_, label)| *label).collect()
}

fn click_menu_label(app: &mut App, area: Rect, label: &str) -> Option<UiAction> {
    let Some(Modal::ContextMenu {
        column, row, items, ..
    }) = &app.modal
    else {
        panic!("expected context menu");
    };
    let index = items.iter().position(|(_, text)| *text == label).unwrap();
    let menu = context_menu_area_with(area, *column, *row, items);
    let inner = Block::default().borders(Borders::ALL).inner(menu);
    let event = |kind| mouse_at(kind, inner.x, inner.y + index as u16);
    app.handle_mouse(event(MouseEventKind::Down(MouseButton::Left)), area);
    app.handle_mouse(event(MouseEventKind::Up(MouseButton::Left)), area)
}

/// Opens the upgrade view the way a user does: `:upgrade` in the command palette.
fn open_upgrade(app: &mut App) -> UiAction {
    key(app, KeyCode::Char(':'));
    for character in "upgrade".chars() {
        key(app, KeyCode::Char(character));
    }
    key(app, KeyCode::Enter)
}

fn render_to_string(app: &App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| render(frame, app)).unwrap();
    terminal.backend().to_string()
}

fn header_app(root_namespace: Option<&str>, read_only: bool) -> App {
    let mut app = app();
    app.config.read_only = read_only;
    let namespace = root_namespace
        .map(|namespace| format!(r#","namespace":"{namespace}""#))
        .unwrap_or_default();
    let json = format!(
        r#"{{"object":{{"apiVersion":"v1","kind":"Root","metadata":{{"name":"root"{namespace}}}}}}}"#
    );
    app.snapshot = Some(Arc::new(Snapshot::parse(json.as_bytes()).unwrap()));
    app
}

fn header_buffer(app: &App, width: u16) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(width, 1)).unwrap();
    terminal
        .draw(|frame| render_header(frame, frame.area(), app))
        .unwrap();
    terminal.backend().buffer().clone()
}

fn release(version: &str) -> crate::update::Release {
    crate::update::Release {
        version: version.into(),
        url: format!("https://github.com/allanyung/xpdelve/releases/tag/v{version}"),
    }
}

type Mutation = (&'static str, fn(&mut App));

fn app_with_header_selected() -> App {
    let root = |name: &str, revision: &str| {
        serde_json::from_str::<crate::model::TraceNode>(&format!(
            "{}}}",
            xr(name, "XDb", &manual_ref(revision))
        ))
        .unwrap()
    };
    let mut app = app();
    app.apply_snapshot(
        Snapshot::project_forest(vec![root("old", "db-1"), root("new", "db-3")]).unwrap(),
    );
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![
        revision("db-1", "db", 1, "XDb"),
        revision("db-3", "db", 3, "XDb"),
    ]));
    assert_eq!(app.selected_node().unwrap().role, NodeRole::Header);
    app
}

fn overview_root(
    name: &str,
    kind: &str,
    namespace: Option<&str>,
    revision: &str,
) -> crate::model::TraceNode {
    let namespace =
        namespace.map_or_else(String::new, |value| format!(r#","namespace":"{value}""#));
    serde_json::from_str(&format!(
        r#"{{"object":{{"apiVersion":"example.io/v1","kind":"{kind}","metadata":{{"name":"{name}","uid":"{name}-uid"{namespace}}},"spec":{},"status":{{"conditions":[{{"type":"Ready","status":"True"}},{{"type":"Synced","status":"True"}}]}}}}}}"#,
        manual_ref(revision)
    ))
    .unwrap()
}

fn overview_load(names: &[(&str, &str, &str)]) -> OverviewLoad {
    let roots = names
        .iter()
        .map(|(name, kind, revision)| overview_root(name, kind, Some("apps"), revision))
        .collect();
    OverviewLoad {
        snapshot: Snapshot::project_forest(roots).unwrap(),
        type_count: 2,
        listed: 2,
        scope_types: 2,
        groups: Vec::new(),
        total: names.len(),
        skipped: Vec::new(),
        stale: Vec::new(),
        retained: Default::default(),
    }
}

/// Overview screen with XDb `old` (upgradable), `new` (current) and XApp `other` (upgradable).
fn overview_app() -> App {
    let mut app = app();
    let cli = Cli::parse_from(["xpdelve"]);
    app = App::new_overview(
        app.config.clone(),
        config::default_path(),
        &cli,
        app.theme.clone(),
    );
    app.config.trace.program = "/bin/sh".into();
    app.overview.as_mut().unwrap().generation = 1;
    let generation = 1;
    app.apply_overview(
        generation,
        Ok(overview_load(&[
            ("old", "XDb", "db-1"),
            ("new", "XDb", "db-3"),
            ("other", "XApp", "db-1"),
        ])),
    );
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![
        revision("db-1", "db", 1, "XDb"),
        revision("db-3", "db", 3, "XDb"),
        revision("db-2", "db", 2, "XApp"),
    ]));
    app
}

fn select_named(app: &mut App, name: &str) {
    let position = app
        .visible_shared()
        .iter()
        .position(|index| app.snapshot.as_ref().unwrap().nodes[*index].identity.name == name)
        .unwrap();
    app.set_selection(position);
}

fn visible_names(app: &App) -> Vec<String> {
    let snapshot = app.snapshot.as_ref().unwrap();
    app.visible_shared()
        .iter()
        .map(|index| {
            let node = &snapshot.nodes[*index];
            match node.role {
                NodeRole::Header => format!("[{}]", node.resource_kind.kind),
                NodeRole::Resource => node.identity.name.clone(),
                NodeRole::Context => format!("({})", node.identity.name),
            }
        })
        .collect()
}

fn nested_overview_app() -> App {
    let mut app = overview_app();
    let leaf = xr_json("leaf", "XDb", true, false, &[]);
    let mid = xr_json("mid", "XDb", true, false, &[leaf]);
    let top = xr_json("top", "XDb", true, false, &[mid]);
    let other = xr_json("solo", "XApp", true, false, &[]);
    let roots = [top, other]
        .into_iter()
        .map(|value| serde_json::from_value(value).unwrap())
        .collect();
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(
        generation,
        Ok(OverviewLoad {
            snapshot: Snapshot::project_forest(roots).unwrap(),
            type_count: 2,
            listed: 2,
            scope_types: 2,
            groups: Vec::new(),
            total: 4,
            skipped: Vec::new(),
            stale: Vec::new(),
            retained: Default::default(),
        }),
    );
    app.collapsed.clear();
    app
}

fn mr_json(name: &str, kind: &str, ready: bool) -> serde_json::Value {
    serde_json::json!({"object": {
        "apiVersion": "mr.example.io/v1",
        "kind": kind,
        "metadata": {"name": name, "uid": format!("{name}-uid"), "namespace": "apps"},
        "spec": {},
        "status": {"conditions": [
            {"type": "Ready", "status": if ready { "True" } else { "False" }, "reason": "Unavailable", "message": "not ready"},
            {"type": "Synced", "status": "True"},
        ]},
    }})
}

fn managed_load(extra_nested: bool) -> OverviewLoad {
    let mut inner = vec![
        mr_json("bucket-deep", "Bucket", true),
        mr_json("role-deep", "Role", false),
    ];
    if extra_nested {
        inner.push(xr_json(
            "fresh",
            "XDb",
            true,
            false,
            &[mr_json("fresh-mr", "Bucket", true)],
        ));
    }
    let mid = xr_json("mid", "XDb", true, false, &inner);
    let top = xr_json(
        "top",
        "XDb",
        true,
        false,
        &[mr_json("bucket-top", "Bucket", true), mid],
    );
    let solo = xr_json(
        "solo",
        "XApp",
        true,
        false,
        &[mr_json("solo-mr", "Bucket", true)],
    );
    let roots = [top, solo]
        .into_iter()
        .map(|value| serde_json::from_value(value).unwrap())
        .collect();
    OverviewLoad {
        snapshot: Snapshot::project_forest(roots).unwrap(),
        type_count: 2,
        listed: 4,
        scope_types: 4,
        groups: Vec::new(),
        total: 3,
        skipped: Vec::new(),
        stale: Vec::new(),
        retained: Default::default(),
    }
}

fn managed_overview_app() -> App {
    let mut app = overview_app();
    let generation = app.overview.as_ref().unwrap().generation;
    app.collapsed.clear();
    app.overview.as_mut().unwrap().seen.clear();
    app.apply_overview(generation, Ok(managed_load(false)));
    app
}

fn reload_managed(app: &mut App, extra_nested: bool) {
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(generation, Ok(managed_load(extra_nested)));
}

fn context_entries() -> Vec<contexts::ContextEntry> {
    ["dev:kind-dev", "prod:eks-prod", "staging:eks-stage"]
        .iter()
        .map(|pair| {
            let (name, cluster) = pair.split_once(':').unwrap();
            contexts::ContextEntry {
                name: name.into(),
                cluster: cluster.into(),
            }
        })
        .collect()
}

fn connected_overview_app() -> App {
    let mut app = overview_app();
    app.connection.initial_done = true;
    app.kube_context = "prod".into();
    app
}

fn fake_kubernetes() -> Arc<Kubernetes> {
    Kubernetes::for_tests(crate::kubernetes::fake::FakeApi::empty().client(), "prod")
}

fn switching_app() -> App {
    let mut app = connected_overview_app();
    app.kubernetes = Some(fake_kubernetes());
    app.connection.begin_switch("dev".into());
    app
}

fn type_text(app: &mut App, text: &str) {
    for character in text.chars() {
        key(app, KeyCode::Char(character));
    }
}

fn press_with(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> UiAction {
    app.handle_key(KeyEvent::new(code, modifiers), DEFAULT_AREA)
}

const AUTO_SPEC: &str =
    r#"{"compositionRef":{"name":"db"},"compositionRevisionRef":{"name":"db-1"}}"#;

/// Root `top` > `branch` (collapsed) > `leaf` (not ready, and upgradable).
fn collapsed_branch_app() -> App {
    let trace = format!(
        r#"{},"children":[{},"children":[{}}}]}}]}}"#,
        xr("top", "XDb", AUTO_SPEC),
        xr("branch", "XDb", AUTO_SPEC),
        xr("leaf", "XDb", &manual_ref("db-1")),
    )
    .replace(
        r#""name":"leaf","uid":"leaf-uid"}"#,
        r#""name":"leaf","uid":"leaf-uid"},"status":{"conditions":[{"type":"Ready","status":"False","reason":"Waiting"}]}"#,
    );
    let mut app = app();
    app.apply_snapshot(Snapshot::parse(trace.as_bytes()).unwrap());
    with_full_revisions(&mut app);
    let branch = app.snapshot.as_ref().unwrap().nodes[1].identity.clone();
    app.collapsed.insert(branch);
    app
}

fn scope_groups() -> Vec<crate::overview::GroupSummary> {
    [
        ("allan.databricks.azure.dai.nn.nl", 3, 10),
        ("cpt.nn.nl", 2, 40),
        ("databricks.azure.nn.nl", 1, 2),
        ("pieter.databricks.azure.dai.nn.nl", 3, 12),
    ]
    .iter()
    .map(|(group, types, xrs)| crate::overview::GroupSummary {
        group: (*group).into(),
        types: *types,
        xrs: Some(*xrs),
    })
    .collect()
}

fn scope_app() -> App {
    let mut app = overview_app();
    let overview = app.overview.as_mut().unwrap();
    overview.groups = scope_groups();
    overview.groups_loaded = true;
    app
}

fn open_scope(app: &mut App) {
    app.execute_palette_action(PaletteAction::ChangeScope);
}

fn scope_modal(app: &App) -> (&scope_picker::ScopeSelection, &str, usize) {
    let Some(Modal::ScopePicker {
        selection,
        filter,
        cursor,
        ..
    }) = &app.modal
    else {
        panic!("expected the scope picker");
    };
    (selection, filter, *cursor)
}

/// A skipped kind whose reason is the one that shows `reason` as its text.
fn skip(kind: &str, group: &str, reason: &str) -> crate::overview::SkippedType {
    use crate::overview::SkipReason;
    crate::overview::SkippedType {
        kind: kind.into(),
        group: group.into(),
        reason: match reason {
            "timed out after 15s" => SkipReason::TimedOut,
            "not readable" => SkipReason::NotReadable,
            "load deadline reached" => SkipReason::DeadlineReached,
            other => SkipReason::Server(other.to_owned()),
        },
    }
}

fn load_with(
    skipped: Vec<crate::overview::SkippedType>,
    stale: Vec<crate::overview::SkippedType>,
) -> OverviewLoad {
    let mut load = overview_load(&[("old", "XDb", "db-1")]);
    load.skipped = skipped;
    load.stale = stale;
    load.listed = 40;
    load
}

fn xr_json(
    name: &str,
    kind: &str,
    ready: bool,
    paused: bool,
    children: &[serde_json::Value],
) -> serde_json::Value {
    serde_json::json!({
        "object": {
            "apiVersion": "example.io/v1",
            "kind": kind,
            "metadata": {
                "name": name,
                "uid": format!("{name}-uid"),
                "namespace": "apps",
                "annotations": {"crossplane.io/paused": paused.to_string()},
            },
            "spec": {"compositionRef": {"name": "db"}},
            "status": {"conditions": [
                {"type": "Ready", "status": if ready { "True" } else { "False" }},
                {"type": "Synced", "status": "True"},
            ]},
        },
        "children": children,
    })
}

fn panel_text(row: &panel::PanelRow) -> (String, Option<String>) {
    let text = |row: &inspector::HeaderRow| {
        format!(
            "{} {}",
            row.label,
            row.spans
                .iter()
                .map(|(value, _)| value.as_str())
                .collect::<String>()
        )
    };
    (text(&row.left), row.right.as_ref().map(text))
}

fn panel_lines(app: &App, left_value_width: Option<usize>) -> Vec<(String, Option<String>)> {
    panel::overview_panel_rows(app, left_value_width)
        .iter()
        .map(panel_text)
        .collect()
}

fn panel_tones(row: &inspector::HeaderRow) -> Vec<inspector::Tone> {
    row.spans.iter().map(|(_, tone)| *tone).collect()
}

fn hanging_kubernetes() -> Arc<Kubernetes> {
    Kubernetes::for_tests(
        crate::kubernetes::fake::FakeApi::new(|_, _| crate::kubernetes::fake::Reply::Hang).client(),
        "prod",
    )
}

fn hidden_marks_app() -> App {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.marked.len(), 2);
    app.filter = "old".into();
    app
}

fn confirm_modal(app: &App) -> (usize, usize) {
    let Some(Modal::HiddenMarks { bulk, hidden }) = &app.modal else {
        panic!(
            "expected the hidden-marks confirmation, got {:?}",
            app.modal.is_some()
        );
    };
    (*hidden, bulk.total())
}
