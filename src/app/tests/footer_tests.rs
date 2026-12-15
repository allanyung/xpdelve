use super::*;

#[test]
fn header_row_and_resource_count_use_the_yellow_slot() {
    let app = app();
    let area = Rect::new(0, 0, 100, 16);
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    terminal
        .draw(|frame| render_tree(frame, area, &app))
        .unwrap();
    let buffer = terminal.backend().buffer();
    let yellow = app.theme.palette.yellow();
    let find = |row: u16, symbol: &str| {
        (0..area.width).find(|x| buffer.cell((*x, row)).unwrap().symbol() == symbol)
    };
    let object = find(1, "O").unwrap();
    assert_eq!(buffer.cell((object, 1)).unwrap().fg, yellow);
    let count = find(0, "[").unwrap();
    assert_eq!(buffer.cell((count, 0)).unwrap().fg, yellow);
    let heading = find(0, "R").unwrap();
    assert_ne!(buffer.cell((heading, 0)).unwrap().fg, yellow);
}

#[test]
fn full_screen_content_views_reserve_a_footer_row_below_the_block() {
    let area = Rect::new(0, 0, 100, 40);
    for kind in [
        ContentKind::Describe,
        ContentKind::Yaml,
        ContentKind::Events,
        ContentKind::Inspector,
        ContentKind::Diff,
    ] {
        let layout = content_layout(area, kind, 0);
        assert_eq!(layout.block, Rect::new(0, 0, 100, 39), "{kind:?}");
        assert_eq!(layout.footer, Rect::new(0, 39, 100, 1), "{kind:?}");
        assert_eq!(layout.body, Rect::new(1, 1, 98, 37), "{kind:?}");
    }
}

#[test]
fn popup_content_views_keep_the_footer_inside_the_border() {
    for kind in [ContentKind::Error, ContentKind::SmallError] {
        let popup = content_modal_area(Rect::new(0, 0, 100, 40), kind);
        let layout = ContentLayout::new(popup, kind, 0);
        assert_eq!(layout.block, popup, "{kind:?}");
        assert_eq!(layout.footer.bottom() + 1, popup.bottom(), "{kind:?}");
        assert_eq!(layout.body.bottom(), layout.footer.y, "{kind:?}");
    }
}

#[test]
fn delete_confirmation_uses_red_border_and_footer_legend() {
    let modal = Modal::Delete {
        targets: vec![Target {
            identity: Identity {
                group: "very-long.example.crossplane.io".into(),
                version: "v1".into(),
                kind: "VeryLongResourceKind".into(),
                namespace: Some("default".into()),
                name: "a-resource-name-that-is-long-enough-to-require-truncation".into(),
            },
            expected_uid: Some("must-not-be-rendered".into()),
        }],
        propagation: DeletePropagation::Foreground,
    };
    let backend = TestBackend::new(120, 20);
    let mut terminal = Terminal::new(backend).unwrap();
    let area = centered(Rect::new(0, 0, 120, 20), 100, 12);
    let theme = app().theme;
    terminal
        .draw(|frame| render_modal(frame, area, &modal, &theme, false))
        .unwrap();
    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("Propagation"));
    assert!(rendered.contains("● Foreground"));
    assert!(rendered.contains("○ Background"));
    assert!(rendered.contains("○ Orphan"));
    assert!(rendered.contains("Dependents are deleted before the resource."));
    assert!(rendered.contains("c:Change propagation"), "{rendered}");
    assert!(rendered.contains("Enter:Delete"));
    assert!(!rendered.contains("UID"));
    assert!(!rendered.contains("must-not-be-rendered"));
    assert_eq!(
        terminal.backend().buffer().cell((10, 4)).unwrap().symbol(),
        "╭"
    );
    assert_destructive_modal_style(terminal.backend().buffer(), &theme);
}

#[test]
fn main_footer_groups_navigation_then_discovery_then_actions() {
    let app = app();
    let mut terminal = Terminal::new(TestBackend::new(240, 16)).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let key = terminal.backend().buffer().cell((1, 14)).unwrap();
    assert_eq!(key.fg, app.theme.palette.sky());
    assert!(key.modifier.contains(Modifier::BOLD));
    assert_eq!(
        terminal.backend().buffer().cell((12, 14)).unwrap().fg,
        app.theme.palette.overlay1()
    );
    let footer = footer_text(&app, 240, 16);
    let navigation = footer.find("Left/Right:collapse/expand").unwrap();
    let mark = footer.find("Space:mark").unwrap();
    let command = footer.find("::command").unwrap();
    let actions = footer.find("ctrl-d:delete").unwrap();
    assert!(navigation < mark && mark < command && command < actions);
    for removed in ["L:logical-name", "X:external-name", "M:policies"] {
        assert!(!footer.contains(removed), "{footer:?}");
    }
}

