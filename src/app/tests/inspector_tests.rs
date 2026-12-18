use super::*;
use crate::app::inspector::{HeaderRow, Tone, inspector_header};
use crate::inspect::{
    CompositionView, DefinitionView, FieldRow, FunctionHealth, Inspection, PipelineStep,
    RevisionPair, RevisionPin, Section, VersionView,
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
            upgrade: Some(RevisionPair {
                from: "comp-abc".into(),
                to: "comp-def".into(),
            }),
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
    assert!(row_text(&buffer, 23).contains("?:help"));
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
    let plain = context_menu_items(false, false, false)
        .iter()
        .map(|(_, label)| *label)
        .collect::<Vec<_>>();
    assert!(!plain.contains(&"Composition"));
    let inspectable = context_menu_items(false, true, false)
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

fn sample_diff() -> crate::revision_diff::RevisionDiff {
    let revision = |number: i64, function: &str| {
        serde_json::json!({
            "metadata": {"name": format!("comp-{number}")},
            "spec": {"revision": number, "pipeline": [
                {"step": "render", "functionRef": {"name": function}},
            ]},
        })
    };
    crate::revision_diff::revision_diff(&revision(4, "fn-old"), &revision(6, "fn-new"))
}

fn loaded_composition_app() -> App {
    let mut app = composite_app();
    open(&mut app, InspectorTab::Composition);
    app.apply_inspection(app.inspector_generation, Ok(sample_inspection()));
    app
}

fn diffed_app() -> App {
    let mut app = loaded_composition_app();
    key(&mut app, KeyCode::Char('d'));
    app.apply_revision_diff(app.inspector_generation, Ok(sample_diff()));
    app
}

fn inspector_diff_shown(app: &App) -> bool {
    matches!(&app.modal, Some(Modal::Inspector { diff: Some(_), .. }))
}

#[test]
fn d_requests_the_diff_of_the_pinned_and_latest_revisions() {
    let mut app = loaded_composition_app();
    let generation = app.inspector_generation;
    let action = key(&mut app, KeyCode::Char('d'));
    let UiAction::DiffRevisions(pair) = action else {
        panic!("expected a diff request");
    };
    assert_eq!(
        (pair.from.as_str(), pair.to.as_str()),
        ("comp-abc", "comp-def")
    );
    assert!(inspector_diff_shown(&app));
    assert_eq!(inspector_content(&app), "Loading…\n");
    assert_eq!(
        app.modal.as_ref().unwrap().content_kind(),
        Some(ContentKind::Diff)
    );
    assert_eq!(app.inspector_generation, generation + 1);
}

#[test]
fn a_loaded_diff_replaces_the_yaml_and_d_goes_back() {
    let mut app = diffed_app();
    let text = inspector_content(&app);
    assert!(text.starts_with("@@ "), "{text}");
    assert!(!text.contains("--- comp-4"), "{text}");
    assert!(text.contains("\n-    name: fn-old\n+    name: fn-new\n"));

    assert!(matches!(key(&mut app, KeyCode::Char('d')), UiAction::None));
    assert!(!inspector_diff_shown(&app));
    assert!(inspector_content(&app).contains("kind: CompositionRevision"));
    assert_eq!(
        app.modal.as_ref().unwrap().content_kind(),
        Some(ContentKind::Inspector)
    );
}

#[test]
fn an_identical_spec_says_there_are_no_changes() {
    let mut app = loaded_composition_app();
    key(&mut app, KeyCode::Char('d'));
    let same = crate::revision_diff::revision_diff(&sample_spec(4), &sample_spec(6));
    app.apply_revision_diff(app.inspector_generation, Ok(same));
    assert!(inspector_content(&app).starts_with("No spec changes between"));
}

fn sample_spec(number: i64) -> serde_json::Value {
    serde_json::json!({
        "metadata": {"name": format!("comp-{number}")},
        "spec": {"revision": number, "mode": "Pipeline"},
    })
}

#[test]
fn a_failed_diff_shows_the_sanitized_error_and_can_be_closed() {
    let mut app = loaded_composition_app();
    key(&mut app, KeyCode::Char('d'));
    app.apply_revision_diff(app.inspector_generation, Err("boom\u{1b}[31m!".into()));
    let text = inspector_content(&app);
    assert!(text.starts_with("Could not load: boom"));
    assert!(!text.contains('\u{1b}'));
    key(&mut app, KeyCode::Char('d'));
    assert!(!inspector_diff_shown(&app));
}

#[test]
fn a_stale_or_closed_diff_result_is_ignored() {
    let mut app = loaded_composition_app();
    key(&mut app, KeyCode::Char('d'));
    let stale = app.inspector_generation - 1;
    app.apply_revision_diff(stale, Ok(sample_diff()));
    assert_eq!(inspector_content(&app), "Loading…\n");

    key(&mut app, KeyCode::Char('d'));
    app.apply_revision_diff(app.inspector_generation, Ok(sample_diff()));
    assert!(!inspector_diff_shown(&app));
    assert!(inspector_content(&app).contains("kind: CompositionRevision"));
}

#[test]
fn switching_tabs_leaves_the_diff() {
    let mut app = diffed_app();
    key(&mut app, KeyCode::Tab);
    assert_eq!(inspector_tab(&app), InspectorTab::Xrd);
    assert!(!inspector_diff_shown(&app));
    key(&mut app, KeyCode::Tab);
    assert!(inspector_content(&app).contains("kind: CompositionRevision"));
}

#[test]
fn d_explains_why_there_is_nothing_to_diff() {
    let toast = |app: &App| app.toast.as_ref().map(|toast| toast.message.clone());

    let mut app = composite_app();
    open(&mut app, InspectorTab::Composition);
    assert!(matches!(key(&mut app, KeyCode::Char('d')), UiAction::None));
    assert_eq!(toast(&app).as_deref(), Some("The inspector has not loaded"));
    assert!(!inspector_diff_shown(&app));

    let mut app = composite_app();
    open(&mut app, InspectorTab::Composition);
    let mut view = composition_view();
    view.upgrade = None;
    app.apply_inspection(app.inspector_generation, Ok(inspection_with(view.clone())));
    assert!(matches!(key(&mut app, KeyCode::Char('d')), UiAction::None));
    assert_eq!(
        toast(&app).as_deref(),
        Some("Already on the latest revision")
    );

    view.pinned = None;
    let mut app = composite_app();
    open(&mut app, InspectorTab::Composition);
    app.apply_inspection(app.inspector_generation, Ok(inspection_with(view)));
    key(&mut app, KeyCode::Char('d'));
    assert_eq!(toast(&app).as_deref(), Some("Not pinned to a revision"));

    let mut app = composite_app();
    open(&mut app, InspectorTab::Xrd);
    app.apply_inspection(app.inspector_generation, Ok(sample_inspection()));
    key(&mut app, KeyCode::Char('d'));
    assert_eq!(
        toast(&app).as_deref(),
        Some("The revision diff is on the Composition tab")
    );
    assert!(!inspector_diff_shown(&app));
}

#[test]
fn d_while_typing_a_search_is_part_of_the_query() {
    let mut app = loaded_composition_app();
    key(&mut app, KeyCode::Char('/'));
    assert!(matches!(key(&mut app, KeyCode::Char('d')), UiAction::None));
    assert!(!inspector_diff_shown(&app));
    let Some(Modal::Inspector { state, .. }) = &app.modal else {
        panic!("expected inspector");
    };
    assert_eq!(state.search_input.as_deref(), Some("d"));
}

fn diffed_app_with(mut app: App) -> App {
    app.apply_snapshot(Snapshot::parse(COMPOSITE).unwrap());
    open(&mut app, InspectorTab::Composition);
    app.apply_inspection(app.inspector_generation, Ok(sample_inspection()));
    key(&mut app, KeyCode::Char('d'));
    app.apply_revision_diff(app.inspector_generation, Ok(sample_diff()));
    app
}

fn cell_of(buffer: &Buffer, needle: &str, offset: u16) -> ratatui::buffer::Cell {
    let y = (0..buffer.area.height)
        .find(|row| row_text(buffer, *row).contains(needle))
        .unwrap_or_else(|| panic!("no row with {needle}"));
    buffer
        .cell((column_of(buffer, y, needle) + offset, y))
        .unwrap()
        .clone()
}

#[test]
fn the_diff_view_titles_and_counts_the_changes() {
    let app = diffed_app();
    let rendered = render_to_string(&app, 120, 30);
    assert!(
        rendered.contains("Diff revision 4 -> 6 (+1 -1)"),
        "{rendered}"
    );
    assert!(rendered.contains("+    name: fn-new"));
    assert!(rendered.contains("d:yaml"));
    assert!(!rendered.contains("--- comp-4"));
}

#[test]
fn changed_rows_get_a_faint_background_and_keep_their_syntax_colors() {
    let app = diffed_app();
    let theme = &app.theme;
    let buffer = drawn_buffer(&app, Rect::new(0, 0, 120, 30));
    let added = theme.diff_added_row().bg;
    let removed = theme.diff_removed_row().bg;

    let sign = cell_of(&buffer, "+    name: fn-new", 0);
    assert_eq!(sign.fg, theme.diff_added_sign().fg.unwrap());
    assert_eq!(sign.bg, added.unwrap());
    let key = cell_of(&buffer, "+    name: fn-new", 5);
    assert_eq!(key.fg, theme.syntax_key().fg.unwrap());
    assert_eq!(key.bg, added.unwrap());
    let removed_sign = cell_of(&buffer, "-    name: fn-old", 0);
    assert_eq!(removed_sign.fg, theme.diff_removed_sign().fg.unwrap());
    assert_eq!(removed_sign.bg, removed.unwrap());
    assert_ne!(added, removed);

    let hunk = cell_of(&buffer, "@@ -", 0);
    assert_eq!(hunk.fg, theme.palette.sapphire());
    assert_eq!(hunk.bg, Color::Reset);
    let context = cell_of(&buffer, "pipeline:", 0);
    assert_eq!(context.bg, Color::Reset);
}

#[test]
fn the_row_background_reaches_the_right_edge_of_the_body() {
    let app = diffed_app();
    let area = Rect::new(0, 0, 120, 30);
    let body = content_layout(area, ContentKind::Diff, 6).body;
    let buffer = drawn_buffer(&app, area);
    let y = (0..buffer.area.height)
        .find(|row| row_text(&buffer, *row).contains("+    name: fn-new"))
        .unwrap();
    let last = buffer.cell((body.right() - 1, y)).unwrap();
    assert_eq!(Some(last.bg), app.theme.diff_added_row().bg);
}

#[test]
fn the_changed_words_get_a_stronger_background_than_the_rest_of_the_row() {
    let app = diffed_app();
    let theme = &app.theme;
    let buffer = drawn_buffer(&app, Rect::new(0, 0, 120, 30));
    let word = |needle, offset| cell_of(&buffer, needle, offset);
    for offset in 14..17 {
        assert_eq!(
            Some(word("+    name: fn-new", offset).bg),
            theme.diff_added_emphasis().bg,
            "new[{offset}]"
        );
        assert_eq!(
            Some(word("-    name: fn-old", offset).bg),
            theme.diff_removed_emphasis().bg,
            "old[{offset}]"
        );
    }
    for offset in [0, 5, 11, 12, 13] {
        assert_eq!(
            Some(word("+    name: fn-new", offset).bg),
            theme.diff_added_row().bg,
            "row[{offset}]"
        );
    }
    assert_ne!(theme.diff_added_emphasis().bg, theme.diff_added_row().bg);
}

#[test]
fn wrapped_rows_keep_the_background_on_every_visual_row() {
    let long = |word: &str| {
        serde_json::json!({
            "metadata": {"name": "r"},
            "spec": {"note": format!("{} {word}", "alpha ".repeat(20))},
        })
    };
    let mut app = diffed_app();
    app.apply_revision_diff(
        app.inspector_generation,
        Ok(crate::revision_diff::revision_diff(
            &long("one"),
            &long("two"),
        )),
    );
    let area = Rect::new(0, 0, 60, 30);
    let body = content_layout(area, ContentKind::Diff, 6).body;
    let tint = app.theme.diff_added_row().bg.unwrap();
    let tinted_rows = |app: &App| -> Vec<u16> {
        let buffer = drawn_buffer(app, area);
        (body.y..body.bottom())
            .filter(|y| buffer.cell((body.right() - 1, *y)).unwrap().bg == tint)
            .collect()
    };

    let wrapped = tinted_rows(&app);
    assert!(
        wrapped.len() >= 2,
        "an added row wraps onto several rows: {wrapped:?}"
    );
    assert!(wrapped.windows(2).all(|pair| pair[1] == pair[0] + 1));

    key(&mut app, KeyCode::Char('w'));
    assert_eq!(tinted_rows(&app).len(), 1);
}

#[test]
fn a_search_match_wins_over_the_row_and_emphasis_backgrounds() {
    let mut app = diffed_app();
    key(&mut app, KeyCode::Char('/'));
    type_keys(&mut app, "fn-new", DEFAULT_AREA);
    key(&mut app, KeyCode::Enter);
    let buffer = drawn_buffer(&app, Rect::new(0, 0, 120, 30));
    for offset in [11, 14] {
        assert_eq!(
            cell_of(&buffer, "+    name: fn-new", offset).bg,
            app.theme.palette.yellow(),
            "{offset}"
        );
    }
    assert_eq!(
        Some(cell_of(&buffer, "+    name: fn-new", 5).bg),
        app.theme.diff_added_row().bg
    );
}

#[test]
fn without_colors_the_diff_has_no_backgrounds_and_underlines_the_changed_words() {
    let app = diffed_app_with(app_with_theme(
        "catppuccin-mocha",
        crate::config::ColorMode::Never,
    ));
    let buffer = drawn_buffer(&app, Rect::new(0, 0, 120, 30));
    let sign = cell_of(&buffer, "+    name: fn-new", 0);
    assert_eq!(sign.bg, Color::Reset);
    assert_eq!(sign.symbol(), "+");
    let word = cell_of(&buffer, "+    name: fn-new", 14);
    assert_eq!(word.bg, Color::Reset);
    assert!(word.modifier.contains(Modifier::UNDERLINED));
    let rest = cell_of(&buffer, "+    name: fn-new", 11);
    assert!(!rest.modifier.contains(Modifier::UNDERLINED));
}

#[test]
fn a_light_skin_on_a_dark_terminal_still_tints_the_diff_rows_dark() {
    let mut app = diffed_app();
    app.theme = crate::theme::Theme::resolve_for_mode(
        &crate::config::SkinConfig {
            name: Some("solarized-light".into()),
            ..crate::config::SkinConfig::default()
        },
        crate::config::ColorMode::Always,
        false,
        Some(crate::theme::TerminalColors::DARK),
    )
    .unwrap();
    let buffer = drawn_buffer(&app, Rect::new(0, 0, 120, 30));
    for (needle, offset) in [
        ("+    name: fn-new", 0),
        ("+    name: fn-new", 14),
        ("-    name: fn-old", 0),
    ] {
        let Color::Rgb(red, green, blue) = cell_of(&buffer, needle, offset).bg else {
            panic!("a tinted background on {needle}");
        };
        assert!(
            red < 100 && green < 100 && blue < 100,
            "{needle}+{offset}: ({red}, {green}, {blue}) should be dark"
        );
    }
}

#[test]
fn question_mark_in_the_inspector_shows_its_tab_and_diff_keys() {
    let mut app = composite_app();
    let area = Rect::new(0, 0, 100, 24);
    key(&mut app, KeyCode::Char('i'));
    assert!(matches!(app.modal, Some(Modal::Inspector { .. })));
    assert_eq!(app.help_context(), HelpScreen::Inspector);
    press(&mut app, KeyCode::Char('?'), area);
    assert!(app.help.is_some());
    let rendered = render_to_string(&app, 100, 24);
    assert!(rendered.contains("Tab, Shift+Tab"), "{rendered}");
    assert!(rendered.contains("Composition │ XRD"), "{rendered}");
    press(&mut app, KeyCode::Esc, area);
    assert!(matches!(app.modal, Some(Modal::Inspector { .. })));
    assert!(app.help.is_none());
}
