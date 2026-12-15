use serde_json::Value;
use similar::{ChangeTag, TextDiff};

use crate::text::sanitize;

const CONTEXT_LINES: usize = 3;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevisionLabel {
    pub name: String,
    pub number: Option<i64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DiffLine {
    Context(String),
    Removed(String),
    Added(String),
}

/// One run of changes with its surrounding context. Starts are 1-based line numbers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Hunk {
    pub old_start: usize,
    pub old_len: usize,
    pub new_start: usize,
    pub new_len: usize,
    pub lines: Vec<DiffLine>,
}

/// The `spec` difference between two CompositionRevisions. Layout-agnostic, so a unified
/// or side-by-side renderer can both be built on it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevisionDiff {
    pub from: RevisionLabel,
    pub to: RevisionLabel,
    pub hunks: Vec<Hunk>,
    pub added: usize,
    pub removed: usize,
}

impl RevisionDiff {
    pub fn is_empty(&self) -> bool {
        self.hunks.is_empty()
    }

    /// Patch-style text: `---`/`+++` headers, then each hunk behind an `@@` line.
    pub fn unified(&self) -> String {
        let mut out = format!("--- {}\n+++ {}\n", self.from.display(), self.to.display());
        for hunk in &self.hunks {
            let start = |start: usize, len: usize| if len == 0 { start - 1 } else { start };
            out.push_str(&format!(
                "@@ -{},{} +{},{} @@\n",
                start(hunk.old_start, hunk.old_len),
                hunk.old_len,
                start(hunk.new_start, hunk.new_len),
                hunk.new_len,
            ));
            for line in &hunk.lines {
                let (prefix, text) = match line {
                    DiffLine::Context(text) => (' ', text),
                    DiffLine::Removed(text) => ('-', text),
                    DiffLine::Added(text) => ('+', text),
                };
                out.push(prefix);
                out.push_str(text);
                out.push('\n');
            }
        }
        out
    }
}

impl RevisionLabel {
    pub fn display(&self) -> String {
        match self.number {
            Some(number) => format!("{} (revision {number})", self.name),
            None => self.name.clone(),
        }
    }
}

/// Compares the `spec` of two CompositionRevision objects. Metadata and status are left out,
/// and so is `spec.revision`, which differs by definition and is carried in the labels.
pub fn revision_diff(from: &Value, to: &Value) -> RevisionDiff {
    let old = spec_yaml(from);
    let new = spec_yaml(to);
    let diff = TextDiff::from_lines(&old, &new);
    let mut hunks = Vec::new();
    let (mut added, mut removed) = (0, 0);
    for group in diff.grouped_ops(CONTEXT_LINES) {
        let mut lines = Vec::new();
        for op in &group {
            for change in diff.iter_changes(op) {
                let text = change.value().trim_end_matches('\n').to_owned();
                lines.push(match change.tag() {
                    ChangeTag::Equal => DiffLine::Context(text),
                    ChangeTag::Delete => {
                        removed += 1;
                        DiffLine::Removed(text)
                    }
                    ChangeTag::Insert => {
                        added += 1;
                        DiffLine::Added(text)
                    }
                });
            }
        }
        let (Some(first), Some(last)) = (group.first(), group.last()) else {
            continue;
        };
        let old_range = first.old_range().start..last.old_range().end;
        let new_range = first.new_range().start..last.new_range().end;
        hunks.push(Hunk {
            old_start: old_range.start + 1,
            old_len: old_range.len(),
            new_start: new_range.start + 1,
            new_len: new_range.len(),
            lines,
        });
    }
    RevisionDiff {
        from: label(from),
        to: label(to),
        hunks,
        added,
        removed,
    }
}

fn label(revision: &Value) -> RevisionLabel {
    RevisionLabel {
        name: sanitize(
            revision
                .pointer("/metadata/name")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        ),
        number: revision.pointer("/spec/revision").and_then(Value::as_i64),
    }
}

