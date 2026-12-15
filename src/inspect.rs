use serde_json::Value;

use crate::text::sanitize;

const MAX_SCHEMA_DEPTH: usize = 12;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Inspectable {
    Composite,
    Claim,
}

/// `Unavailable` carries a short reason such as "forbidden" or "not found".
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Section<T> {
    Loaded(T),
    Unavailable(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Inspection {
    pub composition: Section<CompositionView>,
    pub definition: Section<DefinitionView>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevisionPin {
    pub number: i64,
}

/// The newest CompositionRevision of a Composition.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LatestRevision {
    pub number: i64,
    pub name: String,
}

/// CompositionRevision names to compare, pinned first.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevisionPair {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompositionView {
    pub name: String,
    pub mode: Option<String>,
    pub pinned: Option<RevisionPin>,
    pub latest_number: Option<i64>,
    /// Set only when the pinned revision is behind the latest one.
    pub upgrade: Option<RevisionPair>,
    pub pipeline: Vec<PipelineStep>,
    pub source_kind: String,
    pub source_yaml: String,
}

impl CompositionView {
    pub fn lag(&self) -> Option<i64> {
        let behind = self.latest_number? - self.pinned.as_ref()?.number;
        (behind > 0).then_some(behind)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PipelineStep {
    pub function: String,
    pub health: Section<FunctionHealth>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FunctionHealth {
    pub healthy: Option<bool>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DefinitionView {
    pub group: String,
    pub kind: String,
    pub claim_kind: Option<String>,
    pub versions: Vec<VersionView>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VersionView {
    pub name: String,
    pub served: bool,
    pub referenceable: bool,
    pub fields: Vec<FieldRow>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FieldRow {
    pub depth: usize,
    pub name: String,
    pub ty: String,
    pub required: bool,
}

/// `spec.<field>` or, for Crossplane v2 XRs, `spec.crossplane.<field>`.
pub(crate) fn spec_field<'a>(object: &'a Value, field: &str) -> Option<&'a Value> {
    let spec = object.get("spec")?;
    spec.get(field)
        .or_else(|| spec.get("crossplane")?.get(field))
}

pub(crate) fn spec_name<'a>(object: &'a Value, field: &str) -> Option<&'a str> {
    spec_field(object, field)?.get("name")?.as_str()
}

fn is_claim(object: &Value) -> bool {
    object
        .pointer("/spec/resourceRef")
        .is_some_and(Value::is_object)
}

pub(crate) fn is_composite(object: &Value) -> bool {
    spec_field(object, "compositionRef").is_some_and(Value::is_object)
}

pub fn classify(object: &Value) -> Option<Inspectable> {
    if is_claim(object) {
        Some(Inspectable::Claim)
    } else if is_composite(object) {
        Some(Inspectable::Composite)
    } else {
        None
    }
}

pub fn unavailable_reason(status_code: Option<u16>, message: &str) -> String {
    match status_code {
        Some(403) => "forbidden".into(),
        Some(404) => "not found".into(),
        _ => sanitize(message),
    }
}

pub fn function_names(source: &Value) -> Vec<String> {
    pipeline_entries(source)
        .filter_map(|step| {
            step.pointer("/functionRef/name")?
                .as_str()
                .map(str::to_owned)
        })
        .collect()
}

fn pipeline_entries(source: &Value) -> impl Iterator<Item = &Value> {
    source
        .pointer("/spec/pipeline")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

pub fn composition_view(
    name: &str,
    source: &Value,
    pinned_name: Option<&str>,
    latest: Option<LatestRevision>,
    health: impl Fn(&str) -> Section<FunctionHealth>,
) -> CompositionView {
    let pinned = pinned_name.and_then(|_| {
        Some(RevisionPin {
            number: source.pointer("/spec/revision")?.as_i64()?,
        })
    });
    let upgrade = match (pinned_name, &pinned, &latest) {
        (Some(from), Some(pin), Some(latest)) if latest.number > pin.number => Some(RevisionPair {
            from: from.to_owned(),
            to: latest.name.clone(),
        }),
        _ => None,
    };
    let pipeline = pipeline_entries(source)
        .map(|step| {
            let function = step
                .pointer("/functionRef/name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            PipelineStep {
                function: sanitize(function),
                health: health(function),
            }
        })
        .collect();
    CompositionView {
        name: sanitize(name),
        mode: source
            .pointer("/spec/mode")
            .and_then(Value::as_str)
            .map(sanitize),
        pinned,
        latest_number: latest.map(|latest| latest.number),
        upgrade,
        pipeline,
        source_kind: if pinned_name.is_some() {
            "CompositionRevision"
        } else {
            "Composition"
        }
        .into(),
        source_yaml: source_yaml(source),
    }
}

fn source_yaml(source: &Value) -> String {
    let mut object = source.clone();
    if let Some(metadata) = object.get_mut("metadata").and_then(Value::as_object_mut) {
        metadata.remove("managedFields");
    }
    sanitize(&serde_yaml::to_string(&object).unwrap_or_default())
}

pub fn function_health(function: &Value) -> FunctionHealth {
    let healthy = function
        .pointer("/status/conditions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|condition| condition.get("type").and_then(Value::as_str) == Some("Healthy"))
        .and_then(
            |condition| match condition.get("status").and_then(Value::as_str)? {
                "True" => Some(true),
                "False" => Some(false),
                _ => None,
            },
        );
    FunctionHealth { healthy }
}

pub fn find_definition(
    definitions: &[Value],
    group: &str,
    kind: &str,
    inspectable: Inspectable,
) -> Option<DefinitionView> {
    let kind_pointer = match inspectable {
        Inspectable::Composite => "/spec/names/kind",
        Inspectable::Claim => "/spec/claimNames/kind",
    };
    definitions
        .iter()
        .find(|definition| {
            definition.pointer("/spec/group").and_then(Value::as_str) == Some(group)
                && definition.pointer(kind_pointer).and_then(Value::as_str) == Some(kind)
        })
        .and_then(definition_view)
}

fn definition_view(definition: &Value) -> Option<DefinitionView> {
    let text = |pointer: &str| definition.pointer(pointer).and_then(Value::as_str);
    let versions = definition
        .pointer("/spec/versions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|version| VersionView {
            name: sanitize(
                version
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ),
            served: version
                .get("served")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            referenceable: version
                .get("referenceable")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            fields: version
                .pointer("/schema/openAPIV3Schema")
                .map(flatten_schema)
                .unwrap_or_default(),
        })
        .collect();
    Some(DefinitionView {
        group: sanitize(text("/spec/group")?),
        kind: sanitize(text("/spec/names/kind")?),
        claim_kind: text("/spec/claimNames/kind").map(sanitize),
        versions,
    })
}

pub fn flatten_schema(openapi_schema: &Value) -> Vec<FieldRow> {
    let mut rows = Vec::new();
    walk(openapi_schema, 0, &mut rows);
    rows
}

fn walk(node: &Value, depth: usize, rows: &mut Vec<FieldRow>) {
    if depth >= MAX_SCHEMA_DEPTH {
        return;
    }
    if let Some(properties) = node.get("properties").and_then(Value::as_object) {
        let required: Vec<&str> = node
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        for (name, property) in properties {
            rows.push(FieldRow {
                depth,
                name: sanitize(name),
                ty: type_label(property),
                required: required.contains(&name.as_str()),
            });
            walk(property, depth + 1, rows);
        }
    }
    for (marker, child) in [
        ("[]", node.get("items")),
        ("{}", node.get("additionalProperties")),
    ] {
        if let Some(child) = child.filter(|child| child.is_object()) {
            rows.push(FieldRow {
                depth,
                name: marker.into(),
                ty: type_label(child),
                required: false,
            });
            walk(child, depth + 1, rows);
        }
    }
}

fn type_label(node: &Value) -> String {
    let ty = node.get("type").and_then(Value::as_str);
    let free_form = node.get("x-kubernetes-preserve-unknown-fields") == Some(&Value::Bool(true))
        && node.get("properties").is_none();
    match ty {
        Some("object") | None if free_form => "object (free-form)".into(),
        Some(ty) => sanitize(ty),
        None if node.get("x-kubernetes-int-or-string") == Some(&Value::Bool(true)) => {
            "int-or-string".into()
        }
        None if node.get("properties").is_some() => "object".into(),
        None => "any".into(),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn classify_recognises_v1_and_v2_composites() {
        let v1 = json!({"spec": {"compositionRef": {"name": "c"}}});
        let v2 = json!({"spec": {"crossplane": {"compositionRef": {"name": "c"}}}});
        assert_eq!(classify(&v1), Some(Inspectable::Composite));
        assert_eq!(classify(&v2), Some(Inspectable::Composite));
    }

    #[test]
    fn classify_prefers_claim_when_both_refs_exist() {
        let claim = json!({"spec": {
            "compositionRef": {"name": "c"},
            "resourceRef": {"apiVersion": "g/v1", "kind": "XK", "name": "xr"},
        }});
        assert_eq!(classify(&claim), Some(Inspectable::Claim));
    }

    #[test]
    fn classify_rejects_other_objects() {
        assert_eq!(classify(&json!({"spec": {"replicas": 1}})), None);
        assert_eq!(classify(&json!({})), None);
    }

    #[test]
    fn spec_field_falls_back_to_crossplane_block() {
        let object = json!({"spec": {"crossplane": {"a": 1}, "b": 2}});
        assert_eq!(spec_field(&object, "a"), Some(&json!(1)));
        assert_eq!(spec_field(&object, "b"), Some(&json!(2)));
        assert_eq!(spec_field(&object, "c"), None);
    }

    #[test]
    fn flatten_schema_walks_nested_objects_with_required() {
        let schema = json!({
            "type": "object",
            "required": ["spec"],
            "properties": {
                "spec": {
                    "type": "object",
                    "required": ["size"],
                    "properties": {
                        "size": {"type": "integer"},
                        "region": {"type": "string"},
                    },
                },
            },
        });
        assert_eq!(
            flatten_schema(&schema),
            vec![
                row(0, "spec", "object", true),
                row(1, "region", "string", false),
                row(1, "size", "integer", true),
            ]
        );
    }

    #[test]
    fn flatten_schema_shows_array_items_and_maps() {
        let schema = json!({"properties": {
            "ports": {"type": "array", "items": {
                "type": "object",
                "properties": {"port": {"type": "integer"}},
            }},
            "tags": {"type": "array", "items": {"type": "string"}},
            "labels": {"type": "object", "additionalProperties": {"type": "string"}},
        }});
        assert_eq!(
            flatten_schema(&schema),
            vec![
                row(0, "labels", "object", false),
                row(1, "{}", "string", false),
                row(0, "ports", "array", false),
                row(1, "[]", "object", false),
                row(2, "port", "integer", false),
                row(0, "tags", "array", false),
                row(1, "[]", "string", false),
            ]
        );
    }

    #[test]
    fn flatten_schema_labels_free_form_and_untyped_fields() {
        let schema = json!({"properties": {
            "blob": {"type": "object", "x-kubernetes-preserve-unknown-fields": true},
            "untyped": {"x-kubernetes-preserve-unknown-fields": true},
            "port": {"x-kubernetes-int-or-string": true},
            "any": {},
        }});
        let types: Vec<_> = flatten_schema(&schema)
            .into_iter()
            .map(|row| (row.name, row.ty))
            .collect();
        assert_eq!(
            types,
            vec![
                ("any".into(), "any".into()),
                ("blob".into(), "object (free-form)".into()),
                ("port".into(), "int-or-string".into()),
                ("untyped".into(), "object (free-form)".into()),
            ]
        );
    }

    #[test]
    fn flatten_schema_caps_depth() {
        let mut schema = json!({"type": "string"});
        for _ in 0..40 {
            schema = json!({"type": "object", "properties": {"n": schema}});
        }
        let rows = flatten_schema(&schema);
        assert_eq!(rows.len(), MAX_SCHEMA_DEPTH);
        assert_eq!(rows.last().map(|row| row.depth), Some(MAX_SCHEMA_DEPTH - 1));
    }

    #[test]
    fn flatten_schema_sanitizes_names() {
        let schema = json!({"properties": {"bad\u{1b}[31m": {"type": "string"}}});
        assert!(!flatten_schema(&schema)[0].name.contains('\u{1b}'));
    }

    #[test]
    fn lag_reports_how_far_a_pin_is_behind() {
        assert_eq!(view(Some(2), Some(5)).lag(), Some(3));
        assert_eq!(view(Some(5), Some(5)).lag(), None);
        assert_eq!(view(None, Some(5)).lag(), None);
        assert_eq!(view(Some(2), None).lag(), None);
    }

    #[test]
    fn unavailable_reason_maps_status_codes() {
        assert_eq!(unavailable_reason(Some(403), "x is forbidden"), "forbidden");
        assert_eq!(unavailable_reason(Some(404), "gone"), "not found");
        assert_eq!(unavailable_reason(Some(500), "boom"), "boom");
        assert_eq!(
            unavailable_reason(None, "a\u{1b}[0mb"),
            sanitize("a\u{1b}[0mb")
        );
    }

    #[test]
    fn composition_view_reads_pinned_revision_and_pipeline() {
        let revision = json!({"spec": {
            "revision": 3,
            "mode": "Pipeline",
            "pipeline": [
                {"step": "render", "functionRef": {"name": "fn-go"}},
                {"step": "ready", "functionRef": {"name": "fn-ready"}},
            ],
        }});
        let view = composition_view(
            "comp",
            &revision,
            Some("comp-abc"),
            Some(latest(4, "comp-def")),
            |name| {
                if name == "fn-go" {
                    Section::Loaded(FunctionHealth {
                        healthy: Some(true),
                    })
                } else {
                    Section::Unavailable("not found".into())
                }
            },
        );
        assert_eq!(
            view.upgrade,
            Some(RevisionPair {
                from: "comp-abc".into(),
                to: "comp-def".into()
            })
        );
        assert_eq!(view.mode.as_deref(), Some("Pipeline"));
        assert_eq!(view.pinned, Some(RevisionPin { number: 3 }));
        assert_eq!(view.lag(), Some(1));
        assert_eq!(view.pipeline.len(), 2);
        assert_eq!(view.pipeline[0].function, "fn-go");
        assert!(matches!(view.pipeline[0].health, Section::Loaded(_)));
        assert_eq!(
            view.pipeline[1].health,
            Section::Unavailable("not found".into())
        );
        assert_eq!(function_names(&revision), ["fn-go", "fn-ready"]);
    }

    #[test]
    fn unpinned_composition_has_no_pin() {
        let composition = json!({"spec": {"pipeline": []}});
        let view = composition_view(
            "comp",
            &composition,
            None,
            Some(latest(2, "comp-2")),
            |_| Section::Unavailable("x".into()),
        );
        assert_eq!(view.pinned, None);
        assert_eq!(view.lag(), None);
        assert_eq!(view.upgrade, None);
    }

    fn latest(number: i64, name: &str) -> LatestRevision {
        LatestRevision {
            number,
            name: name.into(),
        }
    }

    #[test]
    fn a_pinned_composition_on_the_latest_revision_has_no_upgrade_pair() {
        let revision = json!({"spec": {"revision": 4, "pipeline": []}});
        let view = composition_view(
            "comp",
            &revision,
            Some("comp-4"),
            Some(latest(4, "comp-4")),
            |_| Section::Unavailable("x".into()),
        );
        assert_eq!(view.upgrade, None);
    }

    #[test]
    fn function_health_reads_the_healthy_condition() {
        let function = json!({
            "spec": {"package": "xpkg.io/fn:v1"},
            "status": {"conditions": [
                {"type": "Installed", "status": "True"},
                {"type": "Healthy", "status": "False"},
            ]},
        });
        assert_eq!(
            function_health(&function),
            FunctionHealth {
                healthy: Some(false)
            }
        );
        assert_eq!(function_health(&json!({})).healthy, None);
    }

    #[test]
    fn find_definition_matches_composite_and_claim_kinds() {
        let xrd = json!({"spec": {
            "group": "example.org",
            "names": {"kind": "XDatabase"},
            "claimNames": {"kind": "Database"},
            "versions": [{
                "name": "v1",
                "served": true,
                "referenceable": true,
                "schema": {"openAPIV3Schema": {"properties": {"spec": {"type": "object"}}}},
            }],
        }});
        let definitions = [xrd];
        let composite = find_definition(
            &definitions,
            "example.org",
            "XDatabase",
            Inspectable::Composite,
        )
        .unwrap();
        assert_eq!(composite.claim_kind.as_deref(), Some("Database"));
        assert_eq!(
            composite.versions[0].fields,
            [row(0, "spec", "object", false)]
        );
        assert!(
            find_definition(&definitions, "example.org", "Database", Inspectable::Claim).is_some()
        );
        assert!(
            find_definition(
                &definitions,
                "example.org",
                "Database",
                Inspectable::Composite
            )
            .is_none()
        );
        assert!(
            find_definition(
                &definitions,
                "other.org",
                "XDatabase",
                Inspectable::Composite
            )
            .is_none()
        );
    }

    #[test]
    fn composition_view_renders_the_whole_source_as_yaml() {
        let source = json!({
            "apiVersion": "apiextensions.crossplane.io/v1",
            "kind": "Composition",
            "metadata": {"name": "c"},
            "spec": {"pipeline": [{
                "step": "render",
                "functionRef": {"name": "fn-render"},
            }]},
        });
        let view = composition_view("c", &source, None, None, |_| {
            Section::Unavailable("x".into())
        });
        assert_eq!(view.source_kind, "Composition");
        assert_eq!(
            view.source_yaml,
            "apiVersion: apiextensions.crossplane.io/v1\nkind: Composition\nmetadata:\n  name: c\n\
             spec:\n  pipeline:\n  - functionRef:\n      name: fn-render\n    step: render\n"
        );
    }

    #[test]
    fn composition_view_names_the_revision_kind_when_pinned() {
        let source = json!({"kind": "CompositionRevision", "spec": {"revision": 2}});
        let view = composition_view("c", &source, Some("c-abc"), None, |_| {
            Section::Unavailable("x".into())
        });
        assert_eq!(view.source_kind, "CompositionRevision");
        assert!(view.source_yaml.contains("kind: CompositionRevision"));
    }

    #[test]
    fn composition_view_drops_managed_fields_from_the_yaml_only() {
        let source = json!({
            "metadata": {"name": "c", "managedFields": [{"manager": "kubectl"}]},
            "spec": {},
        });
        let view = composition_view("c", &source, None, None, |_| {
            Section::Unavailable("x".into())
        });
        assert!(!view.source_yaml.contains("managedFields"));
        assert!(!view.source_yaml.contains("kubectl"));
        assert!(view.source_yaml.contains("name: c"));
        assert!(source.pointer("/metadata/managedFields").is_some());
    }

    #[test]
    fn composition_view_sanitizes_control_characters_in_the_yaml() {
        let source = json!({"spec": {"pipeline": [{
            "step": "a\u{1b}[31mred\u{7}\u{202e}",
            "functionRef": {"name": "fn\r"},
        }]}});
        let view = composition_view("c", &source, None, None, |_| {
            Section::Unavailable("x".into())
        });
        assert!(!view.source_yaml.contains('\u{1b}'), "{}", view.source_yaml);
        assert!(!view.source_yaml.contains('\u{7}'));
        assert!(!view.source_yaml.contains('\u{202e}'));
        assert!(!view.source_yaml.contains('\r'));
        assert!(view.source_yaml.contains("red"));
    }

    fn row(depth: usize, name: &str, ty: &str, required: bool) -> FieldRow {
        FieldRow {
            depth,
            name: name.into(),
            ty: ty.into(),
            required,
        }
    }

    fn view(pinned: Option<i64>, latest: Option<i64>) -> CompositionView {
        CompositionView {
            name: "c".into(),
            mode: None,
            pinned: pinned.map(|number| RevisionPin { number }),
            latest_number: latest,
            upgrade: None,
            pipeline: Vec::new(),
            source_kind: "Composition".into(),
            source_yaml: String::new(),
        }
    }
}
