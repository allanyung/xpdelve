use std::borrow::Cow;
use std::collections::BTreeMap;
use std::rc::Rc;

use super::cache::PlanFlags;
use super::footer::{
    DETAILS_SLOT, INSPECT_SLOT, SCROLL_SLOT, SLOT_SEPARATOR, content_modal_footer, fit_hints,
    main_footer_groups, overview_footer_groups, slot_region_width, upgrade_footer_groups,
};
use super::inspector::{HeaderRow, InspectorHeader, inspector_header};
use super::panel::{overview_panel_row_count, render_overview_panel};
use super::scope_picker::ScopeRow;
use super::selection::*;
use super::state::chosen_finalizers;
use super::upgrade::{UpgradeInfo, UpgradeInfos};
use super::*;
use crate::columns::{self, ExtraColumn};
use crate::config::ExtraColumnConfig;
use crate::model::Health;

pub(super) fn render(frame: &mut ratatui::Frame<'_>, app: &App) {
    let area = frame.area();
    let Some(layout) = app.screen_layout(area) else {
        frame.render_widget(
            Paragraph::new(format!(
                "Terminal too small\nResize to at least {MIN_WIDTH}x{MIN_HEIGHT}"
            ))
            .block(bordered_block(" xpdelve ", &app.theme)),
            area,
        );
        return;
    };
    if let Some(modal) = &app.modal
        && modal
            .content_kind()
            .is_some_and(ContentKind::is_full_screen)
    {
        // These views cover the terminal. Formatting the hidden resource tree
        // on every scroll frame is wasted work, especially for large traces.
        render_modal(frame, area, modal, &app.theme, app.config.ui.ascii);
        if let Some(toast) = &app.toast
            && toast.expires_at > Instant::now()
        {
            render_toast(frame, area, toast, &app.theme);
        }
        return;
    }
    frame.render_widget(Block::default().style(app.theme.canvas()), area);
    render_header(frame, layout.header, app);
    if let Some(panel) = layout.panel {
        render_overview_panel(frame, panel, app);
    }
    render_tree(frame, layout.table, app);
    render_prompt(frame, layout.prompt, app);
    render_status(frame, layout.status, app);
    if app.mode == InputMode::Command {
        render_palette(frame, area, app);
    }
    if app.mode == InputMode::Help {
        render_help(
            frame,
            centered(area, 72, 20),
            app.help_scroll,
            app.help_screen(),
            &app.theme,
            app.config.ui.ascii,
        );
    }
    if let Some(modal) = &app.modal {
        let modal_area = match modal {
            Modal::Text { kind, .. } => content_modal_area(area, *kind),
            Modal::Inspector { .. } => content_modal_area(area, ContentKind::Inspector),
            Modal::Delete { targets, .. } => centered(
                area,
                100,
                if targets.len() > 1 {
                    u16::try_from(targets.len())
                        .unwrap_or(u16::MAX)
                        .saturating_add(10)
                        .clamp(12, 24)
                } else {
                    12
                },
            ),
            Modal::PauseChoice { .. } => centered(area, 60, 10),
            Modal::HiddenMarks { .. } => centered(area, 60, 7),
            Modal::UpgradeReview { plans, .. } => centered(
                area,
                100,
                u16::try_from(plans.len() * 2)
                    .unwrap_or(u16::MAX)
                    .saturating_add(10)
                    .clamp(12, 24),
            ),
            Modal::Finalizers { names, .. } => centered(
                area,
                100,
                u16::try_from(names.len())
                    .unwrap_or(u16::MAX)
                    .saturating_add(10)
                    .clamp(12, 24),
            ),
            Modal::FinalizerReview { .. } => centered(area, 100, 24),
            Modal::ContextMenu {
                column, row, items, ..
            } => context_menu_area_with(area, *column, *row, items),
            Modal::SkinPicker { .. } => centered(
                area,
                58,
                u16::try_from(crate::theme::BUILTIN_NAMES.len())
                    .unwrap_or(u16::MAX)
                    .saturating_add(2),
            ),
            Modal::HealthPicker { .. } => centered(area, 58, 5),
            Modal::ExcludePicker { kinds, .. } => exclude_picker_area(area, kinds.len()),
            Modal::ContextPicker { entries, .. } => context_picker_area(area, entries.len()),
            Modal::ScopePicker {
                groups,
                selection,
                filter,
                ..
            } => scope_picker_area(area, scope_picker::rows(groups, selection, filter).len()),
        };
        render_modal(frame, modal_area, modal, &app.theme, app.config.ui.ascii);
    }
    if let Some(toast) = &app.toast
        && toast.expires_at > Instant::now()
    {
        render_toast(frame, area, toast, &app.theme);
    }
}

const MIN_WIDTH: u16 = 32;
const MIN_HEIGHT: u16 = 8;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ScreenLayout {
    pub(super) header: Rect,
    pub(super) panel: Option<Rect>,
    pub(super) table: Rect,
    pub(super) prompt: Rect,
    pub(super) status: Rect,
}

/// Terminals shorter than this drop the summary panel. Together with the one-third cap it
/// leaves the table at least 13 rows.
const PANEL_MIN_TERMINAL_HEIGHT: u16 = 24;

/// Where every region of the main screen sits, or `None` when the terminal is too small.
/// `panel_rows` is the number of content rows the summary panel wants (see
/// `overview_panel_row_count`: 3 from 100 columns, 4 below); zero means no panel.
/// This is the only place that decides where the resource table is.
pub(super) fn screen_layout(area: Rect, panel_rows: u16) -> Option<ScreenLayout> {
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        return None;
    }
    let panel_height = if panel_rows > 0 && area.height >= PANEL_MIN_TERMINAL_HEIGHT {
        (panel_rows + 2).min(area.height / 3)
    } else {
        0
    };
    let [header, panel, table, prompt, status] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(panel_height),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);
    Some(ScreenLayout {
        header,
        panel: (panel_height > 0).then_some(panel),
        table,
        prompt,
        status,
    })
}

/// The table area of a screen without a summary panel.
#[cfg(test)]
pub(super) fn resource_tree_area(area: Rect) -> Option<Rect> {
    screen_layout(area, 0).map(|layout| layout.table)
}

impl App {
    pub(super) fn screen_layout(&self, area: Rect) -> Option<ScreenLayout> {
        screen_layout(area, self.panel_rows(area.width))
    }

    pub(super) fn tree_area(&self, area: Rect) -> Option<Rect> {
        self.screen_layout(area).map(|layout| layout.table)
    }

    /// Rows of the table body that fit under the header row in a terminal of `area`.
    pub(super) fn tree_viewport(&self, area: Rect) -> usize {
        self.tree_area(area)
            .map_or(0, |tree| usize::from(tree.height.saturating_sub(3)))
    }

    pub(super) fn column_set(&self) -> ColumnSet {
        match (self.screen, self.upgrade_view) {
            (Screen::Overview, _) => ColumnSet::Overview,
            (Screen::Trace, true) => ColumnSet::Upgrade,
            (Screen::Trace, false) => ColumnSet::Trace,
        }
    }

    fn panel_rows(&self, width: u16) -> u16 {
        if self.screen == Screen::Overview {
            overview_panel_row_count(width)
        } else {
            0
        }
    }
}

/// Scrollable body, a fixed-height summary and the action row of a review modal.
fn review_regions(inner: Rect, summary_height: u16) -> Rc<[Rect]> {
    Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(summary_height),
        Constraint::Length(1),
    ])
    .split(inner)
}

fn danger_action_style(theme: &Theme) -> Style {
    if theme.colors_enabled {
        theme.danger()
    } else {
        Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
    }
}

pub(super) fn render_toast(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    toast: &Toast,
    theme: &Theme,
) {
    let width = u16::try_from(toast.message.width())
        .unwrap_or(u16::MAX)
        .saturating_add(4)
        .min(area.width.saturating_sub(2));
    let height = 3.min(area.height);
    let popup = Rect::new(
        area.x.saturating_add(area.width.saturating_sub(width) / 2),
        area.y
            .saturating_add(area.height.saturating_sub(height).saturating_sub(3)),
        width,
        height,
    );
    clear_overlay(frame, popup, theme);
    frame.render_widget(
        Paragraph::new(toast.message.as_str())
            .alignment(Alignment::Center)
            .style(theme.title())
            .block(bordered_block("", theme)),
        popup,
    );
}

const HEADER_MIN_RESOURCE_WIDTH: usize = 24;

pub(super) fn render_header(frame: &mut ratatui::Frame<'_>, area: Rect, app: &App) {
    let readonly = if app.config.read_only {
        " [read-only]"
    } else {
        ""
    };
    let warning_style = if app.theme.colors_enabled {
        app.theme.warning()
    } else {
        Style::default().bold()
    };
    let title_style = app.theme.title();
    let version = concat!("v", env!("CARGO_PKG_VERSION"));
    let app_version_width = "xpdelve ".width() + version.width();
    let update = app.available_update().map(|release| {
        let separator = if app.config.ui.ascii { " | " } else { " · " };
        (format!("v{} available", release.version), separator)
    });
    // The resource name keeps priority: drop the notice when it would squeeze
    // the left side below a readable width.
    let update = update.filter(|(notice, separator)| {
        let width = notice.width() + separator.width();
        usize::from(area.width) >= app_version_width + width + HEADER_MIN_RESOURCE_WIDTH
    });
    let update_width = update
        .as_ref()
        .map_or(0, |(notice, separator)| notice.width() + separator.width());
    let overview = app.screen == Screen::Overview;
    let resource = if overview {
        "Overview".to_owned()
    } else {
        text::sanitize(&app.resource).to_string()
    };
    // The overview shows the kube context where a trace shows its namespace. Before the first
    // trace, show the requested namespace so the badge does not appear late. Without one the
    // kubeconfig default applies and there is nothing to show.
    let root_namespace = match app.snapshot.as_ref().and_then(|s| s.nodes.first()) {
        _ if overview => None,
        Some(root) => Some(root.identity.namespace.as_deref()),
        None => app.trace_namespace.as_deref().map(Some),
    };
    let badge = if overview {
        app.overview_context().map(|context| {
            (
                "ctx:",
                text::sanitize(&context).to_string(),
                app.theme.namespace(),
            )
        })
    } else {
        root_namespace.map(|namespace| match namespace {
            Some(namespace) => (
                "ns:",
                text::sanitize(namespace).to_string(),
                app.theme.namespace(),
            ),
            None => ("ns:", "<cluster>".to_owned(), app.theme.subtle()),
        })
    }
    // Unlike the update notice, the badge is dropped as soon as the left side
    // no longer fits whole.
    .filter(|(prefix, value, _)| {
        let left = 1 + resource.width() + 2 + prefix.width() + value.width() + readonly.width();
        usize::from(area.width) >= left + app_version_width + update_width
    });
    let regions = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length((app_version_width + update_width) as u16),
    ])
    .split(area);
    let mut left = vec![
        Span::raw(" "),
        Span::styled(resource, app.theme.resource_title()),
    ];
    if let Some((prefix, value, style)) = badge {
        left.push(Span::raw("  "));
        left.push(Span::styled(prefix, app.theme.subtle()));
        left.push(Span::styled(value, style));
    }
    left.push(Span::styled(
        readonly,
        warning_style.add_modifier(Modifier::BOLD),
    ));
    frame.render_widget(Paragraph::new(Line::from(left)), regions[0]);
    let mut right = Vec::new();
    if let Some((notice, separator)) = update {
        right.push(Span::styled(notice, warning_style));
        right.push(Span::styled(separator, app.theme.subtle()));
    }
    right.push(Span::styled("xpdelve ", title_style));
    right.push(Span::styled(version, app.theme.subtle()));
    frame.render_widget(
        Paragraph::new(Line::from(right)).alignment(Alignment::Right),
        regions[1],
    );
}

pub(super) fn render_tree(frame: &mut ratatui::Frame<'_>, area: Rect, app: &App) {
    if app.resource_missing {
        render_resource_missing(frame, area, app);
        return;
    }
    let Some(snapshot) = &app.snapshot else {
        frame.render_widget(
            Paragraph::new(if app.screen == Screen::Overview {
                "Loading composite resources..."
            } else {
                "Waiting for the first complete trace..."
            })
            .block(bordered_block(" Resources ", &app.theme)),
            area,
        );
        return;
    };
    let visible = app.visible_shared();
    let content = if app.tree_selection.is_some() {
        TreeContent::Joined
    } else {
        TreeContent::Omitted
    };
    let Some(rendered) = build_rendered_tree(app, area, &visible, content) else {
        return;
    };
    let find = app.find.to_lowercase();
    let mut lines = Vec::with_capacity(rendered.row_count + 1);
    lines.push(Line::styled(
        rendered.lines[0].clone(),
        app.theme.header_row(),
    ));
    for (row, (visible_position, index)) in visible
        .iter()
        .enumerate()
        .skip(rendered.start)
        .take(rendered.row_count)
        .enumerate()
    {
        let node = &snapshot.nodes[*index];
        let content = rendered.lines[row + 1].clone();
        let selected = visible_position == app.selection.visible_index;
        let mut style = tree_row_style(&app.theme, node, selected);
        if !find.is_empty() && !selected && contains_lowercase(&content, &find) {
            style = style.add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
        }
        lines.push(Line::styled(content, style));
    }
    if visible.is_empty() {
        let message = if app.scope_matches_nothing() {
            "No API groups match the scope; use :scope to change it".to_owned()
        } else if let Some(message) = app.upgradable_empty_message() {
            message.to_owned()
        } else if app.health_filter == HealthFilter::All {
            "No resources match the active filters".to_owned()
        } else {
            format!(
                "No resources match Health: {}",
                health_filter_label(app.health_filter)
            )
        };
        lines.push(Line::styled(message, app.theme.subtle()));
    }
    let parts = title_parts(app, &visible, snapshot.nodes.len());
    let title = Line::from(title_spans(
        &fit_title(&parts, usize::from(area.width.saturating_sub(2))),
        &app.theme,
    ));
    let block = if app.upgrade_view {
        bordered_block(title, &app.theme).border_style(app.theme.upgrade_border())
    } else {
        bordered_block(title, &app.theme)
    };
    frame.render_widget(Paragraph::new(lines).block(block), area);
    let horizontal = rendered.horizontal;
    let body = Block::default().borders(Borders::ALL).inner(area);
    for divider in [
        horizontal.pinned_width.checked_sub(2),
        (horizontal.right_pinned_width >= 2)
            .then_some(horizontal.pinned_width + horizontal.viewport_width),
    ]
    .into_iter()
    .flatten()
    {
        let divider_column = body.x + divider as u16;
        for row in 0..=rendered.row_count {
            if let Some(cell) = frame
                .buffer_mut()
                .cell_mut((divider_column, body.y + row as u16))
            {
                cell.set_style(app.theme.subtle());
            }
        }
    }
    if let Some(((start, width), infos)) = rendered.upgrade_range.zip(rendered.upgrades.as_ref()) {
        let middle = horizontal.pinned_width + horizontal.offset
            ..horizontal.pinned_width + horizontal.offset + horizontal.viewport_width;
        for (row, (position, index)) in visible
            .iter()
            .enumerate()
            .skip(rendered.start)
            .take(rendered.row_count)
            .enumerate()
        {
            if position == app.selection.visible_index {
                continue;
            }
            let style = infos.by_node[*index].state.style(&app.theme);
            for column in (start..start + width).filter(|column| middle.contains(column)) {
                if let Some(cell) = frame.buffer_mut().cell_mut((
                    body.x + (column - horizontal.offset) as u16,
                    body.y + 1 + row as u16,
                )) {
                    cell.set_style(style);
                }
            }
        }
    }
    dim_placeholder_cells(frame, app, &rendered, body);
    subtle_tree_guides(frame, app, &rendered, body);
    subtle_header_counts(frame, app, &visible, &rendered, body);
    highlight_filter_matches(frame, app, &rendered, body);
    if horizontal.max_offset() > 0 && horizontal.viewport_width > 0 {
        let scrollbar_area = Rect::new(
            area.x + horizontal.pinned_width as u16,
            area.y + area.height.saturating_sub(1),
            horizontal.viewport_width as u16 + 1,
            1,
        );
        let mut state = ScrollbarState::new(horizontal.max_offset() + 1)
            .position(horizontal.offset)
            .viewport_content_length(horizontal.viewport_width);
        frame.render_stateful_widget(
            subtle_scrollbar(
                ScrollbarOrientation::HorizontalBottom,
                &app.theme,
                Some(if app.config.ui.ascii { "." } else { "·" }),
                if app.config.ui.ascii { "-" } else { "▪" },
            )
            .begin_symbol(Some(if app.config.ui.ascii { "<" } else { "◀" }))
            .end_symbol(Some(if app.config.ui.ascii { ">" } else { "▶" }))
            .begin_style(if horizontal.offset == 0 {
                app.theme.subtle().add_modifier(Modifier::DIM)
            } else {
                app.theme.title()
            })
            .end_style(if horizontal.offset == horizontal.max_offset() {
                app.theme.subtle().add_modifier(Modifier::DIM)
            } else {
                app.theme.title()
            }),
            scrollbar_area,
            &mut state,
        );
    }
    if let Some(selection) = &app.tree_selection {
        rendered
            .content
            .render_selection(frame, body, selection.text, TREE_VIEWPORT, &app.theme);
    }
}

