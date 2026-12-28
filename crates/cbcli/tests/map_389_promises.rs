//! `tests/unit/test_issue_389_resolution.py` and `_outcomes.py` without Python:
//! the sent-update writers and `accept` as library calls, and the native
//! `work promise` readers. Synthetic data only.
use careerbrew_day::promises::{accept, view, PromiseRecorder, ProsePromises};
use careerbrew_day::{pm_learn, Result};
use careerbrew_projects::{projects, promises};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

static ENV: Mutex<()> = Mutex::new(());
const STALE: &str = "PM promise proposal is no longer current";
const CANARY: &str = "synthetic-private-canary";
const DAY: &str = "2026-11-02";
const HISTORIES: &str = include_str!("../../../tests/fixtures/pm-promise-outcomes/histories.json");

struct Fx {
    _dir: tempfile::TempDir,
    root: PathBuf,
    d: Value,
    _env: MutexGuard<'static, ()>,
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

/// A temp home after the first day's update, and the one promise it made.
fn setup() -> (Fx, String) {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(".plaintext"), "").unwrap();
    let d: Value = serde_json::from_str(HISTORIES).unwrap();
    std::env::set_var("HOME", &base);
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", base.join("backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_NOW", text(&d["clock"]));
    std::env::set_var("TZ", "UTC");
    std::env::remove_var("CAREERBREW_ENCRYPT");
    let fx = Fx {
        _dir: dir,
        root,
        d,
        _env,
    };
    let first = &fx.d["first_receipt"];
    fx.save(
        text(&fx.d["first_day"]),
        text(&fx.d["first"]),
        Some(first),
        &ProsePromises,
    )
    .unwrap();
    let open = fx.open();
    let names: Vec<_> = open.as_object().unwrap().keys().cloned().collect();
    assert_eq!(names.len(), 1);
    (fx, names[0].clone())
}

/// An accepted "done" that a later correction turns into a review.
fn seed() -> (Fx, String, Value) {
    let (fx, original) = setup();
    fx.next("O01");
    accept(&fx.root, &fx.id(&original)).unwrap();
    fx.next("O02");
    let warning = fx.row(&original);
    assert_eq!(warning["state"], "decision-needs-review");
    (fx, original, warning)
}

