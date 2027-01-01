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
fn damage_stops_before_writes() {
    for file in [
        "study-log.jsonl",
        "study-model.json",
        "study-plan.json",
        "study-state.json",
    ] {
        let h = home("study-damage");
        let first = run(&h, &["next"]);
        let path = h.data.join("tutor").join(file);
        fs::write(&path, "{").unwrap();
        let before = read(&h, "study-log.jsonl");
        let out = command(
            &h,
            &[
                "answer",
                first["id"].as_str().unwrap(),
                "--correct",
                "yes",
                "--confidence",
                "4",
            ],
        )
        .output()
        .unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(format!("{out:?}").contains(file));
        assert_eq!(read(&h, "study-log.jsonl"), before);
        assert_eq!(read(&h, file), "{");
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