fn spec_yaml(revision: &Value) -> String {
    let Some(mut spec) = revision.get("spec").cloned() else {
        return String::new();
    };
    if let Some(fields) = spec.as_object_mut() {
        fields.remove("revision");
    }
    sanitize(&serde_yaml::to_string(&spec).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn revision(number: i64, steps: &[(&str, &str)]) -> Value {
        let pipeline: Vec<_> = steps
            .iter()
            .map(|(step, function)| json!({"step": step, "functionRef": {"name": function}}))
            .collect();
        json!({
            "metadata": {"name": format!("comp-{number}"), "uid": format!("uid-{number}")},
            "spec": {"revision": number, "mode": "Pipeline", "pipeline": pipeline},
            "status": {"conditions": []},
        })
    }

    #[test]
    fn identical_specs_have_no_hunks_even_though_the_revision_number_differs() {
        let diff = revision_diff(
            &revision(1, &[("a", "fn-a")]),
            &revision(2, &[("a", "fn-a")]),
        );
        assert!(diff.is_empty());
        assert_eq!((diff.added, diff.removed), (0, 0));
        assert_eq!(diff.from.number, Some(1));
        assert_eq!(diff.to.number, Some(2));
        assert_eq!(diff.to.name, "comp-2");
    }

    #[test]
    fn a_changed_function_shows_as_one_removal_and_one_addition_in_context() {
        let diff = revision_diff(
            &revision(1, &[("a", "fn-a"), ("b", "fn-b")]),
            &revision(2, &[("a", "fn-a"), ("b", "fn-c")]),
        );
        assert_eq!((diff.added, diff.removed), (1, 1));
        assert_eq!(diff.hunks.len(), 1);
        let lines = &diff.hunks[0].lines;
        assert!(lines.contains(&DiffLine::Removed("    name: fn-b".into())));
        assert!(lines.contains(&DiffLine::Added("    name: fn-c".into())));
        assert!(matches!(lines.first(), Some(DiffLine::Context(_))));
    }

    #[test]
    fn an_added_pipeline_step_is_all_additions() {
        let diff = revision_diff(
            &revision(1, &[("a", "fn-a")]),
            &revision(2, &[("a", "fn-a"), ("b", "fn-b")]),
        );
        assert_eq!(diff.removed, 0);
        assert!(diff.added >= 3);
        assert!(
            diff.hunks[0]
                .lines
                .contains(&DiffLine::Added("- functionRef:".into()))
        );
    }

    #[test]
    fn distant_changes_split_into_hunks_with_one_based_starts() {
        let many = |tail: &str| {
            let steps: Vec<(String, String)> = (0..12)
                .map(|i| (format!("s{i}"), format!("fn-{i}")))
                .collect();
            let mut spec: Vec<_> = steps
                .iter()
                .map(|(s, f)| json!({"step": s, "functionRef": {"name": f}}))
                .collect();
            spec[0]["step"] = json!(format!("first-{tail}"));
            spec[11]["step"] = json!(format!("last-{tail}"));
            json!({"metadata": {"name": tail}, "spec": {"pipeline": spec}})
        };
        let diff = revision_diff(&many("old"), &many("new"));
        assert_eq!(diff.hunks.len(), 2);
        assert_eq!(diff.hunks[0].old_start, 1);
        assert_eq!((diff.added, diff.removed), (2, 2));
        assert!(diff.hunks[1].old_start > diff.hunks[0].old_start);
    }

    #[test]
    fn control_characters_in_a_spec_are_sanitized() {
        let mut changed = revision(2, &[("a", "fn-a")]);
        changed["spec"]["mode"] = json!("Pipe\u{1b}[31mline");
        let diff = revision_diff(&revision(1, &[("a", "fn-a")]), &changed);
        let text: String = diff
            .hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .map(|line| match line {
                DiffLine::Context(t) | DiffLine::Removed(t) | DiffLine::Added(t) => t.as_str(),
            })
            .collect();
        assert!(!text.contains('\u{1b}'));
    }

    #[test]
    fn unified_text_has_headers_hunk_ranges_and_prefixed_lines() {
        let diff = revision_diff(
            &revision(1, &[("a", "fn-a")]),
            &revision(2, &[("a", "fn-b")]),
        );
        let text = diff.unified();
        let mut lines = text.lines();
        assert_eq!(lines.next(), Some("--- comp-1 (revision 1)"));
        assert_eq!(lines.next(), Some("+++ comp-2 (revision 2)"));
        let hunk = lines.next().unwrap();
        assert!(
            hunk.starts_with("@@ -1,") && hunk.ends_with(" @@"),
            "{hunk}"
        );
        assert!(text.contains("\n-    name: fn-a\n+    name: fn-b\n"));
        assert!(text.contains("\n mode: Pipeline\n"));
    }

    #[test]
    fn unified_text_of_a_pure_insertion_points_at_the_line_before() {
        let diff = revision_diff(&json!({}), &revision(1, &[("a", "fn-a")]));
        assert!(diff.unified().contains("@@ -0,0 +1,"));
    }

    #[test]
    fn missing_spec_diffs_against_an_empty_document() {
        let diff = revision_diff(&json!({}), &revision(1, &[("a", "fn-a")]));
        assert!(diff.added > 0);
        assert_eq!(diff.removed, 0);
        assert_eq!(diff.from.number, None);
    }
}
