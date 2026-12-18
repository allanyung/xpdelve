#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum HelpScreen {
    Trace,
    Overview,
    UpgradeView,
    Viewer,
    Inspector,
}

impl HelpScreen {
    const fn bit(self) -> u8 {
        match self {
            Self::Trace => TRACE,
            Self::Overview => OVERVIEW,
            Self::UpgradeView => UPGRADE,
            Self::Viewer => VIEWER,
            Self::Inspector => INSPECTOR,
        }
    }
}

const TRACE: u8 = 1;
const OVERVIEW: u8 = 2;
const UPGRADE: u8 = 4;
const VIEWER: u8 = 8;
const INSPECTOR: u8 = 16;
const ALL: u8 = TRACE | OVERVIEW | UPGRADE;
const TEXT: u8 = VIEWER | INSPECTOR;

const INDENT: usize = 1;
const BINDING_WIDTH: usize = 20;
/// The column where a description starts in `help_text`.
pub(super) const DESCRIPTION_COLUMN: usize = INDENT + BINDING_WIDTH;

/// One help line and the screens it belongs on. A key whose meaning differs between
/// screens has one entry per wording. Group headings and blank lines apply to every
/// screen of their kind, so the main screens keep the same seven groups.
struct HelpEntry {
    on: u8,
    line: &'static str,
}

const fn entry(on: u8, line: &'static str) -> HelpEntry {
    HelpEntry { on, line }
}

