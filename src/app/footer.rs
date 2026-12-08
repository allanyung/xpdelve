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

pub(super) fn main_footer_groups(
    has_details: bool,
    inspectable: bool,
    read_only: bool,
) -> HintGroups {
    let writable = !read_only;
    let mut navigation = Vec::new();
    if has_details {
        navigation.push(hint("Enter:details", 8));
    }
    navigation.extend([
        hint("Left/Right:collapse/expand", 6),
        hint("Space:mark", 6),
        hint("L:logical-name", 2),
        hint("X:external-name", 2),
        hint("M:policies", 2),
    ]);
    let mut discovery = vec![hint("::command", 9), hint(":upgrade", 3)];
    if inspectable {
        discovery.extend([hint("i:composition", 7), hint("I:xrd", 7)]);
    }
    discovery.extend([hint("?:help", ESSENTIAL), hint("/:filter", 9)]);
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
    actions.extend([hint("s:status", 8), hint("E:events", 8)]);
    vec![navigation, discovery, actions]
}

pub(super) fn upgrade_footer_groups() -> HintGroups {
    vec![
        vec![
            hint("Space:mark", 9),
            hint("a:mark-available", 6),
            hint("Enter:review", 9),
            hint("Left/Right:collapse/expand", 3),
        ],
        vec![
            hint("::command", 5),
            hint("/:filter", 5),
            hint("r:refresh", 4),
            hint("?:help", ESSENTIAL),
            hint("Esc:back", ESSENTIAL),
        ],
    ]
}

pub(super) fn content_footer_groups(kind: ContentKind, wrapped: bool) -> HintGroups {
    if kind == ContentKind::SmallError {
        return vec![vec![
            hint("j/k or ↑/↓:scroll", 9),
            hint("Esc/q:close", ESSENTIAL),
        ]];
    }
    let mut tabs = Vec::new();
    if kind == ContentKind::Inspector {
        tabs.extend([
            hint("Tab:switch", 9),
            hint("i:composition", 6),
            hint("I:xrd", 6),
        ]);
    }
    let mut view = vec![
        hint("drag:copy", 5),
        hint("c:copy all", 5),
        hint("j/k or ↑/↓:vertical", 9),
    ];
    if !wrapped {
        view.push(hint("h/l or ←/→:horizontal", 5));
    }
    if wrapped && matches!(kind, ContentKind::Inspector | ContentKind::Yaml) {
        view.push(hint("w:unwrap", 5));
    } else if matches!(kind, ContentKind::Inspector | ContentKind::Yaml) {
        view.push(hint("w:wrap", 5));
    }
    let search = vec![
        hint("/:search", 9),
        hint("n:next match", 3),
        hint("N:previous match", 3),
    ];
    vec![tabs, view, search, vec![hint("Esc:close", ESSENTIAL)]]
}

pub(super) fn content_modal_footer(kind: ContentKind, wrapped: bool, width: usize) -> String {
    fit_hints(&content_footer_groups(kind, wrapped), width)
}