impl Fx {
    fn save(
        &self,
        day: &str,
        body: &str,
        receipt: Option<&Value>,
        to: &dyn PromiseRecorder,
    ) -> Result<()> {
        let receipt = receipt.map(|r| pm_learn::Receipt {
            channel: text(&r["channel"]),
            ts: text(&r["ts"]),
        });
        pm_learn::save_sent(&self.root, day, body, receipt.as_ref(), to)
    }
    fn next(&self, case: &str) {
        let (body, receipt) = (text(&self.d[case]["sent"]), &self.d["next_receipt"]);
        self.save(DAY, body, Some(receipt), &ProsePromises).unwrap();
    }
    fn run(&self, args: &[&str]) -> (i32, String) {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
        cmd.env_clear()
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
            .env("PATH", "/usr/bin:/bin")
            .env("CAREERBREW_MODEL_SERVERS", "");
        let keys = "HOME CAREERBREW_HOME CAREERBREW_KEY_FILE CAREERBREW_EVENTS CAREERBREW_NOW TZ";
        for key in keys.split(' ') {
            cmd.env(key, std::env::var_os(key).unwrap());
        }
        let done = cmd.args(args).output().unwrap();
        if args.starts_with(&["work", "promise", "outcomes"]) {
            assert!(done.stderr.is_empty(), "{args:?}: {done:?}");
        }
        (
            done.status.code().unwrap(),
            String::from_utf8(done.stdout).unwrap(),
        )
    }
    fn read(&self, args: &[&str]) -> String {
        let (code, out) = self.run(args);
        assert_eq!(code, 0, "{args:?}: {out}");
        out
    }
    fn outcomes(&self) -> Vec<Value> {
        let out = self.read(&["work", "promise", "outcomes", "--json"]);
        assert!(!out.contains("Ship the sample") && !out.contains("C389FIXTURE"));
        assert!(!out.contains(CANARY), "{out}");
        let value: Value = serde_json::from_str(&out).unwrap();
        value["outcomes"].as_array().unwrap().clone()
    }
    fn rows(&self, name: &str) -> Vec<Value> {
        let mut rows = self.outcomes();
        rows.retain(|row| row["promise"] == name);
        rows
    }
    fn row(&self, name: &str) -> Value {
        self.rows(name).remove(0)
    }
    fn id(&self, name: &str) -> String {
        text(&self.row(name)["id"]).to_owned()
    }
    fn option(&self, name: &str, choice: &str) -> Value {
        let options = self.row(name)["resolutions"].take();
        let mut options = options.as_array().unwrap().iter();
        options.find(|o| o["choice"] == choice).unwrap().clone()
    }
    fn stats(&self) -> Value {
        let out = self.read(&["work", "promise", "stats", "--days", "7", "--json"]);
        serde_json::from_str(&out).unwrap()
    }
    fn records(&self) -> Value {
        projects::load(&self.root).unwrap()
    }
    fn change(&self, edit: impl FnOnce(&mut Value)) {
        let mut every = self.records();
        edit(&mut every);
        projects::save(&self.root, &every).unwrap();
    }
    fn open(&self) -> Value {
        let rows = promises::open_list(&self.root, true, false).unwrap();
        let pairs = rows
            .iter()
            .map(|r| (text(&r["name"]).to_owned(), r["due"].clone()));
        Value::Object(pairs.collect())
    }
    fn plan(&self) -> Value {
        let weekday = |d| chrono::Datelike::weekday(&d).num_days_from_monday() < 5;
        let day = "2026-11-03".parse().unwrap();
        view::view(&self.root, day, &weekday, &BTreeSet::new()).unwrap()
    }
    fn file(&self) -> Vec<u8> {
        std::fs::read(self.root.join("work/projects.yaml")).unwrap()
    }
    fn stale(&self, id: &str) {
        assert_eq!(accept(&self.root, id).unwrap_err().message, STALE);
    }
    /// The day plan's own step before it shows a day: it records the sent update.
    fn reconcile(&self) {
        let sent = pm_learn::pm_sent_text(&self.root, DAY).unwrap().unwrap();
        let revision = pm_learn::outcome_revision(&self.root, DAY).unwrap();
        ProsePromises
            .record(&self.root, DAY, &sent, &revision)
            .unwrap();
    }
    fn break_binding(&self) {
        let path = pm_learn::outcome_relative(DAY);
        careerbrew_feed::write_json_if_changed(&self.root, &path, &json!({"revision": "invalid"}))
            .unwrap();
    }
    /// The same-day promise that the next day's update would make.
    fn separate(&self, original: &str) -> (String, Value) {
        let name = text(&self.plan()["items"][0]["promise"]).to_owned();
        let mut row = projects::new_record();
        row["kind"] = json!("promise");
        row["title"] = json!("Ship the sample");
        row["promise"] = json!({"source": "pm-update", "pm_day": DAY,
            "identity_digest": self.records()[original]["promise"]["identity_digest"],
            "event": format!("pm-update:{DAY}:{name}"), "due": "2026-11-03", "weight": 100,
            "to": "", "made_at": format!("{DAY}T00:00:00"), "steps": {}});
        (name, row)
    }
}

