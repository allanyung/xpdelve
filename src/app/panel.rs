use super::inspector::{HeaderRow, Tone};
use super::render::{
    HEADER_LABEL_WIDTH, bordered_block, header_lines, health_filter_label, truncate_end,
};
use super::screen::{OverviewCounts, overview_counts};
use super::upgrade::UpgradeInfo;
use super::*;
use crate::text::{counted, plural};

/// Terminals narrower than this drop `Scope` and show one label/value pair per row.
const TWO_PAIR_MIN_WIDTH: u16 = 100;

/// Content rows of the overview summary panel for a terminal `width` columns wide. Wide
/// terminals pair `Scope | Resources` and `Upgrades | Health` and show `Selected` alone, so
/// three rows. Narrow ones show `Resources`, `Upgrades`, `Health`, and `Selected`, so four.
/// The panel reserves all of them from the first frame, so the table does not move when
/// data arrives.
pub(super) const fn overview_panel_row_count(width: u16) -> u16 {
    if width >= TWO_PAIR_MIN_WIDTH { 3 } else { 4 }
}

/// Content rows of the trace summary panel. Wide terminals pair `Resources | Health` and show
/// `Selected` alone, so two rows. Narrow ones give each its own row, so three.
pub(super) const fn trace_panel_row_count(width: u16) -> u16 {
    if width >= TWO_PAIR_MIN_WIDTH { 2 } else { 3 }
}

pub(super) const fn panel_row_count(screen: Screen, width: u16) -> u16 {
    match screen {
        Screen::Overview => overview_panel_row_count(width),
        Screen::Trace => trace_panel_row_count(width),
    }
}

/// The persistent marker on the Resources row when the last load left kinds out: skipped
/// kinds in the warning tone, kinds shown from an earlier load as stale, and kinds RBAC
/// forbids, in the subtle tone, because they are no fault of the load.
pub(super) fn skip_marker(
    overview: &OverviewSession,
    sep: &str,
    ascii: bool,
) -> Vec<(String, Tone)> {
    let readable = |kind: &&crate::overview::SkippedType| {
        kind.reason != crate::overview::SkipReason::NotReadable
    };
    let skipped = overview.skipped.iter().filter(readable).count();
    let unreadable = overview.skipped.len() - skipped;
    let stale = overview.stale.len();
    let icon = if ascii { "!" } else { "\u{26a0}" };
    let mut marker = Vec::new();
    if skipped > 0 {
        marker.push((
            format!("{sep}{icon} {} skipped", counted(skipped, "kind")),
            Tone::Lag,
        ));
    }
    if stale > 0 {
        marker.push((
            format!("{sep}{icon} {} stale", counted(stale, "kind")),
            Tone::Lag,
        ));
    }
    if unreadable > 0 {
        marker.push((format!("{sep}{unreadable} not readable"), Tone::Subtle));
    }
    marker
}

/// One panel row: a label/value pair, and optionally a second pair at a fixed column.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct PanelRow {
    pub(super) left: HeaderRow,
    pub(super) right: Option<HeaderRow>,
}

impl PanelRow {
    fn single(left: HeaderRow) -> Self {
        Self { left, right: None }
    }
}

/// The rows of the overview summary panel, a pure projection of what the app already holds.
/// `left_value_width` is the room for a left-hand value when second pairs are shown, and
/// `None` on a narrow terminal, which also drops `Scope`.
pub(super) fn overview_panel_rows(app: &App, left_value_width: Option<usize>) -> Vec<PanelRow> {
    let Some(overview) = &app.overview else {
        return Vec::new();
    };
    let wide = left_value_width.is_some();
    let sep = if app.config.ui.ascii { " | " } else { " · " };
    let loaded = overview.type_count > 0;
    let unlimited = overview.scope.is_unlimited();
    let no_match = loaded && !unlimited && overview.scope_types == 0;
    let entries = if unlimited {
        "all groups".to_owned()
    } else {
        text::sanitize(&overview.scope.groups.join(", "))
    };
    let tail = match (loaded, unlimited) {
        (false, true) => String::new(),
        (false, false) => " (+ subgroups)".to_owned(),
        (true, true) => format!("{sep}{}", counted(overview.type_count, "type")),
        (true, false) if no_match => format!(" (+ subgroups){sep}no API groups match"),
        (true, false) => format!(
            " (+ subgroups){sep}{} of {}",
            overview.scope_types,
            counted(overview.type_count, "type")
        ),
    };
    let entries = match left_value_width {
        Some(width) => truncate_end(&entries, width.saturating_sub(tail.width())),
        None => entries,
    };
    let (entries_tone, tail_tone) = if no_match {
        (Tone::Lag, Tone::Lag)
    } else {
        (Tone::Group, Tone::Subtle)
    };
    let mut scope = vec![(entries, entries_tone)];
    if !tail.is_empty() {
        scope.push((tail, tail_tone));
    }
    let scope = HeaderRow {
        label: "Scope",
        spans: scope,
    };
    let Some(snapshot) = &app.snapshot else {
        let waiting = if app.kubernetes.is_none() && app.connection.initial_done {
            "not connected"
        } else {
            "loading..."
        };
        let loading = HeaderRow::new("Resources", waiting, Tone::Subtle);
        return vec![if wide {
            PanelRow {
                left: scope,
                right: Some(loading),
            }
        } else {
            PanelRow::single(loading)
        }];
    };
    let counts = overview.counts;
    let xrs = if overview.total > counts.xrs {
        format!(
            "{} of {} {}",
            counts.xrs,
            overview.total,
            plural(overview.total, "XR")
        )
    } else {
        counted(counts.xrs, "XR")
    };
    let managed = if counts.managed > 0 {
        format!("{sep}{} managed", counts.managed)
    } else {
        String::new()
    };
    let marker = skip_marker(overview, sep, app.config.ui.ascii);
    let marker_width: usize = marker.iter().map(|(text, _)| text.width()).sum();
    let figures = format!(
        "{xrs}{managed}{sep}{}{sep}{}",
        counted(counts.roots, "root"),
        counted(counts.kinds, "kind")
    );
    let figures = match left_value_width {
        Some(budget) if marker_width > 0 => {
            truncate_end(&figures, budget.saturating_sub(marker_width))
        }
        _ => figures,
    };
    let mut resource_spans = vec![(figures, Tone::Revision)];
    resource_spans.extend(marker);
    let resources = HeaderRow {
        label: "Resources",
        spans: resource_spans,
    };
    let health = health_row(app, counts, sep);
    let upgrades = HeaderRow {
        label: "Upgrades",
        spans: upgrade_summary(app, sep),
    };
    let selected = PanelRow::single(HeaderRow {
        label: "Selected",
        spans: selected_summary(app, snapshot),
    });
    if wide {
        vec![
            PanelRow {
                left: scope,
                right: Some(resources),
            },
            PanelRow {
                left: upgrades,
                right: Some(health),
            },
            selected,
        ]
    } else {
        vec![
            PanelRow::single(resources),
            PanelRow::single(upgrades),
            PanelRow::single(health),
            selected,
        ]
    }
}

