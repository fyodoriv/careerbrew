//! Feed imports check sent messages against the saved project mapping.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_vault::{canon::Canon, pyyaml_read::read};
use common::*;
use serde_json::json;
use std::fs;

const PROJECTS: &str = "work/projects.yaml";
const EVENT: &str = r#"{"id":"sample:sent","at":"2026-11-20T08:00:00Z","source":"chat","actor":"me","kind":"message","title":"Sent","text":"I will send the draft tomorrow"}
"#;

fn home(yaml: &str) -> Home {
    strict("2026-11-20T09:00:00+00:00");
    let h = oracle::prepare_setup(&Setup {
        id: "feed-project-yaml",
        cli: &[],
        files: &[(".plaintext", ""), ("in/events.jsonl", EVENT)],
    });
    let path = h._dir.path().join("snap/data").join(PROJECTS);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, yaml).unwrap();
    h
}

#[test]
fn quoted_empty_scalars_keep_their_tag() {
    assert_eq!(
        read("[!!str \"\", !!null '']").unwrap(),
        Canon::List(vec![Canon::Str(String::new()), Canon::Null])
    );
}

#[test]
fn adding_a_promise_preserves_distinct_yaml_keys() {
    fn records(yaml: &str) -> Vec<(Canon, Canon)> {
        let Canon::Map(document) = read(yaml).unwrap() else {
            panic!("missing document")
        };
        let Some((Canon::Str(key), Canon::Map(records))) = document.into_iter().next() else {
            panic!("missing projects")
        };
        assert_eq!(key, "projects");
        records
    }
    for yaml in [
        "projects: {null: {title: A}, 'null': {title: B}}\n",
        "projects: {'null': {title: B}, null: {title: A}}\n",
        "projects: {null: {title: A}, 7: {title: B}, '7': {title: C}}\n",
    ] {
        let h = home(yaml);
        let path = h.data.join("in/events.jsonl");
        let got = observe(
            &h,
            &["work", "feed", "add", path.to_str().unwrap()],
            &Side::Native,
        );
        assert_eq!(got.code, Some(0), "{got:?}");
        let mut saved = records(&fs::read_to_string(h.data.join(PROJECTS)).unwrap());
        let (name, promise) = saved.pop().expect("new promise");
        assert_eq!(
            name,
            Canon::Str(careerbrew_projects::promises::name_for("sample:sent"))
        );
        assert_eq!(
            careerbrew_setup::value::from_canon(&promise)["kind"],
            "promise"
        );
        assert_eq!(saved, records(yaml));
    }
}

#[test]
fn imports_recognize_existing_promises() {
    let name = careerbrew_projects::promises::name_for("sample:sent");
    for (label, yaml) in [
        ("merge", "base: &base {PROMISE: {kind: promise}}\nprojects:\n  <<: *base\n"),
        ("merge sequence", "projects:\n  <<: [{PROMISE: {}}, {other: {}}]\n"),
        ("repeated merge", "projects:\n  <<: {other: {}}\n  <<: {PROMISE: {}}\n"),
        ("alias", "saved: &saved {PROMISE: {kind: promise}}\nprojects: *saved\n"),
        ("tagged map", "projects: !!map {PROMISE: !!map {tasks: !!seq []}}\n"),
        ("tagged scalars", "projects:\n  PROMISE: {stale_after_days: !!int '7', title: !!str true, flag: !!bool false, weight: !!float '2.5', note: !!null ''}\n"),
        ("empty tagged string", "projects: {PROMISE: {title: !!str \"\"}}\n"),
        ("null key", "other: {null: true}\nprojects: {PROMISE: {}}\n"),
        ("quoted tab", "projects: {PROMISE: {title: \"tab\tkept\"}}\n"),
    ] {
        let yaml = yaml.replace("PROMISE", &name);
        let h = home(&yaml);
        let path = h.data.join("in/events.jsonl");
        let args = ["work","feed","add",path.to_str().unwrap()];
        let (got, _) = oracle::compare_live(&h, &args, true, label);
        assert_eq!(got.code, Some(0), "{label}: {got:?}");
        assert!(!got.events.iter().any(|s| s.contains("work.promise")), "{label}: {got:?}");
        assert_eq!(fs::read_to_string(h.data.join(PROJECTS)).unwrap(), yaml);
    }
}

#[test]
fn project_list_uses_the_same_merged_records() {
    let h = home("base: &base {title: Draft, tasks: !!seq [], sources: []}\nprojects:\n  draft:\n    <<: *base\n");
    let (got, _) = oracle::compare_live(
        &h,
        &["work", "project", "list", "--json"],
        true,
        "merged project",
    );
    assert_eq!(got.code, Some(0), "{got:?}");
    assert!(got.stdout.contains("draft"), "{got:?}");
}

#[test]
fn a_new_promise_preserves_the_merged_project() {
    let h = home("defaults: &fields {title: Draft, stale_after_days: !!int '7'}\nprojects:\n  draft:\n    <<: *fields\n    title: Review\n");
    let path = h.data.join("in/events.jsonl");
    let args = ["work", "feed", "add", path.to_str().unwrap()];
    let run = |side| {
        let mut seen = observe(&h, &args, side);
        assert_eq!(seen.code, Some(0), "{seen:?}");
        seen.files.retain(|s| !s.starts_with("work/projects.yaml "));
        let saved = fs::read_to_string(h.data.join(PROJECTS)).unwrap();
        let id = saved
            .lines()
            .find_map(|s| s.trim_start().strip_prefix("incarnation_id: "))
            .unwrap();
        assert_eq!(id.trim_matches('\'').len(), 32);
        // The generated incarnation is the only random field.
        json!([oracle::result(&seen), saved.replace(id, "<id>")])
    };
    let expected = oracle::answer("merged-project", oracle::start(&h, &args), || {
        run(&Side::Python)
    });
    assert_eq!(run(&Side::Native), expected);
}