fn subtle_scrollbar(
    orientation: ScrollbarOrientation,
    theme: &Theme,
    track_symbol: Option<&'static str>,
    thumb_symbol: &'static str,
) -> Scrollbar<'static> {
    Scrollbar::new(orientation)
        .track_symbol(track_symbol)
        .track_style(theme.subtle())
        .thumb_symbol(thumb_symbol)
        .thumb_style(if theme.colors_enabled {
            theme.fg(theme.palette.subtext1())
        } else {
            theme.subtle()
        })
}

/// `haystack.to_lowercase().contains(needle)` without allocating for ASCII rows.
pub(super) fn contains_lowercase(haystack: &str, needle: &str) -> bool {
    if !haystack.is_ascii() {
        return haystack.to_lowercase().contains(needle);
    }
    let needle = needle.as_bytes();
    needle.is_empty()
        || haystack
            .as_bytes()
            .windows(needle.len())
            .any(|window| window.eq_ignore_ascii_case(needle))
}

/// Splits a rendered header into `(label, start column)` pairs. Columns are
/// separated by two or more spaces or a divider bar.
fn header_segments(header: &str) -> Vec<(String, usize)> {
    let mut segments = Vec::new();
    let mut label = String::new();
    let mut start = 0;
    let mut column = 0;
    let mut spaces = 0;
    let mut finish = |label: &mut String, start: usize| {
        let text = label.trim_end().to_owned();
        if !text.is_empty() {
            segments.push((text, start));
        }
        label.clear();
    };
    for character in header.chars() {
        let width = character.width().unwrap_or(0);
        match character {
            '│' | '|' => {
                finish(&mut label, start);
                spaces = 0;
            }
            ' ' => {
                spaces += 1;
                if spaces >= 2 {
                    finish(&mut label, start);
                } else if !label.is_empty() {
                    label.push(' ');
                }
            }
            _ => {
                if label.is_empty() {
                    start = column;
                }
                spaces = 0;
                label.push(character);
            }
        }
        column += width;
    }
    finish(&mut label, start);
    segments
}

/// Marks the characters matching the active `/` filter so you can see why each
/// row is shown. Field filters (`status:error`) only mark their own column.
fn highlight_filter_matches(
    frame: &mut ratatui::Frame<'_>,
    app: &App,
    rendered: &RenderedTree,
    body: Rect,
) {
    let lowered = app.filter.trim().to_lowercase();
    let (field, needle) = match lowered.split_once(':') {
        Some((
            field @ ("kind" | "group" | "namespace" | "status" | "ready" | "synced"),
            needle,
        )) => (Some(field), needle),
        _ => (None, lowered.as_str()),
    };
    let fold = |character: char| character.to_lowercase().next().unwrap_or(character);
    let needle: Vec<char> = needle.chars().map(fold).collect();
    if needle.is_empty() {
        return;
    }
    let column_range = field.and_then(|field| {
        let labels: &[&str] = match field {
            "group" => &["GROUP"],
            "status" => &["STATUS"],
            "ready" => &["READY", "HEALTHY"],
            "synced" => &["SYNCED", "INSTALLED"],
            "namespace" => &["NAMESPACE"],
            _ => return None,
        };
        let segments = header_segments(&rendered.lines[0]);
        let position = segments
            .iter()
            .position(|(label, _)| labels.contains(&label.as_str()))?;
        let end = segments
            .get(position + 1)
            .map_or(usize::MAX, |(_, start)| *start);
        Some((segments[position].1, end))
    });
    if field.is_some_and(|field| field != "kind") && column_range.is_none() {
        return;
    }
    let checkbox = rendered.checkbox_width;
    let style = if app.theme.colors_enabled {
        app.theme.fg(app.theme.palette.yellow()).bold()
    } else {
        Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
    };
    let selected_style = Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED);
    for row in 0..rendered.row_count {
        let guides_end = checkbox + rendered.guides[row].width();
        let mut cells = Vec::new();
        let mut column = 0;
        for character in rendered.lines[row + 1].chars() {
            let width = character.width().unwrap_or(0);
            cells.push((column, width, character));
            column += width;
        }
        let (from, to) = match (field, column_range) {
            (Some("kind"), _) => {
                let slash = cells
                    .iter()
                    .find(|(column, _, character)| *column >= guides_end && *character == '/')
                    .map_or(guides_end, |(column, _, _)| *column);
                (guides_end, slash)
            }
            (Some(_), Some(range)) => range,
            _ => (guides_end, usize::MAX),
        };
        let eligible: Vec<_> = cells
            .iter()
            .filter(|(column, _, _)| *column >= from && *column < to)
            .collect();
        let y = body.y + 1 + row as u16;
        let paint = if rendered.start + row == app.selection.visible_index {
            selected_style
        } else {
            style
        };
        let mut position = 0;
        while position + needle.len() <= eligible.len() {
            let matches = needle
                .iter()
                .zip(&eligible[position..])
                .all(|(wanted, (_, _, character))| fold(*character) == *wanted);
            if matches {
                for (column, width, _) in &eligible[position..position + needle.len()] {
                    for offset in 0..(*width).max(1) {
                        let x = body.x + (*column + offset) as u16;
                        if let Some(cell) = frame.buffer_mut().cell_mut((x, y)) {
                            cell.set_style(paint);
                        }
                    }
                }
                position += needle.len();
            } else {
                position += 1;
            }
        }
    }
}

/// Draws the tree connectors and disclosure markers in the subtle style
/// regardless of the row's health colour.
fn subtle_tree_guides(
    frame: &mut ratatui::Frame<'_>,
    app: &App,
    rendered: &RenderedTree,
    body: Rect,
) {
    let checkbox = rendered.checkbox_width;
    let object_width = rendered.horizontal.pinned_width.saturating_sub(2);
    let available = object_width.saturating_sub(checkbox);
    let subtle = app.theme.subtle();
    for (row, (guides, label_width)) in rendered
        .guides
        .iter()
        .zip(&rendered.label_widths)
        .enumerate()
    {
        if rendered.start + row == app.selection.visible_index {
            continue;
        }
        let guides_width = guides.width();
        // When the guides leave no room for the label, the cell falls back to
        // keeping only its first marker before the ellipsis.
        let guides_width =
            if guides_width + label_width > available && guides_overflow(guides_width, available) {
                1
            } else {
                guides_width
            };
        let width = (checkbox + guides_width).min(object_width);
        let y = body.y + 1 + row as u16;
        for x in checkbox..width {
            if let Some(cell) = frame.buffer_mut().cell_mut((body.x + x as u16, y)) {
                cell.set_style(subtle);
            }
        }
    }
}

/// Dims the `(N)` child count that ends a kind header's label.
fn subtle_header_counts(
    frame: &mut ratatui::Frame<'_>,
    app: &App,
    visible: &[usize],
    rendered: &RenderedTree,
    body: Rect,
) {
    let Some(snapshot) = &app.snapshot else {
        return;
    };
    let object_width = rendered.horizontal.pinned_width.saturating_sub(2);
    let subtle = app.theme.subtle();
    for row in 0..rendered.row_count {
        let position = rendered.start + row;
        let is_header = visible
            .get(position)
            .is_some_and(|index| snapshot.nodes[*index].role == NodeRole::Header);
        if !is_header || position == app.selection.visible_index {
            continue;
        }
        let mut column = 0;
        let mut count_start = None;
        for character in rendered.lines[row + 1].chars() {
            if column >= object_width {
                break;
            }
            if character == '(' {
                count_start = Some(column);
            }
            column += character.width().unwrap_or(0);
        }
        let y = body.y + 1 + row as u16;
        for x in count_start.unwrap_or(object_width)..object_width {
            if let Some(cell) = frame.buffer_mut().cell_mut((body.x + x as u16, y)) {
                cell.set_style(subtle);
            }
        }
    }
}

/// Dims standalone `-` placeholders in the scrolling and right-pinned columns
/// so empty values read as absent rather than as data.
fn dim_placeholder_cells(
    frame: &mut ratatui::Frame<'_>,
    app: &App,
    rendered: &RenderedTree,
    body: Rect,
) {
    let selected_row = app
        .selection
        .visible_index
        .checked_sub(rendered.start)
        .filter(|row| *row < rendered.row_count);
    let first = rendered.horizontal.pinned_width as u16;
    let boundary = |symbol: Option<&str>| matches!(symbol, None | Some(" " | "│"));
    let dim = app.theme.subtle();
    for row in 0..rendered.row_count {
        if Some(row) == selected_row {
            continue;
        }
        let y = body.y + 1 + row as u16;
        let buffer = frame.buffer_mut();
        for x in first..body.width {
            let column = body.x + x;
            let is_dash = buffer.cell((column, y)).is_some_and(|c| c.symbol() == "-");
            if !is_dash {
                continue;
            }
            let before = x
                .checked_sub(1)
                .and_then(|x| buffer.cell((body.x + x, y)))
                .map(|c| c.symbol().to_owned());
            let after = buffer.cell((column + 1, y)).map(|c| c.symbol().to_owned());
            if boundary(before.as_deref())
                && boundary(after.as_deref())
                && let Some(cell) = buffer.cell_mut((column, y))
            {
                cell.set_style(dim);
            }
        }
    }
}

const CHECKBOX_WIDTH: usize = 4;
const OBJECT_HEADER: &str = "    OBJECT";
const COLUMN_GAP: usize = 2;
const TIMESTAMP_WIDTH: usize = 15;
const SYNCED_WIDTH: usize = 6;
const READY_WIDTH: usize = 5;
const INSTALLED_WIDTH: usize = 9;
const HEALTHY_WIDTH: usize = 7;
const CURRENT_WIDTH: usize = 7;
const LATEST_WIDTH: usize = 6;
pub(super) const UPGRADE_WIDTH: usize = 12;
const COMPOSITION_MAX_WIDTH: usize = 32;
const NAMESPACE_MAX_WIDTH: usize = 20;
/// OBJECT is never squeezed below this (with its checkbox cells) to make room for columns.
const OVERVIEW_OBJECT_FLOOR: usize = 24;
/// A long kind header is shortened rather than widening OBJECT for every row. The table's
/// OBJECT budget still clamps the column below this cap on narrow terminals.
const HEADER_OBJECT_MAX_WIDTH: usize = 64;

/// Which columns the resource table shows besides OBJECT, the name columns and STATUS.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ColumnSet {
    Trace,
    Upgrade,
    Overview,
}

impl ColumnSet {
    /// Whether the CURRENT, LATEST and UPGRADE cells need the upgrade projection.
    pub(super) fn shows_upgrades(self) -> bool {
        self != Self::Trace
    }
}

pub(super) struct RenderedTree {
    pub(super) lines: Vec<String>,
    pub(super) guides: Vec<String>,
    pub(super) content: content::TextContent,
    pub(super) start: usize,
    pub(super) row_count: usize,
    pub(super) horizontal: TreeHorizontalLayout,
    pub(super) upgrade_range: Option<(usize, usize)>,
    upgrades: Option<Arc<UpgradeInfos>>,
    checkbox_width: usize,
    label_widths: Vec<usize>,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct TreeHorizontalLayout {
    // Pinned regions include their two-cell divider; STATUS also has one trailing space.
    pub(super) pinned_width: usize,
    pub(super) right_pinned_width: usize,
    pub(super) viewport_width: usize,
    pub(super) content_width: usize,
    pub(super) offset: usize,
}

impl TreeHorizontalLayout {
    pub(super) fn max_offset(self) -> usize {
        if self.viewport_width == 0 {
            0
        } else {
            self.content_width.saturating_sub(self.viewport_width)
        }
    }

    fn slice(self, value: &str, ascii: bool) -> String {
        let object_width = self.pinned_width.saturating_sub(2);
        let object = horizontal_slice(value, 0, object_width);
        let separator = horizontal_slice(
            if ascii { "| " } else { "│ " },
            0,
            self.pinned_width - object_width,
        );
        let mut middle = horizontal_slice(
            value,
            self.pinned_width + self.offset,
            self.viewport_width
                .min(self.content_width.saturating_sub(self.offset)),
        );
        middle.push_str(&" ".repeat(self.viewport_width.saturating_sub(middle.width())));
        let right_separator = horizontal_slice(
            if ascii { "| " } else { "│ " },
            0,
            self.right_pinned_width.min(2),
        );
        let status = horizontal_slice(
            value,
            self.pinned_width + self.content_width + 2,
            self.right_pinned_width.saturating_sub(3),
        );
        let padding = if self.right_pinned_width >= 3 {
            " "
        } else {
            ""
        };
        format!("{object}{separator}{middle}{right_separator}{status}{padding}")
    }
}

pub(super) fn tree_table_plan(
    app: &App,
    area: Rect,
    visible: &Arc<Vec<usize>>,
) -> Option<Arc<TablePlan>> {
    let snapshot = app.snapshot.as_ref()?;
    Some(app.frame_cache.plan(
        snapshot,
        visible,
        PlanFlags::of(app, snapshot, area),
        &app.config.extra_columns,
    ))
}

pub(super) fn rendered_tree(app: &App, area: Rect) -> Option<RenderedTree> {
    build_rendered_tree(app, area, &app.visible_shared(), TreeContent::Joined)
}

/// Whether to join the visible rows into one string, which only text selection needs.
#[derive(Clone, Copy, Eq, PartialEq)]
enum TreeContent {
    Joined,
    Omitted,
}

fn build_rendered_tree(
    app: &App,
    area: Rect,
    visible: &Arc<Vec<usize>>,
    content: TreeContent,
) -> Option<RenderedTree> {
    let snapshot = app.snapshot.as_ref()?;
    let viewport = area.height.saturating_sub(3) as usize;
    let start = app.view_start(visible.len(), viewport);
    let plan = tree_table_plan(app, area, visible)?;
    let horizontal = plan.horizontal_layout(app.resource_horizontal_scroll);
    let upgrades = if app.column_set().shows_upgrades() {
        app.upgrade_infos()
    } else {
        None
    };
    let show_tree_prefix = app.kind_filter.is_none() || app.health_filter != HealthFilter::All;
    let marks = app.active_marks();
    let checkbox_width = if marks.is_empty() { 0 } else { CHECKBOX_WIDTH };
    let ascii = app.config.ui.ascii;
    // While a filter ignores collapse state, a row whose children are shown reads as expanded.
    let parents_with_visible_children: HashSet<usize> = if app.collapse_applies() {
        HashSet::new()
    } else {
        visible
            .iter()
            .filter_map(|index| snapshot.nodes[*index].parent)
            .collect()
    };
    let mut lines = Vec::with_capacity(viewport + 1);
    let mut guides = Vec::with_capacity(viewport);
    let mut label_widths = Vec::with_capacity(viewport);
    lines.push(horizontal.slice(&plan.header(), ascii));
    for index in visible.iter().skip(start).take(viewport) {
        let node = &snapshot.nodes[*index];
        let row_guides = tree_guides(
            snapshot,
            node,
            ascii,
            show_tree_prefix,
            !parents_with_visible_children.contains(index)
                && app.collapsed.contains(&node.identity),
        );
        let row = plan.row(
            node,
            &row_guides,
            marks.contains_key(&node.identity),
            upgrades.as_ref().map(|infos| &infos.by_node[*index]),
        );
        lines.push(horizontal.slice(&row, ascii));
        guides.push(row_guides);
        label_widths.push(object_label(node).width());
    }
    let row_count = lines.len().saturating_sub(1);
    let content = content::TextContent::from(match content {
        TreeContent::Joined => lines.join("\n"),
        TreeContent::Omitted => String::new(),
    });
    Some(RenderedTree {
        lines,
        guides,
        content,
        start,
        row_count,
        horizontal,
        upgrade_range: plan.upgrade_range(),
        upgrades,
        checkbox_width,
        label_widths,
    })
}

pub(super) fn clicked_tree_position(
    body: Rect,
    column: u16,
    row: u16,
    start: usize,
    row_count: usize,
) -> Option<usize> {
    let inside = column >= body.x
        && column < body.x.saturating_add(body.width)
        && row > body.y
        && row < body.y.saturating_add(body.height);
    let row = inside.then(|| usize::from(row - body.y - 1))?;
    (row < row_count).then_some(start + row)
}

pub(super) fn fuzzy_score(candidate: &str, query: &str) -> Option<usize> {
    let candidate = candidate.to_lowercase();
    let query = query.to_lowercase();
    if query.is_empty() {
        return Some(0);
    }
    if candidate == query {
        return Some(10_000);
    }
    if candidate.starts_with(&query) {
        return Some(5_000usize.saturating_sub(candidate.len()));
    }

    let mut score = 0usize;
    let mut previous = None;
    let mut candidates = candidate.char_indices();
    for wanted in query.chars() {
        let (index, _) = candidates.find(|(_, character)| *character == wanted)?;
        score += 10;
        if previous.is_some_and(|previous| index == previous + 1) {
            score += 5;
        }
        previous = Some(index);
    }
    Some(score.saturating_sub(candidate.len()))
}

pub(super) fn resource_kind_label(kind: &ResourceKind, qualified: bool) -> String {
    if !qualified {
        return kind.kind.clone();
    }
    let group = if kind.group.is_empty() {
        "core"
    } else {
        &kind.group
    };
    format!("{}.{group}", kind.kind)
}

/// Row style by precedence: selection, then paused resources, then the overview group headers
/// (their own colour while healthy or unknown, the problem colour otherwise), then health.
pub(super) fn tree_row_style(theme: &Theme, node: &ProjectedNode, selected: bool) -> Style {
    if selected {
        theme.selected_row()
    } else if node.role == NodeRole::Header {
        match node.health {
            Health::Healthy | Health::Unknown => theme.group_row(),
            Health::Warning | Health::Unhealthy => {
                theme.health(node.health).add_modifier(Modifier::BOLD)
            }
        }
    } else if node.paused {
        theme.fg(theme.palette.peach())
    } else {
        theme.health(node.health)
    }
}

pub(super) fn health_filter_label(filter: HealthFilter) -> &'static str {
    match filter {
        HealthFilter::All => "All",
        HealthFilter::Unhealthy => "Unhealthy",
        HealthFilter::Healthy => "Healthy",
    }
}

