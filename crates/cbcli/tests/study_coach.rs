//! US-130. Synthetic study sessions through the installed command surface.
mod common;
use common::*;
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
};

fn home(id: &'static str) -> Home {
    let mut h = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "tutor/decks/sample.yaml",
                "cards:\n- {id: c1, question: q, answer: a, topic: x, tags: []}\n",
            ),
        ],
    });
    restore(&h);
    native_checkout(&mut h);
    h
}
const AT: &str = "2026-03-02T12:00:00+00:00";
fn command(h: &Home, args: &[&str]) -> Command {
    let mut c = Command::new(BIN);
    base(&mut c, h);
    c.env("CAREERBREW_NOW", AT)
        .env("TZ", "UTC")
        .env("CAREERBREW_PUBLIC_CARDS", h._dir.path().join("absent"))
        .arg("study")
        .args(args)
        .arg("--json")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    c
}
fn run(h: &Home, args: &[&str]) -> Value {
    let out = command(h, args).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}
fn append(h: &Home, row: Value) {
    writeln!(
        fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(h.data.join("tutor/study-log.jsonl"))
            .unwrap(),
        "{row}"
    )
    .unwrap();
}
fn ask(i: usize) -> Value {
    json!({"kind":"ask","id":format!("s{i}"),"source":"card","item":"card:c1","topic":"x","group":"coding","at":AT,"p":0.75,"p_fsrs":0.5,"x":[1,0,0,0],"answers_before":i-1})
}
fn answer(i: usize) -> Value {
    let correct = !i.is_multiple_of(4);
    json!({"kind":"answer","id":format!("s{i}"),"at":AT,"confidence":3,"correct":correct,"rating":if correct {"good"}else{"again"},"seconds":60})
}
fn read(h: &Home, file: &str) -> String {
    fs::read_to_string(h.data.join("tutor").join(file)).unwrap()
}
fn snapshot(h: &Home) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut files = std::collections::BTreeMap::new();
    let mut dirs = vec![h.data.clone()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path.clone());
                files.insert(path, vec![]);
            } else if path.extension().is_none_or(|ext| ext != "lock") {
                files.insert(path.clone(), fs::read(path).unwrap());
            }
        }
    }
    files
}
fn refused(h: &Home, args: &[&str], expected: &str) {
    let before = snapshot(h);
    let out = command(h, args).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{args:?}: {out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(expected),
        "{expected}: {out:?}"
    );
    assert_eq!(snapshot(h), before, "{args:?}: {expected}");
}
const GRADE: &[&str] = &["answer", "s1", "--correct", "yes", "--confidence", "3"];

#[test]
fn repeating_does_not_need_search_dates() {
    for source in ["screen", "card"] {
        let h = home("study-repeat");
        if source == "card" {
            append(&h, ask(1));
        }
        let q = run(&h, &["next"]);
        assert_eq!(q["source"], source);
        fs::create_dir_all(h.data.join("jobs")).unwrap();
        fs::write(h.data.join("jobs/search.json"), "{").unwrap();
        let again = run(&h, &["next"]);
        assert_eq!(again["id"], "s1");
        assert_eq!(again["repeat"], true);
        assert_eq!(again["p"], q["p"]);
        assert_eq!(again["p_fsrs"], q["p_fsrs"]);
    }
}

#[test]
fn missing_item_waits_for_a_replacement() {
    let h = home("study-wait");
    let repo = h._dir.path().join("empty");
    fs::create_dir(&repo).unwrap();
    append(&h, ask(1));
    let deck = h.data.join("tutor/decks/sample.yaml");
    fs::remove_file(&deck).unwrap();
    let next = || {
        command(&h, &["next"])
            .env("CAREERBREW_NATIVE_REPO", &repo)
            .output()
            .unwrap()
    };
    let before = snapshot(&h);
    let out = next();
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        out.stderr,
        b"US-130: no matching study question. Add a card or run careerbrew cards unsuspend <id>.\n"
    );
    assert_eq!(snapshot(&h), before);
    fs::write(
        deck,
        "cards:\n- {id: c2, question: q2, answer: a, topic: x, tags: []}\n",
    )
    .unwrap();
    let out = next();
    assert!(out.status.success(), "{out:?}");
    let q: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(q["id"], "s2");
    assert_eq!(q["item"], "card:c2");
    assert_eq!(read(&h, "study-log.jsonl").lines().count(), 3);
}