#[test]
fn tree_scroll_slot_is_dim_without_overflow_and_dropped_on_narrow_terminals() {
    let mut app = app();
    app.show_logical_name = true;
    app.show_external_name = true;
    app.show_management_policies = true;
    let mut saw_overflow = false;
    let mut saw_no_overflow = false;
    for width in [32, 60, 100, 240] {
        let footer = footer_text(&app, width, 20);
        if slot_region_width(width).is_none() {
            assert!(!footer.contains(SCROLL_SLOT), "{width}: {footer:?}");
            continue;
        }
        assert!(footer.trim_end().ends_with(SCROLL_SLOT), "{footer:?}");
        let overflow = tree_overflows(&app, width, 20);
        saw_overflow |= overflow;
        saw_no_overflow |= !overflow;
        assert_eq!(slot_active(&app, width, 20, 2), overflow, "{width}");
        if width == 240 {
            assert!(footer.contains("E:events"));
        }
    }
    assert!(saw_overflow && saw_no_overflow);
    app.filter = "child".into();
    let mut terminal = Terminal::new(TestBackend::new(100, 20)).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let output = terminal.backend().to_string();
    assert!(output.contains("/child"));
    assert!(output.contains(SCROLL_SLOT));

    for mode in [InputMode::Filter, InputMode::Find, InputMode::Command] {
        app.mode = mode;
        terminal.draw(|frame| render(frame, &app)).unwrap();
        assert!(!terminal.backend().to_string().contains(SCROLL_SLOT));
    }
    app.mode = InputMode::Normal;
    app.snapshot = None;
    for slot in 0..SLOTS.len() {
        assert!(!slot_active(&app, 100, 20, slot), "{slot}");
    }
}

const NAVIGATION_SNAPSHOT: &[u8] = br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"},"status":{"conditions":[{"type":"Ready","status":"True"}]}},"children":[{"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"deleted"}},"error":{"code":404,"message":"object missing"}},{"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"unready"},"status":{"conditions":[{"type":"Ready","status":"False"}]}}}]}"#;

#[test]
fn enter_slot_tracks_selected_details_not_health() {
    let mut app = app();
    app.apply_snapshot(Snapshot::parse(NAVIGATION_SNAPSHOT).unwrap());
    for (position, expected) in [(0, false), (1, true), (2, true), (0, false)] {
        app.set_selection(position);
        assert!(footer_text(&app, 160, 20).contains(DETAILS_SLOT));
        assert_eq!(slot_active(&app, 160, 20, 0), expected, "{position}");
    }
}

const WIDE: usize = 400;

#[test]
fn content_footer_groups_navigation_before_other_actions() {
    assert_eq!(
        content_modal_footer(ContentKind::Yaml, false, WIDE),
        " drag:copy  c:copy all  j/k or ↑/↓:vertical  h/l or ←/→:horizontal  w:wrap  /:search  n:next match  N:previous match  Esc:close"
    );
    assert_eq!(
        content_modal_footer(ContentKind::Yaml, true, WIDE),
        " drag:copy  c:copy all  j/k or ↑/↓:vertical  w:unwrap  /:search  n:next match  N:previous match  Esc:close"
    );
    assert_eq!(
        content_modal_footer(ContentKind::Events, true, WIDE),
        " drag:copy  c:copy all  j/k or ↑/↓:vertical  /:search  n:next match  N:previous match  Esc:close"
    );
    assert_eq!(
        content_modal_footer(ContentKind::Error, true, WIDE),
        " drag:copy  c:copy all  j/k or ↑/↓:vertical  /:search  n:next match  N:previous match  Esc:close"
    );
    assert_eq!(
        content_modal_footer(ContentKind::Describe, false, WIDE),
        " drag:copy  c:copy all  j/k or ↑/↓:vertical  h/l or ←/→:horizontal  /:search  n:next match  N:previous match  Esc:close"
    );
    assert_eq!(
        content_modal_footer(ContentKind::Inspector, false, WIDE),
        " Tab:switch  i:composition  I:xrd  d:diff  drag:copy  c:copy all  j/k or ↑/↓:vertical  h/l or ←/→:horizontal  w:wrap  /:search  n:next match  N:previous match  Esc:close"
    );
    assert_eq!(
        content_modal_footer(ContentKind::Inspector, true, WIDE),
        " Tab:switch  i:composition  I:xrd  d:diff  drag:copy  c:copy all  j/k or ↑/↓:vertical  w:unwrap  /:search  n:next match  N:previous match  Esc:close"
    );
    assert_eq!(
        content_modal_footer(ContentKind::Diff, false, WIDE),
        " Tab:switch  i:composition  I:xrd  d:yaml  drag:copy  c:copy all  j/k or ↑/↓:vertical  h/l or ←/→:horizontal  w:wrap  /:search  n:next match  N:previous match  Esc:close"
    );
    assert_eq!(
        content_modal_footer(ContentKind::SmallError, false, WIDE),
        " j/k or ↑/↓:scroll  Esc/q:close"
    );
}

const MAIN_FOOTER: &str = " Left/Right:collapse/expand  Space:mark  ::command  :upgrade  ?:help  /:filter  ctrl-d:delete  p:pause  f:reconcile  d:describe  y:YAML  e:edit  s:status  E:events";

fn hint_texts(line: &str) -> Vec<String> {
    line.split("  ")
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .collect()
}

const SLOTS: [&str; 3] = [DETAILS_SLOT, INSPECT_SLOT, SCROLL_SLOT];

fn tree_overflows(app: &App, width: u16, height: u16) -> bool {
    let tree = resource_tree_area(Rect::new(0, 0, width, height)).unwrap();
    tree_table_plan(app, tree, &app.visible_shared())
        .unwrap()
        .horizontal_layout(0)
        .max_offset()
        > 0
}

const SEPARATOR_OFFSET: u16 = 2;
const FIRST_SLOT_OFFSET: u16 = 5;

/// Columns the left hints occupy at `width`: whole hints fitted to the width
/// left beside the slot region, whatever the selection.
fn left_end(app: &App, width: u16) -> u16 {
    fit_hints(
        &main_footer_groups(app.config.read_only),
        usize::from(footer_left_width(width)),
    )
    .width() as u16
}

fn first_slot_column(app: &App, width: u16) -> u16 {
    left_end(app, width) + FIRST_SLOT_OFFSET
}

/// Assert the slot sits at its fixed columns with its full text, and return
/// whether it is drawn with key styling (`true`) or entirely dim (`false`).
fn slot_active(app: &App, width: u16, height: u16, slot: usize) -> bool {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| render(frame, app)).unwrap();
    let buffer = terminal.backend().buffer();
    let mut start = first_slot_column(app, width);
    for text in &SLOTS[..slot] {
        start += text.len() as u16 + 2;
    }
    let cells: Vec<_> = (0..SLOTS[slot].len() as u16)
        .map(|offset| buffer.cell((start + offset, height - 2)).unwrap())
        .collect();
    let symbols: String = cells.iter().map(|cell| cell.symbol()).collect();
    assert_eq!(symbols, SLOTS[slot], "{width}");
    let key = &cells[0];
    let active = key.fg == app.theme.palette.sky();
    if active {
        assert!(key.modifier.contains(Modifier::BOLD), "{symbols}");
        let label = cells.last().unwrap();
        assert_eq!(label.fg, app.theme.palette.overlay1(), "{symbols}");
        assert!(!label.modifier.contains(Modifier::BOLD), "{symbols}");
    } else {
        for cell in &cells {
            assert_eq!(cell.fg, app.theme.palette.overlay1(), "{symbols}");
            assert!(!cell.modifier.contains(Modifier::BOLD), "{symbols}");
        }
    }
    active
}