pub(super) fn render_resource_missing(frame: &mut ratatui::Frame<'_>, area: Rect, app: &App) {
    let scope = app.trace_namespace.as_deref().map_or_else(
        || "the current namespace".to_owned(),
        |namespace| format!("namespace {namespace}"),
    );
    let context = app
        .cli
        .context
        .as_deref()
        .map(|context| format!("Context: {context}"));
    let mut lines = vec![
        Line::styled("Resource not found", app.theme.warning().bold()),
        Line::from(""),
        Line::from(format!(
            "{} could not be found in {scope}.",
            text::sanitize(&app.resource)
        )),
        Line::from(
            "It may have been deleted or the selected context or namespace may have changed.",
        ),
    ];
    if let Some(context) = context {
        lines.push(Line::from(""));
        lines.push(Line::styled(context, app.theme.subtle()));
    }
    lines.extend([Line::from(""), Line::from("Press r to retry or q to quit.")]);
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(bordered_block(
                Line::from(vec![
                    Span::raw(" Resources "),
                    Span::styled("[0/0]", app.theme.counter()),
                    Span::raw(" "),
                ]),
                &app.theme,
            )),
        area,
    );
}

pub(super) fn condition_text(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "True",
        Some(false) => "False",
        None => "-",
    }
}

fn column_width(
    snapshot: &Snapshot,
    visible: &[usize],
    header: &str,
    cell: &dyn Fn(&ProjectedNode) -> usize,
) -> usize {
    visible
        .iter()
        .map(|index| cell(&snapshot.nodes[*index]))
        .max()
        .unwrap_or_default()
        .max(header.len())
}

pub(super) struct TablePlan {
    available: usize,
    object: usize,
    logical_name: usize,
    external_name: usize,
    management_policies: usize,
    group: usize,
    status: usize,
    package: bool,
    timestamps: bool,
    version: usize,
    state: usize,
    ascii: bool,
    checkboxes: bool,
    columns: ColumnSet,
    namespace: usize,
    composition: usize,
    extra_columns: Vec<ExtraColumn>,
}

impl TablePlan {
    pub(super) fn new(
        snapshot: &Snapshot,
        visible: &[usize],
        available: usize,
        package: bool,
        short: bool,
        ascii: bool,
    ) -> Self {
        let width = |header: &str, cell: &dyn Fn(&ProjectedNode) -> usize| {
            column_width(snapshot, visible, header, cell)
        };
        let object = width("OBJECT", &|node| {
            let cell = object_cell(snapshot, node, ascii).width();
            match node.role {
                NodeRole::Header => cell.min(HEADER_OBJECT_MAX_WIDTH),
                NodeRole::Resource => cell,
            }
        });
        let logical_name = width("LOGICAL NAME", &|node| logical_name_cell(node).width());
        let external_name = width("EXTERNAL NAME", &|node| external_name_cell(node).width());
        let management_policies = width("MANAGEMENT POLICIES", &|node| {
            management_policies_cell(node).width()
        });
        let group = width("GROUP", &|node| group_cell(node).width());
        let timestamps = !short;
        let version = if package {
            width("VERSION", &|node| {
                node.version.as_deref().map_or(0, UnicodeWidthStr::width)
            })
        } else {
            0
        };
        let state = if package {
            width("STATE", &|node| {
                node.state.as_deref().map_or(0, UnicodeWidthStr::width)
            })
        } else {
            0
        };
        let status = width("STATUS", &|node| status_cell(node).width())
            .min(24)
            .min((available / 3).max("STATUS".len()))
            .min(available.saturating_sub(5));
        let object = object.min(available.saturating_sub(status + 5) * 3 / 5);
        Self {
            available,
            object,
            logical_name,
            external_name,
            management_policies,
            group,
            status,
            package,
            timestamps,
            version,
            state,
            ascii,
            checkboxes: false,
            columns: ColumnSet::Trace,
            namespace: 0,
            composition: 0,
            extra_columns: Vec::new(),
        }
    }

    /// Selects the column set. The overview set also sizes its NAMESPACE and COMPOSITION columns.
    fn with_columns(mut self, columns: ColumnSet, snapshot: &Snapshot, visible: &[usize]) -> Self {
        self.columns = columns;
        if columns == ColumnSet::Overview {
            let width = |header: &str, cell: &dyn Fn(&ProjectedNode) -> usize| {
                column_width(snapshot, visible, header, cell)
            };
            self.namespace =
                width("NAMESPACE", &|node| namespace_cell(node).width()).min(NAMESPACE_MAX_WIDTH);
            self.composition = width("COMPOSITION", &|node| composition_cell(node).width())
                .min(COMPOSITION_MAX_WIDTH);
            self.object = self.object.min(self.overview_object_budget());
        }
        self
    }

    /// The most OBJECT may take so the decision columns stay on screen without scrolling:
    /// NAMESPACE through SYNCED when that leaves a usable OBJECT, else through LATEST.
    /// Call after the checkbox cells are reserved.
    fn overview_object_budget(&self) -> usize {
        let through_latest = self.namespace + UPGRADE_WIDTH + CURRENT_WIDTH + LATEST_WIDTH;
        let blocks = [
            through_latest + READY_WIDTH + SYNCED_WIDTH + 5 * COLUMN_GAP,
            through_latest + 3 * COLUMN_GAP,
        ];
        let room = |block: usize| self.available.saturating_sub((self.status + 3) + 2 + block);
        if room(blocks[0]) >= OVERVIEW_OBJECT_FLOOR {
            room(blocks[0])
        } else {
            room(blocks[1]).max(OVERVIEW_OBJECT_FLOOR)
        }
    }

    /// Start column and width of the UPGRADE cell within a full (unsliced) row.
    pub(super) fn upgrade_range(&self) -> Option<(usize, usize)> {
        let mut start = 0;
        for column in self.columns() {
            if column.field == Field::Upgrade {
                return Some((start, column.width));
            }
            start += column.width + COLUMN_GAP;
        }
        None
    }

    /// Reserves the pinned checkbox cells; shown only while resources are marked.
    fn with_checkboxes(mut self, visible: bool) -> Self {
        if visible {
            self.checkboxes = true;
            self.object += CHECKBOX_WIDTH;
        }
        self
    }

    fn with_extra_columns(mut self, columns: Vec<ExtraColumn>) -> Self {
        self.extra_columns = columns;
        self
    }

    pub(super) fn from_flags(
        snapshot: &Snapshot,
        visible: &[usize],
        flags: &PlanFlags,
        extra_columns: &BTreeMap<String, Vec<ExtraColumnConfig>>,
    ) -> Self {
        Self::new(
            snapshot,
            visible,
            flags.available,
            flags.package,
            flags.short,
            flags.ascii,
        )
        .with_checkboxes(flags.checkboxes)
        .with_columns(flags.columns, snapshot, visible)
        .with_optional_columns(
            flags.logical_name,
            flags.external_name,
            flags.management_policies,
        )
        .with_extra_columns(columns::resolve(extra_columns, snapshot, visible))
    }

    /// Drops each optional name column that is not shown.
    fn with_optional_columns(
        mut self,
        logical_name: bool,
        external_name: bool,
        management_policies: bool,
    ) -> Self {
        if !logical_name {
            self.logical_name = 0;
        }
        if !external_name {
            self.external_name = 0;
        }
        if !management_policies {
            self.management_policies = 0;
        }
        self
    }

    /// Every column of the full row, in display order.
    fn columns(&self) -> Vec<Column<'_>> {
        let mut columns = vec![Column::new(
            if self.checkboxes {
                OBJECT_HEADER
            } else {
                "OBJECT"
            },
            self.object,
            Field::Object,
        )];
        let optional = [
            ("LOGICAL NAME", self.logical_name, Field::LogicalName),
            ("EXTERNAL NAME", self.external_name, Field::ExternalName),
            (
                "MANAGEMENT POLICIES",
                self.management_policies,
                Field::ManagementPolicies,
            ),
        ];
        columns.extend(
            optional
                .into_iter()
                .filter(|(_, width, _)| *width > 0)
                .map(|(header, width, field)| Column::new(header, width, field)),
        );
        if self.package {
            if self.version > 0 {
                columns.push(Column::new("VERSION", self.version, Field::Version));
            }
            columns.push(Column::new("INSTALLED", INSTALLED_WIDTH, Field::Synced));
            if self.timestamps {
                columns.push(Column::new(
                    "INSTALLED LAST",
                    TIMESTAMP_WIDTH,
                    Field::SyncedLast,
                ));
            }
            columns.push(Column::new("HEALTHY", HEALTHY_WIDTH, Field::Ready));
            if self.timestamps {
                columns.push(Column::new(
                    "HEALTHY LAST",
                    TIMESTAMP_WIDTH,
                    Field::ReadyLast,
                ));
            }
            if self.state > 0 {
                columns.push(Column::new("STATE", self.state, Field::State));
            }
        } else {
            match self.columns {
                ColumnSet::Trace => {
                    columns.push(Column::new("GROUP", self.group, Field::Group));
                    columns.push(Column::new("SYNCED", SYNCED_WIDTH, Field::Synced));
                    if self.timestamps {
                        columns.push(Column::new(
                            "SYNCED LAST",
                            TIMESTAMP_WIDTH,
                            Field::SyncedLast,
                        ));
                    }
                    columns.push(Column::new("READY", READY_WIDTH, Field::Ready));
                    if self.timestamps {
                        columns.push(Column::new("READY LAST", TIMESTAMP_WIDTH, Field::ReadyLast));
                    }
                }
                ColumnSet::Upgrade => {
                    columns.push(Column::new("GROUP", self.group, Field::Group));
                    columns.push(Column::new("CURRENT", CURRENT_WIDTH, Field::Current));
                    columns.push(Column::new("LATEST", LATEST_WIDTH, Field::Latest));
                    columns.push(Column::new("UPGRADE", UPGRADE_WIDTH, Field::Upgrade));
                }
                ColumnSet::Overview => {
                    columns.push(Column::new("NAMESPACE", self.namespace, Field::Namespace));
                    columns.push(Column::new("UPGRADE", UPGRADE_WIDTH, Field::Upgrade));
                    columns.push(Column::new("CURRENT", CURRENT_WIDTH, Field::Current));
                    columns.push(Column::new("LATEST", LATEST_WIDTH, Field::Latest));
                    columns.push(Column::new("READY", READY_WIDTH, Field::Ready));
                    columns.push(Column::new("SYNCED", SYNCED_WIDTH, Field::Synced));
                    columns.push(Column::new(
                        "COMPOSITION",
                        self.composition,
                        Field::Composition,
                    ));
                }
            }
        }
        columns.extend(
            self.extra_columns
                .iter()
                .enumerate()
                .map(|(index, column)| {
                    Column::new(column.header.as_str(), column.width, Field::Extra(index))
                }),
        );
        columns.push(Column::new("STATUS", self.status, Field::Status));
        columns
    }

    fn row_width(&self) -> usize {
        let columns = self.columns();
        let widths: usize = columns.iter().map(|column| column.width).sum();
        widths + columns.len().saturating_sub(1) * COLUMN_GAP
    }

    pub(super) fn horizontal_layout(&self, offset: usize) -> TreeHorizontalLayout {
        let right_pinned_width = (self.status + 3).min(self.available);
        let pinned_width = (self.object + 2).min(self.available.saturating_sub(right_pinned_width));
        let viewport_width = self
            .available
            .saturating_sub(pinned_width + right_pinned_width);
        let content_width = self
            .row_width()
            .saturating_sub(pinned_width + self.status + 2);
        let mut horizontal = TreeHorizontalLayout {
            pinned_width,
            right_pinned_width,
            viewport_width,
            content_width,
            offset: 0,
        };
        horizontal.offset = offset.min(horizontal.max_offset());
        horizontal
    }

    pub(super) fn header(&self) -> String {
        let columns: Vec<_> = self
            .columns()
            .iter()
            .map(|column| (column.header, column.width))
            .collect();
        format_columns(&columns)
    }

    pub(super) fn row(
        &self,
        node: &ProjectedNode,
        guides: &str,
        marked: bool,
        upgrade: Option<&UpgradeInfo>,
    ) -> String {
        let label = object_label(node);
        let fit = |width: usize| {
            if node.role == NodeRole::Header {
                compact_header_object(guides, node, width)
            } else {
                compact_object(guides, &label, width)
            }
        };
        let object = if self.checkboxes {
            format!(
                "{} {}",
                if marked { "[x]" } else { "[ ]" },
                fit(self.object.saturating_sub(CHECKBOX_WIDTH))
            )
        } else {
            fit(self.object)
        };
        let columns = self.columns();
        let cells: Vec<_> = columns
            .iter()
            .map(|column| self.cell(column.field, node, &object, upgrade))
            .collect();
        let padded: Vec<_> = cells
            .iter()
            .zip(&columns)
            .map(|(cell, column)| (cell.as_ref(), column.width))
            .collect();
        format_columns_owned(&padded)
    }

    fn cell<'a>(
        &self,
        field: Field,
        node: &'a ProjectedNode,
        object: &'a str,
        upgrade: Option<&'a UpgradeInfo>,
    ) -> Cow<'a, str> {
        let number = |value: Option<i64>| value.map_or_else(|| "-".to_owned(), |n| n.to_string());
        if node.role == NodeRole::Header && field != Field::Object {
            return Cow::Borrowed("");
        }
        match field {
            Field::Object => Cow::Borrowed(object),
            Field::Namespace => Cow::Owned(namespace_cell(node)),
            Field::Composition => Cow::Owned(composition_cell(node)),
            Field::LogicalName => Cow::Owned(logical_name_cell(node)),
            Field::ExternalName => Cow::Owned(external_name_cell(node)),
            Field::ManagementPolicies => Cow::Owned(management_policies_cell(node)),
            Field::Group => Cow::Owned(group_cell(node)),
            Field::Version => Cow::Owned(text::sanitize(node.version.as_deref().unwrap_or("-"))),
            Field::State => Cow::Owned(text::sanitize(node.state.as_deref().unwrap_or("-"))),
            Field::Synced => Cow::Borrowed(condition_text(node.synced)),
            Field::SyncedLast => Cow::Borrowed(node.synced_last.as_deref().unwrap_or("-")),
            Field::Ready => Cow::Borrowed(condition_text(node.ready)),
            Field::ReadyLast => Cow::Borrowed(node.ready_last.as_deref().unwrap_or("-")),
            Field::Current => Cow::Owned(number(upgrade.and_then(|info| info.current))),
            Field::Latest => Cow::Owned(number(upgrade.and_then(|info| info.latest))),
            Field::Upgrade => {
                Cow::Borrowed(upgrade.map_or("", |info| info.state.label(self.ascii)))
            }
            Field::Extra(index) => Cow::Owned(self.extra_columns[index].value(node)),
            Field::Status => Cow::Owned(status_cell(node)),
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Field {
    Object,
    LogicalName,
    ExternalName,
    ManagementPolicies,
    Namespace,
    Composition,
    Group,
    Version,
    State,
    Synced,
    SyncedLast,
    Ready,
    ReadyLast,
    Current,
    Latest,
    Upgrade,
    Extra(usize),
    Status,
}

struct Column<'a> {
    header: &'a str,
    width: usize,
    field: Field,
}

impl<'a> Column<'a> {
    fn new(header: &'a str, width: usize, field: Field) -> Self {
        Self {
            header,
            width,
            field,
        }
    }
}

pub(super) fn object_cell(snapshot: &Snapshot, node: &ProjectedNode, ascii: bool) -> String {
    object_cell_with_state(snapshot, node, ascii)
}

