// Crossplane status and package projection portions are adapted from xpdig's
// internal/xplane/model.go and internal/xplane/xpkg/xpkg.go.
// Copyright 2025 Bruno Luiz da Silva. Licensed under Apache-2.0.
// Translated and modified for xpdelve in 2026. See NOTICE.
use std::collections::{HashMap, HashSet};
use std::fmt::{self, Write as _};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use chrono::{DateTime, Local};
use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;

use crate::text;

#[derive(Clone, Debug, Deserialize)]
pub struct TraceNode {
    pub object: Value,
    #[serde(default)]
    pub error: Option<Value>,
    #[serde(default)]
    pub children: Vec<TraceNode>,
    /// Whether this is a composite resource, when the producer knows. The overview forest
    /// does, from which list each object came. Trace JSON does not carry it, so `None`
    /// falls back to `spec.compositionRef`.
    #[serde(skip)]
    pub composite: Option<bool>,
    /// An out-of-scope parent shown above an in-scope XR for orientation only.
    #[serde(skip)]
    pub context: bool,
}

#[derive(Clone, Debug, Eq)]
pub struct Identity {
    pub group: String,
    pub version: String,
    pub kind: String,
    pub namespace: Option<String>,
    pub name: String,
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ResourceKind {
    pub group: String,
    pub kind: String,
}

impl PartialEq for Identity {
    fn eq(&self, other: &Self) -> bool {
        self.group == other.group
            && self.kind == other.kind
            && self.namespace == other.namespace
            && self.name == other.name
    }
}

impl Hash for Identity {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.group.hash(state);
        self.kind.hash(state);
        self.namespace.hash(state);
        self.name.hash(state);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Health {
    Healthy,
    Warning,
    Unhealthy,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum HealthFilter {
    #[default]
    All,
    Unhealthy,
    Healthy,
}

/// Whether collapsed rows hide their children. A text, health, or upgradable filter keeps
/// matches with their ancestors and ignores collapse state, so then it does not. The kind
/// filter does not count.
pub fn collapse_applies(text_filter: bool, health: HealthFilter, upgradable: bool) -> bool {
    !text_filter && health == HealthFilter::All && !upgradable
}

impl HealthFilter {
    pub fn matches(self, health: Health) -> bool {
        match self {
            Self::All => true,
            Self::Unhealthy => health != Health::Healthy,
            Self::Healthy => health == Health::Healthy,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ConditionState {
    True,
    False,
    Unknown,
    Missing,
}

#[derive(Clone, Copy)]
struct ConditionProjection<'a> {
    ready: ConditionState,
    synced: ConditionState,
    ready_condition: ConditionView<'a>,
    synced_condition: ConditionView<'a>,
    package: bool,
    package_revision: bool,
    /// Crossplane keeps `Synced=False` with reason `ReconcilePaused` until its next
    /// reconcile after an unpause. That is a transition, not a failure.
    resuming: bool,
}

/// Header rows are synthetic: they have no object or UID and are never actionable. Context
/// rows are real XRs outside the overview scope, shown above the in-scope XRs they own. They
/// are read-only orientation: never counted, marked, or targeted by an action.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NodeRole {
    Resource,
    Context,
    Header,
}

#[derive(Clone, Debug)]
pub struct ProjectedNode {
    pub identity: Identity,
    pub role: NodeRole,
    pub resource_kind: ResourceKind,
    pub uid: Option<String>,
    pub depth: usize,
    pub parent: Option<usize>,
    /// The parent is a context row, so this node is the top of its in-scope branch.
    pub under_context: bool,
    pub is_last_child: bool,
    pub child_count: usize,
    pub health: Health,
    pub status: String,
    pub status_details: Option<String>,
    pub ready: Option<bool>,
    pub synced: Option<bool>,
    pub ready_last: Option<String>,
    pub synced_last: Option<String>,
    pub paused: bool,
    pub is_package: bool,
    composite: bool,
    /// The object has a Ready or Synced condition, true or not.
    reports_conditions: bool,
    pub package: Option<String>,
    pub version: Option<String>,
    pub state: Option<String>,
    pub object: Arc<Value>,
    search_text: String,
    status_offset: usize,
    kind_lower: String,
    group_lower: String,
    namespace_lower: String,
}

impl ProjectedNode {
    /// An XR rather than a managed resource. The overview knows this from the list the object
    /// came from, a trace infers it from the Composition reference. Header rows are never
    /// composite.
    pub fn is_composite(&self) -> bool {
        self.role == NodeRole::Resource && self.composite
    }

    /// `lowered` must already be lowercase.
    pub fn matches_text(&self, lowered: &str) -> bool {
        self.search_text.contains(lowered)
    }
}

fn search_text(identity: &Identity, status: &str, status_details: Option<&str>) -> (String, usize) {
    let mut text = String::with_capacity(
        identity.name.len() + identity.kind.len() + identity.group.len() + status.len() + 32,
    );
    let _ = write!(text, "{identity} ");
    lowercase_tail(&mut text, 0);
    let status_offset = text.len();
    text.push_str(status);
    text.push(' ');
    text.push_str(status_details.unwrap_or_default());
    lowercase_tail(&mut text, status_offset);
    (text, status_offset)
}

fn lowercase_tail(text: &mut String, from: usize) {
    if text[from..].is_ascii() {
        text[from..].make_ascii_lowercase();
    } else {
        let lowered = text[from..].to_lowercase();
        text.truncate(from);
        text.push_str(&lowered);
    }
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub nodes: Arc<[ProjectedNode]>,
    pub by_identity: HashMap<Identity, usize>,
}

#[derive(Debug, Error)]
pub enum ModelError {
    #[error("invalid trace JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("trace node {path} has no usable {field}")]
    MissingIdentity { path: String, field: &'static str },
    #[error("trace contains duplicate identity {0}")]
    DuplicateIdentity(Identity),
}

impl fmt::Display for Identity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_kind(formatter, &self.kind, &self.group)?;
        write!(formatter, "/{}", self.name)
    }
}

impl Identity {
    fn resource_kind(&self) -> ResourceKind {
        ResourceKind {
            group: self.group.clone(),
            kind: self.kind.clone(),
        }
    }
}

impl Health {
    fn severity(self) -> u8 {
        match self {
            Self::Healthy => 0,
            Self::Unknown => 1,
            Self::Warning => 2,
            Self::Unhealthy => 3,
        }
    }
}

impl fmt::Display for ResourceKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_kind(formatter, &self.kind, &self.group)
    }
}

fn write_kind(formatter: &mut fmt::Formatter<'_>, kind: &str, group: &str) -> fmt::Result {
    if group.is_empty() {
        formatter.write_str(kind)
    } else {
        write!(formatter, "{kind}.{group}")
    }
}

impl Snapshot {
    pub fn parse(input: &[u8]) -> Result<Self, ModelError> {
        let root: TraceNode = serde_json::from_slice(input)?;
        Self::project(root)
    }

