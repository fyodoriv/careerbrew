//! Native probes for effects the CLI recorder cannot observe directly.
mod port_home;

use careerbrew_day::inbox::{agent_task_item, offer};
use careerbrew_vault::canon::Canon;
use port_home::Home;
use serde_json::{json, Value};
use std::fs;

const NOW: &str = "2026-10-20T09:00:00+00:00";
const QUESTIONS: &str = "day/work-2026-10-20.json";

fn question(home: &Home, recheck: &str) {
    home.write(
        QUESTIONS,
        &json!({"day":"2026-10-20","rows":[],"handled":{},"questions":[{
            "id":"q-synthetic","step":"/careerbrew","text":"Synthetic confidential question",
            "options":[],"pick":"","createdAt":"2026-10-20T08:00:00+00:00","recheck":recheck,
            "source":"agent","closed":"","closedAt":""
        }]})
        .to_string(),
    );
}

fn recheck(home: &Home, env: &[(&str, &str)]) -> Value {
    let (code, output, err) = home.run_with(NOW, env, &["day", "question", "recheck", "--json"]);
    assert_eq!(code, 0, "{output}{err}");
    assert!(
        err.is_empty() && !output.contains("Synthetic confidential question"),
        "{output}{err}"
    );
    let answer: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(answer["checked"], 1);
    answer
}

#[test]
fn legacy_question_probes_receive_literal_arguments_and_close_only_on_one() {
    for (exit, bucket) in [(0, "ask"), (1, "dropped")] {
        let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
        let probe = home.base.join("probe");
        let called = home.base.join("called");
        fs::write(&probe, format!(
            "[ \"$#\" = 4 ] && [ \"$2\" = 'two words' ] && [ \"$3\" = '>' ] && [ \"$4\" = not-a-shell ] || exit 7\nprintf called >> \"$1\"\nexit {exit}\n"
        )).unwrap();
        question(
            &home,
            &format!(
                "/bin/sh '{}' '{}' 'two words' > not-a-shell",
                probe.display(),
                called.display()
            ),
        );
        let before = home.read(QUESTIONS);
        let answer = recheck(&home, &[]);
        assert_eq!(fs::read_to_string(&called).unwrap(), "called");
        assert_eq!(answer[bucket][0]["id"], "q-synthetic");
        if exit == 0 {
            assert_eq!(answer[bucket][0]["state"], "open");
            assert_eq!(answer[bucket][0]["recheck"], "command");
            assert_eq!(home.read(QUESTIONS), before);
        } else {
            assert_eq!(answer[bucket][0]["why"], "recheck: closed (exit 1)");
            assert_ne!(home.read(QUESTIONS), before);
        }
    }
}

#[test]
fn a_task_offer_keeps_its_identity_and_does_not_reopen_a_decision() {
    let (id, item) = agent_task_item("t160", "Synthetic first title", "First reason").unwrap();
    let (first, status) = offer(&[], &item, &id, NOW.into()).unwrap();
    assert_eq!(status, "new");
    let (same, item) = agent_task_item("t160", "Synthetic revised title", "New reason").unwrap();
    assert_eq!(same, id);
    let later = "2026-10-21T09:00:00+00:00";
    let (revised, status) = offer(&first, &item, &id, later.into()).unwrap();
    assert_eq!(status, "updated");
    let Canon::Map(row) = &revised[0] else {
        panic!("expected an inbox row");
    };
    let field = |name: &str| {
        row.iter()
            .find(|(key, _)| key == &Canon::Str(name.into()))
            .unwrap()
            .1
            .clone()
    };
    assert_eq!(field("created_at"), Canon::Str(NOW.into()));
    assert_eq!(field("id"), Canon::Str(id.clone()));
    let wire = careerbrew_day::inbox::inbox_json(&revised).unwrap();
    assert!(wire.contains("Synthetic revised title") && wire.contains("New reason"));
    assert!(!wire.contains("Synthetic first title"));
    for decision in ["accepted", "dismissed"] {
        let mut decided = row.clone();
        decided
            .iter_mut()
            .find(|(key, _)| key == &Canon::Str("status".into()))
            .unwrap()
            .1 = Canon::Str(decision.into());
        let decided = [Canon::Map(decided)];
        let (offered, status) = offer(&decided, &item, &id, later.into()).unwrap();
        assert_eq!(status, "decided");
        assert_eq!(offered, decided);
    }
}

#[test]
fn an_absent_document_alias_can_read_or_stamp_only_its_saved_document() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let documents = home.base.join("documents");
    fs::create_dir(&documents).unwrap();
    let actual = documents.join("notes.md");
    fs::write(&actual, "# Synthetic fixture\n").unwrap();
    let link = home.base.join("shortcut");
    std::os::unix::fs::symlink(&documents, &link).unwrap();
    let alias = link.join("notes.md");
    let alias = alias.to_str().unwrap();
    home.ok(NOW, &["work", "project", "add", "billing"]);
    home.ok(NOW, &["work", "project", "source", "billing", "doc", alias]);
    let saved = home.data.join("work/projects.yaml");
    let snapshot = || {
        (
            fs::read(&saved).unwrap(),
            fs::metadata(&saved).unwrap().modified().unwrap(),
        )
    };
    assert!(home
        .read("work/projects.yaml")
        .contains(actual.to_str().unwrap()));
    fs::remove_file(&actual).unwrap();
    let before = snapshot();
    let out = home.ok(
        NOW,
        &["work", "project", "check", "billing", alias, "--since"],
    );
    assert!(out.contains("never read"), "{out}");
    assert_eq!(snapshot(), before);
    let unrelated = link.join("unrelated.md");
    let (code, out, err) = home.run(
        NOW,
        &[
            "work",
            "project",
            "check",
            "billing",
            unrelated.to_str().unwrap(),
            "--status",
            "Must not stamp",
        ],
    );
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.contains("has no source"), "{out}");
    assert_eq!(snapshot(), before);
    home.ok(NOW, &["work", "project", "reference", "billing", alias]);
    let tagged = home.read("work/projects.yaml");
    assert!(tagged.contains("reference: true") && tagged.contains("checked_at: null"));
    home.ok(
        NOW,
        &[
            "work", "project", "check", "billing", alias, "--status", "Reviewed",
        ],
    );
    let updated = home.read("work/projects.yaml");
    assert!(updated.contains("status: Reviewed") && !updated.contains("checked_at: null"));
    assert_eq!(updated.matches("kind: doc").count(), 1);
}