pub(super) fn object_cell_with_state(
    snapshot: &Snapshot,
    node: &ProjectedNode,
    ascii: bool,
) -> String {
    object_cell_with_tree_state(snapshot, node, ascii, true, false)
}

pub(super) fn object_cell_with_tree_state(
    snapshot: &Snapshot,
    node: &ProjectedNode,
    ascii: bool,
    show_tree_prefix: bool,
    collapsed: bool,
) -> String {
    format!(
        "{}{}",
        tree_guides(snapshot, node, ascii, show_tree_prefix, collapsed),
        object_label(node)
    )
}

fn object_label(node: &ProjectedNode) -> String {
    if node.role == NodeRole::Header {
        return format!(
            "{} ({})",
            text::sanitize(&node.resource_kind.to_string()),
            node.child_count
        );
    }
    format!(
        "{}/{}",
        text::sanitize(&node.identity.kind),
        text::sanitize(&node.identity.name)
    )
}

/// The tree connector prefix and disclosure marker that lead an object cell.
fn tree_guides(
    snapshot: &Snapshot,
    node: &ProjectedNode,
    ascii: bool,
    show_tree_prefix: bool,
    collapsed: bool,
) -> String {
    let mut prefix = if show_tree_prefix {
        tree_prefix(snapshot, node, ascii)
    } else {
        String::new()
    };
    let leaf_with_tree_prefix = node.child_count == 0 && !prefix.is_empty();
    if leaf_with_tree_prefix {
        prefix.pop();
    }
    let disclosure = match (node.child_count > 0, collapsed, ascii) {
        (false, _, true) if leaf_with_tree_prefix => "-- ",
        (false, _, false) if leaf_with_tree_prefix => "── ",
        (false, _, _) => "  ",
        (true, true, true) => "+ ",
        (true, false, true) => "- ",
        (true, true, false) => "▸ ",
        (true, false, false) => "▾ ",
    };
    format!("{prefix}{disclosure}")
}

fn logical_name_cell(node: &ProjectedNode) -> String {
    annotation_cell(
        node,
        "/metadata/annotations/crossplane.io~1composition-resource-name",
    )
}

fn external_name_cell(node: &ProjectedNode) -> String {
    annotation_cell(node, "/metadata/annotations/crossplane.io~1external-name")
}

fn management_policies_cell(node: &ProjectedNode) -> String {
    let Some(policies) = node
        .object
        .pointer("/spec/managementPolicies")
        .and_then(serde_json::Value::as_array)
    else {
        return "-".into();
    };
    let names: Vec<&str> = policies
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect();
    let value = if names.is_empty() {
        "-".to_owned()
    } else if names == ["*"] {
        "*".to_owned()
    } else {
        names.join(",")
    };
    text::sanitize(&value).replace(['\n', '\t'], " ")
}

fn annotation_cell(node: &ProjectedNode, pointer: &str) -> String {
    let value = node
        .object
        .pointer(pointer)
        .and_then(serde_json::Value::as_str)
        .unwrap_or("-");
    text::sanitize(value).replace(['\n', '\t'], " ")
}

fn namespace_cell(node: &ProjectedNode) -> String {
    match node.identity.namespace.as_deref() {
        _ if node.role == NodeRole::Header => String::new(),
        Some(namespace) => truncate_middle(&text::sanitize(namespace), NAMESPACE_MAX_WIDTH),
        None => "-".into(),
    }
}

fn composition_cell(node: &ProjectedNode) -> String {
    match crate::inspect::spec_name(&node.object, "compositionRef") {
        Some(name) => truncate_middle(&text::sanitize(name), COMPOSITION_MAX_WIDTH),
        None if node.role == NodeRole::Header => String::new(),
        None => "-".into(),
    }
}

pub(super) fn group_cell(node: &ProjectedNode) -> String {
    if node.identity.group.is_empty() {
        "core".into()
    } else {
        text::sanitize(&node.identity.group)
    }
}

fn status_cell(node: &ProjectedNode) -> String {
    if node.paused {
        "Paused".into()
    } else {
        text::sanitize(&node.status).replace(['\n', '\t'], " ")
    }
}

pub(super) fn format_columns(columns: &[(&str, usize)]) -> String {
    format_columns_owned(columns)
}

pub(super) fn format_columns_owned(columns: &[(&str, usize)]) -> String {
    columns
        .iter()
        .map(|(value, width)| pad_or_truncate(value, *width))
        .collect::<Vec<_>>()
        .join("  ")
}

pub(super) fn pad_or_truncate(value: &str, width: usize) -> String {
    let current = value.width();
    if current <= width {
        return format!("{value}{}", " ".repeat(width - current));
    }
    if width == 0 {
        return String::new();
    }
    if width == 1 {
        return "…".into();
    }
    let mut result = String::new();
    let target = width - 1;
    let mut used = 0;
    for grapheme in value.graphemes(true) {
        let grapheme_width = grapheme.width();
        if used + grapheme_width > target {
            break;
        }
        result.push_str(grapheme);
        used += grapheme_width;
    }
    result.push('…');
    result.push_str(&" ".repeat(width.saturating_sub(result.width())));
    result
}

/// Fewer cells than this left for the label means the guides are kept only
/// as a single marker.
const MIN_LABEL_WIDTH: usize = 4;

fn guides_overflow(guides_width: usize, width: usize) -> bool {
    width < MIN_LABEL_WIDTH || guides_width + MIN_LABEL_WIDTH > width
}

/// Fits an object cell into `width`, shortening the middle of the label so
/// the tree guides always stay whole and the ellipsis never lands inside them.
pub(super) fn compact_object(guides: &str, label: &str, width: usize) -> String {
    if guides.width() + label.width() <= width {
        return format!("{guides}{label}");
    }
    if guides_overflow(guides.width(), width) {
        return compact_marker(&format!("{guides}{label}"), width);
    }
    format!("{guides}{}", truncate_middle(label, width - guides.width()))
}

/// A kind header row, `guides` then `Kind.group (N)`, fitted into `width`.
fn compact_header_object(guides: &str, node: &ProjectedNode, width: usize) -> String {
    let kind = text::sanitize(&node.resource_kind.kind);
    let group = text::sanitize(&node.resource_kind.group);
    let full = format!("{guides}{}", object_label(node));
    if full.width() <= width {
        return full;
    }
    if guides_overflow(guides.width(), width) {
        return compact_marker(&full, width);
    }
    format!(
        "{guides}{}",
        compact_header_label(&kind, &group, node.child_count, width - guides.width())
    )
}

/// Fits `Kind.group (N)` into `width` cells while keeping what tells groups apart.
///
/// The kind shrinks first, from its end, so `.group (N)` stays whole. Only when even a one
/// cell kind plus an ellipsis does not leave room does the group shrink. It then keeps its
/// first label, which is usually the feature branch or team, and its last cells, and drops
/// the middle (`pieter.…dai.nn.nl`). The count always stays. The result is never wider than
/// `width`.
pub(super) fn compact_header_label(kind: &str, group: &str, count: usize, width: usize) -> String {
    let dotted = if group.is_empty() {
        String::new()
    } else {
        format!(".{group}")
    };
    let tail = format!(" ({count})");
    let full = format!("{kind}{dotted}{tail}");
    if full.width() <= width {
        return full;
    }
    // Kind shortened to its start plus an ellipsis needs at least two cells.
    let kind_room = width.saturating_sub(dotted.width() + tail.width());
    if kind_room >= 2 {
        return format!("{}{dotted}{tail}", truncate_end(kind, kind_room));
    }
    let group_room = width.saturating_sub("…".width() + 1 + tail.width());
    let first_label = group.split('.').next().unwrap_or_default();
    let rest = group
        .get(first_label.len()..)
        .unwrap_or_default()
        .trim_start_matches('.');
    let shortened = if group.width() <= group_room {
        group.to_owned()
    } else if first_label.width() + 2 <= group_room {
        let room = group_room - first_label.width() - 2;
        let mut kept = Vec::new();
        let mut used = 0;
        for grapheme in rest.graphemes(true).rev() {
            if used + grapheme.width() > room {
                break;
            }
            kept.push(grapheme);
            used += grapheme.width();
        }
        kept.reverse();
        format!("{first_label}.…{}", kept.concat().trim_start_matches('.'))
    } else {
        truncate_end(first_label, group_room)
    };
    let label = format!(
        "…{}{shortened}{tail}",
        if group.is_empty() { "" } else { "." }
    );
    if label.width() <= width {
        label
    } else if width == 0 {
        String::new()
    } else {
        truncate_end(&label, width)
    }
}

fn compact_marker(value: &str, width: usize) -> String {
    if value.width() <= width || width < 4 {
        return value.to_owned();
    }
    let marker = &value[..value
        .char_indices()
        .nth(1)
        .map_or(value.len(), |(index, _)| index)];
    let suffix_width = width.saturating_sub(marker.width() + 1);
    let mut suffix = String::new();
    let mut used = 0;
    for character in value.chars().rev() {
        let character_width = character.width().unwrap_or(0);
        if used + character_width > suffix_width {
            break;
        }
        suffix.insert(0, character);
        used += character_width;
    }
    format!("{marker}…{suffix}")
}

pub(super) fn horizontal_slice(value: &str, offset: usize, width: usize) -> String {
    let mut position = 0;
    let end = offset.saturating_add(width);
    let mut result = String::new();
    for grapheme in value.graphemes(true) {
        let next = position + grapheme.width();
        if next <= offset {
            position = next;
            continue;
        }
        if position >= end {
            break;
        }
        if position < offset || next > end {
            // A wide grapheme crossing an edge occupies blank cells rather than
            // shifting every subsequent column or drawing half a glyph.
            result.push_str(&" ".repeat(next.min(end).saturating_sub(position.max(offset))));
        } else {
            result.push_str(grapheme);
        }
        position = next;
    }
    result
}

pub(super) fn tree_prefix(snapshot: &Snapshot, node: &ProjectedNode, ascii: bool) -> String {
    if node.depth == 0 {
        return String::new();
    }
    let mut ancestors = Vec::with_capacity(node.depth);
    let mut parent = node.parent;
    while let Some(index) = parent {
        ancestors.push(&snapshot.nodes[index]);
        parent = snapshot.nodes[index].parent;
    }
    ancestors.reverse();
    let mut prefix = String::new();
    for ancestor in ancestors.iter().skip(1) {
        if ancestor.is_last_child {
            prefix.push_str("   ");
        } else if ascii {
            prefix.push_str("|  ");
        } else {
            prefix.push_str("│  ");
        }
    }
    if ascii {
        prefix.push_str(if node.is_last_child { "`- " } else { "|- " });
    } else {
        prefix.push_str(if node.is_last_child {
            "╰─ "
        } else {
            "├─ "
        });
    }
    prefix
}

/// How a title part is drawn.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TitleStyle {
    Plain,
    Counter,
    Filter,
    Upgradable,
}

/// One piece of a table title. `lead` is the separator before it and `rank` says when it
/// gives way on a narrow table: parts with a lower rank are dropped first, and `None` is
/// never dropped.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct TitlePart {
    pub(super) lead: &'static str,
    pub(super) text: String,
    pub(super) style: TitleStyle,
    pub(super) rank: Option<u8>,
}

const TITLE_SEPARATOR: &str = " · ";
const TITLE_ELLIPSIS: &str = "…";

impl TitlePart {
    fn new(
        lead: &'static str,
        text: impl Into<String>,
        style: TitleStyle,
        rank: Option<u8>,
    ) -> Self {
        Self {
            lead,
            text: text.into(),
            style,
            rank,
        }
    }

    fn width(&self) -> usize {
        self.lead.width() + self.text.width()
    }
}

/// The parts that fit `width` columns, the trailing space of the title included. Parts with
/// the lowest rank go first, and an ellipsis marks that something was dropped. When even the
/// parts that never drop are too wide, they are cut with an ellipsis.
pub(super) fn fit_title(parts: &[TitlePart], width: usize) -> Vec<TitlePart> {
    let mut kept: Vec<TitlePart> = parts.to_vec();
    let mut dropped = false;
    let total = |kept: &[TitlePart], dropped: bool| {
        kept.iter().map(TitlePart::width).sum::<usize>()
            + if dropped {
                TITLE_SEPARATOR.width() + TITLE_ELLIPSIS.width()
            } else {
                0
            }
            + 1
    };
    while total(&kept, dropped) > width {
        let Some(victim) = kept
            .iter()
            .enumerate()
            .filter_map(|(index, part)| part.rank.map(|rank| (rank, index)))
            .min()
            .map(|(_, index)| index)
        else {
            break;
        };
        kept.remove(victim);
        dropped = true;
    }
    if dropped {
        kept.push(TitlePart::new(
            TITLE_SEPARATOR,
            TITLE_ELLIPSIS,
            TitleStyle::Plain,
            None,
        ));
    }
    if total(&kept, false) > width {
        let joined: String = kept
            .iter()
            .map(|part| format!("{}{}", part.lead, part.text))
            .collect();
        let budget = width.saturating_sub(1);
        let text = if budget == 0 {
            String::new()
        } else {
            truncate_end(&joined, budget)
        };
        return vec![TitlePart::new("", text, TitleStyle::Plain, None)];
    }
    kept
}

/// The title as plain text, for tests and width checks.
#[cfg(test)]
pub(super) fn table_title(parts: &[TitlePart], width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let mut title: String = fit_title(parts, width)
        .iter()
        .map(|part| format!("{}{}", part.lead, part.text))
        .collect();
    title.push(' ');
    title
}

fn title_spans(parts: &[TitlePart], theme: &Theme) -> Vec<Span<'static>> {
    let styled = |style: TitleStyle| match style {
        TitleStyle::Plain => Style::default(),
        TitleStyle::Counter => theme.counter(),
        TitleStyle::Filter => theme
            .fg(theme.palette.teal())
            .remove_modifier(Modifier::BOLD),
        TitleStyle::Upgradable => theme
            .fg(theme.palette.peach())
            .remove_modifier(Modifier::BOLD),
    };
    let mut spans: Vec<Span<'static>> = parts
        .iter()
        .flat_map(|part| {
            [
                Span::raw(part.lead.to_owned()),
                Span::styled(part.text.clone(), styled(part.style)),
            ]
        })
        .collect();
    spans.push(Span::raw(" "));
    spans
}

/// Everything the table title can say, in display order. Active filters show here, so the
/// footer can always show the key hints. Ranks give the order parts drop on a narrow table:
/// excluded kinds, find, kind, health, the `/` text, upgradable, then the upgrade view's
/// count, and the marked count last.
fn title_parts(app: &App, visible: &[usize], node_count: usize) -> Vec<TitlePart> {
    let heading = if app.upgrade_view {
        "Upgrade revisions"
    } else {
        "Resources"
    };
    let mut parts = vec![
        TitlePart::new(" ", heading, TitleStyle::Plain, None),
        TitlePart::new(
            " ",
            format!("[{}/{node_count}]", visible.len()),
            TitleStyle::Counter,
            None,
        ),
    ];
    if !app.filter.is_empty() {
        parts.push(TitlePart::new(
            TITLE_SEPARATOR,
            format!("/{}", text::sanitize(&app.filter)),
            TitleStyle::Filter,
            Some(5),
        ));
    }
    if let Some(kind) = &app.kind_filter {
        parts.push(TitlePart::new(
            TITLE_SEPARATOR,
            format!("Kind: {}", text::sanitize(&app.kind_filter_label(kind))),
            TitleStyle::Filter,
            Some(3),
        ));
    }
    if app.health_filter != HealthFilter::All {
        parts.push(TitlePart::new(
            TITLE_SEPARATOR,
            format!("Health: {}", health_filter_label(app.health_filter)),
            TitleStyle::Filter,
            Some(4),
        ));
    }
    if app.upgradable_only {
        parts.push(TitlePart::new(
            TITLE_SEPARATOR,
            "Upgradable",
            TitleStyle::Upgradable,
            Some(6),
        ));
    }
    if !app.excluded_kinds.is_empty() {
        let mut excluded: Vec<String> =
            app.excluded_kinds.iter().map(ToString::to_string).collect();
        excluded.sort_by_key(|kind| kind.to_lowercase());
        parts.push(TitlePart::new(
            TITLE_SEPARATOR,
            text::sanitize(&if excluded.len() <= 2 {
                format!("Excluded: {}", excluded.join(", "))
            } else {
                format!("Excluded kinds: {}", excluded.len())
            }),
            TitleStyle::Filter,
            Some(1),
        ));
    }
    if !app.find.is_empty() {
        parts.push(TitlePart::new(
            TITLE_SEPARATOR,
            format!("Find: {}", text::sanitize(&app.find)),
            TitleStyle::Filter,
            Some(2),
        ));
    }
    if app.upgrade_view {
        let note = if app.revisions.is_refreshing() && app.revisions.has_cache() {
            " · refreshing"
        } else if app.revisions.error().is_some() && app.revisions.has_cache() {
            " · cached, refresh failed"
        } else {
            ""
        };
        parts.push(TitlePart::new(
            TITLE_SEPARATOR,
            format!("{} available{note}", app.upgrade_available_count()),
            TitleStyle::Plain,
            Some(7),
        ));
    }
    if !app.active_marks().is_empty() {
        let hidden = app.hidden_marked_count(visible);
        parts.push(TitlePart::new(
            TITLE_SEPARATOR,
            format!(
                "{} marked{}",
                app.active_marks().len(),
                if hidden > 0 {
                    format!(" ({hidden} hidden)")
                } else {
                    String::new()
                }
            ),
            TitleStyle::Plain,
            Some(8),
        ));
    }
    parts
}