    pub fn project(root: TraceNode) -> Result<Self, ModelError> {
        let mut nodes = Vec::new();
        project_node(root, None, 0, true, "root", &mut nodes)?;
        Self::index(nodes)
    }

    /// Roots are grouped under one synthetic header per kind, ordered by kind then group.
    pub fn project_forest(roots: Vec<TraceNode>) -> Result<Self, ModelError> {
        let mut groups: Vec<(ResourceKind, Vec<(usize, TraceNode)>)> = Vec::new();
        for (position, root) in roots.into_iter().enumerate() {
            let kind = identity(&root.object, &format!("roots[{position}]"))?.resource_kind();
            match groups.iter_mut().find(|(existing, _)| *existing == kind) {
                Some((_, members)) => members.push((position, root)),
                None => groups.push((kind, vec![(position, root)])),
            }
        }
        groups
            .sort_by_cached_key(|(kind, _)| (kind.kind.to_lowercase(), kind.group.to_lowercase()));

        let mut nodes = Vec::new();
        let mut headers = Vec::new();
        let group_count = groups.len();
        for (group_index, (kind, members)) in groups.into_iter().enumerate() {
            let header = nodes.len();
            headers.push(header);
            nodes.push(header_node(
                &kind,
                members.len(),
                group_index + 1 == group_count,
            ));
            let last = members.len() - 1;
            for (member_index, (position, root)) in members.into_iter().enumerate() {
                project_node(
                    root,
                    Some(header),
                    1,
                    member_index == last,
                    &format!("roots[{position}]"),
                    &mut nodes,
                )?;
            }
        }
        settle_conditionless_health(&mut nodes);
        for (position, &header) in headers.iter().enumerate() {
            let end = headers.get(position + 1).copied().unwrap_or(nodes.len());
            nodes[header].health = nodes[header + 1..end]
                .iter()
                .map(|node| node.health)
                .max_by_key(|health| health.severity())
                .unwrap_or(Health::Unknown);
        }
        Self::index(nodes)
    }