#[test]
fn ordinary_non_object_state() {
    let h = home("study-ordinary");
    let cards = |args: &[&str]| {
        native_command(&h, args)
            .env("CAREERBREW_NOW", AT)
            .env("TZ", "UTC")
            .env("CAREERBREW_PUBLIC_CARDS", h._dir.path().join("absent"))
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    for raw in ["[]", "[1]", "null"] {
        fs::write(h.data.join("tutor/card-state.json"), raw).unwrap();
        let out = cards(&["cards", "next"]);
        assert!(out.status.success(), "{out:?}");
        assert_eq!(
            out.stdout,
            b"[new] x  (c1)  q\n1 card(s) queued. Review: careerbrew cards review\n"
        );
    }
    let out = cards(&["cards", "review", "--count", "1"]);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout,b"[new] x  (c1)\nQ: q\nAnswer from memory (out loud or on paper), then press Enter to see the answer (q quits)... \nsession done: 0 card(s); due now 0, reviewed today 0\n");
}

#[test]
fn empty_answer_creates_nothing() {
    let h = home("study-empty");
    fs::remove_dir_all(h.data.join("tutor")).unwrap();
    refused(&h, GRADE, "Unknown question. Run careerbrew study next.");
    assert!(!h.data.join("tutor").exists());
}

#[test]
fn recover_leech_before_rejecting_duplicate() {
    for stop in 0..4 {
        let h = home("study-leech");
        let tutor = h.data.join("tutor");
        let state = json!({"c1":{"card_id":1,"state":2,"step":null,"stability":3.0,"difficulty":5.0,"due":AT,"last_review":"2026-03-01T12:00:00+00:00"}});
        let meta = r#"{"lapse_base":{"c1":-3}}"#;
        fs::write(tutor.join("card-state.json"), state.to_string()).unwrap();
        fs::write(tutor.join("card-meta.json"), meta).unwrap();
        append(&h, ask(1));
        run(
            &h,
            &["answer", "s1", "--correct", "no", "--confidence", "1"],
        );
        let after = read(&h, "card-state.json");
        let history = read(&h, "card-reviews.jsonl");
        assert_eq!(history.lines().count(), 1);
        assert_eq!(
            serde_json::from_str::<Value>(&history).unwrap()["leech"],
            true
        );
        if stop < 1 {
            fs::write(tutor.join("card-state.json"), state.to_string()).unwrap();
        }
        if stop < 2 {
            fs::write(tutor.join("card-meta.json"), meta).unwrap();
        }
        if stop < 3 {
            fs::remove_file(tutor.join("card-reviews.jsonl")).unwrap();
        }
        for file in ["study-model.json", "study-plan.json"] {
            fs::remove_file(tutor.join(file)).unwrap();
        }
        refused(
            &h,
            &[
                "answer",
                "s1",
                "--correct",
                "yes",
                "--confidence",
                "1",
                "--seconds",
                "0",
            ],
            "Use confidence 1 to 4 and seconds 1 to 14400.",
        );
        let out = command(&h, GRADE).output().unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(out.stderr, b"This question already has an answer.\n");
        assert_eq!(read(&h, "card-state.json"), after);
        assert_eq!(read(&h, "card-reviews.jsonl"), history);
        let saved: Value = serde_json::from_str(&read(&h, "card-meta.json")).unwrap();
        assert_eq!(saved["suspended"], json!(["c1"]));
        assert_eq!(run(&h, &["stats"])["answered"], 1);
        refused(&h, GRADE, "This question already has an answer.");
    }
}

