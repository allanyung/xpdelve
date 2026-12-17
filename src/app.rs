// Tree and table presentation portions are adapted from xpdig's
// internal/bubbles/layout/xpnavigator/model.go.
// Copyright 2025 Bruno Luiz da Silva. Licensed under Apache-2.0.
// Translated and substantially modified for xpdelve in 2026. See NOTICE.
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use base64::Engine;
use crossterm::event::{
    DisableMouseCapture, EnableMouseCapture, Event as TerminalEvent, EventStream, KeyCode,
    KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use futures_util::StreamExt;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Scrollbar,
    ScrollbarOrientation, ScrollbarState, Wrap,
};
use regex::RegexBuilder;
use tokio::io::AsyncReadExt;
use tokio::sync::mpsc;
use tokio::time;
use tokio_util::sync::CancellationToken;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::cli::Cli;
use crate::config::{self, Config};
use crate::kubernetes::{CompositionRevisionInfo, DeletePropagation, Kubernetes, Target};
use crate::model::{HealthFilter, Identity, NodeRole, ProjectedNode, ResourceKind, Snapshot};
use crate::text;
use crate::theme::Theme;
use crate::trace::{self, TraceRequest};
use help::HelpScreen;
use inspector::{DiffLoad, InspectorLoad, InspectorTab};
use screen::{OverviewLoad, OverviewSession, Screen};
use upgrade::{RevisionDiscovery, UpgradePlan};

#[derive(Clone, Debug)]
struct Selection {
    visible_index: usize,
    identity: Option<Identity>,
}

impl Selection {
    fn new(visible_index: usize, nodes: &[ProjectedNode], visible: &[usize]) -> Self {
        let identity = visible
            .get(visible_index)
            .and_then(|index| nodes.get(*index))
            .map(|node| node.identity.clone());
        Self {
            visible_index,
            identity,
        }
    }