    fn index(nodes: Vec<ProjectedNode>) -> Result<Self, ModelError> {
        let mut by_identity = HashMap::with_capacity(nodes.len());
        for (index, node) in nodes.iter().enumerate() {
            if by_identity.insert(node.identity.clone(), index).is_some() {
                return Err(ModelError::DuplicateIdentity(node.identity.clone()));
            }
        }

        Ok(Self {
            nodes: nodes.into(),
            by_identity,
        })
    }

    pub fn visible_indices(
        &self,
        collapsed: &HashSet<Identity>,
        excluded: &HashSet<ResourceKind>,
        filter: Option<&str>,
        kind: Option<&ResourceKind>,
        health: HealthFilter,
        upgradable: Option<&[bool]>,
    ) -> Vec<usize> {
        let query = filter
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_lowercase);
        let query = query.as_deref().map(NodeQuery::parse);
        let health_filtering = health != HealthFilter::All;
        // Like the health filter, an upgrade predicate keeps matching nodes and their
        // ancestors. `upgradable[index]` says whether node `index` is a direct match.
        let retaining = health_filtering || upgradable.is_some();
        let filtering = !collapse_applies(query.is_some(), health, upgradable.is_some());
        let kind_matches =
            |node: &ProjectedNode| kind.is_none_or(|kind| &node.resource_kind == kind);

        let mut retained = Vec::new();
        if filtering {
            retained = vec![false; self.nodes.len()];
            for (index, node) in self.nodes.iter().enumerate() {
                let direct = query.is_none_or(|query| query.matches(node))
                    && kind_matches(node)
                    && health.matches(node.health)
                    && upgradable.is_none_or(|flags| flags.get(index).copied().unwrap_or(false));
                if !direct {
                    continue;
                }
                let mut current = Some(index);
                while let Some(current_index) = current {
                    if std::mem::replace(&mut retained[current_index], true) {
                        break;
                    }
                    current = self.nodes[current_index].parent;
                }
            }
        }

        let mut hidden_depth = None;
        let mut visible = Vec::new();
        for (index, node) in self.nodes.iter().enumerate() {
            if hidden_depth.is_some_and(|depth| node.depth > depth) {
                continue;
            }
            hidden_depth = None;

            if excluded.contains(&node.resource_kind) {
                hidden_depth = Some(node.depth);
                continue;
            }
            if !filtering && collapsed.contains(&node.identity) {
                hidden_depth = Some(node.depth);
            }
            if retaining {
                if retained[index] {
                    visible.push(index);
                }
                continue;
            }
            // Ancestors retained for a text match may not match the kind filter.
            if kind_matches(node) && (query.is_none() || retained[index]) {
                visible.push(index);
            }
        }
        visible
    }
}

/// The overview's health for resources that report neither `Ready` nor `Synced`. Such an
/// object is `Healthy` (status `-`), because nothing says it is wrong, unless it is expected
/// to report: it is a composite, it has `spec.providerConfigRef` (a managed resource), or
/// another object of its kind reports a condition, so this one lacking them is a signal.
/// Those stay `Unknown`. A trace never calls this, so it keeps `Unknown` for all of them.
fn settle_conditionless_health(nodes: &mut [ProjectedNode]) {
    let reporting_kinds: HashSet<ResourceKind> = nodes
        .iter()
        .filter(|node| node.role == NodeRole::Resource && node.reports_conditions)
        .map(|node| node.resource_kind.clone())
        .collect();
    for node in nodes {
        let expected = node.composite
            || node.object.pointer("/spec/providerConfigRef").is_some()
            || reporting_kinds.contains(&node.resource_kind);
        if node.role == NodeRole::Resource
            && !node.reports_conditions
            && !node.is_package
            && node.health == Health::Unknown
            && !expected
        {
            node.health = Health::Healthy;
        }
    }
}