fn ordinary(h: &Home) {
    let mut child = native_command(h, &["cards", "review", "--count", "1"])
        .env("CAREERBREW_NOW", "2026-06-01T12:00:00+00:00")
        .env("TZ", "Asia/Tokyo")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"\n4\n").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("session done: 1 card"),
        "{out:?}"
    );
}
#[test]
fn local_study_keeps_native_card_times_in_utc() {
    let h = home("study-zone");
    append(&h, ask(1));
    let out = command(&h, GRADE).env("TZ", "Asia/Tokyo").output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let state: Value = serde_json::from_str(&read(&h, "card-state.json")).unwrap();
    for key in ["last_review", "due"] {
        assert!(state["c1"][key].as_str().unwrap().ends_with("+00:00"));
    }
    ordinary(&h);
    let rows = read(&h, "card-reviews.jsonl");
    assert_eq!(rows.lines().count(), 2);
    for line in rows.lines() {
        let row: Value = serde_json::from_str(line).unwrap();
        assert_eq!(row["card"], "c1");
        for key in ["at", "due"] {
            assert!(row[key].as_str().unwrap().ends_with("+00:00"), "{row}");
        }
    }
}
#[test]
fn ordinary_review_wins_during_recovery() {
    let h = home("study-newer");
    append(&h, ask(1));
    refused(
        &h,
        &["answer", "bad", "--correct", "yes", "--confidence", "2"],
        "Unknown question. Run careerbrew study next.",
    );
    run(&h, GRADE);
    for file in [
        "card-state.json",
        "card-reviews.jsonl",
        "study-model.json",
        "study-plan.json",
    ] {
        fs::remove_file(h.data.join("tutor").join(file)).unwrap();
    }
    append(&h, ask(2));
    refused(
        &h,
        &["answer", "s2", "--correct", "yes", "--confidence", "5"],
        "confidence",
    );
    let out = native_command(&h, &["cards", "grade", "c1", "easy"])
        .env("CAREERBREW_NOW", "2026-06-01T12:00:00+00:00")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let newer = read(&h, "card-state.json");
    for _ in 0..2 {
        run(&h, &["next"]);
        assert_eq!(read(&h, "card-state.json"), newer);
        let rows: Vec<Value> = read(&h, "card-reviews.jsonl")
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["rating"], "easy");
        assert_eq!(rows[1]["study_id"], "s1");
    }
}
#[test]
fn future_close_reason() {
    let h = home("study-reason");
    append(&h, ask(1));
    append(
        &h,
        json!({"id":"s1","kind":"close","reason":"replaced by editor","at":AT}),
    );
    assert_eq!(run(&h, &["next"])["id"], "s2");
}
#[test]
fn encrypted_screen_review() {
    let h = home("study-sealed");
    fs::remove_file(h.data.join(".plaintext")).unwrap();
    let q = run(&h, &["next"]);
    assert_eq!(q["source"], "screen");
    run(
        &h,
        &[
            "answer",
            "s1",
            "--correct",
            "yes",
            "--confidence",
            "3",
            "--seconds",
            "60",
        ],
    );
    for file in [
        "study-log.jsonl",
        "study-plan.json",
        "study-model.json",
        "study-state.json",
    ] {
        let bytes = fs::read(h.data.join("tutor").join(file)).unwrap();
        assert!(bytes.starts_with(careerbrew_vault::MAGIC), "{file}");
    }
    let stats = run(&h, &["stats"]);
    assert_eq!(stats["reviews_week"], 1);
    assert_eq!(stats["minutes_per_workday"], 0.1);
}
#[test]
fn one_grade_per_ask() {
    let h = home("study-race");
    for i in 1..=20 {
        append(&h, ask(i));
        let id = format!("s{i}");
        let args = ["answer", &id, "--correct", "yes", "--confidence", "3"];
        let a = command(&h, &args).spawn().unwrap();
        let b = command(&h, &args).spawn().unwrap();
        let pair = [a.wait_with_output().unwrap(), b.wait_with_output().unwrap()];
        assert_eq!(
            pair.iter().filter(|o| o.status.success()).count(),
            1,
            "{pair:?}"
        );
        let loser = pair.iter().find(|o| !o.status.success()).unwrap();
        assert!(
            format!("{loser:?}").contains("This question already has an answer."),
            "{loser:?}"
        );
        assert_eq!(read(&h, "card-reviews.jsonl").lines().count(), i);
        assert_eq!(read(&h, "study-log.jsonl").lines().count(), 2 * i);
    }
    assert_eq!(run(&h, &["stats"])["model"]["n"], 20);
}
#[test]
fn unavailable_question_closes_without_grading() {
    for reason in ["suspended", "removed", "missing screen"] {
        let h = home("study-close");
        let tutor = h.data.join("tutor");
        append(&h, ask(1));
        let grade = |id| ["answer", id, "--correct", "yes", "--confidence", "3"];
        run(&h, &grade("s1"));
        let mut open = ask(2);
        if reason == "missing screen" {
            open["item"] = json!("screen:retired");
            open["source"] = json!("screen");
            open["group"] = json!("screen");
        }
        append(&h, open);
        if reason != "missing screen" {
            assert_eq!(run(&h, &["next"])["id"], "s2");
            if reason == "suspended" {
                fs::write(tutor.join("card-meta.json"), r#"{"suspended":["c1"]}"#).unwrap();
            } else {
                fs::remove_file(tutor.join("decks/sample.yaml")).unwrap();
            }
        }
        if reason != "suspended" {
            refused(&h, &grade("s2"), "careerbrew study next");
        }
        let before = run(&h, &["stats"]);
        let unchanged = || {
            [
                "card-state.json",
                "card-reviews.jsonl",
                "study-model.json",
                "study-plan.json",
            ]
            .map(|file| read(&h, file))
        };
        let files = unchanged();
        let next = run(&h, &["next"]);
        assert_eq!(next["id"], "s3");
        assert_eq!(next["repeat"], false);
        assert_eq!(run(&h, &["next"])["id"], "s3");
        let log = read(&h, "study-log.jsonl");
        let close: Value = serde_json::from_str(log.lines().nth(3).unwrap()).unwrap();
        assert_eq!(close["kind"], "close");
        assert_eq!(close["id"], "s2");
        assert_eq!(
            close["reason"],
            if reason == "suspended" {
                "suspended"
            } else {
                "removed"
            }
        );
        let out = command(&h, &grade("s2")).output().unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert!(format!("{out:?}").contains("This question was closed. Run careerbrew study next."));
        assert_eq!(read(&h, "study-log.jsonl"), log);
        assert_eq!(run(&h, &["stats"]), before);
        assert_eq!(unchanged(), files);
        run(&h, &grade("s3"));
        assert_eq!(run(&h, &["stats"])["answered"], 2);
    }
}
#[test]
fn interrupted_grade() {
    let h = home("study-stop");
    append(&h, ask(1));
    run(
        &h,
        &["answer", "s1", "--correct", "yes", "--confidence", "3"],
    );
    let log = read(&h, "study-log.jsonl");
    for file in [
        "card-state.json",
        "card-reviews.jsonl",
        "study-model.json",
        "study-plan.json",
    ] {
        fs::remove_file(h.data.join("tutor").join(file)).unwrap();
    }
    assert_eq!(run(&h, &["stats"])["answered"], 1);
    assert!(!h.data.join("tutor/card-state.json").exists());
    let next = run(&h, &["next"]);
    let schedule = read(&h, "card-state.json");
    assert_eq!(read(&h, "card-reviews.jsonl").lines().count(), 1);
    // Restore the instant after the schedule write, before history and model.
    for file in ["card-reviews.jsonl", "study-model.json", "study-plan.json"] {
        fs::remove_file(h.data.join("tutor").join(file)).unwrap();
    }
    fs::write(h.data.join("tutor/study-log.jsonl"), &log).unwrap();
    assert_eq!(run(&h, &["next"])["id"], next["id"]);
    // The review made it to history but the model and plan did not.
    for file in ["study-model.json", "study-plan.json"] {
        fs::remove_file(h.data.join("tutor").join(file)).unwrap();
    }
    fs::write(h.data.join("tutor/study-log.jsonl"), log).unwrap();
    run(&h, &["next"]);
    assert_eq!(read(&h, "card-state.json"), schedule);
    assert_eq!(read(&h, "card-reviews.jsonl").lines().count(), 1);
    assert_eq!(run(&h, &["stats"])["model"]["n"], 1);
}

#[test]
fn study_rejects_non_object_history() {
    let h = home("study-history");
    append(&h, ask(1));
    fs::write(h.data.join("tutor/card-reviews.jsonl"), "7\n").unwrap();
    refused(
        &h,
        GRADE,
        "Check tutor/card-reviews.jsonl before continuing.",
    );
}

#[test]
fn damage_stops_before_writes() {
    for file in [
        "study-log.jsonl",
        "study-model.json",
        "study-plan.json",
        "study-state.json",
        "card-meta.json",
        "card-state.json",
        "card-reviews.jsonl",
        "decks/sample.yaml",
    ] {
        for bad in ["[]", "7", "{"] {
            for action in [
                "stats",
                "next",
                "repeat-card",
                "repeat-screen",
                "card",
                "screen",
            ] {
                let h = home("study-damage");
                if action.ends_with("screen") {
                    assert_eq!(run(&h, &["next"])["source"], "screen");
                } else if action != "next" {
                    append(&h, ask(1));
                }
                fs::write(h.data.join("tutor").join(file), bad).unwrap();
                let needed = file == "study-log.jsonl"
                    || match action {
                        "stats" => false,
                        "repeat-card" => matches!(
                            file,
                            "study-model.json"
                                | "study-plan.json"
                                | "card-meta.json"
                                | "decks/sample.yaml"
                        ),
                        "repeat-screen" => matches!(file, "study-model.json" | "study-plan.json"),
                        "next" => file != "card-reviews.jsonl",
                        "card" => file != "study-state.json",
                        _ => file.starts_with("study-"),
                    };
                let args = match action {
                    "next" | "repeat-card" | "repeat-screen" => &["next"][..],
                    "stats" => &["stats"],
                    _ => GRADE,
                };
                if needed {
                    refused(&h, args, file);
                } else if action.starts_with("repeat") {
                    let q = run(&h, args);
                    assert_eq!(q["id"], "s1");
                    assert_eq!(q["repeat"], true);
                } else {
                    run(&h, args);
                }
            }
        }
    }
}
#[test]
fn phase_and_cold_start() {
    let h = home("study-start");
    fs::remove_dir_all(h.data.join("tutor")).unwrap();
    let empty = run(&h, &["stats"]);
    assert!(!h.data.join("tutor").exists());
    for key in [
        "brier",
        "brier_fsrs",
        "skill",
        "retention_at_review",
        "minutes_per_workday",
        "reviews_week",
    ] {
        assert_eq!(empty.get(key), Some(&Value::Null));
        assert!(empty["reasons"][key].is_string());
    }
    assert!(empty["plan"]["phase"].is_null());
    fs::create_dir_all(h.data.join("jobs")).unwrap();
    for (date, phase) in [
        ("2026-03-02", "screen-first"),
        ("2026-02-16", "screen-first"),
        ("2026-02-15", "applying"),
        ("2026-01-12", "applying"),
        ("2026-01-11", "loops"),
    ] {
        fs::write(
            h.data.join("jobs/search.json"),
            json!({"started":date}).to_string(),
        )
        .unwrap();
        assert_eq!(run(&h, &["stats"])["plan"]["phase"], phase);
    }
    fs::remove_file(h.data.join("jobs/search.json")).unwrap();
    let q = run(&h, &["next"]);
    assert_eq!(q["p"], q["p_fsrs"]);
    assert_eq!(q["source"], "screen");
    assert_eq!(run(&h, &["next"])["id"], q["id"]);
    run(
        &h,
        &["answer", "s1", "--correct", "no", "--confidence", "2"],
    );
    assert!(read(&h, "study-state.json").contains("screen-"));
    assert_ne!(run(&h, &["stats"])["model"]["w"][0], 0.0);
}
#[test]
fn paired_scores() {
    let h = home("study-scores");
    for i in 1..=60 {
        append(&h, ask(i));
        append(&h, answer(i));
    }
    let stats = run(&h, &["stats"]);
    assert_eq!(stats["brier"], 0.1875);
    assert_eq!(stats["brier_fsrs"], 0.25);
    assert_eq!(stats["skill"], 0.25);
}