const FOOTER_SELECTIONS: [FooterSelection; 4] = [
    FooterSelection {
        name: "plain",
        root_spec: "{}",
        root_ready: true,
        child_ready: Some(true),
        selected: 0,
        details: false,
        inspect: false,
    },
    FooterSelection {
        name: "details",
        root_spec: "{}",
        root_ready: true,
        child_ready: Some(false),
        selected: 1,
        details: true,
        inspect: false,
    },
    FooterSelection {
        name: "composite",
        root_spec: r#"{"compositionRef":{"name":"comp"}}"#,
        root_ready: true,
        child_ready: Some(true),
        selected: 0,
        details: false,
        inspect: true,
    },
    FooterSelection {
        name: "composite with details",
        root_spec: r#"{"resourceRef":{"name":"xr"}}"#,
        root_ready: false,
        child_ready: Some(true),
        selected: 0,
        details: true,
        inspect: true,
    },
];

const FOOTER_WIDTHS: [u16; 9] = [32, 60, 87, 88, 91, 92, 100, 120, 240];

fn footer_left_width(width: u16) -> u16 {
    width - slot_region_width(width).unwrap_or(0)
}

#[test]
fn footer_fitting_keeps_whole_hints_in_order_across_widths() {
    let groups = main_footer_groups(false);
    assert_eq!(fit_hints(&groups, WIDE), MAIN_FOOTER);
    let all = hint_texts(MAIN_FOOTER);
    let priority = |text: &str| {
        groups
            .iter()
            .flatten()
            .find(|hint| hint.text == text)
            .unwrap()
            .priority
    };
    let mut previous = all.clone();
    for width in [240, 120, 100, 80, 60, 32] {
        let line = fit_hints(&groups, width);
        let kept = hint_texts(&line);
        assert!(line.starts_with(' ') && !line.ends_with(' '), "{line:?}");
        assert!(line.width() <= width, "{width}: {line:?}");
        assert!(
            kept.iter().any(|text| text == "?:help"),
            "{width}: {line:?}"
        );
        let positions: Vec<_> = kept
            .iter()
            .map(|text| all.iter().position(|full| full == text).unwrap())
            .collect();
        assert!(positions.is_sorted(), "{width}: {line:?}");
        assert!(kept.iter().all(|text| previous.contains(text)), "{width}");
        let weakest_kept = kept
            .iter()
            .map(|text| priority(text))
            .filter(|priority| *priority < ESSENTIAL)
            .min();
        let strongest_dropped = all
            .iter()
            .filter(|text| !kept.contains(text))
            .map(|text| priority(text))
            .max();
        if let (Some(kept), Some(dropped)) = (weakest_kept, strongest_dropped) {
            assert!(dropped <= kept, "{width}: {line:?}");
        }
        previous = kept;
    }
    assert_eq!(fit_hints(&groups, 7), " ?:help");
}