const HELP: &[HelpEntry] = &[
    entry(ALL, "Move and expand"),
    entry(ALL, "  j/k, Up/Down      move selection"),
    entry(
        ALL,
        "  PgUp/PgDn         move one page (also Ctrl+K / Ctrl+J)",
    ),
    entry(ALL, "  g/G, Home/End     first / last resource"),
    entry(ALL, "  Right             expand or select first child"),
    entry(ALL, "  Left              collapse or select parent"),
    entry(
        TRACE | UPGRADE,
        "  [                 collapse all below the root",
    ),
    entry(TRACE | UPGRADE, "  ]                 expand all"),
    entry(
        OVERVIEW,
        "  [                 less open (everything, nested, roots, kinds)",
    ),
    entry(
        OVERVIEW,
        "  ]                 more open (kinds, roots, nested, everything)",
    ),
    entry(ALL, "  Mouse wheel       scroll vertically"),
    entry(ALL, ""),
    entry(ALL, "Columns"),
    entry(ALL, "  h/l               scroll columns"),
    entry(ALL, "  Shift+Left/Right  scroll columns"),
    entry(ALL, "  Thumbwheel        scroll columns over tree"),
    entry(ALL, "  Shift+wheel       scroll columns over tree"),
    entry(ALL, "  L (Shift+L)       toggle logical name column"),
    entry(ALL, "  X (Shift+X)       toggle external name column"),
    entry(ALL, "  M (Shift+M)       toggle management policies column"),
    entry(ALL, ""),
    entry(ALL, "Find and filter"),
    entry(ALL, "  :                 open command palette"),
    entry(
        ALL,
        "  /                 filter tree (live; Enter keeps, Esc restores)",
    ),
    entry(ALL, "  Ctrl+F            find text (live)"),
    entry(ALL, "  n / N             next / previous match"),
    entry(
        ALL,
        "  H (Shift+H)       cycle health filter (all, unhealthy, healthy)",
    ),
    entry(
        OVERVIEW | UPGRADE,
        "  v                 show only resources with upgrades",
    ),
    entry(
        TRACE,
        "  Esc               clear marks, then find, text filter, kind, and health;",
    ),
    entry(
        TRACE,
        "                    in a trace opened from the overview, then go back to it",
    ),
    entry(
        OVERVIEW,
        "  Esc               clear marks, then find, text filter, kind, health,",
    ),
    entry(OVERVIEW, "                    and upgradable filters"),
    entry(
        UPGRADE,
        "  Esc               clear marks, then the upgradable filter,",
    ),
    entry(UPGRADE, "                    then leave the upgrade view"),
    entry(ALL, ""),
    entry(ALL, "View"),
    entry(
        TRACE | OVERVIEW,
        "  Enter             problem details (full status when deleting)",
    ),
    entry(
        UPGRADE,
        "  Enter             review upgrades for the marked or highlighted rows",
    ),
    entry(
        OVERVIEW,
        "  t                 open the trace of the highlighted XR",
    ),
    entry(
        ALL,
        "  d / y / s / E     describe / live YAML / status / events",
    ),
    entry(
        ALL,
        "  i / I             inspect Composition / XRD (Tab or Shift+Tab switches)",
    ),
    entry(
        ALL,
        "  d (in inspector)  diff the pinned revision against the latest",
    ),
    entry(ALL, "  c                 copy resource identifier"),
    entry(ALL, ""),
    entry(ALL, "Mark and change"),
    entry(
        TRACE | OVERVIEW,
        "  Space             mark / unmark resource for bulk actions",
    ),
    entry(
        UPGRADE,
        "  Space             mark / unmark a resource that has an upgrade",
    ),
    entry(
        OVERVIEW | UPGRADE,
        "  a                 mark every visible upgradable resource",
    ),
    entry(
        OVERVIEW | UPGRADE,
        "  u                 review upgrades for the marked or highlighted rows",
    ),
    entry(
        TRACE | OVERVIEW,
        "  p                 pause / unpause resource (or marked resources)",
    ),
    entry(
        TRACE | OVERVIEW,
        "  f                 request immediate reconcile (or marked)",
    ),
    entry(
        TRACE | OVERVIEW,
        "  Ctrl+D            delete resource (or marked resources)",
    ),
    entry(
        TRACE | OVERVIEW,
        "  Ctrl+X            select finalizers to remove (from marked)",
    ),
    entry(
        TRACE | OVERVIEW,
        "  e                 kubectl edit (highlighted resource only)",
    ),
    entry(ALL, ""),
    entry(ALL, "Palette commands"),
    entry(ALL, "  :clear            clear kind filter"),
    entry(ALL, "  :exclude          exclude resource kinds"),
    entry(ALL, "  :health           filter by resource health"),
    entry(
        ALL,
        "  :self-update      install the newer release, when one is out",
    ),
    entry(OVERVIEW, "  :ctx              switch kube context"),
    entry(OVERVIEW, "  :scope            change the API group scope"),
    entry(
        OVERVIEW,
        "  :skipped          list kinds the last load left out",
    ),
    entry(
        OVERVIEW | UPGRADE,
        "  :upgradable       toggle upgradable filter (v)",
    ),
    entry(ALL, "  :composition      inspect the Composition (also i)"),
    entry(ALL, "  :xrd              inspect the XRD (also I)"),
    entry(TRACE, "  :upgrade          open the revision upgrade view"),
    entry(ALL, "  :skin             choose theme"),
    entry(ALL, "  :reload           reload configuration"),
    entry(ALL, "  :quit             exit xpdelve"),
    entry(ALL, ""),
    entry(ALL, "Session"),
    entry(ALL, "  r                 refresh now"),
    entry(ALL, "  P                 pause automatic refresh"),
    entry(ALL, "  ?                 show help (/ searches it)"),
    entry(ALL, "  q / Ctrl+C        quit"),
    entry(TEXT, "Move"),
    entry(TEXT, "  j/k, Up/Down      scroll"),
    entry(
        TEXT,
        "  PgUp/PgDn         scroll one page (also Ctrl+K / Ctrl+J)",
    ),
    entry(TEXT, "  g/G, Home/End     top / bottom"),
    entry(TEXT, "  Mouse wheel       scroll"),
    entry(
        TEXT,
        "  h/l, Left/Right   scroll sideways when lines are not wrapped",
    ),
    entry(TEXT, ""),
    entry(TEXT, "Search"),
    entry(
        TEXT,
        "  /                 search (Enter finds, Esc cancels)",
    ),
    entry(TEXT, "  n / N             next / previous match"),
    entry(TEXT, ""),
    entry(TEXT, "View"),
    entry(
        VIEWER,
        "  w                 wrap / unwrap long lines (YAML)",
    ),
    entry(INSPECTOR, "  w                 wrap / unwrap long lines"),
    entry(
        INSPECTOR,
        "  Tab, Shift+Tab    switch between Composition and XRD",
    ),
    entry(INSPECTOR, "  i / I             show the Composition / XRD"),
    entry(
        INSPECTOR,
        "  d                 diff the pinned revision against the latest, or go back",
    ),
    entry(TEXT, "  c                 copy the whole content"),
    entry(TEXT, "  Mouse drag        select text, copied on release"),
    entry(TEXT, ""),
    entry(TEXT, "Session"),
    entry(TEXT, "  ?                 show help"),
    entry(TEXT, "  Esc / q           close this view"),
    entry(TEXT, "  Ctrl+C            quit"),
];

pub(super) fn help_text(screen: HelpScreen) -> String {
    let mut text = String::new();
    for line in help_lines(screen) {
        if !line.is_empty() {
            text.push_str(&" ".repeat(INDENT));
            text.push_str(line);
        }
        text.push('\n');
    }
    text
}

/// The help lines for `screen`, in order.
pub(super) fn help_lines(screen: HelpScreen) -> Vec<&'static str> {
    HELP.iter()
        .filter(|entry| entry.on & screen.bit() != 0)
        .map(|entry| entry.line)
        .collect()
}
