// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! Parity cases for the rust-06 native handlers: `"sync.export"`,
//! `"sync.import"`, plus recovery checks for both historical backup writers.
//!
//! The recorder compares stdout, exit codes, files and events with Python.
//! The replay uses synthetic homes and checks native output against the
//! saved answers, including the plaintext inside synthetic bundles.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, prepare_setup};
use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;

const NOW: &str = "2026-11-20T09:00:00+00:00";

const SETTINGS: &str =
    "ladder: synthetic-ladder\ntarget_level: 4\ntheme: dark\nnote: synthetic text\n";

fn score_home(role: &str) -> Home {
    let h = prepare_step(
        &Setup {
            id: "scores",
            cli: &[],
            files: &[],
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    );
    std::fs::create_dir_all(h.data.join("teach")).unwrap();
    std::fs::write(h.data.join("machine.yaml"), format!("role: {role}\n")).unwrap();
    h
}

fn score_cli(h: &Home, args: &[&str], code: i32) -> String {
    let out = native_command(h, args).output().unwrap();
    assert_eq!(out.status.code(), Some(code), "{args:?} {out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    let mut words = args.to_vec();
    if words.first() == Some(&"sync") {
        *words.last_mut().unwrap() = "scores.enc";
    }
    println!("careerbrew {}\n{}", words.join(" "), text);
    text
}

#[test]
fn scores_requires_exact_spelling_and_never_echoes_attached_values() {
    strict(NOW);
    for role in ["personal", "corporate"] {
        let h = score_home(role);
        for action in ["export", "import"] {
            let run = |flag: &str| {
                native_command(&h, &["sync", action, flag, "scores.enc"])
                    .output()
                    .unwrap()
            };
            let short = run("--s");
            let control = run("--z");
            assert_eq!(short.status.code(), Some(2));
            assert_eq!(short.stdout, control.stdout);
            let legacy = String::from_utf8(control.stderr).unwrap();
            assert!(legacy.ends_with("unrecognized arguments: --z\n"));
            assert_eq!(
                String::from_utf8(short.stderr).unwrap(),
                legacy.replace("--z\n", "--s\n")
            );
            for attached in [
                run("--scores=mockco"),
                native_command(&h, &["sync", "--unknown", action, "--scores=mockco"])
                    .output()
                    .unwrap(),
                native_command(&h, &["sync", action, "--scores=mockco"])
                    .output()
                    .unwrap(),
            ] {
                assert_eq!(attached.status.code(), Some(2));
                assert!(attached.stdout.is_empty());
                assert_eq!(
                    String::from_utf8(attached.stderr).unwrap(),
                    format!("usage: careerbrew sync {action} --scores <file>\n")
                );
            }
        }
    }
}

fn score_pair(a: &Home, b: &Home) -> String {
    let key =
        careerbrew_vault::sync::pair_init(&a.home.join(".config/careerbrew/pair.key"), &a.data)
            .unwrap();
    careerbrew_vault::sync::pair_join(&b.home.join(".config/careerbrew/pair.key"), &b.data, &key)
        .unwrap();
    key
}

#[test]
fn score_transfer_is_closed_in_both_directions() {
    strict(NOW);
    let a = score_home("corporate");
    let b = score_home("personal");
    let path = bundle(&a);
    let export = ["sync", "export", "--scores", &path];
    let import = ["sync", "import", "--scores", &path];
    assert!(score_cli(&a, &export, 2).contains("careerbrew pair init"));
    let key = score_pair(&a, &b);
    let inside = a.data.join("scores.enc");
    score_cli(
        &a,
        &["sync", "export", "--scores", inside.to_str().unwrap()],
        2,
    );
    assert!(!inside.exists());
    std::fs::write(
        a.data.join("teach/state.json"),
        r#"{"confirmed_patterns":["mockco","prompts and context"],"project":"mockco"}"#,
    )
    .unwrap();
    score_cli(&a, &["sync", "export", &path], 2);
    score_cli(&a, &export, 0);
    let raw = std::fs::read(&path).unwrap();
    let private_copy = b.data.join("scores.enc");
    std::fs::write(&private_copy, &raw).unwrap();
    score_cli(
        &b,
        &["sync", "import", "--scores", private_copy.to_str().unwrap()],
        2,
    );
    assert!(!b.data.join("teach/lesson-scores.json").exists());
    score_cli(&a, &export, 2);
    assert_eq!(std::fs::read(&path).unwrap(), raw);
    let plain = open_bundle(&a, &path);
    assert!(!std::str::from_utf8(&plain).unwrap().contains("mockco"));
    let file: Value = serde_json::from_slice(&plain).unwrap();
    assert_eq!(file.as_object().unwrap().len(), 5);
    assert_eq!(file["kind"], "lesson-scores");
    assert_eq!(file["version"], 1);
    assert_eq!(file["id"].as_str().unwrap().len(), 16);
    assert_eq!(file["made"], "2026-11-20");
    let rows = file["rows"].as_array().unwrap();
    let topics = careerbrew_vault::lesson_scores::topics().unwrap();
    assert_eq!(rows.len(), topics.len());
    for (row, t) in rows.iter().zip(topics) {
        assert_eq!(
            *row,
            json!({"topic":t.id,"score":if t.id=="context"{100}else{0},"next":null})
        );
    }
    score_cli(&b, &["sync", "import", &path], 2);
    let record = b.data.join("teach/lesson-scores.json");
    let put = |value: &Value, key: &str| {
        let sealed = careerbrew_vault::seal(key, &serde_json::to_vec(value).unwrap()).unwrap();
        std::fs::write(&path, &sealed[careerbrew_vault::MAGIC.len()..]).unwrap();
    };
    for (pointer, field, value) in [
        ("", "note", json!("mockco")),
        ("/rows/0", "note", json!("mockco")),
        ("/rows/0", "topic", json!("mockco")),
        ("/rows/0", "score", json!(101)),
        ("/rows/0", "score", json!(-1)),
        ("/rows/0", "score", json!("100")),
        ("/rows/0", "next", json!(NOW)),
        ("", "version", json!(2)),
    ] {
        let mut bad = file.clone();
        bad.pointer_mut(pointer).unwrap()[field] = value;
        put(&bad, &key);
        score_cli(&b, &import, 2);
        assert!(!record.exists());
    }
    std::fs::write(&path, &raw).unwrap();
    score_cli(&b, &import, 0);
    let saved = std::fs::read(&record).unwrap();
    assert!(saved.starts_with(careerbrew_vault::MAGIC));
    std::fs::write(&path, &raw[..raw.len() / 2]).unwrap();
    assert_eq!(
        score_cli(&b, &import, 2),
        "error: Check the pairing key and copy the complete score file again.\n"
    );
    assert_eq!(std::fs::read(&record).unwrap(), saved);
    let other = score_home("personal");
    put(
        &file,
        &careerbrew_vault::sync::pair_init(&other.home.join("other.key"), &other.data).unwrap(),
    );
    score_cli(&b, &import, 2);
    assert_eq!(std::fs::read(&record).unwrap(), saved);
    put(&json!({"from":"personal","payload":{"settings":{}}}), &key);
    score_cli(&a, &import, 2);
    put(&json!({"from":"corporate","payload":{"settings":{}}}), &key);
    assert!(score_cli(&b, &["sync", "import", &path], 2).contains("corporate data stays"));
    let reverse = bundle(&b);
    score_cli(&b, &["sync", "export", "--scores", &reverse], 0);
    score_cli(&a, &["sync", "import", "--scores", &reverse], 0);
}
#[test]
fn imported_mastery_skips_the_first_lesson_until_undo() {
    strict(NOW);
    let a = score_home("personal");
    let b = score_home("corporate");
    score_pair(&a, &b);
    std::fs::write(
        b.data.join("settings.yaml"),
        "timezone: UTC\ncards_new_per_day: 0\n",
    )
    .unwrap();
    std::fs::write(b.data.join("goals.yaml"),"queue:\n- id: ai\n  kind: learn\n  title: Learn AI\n  topics: [ai engineering]\n  minutes_per_day: 60\n").unwrap();
    let next = || -> Value {
        let mut step: Value =
            serde_json::from_str(&score_cli(&b, &["teach", "next", "--json"], 0)).unwrap();
        // Each call starts a new wall-clock timer, even for the same lesson.
        step.as_object_mut().unwrap().remove("started");
        step
    };
    let measure = || -> Value {
        let out = native_command(&b, &["work", "measure", "--step", "12", "--json"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let before = next();
    assert_eq!(before["kind"], "lesson");
    let pattern = before["pattern"].as_str().unwrap();
    let state = a.data.join("teach/state.json");
    std::fs::write(&state, json!({"confirmed_patterns":[pattern]}).to_string()).unwrap();
    let path = bundle(&b);
    let receive = || score_cli(&b, &["sync", "import", "--scores", &path], 0);
    let send = || score_cli(&a, &["sync", "export", "--scores", &path], 0);
    let missing = measure();
    assert!(missing["score_files"].is_null() && missing["taught_twice"].is_null());
    send();
    receive();
    let after = next();
    assert_eq!(after["kind"], "lesson");
    assert_ne!(after["pattern"], before["pattern"]);
    let record = b.data.join("teach/lesson-scores.json");
    std::fs::remove_file(&record).unwrap();
    assert_eq!(next(), before);
    receive();
    let log = b.data.join("teach/steps.jsonl");
    std::fs::write(
        &log,
        json!({"kind":"lesson","ref":pattern,"at":NOW,"outcome":"confirmed","seconds":10})
            .to_string(),
    )
    .unwrap();
    receive();
    let report = measure();
    assert_eq!(report["score_files"], 1);
    assert_eq!(report["taught_twice"], 1);
    strict("2026-12-17T09:00:00+00:00");
    assert_eq!(measure()["taught_twice"], 1);
    strict("2026-12-18T09:00:00+00:00");
    let expired = measure();
    assert_eq!(expired["score_files"], 0);
    assert_eq!(expired["taught_twice"], 0);
    strict(NOW);
    std::fs::remove_file(&record).unwrap();
    receive();
    assert_eq!(measure()["taught_twice"], 0);
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&state, "{}").unwrap();
    send();
    receive();
    assert_eq!(measure()["score_files"], 2);
    assert_eq!(next()["pattern"], before["pattern"]);
    std::fs::write(&log, "{}").unwrap();
    let missing_kind = measure();
    assert!(missing_kind["score_files"].is_null() && missing_kind["taught_twice"].is_null());
    for outcome in [Value::Null, json!(false), json!("")] {
        std::fs::write(
            &log,
            json!({"kind":"lesson","ref":pattern,"at":NOW,"outcome":outcome}).to_string(),
        )
        .unwrap();
        let unknown = measure();
        assert!(unknown["taught_twice"].is_null());
        assert!(unknown["taught_twice_reason"]
            .as_str()
            .unwrap()
            .contains("lesson record"));
    }
    std::fs::write(
        &log,
        json!({"kind":"lesson","ref":pattern,"at":NOW,"outcome":"confirmed"}).to_string(),
    )
    .unwrap();
    assert_eq!(measure()["taught_twice"], 0);
    std::fs::write(&record, "{").unwrap();
    let broken = measure();
    for key in ["taught_twice", "score_files"] {
        assert!(broken[key].is_null());
        assert!(broken[format!("{key}_reason")]
            .as_str()
            .unwrap()
            .contains("record"));
    }
}

#[test]
fn daily_undo_takes_effect_on_the_next_day_and_damage_keeps_teaching() {
    strict(NOW);
    let a = score_home("personal");
    let b = score_home("corporate");
    score_pair(&a, &b);
    std::fs::write(
        b.data.join("settings.yaml"),
        "timezone: UTC\ncards_new_per_day: 0\ndaily_lesson: true\n",
    )
    .unwrap();
    std::fs::write(b.data.join("goals.yaml"), "queue:\n- {id: ai, kind: learn, title: Learn AI, topics: [ai engineering], minutes_per_day: 60}\n").unwrap();
    let daily = || -> Value {
        serde_json::from_str(&score_cli(&b, &["teach", "next", "--daily", "--json"], 0)).unwrap()
    };
    let next = || -> Value {
        serde_json::from_str(&score_cli(&b, &["teach", "next", "--json"], 0)).unwrap()
    };
    let first = next();
    std::fs::write(
        a.data.join("teach/state.json"),
        json!({"confirmed_patterns":[first["pattern"]]}).to_string(),
    )
    .unwrap();
    let path = bundle(&a);
    score_cli(&a, &["sync", "export", "--scores", &path], 0);
    score_cli(&b, &["sync", "import", "--scores", &path], 0);
    let kept = daily();
    assert_eq!(kept["kind"], "lesson");
    assert_ne!(kept["ref"], first["pattern"]);
    let record = b.data.join("teach/lesson-scores.json");
    std::fs::remove_file(&record).unwrap();
    assert_eq!(next()["pattern"], first["pattern"]);
    assert_eq!(daily(), kept);
    strict("2026-11-21T09:00:00+00:00");
    assert_eq!(daily()["ref"], first["pattern"]);
    std::fs::write(&record, "{").unwrap();
    for pick in [next(), daily()] {
        assert_eq!(pick["kind"], "lesson");
        assert_eq!(
            pick.get("pattern").unwrap_or(&pick["ref"]),
            &first["pattern"]
        );
        let why = pick["why"].as_str().unwrap();
        assert_eq!(why.matches("teach/lesson-scores.json").count(), 1);
        assert!(why.contains("careerbrew sync import --scores <file>"));
        assert!(!why.contains(&b.home.display().to_string()));
    }
    std::fs::remove_file(&record).unwrap();
    assert_eq!(daily()["why"], kept["why"]);
}
#[test]
fn sealed_scores_without_a_key_leave_the_local_daily_pick_unsaved() {
    let pick = daily_pick_without_key();
    assert_unsaved(&pick);
}

fn assert_unsaved(pick: &Value) {
    assert_eq!(pick["unsaved"], true, "missing unsaved marker");
}

#[test]
#[should_panic(expected = "missing unsaved marker")]
fn daily_pick_without_the_unsaved_marker_fails_the_contract() {
    let mut pick = daily_pick_without_key();
    pick.as_object_mut().unwrap().remove("unsaved");
    assert_unsaved(&pick);
}

fn daily_pick_without_key() -> Value {
    strict(NOW);
    let a = score_home("personal");
    let b = score_home("corporate");
    score_pair(&a, &b);
    let path = bundle(&a);
    score_cli(&a, &["sync", "export", "--scores", &path], 0);
    score_cli(&b, &["sync", "import", "--scores", &path], 0);
    std::fs::write(
        b.data.join("settings.yaml"),
        "timezone: UTC\ncards_new_per_day: 0\ndaily_lesson: true\n",
    )
    .unwrap();
    std::fs::write(b.data.join("goals.yaml"), "queue:\n- {id: ai, kind: learn, title: Learn AI, topics: [ai engineering], minutes_per_day: 60}\n").unwrap();
    std::fs::remove_file(&b.key).unwrap();
    let args = ["teach", "next", "--daily", "--json"];
    let pick: Value = serde_json::from_str(&score_cli(&b, &args, 0)).unwrap();
    assert_eq!(pick["kind"], "lesson");
    let empty = tempfile::tempdir().unwrap();
    let out = native_command(&b, &args)
        .env("CAREERBREW_EXERCISES", empty.path())
        .output()
        .unwrap();
    assert!(out.status.success());
    let notice: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(notice["title"], "No lesson due today.");
    for item in [&pick, &notice] {
        assert!(item["why"].as_str().unwrap().contains(
            "Delete teach/lesson-scores.json and repeat careerbrew sync import --scores <file>"
        ));
    }
    assert!(!Path::new(&b.key).exists());
    assert!(!b.data.join("teach/daily.json").exists());
    pick
}

#[test]
fn imported_zero_keeps_new_cards_for_a_locally_confirmed_lesson() {
    strict(NOW);
    let a = score_home("personal");
    let b = score_home("corporate");
    score_pair(&a, &b);
    std::fs::write(
        b.data.join("settings.yaml"),
        "timezone: UTC\ncards_new_per_day: 1\n",
    )
    .unwrap();
    std::fs::write(b.data.join("goals.yaml"), "queue:\n- {id: ai, kind: grow, title: Learn AI, topics: [ai engineering], minutes_per_day: 60}\n").unwrap();
    std::fs::write(
        b.data.join("teach/state.json"),
        r#"{"confirmed_patterns":["python for ai work"]}"#,
    )
    .unwrap();
    std::fs::write(
        b.data.join("teach/steps.jsonl"),
        json!({"kind":"exercise","ref":"parse-jsonl-log","outcome":"pass","at":NOW,"seconds":10})
            .to_string(),
    )
    .unwrap();
    let next = || -> Value {
        serde_json::from_str(&score_cli(&b, &["teach", "next", "--json"], 0)).unwrap()
    };
    let local = next();
    assert_eq!(local["card"]["mode"], "new");
    let path = bundle(&a);
    score_cli(&a, &["sync", "export", "--scores", &path], 0);
    score_cli(&b, &["sync", "import", "--scores", &path], 0);
    assert_eq!(next()["card"]["id"], local["card"]["id"]);
}

#[test]
fn imported_scores_do_not_require_cards_for_goal_setup_or_approval() {
    strict(NOW);
    let a = score_home("personal");
    let b = score_home("personal");
    score_pair(&a, &b);
    let path = bundle(&a);
    score_cli(&a, &["sync", "export", "--scores", &path], 0);
    score_cli(&b, &["sync", "import", "--scores", &path], 0);
    std::fs::create_dir_all(b.data.join("tutor")).unwrap();
    std::fs::write(b.data.join("tutor/card-state.json"), "{").unwrap();
    std::fs::write(b.data.join("goals.yaml"), "queue: []\n").unwrap();
    let next = || -> Value {
        serde_json::from_str(&score_cli(&b, &["teach", "next", "--json"], 0)).unwrap()
    };
    assert_eq!(next()["kind"], "goal");
    std::fs::write(b.data.join("approvals.json"), r#"[{"id":"a1","title":"Synthetic ask","detail":"","by":"agent","at":"2026-11-20T08:00:00+00:00","status":"pending","note":""}]"#).unwrap();
    assert_eq!(next()["kind"], "approve");
}

#[test]
fn imported_zero_keeps_the_local_retry_and_exercise_review_day() {
    check_local_exercise_day(0);
}

#[test]
fn imported_fifty_keeps_the_local_retry_and_exercise_review_day() {
    check_local_exercise_day(50);
}

fn check_local_exercise_day(score: u8) {
    strict(NOW);
    let a = score_home("personal");
    let b = score_home("corporate");
    let key = score_pair(&a, &b);
    let path = bundle(&a);
    let file = json!({
        "kind":"lesson-scores", "version":1, "id":"0123456789abcdef", "made":"2026-11-20",
        "rows":[{"topic":"python", "score":score, "next":"2026-11-21"}]
    });
    let sealed = careerbrew_vault::seal(&key, &serde_json::to_vec(&file).unwrap()).unwrap();
    std::fs::write(&path, &sealed[careerbrew_vault::MAGIC.len()..]).unwrap();
    std::fs::write(
        b.data.join("settings.yaml"),
        "timezone: UTC\ncards_new_per_day: 0\n",
    )
    .unwrap();
    std::fs::write(b.data.join("goals.yaml"), "queue:\n- {id: ai, kind: grow, title: Learn AI, topics: [ai engineering], minutes_per_day: 60}\n").unwrap();
    score_cli(&b, &["sync", "import", "--scores", &path], 0);

    let exercise = "parse-jsonl-log";
    std::fs::create_dir_all(b.data.join("tutor")).unwrap();
    for (passed, at) in [
        (false, "2026-11-17T08:00:00+00:00"),
        (true, "2026-07-01T09:00:00+00:00"),
    ] {
        let attempt = json!({"exercise":exercise,"at":at,"correct":passed});
        std::fs::write(
            b.data.join("tutor/exercise-attempts.jsonl"),
            attempt.to_string(),
        )
        .unwrap();
        let pending = if passed { vec![] } else { vec![exercise] };
        std::fs::write(
            b.data.join("teach/state.json"),
            json!({"retry_later":pending}).to_string(),
        )
        .unwrap();
        let step: Value =
            serde_json::from_str(&score_cli(&b, &["teach", "next", "--json"], 0)).unwrap();
        assert_eq!(
            step["exercise"]["id"], exercise,
            "score={score}, passed={passed}"
        );
        assert_eq!(step["retry"], true);
    }
}

#[test]
fn later_card_day_wins_and_a_due_card_is_a_review() {
    strict(NOW);
    let a = score_home("personal");
    let b = score_home("corporate");
    score_pair(&a, &b);
    let schedule = |h: &Home, day: &str| {
        std::fs::create_dir_all(h.data.join("tutor")).unwrap();
        let state = json!({"kb-8e311336a457":{"card_id":1,"difficulty":6.4133,"due":format!("{day}T06:30:00+00:00"),"last_review":"2026-11-17T06:29:00+00:00","stability":0.212,"state":1,"step":0}});
        std::fs::write(h.data.join("tutor/card-state.json"), state.to_string()).unwrap();
        std::fs::write(
            h.data.join("settings.yaml"),
            "timezone: UTC\ncards_new_per_day: 0\n",
        )
        .unwrap();
    };
    schedule(&a, "2026-11-21");
    schedule(&b, "2026-11-19");
    std::fs::write(b.data.join("goals.yaml"),"queue:\n- {id: ai, kind: grow, title: Learn AI, topics: [ai engineering], minutes_per_day: 60}\n").unwrap();
    std::fs::write(
        a.data.join("teach/state.json"),
        r#"{"confirmed_patterns":["python for ai work"]}"#,
    )
    .unwrap();
    let path = bundle(&a);
    score_cli(&a, &["sync", "export", "--scores", &path], 0);
    let file: Value = serde_json::from_slice(&open_bundle(&a, &path)).unwrap();
    assert_eq!(file["rows"][0]["next"], "2026-11-21");
    score_cli(&b, &["sync", "import", "--scores", &path], 0);
    let next = || -> Value {
        serde_json::from_str(&score_cli(&b, &["teach", "next", "--json"], 0)).unwrap()
    };
    assert_ne!(next()["kind"], "card");
    strict("2026-11-21T09:00:00+00:00");
    assert_eq!(next()["card"]["mode"], "review");
    schedule(&b, "2026-11-22");
    assert_ne!(next()["kind"], "card");
    let attempts = b.data.join("tutor/exercise-attempts.jsonl");
    let exercise = "parse-jsonl-log";
    for passed in [false, true] {
        let row = json!({"exercise":exercise,"at":"2026-07-01T09:00:00+00:00","correct":passed});
        std::fs::write(&attempts, row.to_string()).unwrap();
        std::fs::write(
            b.data.join("teach/state.json"),
            json!({"retry_later":[exercise]}).to_string(),
        )
        .unwrap();
        // The local card is due tomorrow, later than the imported day.
        assert_ne!(next()["exercise"]["id"], exercise);
        schedule(&b, "2026-11-19");
        strict(NOW);
        // The imported day now wins over the local card.
        assert_ne!(next()["exercise"]["id"], exercise);
        std::fs::remove_file(b.data.join("tutor/card-state.json")).unwrap();
        strict("2026-11-21T09:00:00+00:00");
        assert_eq!(next()["exercise"]["id"], exercise);
        if !passed {
            // A failed due retry leaves the timer but still needs its next hint.
            let failed =
                json!({"exercise":exercise,"at":"2026-11-21T08:00:00+00:00","correct":false});
            std::fs::write(&attempts, format!("{row}\n{failed}\n")).unwrap();
            std::fs::write(
                b.data.join("teach/state.json"),
                json!({"retry_later":[],"retry_since":{(exercise):row["at"]}}).to_string(),
            )
            .unwrap();
            let retry = next();
            assert_eq!(retry["exercise"]["id"], exercise);
            assert_eq!(retry["attempts"], 2);
        }
        schedule(&b, "2026-11-22");
    }
    // A failed attempt today leaves this review open across an import.
    std::fs::write(b.data.join("teach/state.json"), "{}").unwrap();
    let passed = json!({"exercise":exercise,"at":"2026-07-01T09:00:00+00:00","correct":true});
    let open = json!({"exercise":exercise,"at":"2026-11-21T08:00:00+00:00","correct":false});
    std::fs::write(&attempts, format!("{passed}\n{open}\n")).unwrap();
    assert_eq!(next()["exercise"]["id"], exercise);
}
/// An absolute bundle path outside the data root, inside the scenario's
/// home (restored before every run).
fn bundle(home: &Home) -> String {
    home.home.join("bundle.enc").display().to_string()
}

fn export(home: &Home, file: &str, must_serve: bool) -> bool {
    assert_same(home, &["sync", "export", file], must_serve, "sync.export")
}

#[test]
fn sync_export_matches_python_in_a_paired_home() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-paired",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    assert!(export(&home, &bundle(&home), true));
}

#[test]
fn sync_export_matches_python_with_no_settings() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-no-settings",
        cli: &[&["machine", "set", "personal"], &["pair", "init"]],
        files: &[],
    });
    assert!(export(&home, &bundle(&home), true));
}

#[test]
fn sync_export_reads_sealed_settings() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-encrypted",
        cli: &[&["pair", "init"], &["data", "encrypt"]],
        files: &[(
            "settings.yaml",
            "target_level: 2\nladder: \"synthetic \\u00e9 ladder\"\ntimezone: Etc/UTC\n",
        )],
    });
    assert!(export(&home, &bundle(&home), true));
}