fn project_node(
    mut node: TraceNode,
    parent: Option<usize>,
    depth: usize,
    is_last_child: bool,
    path: &str,
    projected: &mut Vec<ProjectedNode>,
) -> Result<(), ModelError> {
    let identity = identity(&node.object, path)?;
    let children = std::mem::take(&mut node.children);
    let child_count = children.len();
    let index = projected.len();
    projected.push(resource_node(
        node,
        identity,
        parent,
        depth,
        is_last_child,
        child_count,
    ));
    projected[index].under_context =
        parent.is_some_and(|parent| projected[parent].role == NodeRole::Context);

    let last = child_count.saturating_sub(1);
    for (child_index, child) in children.into_iter().enumerate() {
        project_node(
            child,
            Some(index),
            depth + 1,
            child_index == last,
            &format!("{path}.children[{child_index}]"),
            projected,
        )?;
    }
    Ok(())
}

fn header_node(kind: &ResourceKind, child_count: usize, is_last_child: bool) -> ProjectedNode {
    let identity = Identity {
        group: kind.group.clone(),
        version: String::new(),
        kind: kind.kind.clone(),
        namespace: None,
        name: String::new(),
    };
    let search_text = kind.to_string().to_lowercase();
    ProjectedNode {
        role: NodeRole::Header,
        resource_kind: kind.clone(),
        uid: None,
        depth: 0,
        parent: None,
        under_context: false,
        is_last_child,
        child_count,
        health: Health::Unknown,
        status: String::new(),
        status_details: None,
        ready: None,
        synced: None,
        ready_last: None,
        synced_last: None,
        paused: false,
        is_package: false,
        composite: false,
        reports_conditions: false,
        package: None,
        version: None,
        state: None,
        object: Arc::new(Value::Null),
        status_offset: search_text.len(),
        kind_lower: identity.kind.to_lowercase(),
        group_lower: identity.group.to_lowercase(),
        namespace_lower: String::new(),
        search_text,
        identity,
    }
}

