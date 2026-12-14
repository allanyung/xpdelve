use super::footer::*;
use super::render::*;
use super::selection::*;
use super::*;
use crate::model::{Health, Snapshot};
use clap::Parser;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::Color;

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
        Some(terminal_colorsaurus::ThemeMode::Dark),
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

fn with_full_revisions(app: &mut App) {
    app.revisions = app_for_upgrades().revisions;
}

fn manual_ref(revision: &str) -> String {
    format!(
        r#"{{"compositionRef":{{"name":"db"}},"compositionUpdatePolicy":"Manual","compositionRevisionRef":{{"name":"{revision}"}}}}"#
    )
}

fn assert_header_matches_layout(plan: &TablePlan) {
    let layout = plan.horizontal_layout(0);
    assert_eq!(
        plan.header().width() + 1,
        layout.pinned_width + layout.content_width + layout.right_pinned_width
    );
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
fn unicode_tree_uses_disconnected_xpdig_indentation() {
    let mut app = app();
    let snapshot = app.snapshot.as_ref().unwrap();
    let child = &snapshot.nodes[1];
    let cell = object_cell_with_state(snapshot, child, false);
    assert!(cell.starts_with("╰─── Child/child"));

    let root = &snapshot.nodes[0];
    let cell = object_cell_with_state(snapshot, root, false);
    assert!(cell.starts_with("▾ Root/root"));

    app.collapse_or_parent();
    let rendered = rendered_tree(&app, Rect::new(0, 0, 100, 16)).unwrap();
    assert!(rendered.lines[1].starts_with("▸ Root/root"));
    assert_eq!(
        cell.split_once("Root/root").unwrap().0.width(),
        rendered.lines[1].split_once("Root/root").unwrap().0.width(),
        "collapse state must not move the resource name"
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
fn input_stays_in_filter_mode_until_submitted() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    press(&mut app, KeyCode::Char('/'), area);
    press(&mut app, KeyCode::Char('c'), area);
    press(&mut app, KeyCode::Enter, area);
    assert_eq!(app.filter, "c");
    assert_eq!(app.mode, InputMode::Normal);
}

#[test]
fn command_palette_lists_unique_snapshot_kinds() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);

    press(&mut app, KeyCode::Char(':'), area);

    assert_eq!(app.mode, InputMode::Command);
    assert_eq!(
        app.palette_entries()
            .into_iter()
            .map(|entry| entry.label)
            .collect::<Vec<_>>(),
        ["Child", "Root"]
    );
}

#[test]
fn command_palette_qualifies_duplicate_kinds_by_group() {
    let mut app = app();
    app.apply_snapshot(
            Snapshot::parse(
                br#"{
                    "object":{"apiVersion":"example.io/v1","kind":"Root","metadata":{"name":"root"}},
                    "children":[
                        {"object":{"apiVersion":"alpha.example.io/v1","kind":"Widget","metadata":{"name":"alpha"}}},
                        {"object":{"apiVersion":"beta.example.io/v1","kind":"Widget","metadata":{"name":"beta"}}}
                    ]
                }"#,
            )
            .unwrap(),
        );

    let entries = app.palette_entries();
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.label.as_str())
            .collect::<Vec<_>>(),
        ["Root", "Widget.alpha.example.io", "Widget.beta.example.io"]
    );

    app.execute_palette_action(entries[2].action.clone());
    assert_eq!(
        app.kind_filter,
        Some(resource_kind("beta.example.io", "Widget"))
    );
    assert_eq!(*app.visible_shared(), vec![2]);
    assert_eq!(app.selected_node().unwrap().identity.name, "beta");
}

#[test]
fn typing_narrows_the_command_palette_and_enter_filters_by_kind() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    type_keys(&mut app, ":ch", area);

    assert_eq!(app.palette_entries().len(), 1);
    press(&mut app, KeyCode::Enter, area);

    assert_eq!(app.mode, InputMode::Normal);
    assert_eq!(app.kind_filter, Some(resource_kind("", "Child")));
    assert_eq!(*app.visible_shared(), vec![1]);
    assert_eq!(app.selected_node().unwrap().identity.kind, "Child");
}

#[test]
fn kind_filtered_rows_are_rendered_without_tree_prefixes() {
    let mut app = app();
    app.kind_filter = Some(resource_kind("", "Child"));

    let rendered = rendered_tree(&app, Rect::new(0, 0, 100, 16)).unwrap();

    assert!(rendered.lines[1].starts_with("  Child/child"));
    assert!(!rendered.lines[1].contains("╰─"));
}

#[test]
fn command_palette_navigation_executes_the_highlighted_action() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    press(&mut app, KeyCode::Char(':'), area);
    press(&mut app, KeyCode::Down, area);
    press(&mut app, KeyCode::Enter, area);

    assert_eq!(app.kind_filter, Some(resource_kind("", "Root")));
    assert_eq!(*app.visible_shared(), vec![0]);
}

#[test]
fn clear_palette_command_removes_the_kind_filter() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    app.kind_filter = Some(resource_kind("", "Child"));
    type_keys(&mut app, ":clear", area);

    let entries = app.palette_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, PaletteAction::ClearKindFilter);
    press(&mut app, KeyCode::Enter, area);

    assert!(app.kind_filter.is_none());
    assert_eq!(*app.visible_shared(), vec![0, 1]);
}

#[test]
fn skin_palette_command_opens_the_skin_picker() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 24);
    type_keys(&mut app, ":skin", area);

    let entries = app.palette_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, PaletteAction::OpenSkinPicker);
    press(&mut app, KeyCode::Enter, area);

    assert!(matches!(
        app.modal,
        Some(Modal::SkinPicker { selected: 0, .. })
    ));
    let rendered = render_to_string(&app, 80, 24);
    assert!(rendered.contains("Skins"));
    assert!(rendered.contains("catppuccin-mocha"));
    assert!(rendered.contains("nord"));
}

fn app_with_reloadable_config() -> (tempfile::TempDir, App) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("config.toml");
    std::fs::write(
        &path,
        r#"
read_only = true
[trace]
program = "custom-trace"
interval_seconds = 12
timeout_seconds = 30
retry_backoff_max_seconds = 2
[ui]
color = "never"
ascii = true
short = true
[skin]
name = "nord"
[[extra_columns.Root]]
name = "NAME"
path = "/metadata/name"
"#,
    )
    .unwrap();
    let mut app = app();
    app.config_path = path;
    app.set_selection(1);
    app.collapsed
        .insert(app.selection.identity.clone().unwrap());
    app.excluded_kinds.insert(resource_kind("", "Unused"));
    app.find = "child".into();
    app.paused = true;
    app.retry_delay = Duration::from_secs(16);
    (directory, app)
}

#[test]
fn reload_palette_command_applies_configuration() {
    let (_directory, mut app) = app_with_reloadable_config();
    let area = Rect::new(0, 0, 100, 24);
    type_keys(&mut app, ":reload", area);

    let entries = app.palette_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, PaletteAction::ReloadConfig);
    press(&mut app, KeyCode::Enter, area);

    assert_eq!(app.mode, InputMode::Normal);
    assert!(app.input.is_empty());
    assert_eq!(app.status, "Configuration reloaded");
    assert!(app.config.read_only);
    assert!(app.config.ui.ascii);
    assert!(app.config.ui.short);
    assert_eq!(app.theme.resolved_name, "nord");
    assert!(!app.theme.colors_enabled);
    assert_eq!(app.config.extra_columns["Root"][0].name, "NAME");
    assert_eq!(app.config.trace.program, "custom-trace");
    assert_eq!(app.config.interval(), Duration::from_secs(12));
    assert_eq!(app.config.timeout(), Some(Duration::from_secs(30)));
    assert_eq!(app.retry_delay, Duration::from_secs(2));
}

#[test]
fn reload_palette_command_preserves_session_state() {
    let (_directory, mut app) = app_with_reloadable_config();
    let selected = app.selection.identity.clone();
    let snapshot = app.snapshot.clone().unwrap();
    let area = Rect::new(0, 0, 100, 24);
    type_keys(&mut app, ":reload", area);
    press(&mut app, KeyCode::Enter, area);
    assert_eq!(app.status, "Configuration reloaded");

    assert_eq!(app.selection.identity, selected);
    assert_eq!(app.selection.visible_index, 1);
    assert!(Arc::ptr_eq(app.snapshot.as_ref().unwrap(), &snapshot));
    assert!(app.collapsed.contains(selected.as_ref().unwrap()));
    assert!(app.excluded_kinds.contains(&resource_kind("", "Unused")));
    assert_eq!(app.find, "child");
    assert!(app.paused);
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
        "--watch-interval",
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

#[tokio::test]
async fn configuration_reload_updates_the_refresh_timer_only_when_interval_changes() {
    let mut refresh = time::interval(Duration::from_secs(5));
    super::runtime::update_refresh_interval(&mut refresh, Duration::from_secs(12));
    assert_eq!(refresh.period(), Duration::from_secs(12));
    assert_eq!(
        refresh.missed_tick_behavior(),
        time::MissedTickBehavior::Skip
    );
    // An unchanged interval must not postpone the existing refresh deadline.
    refresh.reset_at(time::Instant::now());
    super::runtime::update_refresh_interval(&mut refresh, Duration::from_secs(12));
    assert!(
        time::timeout(Duration::from_millis(100), refresh.tick())
            .await
            .is_ok()
    );
}

#[test]
fn health_palette_command_filters_unhealthy_resources_with_ancestors() {
    let mut app = app();
    let trace = serde_json::json!({
        "object": {
            "apiVersion": "v1", "kind": "Root", "metadata": {"name": "root"},
            "status": {"conditions": [{"type": "Ready", "status": "True"}]}
        },
        "children": [
            {"object": {
                "apiVersion": "v1", "kind": "Broken", "metadata": {"name": "broken"},
                "status": {"conditions": [{"type": "Ready", "status": "False"}]}
            }},
            {"object": {
                "apiVersion": "v1", "kind": "Healthy", "metadata": {"name": "healthy"},
                "status": {"conditions": [{"type": "Ready", "status": "True"}]}
            }}
        ]
    });
    app.apply_snapshot(Snapshot::parse(trace.to_string().as_bytes()).unwrap());
    let area = Rect::new(0, 0, 100, 24);
    type_keys(&mut app, ":health", area);

    let entries = app.palette_entries();
    assert_eq!(entries[0].action, PaletteAction::OpenHealthPicker);
    press(&mut app, KeyCode::Enter, area);
    assert!(matches!(
        app.modal,
        Some(Modal::HealthPicker { selected: 0 })
    ));

    press(&mut app, KeyCode::Down, area);
    press(&mut app, KeyCode::Enter, area);

    assert_eq!(app.health_filter, HealthFilter::Unhealthy);
    assert_eq!(*app.visible_shared(), vec![0, 1]);
    assert_eq!(app.selection.visible_index, 0);
    assert!(app.modal.is_none());

    press(&mut app, KeyCode::Esc, area);
    assert_eq!(app.health_filter, HealthFilter::All);
    assert_eq!(*app.visible_shared(), vec![0, 1, 2]);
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

#[test]
fn exclude_palette_command_opens_the_picker_with_usage_first() {
    let mut app = app_with_usage_snapshot();
    let area = Rect::new(0, 0, 100, 24);
    type_keys(&mut app, ":exclude", area);

    let entries = app.palette_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, PaletteAction::OpenExcludePicker);
    press(&mut app, KeyCode::Enter, area);

    let Some(Modal::ExcludePicker { kinds, .. }) = &app.modal else {
        panic!("expected exclusion picker");
    };
    assert_eq!(kinds[0].to_string(), "Usage.protection.crossplane.io");

    let backend = TestBackend::new(100, 24);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    assert!(
        terminal
            .backend()
            .to_string()
            .contains("[ ] Usage.protection.crossplane.io")
    );
}

#[test]
fn exclude_picker_applies_hidden_kinds_to_the_tree_and_later_snapshots() {
    let mut app = app_with_usage_snapshot();
    let area = Rect::new(0, 0, 100, 24);
    app.open_exclude_picker();
    let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();

    press(&mut app, KeyCode::Char(' '), area);
    terminal.draw(|frame| render(frame, &app)).unwrap();
    assert!(
        terminal
            .backend()
            .to_string()
            .contains("[x] Usage.protection.crossplane.io")
    );
    press(&mut app, KeyCode::Enter, area);

    assert!(app.modal.is_none());
    assert!(app.excluded_kinds.contains(&ResourceKind {
        group: "protection.crossplane.io".into(),
        kind: "Usage".into(),
    }));
    assert_eq!(
        app.visible_shared()
            .iter()
            .map(|&index| app.snapshot.as_ref().unwrap().nodes[index]
                .identity
                .kind
                .as_str())
            .collect::<Vec<_>>(),
        ["Root", "Deployment"]
    );

    app.apply_snapshot(
            Snapshot::parse(
                br#"{"object":{"apiVersion":"example.io/v1","kind":"Root","metadata":{"name":"root"}},"children":[{"object":{"apiVersion":"protection.crossplane.io/v1beta1","kind":"Usage","metadata":{"name":"new-usage"}}},{"object":{"apiVersion":"v1","kind":"Service","metadata":{"name":"new-kind"}}}]}"#,
            )
            .unwrap(),
        );
    assert_eq!(*app.visible_shared(), vec![0, 2]);
    press(&mut app, KeyCode::Esc, area);
    assert_eq!(app.excluded_kinds.len(), 1);

    app.apply_snapshot(
            Snapshot::parse(
                br#"{"object":{"apiVersion":"example.io/v1","kind":"Root","metadata":{"name":"root"}}}"#,
            )
            .unwrap(),
        );
    assert_eq!(
        app.exclusion_kinds()[0].to_string(),
        "Usage.protection.crossplane.io"
    );
}

#[test]
fn exclude_picker_can_cancel_show_all_hide_all_and_show_only() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 24);

    app.open_exclude_picker();
    press(&mut app, KeyCode::Char(' '), area);
    press(&mut app, KeyCode::Char('q'), area);
    assert!(app.excluded_kinds.is_empty());

    app.open_exclude_picker();
    press(&mut app, KeyCode::Char('x'), area);
    press(&mut app, KeyCode::Enter, area);
    assert!(app.visible_shared().is_empty());

    app.open_exclude_picker();
    press(&mut app, KeyCode::Char('a'), area);
    press(&mut app, KeyCode::Enter, area);
    assert_eq!(*app.visible_shared(), vec![0, 1]);

    app.open_exclude_picker();
    press(&mut app, KeyCode::Down, area);
    press(&mut app, KeyCode::Char('o'), area);
    press(&mut app, KeyCode::Enter, area);
    assert_eq!(*app.visible_shared(), vec![0]);
}

#[test]
fn quit_palette_command_exits_the_application() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    type_keys(&mut app, ":quit", area);

    let entries = app.palette_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, PaletteAction::Quit);
    press(&mut app, KeyCode::Enter, area);

    assert!(app.quit);
    assert_eq!(app.mode, InputMode::Normal);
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

fn assert_paused_row_styles(app: &mut App) {
    let area = Rect::new(0, 0, 100, 12);
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    terminal
        .draw(|frame| render_tree(frame, area, app))
        .unwrap();
    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("Paused"));
    assert!(!rendered.contains("(paused)"));
    assert!(!rendered.contains("Error"));
    let buffer = terminal.backend().buffer();
    // The first resource is selected; the paused child is the next row.
    let child_row = 3;
    let expected = if app.theme.colors_enabled {
        app.theme.palette.peach()
    } else {
        Color::Reset
    };
    let label = (1..area.width)
        .find(|x| buffer.cell((*x, child_row)).unwrap().symbol() == "C")
        .unwrap();
    assert_eq!(buffer.cell((label, child_row)).unwrap().fg, expected);
    // The tree connector keeps the subtle style instead of the row colour.
    let guide = buffer.cell((1, child_row)).unwrap();
    assert_eq!(guide.fg, app.theme.subtle().fg.unwrap_or(Color::Reset));
    let status_column = rendered_tree(app, area).unwrap().lines[0]
        .find("STATUS")
        .unwrap();
    // Find the status cell by display width rather than UTF-8 byte offset.
    let status_column = rendered_tree(app, area).unwrap().lines[0][..status_column].width();
    assert_eq!(
        buffer
            .cell((1 + status_column as u16, child_row))
            .unwrap()
            .fg,
        expected
    );

    app.selection.visible_index = 1;
    terminal
        .draw(|frame| render_tree(frame, area, app))
        .unwrap();
    let selected = terminal.backend().buffer().cell((1, child_row)).unwrap();
    if app.theme.colors_enabled {
        assert_eq!(selected.fg, app.theme.palette.base());
        assert_eq!(selected.bg, app.theme.palette.lavender());
    } else {
        assert!(selected.modifier.contains(Modifier::REVERSED));
    }
}

#[test]
fn paused_resources_show_paused_status_and_theme_orange_without_name_suffix() {
    for name in crate::theme::BUILTIN_NAMES {
        for color in [
            crate::config::ColorMode::Always,
            crate::config::ColorMode::Never,
        ] {
            let mut app = app_with_theme(name, color);
            app.apply_snapshot(
                Snapshot::parse(
                    br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}},"children":[{"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"child","annotations":{"crossplane.io/paused":"true"}},"status":{"conditions":[{"type":"Synced","status":"False","reason":"ReconcilePaused"}]}},"error":{"message":"reconciliation paused"}}]}"#,
                )
                .unwrap(),
            );
            let snapshot = app.snapshot.as_ref().unwrap();
            let child = &snapshot.nodes[1];
            assert!(child.paused);
            assert_eq!(child.health, crate::model::Health::Unhealthy);
            assert_eq!(child.status, "Error");
            assert!(object_cell(snapshot, child, false).ends_with("Child/child"));

            assert_paused_row_styles(&mut app);
        }
    }
}

#[test]
fn resuming_rows_render_the_label_in_the_unknown_colour() {
    let mut app = app_with_theme("catppuccin-mocha", crate::config::ColorMode::Always);
    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}},"children":[{"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"child"},"status":{"conditions":[{"type":"Ready","status":"True"},{"type":"Synced","status":"False","reason":"ReconcilePaused"}]}}}]}"#,
        )
        .unwrap(),
    );
    let child = app.snapshot.as_ref().unwrap().nodes[1].clone();
    assert_eq!(child.status, "Resuming");
    assert_eq!(child.health, crate::model::Health::Unknown);

    let area = Rect::new(0, 0, 100, 12);
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    terminal
        .draw(|frame| render_tree(frame, area, &app))
        .unwrap();
    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("Resuming"));
    assert!(!rendered.contains("Error"));
    let buffer = terminal.backend().buffer();
    let child_row = 3;
    let label = (1..area.width)
        .find(|x| buffer.cell((*x, child_row)).unwrap().symbol() == "C")
        .unwrap();
    let fg = buffer.cell((label, child_row)).unwrap().fg;
    assert_eq!(
        fg,
        app.theme
            .health(crate::model::Health::Unknown)
            .fg
            .unwrap_or(Color::Reset)
    );
    assert_ne!(fg, app.theme.palette.red());
}

#[test]
fn palette_command_uses_sofka_command_styling() {
    let mut app = app();
    app.open_palette();
    app.input = "c".into();
    let entries = app.palette_entries();
    let clear_index = entries
        .iter()
        .position(|entry| entry.action == PaletteAction::ClearKindFilter)
        .unwrap();
    assert!(entries.len() > 1);
    app.palette_selected = (clear_index + 1) % entries.len();
    let backend = TestBackend::new(80, 16);
    let mut terminal = Terminal::new(backend).unwrap();

    terminal.draw(|frame| render(frame, &app)).unwrap();

    let popup = palette_area(Rect::new(0, 0, 80, 16), entries.len());
    let row = popup.y + 1 + u16::try_from(clear_index).unwrap();
    let command_column = popup.x + 3;
    let tag_column = command_column + 8;
    let buffer = terminal.backend().buffer();
    assert_eq!(buffer.cell((command_column, row)).unwrap().symbol(), ":");
    assert_eq!(
        buffer.cell((command_column, row)).unwrap().fg,
        app.theme.palette.peach()
    );
    assert_eq!(buffer.cell((tag_column, row)).unwrap().symbol(), "c");
    assert_eq!(
        buffer.cell((tag_column, row)).unwrap().fg,
        app.theme.palette.overlay1()
    );

    app.palette_selected = clear_index;
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let buffer = terminal.backend().buffer();
    assert_eq!(
        buffer.cell((command_column, row)).unwrap().fg,
        app.theme.palette.base()
    );
    assert_eq!(
        buffer.cell((tag_column, row)).unwrap().fg,
        app.theme.palette.base()
    );
    assert_eq!(
        buffer.cell((command_column, row)).unwrap().bg,
        app.theme.palette.lavender()
    );
}

#[test]
fn escape_cancels_the_palette_then_clears_an_active_kind_filter() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    app.kind_filter = Some(resource_kind("", "Child"));
    press(&mut app, KeyCode::Char(':'), area);
    press(&mut app, KeyCode::Char('r'), area);
    press(&mut app, KeyCode::Esc, area);

    assert_eq!(app.mode, InputMode::Normal);
    assert_eq!(app.kind_filter, Some(resource_kind("", "Child")));

    press(&mut app, KeyCode::Esc, area);
    assert!(app.kind_filter.is_none());
    assert_eq!(app.visible_shared().len(), 2);
}

#[test]
fn command_palette_renders_over_the_resource_view() {
    let mut app = app();
    app.open_palette();
    let backend = TestBackend::new(80, 16);
    let mut terminal = Terminal::new(backend).unwrap();

    terminal.draw(|frame| render(frame, &app)).unwrap();

    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("commands & resources"));
    assert!(rendered.contains("Child"));
    assert!(rendered.contains("Root"));
    assert!(rendered.contains(":"));

    let popup = palette_area(Rect::new(0, 0, 80, 16), 2);
    let lower_border = resource_tree_area(Rect::new(0, 0, 80, 16))
        .unwrap()
        .bottom()
        .saturating_sub(1);
    assert_eq!(popup.x, 1);
    assert!(usize::from(popup.width.saturating_sub(2)) >= PALETTE_TITLE.width());
    assert_eq!(
        lower_border.saturating_sub(popup.bottom().saturating_sub(1)),
        1
    );
    let selected_row = popup.y + 1;
    let buffer = terminal.backend().buffer();
    assert_eq!(
        buffer.cell((popup.x + 3, selected_row)).unwrap().symbol(),
        "C"
    );
    assert_eq!(
        buffer.cell((popup.x + 3, selected_row)).unwrap().bg,
        app.theme.palette.lavender()
    );
    assert_eq!(
        buffer.cell((popup.right() - 2, selected_row)).unwrap().bg,
        app.theme.palette.lavender()
    );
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
fn successful_snapshot_recovers_from_resource_not_found() {
    let mut app = app();
    app.apply_resource_not_found();
    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}}}"#,
        )
        .unwrap(),
    );
    assert!(!app.resource_missing);
    assert!(app.snapshot.is_some());
}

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
    assert!(rendered.contains("r:retry  q:quit"));
    assert!(!rendered.contains("Root/root"));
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
fn missing_state_can_show_a_distinct_manual_retry_failure() {
    let mut app = app();
    app.apply_resource_not_found();
    app.status = "trace command timed out".into();
    let rendered = render_to_string(&app, 100, 20);
    assert!(rendered.contains("trace command timed out"));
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
fn placeholder_dashes_are_dimmed_but_other_text_is_not() {
    let mut app = app();
    app.show_management_policies = true;
    let trace = serde_json::json!({"object": {
        "apiVersion": "example.io/v1", "kind": "Root", "metadata": {"name": "root"}
    }, "children": [{"object": {
        "apiVersion": "v1", "kind": "ConfigMap", "metadata": {"name": "a"},
        "spec": {"managementPolicies": ["*"]}
    }}]});
    app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&trace).unwrap()).unwrap());
    app.selection.visible_index = 1;
    let area = Rect::new(0, 0, 240, 16);
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    terminal
        .draw(|frame| render_tree(frame, area, &app))
        .unwrap();
    let buffer = terminal.backend().buffer();
    let pinned = rendered_tree(&app, area).unwrap().horizontal.pinned_width as u16 + 1;
    let find = |row: u16, symbol: &str| {
        (pinned..area.width).find(|x| buffer.cell((*x, row)).unwrap().symbol() == symbol)
    };
    let subtle = app.theme.subtle();
    let dash = buffer.cell((find(2, "-").unwrap(), 2)).unwrap();
    assert_eq!(dash.fg, subtle.fg.unwrap_or(dash.fg));
    assert!(subtle.fg.is_some() || dash.modifier.contains(Modifier::DIM));
    let star = buffer.cell((find(3, "*").unwrap(), 3)).unwrap();
    assert_ne!(star.fg, subtle.fg.unwrap_or(Color::Reset));
    assert!(!star.modifier.contains(Modifier::DIM));
}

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

fn type_keys(app: &mut App, text: &str, area: Rect) {
    for character in text.chars() {
        press(app, KeyCode::Char(character), area);
    }
}

#[test]
fn filter_applies_as_you_type_and_escape_restores_the_previous_filter() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    app.filter = "root".into();
    press(&mut app, KeyCode::Char('/'), area);
    for _ in 0..4 {
        press(&mut app, KeyCode::Backspace, area);
    }
    assert_eq!(app.filter, "");
    type_keys(&mut app, "child", area);
    assert_eq!(app.filter, "child");
    assert_eq!(app.mode, InputMode::Filter);
    let names = |app: &App| {
        let snapshot = app.snapshot.as_ref().unwrap();
        app.visible_shared()
            .iter()
            .map(|index| snapshot.nodes[*index].identity.name.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&app), ["root", "child"]);
    type_keys(&mut app, "x", area);
    assert!(names(&app).is_empty());

    press(&mut app, KeyCode::Esc, area);
    assert_eq!(app.mode, InputMode::Normal);
    assert_eq!(app.filter, "root");

    press(&mut app, KeyCode::Char('/'), area);
    type_keys(&mut app, "s", area);
    press(&mut app, KeyCode::Enter, area);
    assert_eq!(app.mode, InputMode::Normal);
    assert_eq!(app.filter, "roots");
}

#[test]
fn find_applies_as_you_type_and_escape_restores_the_previous_find() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);
    ctrl(&mut app, 'f', area);
    type_keys(&mut app, "chi", area);
    assert_eq!(app.find, "chi");
    press(&mut app, KeyCode::Esc, area);
    assert!(app.find.is_empty());
    assert_eq!(app.mode, InputMode::Normal);
}

#[test]
fn prompts_use_sofka_colors_and_a_block_cursor() {
    for (mode, expected) in [
        (InputMode::Filter, "teal"),
        (InputMode::Find, "teal"),
        (InputMode::Command, "mauve"),
    ] {
        let mut app = app();
        app.mode = mode;
        app.input = "abc".into();
        let mut terminal = Terminal::new(TestBackend::new(100, 20)).unwrap();
        terminal.draw(|frame| render(frame, &app)).unwrap();
        let buffer = terminal.backend().buffer();
        let row = 18;
        let color = if expected == "teal" {
            app.theme.palette.teal()
        } else {
            app.theme.palette.mauve()
        };
        let cursor = (0..100)
            .find(|x| buffer.cell((*x, row)).unwrap().symbol() == "█")
            .unwrap();
        assert_eq!(buffer.cell((cursor, row)).unwrap().fg, color);
        let text = buffer.cell((cursor - 1, row)).unwrap();
        assert_eq!(text.symbol(), "c");
        assert_eq!(text.fg, app.theme.palette.text());
        let sigil = (0..cursor)
            .find(|x| buffer.cell((*x, row)).unwrap().fg == color)
            .unwrap();
        assert!(
            buffer
                .cell((sigil, row))
                .unwrap()
                .modifier
                .contains(Modifier::BOLD)
        );
    }
}

#[test]
fn title_shows_the_filter_in_teal_next_to_the_yellow_count() {
    let mut app = app();
    app.filter = "child".into();
    let area = Rect::new(0, 0, 100, 16);
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    terminal
        .draw(|frame| render_tree(frame, area, &app))
        .unwrap();
    let buffer = terminal.backend().buffer();
    let find = |symbol: &str, after: u16| {
        (after..area.width)
            .find(|x| buffer.cell((*x, 0)).unwrap().symbol() == symbol)
            .unwrap()
    };
    let slash = find("/", find("]", 0));
    assert_eq!(
        buffer.cell((slash, 0)).unwrap().fg,
        app.theme.palette.teal()
    );
    assert!(
        !buffer
            .cell((slash, 0))
            .unwrap()
            .modifier
            .contains(Modifier::BOLD)
    );
    assert_eq!(
        buffer.cell((find("[", 0), 0)).unwrap().fg,
        app.theme.palette.yellow()
    );
}

#[test]
fn filter_matches_are_highlighted_in_rows_and_field_filters_only_mark_their_field() {
    let draw = |filter: &str| {
        let mut app = app();
        app.filter = filter.into();
        let area = Rect::new(0, 0, 100, 16);
        let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
        terminal
            .draw(|frame| render_tree(frame, area, &app))
            .unwrap();
        (app, terminal.backend().buffer().clone())
    };
    let cells = |buffer: &ratatui::buffer::Buffer, symbol: &str| {
        (0..100)
            .filter(|x| buffer.cell((*x, 3)).unwrap().symbol() == symbol)
            .collect::<Vec<_>>()
    };

    let (app, buffer) = draw("child");
    let yellow = app.theme.palette.yellow();
    for column in cells(&buffer, "C").into_iter().chain(cells(&buffer, "h")) {
        assert_eq!(buffer.cell((column, 3)).unwrap().fg, yellow);
    }
    assert!(!cells(&buffer, "C").is_empty());
    assert_ne!(buffer.cell((1, 2)).unwrap().fg, yellow);

    let (app, buffer) = draw("kind:chi");
    let uppercase = cells(&buffer, "C")[0];
    assert_eq!(
        buffer.cell((uppercase, 3)).unwrap().fg,
        app.theme.palette.yellow()
    );
    let lowercase = *cells(&buffer, "c").last().unwrap();
    assert_ne!(
        buffer.cell((lowercase, 3)).unwrap().fg,
        app.theme.palette.yellow()
    );
}