/// An unpaired home gets Python's answer natively. Every other error case
/// refuses before any write, and the console script then prints Python's
/// `error:` line.
#[test]
fn sync_export_answers_an_unpaired_home_and_refuses_the_other_errors() {
    strict(NOW);
    let unpaired = prepare_setup(&Setup {
        id: "sync-unpaired",
        cli: &[],
        files: &[("settings.yaml", SETTINGS)],
    });
    assert!(export(&unpaired, &bundle(&unpaired), true));
    let corporate = prepare_setup(&Setup {
        id: "sync-corporate",
        cli: &[&["pair", "init"], &["machine", "set", "corporate"]],
        files: &[],
    });
    assert!(export(&corporate, &bundle(&corporate), true));
    let paired = prepare_setup(&Setup {
        id: "sync-inside",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    let inside = paired.data.join("bundle.enc").display().to_string();
    assert!(export(&paired, &inside, true));
    // Preserve a saved JSON-compatible setting even if import would ignore it.
    let float = prepare_setup(&Setup {
        id: "sync-float",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", "target_level: 2.5\n")],
    });
    assert!(export(&float, &bundle(&float), true));
    let path = bundle(&float);
    let args = ["sync", "export", &path];
    let want = export_plaintext(&float, &args, &path);
    observe(&float, &args, &Side::Native);
    assert_eq!(open_bundle(&float, &path), want);
}

/// With terms to redact, the export line comes out as Python writes it.
#[test]
fn sync_export_redacts_as_python() {
    strict(NOW);
    let terms = prepare_setup(&Setup {
        id: "sync-terms",
        cli: &[&["pair", "init"]],
        files: &[("sensitive-terms.txt", "settings\npersonal\n")],
    });
    assert!(export(&terms, &bundle(&terms), true));
}

/// Open a synthetic bundle with the pairing key installed in this home.
fn open_bundle(home: &Home, path: &str) -> Vec<u8> {
    let key = std::fs::read_to_string(home.home.join(".config/careerbrew/pair.key")).unwrap();
    let canonical = key.trim().replace('+', "-").replace('/', "_");
    careerbrew_vault::backup::decrypt_archive(&std::fs::read(path).unwrap(), &canonical).unwrap()
}

fn probe(
    home: &Home,
    args: &[&str],
    extra: impl Into<Value>,
    run: impl FnOnce() -> Value,
) -> Value {
    let key = format!("transfer/{}", oracle::next_case());
    oracle::answer(&key, json!([oracle::start(home, args), extra.into()]), run)
}

fn python_answer(home: &Home, args: &[&str]) -> Observed {
    oracle::observed(probe(home, args, Value::Null, || {
        oracle::result(&observe(home, args, &Side::Python))
    }))
}

fn export_plaintext(home: &Home, args: &[&str], path: &str) -> Vec<u8> {
    let saved = probe(home, args, "bundle plaintext", || {
        let got = observe(home, args, &Side::Python);
        assert_eq!(got.code, Some(0), "{got:?}");
        json!(open_bundle(home, path))
    });
    serde_json::from_value(saved).unwrap()
}

#[test]
fn sync_export_bundle_plaintext_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-bundle",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    let path = bundle(&home);
    let args = ["sync", "export", path.as_str()];
    let want = export_plaintext(&home, &args, &path);
    let native = observe(&home, &args, &Side::Native);
    assert_eq!(native.code, Some(0));
    let got = open_bundle(&home, &path);
    assert_eq!(
        String::from_utf8(got).unwrap(),
        String::from_utf8(want).unwrap()
    );
    let mode = std::fs::metadata(Path::new(&path)).unwrap();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(mode.permissions().mode() & 0o777, 0o600);
}

#[test]
fn sync_export_updates_a_link_target_without_replacing_the_link() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "sync-linked-bundle",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    let saved = home._dir.path().join("snap/home");
    let target = home.home.join("bundle-target.enc");
    std::fs::write(saved.join("bundle-target.enc"), "old bundle").unwrap();
    symlink("bundle-target.enc", saved.join("bundle.enc")).unwrap();
    home.oracle_inputs
        .extend([saved.join("bundle.enc"), saved.join("bundle-target.enc")]);
    let path = bundle(&home);
    let run = |side| {
        let got = observe(&home, &["sync", "export", &path], side);
        assert_eq!(got.code, Some(0), "{got:?}");
        assert_eq!(
            std::fs::read_link(&path).unwrap(),
            Path::new("bundle-target.enc")
        );
        let mode = std::fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        json!([
            oracle::result(&got),
            open_bundle(&home, target.to_str().unwrap())
        ])
    };
    let want = probe(&home, &["sync", "export", &path], "linked output", || {
        run(&Side::Python)
    });
    assert_eq!(run(&Side::Native), want);

    let inside = home.data.join("must-stay-missing.enc");
    let saved_link = saved.join("bundle.enc");
    std::fs::remove_file(&saved_link).unwrap();
    symlink(&inside, &saved_link).unwrap();
    assert!(export(&home, &path, true));
    assert!(!inside.exists());
}

