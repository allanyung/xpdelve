use std::ops::Range;
use std::time::{Duration, Instant};

use serde_json::Value;
use similar::{ChangeTag, TextDiff};

use crate::text::sanitize;

const CONTEXT_LINES: usize = 3;

/// How long the word-level diff of replaced lines may take before it settles for a coarser
/// result. Specs are small, so this only bounds a pathological one.
const EMPHASIS_BUDGET: Duration = Duration::from_millis(100);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevisionLabel {
    pub name: String,
    pub number: Option<i64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LineKind {
    Context,
    Removed,
    Added,
}

impl LineKind {
    fn sign(self) -> char {
        match self {
            Self::Context => ' ',
            Self::Removed => '-',
            Self::Added => '+',
        }
    }
}

/// One line of a hunk. `emphasis` holds byte ranges of `text` that differ from the paired
/// line on the other side of a replacement, so a renderer can stress just those words.
/// It is empty for context lines and for lines that are pure additions or removals.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub text: String,
    pub emphasis: Vec<Range<usize>>,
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

/// The displayed text of a diff, one `@@` header or sign-prefixed line per row, with the
/// emphasised byte ranges of each row (in that row's text, sign included).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiffBody {
    pub text: String,
    pub emphasis: Vec<Vec<Range<usize>>>,
}

impl RevisionDiff {
    pub fn is_empty(&self) -> bool {
        self.hunks.is_empty()
    }

    pub fn body(&self) -> DiffBody {
        let mut text = String::new();
        let mut emphasis = Vec::new();
        for hunk in &self.hunks {
            let start = |start: usize, len: usize| if len == 0 { start - 1 } else { start };
            text.push_str(&format!(
                "@@ -{},{} +{},{} @@\n",
                start(hunk.old_start, hunk.old_len),
                hunk.old_len,
                start(hunk.new_start, hunk.new_len),
                hunk.new_len,
            ));
            emphasis.push(Vec::new());
            for line in &hunk.lines {
                text.push(line.kind.sign());
                text.push_str(&line.text);
                text.push('\n');
                let sign = line.kind.sign().len_utf8();
                emphasis.push(
                    line.emphasis
                        .iter()
                        .map(|range| range.start + sign..range.end + sign)
                        .collect(),
                );
            }
        }
        DiffBody { text, emphasis }
    }