#[test]
fn footer_fitting_drops_hints_in_priority_order() {
    let groups = main_footer_groups(false);
    let mut kept = hint_texts(MAIN_FOOTER);
    let mut dropped = Vec::new();
    for width in (1..=MAIN_FOOTER.width()).rev() {
        let line = fit_hints(&groups, width);
        for text in kept.clone() {
            if !hint_texts(&line).contains(&text) {
                dropped.push(text);
            }
        }
        kept = hint_texts(&line);
    }
    assert_eq!(
        dropped,
        [
            ":upgrade",
            "f:reconcile",
            "ctrl-d:delete",
            "e:edit",
            "p:pause",
            "Space:mark",
            "Left/Right:collapse/expand",
            "E:events",
            "s:status",
            "y:YAML",
            "d:describe",
            "/:filter",
            "::command",
        ]
    );
    assert_eq!(kept, ["?:help"]);
}

#[test]
fn footer_never_cuts_a_hint_even_when_nothing_else_fits() {
    let groups = main_footer_groups(false);
    assert_eq!(fit_hints(&groups, 3), " ?:help");
    assert_eq!(fit_hints(&[Vec::new(), Vec::new()], 10), "");
}

#[test]
fn main_footer_left_side_never_depends_on_the_selection() {
    for read_only in [false, true] {
        let groups = main_footer_groups(read_only);
        for width in FOOTER_WIDTHS {
            let left_width = footer_left_width(width);
            let expected = fit_hints(&groups, usize::from(left_width));
            for selection in &FOOTER_SELECTIONS {
                let name = selection.name;
                let app = selection.app(read_only);
                let footer = footer_text(&app, width, 20);
                let left = footer.split(SLOT_SEPARATOR).next().unwrap();
                assert_eq!(
                    left.trim_end(),
                    expected,
                    "{name} width {width} read_only {read_only}"
                );
                assert!(left.contains("?:help"), "{name} {width}: {footer:?}");
            }
        }
    }
}

#[test]
fn footer_slots_keep_their_columns_and_dim_when_inapplicable() {
    for read_only in [false, true] {
        for width in FOOTER_WIDTHS {
            if slot_region_width(width).is_none() {
                continue;
            }
            for selection in &FOOTER_SELECTIONS {
                let app = selection.app(read_only);
                let case = format!("{} width {width} read_only {read_only}", selection.name);
                assert_eq!(slot_active(&app, width, 20, 0), selection.details, "{case}");
                assert_eq!(slot_active(&app, width, 20, 1), selection.inspect, "{case}");
                assert_eq!(
                    slot_active(&app, width, 20, 2),
                    tree_overflows(&app, width, 20),
                    "{case}"
                );
                let footer = footer_text(&app, width, 20);
                let after_left: String = footer
                    .chars()
                    .skip(usize::from(left_end(&app, width)))
                    .collect();
                assert_eq!(
                    after_left.trim_end(),
                    format!("  {SLOT_SEPARATOR}  {DETAILS_SLOT}  {INSPECT_SLOT}  {SCROLL_SLOT}"),
                    "{case}"
                );
            }
        }
    }
}

#[test]
fn footer_slot_columns_follow_the_left_hints_and_ignore_the_selection() {
    for read_only in [false, true] {
        for width in [92, 100, 120, 160, 240] {
            let expected = first_slot_column(&FOOTER_SELECTIONS[0].app(read_only), width);
            for selection in &FOOTER_SELECTIONS {
                let app = selection.app(read_only);
                let case = format!("{} width {width} read_only {read_only}", selection.name);
                let footer = footer_text(&app, width, 20);
                for (slot, offset) in SLOTS.iter().zip([0, 15, 28]) {
                    assert_eq!(column_of(&footer, slot), Some(expected + offset), "{case}");
                }
                assert_eq!(
                    column_of(&footer, SLOT_SEPARATOR),
                    Some(expected - FIRST_SLOT_OFFSET + SEPARATOR_OFFSET),
                    "{case}"
                );
                assert_eq!(expected, first_slot_column(&app, width), "{case}");
            }
        }
    }
}