#[test]
fn sync_uses_a_standard_base64_key_saved_by_pair_join() {
    strict(NOW);
    let personal = prepare_setup(&Setup {
        id: "sync-standard-key-export",
        cli: &[],
        files: &[(
            "settings.yaml",
            "ladder: generic-swe\ntarget_level: senior\n",
        )],
    });
    let corporate = prepare_setup(&Setup {
        id: "sync-standard-key-import",
        cli: &[&["machine", "set", "corporate"]],
        files: &[(".plaintext", "")],
    });
    let key = format!("{}8=", "/".repeat(42));
    let join = |home: &Home, side| {
        let got = observe(home, &["pair", "join", &key], side);
        assert_eq!(got.code, Some(0), "{got:?}");
        let saved = std::fs::read_to_string(home.home.join(".config/careerbrew/pair.key")).unwrap();
        assert_eq!(saved.trim(), key);
        got
    };
    let path = bundle(&personal);
    let export = |side| {
        let paired = join(&personal, side);
        let exported = observe_current(&personal, &["sync", "export", &path], side);
        assert_eq!(exported.code, Some(0), "{exported:?}");
        json!([
            oracle::result(&paired),
            oracle::result(&exported),
            open_bundle(&personal, &path)
        ])
    };
    let expected = probe(
        &personal,
        &["sync", "export", &path],
        json!(["pair", "join", key]),
        || export(&Side::Python),
    );
    assert_eq!(export(&Side::Native), expected);
    let input = bundle(&corporate);
    let import = |side| {
        let paired = join(&corporate, side);
        std::fs::copy(&path, &input).unwrap();
        let mut imported = observe_current(&corporate, &["sync", "import", &input], side);
        assert_eq!(imported.code, Some(0), "{imported:?}");
        // Intentional difference (#3142): the import saves the settings under
        // their lock, so it leaves the lock file. The record lacks it.
        imported
            .files
            .retain(|row| !row.starts_with(".settings.yaml.lock "));
        let settings = std::fs::read_to_string(corporate.data.join("settings.yaml")).unwrap();
        assert!(settings.contains("target_level: senior"), "{settings}");
        json!([oracle::result(&paired), oracle::result(&imported)])
    };
    let expected = probe(
        &corporate,
        &["sync", "import", &input],
        json!(["pair", "join", key, open_bundle(&personal, &path)]),
        || import(&Side::Python),
    );
    assert_eq!(import(&Side::Native), expected);
}

