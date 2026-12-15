use super::*;

fn manual_xr(
    name: &str,
    revision: &str,
    paused: bool,
    children: &[serde_json::Value],
) -> serde_json::Value {
    serde_json::json!({
        "object": {
            "apiVersion": "example.io/v1",
            "kind": "XDb",
            "metadata": {
                "name": name,
                "uid": format!("{name}-uid"),
                "namespace": "apps",
                "annotations": {"crossplane.io/paused": paused.to_string()},
            },
            "spec": {
                "compositionRef": {"name": "db"},
                "compositionUpdatePolicy": "Manual",
                "compositionRevisionRef": {"name": revision},
            },
            "status": {"conditions": [
                {"type": "Ready", "status": "True"},
                {"type": "Synced", "status": "True"},
            ]},
        },
        "children": children,
    })
}

/// `top` is current with two upgradable XRs below (one nested); `own` is upgradable with an
/// upgradable child; `loner` is upgradable with only a current child; `quiet` and `halted`
/// (paused) have nothing or one upgrade below.
fn below_app() -> App {
    let mut app = overview_app();
    let leaf = manual_xr("leaf", "db-1", false, &[]);
    let mid = manual_xr("mid", "db-1", false, &[leaf]);
    let sibling = manual_xr("sibling", "db-3", false, &[]);
    let top = manual_xr("top", "db-3", false, &[mid, sibling]);
    let own = manual_xr(
        "own",
        "db-1",
        false,
        &[manual_xr("kid", "db-1", false, &[])],
    );
    let loner = manual_xr(
        "loner",
        "db-1",
        false,
        &[manual_xr("current", "db-3", false, &[])],
    );
    let quiet = manual_xr(
        "quiet",
        "db-3",
        false,
        &[manual_xr("still", "db-3", false, &[])],
    );
    let halted = manual_xr(
        "halted",
        "db-3",
        true,
        &[manual_xr("stale", "db-1", false, &[])],
    );
    let roots = [top, own, loner, quiet, halted]
        .into_iter()
        .map(|value| serde_json::from_value(value).unwrap())
        .collect();
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(
        generation,
        Ok(OverviewLoad {
            snapshot: Snapshot::project_forest(roots).unwrap(),
            type_count: 1,
            listed: 1,
            scope_types: 1,
            groups: Vec::new(),
            total: 8,
            skipped: Vec::new(),
            stale: Vec::new(),
            retained: Default::default(),
        }),
    );
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![
        revision("db-1", "db", 1, "XDb"),
        revision("db-3", "db", 3, "XDb"),
    ]));
    app.collapsed = app
        .snapshot
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter(|node| node.role == NodeRole::Resource && node.child_count > 0)
        .map(|node| node.identity.clone())
        .collect();
    app
}

const AREA: Rect = Rect::new(0, 0, 150, 30);

/// Byte index of a count marker such as `2 ↑`, told from `Available ↑` by the digit before it.
fn marker_start(row: &str) -> Option<usize> {
    row.match_indices(" ↑")
        .map(|(at, _)| at)
        .find(|at| row[..*at].ends_with(|c: char| c.is_ascii_digit() || c == '+'))
        .map(|at| row[..at].rfind(' ').map_or(0, |space| space + 1))
}

fn below_rows(app: &App) -> Vec<String> {
    buffer_rows(&drawn_buffer(app, AREA))
        .into_iter()
        .filter(|row| marker_start(row).is_some())
        .collect()
}

fn row_of(app: &App, name: &str) -> String {
    buffer_rows(&drawn_buffer(app, AREA))
        .into_iter()
        .find(|row| row.contains(&format!("XDb/{name} ")) || row.contains(&format!("XDb/{name}│")))
        .unwrap_or_else(|| panic!("no row for {name}"))
}

fn marker_cell(app: &App, name: &str) -> ratatui::buffer::Cell {
    let buffer = drawn_buffer(app, AREA);
    let rows = buffer_rows(&buffer);
    let (y, row) = rows
        .iter()
        .enumerate()
        .find(|(_, row)| row.contains(&format!("XDb/{name}")) && marker_start(row).is_some())
        .unwrap_or_else(|| panic!("no marker on {name}"));
    let x = row[..marker_start(row).unwrap()].chars().count();
    buffer.cell((x as u16, y as u16)).unwrap().clone()
}

#[test]
fn collapsed_rows_count_every_upgradable_descendant_xr() {
    let app = below_app();
    assert!(row_of(&app, "top").contains("2 ↑"));
    assert!(row_of(&app, "halted").contains("1 ↑"));
}

#[test]
fn a_row_with_its_own_upgrade_counts_itself_with_those_below() {
    let app = below_app();
    let row = row_of(&app, "own");
    assert!(row.contains("2 ↑"), "{row}");
    assert!(!row.contains("Available"), "{row}");
}

#[test]
fn a_row_with_its_own_upgrade_and_none_below_keeps_available() {
    let app = below_app();
    let row = row_of(&app, "loner");
    assert!(row.contains("Available ↑"), "{row}");
    assert!(marker_start(&row).is_none(), "{row}");
}

#[test]
fn rows_without_upgradable_descendants_show_no_marker() {
    let app = below_app();
    let row = row_of(&app, "quiet");
    assert!(row.contains("Up to date"), "{row}");
    assert!(marker_start(&row).is_none(), "{row}");
}

#[test]
fn expanding_a_row_removes_its_marker_and_collapsing_restores_it() {
    let mut app = below_app();
    select_named(&mut app, "top");
    key(&mut app, KeyCode::Right);
    assert!(marker_start(&row_of(&app, "top")).is_none());
    assert!(row_of(&app, "mid").contains("2 ↑"));
    key(&mut app, KeyCode::Left);
    assert!(row_of(&app, "top").contains("2 ↑"));
}

#[test]
fn the_upgradable_filter_expands_rows_so_no_marker_shows() {
    let mut app = below_app();
    key(&mut app, KeyCode::Char('v'));
    assert!(below_rows(&app).is_empty(), "{:?}", below_rows(&app));
}

#[test]
fn header_rows_are_not_marked() {
    let app = below_app();
    let header = buffer_rows(&drawn_buffer(&app, AREA))
        .into_iter()
        .find(|row| row.contains("XDb.example.io"))
        .unwrap();
    assert!(marker_start(&header).is_none(), "{header}");
}

#[test]
fn counts_above_ninety_nine_are_capped() {
    assert_eq!(upgrade::below_label(7, false), "7 ↑");
    assert_eq!(upgrade::below_label(99, false), "99 ↑");
    assert_eq!(upgrade::below_label(100, false), "99+ ↑");
    assert_eq!(upgrade::below_label(5, true), "5 ^");
    assert!(upgrade::below_label(100, false).chars().count() <= UPGRADE_WIDTH);
}

#[test]
fn the_marker_is_peach_like_available_whether_paused_or_not_and_selected_on_the_selection() {
    let mut app = below_app();
    select_named(&mut app, "own");
    let theme = app.theme.clone();
    assert_eq!(marker_cell(&app, "top").fg, theme.palette.peach());
    assert_eq!(marker_cell(&app, "halted").fg, theme.palette.peach());
    select_named(&mut app, "top");
    assert_eq!(marker_cell(&app, "top").fg, theme.palette.base());
    assert_eq!(
        marker_cell(&app, "top").bg,
        theme.selected_row().bg.unwrap()
    );
}