    /// Patch-style text: `---`/`+++` headers, then the body.
    pub fn unified(&self) -> String {
        format!(
            "--- {}\n+++ {}\n{}",
            self.from.display(),
            self.to.display(),
            self.body().text
        )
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
    diff_until(from, to, Instant::now() + EMPHASIS_BUDGET)
}

fn diff_until(from: &Value, to: &Value, deadline: Instant) -> RevisionDiff {
    let old = spec_yaml(from);
    let new = spec_yaml(to);
    let diff = TextDiff::from_lines(&old, &new);
    let mut hunks = Vec::new();
    let (mut added, mut removed) = (0, 0);
    for group in diff.grouped_ops(CONTEXT_LINES) {
        let mut lines = Vec::new();
        for op in &group {
            for change in diff.iter_inline_changes_deadline(op, Some(deadline)) {
                let kind = match change.tag() {
                    ChangeTag::Equal => LineKind::Context,
                    ChangeTag::Delete => {
                        removed += 1;
                        LineKind::Removed
                    }
                    ChangeTag::Insert => {
                        added += 1;
                        LineKind::Added
                    }
                };
                lines.push(diff_line(kind, change.values()));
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

/// Joins the `(emphasised, piece)` values of one change into a line, merging touching
/// emphasised pieces and dropping the line break the last piece carries.
fn diff_line(kind: LineKind, values: &[(bool, &str)]) -> DiffLine {
    let mut text = String::new();
    let mut emphasis: Vec<Range<usize>> = Vec::new();
    for (emphasised, piece) in values {
        let start = text.len();
        text.push_str(piece);
        if *emphasised {
            match emphasis.last_mut() {
                Some(last) if last.end == start => last.end = text.len(),
                _ => emphasis.push(start..text.len()),
            }
        }
    }
    text.truncate(text.trim_end_matches('\n').len());
    emphasis.retain_mut(|range| {
        range.end = range.end.min(text.len());
        range.start < range.end
    });
    DiffLine {
        kind,
        text,
        emphasis,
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

    fn has_line(diff: &RevisionDiff, kind: LineKind, text: &str) -> bool {
        diff.hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .any(|line| line.kind == kind && line.text == text)
    }

    fn lines_of(diff: &RevisionDiff, kind: LineKind) -> Vec<&DiffLine> {
        diff.hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .filter(|line| line.kind == kind)
            .collect()
    }

    fn emphasised(line: &DiffLine) -> Vec<&str> {
        line.emphasis
            .iter()
            .map(|range| &line.text[range.clone()])
            .collect()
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
        assert!(has_line(&diff, LineKind::Removed, "    name: fn-b"));
        assert!(has_line(&diff, LineKind::Added, "    name: fn-c"));
        assert_eq!(diff.hunks[0].lines[0].kind, LineKind::Context);
    }

    #[test]
    fn an_added_pipeline_step_is_all_additions() {
        let diff = revision_diff(
            &revision(1, &[("a", "fn-a")]),
            &revision(2, &[("a", "fn-a"), ("b", "fn-b")]),
        );
        assert_eq!(diff.removed, 0);
        assert!(diff.added >= 3);
        assert!(has_line(&diff, LineKind::Added, "- functionRef:"));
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
            .map(|line| line.text.as_str())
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

    fn input(source: &str) -> Value {
        json!({
            "metadata": {"name": "r"},
            "spec": {"pipeline": [{"step": "render", "input": {"source": source}}]},
        })
    }

    #[test]
    fn a_replaced_line_emphasises_only_the_words_that_changed() {
        let diff = revision_diff(
            &input("oci://registry.example/dai:20261120-090629-pieter"),
            &input("oci://registry.example/dai:20261125-082302-pieter"),
        );
        let removed = lines_of(&diff, LineKind::Removed);
        let added = lines_of(&diff, LineKind::Added);
        assert_eq!(removed.len(), 1);
        assert_eq!(added.len(), 1);
        assert_eq!(emphasised(removed[0]), ["20261120", "090629"]);
        assert_eq!(emphasised(added[0]), ["20261125", "082302"]);
        for line in lines_of(&diff, LineKind::Context) {
            assert!(line.emphasis.is_empty(), "{line:?}");
        }
    }

    #[test]
    fn pure_additions_and_removals_carry_no_emphasis() {
        let diff = revision_diff(
            &revision(1, &[("a", "fn-a")]),
            &revision(2, &[("a", "fn-a"), ("b", "fn-b")]),
        );
        assert!(
            lines_of(&diff, LineKind::Added)
                .iter()
                .all(|line| line.emphasis.is_empty())
        );
        let diff = revision_diff(
            &revision(2, &[("a", "fn-a"), ("b", "fn-b")]),
            &revision(1, &[("a", "fn-a")]),
        );
        assert!(
            lines_of(&diff, LineKind::Removed)
                .iter()
                .all(|line| line.emphasis.is_empty())
        );
    }

    #[test]
    fn emphasis_ranges_sit_on_char_boundaries_even_for_multibyte_text() {
        let diff = revision_diff(&input("café 界界 one"), &input("café 界界 two"));
        for line in diff.hunks.iter().flat_map(|hunk| &hunk.lines) {
            for range in &line.emphasis {
                assert!(line.text.is_char_boundary(range.start));
                assert!(line.text.is_char_boundary(range.end));
                assert!(range.end <= line.text.len());
            }
        }
        let removed = lines_of(&diff, LineKind::Removed);
        assert_eq!(emphasised(removed[0]), ["one"]);
    }

    #[test]
    fn the_body_has_no_headers_and_offsets_emphasis_past_the_sign() {
        let diff = revision_diff(&input("a-1"), &input("a-2"));
        let body = diff.body();
        let rows: Vec<&str> = body.text.lines().collect();
        assert_eq!(rows.len(), body.emphasis.len());
        assert!(rows[0].starts_with("@@ "));
        assert!(body.emphasis[0].is_empty());
        let removed = rows.iter().position(|row| row.starts_with('-')).unwrap();
        let range = body.emphasis[removed][0].clone();
        assert_eq!(&rows[removed][range], "1");
        assert!(!body.text.contains("--- "));
        assert!(diff.unified().starts_with("--- r\n+++ r\n"));
        assert!(diff.unified().ends_with(&body.text));
    }

    #[test]
    fn an_expired_deadline_still_gives_a_valid_diff() {
        let expired = Instant::now();
        let diff = diff_until(&input("one two three"), &input("one 2 three"), expired);
        assert_eq!((diff.added, diff.removed), (1, 1));
        for line in diff.hunks.iter().flat_map(|hunk| &hunk.lines) {
            for range in &line.emphasis {
                assert!(range.end <= line.text.len());
            }
        }
    }
}