#[test]
fn sync_export_accepts_a_normalized_relative_bundle_path() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-relative-path",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    let file = "./exports//./bundle.enc";
    let run = |side| {
        restore(&home);
        std::fs::create_dir(home.home.join("exports")).unwrap();
        let got = observe_configured(&home, &["sync", "export", file], side, |cmd| {
            cmd.current_dir(&home.home);
        });
        assert_eq!(got.code, Some(0), "{got:?}");
        assert!(got.stdout.contains(file), "{got:?}");
        json!([
            oracle::result(&got),
            open_bundle(
                &home,
                home.home.join("exports/bundle.enc").to_str().unwrap()
            )
        ])
    };
    let want = probe(&home, &["sync", "export", file], "relative output", || {
        run(&Side::Python)
    });
    assert_eq!(run(&Side::Native), want);
}

// Python checks the expanded path but writes with the original spelling.
#[test]
fn sync_export_fixes_pythons_tilde_check_write_mismatch() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-quoted-tilde",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    restore(&home);
    let cwd = home.home.join("working");
    std::fs::create_dir(&cwd).unwrap();
    let args = ["sync", "export", "~/bundle.enc"];
    let got = observe_configured(&home, &args, &Side::Native, |cmd| {
        cmd.current_dir(&cwd);
    });
    assert_eq!(got.code, Some(0), "{got:?}");
    assert!(got.stdout.contains("~/bundle.enc"), "{got:?}");
    assert!(cwd.read_dir().unwrap().next().is_none());
    let saved = bundle(&home);
    let observed = open_bundle(&home, &saved);
    assert!(!observed.is_empty());
    let absolute = ["sync", "export", saved.as_str()];
    let saved = probe(&home, &absolute, "tilde expansion", || {
        let want = observe(&home, &absolute, &Side::Python);
        json!([oracle::result(&want), open_bundle(&home, &saved)])
    });
    let wanted = oracle::observed(saved[0].clone());
    assert_eq!(got.code, wanted.code);
    assert_eq!(got.files, wanted.files);
    assert_eq!(got.events, wanted.events);
    assert_eq!(
        got.stdout,
        wanted.stdout.replace("<home>/bundle.enc", "~/bundle.enc")
    );
    assert_eq!(json!(observed), saved[1]);
}

/// The bundle's `at` is UTC, also for a pinned local time outside UTC.
#[test]
fn sync_export_stamps_a_local_time_in_utc() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-zone",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    let path = bundle(&home);
    let args = ["sync", "export", path.as_str()];
    let tokyo = |cmd: &mut Command| {
        cmd.env("TZ", "Asia/Tokyo")
            .env("CAREERBREW_NOW", "2026-11-20T09:00:00");
    };
    let want = probe(&home, &args, "Asia/Tokyo at 09:00", || {
        restore(&home);
        observe_configured(&home, &args, &Side::Python, tokyo);
        json!(String::from_utf8(open_bundle(&home, &path)).unwrap())
    });
    restore(&home);
    let native = observe_configured(&home, &args, &Side::Native, tokyo);
    assert_eq!(native.code, Some(0), "{}", native.stdout);
    let got = String::from_utf8(open_bundle(&home, &path)).unwrap();
    assert!(got.contains("2026-11-20T00:00:00+00:00"), "{got}");
    assert_eq!(got, want.as_str().unwrap());
}

/// The bundle of one paired home, from both sides, under `configure`.
fn both_bundles(home: &Home, configure: fn(&mut Command)) -> (String, String) {
    let path = bundle(home);
    let args = ["sync", "export", path.as_str()];
    let mut cmd = Command::new(BIN);
    configure(&mut cmd);
    let inputs: Vec<_> = cmd
        .get_envs()
        .map(|(key, value)| {
            (
                key.to_str().unwrap(),
                value.and_then(std::ffi::OsStr::to_str),
            )
        })
        .collect();
    let uses_wall_clock = inputs.contains(&("CAREERBREW_NOW", None));
    let run = |side| {
        restore(home);
        let got = observe_configured(home, &args, &side, configure);
        assert_eq!(got.code, Some(0), "{}", got.stdout);
        let mut text = String::from_utf8(open_bundle(home, &path)).unwrap();
        if uses_wall_clock {
            let start = text.find("\"at\": \"").unwrap() + "\"at\": \"".len();
            let end = start + text[start..].find('"').unwrap();
            assert_eq!(end - start, 25, "{text}");
            let stamp = chrono::DateTime::parse_from_rfc3339(&text[start..end]).unwrap();
            assert!(text[start..end].ends_with("+00:00"), "{text}");
            assert_eq!(stamp.offset().local_minus_utc(), 0);
            text.replace_range(start..end, "<wall-clock>");
        }
        text
    };
    let want = probe(home, &args, json!(inputs), || json!(run(Side::Python)));
    (want.as_str().unwrap().to_owned(), run(Side::Native))
}

#[test]
fn sync_export_stamps_every_pin_form_as_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-pins",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    let pins: [fn(&mut Command); 3] = [
        |cmd| {
            cmd.env("CAREERBREW_NOW", "2026-11-20T09:00:00Z");
        },
        |cmd| {
            cmd.env("CAREERBREW_NOW", "2026-11-20T09:00:00-05:00");
        },
        |cmd| {
            cmd.env("CAREERBREW_NOW", "2026-11-20T09:00:00.123456+00:00");
        },
    ];
    for pin in pins {
        let (want, got) = both_bundles(&home, pin);
        assert_eq!(got, want);
    }
    // With no pin only the clock differs.
    let (want, got) = both_bundles(&home, |cmd| {
        cmd.env_remove("CAREERBREW_NOW").env("TZ", "Asia/Tokyo");
    });
    assert_eq!(got, want);
}

