use std::cmp::Reverse;

use unicode_width::UnicodeWidthStr;

use super::ContentKind;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Hint {
    pub text: &'static str,
    pub priority: u8,
}

pub(super) type HintGroups = Vec<Vec<Hint>>;

/// Priority of a hint that is never dropped to make the footer fit.
pub(super) const ESSENTIAL: u8 = u8::MAX;

const fn hint(text: &'static str, priority: u8) -> Hint {
    Hint { text, priority }
}

/// Join the hints into one footer line of at most `width` cells, dropping the
/// lowest priority first (the later hint on ties) and never cutting a hint.
/// Only hints with [`ESSENTIAL`] priority can leave the line wider than
/// `width`.
pub(super) fn fit_hints(groups: &[Vec<Hint>], width: usize) -> String {
    let mut kept: Vec<Hint> = groups.iter().flatten().copied().collect();
    let line_width = |kept: &[Hint]| {
        kept.iter()
            .map(|hint| hint.text.width() + 2)
            .sum::<usize>()
            .saturating_sub(1)
    };
    while line_width(&kept) > width {
        let weakest = kept
            .iter()
            .enumerate()
            .filter(|(_, hint)| hint.priority < ESSENTIAL)
            .min_by_key(|(index, hint)| (hint.priority, Reverse(*index)))
            .map(|(index, _)| index);
        match weakest {
            Some(index) => {
                kept.remove(index);
            }
            None => break,
        }
    }
    if kept.is_empty() {
        return String::new();
    }
    let texts: Vec<_> = kept.iter().map(|hint| hint.text).collect();
    format!(" {}", texts.join("  "))
}

/// The overview screen's footer. Like the trace footer, it never depends on the selection.
pub(super) fn overview_footer_groups(read_only: bool) -> HintGroups {
    let navigation = vec![hint("Space:mark", 9)];
    let discovery = vec![
        hint("::command", 10),
        hint("/:filter", 10),
        hint("v:upgradable", 1),
        hint("t:trace", 2),
        hint("?:help", ESSENTIAL),
    ];
    let display = vec![hint("d:describe", 10), hint("y:YAML", 10)];
    let mut groups = vec![navigation, discovery, display];
    if !read_only {
        groups.push(vec![
            hint("a:mark upgradable", 6),
            hint("u:upgrade", 7),
            hint("p:pause", 8),
            hint("f:reconcile", 5),
            hint("ctrl-d:delete", 5),
            hint("e:edit", 6),
        ]);
    }
    groups
}

pub(super) fn main_footer_groups(read_only: bool) -> HintGroups {
    let writable = !read_only;
    let navigation = vec![hint("Space:mark", 6)];
    let discovery = vec![
        hint("::command", 9),
        hint(":upgrade", 3),
        hint("?:help", ESSENTIAL),
        hint("/:filter", 9),
    ];
    let mut actions = Vec::new();
    if writable {
        actions.extend([
            hint("ctrl-d:delete", 5),
            hint("p:pause", 6),
            hint("f:reconcile", 5),
        ]);
    }
    actions.extend([hint("d:describe", 9), hint("y:YAML", 9)]);
    if writable {
        actions.push(hint("e:edit", 6));
    }
    vec![navigation, discovery, actions]
}

pub(super) const DETAILS_SLOT: &str = "Enter:details";
pub(super) const INSPECT_SLOT: &str = "i/I:inspect";
pub(super) const SCROLL_SLOT: &str = "h/l:scroll";

pub(super) const SLOT_SEPARATOR: &str = "│";

const SLOT_GAP: usize = 2;
const SEPARATOR_PADDING: usize = 2;

/// Columns reserved beside the left hints: the padded separator, the three
/// slots separated by [`SLOT_GAP`], and a trailing space.
pub(super) const SLOT_REGION_WIDTH: u16 = (SEPARATOR_PADDING
    + 1
    + SEPARATOR_PADDING
    + DETAILS_SLOT.len()
    + SLOT_GAP
    + INSPECT_SLOT.len()
    + SLOT_GAP
    + SCROLL_SLOT.len()
    + 1) as u16;