pub(super) fn render_prompt(frame: &mut ratatui::Frame<'_>, area: Rect, app: &App) {
    let slots_apply = !app.resource_missing
        && !app.upgrade_view
        && matches!(app.mode, InputMode::Normal | InputMode::Help);
    let region = slot_region_width(area.width).filter(|_| slots_apply);
    let hint_width = usize::from(area.width - region.unwrap_or(0));
    let line: Line<'static> = if app.resource_missing {
        hint_line(" r:retry  q:quit", &app.theme)
    } else {
        match app.mode {
            InputMode::Command => {
                prompt_line(&app.theme, ":", app.theme.palette.mauve(), &app.input)
            }
            InputMode::Filter => prompt_line(&app.theme, "/", app.theme.palette.teal(), &app.input),
            InputMode::Find => {
                prompt_line(&app.theme, " Find:", app.theme.palette.teal(), &app.input)
            }
            InputMode::Normal | InputMode::Help if app.upgrade_view => {
                hint_line(&fit_hints(&upgrade_footer_groups(), hint_width), &app.theme)
            }
            InputMode::Normal | InputMode::Help => {
                let groups = if app.screen == Screen::Overview {
                    overview_footer_groups(app.config.read_only)
                } else {
                    main_footer_groups(app.config.read_only)
                };
                hint_line(&fit_hints(&groups, hint_width), &app.theme)
            }
        }
    };
    let left_width = line.width().min(hint_width);
    let left_area = Rect {
        width: hint_width as u16,
        ..area
    };
    frame.render_widget(Paragraph::new(line).style(app.theme.subtle()), left_area);
    if region.is_some() {
        let selected = app.selected_node();
        let (first_slot, details) = (
            DETAILS_SLOT,
            selected.is_some_and(|node| node.status_details.is_some()),
        );
        let inspectable =
            selected.is_some_and(|node| crate::inspect::classify(&node.object).is_some());
        let scrollable = app
            .tree_area(frame.area())
            .and_then(|tree| tree_table_plan(app, tree, &app.visible_shared()))
            .is_some_and(|plan| {
                let horizontal = plan.horizontal_layout(app.resource_horizontal_scroll);
                horizontal.max_offset() > 0 && horizontal.viewport_width > 0
            });
        let mut spans = vec![Span::styled(
            format!("  {SLOT_SEPARATOR}  "),
            app.theme.subtle(),
        )];
        for (index, (text, active)) in [
            (first_slot, details),
            (INSPECT_SLOT, inspectable),
            (SCROLL_SLOT, scrollable),
        ]
        .into_iter()
        .enumerate()
        {
            if index > 0 {
                spans.push(Span::raw("  "));
            }
            if active {
                spans.extend(hint_line(text, &app.theme).spans);
            } else {
                spans.push(Span::styled(text, app.theme.subtle()));
            }
        }
        let offset = left_width as u16;
        let slots_area = Rect {
            x: area.x + offset,
            width: area.width - offset,
            ..area
        };
        frame.render_widget(
            Paragraph::new(Line::from(spans)).style(app.theme.subtle()),
            slots_area,
        );
    }
}

/// Render `key:label` hints separated by two spaces, with each key bold in the
/// key color. A leading `:` is the key itself, as in `::command`.
pub(super) fn hint_line(text: &str, theme: &Theme) -> Line<'static> {
    let key_style = theme
        .fg(theme.palette.sky())
        .bold()
        .remove_modifier(Modifier::DIM);
    let mut spans = Vec::new();
    for (index, entry) in text.split("  ").enumerate() {
        if index > 0 {
            spans.push(Span::raw("  "));
        }
        let trimmed = entry.trim_start_matches(' ');
        let (indent, rest) = entry.split_at(entry.len() - trimmed.len());
        if !indent.is_empty() {
            spans.push(Span::raw(indent.to_owned()));
        }
        let split = if rest.starts_with(':') {
            Some(1)
        } else {
            rest.find(':')
        };
        match split {
            Some(at) => {
                spans.push(Span::styled(rest[..at].to_owned(), key_style));
                spans.push(Span::raw(rest[at..].to_owned()));
            }
            None => spans.push(Span::raw(rest.to_owned())),
        }
    }
    Line::from(spans)
}

/// A sofka-style input prompt: a bold coloured sigil, the typed text, then a
/// block cursor in the sigil colour.
fn prompt_line(
    theme: &Theme,
    sigil: &str,
    color: ratatui::style::Color,
    input: &str,
) -> Line<'static> {
    let plain = Modifier::DIM;
    Line::from(vec![
        Span::styled(
            sigil.to_owned(),
            theme.fg(color).bold().remove_modifier(plain),
        ),
        Span::styled(
            input.to_owned(),
            theme.fg(theme.palette.text()).remove_modifier(plain),
        ),
        Span::styled("█", theme.fg(color).remove_modifier(plain)),
    ])
}

pub(super) fn render_palette(frame: &mut ratatui::Frame<'_>, area: Rect, app: &App) {
    let entries = app.palette_entries();
    let popup = palette_area(area, entries.len());
    clear_overlay(frame, popup, &app.theme);
    let items = if entries.is_empty() {
        vec![ListItem::new("  No matching resource kinds")]
    } else {
        entries
            .iter()
            .map(|entry| palette_list_item(entry, &app.theme))
            .collect()
    };
    let mut state = ListState::default();
    if !entries.is_empty() {
        state.select(Some(app.palette_selected.min(entries.len() - 1)));
    }
    let list = List::new(items)
        .block(bordered_block(PALETTE_TITLE, &app.theme))
        .highlight_style(app.theme.selected_row());
    frame.render_stateful_widget(list, popup, &mut state);
}

pub(super) fn palette_list_item<'a>(entry: &'a PaletteEntry, theme: &Theme) -> ListItem<'a> {
    match &entry.action {
        PaletteAction::FilterKind(_) => ListItem::new(format!("  {}", entry.label)),
        PaletteAction::ClearKindFilter
        | PaletteAction::OpenExcludePicker
        | PaletteAction::OpenHealthPicker
        | PaletteAction::SwitchContext
        | PaletteAction::ChangeScope
        | PaletteAction::ShowSkipped
        | PaletteAction::ToggleUpgradable
        | PaletteAction::OpenSkinPicker
        | PaletteAction::OpenUpgradeView
        | PaletteAction::OpenComposition
        | PaletteAction::OpenXrd
        | PaletteAction::ReloadConfig
        | PaletteAction::Quit => ListItem::new(Line::from(vec![
            Span::raw("  "),
            Span::styled(
                format!(":{}", entry.label),
                Style::default().fg(theme.palette.peach()),
            ),
            Span::styled("  cmd", theme.subtle()),
        ])),
    }
}

pub(super) fn palette_area(area: Rect, entry_count: usize) -> Rect {
    let minimum_width = u16::try_from(PALETTE_TITLE.width())
        .unwrap_or(u16::MAX)
        .saturating_add(2);
    let width = 48.max(minimum_width).min(area.width.saturating_sub(2));
    let item_count = entry_count.clamp(1, 12);
    let height = u16::try_from(item_count)
        .unwrap_or(u16::MAX)
        .saturating_add(2)
        .min(area.height.saturating_sub(3));
    Rect::new(
        area.x.saturating_add(1),
        area.y
            .saturating_add(area.height.saturating_sub(height).saturating_sub(3)),
        width,
        height,
    )
}

pub(super) fn exclude_picker_area(area: Rect, kind_count: usize) -> Rect {
    centered(
        area,
        80,
        u16::try_from(kind_count)
            .unwrap_or(u16::MAX)
            .saturating_add(3)
            .clamp(8, 24),
    )
}

pub(super) fn context_picker_area(area: Rect, entry_count: usize) -> Rect {
    centered(
        area,
        72,
        u16::try_from(entry_count)
            .unwrap_or(u16::MAX)
            .saturating_add(4)
            .clamp(8, 20),
    )
}

/// Context rows that fit: the box less its borders, the filter line, and the hint line.
pub(super) fn context_picker_viewport(area: Rect, entry_count: usize) -> usize {
    usize::from(
        context_picker_area(area, entry_count)
            .height
            .saturating_sub(4),
    )
    .max(1)
}

pub(super) fn scope_picker_area(area: Rect, row_count: usize) -> Rect {
    centered(
        area,
        76,
        u16::try_from(row_count)
            .unwrap_or(u16::MAX)
            .saturating_add(5)
            .clamp(9, 22),
    )
}

/// Rows that fit: the box less its borders, the filter line, the preview, and the hint line.
pub(super) fn scope_picker_viewport(area: Rect, row_count: usize) -> usize {
    usize::from(scope_picker_area(area, row_count).height.saturating_sub(5)).max(1)
}

pub(super) fn render_status(frame: &mut ratatui::Frame<'_>, area: Rect, app: &App) {
    if app.resource_missing && !app.loading && app.status.is_empty() {
        frame.render_widget(Paragraph::new(""), area);
        return;
    }
    let indicator = sync_indicator(app);
    let indicator_width = indicator
        .as_ref()
        .map_or(0, |(glyph, label, _)| glyph.width() + 1 + label.width() + 1);
    let regions = Layout::horizontal([
        Constraint::Min(0),
        Constraint::Length(u16::try_from(indicator_width).unwrap_or(u16::MAX)),
    ])
    .split(area);
    let selected = app
        .selected_node()
        .map(|node| match node.role {
            NodeRole::Header => node.resource_kind.to_string(),
            NodeRole::Resource => node.identity.to_string(),
        })
        .unwrap_or_default();
    let message = if selected.is_empty() {
        format!(" {}", text::sanitize(&app.status))
    } else {
        format!(" {} | {}", selected, text::sanitize(&app.status))
    };
    let style = app.theme.subtle();
    frame.render_widget(Paragraph::new(message).style(style), regions[0]);
    if let Some((glyph, label, style)) = indicator
        && regions[1].width > 0
    {
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(glyph, style),
                Span::raw(" "),
                Span::styled(label, style),
                Span::raw(" "),
            ]))
            .alignment(Alignment::Right),
            regions[1],
        );
    }
}

const SPINNER_FRAMES: [&str; 8] = ["⣾", "⣽", "⣻", "⢿", "⡿", "⣟", "⣯", "⣷"];
const ASCII_SPINNER_FRAMES: [&str; 4] = ["|", "/", "-", "\\"];

/// Glyph, label, and style for the bottom-right sync indicator. A running
/// trace swaps the dot for a spinner frame; the label always describes whether
/// the data on screen can be trusted.
pub(super) fn sync_indicator(app: &App) -> Option<(&'static str, &'static str, Style)> {
    if app.resource_missing {
        return None;
    }
    let ascii = app.config.ui.ascii;
    let glyph = if app.loading {
        if ascii {
            ASCII_SPINNER_FRAMES[app.spinner_frame % ASCII_SPINNER_FRAMES.len()]
        } else {
            SPINNER_FRAMES[app.spinner_frame % SPINNER_FRAMES.len()]
        }
    } else if ascii {
        "*"
    } else {
        "●"
    };
    let theme = &app.theme;
    let (label, style) = if app.trace_failed {
        ("stale", theme.health(Health::Unhealthy))
    } else if app.snapshot.is_none() {
        ("syncing", theme.warning())
    } else if app.paused {
        ("paused", theme.subtle())
    } else if app.cli.no_watch {
        ("static", theme.subtle())
    } else {
        ("live", theme.health(Health::Healthy))
    };
    Some((glyph, label, style))
}

const HELP_DESCRIPTION_COLUMN: usize = 20;

/// Wraps a help description to `width` columns, breaking on whitespace.
fn wrap_help_description(description: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut rows = Vec::new();
    let mut current = String::new();
    for word in description.split_whitespace() {
        let mut word = word;
        loop {
            let used = current.chars().count();
            let len = word.chars().count();
            let needed = if used == 0 { len } else { used + 1 + len };
            if needed <= width {
                if used > 0 {
                    current.push(' ');
                }
                current.push_str(word);
                break;
            }
            if used > 0 {
                rows.push(std::mem::take(&mut current));
                continue;
            }
            let split = word
                .char_indices()
                .nth(width)
                .map_or(word.len(), |(index, _)| index);
            rows.push(word[..split].to_string());
            word = &word[split..];
        }
    }
    if !current.is_empty() || rows.is_empty() {
        rows.push(current);
    }
    rows
}

/// Splits help lines into rows (binding, text) that fit `inner_width`.
pub(super) fn help_rows(
    screen: HelpScreen,
    inner_width: u16,
) -> Vec<(Option<&'static str>, String, bool)> {
    let wrap_width = (inner_width as usize).saturating_sub(HELP_DESCRIPTION_COLUMN);
    let mut rows = Vec::new();
    for line in super::help::help_lines(screen) {
        if line.is_empty() || !line.starts_with(' ') {
            rows.push((None, line.to_string(), !line.is_empty()));
            continue;
        }
        let (binding, description) = line.split_at(HELP_DESCRIPTION_COLUMN.min(line.len()));
        let binding = binding.trim_end().trim_start();
        for (index, text) in wrap_help_description(description, wrap_width)
            .into_iter()
            .enumerate()
        {
            rows.push((Some(if index == 0 { binding } else { "" }), text, false));
        }
    }
    rows
}

pub(super) fn help_row_count(area: Rect, screen: HelpScreen) -> u16 {
    help_rows(screen, area.width.saturating_sub(2)).len() as u16
}

/// One blank row above the content and one above the footer, dropped on tiny terminals.
fn help_padding(inner_height: u16) -> u16 {
    u16::from(inner_height >= 4)
}

pub(super) fn help_body_height(area: Rect) -> u16 {
    let inner_height = area.height.saturating_sub(2);
    inner_height.saturating_sub(1 + 2 * help_padding(inner_height))
}

pub(super) fn help_max_scroll(area: Rect, screen: HelpScreen) -> u16 {
    help_row_count(area, screen).saturating_sub(help_body_height(area))
}

/// The right border column beside `body`, rows of the body only, inside the
/// bordered `block`.
fn border_track(block: Rect, body: Rect) -> Rect {
    Rect::new(
        block.x + block.width.saturating_sub(1),
        body.y,
        1,
        body.height,
    )
}

/// Draws a thumb over `track`, leaving the normal border glyph as the track.
/// No-op unless the content overflows.
fn render_vertical_scrollbar(
    frame: &mut ratatui::Frame<'_>,
    track: Rect,
    max_scroll: usize,
    position: usize,
    theme: &Theme,
    ascii: bool,
) {
    if max_scroll == 0 || track.is_empty() {
        return;
    }
    let mut state = ScrollbarState::new(max_scroll + 1)
        .position(position.min(max_scroll))
        .viewport_content_length(usize::from(track.height));
    frame.render_stateful_widget(
        subtle_scrollbar(
            ScrollbarOrientation::VerticalRight,
            theme,
            None,
            if ascii { "#" } else { "┃" },
        )
        .begin_symbol(None)
        .end_symbol(None),
        track,
        &mut state,
    );
}

pub(super) fn render_help(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    scroll: u16,
    screen: HelpScreen,
    theme: &Theme,
    ascii: bool,
) {
    clear_overlay(frame, area, theme);
    let max_scroll = help_max_scroll(area, screen);
    let scroll = scroll.min(max_scroll);
    let scrollable = max_scroll > 0;
    let block = bordered_block(" Help ".to_string(), theme);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let padding = help_padding(inner.height);
    let regions = Layout::vertical([
        Constraint::Length(padding),
        Constraint::Min(0),
        Constraint::Length(padding),
        Constraint::Length(1),
    ])
    .split(inner);
    let lines = help_rows(screen, inner.width)
        .into_iter()
        .map(|(binding, text, header)| match binding {
            None if text.is_empty() => Line::default(),
            None => {
                debug_assert!(header);
                Line::from(Span::styled(format!("  {text}"), theme.title()))
            }
            Some(binding) => Line::from(vec![
                Span::raw("  "),
                Span::styled(binding, theme.warning()),
                Span::raw(
                    " ".repeat(HELP_DESCRIPTION_COLUMN.saturating_sub(2 + binding.chars().count())),
                ),
                Span::styled(text, theme.subtle()),
            ]),
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(lines).scroll((scroll, 0)), regions[1]);
    render_vertical_scrollbar(
        frame,
        border_track(area, regions[1]),
        usize::from(max_scroll),
        usize::from(scroll),
        theme,
        ascii,
    );
    let hint = if scrollable {
        "j/k:scroll  PgUp/PgDn:page  g/G:top/bottom  Esc/q/?:close"
    } else {
        "Esc/q/?:close"
    };
    frame.render_widget(
        Paragraph::new(hint_line(&format!(" {hint}"), theme)).style(theme.subtle()),
        regions[3],
    );
}

enum TextViewTitle<'a> {
    Plain {
        title: &'a str,
        kind: ContentKind,
    },
    Tabs {
        identity: Option<&'a str>,
        active: InspectorTab,
        header: Option<&'a InspectorHeader>,
    },
}

