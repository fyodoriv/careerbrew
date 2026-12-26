//! `tests/unit/test_issue_331.py` in native form (#2088 Part A): the Tomorrow
//! bullets of a sent PM update stay visible as next-workday promises. The
//! expected values are the ones the Python tests assert. Synthetic data only.
use careerbrew_day::pm_report;
use careerbrew_day::promises::{view, PromiseRecorder, ProsePromises};
use careerbrew_day::{pm_learn, Result};
use careerbrew_projects::{projects, promises};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

static ENV: Mutex<()> = Mutex::new(());
const PRIOR: &str = "2026-10-30";
const TEXT: &str = "Today\n- Finished the prototype\n\n*Tomorrow*\n\u{2022} Deliver billing export\n- Review the rollout\n- Share hiring notes\n\nRisks\n- Not a promise";

struct Fx {
    _dir: tempfile::TempDir,
    root: PathBuf,
    _env: MutexGuard<'static, ()>,
}

fn setup() -> Fx {
    let _env = ENV.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(".plaintext"), "").unwrap();
    std::env::set_var("HOME", &base);
    std::env::set_var("CAREERBREW_HOME", &root);
    std::env::set_var("CAREERBREW_KEY_FILE", base.join("backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_NOW", "2026-11-02T09:00:00-04:00");
    std::env::set_var("TZ", "America/Toronto");
    std::env::remove_var("CAREERBREW_ENCRYPT");
    std::fs::write(
        root.join("settings.yaml"),
        "timezone: America/Toronto\nwork_checkouts: []\nproject_priority:\n- billing=*billing*\n",
    )
    .unwrap();
    let fx = Fx {
        _dir: dir,
        root,
        _env,
    };
    fx.run(&["work", "project", "add", "billing", "--title", "Billing"]);
    fx
}

impl Fx {
    /// The native command with a piped stdout.
    fn run(&self, args: &[&str]) -> String {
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
        assert!(done.status.success(), "{args:?}: {done:?}");
        String::from_utf8(done.stdout).unwrap()
    }
    fn save(&self, body: &str) {
        pm_learn::save_sent(&self.root, PRIOR, body, None, &ProsePromises).unwrap();
    }
    fn open(&self) -> Vec<Value> {
        promises::open_list(&self.root, true, false).unwrap()
    }
    fn titled(&self, title: &str) -> String {
        let row = self.open().into_iter().find(|r| r["title"] == title);
        row.unwrap_or_else(|| panic!("no open promise {title}"))["name"]
            .as_str()
            .unwrap()
            .to_owned()
    }
    fn plan(&self, live: &[&str]) -> Value {
        let weekday = |d| chrono::Datelike::weekday(&d).num_days_from_monday() < 5;
        let day = "2026-11-02".parse().unwrap();
        let live: BTreeSet<String> = live.iter().map(|s| (*s).to_owned()).collect();
        view::view(&self.root, day, &weekday, &live).unwrap()
    }
    fn items(&self) -> Vec<Value> {
        self.plan(&[])["items"].as_array().unwrap().clone()
    }
    fn draft(&self, learned: Option<&Value>) -> String {
        let weekday = |d| chrono::Datelike::weekday(&d).num_days_from_monday() < 5;
        let day =
            json!({"day": "2026-11-02", "done": {"Notes": ["Prototype work"]}, "details": {}});
        let lines = pm_report::lines(&self.root, &day, &[], &weekday, false).unwrap();
        match learned {
            None => lines,
            Some(learned) => {
                pm_report::learned_lines(&self.root, &lines, &[], Some(learned)).unwrap()
            }
        }
        .join("\n")
    }
    fn file(&self) -> Vec<u8> {
        std::fs::read(self.root.join("work/projects.yaml")).unwrap()
    }
}

