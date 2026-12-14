use super::inspector::{HeaderRow, Tone};
use super::render::{HEADER_LABEL_WIDTH, bordered_block, header_lines, truncate_end};
use super::upgrade::UpgradeInfo;
use super::*;

/// Content rows of the overview status panel. The panel reserves them all from the first frame,
/// so the table does not move when data arrives.
pub(super) const OVERVIEW_PANEL_ROWS: u16 = 4;

/// Terminals narrower than this show one label/value pair per row.
const TWO_PAIR_MIN_WIDTH: u16 = 100;

/// One panel row: a label/value pair, and optionally a second pair at a fixed column.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct PanelRow {
    pub(super) left: HeaderRow,
    pub(super) right: Option<HeaderRow>,
}

/// The rows of the overview status panel, a pure projection of what the app already holds.
/// `left_value_width` is the room for a left-hand value when second pairs are shown, and
/// `None` when they are dropped.
pub(super) fn overview_panel_rows(app: &App, left_value_width: Option<usize>) -> Vec<PanelRow> {
    let Some(overview) = &app.overview else {
        return Vec::new();
    };
    let wide = left_value_width.is_some();
    let sep = if app.config.ui.ascii { " | " } else { " · " };
    let context = HeaderRow::new("Context", text::sanitize(&app.kube_context), Tone::Name);
    let types = (overview.type_count > 0).then(|| format!("({} types)", overview.type_count));
    let groups = if overview.scope.groups.is_empty() {
        "all groups".to_owned()
    } else {
        text::sanitize(&overview.scope.groups.join(", "))
    };
    let groups = match (&types, left_value_width) {
        (Some(types), Some(width)) => {
            truncate_end(&groups, width.saturating_sub(types.width() + 1))
        }
        _ => groups,
    };
    let mut scope = vec![(groups, Tone::Group)];
    if let Some(types) = types {
        scope.push((format!(" {types}"), Tone::Subtle));
    }
    let scope = HeaderRow {
        label: "Scope",
        spans: scope,
    };
    let Some(snapshot) = &app.snapshot else {
        return vec![PanelRow {
            left: context,
            right: wide.then_some(scope),
        }];
    };
    let counts = overview.counts;
    let of_total = if overview.total > counts.xrs {
        format!("{} of {}", counts.xrs, overview.total)
    } else {
        counts.xrs.to_string()
    };
    let resources = HeaderRow::new(
        "Resources",
        {
            let managed = if counts.managed > 0 {
                format!("{sep}{} managed", counts.managed)
            } else {
                String::new()
            };
            format!(
                "{of_total} XRs{managed}{sep}{} roots{sep}{} kinds",
                counts.roots, counts.kinds
            )
        },
        Tone::Revision,
    );
    let health = if counts.need_attention == 0 {
        HeaderRow::new("Health", "all healthy", Tone::Healthy)
    } else {
        HeaderRow::new(
            "Health",
            format!("{} need attention", counts.need_attention),
            Tone::Lag,
        )
    };
    let upgrades = HeaderRow {
        label: "Upgrades",
        spans: upgrade_summary(app, sep),
    };
    let paused = HeaderRow::new(
        "Paused",
        counts.paused.to_string(),
        if counts.paused > 0 {
            Tone::Resource
        } else {
            Tone::Revision
        },
    );
    let mut rows = vec![
        PanelRow {
            left: context,
            right: wide.then_some(scope),
        },
        PanelRow {
            left: resources,
            right: wide.then_some(health),
        },
        PanelRow {
            left: upgrades,
            right: wide.then_some(paused),
        },
    ];
    rows.push(PanelRow {
        left: HeaderRow {
            label: "Selected",
            spans: selected_summary(app, snapshot),
        },
        right: None,
    });
    rows
}

fn upgrade_summary(app: &App, sep: &str) -> Vec<(String, Tone)> {
    if !app.revisions.has_cache() {
        return vec![match app.revisions.error() {
            Some(_) => ("unavailable".to_owned(), Tone::Subtle),
            None => ("checking...".to_owned(), Tone::Subtle),
        }];
    }
    let available = app.upgrade_available_count();
    vec![
        (
            format!("{available} available"),
            if available > 0 {
                Tone::Resource
            } else {
                Tone::Revision
            },
        ),
        (format!("{sep}{} marked", app.marked.len()), Tone::Revision),
    ]
}

/// What the highlighted row is, from state already in memory.
fn selected_summary(app: &App, snapshot: &Snapshot) -> Vec<(String, Tone)> {
    let Some(index) = app.selected_index() else {
        return vec![("-".to_owned(), Tone::Subtle)];
    };
    let node = &snapshot.nodes[index];
    if node.role == NodeRole::Header {
        let noun = if node.child_count == 1 {
            "resource"
        } else {
            "resources"
        };
        return vec![
            (text::sanitize(&node.resource_kind.to_string()), Tone::Kind),
            (format!("  {} {noun}", node.child_count), Tone::Revision),
        ];
    }
    let composition = crate::inspect::spec_name(&node.object, "compositionRef")
        .map_or_else(|| "-".to_owned(), text::sanitize);
    let mut spans = vec![
        (text::sanitize(&node.identity.name), Tone::Name),
        ("  ".to_owned(), Tone::Plain),
        (composition, Tone::Mode),
        ("  ".to_owned(), Tone::Plain),
    ];
    match app.upgrade_info_at(index) {
        Some(UpgradeInfo {
            current: Some(current),
            latest: Some(latest),
            ..
        }) => {
            spans.push((format!("rev {current} "), Tone::Revision));
            spans.push(if latest > current {
                (
                    format!("({} behind latest {latest})", latest - current),
                    Tone::Lag,
                )
            } else {
                ("(latest)".to_owned(), Tone::Current)
            });
        }
        Some(info) => spans.push((
            info.state.label(app.config.ui.ascii).to_owned(),
            Tone::Subtle,
        )),
        None => spans.push(("-".to_owned(), Tone::Subtle)),
    }
    spans
}

pub(super) fn render_overview_panel(frame: &mut ratatui::Frame<'_>, area: Rect, app: &App) {
    let block = bordered_block(" Overview ", &app.theme);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let width = usize::from(inner.width);
    let second_column = (area.width >= TWO_PAIR_MIN_WIDTH).then_some(width / 2);
    let left_value_width =
        second_column.map(|column| column.saturating_sub(HEADER_LABEL_WIDTH + 1));
    let lines: Vec<Line<'static>> = overview_panel_rows(app, left_value_width)
        .into_iter()
        .map(|row| {
            let Some(column) = second_column else {
                return header_lines(&[row.left], width, &app.theme).remove(0);
            };
            let mut spans = match &row.right {
                Some(_) => {
                    header_lines(&[row.left], column - 1, &app.theme)
                        .remove(0)
                        .spans
                }
                None => header_lines(&[row.left], width, &app.theme).remove(0).spans,
            };
            if let Some(right) = row.right {
                let used: usize = spans.iter().map(|span| span.content.width()).sum();
                spans.push(Span::raw(" ".repeat(column.saturating_sub(used))));
                spans.extend(
                    header_lines(&[right], width.saturating_sub(column), &app.theme)
                        .remove(0)
                        .spans,
                );
            }
            Line::from(spans)
        })
        .collect();
    frame.render_widget(Paragraph::new(lines), inner);
}
