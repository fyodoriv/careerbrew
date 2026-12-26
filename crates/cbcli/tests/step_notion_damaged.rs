//! Damaged Notion bundles (#2100): the native import takes or names the same
//! things as Python. The answers are recorded from the pinned Python.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-10-20T09:00:00+00:00";
const PLAIN: (&str, &str) = (".plaintext", "");

const NOTION_MANIFEST: (&str, &str) = (
    "imports/notion/manifest.json",
    r#"{"counts": {"pages": 1, "jobs": 1, "flashcards": 2, "plan": 1, "skills": 2, "stories": 1, "past_job": 0}}"#,
);
const NOTION_ROWS: &[(&str, &str)] = &[
    NOTION_MANIFEST,
    (
        "imports/notion/pages.json",
        r#"[{"id": "p1aaaaaaaaaa", "title": "Synthetic notes", "markdown": "Some notes."}]"#,
    ),
    (
        "imports/notion/jobs.json",
        r#"[{"id": "j1bbbbbbbbbb", "title": "Examplecorp: engineer", "stage": "HR stage", "markdown": ""}]"#,
    ),
    (
        "imports/notion/flashcards.json",
        r#"[{"id": "f1", "question": "What is a queue?", "answer": "First in, first out."}, {"id": "f2", "question": "  "}]"#,
    ),
    (
        "imports/notion/plan.json",
        r#"[{"id": "g1cccccccccc", "goal": "Learn graphs", "status": "open", "markdown": ""}]"#,
    ),
    (
        "imports/notion/skills.json",
        r#"[{"id": "s1", "name": "Rust", "years": 3}, {"id": "s2", "name": "Graphs", "years": 1}]"#,
    ),
    (
        "imports/notion/stories.json",
        r#"[{"id": "t1", "title": "Fixed a flaky test", "markdown": "It was slow."}]"#,
    ),
];
fn with(extra: &[(&'static str, &'static str)]) -> Vec<(&'static str, &'static str)> {
    let mut out = NOTION_ROWS.to_vec();
    for (name, text) in extra {
        out.retain(|(known, _)| known != name);
        out.push((name, text));
    }
    out
}

/// Runs the import and the check on the bundle with `extra` in place.
fn same(id: &'static str, extra: &[(&'static str, &'static str)]) {
    let mut files = with(extra);
    files.push(PLAIN);
    let files: &'static [(&str, &str)] = Box::leak(files.into_boxed_slice());
    for (step, argv) in [
        ("import", &["import", "notion"][..]),
        ("check", &["import", "notion", "--check"][..]),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(&home, argv, true, &format!("{id} {step}"));
    }
}

#[test]
fn a_job_with_no_valid_date_is_imported() {
    strict(NOW);
    same(
        "notion-bad-date",
        &[(
            "imports/notion/jobs.json",
            r#"[{"id": "j1bbbbbbbbbb", "title": "Examplecorp: engineer", "stage": "HR stage", "created": "garbage"}]"#,
        )],
    );
}

#[test]
fn a_job_with_a_date_python_rejects_is_imported_blank() {
    strict(NOW);
    for (id, rows) in [
        (
            "notion-year-only",
            r#"[{"id": "j1bbbbbbbbbb", "title": "Examplecorp: engineer", "stage": "HR stage", "created": "2024"}]"#,
        ),
        (
            "notion-slash-date",
            r#"[{"id": "j1bbbbbbbbbb", "title": "Examplecorp: engineer", "stage": "HR stage", "created": "2024/01/03"}]"#,
        ),
        (
            "notion-month-13",
            r#"[{"id": "j1bbbbbbbbbb", "title": "Examplecorp: engineer", "stage": "HR stage", "created": "2024-13-01"}]"#,
        ),
    ] {
        same(id, &[("imports/notion/jobs.json", rows)]);
    }
}

#[test]
fn a_damaged_bundle_is_named() {
    strict(NOW);
    same(
        "notion-no-title",
        &[
            (
                "imports/notion/manifest.json",
                r#"{"counts": {"pages": 1, "jobs": 2, "flashcards": 2, "plan": 1, "skills": 2, "stories": 1, "past_job": 0}}"#,
            ),
            (
                "imports/notion/jobs.json",
                r#"[{"id": "j1", "title": "Examplecorp: engineer"}, {"id": "j2"}]"#,
            ),
        ],
    );
    same(
        "notion-row-not-a-map",
        &[("imports/notion/jobs.json", r#"["engineer"]"#)],
    );
    same(
        "notion-no-counts",
        &[("imports/notion/manifest.json", r#"{"counts": {}}"#)],
    );
    same(
        "notion-manifest-list",
        &[("imports/notion/manifest.json", "[]")],
    );
    same(
        "notion-wrong-count",
        &[(
            "imports/notion/manifest.json",
            r#"{"counts": {"pages": 1, "jobs": 99, "flashcards": 2, "plan": 1, "skills": 2, "stories": 1, "past_job": 0}}"#,
        )],
    );
    same(
        "notion-missing-file",
        &[(
            "imports/notion/manifest.json",
            r#"{"counts": {"pages": 1, "jobs": 1, "flashcards": 2, "plan": 1, "skills": 2, "stories": 1, "past_job": 4}}"#,
        )],
    );
    same(
        "notion-not-a-list",
        &[("imports/notion/jobs.json", r#"{"id": "j1"}"#)],
    );
}