#[test]
fn footer_slot_columns_hold_while_navigating() {
    let mut app = app();
    app.apply_snapshot(Snapshot::parse(NAVIGATION_SNAPSHOT).unwrap());
    for width in [92, 100, 160, 240] {
        let columns: Vec<_> = [0, 1, 2, 1, 0]
            .into_iter()
            .map(|position| {
                app.set_selection(position);
                let footer = footer_text(&app, width, 20);
                SLOTS.map(|slot| column_of(&footer, slot))
            })
            .collect();
        assert!(columns.iter().all(|row| *row == columns[0]), "{width}");
        assert_eq!(
            columns[0][0],
            Some(first_slot_column(&app, width)),
            "{width}"
        );
    }
}

#[test]
fn footer_separator_is_dim_and_sits_between_the_left_hints_and_slots() {
    for width in [92, 160, 240] {
        let app = app();
        let column = left_end(&app, width) + SEPARATOR_OFFSET;
        let mut terminal = Terminal::new(TestBackend::new(width, 20)).unwrap();
        terminal.draw(|frame| render(frame, &app)).unwrap();
        let buffer = terminal.backend().buffer();
        let cell = buffer.cell((column, 18)).unwrap();
        assert_eq!(cell.symbol(), SLOT_SEPARATOR, "{width}");
        assert_eq!(cell.fg, app.theme.palette.overlay1(), "{width}");
        assert!(!cell.modifier.contains(Modifier::BOLD), "{width}");
        for padding in [column - 1, column + 1] {
            assert_eq!(buffer.cell((padding, 18)).unwrap().symbol(), " ", "{width}");
        }
    }
}

#[test]
fn footer_slots_fit_without_overlap_at_the_boundary_widths() {
    let threshold = SLOT_REGION_MIN_TERMINAL_WIDTH;
    for read_only in [false, true] {
        for width in threshold..=threshold + 200 {
            let app = FOOTER_SELECTIONS[0].app(read_only);
            let footer = footer_text(&app, width, 20);
            let left = left_end(&app, width);
            let separator = column_of(&footer, SLOT_SEPARATOR).unwrap();
            let scroll = column_of(&footer, SCROLL_SLOT).unwrap();
            assert!(left <= width - SLOT_REGION_WIDTH, "{width}");
            assert_eq!(separator, left + SEPARATOR_OFFSET, "{width}");
            assert!(
                scroll + (SCROLL_SLOT.len() as u16) < width,
                "{width}: {footer:?}"
            );
            assert_eq!(footer.chars().count(), usize::from(width), "{width}");
            assert!(footer.contains(LEFT_FLOOR_HINTS[0]), "{width}");
        }
        let narrow = footer_text(&FOOTER_SELECTIONS[0].app(read_only), threshold - 1, 20);
        assert!(!narrow.contains(SLOT_SEPARATOR), "{narrow:?}");
        for slot in SLOTS {
            assert!(!narrow.contains(slot), "{narrow:?}");
        }
    }
    let at_threshold = footer_text(&app(), threshold, 20);
    assert!(
        at_threshold.ends_with(&format!("{SCROLL_SLOT} ")),
        "{at_threshold:?}"
    );
}

#[test]
fn read_only_footer_moves_the_slots_with_its_shorter_left_side() {
    for width in [100, 160, 240] {
        let writable = FOOTER_SELECTIONS[0].app(false);
        let read_only = FOOTER_SELECTIONS[0].app(true);
        let writable_start = first_slot_column(&writable, width);
        let read_only_start = first_slot_column(&read_only, width);
        assert!(read_only_start <= writable_start, "{width}");
        if width == 240 {
            assert!(read_only_start < writable_start);
        }
        for (app, start) in [(&writable, writable_start), (&read_only, read_only_start)] {
            let footer = footer_text(app, width, 20);
            assert_eq!(column_of(&footer, DETAILS_SLOT), Some(start), "{width}");
        }
    }
}

#[test]
fn every_filter_shows_in_the_title_and_leaves_the_footer_hints_alone() {
    for (filter, title) in FILTER_TITLES {
        let mut overview = overview_app();
        apply_filter(&mut overview, filter);
        let footer = footer_text(&overview, 150, 30);
        for hint in ["?:help", "::command", "Space:mark", "p:pause", "u:upgrade"] {
            assert!(footer.contains(hint), "{filter}: {hint} in {footer:?}");
        }
        assert!(footer.contains(DETAILS_SLOT), "{filter}: {footer:?}");
        assert!(
            title_row(&overview, 150).contains(title),
            "{filter}: {}",
            title_row(&overview, 150)
        );

        let mut trace = app();
        apply_filter(&mut trace, filter);
        let footer = footer_text(&trace, 150, 30);
        for hint in ["?:help", "::command", "/:filter", "d:describe"] {
            assert!(footer.contains(hint), "{filter}: {hint} in {footer:?}");
        }
        if filter != "upgradable" {
            assert!(title_row(&trace, 150).contains(title), "{filter}");
        }
    }
}

#[test]
fn combined_filters_all_show_in_a_wide_title_and_the_footer_is_unchanged() {
    let mut app = overview_app();
    let baseline = footer_text(&app, 150, 30);
    for (filter, _) in FILTER_TITLES {
        apply_filter(&mut app, filter);
    }
    assert_eq!(footer_text(&app, 150, 30), baseline);
    let title = title_row(&app, 200);
    for (_, part) in FILTER_TITLES {
        assert!(title.contains(part), "{part}: {title}");
    }
    assert!(!title.contains('…'), "{title}");
}