#[test]
fn sync_export_with_another_zone_setting() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "sync-other-zone",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", "timezone: Asia/Tokyo\n")],
    });
    // With or without an offset, the stamp is Python's.
    let pins: [fn(&mut Command); 2] = [
        |cmd| {
            cmd.env("TZ", "UTC")
                .env("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
        },
        |cmd| {
            cmd.env("TZ", "UTC")
                .env("CAREERBREW_NOW", "2026-11-20T09:00:00");
        },
    ];
    for pin in pins {
        let (want, got) = both_bundles(&home, pin);
        assert_eq!(got, want);
    }
    // A live clock still writes a UTC stamp when a non-UTC zone is set.
    let path = bundle(&home);
    let args = ["sync", "export", path.as_str()];
    let live = |side| {
        restore(&home);
        let outcome = observe_configured(&home, &args, &side, |cmd| {
            cmd.env_remove("CAREERBREW_NOW");
        });
        assert_eq!(outcome.code, Some(0), "{outcome:?}");
        let mut payload: serde_json::Value =
            serde_json::from_slice(&open_bundle(&home, &path)).unwrap();
        let at = payload.as_object_mut().unwrap().remove("at").unwrap();
        let at = at.as_str().unwrap();
        assert_eq!(at.len(), 25, "{at}");
        assert!(at.ends_with("+00:00"), "{at}");
        let stamp = chrono::DateTime::parse_from_rfc3339(at).unwrap();
        assert_eq!(stamp.offset().local_minus_utc(), 0);
        assert!((chrono::Utc::now().timestamp() - stamp.timestamp()).abs() < 10);
        json!([oracle::result(&outcome), payload])
    };
    let want = probe(&home, &args, "wall clock removed", || live(Side::Python));
    assert_eq!(live(Side::Native), want);
    restore(&home);
    let got = observe_configured(&home, &args, &Side::Native, |cmd| {
        cmd.env("CAREERBREW_NOW", "not a time");
    });
    assert_eq!(got.code, Some(64), "{}", got.stdout);
    assert!(!Path::new(&path).exists());
}

/// Negative controls: the comparison sees a planted difference (two homes
/// with different settings print different item counts), and an extra
/// argument is refused by the argument reader.
#[test]
fn sync_export_negative_controls() {
    strict(NOW);
    let full = prepare_setup(&Setup {
        id: "sync-control-full",
        cli: &[&["pair", "init"]],
        files: &[("settings.yaml", SETTINGS)],
    });
    let bare = prepare_setup(&Setup {
        id: "sync-control-bare",
        cli: &[&["pair", "init"]],
        files: &[],
    });
    let a = observe(&full, &["sync", "export", &bundle(&full)], &Side::Native);
    let b = python_answer(&bare, &["sync", "export", &bundle(&bare)]);
    assert!(a.stdout.contains("items=2"), "{a:?}");
    assert!(b.stdout.contains("items=0"), "{b:?}");
    assert_ne!(a, b);
    let extra = observe(
        &full,
        &["sync", "export", &bundle(&full), "extra"],
        &Side::Native,
    );
    assert_eq!(extra.code, Some(2));
    assert!(extra.events.is_empty());
}

// ---------- sync import ----------

/// A synthetic Fernet pairing key (bytes 0 to 31), never a real secret.
/// Each bundle below is a Fernet token of a `json.dumps` bundle made with
/// it by the `cryptography` package, as Python's `sync.export` writes one.
const PAIR_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

/// `{"ladder": "generic-swe", "target_level": "senior"}` from personal.
const FULL: &str = "gAAAAABrCk8VrawBtXrKv-XKzm3zpEi_Xj1BviNvXm_pum1ysLSlcpkScYs1zgYKO2Efwxa8iD1nIrChIY4sJtFOHtNdAf6sCfbHWqfhem5xsrhevOH5ouA5lFMxCREiB3Qx40nYPiryZOQFOr-AFlQr_HM-7LwdaYemQwD_WZDrvVuEI95Ibse-InDPNcB9NzLSvO01J6zN_tX3xvF7uLGwnblwmpwXbSbcpeW_Vt94NNS08DW_QoJjMNReSnEELnJhycIZnpOE";
/// `FULL` with bytes outside the base64 alphabet appended, which Python's
/// lenient decoder skips.
const FULL_JUNK: &str = "gAAAAABrCk8VrawBtXrKv-XKzm3zpEi_Xj1BviNvXm_pum1ysLSlcpkScYs1zgYKO2Efwxa8iD1nIrChIY4sJtFOHtNdAf6sCfbHWqfhem5xsrhevOH5ouA5lFMxCREiB3Qx40nYPiryZOQFOr-AFlQr_HM-7LwdaYemQwD_WZDrvVuEI95Ibse-InDPNcB9NzLSvO01J6zN_tX3xvF7uLGwnblwmpwXbSbcpeW_Vt94NNS08DW_QoJjMNReSnEELnJhycIZnpOE!!\n";
/// `FULL` with one character changed: it no longer decrypts.
const TAMPERED: &str = "gAAAAABrCk8VrawBtXrKv-XKzm3zpEi_Xj1BvjNvXm_pum1ysLSlcpkScYs1zgYKO2Efwxa8iD1nIrChIY4sJtFOHtNdAf6sCfbHWqfhem5xsrhevOH5ouA5lFMxCREiB3Qx40nYPiryZOQFOr-AFlQr_HM-7LwdaYemQwD_WZDrvVuEI95Ibse-InDPNcB9NzLSvO01J6zN_tX3xvF7uLGwnblwmpwXbSbcpeW_Vt94NNS08DW_QoJjMNReSnEELnJhycIZnpOE";
/// `{"ladder": "synthetic-ladder", "target_level": "principal"}`.
const UNKNOWN: &str = "gAAAAABrCk8V23J79tcQJXoDAvbn1CGN3KIb4RUyDMT6mFGFa_rw0uZAUZAQNP0tM0Qwtutjz4npXVIwgGAuUUL05qXnLOZ1tmK9uAx2apYBNv2ufmHuHPCeIMImNNlvDmYK-8maxV9401g8ZSKFTZeDCTl74M6aGXE5KXde83EgYssHnpVkAmaZM0cx6x9CSQTTGs2wvyTp0d3uFo8qRPu7py2B1hCdmYFtEJEsLYR22eD1WseBW8ck3RxBILjCh2DU_dOrjZBO";
/// `{"target_level": "staff"}`.
const LEVEL_ONLY: &str = "gAAAAABrCk8Vk89E_5z_ssVIo9mSnGeQ5eNjKoQdPHMql8wB__5cYOCAxw576LYxqjqgCYxrN9i8xTcxYIgLwjrKugs7YZWWXYO44YSp6RrOfE63FkF7oPHZL3jKlhAy9FIFhsYgBjBuvOEyhN7m6wNZzHEbAqugWolMo55zjBICk5B2yv3HyuPoSf7yWDXFEUlvf0kaEvc4ADPoMbL8xAHeQdmhQZ1LSA==";
/// `{"ladder": "generic-swe", "target_level": "principal"}`.
const MIXED: &str = "gAAAAABrCk8VQKNcEIq9o7r2G76M3kQtYL4ayUMBF5P5y0xe-Dxz4C2ZQzBge4exZvupMefj3tYnu8Ow2_tqlT63cK4yXCOp6EcL-m9N6_Ybwi6AWHon7o41UAFhdo9ikVimoyca79paeQGGDvXYBNvgMcLs03uUkuzXRnhRI-vLeoz27Z8R0pawVPpDT8Z2XNmMeEfKLnftOfMLUtLfXjFbOJTEEFHCvbqx_3wMfB9d8yYy5eMhmfXT4r0EAjkhWQZHt6rdTh-d";
/// `{}`.
const EMPTY: &str = "gAAAAABrCk8VpKkPdOn9VBhtZxVbon_CZC2WgTXHc4miRm4JmC2W7AwD4oHr0ZV4Nn4-fVpuBgqm2mdK7wHzGw_CD6jEEPYwz6RdNUGOW7H8U9DfUx_baQyCJukF7tEgIOQHu7b-AckkvQoZD0-g87XBUKyDkBkUD_RNjjzR67wXnXi6QRWioleOfk5fu1IesDM-V4JHehm1";
/// `{"target_level": <70 characters>, "ladder": 5}`: both ignored.
const ODD: &str = "gAAAAABrCk8VgMJzpCUKpCiMxyq6M4fL4u1focoUk5MQlEZra6YSk-FHZuY2AOPIn6lL02CVPUEgqrUWjD-G5l9l_pXJ0Zd7gMkETqvCH5EEG-HROok5IYDiFqyKXvabcU1iMeBPzFQpnwrS8SJcZuQHpvBZb9nxOBLhihzIIl8dWGp61t3Ng0v8oW9hB4uimg0sqc9FgAi6SQIBXlXgyC-LjntD-9ScGGBFkecJMpWNvDoJrdSvMX6l8BQicz4t2qH9T9n3EAx_B8aL24w74haHXs6Z4qKPDUsR1VM9hrY91lHzox-w9htCxXgcsGZGdc6htXfObc-l";
/// From another corporate machine.
const SAME_ROLE: &str = "gAAAAABrCk8VrgcYeq2WiyKBK0JcYjfr-Rd64MJwqpcmRlGlmUSecRo8R4h1-GcxbgrtwaphK4gVPijyxh_uyDeUsmyvliSspD0rEZoxgTRtASkhaPcNJCUapBo9AjkAlCsae29sAw7-oHfSbwVUpOrRjkKOE_qq9sqtlQTQpdl_xiw7G-fuuUiwhIBPPPskzM7wGszp_gVU2HteSy2sgAgGMMnM-UeN4A==";
/// A payload with a `jobs` key besides settings.
const EXTRA: &str = "gAAAAABrCk8VgxORTqnYkVq_UrsmPDvCjhxdvXf1CC9PjOzjv6vwMolyWsmfeZNojhfk0apS1OaWhjQSl98V2WXekgmKjuLwk-7twuQ43eF9Z3hQ_AndJvDYGVL5NNjeCVAc7m6TWD3FTZsF6W7o5o6q5b2Lm7DPEGHf0ile-s-zQiXqRpTNNR5is-NygyEEY3ueuK9nTX2VlVBPxz_w75yfX1q1VGN7Zw==";
/// Made with another synthetic key.
const WRONG_KEY: &str = "gAAAAABrCk8VEsIy2qoCqh2vyBlWwziMPQMlzaWfSqAu-NcFWV0taqVFlDpwtQbEBVxN0JCcok1wYMLZ8WBEnnm5ZJJSKlgow0Q4Km5YKgpRwUaR9ET_nBWh_rGqypWDLwmqZHvavVXNgEpKqWrvIQL_hi6_hoEeHQ==";