impl TextViewTitle<'_> {
    fn compose<'s>(self, suffix: Vec<Span<'s>>, width: usize, theme: &Theme) -> Line<'s> {
        match self {
            Self::Plain { title, .. } => {
                let mut spans = vec![Span::raw(format!(" {}", text::sanitize(title)))];
                spans.extend(suffix);
                Line::from(spans)
            }
            Self::Tabs {
                identity: None,
                active,
                ..
            } => {
                let mut spans = tab_strip(active, theme);
                let hint = Span::styled("  Tab:switch", theme.subtle());
                let strip_width: usize = spans.iter().map(Span::width).sum();
                let suffix_width: usize = suffix.iter().map(Span::width).sum();
                if strip_width + hint.width() + suffix_width <= width {
                    spans.push(hint);
                }
                spans.extend(suffix);
                Line::from(spans)
            }
            Self::Tabs {
                identity: Some(identity),
                active,
                ..
            } => {
                let separator = " — ";
                let identity = text::sanitize(identity);
                let tail_with = |hint: bool| {
                    let mut spans = tab_strip(active, theme);
                    if hint {
                        spans.push(Span::styled("  Tab:switch", theme.subtle()));
                    }
                    spans.extend(suffix.iter().cloned());
                    spans
                };
                let tail_width =
                    |tail: &[Span<'_>]| -> usize { tail.iter().map(Span::width).sum() };
                let fixed = 1 + separator.width();
                let mut tail = tail_with(true);
                if fixed + identity.width() + tail_width(&tail) > width {
                    tail = tail_with(false);
                }
                let available = width.saturating_sub(fixed + tail_width(&tail)).max(1);
                let identity = truncate_middle(&identity, available);
                let mut spans = vec![Span::raw(format!(" {identity}{separator}"))];
                spans.extend(tail);
                Line::from(spans)
            }
        }
    }
}

pub(super) fn tab_strip(active: InspectorTab, theme: &Theme) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    for (index, tab) in InspectorTab::ALL.into_iter().enumerate() {
        if index > 0 {
            spans.push(Span::styled("│", theme.inactive_tab()));
        }
        let style = if tab == active {
            theme.active_tab()
        } else {
            theme.inactive_tab()
        };
        spans.push(Span::styled(format!(" {} ", tab.label()), style));
    }
    spans
}

#[derive(Clone, Copy)]
struct TextViewStyle<'a> {
    theme: &'a Theme,
    ascii: bool,
}

fn render_text_view(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    title: TextViewTitle<'_>,
    content: &content::TextContent,
    state: &TextModalState,
    selection: &Option<TextSelection>,
    style: TextViewStyle<'_>,
) {
    let TextViewStyle { theme, ascii } = style;
    let (kind, summary) = match &title {
        TextViewTitle::Plain { kind, .. } => (*kind, None),
        TextViewTitle::Tabs { header, .. } => (ContentKind::Inspector, *header),
    };
    let layout = ContentLayout::new(area, kind, summary.map_or(0, |summary| summary.rows.len()));
    let mut suffix = Vec::new();
    let query = state.highlight_query();
    if !query.is_empty() {
        suffix.push(Span::raw(" · "));
        suffix.push(Span::styled(
            format!("/{}", text::sanitize(query)),
            theme
                .fg(theme.palette.teal())
                .remove_modifier(Modifier::BOLD),
        ));
        if let Some((current, total)) = modal_match_position(
            content,
            query,
            state.vertical_scroll,
            layout.body.width,
            state.wrapped,
        ) {
            suffix.push(Span::styled(
                format!(" [{current}/{total}]"),
                theme.counter(),
            ));
        }
    }
    suffix.push(Span::raw(" "));
    let content_title = match (layout.summary, title) {
        (
            Some(panel_area),
            TextViewTitle::Tabs {
                active,
                header: Some(summary),
                ..
            },
        ) => {
            let strip = TextViewTitle::Tabs {
                identity: None,
                active,
                header: None,
            };
            let panel = bordered_block(
                strip.compose(
                    vec![Span::raw(" ")],
                    usize::from(panel_area.width.saturating_sub(2)),
                    theme,
                ),
                theme,
            );
            let rows_area = panel.inner(panel_area);
            frame.render_widget(panel, panel_area);
            frame.render_widget(
                Paragraph::new(header_lines(
                    &summary.rows,
                    usize::from(rows_area.width),
                    theme,
                )),
                rows_area,
            );
            TextViewTitle::Plain {
                title: &summary.content_title,
                kind,
            }
        }
        (_, title) => title,
    };
    let title = content_title.compose(
        suffix,
        usize::from(layout.block.width.saturating_sub(2)),
        theme,
    );
    let block = if kind.is_error() {
        destructive_block(title, theme)
    } else {
        bordered_block(title, theme)
    };
    frame.render_widget(block, layout.block);
    content.render(
        frame,
        layout.body,
        kind,
        state.highlight_query(),
        state.viewport(),
        theme,
    );
    if let Some(text_selection) = selection {
        content.render_selection(frame, layout.body, *text_selection, state.viewport(), theme);
    }
    let (max_scroll, _) =
        content.scroll_bounds(layout.body.width, layout.body.height, state.wrapped);
    render_vertical_scrollbar(
        frame,
        border_track(layout.block, layout.body),
        usize::from(max_scroll),
        usize::from(state.vertical_scroll),
        theme,
        ascii,
    );
    let footer = state.search_input.as_ref().map_or_else(
        || {
            hint_line(
                &content_modal_footer(kind, state.wrapped, usize::from(layout.footer.width)),
                theme,
            )
        },
        |input| prompt_line(theme, "search /", theme.palette.teal(), input),
    );
    frame.render_widget(Paragraph::new(footer).style(theme.subtle()), layout.footer);
}

