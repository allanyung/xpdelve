use std::fmt::Write as _;

use crate::inspect::{
    self, CompositionView, DefinitionView, Inspection, PipelineStep, RevisionPair, Section,
    VersionView,
};
use crate::model::Health;
use crate::revision_diff::RevisionDiff;

use super::content::TextContent;
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum InspectorTab {
    Composition,
    Xrd,
}

impl InspectorTab {
    fn other(self) -> Self {
        match self {
            Self::Composition => Self::Xrd,
            Self::Xrd => Self::Composition,
        }
    }

    pub(super) const ALL: [Self; 2] = [Self::Composition, Self::Xrd];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Composition => "Composition",
            Self::Xrd => "XRD",
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum InspectorLoad {
    Loading,
    Loaded(Box<Inspection>),
    Failed(String),
}

#[derive(Clone, Debug)]
pub(super) enum DiffLoad {
    Loading,
    Loaded(Box<RevisionDiff>),
    Failed(String),
}

pub(super) fn content_kind(diff: Option<&DiffLoad>) -> ContentKind {
    if diff.is_some() {
        ContentKind::Diff
    } else {
        ContentKind::Inspector
    }
}

pub(super) fn diff_text(diff: &DiffLoad) -> TextContent {
    match diff {
        DiffLoad::Loading => "Loading…\n".into(),
        DiffLoad::Failed(error) => text::sanitize(&format!("Could not load: {error}\n")).into(),
        DiffLoad::Loaded(diff) if diff.is_empty() => format!(
            "No spec changes between {} and {}\n",
            diff.from.display(),
            diff.to.display()
        )
        .into(),
        DiffLoad::Loaded(diff) => diff.body().into(),
    }
}

pub(super) fn diff_title(diff: &DiffLoad) -> String {
    match diff {
        DiffLoad::Loaded(diff) => match (diff.from.number, diff.to.number) {
            (Some(from), Some(to)) => {
                format!(
                    "Diff revision {from} -> {to} (+{} -{})",
                    diff.added, diff.removed
                )
            }
            _ => format!("Diff (+{} -{})", diff.added, diff.removed),
        },
        DiffLoad::Loading => "Diff: loading".into(),
        DiffLoad::Failed(_) => "Diff: error".into(),
    }
}

pub(super) fn inspector_key_tab(key: KeyEvent, current: InspectorTab) -> Option<InspectorTab> {
    match (key.code, key.modifiers) {
        (KeyCode::Tab | KeyCode::BackTab, _) => Some(current.other()),
        (KeyCode::Char('i'), KeyModifiers::NONE) => Some(InspectorTab::Composition),
        (KeyCode::Char('I'), KeyModifiers::NONE | KeyModifiers::SHIFT) => Some(InspectorTab::Xrd),
        _ => None,
    }
}

pub(super) fn inspector_text(load: &InspectorLoad, tab: InspectorTab) -> TextContent {
    match load {
        InspectorLoad::Loading => "Loading…\n".into(),
        InspectorLoad::Failed(error) => {
            text::sanitize(&format!("Could not load: {error}\n")).into()
        }
        InspectorLoad::Loaded(inspection) => match tab {
            InspectorTab::Composition => composition_text(&inspection.composition),
            InspectorTab::Xrd => definition_text(&inspection.definition),
        }
        .into(),
    }
}

fn not_available(reason: &str) -> String {
    format!("not available ({reason})\n")
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Tone {
    Resource,
    Name,
    Mode,
    /// A Composition name, sapphire so it reads apart from the mauve namespace and `Mode`.
    Composition,
    Revision,
    Lag,
    Current,
    Function,
    Healthy,
    Unhealthy,
    Group,
    /// The group colour: an overview group header's name and the XRD `Kind`. Mauve and bold,
    /// so it reads apart from the plain mauve `Mode` and `Claim kind`.
    GroupRow,
    ClaimKind,
    Subtle,
    Plain,
}

impl Tone {
    pub(super) fn style(self, theme: &Theme) -> Style {
        let palette = &theme.palette;
        let strong = |style: Style| {
            if theme.colors_enabled {
                style
            } else {
                style.add_modifier(Modifier::BOLD)
            }
        };
        match self {
            Self::Resource => strong(theme.fg(palette.peach())),
            Self::Name => strong(theme.fg(palette.green())),
            Self::Mode => theme.fg(palette.mauve()),
            Self::Composition => theme.fg(palette.sapphire()),
            Self::Revision => theme.fg(palette.text()),
            Self::Lag => strong(theme.warning()),
            Self::Current | Self::Healthy => theme.health(Health::Healthy),
            Self::Function => theme.fg(palette.sky()),
            Self::Unhealthy => theme.health(Health::Unhealthy),
            Self::Group => theme.fg(palette.sapphire()),
            Self::GroupRow => theme.group_row(),
            Self::ClaimKind => theme.fg(palette.mauve()),
            Self::Subtle => theme.subtle(),
            Self::Plain => Style::default(),
        }
    }
}

pub(super) type HeaderSpan = (String, Tone);

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct HeaderRow {
    pub(super) label: &'static str,
    pub(super) spans: Vec<HeaderSpan>,
}

impl HeaderRow {
    pub(super) fn new(label: &'static str, value: impl Into<String>, tone: Tone) -> Self {
        Self {
            label,
            spans: vec![(value.into(), tone)],
        }
    }
}

const MAX_FUNCTION_ROWS: usize = 4;

#[derive(Clone, Debug)]
pub(super) struct InspectorHeader {
    pub(super) content_title: String,
    pub(super) rows: Vec<HeaderRow>,
}

pub(super) fn inspector_header(
    load: &InspectorLoad,
    tab: InspectorTab,
    identity: &str,
) -> InspectorHeader {
    let (content_title, details) = match load {
        InspectorLoad::Loading => ("Loading".into(), Vec::new()),
        InspectorLoad::Failed(_) => ("Error".into(), Vec::new()),
        InspectorLoad::Loaded(inspection) => {
            match (tab, &inspection.composition, &inspection.definition) {
                (InspectorTab::Composition, Section::Loaded(view), _) => (
                    format!("{} YAML", view.source_kind),
                    composition_header(view),
                ),
                (InspectorTab::Xrd, _, Section::Loaded(view)) => {
                    ("Fields".into(), definition_header(view))
                }
                (InspectorTab::Composition, ..) => (tab.label().into(), Vec::new()),
                (InspectorTab::Xrd, ..) => ("Fields".into(), Vec::new()),
            }
        }
    };
    let mut rows = vec![HeaderRow::new(
        "Resource",
        text::sanitize(identity),
        Tone::Resource,
    )];
    rows.extend(details);
    InspectorHeader {
        content_title,
        rows,
    }
}

fn composition_header(view: &CompositionView) -> Vec<HeaderRow> {
    let pinned = match (&view.pinned, view.lag(), view.latest_number) {
        (None, _, _) => vec![("not pinned".into(), Tone::Subtle)],
        (Some(pin), Some(behind), Some(latest)) => vec![
            (format!("revision {} ", pin.number), Tone::Revision),
            (format!("({behind} behind latest {latest})"), Tone::Lag),
        ],
        (Some(pin), _, _) => vec![
            (format!("revision {} ", pin.number), Tone::Revision),
            ("(current)".into(), Tone::Current),
        ],
    };
    let mut rows = vec![
        HeaderRow::new("Name", view.name.as_str(), Tone::Name),
        HeaderRow::new(
            "Mode",
            view.mode.as_deref().unwrap_or("unknown"),
            Tone::Mode,
        ),
        HeaderRow {
            label: "Pinned",
            spans: pinned,
        },
    ];
    let mut functions: Vec<&PipelineStep> = Vec::new();
    for step in &view.pipeline {
        if !step.function.is_empty() && functions.iter().all(|seen| seen.function != step.function)
        {
            functions.push(step);
        }
    }
    let shown = if functions.len() > MAX_FUNCTION_ROWS {
        MAX_FUNCTION_ROWS - 1
    } else {
        functions.len()
    };
    for (index, step) in functions.iter().take(shown).enumerate() {
        let (health, tone) = health_label(step);
        rows.push(HeaderRow {
            label: if index == 0 { "Functions" } else { "" },
            spans: vec![
                (step.function.clone(), Tone::Function),
                ("  ".into(), Tone::Plain),
                (health, tone),
            ],
        });
    }
    if shown < functions.len() {
        rows.push(HeaderRow::new(
            "",
            format!("+{} more", functions.len() - shown),
            Tone::Subtle,
        ));
    }
    rows
}

fn health_label(step: &PipelineStep) -> (String, Tone) {
    match &step.health {
        Section::Loaded(health) => match health.healthy {
            Some(true) => ("healthy".into(), Tone::Healthy),
            Some(false) => ("unhealthy".into(), Tone::Unhealthy),
            None => ("unknown".into(), Tone::Subtle),
        },
        Section::Unavailable(reason) => (format!("unavailable: {reason}"), Tone::Subtle),
    }
}

fn definition_header(view: &DefinitionView) -> Vec<HeaderRow> {
    let mut rows = vec![
        HeaderRow::new("Group", view.group.as_str(), Tone::Group),
        HeaderRow::new("Kind", view.kind.as_str(), Tone::GroupRow),
    ];
    if let Some(claim) = &view.claim_kind {
        rows.push(HeaderRow::new(
            "Claim kind",
            claim.as_str(),
            Tone::ClaimKind,
        ));
    }
    rows
}

fn version_flags(version: &VersionView) -> Vec<&'static str> {
    [
        version.served.then_some("served"),
        version.referenceable.then_some("referenceable"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub(super) fn composition_text(section: &Section<CompositionView>) -> String {
    match section {
        Section::Loaded(view) => view.source_yaml.clone(),
        Section::Unavailable(reason) => not_available(reason),
    }
}

pub(super) fn definition_text(section: &Section<DefinitionView>) -> String {
    let view = match section {
        Section::Loaded(view) => view,
        Section::Unavailable(reason) => return not_available(reason),
    };
    let mut out = String::new();
    for (index, version) in view.versions.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        let flags = version_flags(version);
        if flags.is_empty() {
            let _ = writeln!(out, "Version {}:", version.name);
        } else {
            let _ = writeln!(out, "Version {} ({}):", version.name, flags.join(", "));
        }
        if version.fields.is_empty() {
            out.push_str("  (no schema)\n");
        }
        for field in &version.fields {
            let _ = writeln!(
                out,
                "{}{}: {}{}",
                "  ".repeat(field.depth + 1),
                field.name,
                field.ty,
                if field.required { " *" } else { "" }
            );
        }
    }
    out
}

impl Modal {
    fn inspector(target: Target, tab: InspectorTab) -> Self {
        let load = InspectorLoad::Loading;
        Self::Inspector {
            content: inspector_text(&load, tab),
            target,
            tab,
            load,
            diff: None,
            state: TextModalState::new(),
            selection: None,
        }
    }
}

enum DiffRequest {
    Close,
    Load(RevisionPair),
    Refuse(&'static str),
}

impl App {
    pub(super) fn request_inspector(&mut self, tab: InspectorTab) -> UiAction {
        let Some((node, target)) = self
            .selected_node()
            .and_then(|node| Some((node, node.target()?)))
        else {
            return UiAction::None;
        };
        if inspect::classify(&node.object).is_none() {
            self.status = "Selected resource is not a composite or claim".into();
            return UiAction::None;
        }
        self.begin_inspector(target, tab)
    }

    pub(super) fn begin_inspector(&mut self, target: Target, tab: InspectorTab) -> UiAction {
        self.inspector_generation += 1;
        self.modal = Some(Modal::inspector(target.clone(), tab));
        UiAction::Inspect(target)
    }

    pub(super) fn switch_inspector_tab(&mut self, next: InspectorTab) {
        if let Some(Modal::Inspector {
            tab,
            load,
            diff,
            content,
            state,
            selection,
            ..
        }) = &mut self.modal
            && *tab != next
        {
            *tab = next;
            *diff = None;
            *content = inspector_text(load, next);
            *selection = None;
            state.vertical_scroll = 0;
            state.horizontal_scroll = 0;
            state.query.clear();
            state.search_input = None;
        }
    }

    pub(super) fn toggle_inspector_diff(&mut self) -> UiAction {
        let Some(Modal::Inspector {
            tab, load, diff, ..
        }) = &self.modal
        else {
            return UiAction::None;
        };
        let request = if diff.is_some() {
            DiffRequest::Close
        } else if *tab != InspectorTab::Composition {
            DiffRequest::Refuse("The revision diff is on the Composition tab")
        } else {
            match load {
                InspectorLoad::Loaded(inspection) => match &inspection.composition {
                    Section::Loaded(view) => match (&view.upgrade, &view.pinned) {
                        (Some(pair), _) => DiffRequest::Load(pair.clone()),
                        (None, Some(_)) => DiffRequest::Refuse("Already on the latest revision"),
                        (None, None) => DiffRequest::Refuse("Not pinned to a revision"),
                    },
                    Section::Unavailable(_) => {
                        DiffRequest::Refuse("The Composition is not available")
                    }
                },
                InspectorLoad::Loading | InspectorLoad::Failed(_) => {
                    DiffRequest::Refuse("The inspector has not loaded")
                }
            }
        };
        match request {
            DiffRequest::Refuse(message) => {
                self.show_toast(message);
                UiAction::None
            }
            DiffRequest::Close => {
                self.set_inspector_diff(None);
                UiAction::None
            }
            DiffRequest::Load(pair) => {
                self.inspector_generation += 1;
                self.set_inspector_diff(Some(DiffLoad::Loading));
                UiAction::DiffRevisions(pair)
            }
        }
    }

    fn set_inspector_diff(&mut self, next: Option<DiffLoad>) {
        let Some(Modal::Inspector {
            tab,
            load,
            diff,
            content,
            state,
            selection,
            ..
        }) = &mut self.modal
        else {
            return;
        };
        *content = match &next {
            Some(next) => diff_text(next),
            None => inspector_text(load, *tab),
        };
        *diff = next;
        *selection = None;
        state.vertical_scroll = 0;
        state.horizontal_scroll = 0;
        state.query.clear();
        state.search_input = None;
    }

    pub(super) fn apply_revision_diff(
        &mut self,
        generation: u64,
        result: Result<RevisionDiff, String>,
    ) {
        if generation != self.inspector_generation {
            return;
        }
        let Some(Modal::Inspector {
            diff: Some(diff),
            content,
            selection,
            ..
        }) = &mut self.modal
        else {
            return;
        };
        *diff = match result {
            Ok(loaded) => DiffLoad::Loaded(Box::new(loaded)),
            Err(error) => DiffLoad::Failed(error),
        };
        *content = diff_text(diff);
        *selection = None;
    }

    pub(super) fn apply_inspection(&mut self, generation: u64, result: Result<Inspection, String>) {
        if generation != self.inspector_generation {
            return;
        }
        let Some(Modal::Inspector {
            tab,
            load,
            content,
            selection,
            ..
        }) = &mut self.modal
        else {
            return;
        };
        *load = match result {
            Ok(inspection) => InspectorLoad::Loaded(Box::new(inspection)),
            Err(error) => InspectorLoad::Failed(error),
        };
        *content = inspector_text(load, *tab);
        *selection = None;
    }
}
