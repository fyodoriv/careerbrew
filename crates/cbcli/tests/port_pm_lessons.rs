//! The cases of `tests/unit/test_issue_185_pm.py` (#2088), with no Python:
//! the owner's PM update edits change the next draft. Synthetic data only.
use careerbrew_day::{
    pm_learn,
    pm_report::{self, Settings},
};
use careerbrew_vault::transfer::Context;
use careerbrew_web::acts;
use chrono::{Datelike, NaiveDate};
use serde_json::{json, Value};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::{collections::BTreeSet, env, fs, path::PathBuf, process::Command};

/// Both tests set process variables, so they take turns under `cargo test`.
fn env_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

const BILLING: &str = "billing: export (1 PR); next: retries.";
const LEDGER: &str = "ledger: close the books (1 ticket).";
const TOOLING: &str = "tooling: lint fixes (2 commits).";
const OTHER: &str = "Other: 3 meetings.";

fn draft() -> String {
    [BILLING, LEDGER, TOOLING, OTHER].join("\n")
}

fn cut_other() -> String {
    [BILLING, LEDGER, TOOLING].join("\n")
}

fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_owned).collect()
}

/// A fresh synthetic data root for this one test process.
fn root(dir: &tempfile::TempDir, name: &str) -> PathBuf {
    let root = dir.path().canonicalize().unwrap().join(name);
    fs::create_dir_all(root.join("day")).unwrap();
    env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    env::set_var("CAREERBREW_NOW", "2026-10-21T16:00:00+00:00");
    fs::write(root.join(".plaintext"), "").unwrap();
    fs::write(root.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    root
}

/// What the owner saw that day, then what they saved.
fn edit(root: &std::path::Path, day: &str, shown: &str, body: &str) {
    pm_learn::remember(root, day, &draft(), shown).unwrap();
    pm_learn::record(root, day, body, "web").unwrap();
}

fn edits(root: &std::path::Path, body: &str) {
    for day in ["2026-10-01", "2026-10-02"] {
        edit(root, day, &draft(), body);
    }
}

fn learned(root: &std::path::Path) -> Value {
    pm_learn::rules(root, None).unwrap()
}

fn applied(root: &std::path::Path, text: &str, ranked: &[&str]) -> Vec<String> {
    let ranked: BTreeSet<String> = ranked.iter().map(|s| s.to_string()).collect();
    pm_learn::apply(&lines(text), &ranked, &learned(root))
}

fn labels(rows: &[String]) -> Vec<&str> {
    rows.iter().map(|r| r.split(':').next().unwrap()).collect()
}

fn workday(day: NaiveDate) -> bool {
    day.weekday().num_days_from_monday() < 5
}

fn careerbrew(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn the_owners_edits_become_lessons_for_the_next_draft() {
    let _env = env_lock();
    let dir = tempfile::tempdir().unwrap();
    env::set_var("HOME", dir.path().canonicalize().unwrap());
    env::set_var("CAREERBREW_KEY_FILE", dir.path().join("backup.key"));
    env::set_var("CAREERBREW_EVENTS", "off");
    env::set_var("CAREERBREW_ENCRYPT", "off");
    env::set_var("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    env::set_var("DO_NOT_TRACK", "1");

    // One cut is not a rule; two are.
    let once = root(&dir, "cut");
    edit(&once, "2026-10-01", &draft(), &cut_other());
    assert_eq!(learned(&once)["cut"], json!([]));
    assert_eq!(applied(&once, &draft(), &[]), lines(&draft()));
    edit(&once, "2026-10-02", &draft(), &cut_other());
    assert_eq!(learned(&once)["cut"], json!(["Other"]));
    assert_eq!(applied(&once, &draft(), &[]), lines(&cut_other()));
    let semicolon = "billing: fix a; b and c (1 PR); next: retries.";
    assert_eq!(applied(&once, semicolon, &[]), [semicolon]);

    // Saving the shown draft again adds no evidence; typing the line back
    // counts double.
    let shown = applied(&once, &draft(), &[]).join("\n");
    for day in ["2026-10-03", "2026-10-04", "2026-10-05"] {
        edit(&once, day, &shown, &format!("{shown}\nplus a note."));
    }
    edit(&once, "2026-10-06", &shown, &draft());
    assert_eq!(learned(&once)["cut"], json!([]));

    // A rename, with a small text edit; bold is not a rename.
    for renamed in [
        "Developer tools: lint fixes (2 commits).",
        "- **Developer tools**: lint fixes (2 commits), on time.",
    ] {
        let rename = root(&dir, &format!("rename{}", renamed.len()));
        edits(&rename, &draft().replace(TOOLING, renamed));
        let rules = learned(&rename);
        assert_eq!(rules["rename"], json!({"tooling": "Developer tools"}));
        assert_eq!(rules["cut"], json!([]));
        let out = applied(&rename, &draft(), &[]);
        let want = "Developer tools: lint fixes (2 commits).".to_owned();
        assert!(out.contains(&want), "{out:?}");
    }
    let bold = root(&dir, "bold");
    edits(&bold, &draft().replace("billing:", "**billing**:"));
    assert_eq!(learned(&bold)["rename"], json!({}));

    // A part cut from a line is dropped.
    let part = root(&dir, "part");
    edits(&part, &draft().replace("; next: retries", ""));
    assert_eq!(learned(&part)["parts"], json!([["billing", "next"]]));
    assert_eq!(applied(&part, &draft(), &[])[0], "billing: export (1 PR).");

    // Unranked lines follow the owner's order; a ranked line keeps its place.
    let order = root(&dir, "order");
    edits(&order, &[BILLING, TOOLING, LEDGER, OTHER].join("\n"));
    let out = applied(&order, &draft(), &["billing"]);
    assert_eq!(labels(&out), ["billing", "tooling", "ledger", "Other"]);

    // A reset stored as a date still skips the older rows.
    let dated = root(&dir, "dated");
    edits(&dated, &cut_other());
    let mut rows = careerbrew_feed::read_jsonl(&dated, pm_learn::HISTORY).unwrap();
    for row in &mut rows {
        row.as_object_mut().unwrap().remove("saved");
    }
    careerbrew_feed::write_jsonl(&dated, pm_learn::HISTORY, &rows).unwrap();
    careerbrew_feed::write_json(&dated, pm_learn::RESETS, &json!({"other": "2026-10-02"})).unwrap();
    assert_eq!(learned(&dated)["cut"], json!([]));
}

#[test]
fn the_report_the_web_save_and_signals_use_the_lessons() {
    let _env = env_lock();
    let dir = tempfile::tempdir().unwrap();
    env::set_var("HOME", dir.path().canonicalize().unwrap());
    env::set_var("CAREERBREW_KEY_FILE", dir.path().join("backup.key"));
    env::set_var("CAREERBREW_EVENTS", "off");
    env::set_var("CAREERBREW_ENCRYPT", "off");
    env::set_var("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    env::set_var("DO_NOT_TRACK", "1");
    let data = root(&dir, "data");
    let day = json!({"day": "2026-10-21", "tomorrow": "2026-10-22",
        "done": {"Shipped": ["Reviewed 4 pull requests"]}, "planned": [], "blockers": [],
        "details": {"done": {"Shipped": [{"kind": "github", "repo": ""}]}}});
    let raw = |learn| pm_report::lines(&data, &day, &[], &workday, learn).unwrap();
    assert_eq!(raw(false), ["Other: reviewed 4 PRs."]);
    for name in ["2026-10-01", "2026-10-02"] {
        let seen = raw(false).join("\n");
        pm_learn::remember(&data, name, &seen, &seen).unwrap();
        pm_learn::record(&data, name, "Reviews: reviewed 4 PRs.", "web").unwrap();
    }
    assert_eq!(raw(true), ["Reviews: reviewed 4 PRs."]);
    assert_eq!(raw(false), ["Other: reviewed 4 PRs."]);

    // The view keeps what it showed; a save and an empty save need no day.
    let settings = Settings {
        title: "PM update",
        via: "email",
        to: "",
        slack_source: false,
        ladder: ("generic-swe", "senior"),
    };
    let pm = pm_report::report(&data, &day, &settings, &[], &workday).unwrap();
    assert_eq!(pm["left_out"], json!([]));
    let save = |text: &str| {
        let ctx = Context::from_env().unwrap();
        let body = json!({"day": "2026-10-21", "text": text});
        acts::post(&ctx, "/api/pm/draft", &body).unwrap().unwrap();
        careerbrew_feed::read_jsonl(&data, pm_learn::HISTORY).unwrap()
    };
    // A save never rebuilds the day: it works on results that stop a build.
    // A home with no saved history shows that this damage alone stops one.
    let damaged = "{[not: valid\n";
    let control = root(&dir, "control");
    let rebuild = || {
        let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .arg("__web-daylog")
            .output();
        out.unwrap().status.success()
    };
    assert!(rebuild(), "the day log builds before the damage");
    fs::write(control.join("day/2026-10-21.jsonl"), damaged).unwrap();
    assert!(!rebuild(), "a rebuild must fail on the damaged results");
    env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&data),
    );
    fs::write(data.join("day/2026-10-21.jsonl"), damaged).unwrap();
    let rows = save("My own words.");
    let row = rows.iter().find(|r| r["day"] == "2026-10-21").unwrap();
    assert_eq!(row["body"], "My own words.");
    assert_eq!(row["shown"], pm["draft"]);
    assert!(save("").iter().all(|r| r["day"] != "2026-10-21"));

    // `signals` names the lessons for the owner and no label for an agent.
    let lessons = root(&dir, "signals");
    let body = [BILLING, LEDGER, "Developer tools: lint fixes (2 commits)."].join("\n");
    edits(&lessons, &body);
    let hidden = careerbrew(&["signals"]);
    assert!(!hidden.contains("Other"), "{hidden}");
    let plugin = dir.path().join("policy");
    fs::create_dir(&plugin).unwrap();
    fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: sample-policy\nversion: '1'\npolicy:\n  agent_may_read_business: true\n",
    )
    .unwrap();
    careerbrew(&["plugin", "add", plugin.to_str().unwrap()]);
    let out = careerbrew(&["signals"]);
    for said in [
        "leaves out the Other line: you cut it",
        "writes tooling as Developer tools",
    ] {
        assert!(out.contains(said), "{out}");
    }
    // A cut never empties the draft, so no line is named as left out.
    let pm = pm_report::report(&lessons, &day, &settings, &[], &workday).unwrap();
    assert!(pm["body"].as_str().unwrap().contains("Other:"), "{pm}");
    assert_eq!(pm["left_out"], json!([]), "{pm}");
    let said = careerbrew(&["signals", "reset", "cut", "Other"]);
    assert!(
        said.contains("writes that line as generated again"),
        "{said}"
    );
    assert_eq!(learned(&lessons)["cut"], json!([]));
}
