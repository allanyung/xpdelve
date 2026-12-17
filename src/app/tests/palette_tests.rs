use super::*;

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

fn palette_screen_app(screen: HelpScreen) -> App {
    match screen {
        HelpScreen::Trace => app(),
        HelpScreen::Overview => overview_app(),
        HelpScreen::UpgradeView => {
            let mut app = app_for_upgrades();
            app.upgrade_view = true;
            app
        }
        HelpScreen::Viewer | HelpScreen::Inspector => {
            unreachable!("the palette is not offered in a text view")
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
            | PaletteAction::SelfUpdate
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
        PaletteAction::SelfUpdate,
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

fn self_update_entries(app: &mut App) -> Vec<PaletteEntry> {
    app.open_palette();
    app.input = "self-update".into();
    app.palette_entries()
}

#[test]
fn self_update_is_offered_only_while_a_newer_release_is_known() {
    let mut app = app();
    assert!(self_update_entries(&mut app).is_empty());
    app.latest_release = Some(release(env!("CARGO_PKG_VERSION")));
    assert!(self_update_entries(&mut app).is_empty());
    app.latest_release = Some(release("999.0.0"));
    let entries = self_update_entries(&mut app);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, PaletteAction::SelfUpdate);
}

#[test]
fn self_update_asks_first_then_downloads_and_reports() {
    let mut app = app();
    app.latest_release = Some(release("999.0.0"));
    let area = Rect::new(0, 0, 100, 24);
    type_keys(&mut app, ":self-update", area);
    assert!(matches!(
        press(&mut app, KeyCode::Enter, area),
        UiAction::None
    ));
    assert!(matches!(app.modal, Some(Modal::SelfUpdate { .. })));
    assert!(render_to_string(&app, 100, 24).contains("Replace v"));

    let UiAction::SelfUpdate(release) = press(&mut app, KeyCode::Enter, area) else {
        panic!("Enter confirms the update");
    };
    assert_eq!(release.version, "999.0.0");
    assert!(app.modal.is_none());
    assert!(app.updating);
    assert_eq!(app.status, "Downloading xpdelve v999.0.0...");

    app.finish_self_update(Ok("999.0.0".into()));
    assert!(!app.updating);
    assert!(app.status.contains("restart xpdelve"));
    assert!(app.available_update().is_none());
    assert!(self_update_entries(&mut app).is_empty());
}

#[test]
fn self_update_cancels_with_escape_and_never_starts_twice() {
    let mut app = app();
    app.latest_release = Some(release("999.0.0"));
    let area = Rect::new(0, 0, 100, 24);
    type_keys(&mut app, ":self-update", area);
    press(&mut app, KeyCode::Enter, area);
    press(&mut app, KeyCode::Esc, area);
    assert!(app.modal.is_none());
    assert!(!app.updating);

    app.updating = true;
    type_keys(&mut app, ":self-update", area);
    press(&mut app, KeyCode::Enter, area);
    assert!(app.modal.is_none());
    assert_eq!(app.status, "An update is already downloading");
}

#[test]
fn a_failed_self_update_opens_an_error_and_keeps_advertising_the_release() {
    let mut app = app();
    app.latest_release = Some(release("999.0.0"));
    app.updating = true;
    app.finish_self_update(Err("checksum mismatch".into()));
    assert!(!app.updating);
    assert!(app.available_update().is_some());
    assert!(matches!(app.modal, Some(Modal::Text { .. })));
    assert!(render_to_string(&app, 100, 24).contains("checksum mismatch"));
}