/// Hints that stay on the left whatever the width allows beside the region:
/// the essential hint and every priority-9 hint.
pub(super) const LEFT_FLOOR_HINTS: [&str; 5] =
    ["::command", "?:help", "/:filter", "d:describe", "y:YAML"];

const fn fitted_width(hints: &[&str]) -> usize {
    let mut width = 0;
    let mut index = 0;
    while index < hints.len() {
        width += hints[index].len() + 2;
        index += 1;
    }
    width - 1
}

/// Narrowest terminal that shows the slot region and still leaves the
/// left side its [`LEFT_FLOOR_HINTS`].
pub(super) const SLOT_REGION_MIN_TERMINAL_WIDTH: u16 =
    SLOT_REGION_WIDTH + fitted_width(&LEFT_FLOOR_HINTS) as u16;

/// Width of the slot region for a terminal of `terminal_width` columns,
/// or `None` when it is too narrow and the left side takes the full line.
pub(super) fn slot_region_width(terminal_width: u16) -> Option<u16> {
    (terminal_width >= SLOT_REGION_MIN_TERMINAL_WIDTH).then_some(SLOT_REGION_WIDTH)
}

pub(super) fn upgrade_footer_groups() -> HintGroups {
    vec![
        vec![
            hint("Space:mark", 9),
            hint("a:mark upgradable", 8),
            hint("Enter:review", 9),
        ],
        vec![
            hint("::command", 6),
            hint("/:filter", 6),
            hint("v:upgradable", 1),
            hint("r:refresh", 5),
            hint("?:help", ESSENTIAL),
            hint("Esc:back", ESSENTIAL),
        ],
    ]
}

pub(super) fn content_footer_groups(
    kind: ContentKind,
    wrapped: bool,
    searching: bool,
) -> HintGroups {
    if kind == ContentKind::SmallError {
        return vec![vec![hint("j/k:scroll", 9), hint("Esc/q:close", ESSENTIAL)]];
    }
    let mut search = vec![hint("/:search", 9)];
    if searching {
        search.push(hint("n/N:next/prev match", 8));
    }
    if kind == ContentKind::Help {
        return vec![
            vec![hint("j/k:scroll", 9)],
            search,
            vec![hint("Esc/q/?:close", ESSENTIAL)],
        ];
    }
    let mut tabs = Vec::new();
    if matches!(kind, ContentKind::Inspector | ContentKind::Diff) {
        tabs.extend([
            hint("Tab:switch", 9),
            hint(
                if kind == ContentKind::Diff {
                    "d:yaml"
                } else {
                    "d:diff"
                },
                7,
            ),
        ]);
    }
    let mut view = vec![
        hint("drag:copy", 5),
        hint("c:copy all", 5),
        hint("j/k:scroll", 9),
    ];
    if !wrapped {
        view.push(hint("h/l:sideways", 5));
    }
    if wrapped
        && matches!(
            kind,
            ContentKind::Inspector | ContentKind::Diff | ContentKind::Yaml
        )
    {
        view.push(hint("w:unwrap", 5));
    } else if matches!(
        kind,
        ContentKind::Inspector | ContentKind::Diff | ContentKind::Yaml
    ) {
        view.push(hint("w:wrap", 5));
    }
    let mut close = vec![hint("Esc:close", ESSENTIAL)];
    if kind.is_full_screen() {
        close.insert(0, hint("?:help", ESSENTIAL));
    }
    vec![tabs, view, search, close]
}

pub(super) fn content_modal_footer(
    kind: ContentKind,
    wrapped: bool,
    searching: bool,
    width: usize,
) -> String {
    fit_hints(&content_footer_groups(kind, wrapped, searching), width)
}