#[test]
fn modal_find_highlights_while_typing() {
    let mut state = TextModalState::new();
    state.query = "old".into();
    assert_eq!(state.highlight_query(), "old");
    state.search_input = Some(" new ".into());
    assert_eq!(state.highlight_query(), "new");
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
fn header_shows_app_and_version_at_right() {
    let app = app();
    let width = 100;
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    let backend = TestBackend::new(width, 16);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();

    let app_start = width - u16::try_from("xpdelve ".width() + version.width()).unwrap();
    let version_start = width - u16::try_from(version.width()).unwrap();
    let buffer = terminal.backend().buffer();
    assert_eq!(buffer.cell((app_start, 0)).unwrap().symbol(), "x");
    assert_eq!(
        buffer.cell((app_start, 0)).unwrap().fg,
        app.theme.palette.teal()
    );
    assert_eq!(buffer.cell((version_start, 0)).unwrap().symbol(), "v");
    assert_eq!(
        buffer.cell((version_start, 0)).unwrap().fg,
        app.theme.palette.overlay1()
    );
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
fn inspection_content_views_use_the_full_terminal() {
    let area = Rect::new(0, 0, 100, 40);
    assert_eq!(content_modal_area(area, ContentKind::Yaml), area);
    assert_eq!(content_modal_area(area, ContentKind::Describe), area);
    assert_eq!(content_modal_area(area, ContentKind::Events), area);
}

#[test]
fn full_screen_content_views_reserve_a_footer_row_below_the_block() {
    let area = Rect::new(0, 0, 100, 40);
    for kind in [
        ContentKind::Describe,
        ContentKind::Yaml,
        ContentKind::Events,
        ContentKind::Inspector,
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
fn mutation_error_view_is_large_and_centered() {
    let area = Rect::new(0, 0, 100, 40);

    assert_eq!(
        content_modal_area(area, ContentKind::Error),
        Rect::new(5, 4, 90, 32)
    );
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
        " Tab:switch  i:composition  I:xrd  drag:copy  c:copy all  j/k or ↑/↓:vertical  h/l or ←/→:horizontal  w:wrap  /:search  n:next match  N:previous match  Esc:close"
    );
    assert_eq!(
        content_modal_footer(ContentKind::Inspector, true, WIDE),
        " Tab:switch  i:composition  I:xrd  drag:copy  c:copy all  j/k or ↑/↓:vertical  w:unwrap  /:search  n:next match  N:previous match  Esc:close"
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
    let budget = width - slot_region_width(width).unwrap_or(0);
    fit_hints(
        &main_footer_groups(app.config.read_only),
        usize::from(budget),
    )
    .width() as u16
}

fn first_slot_column(app: &App, width: u16) -> u16 {
    left_end(app, width) + FIRST_SLOT_OFFSET
}

fn column_of(row: &str, needle: &str) -> Option<u16> {
    row.find(needle)
        .map(|byte| row[..byte].chars().count() as u16)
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
fn narrow_titles_drop_filter_parts_in_the_documented_order() {
    let mut app = overview_app();
    for (filter, _) in FILTER_TITLES {
        apply_filter(&mut app, filter);
    }
    app.marked.insert(
        app.snapshot.as_ref().unwrap().nodes[1].identity.clone(),
        None,
    );
    let order = [
        "Excluded",
        "Find: zz",
        "Kind: XDb",
        "Health: Unhealthy",
        "/old",
        "Upgradable",
        "1 marked",
    ];
    let area_title = |width: u16| title_row(&app, width);
    let mut previous_missing = 0;
    for width in (40..=200).rev() {
        let title = area_title(width);
        assert!(title.contains("Resources ["), "{width}: {title}");
        let missing = order
            .iter()
            .take_while(|part| !title.contains(**part))
            .count();
        for (index, part) in order.iter().enumerate() {
            assert_eq!(
                title.contains(part),
                index >= missing,
                "{width} {part}: {title}"
            );
        }
        assert!(missing >= previous_missing, "{width}");
        if missing > 0 {
            assert!(title.contains('…'), "{width}: {title}");
        }
        previous_missing = missing;
    }
    for width in [100, 90] {
        let title = area_title(width);
        assert!(title.contains("Resources [") && title.contains('…') || !title.contains('…'));
    }
}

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

#[test]
fn table_title_fits_drops_in_rank_order_and_marks_the_drop() {
    let parts = sample_parts();
    let full = " Resources [3/8] · /query · Kind: XDb · Health: Unhealthy · Upgradable · Excluded: a · Find: x · 2 marked ";
    assert_eq!(table_title(&parts, full.width()), full);
    let expected = [(
        full.width() - 1,
        " Resources [3/8] · /query · Kind: XDb · Health: Unhealthy · Upgradable · Find: x · 2 marked … ",
    )];
    for (width, text) in expected {
        let title = table_title(&parts, width);
        assert!(title.width() <= width, "{title:?}");
        assert!(title.starts_with(" Resources [3/8]"), "{title:?}");
        assert!(title.ends_with("… ") || title == text, "{title:?}");
    }
    let mut drops = Vec::new();
    let mut last = String::new();
    for width in (1..=full.width()).rev() {
        let title = table_title(&parts, width);
        assert!(title.width() <= width, "{width}: {title:?}");
        if title != last {
            drops.push(title.clone());
            last = title;
        }
    }
    let after_first = &drops[1];
    assert!(!after_first.contains("Excluded") && after_first.contains("Find: x"));
    let after_second = &drops[2];
    assert!(!after_second.contains("Find: x") && after_second.contains("Kind: XDb"));
    let essential = table_title(&parts, " Resources [3/8] … ".width());
    assert_eq!(essential, " Resources [3/8] … ");
}

#[test]
fn table_title_never_panics_or_overflows_at_tiny_or_wide_widths() {
    let parts = sample_parts();
    for width in 0..40 {
        let title = table_title(&parts, width);
        assert!(title.width() <= width, "{width}: {title:?}");
    }
    let wide = vec![
        part(" ", "界界界界", None),
        part(" ", "[1/1]", None),
        part(" · ", "/日本語のフィルタ", Some(5)),
        part(" · ", "Find: 検索", Some(2)),
    ];
    for width in 0..40 {
        let title = table_title(&wide, width);
        assert!(title.width() <= width, "{width}: {title:?}");
    }
    assert_eq!(
        table_title(&wide, 100),
        " 界界界界 [1/1] · /日本語のフィルタ · Find: 検索 "
    );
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
fn popups_always_fill_their_whole_area_with_the_overlay_background() {
    let kind = ContentKind::Error;
    let modal = Modal::text("Overlay", "Resource: Widget/example\n\nboom", kind);
    let mut terminal = Terminal::new(TestBackend::new(60, 20)).unwrap();
    let theme = app().theme;
    assert!(!theme.background);
    let area = content_modal_area(Rect::new(0, 0, 60, 20), kind);
    terminal
        .draw(|frame| render_modal(frame, area, &modal, &theme, false))
        .unwrap();
    let buffer = terminal.backend().buffer();
    for y in area.y..area.y + area.height {
        for x in area.x..area.x + area.width {
            assert_eq!(buffer.cell((x, y)).unwrap().bg, theme.palette.mantle());
        }
    }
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

fn thumb_rows(column: &[char], thumb: char) -> Vec<usize> {
    column
        .iter()
        .enumerate()
        .filter_map(|(row, symbol)| (*symbol == thumb).then_some(row))
        .collect()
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

fn long_text(kind: ContentKind) -> Modal {
    let body = (0..80)
        .map(|index| format!("key{index}: value"))
        .collect::<Vec<_>>()
        .join("\n");
    Modal::text("Title", body, kind)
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

fn exclude_picker(count: usize, scroll: usize) -> Modal {
    Modal::ExcludePicker {
        kinds: (0..count)
            .map(|index| resource_kind("example.io", &format!("Kind{index:02}")))
            .collect(),
        excluded: HashSet::new(),
        cursor: scroll,
        scroll,
    }
}

#[test]
fn exclude_picker_draws_a_scrollbar_thumb_only_when_overflowing() {
    let screen = Rect::new(0, 0, 80, 24);
    let app = app();
    let area = exclude_picker_area(screen, 40);
    let height = area.height - 3;
    let max = 40 - usize::from(height);
    let x = area.x + area.width - 1;
    let columns = [0, max / 2, max].map(|scroll| {
        let rows = modal_rows(&app, &exclude_picker(40, scroll), screen, area, false);
        for y in [area.y, area.y + area.height - 2, area.y + area.height - 1] {
            assert_ne!(rows[usize::from(y)].chars().nth(usize::from(x)), Some('┃'));
        }
        column_symbols(&rows, x, area.y + 1, height)
    });
    assert_thumb_progression(&columns[0], &columns[1], &columns[2], '┃');

    let area = exclude_picker_area(screen, 3);
    let rows = modal_rows(&app, &exclude_picker(3, 0), screen, area, false);
    assert!(rows.iter().all(|row| !row.contains('┃')));
}

fn finalizer_review(app: &App, finalizers: usize, scroll: u16) -> Modal {
    Modal::FinalizerReview {
        targets: vec![FinalizerTarget {
            target: app.selected_target().unwrap(),
            finalizers: (0..finalizers)
                .map(|index| format!("f{index}.io/x"))
                .collect(),
        }],
        names: (0..finalizers)
            .map(|index| (format!("f{index}.io/x"), 1))
            .collect(),
        selected: HashSet::from([0, 1]),
        cursor: 0,
        scroll,
    }
}

#[test]
fn finalizer_review_draws_a_scrollbar_thumb_only_when_overflowing() {
    let screen = Rect::new(0, 0, 80, 24);
    let app = app_with_finalizers();
    let area = centered(screen, 100, 24);
    let body_height = area.height - 2 - 2 - 1;
    let x = area.x + area.width - 1;
    let max = 1 + 2 + 28 - usize::from(body_height);
    let columns = [0, max / 2, max].map(|scroll| {
        let modal = finalizer_review(&app, 30, u16::try_from(scroll).unwrap());
        let rows = modal_rows(&app, &modal, screen, area, false);
        for y in [area.y, area.y + area.height - 1] {
            assert_ne!(rows[usize::from(y)].chars().nth(usize::from(x)), Some('┃'));
        }
        column_symbols(&rows, x, area.y + 1, body_height)
    });
    assert_thumb_progression(&columns[0], &columns[1], &columns[2], '┃');

    let rows = modal_rows(&app, &finalizer_review(&app, 3, 0), screen, area, false);
    assert!(rows.iter().all(|row| !row.contains('┃')));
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

fn drawn_buffer(app: &App, area: Rect) -> Buffer {
    let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
    terminal.draw(|frame| render(frame, app)).unwrap();
    terminal.backend().buffer().clone()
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
fn tree_right_click_opens_context_menu_for_clicked_resource() {
    let mut app = app();
    let area = Rect::new(0, 0, 80, 12);
    let body = tree_body(area);
    let mouse = mouse_at(
        MouseEventKind::Down(MouseButton::Right),
        body.x + 4,
        body.y + 2,
    );

    assert!(app.handle_mouse(mouse, area).is_none());
    let Some(Modal::ContextMenu {
        target,
        column,
        row,
        ..
    }) = &app.modal
    else {
        panic!("expected context menu");
    };
    assert_eq!(target.identity.kind, "Child");
    assert_eq!((*column, *row), (mouse.column, mouse.row));
    assert_eq!(app.selection.visible_index, 1);
}

#[test]
fn context_menu_options_dispatch_matching_actions() {
    let area = Rect::new(0, 0, 80, 14);
    for (item, paused, expected) in [
        (0, false, "yaml"),
        (2, false, "events"),
        (3, false, "describe"),
        (4, false, "edit"),
        (5, false, "pause"),
        (5, true, "unpause"),
        (6, false, "reconcile"),
    ] {
        let mut app = app();
        open_context_menu(&mut app, paused);
        let action = click_context_item(&mut app, area, item);
        let (actual, target) = match action {
            Some(UiAction::Yaml(target)) => ("yaml", target),
            Some(UiAction::Edit(target)) => ("edit", target),
            Some(UiAction::Events(target)) => ("events", target),
            Some(UiAction::Describe(target)) => ("describe", target),
            Some(UiAction::SetPaused(mut targets, pause)) => {
                assert_eq!(pause, !paused);
                assert_eq!(targets.len(), 1);
                (if pause { "pause" } else { "unpause" }, targets.remove(0))
            }
            Some(UiAction::Reconcile(mut targets)) => {
                assert_eq!(targets.len(), 1);
                ("reconcile", targets.remove(0))
            }
            _ => panic!("expected context menu action"),
        };
        assert_eq!(actual, expected);
        assert_eq!(target.identity.kind, "Root");
        assert!(app.modal.is_none());
    }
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

#[test]
fn context_menu_lists_inspection_before_actions_with_a_state_aware_pause_label() {
    for (paused, label) in [(false, "Pause"), (true, "Unpause")] {
        let mut app = app();
        open_context_menu(&mut app, paused);
        let rendered = render_to_string(&app, 80, 16);
        let position = |text: &str| rendered.find(text).unwrap_or_else(|| panic!("{text}"));
        assert!(position("YAML") < position("Status"));
        assert!(position("Status") < position("Events"));
        assert!(position("Events") < position("Describe"));
        assert!(position("Describe") < position("Edit"));
        assert!(position("Edit") < position(label));
        assert!(position(label) < position("Reconcile"));
    }
}

#[test]
fn context_menu_mutations_respect_read_only() {
    let area = Rect::new(0, 0, 80, 14);
    for (item, message) in [
        (4, "Editing is disabled in read-only mode"),
        (5, "Pausing is disabled in read-only mode"),
        (6, "Requesting a reconcile is disabled in read-only mode"),
    ] {
        let mut app = app();
        app.config.read_only = true;
        open_context_menu(&mut app, false);
        assert!(click_context_item(&mut app, area, item).is_none());
        assert!(app.status.contains(message), "{}", app.status);
        // Inspection items stay available.
        open_context_menu(&mut app, false);
        assert!(matches!(
            click_context_item(&mut app, area, 0),
            Some(UiAction::Yaml(_))
        ));
    }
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
fn clicking_outside_context_menu_only_dismisses_it() {
    let mut app = app();
    let area = Rect::new(0, 0, 80, 12);
    app.modal = Some(Modal::ContextMenu {
        target: app.selected_target().unwrap(),
        paused: false,
        items: context_menu_items(false, false),
        column: 20,
        row: 3,
        pressed: None,
    });
    let outside = |kind| mouse_at(kind, 0, 0);

    assert!(
        app.handle_mouse(outside(MouseEventKind::Down(MouseButton::Left)), area)
            .is_none()
    );
    assert!(app.modal.is_none());
    assert!(!app.quit);
    assert!(
        app.handle_mouse(outside(MouseEventKind::Up(MouseButton::Left)), area)
            .is_none()
    );
    assert!(!app.quit);
}

#[test]
fn context_menu_is_placed_clear_of_clicked_row() {
    let area = Rect::new(0, 0, 80, 24);

    let below = context_menu_area(area, 10, 5);
    assert!(below.y > 5);

    let above = context_menu_area(area, 10, 22);
    assert!(above.bottom() <= 22);
}

#[test]
fn context_menu_uses_normal_text_and_selected_option_styles() {
    let theme = app().theme;

    let normal = context_menu_item_style(&theme, 0, None);
    assert_eq!(normal.fg, Some(theme.palette.text()));
    assert_ne!(normal.fg, theme.title().fg);
    assert_eq!(
        context_menu_item_style(&theme, 1, Some(1)),
        theme.selected_option()
    );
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
fn package_table_shows_health_columns_instead_of_group() {
    let snapshot = Snapshot::parse(
            br#"{"object":{"apiVersion":"pkg.crossplane.io/v1","kind":"Provider","metadata":{"name":"provider"}}}"#,
        )
        .unwrap();
    assert!(snapshot.nodes[0].is_package);
    let plan = TablePlan::new(&snapshot, &[0], 100, true, false, false);
    let header = plan.header();
    assert!(header.contains("INSTALLED"));
    assert!(header.contains("HEALTHY"));
    assert!(!header.contains("GROUP"));
}

#[test]
fn narrow_package_table_keeps_health_columns_reachable() {
    let snapshot = Snapshot::parse(
            br#"{"object":{"apiVersion":"pkg.crossplane.io/v1","kind":"Provider","metadata":{"name":"provider"}}}"#,
        )
        .unwrap();
    let plan = TablePlan::new(&snapshot, &[0], 30, true, false, false);
    let header = plan.header();
    assert!(header.width() > 30);
    assert!(plan.horizontal_layout(0).max_offset() > 0);
    assert!(header.contains("INSTALLED"));
    assert!(header.contains("HEALTHY"));
    assert!(header.contains("INSTALLED LAST"));
    assert!(header.contains("HEALTHY LAST"));
    assert!(header.contains("VERSION"));
    assert!(header.contains("STATE"));
}

#[test]
fn yaml_scroll_flood_escape_and_following_keys_do_not_scroll_the_tree() {
    use super::events::{InputView, WheelInput};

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
fn replacing_a_text_document_is_an_input_view_boundary() {
    let mut app = app();
    app.finish_action(
        &ActionKind::Yaml(root_identity()),
        None,
        Ok(Some("key: old".into())),
    );
    let old_view = events::InputView::of(&app);
    app.finish_action(
        &ActionKind::Yaml(root_identity()),
        None,
        Ok(Some("key: new".into())),
    );
    assert_ne!(old_view, events::InputView::of(&app));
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
fn space_marks_without_moving_and_esc_clears_marks_before_filters() {
    let mut app = app();
    app.filter = "root".into();
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.marked.len(), 1);
    assert_eq!(app.selection.visible_index, 0);
    key(&mut app, KeyCode::Char(' '));
    assert!(app.marked.is_empty());
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Esc);
    assert!(app.marked.is_empty());
    assert_eq!(app.filter, "root");
    key(&mut app, KeyCode::Esc);
    assert!(app.filter.is_empty());
}

#[test]
fn checkboxes_appear_for_all_rows_once_anything_is_marked_and_stay_pinned() {
    let mut app = app();
    let area = Rect::new(0, 0, 50, 16);
    let tree = resource_tree_area(area).unwrap();
    let before = rendered_tree(&app, tree).unwrap();
    assert!(before.lines[0].starts_with("OBJECT"));
    assert!(before.lines.iter().all(|line| !line.contains("[ ]")));
    key(&mut app, KeyCode::Char(' '));
    let one = rendered_tree(&app, tree).unwrap();
    assert!(one.lines[0].starts_with("    OBJECT"));
    assert!(one.lines[1].starts_with("[x] "));
    assert!(one.lines[2].starts_with("[ ] "));
    for (before, after) in before.lines.iter().zip(&one.lines) {
        assert_eq!(before.width(), after.width());
    }
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(rendered_tree(&app, tree).unwrap().lines[2].starts_with("[x] "));
    press(&mut app, KeyCode::Char('l'), area);
    let scrolled = rendered_tree(&app, tree).unwrap();
    assert!(scrolled.lines[1].starts_with("[x] "));
    let mut terminal = Terminal::new(TestBackend::new(100, 16)).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("2 marked"));
    assert!(rendered.contains("[x]"));
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Left);
    terminal.draw(|frame| render(frame, &app)).unwrap();
    assert!(
        terminal
            .backend()
            .to_string()
            .contains("2 marked (1 hidden)")
    );
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    app.resource_horizontal_scroll = 0;
    assert!(app.marked.is_empty());
    assert_eq!(rendered_tree(&app, tree).unwrap().lines, before.lines);
}

#[test]
fn marks_are_dropped_when_a_resource_is_recreated_or_removed() {
    let mut app = app();
    let with_uid = |child_uid: &str| {
        Snapshot::parse(
            format!(
                r#"{{"object":{{"apiVersion":"v1","kind":"Root","metadata":{{"name":"root","uid":"r"}}}},"children":[{{"object":{{"apiVersion":"v1","kind":"Child","metadata":{{"name":"child","uid":"{child_uid}"}}}}}}]}}"#
            )
            .as_bytes(),
        )
        .unwrap()
    };
    app.apply_snapshot(with_uid("a"));
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.marked.len(), 2);
    app.apply_snapshot(with_uid("b"));
    assert_eq!(app.marked.len(), 1);
    assert!(app.marked.keys().all(|identity| identity.kind == "Root"));
    app.apply_resource_not_found();
    assert!(app.marked.is_empty());
}

#[test]
fn ctrl_d_lists_every_marked_resource_and_enter_deletes_them_all() {
    let mut app = app();
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Up);
    ctrl(&mut app, 'd', Rect::new(0, 0, 100, 20));
    let rendered = render_to_string(&app, 120, 24);
    assert!(rendered.contains("Delete 2 resources"));
    assert!(rendered.contains("Root/root"));
    assert!(rendered.contains("Child/child"));
    let UiAction::Delete(targets, DeletePropagation::Foreground) = key(&mut app, KeyCode::Enter)
    else {
        panic!("expected batch delete");
    };
    assert_eq!(
        targets
            .iter()
            .map(|target| target.identity.kind.as_str())
            .collect::<Vec<_>>(),
        ["Root", "Child"]
    );
}

#[test]
fn ctrl_d_without_marks_targets_only_the_highlighted_resource() {
    let mut app = app();
    key(&mut app, KeyCode::Down);
    ctrl(&mut app, 'd', Rect::new(0, 0, 100, 20));
    let Some(Modal::Delete { targets, .. }) = &app.modal else {
        panic!("expected delete confirmation");
    };
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].identity.kind, "Child");
}

#[test]
fn batch_delete_respects_read_only_mode() {
    let mut app = app();
    app.config.read_only = true;
    key(&mut app, KeyCode::Char(' '));
    ctrl(&mut app, 'd', Rect::new(0, 0, 100, 20));
    assert!(app.modal.is_none());
    assert!(matches!(key(&mut app, KeyCode::Char('p')), UiAction::None));
    assert!(app.status.contains("read-only"));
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

#[test]
fn p_toggles_the_highlighted_resource() {
    let mut app = app();
    let UiAction::SetPaused(targets, true) = key(&mut app, KeyCode::Char('p')) else {
        panic!("expected pause");
    };
    assert_eq!(targets.len(), 1);

    let mut app = app_with_paused_child(false);
    key(&mut app, KeyCode::Down);
    let UiAction::SetPaused(targets, false) = key(&mut app, KeyCode::Char('p')) else {
        panic!("expected unpause");
    };
    assert_eq!(targets[0].identity.kind, "Child");
}

#[test]
fn p_on_uniform_marks_applies_one_direction_and_mixed_marks_ask() {
    let mut app = app_with_paused_child(true);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    let UiAction::SetPaused(targets, false) = key(&mut app, KeyCode::Char('p')) else {
        panic!("all paused should unpause");
    };
    assert_eq!(targets.len(), 2);

    let mut app = app_with_paused_child(false);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(matches!(key(&mut app, KeyCode::Char('p')), UiAction::None));
    assert!(matches!(
        app.modal,
        Some(Modal::PauseChoice {
            paused: 1,
            pause: true,
            ..
        })
    ));
    let rendered = render_to_string(&app, 100, 20);
    assert!(rendered.contains("1 paused, 1 not paused"));
    assert!(rendered.contains("Pause all"));
    key(&mut app, KeyCode::Down);
    let UiAction::SetPaused(targets, false) = key(&mut app, KeyCode::Enter) else {
        panic!("expected unpause all");
    };
    assert_eq!(targets.len(), 2);
}

#[test]
fn batch_completion_clears_marks_and_reports_partial_failures() {
    let mut app = app();
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    let identities: Vec<_> = app.marked.keys().cloned().collect();
    app.active_mutations.extend(identities.iter().cloned());
    assert!(app.finish_batch(&ActionKind::SetPaused(true), &identities, &[], Ok(None)));
    assert!(app.marked.is_empty());
    assert!(app.active_mutations.is_empty());

    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Char(' '));
    let identities: Vec<_> = app.marked.keys().cloned().collect();
    let failed: Vec<_> = identities
        .iter()
        .filter(|identity| identity.kind == "Root")
        .cloned()
        .collect();
    app.active_mutations.extend(identities.iter().cloned());
    assert!(!app.finish_batch(
        &ActionKind::Delete(DeletePropagation::Foreground),
        &identities,
        &failed,
        Err("1 of 2 resources failed".into())
    ));
    assert_eq!(app.marked.keys().cloned().collect::<Vec<_>>(), failed);
    assert!(app.active_mutations.is_empty());
    assert!(matches!(
        app.modal,
        Some(Modal::Text {
            kind: ContentKind::Error,
            ..
        })
    ));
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

#[test]
fn finalizer_picker_combines_names_with_counts_and_selects_nothing() {
    let mut app = app_with_finalizers();
    for _ in 0..3 {
        key(&mut app, KeyCode::Char(' '));
        key(&mut app, KeyCode::Down);
    }
    ctrl(&mut app, 'x', Rect::new(0, 0, 100, 40));
    let Some(Modal::Finalizers {
        targets,
        names,
        selected,
        ..
    }) = &app.modal
    else {
        panic!("expected finalizer picker");
    };
    assert_eq!(targets.len(), 3);
    assert_eq!(
        names,
        &vec![("a.io/one".to_owned(), 2), ("b.io/two".to_owned(), 1)]
    );
    assert!(selected.is_empty());
    let rendered = render_to_string(&app, 120, 30);
    assert!(rendered.contains("Remove finalizers · 3 resources"));
    assert!(rendered.contains("1 without finalizers will be skipped"));
    assert!(rendered.contains("a.io/one  (2 resources)"));
    assert!(rendered.contains("b.io/two  (1 resource)"));
}

#[test]
fn finalizer_review_is_required_and_lists_exact_changes() {
    let mut app = app_with_finalizers();
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    ctrl(&mut app, 'x', Rect::new(0, 0, 100, 40));
    // Enter without a selection does nothing.
    assert!(matches!(key(&mut app, KeyCode::Enter), UiAction::None));
    assert!(matches!(app.modal, Some(Modal::Finalizers { .. })));
    key(&mut app, KeyCode::Char(' '));
    assert!(matches!(key(&mut app, KeyCode::Enter), UiAction::None));
    assert!(matches!(app.modal, Some(Modal::FinalizerReview { .. })));
    let rendered = render_to_string(&app, 120, 30);
    assert!(rendered.contains("Review finalizer removal"));
    assert!(rendered.contains("Remove: a.io/one"));
    assert!(rendered.contains("Keep:   b.io/two"));
    assert!(rendered.contains("No matching finalizers; skipped"));
    // Back keeps the selection.
    key(&mut app, KeyCode::Backspace);
    assert!(matches!(
        &app.modal,
        Some(Modal::Finalizers { selected, .. }) if selected.len() == 1
    ));
    key(&mut app, KeyCode::Enter);
    let UiAction::RemoveFinalizers(removals) = key(&mut app, KeyCode::Enter) else {
        panic!("expected removals");
    };
    assert_eq!(removals.len(), 2);
    assert_eq!(removals[0].remove, ["a.io/one"]);
    assert_eq!(removals[0].expected, ["a.io/one", "b.io/two"]);
    assert_eq!(removals[1].target.identity.name, "first");
    assert!(app.modal.is_none());
}

#[test]
fn finalizer_review_can_be_cancelled_and_targets_highlighted_without_marks() {
    let mut app = app_with_finalizers();
    ctrl(&mut app, 'x', Rect::new(0, 0, 100, 40));
    let Some(Modal::Finalizers { targets, .. }) = &app.modal else {
        panic!("expected picker");
    };
    assert_eq!(targets.len(), 1);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Enter);
    assert!(matches!(app.modal, Some(Modal::FinalizerReview { .. })));
    key(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
}

#[test]
fn finalizer_removal_reports_missing_finalizers_and_respects_read_only() {
    let mut app = app();
    ctrl(&mut app, 'x', Rect::new(0, 0, 100, 40));
    assert!(app.modal.is_none());
    assert_eq!(app.status, "Selected resource has no finalizers");
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    ctrl(&mut app, 'x', Rect::new(0, 0, 100, 40));
    assert_eq!(app.status, "The selected resources have no finalizers");
    let mut app = app_with_finalizers();
    app.config.read_only = true;
    ctrl(&mut app, 'x', Rect::new(0, 0, 100, 40));
    assert!(app.modal.is_none());
    assert!(app.status.contains("read-only"));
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

#[test]
fn upgrade_info_goes_to_the_highest_revision_of_the_same_composition() {
    use upgrade::{UpgradeState, upgrade_info};
    let app = app_for_upgrades();
    let nodes = &app.snapshot.as_ref().unwrap().nodes;
    let state = |index: usize| upgrade_info(&nodes[index], &app.revisions);
    let old = state(0);
    assert_eq!(old.state, UpgradeState::Available);
    assert_eq!((old.current, old.latest), (Some(1), Some(3)));
    let plan = old.plan.unwrap();
    assert_eq!(
        (plan.from_name.as_str(), plan.to_name.as_str()),
        ("db-1", "db-3")
    );
    assert_eq!(state(1).state, UpgradeState::UpToDate);
    assert!(state(1).plan.is_none());
    assert_eq!(state(2).state, UpgradeState::Automatic);
    assert_eq!(state(3).state, UpgradeState::NotApplicable);
    assert_eq!(
        upgrade_info(&nodes[0], &RevisionDiscovery::loading()).state,
        UpgradeState::Checking
    );
    assert_eq!(
        upgrade_info(&nodes[0], &RevisionDiscovery::failed()).state,
        UpgradeState::Failed
    );
}

#[test]
fn upgrade_info_handles_missing_unknown_and_crossplane_v2_layouts() {
    use upgrade::{UpgradeState, upgrade_info};
    let mut app = app_for_upgrades();
    let trace = format!(
        r#"{},"children":[{}}},{}}}]}}"#,
        xr(
            "none",
            "XDb",
            r#"{"crossplane":{"compositionRef":{"name":"db"},"compositionUpdatePolicy":"Manual"}}"#
        ),
        xr(
            "unknown",
            "XDb",
            r#"{"compositionRef":{"name":"db"},"compositionUpdatePolicy":"Manual","compositionRevisionRef":{"name":"gone"}}"#
        ),
        xr(
            "v2",
            "XDb",
            r#"{"crossplane":{"compositionRef":{"name":"db"},"compositionUpdatePolicy":"Manual","compositionRevisionRef":{"name":"db-2"}}}"#
        ),
    );
    app.apply_snapshot(Snapshot::parse(trace.as_bytes()).unwrap());
    let nodes = &app.snapshot.as_ref().unwrap().nodes;
    let state = |index: usize| upgrade_info(&nodes[index], &app.revisions);
    assert_eq!(state(0).state, UpgradeState::NoRevision);
    assert_eq!(state(1).state, UpgradeState::UnknownRevision);
    assert_eq!(state(2).state, UpgradeState::Available);
    assert_eq!(state(2).plan.unwrap().to_number, 3);
}

#[test]
fn u_opens_the_upgrade_view_and_renders_colored_states() {
    let mut app = app_for_upgrades();
    let mut terminal = Terminal::new(TestBackend::new(140, 20)).unwrap();
    assert!(matches!(
        open_upgrade(&mut app),
        UiAction::DiscoverRevisions
    ));
    assert!(app.upgrade_view);
    let generation = app.revisions.begin_refresh();
    app.apply_revisions(
        generation,
        Ok(vec![
            revision("db-1", "db", 1, "XDb"),
            revision("db-3", "db", 3, "XDb"),
        ]),
    );
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let rendered = terminal.backend().to_string();
    assert!(
        rendered.contains("Upgrade revisions [4/4] · 1 available"),
        "{rendered}"
    );
    for header in ["CURRENT", "LATEST", "UPGRADE"] {
        assert!(rendered.contains(header));
    }
    assert!(!rendered.contains("SYNCED"));
    assert!(rendered.contains("Available ↑"));
    assert!(rendered.contains("Up to date"));
    assert!(rendered.contains("Automatic"));
    assert!(rendered.contains("Space:mark"));

    let tree = resource_tree_area(Rect::new(0, 0, 140, 20)).unwrap();
    let rendered_tree = rendered_tree(&app, tree).unwrap();
    let (start, _) = rendered_tree.upgrade_range.unwrap();
    let offset = rendered_tree.horizontal.offset;
    let cell = |terminal: &Terminal<TestBackend>, row: u16| {
        terminal
            .backend()
            .buffer()
            .cell((1 + (start - offset) as u16, 3 + row))
            .unwrap()
            .clone()
    };
    // Row 0 is selected and keeps the selection colours; the others use theme colours.
    assert_eq!(cell(&terminal, 0).fg, app.theme.palette.base());
    assert_eq!(cell(&terminal, 1).symbol(), "U");
    assert_eq!(cell(&terminal, 1).fg, app.theme.palette.green());
    assert_eq!(cell(&terminal, 2).fg, app.theme.palette.overlay1());
    app.set_selection(1);
    terminal.draw(|frame| render(frame, &app)).unwrap();
    assert_eq!(cell(&terminal, 0).symbol(), "A");
    assert_eq!(cell(&terminal, 0).fg, app.theme.palette.peach());
}

#[test]
fn upgrade_view_marks_only_eligible_visible_resources() {
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    with_full_revisions(&mut app);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(app.upgrade_marked.is_empty());
    assert!(app.status.contains("No revision upgrade"));
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.upgrade_marked.len(), 1);
    assert!(app.marked.is_empty());
    key(&mut app, KeyCode::Char(' '));
    assert!(app.upgrade_marked.is_empty());

    // `a` marks visible eligible rows only: collapsing hides the children.
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.upgrade_marked.len(), 1);
    app.upgrade_marked.clear();
    app.apply_snapshot(
        Snapshot::parse(
            format!(
                r#"{},"children":[{}}}]}}"#,
                xr(
                    "top",
                    "XDb",
                    r#"{"compositionRef":{"name":"db"},"compositionUpdatePolicy":"Manual","compositionRevisionRef":{"name":"db-1"}}"#
                ),
                xr(
                    "inner",
                    "XDb",
                    r#"{"compositionRef":{"name":"db"},"compositionUpdatePolicy":"Manual","compositionRevisionRef":{"name":"db-2"}}"#
                ),
            )
            .as_bytes(),
        )
        .unwrap(),
    );
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.upgrade_marked.len(), 1);
    assert!(
        app.upgrade_marked
            .keys()
            .all(|identity| identity.name == "top")
    );
}

#[test]
fn upgrade_review_applies_only_after_enter_and_respects_read_only() {
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    with_full_revisions(&mut app);
    // Nothing marked: the highlighted upgrade is reviewed.
    assert!(matches!(key(&mut app, KeyCode::Enter), UiAction::None));
    let Some(Modal::UpgradeReview { plans, .. }) = &app.modal else {
        panic!("expected review");
    };
    assert_eq!(plans.len(), 1);
    let rendered = render_to_string(&app, 120, 24);
    assert!(rendered.contains("Apply revision update"));
    assert!(rendered.contains("XDb/old"));
    assert!(rendered.contains("1 -> 3  db"));
    assert!(rendered.contains("Only compositionRevisionRef changes"));
    key(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
    assert!(app.upgrade_view);
    key(&mut app, KeyCode::Enter);
    let UiAction::UpgradeRevisions(plans) = key(&mut app, KeyCode::Enter) else {
        panic!("expected upgrade action");
    };
    assert_eq!(plans[0].to_name, "db-3");

    app.config.read_only = true;
    key(&mut app, KeyCode::Enter);
    assert!(app.modal.is_none());
    assert!(app.status.contains("read-only"));
}

#[test]
fn upgrade_view_blocks_other_mutations_and_exits_with_esc() {
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    for code in [KeyCode::Char('p'), KeyCode::Char('e')] {
        assert!(matches!(key(&mut app, code), UiAction::None));
        assert!(app.status.contains("Not available in the upgrade view"));
    }
    ctrl(&mut app, 'd', Rect::new(0, 0, 100, 20));
    assert!(app.modal.is_none());
    // Navigation and `r` still work.
    key(&mut app, KeyCode::Down);
    assert_eq!(app.selection.visible_index, 1);
    assert!(matches!(
        key(&mut app, KeyCode::Char('r')),
        UiAction::Refresh
    ));
    key(&mut app, KeyCode::Esc);
    assert!(!app.upgrade_view);

    open_upgrade(&mut app);
    with_full_revisions(&mut app);
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Esc);
    assert!(app.upgrade_view && app.upgrade_marked.is_empty());
    key(&mut app, KeyCode::Esc);
    assert!(!app.upgrade_view);
}

#[test]
fn upgrade_completion_clears_only_upgrade_marks() {
    let mut app = app_for_upgrades();
    key(&mut app, KeyCode::Char(' '));
    let identity = app.marked.keys().next().cloned().unwrap();
    app.upgrade_marked.insert(identity.clone(), None);
    app.active_mutations.insert(identity.clone());
    assert!(app.finish_action(
        &ActionKind::UpgradeRevision,
        Some(identity.clone()),
        Ok(None)
    ));
    assert!(app.upgrade_marked.is_empty());
    assert_eq!(app.marked.len(), 1);
    app.finish_action(&ActionKind::SetPaused(true), Some(identity), Ok(None));
    assert!(app.marked.is_empty());
}

#[test]
fn upgrade_checkbox_click_toggles_only_eligible_rows() {
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    with_full_revisions(&mut app);
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.upgrade_marked.len(), 1);
    let area = Rect::new(0, 0, 100, 20);
    let body = tree_body(area);
    for row in [2, 1] {
        for kind in [
            MouseEventKind::Down(MouseButton::Left),
            MouseEventKind::Up(MouseButton::Left),
        ] {
            app.handle_mouse(mouse_at(kind, body.x + 1, body.y + row), area);
        }
        // Row 2 is not eligible, so the mark count only changes for row 1.
        assert_eq!(app.upgrade_marked.len(), usize::from(row == 2));
    }
}

#[test]
fn upgrade_review_keeps_revisions_visible_for_long_names() {
    let long_name = format!("e2e-persistent-{}-tail", "dashboard-".repeat(8));
    let composition = format!("fdc-{}.dai-platform.nn.nl", "account-usage-".repeat(4));
    let plan = upgrade::UpgradePlan {
        target: Target {
            identity: Identity {
                group: "dai-platform.nn.nl".into(),
                version: "v1".into(),
                kind: "XFinOpsDashboardContent".into(),
                namespace: None,
                name: long_name,
            },
            expected_uid: None,
        },
        composition,
        from_name: "a".into(),
        from_number: 10,
        to_name: "b".into(),
        to_number: 11,
    };
    let mut app = app();
    app.modal = Some(Modal::UpgradeReview {
        plans: vec![plan.clone(), plan],
        skipped: 0,
    });
    let rendered = render_to_string(&app, 120, 30);
    assert!(rendered.contains("10 -> 11"), "{rendered}");
    assert!(
        rendered.contains("XFinOpsDashboardContent/e2e-"),
        "{rendered}"
    );
    assert!(rendered.contains("-tail"), "{rendered}");
    assert!(rendered.contains("dai-platform.nn.nl"), "{rendered}");
    assert!(rendered.contains('…'));
}

#[test]
fn upgrade_view_uses_a_peach_border_and_normal_view_keeps_lavender() {
    let mut app = app_for_upgrades();
    let mut terminal = Terminal::new(TestBackend::new(100, 16)).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    assert_eq!(
        terminal.backend().buffer().cell((0, 1)).unwrap().fg,
        app.theme.palette.lavender()
    );
    open_upgrade(&mut app);
    terminal.draw(|frame| render(frame, &app)).unwrap();
    assert_eq!(
        terminal.backend().buffer().cell((0, 1)).unwrap().fg,
        app.theme.palette.peach()
    );
    key(&mut app, KeyCode::Esc);
    terminal.draw(|frame| render(frame, &app)).unwrap();
    assert_eq!(
        terminal.backend().buffer().cell((0, 1)).unwrap().fg,
        app.theme.palette.lavender()
    );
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

#[test]
fn reentering_the_upgrade_view_shows_cached_results_while_refreshing() {
    use upgrade::UpgradeState;
    let mut app = app_for_upgrades();
    app.revisions = RevisionDiscovery::default();
    assert!(matches!(
        open_upgrade(&mut app),
        UiAction::DiscoverRevisions
    ));
    assert_eq!(first_state(&app), UpgradeState::Checking);
    discovered(&mut app);
    assert_eq!(first_state(&app), UpgradeState::Available);
    key(&mut app, KeyCode::Esc);
    assert!(!app.upgrade_view);

    assert!(matches!(
        open_upgrade(&mut app),
        UiAction::DiscoverRevisions
    ));
    // The refresh has not returned yet, but the previous result is still used.
    app.revisions.begin_refresh();
    assert!(app.revisions.is_refreshing());
    assert_eq!(first_state(&app), UpgradeState::Available);
    let rendered = render_to_string(&app, 140, 20);
    assert!(rendered.contains("1 available · refreshing"), "{rendered}");
    assert!(rendered.contains("Available ↑"));
    assert!(!rendered.contains("Checking"));
}

#[test]
fn stale_discovery_results_are_ignored() {
    let mut app = app_for_upgrades();
    app.revisions = RevisionDiscovery::default();
    let old = app.revisions.begin_refresh();
    let new = app.revisions.begin_refresh();
    app.apply_revisions(old, Ok(vec![revision("db-1", "db", 1, "XDb")]));
    assert!(app.revisions.is_refreshing());
    assert!(!app.revisions.has_cache());
    app.apply_revisions(new, Ok(vec![revision("db-1", "db", 1, "XDb")]));
    assert!(!app.revisions.is_refreshing());
    assert!(app.revisions.has_cache());
}

#[test]
fn failed_refresh_keeps_cached_results_and_says_so() {
    use upgrade::UpgradeState;
    let mut app = app_for_upgrades();
    app.revisions = RevisionDiscovery::default();
    open_upgrade(&mut app);
    discovered(&mut app);
    let generation = app.revisions.begin_refresh();
    app.apply_revisions(generation, Err("connection refused".into()));
    assert_eq!(first_state(&app), UpgradeState::Available);
    assert!(!app.revisions.is_refreshing());
    assert_eq!(app.revisions.error(), Some("connection refused"));
    assert!(app.status.contains("showing cached results"));
    let rendered = render_to_string(&app, 140, 20);
    assert!(rendered.contains("cached, refresh failed"));

    // Without a cache a failure shows as unavailable.
    let mut app = app_for_upgrades();
    app.revisions = RevisionDiscovery::default();
    let generation = app.revisions.begin_refresh();
    app.apply_revisions(generation, Err("boom".into()));
    assert_eq!(first_state(&app), UpgradeState::Failed);
}

#[test]
fn an_open_review_is_not_changed_by_a_background_refresh() {
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    key(&mut app, KeyCode::Enter);
    let Some(Modal::UpgradeReview { plans, .. }) = &app.modal else {
        panic!("expected review");
    };
    assert_eq!(plans[0].to_name, "db-3");
    let generation = app.revisions.begin_refresh();
    app.apply_revisions(
        generation,
        Ok(vec![
            revision("db-1", "db", 1, "XDb"),
            revision("db-3", "db", 3, "XDb"),
            revision("db-4", "db", 4, "XDb"),
        ]),
    );
    let UiAction::UpgradeRevisions(plans) = key(&mut app, KeyCode::Enter) else {
        panic!("expected upgrade action");
    };
    assert_eq!(plans[0].to_name, "db-3");
}

fn upgrade_plan_for_first(app: &App) -> upgrade::UpgradePlan {
    app.upgrade_info_at(0).unwrap().plan.unwrap()
}

#[test]
fn upgrading_shows_immediately_and_clears_when_a_trace_reflects_it() {
    use upgrade::UpgradeState;
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    let plan = upgrade_plan_for_first(&app);
    app.begin_upgrades(std::slice::from_ref(&plan));
    assert_eq!(first_state(&app), UpgradeState::Upgrading);
    // Revision columns stay, and an in-flight resource cannot be marked again.
    let info = app.upgrade_info_at(0).unwrap();
    assert_eq!((info.current, info.latest), (Some(1), Some(3)));
    assert!(info.plan.is_none());
    key(&mut app, KeyCode::Char(' '));
    assert!(app.upgrade_marked.is_empty());

    let mut terminal = Terminal::new(TestBackend::new(140, 20)).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let rendered = terminal.backend().to_string();
    assert!(rendered.contains("Upgrading…"), "{rendered}");
    assert!(rendered.contains("0 available"), "{rendered}");
    app.set_selection(1);
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let tree = resource_tree_area(Rect::new(0, 0, 140, 20)).unwrap();
    let (start, _) = rendered_tree(&app, tree).unwrap().upgrade_range.unwrap();
    let offset = rendered_tree(&app, tree).unwrap().horizontal.offset;
    let cell = terminal
        .backend()
        .buffer()
        .cell((1 + (start - offset) as u16, 3))
        .unwrap();
    assert_eq!(cell.symbol(), "U");
    assert_eq!(cell.fg, app.theme.palette.sky());

    // Success keeps showing Upgrading until a trace shows the new reference.
    app.active_mutations.insert(plan.target.identity.clone());
    assert!(app.finish_action(
        &ActionKind::UpgradeRevision,
        Some(plan.target.identity.clone()),
        Ok(None)
    ));
    assert_eq!(first_state(&app), UpgradeState::Upgrading);
    let trace = format!(r#"{}}}"#, xr("old", "XDb", &manual_ref("db-1")));
    app.apply_snapshot(Snapshot::parse(trace.as_bytes()).unwrap());
    assert_eq!(first_state(&app), UpgradeState::Upgrading);
    let trace = format!(r#"{}}}"#, xr("old", "XDb", &manual_ref("db-3")));
    app.apply_snapshot(Snapshot::parse(trace.as_bytes()).unwrap());
    assert_eq!(first_state(&app), UpgradeState::UpToDate);
}

#[test]
fn a_failed_upgrade_returns_to_available() {
    use upgrade::UpgradeState;
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    let plan = upgrade_plan_for_first(&app);
    let identity = plan.target.identity.clone();
    app.begin_upgrades(std::slice::from_ref(&plan));
    app.active_mutations.insert(identity.clone());
    assert!(!app.finish_action(
        &ActionKind::UpgradeRevision,
        Some(identity.clone()),
        Err("boom".into())
    ));
    assert_eq!(first_state(&app), UpgradeState::Available);

    // In a batch only the failed resources go back to Available.
    let other = app.snapshot.as_ref().unwrap().nodes[1].identity.clone();
    let mut second = plan.clone();
    second.target.identity = other.clone();
    app.begin_upgrades(&[plan, second]);
    let identities = [identity, other.clone()];
    app.active_mutations.extend(identities.iter().cloned());
    app.finish_batch(
        &ActionKind::UpgradeRevision,
        &identities,
        &identities[..1],
        Err("1 of 2 failed".into()),
    );
    assert_eq!(first_state(&app), UpgradeState::Available);
    assert!(app.revisions.pending_contains(&other));
}

#[test]
fn f_requests_reconcile_for_the_selected_resource() {
    let mut app = app();
    key(&mut app, KeyCode::Down);
    let UiAction::Reconcile(targets) = key(&mut app, KeyCode::Char('f')) else {
        panic!("expected reconcile");
    };
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].identity.kind, "Child");
}

#[test]
fn f_requests_reconcile_for_every_marked_resource() {
    let mut app = app_for_upgrades();
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    let UiAction::Reconcile(targets) = key(&mut app, KeyCode::Char('f')) else {
        panic!("expected reconcile");
    };
    assert_eq!(targets.len(), 2);
}

#[test]
fn ctrl_f_starts_find() {
    let mut app = app();
    let action = ctrl(&mut app, 'f', DEFAULT_AREA);
    assert!(matches!(action, UiAction::None));
    assert_eq!(app.mode, InputMode::Find);
}

#[test]
fn removed_keybindings_stay_unbound() {
    let mut app = app();
    let area = Rect::new(0, 0, 100, 20);

    assert!(matches!(shift(&mut app, 'F', area), UiAction::None));
    assert!(matches!(key(&mut app, KeyCode::Char('u')), UiAction::None));
    assert_eq!(app.selection.visible_index, 0);

    ctrl(&mut app, 'f', area);
    assert_eq!(app.mode, InputMode::Find);
    assert_eq!(app.selection.visible_index, 0);
    app.mode = InputMode::Normal;
    press(&mut app, KeyCode::PageDown, area);
    assert_eq!(app.selection.visible_index, 1);

    ctrl(&mut app, 'b', area);
    assert_eq!(app.selection.visible_index, 1);

    let mut upgrades = app_for_upgrades();
    assert!(matches!(
        key(&mut upgrades, KeyCode::Char('u')),
        UiAction::None
    ));
    assert!(!upgrades.upgrade_view);

    assert!(
        !help::help_lines(HelpScreen::Trace)
            .iter()
            .any(|line| line.contains("p / u"))
    );
    assert!(!render_to_string(&app, 240, 16).contains("u:unpause"));
}

#[test]
fn reconcile_is_blocked_in_read_only_and_the_upgrade_view() {
    let mut app = app();
    app.config.read_only = true;
    assert!(matches!(key(&mut app, KeyCode::Char('f')), UiAction::None));
    assert!(app.status.contains("read-only"));

    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    assert!(matches!(key(&mut app, KeyCode::Char('f')), UiAction::None));
    assert!(app.status.contains("Not available in the upgrade view"));
}

#[test]
fn reconcile_completion_clears_only_the_normal_marks() {
    let mut app = app();
    key(&mut app, KeyCode::Char(' '));
    let identity = app.marked.keys().next().cloned().unwrap();
    app.active_mutations.insert(identity.clone());
    assert!(app.finish_action(&ActionKind::Reconcile, Some(identity), Ok(None)));
    assert!(app.marked.is_empty());
    assert_eq!(app.status, "Request reconcile succeeded");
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

#[test]
fn upgrade_view_menu_has_only_inspection_and_upgrade_actions() {
    let area = Rect::new(0, 0, 100, 20);
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    // Row 1 is the first resource, which has an upgrade available.
    right_click(&mut app, area, 1);
    assert_eq!(
        menu_labels(&app),
        [
            "YAML",
            "Status",
            "Events",
            "Describe",
            "────────────",
            "Mark upgrade",
            "Review upgrade"
        ]
    );
    for removed in ["Edit", "Pause", "Unpause", "Reconcile"] {
        assert!(!menu_labels(&app).contains(&removed));
    }
    let rendered = render_to_string(&app, 100, 20);
    assert!(rendered.contains("Review upgrade"));

    // Without an available upgrade (up to date) only inspection remains.
    app.modal = None;
    right_click(&mut app, area, 2);
    assert_eq!(menu_labels(&app), ["YAML", "Status", "Events", "Describe"]);
    // The separator never dispatches anything.
    app.modal = None;
    right_click(&mut app, area, 1);
    assert!(click_menu_label(&mut app, area, "────────────").is_none());
    assert!(app.modal.is_none());
}

#[test]
fn upgrade_menu_marks_unmarks_and_reviews_only_the_clicked_resource() {
    let area = Rect::new(0, 0, 100, 20);
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    right_click(&mut app, area, 1);
    assert!(click_menu_label(&mut app, area, "Mark upgrade").is_none());
    assert_eq!(app.upgrade_marked.len(), 1);
    assert!(app.modal.is_none());

    right_click(&mut app, area, 1);
    assert!(menu_labels(&app).contains(&"Unmark upgrade"));
    assert!(!menu_labels(&app).contains(&"Mark upgrade"));
    assert!(click_menu_label(&mut app, area, "Unmark upgrade").is_none());
    assert!(app.upgrade_marked.is_empty());

    // Review applies to the clicked resource even when others are marked.
    key(&mut app, KeyCode::Char('a'));
    right_click(&mut app, area, 1);
    assert!(click_menu_label(&mut app, area, "Review upgrade").is_none());
    let Some(Modal::UpgradeReview { plans, .. }) = &app.modal else {
        panic!("expected review");
    };
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].target.identity.name, "old");
}

#[test]
fn upgrade_menu_omits_review_in_read_only_mode_but_keeps_marking() {
    let area = Rect::new(0, 0, 100, 20);
    let mut app = app_for_upgrades();
    app.config.read_only = true;
    open_upgrade(&mut app);
    right_click(&mut app, area, 1);
    let labels = menu_labels(&app);
    assert!(labels.contains(&"Mark upgrade"));
    assert!(!labels.contains(&"Review upgrade"));
    // A menu opened earlier still refuses to review once read-only applies.
    app.modal = None;
    app.config.read_only = false;
    right_click(&mut app, area, 1);
    app.config.read_only = true;
    click_menu_label(&mut app, area, "Review upgrade");
    assert!(app.modal.is_none());
    assert!(app.status.contains("read-only"));
}

#[test]
fn normal_view_menu_is_unchanged_by_the_upgrade_menu() {
    let area = Rect::new(0, 0, 100, 20);
    let mut app = app_for_upgrades();
    right_click(&mut app, area, 1);
    assert_eq!(
        menu_labels(&app),
        [
            "YAML",
            "Status",
            "Events",
            "Describe",
            "Composition",
            "XRD",
            "Edit",
            "Pause",
            "Reconcile"
        ]
    );
}

#[test]
fn context_menu_pads_the_longest_label_on_both_sides() {
    let area = Rect::new(0, 0, 100, 20);
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    right_click(&mut app, area, 1);
    let Some(Modal::ContextMenu {
        column, row, items, ..
    }) = &app.modal
    else {
        panic!("expected context menu");
    };
    let menu = context_menu_area_with(area, *column, *row, items);
    let inner = Block::default().borders(Borders::ALL).inner(menu);
    let widest = items.iter().map(|(_, label)| label.width()).max().unwrap();
    // One leading and one trailing space around the longest label.
    assert_eq!(usize::from(inner.width), widest + 2);
    let mut terminal = Terminal::new(TestBackend::new(100, 20)).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let buffer = terminal.backend().buffer();
    let index = items
        .iter()
        .position(|(_, label)| *label == "Review upgrade")
        .unwrap();
    let y = inner.y + index as u16;
    assert_eq!(buffer.cell((inner.right() - 1, y)).unwrap().symbol(), " ");
    assert_eq!(buffer.cell((inner.right() - 2, y)).unwrap().symbol(), "e");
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

/// Opens the upgrade view the way a user does: `:upgrade` in the command palette.
fn open_upgrade(app: &mut App) -> UiAction {
    key(app, KeyCode::Char(':'));
    for character in "upgrade".chars() {
        key(app, KeyCode::Char(character));
    }
    key(app, KeyCode::Enter)
}

#[test]
fn upgrade_command_opens_the_view() {
    let mut app = app_for_upgrades();

    // The command shows in the palette and matches by prefix.
    key(&mut app, KeyCode::Char(':'));
    key(&mut app, KeyCode::Char('u'));
    key(&mut app, KeyCode::Char('p'));
    let entries = app.palette_entries();
    assert!(entries.iter().any(|entry| entry.label == "upgrade"));
    key(&mut app, KeyCode::Esc);

    assert!(matches!(
        open_upgrade(&mut app),
        UiAction::DiscoverRevisions
    ));
    assert!(app.upgrade_view);
    assert_eq!(app.mode, InputMode::Normal);
}

#[test]
fn u_reviews_in_the_upgrade_view_exactly_like_enter_and_is_unused_outside_it() {
    let mut app = app_for_upgrades();
    assert!(matches!(key(&mut app, KeyCode::Char('u')), UiAction::None));
    assert!(app.modal.is_none() && app.status.is_empty());
    assert!(matches!(key(&mut app, KeyCode::Char('v')), UiAction::None));
    assert!(!app.upgradable_only && app.status.is_empty());

    open_upgrade(&mut app);
    with_full_revisions(&mut app);
    key(&mut app, KeyCode::Char('u'));
    let Some(Modal::UpgradeReview { plans: by_u, .. }) = app.modal.take() else {
        panic!("u opens the review");
    };
    key(&mut app, KeyCode::Enter);
    let Some(Modal::UpgradeReview {
        plans: by_enter, ..
    }) = app.modal.take()
    else {
        panic!("Enter opens the review");
    };
    assert_eq!(by_u.len(), by_enter.len());
    app.config.read_only = true;
    key(&mut app, KeyCode::Char('u'));
    assert!(app.modal.is_none() && app.status.contains("read-only"));
}

fn upgrade_view_names(app: &App) -> Vec<String> {
    let snapshot = app.snapshot.as_ref().unwrap();
    app.visible_shared()
        .iter()
        .map(|index| snapshot.nodes[*index].identity.name.clone())
        .collect()
}

#[test]
fn v_filters_the_upgrade_view_to_upgradable_rows_and_never_leaks_out_of_it() {
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    with_full_revisions(&mut app);
    let all = upgrade_view_names(&app);
    assert!(all.len() > 2);
    key(&mut app, KeyCode::Char('v'));
    assert!(app.upgradable_only);
    assert_eq!(upgrade_view_names(&app), ["old"]);
    assert!(render_to_string(&app, 120, 20).contains(" upgradable"));
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.upgrade_marked.len(), 1, "a marks only what is shown");

    key(&mut app, KeyCode::Esc);
    assert!(app.upgrade_marked.is_empty() && app.upgradable_only && app.upgrade_view);
    key(&mut app, KeyCode::Esc);
    assert!(!app.upgradable_only && app.upgrade_view);
    assert_eq!(upgrade_view_names(&app), all);
    key(&mut app, KeyCode::Char('v'));
    key(&mut app, KeyCode::Char('v'));
    assert!(!app.upgradable_only);
    key(&mut app, KeyCode::Char('v'));
    key(&mut app, KeyCode::Esc);
    key(&mut app, KeyCode::Esc);
    assert!(
        !app.upgrade_view && !app.upgradable_only,
        "leaving clears the filter"
    );
    assert_eq!(upgrade_view_names(&app), all);
    assert!(matches!(key(&mut app, KeyCode::Char('v')), UiAction::None));
    assert!(!app.upgradable_only);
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
fn executing_upgrade_inside_the_view_changes_nothing_and_u_still_reviews() {
    let mut app = app_for_upgrades();
    open_upgrade(&mut app);
    with_full_revisions(&mut app);
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.upgrade_marked.len(), 1);
    assert!(matches!(
        app.execute_palette_action(PaletteAction::OpenUpgradeView),
        UiAction::None
    ));
    assert!(app.upgrade_view);
    assert_eq!(app.upgrade_marked.len(), 1);
    assert!(matches!(key(&mut app, KeyCode::Char('u')), UiAction::None));
    assert!(matches!(app.modal, Some(Modal::UpgradeReview { .. })));
    key(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
    key(&mut app, KeyCode::Esc);
    assert!(app.upgrade_view && app.upgrade_marked.is_empty());
    key(&mut app, KeyCode::Esc);
    assert!(!app.upgrade_view);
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

fn ns_header_text(app: &App, width: u16) -> String {
    let buffer = header_buffer(app, width);
    (0..width).map(|x| buffer[(x, 0)].symbol()).collect()
}

#[test]
fn header_shows_namespace_badge() {
    let app = header_app(Some("prod"), true);
    let text = ns_header_text(&app, 100);
    assert!(text.contains("Root/root  ns:prod [read-only]"), "{text}");

    let app = header_app(None, false);
    let text = ns_header_text(&app, 100);
    assert!(text.contains("ns:<cluster>"), "{text}");
    assert!(!text.contains("read-only"), "{text}");

    let app = header_app(Some("prod"), true);
    let text = ns_header_text(&app, 40);
    assert!(!text.contains("ns:"), "{text}");
    assert!(text.contains("[read-only]"), "{text}");

    let mut app = header_app(Some("prod"), false);
    app.snapshot = None;
    assert!(!ns_header_text(&app, 100).contains("ns:"));
}

#[test]
fn header_namespace_falls_back_to_cli_before_the_first_snapshot() {
    let mut app = header_app(Some("prod"), false);
    app.snapshot = None;
    app.trace_namespace = Some("requested".into());
    assert!(ns_header_text(&app, 100).contains("ns:requested"));

    let interstitial = render_to_string(&app, 100, 20);
    let first_row = interstitial.lines().next().unwrap();
    assert!(first_row.contains("ns:requested"), "{first_row}");
    assert!(interstitial.contains("Waiting for the first complete trace"));

    app.trace_namespace = None;
    let interstitial = render_to_string(&app, 100, 20);
    assert!(!interstitial.lines().next().unwrap().contains("ns:"));
}

#[test]
fn header_namespace_prefers_the_snapshot_over_cli() {
    let mut app = header_app(Some("prod"), false);
    app.trace_namespace = Some("requested".into());
    let text = ns_header_text(&app, 100);
    assert!(text.contains("ns:prod"), "{text}");
    assert!(!text.contains("requested"), "{text}");

    let mut app = header_app(None, false);
    app.trace_namespace = Some("requested".into());
    assert!(ns_header_text(&app, 100).contains("ns:<cluster>"));
}

#[test]
fn header_resource_is_bold_default_foreground_and_leaves_box_titles_teal() {
    let app = header_app(Some("prod"), true);
    let buffer = header_buffer(&app, 100);
    let palette = &app.theme.palette;
    let resource = &buffer[(1, 0)];
    assert_eq!(resource.fg, Color::Reset);
    assert_ne!(resource.fg, palette.teal());
    assert!(resource.modifier.contains(Modifier::BOLD));
    assert_eq!(buffer[(15, 0)].fg, palette.mauve());
    assert_eq!(app.theme.title().fg, Some(palette.teal()));
}

#[test]
fn header_namespace_badge_without_colors_keeps_prefix() {
    let mut app = header_app(Some("prod"), true);
    app.theme.colors_enabled = false;
    assert!(ns_header_text(&app, 100).contains("ns:prod"));
}

#[test]
fn sync_indicator_reflects_trace_state() {
    let mut app = app();
    assert_eq!(sync_indicator(&app).unwrap().0, "●");
    assert_eq!(sync_indicator(&app).unwrap().1, "live");
    assert!(render_to_string(&app, 100, 20).contains("● live"));

    app.loading = true;
    app.spinner_frame = 1;
    let (glyph, label, _) = sync_indicator(&app).unwrap();
    assert_eq!((glyph, label), ("⣽", "live"));
    app.spinner_frame = 2;
    assert_eq!(sync_indicator(&app).unwrap().0, "⣻");
    assert!(render_to_string(&app, 100, 20).contains("⣻ live"));
    app.loading = false;

    app.paused = true;
    assert_eq!(sync_indicator(&app).unwrap().1, "paused");
    app.paused = false;
    app.cli.no_watch = true;
    assert_eq!(sync_indicator(&app).unwrap().1, "static");
    app.cli.no_watch = false;

    app.trace_failed = true;
    assert_eq!(sync_indicator(&app).unwrap().1, "stale");
    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"}}}"#,
        )
        .unwrap(),
    );
    assert_eq!(sync_indicator(&app).unwrap().1, "live");
}

#[test]
fn sync_indicator_shows_syncing_before_first_snapshot_and_hides_when_missing() {
    let cli = Cli::parse_from(["xpdelve", "Root/root"]);
    let config = Config::default();
    let theme = Theme::resolve_for_mode(
        &config.skin,
        crate::config::ColorMode::Always,
        false,
        Some(terminal_colorsaurus::ThemeMode::Dark),
    )
    .unwrap();
    let mut app = App::new(
        "Root/root".into(),
        config,
        config::default_path(),
        &cli,
        theme,
    );
    app.loading = true;
    assert_eq!(sync_indicator(&app).unwrap().1, "syncing");
    app.apply_resource_not_found();
    assert!(sync_indicator(&app).is_none());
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
fn sync_indicator_replaces_the_activity_and_paused_tags_and_status_survives_refresh() {
    let mut app = app();
    app.loading = true;
    app.paused = true;
    app.status = "Deleted Child/child succeeded".into();
    let rendered = render_to_string(&app, 100, 20);
    assert!(!rendered.contains("[refreshing]"));
    assert!(!rendered.contains("[paused]"));
    assert_eq!(sync_indicator(&app).unwrap().1, "paused");
    let status_row = rendered
        .lines()
        .find(|line| line.contains("Deleted Child/child succeeded"))
        .unwrap();
    assert!(status_row.contains("paused"));
}

#[test]
fn status_is_empty_at_startup_and_after_the_first_snapshot() {
    let cli = Cli::parse_from(["xpdelve", "Root/root"]);
    let config = Config::default();
    let theme = Theme::resolve_for_mode(
        &config.skin,
        crate::config::ColorMode::Always,
        false,
        Some(terminal_colorsaurus::ThemeMode::Dark),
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
    app.status = super::state::ACTION_IN_PROGRESS.into();
    assert!(app.finish_action(
        &ActionKind::Yaml(root_identity()),
        None,
        Ok(Some("a: b\n".into()))
    ));
    assert!(app.status.is_empty());
    assert!(app.modal.is_some());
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

fn header_text(app: &App, width: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, 1)).unwrap();
    terminal
        .draw(|frame| render_header(frame, frame.area(), app))
        .unwrap();
    terminal.backend().to_string()
}

fn release(version: &str) -> crate::update::Release {
    crate::update::Release {
        version: version.into(),
        url: format!("https://github.com/allanyung/xpdelve/releases/tag/v{version}"),
    }
}

#[test]
fn header_advertises_only_a_newer_release() {
    let mut app = app();
    assert!(!header_text(&app, 100).contains("available"));
    app.latest_release = Some(release(env!("CARGO_PKG_VERSION")));
    assert!(!header_text(&app, 100).contains("available"));
    app.latest_release = Some(release("999.0.0"));
    let header = header_text(&app, 100);
    assert!(header.contains("v999.0.0 available · xpdelve v"));
    app.config.ui.ascii = true;
    assert!(header_text(&app, 100).contains("v999.0.0 available | xpdelve v"));
}

#[test]
fn header_drops_the_update_notice_before_squeezing_the_resource() {
    let mut app = app();
    app.latest_release = Some(release("999.0.0"));
    let header = header_text(&app, 40);
    assert!(!header.contains("available"));
    assert!(header.contains("Root/root"));
    assert!(header.contains("xpdelve v"));
}

#[test]
#[ignore = "timing benchmark; run with --release -- --ignored --nocapture"]
fn draw_timing_on_large_snapshot() {
    fn time_draws(label: &str, app: &mut App, terminal: &mut Terminal<TestBackend>) {
        crate::test_support::bench_avg(label, 20, || {
            terminal
                .draw(|frame| {
                    app.clamp_tree_horizontal_scroll(frame.area());
                    render(frame, app);
                })
                .unwrap();
        });
        println!(
            "  visible {}, h-scroll {}",
            app.visible_shared().len(),
            app.resource_horizontal_scroll
        );
    }

    let root = crate::test_support::synthetic_trace(5, 7, true);
    let mut app = app();
    app.apply_snapshot(Snapshot::parse(&serde_json::to_vec(&root).unwrap()).unwrap());
    println!("nodes: {}", app.snapshot.as_ref().unwrap().nodes.len());
    let mut terminal = Terminal::new(TestBackend::new(200, 50)).unwrap();

    time_draws("no filter", &mut app, &mut terminal);

    app.filter = "res-1".into();
    app.set_selection(0);
    time_draws("text filter", &mut app, &mut terminal);
    app.filter.clear();
    app.set_selection(0);

    app.show_logical_name = true;
    app.show_external_name = true;
    app.show_management_policies = true;
    app.config.extra_columns = (0..12)
        .map(|kind| {
            let columns = (0..4)
                .map(|column| crate::config::ExtraColumnConfig {
                    name: format!("EXTRA{column}"),
                    path: "/metadata/annotations/crossplane.io~1external-name".into(),
                    width: (column % 2 == 0).then_some(40),
                })
                .collect();
            (format!("Kind{kind}.example.io"), columns)
        })
        .collect();
    app.resource_horizontal_scroll = 60;
    time_draws("horizontal scroll", &mut app, &mut terminal);
    app.config.extra_columns.clear();
    app.show_logical_name = false;
    app.show_external_name = false;
    app.show_management_policies = false;
    app.resource_horizontal_scroll = 0;

    app.upgrade_view = true;
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(
        (0..12)
            .flat_map(|kind| {
                let name = format!("Kind{kind}");
                let composition = format!("comp-{kind}");
                [
                    revision(&format!("comp-{kind}-1"), &composition, 1, &name),
                    revision(&format!("comp-{kind}-2"), &composition, 2, &name),
                ]
            })
            .collect(),
    ));
    time_draws("upgrade view", &mut app, &mut terminal);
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
fn upgrade_projection_cache_follows_revision_changes() {
    let mut app = app_for_upgrades();
    assert_eq!(app.upgrade_available_count(), 1);
    let identity = app.snapshot.as_ref().unwrap().nodes[0].identity.clone();
    app.revisions.mark_pending(identity.clone(), "db-3".into());
    assert_eq!(app.upgrade_available_count(), 0);
    app.revisions.clear_pending(&identity);
    assert_eq!(app.upgrade_available_count(), 1);
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::default());
    assert_eq!(app.upgrade_available_count(), 0);
}

#[test]
fn upgrade_projection_cache_drops_a_replaced_snapshot() {
    let mut app = app_for_upgrades();
    assert_eq!(app.upgrade_available_count(), 1);
    app.apply_snapshot(
        Snapshot::parse(
            br#"{"object":{"apiVersion":"v1","kind":"Plain","metadata":{"name":"plain"}}}"#,
        )
        .unwrap(),
    );
    assert_eq!(app.upgrade_available_count(), 0);
}

const PLAN_AREA: Rect = Rect::new(0, 0, 100, 16);

type Mutation = (&'static str, fn(&mut App));

fn cached_plan(app: &App, area: Rect) -> Arc<TablePlan> {
    tree_table_plan(app, area, &app.visible_shared()).unwrap()
}

#[test]
fn plan_cache_reuses_the_plan_while_inputs_are_unchanged() {
    let app = app();
    assert!(Arc::ptr_eq(
        &cached_plan(&app, PLAN_AREA),
        &cached_plan(&app, PLAN_AREA)
    ));
    assert!(Arc::ptr_eq(&app.visible_shared(), &app.visible_shared()));
}

#[test]
fn plan_cache_rebuilds_when_any_plan_input_changes() {
    let mutations: [Mutation; 8] = [
        ("checkboxes", |app| {
            let identity = app.selected_node().unwrap().identity.clone();
            app.marked.insert(identity, None);
        }),
        ("logical name", |app| app.show_logical_name = true),
        ("external name", |app| app.show_external_name = true),
        ("management policies", |app| {
            app.show_management_policies = true;
        }),
        ("short", |app| app.config.ui.short = true),
        ("ascii", |app| app.config.ui.ascii = true),
        ("upgrade view", |app| app.upgrade_view = true),
        ("extra columns", |app| {
            app.config.extra_columns = toml::from_str::<Config>(
                "[[extra_columns.Root]]\nname = \"VALUE\"\npath = \"/status/value\"\n",
            )
            .unwrap()
            .extra_columns;
        }),
    ];
    for (name, mutate) in mutations {
        let mut app = app();
        let before = cached_plan(&app, PLAN_AREA);
        mutate(&mut app);
        let after = cached_plan(&app, PLAN_AREA);
        assert!(!Arc::ptr_eq(&before, &after), "{name} did not rebuild");
        assert!(Arc::ptr_eq(&after, &cached_plan(&app, PLAN_AREA)));
    }

    let app = app();
    let before = cached_plan(&app, PLAN_AREA);
    assert!(!Arc::ptr_eq(
        &before,
        &cached_plan(&app, Rect::new(0, 0, 80, 16))
    ));
}

#[test]
fn visible_cache_rebuilds_when_any_visibility_input_changes() {
    let mutations: [Mutation; 5] = [
        ("filter", |app| app.filter = "child".into()),
        ("kind", |app| {
            app.kind_filter = Some(resource_kind("", "Child"));
        }),
        ("health", |app| app.health_filter = HealthFilter::Unhealthy),
        ("collapse", |app| {
            let identity = app.selected_node().unwrap().identity.clone();
            app.collapsed.insert(identity);
        }),
        ("exclusions", |app| {
            app.excluded_kinds.insert(resource_kind("", "Child"));
        }),
    ];
    for (name, mutate) in mutations {
        let mut app = app();
        let before = app.visible_shared();
        mutate(&mut app);
        let after = app.visible_shared();
        assert!(!Arc::ptr_eq(&before, &after), "{name} did not rebuild");
        assert!(Arc::ptr_eq(&after, &app.visible_shared()));
    }
}

#[test]
fn plan_cache_rebuilds_when_the_visible_rows_change() {
    let mut app = app();
    let before = cached_plan(&app, PLAN_AREA);
    app.filter = "child".into();
    assert!(!Arc::ptr_eq(&before, &cached_plan(&app, PLAN_AREA)));
}

#[test]
fn contains_lowercase_matches_lowercasing_the_haystack() {
    for (haystack, needle) in [
        ("Root/Child  True", "child"),
        ("Root/Child", "missing"),
        ("Root", ""),
        ("Ünïcode/Row", "ünï"),
        ("Root/Row", "ünï"),
        ("İstanbul", "i̇stanbul"),
    ] {
        assert_eq!(
            contains_lowercase(haystack, needle),
            haystack.to_lowercase().contains(needle),
            "{haystack:?} / {needle:?}"
        );
    }
}

mod inspector_tests {
    use super::*;
    use crate::app::inspector::{HeaderRow, Tone, inspector_header};
    use crate::inspect::{
        CompositionView, DefinitionView, FieldRow, FunctionHealth, Inspection, PipelineStep,
        RevisionPin, Section, VersionView,
    };
    use crate::model::Health;

    const COMPOSITE: &[u8] = br#"{"object":{"apiVersion":"v1","kind":"Root","metadata":{"name":"root"},"spec":{"compositionRef":{"name":"comp"}}},"children":[{"object":{"apiVersion":"v1","kind":"Child","metadata":{"name":"child"}}}]}"#;

    fn composite_app() -> App {
        let mut app = app();
        app.apply_snapshot(Snapshot::parse(COMPOSITE).unwrap());
        app
    }

    fn sample_inspection() -> Inspection {
        Inspection {
            composition: Section::Loaded(CompositionView {
                name: "comp".into(),
                mode: Some("Pipeline".into()),
                pinned: Some(RevisionPin { number: 4 }),
                latest_number: Some(6),
                pipeline: vec![
                    PipelineStep {
                        function: "fn-render".into(),
                        health: Section::Loaded(FunctionHealth {
                            healthy: Some(true),
                        }),
                    },
                    PipelineStep {
                        function: "fn-ready".into(),
                        health: Section::Unavailable("forbidden".into()),
                    },
                ],
                source_kind: "CompositionRevision".into(),
                source_yaml: "apiVersion: apiextensions.crossplane.io/v1\nkind: CompositionRevision\nmetadata:\n  name: comp-abc\nspec:\n  pipeline:\n  - functionRef:\n      name: fn-render\n    step: render\n  - functionRef:\n      name: fn-ready\n    step: ready\n".into(),
            }),
            definition: Section::Loaded(DefinitionView {
                group: "example.org".into(),
                kind: "XThing".into(),
                claim_kind: Some("Thing".into()),
                versions: vec![VersionView {
                    name: "v1".into(),
                    served: true,
                    referenceable: true,
                    fields: vec![
                        FieldRow {
                            depth: 0,
                            name: "spec".into(),
                            ty: "object".into(),
                            required: true,
                        },
                        FieldRow {
                            depth: 1,
                            name: "size".into(),
                            ty: "integer".into(),
                            required: false,
                        },
                    ],
                }],
            }),
        }
    }

    fn open(app: &mut App, tab: InspectorTab) -> UiAction {
        let code = match tab {
            InspectorTab::Composition => KeyCode::Char('i'),
            InspectorTab::Xrd => KeyCode::Char('I'),
        };
        key(app, code)
    }

    fn inspector_tab(app: &App) -> InspectorTab {
        let Some(Modal::Inspector { tab, .. }) = &app.modal else {
            panic!("expected inspector");
        };
        *tab
    }

    fn inspector_content(app: &App) -> String {
        let Some(Modal::Inspector { content, .. }) = &app.modal else {
            panic!("expected inspector");
        };
        let text: &str = content;
        text.to_owned()
    }

    #[test]
    fn i_and_shift_i_open_the_inspector_on_the_matching_tab() {
        for (tab, character) in [(InspectorTab::Composition, 'i'), (InspectorTab::Xrd, 'I')] {
            let mut app = composite_app();
            let action = key(&mut app, KeyCode::Char(character));
            assert!(matches!(action, UiAction::Inspect(_)));
            assert_eq!(inspector_tab(&app), tab);
            assert!(matches!(
                &app.modal,
                Some(Modal::Inspector {
                    load: InspectorLoad::Loading,
                    ..
                })
            ));
        }
        let mut app = composite_app();
        let action = shift(&mut app, 'I', DEFAULT_AREA);
        assert!(matches!(action, UiAction::Inspect(_)));
        assert_eq!(inspector_tab(&app), InspectorTab::Xrd);
    }

    #[test]
    fn inspector_keys_on_a_non_composite_report_and_open_nothing() {
        let mut app = app();
        assert!(matches!(key(&mut app, KeyCode::Char('i')), UiAction::None));
        assert!(app.modal.is_none());
        assert!(app.status.contains("not a composite or claim"));
        app.status.clear();
        assert!(matches!(key(&mut app, KeyCode::Char('I')), UiAction::None));
        assert!(app.modal.is_none());
        assert!(app.status.contains("not a composite or claim"));
    }

    #[test]
    fn tab_keys_switch_tabs_without_refetching_and_reset_scroll_and_search() {
        let mut app = composite_app();
        open(&mut app, InspectorTab::Composition);
        app.apply_inspection(app.inspector_generation, Ok(sample_inspection()));
        if let Some(Modal::Inspector { state, .. }) = &mut app.modal {
            state.vertical_scroll = 3;
            state.query = "pipe".into();
        }

        assert!(matches!(key(&mut app, KeyCode::Tab), UiAction::None));
        assert_eq!(inspector_tab(&app), InspectorTab::Xrd);
        let Some(Modal::Inspector { state, load, .. }) = &app.modal else {
            panic!("expected inspector");
        };
        assert_eq!(state.vertical_scroll, 0);
        assert!(state.query.is_empty());
        assert!(matches!(load, InspectorLoad::Loaded(_)));

        key(&mut app, KeyCode::BackTab);
        assert_eq!(inspector_tab(&app), InspectorTab::Composition);
        key(&mut app, KeyCode::Char('I'));
        assert_eq!(inspector_tab(&app), InspectorTab::Xrd);
        key(&mut app, KeyCode::Char('i'));
        assert_eq!(inspector_tab(&app), InspectorTab::Composition);
        key(&mut app, KeyCode::Esc);
        assert!(app.modal.is_none());
    }

    #[test]
    fn typing_i_into_the_inspector_search_does_not_switch_tabs() {
        let mut app = composite_app();
        open(&mut app, InspectorTab::Xrd);
        key(&mut app, KeyCode::Char('/'));
        key(&mut app, KeyCode::Char('i'));
        assert_eq!(inspector_tab(&app), InspectorTab::Xrd);
        let Some(Modal::Inspector { state, .. }) = &app.modal else {
            panic!("expected inspector");
        };
        assert_eq!(state.search_input.as_deref(), Some("i"));
    }

    #[test]
    fn inspector_scrollbar_sits_on_the_content_panel_border_only() {
        let screen = Rect::new(0, 0, 80, 24);
        let mut app = composite_app();
        open(&mut app, InspectorTab::Composition);
        let mut inspection = sample_inspection();
        if let Section::Loaded(view) = &mut inspection.composition {
            view.source_yaml = (0..80)
                .map(|index| format!("key{index}: value\n"))
                .collect();
        }
        app.apply_inspection(app.inspector_generation, Ok(inspection));
        let Some(Modal::Inspector { load, .. }) = &app.modal else {
            panic!("expected inspector");
        };
        let summary_rows = inspector_header(load, InspectorTab::Composition, IDENTITY)
            .rows
            .len();
        let layout = ContentLayout::new(screen, ContentKind::Inspector, summary_rows);
        let summary = layout.summary.expect("summary panel");
        let x = screen.width - 1;
        let max = text_max_scroll(app.modal.as_ref().unwrap(), layout.body);
        assert!(max > 2);

        for (ascii, thumb) in [(false, '┃'), (true, '#')] {
            let columns = [0, max / 2, max].map(|scroll| {
                set_text_scroll(app.modal.as_mut().unwrap(), scroll);
                let rows = modal_rows(&app, app.modal.as_ref().unwrap(), screen, screen, ascii);
                let outside = column_symbols(&rows, x, 0, screen.height);
                for (y, symbol) in outside.iter().enumerate() {
                    let y = u16::try_from(y).unwrap();
                    if y < layout.body.y || y >= layout.body.y + layout.body.height {
                        assert_ne!(*symbol, thumb, "row {y}");
                    }
                }
                let summary_column = column_symbols(&rows, x, summary.y + 1, summary.height - 2);
                assert!(summary_column.iter().all(|symbol| *symbol == '│'));
                column_symbols(&rows, x, layout.body.y, layout.body.height)
            });
            assert_thumb_progression(&columns[0], &columns[1], &columns[2], thumb);
        }
    }

    #[test]
    fn stale_or_orphaned_inspector_results_are_dropped() {
        let mut app = composite_app();
        open(&mut app, InspectorTab::Composition);
        let stale = app.inspector_generation;
        key(&mut app, KeyCode::Esc);
        open(&mut app, InspectorTab::Composition);
        assert_ne!(stale, app.inspector_generation);

        app.apply_inspection(stale, Ok(sample_inspection()));
        assert!(matches!(
            &app.modal,
            Some(Modal::Inspector {
                load: InspectorLoad::Loading,
                ..
            })
        ));

        key(&mut app, KeyCode::Esc);
        app.apply_inspection(app.inspector_generation, Ok(sample_inspection()));
        assert!(app.modal.is_none());

        app.modal = Some(Modal::text("other", "text", ContentKind::Describe));
        app.apply_inspection(app.inspector_generation, Ok(sample_inspection()));
        assert!(matches!(&app.modal, Some(Modal::Text { .. })));
    }

    fn loaded(inspection: Inspection) -> InspectorLoad {
        InspectorLoad::Loaded(Box::new(inspection))
    }

    const IDENTITY: &str = "Root/root";

    fn header_of(inspection: Inspection, tab: InspectorTab) -> Vec<HeaderRow> {
        inspector_header(&loaded(inspection), tab, IDENTITY).rows
    }

    fn occurrences(rendered: &str, needle: &str) -> usize {
        rendered.matches(needle).count()
    }

    fn composition_view() -> CompositionView {
        let Section::Loaded(view) = sample_inspection().composition else {
            unreachable!()
        };
        view
    }

    fn inspection_with(view: CompositionView) -> Inspection {
        Inspection {
            composition: Section::Loaded(view),
            definition: sample_inspection().definition,
        }
    }

    fn row_value(row: &HeaderRow) -> String {
        row.spans.iter().map(|(text, _)| text.as_str()).collect()
    }

    fn step(function: &str, healthy: Option<bool>) -> PipelineStep {
        PipelineStep {
            function: function.into(),
            health: Section::Loaded(FunctionHealth { healthy }),
        }
    }

    #[test]
    fn composition_header_lists_fields_with_a_warning_lag_marker() {
        let rows = header_of(sample_inspection(), InspectorTab::Composition);
        let labels: Vec<_> = rows.iter().map(|row| row.label).collect();
        assert_eq!(
            labels,
            ["Resource", "Name", "Mode", "Pinned", "Functions", ""]
        );
        assert_eq!(row_value(&rows[0]), IDENTITY);
        assert_eq!(row_value(&rows[1]), "comp");
        assert_eq!(row_value(&rows[2]), "Pipeline");
        assert_eq!(
            rows[3].spans,
            [
                ("revision 4 ".to_owned(), Tone::Revision),
                ("(2 behind latest 6)".to_owned(), Tone::Lag),
            ]
        );
        assert_eq!(row_value(&rows[4]), "fn-render  healthy");
        assert_eq!(rows[4].spans[0].1, Tone::Function);
        assert_eq!(rows[4].spans[2].1, Tone::Healthy);
        assert_eq!(row_value(&rows[5]), "fn-ready  unavailable: forbidden");
        assert_eq!(rows[5].spans[2].1, Tone::Subtle);
    }

    #[test]
    fn composition_header_covers_current_unpinned_and_health_tones() {
        let mut view = composition_view();
        view.latest_number = Some(4);
        view.pipeline = vec![step("fn-a", Some(false)), step("fn-b", None)];
        let rows = header_of(inspection_with(view.clone()), InspectorTab::Composition);
        assert_eq!(row_value(&rows[3]), "revision 4 (current)");
        assert_eq!(rows[3].spans[1], ("(current)".into(), Tone::Current));
        assert_eq!(rows[4].spans[2], ("unhealthy".into(), Tone::Unhealthy));
        assert_eq!(rows[5].spans[2], ("unknown".into(), Tone::Subtle));

        view.pinned = None;
        view.pipeline.clear();
        let rows = header_of(inspection_with(view), InspectorTab::Composition);
        assert_eq!(row_value(&rows[3]), "not pinned");
        assert_eq!(rows.len(), 4);
    }

    #[test]
    fn composition_header_dedupes_functions_and_caps_them_with_a_more_row() {
        let mut view = composition_view();
        view.pipeline = (0..6)
            .map(|index| step(&format!("fn-{index}"), Some(true)))
            .collect();
        view.pipeline.push(step("fn-0", Some(true)));
        let rows = header_of(inspection_with(view.clone()), InspectorTab::Composition);
        assert_eq!(rows.len(), 8);
        assert_eq!(rows[4].label, "Functions");
        assert!(rows[5..].iter().all(|row| row.label.is_empty()));
        assert_eq!(row_value(&rows[6]), "fn-2  healthy");
        assert_eq!(row_value(&rows[7]), "+3 more");
        assert_eq!(rows[7].spans[0].1, Tone::Subtle);

        view.pipeline.truncate(4);
        let rows = header_of(inspection_with(view), InspectorTab::Composition);
        assert_eq!(rows.len(), 8);
        assert_eq!(row_value(&rows[7]), "fn-3  healthy");
    }

    #[test]
    fn xrd_header_lists_resource_group_kind_and_claim_without_versions() {
        let rows = header_of(sample_inspection(), InspectorTab::Xrd);
        let labels: Vec<_> = rows.iter().map(|row| row.label).collect();
        assert_eq!(labels, ["Resource", "Group", "Kind", "Claim kind"]);
        assert_eq!(row_value(&rows[0]), IDENTITY);
        assert_eq!(row_value(&rows[1]), "example.org");
        assert_eq!(row_value(&rows[3]), "Thing");

        let Section::Loaded(mut definition) = sample_inspection().definition else {
            unreachable!()
        };
        definition.claim_kind = None;
        let rows = header_of(
            Inspection {
                composition: sample_inspection().composition,
                definition: Section::Loaded(definition),
            },
            InspectorTab::Xrd,
        );
        let labels: Vec<_> = rows.iter().map(|row| row.label).collect();
        assert_eq!(labels, ["Resource", "Group", "Kind"]);
    }

    #[test]
    fn resource_is_the_first_row_on_both_tabs() {
        for tab in InspectorTab::ALL {
            let rows = header_of(sample_inspection(), tab);
            assert_eq!(rows[0].label, "Resource", "{tab:?}");
            assert_eq!(row_value(&rows[0]), IDENTITY, "{tab:?}");
        }
        let hostile = inspector_header(
            &loaded(sample_inspection()),
            InspectorTab::Composition,
            "Root/a\u{1b}[31mb",
        );
        assert!(!row_value(&hostile.rows[0]).contains('\u{1b}'));
    }

    #[test]
    fn header_row_counts_match_the_layout_assumptions() {
        let app = loaded_app(InspectorTab::Composition);
        assert_eq!(app.modal.as_ref().unwrap().header_rows(), 6);
        let app = loaded_app(InspectorTab::Xrd);
        assert_eq!(app.modal.as_ref().unwrap().header_rows(), 4);
    }

    fn unavailable_inspection() -> Inspection {
        Inspection {
            composition: Section::Unavailable("forbidden".into()),
            definition: Section::Unavailable("not found".into()),
        }
    }

    #[test]
    fn unloaded_and_unavailable_states_have_a_resource_only_header() {
        let states = [
            (InspectorLoad::Loading, InspectorTab::Composition, "Loading"),
            (InspectorLoad::Loading, InspectorTab::Xrd, "Loading"),
            (
                InspectorLoad::Failed("boom".into()),
                InspectorTab::Composition,
                "Error",
            ),
            (
                InspectorLoad::Failed("boom".into()),
                InspectorTab::Xrd,
                "Error",
            ),
            (
                loaded(unavailable_inspection()),
                InspectorTab::Composition,
                "Composition",
            ),
            (
                loaded(unavailable_inspection()),
                InspectorTab::Xrd,
                "Fields",
            ),
        ];
        for (load, tab, title) in states {
            let header = inspector_header(&load, tab, IDENTITY);
            assert_eq!(header.content_title, title, "{tab:?}");
            assert_eq!(header.rows.len(), 1, "{tab:?}");
            assert_eq!(header.rows[0].label, "Resource");
            assert_eq!(row_value(&header.rows[0]), IDENTITY);
        }
    }

    fn buffer_at(app: &App, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn assert_two_panels(app: &App, content_title: &str, body: &str) {
        let buffer = buffer_at(app, 100, 24);
        let rendered = render_to_string(app, 100, 24);
        assert_eq!(top_border_rows(&buffer), [0, 3], "{rendered}");
        let summary_title = row_text(&buffer, 0);
        assert!(
            summary_title.contains("Composition │ XRD   Tab:switch"),
            "{summary_title}"
        );
        assert!(!summary_title.contains("Root/root"), "{summary_title}");
        assert!(row_text(&buffer, 1).contains("Resource    Root/root"));
        assert_eq!(symbol(&buffer, 0, 2), "╰");
        let content = row_text(&buffer, 3);
        assert!(content.contains(content_title), "{content}");
        assert!(!content.contains("Tab:switch"), "{content}");
        assert!(row_text(&buffer, 4).contains(body), "{rendered}");
        assert_eq!(occurrences(&rendered, "Root/root"), 1, "{rendered}");
        assert_eq!(symbol(&buffer, 0, 22), "╰");
        assert!(row_text(&buffer, 23).contains("drag:copy"));
    }

    #[test]
    fn freshly_opened_inspector_draws_the_two_panel_layout_on_the_first_frame() {
        for tab in InspectorTab::ALL {
            let mut app = composite_app();
            open(&mut app, tab);
            assert_two_panels(&app, "Loading", "Loading…");

            let loading = buffer_at(&app, 100, 24);
            let summary_border = top_border_rows(&loading)[0];
            let mut loaded = app;
            loaded.apply_inspection(loaded.inspector_generation, Ok(sample_inspection()));
            let loaded_buffer = buffer_at(&loaded, 100, 24);
            let loaded_borders = top_border_rows(&loaded_buffer);
            assert_eq!(loaded_borders.len(), 2, "{tab:?}");
            assert_eq!(loaded_borders[0], summary_border, "{tab:?}");
            assert_eq!(top_border_rows(&loading).len(), 2, "{tab:?}");
        }
    }

    #[test]
    fn loading_failed_and_unavailable_states_share_the_same_panel_rows() {
        let mut app = composite_app();
        open(&mut app, InspectorTab::Composition);
        let loading = top_border_rows(&buffer_at(&app, 100, 24));
        app.apply_inspection(app.inspector_generation, Err("boom".into()));
        let failed = top_border_rows(&buffer_at(&app, 100, 24));
        open(&mut app, InspectorTab::Xrd);
        app.apply_inspection(app.inspector_generation, Ok(unavailable_inspection()));
        let unavailable = top_border_rows(&buffer_at(&app, 100, 24));
        assert_eq!(loading, [0, 3]);
        assert_eq!(failed, loading);
        assert_eq!(unavailable, loading);
    }

    #[test]
    fn failed_inspector_keeps_the_two_panels_and_shows_the_sanitized_error() {
        let mut app = composite_app();
        open(&mut app, InspectorTab::Xrd);
        app.apply_inspection(app.inspector_generation, Err("boom\u{1b}[31m!".into()));
        assert_two_panels(&app, "Error", "Could not load: boom");
        let rendered = render_to_string(&app, 100, 24);
        assert!(!rendered.contains('\u{1b}'), "{rendered}");
    }

    #[test]
    fn unavailable_section_keeps_the_two_panels_with_the_reason_in_the_body() {
        for (tab, title, body) in [
            (
                InspectorTab::Composition,
                "Composition",
                "not available (forbidden)",
            ),
            (InspectorTab::Xrd, "Fields", "not available (not found)"),
        ] {
            let mut app = composite_app();
            open(&mut app, tab);
            app.apply_inspection(app.inspector_generation, Ok(unavailable_inspection()));
            assert_two_panels(&app, title, body);
        }
    }

    #[test]
    fn every_inspector_state_reports_at_least_the_resource_row() {
        let mut app = composite_app();
        open(&mut app, InspectorTab::Composition);
        assert_eq!(app.modal.as_ref().unwrap().header_rows(), 1);
        app.apply_inspection(app.inspector_generation, Err("boom".into()));
        assert_eq!(app.modal.as_ref().unwrap().header_rows(), 1);
        app.apply_inspection(app.inspector_generation, Ok(unavailable_inspection()));
        assert_eq!(app.modal.as_ref().unwrap().header_rows(), 1);
    }

    #[test]
    fn loading_inspector_hides_the_summary_only_on_short_terminals() {
        let mut app = composite_app();
        open(&mut app, InspectorTab::Composition);
        for height in [9, 10] {
            let buffer = buffer_at(&app, 100, height);
            let title = row_text(&buffer, 0);
            assert_eq!(top_border_rows(&buffer), [0], "{height}");
            assert!(title.contains("Root/root — "), "{title}");
            assert_eq!(
                occurrences(&render_to_string(&app, 100, height), "Root/root"),
                1
            );
        }
        let buffer = buffer_at(&app, 100, 11);
        assert_eq!(top_border_rows(&buffer), [0, 3]);
    }

    #[test]
    fn header_lines_pad_labels_to_twelve_columns_and_truncate_values() {
        let theme = app().theme;
        let rows = header_of(sample_inspection(), InspectorTab::Composition);
        let lines = header_lines(&rows, 60, &theme);
        assert_eq!(lines.len(), rows.len());
        assert_eq!(lines[0].spans[0].content, "Resource    ");
        assert_eq!(lines[2].spans[0].content, "Mode        ");
        assert_eq!(lines[5].spans[0].content, "            ");
        assert_eq!(lines[0].spans[0].style, theme.subtle());
        assert_eq!(lines[3].spans[2].style, theme.warning());
        assert_eq!(lines[4].spans[3].style, theme.health(Health::Healthy));

        let narrow = header_lines(&rows, 20, &theme);
        let text: String = narrow[4].spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text.chars().count(), 20);
        assert!(text.ends_with('…'), "{text}");
    }

    #[test]
    fn long_resource_identity_is_cut_with_an_ellipsis() {
        let theme = app().theme;
        let long = format!("Root/{}", "x".repeat(200));
        let header = inspector_header(
            &loaded(sample_inspection()),
            InspectorTab::Composition,
            &long,
        );
        let lines = header_lines(&header.rows, 60, &theme);
        let text: String = lines[0].spans.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(text.chars().count(), 60);
        assert!(text.starts_with("Resource    Root/xxx"), "{text}");
        assert!(text.ends_with('…'), "{text}");
    }

    #[test]
    fn composition_tab_renders_a_pinned_header_above_the_yaml_body() {
        let app = loaded_app(InspectorTab::Composition);
        let buffer = title_buffer(&app, 120);
        let yaml = row_of(&buffer, "kind: CompositionRevision");
        assert_eq!(row_of(&buffer, "Resource    Root/root"), 1);
        assert_eq!(row_of(&buffer, "Name        comp"), 2);
        assert!(row_of(&buffer, "Pinned") < yaml);
        let rendered = render_to_string(&app, 120, 24);
        assert!(!rendered.contains("Source     "), "{rendered}");
        assert!(
            rendered.contains("revision 4 (2 behind latest 6)"),
            "{rendered}"
        );
        assert!(rendered.contains("fn-render  healthy"), "{rendered}");
        assert!(rendered.contains("fn-ready  unavailable: forbidden"));
        assert!(rendered.contains("  - functionRef:"));
        assert!(rendered.contains("Tab:switch"));
    }

    #[test]
    fn header_styles_labels_dim_and_values_by_tone() {
        let theme = app().theme;
        let buffer = title_buffer(&loaded_app(InspectorTab::Composition), 120);
        let label = cell_at(&buffer, row_of(&buffer, "Mode"), "Mode");
        assert_eq!(label.fg, theme.subtle().fg.unwrap());
        let lag = cell_at(&buffer, row_of(&buffer, "2 behind"), "2 behind");
        assert_eq!(lag.fg, theme.warning().fg.unwrap());
        let pin = cell_at(&buffer, row_of(&buffer, "Pinned"), "revision 4");
        assert_ne!(pin.fg, theme.warning().fg.unwrap());
        let healthy = cell_at(&buffer, row_of(&buffer, "fn-render  healthy"), "healthy");
        assert_eq!(healthy.fg, theme.palette.green());
    }

    fn fg_of(buffer: &Buffer, needle: &str) -> ratatui::style::Color {
        cell_at(buffer, row_of(buffer, needle), needle).fg
    }

    #[test]
    fn composition_summary_gives_each_field_its_own_palette_colour() {
        let app = loaded_app(InspectorTab::Composition);
        let palette = app.theme.palette;
        let buffer = title_buffer(&app, 120);
        assert_eq!(fg_of(&buffer, "Root/root"), palette.peach());
        assert_eq!(
            cell_at(&buffer, row_of(&buffer, "Name        comp"), "comp").fg,
            palette.green()
        );
        assert_eq!(fg_of(&buffer, "Pipeline"), palette.mauve());
        assert_eq!(fg_of(&buffer, "revision 4"), palette.text());
        assert_eq!(fg_of(&buffer, "2 behind"), palette.yellow());
        assert_eq!(fg_of(&buffer, "fn-render"), palette.sky());
        assert_eq!(fg_of(&buffer, "fn-ready"), palette.sky());
        assert_eq!(fg_of(&buffer, "healthy"), palette.green());
        assert_eq!(fg_of(&buffer, "unavailable: forbidden"), palette.overlay1());
        for label in ["Resource", "Name", "Mode", "Pinned", "Functions"] {
            assert_eq!(fg_of(&buffer, label), palette.overlay1(), "{label}");
        }
    }

    #[test]
    fn current_revision_and_unhealthy_functions_use_status_colours() {
        let mut view = composition_view();
        view.latest_number = Some(4);
        view.pipeline = vec![step("fn-a", Some(false)), step("fn-b", None)];
        let mut app = composite_app();
        open(&mut app, InspectorTab::Composition);
        app.apply_inspection(app.inspector_generation, Ok(inspection_with(view)));
        let palette = app.theme.palette;
        let buffer = title_buffer(&app, 120);
        assert_eq!(fg_of(&buffer, "(current)"), palette.green());
        assert_eq!(fg_of(&buffer, "unhealthy"), palette.red());
        assert_eq!(fg_of(&buffer, "unknown"), palette.overlay1());
    }

    #[test]
    fn xrd_summary_gives_each_field_its_own_palette_colour() {
        let app = loaded_app(InspectorTab::Xrd);
        let palette = app.theme.palette;
        let buffer = title_buffer(&app, 120);
        assert_eq!(fg_of(&buffer, "Root/root"), palette.peach());
        assert_eq!(fg_of(&buffer, "example.org"), palette.sapphire());
        let kind = cell_at(&buffer, row_of(&buffer, "Kind        "), "Thing");
        assert_eq!(kind.fg, palette.mauve());
        assert!(kind.modifier.contains(Modifier::BOLD));
        assert_eq!(kind.style().fg, app.theme.group_row().fg);
        let claim = cell_at(&buffer, row_of(&buffer, "Claim kind"), "Thing");
        assert_eq!(claim.fg, palette.mauve());
        assert!(
            !claim.modifier.contains(Modifier::BOLD),
            "Claim kind is plain mauve, XRD Kind is bold mauve"
        );
        assert_eq!(fg_of(&buffer, "Claim kind"), palette.overlay1());
    }

    #[test]
    fn the_xrd_kind_uses_the_group_colour_in_every_skin() {
        for name in crate::theme::BUILTIN_NAMES {
            let theme = app_with_theme(name, crate::config::ColorMode::Always).theme;
            let kind = Tone::GroupRow.style(&theme);
            assert_eq!(kind, theme.group_row(), "{name}");
            assert_ne!(kind.fg, Some(theme.palette.red()), "{name}");
            assert_ne!(kind.fg, theme.health(Health::Unhealthy).fg, "{name}");
        }
    }

    #[test]
    fn every_builtin_skin_separates_the_summary_field_colours() {
        for name in crate::theme::BUILTIN_NAMES {
            let theme = app_with_theme(name, crate::config::ColorMode::Always).theme;
            let fg = |tone: Tone| tone.style(&theme).fg;
            let composition = [Tone::Name, Tone::Mode, Tone::Function, Tone::Resource];
            let definition = [Tone::Resource, Tone::Group, Tone::GroupRow, Tone::ClaimKind];
            // Compared by full style: the group colour and `Claim kind` share mauve and
            // differ by bold.
            let style = |tone: Tone| tone.style(&theme);
            for roles in [&composition[..], &definition[..]] {
                for (index, left) in roles.iter().enumerate() {
                    assert!(fg(*left).is_some(), "{name} {left:?}");
                    for right in &roles[index + 1..] {
                        assert_ne!(style(*left), style(*right), "{name}: {left:?} vs {right:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn summary_without_colours_renders_with_bold_emphasis_and_no_foregrounds() {
        let mut app = loaded_app(InspectorTab::Composition);
        app.theme = app_with_theme("catppuccin-mocha", crate::config::ColorMode::Never).theme;
        for tab in InspectorTab::ALL {
            open(&mut app, tab);
            app.apply_inspection(app.inspector_generation, Ok(sample_inspection()));
            let buffer = title_buffer(&app, 120);
            let identity = cell_at(&buffer, row_of(&buffer, "Root/root"), "Root/root");
            assert_eq!(identity.fg, ratatui::style::Color::Reset, "{tab:?}");
            assert!(identity.modifier.contains(Modifier::BOLD), "{tab:?}");
        }
        open(&mut app, InspectorTab::Composition);
        let buffer = title_buffer(&app, 120);
        let lag = cell_at(&buffer, row_of(&buffer, "2 behind"), "2 behind");
        assert!(lag.modifier.contains(Modifier::BOLD));
        let label = cell_at(&buffer, row_of(&buffer, "Mode"), "Mode");
        assert!(label.modifier.contains(Modifier::DIM));
        let mode = cell_at(&buffer, row_of(&buffer, "Pipeline"), "Pipeline");
        assert!(!mode.modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn xrd_tab_renders_a_pinned_header_above_the_field_tree() {
        let app = loaded_app(InspectorTab::Xrd);
        let buffer = title_buffer(&app, 120);
        let tree = row_of(&buffer, "  spec: object *");
        assert_eq!(row_of(&buffer, "Resource    Root/root"), 1);
        assert!(row_of(&buffer, "Group") < row_of(&buffer, "Claim kind"));
        assert!(row_of(&buffer, "Claim kind") < tree);
        let rendered = render_to_string(&app, 120, 24);
        assert!(!rendered.contains("Versions"), "{rendered}");
        assert!(inspector_content(&app).starts_with("Version v1 (served, referenceable):\n"));
    }

    #[test]
    fn header_hides_on_short_terminals_and_keeps_the_body() {
        let app = loaded_app(InspectorTab::Composition);
        let tall = render_to_string(&app, 120, 24);
        assert!(tall.contains("Pinned"));
        for height in [8, 10, 11] {
            let rendered = render_to_string(&app, 120, height);
            assert!(!rendered.contains("Pinned"), "{height}: {rendered}");
            assert!(rendered.contains("apiVersion: apiextensions"), "{rendered}");
        }
        let area = Rect::new(0, 0, 120, 12);
        let shown = content_layout(area, ContentKind::Inspector, 6);
        assert_eq!(shown.summary, Some(Rect::new(0, 0, 120, 4)));
        assert_eq!(shown.block, Rect::new(0, 4, 120, 7));
        assert_eq!(shown.body.height, 5);
        let hidden = content_layout(Rect::new(0, 0, 120, 11), ContentKind::Inspector, 6);
        assert!(hidden.summary.is_none());
        assert_eq!(hidden.block, Rect::new(0, 0, 120, 10));
        assert_eq!(hidden.body.height, 8);
        assert!(
            content_layout(area, ContentKind::Inspector, 0)
                .summary
                .is_none()
        );
    }

    #[test]
    fn short_terminals_hide_the_summary_but_keep_the_identity_once_in_the_title() {
        for (tab, rows) in [(InspectorTab::Composition, 6), (InspectorTab::Xrd, 4)] {
            let app = loaded_app(tab);
            assert_eq!(app.modal.as_ref().unwrap().header_rows(), rows);
            let shown = content_layout(Rect::new(0, 0, 120, 12), ContentKind::Inspector, rows);
            assert_eq!(shown.summary, Some(Rect::new(0, 0, 120, 4)));
            let hidden = content_layout(Rect::new(0, 0, 120, 11), ContentKind::Inspector, rows);
            assert!(hidden.summary.is_none());
            let rendered = render_to_string(&app, 120, 12);
            assert_eq!(
                occurrences(&rendered, "Root/root"),
                1,
                "{tab:?}: {rendered}"
            );
            assert!(rendered.contains("Resource"), "{rendered}");
            let rendered = render_to_string(&app, 120, 11);
            assert_eq!(
                occurrences(&rendered, "Root/root"),
                1,
                "{tab:?}: {rendered}"
            );
            assert!(!rendered.contains("Resource"), "{rendered}");
            assert!(rendered.contains("Root/root — "), "{rendered}");
        }
    }

    #[test]
    fn summary_height_is_content_sized_and_capped_at_a_third_of_the_modal() {
        let area = Rect::new(0, 0, 120, 60);
        assert_eq!(
            content_layout(area, ContentKind::Inspector, 3)
                .summary
                .unwrap()
                .height,
            5
        );
        assert_eq!(
            content_layout(area, ContentKind::Inspector, 8)
                .summary
                .unwrap()
                .height,
            10
        );
        assert_eq!(
            content_layout(area, ContentKind::Inspector, 20)
                .summary
                .unwrap()
                .height,
            11
        );
        let medium = Rect::new(0, 0, 120, 24);
        assert_eq!(
            content_layout(medium, ContentKind::Inspector, 20)
                .summary
                .unwrap()
                .height,
            8
        );
    }

    #[test]
    fn scrolling_the_body_leaves_the_header_in_place() {
        let mut app = loaded_app(InspectorTab::Composition);
        let before = render_to_string(&app, 120, 20);
        assert!(before.contains("apiVersion: apiextensions"));
        if let Some(Modal::Inspector { state, .. }) = &mut app.modal {
            state.vertical_scroll = 1;
        }
        let after = render_to_string(&app, 120, 20);
        assert!(!after.contains("apiVersion: apiextensions"), "{after}");
        for header in ["Resource    Root/root", "Name        comp", "Pinned"] {
            assert!(after.contains(header), "{header}: {after}");
        }
    }

    #[test]
    fn composition_text_is_the_source_yaml_only() {
        let mut view = composition_view();
        view.pipeline.push(view.pipeline[0].clone());
        let text = inspector::composition_text(&Section::Loaded(view.clone()));
        assert_eq!(text, view.source_yaml);
        assert!(text.starts_with("apiVersion:"));
        assert!(!text.contains("Pinned"));
        assert!(!text.contains("── "));
        assert!(!text.contains("managedFields"));
        let content: &str = &inspector_content(&loaded_app(InspectorTab::Composition));
        assert_eq!(content, view.source_yaml);
    }

    #[test]
    fn definition_text_is_the_field_tree_only() {
        let Section::Loaded(definition) = sample_inspection().definition else {
            unreachable!()
        };
        let text = inspector::definition_text(&Section::Loaded(definition));
        assert_eq!(
            text,
            "Version v1 (served, referenceable):\n  spec: object *\n    size: integer\n"
        );
        assert!(!text.contains("Group:"));
        assert!(!text.contains("Claim kind"));
        assert_eq!(
            inspector::definition_text(&Section::Unavailable("forbidden".into())),
            "not available (forbidden)\n"
        );
    }

    #[test]
    fn mouse_selection_uses_the_body_inside_the_content_block() {
        let area = Rect::new(0, 0, 120, 24);
        let mut app = loaded_app(InspectorTab::Composition);
        let rows = app.modal.as_ref().unwrap().header_rows();
        assert_eq!(rows, 6);
        let layout = content_layout(area, ContentKind::Inspector, rows);
        let body = layout.body;
        let block = layout.block;
        assert_eq!(block.y, 8);
        assert_eq!(body.y, block.y + 1);

        for row in [3, block.y] {
            app.handle_mouse(
                mouse_at(MouseEventKind::Down(MouseButton::Left), body.x, row),
                area,
            );
            let Some(Modal::Inspector { selection, .. }) = &app.modal else {
                panic!("expected inspector");
            };
            assert!(selection.is_none(), "row {row}");
        }

        app.handle_mouse(
            mouse_at(MouseEventKind::Down(MouseButton::Left), body.x, body.y),
            area,
        );
        app.handle_mouse(
            mouse_at(MouseEventKind::Drag(MouseButton::Left), body.x + 10, body.y),
            area,
        );
        let action = app.handle_mouse(
            mouse_at(MouseEventKind::Up(MouseButton::Left), body.x + 10, body.y),
            area,
        );
        assert!(
            matches!(&action, Some(UiAction::CopyWithToast(text)) if text == "apiVersion:"),
            "{action:?}"
        );

        app.handle_mouse(
            mouse_at(MouseEventKind::Down(MouseButton::Left), body.x, body.y + 2),
            area,
        );
        app.handle_mouse(
            mouse_at(
                MouseEventKind::Drag(MouseButton::Left),
                body.x + 4,
                body.y + 2,
            ),
            area,
        );
        let action = app.handle_mouse(
            mouse_at(
                MouseEventKind::Up(MouseButton::Left),
                body.x + 4,
                body.y + 2,
            ),
            area,
        );
        assert!(
            matches!(&action, Some(UiAction::CopyWithToast(text)) if text == "metad"),
            "{action:?}"
        );
    }

    #[test]
    fn wheel_scrolls_the_body_using_the_body_height() {
        let area = Rect::new(0, 0, 120, 16);
        let mut app = loaded_app(InspectorTab::Composition);
        let body = content_layout(area, ContentKind::Inspector, 6).body;
        assert_eq!((body.y, body.height), (6, 8));
        let source_rows = inspector_content(&app).lines().count();
        let max = u16::try_from(source_rows).unwrap() - body.height;
        for _ in 0..30 {
            app.handle_mouse(mouse_at(MouseEventKind::ScrollDown, body.x, body.y), area);
        }
        let Some(Modal::Inspector { state, .. }) = &app.modal else {
            panic!("expected inspector");
        };
        assert_eq!(state.vertical_scroll, max);
    }

    #[test]
    fn copy_copies_the_body_text_only() {
        let mut app = loaded_app(InspectorTab::Composition);
        let action = key(&mut app, KeyCode::Char('c'));
        assert!(
            matches!(&action, UiAction::CopyWithToast(text) if text == &composition_view().source_yaml),
            "{action:?}"
        );
    }

    fn title_buffer(app: &App, width: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, 24)).unwrap();
        terminal.draw(|frame| render(frame, app)).unwrap();
        terminal.backend().buffer().clone()
    }

    fn row_text(buffer: &Buffer, row: u16) -> String {
        (0..buffer.area.width)
            .map(|x| buffer.cell((x, row)).unwrap().symbol())
            .collect()
    }

    fn column_of(buffer: &Buffer, row: u16, needle: &str) -> u16 {
        let text = row_text(buffer, row);
        let byte = text
            .find(needle)
            .unwrap_or_else(|| panic!("{needle:?} in {text:?}"));
        u16::try_from(text[..byte].chars().count()).unwrap()
    }

    fn loaded_app(tab: InspectorTab) -> App {
        let mut app = composite_app();
        open(&mut app, tab);
        app.apply_inspection(app.inspector_generation, Ok(sample_inspection()));
        app
    }

    #[test]
    fn title_shows_a_tab_strip_with_the_active_tab_highlighted() {
        let theme = app().theme;
        for (tab, active, inactive) in [
            (InspectorTab::Composition, "Composition", "XRD"),
            (InspectorTab::Xrd, "XRD", "Composition"),
        ] {
            let buffer = title_buffer(&loaded_app(tab), 100);
            let title = row_text(&buffer, 0);
            assert!(!title.contains("Root/root"), "{title}");
            assert!(title.contains("Composition │ XRD"), "{title}");
            assert!(title.contains("Tab:switch"), "{title}");
            let active_cell = buffer.cell((column_of(&buffer, 0, active), 0)).unwrap();
            let inactive_cell = buffer.cell((column_of(&buffer, 0, inactive), 0)).unwrap();
            assert_eq!(active_cell.bg, theme.active_tab().bg.unwrap());
            assert!(active_cell.modifier.contains(Modifier::BOLD));
            assert_ne!(inactive_cell.bg, active_cell.bg);
            assert_eq!(inactive_cell.fg, theme.inactive_tab().fg.unwrap());
            assert!(!inactive_cell.modifier.contains(Modifier::BOLD));
        }
    }

    #[test]
    fn tab_strip_without_colors_uses_reversed_for_the_active_tab() {
        let theme = app_with_theme("catppuccin-mocha", crate::config::ColorMode::Never).theme;
        let strip = tab_strip(InspectorTab::Xrd, &theme);
        assert!(strip[0].style.add_modifier.contains(Modifier::DIM));
        assert!(strip[2].style.add_modifier.contains(Modifier::REVERSED));
    }

    #[test]
    fn search_suffix_sits_on_the_content_title_not_the_tab_strip() {
        let mut app = loaded_app(InspectorTab::Composition);
        if let Some(Modal::Inspector { state, .. }) = &mut app.modal {
            state.query = "step".into();
        }
        let buffer = title_buffer(&app, 120);
        let tabs = row_text(&buffer, 0);
        assert!(tabs.contains("Composition │ XRD"), "{tabs}");
        assert!(!tabs.contains("/step"), "{tabs}");
        let content_row = content_layout(Rect::new(0, 0, 120, 24), ContentKind::Inspector, 6)
            .block
            .y;
        let content = row_text(&buffer, content_row);
        assert!(content.contains("CompositionRevision YAML"), "{content}");
        assert!(content.contains(" · /step ["), "{content}");
    }

    fn bottom_border_rows(buffer: &Buffer) -> Vec<u16> {
        (0..buffer.area.height)
            .filter(|row| symbol(buffer, 0, *row) == "╰")
            .collect()
    }

    fn assert_footer_below_border(name: &str, buffer: &Buffer, footer_row: u16, hint: &str) {
        let last = buffer.area.width - 1;
        let border = *bottom_border_rows(buffer)
            .last()
            .unwrap_or_else(|| panic!("{name}: no bottom border"));
        assert_eq!(
            border + 1,
            footer_row,
            "{name}: footer must follow the border"
        );
        assert_eq!(symbol(buffer, last, border), "╯", "{name}");
        let footer = row_text(buffer, footer_row);
        assert!(footer.contains(hint), "{name}: {footer:?}");
        for column in [0, last] {
            assert!(
                !["│", "╰", "╯"].contains(&symbol(buffer, column, footer_row)),
                "{name}: footer row is inside a border: {footer:?}"
            );
        }
    }

    fn view_app(kind: ContentKind) -> App {
        let mut app = app();
        let body = (0..40).map(|n| format!("line {n}\n")).collect::<String>();
        app.modal = Some(Modal::text("Root/root", body, kind));
        app
    }

    #[test]
    fn every_non_popup_view_draws_its_hint_row_below_the_border() {
        type Build = fn() -> App;
        let views: [(&str, Build, &str); 6] = [
            ("tree", app, "?:help"),
            (
                "upgrade view",
                || {
                    let mut app = app();
                    app.upgrade_view = true;
                    app
                },
                "Space:mark",
            ),
            ("describe", || view_app(ContentKind::Describe), "Esc:close"),
            ("yaml", || view_app(ContentKind::Yaml), "w:unwrap"),
            ("events", || view_app(ContentKind::Events), "Esc:close"),
            (
                "inspector",
                || loaded_app(InspectorTab::Composition),
                "Tab:switch",
            ),
        ];
        for (name, build, hint) in views {
            let app = build();
            let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
            terminal.draw(|frame| render(frame, &app)).unwrap();
            let buffer = terminal.backend().buffer();
            let footer_row = if name == "tree" || name == "upgrade view" {
                22
            } else {
                23
            };
            assert_footer_below_border(name, buffer, footer_row, hint);
        }
    }

    #[test]
    fn the_search_prompt_replaces_the_footer_below_the_border() {
        for kind in [
            ContentKind::Describe,
            ContentKind::Yaml,
            ContentKind::Events,
        ] {
            let mut app = view_app(kind);
            if let Some(Modal::Text { state, .. }) = &mut app.modal {
                state.search_input = Some("line".into());
            }
            let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
            terminal.draw(|frame| render(frame, &app)).unwrap();
            let buffer = terminal.backend().buffer();
            assert_footer_below_border(&format!("{kind:?} search"), buffer, 23, "search /line");
        }
    }

    fn top_border_rows(buffer: &Buffer) -> Vec<u16> {
        (0..buffer.area.height)
            .filter(|row| buffer.cell((0, *row)).unwrap().symbol() == "╭")
            .collect()
    }

    fn symbol(buffer: &Buffer, column: u16, row: u16) -> &str {
        buffer.cell((column, row)).unwrap().symbol()
    }

    #[test]
    fn summary_and_content_are_sibling_blocks_with_the_footer_below_both() {
        let app = loaded_app(InspectorTab::Composition);
        let buffer = title_buffer(&app, 120);
        let layout = content_layout(Rect::new(0, 0, 120, 24), ContentKind::Inspector, 6);
        let summary = layout.summary.unwrap();
        assert_eq!(summary, Rect::new(0, 0, 120, 8));
        assert_eq!(layout.block, Rect::new(0, 8, 120, 15));
        assert_eq!(layout.body, Rect::new(1, 9, 118, 13));
        assert_eq!(layout.footer, Rect::new(0, 23, 120, 1));

        assert_eq!(top_border_rows(&buffer), [0, 8]);
        let bottom = |row| (symbol(&buffer, 0, row), symbol(&buffer, 119, row));
        assert_eq!(bottom(summary.bottom() - 1), ("╰", "╯"));
        assert_eq!(bottom(layout.block.bottom() - 1), ("╰", "╯"));
        assert_eq!(symbol(&buffer, 119, 0), "╮");
        assert_eq!(symbol(&buffer, 119, 8), "╮");

        let first_content = row_of(&buffer, "apiVersion: apiextensions");
        assert_eq!(first_content, layout.body.y);
        assert!(first_content > summary.bottom() - 1);
        assert_eq!(symbol(&buffer, 0, first_content), "│");
        for row in summary.y + 1..summary.bottom() - 1 {
            assert!(!row_text(&buffer, row).contains("apiVersion"));
        }

        let footer = row_text(&buffer, layout.footer.y);
        assert!(footer.contains("drag:copy"), "{footer}");
        assert!(!footer.contains('│') && !footer.contains('╰'), "{footer}");
    }

    #[test]
    fn tab_strip_titles_the_summary_and_the_content_block_names_its_content() {
        for (tab, rows, label) in [
            (InspectorTab::Composition, 6, "CompositionRevision YAML"),
            (InspectorTab::Xrd, 4, "Fields"),
        ] {
            let buffer = title_buffer(&loaded_app(tab), 120);
            let layout = content_layout(Rect::new(0, 0, 120, 24), ContentKind::Inspector, rows);
            let summary_title = row_text(&buffer, 0);
            assert!(!summary_title.contains("Root/root"), "{summary_title}");
            assert!(
                summary_title.contains("Composition │ XRD   Tab:switch"),
                "{summary_title}"
            );
            let content_title = row_text(&buffer, layout.block.y);
            assert!(content_title.contains(label), "{content_title}");
            assert!(!content_title.contains("Tab:switch"), "{content_title}");
            assert!(!content_title.contains("Root/root"), "{content_title}");
        }
    }

    #[test]
    fn summary_title_is_the_tab_strip_alone_and_the_identity_shows_once() {
        for tab in InspectorTab::ALL {
            let app = loaded_app(tab);
            let rendered = render_to_string(&app, 120, 24);
            assert_eq!(
                occurrences(&rendered, "Root/root"),
                1,
                "{tab:?}: {rendered}"
            );
            let buffer = title_buffer(&app, 120);
            let title = row_text(&buffer, 0);
            assert!(title.contains("Composition │ XRD"), "{title}");
            assert!(!title.contains('—'), "{title}");
            assert!(!title.contains("Root/root"), "{title}");
            assert!(row_text(&buffer, 1).contains("Resource    Root/root"));
        }
    }

    #[test]
    fn narrow_summary_title_drops_the_hint_and_keeps_the_tabs() {
        let app = loaded_app(InspectorTab::Composition);
        let title = row_text(&title_buffer(&app, 32), 0);
        assert!(title.contains("Composition │ XRD"), "{title}");
        assert!(!title.contains("Tab:switch"), "{title}");
    }

    #[test]
    fn hidden_summary_falls_back_to_one_block_that_keeps_the_tabs_and_search_suffix() {
        let mut app = loaded_app(InspectorTab::Composition);
        if let Some(Modal::Inspector { state, .. }) = &mut app.modal {
            state.query = "step".into();
        }
        let mut terminal = Terminal::new(TestBackend::new(120, 10)).unwrap();
        terminal.draw(|frame| render(frame, &app)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        assert_eq!(top_border_rows(&buffer), [0]);
        let title = row_text(&buffer, 0);
        assert!(title.contains("Root/root — "), "{title}");
        assert!(title.contains("Composition │ XRD"), "{title}");
        assert!(title.contains("Tab:switch"), "{title}");
        assert!(title.contains("/step ["), "{title}");
        assert!(!row_text(&buffer, 1).contains("Resource"));
        assert_eq!(occurrences(&terminal.backend().to_string(), "Root/root"), 1);
        assert_eq!(symbol(&buffer, 0, 8), "╰");
        assert!(row_text(&buffer, 9).contains("drag:copy"));
    }

    #[test]
    fn search_prompt_replaces_the_footer_row_below_the_content_block() {
        let mut app = loaded_app(InspectorTab::Composition);
        key(&mut app, KeyCode::Char('/'));
        key(&mut app, KeyCode::Char('a'));
        key(&mut app, KeyCode::Char('b'));
        let buffer = title_buffer(&app, 120);
        assert_eq!(symbol(&buffer, 0, 22), "╰");
        let footer = row_text(&buffer, 23);
        assert!(footer.contains("search /ab"), "{footer}");
        assert!(!footer.contains("drag:copy"), "{footer}");
    }

    #[test]
    fn page_keys_scroll_by_the_inner_body_height() {
        let area = Rect::new(0, 0, 120, 12);
        let mut app = loaded_app(InspectorTab::Composition);
        let body = content_layout(area, ContentKind::Inspector, 6).body;
        assert_eq!(body.height, 5);
        press(&mut app, KeyCode::PageDown, area);
        let Some(Modal::Inspector { state, .. }) = &app.modal else {
            panic!("expected inspector");
        };
        assert_eq!(state.vertical_scroll, body.height);
    }

    #[test]
    fn narrow_fallback_title_drops_the_hint_before_the_tab_names() {
        let app = loaded_app(InspectorTab::Composition);
        let first_row = |width| {
            let mut terminal = Terminal::new(TestBackend::new(width, 10)).unwrap();
            terminal.draw(|frame| render(frame, &app)).unwrap();
            row_text(terminal.backend().buffer(), 0)
        };
        let wide = first_row(100);
        assert!(wide.contains("Tab:switch"));
        let narrow = first_row(37);
        assert!(!narrow.contains("Tab:switch"), "{narrow}");
        assert!(narrow.contains("Composition │ XRD"), "{narrow}");
        let tiny = first_row(32);
        assert!(tiny.contains("Composition │ XRD"), "{tiny}");
        assert!(tiny.contains('…'), "{tiny}");
    }

    fn row_of(buffer: &Buffer, needle: &str) -> u16 {
        (1..buffer.area.height)
            .find(|row| row_text(buffer, *row).contains(needle))
            .unwrap_or_else(|| panic!("{needle:?} rendered"))
    }

    fn cell_at<'a>(buffer: &'a Buffer, row: u16, needle: &str) -> &'a ratatui::buffer::Cell {
        buffer.cell((column_of(buffer, row, needle), row)).unwrap()
    }

    #[test]
    fn composition_body_keeps_the_yaml_styles() {
        let theme = app().theme;
        let buffer = title_buffer(&loaded_app(InspectorTab::Composition), 120);
        let name = cell_at(&buffer, row_of(&buffer, "      name: fn-render"), "name");
        assert_eq!(name.fg, theme.syntax_key().fg.unwrap());
        let heading = cell_at(&buffer, row_of(&buffer, "functionRef:"), "functionRef");
        assert_eq!(heading.fg, theme.syntax_heading().fg.unwrap());
        let metadata = cell_at(&buffer, row_of(&buffer, "metadata:"), "metadata");
        assert_eq!(metadata.fg, theme.syntax_heading().fg.unwrap());
        let kind = cell_at(
            &buffer,
            row_of(&buffer, "kind: CompositionRevision"),
            "kind",
        );
        assert_eq!(kind.fg, theme.syntax_key().fg.unwrap());
    }

    #[test]
    fn search_highlights_only_the_body_not_the_header() {
        let theme = app().theme;
        let content: content::TextContent =
            inspector::composition_text(&sample_inspection().composition).into();
        let mut app = loaded_app(InspectorTab::Composition);
        if let Some(Modal::Inspector { state, .. }) = &mut app.modal {
            state.query = "fn-render".into();
        }
        let buffer = title_buffer(&app, 120);
        let header = cell_at(&buffer, row_of(&buffer, "fn-render  healthy"), "fn-render");
        assert_ne!(header.bg, theme.palette.yellow());
        let body = cell_at(
            &buffer,
            row_of(&buffer, "      name: fn-render"),
            "fn-render",
        );
        assert_eq!(body.bg, theme.palette.yellow());
        assert_eq!(
            content.match_rows("fn-render", 120, false).unwrap().len(),
            1
        );
        assert!(
            content
                .match_rows("Pinned", 120, false)
                .is_none_or(|rows| rows.is_empty())
        );
    }

    #[test]
    fn composition_text_sanitizes_the_yaml_it_was_built_from() {
        let source = serde_json::json!({
            "kind": "Composition",
            "metadata": {"name": "c", "managedFields": [{"manager": "x"}]},
            "spec": {"pipeline": [{"step": "a\u{1b}[31mred\u{7}"}]},
        });
        let view = crate::inspect::composition_view("c", &source, None, None, |_| {
            Section::Unavailable("x".into())
        });
        let text = inspector::composition_text(&Section::Loaded(view));
        assert!(!text.contains('\u{1b}'));
        assert!(!text.contains('\u{7}'));
        assert!(!text.contains("managedFields"));
    }

    #[test]
    fn definition_type_and_required_marker_get_their_own_styles() {
        let theme = app().theme;
        let buffer = title_buffer(&loaded_app(InspectorTab::Xrd), 120);
        let row = (1..buffer.area.height)
            .find(|row| row_text(&buffer, *row).contains("  spec: object *"))
            .expect("field line rendered");
        let cell = |needle: &str| buffer.cell((column_of(&buffer, row, needle), row)).unwrap();
        assert_eq!(cell("spec").fg, theme.syntax_key().fg.unwrap());
        assert_eq!(cell("object").fg, theme.palette.peach());
        assert_eq!(cell("*").fg, theme.palette.red());
        assert!(cell("*").modifier.contains(Modifier::BOLD));
        let integer_row = (1..buffer.area.height)
            .find(|row| row_text(&buffer, *row).contains("    size: integer"))
            .expect("integer line rendered");
        let integer = buffer
            .cell((column_of(&buffer, integer_row, "integer"), integer_row))
            .unwrap();
        assert_eq!(integer.fg, theme.palette.mauve());
        let version_row = (1..buffer.area.height)
            .find(|row| row_text(&buffer, *row).contains("Version v1"))
            .expect("version line rendered");
        let version = buffer
            .cell((column_of(&buffer, version_row, "Version"), version_row))
            .unwrap();
        assert_eq!(version.fg, theme.syntax_heading().fg.unwrap());
    }

    #[test]
    fn schema_type_spans_color_known_types_only() {
        let theme = app().theme;
        for (ty, color) in [
            ("string", theme.palette.green()),
            ("integer", theme.palette.mauve()),
            ("number", theme.palette.mauve()),
            ("boolean", theme.palette.yellow()),
            ("object", theme.palette.peach()),
            ("array", theme.palette.peach()),
        ] {
            let value = format!(" {ty}");
            let spans = schema_type_spans(&value, &theme).unwrap();
            assert_eq!(spans[1].content, ty);
            assert_eq!(spans[1].style.fg, Some(color));
        }
        let spans = schema_type_spans(" string *", &theme).unwrap();
        assert_eq!(spans.len(), 4);
        assert_eq!(spans[3].content, "*");
        assert_eq!(spans[3].style.fg, Some(theme.palette.red()));
        assert!(schema_type_spans(" example.org", &theme).is_none());
        assert!(schema_type_spans("string", &theme).is_none());
    }

    #[test]
    fn inspector_search_matches_overlay_the_syntax_colors() {
        let theme = app().theme;
        let line = styled_content_line("  size: integer", ContentKind::Inspector, "int", &theme);
        let matched = line
            .spans
            .iter()
            .find(|span| span.style.bg == Some(theme.palette.yellow()))
            .unwrap();
        assert_eq!(matched.content, "int");
        assert_eq!(line.spans[0].style.fg, theme.syntax_key().fg);
    }

    #[test]
    fn loaded_xrd_renders_an_indented_field_tree() {
        let mut app = composite_app();
        open(&mut app, InspectorTab::Xrd);
        app.apply_inspection(app.inspector_generation, Ok(sample_inspection()));
        let rendered = render_to_string(&app, 120, 24);
        assert!(
            rendered.contains("Version v1 (served, referenceable):"),
            "{rendered}"
        );
        assert!(rendered.contains("  spec: object *"));
        assert!(rendered.contains("    size: integer"));
    }

    #[test]
    fn unavailable_sections_render_inline_and_failures_stay_in_the_modal() {
        let mut app = composite_app();
        open(&mut app, InspectorTab::Composition);
        app.apply_inspection(
            app.inspector_generation,
            Ok(Inspection {
                composition: Section::Unavailable("not found".into()),
                definition: Section::Unavailable("forbidden".into()),
            }),
        );
        assert!(render_to_string(&app, 100, 20).contains("not available (not found)"));
        key(&mut app, KeyCode::Tab);
        assert!(render_to_string(&app, 100, 20).contains("not available (forbidden)"));

        open(&mut app, InspectorTab::Composition);
        app.apply_inspection(app.inspector_generation, Err("boom".into()));
        assert!(inspector_content(&app).contains("Could not load: boom"));
    }

    #[test]
    fn context_menu_offers_inspector_items_only_for_composites_and_claims() {
        let plain = context_menu_items(false, false)
            .iter()
            .map(|(_, label)| *label)
            .collect::<Vec<_>>();
        assert!(!plain.contains(&"Composition"));
        let inspectable = context_menu_items(false, true)
            .iter()
            .map(|(_, label)| *label)
            .collect::<Vec<_>>();
        let position = |label| inspectable.iter().position(|item| *item == label).unwrap();
        assert!(position("Describe") < position("Composition"));
        assert!(position("Composition") < position("XRD"));
        assert!(position("XRD") < position("Edit"));

        let area = Rect::new(0, 0, 100, 20);
        let body = tree_body(area);
        let mut app = composite_app();
        app.handle_mouse(
            mouse_at(
                MouseEventKind::Down(MouseButton::Right),
                body.x + 4,
                body.y + 1,
            ),
            area,
        );
        assert!(menu_labels(&app).contains(&"XRD"));
        app.modal = None;
        app.handle_mouse(
            mouse_at(
                MouseEventKind::Down(MouseButton::Right),
                body.x + 4,
                body.y + 2,
            ),
            area,
        );
        assert!(!menu_labels(&app).contains(&"Composition"));
    }

    #[test]
    fn context_menu_inspector_items_work_in_read_only_mode() {
        let area = Rect::new(0, 0, 100, 20);
        let body = tree_body(area);
        let mut app = composite_app();
        app.config.read_only = true;
        app.handle_mouse(
            mouse_at(
                MouseEventKind::Down(MouseButton::Right),
                body.x + 4,
                body.y + 1,
            ),
            area,
        );
        let action = click_menu_label(&mut app, area, "XRD");
        assert!(matches!(action, Some(UiAction::Inspect(_))));
        assert_eq!(inspector_tab(&app), InspectorTab::Xrd);

        app.modal = None;
        app.handle_mouse(
            mouse_at(
                MouseEventKind::Down(MouseButton::Right),
                body.x + 4,
                body.y + 1,
            ),
            area,
        );
        let action = click_menu_label(&mut app, area, "Composition");
        assert!(matches!(action, Some(UiAction::Inspect(_))));
        assert_eq!(inspector_tab(&app), InspectorTab::Composition);
    }

    #[test]
    fn palette_commands_open_the_inspector() {
        for (query, tab) in [
            ("composition", InspectorTab::Composition),
            ("xrd", InspectorTab::Xrd),
        ] {
            let mut app = composite_app();
            app.open_palette();
            app.input = query.into();
            let entry = app
                .palette_entries()
                .into_iter()
                .find(|entry| entry.label == query)
                .expect("palette lists the command");
            let action = app.execute_palette_action(entry.action);
            assert!(matches!(action, UiAction::Inspect(_)));
            assert_eq!(inspector_tab(&app), tab);
            assert_eq!(app.mode, InputMode::Normal);
        }

        let mut app = app();
        let action = app.execute_palette_action(PaletteAction::OpenComposition);
        assert!(matches!(action, UiAction::None));
        assert!(app.modal.is_none());
    }

    #[test]
    fn background_refresh_keeps_the_inspector_open() {
        let mut app = composite_app();
        open(&mut app, InspectorTab::Composition);
        app.apply_inspection(app.inspector_generation, Ok(sample_inspection()));
        app.apply_snapshot(Snapshot::parse(COMPOSITE).unwrap());
        assert_eq!(inspector_tab(&app), InspectorTab::Composition);
        assert!(matches!(
            &app.modal,
            Some(Modal::Inspector {
                load: InspectorLoad::Loaded(_),
                ..
            })
        ));
    }
}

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

#[test]
fn header_rows_cannot_be_marked() {
    let mut app = app_with_header_selected();
    key(&mut app, KeyCode::Char(' '));
    assert!(app.marked.is_empty());
    app.toggle_mark_at(0);
    assert!(app.marked.is_empty());
    app.upgrade_view = true;
    key(&mut app, KeyCode::Char(' '));
    assert!(app.upgrade_marked.is_empty());
    key(&mut app, KeyCode::Char('a'));
    let marked: Vec<_> = app
        .upgrade_marked
        .keys()
        .map(|id| id.name.as_str())
        .collect();
    assert_eq!(marked, ["old"]);
    assert!(app.action_nodes().is_empty());
    assert!(app.action_targets().is_empty());
    assert!(app.selected_target().is_none());
}

#[test]
fn actions_on_a_selected_header_do_nothing() {
    let mut app = app_with_header_selected();
    for event in [
        KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL),
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL),
        KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('y'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('E'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('i'), KeyModifiers::NONE),
        KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE),
    ] {
        let action = app.handle_key(event, DEFAULT_AREA);
        assert!(matches!(action, UiAction::None), "{event:?}");
        assert!(app.modal.is_none(), "{event:?}");
        assert!(app.marked.is_empty());
    }
}

#[test]
fn upgrade_info_on_a_header_is_not_applicable() {
    use upgrade::{UpgradeState, upgrade_info};
    let app = app_with_header_selected();
    let nodes = &app.snapshot.as_ref().unwrap().nodes;
    let info = upgrade_info(&nodes[0], &app.revisions);
    assert_eq!(info.state, UpgradeState::NotApplicable);
    assert!(info.plan.is_none());
    assert_eq!(
        upgrade_info(&nodes[1], &app.revisions).state,
        UpgradeState::Available
    );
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

#[test]
fn bare_launch_selects_the_mode() {
    assert_eq!(Mode::select(None, true), Some(Mode::Overview));
    assert_eq!(Mode::select(None, false), None);
    assert_eq!(
        Mode::select(Some("Bucket/x".into()), false),
        Some(Mode::Trace("Bucket/x".into()))
    );
}

#[test]
fn overview_screen_titles_itself_and_prints_headers_without_a_slash() {
    let app = overview_app();
    assert_eq!(app.screen, Screen::Overview);
    assert_eq!(app.selected_node().unwrap().role, NodeRole::Header);
    let rendered = render_to_string(&app, 120, 16);
    assert!(rendered.contains("Overview"), "{rendered}");
    assert!(rendered.contains("XApp.example.io |"), "{rendered}");
    assert!(!rendered.contains("XApp.example.io/ |"), "{rendered}");
    assert!(!rendered.contains("ns:"), "{rendered}");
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
fn apply_overview_reconciles_selection_and_marks_by_identity() {
    let mut app = overview_app();
    select_named(&mut app, "new");
    key(&mut app, KeyCode::Char(' '));
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(app.marked.len(), 2);
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(
        generation,
        Ok(overview_load(&[
            ("other", "XApp", "db-1"),
            ("old", "XDb", "db-1"),
        ])),
    );
    assert_eq!(app.marked.len(), 1);
    assert!(app.marked.keys().all(|identity| identity.name == "old"));
    assert_eq!(app.selected_node().unwrap().identity.name, "old");

    let mut skipped = overview_load(&[("old", "XDb", "db-1")]);
    skipped.skipped = vec![crate::overview::SkippedType {
        kind: "Gone".into(),
        group: "example.io".into(),
        reason: "forbidden".into(),
    }];
    app.apply_overview(generation, Ok(skipped));
    assert_eq!(
        app.status, "",
        "a skipped kind no longer writes to the status line"
    );
    assert!(app.modal.is_none());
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
fn overview_settle_is_ignored_when_refresh_is_paused_or_disabled() {
    let mut app = overview_app();
    let epoch = app.begin_overview_settle().unwrap();
    app.paused = true;
    assert!(!app.overview_settle_allowed(epoch));
    app.paused = false;
    assert!(app.overview_settle_allowed(epoch));
    app.cli.no_watch = true;
    assert!(!app.overview_settle_allowed(epoch));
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
fn auto_refresh_predicates_follow_the_active_screen() {
    let mut overview = overview_app();
    overview.loading = false;
    assert!(overview.overview_auto_refresh_enabled());
    assert!(!overview.auto_refresh_enabled());
    overview.loading = true;
    assert!(!overview.overview_auto_refresh_enabled());
    overview.loading = false;
    overview.paused = true;
    assert!(!overview.overview_auto_refresh_enabled());
    overview.paused = false;
    overview.cli.no_watch = true;
    assert!(!overview.overview_auto_refresh_enabled());
    overview.cli.no_watch = false;
    select_named(&mut overview, "old");
    key(&mut overview, KeyCode::Char('t'));
    assert!(!overview.overview_auto_refresh_enabled());
    assert!(overview.auto_refresh_enabled());

    let direct = app();
    assert!(direct.auto_refresh_enabled());
    assert!(!direct.overview_auto_refresh_enabled());
}

#[test]
fn p_capital_pauses_the_overview_screen_only() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('P'));
    assert!(app.paused);
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char('t'));
    assert!(!app.paused);
    key(&mut app, KeyCode::Esc);
    assert!(app.paused);
}

#[test]
fn t_on_a_header_does_nothing_and_on_an_xr_row_opens_its_trace() {
    let mut app = overview_app();
    assert!(matches!(key(&mut app, KeyCode::Char('t')), UiAction::None));
    assert_eq!(app.screen, Screen::Overview);

    select_named(&mut app, "old");
    assert!(matches!(
        key(&mut app, KeyCode::Char('t')),
        UiAction::Refresh
    ));
    assert_eq!(app.screen, Screen::Trace);
    assert_eq!(app.resource, "XDb.example.io/old");
    assert_eq!(app.trace_namespace.as_deref(), Some("apps"));
    assert!(!app.resource_missing && !app.refresh_pending && !app.trace_failed);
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

#[test]
fn esc_in_a_directly_launched_trace_stays_in_the_trace() {
    let mut app = app();
    assert!(matches!(key(&mut app, KeyCode::Esc), UiAction::None));
    assert_eq!(app.screen, Screen::Trace);
    assert!(app.snapshot.is_some());
}

#[test]
fn overview_upgrade_review_skips_rows_without_an_upgrade() {
    let mut app = overview_app();
    for name in ["old", "new"] {
        select_named(&mut app, name);
        key(&mut app, KeyCode::Char(' '));
    }
    key(&mut app, KeyCode::Char('u'));
    let Some(Modal::UpgradeReview { plans, skipped }) = &app.modal else {
        panic!("expected review");
    };
    assert_eq!((plans.len(), *skipped), (1, 1));
    assert!(!app.upgrade_view);
    assert!(
        render_to_string(&app, 120, 24)
            .contains("1 selected has no available upgrade and is skipped.")
    );
    assert!(matches!(
        key(&mut app, KeyCode::Enter),
        UiAction::UpgradeRevisions(_)
    ));

    app.marked.clear();
    select_named(&mut app, "new");
    key(&mut app, KeyCode::Char('u'));
    assert!(app.modal.is_none());
    assert!(app.status.contains("No revision upgrades"));
}

#[test]
fn overview_a_marks_only_visible_upgradable_rows() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('a'));
    let mut names: Vec<_> = app.marked.keys().map(|id| id.name.clone()).collect();
    names.sort();
    assert_eq!(names, ["old", "other"]);
    assert!(app.upgrade_marked.is_empty());

    app.marked.clear();
    app.filter = "oth".into();
    app.set_selection(0);
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.marked.len(), 1);
    assert!(app.marked.keys().all(|id| id.name == "other"));
}

#[test]
fn overview_f_requests_reconcile_for_marked_or_highlighted_resources_but_not_headers() {
    let mut app = overview_app();
    select_named(&mut app, "old");
    let UiAction::Reconcile(targets) = key(&mut app, KeyCode::Char('f')) else {
        panic!("expected reconcile");
    };
    let names: Vec<_> = targets.iter().map(|t| t.identity.name.as_str()).collect();
    assert_eq!(names, ["old"]);

    key(&mut app, KeyCode::Char('a'));
    let UiAction::Reconcile(targets) = key(&mut app, KeyCode::Char('f')) else {
        panic!("expected reconcile");
    };
    let mut names: Vec<_> = targets.iter().map(|t| t.identity.name.clone()).collect();
    names.sort();
    assert_eq!(names, ["old", "other"]);

    app.marked.clear();
    app.set_selection(0);
    assert!(
        app.selected_node()
            .is_some_and(|n| n.role == NodeRole::Header)
    );
    assert!(matches!(key(&mut app, KeyCode::Char('f')), UiAction::None));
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
            }
        })
        .collect()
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
fn overview_upgradable_composes_with_text_kind_and_health_filters() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('v'));
    app.filter = "oth".into();
    assert_eq!(visible_names(&app), ["[XApp]", "other"]);
    app.filter.clear();
    app.kind_filter = Some(resource_kind("example.io", "XDb"));
    assert_eq!(visible_names(&app), ["[XDb]", "old"]);
    app.kind_filter = None;
    let unhealthy_rows = {
        app.health_filter = HealthFilter::Unhealthy;
        visible_names(&app)
    };
    app.health_filter = HealthFilter::Healthy;
    let healthy_rows = visible_names(&app);
    let direct = |names: &[String]| names.iter().filter(|n| !n.starts_with('[')).count();
    assert_eq!(
        direct(&unhealthy_rows) + direct(&healthy_rows),
        2 - unknown_health_upgradables(&app)
    );
}

fn unknown_health_upgradables(app: &App) -> usize {
    let snapshot = app.snapshot.as_ref().unwrap();
    let infos = app.upgrade_infos().unwrap();
    snapshot
        .nodes
        .iter()
        .enumerate()
        .filter(|(index, node)| {
            infos.by_node[*index].plan.is_some()
                && !HealthFilter::Healthy.matches(node.health)
                && !HealthFilter::Unhealthy.matches(node.health)
        })
        .count()
}

#[test]
fn esc_clears_marks_then_upgradable_with_the_other_filters_then_returns_from_a_trace() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('v'));
    app.filter = "o".into();
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char(' '));
    assert!(!app.marked.is_empty());
    key(&mut app, KeyCode::Esc);
    assert!(app.marked.is_empty() && app.upgradable_only && !app.filter.is_empty());
    key(&mut app, KeyCode::Esc);
    assert!(!app.upgradable_only && app.filter.is_empty());
    assert_eq!(app.status, "Showing all resources");

    key(&mut app, KeyCode::Char('v'));
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char('t'));
    assert_eq!(app.screen, Screen::Trace);
    assert!(!app.upgradable_only);
    key(&mut app, KeyCode::Esc);
    assert_eq!(app.screen, Screen::Overview);
    assert!(app.upgradable_only, "the stash restores the filter");
    key(&mut app, KeyCode::Esc);
    assert!(!app.upgradable_only);
    assert_eq!(app.screen, Screen::Overview);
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
fn upgradable_is_not_offered_on_the_trace_and_a_hidden_execution_does_nothing() {
    let mut trace = app();
    assert!(matches!(
        key(&mut trace, KeyCode::Char('v')),
        UiAction::None
    ));
    assert!(!trace.upgradable_only);
    assert!(matches!(
        trace.execute_palette_action(PaletteAction::ToggleUpgradable),
        UiAction::None
    ));
    assert!(!trace.upgradable_only && trace.status.is_empty());
}

fn palette_screen_app(screen: HelpScreen) -> App {
    match screen {
        HelpScreen::Trace => app(),
        HelpScreen::Overview => overview_app(),
        HelpScreen::UpgradeView => {
            let mut app = app_for_upgrades();
            app.upgrade_view = true;
            app
        }
    }
}

/// The command labels (kind filters left out) the palette offers for `query`.
fn palette_commands(screen: HelpScreen, query: &str) -> Vec<String> {
    let mut app = palette_screen_app(screen);
    app.open_palette();
    app.input = query.into();
    let mut labels: Vec<_> = app
        .palette_entries()
        .into_iter()
        .filter(|entry| !matches!(entry.action, PaletteAction::FilterKind(_)))
        .map(|entry| entry.label)
        .collect();
    labels.sort();
    labels
}

const EVERYWHERE: [&str; 8] = [
    "clear",
    "composition",
    "exclude",
    "health",
    "quit",
    "reload",
    "skin",
    "xrd",
];

fn commands_with(extra: &[&str]) -> Vec<String> {
    let mut labels: Vec<String> = EVERYWHERE
        .iter()
        .chain(extra)
        .map(ToString::to_string)
        .collect();
    labels.sort();
    labels
}

/// Every command some single-letter query finds, since commands only show once you type.
fn all_palette_commands(screen: HelpScreen) -> Vec<String> {
    let mut labels: Vec<String> = ('a'..='z')
        .flat_map(|letter| palette_commands(screen, &letter.to_string()))
        .collect();
    labels.sort();
    labels.dedup();
    labels
}

#[test]
fn each_screen_offers_exactly_its_palette_commands() {
    for screen in [
        HelpScreen::Trace,
        HelpScreen::Overview,
        HelpScreen::UpgradeView,
    ] {
        assert!(
            palette_commands(screen, "").is_empty(),
            "commands wait for typing"
        );
    }
    assert_eq!(
        all_palette_commands(HelpScreen::Trace),
        commands_with(&["upgrade"])
    );
    assert_eq!(
        all_palette_commands(HelpScreen::Overview),
        commands_with(&["ctx", "scope", "skipped", "upgradable"])
    );
    assert_eq!(
        all_palette_commands(HelpScreen::UpgradeView),
        commands_with(&["upgradable"])
    );
}

#[test]
fn typing_a_command_name_offers_it_only_where_it_applies() {
    let screens = [
        HelpScreen::Trace,
        HelpScreen::Overview,
        HelpScreen::UpgradeView,
    ];
    let offered = |screen, query: &str| palette_commands(screen, query);
    assert_eq!(offered(HelpScreen::Trace, "upgrad"), ["upgrade"]);
    assert_eq!(offered(HelpScreen::UpgradeView, "upgrad"), ["upgradable"]);
    assert_eq!(offered(HelpScreen::Overview, "upgrad"), ["upgradable"]);
    for (query, expected) in [("ctx", "ctx"), ("scope", "scope")] {
        assert_eq!(offered(HelpScreen::Overview, query), [expected]);
        assert!(offered(HelpScreen::Trace, query).is_empty(), "{query}");
        assert!(
            offered(HelpScreen::UpgradeView, query).is_empty(),
            "{query}"
        );
    }
    for screen in screens {
        for query in EVERYWHERE {
            assert!(
                offered(screen, query).iter().any(|label| label == query),
                "{screen:?} {query}"
            );
        }
    }
}

#[test]
fn every_palette_action_declares_its_screens() {
    fn expected(action: &PaletteAction) -> [bool; 3] {
        match action {
            PaletteAction::FilterKind(_)
            | PaletteAction::ClearKindFilter
            | PaletteAction::OpenExcludePicker
            | PaletteAction::OpenHealthPicker
            | PaletteAction::OpenSkinPicker
            | PaletteAction::OpenComposition
            | PaletteAction::OpenXrd
            | PaletteAction::ReloadConfig
            | PaletteAction::Quit => [true, true, true],
            PaletteAction::SwitchContext
            | PaletteAction::ChangeScope
            | PaletteAction::ShowSkipped => [false, true, false],
            PaletteAction::ToggleUpgradable => [false, true, true],
            PaletteAction::OpenUpgradeView => [true, false, false],
        }
    }
    let actions = [
        PaletteAction::FilterKind(resource_kind("example.io", "XDb")),
        PaletteAction::ClearKindFilter,
        PaletteAction::OpenExcludePicker,
        PaletteAction::OpenHealthPicker,
        PaletteAction::SwitchContext,
        PaletteAction::ChangeScope,
        PaletteAction::ShowSkipped,
        PaletteAction::ToggleUpgradable,
        PaletteAction::OpenSkinPicker,
        PaletteAction::OpenUpgradeView,
        PaletteAction::OpenComposition,
        PaletteAction::OpenXrd,
        PaletteAction::ReloadConfig,
        PaletteAction::Quit,
    ];
    let screens = [
        HelpScreen::Trace,
        HelpScreen::Overview,
        HelpScreen::UpgradeView,
    ];
    for action in &actions {
        for (index, screen) in screens.iter().enumerate() {
            assert_eq!(
                action.available_on(*screen),
                expected(action)[index],
                "{action:?} on {screen:?}"
            );
        }
    }
}

#[test]
fn executing_a_hidden_command_never_panics_or_changes_state() {
    for screen in [
        HelpScreen::Trace,
        HelpScreen::Overview,
        HelpScreen::UpgradeView,
    ] {
        for action in [
            PaletteAction::SwitchContext,
            PaletteAction::ChangeScope,
            PaletteAction::ToggleUpgradable,
            PaletteAction::OpenUpgradeView,
        ] {
            if action.available_on(screen) {
                continue;
            }
            let mut app = palette_screen_app(screen);
            app.open_palette();
            let upgrade_view = app.upgrade_view;
            assert!(matches!(app.execute_palette_action(action), UiAction::None));
            assert!(app.modal.is_none() && !app.upgradable_only);
            assert_eq!(app.upgrade_view, upgrade_view);
            assert_eq!(app.mode, InputMode::Normal);
        }
    }
}

#[test]
fn palette_upgradable_toggles_the_overview_filter() {
    let mut app = overview_app();
    app.open_palette();
    app.input = "upgradable".into();
    assert!(
        app.palette_entries()
            .iter()
            .any(|entry| entry.action == PaletteAction::ToggleUpgradable)
    );
    app.execute_palette_action(PaletteAction::ToggleUpgradable);
    assert!(app.upgradable_only);
    app.execute_palette_action(PaletteAction::ToggleUpgradable);
    assert!(!app.upgradable_only);
}

#[test]
fn upgradable_visible_cache_follows_the_flag_and_revision_stamp_only() {
    let mut app = overview_app();
    let base = app.visible_shared();
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![
        revision("db-1", "db", 1, "XDb"),
        revision("db-3", "db", 3, "XDb"),
        revision("db-2", "db", 2, "XApp"),
    ]));
    assert!(
        Arc::ptr_eq(&base, &app.visible_shared()),
        "revisions do not matter while the filter is off"
    );
    app.status = "unrelated".into();
    app.marked.clear();
    assert!(Arc::ptr_eq(&base, &app.visible_shared()));

    app.upgradable_only = true;
    let on = app.visible_shared();
    assert!(!Arc::ptr_eq(&base, &on));
    assert!(Arc::ptr_eq(&on, &app.visible_shared()));
    app.status = "still unrelated".into();
    assert!(Arc::ptr_eq(&on, &app.visible_shared()));

    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![]));
    let refreshed = app.visible_shared();
    assert!(!Arc::ptr_eq(&on, &refreshed));
    assert!(refreshed.is_empty());
}