fn resource_node(
    node: TraceNode,
    identity: Identity,
    parent: Option<usize>,
    depth: usize,
    is_last_child: bool,
    child_count: usize,
) -> ProjectedNode {
    let uid = pointer_string(&node.object, "/metadata/uid");
    let paused = node
        .object
        .pointer("/metadata/annotations/crossplane.io~1paused")
        .and_then(Value::as_str)
        == Some("true");
    let package_kind = package_kind(&identity);
    let package_revision = package_revision(&identity);
    let ready_type = if package_revision {
        "RevisionHealthy"
    } else if package_kind {
        "Healthy"
    } else {
        "Ready"
    };
    let synced_type = if package_kind { "Installed" } else { "Synced" };
    let ready_condition = {
        let primary = ConditionView::find(&node.object, ready_type);
        if package_revision && primary.inner().is_none() {
            ConditionView::find(&node.object, "Healthy")
        } else {
            primary
        }
    };
    let synced_condition = ConditionView::find(&node.object, synced_type);
    let ready_state = ready_condition.state();
    let synced_state = synced_condition.state();
    let ready = state_bool(ready_state);
    let synced = state_bool(synced_state);
    let trace_error = node.error.as_ref().map(error_text);
    let resuming = !paused
        && !package_kind
        && synced_state == ConditionState::False
        && synced_condition.has_reason_exactly("ReconcilePaused")
        && matches!(ready_state, ConditionState::True | ConditionState::Missing)
        && !relevant_reason_is(ready_condition, synced_condition, "Warning")
        && !relevant_reason_is(ready_condition, synced_condition, "Unknown");
    let projection = ConditionProjection {
        ready: ready_state,
        synced: synced_state,
        ready_condition,
        synced_condition,
        package: package_kind,
        package_revision,
        resuming,
    };
    let status = status_text(&node.object, node.error.as_ref(), projection);
    let status_details = status_details(
        trace_error.as_deref(),
        node.error.as_ref().and_then(access_denied),
        &identity,
        &node.object,
        projection,
    );
    let health = if node.object.pointer("/metadata/deletionTimestamp").is_some() {
        Health::Unhealthy
    } else if node.error.as_ref().is_some_and(error_is_not_found) {
        Health::Unknown
    } else if node.error.as_ref().and_then(access_denied).is_some() {
        Health::Warning
    } else if trace_error.is_some() {
        Health::Unhealthy
    } else if relevant_reason_is(ready_condition, synced_condition, "Warning") {
        Health::Warning
    } else if resuming || relevant_reason_is(ready_condition, synced_condition, "Unknown") {
        Health::Unknown
    } else {
        resource_health(ready_state, synced_state, package_kind, package_revision)
    };
    let package_reference = if package_revision {
        pointer_string(&node.object, "/spec/image")
    } else if package_kind {
        pointer_string(&node.object, "/spec/package")
    } else {
        None
    };
    let (package, version) =
        package_reference.map_or((None, None), |reference| split_image_reference(&reference));
    let resource_kind = identity.resource_kind();
    let (search_text, status_offset) = search_text(&identity, &status, status_details.as_deref());
    let kind_lower = identity.kind.to_lowercase();
    let group_lower = identity.group.to_lowercase();
    let namespace_lower = identity
        .namespace
        .as_deref()
        .unwrap_or_default()
        .to_lowercase();
    ProjectedNode {
        identity,
        role: if node.context {
            NodeRole::Context
        } else {
            NodeRole::Resource
        },
        resource_kind,
        uid,
        depth,
        parent,
        under_context: false,
        is_last_child,
        child_count,
        health,
        status,
        status_details,
        ready,
        synced,
        ready_last: ready_condition.transition(),
        synced_last: synced_condition.transition(),
        paused,
        is_package: package_kind,
        composite: node
            .composite
            .unwrap_or_else(|| crate::inspect::is_composite(&node.object)),
        reports_conditions: ready_state != ConditionState::Missing
            || synced_state != ConditionState::Missing,
        package,
        version,
        state: pointer_string(&node.object, "/spec/desiredState"),
        object: Arc::new(node.object),
        search_text,
        status_offset,
        kind_lower,
        group_lower,
        namespace_lower,
    }
}

fn identity(object: &Value, path: &str) -> Result<Identity, ModelError> {
    let api_version = required_string(object, "/apiVersion", path, "apiVersion")?;
    let (group, version) = api_version.split_once('/').map_or_else(
        || (String::new(), api_version.to_owned()),
        |(group, version)| (group.to_owned(), version.to_owned()),
    );
    Ok(Identity {
        group,
        version,
        kind: required_string(object, "/kind", path, "kind")?.to_owned(),
        namespace: pointer_string(object, "/metadata/namespace"),
        name: required_string(object, "/metadata/name", path, "metadata.name")?.to_owned(),
    })
}

fn required_string<'a>(
    value: &'a Value,
    pointer: &str,
    path: &str,
    field: &'static str,
) -> Result<&'a str, ModelError> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ModelError::MissingIdentity {
            path: path.to_owned(),
            field,
        })
}

fn pointer_string(value: &Value, pointer: &str) -> Option<String> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .map(str::to_owned)
}

#[derive(Clone, Copy, Debug)]
struct ConditionView<'a>(Option<&'a Value>);

impl<'a> ConditionView<'a> {
    fn find(object: &'a Value, condition_type: &str) -> Self {
        Self(
            object
                .pointer("/status/conditions")
                .and_then(Value::as_array)
                .and_then(|items| {
                    items.iter().find(|condition| {
                        condition.get("type").and_then(Value::as_str) == Some(condition_type)
                    })
                }),
        )
    }