    fn empty() -> Self {
        Self {
            visible_index: 0,
            identity: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Scroller {
    offset: usize,
    max: usize,
}

impl Scroller {
    fn with_offset(offset: usize, max: usize) -> Self {
        Self {
            offset: offset.min(max),
            max,
        }
    }

    fn scroll_by(mut self, delta: isize) -> Self {
        self.offset = self.offset.saturating_add_signed(delta).min(self.max);
        self
    }

    fn ensure_visible(mut self, item: usize, viewport: usize) -> Self {
        if viewport == 0 {
            return self;
        }
        if item < self.offset {
            self.offset = item;
        } else if item >= self.offset.saturating_add(viewport) {
            self.offset = item.saturating_sub(viewport.saturating_sub(1));
        }
        self.offset = self.offset.min(self.max);
        self
    }

    fn offset(self) -> usize {
        self.offset
    }

    fn offset_u16(self) -> u16 {
        self.offset.try_into().unwrap_or(u16::MAX)
    }
}

const EVENT_BUFFER: usize = 128;

#[derive(Clone, Debug)]
enum ListPickerAction {
    None,
    Close,
    Select(usize),
}

#[derive(Clone, Debug)]
struct ListPicker {
    cursor: usize,
    len: usize,
}

impl ListPicker {
    fn with_cursor(cursor: usize, len: usize) -> Self {
        Self {
            cursor: cursor.min(len.saturating_sub(1)),
            len,
        }
    }

    fn handle_key(&mut self, key: KeyEvent, page_size: usize) -> ListPickerAction {
        if matches!(key.code, KeyCode::Esc | KeyCode::Char('q')) {
            return ListPickerAction::Close;
        }
        if self.len == 0 {
            return ListPickerAction::None;
        }
        match key.code {
            KeyCode::Enter => {
                return ListPickerAction::Select(self.cursor);
            }
            _ => match nav::nav_key(key) {
                Some(nav::Nav::Line(step)) => {
                    self.cursor = nav::wrap_step(self.cursor, step == 1, self.len);
                }
                Some(nav::Nav::Page(1)) => {
                    self.cursor = self.cursor.saturating_add(page_size).min(self.len - 1);
                }
                Some(nav::Nav::Page(_)) => self.cursor = self.cursor.saturating_sub(page_size),
                Some(nav::Nav::Top) => self.cursor = 0,
                Some(nav::Nav::Bottom) => self.cursor = self.len - 1,
                None => {}
            },
        }
        ListPickerAction::None
    }

    fn cursor(&self) -> usize {
        self.cursor
    }
}
const DESCRIBE_OUTPUT_LIMIT: usize = 16 * 1024 * 1024;
const DESCRIBE_ERROR_LIMIT: usize = 1024 * 1024;
const DESCRIBE_TIMEOUT: Duration = Duration::from_secs(60);
const TOAST_DURATION: Duration = Duration::from_millis(1500);
const DOUBLE_CLICK_INTERVAL: Duration = Duration::from_millis(500);
const SELECTION_SCROLL_INTERVAL: Duration = Duration::from_millis(75);
const PALETTE_TITLE: &str = " commands & resources (↑/↓:select, Enter:apply) ";
const HEALTH_FILTERS: [HealthFilter; 3] = [
    HealthFilter::All,
    HealthFilter::Unhealthy,
    HealthFilter::Healthy,
];

enum AppEvent {
    TraceFinished {
        generation: u64,
        result: TraceResult,
    },
    /// The context the startup connect will use, known before it connects.
    ContextResolved {
        epoch: u64,
        name: Option<String>,
    },
    KubernetesReady {
        epoch: u64,
        result: Result<Arc<Kubernetes>, String>,
    },
    /// A follow-up overview refresh after an action. Ignored unless `epoch` is the latest.
    OverviewSettle {
        epoch: u64,
    },
    OverviewLoaded {
        generation: u64,
        result: Result<OverviewLoad, String>,
    },
    RevisionsLoaded {
        generation: u64,
        result: Result<Vec<CompositionRevisionInfo>, String>,
    },
    ActionFinished {
        kind: ActionKind,
        identities: Vec<Identity>,
        failed: Vec<Identity>,
        result: Result<Option<String>, String>,
        refresh: bool,
        /// Only compared for read-only content actions. Mutations hold their own client
        /// and always report.
        content: contexts::ContentEpoch,
    },
    Retry {
        generation: u64,
    },
    UpdateChecked(Result<crate::update::Release, String>),
    /// The installed version, or why the binary could not be replaced.
    SelfUpdated(Result<String, String>),
    InspectorLoaded {
        generation: u64,
        content: contexts::ContentEpoch,
        result: Result<crate::inspect::Inspection, String>,
    },
    RevisionDiffLoaded {
        generation: u64,
        content: contexts::ContentEpoch,
        result: Result<crate::revision_diff::RevisionDiff, String>,
    },
}

enum TraceResult {
    Snapshot(Snapshot),
    ResourceNotFound,
    Failed(String),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum InputMode {
    Normal,
    Command,
    Filter,
    Find,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum PaletteAction {
    FilterKind(ResourceKind),
    ClearKindFilter,
    OpenExcludePicker,
    OpenHealthPicker,
    SwitchContext,
    ChangeScope,
    ToggleUpgradable,
    ShowSkipped,
    OpenSkinPicker,
    OpenUpgradeView,
    OpenComposition,
    OpenXrd,
    ReloadConfig,
    SelfUpdate,
    Quit,
}

impl PaletteAction {
    /// The screens that offer this command. The match is exhaustive on purpose: a new
    /// command cannot be added without deciding where it applies.
    fn available_on(&self, screen: HelpScreen) -> bool {
        match self {
            Self::FilterKind(_)
            | Self::ClearKindFilter
            | Self::OpenExcludePicker
            | Self::OpenHealthPicker
            | Self::OpenSkinPicker
            | Self::OpenComposition
            | Self::OpenXrd
            | Self::ReloadConfig
            | Self::SelfUpdate
            | Self::Quit => true,
            Self::SwitchContext | Self::ChangeScope | Self::ShowSkipped => {
                screen == HelpScreen::Overview
            }
            Self::ToggleUpgradable => {
                matches!(screen, HelpScreen::Overview | HelpScreen::UpgradeView)
            }
            Self::OpenUpgradeView => screen == HelpScreen::Trace,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct PaletteEntry {
    label: String,
    action: PaletteAction,
}

#[derive(Clone, Debug)]
struct TextModalState {
    wrapped: bool,
    vertical_scroll: u16,
    horizontal_scroll: u16,
    query: String,
    search_input: Option<String>,
}

impl TextModalState {
    /// The text to highlight: what is being typed, otherwise the committed query.
    fn highlight_query(&self) -> &str {
        self.search_input
            .as_deref()
            .map_or(self.query.as_str(), str::trim)
    }

    fn viewport(&self) -> selection::Viewport {
        selection::Viewport {
            vertical: self.vertical_scroll,
            horizontal: self.horizontal_scroll,
            wrapped: self.wrapped,
        }
    }

    fn new() -> Self {
        Self {
            wrapped: true,
            vertical_scroll: 0,
            horizontal_scroll: 0,
            query: String::new(),
            search_input: None,
        }
    }

    fn handle_key(
        &mut self,
        key: KeyEvent,
        content: &content::TextContent,
        kind: ContentKind,
        body_size: (u16, u16),
    ) -> TextModalAction {
        let (body_width, body_height) = body_size;
        let (max_vertical, max_horizontal) =
            content.scroll_bounds(body_width, body_height, self.wrapped);

        if let Some(input) = &mut self.search_input {
            match key.code {
                KeyCode::Esc => {
                    self.search_input = None;
                }
                KeyCode::Enter => {
                    self.query = input.trim().to_owned();
                    self.search_input = None;
                    return TextModalAction::FindFirst;
                }
                KeyCode::Backspace => {
                    input.pop();
                }
                KeyCode::Char(character) => input.push(character),
                _ => {}
            }
            return TextModalAction::None;
        }

        match (key.code, key.modifiers) {
            (KeyCode::Esc | KeyCode::Char('q'), _) => TextModalAction::Close,
            (KeyCode::Left, _) | (KeyCode::Char('h'), KeyModifiers::NONE) => {
                self.horizontal_scroll = self.horizontal_scroll.saturating_sub(4);
                TextModalAction::None
            }
            (KeyCode::Right, _) | (KeyCode::Char('l'), KeyModifiers::NONE) => {
                self.horizontal_scroll =
                    self.horizontal_scroll.saturating_add(4).min(max_horizontal);
                TextModalAction::None
            }
            (KeyCode::Char('w'), KeyModifiers::NONE)
                if matches!(
                    kind,
                    ContentKind::Yaml | ContentKind::Inspector | ContentKind::Diff
                ) =>
            {
                self.wrapped = !self.wrapped;
                self.vertical_scroll = 0;
                self.horizontal_scroll = 0;
                TextModalAction::None
            }
            (KeyCode::Char('/'), _) => {
                self.search_input = Some(self.query.clone());
                TextModalAction::None
            }
            (KeyCode::Char('c'), KeyModifiers::NONE) => TextModalAction::Copy,
            (KeyCode::Char('n'), _) => TextModalAction::FindNext,
            (KeyCode::Char('N'), _) => TextModalAction::FindPrevious,
            _ => {
                if let Some(step) = nav::nav_key(key) {
                    self.vertical_scroll = nav::apply_scroll(
                        self.vertical_scroll,
                        step,
                        usize::from(body_height),
                        max_vertical,
                    );
                }
                TextModalAction::None
            }
        }
    }
}

#[derive(Clone, Debug)]
enum TextModalAction {
    None,
    Close,
    FindFirst,
    FindNext,
    FindPrevious,
    Copy,
}

// Only one modal exists at a time, so the size gap to the text view is harmless.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
enum Modal {
    Text {
        title: String,
        content: content::TextContent,
        kind: ContentKind,
        state: TextModalState,
        selection: Option<TextSelection>,
        /// Resource facts pinned above the text, when the view belongs to one resource.
        summary: Option<inspector::InspectorHeader>,
    },
    Inspector {
        target: Target,
        tab: InspectorTab,
        load: InspectorLoad,
        diff: Option<DiffLoad>,
        content: content::TextContent,
        state: TextModalState,
        selection: Option<TextSelection>,
    },
    Delete {
        targets: Vec<Target>,
        propagation: DeletePropagation,
    },
    UpgradeReview {
        plans: Vec<UpgradePlan>,
        /// Selected resources that have no upgrade and are left out.
        skipped: usize,
    },
    SelfUpdate {
        release: crate::update::Release,
    },
    PauseChoice {
        targets: Vec<Target>,
        paused: usize,
        pause: bool,
    },
    /// Marked resources the current view hides are about to be changed too.
    HiddenMarks {
        bulk: BulkChange,
        hidden: usize,
    },
    Finalizers {
        targets: Vec<FinalizerTarget>,
        names: Vec<(String, usize)>,
        selected: HashSet<usize>,
        cursor: usize,
    },
    FinalizerReview {
        targets: Vec<FinalizerTarget>,
        names: Vec<(String, usize)>,
        selected: HashSet<usize>,
        cursor: usize,
        scroll: u16,
    },
    ContextMenu {
        target: Target,
        paused: bool,
        items: Vec<(render::ContextAction, &'static str)>,
        column: u16,
        row: u16,
        pressed: Option<usize>,
    },
    SkinPicker {
        selected: usize,
        /// Theme to restore when the preview is cancelled.
        original: Theme,
    },
    HealthPicker {
        selected: usize,
    },
    ExcludePicker {
        kinds: Vec<ResourceKind>,
        excluded: HashSet<ResourceKind>,
        cursor: usize,
        scroll: usize,
    },
    /// Checklist of API groups for the overview scope. Plain characters edit `filter`, and
    /// Space toggles the highlighted row.
    ScopePicker {
        groups: Vec<crate::overview::GroupSummary>,
        /// A load has delivered `groups`; before that the picker says it is loading.
        loaded: bool,
        selection: scope_picker::ScopeSelection,
        filter: String,
        cursor: usize,
        scroll: usize,
    },
    /// Type-to-filter list of kubeconfig contexts. Plain characters edit `filter`.
    ContextPicker {
        entries: Vec<contexts::ContextEntry>,
        /// The context in use, marked in the list.
        current: Option<String>,
        filter: String,
        /// Position within the filtered rows.
        cursor: usize,
        scroll: usize,
    },
}

impl Modal {
    fn text(
        title: impl Into<String>,
        content: impl Into<content::TextContent>,
        kind: ContentKind,
    ) -> Self {
        Self::Text {
            title: title.into(),
            content: content.into(),
            kind,
            state: TextModalState::new(),
            selection: None,
            summary: None,
        }
    }

    fn with_summary(mut self, header: Option<inspector::InspectorHeader>) -> Self {
        if let Self::Text { summary, .. } = &mut self {
            *summary = header;
        }
        self
    }

    fn error(title: impl Into<String>, content: impl Into<content::TextContent>) -> Self {
        Self::text(title, content, ContentKind::Error)
    }

    fn content_kind(&self) -> Option<ContentKind> {
        match self {
            Self::Text { kind, .. } => Some(*kind),
            Self::Inspector { diff, .. } => Some(inspector::content_kind(diff.as_ref())),
            _ => None,
        }
    }

    /// Rows pinned above the body; they decide where the body starts.
    fn header_rows(&self) -> usize {
        match self {
            Self::Inspector {
                target, load, tab, ..
            } => inspector::inspector_header(load, *tab, &target.identity.to_string())
                .rows
                .len(),
            Self::Text { summary, .. } => summary.as_ref().map_or(0, |header| header.rows.len()),
            _ => 0,
        }
    }

    /// The scrollable, searchable text shared by `Text` and `Inspector`.
    fn text_view(&self) -> Option<&content::TextContent> {
        match self {
            Self::Text { content, .. } | Self::Inspector { content, .. } => Some(content),
            _ => None,
        }
    }

    fn text_view_mut(
        &mut self,
    ) -> Option<(
        &content::TextContent,
        ContentKind,
        &mut TextModalState,
        &mut Option<TextSelection>,
    )> {
        match self {
            Self::Text {
                content,
                kind,
                state,
                selection,
                ..
            } => Some((content, *kind, state, selection)),
            Self::Inspector {
                diff,
                content,
                state,
                selection,
                ..
            } => Some((
                content,
                inspector::content_kind(diff.as_ref()),
                state,
                selection,
            )),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
struct FinalizerTarget {
    target: Target,
    finalizers: Vec<String>,
}

#[derive(Clone, Debug)]
struct FinalizerRemoval {
    target: Target,
    expected: Vec<String>,
    remove: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SelectionPoint {
    start: usize,
    end: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TextSelection {
    anchor: SelectionPoint,
    focus: SelectionPoint,
    dragged: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct TreeSelection {
    text: TextSelection,
    content: content::TextContent,
    area: Rect,
    selecting: bool,
}

#[derive(Clone, Debug)]
struct TreeClick {
    identity: Identity,
    at: Instant,
}

#[derive(Clone, Copy, Debug)]
struct TextDrag {
    document: u64,
    mouse: MouseEvent,
    next_scroll: Instant,
}

impl TextSelection {
    fn range(self) -> std::ops::Range<usize> {
        self.anchor.start.min(self.focus.start)..self.anchor.end.max(self.focus.end)
    }
}

#[derive(Clone, Debug)]
struct HelpView {
    content: content::TextContent,
    state: TextModalState,
}

impl HelpView {
    fn new(screen: HelpScreen) -> Self {
        Self {
            content: help::help_text(screen).into(),
            state: TextModalState::new(),
        }
    }
}

#[derive(Clone, Debug)]
struct Toast {
    message: String,
    expires_at: Instant,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ContentKind {
    Describe,
    Yaml,
    Events,
    Inspector,
    Diff,
    Error,
    SmallError,
    Help,
}

impl ContentKind {
    fn is_full_screen(self) -> bool {
        matches!(
            self,
            Self::Describe | Self::Yaml | Self::Events | Self::Inspector | Self::Diff
        )
    }

    fn footer_below(self) -> bool {
        self.is_full_screen() || self == Self::Help
    }

    fn is_error(self) -> bool {
        matches!(self, Self::Error | Self::SmallError)
    }
}

struct App {
    screen: Screen,
    overview: Option<OverviewSession>,
    /// The running composition-revision discovery, so a context switch can cancel it.
    revision_task: Option<tokio::task::AbortHandle>,
    /// Connect epoch and any context switch in progress.
    connection: contexts::Connection,
    resource: String,
    /// Namespace passed to the trace command: `--namespace` for a direct trace, the
    /// resource's own namespace for one opened from the overview.
    trace_namespace: Option<String>,
    snapshot: Option<Arc<Snapshot>>,
    selection: Selection,
    resource_scroll: usize,
    resource_horizontal_scroll: usize,
    show_logical_name: bool,
    show_external_name: bool,
    show_management_policies: bool,
    collapsed: HashSet<Identity>,
    excluded_kinds: HashSet<ResourceKind>,
    mode: InputMode,
    help: Option<HelpView>,
    input: String,
    filter: String,
    kind_filter: Option<ResourceKind>,
    health_filter: HealthFilter,
    /// Overview only: show just the resources with an upgrade available, plus their ancestors.
    upgradable_only: bool,
    palette_selected: usize,
    find: String,
    prompt_before: String,
    loading: bool,
    trace_failed: bool,
    spinner_frame: usize,
    paused: bool,
    generation: u64,
    last_refresh: Option<Instant>,
    status: String,
    quit: bool,
    config: Config,
    config_path: PathBuf,
    cli: Cli,
    theme: Theme,
    kubernetes: Option<Arc<Kubernetes>>,
    kubernetes_status: String,
    kube_context: String,
    modal: Option<Modal>,
    active_mutations: HashSet<Identity>,
    marked: HashMap<Identity, Option<String>>,
    upgrade_view: bool,
    upgrade_marked: HashMap<Identity, Option<String>>,
    revisions: RevisionDiscovery,
    inspector_generation: u64,
    refresh_pending: bool,
    retry_delay: Duration,
    resource_missing: bool,
    toast: Option<Toast>,
    tree_selection: Option<TreeSelection>,
    text_drag: Option<TextDrag>,
    deferred_snapshot: Option<Snapshot>,
    last_tree_click: Option<TreeClick>,
    latest_release: Option<crate::update::Release>,
    /// A self-update is downloading; a second one cannot start.
    updating: bool,
    /// The version a self-update installed; the header stops advertising it.
    installed_update: Option<String>,
    frame_cache: cache::FrameCache,
}

mod cache;
mod content;
mod contexts;
mod events;
mod footer;
mod help;
mod input;
mod inspector;
mod nav;
mod overview_render;
mod panel;
mod render;
mod runtime;
mod scope_picker;
mod screen;
mod selection;
mod state;
mod terminal;
mod upgrade;

/// A change to every marked resource that has no review modal of its own.
#[derive(Clone, Debug)]
enum BulkChange {
    Pause(Vec<Target>, usize),
    Reconcile(Vec<Target>),
}

impl BulkChange {
    fn total(&self) -> usize {
        match self {
            Self::Pause(targets, _) | Self::Reconcile(targets) => targets.len(),
        }
    }
}

#[derive(Clone, Debug)]
enum UiAction {
    None,
    Refresh,
    Describe(Target),
    Yaml(Target),
    Events(Target),
    Edit(Target),
    CopyWithStatus(String),
    CopyWithToast(String),
    Delete(Vec<Target>, DeletePropagation),
    SetPaused(Vec<Target>, bool),
    Reconcile(Vec<Target>),
    RemoveFinalizers(Vec<FinalizerRemoval>),
    DiscoverRevisions,
    UpgradeRevisions(Vec<UpgradePlan>),
    SelfUpdate(crate::update::Release),
    Inspect(Target),
    DiffRevisions(crate::inspect::RevisionPair),
    LeaveTrace,
    /// Connect to `context` in the background. The result carries `epoch`.
    ConnectContext {
        epoch: u64,
        context: String,
    },
    /// Connect again after the startup connect failed; `None` is the `--context` default.
    Reconnect {
        epoch: u64,
        context: Option<String>,
    },
}

#[derive(Clone, Debug)]
enum ActionKind {
    Describe(Identity),
    Yaml(Identity),
    Events(Identity),
    Delete(DeletePropagation),
    SetPaused(bool),
    Reconcile,
    RemoveFinalizers,
    UpgradeRevision,
}

pub use runtime::run;

/// What the app opens on: the overview of composite resources, or one resource's trace.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Mode {
    Overview,
    Trace(String),
}

impl Mode {
    /// `None` means print help: no resource was given and there is no terminal to browse in.
    pub fn select(resource: Option<String>, interactive: bool) -> Option<Self> {
        match resource {
            Some(resource) => Some(Self::Trace(resource)),
            None => interactive.then_some(Self::Overview),
        }
    }
}

#[cfg(test)]
mod tests;