#[test]
fn a_resolution_is_owner_confirmed_and_applies_once() {
    for (choice, existing) in ["keep", "reopen", "drop"]
        .iter()
        .flat_map(|c| [(*c, false), (*c, true)])
    {
        let (fx, original, warning) = seed();
        let (name, row) = fx.separate(&original);
        if existing {
            fx.change(|every| every[&name] = row);
        }
        assert_eq!(warning["resolutions"].as_array().unwrap().len(), 3);
        assert_eq!(fx.option(&original, "reopen")["due"], "2026-11-02");
        let option = fx.option(&original, choice);
        assert_eq!(option["separate_due"], "2026-11-03");
        assert_eq!(option["separate_existing"], existing);
        let id = text(&option["id"]);
        let before = fx.file();
        assert_eq!(fx.run(&["work", "promise", "accept", id]).0, 2);
        assert_eq!(fx.file(), before);
        accept(&fx.root, id).unwrap();
        let every = fx.records();
        assert!(every[&name].is_object() && every[&name].get("archived_at").is_none());
        let applied = &every[&original];
        let promise = &applied["promise"];
        let history = promise["pm_decision_history"].as_array().unwrap();
        assert_eq!(history.last().unwrap()["state"], "done");
        assert!(promise.get("pm_decision").is_none());
        assert_eq!(applied.get("archived_at").is_some(), choice != "reopen");
        match choice {
            "keep" => assert_eq!(promise["closed"], "done"),
            "drop" => assert_eq!(promise["closed"], "dropped"),
            _ => assert!(promise.get("closed").is_none() && promise["due"] == "2026-11-02"),
        }
        assert_eq!(fx.stats()["kept_on_time"], u8::from(choice == "keep"));
        assert_eq!(fx.stats()["dropped"], u8::from(choice == "drop"));
        let saved = fx.file();
        fx.stale(id);
        assert_eq!(fx.file(), saved);
        assert!(fx
            .rows(&original)
            .iter()
            .all(|r| r["state"] != "decision-needs-review"));
    }
}

#[test]
fn a_conflicting_record_or_saved_value_blocks_every_choice() {
    let cases = "open-prior archived-prior removed closed kind due original_due day accepted_at";
    for case in cases.split(' ') {
        let (fx, original, warning) = seed();
        let old = text(&warning["resolutions"][0]["id"]).to_owned();
        let (name, row) = fx.separate(&original);
        fx.change(|every| match case {
            "open-prior" | "archived-prior" => {
                let mut other = every[&original].clone();
                other["promise"]["pm_day"] = json!("2026-10-29");
                other["promise"]
                    .as_object_mut()
                    .unwrap()
                    .remove("pm_decision");
                if case == "open-prior" {
                    other.as_object_mut().unwrap().remove("archived_at");
                    other["promise"].as_object_mut().unwrap().remove("closed");
                }
                every["promise-12345678"] = other;
            }
            "original_due" => every[&original]["promise"]["original_due"] = json!(CANARY),
            "day" | "accepted_at" => {
                every[&original]["promise"]["pm_decision"][case] = json!(CANARY)
            }
            _ => {
                every[&name] = row;
                match case {
                    "removed" => every[&name]["promise"]["pm_removed"] = json!(true),
                    "closed" => every[&name]["promise"]["closed"] = json!("done"),
                    "kind" => every[&name]["kind"] = json!("project"),
                    _ => every[&name]["promise"]["due"] = json!("2026-11-04"),
                }
            }
        });
        let before = fx.file();
        assert_eq!(fx.row(&original)["resolutions"], json!([]), "{case}");
        fx.stale(&old);
        fx.stale("pm-resolution-forged");
        assert_eq!(fx.file(), before);
    }
}

#[test]
fn stale_inputs_refuse_without_a_write() {
    for case in ["source", "record", "record_metadata", "binding"] {
        let (fx, original, warning) = seed();
        let id = text(&warning["resolutions"][0]["id"]).to_owned();
        match case {
            "source" => fx.next("O03"),
            "record" => drop(
                projects::promise_step(&fx.root, &original, "status", "Synthetic progress")
                    .unwrap(),
            ),
            "record_metadata" => {
                fx.change(|every| every[&original]["title"] = json!("Synthetic corrected title"))
            }
            _ => fx.break_binding(),
        }
        let before = fx.file();
        fx.stale(&id);
        assert_eq!(fx.file(), before, "{case}");
    }
}