    fn state(self) -> ConditionState {
        match self
            .0
            .and_then(|condition| condition.get("status"))
            .and_then(Value::as_str)
        {
            Some("True") => ConditionState::True,
            Some("False") => ConditionState::False,
            Some(_) => ConditionState::Unknown,
            None if self.0.is_some() => ConditionState::Unknown,
            None => ConditionState::Missing,
        }
    }

    fn reason(self) -> Option<String> {
        let condition = self.0?;
        let reason = text::sanitize(
            condition
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        );
        let message = text::sanitize(
            condition
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        );
        match (reason.is_empty(), message.is_empty()) {
            (true, true) => None,
            (false, true) => Some(reason.to_owned()),
            (true, false) => Some(message.to_owned()),
            (false, false) => Some(format!("{reason}: {message}")),
        }
    }

    fn transition(self) -> Option<String> {
        let condition = self.0?;
        let timestamp = condition.get("lastTransitionTime")?.as_str()?;
        DateTime::parse_from_rfc3339(timestamp).ok().map(|time| {
            time.with_timezone(&Local)
                .format("%d %b %y %H:%M")
                .to_string()
        })
    }

    fn is_reason(self, expected: &str) -> bool {
        self.0
            .and_then(|condition| condition.get("reason"))
            .and_then(Value::as_str)
            .is_some_and(|reason| reason.eq_ignore_ascii_case(expected))
    }

    fn has_reason_exactly(self, expected: &str) -> bool {
        self.0
            .and_then(|condition| condition.get("reason"))
            .and_then(Value::as_str)
            == Some(expected)
    }

    fn inner(self) -> Option<&'a Value> {
        self.0
    }
}

fn state_bool(value: ConditionState) -> Option<bool> {
    match value {
        ConditionState::True => Some(true),
        ConditionState::False => Some(false),
        ConditionState::Unknown | ConditionState::Missing => None,
    }
}

fn resource_health(
    ready: ConditionState,
    synced: ConditionState,
    package: bool,
    package_revision: bool,
) -> Health {
    if package_revision {
        return if ready == ConditionState::True {
            Health::Healthy
        } else if ready == ConditionState::Missing {
            Health::Unknown
        } else {
            Health::Unhealthy
        };
    }
    if package {
        return match (ready, synced) {
            (ConditionState::True, ConditionState::True) => Health::Healthy,
            (ConditionState::Missing, ConditionState::Missing) => Health::Unknown,
            _ => Health::Unhealthy,
        };
    }
    match (ready, synced) {
        (ConditionState::Missing, ConditionState::Missing) => Health::Unknown,
        (ConditionState::False | ConditionState::Unknown, _)
        | (_, ConditionState::False | ConditionState::Unknown) => Health::Unhealthy,
        (ConditionState::True, ConditionState::True | ConditionState::Missing)
        | (ConditionState::Missing, ConditionState::True) => Health::Healthy,
    }
}

fn relevant_reason_is(ready: ConditionView<'_>, synced: ConditionView<'_>, expected: &str) -> bool {
    ready.is_reason(expected) || synced.is_reason(expected)
}

fn status_text(
    object: &Value,
    trace_error: Option<&Value>,
    projection: ConditionProjection<'_>,
) -> String {
    if object.pointer("/metadata/deletionTimestamp").is_some() {
        return "Deleting".into();
    }
    if let Some(error) = trace_error {
        return if error_is_not_found(error) {
            "Deleted"
        } else if let Some(denied) = access_denied(error) {
            denied.label()
        } else {
            "Error"
        }
        .into();
    }
    if let Some(status) = problem_status(projection) {
        return status.into();
    }
    if projection.package_revision {
        return projection.ready_condition.reason().unwrap_or_default();
    }
    if projection.ready == ConditionState::True && projection.synced == ConditionState::True {
        return projection.ready_condition.reason().unwrap_or_else(|| {
            if projection.package {
                "Healthy"
            } else {
                "Ready"
            }
            .into()
        });
    }
    if !projection.package {
        match (projection.ready, projection.synced) {
            (ConditionState::True, ConditionState::Missing) => {
                return projection
                    .ready_condition
                    .reason()
                    .unwrap_or_else(|| "Ready".into());
            }
            (ConditionState::Missing, ConditionState::True) => {
                return projection
                    .synced_condition
                    .reason()
                    .unwrap_or_else(|| "Synced".into());
            }
            _ => {}
        }
    }
    "-".into()
}