/// A corporate machine paired with `PAIR_KEY`.
const CORPORATE: &[&[&str]] = &[
    &["pair", "join", PAIR_KEY],
    &["machine", "set", "corporate"],
];

fn import_case(id: &'static str, files: &'static [(&'static str, &'static str)], must_serve: bool) {
    let home = prepare_setup(&Setup {
        id,
        cli: CORPORATE,
        files,
    });
    let file = home.data.join("in.cbsync").display().to_string();
    let served = assert_same(&home, &["sync", "import", &file], must_serve, "sync.import");
    assert_eq!(served, must_serve, "{id}");
}

#[test]
fn sync_import_matches_python_on_a_paired_corporate_machine() {
    strict(NOW);
    // With terms to redact.
    import_case(
        "import-terms",
        &[
            ("sensitive-terms.txt", "record\ncorporate\n"),
            ("in.cbsync", FULL),
        ],
        true,
    );
    import_case("import-full", &[("in.cbsync", FULL)], true);
    import_case(
        "import-full-plain",
        &[(".plaintext", ""), ("in.cbsync", FULL)],
        true,
    );
    import_case(
        "import-junk",
        &[(".plaintext", ""), ("in.cbsync", FULL_JUNK)],
        true,
    );
}

#[test]
fn sync_import_counts_ignored_settings() {
    strict(NOW);
    import_case(
        "import-unknown",
        &[(".plaintext", ""), ("in.cbsync", UNKNOWN)],
        true,
    );
    import_case(
        "import-level",
        &[(".plaintext", ""), ("in.cbsync", LEVEL_ONLY)],
        true,
    );
    import_case(
        "import-odd",
        &[(".plaintext", ""), ("in.cbsync", ODD)],
        true,
    );
    import_case(
        "import-empty",
        &[(".plaintext", ""), ("in.cbsync", EMPTY)],
        true,
    );
}

#[test]
fn sync_import_keeps_other_settings_in_order() {
    strict(NOW);
    import_case(
        "import-float-setting",
        &[
            (".plaintext", ""),
            ("settings.yaml", "synthetic_ratio: 1.5\n"),
            ("in.cbsync", FULL),
        ],
        true,
    );
    import_case(
        "import-merge",
        &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "theme: dark\nladder: generic-swe\ntimezone: Etc/UTC\n",
            ),
            ("in.cbsync", MIXED),
        ],
        true,
    );
    import_case(
        "import-merge-sealed",
        &[
            ("settings.yaml", "target_level: mid\ntheme: dark\n"),
            ("in.cbsync", FULL),
        ],
        true,
    );
    // The level is checked against the ladder already set here.
    import_case(
        "import-level-unknown-ladder",
        &[
            (".plaintext", ""),
            ("settings.yaml", "ladder: synthetic-ladder\n"),
            ("in.cbsync", LEVEL_ONLY),
        ],
        true,
    );
}

#[test]
fn sync_import_checks_levels_in_a_weighted_ladder() {
    strict(NOW);
    import_case(
        "import-weighted-ladder",
        &[
            (".plaintext", ""),
            ("settings.yaml", "ladder: synthetic-ladder\n"),
            ("ladders/.weighted.yaml", "id: synthetic-ladder\nlevels: [senior, staff]\ncompetencies:\n- {id: delivery, name: Delivery, weight: 0.5, signals: [], expect: {senior: Deliver, staff: Guide}}\n"),
            ("in.cbsync", LEVEL_ONLY),
        ],
        true,
    );
}

#[test]
fn sync_import_reads_a_ladder_in_a_plugin_resource_directory() {
    strict(NOW);
    import_case(
        "import-plugin-ladder-directory",
        &[
            (".plaintext", ""),
            ("settings.yaml", "ladder: synthetic-ladder\n"),
            (
                "plugins.lock.json",
                r#"{"plugins":{"ladder-plugin":{"name":"ladder-plugin","version":"1","origin":"plugin:ladder-plugin"}}}"#,
            ),
            (
                "plugins/ladder-plugin/careerbrew-plugin.yaml",
                "name: ladder-plugin\nversion: '1'\nprovides: {ladders: ladders}\n",
            ),
            (
                "plugins/ladder-plugin/ladders/engineering/criteria.yaml",
                "id: synthetic-ladder\nlevels: [senior, staff]\ncompetencies:\n- {id: delivery, name: Delivery, weight: 0.5, signals: [], expect: {senior: Deliver, staff: Guide}}\n",
            ),
            ("in.cbsync", LEVEL_ONLY),
        ],
        true,
    );
}

#[test]
fn sync_import_reads_a_ladder_with_a_recursive_plugin_pattern() {
    strict(NOW);
    import_case(
        "import-recursive-plugin-ladder",
        &[
            (".plaintext", ""),
            ("settings.yaml", "ladder: synthetic-ladder\n"),
            (
                "plugins.lock.json",
                r#"{"plugins":{"ladder-plugin":{"name":"ladder-plugin","version":"1","origin":"plugin:ladder-plugin"}}}"#,
            ),
            (
                "plugins/ladder-plugin/careerbrew-plugin.yaml",
                "name: ladder-plugin\nversion: '1'\nprovides: {ladders: 'ladders/**/criteria?.yaml'}\n",
            ),
            (
                "plugins/ladder-plugin/ladders/engineering/criteria1.yaml",
                "id: synthetic-ladder\nlevels: [senior, staff]\ncompetencies:\n- {id: delivery, name: Delivery, weight: 0.5, signals: [], expect: {senior: Deliver, staff: Guide}}\n",
            ),
            ("in.cbsync", LEVEL_ONLY),
        ],
        true,
    );
}

#[test]
fn config_edits_preserve_a_saved_decimal() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "config-finite-decimal",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "synthetic_ratio: 1.5\nwork_start: '08:00'\n",
            ),
        ],
    });
    for args in [
        &["config", "set", "work_start", "09:00"][..],
        &["config", "unset", "work_start"],
        &["telemetry", "off"],
    ] {
        assert_same(&home, args, true, "preserve saved decimal");
        assert!(std::fs::read_to_string(home.data.join("settings.yaml"))
            .unwrap()
            .contains("synthetic_ratio: 1.5"));
    }
}

/// Every Python error case, and every input this port does not write the
/// way PyYAML would, refuses before any write.
#[test]
fn sync_import_preserves_used_settings_and_reports_denied_bundles() {
    strict(NOW);
    // A bundle from the same role, a payload besides settings, another
    // pairing key, and a changed token: Python prints `error:`.
    import_case(
        "import-same-role",
        &[(".plaintext", ""), ("in.cbsync", SAME_ROLE)],
        true,
    );
    import_case(
        "import-extra",
        &[(".plaintext", ""), ("in.cbsync", EXTRA)],
        true,
    );
    import_case(
        "import-wrong-key",
        &[(".plaintext", ""), ("in.cbsync", WRONG_KEY)],
        true,
    );
    import_case(
        "import-tampered",
        &[(".plaintext", ""), ("in.cbsync", TAMPERED)],
        true,
    );
    // A setting PyYAML writes as a number, a quoted word and a user ladder
    // folder.
    import_case(
        "import-int-setting",
        &[
            (".plaintext", ""),
            ("settings.yaml", "work_hours: 8\n"),
            ("in.cbsync", FULL),
        ],
        true,
    );
    import_case(
        "import-quoted-setting",
        &[
            (".plaintext", ""),
            ("settings.yaml", "theme: 'yes'\n"),
            ("in.cbsync", FULL),
        ],
        true,
    );
    import_case(
        "import-user-ladders",
        &[
            (".plaintext", ""),
            ("ladders/readme.txt", "synthetic\n"),
            ("in.cbsync", FULL),
        ],
        true,
    );
    // A personal machine refuses every bundle; an unpaired one cannot read it.
    let personal = prepare_setup(&Setup {
        id: "import-personal",
        cli: &[&["pair", "join", PAIR_KEY]],
        files: &[("in.cbsync", FULL)],
    });
    let file = personal.data.join("in.cbsync").display().to_string();
    assert!(assert_same(
        &personal,
        &["sync", "import", &file],
        true,
        "sync.import"
    ));
    let unpaired = prepare_setup(&Setup {
        id: "import-unpaired",
        cli: &[&["machine", "set", "corporate"]],
        files: &[("in.cbsync", FULL)],
    });
    let file = unpaired.data.join("in.cbsync").display().to_string();
    assert_same(
        &unpaired,
        &["sync", "import", &file],
        true,
        "sync.import unpaired",
    );
    let missing = unpaired.data.join("missing.cbsync").display().to_string();
    // The pairing key is read before the file.
    assert_same(
        &unpaired,
        &["sync", "import", &missing],
        true,
        "sync.import unpaired, no file",
    );
}