pub(super) fn render_modal(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    modal: &Modal,
    theme: &Theme,
    ascii: bool,
) {
    if modal
        .content_kind()
        .is_some_and(ContentKind::is_full_screen)
    {
        // Full-screen views follow `skin.background` (transparent terminals
        // keep their own background by default), unlike popups, which are
        // always painted so they stand apart from the tree.
        frame.render_widget(Clear, area);
        frame.render_widget(Block::default().style(theme.canvas()), area);
    } else {
        clear_overlay(frame, area, theme);
    }
    match modal {
        Modal::Text {
            title,
            content,
            kind,
            state,
            selection,
        } => render_text_view(
            frame,
            area,
            TextViewTitle::Plain { title, kind: *kind },
            content,
            state,
            selection,
            TextViewStyle { theme, ascii },
        ),
        Modal::Inspector {
            target,
            tab,
            load,
            content,
            state,
            selection,
        } => {
            let identity = target.identity.to_string();
            let header = inspector_header(load, *tab, &identity);
            render_text_view(
                frame,
                area,
                TextViewTitle::Tabs {
                    identity: Some(&identity),
                    active: *tab,
                    header: Some(&header),
                },
                content,
                state,
                selection,
                TextViewStyle { theme, ascii },
            );
        }
        Modal::Delete {
            targets,
            propagation,
        } => {
            let title = if targets.len() > 1 {
                format!(" Delete {} resources ", targets.len())
            } else {
                " Delete resource ".into()
            };
            let block = destructive_block(title, theme);
            let inner = block.inner(area);
            frame.render_widget(block, area);
            let regions =
                Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
            let content_width = usize::from(regions[0].width);
            let identity_style = theme.title();
            let selected_style = theme.selected_option();
            let subtle_style = theme.subtle();
            let mut heading = vec![Line::from("")];
            if let [target] = targets.as_slice() {
                let (resource, metadata) = target_summary(target, content_width);
                heading.push(Line::styled(resource, identity_style));
                heading.push(Line::styled(metadata, subtle_style));
            } else {
                // Fixed lines below the list: blank, heading, options, blank, explanation, blank.
                let capacity = usize::from(regions[0].height).saturating_sub(7).max(1);
                let shown = if targets.len() > capacity {
                    capacity - 1
                } else {
                    targets.len()
                };
                for target in &targets[..shown] {
                    let (resource, _) = target_summary(target, content_width);
                    heading.push(Line::styled(resource, identity_style));
                }
                if shown < targets.len() {
                    heading.push(Line::styled(
                        format!("… and {} more", targets.len() - shown),
                        subtle_style,
                    ));
                }
            }
            let policy = |candidate, name| {
                let selected = candidate == *propagation;
                Span::styled(
                    format!("{} {name}", if selected { '●' } else { '○' }),
                    if selected {
                        selected_style
                    } else {
                        subtle_style
                    },
                )
            };
            frame.render_widget(
                Paragraph::new({
                    heading.extend([
                        Line::from(""),
                        Line::styled("Propagation", Style::default().bold()),
                        Line::from(vec![
                            policy(DeletePropagation::Foreground, "Foreground"),
                            Span::raw("    "),
                            policy(DeletePropagation::Background, "Background"),
                            Span::raw("    "),
                            policy(DeletePropagation::Orphan, "Orphan"),
                        ]),
                        Line::from(""),
                        Line::styled(propagation.explanation(), subtle_style),
                        Line::from(""),
                    ]);
                    heading
                }),
                regions[0],
            );
            let delete_style = danger_action_style(theme);
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(" c", selected_style),
                    Span::styled(":Change propagation   ", subtle_style),
                    Span::styled("Enter:Delete", delete_style),
                    Span::styled("   Esc:Cancel ", subtle_style),
                ])),
                regions[1],
            );
        }
        Modal::UpgradeReview { plans, skipped } => {
            let title = if plans.len() > 1 {
                format!(" Apply {} revision updates ", plans.len())
            } else {
                " Apply revision update ".into()
            };
            let block = destructive_block(title, theme);
            let inner = block.inner(area);
            frame.render_widget(block, area);
            let regions = review_regions(inner, 4);
            let width = usize::from(regions[0].width);
            // Each plan takes two lines: the (middle-truncated) name, then the revisions
            // and Composition, so the revision change is never cut off.
            let capacity = usize::from(regions[0].height).saturating_sub(1).max(2);
            let shown = if plans.len() * 2 > capacity {
                ((capacity - 1) / 2).max(1)
            } else {
                plans.len()
            };
            let mut lines = vec![Line::from("")];
            for plan in &plans[..shown] {
                let identity = &plan.target.identity;
                let name = format!(
                    "{}/{}",
                    text::sanitize(&identity.kind),
                    text::sanitize(&identity.name)
                );
                let revisions = format!("  {} -> {}  ", plan.from_number, plan.to_number);
                let composition_width = width.saturating_sub(revisions.width());
                lines.push(Line::styled(truncate_middle(&name, width), theme.title()));
                lines.push(Line::from(vec![
                    Span::styled(revisions, theme.fg(theme.palette.peach())),
                    Span::styled(
                        truncate_middle(&text::sanitize(&plan.composition), composition_width),
                        theme.subtle(),
                    ),
                ]));
            }
            if shown < plans.len() {
                lines.push(Line::styled(
                    format!("… and {} more", plans.len() - shown),
                    theme.subtle(),
                ));
            }
            frame.render_widget(Paragraph::new(lines), regions[0]);
            let mut summary = Vec::new();
            if *skipped > 0 {
                summary.push(Line::styled(
                    format!(
                        "{} selected {} no available upgrade and {} skipped.",
                        skipped,
                        if *skipped == 1 { "has" } else { "have" },
                        if *skipped == 1 { "is" } else { "are" }
                    ),
                    theme.warning(),
                ));
            }
            summary.extend([
                Line::styled(
                    "Only compositionRevisionRef changes, to the highest revision of each Composition.",
                    theme.subtle(),
                ),
                Line::styled(
                    "Update policies and pause annotations are untouched.",
                    theme.subtle(),
                ),
                Line::styled(
                    "Composed resources may be created, updated, or deleted.",
                    theme.subtle(),
                ),
            ]);
            frame.render_widget(Paragraph::new(summary), regions[1]);
            let apply_style = danger_action_style(theme);
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(" Enter:Apply", apply_style),
                    Span::styled("   Esc:Cancel ", theme.subtle()),
                ])),
                regions[2],
            );
        }
        Modal::HiddenMarks { bulk, hidden } => {
            let (verb, total) = match bulk {
                BulkChange::Pause(..) => (" Pause / Unpause ", bulk.total()),
                BulkChange::Reconcile(_) => (" Reconcile ", bulk.total()),
            };
            let block = bordered_block(verb, theme);
            let inner = block.inner(area);
            frame.render_widget(block, area);
            let regions =
                Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
            frame.render_widget(
                Paragraph::new(vec![
                    Line::from(""),
                    Line::styled(
                        format!(
                            "{hidden} of {total} marked {} {} hidden. Apply to all {total}?",
                            crate::text::plural(total, "resource"),
                            if *hidden == 1 { "is" } else { "are" },
                        ),
                        theme.title(),
                    ),
                ]),
                regions[0],
            );
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(" Enter:apply", theme.selected_option()),
                    Span::styled("  Esc:cancel ", theme.subtle()),
                ])),
                regions[1],
            );
        }
        Modal::PauseChoice {
            targets,
            paused,
            pause,
        } => {
            let block = bordered_block(" Pause / Unpause ", theme);
            let inner = block.inner(area);
            frame.render_widget(block, area);
            let regions =
                Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
            let selected_style = theme.selected_option();
            let subtle_style = theme.subtle();
            let option = |active: bool, text: String| {
                Line::styled(
                    format!("{} {text}", if active { "›" } else { " " }),
                    if active { selected_style } else { subtle_style },
                )
            };
            let total = targets.len();
            frame.render_widget(
                Paragraph::new(vec![
                    Line::from(""),
                    Line::styled(
                        format!(
                            "{total} resources: {paused} paused, {} not paused",
                            total - paused
                        ),
                        theme.title(),
                    ),
                    Line::from(""),
                    option(*pause, format!("Pause all  (changes {})", total - paused)),
                    option(!*pause, format!("Unpause all  (changes {paused})")),
                ]),
                regions[0],
            );
            frame.render_widget(
                Paragraph::new(Line::styled(
                    " Up/Down:Choose   Enter:Apply   Esc:Cancel ",
                    subtle_style,
                )),
                regions[1],
            );
        }
        Modal::Finalizers {
            targets,
            names,
            selected,
            cursor,
        } => {
            let title = if targets.len() > 1 {
                format!(" Remove finalizers · {} resources ", targets.len())
            } else {
                " Remove finalizers ".into()
            };
            let block = destructive_block(title, theme);
            let inner = block.inner(area);
            frame.render_widget(block, area);
            let regions =
                Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
            let identity_style = theme.title();
            let selected_style = theme.selected_option();
            let subtle_style = theme.subtle();
            let mut lines = vec![Line::from("")];
            if let [entry] = targets.as_slice() {
                let (resource, metadata) =
                    target_summary(&entry.target, usize::from(regions[0].width));
                lines.push(Line::styled(resource, identity_style));
                lines.push(Line::styled(metadata, subtle_style));
            } else {
                let without = targets
                    .iter()
                    .filter(|entry| entry.finalizers.is_empty())
                    .count();
                lines.push(Line::styled(
                    format!("{} resources", targets.len()),
                    identity_style,
                ));
                lines.push(Line::styled(
                    if without > 0 {
                        format!("{without} without finalizers will be skipped")
                    } else {
                        String::new()
                    },
                    subtle_style,
                ));
            }
            lines.push(Line::from(""));
            lines.push(Line::styled("Finalizers", Style::default().bold()));
            lines.extend(names.iter().enumerate().map(|(index, (name, count))| {
                let cursor_selected = index == *cursor;
                let checked = selected.contains(&index);
                let style = if cursor_selected {
                    selected_style
                } else if checked {
                    Style::default()
                } else {
                    subtle_style
                };
                let mut spans = vec![
                    Span::styled(if cursor_selected { "› " } else { "  " }, style),
                    Span::styled(if checked { "● " } else { "○ " }, style),
                    Span::styled(text::sanitize(name), style),
                ];
                if targets.len() > 1 {
                    spans.push(Span::styled(
                        format!("  ({})", crate::text::counted(*count, "resource")),
                        subtle_style,
                    ));
                }
                Line::from(spans)
            }));
            lines.push(Line::from(""));
            lines.push(Line::styled(
                "Select the finalizers to remove; you will review every change before it is applied.",
                subtle_style,
            ));
            frame.render_widget(Paragraph::new(lines), regions[0]);
            let review_style = if selected.is_empty() {
                subtle_style
            } else {
                selected_style
            };
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(" j/k", selected_style),
                    Span::styled(":Select   ", subtle_style),
                    Span::styled("Space", selected_style),
                    Span::styled(":Toggle   ", subtle_style),
                    Span::styled("Enter:Review", review_style),
                    Span::styled("   Esc:Cancel ", subtle_style),
                ])),
                regions[1],
            );
        }
        Modal::FinalizerReview {
            targets,
            names,
            selected,
            scroll,
            ..
        } => {
            let block = destructive_block(" Review finalizer removal ", theme);
            let inner = block.inner(area);
            frame.render_widget(block, area);
            let regions = review_regions(inner, 2);
            let chosen = chosen_finalizers(names, selected);
            let rows = finalizer_review_lines(targets, &chosen);
            let max_scroll = rows.len().saturating_sub(usize::from(regions[0].height));
            let start = usize::from(*scroll).min(max_scroll);
            let lines: Vec<Line> = rows
                .into_iter()
                .skip(start)
                .take(usize::from(regions[0].height))
                .map(|(kind, text)| match kind {
                    ReviewLine::Resource => Line::styled(text, theme.title()),
                    ReviewLine::Remove => Line::styled(text, theme.danger()),
                    ReviewLine::Keep | ReviewLine::Skip => Line::styled(text, theme.subtle()),
                    ReviewLine::Blank => Line::from(""),
                })
                .collect();
            frame.render_widget(Paragraph::new(lines), regions[0]);
            render_vertical_scrollbar(
                frame,
                border_track(area, regions[0]),
                max_scroll,
                start,
                theme,
                ascii,
            );
            frame.render_widget(
                Paragraph::new(vec![
                    Line::styled(
                        "Removing finalizers bypasses cleanup and may orphan external resources.",
                        theme.subtle(),
                    ),
                    Line::styled(
                        "Any resource whose finalizers changed since this review will fail.",
                        theme.subtle(),
                    ),
                ]),
                regions[1],
            );
            let remove_style = danger_action_style(theme);
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(" j/k", theme.selected_option()),
                    Span::styled(":Scroll   ", theme.subtle()),
                    Span::styled("Enter:Remove", remove_style),
                    Span::styled("   Backspace:Edit selection   Esc:Cancel ", theme.subtle()),
                ])),
                regions[2],
            );
        }
        Modal::ContextMenu { pressed, items, .. } => {
            let block = bordered_block(" Resource ", theme);
            let inner = block.inner(area);
            frame.render_widget(block, area);
            frame.render_widget(
                Paragraph::new(
                    items
                        .iter()
                        .enumerate()
                        .map(|(index, (action, label))| {
                            if *action == ContextAction::Separator {
                                Line::styled(format!(" {label}"), theme.subtle())
                            } else {
                                Line::styled(
                                    format!(" {label}"),
                                    context_menu_item_style(theme, index, *pressed),
                                )
                            }
                        })
                        .collect::<Vec<_>>(),
                ),
                inner,
            );
        }
        Modal::SkinPicker { selected, .. } => {
            let mut state = ListState::default().with_selected(Some(*selected));
            let items = crate::theme::BUILTIN_NAMES
                .iter()
                .map(|name| ListItem::new(format!("  {name}")))
                .collect::<Vec<_>>();
            let list = List::new(items)
                .block(bordered_block(
                    " Skins (↑/↓:preview, Enter:save, Esc:cancel) ",
                    theme,
                ))
                .highlight_style(theme.selected_row());
            frame.render_stateful_widget(list, area, &mut state);
        }
        Modal::HealthPicker { selected } => {
            let mut state = ListState::default().with_selected(Some(*selected));
            let items = HEALTH_FILTERS
                .iter()
                .map(|filter| ListItem::new(format!("  {}", health_filter_label(*filter))))
                .collect::<Vec<_>>();
            let list = List::new(items)
                .block(bordered_block(
                    " Health filter (↑/↓:select, Enter:apply, Esc:cancel) ",
                    theme,
                ))
                .highlight_symbol("● ")
                .highlight_style(theme.selected_row());
            frame.render_stateful_widget(list, area, &mut state);
        }
        Modal::ScopePicker {
            groups,
            loaded,
            selection,
            filter,
            cursor,
            scroll,
        } => {
            let block = bordered_block(" Scope ", theme);
            let inner = block.inner(area);
            frame.render_widget(block, area);
            let regions = Layout::vertical([
                Constraint::Length(1),
                Constraint::Min(1),
                Constraint::Length(1),
                Constraint::Length(1),
            ])
            .split(inner);
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(" filter: ", theme.subtle()),
                    Span::raw(text::sanitize(filter).to_string()),
                    Span::styled(if ascii { "_" } else { "▏" }, theme.subtle()),
                ])),
                regions[0],
            );
            let rows = scope_picker::rows(groups, selection, filter);
            let viewport = usize::from(regions[1].height);
            let end = scroll.saturating_add(viewport).min(rows.len());
            let name_width = groups
                .iter()
                .map(|summary| summary.group.width())
                .max()
                .unwrap_or(0);
            let mut items = rows[(*scroll).min(end)..end]
                .iter()
                .map(|row| {
                    let checked = selection.checked(row, groups);
                    let boxed = Span::styled(
                        if checked { " [x] " } else { " [ ] " },
                        if checked {
                            theme.fg(theme.palette.green())
                        } else {
                            theme.subtle()
                        },
                    );
                    ListItem::new(match row {
                        ScopeRow::All => {
                            Line::from(vec![boxed, Span::raw("All groups (no limit)")])
                        }
                        ScopeRow::Manual(text_value) => Line::from(vec![
                            boxed,
                            Span::raw(format!(
                                "+ use \"{}\" (and subgroups)",
                                text::sanitize(text_value)
                            )),
                        ]),
                        ScopeRow::Entry(entry) => Line::from(vec![
                            boxed,
                            Span::raw(format!("{} (and subgroups)", text::sanitize(entry))),
                        ]),
                        ScopeRow::Group(index) => {
                            let summary = &groups[*index];
                            Line::from(vec![
                                boxed,
                                Span::raw(pad_or_truncate(
                                    &text::sanitize(&summary.group),
                                    name_width,
                                )),
                                Span::styled(
                                    format!("  {}", scope_picker::group_counts(summary)),
                                    theme.subtle(),
                                ),
                            ])
                        }
                    })
                })
                .collect::<Vec<_>>();
            if !loaded && *scroll == 0 {
                items.insert(
                    1.min(items.len()),
                    ListItem::new(Line::styled("     Loading API groups...", theme.subtle())),
                );
            }
            let mut state = ListState::default();
            if !rows.is_empty() {
                let offset = usize::from(!loaded && *scroll == 0 && *cursor >= 1);
                state.select(Some(cursor.saturating_sub(*scroll) + offset));
            }
            frame.render_stateful_widget(
                List::new(items).highlight_style(theme.selected_row()),
                regions[1],
                &mut state,
            );
            let (count, types) = selection.preview(groups);
            frame.render_widget(
                Paragraph::new(format!(
                    " {} selected · {}",
                    crate::text::counted(count, "group"),
                    crate::text::counted(types, "XR type")
                ))
                .style(theme.subtle()),
                regions[2],
            );
            frame.render_widget(
                Paragraph::new(hint_line(
                    " type:filter  Space:toggle  Enter:apply  Esc:cancel",
                    theme,
                ))
                .style(theme.subtle()),
                regions[3],
            );
        }
        Modal::ContextPicker {
            entries,
            current,
            filter,
            cursor,
            scroll,
        } => {
            let block = bordered_block(" Switch context ", theme);
            let inner = block.inner(area);
            frame.render_widget(block, area);
            let regions = Layout::vertical([
                Constraint::Length(1),
                Constraint::Min(1),
                Constraint::Length(1),
            ])
            .split(inner);
            frame.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(" filter: ", theme.subtle()),
                    Span::raw(text::sanitize(filter).to_string()),
                    Span::styled(if ascii { "_" } else { "▏" }, theme.subtle()),
                ])),
                regions[0],
            );
            let rows = contexts::matching(entries, filter);
            let viewport = usize::from(regions[1].height);
            let end = scroll.saturating_add(viewport).min(rows.len());
            let name_width = entries
                .iter()
                .map(|entry| entry.name.width())
                .max()
                .unwrap_or(0);
            let mark = if ascii { "*" } else { "●" };
            let items = rows[(*scroll).min(end)..end]
                .iter()
                .map(|index| {
                    let entry = &entries[*index];
                    let active = current.as_deref() == Some(entry.name.as_str());
                    ListItem::new(Line::from(vec![
                        Span::styled(
                            if active {
                                format!(" {mark} ")
                            } else {
                                "   ".to_owned()
                            },
                            theme.fg(theme.palette.green()),
                        ),
                        Span::raw(pad_or_truncate(&text::sanitize(&entry.name), name_width)),
                        Span::styled(
                            format!("  {}", text::sanitize(&entry.cluster)),
                            theme.subtle(),
                        ),
                    ]))
                })
                .collect::<Vec<_>>();
            let mut state = ListState::default();
            if !rows.is_empty() {
                state.select(Some(cursor.saturating_sub(*scroll)));
            }
            frame.render_stateful_widget(
                List::new(items).highlight_style(theme.selected_row()),
                regions[1],
                &mut state,
            );
            if rows.is_empty() {
                frame.render_widget(
                    Paragraph::new(" No matching contexts").style(theme.subtle()),
                    regions[1],
                );
            }
            frame.render_widget(
                Paragraph::new(hint_line(
                    " type:filter  ↑/↓:select  Enter:switch  Esc:cancel",
                    theme,
                ))
                .style(theme.subtle()),
                regions[2],
            );
        }
        Modal::ExcludePicker {
            kinds,
            excluded,
            cursor,
            scroll,
        } => {
            let block = bordered_block(" Exclude resource kinds ", theme);
            let inner = block.inner(area);
            frame.render_widget(block, area);
            let regions =
                Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
            let visible_count = usize::from(regions[0].height);
            let max_scroll = kinds.len().saturating_sub(visible_count);
            let end = scroll.saturating_add(visible_count).min(kinds.len());
            let items = kinds[*scroll..end]
                .iter()
                .map(|kind| {
                    let hidden = excluded.contains(kind);
                    ListItem::new(Line::from(vec![
                        Span::styled(
                            if hidden { " [x] " } else { " [ ] " },
                            if hidden {
                                theme.danger()
                            } else {
                                theme.subtle()
                            },
                        ),
                        Span::raw(kind.to_string()),
                    ]))
                })
                .collect::<Vec<_>>();
            let mut state = ListState::default();
            if !kinds.is_empty() {
                state.select(Some(cursor.saturating_sub(*scroll)));
            }
            frame.render_stateful_widget(
                List::new(items).highlight_style(theme.selected_row()),
                regions[0],
                &mut state,
            );
            render_vertical_scrollbar(
                frame,
                border_track(area, regions[0]),
                max_scroll,
                *scroll,
                theme,
                ascii,
            );
            frame.render_widget(
                Paragraph::new(hint_line(
                    " Space:toggle  a:show all  x:hide all  o:show only  Enter:apply  Esc:cancel",
                    theme,
                ))
                .style(theme.subtle()),
                regions[1],
            );
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ContextAction {
    Yaml,
    Status,
    Events,
    Describe,
    Composition,
    Xrd,
    Edit,
    Pause,
    Reconcile,
    Separator,
    MarkUpgrade,
    UnmarkUpgrade,
    ReviewUpgrade,
}

const MENU_SEPARATOR: &str = "────────────";

fn inspection_items() -> Vec<(ContextAction, &'static str)> {
    vec![
        (ContextAction::Yaml, "YAML"),
        (ContextAction::Status, "Status"),
        (ContextAction::Events, "Events"),
        (ContextAction::Describe, "Describe"),
    ]
}

/// Inspection first, then the actions that change the resource.
pub(super) fn context_menu_items(
    paused: bool,
    inspectable: bool,
) -> Vec<(ContextAction, &'static str)> {
    let mut items = inspection_items();
    if inspectable {
        items.extend([
            (ContextAction::Composition, "Composition"),
            (ContextAction::Xrd, "XRD"),
        ]);
    }
    items.extend([
        (ContextAction::Edit, "Edit"),
        (
            ContextAction::Pause,
            if paused { "Unpause" } else { "Pause" },
        ),
        (ContextAction::Reconcile, "Reconcile"),
    ]);
    items
}

/// The upgrade view offers inspection plus what applies to the clicked resource's
/// upgrade. Review needs an available upgrade and a writable session.
pub(super) fn upgrade_context_menu_items(
    available: bool,
    marked: bool,
    read_only: bool,
) -> Vec<(ContextAction, &'static str)> {
    let mut items = inspection_items();
    let mut upgrade = Vec::new();
    if marked {
        upgrade.push((ContextAction::UnmarkUpgrade, "Unmark upgrade"));
    } else if available {
        upgrade.push((ContextAction::MarkUpgrade, "Mark upgrade"));
    }
    if available && !read_only {
        upgrade.push((ContextAction::ReviewUpgrade, "Review upgrade"));
    }
    if !upgrade.is_empty() {
        items.push((ContextAction::Separator, MENU_SEPARATOR));
        items.extend(upgrade);
    }
    items
}

pub(super) fn context_menu_item_style(theme: &Theme, item: usize, pressed: Option<usize>) -> Style {
    if pressed == Some(item) {
        theme.selected_option()
    } else {
        theme.fg(theme.palette.text())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ReviewLine {
    Resource,
    Remove,
    Keep,
    Skip,
    Blank,
}

/// The exact per-resource effect of removing the chosen finalizers.
pub(super) fn finalizer_review_lines(
    targets: &[FinalizerTarget],
    chosen: &std::collections::HashSet<String>,
) -> Vec<(ReviewLine, String)> {
    let mut lines = Vec::new();
    for entry in targets {
        if !lines.is_empty() {
            lines.push((ReviewLine::Blank, String::new()));
        }
        lines.push((
            ReviewLine::Resource,
            text::sanitize(&format!(
                "{}/{}",
                entry.target.identity.kind, entry.target.identity.name
            )),
        ));
        let remove: Vec<_> = entry
            .finalizers
            .iter()
            .filter(|name| chosen.contains(*name))
            .collect();
        if remove.is_empty() {
            lines.push((ReviewLine::Skip, "  No matching finalizers; skipped".into()));
            continue;
        }
        lines.extend(remove.iter().map(|name| {
            (
                ReviewLine::Remove,
                format!("  Remove: {}", text::sanitize(name)),
            )
        }));
        lines.extend(
            entry
                .finalizers
                .iter()
                .filter(|name| !chosen.contains(*name))
                .map(|name| {
                    (
                        ReviewLine::Keep,
                        format!("  Keep:   {}", text::sanitize(name)),
                    )
                }),
        );
    }
    lines
}

pub(super) fn target_summary(target: &Target, width: usize) -> (String, String) {
    let resource = text::sanitize(&format!(
        "{}/{}",
        target.identity.kind, target.identity.name
    ));
    let resource = pad_or_truncate(&resource, width).trim_end().to_owned();
    let group = if target.identity.group.is_empty() {
        "core"
    } else {
        &target.identity.group
    };
    let namespace = target.identity.namespace.as_deref().unwrap_or("<cluster>");
    let metadata = pad_or_truncate(
        &text::sanitize(&format!("{group} · namespace/{namespace}")),
        width,
    )
    .trim_end()
    .to_owned();
    (resource, metadata)
}

pub(super) fn styled_content_line<'a>(
    line: &'a str,
    kind: ContentKind,
    query: &str,
    theme: &Theme,
) -> Line<'a> {
    let base = match kind {
        ContentKind::Events if line.trim_start().starts_with("Warning") => {
            theme.fg(theme.palette.red()).bold()
        }
        ContentKind::Describe if line.ends_with(':') => theme.syntax_heading(),
        ContentKind::Yaml => return yaml_line(line, query, theme),
        ContentKind::Inspector => return inspector_line(line, query, theme),
        ContentKind::Describe
        | ContentKind::Events
        | ContentKind::Error
        | ContentKind::SmallError => Style::default(),
    };
    highlighted_line(line, query, base, theme)
}

pub(super) fn yaml_line<'a>(line: &'a str, query: &str, theme: &Theme) -> Line<'a> {
    with_search_overlay(yaml_syntax_line(line, theme), line, query, theme)
}

pub(super) fn inspector_line<'a>(line: &'a str, query: &str, theme: &Theme) -> Line<'a> {
    with_search_overlay(inspector_syntax_line(line, theme), line, query, theme)
}

fn with_search_overlay<'a>(syntax: Line<'a>, line: &str, query: &str, theme: &Theme) -> Line<'a> {
    match case_insensitive_regex(query) {
        Some(expression) if expression.is_match(line) => {
            overlay_matches(syntax, &expression, theme)
        }
        _ => syntax,
    }
}