fn problem_status(projection: ConditionProjection<'_>) -> Option<&'static str> {
    if relevant_reason_is(
        projection.ready_condition,
        projection.synced_condition,
        "Warning",
    ) {
        return Some("Warning");
    }
    if relevant_reason_is(
        projection.ready_condition,
        projection.synced_condition,
        "Unknown",
    ) {
        return Some("Unknown");
    }
    if projection.resuming {
        return Some("Resuming");
    }
    // Revisions derive health from RevisionHealthy (or legacy Healthy), not Installed.
    let synced = if projection.package_revision {
        ConditionState::Missing
    } else {
        projection.synced
    };
    match (projection.ready, synced) {
        (_, ConditionState::False) => Some("Error"),
        (ConditionState::False, _) if projection.ready_condition.is_reason("Creating") => {
            Some("Creating")
        }
        (ConditionState::False, _) => Some("Unready"),
        (ConditionState::Unknown, _) | (_, ConditionState::Unknown) => Some("Unknown"),
        _ => None,
    }
}

fn status_details(
    trace_error: Option<&str>,
    denied: Option<AccessDenied>,
    identity: &Identity,
    object: &Value,
    projection: ConditionProjection<'_>,
) -> Option<String> {
    let mut details = Vec::new();
    if let Some(error) = trace_error {
        if let Some(denied) = denied {
            details.push(format!("{}\n\n{error}", denied.summary(identity)));
        } else {
            details.push(format!("Error: {error}"));
        }
    }
    let include_synced = !projection.package_revision
        || projection.synced_condition.is_reason("Warning")
        || projection.synced_condition.is_reason("Unknown");
    for condition_view in [
        include_synced.then_some(projection.synced_condition),
        Some(projection.ready_condition),
    ]
    .into_iter()
    .flatten()
    {
        let Some(condition) = condition_view.inner() else {
            continue;
        };
        let state = condition_view.state();
        if !matches!(state, ConditionState::False | ConditionState::Unknown)
            && !condition_view.is_reason("Warning")
            && !condition_view.is_reason("Unknown")
        {
            continue;
        }
        let condition_type = condition
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("Condition");
        let state_str = condition
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("Unknown");
        let message = condition_view
            .reason()
            .unwrap_or_else(|| "No reason or message reported.".into());
        details.push(text::sanitize(&format!(
            "{condition_type}={state_str}\n{message}"
        )));
    }
    if let Some(deleting) = deletion_details(object) {
        details.push(deleting);
    }
    (!details.is_empty()).then(|| details.join("\n\n"))
}

/// Explains why deletion may be blocked, e.g. a Terminating condition from a finalizer.
fn deletion_details(object: &Value) -> Option<String> {
    let since = object
        .pointer("/metadata/deletionTimestamp")?
        .as_str()
        .unwrap_or("unknown time");
    let heading = text::sanitize(&format!("Deleting since {since}"));
    let status = object
        .get("status")
        .filter(|status| !status.is_null() && status.as_object().is_none_or(|map| !map.is_empty()));
    let Some(status) = status else {
        return Some(format!("{heading}\nNo status reported."));
    };
    let yaml = serde_yaml::to_string(status)
        .unwrap_or_else(|error| format!("Could not render status: {error}\n"));
    Some(
        text::sanitize(&format!("{heading}\nStatus:\n{yaml}"))
            .trim_end()
            .to_owned(),
    )
}

fn package_kind(identity: &Identity) -> bool {
    identity.group == "pkg.crossplane.io"
        && matches!(
            identity.kind.as_str(),
            "Provider"
                | "Configuration"
                | "Function"
                | "ProviderRevision"
                | "ConfigurationRevision"
                | "FunctionRevision"
        )
}

fn package_revision(identity: &Identity) -> bool {
    identity.group == "pkg.crossplane.io" && identity.kind.ends_with("Revision")
}

fn split_image_reference(reference: &str) -> (Option<String>, Option<String>) {
    let last_slash = reference.rfind('/');
    let tag = reference
        .rfind(':')
        .filter(|index| last_slash.is_none_or(|slash| *index > slash));
    tag.map_or_else(
        || (Some(reference.into()), None),
        |index| {
            (
                Some(reference[..index].into()),
                Some(reference[index + 1..].into()),
            )
        },
    )
}

fn error_field<'a>(error: &'a Value, key: &str) -> Option<&'a Value> {
    error
        .get(key)
        .or_else(|| error.pointer(&format!("/ErrStatus/{key}")))
        .or_else(|| error.pointer(&format!("/errStatus/{key}")))
}