#[test]
fn sent_bullets_become_three_next_workday_promises_once() {
    let fx = setup();
    fx.save(TEXT);
    let first = fx.file();
    fx.save(TEXT);
    assert_eq!(fx.file(), first, "a repeat save keeps the project version");
    let rows = fx.open();
    assert_eq!(rows.len(), 3, "{rows:?}");
    let records = projects::load(&fx.root).unwrap();
    let mut parents = BTreeSet::new();
    for row in &rows {
        assert_eq!(row["due"], "2026-11-02", "{row}");
        parents.insert(row["parent"].as_str().unwrap().to_owned());
        let name = row["name"].as_str().unwrap();
        assert_eq!(records[name]["promise"]["source"], "pm-update");
    }
    assert_eq!(
        parents,
        BTreeSet::from([String::new(), "billing".to_owned()])
    );
    let public = serde_json::to_string(&promises::open_list(&fx.root, false, false).unwrap())
        .unwrap()
        .to_lowercase();
    assert!(!public.contains("deliver billing") && !public.contains("review the rollout"));
}

#[test]
fn the_next_plan_covers_every_promise_and_a_missing_update_is_explicit() {
    let fx = setup();
    assert_eq!(fx.plan(&[])["missing"], true);
    fx.save(TEXT);
    let plan = fx.plan(&["billing"]);
    assert_eq!(plan["missing"], false);
    let items = plan["items"].as_array().unwrap();
    assert_eq!(items.len(), 3, "{plan}");
    let billing = items.iter().find(|r| r["project"] == "billing").unwrap();
    assert_eq!(billing["covered"], true, "{plan}");
    assert_eq!(billing["session_project"], "billing", "{plan}");
    assert!(items.iter().all(|r| r["session_project"] != ""), "{plan}");

    let out = fx.run(&["day", "run", "--json"]);
    let run: Value = serde_json::from_str(&out).unwrap();
    let rows = run["pm_promises"]["items"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "{out}");
    assert!(!out.contains("Deliver billing") && !out.contains("\"project\": \"billing\""));
    for row in rows {
        for key in ["title", "project", "session_project"] {
            assert!(row.get(key).is_none(), "{key}: {row}");
        }
        assert!(row["weight"].as_f64().unwrap() > 0.0, "{row}");
    }
}

#[test]
fn the_next_draft_names_every_promise_and_learned_style_cannot_drop_one() {
    let fx = setup();
    fx.save(TEXT);
    let name = fx.titled("Deliver billing export");
    promises::close(&fx.root, &name, "done").unwrap();
    let draft = fx.draft(None);
    for part in [
        "Deliver billing export",
        "Review the rollout",
        "Share hiring notes",
        "done",
        "still open",
    ] {
        assert!(draft.contains(part), "{part}: {draft}");
    }
    let learned =
        json!({"days": 3, "cut": ["Yesterday's promise"], "parts": [], "rename": {}, "order": {}});
    let draft = fx.draft(Some(&learned));
    for part in ["Deliver billing export", "Share hiring notes"] {
        assert!(draft.contains(part), "{part}: {draft}");
    }
}

#[test]
fn edited_bullets_retire_removed_promises_and_never_reopen_done_ones() {
    let fx = setup();
    fx.save(TEXT);
    let name = fx.titled("Deliver billing export");
    promises::close(&fx.root, &name, "done").unwrap();
    fx.save(&TEXT.replace("- Share hiring notes\n", ""));
    assert_eq!(fx.open().len(), 1);
    let items = fx.items();
    assert_eq!(items.len(), 2, "{items:?}");
    assert!(items.iter().any(|r| r["status"] == "done"), "{items:?}");
}

#[test]
fn a_restored_bullet_reopens_a_dropped_promise_but_no_closed_one() {
    let fx = setup();
    let original = "Tomorrow\n- First task";
    fx.save(original);
    fx.save("Tomorrow\n- Replacement task");
    fx.save(original);
    let titles: Vec<Value> = fx.open().iter().map(|r| r["title"].clone()).collect();
    assert_eq!(titles, [json!("First task")]);
    promises::close(&fx.root, &fx.titled("First task"), "done").unwrap();
    fx.save(original);
    assert!(fx.open().is_empty());
}