#[test]
fn invalid_saved_states_are_not_echoed_or_actionable() {
    let (fx, original, _) = seed();
    fx.change(|every| {
        every[&original]["promise"]["pm_decision"]["state"] = json!(CANARY);
        every[&original]["promise"]["closed"] = json!(CANARY);
    });
    let warning = fx.row(&original);
    assert_eq!(warning["prior_state"], "unknown");
    assert_eq!(warning["current_state"], "archived");
    assert_eq!(warning["resolutions"], json!([]));
}

#[test]
fn a_next_day_update_keeps_the_promise_identity() {
    let (fx, original) = setup();
    fx.next("O02");
    let plan = fx.plan();
    assert_eq!(plan["items"].as_array().unwrap().len(), 1);
    assert_eq!(plan["items"][0]["promise"], original.as_str());
    assert_eq!(plan["items"][0]["recorded"], true);
    drop(fx);
    let (fx, original) = setup();
    let sent = text(&fx.d["O02"]["sent"]);
    fx.save(DAY, sent, None, &ProsePromises).unwrap();
    let before = fx.open();
    let before = before.as_object().unwrap();
    assert!(before.len() == 2 && before.contains_key(&original));
    fx.next("O04");
    assert!(before.keys().all(|name| fx.open().get(name).is_some()));
}

#[test]
fn a_new_text_receipt_or_message_retires_the_old_proposal() {
    for case in ["reverted", "receipt", "message"] {
        let (fx, original) = setup();
        fx.next("O01");
        let old = fx.id(&original);
        match case {
            "reverted" => {
                fx.next("O02");
                fx.next("O01");
            }
            "receipt" => {
                let receipt = json!({"channel": "C389FIXTURE", "ts": "1793638800.000003"});
                fx.save(
                    DAY,
                    text(&fx.d["O01"]["sent"]),
                    Some(&receipt),
                    &ProsePromises,
                )
                .unwrap();
            }
            _ => ingest(&fx, text(&fx.d["O02"]["sent"])),
        }
        if case == "message" {
            assert!(fx.outcomes().is_empty());
        } else {
            let new = fx.id(&original);
            assert_ne!(old, new);
            fx.stale(&old);
            fx.break_binding();
            assert!(fx.outcomes().is_empty());
            fx.stale(&new);
        }
        fx.stale(&old);
        assert!(fx.records()[&original]["promise"].get("closed").is_none());
    }
}

fn ingest(fx: &Fx, body: &str) {
    let receipt = &fx.d["next_receipt"];
    let id = format!(
        "slack:{}:{}",
        text(&receipt["channel"]),
        text(&receipt["ts"])
    );
    let item = json!({"id": id, "source": "slack", "kind": "message", "at": "2026-11-02T17:00:00Z",
        "title": "Synthetic update", "actor": "me", "channel": "example", "text": body});
    let provider = careerbrew_live::live::Provider;
    careerbrew_feed::feed::ingest(&fx.root, &[item], "user", "feed", &[], &provider).unwrap();
}

#[test]
fn a_sent_update_gives_one_outcome_and_only_done_is_actionable() {
    for (case, state) in [
        ("O01", "done"),
        ("O03", "not-mentioned"),
        ("O04", "ambiguous"),
    ] {
        let (fx, original) = setup();
        if case == "O04" {
            pm_learn::record(&fx.root, DAY, text(&fx.d[case]["draft"]), "web").unwrap();
            assert!(fx.outcomes().is_empty());
        }
        fx.next(case);
        let rows = fx.rows(&original);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["state"], state);
        assert_eq!(rows[0]["id"] != "", case == "O01");
        assert!(fx.records()[&original]["promise"].get("closed").is_none());
    }
}

/// The plan's one row is a review of `original`, with nothing to record.
fn assert_in_review(plan: &Value, original: &str) {
    let items = plan["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{plan}");
    assert_eq!(items[0]["status"], "decision-needs-review", "{plan}");
    assert_eq!(items[0]["review_ids"], json!([original]), "{plan}");
}

