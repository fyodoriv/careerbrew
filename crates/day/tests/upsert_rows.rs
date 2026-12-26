//! A re-collected row with the same id replaces its stored copy
//! (`test_issue_73.py`, #2088). Synthetic data only.

use careerbrew_day::results::VERSION_FIELDS;
use careerbrew_setup::value::to_canon;
use careerbrew_vault::atomic::StoreError;
use careerbrew_vault::store::Store;
use serde_json::{json, Value};
use std::path::Path;

fn key(_: bool) -> Result<String, StoreError> {
    unreachable!("a plaintext store asks for no key")
}

fn upsert(root: &Path, rows: &[Value]) -> (usize, usize) {
    let rows: Vec<_> = rows.iter().map(to_canon).collect();
    Store::new(root, false, &key)
        .upsert_jsonl(&root.join("day/rows.jsonl"), &rows, VERSION_FIELDS)
        .unwrap()
}

fn stored(root: &Path) -> Vec<(String, String, String)> {
    std::fs::read_to_string(root.join("day/rows.jsonl"))
        .unwrap()
        .lines()
        .map(|line| {
            let row: Value = serde_json::from_str(line).unwrap();
            let text = |key: &str| row[key].as_str().unwrap().to_owned();
            (text("id"), text("kind"), text("title"))
        })
        .collect()
}

fn row(id: &str, kind: &str, title: &str) -> Value {
    json!({"id": id, "at": "2026-10-16T11:00:00+00:00", "kind": kind, "title": title, "source": "evidence", "origin": "user"})
}

fn want(rows: &[(&str, &str, &str)]) -> Vec<(String, String, String)> {
    rows.iter()
        .map(|(id, kind, title)| ((*id).to_owned(), (*kind).to_owned(), (*title).to_owned()))
        .collect()
}

#[test]
fn a_newer_kind_replaces_the_row_in_place_and_a_new_id_is_appended() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    upsert(
        root,
        &[row("a", "github", "one"), row("b", "external", "two")],
    );
    let got = upsert(root, &[row("b", "pr", "two"), row("c", "github", "three")]);
    assert_eq!(got.0 + got.1, 2);
    assert_eq!(
        stored(root),
        want(&[
            ("a", "github", "one"),
            ("b", "pr", "two"),
            ("c", "github", "three")
        ])
    );
}

#[test]
fn an_id_stored_twice_collapses_to_its_last_copy_once() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let lines: String = [
        row("a", "github", "old"),
        row("b", "external", "two"),
        row("a", "github", "new"),
    ]
    .iter()
    .map(|row| format!("{row}\n"))
    .collect();
    std::fs::create_dir_all(root.join("day")).unwrap();
    std::fs::write(root.join("day/rows.jsonl"), lines).unwrap();
    assert_eq!(upsert(root, &[]), (0, 1));
    assert_eq!(
        stored(root),
        want(&[("a", "github", "new"), ("b", "external", "two")])
    );
    assert_eq!(upsert(root, &[]), (0, 0));
    // A fix for an id stored twice replaces both copies with one row.
    let twice = format!(
        "{}\n{}\n",
        row("a", "github", "old"),
        row("a", "github", "old")
    );
    std::fs::write(root.join("day/rows.jsonl"), twice).unwrap();
    assert_eq!(upsert(root, &[row("a", "github", "fixed")]), (0, 1));
    assert_eq!(stored(root), want(&[("a", "github", "fixed")]));
}

#[test]
fn two_writers_lose_no_row() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::thread::scope(|scope| {
        for who in ["a", "b"] {
            scope.spawn(move || {
                for n in 0..60 {
                    upsert(
                        root,
                        &[
                            row(&format!("{who}:{n}"), "commit", "t"),
                            row("shared", "commit", &format!("{who} {n}")),
                        ],
                    );
                }
            });
        }
    });
    let mut ids: Vec<String> = stored(root).into_iter().map(|row| row.0).collect();
    assert_eq!(ids.len(), 121, "{ids:?}");
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 121);
}

#[test]
fn a_day_result_with_a_new_title_counts_once_and_the_same_row_counts_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join(".plaintext"), "").unwrap();
    // Only this test of the file reads the environment.
    std::env::set_var("HOME", root);
    std::env::set_var("CAREERBREW_HOME", root);
    let day = chrono::NaiveDate::from_ymd_opt(2026, 10, 16).unwrap();
    let append = |title: &str| {
        careerbrew_day::results::append(root, &[row("pr:1", "pr", title)], day).unwrap()
    };
    assert_eq!(append("Reviewed 3 pull requests"), 1);
    assert_eq!(append("Reviewed 4 pull requests"), 1);
    assert_eq!(append("Reviewed 4 pull requests"), 0);
    let titles: Vec<_> = careerbrew_day::results::load(root, day)
        .unwrap()
        .iter()
        .map(|row| careerbrew_feed::text(careerbrew_feed::field(row, "title")))
        .collect();
    assert_eq!(titles, ["Reviewed 4 pull requests"]);
}