#[test]
fn an_owner_drop_of_a_removed_bullet_stays() {
    let fx = setup();
    fx.save("Tomorrow\n- First task");
    let name = fx.titled("First task");
    fx.save("Tomorrow\n- Replacement task");
    promises::close(&fx.root, &name, "dropped").unwrap();
    fx.save("Tomorrow\n- First task");
    assert!(fx.open().is_empty());
    assert_eq!(fx.items()[0]["status"], "dropped");
}

#[test]
fn a_sent_edit_keeps_the_project_that_owns_its_link() {
    let fx = setup();
    fx.run(&["work", "project", "add", "invoices"]);
    let link = "https://tracker.example.test/export/41";
    projects::add_source(&fx.root, "invoices", "url", link).unwrap();
    fx.save(&format!("Tomorrow\n- Deliver export {link}"));
    assert_eq!(fx.open()[0]["parent"], "invoices");
    fx.save(&format!("Tomorrow\n- Deliver export and share it {link}"));
    assert_eq!(fx.open()[0]["parent"], "invoices");
}

#[test]
fn bullets_that_differ_only_in_case_get_one_promise_and_one_line() {
    let fx = setup();
    fx.save("Tomorrow\n- Deliver billing export\n- deliver BILLING export\n");
    assert_eq!(fx.open().len(), 1);
    assert_eq!(fx.items().len(), 1);
    assert_eq!(fx.draft(None).matches("Yesterday's promise:").count(), 1);
}

#[test]
fn day_start_records_an_update_that_was_saved_without_promises() {
    let fx = setup();
    std::fs::create_dir_all(fx.root.join("day")).unwrap();
    std::fs::write(fx.root.join(format!("day/pm-sent-{PRIOR}.md")), TEXT).unwrap();
    let before = fx.file();
    let plan = fx.plan(&[]);
    assert_eq!(plan["missing"], false, "{plan}");
    assert_eq!(plan["items"].as_array().unwrap().len(), 3, "{plan}");
    assert_eq!(plan["needs_recording"], true, "{plan}");
    assert!(fx.open().is_empty());
    assert_eq!(fx.file(), before, "reading the plan writes nothing");
    fx.run(&["day", "start"]);
    assert_eq!(fx.open().len(), 3);
    assert_eq!(fx.plan(&[])["needs_recording"], false);
}

/// Holds the first save inside its promise write and reports the second.
struct Gate {
    entered: Sender<&'static str>,
    release: Mutex<Receiver<()>>,
}

impl PromiseRecorder for Gate {
    fn record(&self, root: &Path, day: &str, value: &str, revision: &str) -> Result<()> {
        if value.contains("First task") {
            self.entered.send("first").unwrap();
            self.release
                .lock()
                .unwrap()
                .recv_timeout(Duration::from_secs(5))
                .unwrap();
        } else {
            self.entered.send("second").unwrap();
        }
        ProsePromises.record(root, day, value, revision)
    }
}

#[test]
fn concurrent_sent_saves_serialize_the_text_and_its_promises() {
    let fx = setup();
    let (entered, seen) = channel();
    let (release, held) = channel();
    let gate = std::sync::Arc::new(Gate {
        entered,
        release: Mutex::new(held),
    });
    let save = |body: &'static str| {
        let (root, gate) = (fx.root.clone(), gate.clone());
        std::thread::spawn(move || {
            pm_learn::save_sent(&root, PRIOR, body, None, &*gate).unwrap();
        })
    };
    let first = save("Tomorrow\n- First task");
    assert_eq!(seen.recv_timeout(Duration::from_secs(5)).unwrap(), "first");
    let second = save("Tomorrow\n- Second task");
    let early = seen.recv_timeout(Duration::from_millis(200));
    release.send(()).unwrap();
    first.join().unwrap();
    second.join().unwrap();
    assert!(
        early.is_err(),
        "the second save wrote before the first ended"
    );
    assert_eq!(
        pm_learn::pm_sent_text(&fx.root, PRIOR).unwrap().unwrap(),
        "Tomorrow\n- Second task"
    );
    let titles: Vec<Value> = fx.open().iter().map(|r| r["title"].clone()).collect();
    assert_eq!(titles, [json!("Second task")]);
}