/// Negative controls: two bundles give different settings files and
/// lines, and a refusal writes nothing.
#[test]
fn sync_import_negative_controls() {
    strict(NOW);
    let full = prepare_setup(&Setup {
        id: "import-control-full",
        cli: CORPORATE,
        files: &[(".plaintext", ""), ("in.cbsync", FULL)],
    });
    let unknown = prepare_setup(&Setup {
        id: "import-control-unknown",
        cli: CORPORATE,
        files: &[(".plaintext", ""), ("in.cbsync", UNKNOWN)],
    });
    let path = |home: &Home| home.data.join("in.cbsync").display().to_string();
    let a = observe(&full, &["sync", "import", &path(&full)], &Side::Native);
    let b = python_answer(&unknown, &["sync", "import", &path(&unknown)]);
    assert_eq!(
        a.stdout,
        "imported bundle from personal machine: 2 new record(s)\n"
    );
    assert!(b.stdout.contains("ignored 2 setting(s)"), "{b:?}");
    assert_ne!(a.files, b.files);
    let refused = prepare_setup(&Setup {
        id: "import-control-refused",
        cli: CORPORATE,
        files: &[(".plaintext", ""), ("in.cbsync", TAMPERED)],
    });
    let before = observe(
        &refused,
        &["sync", "import", &path(&refused), "extra"],
        &Side::Native,
    );
    assert_eq!(before.code, Some(2));
    let after = observe(
        &refused,
        &["sync", "import", &path(&refused)],
        &Side::Native,
    );
    assert_eq!(after.code, Some(2));
    assert_eq!(before.files, after.files);
    assert!(!after
        .files
        .iter()
        .any(|line| line.starts_with("settings.yaml")));
    assert_eq!(
        after,
        python_answer(&refused, &["sync", "import", &path(&refused)])
    );
}

// ---------- Legacy backup recovery ----------

#[test]
fn backup_restore_reads_both_legacy_archive_writers() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "legacy-archive",
        cli: &[],
        files: &[
            ("work/note.txt", "synthetic legacy record\n"),
            ("work/shared.txt", "synthetic shared record\n"),
            ("work/read-only.txt", "synthetic read-only record\n"),
        ],
    });
    restore(&home);
    use std::os::unix::fs::PermissionsExt;
    let modes = [
        ("work/note.txt", 0o775, 0o755),
        ("work/shared.txt", 0o666, 0o644),
        ("work/read-only.txt", 0o400, 0o600),
    ];
    for (file, mode, _) in modes {
        std::fs::set_permissions(home.data.join(file), std::fs::Permissions::from_mode(mode))
            .unwrap();
    }
    let since_epoch = std::time::Duration::new(1_600_000_000, 125_000_000);
    for (file, _, _) in modes {
        std::fs::File::open(home.data.join(file))
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + since_epoch)
            .unwrap();
    }
    let python_target = home.home.join("python-archives");
    let raw = probe(
        &home,
        &["backup", "create"],
        json!([modes, since_epoch.as_nanos().to_string()]),
        || {
            // Identical helpers in both trees would hide a working-tree lookup.
            let checkout = std::env::var_os("CAREERBREW_STEP_RECORD_ROOT").unwrap();
            let root = Path::new(&checkout).canonicalize().unwrap();
            let mut writer = legacy_archive(&home);
            assert_eq!(writer.get_current_dir(), Some(root.as_path()));
            let interpreter = Path::new(writer.get_program());
            assert_eq!(interpreter, root.join(".venv/bin/python"));
            let search = writer
                .get_envs()
                .find(|(name, _)| *name == "PYTHONPATH")
                .unwrap()
                .1
                .unwrap();
            assert_eq!(
                std::env::split_paths(search).next(),
                Some(root.join("tests/oracles/model_guard"))
            );
            let output = writer
                .env("CAREERBREW_BACKUP_DIRS", &python_target)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            let path = String::from_utf8(output.stdout).unwrap();
            let key = careerbrew_vault::backup::load_key(&home.data, Path::new(&home.key), false)
                .unwrap();
            let sealed = std::fs::read(path.trim()).unwrap();
            let mut raw = careerbrew_vault::backup::decrypt_archive(&sealed, &key).unwrap();
            assert_eq!(&raw[..3], &[0x1f, 0x8b, 8]);
            // The gzip writer uses wall time in its header. The tar entries keep
            // their original modes, nanosecond times and content.
            raw[4..8].fill(0);
            json!(raw)
        },
    );
    let raw: Vec<u8> = serde_json::from_value(raw).unwrap();
    let archive = careerbrew_vault::synthetic_transfer::write_legacy_raw(
        &raw,
        &home.data,
        Path::new(&home.key),
        &[home.home.join("recorded-archives")],
        "20261223T000000Z",
    )
    .unwrap()
    .remove(0);
    let rust_archives = careerbrew_vault::synthetic_transfer::write_legacy_fixture(
        &home.data,
        Path::new(&home.key),
        &[home.home.join("rust-archives")],
        "20261223T000000Z",
    )
    .unwrap();
    // Archive recovery must work even when active settings are damaged.
    std::fs::write(home.data.join("settings.yaml"), "invalid: [").unwrap();
    for (label, archive) in [
        ("python", archive.as_path()),
        ("rust", rust_archives[0].as_path()),
    ] {
        let dest = home.home.join(label);
        std::fs::create_dir(&dest).unwrap();
        std::fs::write(dest.join(".DS_Store"), "synthetic Finder metadata").unwrap();
        let run = |args: &[&str]| {
            let mut child = Command::new(BIN);
            base(&mut child, &home);
            child.env("PATH", "").args(args).output().unwrap()
        };
        let archive = archive.to_str().unwrap();
        let verify = run(&["backup", "verify", archive]);
        assert!(verify.status.success(), "{verify:?}");
        let restored = run(&["backup", "restore", archive, dest.to_str().unwrap()]);
        assert!(restored.status.success(), "{restored:?}");
        assert_eq!(
            std::fs::read(dest.join("work/note.txt")).unwrap(),
            std::fs::read(home.data.join("work/note.txt")).unwrap()
        );
        for (file, _, expected) in modes {
            let mode = std::fs::metadata(dest.join(file))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, expected, "{label} archive mode for {file}");
        }
        assert_eq!(
            std::fs::read_to_string(dest.join(".DS_Store")).unwrap(),
            "synthetic Finder metadata"
        );
        let mtime = std::fs::metadata(dest.join("work/note.txt"))
            .unwrap()
            .modified()
            .unwrap();
        let expected = if label == "python" {
            since_epoch
        } else {
            std::time::Duration::from_secs(since_epoch.as_secs())
        };
        assert_eq!(mtime, std::time::UNIX_EPOCH + expected, "{label} mtime");
        let repeat = run(&["backup", "restore", archive, dest.to_str().unwrap()]);
        // A second restore into the same folder replaces the same files (#2409).
        assert!(repeat.status.success(), "{repeat:?}");
    }
}

#[test]
fn backup_restore_checks_legacy_input_before_writing() {
    use std::io::Write;
    use std::os::unix::fs::symlink;

    let home = prepare_setup(&Setup {
        id: "legacy-restore-guards",
        cli: &[],
        files: &[("work/note.txt", "synthetic record\n")],
    });
    restore(&home);
    let folder = home.home.join("archives");
    let archives = careerbrew_vault::synthetic_transfer::write_legacy_fixture(
        &home.data,
        Path::new(&home.key),
        std::slice::from_ref(&folder),
        "20261223T000000Z",
    )
    .unwrap();
    let archive = &archives[0];
    for initialized in [false, true] {
        if initialized {
            std::fs::write(folder.join("config"), "synthetic repository config").unwrap();
            std::fs::create_dir(folder.join("snapshots")).unwrap();
        }
        let mut verify = Command::new(BIN);
        base(&mut verify, &home);
        let result = verify
            .env("CAREERBREW_BACKUP_DIRS", &folder)
            .args(["backup", "verify"])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stdout)
            .contains(archive.file_name().unwrap().to_str().unwrap()));
    }

    let used = home.home.join("used");
    std::fs::create_dir_all(used.join("work")).unwrap();
    let outside = home.home.join("untouched");
    std::fs::write(&outside, "keep").unwrap();
    let linked = used.join("work/note.txt");
    symlink(&outside, &linked).unwrap();
    let missing = native_restore(&home, &folder.join("missing.cbk"), &used);
    assert_eq!(missing.status.code(), Some(2));
    let message = String::from_utf8_lossy(&missing.stdout);
    assert!(message.contains("No such file or directory") && message.contains("missing.cbk"));

    let blocked = native_restore(&home, archive, &used);
    assert_eq!(blocked.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&blocked.stdout).contains("holds a link"));
    assert_eq!(std::fs::read_link(linked).unwrap(), outside);
    assert_eq!(std::fs::read_to_string(outside).unwrap(), "keep");

    std::fs::OpenOptions::new()
        .append(true)
        .open(archive)
        .unwrap()
        .write_all(b"junk")
        .unwrap();
    let unused = home.home.join("unused");
    let corrupt = native_restore(&home, archive, &unused);
    assert_eq!(corrupt.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&corrupt.stdout).contains("failed verification"));
    assert!(!unused.exists());
}

#[test]
fn backup_restore_refuses_legacy_job_data_on_a_corporate_machine() {
    let home = prepare_setup(&Setup {
        id: "legacy-role",
        cli: &[],
        files: &[
            ("jobs/synthetic.txt", "synthetic application"),
            ("machine.yaml", "role: corporate\n"),
        ],
    });
    restore(&home);
    let archives = careerbrew_vault::synthetic_transfer::write_legacy_fixture(
        &home.data,
        Path::new(&home.key),
        &[home.home.join("archives")],
        "20261223T000000Z",
    )
    .unwrap();
    let dest = home.home.join("dest");
    let done = native_restore(&home, &archives[0], &dest);
    assert_eq!(done.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&done.stdout).contains("job-hunt data"));
    assert!(!dest.exists());
}

fn native_restore(home: &Home, archive: &Path, destination: &Path) -> std::process::Output {
    let mut child = Command::new(BIN);
    base(&mut child, home);
    child
        .args(["backup", "restore"])
        .arg(archive)
        .arg(destination)
        .output()
        .unwrap()
}