fn inspector_syntax_line<'a>(line: &'a str, theme: &Theme) -> Line<'a> {
    if let Some((key, value)) = line.split_once(':')
        && let Some(value_spans) = schema_type_spans(value, theme)
    {
        let mut spans = vec![
            Span::styled(key, theme.syntax_key()),
            Span::styled(":", Style::default().add_modifier(Modifier::DIM)),
        ];
        spans.extend(value_spans);
        return Line::from(spans);
    }
    yaml_syntax_line(line, theme)
}

pub(super) fn schema_type_spans<'a>(value: &'a str, theme: &Theme) -> Option<Vec<Span<'a>>> {
    let rest = value.strip_prefix(' ')?;
    let (ty, required) = match rest.strip_suffix(" *") {
        Some(ty) => (ty, true),
        None => (rest, false),
    };
    let color = match ty {
        "string" => theme.palette.green(),
        "integer" | "number" | "int-or-string" => theme.palette.mauve(),
        "boolean" => theme.palette.yellow(),
        "object" | "array" | "object (free-form)" => theme.palette.peach(),
        "any" => theme.palette.overlay1(),
        _ => return None,
    };
    let mut spans = vec![Span::raw(" "), Span::styled(ty, theme.fg(color))];
    if required {
        spans.push(Span::raw(" "));
        spans.push(Span::styled("*", theme.fg(theme.palette.red()).bold()));
    }
    Some(spans)
}

fn yaml_syntax_line<'a>(line: &'a str, theme: &Theme) -> Line<'a> {
    let trimmed = line.trim_start();
    if trimmed.starts_with('#') || trimmed == "---" {
        return Line::styled(line, Style::default().add_modifier(Modifier::DIM));
    }
    if let Some(colon) = line.find(':') {
        let (key, value) = line.split_at(colon);
        if value == ":" {
            return Line::styled(line, theme.syntax_heading());
        }
        return Line::from(vec![
            Span::styled(key, theme.syntax_key()),
            Span::styled(":", Style::default().add_modifier(Modifier::DIM)),
            Span::styled(&value[1..], yaml_value_style(value[1..].trim(), theme)),
        ]);
    }
    Line::styled(line, yaml_value_style(trimmed, theme))
}

/// Highlights regex matches on top of an already styled line, keeping each
/// piece's own syntax style for the text around the match. Matches may span
/// several spans, such as a key and its value.
fn overlay_matches<'a>(line: Line<'a>, expression: &regex::Regex, theme: &Theme) -> Line<'a> {
    let text: String = line
        .spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect();
    let matches: Vec<_> = expression
        .find_iter(&text)
        .filter(|matched| !matched.is_empty())
        .map(|matched| matched.range())
        .collect();
    if matches.is_empty() {
        return line;
    }
    let line_style = line.style;
    let mut spans = Vec::new();
    let mut offset = 0;
    for span in line.spans {
        let base = line_style.patch(span.style);
        let length = span.content.len();
        let (start, end) = (offset, offset + length);
        offset = end;
        let mut cuts = vec![start, end];
        for matched in &matches {
            for edge in [matched.start, matched.end] {
                if edge > start && edge < end {
                    cuts.push(edge);
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        for pair in cuts.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            let piece = match &span.content {
                std::borrow::Cow::Borrowed(content) => {
                    std::borrow::Cow::Borrowed(&content[from - start..to - start])
                }
                std::borrow::Cow::Owned(content) => {
                    std::borrow::Cow::Owned(content[from - start..to - start].to_owned())
                }
            };
            let matched = matches
                .iter()
                .any(|matched| from >= matched.start && to <= matched.end);
            let style = if matched { theme.search(base) } else { base };
            spans.push(Span::styled(piece, style));
        }
    }
    Line::from(spans)
}

pub(super) fn yaml_value_style(value: &str, theme: &Theme) -> Style {
    if matches!(value, "true" | "false" | "null" | "~") {
        theme.fg(theme.palette.yellow())
    } else if value.parse::<f64>().is_ok() {
        theme.fg(theme.palette.mauve())
    } else if value.starts_with(['\'', '"']) {
        theme.fg(theme.palette.green())
    } else {
        Style::default()
    }
}

pub(super) fn highlighted_line<'a>(
    line: &'a str,
    query: &str,
    base: Style,
    theme: &Theme,
) -> Line<'a> {
    if query.is_empty() {
        return Line::styled(line, base);
    }
    let Some(expression) = case_insensitive_regex(query) else {
        return Line::styled(line, base);
    };
    let mut spans = Vec::new();
    let mut start = 0;
    for matched in expression.find_iter(line) {
        let match_start = matched.start();
        let match_end = matched.end();
        if match_start > start {
            spans.push(Span::styled(&line[start..match_start], base));
        }
        let highlight = theme.search(base);
        spans.push(Span::styled(&line[match_start..match_end], highlight));
        start = match_end;
    }
    if start < line.len() {
        spans.push(Span::styled(&line[start..], base));
    }
    Line::from(spans)
}

/// `(current, total)` matching lines for the title; `current` is 0 until the
/// view is scrolled onto a match with `n`/`N`.
pub(super) fn modal_match_position(
    content: &content::TextContent,
    query: &str,
    scroll: u16,
    width: u16,
    wrapped: bool,
) -> Option<(usize, usize)> {
    let matches = content.match_rows(query, width, wrapped)?;
    let current = matches
        .iter()
        .position(|row| *row == usize::from(scroll))
        .map_or(0, |position| position + 1);
    Some((current, matches.len()))
}

/// `direction` is `(reverse, include_current_row)`.
pub(super) fn move_modal_match(
    content: &content::TextContent,
    query: &str,
    scroll: &mut u16,
    direction: (bool, bool),
    width: u16,
    wrapped: bool,
) {
    let (reverse, inclusive) = direction;
    let Some(matches) = content.match_rows(query, width, wrapped) else {
        return;
    };
    if matches.is_empty() {
        return;
    }
    let current = usize::from(*scroll);
    let next = if reverse {
        matches
            .iter()
            .rev()
            .copied()
            .find(|index| *index < current)
            .unwrap_or_else(|| *matches.last().expect("matches is not empty"))
    } else {
        matches
            .iter()
            .copied()
            .find(|index| {
                if inclusive {
                    *index >= current
                } else {
                    *index > current
                }
            })
            .unwrap_or(matches[0])
    };
    *scroll = next.try_into().unwrap_or(u16::MAX);
}

pub(super) fn case_insensitive_regex(query: &str) -> Option<regex::Regex> {
    (!query.is_empty())
        .then(|| {
            RegexBuilder::new(&regex::escape(query))
                .case_insensitive(true)
                .build()
                .ok()
        })
        .flatten()
}
/// Keeps the head and tail of a long name, which usually differ at either end.
pub(super) fn truncate_middle(value: &str, width: usize) -> String {
    if value.width() <= width {
        return value.to_owned();
    }
    if width <= 1 {
        return "…".repeat(width);
    }
    let head_width = (width - 1).div_ceil(2);
    let tail_width = width - 1 - head_width;
    let mut head = String::new();
    let mut used = 0;
    for grapheme in value.graphemes(true) {
        if used + grapheme.width() > head_width {
            break;
        }
        head.push_str(grapheme);
        used += grapheme.width();
    }
    let mut tail = Vec::new();
    let mut used = 0;
    for grapheme in value.graphemes(true).rev() {
        if used + grapheme.width() > tail_width {
            break;
        }
        tail.push(grapheme);
        used += grapheme.width();
    }
    tail.reverse();
    format!("{head}…{}", tail.concat())
}

fn clear_overlay(frame: &mut ratatui::Frame<'_>, area: Rect, theme: &Theme) {
    frame.render_widget(Clear, area);
    frame.render_widget(Block::default().style(theme.overlay()), area);
}

pub(super) fn bordered_block<'a>(title: impl Into<Line<'a>>, theme: &Theme) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.border())
        .title_style(theme.title())
        .title(title)
}

pub(super) fn destructive_block<'a>(title: impl Into<Line<'a>>, theme: &Theme) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(theme.danger())
        .title_style(theme.danger())
        .title(title)
}

pub(super) fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width.saturating_sub(2));
    let height = height.min(area.height.saturating_sub(2));
    Rect::new(
        area.x + area.width.saturating_sub(width) / 2,
        area.y + area.height.saturating_sub(height) / 2,
        width,
        height,
    )
}

#[cfg(test)]
pub(super) fn context_menu_area(area: Rect, column: u16, row: u16) -> Rect {
    context_menu_area_with(area, column, row, &context_menu_items(false, false))
}

pub(super) fn context_menu_area_with(
    area: Rect,
    column: u16,
    row: u16,
    items: &[(ContextAction, &str)],
) -> Rect {
    let widest = items
        .iter()
        .map(|(_, label)| label.width())
        .max()
        .unwrap_or(0);
    let width = u16::try_from(widest + 4)
        .unwrap_or(u16::MAX)
        .max(14)
        .min(area.width);
    let height = u16::try_from(items.len() + 2)
        .unwrap_or(u16::MAX)
        .min(area.height);
    let max_x = area.right().saturating_sub(width);
    let below = row.saturating_add(1);
    let y = if below.saturating_add(height) <= area.bottom() {
        below
    } else {
        row.saturating_sub(height).max(area.y)
    };
    Rect::new(
        column.saturating_add(1).clamp(area.x, max_x),
        y,
        width,
        height,
    )
}

pub(super) fn content_modal_area(area: Rect, kind: ContentKind) -> Rect {
    match kind {
        ContentKind::Describe
        | ContentKind::Yaml
        | ContentKind::Events
        | ContentKind::Inspector => area,
        ContentKind::Error => centered(
            area,
            area.width.saturating_mul(90) / 100,
            area.height.saturating_mul(80) / 100,
        ),
        ContentKind::SmallError => centered(area, 72, 12),
    }
}

pub(super) struct ContentLayout {
    pub(super) summary: Option<Rect>,
    pub(super) block: Rect,
    pub(super) body: Rect,
    pub(super) footer: Rect,
}

const SUMMARY_MAX_ROWS: u16 = 9;
const SUMMARY_MIN_HEIGHT: u16 = 3;
const MIN_CONTENT_HEIGHT: u16 = 7;
const SUMMARY_HEIGHT_DIVISOR: u16 = 3;

fn summary_height(rows: usize, available: u16) -> u16 {
    let wanted = u16::try_from(rows)
        .unwrap_or(u16::MAX)
        .min(SUMMARY_MAX_ROWS)
        .saturating_add(2);
    let height = wanted.min(available.div_ceil(SUMMARY_HEIGHT_DIVISOR));
    if rows == 0 || height < SUMMARY_MIN_HEIGHT || available - height < MIN_CONTENT_HEIGHT {
        0
    } else {
        height
    }
}

impl ContentLayout {
    pub(super) fn new(modal_area: Rect, kind: ContentKind, summary_rows: usize) -> Self {
        if !kind.is_full_screen() {
            let [body, footer] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)])
                .areas(Block::bordered().inner(modal_area));
            return Self {
                summary: None,
                block: modal_area,
                body,
                footer,
            };
        }
        let [stack, footer] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(modal_area);
        let [summary, block] = Layout::vertical([
            Constraint::Length(summary_height(summary_rows, stack.height)),
            Constraint::Min(1),
        ])
        .areas(stack);
        Self {
            summary: (!summary.is_empty()).then_some(summary),
            block,
            body: Block::bordered().inner(block),
            footer,
        }
    }
}

pub(super) fn content_layout(
    terminal_area: Rect,
    kind: ContentKind,
    summary_rows: usize,
) -> ContentLayout {
    ContentLayout::new(content_modal_area(terminal_area, kind), kind, summary_rows)
}

pub(super) fn header_lines(rows: &[HeaderRow], width: usize, theme: &Theme) -> Vec<Line<'static>> {
    rows.iter()
        .map(|row| {
            let mut remaining = width.saturating_sub(HEADER_LABEL_WIDTH);
            let mut spans = vec![Span::styled(
                format!("{:<HEADER_LABEL_WIDTH$}", row.label),
                theme.subtle(),
            )];
            for (value, tone) in &row.spans {
                if remaining == 0 {
                    break;
                }
                let value = truncate_end(value, remaining);
                remaining -= value.width();
                spans.push(Span::styled(value, tone.style(theme)));
            }
            Line::from(spans)
        })
        .collect()
}

pub(super) const HEADER_LABEL_WIDTH: usize = 12;

pub(super) fn truncate_end(value: &str, width: usize) -> String {
    if value.width() <= width {
        return value.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for grapheme in value.graphemes(true) {
        if used + grapheme.width() + 1 > width {
            break;
        }
        out.push_str(grapheme);
        used += grapheme.width();
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizontal_slicing_preserves_graphemes_and_wide_cell_alignment() {
        assert_eq!(pad_or_truncate("👩‍💻👩‍💻👩‍💻", 5), "👩‍💻👩‍💻…");
        assert_eq!(horizontal_slice("A界BC", 2, 3), " BC");
        assert_eq!(horizontal_slice("A界BC", 0, 2), "A ");
        assert_eq!(horizontal_slice("e\u{301}界x", 0, 3), "e\u{301}界");
        assert_eq!(horizontal_slice("e\u{301}界x", 1, 3), "界x");
        assert_eq!(horizontal_slice("👩‍💻x", 1, 2), " x");
        assert_eq!(horizontal_slice("界", 1, 0), "");
        assert_eq!(horizontal_slice("text", 100, 5), "");
    }

    #[test]
    fn truncate_middle_keeps_both_ends_within_width() {
        assert_eq!(truncate_middle("short", 10), "short");
        let truncated = truncate_middle("abcdefghijklmnopqrstuvwxyz", 11);
        assert_eq!(truncated.width(), 11);
        assert!(truncated.starts_with("abcde") && truncated.ends_with("vwxyz"));
        assert!(truncate_middle("界界界界界界", 7).width() <= 7);
        assert_eq!(truncate_middle("abc", 1), "…");
    }

    #[test]
    fn header_label_trims_the_kind_before_the_group_and_keeps_the_count() {
        let kind = "NNAIPWorkspaceTenant";
        let group = "pieter.databricks.azure.dai.nn.nl";
        let full = format!("{kind}.{group} (1)");
        assert_eq!(compact_header_label(kind, group, 1, full.width()), full);
        let cut = compact_header_label(kind, group, 1, 50);
        assert_eq!(cut.width(), 50);
        assert!(cut.starts_with("NNAIP") && cut.contains('…'));
        assert!(
            cut.ends_with(".pieter.databricks.azure.dai.nn.nl (1)"),
            "{cut}"
        );
        let two_cells = compact_header_label(kind, group, 1, group.width() + 1 + 4 + 2);
        assert!(two_cells.starts_with("N…."), "{two_cells}");
    }

    #[test]
    fn header_label_shrinks_the_group_from_the_middle_keeping_its_first_label() {
        let kind = "NNAIPWorkspaceTenant";
        let group = "pieter.databricks.azure.dai.nn.nl";
        for width in 14..40 {
            let cut = compact_header_label(kind, group, 12, width);
            assert!(cut.width() <= width, "{width}: {cut}");
            assert!(cut.ends_with(" (12)"), "{width}: {cut}");
            assert!(cut.starts_with('…'), "{width}: {cut}");
            assert!(cut.contains("pieter") || width < 20, "{width}: {cut}");
        }
        assert_eq!(
            compact_header_label(kind, group, 1, 24),
            "….pieter.…dai.nn.nl (1)"
        );
    }

    #[test]
    fn header_label_handles_ascii_wide_characters_empty_groups_and_tiny_widths() {
        assert_eq!(
            compact_header_label("Bootstrap", "", 3, 40),
            "Bootstrap (3)"
        );
        assert_eq!(compact_header_label("Bootstrap", "", 3, 9), "Boot… (3)");
        let wide = compact_header_label("界界界界界界", "例え.グループ", 2, 18);
        assert!(wide.width() <= 18, "{wide}");
        for width in 0..30 {
            for (kind, group) in [
                ("NNAIPWorkspaceTenant", "pieter.databricks.azure.dai.nn.nl"),
                ("界界界界", "例え.グループ.界"),
                ("K", ""),
                ("K", "g"),
            ] {
                let cut = compact_header_label(kind, group, 123, width);
                assert!(cut.width() <= width, "{width}: {cut:?}");
            }
        }
    }

    #[test]
    fn compact_object_keeps_guides_whole_and_shortens_the_label_middle() {
        let guides = "   │  ├─── ";
        let label =
            "SubnetNetworkSecurityGroupAssociation/dbx-ws-aaip-1-1-private-subnet-nsg-association";
        let cell = compact_object(guides, label, 50);
        assert!(cell.starts_with(guides), "{cell}");
        assert_eq!(cell.width(), 50);
        assert!(cell[guides.len()..].contains('…'));
        assert!(cell.ends_with("nsg-association"));
        assert_eq!(
            compact_object(guides, "Short/x", 50),
            format!("{guides}Short/x")
        );
        assert!(compact_object("          ", label, 12).contains('…'));
    }
}