#[test]
fn overview_footer_keeps_mark_and_pause_before_the_upgrade_hints() {
    let groups = overview_footer_groups(false);
    let typical = footer_text(&overview_app(), 150, 30);
    assert!(
        typical.contains("Space:mark") && typical.contains("p:pause"),
        "{typical}"
    );
    let order = [
        "?:help",
        "d:describe",
        "Space:mark",
        "p:pause",
        "u:upgrade",
        "a:mark upgradable",
        "f:reconcile",
        "s:status",
        "Left/Right",
        "t:trace",
        "v:upgradable",
    ];
    let mut previous_width = usize::MAX;
    for width in (30..=200).rev() {
        let line = fit_hints(&groups, width);
        let kept = order.iter().filter(|hint| line.contains(**hint)).count();
        let prefix = order.iter().take(kept).all(|hint| line.contains(*hint));
        assert!(prefix, "{width}: {line}");
        assert!(line.width() <= previous_width);
        previous_width = line.width();
    }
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

#[test]
fn help_documents_the_upgradable_filter() {
    let help = help::help_lines(HelpScreen::Overview).join("\n");
    assert!(help.contains("  v                 show only resources with upgrades"));
    assert!(help.contains(":upgradable"));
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

#[test]
fn overview_brackets_step_through_three_levels_in_both_directions() {
    let mut app = nested_overview_app();
    assert_eq!(
        app.overview.as_ref().unwrap().expansion,
        screen::Expansion::Default
    );
    let all = ["[XApp]", "solo", "[XDb]", "top", "mid", "leaf"];
    assert_eq!(visible_names(&app), all);
    let level = |app: &App| app.overview.as_ref().unwrap().expansion;

    key(&mut app, KeyCode::Char('['));
    assert_eq!(level(&app), screen::Expansion::Collapsed);
    assert_eq!(visible_names(&app), ["[XApp]", "[XDb]"]);
    assert_eq!(app.status, "Collapsed to groups");
    key(&mut app, KeyCode::Char(']'));
    assert_eq!(level(&app), screen::Expansion::Default);
    assert_eq!(
        visible_names(&app),
        ["[XApp]", "solo", "[XDb]", "top", "mid"]
    );
    assert_eq!(app.status, "Default expansion");
    key(&mut app, KeyCode::Char(']'));
    assert_eq!(level(&app), screen::Expansion::Expanded);
    assert_eq!(visible_names(&app), all);
    assert_eq!(app.status, "Expanded all");
    key(&mut app, KeyCode::Char('['));
    assert_eq!(level(&app), screen::Expansion::Default);
    assert_eq!(
        visible_names(&app),
        ["[XApp]", "solo", "[XDb]", "top", "mid"]
    );
    key(&mut app, KeyCode::Char('['));
    assert_eq!(level(&app), screen::Expansion::Collapsed);
}

#[test]
fn the_ends_reapply_their_level_and_say_so_when_nothing_changes() {
    let mut app = nested_overview_app();
    key(&mut app, KeyCode::Char('['));
    key(&mut app, KeyCode::Char('['));
    assert_eq!(app.status, "Already fully collapsed");
    app.set_selection(1);
    key(&mut app, KeyCode::Right);
    assert_eq!(visible_names(&app), ["[XApp]", "[XDb]", "top"]);
    key(&mut app, KeyCode::Char('['));
    assert_eq!(
        visible_names(&app),
        ["[XApp]", "[XDb]"],
        "hand-opened rows close again"
    );
    assert_eq!(app.status, "Collapsed to groups");

    key(&mut app, KeyCode::Char(']'));
    key(&mut app, KeyCode::Char(']'));
    key(&mut app, KeyCode::Char(']'));
    assert_eq!(app.status, "Already fully expanded");
    select_named(&mut app, "top");
    key(&mut app, KeyCode::Left);
    assert!(!visible_names(&app).contains(&"mid".to_owned()));
    key(&mut app, KeyCode::Char(']'));
    assert!(
        visible_names(&app).contains(&"leaf".to_owned()),
        "hand-closed rows open again"
    );
    assert_eq!(app.status, "Expanded all");
}

#[test]
fn hand_toggles_change_rows_but_not_the_level() {
    let mut app = nested_overview_app();
    select_named(&mut app, "mid");
    key(&mut app, KeyCode::Right);
    key(&mut app, KeyCode::Left);
    key(&mut app, KeyCode::Left);
    assert_eq!(
        app.overview.as_ref().unwrap().expansion,
        screen::Expansion::Default
    );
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
fn the_highlighted_resource_survives_every_level_change() {
    let mut app = managed_overview_app();
    key(&mut app, KeyCode::Char(']'));
    select_named(&mut app, "bucket-deep");
    let selected = |app: &App| {
        let node = app.selected_node().unwrap();
        match node.role {
            NodeRole::Header => format!("[{}]", node.resource_kind.kind),
            NodeRole::Resource => node.identity.name.clone(),
        }
    };
    assert_eq!(selected(&app), "bucket-deep");
    key(&mut app, KeyCode::Char('['));
    assert_eq!(
        selected(&app),
        "mid",
        "a hidden row falls back to its parent"
    );
    key(&mut app, KeyCode::Char('['));
    assert_eq!(selected(&app), "[XDb]");
    key(&mut app, KeyCode::Char(']'));
    assert_eq!(
        selected(&app),
        "[XDb]",
        "the same row, though rows appeared above it"
    );
    assert!(app.selection.visible_index > 1);
    key(&mut app, KeyCode::Char(']'));
    assert_eq!(selected(&app), "[XDb]");
    select_named(&mut app, "mid");
    key(&mut app, KeyCode::Char('['));
    assert_eq!(selected(&app), "mid");
    key(&mut app, KeyCode::Char(']'));
    key(&mut app, KeyCode::Char(']'));
    assert_eq!(selected(&app), "mid");
}

#[test]
fn a_context_switch_resets_the_level() {
    let mut app = connected_overview_app();
    app.overview.as_mut().unwrap().expansion = screen::Expansion::Expanded;
    app.connection.begin_switch("dev".into());
    app.commit_context_switch();
    assert_eq!(
        app.overview.as_ref().unwrap().expansion,
        screen::Expansion::Default
    );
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
fn overview_bracket_with_an_active_filter_does_not_hide_matches() {
    let mut app = nested_overview_app();
    app.filter = "leaf".into();
    key(&mut app, KeyCode::Char('['));
    assert_eq!(visible_names(&app), ["[XDb]", "top", "mid", "leaf"]);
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

#[test]
fn nested_composites_start_collapsed_while_groups_and_roots_stay_expanded() {
    let app = managed_overview_app();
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
fn right_bracket_stays_expanded_after_a_refresh_and_left_bracket_stays_collapsed() {
    let mut app = managed_overview_app();
    key(&mut app, KeyCode::Char(']'));
    assert!(visible_names(&app).contains(&"role-deep".to_owned()));
    reload_managed(&mut app, false);
    assert!(visible_names(&app).contains(&"role-deep".to_owned()));
    key(&mut app, KeyCode::Char('['));
    key(&mut app, KeyCode::Char('['));
    reload_managed(&mut app, false);
    assert_eq!(visible_names(&app), ["[XApp]", "[XDb]"]);
}

#[test]
fn text_filters_ignore_the_default_collapse() {
    let mut app = managed_overview_app();
    app.filter = "role-deep".into();
    assert_eq!(visible_names(&app), ["[XDb]", "top", "mid", "role-deep"]);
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
fn headers_roll_up_the_health_of_managed_resources() {
    let mut app = managed_overview_app();
    key(&mut app, KeyCode::Char(']'));
    let nodes = &app.snapshot.as_ref().unwrap().nodes;
    let header = nodes
        .iter()
        .find(|n| n.role == NodeRole::Header && n.resource_kind.kind == "XDb")
        .unwrap();
    assert_ne!(header.health, Health::Healthy);
}

#[test]
fn upgrade_keys_and_the_filter_ignore_managed_resources_but_pause_works_on_them() {
    let mut app = managed_overview_app();
    key(&mut app, KeyCode::Char(']'));
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![]));
    let infos = app.upgrade_infos().unwrap();
    let nodes = &app.snapshot.as_ref().unwrap().nodes;
    for (index, node) in nodes.iter().enumerate() {
        if !node.is_composite() {
            assert!(
                infos.by_node[index].plan.is_none(),
                "{}",
                node.identity.name
            );
        }
    }
    key(&mut app, KeyCode::Char('a'));
    assert!(app.marked.is_empty());
    select_named(&mut app, "bucket-top");
    key(&mut app, KeyCode::Char('u'));
    assert!(app.modal.is_none());
    let UiAction::SetPaused(targets, true) = key(&mut app, KeyCode::Char('p')) else {
        panic!("expected pause on a managed resource");
    };
    assert_eq!(targets[0].identity.name, "bucket-top");
    key(&mut app, KeyCode::Char('v'));
    assert_eq!(visible_names(&app), Vec::<String>::new());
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

fn picker_state(app: &App) -> (String, usize) {
    let Some(Modal::ContextPicker { filter, cursor, .. }) = &app.modal else {
        panic!("expected the context picker");
    };
    (filter.clone(), *cursor)
}

fn type_text(app: &mut App, text: &str) {
    for character in text.chars() {
        key(app, KeyCode::Char(character));
    }
}

#[test]
fn ctx_is_a_palette_command_and_opens_the_picker_marking_the_current_context() {
    let mut app = connected_overview_app();
    app.open_palette();
    app.input = "ctx".into();
    assert!(
        app.palette_entries()
            .iter()
            .any(|entry| entry.action == PaletteAction::SwitchContext && entry.label == "ctx")
    );
    app.open_context_picker_with(context_entries(), Some("prod".into()));
    let rendered = render_to_string(&app, 100, 30);
    assert!(rendered.contains("Switch context"), "{rendered}");
    let row = |name: &str| {
        rendered
            .lines()
            .find(|line| {
                line.contains(name) && line.contains("eks")
                    || line.contains("kind-dev") && name == "dev"
            })
            .unwrap_or_else(|| panic!("{name}: {rendered}"))
            .to_owned()
    };
    assert!(row("prod").contains("● prod"), "{}", row("prod"));
    assert!(row("prod").contains("eks-prod"));
    assert!(!row("staging").contains('●'));
    assert!(row("dev").contains("kind-dev"));
    let order: Vec<_> = ["dev", "prod", "staging"]
        .iter()
        .map(|name| rendered.find(&format!(" {name}")).unwrap())
        .collect();
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{order:?}");
    app.config.ui.ascii = true;
    assert!(render_to_string(&app, 100, 30).contains("* prod"));
}

#[test]
fn the_picker_filters_by_typing_and_treats_q_j_k_as_text() {
    let mut app = connected_overview_app();
    app.open_context_picker_with(context_entries(), Some("prod".into()));
    type_text(&mut app, "EKS");
    assert_eq!(picker_state(&app), ("EKS".into(), 0));
    key(&mut app, KeyCode::Down);
    assert_eq!(picker_state(&app).1, 1);
    key(&mut app, KeyCode::Down);
    assert_eq!(picker_state(&app).1, 1, "clamped to the two matches");
    type_text(&mut app, "qjk");
    assert_eq!(picker_state(&app), ("EKSqjk".into(), 0));
    assert!(render_to_string(&app, 100, 30).contains("No matching contexts"));
    for _ in 0..3 {
        key(&mut app, KeyCode::Backspace);
    }
    assert_eq!(picker_state(&app).0, "EKS");
    press_with(&mut app, KeyCode::Char('j'), KeyModifiers::CONTROL);
    assert_eq!(picker_state(&app).1, 1);
    press_with(&mut app, KeyCode::Char('k'), KeyModifiers::CONTROL);
    assert_eq!(picker_state(&app).1, 0);
    key(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
    assert_eq!(app.connection.epoch, 0);
}

fn press_with(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> UiAction {
    app.handle_key(KeyEvent::new(code, modifiers), DEFAULT_AREA)
}

#[tokio::test]
async fn enter_switches_to_the_highlighted_context_and_the_current_one_does_nothing() {
    let mut app = connected_overview_app();
    app.open_context_picker_with(context_entries(), Some("dev".into()));
    key(&mut app, KeyCode::Down);
    let UiAction::ConnectContext { epoch, context } = key(&mut app, KeyCode::Enter) else {
        panic!("expected a connect");
    };
    assert_eq!((epoch, context.as_str()), (1, "prod"));
    assert!(app.modal.is_none());
    assert_eq!(app.status, "Connecting to prod...");
    assert_eq!(app.connection.pending.as_deref(), Some("prod"));

    let mut app = connected_overview_app();
    app.open_context_picker_with(context_entries(), Some("prod".into()));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    let UiAction::ConnectContext { context, .. } = key(&mut app, KeyCode::Enter) else {
        panic!("expected a connect");
    };
    assert_eq!(context, "staging");

    let mut same = connected_overview_app();
    same.kubernetes = Some(fake_kubernetes());
    same.open_context_picker_with(context_entries(), Some("dev".into()));
    assert!(matches!(key(&mut same, KeyCode::Enter), UiAction::None));
    assert!(same.modal.is_none());
    assert_eq!(same.connection.epoch, 0);
    assert!(same.connection.pending.is_none());
}

#[test]
fn context_switching_is_refused_during_changes_and_before_connecting() {
    let mut trace = app();
    trace.connection.initial_done = true;
    assert!(matches!(
        trace.execute_palette_action(PaletteAction::SwitchContext),
        UiAction::None
    ));
    assert!(trace.modal.is_none() && trace.status.is_empty());

    let mut busy = connected_overview_app();
    busy.active_mutations
        .insert(busy.snapshot.as_ref().unwrap().nodes[1].identity.clone());
    busy.execute_palette_action(PaletteAction::SwitchContext);
    assert!(busy.modal.is_none());
    assert!(busy.status.contains("running changes"), "{}", busy.status);
    assert!(matches!(
        busy.begin_context_switch("dev", None),
        UiAction::None
    ));
    assert_eq!(busy.connection.epoch, 0);

    let mut early = overview_app();
    early.execute_palette_action(PaletteAction::SwitchContext);
    assert!(early.status.contains("Still connecting"));

    let mut empty = connected_overview_app();
    empty.open_context_picker_with(Vec::new(), None);
    assert!(empty.modal.is_none());
    assert_eq!(empty.status, "No contexts in the kubeconfig");
}

#[test]
fn only_the_latest_connect_result_commits_and_a_failure_changes_nothing() {
    let mut app = connected_overview_app();
    let UiAction::ConnectContext { epoch: first, .. } =
        app.begin_context_switch("dev", Some("prod"))
    else {
        panic!("expected a connect");
    };
    let UiAction::ConnectContext { epoch: second, .. } =
        app.begin_context_switch("staging", Some("prod"))
    else {
        panic!("expected a connect");
    };
    assert_eq!(
        app.connection.classify(first, true),
        contexts::ConnectionEvent::Stale
    );
    assert_eq!(app.connection.pending.as_deref(), Some("staging"));

    let before = visible_names(&app);
    let selection = app.selection.visible_index;
    app.filter = "x".into();
    assert_eq!(
        app.connection.classify(second, false),
        contexts::ConnectionEvent::SwitchFailed("staging".into())
    );
    app.fail_context_switch("staging", "refused");
    assert_eq!(app.status, "Could not connect to staging: refused");
    assert_eq!(app.cli.context, None);
    assert_eq!(app.kube_context, "prod");
    assert_eq!(app.filter, "x");
    assert_eq!(app.selection.visible_index, selection);
    app.filter.clear();
    assert_eq!(visible_names(&app), before);
    assert!(app.overview.as_ref().unwrap().counts.xrs > 0);
}

#[test]
fn committing_a_switch_resets_cluster_state_and_keeps_ui_preferences() {
    let mut app = connected_overview_app();
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![revision(
        "db-1", "db", 1, "XDb",
    )]));
    app.revisions.mark_pending(
        app.snapshot.as_ref().unwrap().nodes[1].identity.clone(),
        "db-3".into(),
    );
    let revisions_before = app.revisions.stamp();
    select_named(&mut app, "old");
    app.filter = "o".into();
    app.find = "f".into();
    app.kind_filter = Some(resource_kind("example.io", "XDb"));
    app.health_filter = HealthFilter::Unhealthy;
    app.upgradable_only = true;
    app.excluded_kinds
        .insert(resource_kind("example.io", "XApp"));
    app.marked.insert(
        app.snapshot.as_ref().unwrap().nodes[1].identity.clone(),
        None,
    );
    app.upgrade_marked.insert(
        app.snapshot.as_ref().unwrap().nodes[1].identity.clone(),
        None,
    );
    app.collapsed
        .insert(app.snapshot.as_ref().unwrap().nodes[0].identity.clone());
    app.resource_scroll = 3;
    app.resource_horizontal_scroll = 5;
    app.status = "old status".into();
    app.trace_failed = true;
    app.paused = true;
    app.show_logical_name = true;
    app.show_external_name = true;
    app.show_management_policies = true;
    app.config.ui.ascii = true;
    app.config.read_only = true;
    let theme_name = app.theme.resolved_name.clone();
    let generation = app.overview.as_ref().unwrap().generation;
    let settle = app.overview.as_ref().unwrap().settle_epoch;
    {
        let overview = app.overview.as_mut().unwrap();
        overview.mark_in_flight();
        overview.total = 9;
        overview.type_count = 3;
        overview.listed = 4;
        overview.skipped.push(crate::overview::SkippedType {
            kind: "K".into(),
            group: "g".into(),
            reason: "r".into(),
        });
    }
    app.connection.begin_switch("dev".into());

    app.commit_context_switch();

    assert_eq!(app.cli.context.as_deref(), Some("dev"));
    assert_eq!(app.kube_context, "dev");
    assert_eq!(app.overview_context().as_deref(), Some("dev"));
    assert!(header_line(&app, 100).contains("ctx:dev"));
    assert!(app.snapshot.is_none());
    assert_eq!(app.selection.visible_index, 0);
    assert_eq!(
        (app.resource_scroll, app.resource_horizontal_scroll),
        (0, 0)
    );
    assert!(app.collapsed.is_empty() && app.marked.is_empty() && app.upgrade_marked.is_empty());
    assert!(app.filter.is_empty() && app.find.is_empty());
    assert!(app.kind_filter.is_none() && app.excluded_kinds.is_empty());
    assert_eq!(app.health_filter, HealthFilter::All);
    assert!(!app.upgradable_only && !app.trace_failed);
    assert!(!app.revisions.has_cache() && app.revisions.stamp() != revisions_before);
    assert!(!app.revisions.pending_contains(&crate::model::Identity {
        group: "example.io".into(),
        version: String::new(),
        kind: "XDb".into(),
        namespace: Some("apps".into()),
        name: "old".into(),
    }));
    assert_eq!(app.status, "Switched to dev");
    assert!(app.connection.pending.is_none());
    let overview = app.overview.as_ref().unwrap();
    assert_eq!(overview.generation, generation + 1);
    assert_eq!(overview.settle_epoch, settle + 1);
    assert!(
        !overview.in_flight(),
        "the old cluster's load was cancelled"
    );
    assert!(!overview.pending);
    assert_eq!(overview.counts, screen::OverviewCounts::default());
    assert_eq!(
        (overview.total, overview.type_count, overview.listed),
        (0, 0, 0)
    );
    assert!(overview.skipped.is_empty() && overview.seen.is_empty() && overview.stash.is_none());

    assert!(app.paused && app.show_logical_name && app.show_external_name);
    assert!(app.show_management_policies && app.config.ui.ascii && app.config.read_only);
    assert_eq!(app.theme.resolved_name, theme_name);

    let stale = overview.generation.wrapping_sub(1);
    app.apply_overview(stale, Ok(overview_load(&[("old", "XDb", "db-1")])));
    assert!(
        app.snapshot.is_none(),
        "the old cluster's load is discarded"
    );
    assert!(!app.overview.as_ref().unwrap().in_flight());
    assert!(render_to_string(&app, 100, 30).contains("Loading composite resources"));
    assert_eq!(app.tree_area(Rect::new(0, 0, 150, 30)).unwrap().y, 6);
}

#[tokio::test]
async fn committing_a_switch_cancels_the_old_loads_and_frees_the_slot_at_once() {
    let mut app = connected_overview_app();
    let load = tokio::spawn(std::future::pending::<()>());
    let discovery = tokio::spawn(std::future::pending::<()>());
    {
        let overview = app.overview.as_mut().unwrap();
        overview.load = Some(screen::RunningLoad {
            generation: overview.generation,
            task: Some(load.abort_handle()),
        });
        overview.pending = true;
    }
    app.revision_task = Some(discovery.abort_handle());
    let _ = app.revisions.begin_refresh();
    assert!(app.revisions.is_refreshing());

    app.connection.begin_switch("dev".into());
    app.commit_context_switch();

    assert!(load.await.unwrap_err().is_cancelled());
    assert!(discovery.await.unwrap_err().is_cancelled());
    let overview = app.overview.as_ref().unwrap();
    assert!(!overview.in_flight() && !overview.pending);
    assert!(
        !app.revisions.is_refreshing(),
        "discovery may start at once"
    );
    assert!(app.revision_task.is_none());
}

#[test]
fn a_late_result_from_the_old_cluster_never_frees_the_new_clusters_load() {
    let mut app = connected_overview_app();
    let old = app.overview.as_ref().unwrap().generation;
    app.connection.begin_switch("dev".into());
    app.commit_context_switch();
    {
        let overview = app.overview.as_mut().unwrap();
        overview.generation += 1;
        overview.mark_in_flight();
    }
    app.apply_overview(old, Ok(overview_load(&[("old", "XDb", "db-1")])));
    assert!(app.snapshot.is_none());
    assert!(
        app.overview.as_ref().unwrap().in_flight(),
        "two loads on one cluster never overlap"
    );
    let current = app.overview.as_ref().unwrap().generation;
    assert!(!app.overview_refresh_due());
    app.overview.as_mut().unwrap().pending = true;
    assert!(!app.overview_refresh_due());
    app.apply_overview(current, Err("done".into()));
    assert!(app.overview_refresh_due());
}

#[test]
fn content_results_from_before_a_switch_are_dropped_but_mutations_still_report() {
    let mut app = connected_overview_app();
    let before = app.connection.content;
    let identity = app.snapshot.as_ref().unwrap().nodes[1].identity.clone();
    let content_kinds = [
        ActionKind::Describe(identity.clone()),
        ActionKind::Yaml(identity.clone()),
        ActionKind::Events(identity.clone()),
    ];
    let mutations = [
        ActionKind::Delete(DeletePropagation::Foreground),
        ActionKind::SetPaused(true),
        ActionKind::Reconcile,
        ActionKind::RemoveFinalizers,
        ActionKind::UpgradeRevision,
    ];
    for kind in content_kinds.iter().chain(&mutations) {
        assert!(app.accepts_action_result(kind, before));
    }

    app.connection.begin_switch("dev".into());
    for kind in &content_kinds {
        assert!(
            app.accepts_action_result(kind, before),
            "a switch that has not committed drops nothing"
        );
    }
    app.commit_context_switch();
    for kind in &content_kinds {
        assert!(!app.accepts_action_result(kind, before), "{kind:?}");
        assert!(app.accepts_action_result(kind, app.connection.content));
    }
    for kind in &mutations {
        assert!(app.accepts_action_result(kind, before), "{kind:?}");
    }
    app.finish_action(
        &ActionKind::SetPaused(true),
        Some(identity),
        Err("boom".into()),
    );
    assert!(
        app.modal.is_some(),
        "the mutation error still opens its modal"
    );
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

fn branch_row(app: &App) -> Option<String> {
    rendered_tree(app, Rect::new(0, 0, 100, 20))
        .unwrap()
        .lines
        .into_iter()
        .find(|line| line.contains("XDb/branch"))
}

#[test]
fn the_disclosure_marker_follows_collapse_state_only_while_it_applies() {
    let mut app = collapsed_branch_app();
    assert!(branch_row(&app).unwrap().contains("▸ XDb/branch"));
    assert!(!visible_names(&app).contains(&"leaf".to_owned()));
    assert!(app.collapse_applies());
    app.kind_filter = Some(resource_kind("example.io", "XDb"));
    assert!(
        app.collapse_applies(),
        "the kind filter keeps collapse state"
    );
    app.kind_filter = None;

    app.filter = "leaf".into();
    assert!(!app.collapse_applies());
    assert!(
        branch_row(&app).unwrap().contains("▾ XDb/branch"),
        "text filter"
    );
    app.filter.clear();

    app.health_filter = HealthFilter::Unhealthy;
    assert!(
        branch_row(&app).unwrap().contains("▾ XDb/branch"),
        "health filter"
    );
    assert!(visible_names(&app).contains(&"leaf".to_owned()));
    app.health_filter = HealthFilter::All;

    open_upgrade(&mut app);
    assert!(branch_row(&app).unwrap().contains("▸ XDb/branch"));
    key(&mut app, KeyCode::Char('v'));
    assert!(app.upgradable_only && !app.collapse_applies());
    assert!(
        branch_row(&app).unwrap().contains("▾ XDb/branch"),
        "upgradable filter"
    );
    key(&mut app, KeyCode::Char('v'));
    assert!(
        branch_row(&app).unwrap().contains("▸ XDb/branch"),
        "no filter again"
    );
}

#[test]
fn a_filtered_out_child_does_not_change_the_marker_rule() {
    let mut app = collapsed_branch_app();
    app.filter = "branch".into();
    assert!(!visible_names(&app).contains(&"leaf".to_owned()));
    assert!(
        branch_row(&app).unwrap().contains("▸ XDb/branch"),
        "no visible child: the marker follows collapsed as before"
    );
}

#[test]
fn left_and_right_only_navigate_while_a_filter_ignores_collapse_state() {
    let mut app = collapsed_branch_app();
    app.health_filter = HealthFilter::Unhealthy;
    let hidden_before = app.collapsed.clone();
    select_named(&mut app, "branch");
    key(&mut app, KeyCode::Right);
    assert_eq!(app.selected_node().unwrap().identity.name, "leaf");
    assert_eq!(
        app.collapsed, hidden_before,
        "Right did not open hidden state"
    );
    key(&mut app, KeyCode::Left);
    assert_eq!(app.selected_node().unwrap().identity.name, "branch");
    key(&mut app, KeyCode::Left);
    assert_eq!(app.selected_node().unwrap().identity.name, "top");
    assert_eq!(
        app.collapsed, hidden_before,
        "Left did not collapse hidden state"
    );

    app.health_filter = HealthFilter::All;
    select_named(&mut app, "branch");
    key(&mut app, KeyCode::Right);
    assert!(
        app.collapsed.is_empty(),
        "without a filter Right still expands"
    );
    key(&mut app, KeyCode::Left);
    assert_eq!(app.collapsed.len(), 1, "and Left still collapses");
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

#[test]
fn scope_is_a_palette_command_and_opens_from_the_overview_only() {
    let mut scoped = scope_app();
    scoped.open_palette();
    scoped.input = "scope".into();
    assert!(
        scoped
            .palette_entries()
            .iter()
            .any(|entry| entry.action == PaletteAction::ChangeScope && entry.label == "scope")
    );
    open_scope(&mut scoped);
    assert!(matches!(scoped.modal, Some(Modal::ScopePicker { .. })));

    let mut trace = app();
    assert!(matches!(
        trace.execute_palette_action(PaletteAction::ChangeScope),
        UiAction::None
    ));
    assert!(trace.modal.is_none() && trace.status.is_empty());
}

#[test]
fn the_picker_starts_from_the_current_scope() {
    let mut app = scope_app();
    open_scope(&mut app);
    let (selection, _, _) = scope_modal(&app);
    assert!(selection.all && selection.entries.is_empty());

    app.modal = None;
    app.overview.as_mut().unwrap().scope =
        crate::overview::Scope::parse(&["databricks.azure.dai.nn.nl".into()]).unwrap();
    open_scope(&mut app);
    let rendered = render_to_string(&app, 150, 40);
    let line = |needle: &str| {
        rendered
            .lines()
            .find(|line| line.contains(needle))
            .unwrap_or_else(|| panic!("{needle}: {rendered}"))
            .to_owned()
    };
    assert!(line("All groups (no limit)").contains("[ ]"));
    assert!(line("allan.databricks.azure.dai.nn.nl").contains("[x]"));
    assert!(line("pieter.databricks.azure.dai.nn.nl").contains("[x]"));
    assert!(line("cpt.nn.nl").contains("[ ]"));
    assert!(
        line("databricks.azure.nn.nl  ").contains("[ ]"),
        "a sibling name is not covered"
    );
    assert!(line("allan.databricks.azure.dai.nn.nl").contains("3 types · 10 XRs"));
    assert!(rendered.contains("2 groups selected · 6 XR types"));
}

#[test]
fn the_picker_says_loading_until_a_load_delivers_the_groups() {
    let mut app = overview_app();
    {
        let overview = app.overview.as_mut().unwrap();
        overview.groups.clear();
        overview.groups_loaded = false;
    }
    open_scope(&mut app);
    let rendered = render_to_string(&app, 120, 30);
    assert!(rendered.contains("Loading API groups..."), "{rendered}");
    let generation = app.overview.as_ref().unwrap().generation;
    let mut load = overview_load(&[("old", "XDb", "db-1")]);
    load.groups = scope_groups();
    app.apply_overview(generation, Ok(load));
    let rendered = render_to_string(&app, 120, 30);
    assert!(!rendered.contains("Loading API groups..."));
    assert!(rendered.contains("cpt.nn.nl"), "{rendered}");
}

#[test]
fn typing_filters_space_toggles_and_all_groups_is_exclusive() {
    let mut app = scope_app();
    open_scope(&mut app);
    type_text(&mut app, "DATABRICKS");
    let rendered = render_to_string(&app, 120, 30);
    assert!(
        rendered.contains("+ use \"databricks\" (and subgroups)"),
        "{rendered}"
    );
    assert!(!rendered.contains("cpt.nn.nl"));
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    let (selection, filter, _) = scope_modal(&app);
    assert_eq!(filter, "DATABRICKS");
    assert!(!selection.all);
    assert_eq!(selection.entries.len(), 1);
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Up);
    key(&mut app, KeyCode::Char(' '));
    let (selection, _, _) = scope_modal(&app);
    assert!(selection.all && selection.entries.is_empty());
    for _ in 0..10 {
        key(&mut app, KeyCode::Backspace);
    }
    assert_eq!(scope_modal(&app).1, "");
    key(&mut app, KeyCode::Esc);
    assert!(app.modal.is_none());
    assert!(app.overview.as_ref().unwrap().scope.is_unlimited());
}

#[tokio::test]
async fn applying_the_scope_minimises_it_restarts_the_load_and_keeps_the_view() {
    let mut app = scope_app();
    let load = tokio::spawn(std::future::pending::<()>());
    let before_generation = {
        let overview = app.overview.as_mut().unwrap();
        overview.load = Some(screen::RunningLoad {
            generation: overview.generation,
            task: Some(load.abort_handle()),
        });
        overview.generation
    };
    app.filter = "keep".into();
    open_scope(&mut app);
    type_text(&mut app, "allan.dat");
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    for _ in 0..9 {
        key(&mut app, KeyCode::Backspace);
    }
    type_text(&mut app, "databricks.azure.dai.nn.nl");
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert_eq!(scope_modal(&app).0.entries.len(), 2);
    let snapshot_before = app.snapshot.clone().unwrap();
    assert!(matches!(key(&mut app, KeyCode::Enter), UiAction::Refresh));

    assert!(load.await.unwrap_err().is_cancelled());
    let overview = app.overview.as_ref().unwrap();
    assert_eq!(overview.scope.groups, ["databricks.azure.dai.nn.nl"]);
    assert!(overview.generation > before_generation);
    assert!(!overview.in_flight() && !overview.pending);
    assert_eq!(app.status, "Scope: databricks.azure.dai.nn.nl");
    assert!(Arc::ptr_eq(
        app.snapshot.as_ref().unwrap(),
        &snapshot_before
    ));
    assert_eq!(app.filter, "keep");
    assert!(app.modal.is_none());
    app.apply_overview(
        before_generation,
        Ok(overview_load(&[("zzz", "XDb", "db-1")])),
    );
    assert!(Arc::ptr_eq(
        app.snapshot.as_ref().unwrap(),
        &snapshot_before
    ));
}

#[test]
fn enter_with_nothing_checked_applies_the_highlighted_row_alone() {
    let mut app = scope_app();
    app.overview.as_mut().unwrap().scope =
        crate::overview::Scope::parse(&["cpt.nn.nl".into()]).unwrap();
    open_scope(&mut app);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(scope_modal(&app).0.entries.is_empty() && !scope_modal(&app).0.all);
    key(&mut app, KeyCode::Down);
    assert!(matches!(key(&mut app, KeyCode::Enter), UiAction::Refresh));
    let scope = &app.overview.as_ref().unwrap().scope;
    assert_eq!(scope.groups, ["databricks.azure.nn.nl"]);
}

#[test]
fn choosing_all_groups_clears_the_scope_and_the_manual_row_needs_a_valid_new_entry() {
    let mut app = scope_app();
    app.overview.as_mut().unwrap().scope =
        crate::overview::Scope::parse(&["cpt.nn.nl".into()]).unwrap();
    open_scope(&mut app);
    key(&mut app, KeyCode::Char(' '));
    assert!(matches!(key(&mut app, KeyCode::Enter), UiAction::Refresh));
    assert!(app.overview.as_ref().unwrap().scope.is_unlimited());
    assert_eq!(app.status, "Scope: all groups");

    open_scope(&mut app);
    for text in ["cpt.nn.nl", "a/b", "*.x.io"] {
        type_text(&mut app, text);
        assert!(!render_to_string(&app, 120, 30).contains("+ use"), "{text}");
        for _ in 0..text.len() {
            key(&mut app, KeyCode::Backspace);
        }
    }
    type_text(&mut app, "brand.new");
    assert!(render_to_string(&app, 120, 30).contains("+ use \"brand.new\" (and subgroups)"));
}

#[test]
fn a_context_switch_keeps_the_session_scope_but_forgets_the_groups() {
    let mut app = scope_app();
    app.connection.initial_done = true;
    app.overview.as_mut().unwrap().scope =
        crate::overview::Scope::parse(&["cpt.nn.nl".into()]).unwrap();
    app.connection.begin_switch("dev".into());
    app.commit_context_switch();
    let overview = app.overview.as_ref().unwrap();
    assert_eq!(overview.scope.groups, ["cpt.nn.nl"]);
    assert!(overview.groups.is_empty() && !overview.groups_loaded);
}

#[test]
fn the_scope_picker_renders_at_100_and_150_columns() {
    for width in [100u16, 150] {
        let mut app = scope_app();
        open_scope(&mut app);
        let rendered = render_to_string(&app, width, 36);
        for needle in [
            "Scope",
            "filter:",
            "[x] All groups (no limit)",
            "allan.databricks.azure.dai.nn.nl",
            "4 groups selected · 9 XR types",
            "Space:toggle",
        ] {
            if needle == "[x] All groups (no limit)" {
                assert!(rendered.contains("[x] All groups"), "{width}: {rendered}");
            } else {
                assert!(rendered.contains(needle), "{width} {needle}: {rendered}");
            }
        }
    }
}

#[test]
fn every_read_only_refusal_reads_as_a_sentence() {
    let press = |app: &mut App, code: KeyCode, modifiers: KeyModifiers| {
        press_with(app, code, modifiers);
    };
    let cases = [
        (KeyCode::Char('d'), KeyModifiers::CONTROL, "Deleting"),
        (
            KeyCode::Char('x'),
            KeyModifiers::CONTROL,
            "Removing finalizers",
        ),
        (
            KeyCode::Char('f'),
            KeyModifiers::NONE,
            "Requesting a reconcile",
        ),
        (KeyCode::Char('p'), KeyModifiers::NONE, "Pausing"),
        (KeyCode::Char('e'), KeyModifiers::NONE, "Editing"),
    ];
    for (code, modifiers, phrase) in cases {
        let mut app = app();
        app.config.read_only = true;
        press(&mut app, code, modifiers);
        assert_eq!(
            app.status,
            format!("{phrase} is disabled in read-only mode")
        );
    }
    let mut overview = overview_app();
    overview.config.read_only = true;
    key(&mut overview, KeyCode::Char('u'));
    assert_eq!(overview.status, "Upgrading is disabled in read-only mode");
    for change in [
        state::Change::Delete,
        state::Change::Edit,
        state::Change::Pause,
        state::Change::Reconcile,
        state::Change::RemoveFinalizers,
        state::Change::Upgrade,
    ] {
        assert!(change.phrase().chars().next().unwrap().is_uppercase());
    }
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
fn the_scope_row_counts_types_in_the_right_number() {
    for (types, scoped, expected) in [
        (0, 0, "Scope all groups"),
        (1, 1, "Scope all groups · 1 type"),
        (2, 2, "Scope all groups · 2 types"),
    ] {
        let mut app = overview_app();
        let overview = app.overview.as_mut().unwrap();
        overview.type_count = types;
        overview.scope_types = scoped;
        assert_eq!(panel_lines(&app, Some(80))[0].0, expected);
    }
    let mut limited = overview_app();
    let overview = limited.overview.as_mut().unwrap();
    overview.scope = crate::overview::Scope::parse(&["a.io".into()]).unwrap();
    overview.type_count = 1;
    overview.scope_types = 1;
    assert_eq!(
        panel_lines(&limited, Some(80))[0].0,
        "Scope a.io (+ subgroups) · 1 of 1 type"
    );
    limited.overview.as_mut().unwrap().type_count = 80;
    assert_eq!(
        panel_lines(&limited, Some(80))[0].0,
        "Scope a.io (+ subgroups) · 1 of 80 types"
    );
}

#[test]
fn the_scope_picker_counts_use_the_singular_for_exactly_one() {
    let mut app = scope_app();
    app.overview.as_mut().unwrap().groups = vec![
        crate::overview::GroupSummary {
            group: "one.io".into(),
            types: 1,
            xrs: Some(1),
        },
        crate::overview::GroupSummary {
            group: "two.io".into(),
            types: 2,
            xrs: Some(0),
        },
        crate::overview::GroupSummary {
            group: "three.io".into(),
            types: 3,
            xrs: None,
        },
    ];
    app.overview.as_mut().unwrap().scope =
        crate::overview::Scope::parse(&["one.io".into()]).unwrap();
    open_scope(&mut app);
    let rendered = render_to_string(&app, 120, 30);
    assert!(rendered.contains("1 type · 1 XR"), "{rendered}");
    assert!(rendered.contains("2 types · 0 XRs"), "{rendered}");
    assert!(
        rendered.contains("3 types") && !rendered.contains("3 types ·"),
        "an unfetched group shows no XR count: {rendered}"
    );
    assert!(
        rendered.contains("1 group selected · 1 XR type"),
        "{rendered}"
    );
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Char(' '));
    assert!(render_to_string(&app, 120, 30).contains("2 groups selected · 4 XR types"));
}

fn skip(kind: &str, group: &str, reason: &str) -> crate::overview::SkippedType {
    crate::overview::SkippedType {
        kind: kind.into(),
        group: group.into(),
        reason: reason.into(),
    }
}

fn resources_row(app: &App) -> String {
    panel_lines(app, Some(80))[0].1.clone().unwrap()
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

#[test]
fn the_resources_row_carries_a_persistent_marker_for_skipped_stale_and_unreadable_kinds() {
    let timed_out = |kind: &str| skip(kind, "g.io", "timed out after 15s");
    let forbidden = |kind: &str| skip(kind, "g.io", "not readable");
    let cases = [
        (vec![], vec![], ""),
        (vec![timed_out("A")], vec![], " · ⚠ 1 kind skipped"),
        (
            vec![timed_out("A"), timed_out("B")],
            vec![],
            " · ⚠ 2 kinds skipped",
        ),
        (vec![], vec![timed_out("A")], " · ⚠ 1 kind stale"),
        (
            vec![],
            vec![timed_out("A"), timed_out("B")],
            " · ⚠ 2 kinds stale",
        ),
        (vec![forbidden("S")], vec![], " · 1 not readable"),
        (
            vec![timed_out("A"), forbidden("S"), forbidden("T")],
            vec![timed_out("C")],
            " · ⚠ 1 kind skipped · ⚠ 1 kind stale · 2 not readable",
        ),
    ];
    for (skipped, stale, marker) in cases {
        let mut app = overview_app();
        let generation = app.overview.as_ref().unwrap().generation;
        app.apply_overview(generation, Ok(load_with(skipped, stale)));
        let row = resources_row(&app);
        assert!(
            row.ends_with(&format!("1 kind{marker}")),
            "{marker:?}: {row}"
        );
    }
}

#[test]
fn the_marker_is_ascii_without_the_warning_glyph_and_keeps_its_tones() {
    let mut app = overview_app();
    app.config.ui.ascii = true;
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(
        generation,
        Ok(load_with(
            vec![skip("A", "g.io", "boom"), skip("S", "g.io", "not readable")],
            vec![],
        )),
    );
    let row = resources_row(&app);
    assert!(
        row.ends_with("| ! 1 kind skipped | 1 not readable"),
        "{row}"
    );
    assert!(!row.contains('\u{26a0}'));
    let marker = panel::skip_marker(app.overview.as_ref().unwrap(), " · ", false);
    assert_eq!(
        marker.iter().map(|(_, tone)| *tone).collect::<Vec<_>>(),
        [inspector::Tone::Lag, inspector::Tone::Subtle]
    );
}

#[test]
fn the_marker_survives_a_narrow_resources_column_by_trimming_the_figures_first() {
    let mut app = overview_app();
    let generation = app.overview.as_ref().unwrap().generation;
    app.apply_overview(
        generation,
        Ok(load_with(vec![skip("A", "g.io", "boom")], vec![])),
    );
    let rows = panel::overview_panel_rows(&app, Some(40));
    let resources = rows[0].right.as_ref().unwrap();
    let text: String = resources
        .spans
        .iter()
        .map(|(text, _)| text.as_str())
        .collect();
    assert!(text.ends_with("⚠ 1 kind skipped"), "{text}");
    assert!(text.width() <= 40, "{text}");
}

#[test]
fn a_clean_load_has_no_marker_and_a_skip_never_overwrites_the_status_line() {
    let mut app = overview_app();
    let generation = app.overview.as_ref().unwrap().generation;
    app.status = "Marked 2 visible upgrades".into();
    app.apply_overview(
        generation,
        Ok(load_with(vec![skip("A", "g.io", "boom")], vec![])),
    );
    assert_eq!(app.status, "Marked 2 visible upgrades");
    assert!(resources_row(&app).contains("skipped"));
    app.apply_overview(generation, Ok(load_with(vec![], vec![])));
    assert!(!resources_row(&app).contains('⚠'));
    assert_eq!(app.status, "Marked 2 visible upgrades");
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
fn marking_and_discovery_statuses_use_the_right_number() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.status, "Marked 2 visible upgrades");
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.status, "Marked 0 visible upgrades");
    app.marked.clear();
    app.filter = "old".into();
    key(&mut app, KeyCode::Char('a'));
    assert_eq!(app.status, "Marked 1 visible upgrade");

    let mut view = app_for_upgrades();
    open_upgrade(&mut view);
    let generation = view.revisions.begin_refresh();
    view.apply_revisions(generation, Ok(Vec::new()));
    assert_eq!(view.status, "0 revision upgrades available");
}

#[test]
fn exclusion_and_finalizer_counts_use_the_right_number() {
    let mut app = app();
    app.open_exclude_picker();
    key(&mut app, KeyCode::Char(' '));
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.status, "1 resource kind excluded");
    app.open_exclude_picker();
    key(&mut app, KeyCode::Char('x'));
    key(&mut app, KeyCode::Enter);
    assert!(
        app.status.ends_with("resource kinds excluded"),
        "{}",
        app.status
    );
    app.open_exclude_picker();
    key(&mut app, KeyCode::Char('a'));
    key(&mut app, KeyCode::Enter);
    assert_eq!(app.status, "All resource kinds shown");
}

#[test]
fn overview_p_toggles_pause_on_marked_rows_and_read_only_blocks_it() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('a'));
    let UiAction::SetPaused(targets, true) = key(&mut app, KeyCode::Char('p')) else {
        panic!("expected pause");
    };
    assert_eq!(targets.len(), 2);

    app.config.read_only = true;
    assert!(matches!(key(&mut app, KeyCode::Char('p')), UiAction::None));
    assert!(app.status.contains("read-only"));
    key(&mut app, KeyCode::Char('u'));
    assert!(app.modal.is_none());
    assert!(app.status.contains("read-only"));
}

#[test]
fn overview_does_not_offer_delete_finalizers_or_edit() {
    let mut app = overview_app();
    select_named(&mut app, "old");
    for event in [
        KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL),
        KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL),
        KeyEvent::new(KeyCode::Char('e'), KeyModifiers::NONE),
    ] {
        app.status.clear();
        assert!(matches!(
            app.handle_key(event, DEFAULT_AREA),
            UiAction::None
        ));
        assert_eq!(app.status, screen::OVERVIEW_UNAVAILABLE, "{event:?}");
        assert!(app.modal.is_none());
    }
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

#[test]
fn overview_counts_split_roots_from_nested_and_count_attention_and_paused() {
    let nested = xr_json("nested", "XApp", false, false, &[]);
    let roots = vec![
        xr_json("a", "XDb", true, false, &[nested]),
        xr_json("b", "XDb", false, true, &[]),
        xr_json("c", "XApp", true, false, &[]),
    ];
    let roots = roots
        .into_iter()
        .map(|root| serde_json::from_value(root).unwrap())
        .collect();
    let snapshot = Snapshot::project_forest(roots).unwrap();
    assert_eq!(
        screen::overview_counts(&snapshot),
        screen::OverviewCounts {
            xrs: 4,
            managed: 0,
            roots: 3,
            kinds: 2,
            need_attention: 2,
            paused: 1,
        }
    );
    assert_eq!(
        screen::overview_counts(&Snapshot::project_forest(Vec::new()).unwrap()),
        screen::OverviewCounts::default()
    );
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
fn screen_layout_without_a_panel_matches_the_trace_table_area() {
    for (width, height) in [(32, 8), (80, 24), (150, 42)] {
        let area = Rect::new(0, 0, width, height);
        let layout = screen_layout(area, 0).unwrap();
        assert!(layout.panel.is_none());
        assert_eq!(layout.table, Rect::new(0, 1, width, height - 3));
        assert_eq!(app().tree_area(area), Some(layout.table));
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
    assert_eq!(trace.tree_area(area), resource_tree_area(area));
    assert!(trace.screen_layout(area).unwrap().panel.is_none());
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
fn the_upgrade_column_fits_every_state_label() {
    use upgrade::UpgradeState::*;
    for ascii in [false, true] {
        for state in [
            UpToDate,
            Available,
            Automatic,
            NotApplicable,
            NoRevision,
            UnknownRevision,
            Checking,
            Upgrading,
            Failed,
        ] {
            assert!(
                state.label(ascii).width() <= render::UPGRADE_WIDTH,
                "{state:?}"
            );
        }
    }
}

#[test]
fn trace_and_upgrade_screens_keep_their_own_column_sets() {
    let mut trace = app();
    let area = Rect::new(0, 0, 150, 30);
    let header = |app: &App| {
        tree_table_plan(app, app.tree_area(area).unwrap(), &app.visible_shared())
            .unwrap()
            .header()
    };
    let text = header(&trace);
    assert!(text.contains("GROUP") && text.contains("SYNCED LAST") && text.contains("READY LAST"));
    assert!(!text.contains("NAMESPACE") && !text.contains("CURRENT"));
    trace.upgrade_view = true;
    let text = header(&trace);
    assert!(text.contains("GROUP") && text.contains("UPGRADE") && !text.contains("READY"));
    assert_eq!(trace.column_set(), render::ColumnSet::Upgrade);
    assert_eq!(overview_app().column_set(), render::ColumnSet::Overview);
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
fn kind_header_rows_show_group_and_count_bold_in_group_colour_with_blank_cells() {
    let app = overview_app();
    let area = Rect::new(0, 0, 150, 30);
    let rendered = render_to_string(&app, 150, 30);
    let line = rendered
        .lines()
        .find(|line| line.contains("XDb.example.io (2)"))
        .unwrap();
    assert!(line.contains("▾ XDb.example.io (2)"), "{line}");
    assert!(
        !line.contains('-') && !line.contains("apps") && !line.contains("db"),
        "{line}"
    );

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
    let (column, row) = find("XDb.example.io").unwrap();
    let kind_cell = buffer.cell((column, row)).unwrap();
    assert!(kind_cell.modifier.contains(Modifier::BOLD));
    assert_eq!(kind_cell.fg, app.theme.group_row().fg.unwrap_or_default());
    let (count_column, _) = find("(2)").unwrap();
    let count_cell = buffer.cell((count_column, row)).unwrap();
    assert_eq!(count_cell.fg, app.theme.subtle().fg.unwrap_or_default());
    let (resource_column, resource_row) = find("XDb/new").unwrap();
    assert!(
        !buffer
            .cell((resource_column, resource_row))
            .unwrap()
            .modifier
            .contains(Modifier::BOLD)
    );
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

#[test]
fn the_selected_group_header_is_bold_only_without_colours() {
    let mut app = overview_app();
    app.theme = app_with_theme("catppuccin-mocha", crate::config::ColorMode::Never).theme;
    let style = inspector::Tone::GroupRow.style(&app.theme);
    assert_eq!(style.fg, None);
    assert!(style.add_modifier.contains(Modifier::BOLD));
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
fn panel_upgrades_row_reports_checking_unavailable_and_marks() {
    use inspector::Tone;
    let mut app = overview_app();
    app.revisions = RevisionDiscovery::loading();
    assert_eq!(panel_lines(&app, None)[1].0, "Upgrades checking...");
    app.revisions = RevisionDiscovery::failed();
    assert_eq!(panel_lines(&app, None)[1].0, "Upgrades unavailable");
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![
        revision("db-1", "db", 1, "XDb"),
        revision("db-3", "db", 3, "XDb"),
        revision("db-2", "db", 2, "XApp"),
    ]));
    key(&mut app, KeyCode::Char('a'));
    let rows = panel::overview_panel_rows(&app, None);
    assert_eq!(panel_text(&rows[1]).0, "Upgrades 2 available · 2 marked");
    assert_eq!(panel_tones(&rows[1].left)[0], Tone::Resource);
    app.marked.clear();
    app.revisions = RevisionDiscovery::loaded(upgrade::RevisionIndex::new(vec![
        revision("db-1", "db", 1, "XDb"),
        revision("db-1", "db", 1, "XApp"),
    ]));
    let rows = panel::overview_panel_rows(&app, None);
    assert_eq!(panel_tones(&rows[1].left)[0], Tone::Revision);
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

fn header_line(app: &App, width: u16) -> String {
    render_to_string(app, width, 30)
        .lines()
        .next()
        .unwrap()
        .trim_matches('"')
        .to_owned()
}

#[test]
fn the_overview_header_shows_the_context_badge_like_a_trace_shows_its_namespace() {
    let mut app = overview_app();
    app.config.read_only = true;
    app.kube_context = "prod".into();
    let line = header_line(&app, 100);
    assert!(
        line.starts_with(" Overview  ctx:prod [read-only]"),
        "{line}"
    );
    assert!(
        line.trim_end()
            .ends_with(concat!("xpdelve v", env!("CARGO_PKG_VERSION")))
    );
    app.config.read_only = false;
    assert!(header_line(&app, 100).starts_with(" Overview  ctx:prod "));
    assert!(!header_line(&app, 100).contains("[read-only]"));
}

#[test]
fn the_startup_context_name_shows_in_the_badge_before_any_connect_succeeds() {
    let template = app();
    let build = |args: &[&str]| {
        let cli = Cli::parse_from(args);
        App::new_overview(
            template.config.clone(),
            config::default_path(),
            &cli,
            template.theme.clone(),
        )
    };
    let mut unknown = build(&["xpdelve"]);
    assert!(!header_line(&unknown, 100).contains("ctx:"));
    unknown.apply_context_resolved(0, None);
    assert!(
        !header_line(&unknown, 100).contains("ctx:"),
        "no name stays no badge"
    );
    assert_eq!(unknown.overview_context(), None);

    unknown.apply_context_resolved(0, Some("from-kubeconfig".into()));
    assert!(header_line(&unknown, 100).starts_with(" Overview  ctx:from-kubeconfig"));
    assert_eq!(
        unknown.overview_context().as_deref(),
        Some("from-kubeconfig")
    );
    assert!(!unknown.connection.initial_done, "still connecting");

    let mut given = build(&["xpdelve", "--context", "from-flag"]);
    assert!(header_line(&given, 100).contains("ctx:from-flag"));
    given.apply_context_resolved(0, Some("from-flag".into()));
    assert!(header_line(&given, 100).contains("ctx:from-flag"));
}

#[test]
fn a_name_for_an_older_connect_attempt_is_ignored() {
    let mut app = connected_overview_app();
    app.kube_context = "prod".into();
    app.connection.begin_switch("dev".into());
    app.apply_context_resolved(0, Some("stale".into()));
    assert_eq!(app.kube_context, "prod");
    app.apply_context_resolved(1, Some("during-switch".into()));
    assert_eq!(
        app.kube_context, "prod",
        "a switch already names its context"
    );
}

#[test]
fn the_overview_header_falls_back_to_the_cli_context_and_then_to_no_badge() {
    let template = app();
    let build = |args: &[&str]| {
        let cli = Cli::parse_from(args);
        App::new_overview(
            template.config.clone(),
            config::default_path(),
            &cli,
            template.theme.clone(),
        )
    };
    let given = build(&["xpdelve", "--context", "dev"]);
    assert!(header_line(&given, 100).starts_with(" Overview  ctx:dev"));
    let bare = build(&["xpdelve"]);
    let line = header_line(&bare, 100);
    assert!(!line.contains("ctx:"), "{line}");
    assert!(line.starts_with(" Overview"), "{line}");
    let mut resolved = build(&["xpdelve", "--context", "dev"]);
    resolved.kube_context = "resolved".into();
    assert!(header_line(&resolved, 100).contains("ctx:resolved"));
    let mut tiny = build(&["xpdelve", "--context", "a-very-long-context-name-indeed"]);
    tiny.config.read_only = true;
    assert!(!header_line(&tiny, 50).contains("ctx:"));
}

#[test]
fn the_panel_is_absent_on_the_trace_screen() {
    let rendered = render_to_string(&app(), 150, 30);
    for label in ["Summary", "Selected", "Upgrades"] {
        assert!(!rendered.contains(label), "{label}");
    }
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

#[test]
fn overview_footer_slots_read_enter_details_and_dim_without_details() {
    let mut app = managed_overview_app();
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
fn overview_enter_shows_problem_details_and_t_opens_the_trace_only_on_xr_rows() {
    let mut app = managed_overview_app();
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
    assert!(help.contains("less expanded (all, default, groups)"));
    assert!(help.contains("more expanded (groups, default, all)"));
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

#[tokio::test]
async fn every_mutation_and_the_trace_are_refused_while_a_switch_is_pending() {
    let refused = contexts::SWITCHING_STATUS;
    for (code, modifiers) in [
        (KeyCode::Char('p'), KeyModifiers::NONE),
        (KeyCode::Char('f'), KeyModifiers::NONE),
        (KeyCode::Char('u'), KeyModifiers::NONE),
        (KeyCode::Char('t'), KeyModifiers::NONE),
    ] {
        let mut app = switching_app();
        select_named(&mut app, "old");
        let action = press_with(&mut app, code, modifiers);
        assert!(matches!(action, UiAction::None), "{code:?}");
        assert_eq!(app.status, refused, "{code:?}");
        assert!(
            app.modal.is_none() && app.screen == Screen::Overview,
            "{code:?}"
        );
    }
    for (code, modifiers) in [
        (KeyCode::Char('d'), KeyModifiers::CONTROL),
        (KeyCode::Char('x'), KeyModifiers::CONTROL),
        (KeyCode::Char('p'), KeyModifiers::NONE),
        (KeyCode::Char('f'), KeyModifiers::NONE),
        (KeyCode::Char('e'), KeyModifiers::NONE),
    ] {
        let mut trace = app();
        trace.connection.begin_switch("dev".into());
        let action = press_with(&mut trace, code, modifiers);
        assert!(matches!(action, UiAction::None), "{code:?}");
        assert_eq!(trace.status, refused, "{code:?}");
        assert!(trace.modal.is_none(), "{code:?}");
    }
    let mut upgrade = app_for_upgrades();
    open_upgrade(&mut upgrade);
    with_full_revisions(&mut upgrade);
    upgrade.connection.begin_switch("dev".into());
    key(&mut upgrade, KeyCode::Char('u'));
    assert_eq!(upgrade.status, refused);
    assert!(upgrade.modal.is_none());
}

#[tokio::test]
async fn read_only_wording_wins_over_the_switching_wording() {
    let mut app = switching_app();
    app.config.read_only = true;
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char('p'));
    assert_eq!(app.status, "Pausing is disabled in read-only mode");
}

#[tokio::test]
async fn read_only_content_actions_still_work_while_switching() {
    let mut app = switching_app();
    select_named(&mut app, "old");
    assert!(matches!(
        key(&mut app, KeyCode::Char('y')),
        UiAction::Yaml(_)
    ));
    assert!(matches!(
        key(&mut app, KeyCode::Char('d')),
        UiAction::Describe(_)
    ));
}

#[tokio::test]
async fn a_commit_off_the_overview_is_refused_and_touches_nothing() {
    let mut app = switching_app();
    select_named(&mut app, "old");
    app.connection.pending = None;
    app.connection.begin_switch("dev".into());
    app.enter_trace("XDb/old".into(), None);
    let content = app.connection.content;
    let (screen, resource, stash) = (
        app.screen,
        app.resource.clone(),
        app.overview.as_ref().unwrap().stash.is_some(),
    );
    assert!(stash);
    assert!(!app.commit_context_switch());
    assert_eq!((app.screen, app.resource.clone()), (screen, resource));
    assert!(app.overview.as_ref().unwrap().stash.is_some());
    assert_eq!(app.connection.content, content);
    assert!(!app.connection.is_switching());
    assert!(app.status.contains("abandoned"), "{}", app.status);
    assert_ne!(app.cli.context.as_deref(), Some("dev"));
}

#[tokio::test]
async fn choosing_the_current_context_cancels_a_pending_switch() {
    let mut app = switching_app();
    let stale = app.connection.epoch;
    app.open_context_picker_with(context_entries(), Some("prod".into()));
    key(&mut app, KeyCode::Down);
    assert!(matches!(key(&mut app, KeyCode::Enter), UiAction::None));
    assert_eq!(app.status, "Switch cancelled");
    assert!(!app.connection.is_switching());
    assert_ne!(app.connection.epoch, stale);
    assert_eq!(
        app.connection.classify(stale, true),
        contexts::ConnectionEvent::Stale
    );
    assert!(app.kubernetes.is_some());
}

#[tokio::test]
async fn choosing_the_current_context_with_a_client_stays_a_no_op() {
    let mut app = connected_overview_app();
    app.kubernetes = Some(fake_kubernetes());
    let epoch = app.connection.epoch;
    assert!(matches!(
        app.begin_context_switch("prod", Some("prod")),
        UiAction::None
    ));
    assert_eq!(app.connection.epoch, epoch);
    assert!(app.status.is_empty());
}

fn failed_connect_app() -> App {
    let mut app = connected_overview_app();
    app.connection.initial_done = true;
    app.apply_connect_failure("connection refused");
    app
}

#[test]
fn a_failed_connect_says_how_to_retry_and_leaves_nothing_loading() {
    let mut app = overview_app();
    app.loading = true;
    app.connection.initial_done = true;
    app.apply_connect_failure("connection refused");
    assert_eq!(
        app.status,
        "Not connected: connection refused. Press r to retry."
    );
    assert!(!app.loading);
    assert!(app.begin_overview_refresh().is_none());
    assert!(
        !app.loading,
        "a refresh without a client must not stick loading"
    );
    assert!(!app.overview.as_ref().unwrap().pending);
    assert_eq!(
        app.status,
        "Not connected: connection refused. Press r to retry."
    );
}

#[test]
fn the_panel_says_not_connected_after_a_failed_connect() {
    let mut app = overview_app();
    app.snapshot = None;
    assert_eq!(
        panel_lines(&app, Some(80))[0].1.as_deref(),
        Some("Resources loading...")
    );
    app.connection.initial_done = true;
    assert_eq!(
        panel_lines(&app, Some(80))[0].1.as_deref(),
        Some("Resources not connected")
    );
}

#[test]
fn a_connect_that_has_not_finished_still_shows_loading() {
    let mut app = overview_app();
    assert!(app.begin_overview_refresh().is_none());
    assert!(app.loading && app.overview.as_ref().unwrap().pending);
}

#[test]
fn r_reconnects_when_the_overview_has_no_client() {
    let mut app = failed_connect_app();
    let UiAction::Reconnect { epoch, context } = key(&mut app, KeyCode::Char('r')) else {
        panic!("expected a reconnect");
    };
    assert_eq!(epoch, app.connection.epoch);
    assert_eq!(context, None);
    assert!(app.status.starts_with("Connecting to "), "{}", app.status);
    assert!(app.loading && app.overview.as_ref().unwrap().pending);
    assert!(!app.connection.initial_done);
    assert_eq!(
        app.connection.classify(epoch, false),
        contexts::ConnectionEvent::Initial
    );
}

#[test]
fn r_still_refreshes_while_the_first_connect_is_running() {
    let mut app = overview_app();
    assert!(matches!(
        key(&mut app, KeyCode::Char('r')),
        UiAction::Refresh
    ));
}

#[test]
fn choosing_the_current_context_without_a_client_reconnects_to_it() {
    let mut app = failed_connect_app();
    app.open_context_picker_with(context_entries(), Some("prod".into()));
    key(&mut app, KeyCode::Down);
    let UiAction::Reconnect { epoch, context } = key(&mut app, KeyCode::Enter) else {
        panic!("expected a reconnect");
    };
    assert_eq!(context.as_deref(), Some("prod"));
    assert_eq!(app.status, "Connecting to prod...");
    assert_eq!(epoch, app.connection.epoch);
    assert!(!app.connection.is_switching());
}

#[test]
fn a_stale_failed_connect_does_not_land_after_a_reconnect() {
    let mut app = failed_connect_app();
    let UiAction::Reconnect { epoch, .. } = app.refresh_or_reconnect() else {
        panic!("expected a reconnect");
    };
    assert_eq!(
        app.connection.classify(0, false),
        contexts::ConnectionEvent::Stale
    );
    assert_eq!(
        app.connection.classify(epoch, false),
        contexts::ConnectionEvent::Initial
    );
}

fn hanging_kubernetes() -> Arc<Kubernetes> {
    Kubernetes::for_tests(
        crate::kubernetes::fake::FakeApi::new(|_, _| crate::kubernetes::fake::Reply::Hang).client(),
        "prod",
    )
}

#[tokio::test(start_paused = true)]
async fn revision_discovery_that_hangs_times_out_and_releases_its_flag() {
    let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
    let mut app = overview_app();
    app.kubernetes = Some(hanging_kubernetes());
    runtime::start_revision_discovery(&mut app, &sender);
    assert!(app.revisions.is_refreshing());
    let Some(AppEvent::RevisionsLoaded { generation, result }) = receiver.recv().await else {
        panic!("expected the discovery result");
    };
    let error = result.clone().unwrap_err();
    assert!(error.contains("timed out after 15s"), "{error}");
    app.apply_revisions(generation, result);
    assert!(!app.revisions.is_refreshing());
    assert!(app.status.contains("timed out after 15s"), "{}", app.status);
}

#[tokio::test(start_paused = true)]
async fn settle_refreshes_skip_revision_discovery_and_regular_ones_start_it() {
    let (sender, _receiver) = tokio::sync::mpsc::channel(8);
    let mut settled = overview_app();
    settled.kubernetes = Some(hanging_kubernetes());
    runtime::request_overview_refresh(&mut settled, &sender, runtime::OverviewRefresh::Settle);
    assert!(settled.overview.as_ref().unwrap().in_flight());
    assert!(!settled.revisions.is_refreshing());

    let mut regular = overview_app();
    regular.kubernetes = Some(hanging_kubernetes());
    runtime::request_overview_refresh(&mut regular, &sender, runtime::OverviewRefresh::Regular);
    assert!(regular.overview.as_ref().unwrap().in_flight());
    assert!(regular.revisions.is_refreshing());
}

#[tokio::test(start_paused = true)]
async fn opening_a_trace_aborts_the_running_load_and_returning_refreshes_at_once() {
    let (sender, mut receiver) = tokio::sync::mpsc::channel(8);
    let mut app = overview_app();
    app.kubernetes = Some(hanging_kubernetes());
    runtime::request_overview_refresh(&mut app, &sender, runtime::OverviewRefresh::Regular);
    assert!(app.overview.as_ref().unwrap().in_flight());
    select_named(&mut app, "old");
    app.enter_trace("XDb/old".into(), None);
    assert!(
        !app.overview.as_ref().unwrap().in_flight(),
        "the aborted load no longer holds the slot"
    );
    assert!(matches!(app.return_to_overview(), UiAction::LeaveTrace));
    runtime::request_overview_refresh(&mut app, &sender, runtime::OverviewRefresh::Regular);
    assert!(app.overview.as_ref().unwrap().in_flight());
    assert!(app.loading);
    tokio::time::advance(Duration::from_secs(60)).await;
    while let Ok(event) = receiver.try_recv() {
        if let AppEvent::OverviewLoaded { generation, .. } = event {
            assert_eq!(generation, app.overview.as_ref().unwrap().generation);
        }
    }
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

#[test]
fn p_and_f_ask_before_changing_marked_resources_the_view_hides() {
    let mut app = hidden_marks_app();
    assert!(matches!(key(&mut app, KeyCode::Char('f')), UiAction::None));
    assert_eq!(confirm_modal(&app), (1, 2));
    let shown = render_to_string(&app, 100, 30);
    assert!(
        shown.contains("1 of 2 marked resources is hidden. Apply to all 2?"),
        "{shown}"
    );
    assert!(
        shown.contains("Enter:apply") && shown.contains("Esc:cancel"),
        "{shown}"
    );
    let UiAction::Reconcile(targets) = key(&mut app, KeyCode::Enter) else {
        panic!("Enter applies to every marked resource");
    };
    assert_eq!(targets.len(), 2);
    assert!(app.modal.is_none());

    key(&mut app, KeyCode::Char('f'));
    assert!(matches!(key(&mut app, KeyCode::Esc), UiAction::None));
    assert!(app.modal.is_none() && app.marked.len() == 2);

    let UiAction::None = key(&mut app, KeyCode::Char('p')) else {
        panic!("pause asks first too");
    };
    assert_eq!(confirm_modal(&app), (1, 2));
    let UiAction::SetPaused(targets, true) = key(&mut app, KeyCode::Enter) else {
        panic!("every target is unpaused, so confirming pauses them");
    };
    assert_eq!(targets.len(), 2);
}

#[test]
fn a_confirmed_pause_over_a_mix_still_asks_which_way() {
    let mut app = hidden_marks_app();
    let identity = app.snapshot.as_ref().unwrap().nodes[1].identity.clone();
    let mut snapshot = (**app.snapshot.as_ref().unwrap()).clone();
    let index = snapshot.by_identity[&identity];
    let mut nodes = snapshot.nodes.to_vec();
    nodes[index].paused = true;
    snapshot.nodes = nodes.into();
    app.snapshot = Some(Arc::new(snapshot));
    key(&mut app, KeyCode::Char('p'));
    assert_eq!(confirm_modal(&app), (1, 2));
    key(&mut app, KeyCode::Enter);
    assert!(matches!(
        app.modal,
        Some(Modal::PauseChoice { paused: 1, .. })
    ));
}

#[test]
fn rows_under_a_collapsed_header_count_as_hidden() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('a'));
    let header = app.snapshot.as_ref().unwrap().nodes[0].identity.clone();
    app.collapsed.insert(header);
    key(&mut app, KeyCode::Char('f'));
    let (hidden, total) = confirm_modal(&app);
    assert!(hidden >= 1 && hidden <= total, "{hidden} of {total}");
}

#[test]
fn no_confirmation_when_everything_marked_is_visible_or_nothing_is_marked() {
    let mut app = overview_app();
    key(&mut app, KeyCode::Char('a'));
    assert!(matches!(
        key(&mut app, KeyCode::Char('f')),
        UiAction::Reconcile(_)
    ));
    assert!(app.modal.is_none());

    let mut single = overview_app();
    select_named(&mut single, "old");
    single.filter = "zzz-nothing".into();
    assert!(single.marked.is_empty());
    assert!(matches!(
        key(&mut single, KeyCode::Char('f')),
        UiAction::None
    ));
    assert!(
        single.modal.is_none(),
        "a lone highlighted resource never asks"
    );

    let mut highlighted = overview_app();
    select_named(&mut highlighted, "old");
    assert!(matches!(
        key(&mut highlighted, KeyCode::Char('f')),
        UiAction::Reconcile(_)
    ));
    assert!(matches!(
        key(&mut highlighted, KeyCode::Char('p')),
        UiAction::SetPaused(_, true)
    ));
}

#[test]
fn read_only_refuses_before_the_confirmation_is_offered() {
    let mut app = hidden_marks_app();
    app.config.read_only = true;
    key(&mut app, KeyCode::Char('f'));
    assert!(app.modal.is_none() && app.status.contains("read-only"));
}

#[test]
fn the_hidden_marks_modal_does_not_use_the_destructive_border() {
    let mut app = hidden_marks_app();
    key(&mut app, KeyCode::Char('p'));
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| render(frame, &app)).unwrap();
    let buffer = terminal.backend().buffer();
    let corner = buffer.cell((20, 11)).unwrap();
    assert_eq!(corner.symbol(), "╭");
    assert_ne!(corner.fg, app.theme.palette.red());
    assert_eq!(Some(corner.fg), app.theme.border().fg);
}

#[test]
fn the_hidden_marks_modal_uses_the_singular_for_exactly_one() {
    let mut app = overview_app();
    select_named(&mut app, "old");
    key(&mut app, KeyCode::Char(' '));
    app.filter = "zzz".into();
    key(&mut app, KeyCode::Char('f'));
    assert_eq!(confirm_modal(&app), (1, 1));
    assert!(
        render_to_string(&app, 100, 30)
            .contains("1 of 1 marked resource is hidden. Apply to all 1?")
    );
}

mod retained_loads {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::kubernetes::fake::{FakeApi, Reply};
    use crate::overview::{Retained, Scope};
    use serde_json::json;

    fn cluster(bucket_hangs: Arc<AtomicBool>, xr_references_bucket: Arc<AtomicBool>) -> FakeApi {
        let discovery = json!({"kind": "APIGroupDiscoveryList", "items": [
            {"metadata": {"name": "x.io"}, "versions": [{"version": "v1", "resources": [
                {"resource": "tops", "responseKind": {"kind": "Top"}, "scope": "Namespaced",
                 "categories": ["composite"]}]}]},
            {"metadata": {"name": "m.io"}, "versions": [{"version": "v1", "resources": [
                {"resource": "buckets", "responseKind": {"kind": "Bucket"}, "scope": "Namespaced"}]}]},
        ]});
        FakeApi::new(move |uri, _| match uri.path() {
            "/apis" => Reply::Json(200, discovery.clone()),
            "/apis/x.io/v1/tops" => {
                let refs = if xr_references_bucket.load(Ordering::SeqCst) {
                    json!([{"apiVersion": "m.io/v1", "kind": "Bucket", "name": "b", "namespace": "ns"}])
                } else {
                    json!([])
                };
                Reply::Json(
                    200,
                    json!({"apiVersion": "x.io/v1", "kind": "TopList", "metadata": {}, "items": [{
                        "metadata": {"name": "t", "namespace": "ns", "uid": "t-uid"},
                        "spec": {"compositionRef": {"name": "c"}, "crossplane": {"resourceRefs": refs}},
                        "status": {"conditions": [
                            {"type": "Ready", "status": "True"}, {"type": "Synced", "status": "True"}]},
                    }]}),
                )
            }
            "/apis/m.io/v1/buckets" if bucket_hangs.load(Ordering::SeqCst) => Reply::Hang,
            "/apis/m.io/v1/buckets" => Reply::Json(
                200,
                json!({"apiVersion": "m.io/v1", "kind": "BucketList", "metadata": {}, "items": [{
                    "metadata": {"name": "b", "namespace": "ns", "uid": "b-uid"},
                    "status": {"conditions": [
                        {"type": "Ready", "status": "True"}, {"type": "Synced", "status": "True"}]},
                }]}),
            ),
            _ => Reply::Json(404, json!({})),
        })
    }

    fn names(load: &OverviewLoad) -> Vec<String> {
        load.snapshot
            .nodes
            .iter()
            .filter(|node| node.role == crate::model::NodeRole::Resource)
            .map(|node| node.identity.name.clone())
            .collect()
    }

    #[tokio::test(start_paused = true)]
    async fn a_kind_that_times_out_shows_its_previous_objects_as_stale_and_a_dropped_ref_prunes_them()
     {
        let hangs = Arc::new(AtomicBool::new(false));
        let referenced = Arc::new(AtomicBool::new(true));
        let kubernetes =
            Kubernetes::for_tests(cluster(hangs.clone(), referenced.clone()).client(), "c");

        let first = runtime::load_overview(&kubernetes, Scope::default(), Retained::new())
            .await
            .unwrap();
        assert_eq!(names(&first), ["t", "b"]);
        assert!(first.skipped.is_empty() && first.stale.is_empty());
        assert!(
            first
                .retained
                .contains_key(&("m.io".to_owned(), "Bucket".to_owned()))
        );
        assert!(
            first
                .retained
                .contains_key(&("x.io".to_owned(), "Top".to_owned()))
        );

        hangs.store(true, Ordering::SeqCst);
        let second = runtime::load_overview(&kubernetes, Scope::default(), first.retained.clone())
            .await
            .unwrap();
        assert_eq!(
            names(&second),
            ["t", "b"],
            "the previous bucket is still shown"
        );
        assert!(second.skipped.is_empty());
        let [stale] = second.stale.as_slice() else {
            panic!("{:?}", second.stale);
        };
        assert_eq!(
            (stale.kind.as_str(), stale.reason.as_str()),
            ("Bucket", "timed out after 15s")
        );
        assert!(
            second
                .retained
                .contains_key(&("m.io".to_owned(), "Bucket".to_owned()))
        );

        let cold = runtime::load_overview(&kubernetes, Scope::default(), Retained::new())
            .await
            .unwrap();
        assert_eq!(
            names(&cold),
            ["t"],
            "with nothing retained the kind is simply missing"
        );
        assert_eq!(cold.skipped.len(), 1);
        assert!(cold.stale.is_empty());

        referenced.store(false, Ordering::SeqCst);
        hangs.store(false, Ordering::SeqCst);
        let pruned = runtime::load_overview(&kubernetes, Scope::default(), second.retained)
            .await
            .unwrap();
        assert!(
            !pruned
                .retained
                .contains_key(&("m.io".to_owned(), "Bucket".to_owned()))
        );
        assert!(
            pruned
                .retained
                .contains_key(&("x.io".to_owned(), "Top".to_owned()))
        );
    }
}