fn error_text(error: &Value) -> String {
    let message = error_field(error, "message")
        .and_then(Value::as_str)
        .filter(|message| !message.is_empty());
    let fallback = error_field(error, "reason")
        .and_then(Value::as_str)
        .filter(|reason| !reason.is_empty())
        .unwrap_or("Unknown trace error");
    text::sanitize(message.unwrap_or(fallback))
}

fn error_code_and_reason(error: &Value) -> (Option<u64>, Option<&str>) {
    let code = error_field(error, "code").and_then(Value::as_u64);
    let reason = error_field(error, "reason").and_then(Value::as_str);
    (code, reason)
}

fn error_is_not_found(error: &Value) -> bool {
    let (code, reason) = error_code_and_reason(error);
    code == Some(404) || reason == Some("NotFound")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AccessDenied {
    Forbidden,
    Unauthorized,
}

impl AccessDenied {
    fn label(self) -> &'static str {
        match self {
            Self::Forbidden => "Forbidden",
            Self::Unauthorized => "Unauthorized",
        }
    }

    fn summary(self, identity: &Identity) -> String {
        let resource = match &identity.namespace {
            Some(namespace) => format!("{} in namespace {namespace}", identity.kind),
            None => identity.kind.clone(),
        };
        match self {
            Self::Forbidden => {
                format!("Access denied: you are not permitted to read this {resource}.")
            }
            Self::Unauthorized => {
                format!("Authentication failed: credentials were rejected reading this {resource}.")
            }
        }
    }
}

fn access_denied(error: &Value) -> Option<AccessDenied> {
    let (code, reason) = error_code_and_reason(error);
    if code == Some(403) || reason == Some("Forbidden") {
        Some(AccessDenied::Forbidden)
    } else if code == Some(401) || reason == Some("Unauthorized") {
        Some(AccessDenied::Unauthorized)
    } else {
        None
    }
}

#[derive(Clone, Copy)]
enum NodeQuery<'a> {
    Kind(&'a str),
    Group(&'a str),
    Namespace(&'a str),
    Status(&'a str),
    Ready(&'a str),
    Synced(&'a str),
    Text(&'a str),
}

impl<'a> NodeQuery<'a> {
    /// `lowered` must already be lowercase.
    fn parse(lowered: &'a str) -> Self {
        match lowered.split_once(':') {
            Some(("kind", needle)) => Self::Kind(needle),
            Some(("group", needle)) => Self::Group(needle),
            Some(("namespace", needle)) => Self::Namespace(needle),
            Some(("status", needle)) => Self::Status(needle),
            Some(("ready", needle)) => Self::Ready(needle),
            Some(("synced", needle)) => Self::Synced(needle),
            _ => Self::Text(lowered),
        }
    }

    fn matches(&self, node: &ProjectedNode) -> bool {
        match *self {
            Self::Kind(needle) => node.kind_lower.contains(needle),
            Self::Group(needle) => node.group_lower.contains(needle),
            Self::Namespace(needle) => node.namespace_lower.contains(needle),
            Self::Status(needle) => node.search_text[node.status_offset..].contains(needle),
            Self::Ready(needle) => bool_text(node.ready).contains(needle),
            Self::Synced(needle) => bool_text(node.synced).contains(needle),
            Self::Text(needle) => node.matches_text(needle),
        }
    }
}

fn bool_text(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "true",
        Some(false) => "false",
        None => "unknown",
    }
}

#[cfg(test)]
mod tests;