#[test]
fn a_corrected_done_makes_no_second_promise_in_the_day_plan() {
    let (fx, original, _) = seed();
    fx.reconcile();
    let every = fx.records();
    let identity = &every[&original]["promise"]["identity_digest"];
    let same: Vec<&String> = every
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, row)| row["promise"]["identity_digest"] == *identity)
        .map(|(name, _)| name)
        .collect();
    assert_eq!(same, [&original]);
    let plan = fx.plan();
    assert_in_review(&plan, &original);
    assert_eq!(plan["items"][0]["session_project"], "", "{plan}");
    assert_eq!(plan["needs_recording"], false, "{plan}");
}

#[test]
fn a_same_day_promise_stays_open_during_the_review() {
    let (fx, original, _) = seed();
    let (name, row) = fx.separate(&original);
    assert_ne!(name, original);
    fx.change(|every| every[&name] = row);
    fx.reconcile();
    let every = fx.records();
    assert!(every[&name].is_object() && every[&name].get("archived_at").is_none());
    assert_in_review(&fx.plan(), &original);
}

#[test]
fn a_broken_receipt_binding_keeps_a_redacted_review() {
    let (fx, original, _) = seed();
    fx.break_binding();
    let plan = view::public(fx.plan());
    assert_in_review(&plan, &original);
    let item = &plan["items"][0];
    assert!(item.get("title").is_none() && item.get("session_project").is_none());
}

#[test]
fn keep_keeps_the_day_the_work_was_seen_done() {
    let (fx, original) = setup();
    fx.next("O01");
    let proposal = fx.id(&original);
    std::env::set_var("CAREERBREW_NOW", "2026-11-03T12:00:00-04:00");
    accept(&fx.root, &proposal).unwrap();
    assert_eq!(fx.stats()["kept_on_time"], 1);
    std::env::set_var("CAREERBREW_NOW", "2026-11-04T12:00:00-04:00");
    fx.next("O02");
    let keep = fx.option(&original, "keep");
    accept(&fx.root, text(&keep["id"])).unwrap();
    assert_eq!(fx.stats()["kept_on_time"], 1);
    assert_eq!(fx.stats()["kept_late"], 0);
}

#[test]
fn keep_applies_the_done_decision_again_after_a_manual_change() {
    for (manual, current) in [("reopen", "open"), ("drop", "dropped")] {
        let (fx, original, _) = seed();
        if manual == "reopen" {
            projects::archive(&fx.root, &original, false, false).unwrap();
        } else {
            promises::close(&fx.root, &original, "dropped").unwrap();
        }
        let warning = fx.row(&original);
        assert_eq!(warning["prior_state"], "done", "{manual}");
        assert_eq!(warning["current_state"], current, "{manual}");
        let keep = fx.option(&original, "keep");
        accept(&fx.root, text(&keep["id"])).unwrap();
        let row = &fx.records()[&original];
        assert!(row.get("archived_at").is_some(), "{manual}");
        assert_eq!(row["promise"]["closed"], "done", "{manual}");
        assert_eq!(fx.stats()["kept_on_time"], 1, "{manual}");
    }
}

#[test]
fn keep_applies_a_moved_due_date_again_after_a_manual_drop() {
    let (fx, original) = setup();
    fx.next("O02");
    accept(&fx.root, &fx.id(&original)).unwrap();
    fx.next("O01");
    promises::close(&fx.root, &original, "dropped").unwrap();
    fx.change(|every| every[&original]["promise"]["due"] = json!("2026-11-05"));
    let warning = fx.row(&original);
    assert_eq!(warning["prior_state"], "moved");
    assert_eq!(warning["current_state"], "dropped");
    assert_eq!(warning["prior_due"], "2026-11-03");
    assert_eq!(warning["current_due"], "2026-11-05");
    let keep = fx.option(&original, "keep");
    assert_eq!(keep["due"], "2026-11-03");
    accept(&fx.root, text(&keep["id"])).unwrap();
    let row = &fx.records()[&original];
    assert!(row.get("archived_at").is_none() && row["promise"].get("closed").is_none());
    assert_eq!(row["promise"]["due"], "2026-11-03");
    assert_eq!(fx.stats()["moved"], 1);
}