#[test]
fn the_upgrade_view_keeps_its_footer_with_the_upgradable_filter_active() {
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    with_full_revisions(&mut app);
    let baseline = footer_text(&app, 150, 30);
    key(&mut app, KeyCode::Char('v'));
    assert!(app.upgradable_only);
    assert_eq!(footer_text(&app, 150, 30), baseline);
    for hint in ["Space:mark", "u:review", "?:help", "::command"] {
        assert!(baseline.contains(hint), "{hint}: {baseline:?}");
    }
    let title = title_row(&app, 150);
    assert!(
        title.contains("Upgradable") && title.contains("available"),
        "{title}"
    );
}

#[test]
fn footer_slots_are_dropped_below_the_width_threshold() {
    for width in FOOTER_WIDTHS
        .into_iter()
        .filter(|width| *width < SLOT_REGION_MIN_TERMINAL_WIDTH)
    {
        let groups = main_footer_groups(false);
        for selection in &FOOTER_SELECTIONS {
            let name = selection.name;
            let footer = footer_text(&selection.app(false), width, 20);
            for slot in SLOTS {
                assert!(!footer.contains(slot), "{name} {width}: {footer:?}");
            }
            assert_eq!(
                footer.trim_end(),
                fit_hints(&groups, usize::from(width)),
                "{name} {width}"
            );
        }
    }
}

#[test]
fn slot_region_width_follows_the_terminal_width_and_the_left_floor() {
    let slot_widths: usize = SLOTS.iter().map(|slot| slot.width()).sum();
    assert_eq!(usize::from(SLOT_REGION_WIDTH), slot_widths + 2 * 2 + 5 + 1);
    let threshold = SLOT_REGION_MIN_TERMINAL_WIDTH;
    assert_eq!(slot_region_width(threshold - 1), None);
    assert_eq!(slot_region_width(threshold), Some(SLOT_REGION_WIDTH));
    assert_eq!(slot_region_width(u16::MAX), Some(SLOT_REGION_WIDTH));
    assert_eq!(slot_region_width(0), None);

    let groups = main_footer_groups(false);
    let left = usize::from(threshold - SLOT_REGION_WIDTH);
    let kept = hint_texts(&fit_hints(&groups, left));
    for floor in LEFT_FLOOR_HINTS {
        assert!(kept.iter().any(|text| text == floor), "{floor}: {kept:?}");
    }
    let tighter = hint_texts(&fit_hints(&groups, left - 1));
    assert!(
        LEFT_FLOOR_HINTS
            .iter()
            .any(|floor| !tighter.iter().any(|text| text == floor)),
        "{tighter:?}"
    );
}

#[test]
fn inspect_slot_is_active_only_for_composites_and_claims() {
    let plain = app();
    assert!(footer_text(&plain, 240, 16).contains("?:help"));
    assert!(!slot_active(&plain, 240, 16, 1));
    for root_spec in [
        r#"{"compositionRef":{"name":"comp"}}"#,
        r#"{"resourceRef":{"name":"xr"}}"#,
    ] {
        let app = footer_app(root_spec, true, None, false);
        let footer = footer_text(&app, 240, 16);
        assert!(footer.contains(INSPECT_SLOT), "{footer:?}");
        assert!(!footer.contains("i:composition") && !footer.contains("I:xrd"));
        assert!(slot_active(&app, 240, 16, 1));
    }
    let inspector = content_modal_footer(ContentKind::Inspector, false, WIDE);
    assert!(inspector.contains("i:composition  I:xrd"));
}

#[test]
fn read_only_footer_hides_write_hints() {
    let writable = footer_text(&app(), 240, 16);
    for hint in ["ctrl-d:delete", "e:edit", "p:pause", "f:reconcile"] {
        assert!(writable.contains(hint), "{hint}: {writable:?}");
    }
    let mut app = app();
    app.config.read_only = true;
    let read_only = footer_text(&app, 240, 16);
    for hint in ["ctrl-d:delete", "e:edit", "p:pause", "f:reconcile"] {
        assert!(!read_only.contains(hint), "{hint}: {read_only:?}");
    }
    for hint in ["d:describe", "y:YAML", "s:status", "E:events", "?:help"] {
        assert!(read_only.contains(hint), "{hint}: {read_only:?}");
    }
    for slot in SLOTS {
        assert!(read_only.contains(slot), "{slot}: {read_only:?}");
    }
}

