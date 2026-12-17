use super::render::*;
use super::scope_picker::{self, ScopeRow};
use super::*;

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

pub(super) fn title_spans(parts: &[TitlePart], theme: &Theme) -> Vec<Span<'static>> {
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
pub(super) fn title_parts(app: &App, visible: &[usize], node_count: usize) -> Vec<TitlePart> {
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

pub(super) fn render_scope_picker(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    modal: &Modal,
    theme: &Theme,
    ascii: bool,
) {
    let Modal::ScopePicker {
        groups,
        loaded,
        selection,
        filter,
        cursor,
        scroll,
    } = modal
    else {
        return;
    };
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
                ScopeRow::All => Line::from(vec![boxed, Span::raw("All groups (no limit)")]),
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
                        Span::raw(pad_or_truncate(&text::sanitize(&summary.group), name_width)),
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
pub(super) fn render_context_picker(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    modal: &Modal,
    theme: &Theme,
    ascii: bool,
) {
    let Modal::ContextPicker {
        entries,
        current,
        filter,
        cursor,
        scroll,
    } = modal
    else {
        return;
    };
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
pub(super) fn render_hidden_marks(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    modal: &Modal,
    theme: &Theme,
) {
    let Modal::HiddenMarks { bulk, hidden } = modal else {
        return;
    };
    let total = bulk.total();
    let title = match bulk {
        BulkChange::Pause(..) => " Pause / Unpause ",
        BulkChange::Reconcile(_) => " Reconcile ",
    };
    let block = bordered_block(title, theme);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let regions = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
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

pub(super) fn render_self_update(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    modal: &Modal,
    theme: &Theme,
) {
    let Modal::SelfUpdate { release } = modal else {
        return;
    };
    let block = bordered_block(" Update xpdelve ", theme);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let regions = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
    frame.render_widget(
        Paragraph::new(vec![
            Line::from(""),
            Line::styled(
                format!(
                    "Replace v{} with v{}?",
                    env!("CARGO_PKG_VERSION"),
                    release.version
                ),
                theme.title(),
            ),
            Line::styled(
                "Downloads the release from GitHub and checks its SHA-256.",
                theme.subtle(),
            ),
            Line::styled(
                "The new version runs after you restart xpdelve.",
                theme.subtle(),
            ),
        ]),
        regions[0],
    );
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" Enter:update", theme.selected_option()),
            Span::styled("  Esc:cancel ", theme.subtle()),
        ])),
        regions[1],
    );
}