fn health_row(app: &App, counts: OverviewCounts, sep: &str) -> HeaderRow {
    let mut spans = vec![if counts.need_attention == 0 {
        ("all healthy".to_owned(), Tone::Healthy)
    } else {
        (
            format!("{} need attention", counts.need_attention),
            Tone::Lag,
        )
    }];
    if counts.paused > 0 {
        spans.push((format!("{sep}{} paused", counts.paused), Tone::Resource));
    }
    if app.health_filter != HealthFilter::All {
        spans.push((
            format!("{sep}showing {}", health_filter_label(app.health_filter)),
            Tone::Resource,
        ));
    }
    HeaderRow {
        label: "Health",
        spans,
    }
}

/// The rows of the trace summary panel, a pure projection of the snapshot. Arguments mean
/// the same as for `overview_panel_rows`.
pub(super) fn trace_panel_rows(app: &App, left_value_width: Option<usize>) -> Vec<PanelRow> {
    let wide = left_value_width.is_some();
    let sep = if app.config.ui.ascii { " | " } else { " · " };
    let Some(snapshot) = app.snapshot.as_ref().filter(|_| !app.resource_missing) else {
        let waiting = if app.resource_missing {
            "-"
        } else {
            "loading..."
        };
        return vec![PanelRow::single(HeaderRow::new(
            "Resources",
            waiting,
            Tone::Subtle,
        ))];
    };
    let counts = overview_counts(snapshot);
    let managed = if counts.managed > 0 {
        format!("{sep}{} managed", counts.managed)
    } else {
        String::new()
    };
    let resources = HeaderRow::new(
        "Resources",
        format!("{}{managed}", counted(counts.xrs, "XR")),
        Tone::Revision,
    );
    let health = health_row(app, counts, sep);
    let selected = PanelRow::single(HeaderRow {
        label: "Selected",
        spans: selected_summary(app, snapshot),
    });
    if wide {
        vec![
            PanelRow {
                left: resources,
                right: Some(health),
            },
            selected,
        ]
    } else {
        vec![
            PanelRow::single(resources),
            PanelRow::single(health),
            selected,
        ]
    }
}

pub(super) fn panel_rows(app: &App, left_value_width: Option<usize>) -> Vec<PanelRow> {
    match app.screen {
        Screen::Overview => overview_panel_rows(app, left_value_width),
        Screen::Trace => trace_panel_rows(app, left_value_width),
    }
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
        return vec![
            (
                text::sanitize(&node.resource_kind.to_string()),
                Tone::GroupRow,
            ),
            (
                format!("  {}", counted(node.child_count, "resource")),
                Tone::Revision,
            ),
        ];
    }
    let composition = crate::inspect::spec_name(&node.object, "compositionRef")
        .map_or_else(|| "-".to_owned(), text::sanitize);
    let mut spans = vec![
        (text::sanitize(&node.identity.name), Tone::Name),
        ("  ".to_owned(), Tone::Plain),
        (composition, Tone::Composition),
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

pub(super) fn render_panel(frame: &mut ratatui::Frame<'_>, area: Rect, app: &App) {
    let block = bordered_block(" Summary ", &app.theme);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let width = usize::from(inner.width);
    let second_column = (area.width >= TWO_PAIR_MIN_WIDTH).then_some(width / 2);
    let left_value_width =
        second_column.map(|column| column.saturating_sub(HEADER_LABEL_WIDTH + 1));
    let lines: Vec<Line<'static>> = panel_rows(app, left_value_width)
        .into_iter()
        .map(|row| {
            let Some(column) = second_column else {
                return header_lines(&[row.left], width, &app.theme).remove(0);
            };
            let left_width = if row.right.is_some() {
                column - 1
            } else {
                width
            };
            let mut spans = header_lines(&[row.left], left_width, &app.theme)
                .remove(0)
                .spans;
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