#[test]
fn backup_restore_keeps_the_corporate_guards_for_both_formats() {
    let mut home = prepare_setup(&Setup {
        id: "corporate-restore",
        cli: &[],
        files: &[
            ("work/note.txt", "synthetic note\n"),
            ("machine.yaml", "role: corporate\n"),
        ],
    });
    restore(&home);
    let archives = careerbrew_vault::synthetic_transfer::write_legacy_fixture(
        &home.data,
        Path::new(&home.key),
        &[home.home.join("archives")],
        "20261223T000000Z",
    )
    .unwrap();
    let local_id = "a".repeat(64);
    let job_id = "b".repeat(64);
    let cv_id = "c".repeat(64);
    let snapshots = serde_json::json!([
        {
            "id": cv_id, "time": "2026-12-23T12:00:00Z",
            "tags": ["careerbrew-verified", "careerbrew-vault-1234567890abcdef1234567890abcdef"],
        },
        {
            "id": local_id, "time": "2026-12-23T12:00:00Z",
            "tags": ["careerbrew-verified", "careerbrew-vault-1234567890abcdef1234567890abcdef"],
        },
        {
            "id": job_id, "time": "2026-12-23T12:00:00Z",
            "tags": ["careerbrew-verified", "careerbrew-vault-1234567890abcdef1234567890abcdef"],
        }
    ]);
    let restic = format!(
        r#"set -eu
case " $* " in
  *" snapshots "*) printf '%s\n' '{snapshots}' ;;
  *" restore "*)
    for target do :; done
    case "$(cat "${{target%/vault}}/publish/machine.yaml")" in *"role: corporate"*) ;; *) exit 1 ;; esac
    case " $* " in *" {job_id} "*) folder=jobs ;; *" {cv_id} "*) folder=career-ops ;; *) folder=work ;; esac
    /bin/mkdir -p "$target/$folder"
    printf 'synthetic note\n' > "$target/$folder/note.txt"
    ;;
  *) exit 1 ;;
esac
"#
    );
    fake_tools(&mut home, &[("restic", &restic)]);
    let repository = home.home.join("repository");
    std::fs::create_dir(&repository).unwrap();
    let local_snapshot = repository.join("snapshots").join(local_id);
    let job_snapshot = repository.join("snapshots").join(job_id);
    let rejected = home.home.join("Dropbox").join("rejected");
    let occupied = home.home.join("occupied");
    std::fs::write(&occupied, "keep").unwrap();
    for (label, archive) in [("legacy", &archives[0]), ("restic", &local_snapshot)] {
        let cloud = native_restore(&home, archive, &rejected);
        assert_eq!(cloud.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&cloud.stdout).contains(
            "restore destination is in a cloud-synced folder (Dropbox); choose a local folder on a corporate machine"
        ));
        assert!(!rejected.exists());
        let blocked = native_restore(&home, archive, &occupied);
        assert_eq!(blocked.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&blocked.stdout).contains(
            "could not restore into the destination; choose a writable local folder with no conflicting files"
        ));
        let destination = home.home.join(label);
        let result = native_restore(&home, archive, &destination);
        assert!(result.status.success(), "{result:?}");
        assert!(std::fs::read_to_string(destination.join("machine.yaml"))
            .unwrap()
            .contains("role: corporate"));
        assert_eq!(
            std::fs::read_to_string(destination.join("work/note.txt")).unwrap(),
            "synthetic note\n"
        );
    }
    let job_destination = home.home.join("jobs-rejected");
    let cv_snapshot = repository.join("snapshots").join(cv_id);
    let result = native_restore(&home, &cv_snapshot, &job_destination);
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stdout).contains("job-hunt data"));
    assert!(!job_destination.exists());
    let result = native_restore(&home, &job_snapshot, &job_destination);
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stdout).contains("job-hunt data"));
    assert!(!job_destination.exists());
    let result = native_restore(&home, &repository, &job_destination);
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stdout)
        .contains("could not read the backup archive; choose a readable backup file"));
    assert!(!job_destination.exists());
}

/// The lock an update leaves holds no user data, so a new data folder that
/// has only that file still verifies another machine's snapshot (issue 1949).
#[test]
fn backup_verify_ignores_the_update_lock_in_a_new_data_folder() {
    let mut home = prepare_setup(&Setup {
        id: "verify-update-lock",
        cli: &[],
        files: &[],
    });
    restore(&home);
    let _ = std::fs::remove_file(&home.key);
    std::fs::create_dir_all(&home.data).unwrap();
    let id = "a".repeat(64);
    let snapshots = serde_json::json!([{
        "id": id, "time": "2026-12-23T12:00:00Z",
        "tags": ["careerbrew-verified", "careerbrew-vault-1234567890abcdef1234567890abcdef"],
    }]);
    let restic = format!(
        r#"set -eu
case " $* " in
  *" snapshots "*) printf '%s\n' '{snapshots}' ;;
  *" restore "*)
    for target do :; done
    /bin/mkdir -p "$target/work"
    printf 'synthetic note\n' > "$target/work/note.txt"
    ;;
  *) exit 1 ;;
esac
"#
    );
    fake_tools(&mut home, &[("restic", &restic)]);
    let repository = home.home.join("repository");
    std::fs::create_dir_all(repository.join("snapshots")).unwrap();
    std::fs::write(repository.join("snapshots").join(&id), "synthetic").unwrap();
    std::fs::write(repository.join("config"), "synthetic repository config").unwrap();
    let password = home.home.join("restic-password");
    std::fs::write(&password, "synthetic").unwrap();
    let verify = || {
        let mut child = Command::new(BIN);
        base(&mut child, &home);
        let out = child
            .env("CAREERBREW_BACKUP_DIRS", &repository)
            .env("RESTIC_PASSWORD_FILE", &password)
            .args(["backup", "verify"])
            .output()
            .unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap())
    };
    let without = verify();
    assert_eq!(without.0, Some(0), "{without:?}");
    assert!(without.1.contains("restores and verifies"), "{without:?}");
    std::fs::write(home.data.join(".update.lock"), "").unwrap();
    assert_eq!(verify(), without);
    let mut report = Command::new(BIN);
    base(&mut report, &home);
    let out = report.arg("__handovers").output().unwrap();
    assert!(out.status.success());
    assert_eq!(
        out.stdout,
        b"Hand-overs: no calls counted in the last 7 days.\n"
    );
}

#[test]
fn backup_guards_match_the_python_entry_point() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "backup-entry-point-guards",
        cli: &[],
        files: &[
            ("machine.yaml", "role: corporate\n"),
            ("work/note.txt", "synthetic note\n"),
        ],
    });
    with_env(&mut home, "CAREERBREW_NATIVE_BIN", BIN);
    home.unrecorded.push("CAREERBREW_NATIVE_BIN");
    restore(&home);
    let input = careerbrew_vault::synthetic_transfer::write_legacy_fixture(
        &home.data,
        Path::new(&home.key),
        &[home.home.join("archives")],
        "20261223T000000Z",
    )
    .unwrap()
    .remove(0);
    // The archive filename includes a tar digest, which can vary with file metadata.
    home.aliases
        .insert(0, (input.display().to_string(), "<archive>"));
    let used = home.home.join("used");
    let unused = home.home.join("unused");
    let cloud = home.home.join("Dropbox/repository");
    let inside = home.data.join("repository");
    std::fs::create_dir(&used).unwrap();
    std::fs::write(used.join("note.txt"), "keep").unwrap();
    let live = home.home.parent().unwrap();
    let saved = home._dir.path().join("guards");
    copy_tree(live, &saved);
    home.oracle_inputs.push(saved.join("home/used/note.txt"));
    let missing = home.home.join("missing.cbk");
    // A snapshot still needs an empty folder; a `.cbk` file does not.
    let snapshot = home.home.join("repo/snapshots").join("a".repeat(64));
    let invalid = [
        (
            vec!["backup", "create"],
            Some(&inside),
            "configure a repository outside the vault",
        ),
        (
            vec!["backup", "create"],
            Some(&cloud),
            "backup target is in a cloud-synced folder",
        ),
        (
            vec![
                "backup",
                "restore",
                missing.to_str().unwrap(),
                unused.to_str().unwrap(),
            ],
            None,
            "No such file or directory",
        ),
        (
            vec![
                "backup",
                "restore",
                snapshot.to_str().unwrap(),
                used.to_str().unwrap(),
            ],
            None,
            "choose an empty folder",
        ),
    ];
    for (args, target, line) in invalid {
        let run = |side| {
            std::fs::remove_dir_all(live).unwrap();
            copy_tree(&saved, live);
            let got = observe_configured(&home, &args, side, |cmd| {
                if let Some(target) = target {
                    cmd.env("RESTIC_REPOSITORY", target);
                }
            });
            assert_eq!(got.code, Some(2), "{got:?}");
            assert!(got.stdout.contains(line), "{got:?}");
            assert_eq!(std::fs::read(used.join("note.txt")).unwrap(), b"keep");
            assert!(!unused.exists() && !cloud.exists() && !inside.exists());
            got
        };
        let target = target.map(|path| portable(path.display().to_string(), &home.aliases));
        let expected = probe(&home, &args, json!([line, target]), || {
            oracle::result(&run(&Side::Python))
        });
        assert_eq!(oracle::result(&run(&Side::Native)), expected);
    }
    let args = [
        "backup",
        "restore",
        input.to_str().unwrap(),
        unused.to_str().unwrap(),
    ];
    let run = |side| {
        std::fs::remove_dir_all(live).unwrap();
        copy_tree(&saved, live);
        let got = observe_configured(&home, &args, side, |_| {});
        assert_eq!(got.code, Some(0), "{got:?}");
        let role = std::fs::read(unused.join("machine.yaml")).unwrap();
        let note = std::fs::read(unused.join("work/note.txt")).unwrap();
        assert!(String::from_utf8_lossy(&role).contains("role: corporate"));
        assert_eq!(note, b"synthetic note\n");
        json!([oracle::result(&got), role, note])
    };
    let expected = probe(&home, &args, "20261223T000000Z", || run(&Side::Python));
    assert_eq!(run(&Side::Native), expected);
}