#[test]
fn content_footers_fit_the_view_width() {
    let kinds = [
        (ContentKind::Yaml, false),
        (ContentKind::Yaml, true),
        (ContentKind::Describe, false),
        (ContentKind::Events, true),
        (ContentKind::Error, false),
        (ContentKind::Inspector, false),
        (ContentKind::Inspector, true),
        (ContentKind::SmallError, false),
    ];
    for (kind, wrapped) in kinds {
        let full = content_modal_footer(kind, wrapped, WIDE);
        let all = hint_texts(&full);
        for width in [20, 32, 60, 80, 100, 120] {
            let line = content_modal_footer(kind, wrapped, width);
            let kept = hint_texts(&line);
            assert!(kept.last().is_some_and(|text| text.starts_with("Esc")));
            assert!(kept.iter().all(|text| all.contains(text)));
            let positions: Vec<_> = kept
                .iter()
                .map(|text| all.iter().position(|full| full == text).unwrap())
                .collect();
            assert!(positions.is_sorted(), "{kind:?} {width}: {line:?}");
            if width >= 32 {
                assert!(line.width() <= width, "{kind:?} {width}: {line:?}");
            }
        }
    }
    let narrow = content_modal_footer(ContentKind::Yaml, false, 60);
    assert!(!narrow.contains("n:next match") && !narrow.contains("N:previous match"));
    for hint in ["Esc:close", "/:search", "j/k or ↑/↓:vertical"] {
        assert!(narrow.contains(hint), "{narrow:?}");
    }
    let inspector = content_modal_footer(ContentKind::Inspector, false, 50);
    assert!(inspector.contains("Tab:switch") && inspector.contains("Esc:close"));
    assert!(!inspector.contains("drag:copy"), "{inspector:?}");

    let mut app = app();
    app.modal = Some(Modal::text("Root/root", "a: b\n", ContentKind::Yaml));
    let footer = row_string(&app, 60, 24, 23);
    assert_eq!(
        footer.trim_end(),
        content_modal_footer(ContentKind::Yaml, false, 60)
    );
}

#[test]
fn upgrade_footer_fits_the_width_and_keeps_essentials() {
    let groups = upgrade_footer_groups();
    assert_eq!(
        fit_hints(&groups, WIDE),
        " Space:mark  a:mark upgradable  Enter:review  u:review  Left/Right:collapse/expand  ::command  /:filter  v:upgradable  r:refresh  ?:help  Esc:back"
    );
    let mut previous = usize::MAX;
    for width in (20..=WIDE).rev() {
        let line = fit_hints(&groups, width);
        let kept = hint_texts(&line);
        assert!(
            kept.iter().any(|text| text == "?:help") && kept.iter().any(|text| text == "Esc:back")
        );
        assert!(kept.len() <= previous);
        previous = kept.len();
        if width >= 32 {
            assert!(line.width() <= width, "{width}: {line:?}");
        }
    }
    let narrow = fit_hints(&groups, 50);
    assert!(narrow.contains("Space:mark") && narrow.contains("Enter:review"));
    assert!(!narrow.contains("r:refresh") && !narrow.contains("Left/Right"));

    let mut app = app();
    app.upgrade_view = true;
    let footer = footer_text(&app, 60, 20);
    assert!(
        footer.contains("Esc:back") && footer.contains("?:help"),
        "{footer:?}"
    );
}

#[test]
fn the_upgrade_footer_offers_u_and_v_and_drops_v_first() {
    let groups = upgrade_footer_groups();
    let full = fit_hints(&groups, 400);
    assert!(full.contains("u:review") && full.contains("v:upgradable"));
    let tight = fit_hints(&groups, full.width() - 1);
    assert!(!tight.contains("v:upgradable") && tight.contains("u:review"));
}

#[test]
fn hint_line_styles_keys_bold_in_key_color() {
    let app = app_with_theme("catppuccin-mocha", crate::config::ColorMode::Always);
    let line = hint_line(" ::command  j/k or ↑/↓:scroll", &app.theme);
    let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
    assert_eq!(text, " ::command  j/k or ↑/↓:scroll");
    let keys: Vec<_> = line
        .spans
        .iter()
        .filter(|s| s.style.add_modifier.contains(Modifier::BOLD))
        .map(|s| s.content.as_ref())
        .collect();
    assert_eq!(keys, [":", "j/k or ↑/↓"]);
    assert!(
        line.spans
            .iter()
            .filter(|s| s.style.add_modifier.contains(Modifier::BOLD))
            .all(|s| s.style.fg == Some(app.theme.palette.sky()))
    );
}

