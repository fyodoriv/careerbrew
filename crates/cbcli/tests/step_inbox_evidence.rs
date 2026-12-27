//! `day inbox` with an evidence row that Python reads no signal from (#2523):
//! no text `kind`, or a `pr` or `jira` row whose `id` is not in that form.
//! An agent's ask makes the inbox read the signals. Each case compares the
//! native answer with Python's recorded one.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-11-20T09:00:00+00:00";
const PLAIN: (&str, &str) = (".plaintext", "");
const ASK: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t1\n  title: Merge sample/demo#7 and close ABC-7\n  status: proposed\n  source: agent\n  why: sample\n",
);

fn same(id: &'static str, evidence: &'static str) {
    strict(NOW);
    let files = vec![PLAIN, ASK, ("work/evidence.jsonl", evidence)];
    let mut home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: Box::leak(files.into_boxed_slice()),
    });
    // The console script must run the binary built here, not an older one.
    native_checkout(&mut home);
    assert_same(&home, &["day", "inbox"], true, id);
}

#[test]
fn an_evidence_row_with_no_text_kind_gives_no_signal() {
    same(
        "evidence-no-kind",
        concat!(
            r#"{"id": "pr:sample/demo#7", "state": "merged", "title": "No kind", "at": "2026-11-19T09:00:00+00:00", "tags": []}"#,
            "\n",
            r#"{"id": "x:2", "kind": null, "title": "Null kind", "at": "2026-11-19T09:00:00+00:00", "tags": []}"#,
            "\n",
            r#"{"id": "x:3", "kind": 5, "title": "Number kind", "at": "2026-11-19T09:00:00+00:00", "tags": []}"#,
            "\n",
        ),
    );
}

#[test]
fn a_pr_row_with_another_id_gives_no_signal() {
    same(
        "evidence-pr-id",
        concat!(
            r#"{"id": "pr:7", "kind": "pr", "state": "merged", "title": "Short", "at": "2026-11-19T09:00:00+00:00", "tags": []}"#,
            "\n",
            r#"{"id": "sample/demo#7", "kind": "pr", "state": "merged", "title": "No prefix", "at": "2026-11-19T09:00:00+00:00", "tags": []}"#,
            "\n",
            r#"{"id": 7, "kind": "pr", "state": "merged", "title": "Number", "at": "2026-11-19T09:00:00+00:00", "tags": []}"#,
            "\n",
        ),
    );
}

#[test]
fn a_jira_row_with_another_id_gives_no_signal() {
    same(
        "evidence-jira-id",
        concat!(
            r#"{"id": "ABC-7", "kind": "jira", "title": "No prefix", "at": "2026-11-19T09:00:00+00:00", "tags": []}"#,
            "\n",
            r#"{"id": "jira:abc-7", "kind": "jira", "title": "Lower case", "at": "2026-11-19T09:00:00+00:00", "tags": []}"#,
            "\n",
            r#"{"kind": "jira", "title": "No id", "at": "2026-11-19T09:00:00+00:00", "tags": []}"#,
            "\n",
        ),
    );
}

/// Python's `$` also matches before a last line break, so these ids count.
#[test]
fn an_id_that_ends_with_a_line_break_still_gives_a_signal() {
    same(
        "evidence-line-break-id",
        concat!(
            r#"{"id": "pr:sample/demo#7\n", "kind": "pr", "state": "merged", "title": "Break", "at": "2026-11-19T09:00:00+00:00", "tags": []}"#,
            "\n",
            r#"{"id": "jira:ABC-7\n", "kind": "jira", "title": "Break", "at": "2026-11-19T09:00:00+00:00", "tags": []}"#,
            "\n",
        ),
    );
}

#[test]
fn github_delivery_matches_a_substring_or_a_map_key() {
    for (id, tags) in [
        ("github-text-tags", r#""other-delivery-event""#),
        ("github-map-tags", r#"{"delivery": false}"#),
    ] {
        let evidence = format!(
            r#"{{"id":"github:7","kind":"github","url":"https://example.invalid/sample/demo/pull/7","title":"Synthetic","at":"2026-11-19T09:00:00+00:00","tags":{tags}}}"#
        );
        same(id, Box::leak(evidence.into_boxed_str()));
    }
}

#[test]
fn ladder_and_evidence_tags_change_the_saved_promotion_goal() {
    strict(NOW);
    for (id, wanted, actual) in [
        (
            "ladder-map-keys",
            "{delivery: false}",
            r#"{"delivery":false}"#,
        ),
        ("ladder-text-letters", "xz", r#""xy""#),
    ] {
        // With no match, Delivery outranks Mentoring. One match closes it.
        let ladder = format!(
            "id: sample\nlevels: [senior]\ncompetencies:
- id: delivery
  name: Delivery
  weight: 2
  signals:
    tags: {wanted}
  expect: {{senior: 1}}
- id: mentoring
  name: Mentoring
  weight: 1
  signals: {{tags: [coaching]}}
  expect: {{senior: 1}}
"
        );
        let evidence = format!(
            r#"{{"id":"github:7","kind":"github","title":"Synthetic","at":"2026-11-19T09:00:00+00:00","tags":{actual}}}"#
        );
        let files = vec![
            PLAIN,
            ("settings.yaml", "ladder: sample\ntarget_level: senior\n"),
            ("ladders/sample.yaml", Box::leak(ladder.into_boxed_str())),
            ("work/evidence.jsonl", Box::leak(evidence.into_boxed_str())),
        ];
        let mut home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: Box::leak(files.into_boxed_slice()),
        });
        native_checkout(&mut home);
        assert_same(&home, &["day", "inbox"], true, id);
        let inbox = std::fs::read_to_string(home.data.join("day/inbox.json")).unwrap();
        assert!(inbox.contains("Close the Mentoring gap"), "{id}: {inbox}");
        assert!(!inbox.contains("Close the Delivery gap"), "{id}: {inbox}");
    }
}