#[test]
fn overview_footer_drops_reconcile_after_the_display_hints_and_before_the_upgrade_hints() {
    let groups = overview_footer_groups(false);
    let full = fit_hints(&groups, 400);
    assert!(full.ends_with("p:pause  f:reconcile"));
    assert!(!fit_hints(&overview_footer_groups(true), 400).contains("f:reconcile"));
    let footer = |width| fit_hints(&groups, width);
    for width in (30..=200).rev() {
        let line = footer(width);
        if line.contains("a:mark upgradable") {
            assert!(
                line.contains("f:reconcile") || !line.contains("s:status"),
                "{width}: {line}"
            );
        }
        if line.contains("f:reconcile") {
            assert!(
                line.contains("a:mark upgradable") && line.contains("Space:mark"),
                "{width}: {line}"
            );
        }
    }
    assert_eq!(
        footer(150),
        " Space:mark  ::command  /:filter  ?:help  d:describe  y:YAML  s:status  E:events  a:mark upgradable  u:upgrade  p:pause  f:reconcile"
    );
    assert_eq!(
        footer(120),
        " Space:mark  ::command  /:filter  ?:help  d:describe  y:YAML  a:mark upgradable  u:upgrade  p:pause  f:reconcile"
    );
    assert_eq!(
        footer(100),
        " Space:mark  ::command  /:filter  ?:help  d:describe  y:YAML  a:mark upgradable  u:upgrade  p:pause"
    );
}

#[test]
fn overview_footer_offers_upgradable_and_drops_it_first() {
    let full = fit_hints(&overview_footer_groups(false), 400);
    assert!(full.contains("v:upgradable"));
    let without = full.replace("  v:upgradable", "");
    let tight = fit_hints(&overview_footer_groups(false), without.width());
    assert!(!tight.contains("v:upgradable"));
    assert_eq!(tight, without);
    assert!(fit_hints(&overview_footer_groups(true), 400).contains("v:upgradable"));
}

fn overview_footer(app: &App, width: u16) -> String {
    footer_text(app, width, 30)
}

#[test]
fn overview_footer_left_hints_follow_the_decided_groups_and_ignore_the_selection() {
    let full = fit_hints(&overview_footer_groups(false), 400);
    assert_eq!(
        full,
        " Left/Right:collapse/expand  Space:mark  ::command  /:filter  v:upgradable  t:trace  ?:help  d:describe  y:YAML  s:status  E:events  a:mark upgradable  u:upgrade  p:pause  f:reconcile"
    );
    let read_only = fit_hints(&overview_footer_groups(true), 400);
    assert_eq!(
        read_only,
        " Left/Right:collapse/expand  Space:mark  ::command  /:filter  v:upgradable  t:trace  ?:help  d:describe  y:YAML  s:status  E:events"
    );
    for dropped in [" :upgrade", "ctrl-d", "e:edit"] {
        assert!(!full.contains(dropped), "{dropped}");
    }
    let mut app = overview_app();
    app.set_selection(0);
    let on_header = overview_footer(&app, 240);
    select_named(&mut app, "old");
    let on_resource = overview_footer(&app, 240);
    let left = |footer: &str| footer.split(SLOT_SEPARATOR).next().unwrap().to_owned();
    assert_eq!(left(&on_header), left(&on_resource));
    assert!(left(&on_header).contains("a:mark upgradable"));
}

#[test]
fn overview_footer_slots_read_enter_details_and_dim_without_details() {
    let mut app = managed_overview_app();
    key(&mut app, KeyCode::Char(']'));
    key(&mut app, KeyCode::Char(']'));
    let width = 150;
    let footer_row = 28;
    let dim_of = |app: &App, text: &str| {
        let mut terminal = Terminal::new(TestBackend::new(width, 30)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        let buffer = terminal.backend().buffer();
        let row: String = (0..width)
            .map(|column| buffer.cell((column, footer_row)).unwrap().symbol())
            .collect();
        let column = row.find(text).unwrap_or_else(|| panic!("{text}: {row}")) as u16;
        buffer.cell((column, footer_row)).unwrap().fg
    };
    app.set_selection(0);
    let footer = overview_footer(&app, width);
    assert!(
        footer.contains(DETAILS_SLOT) && !footer.contains("Enter:trace"),
        "{footer}"
    );
    assert!(overview_footer(&app, 240).contains("t:trace"));
    let header_fg = dim_of(&app, "Enter");
    select_named(&mut app, "top");
    let healthy_fg = dim_of(&app, "Enter");
    select_named(&mut app, "role-deep");
    let failing_fg = dim_of(&app, "Enter");
    assert_eq!(header_fg, app.theme.subtle().fg.unwrap());
    assert_eq!(healthy_fg, header_fg);
    assert_eq!(
        failing_fg,
        app.theme.fg(app.theme.palette.sky()).fg.unwrap()
    );
    assert!(footer.contains(INSPECT_SLOT) && footer.contains(SCROLL_SLOT));
}

#[test]
fn overview_footer_drops_the_trace_hint_after_the_upgradable_hint() {
    let full = fit_hints(&overview_footer_groups(false), 400);
    assert!(full.contains("v:upgradable  t:trace"));
    let without_v = full.replace("  v:upgradable", "");
    let tight = fit_hints(&overview_footer_groups(false), without_v.width());
    assert!(!tight.contains("v:upgradable") && tight.contains("t:trace"));
}

#[test]
fn trace_footer_still_reads_enter_details() {
    let footer = footer_text(&app(), 150, 30);
    assert!(
        footer.contains(DETAILS_SLOT) && !footer.contains("t:trace"),
        "{footer}"
    );
}
