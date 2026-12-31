//! The audit runs as a separate process, with one encrypted vault per case.
use careerbrew_day::pm_learn::{self, receipt_relative, sent_relative, shown_relative};
use careerbrew_setup::value::to_canon;
use careerbrew_vault::{
    atomic::StoreError,
    store::{KeyProvider, Store},
    synthetic::key_for_data,
};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

const DRAFT: &str = "Synthetic original draft";
const EDIT: &str = "Synthetic distinct final body";
const ID: &str = "slack:C0FIXTURE:1793539800.000001";
const EVENTS: &str = "work/feed/events.jsonl";
const ORIGINALS: &str = "work/feed/originals.jsonl";

fn day(i: usize) -> String {
    format!("2026-11-{:02}", i + 1)
}

#[derive(PartialEq, Eq)]
struct Entry {
    mode: u32,
    modified: (i64, i64),
    content: Vec<u8>,
}

fn snapshot(home: &Path) -> BTreeMap<PathBuf, Entry> {
    fn visit(p: &Path, out: &mut BTreeMap<PathBuf, Entry>) {
        let stat = fs::symlink_metadata(p).unwrap();
        out.insert(
            p.to_owned(),
            Entry {
                mode: stat.mode(),
                modified: (stat.mtime(), stat.mtime_nsec()),
                content: if stat.is_file() {
                    fs::read(p).unwrap()
                } else {
                    vec![]
                },
            },
        );
        if stat.is_dir() {
            for e in fs::read_dir(p).unwrap() {
                visit(&e.unwrap().path(), out);
            }
        }
    }
    let mut entries = BTreeMap::new();
    visit(home, &mut entries);
    entries
}

struct Case {
    temp: tempfile::TempDir,
    root: PathBuf,
    key: PathBuf,
}

impl KeyProvider for Case {
    fn load_key(&self, create: bool) -> Result<String, StoreError> {
        key_for_data(&self.root, &self.key, create)
    }
}

impl Case {
    fn empty() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("records");
        let key = temp.path().join("keys/backup.key");
        Self { temp, root, key }
    }
    fn allowed() -> Self {
        let case = Self::empty();
        case.policy(true);
        case
    }
    fn policy(&self, allowed: bool) {
        self.json("plugins.lock.json", json!({"plugins":{"fixture":{}}}));
        self.yaml("plugins/fixture/careerbrew-plugin.yaml",json!({"name":"fixture","version":"1.0.0","policy":{"agent_may_read_business":allowed}}));
    }
    fn store(&self) -> Store<'_> {
        Store::new(&self.root, true, self)
    }
    fn json(&self, name: &str, value: Value) {
        self.store()
            .write_json(&self.root.join(name), &to_canon(&value))
            .unwrap();
    }
    fn yaml(&self, name: &str, value: Value) {
        self.store()
            .write_yaml(&self.root.join(name), &to_canon(&value))
            .unwrap();
    }
    fn lines(&self, name: &str, rows: &[Value]) {
        let rows = rows.iter().map(to_canon).collect::<Vec<_>>();
        self.store()
            .write_jsonl(&self.root.join(name), &rows)
            .unwrap();
    }
    fn shown(&self, i: usize) {
        self.json(&shown_relative(&day(i)), json!({"shown":DRAFT}));
    }
    fn sent(&self, i: usize, body: &str, receipt: bool) {
        self.store()
            .write_text(&self.root.join(sent_relative(&day(i))), body)
            .unwrap();
        if receipt {
            self.json(&receipt_relative(&day(i)), json!({"id":ID}));
        }
    }

    fn check(&self, last: usize, status: i32) -> Value {
        let before = snapshot(self.temp.path());
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_pm-sent-coverage"));
        let out = cmd
            .env_clear()
            .current_dir(repo)
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", self.temp.path())
            .env("CAREERBREW_HOME", &self.root)
            .env("CAREERBREW_KEY_FILE", &self.key)
            .env("CAREERBREW_ENCRYPT", "on")
            .env("TZ", "UTC")
            .args(["--from", &day(0), "--to", &day(last), "--json"])
            .output()
            .unwrap();
        assert!(
            before == snapshot(self.temp.path()),
            "audit changed the synthetic vault or keys"
        );
        assert_eq!(
            out.status.code(),
            Some(status),
            "status: {}\nstdout: {}\nstderr: {}",
            out.status,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8(out.stdout).unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        for canary in [
            DRAFT,
            EDIT,
            "C0FIXTURE",
            "1793539800",
            &day(0),
            "synthetic-",
            "malformed-canary",
        ] {
            assert!(!stdout.contains(canary) && !stderr.contains(canary));
        }
        if status == 2 {
            assert!(stdout.is_empty());
            assert_eq!(
                stderr.trim(),
                "PM coverage audit requires an owner terminal or business-read policy"
            );
            return Value::Null;
        }
        assert!(stderr.is_empty());
        let report: Value = serde_json::from_str(&stdout).unwrap();
        if status == 1 {
            assert_eq!(report, json!({"status":"incomplete"}));
        }
        report
    }
}

fn history(i: usize, text: &str) -> Value {
    json!({"day":day(i),"from":"sent","body":text})
}
fn defects(missing: u32, stale: u32, elsewhere: u32, duplicate: u32) -> Value {
    json!({"missing_history":missing,"stale_history":stale,"wrong_day_history":elsewhere,"duplicate_days":duplicate})
}

#[test]
fn identified_edits_exclude_unchanged_ambiguous_and_missing_drafts() {
    let c = Case::allowed();
    for i in [0, 1, 2, 3, 4, 6] {
        c.shown(i);
    }
    for i in 0..=5 {
        c.sent(i, if i == 4 { DRAFT } else { EDIT }, true);
    }
    c.sent(6, EDIT, false);
    c.lines(
        pm_learn::HISTORY,
        &[
            history(0, EDIT),
            history(2, "Synthetic stale text"),
            json!({"day":day(3),"from":"web","body":EDIT}),
            history(7, EDIT),
        ],
    );
    assert_eq!(
        c.check(6, 0),
        json!({
            "status":"ok","covered":1,"eligible":4,"rate":0.25,
            "excluded":{"no_shown_draft":1,"unidentified_source":1,"unchanged":1},
            "defects":defects(0,1,2,0)
        })
    );
}

#[test]
fn real_policy_and_empty_denominator() {
    let c = Case::allowed();
    let report = c.check(0, 0);
    assert_eq!(report["status"], "insufficient_data");
    assert_eq!(report["eligible"], 0);
    assert!(report["rate"].is_null());
    assert_eq!(report["defects"], defects(0, 0, 0, 0));
}

#[test]
fn missing_root_or_denied_policy_never_creates_or_changes_records() {
    let c = Case::empty();
    c.check(0, 2);
    assert!(!c.root.exists());
    c.shown(0);
    c.sent(0, EDIT, true);
    c.policy(false);
    c.check(0, 2);
}

#[test]
fn brief_feed_lock_allows_a_stable_read() {
    let c = Case::allowed();
    let feed = c.root.join("work/feed");
    fs::create_dir_all(&feed).unwrap();
    let lock = File::create(feed.join(".lock")).unwrap();
    lock.lock().unwrap();
    let holder = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        lock.unlock().unwrap();
    });
    let report = c.check(0, 0);
    holder.join().unwrap();
    assert_eq!(report["status"], "insufficient_data");
}

#[test]
fn contended_locks_return_no_counts() {
    let c = Case::allowed();
    c.shown(0);
    c.sent(0, EDIT, true);
    for name in [
        "day/.pm-sent-2026-11-01.lock",
        "day/.pm-edits.jsonl.lock",
        "work/feed/.lock",
    ] {
        let path = c.root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let lock = File::create(path).unwrap();
        lock.lock().unwrap();
        let started = Instant::now();
        c.check(0, 1);
        assert!(started.elapsed() < Duration::from_secs(2), "{name}");
    }
}

#[test]
fn missing_key_stays_missing() {
    let c = Case::allowed();
    c.shown(0);
    fs::remove_file(&c.key).unwrap();
    c.check(0, 1);
    assert!(!c.key.exists());
}

#[test]
fn bad_settings_are_content_free() {
    let c = Case::allowed();
    c.store()
        .write_text(&c.root.join("settings.yaml"), "malformed-canary: [")
        .unwrap();
    c.check(0, 1);
}

fn event(id: &str) -> Value {
    json!({"id":id,"source":"slack","actor":"me","channel":"synthetic-channel","at":"2026-11-01T16:00:00Z"})
}

#[test]
fn ambiguous_sources_are_excluded_even_for_identical_edits() {
    let c = Case::allowed();
    c.shown(0);
    c.yaml("settings.yaml", json!({"pm_slack":"#synthetic-channel"}));
    let ids = [ID, "slack:C0FIXTURE:1793539800.000002"];
    c.lines(EVENTS, &ids.map(event));
    c.lines(ORIGINALS, &ids.map(|id| json!({"id":id,"text":EDIT})));
    let report = c.check(0, 0);
    assert_eq!(report["excluded"]["unidentified_source"], 1);
    assert_eq!(report["eligible"], 0);
}

#[test]
fn unique_retained_channel_and_direct_messages_are_covered() {
    for target in ["#Synthetic-Channel", "synthetic-recipient"] {
        let c = Case::allowed();
        c.shown(0);
        let body = format!("{DRAFT} synthetic-project-canary retained edit");
        c.yaml("settings.yaml", json!({"pm_slack":target}));
        c.lines(EVENTS, &[event(ID)]);
        c.lines(ORIGINALS,&[json!({"id":ID,"text":body,"original":{"channel":{"is_im":true,"is_mpim":false,"name":target}}})]);
        c.lines(pm_learn::HISTORY, &[history(0, &body)]);
        assert!(!c.root.join(sent_relative(&day(0))).exists());
        assert!(!c.root.join(receipt_relative(&day(0))).exists());
        assert_eq!(
            c.check(0, 0),
            json!({"status":"ok","covered":1,"eligible":1,"rate":1.0,
            "excluded":{"no_shown_draft":0,"unidentified_source":0,"unchanged":0},"defects":defects(0,0,0,0)})
        );
    }
}

#[test]
fn rejected_sources_cannot_make_a_direct_message_eligible() {
    let c = Case::allowed();
    c.shown(0);
    c.yaml("settings.yaml", json!({"pm_slack":"synthetic-recipient"}));
    c.lines(EVENTS, &[event(ID)]);
    for (im, group) in [
        (json!(true), json!(true)),
        (json!(1), json!(false)),
        (json!(true), Value::Null),
    ] {
        c.lines(ORIGINALS,&[json!({"id":ID,"text":EDIT,"original":{"channel":{"is_im":im,"is_mpim":group,"name":"synthetic-recipient"}}})]);
        assert_eq!(c.check(0, 0)["excluded"]["unidentified_source"], 1);
    }
}

#[test]
fn distinct_bodies_and_latest_duplicate_decide_coverage() {
    let old = "Earlier distinct body";
    for (rows, expected, covered) in [
        (
            vec![history(0, old), history(0, EDIT)],
            defects(0, 0, 0, 1),
            1,
        ),
        (vec![history(7, old)], defects(1, 0, 0, 0), 0),
        (vec![history(7, EDIT)], defects(0, 0, 1, 0), 0),
        (
            vec![history(0, EDIT), history(0, old)],
            defects(0, 1, 0, 1),
            0,
        ),
    ] {
        let c = Case::allowed();
        c.shown(0);
        c.sent(0, EDIT, true);
        c.lines(pm_learn::HISTORY, &rows);
        let report = c.check(0, 0);
        assert_eq!(report["eligible"], 1);
        assert_eq!(report["covered"], covered);
        assert_eq!(report["defects"], expected);
    }
}

#[test]
fn matching_receipt_uses_the_retained_body_on_its_local_day() {
    let c = Case::allowed();
    c.shown(0);
    c.sent(0, "Earlier version", true);
    c.yaml("settings.yaml", json!({"timezone":"America/Toronto"}));
    c.lines(ORIGINALS, &[json!({"id":ID,"text":EDIT})]);
    c.lines(pm_learn::HISTORY, &[history(0, EDIT)]);
    for (at, covered) in [
        ("2026-11-02T01:00:00Z", 1),
        ("2026-11-02 01:00:00+00:00", 1),
        ("20261102T010000Z", 1),
        ("2026-11-01T23:59:60Z", 0),
        ("2026-11-02T16:00:00Z", 0),
        ("2026-11-01T16:00:00", 0),
    ] {
        let mut e = event(ID);
        e["at"] = json!(at);
        c.lines(EVENTS, &[e]);
        assert_eq!(c.check(0, 0)["covered"], covered);
    }
}

#[test]
fn strictest_installed_policy_wins_before_any_audit_input_is_read() {
    let c = Case::allowed();
    c.json(
        "plugins.lock.json",
        json!({"plugins":{"fixture":{},"strict":{}}}),
    );
    c.yaml(
        "plugins/strict/careerbrew-plugin.yaml",
        json!({"name":"strict","version":"1.0.0","policy":{"agent_may_read_business":false}}),
    );
    c.store()
        .write_text(&c.root.join("settings.yaml"), "malformed-canary: [")
        .unwrap();
    c.check(0, 2);
}

#[test]
fn invalid_receipts_and_unrelated_sources_do_not_identify_an_edit() {
    let c = Case::allowed();
    c.shown(0);
    c.sent(0, EDIT, true);
    let receipt = receipt_relative(&day(0));
    for bad in [
        json!({"id":ID,"extra":true}),
        json!({"id":"invalid"}),
        json!({"id":1}),
    ] {
        c.json(&receipt, bad);
        assert_eq!(c.check(0, 0)["excluded"]["unidentified_source"], 1);
    }
    let c = Case::allowed();
    c.shown(0);
    c.yaml("settings.yaml", json!({"pm_slack":"#synthetic-channel"}));
    c.lines(ORIGINALS, &[json!({"id":ID,"text":EDIT})]);
    for (field, value) in [
        ("personal", json!(true)),
        ("actor", json!("other")),
        ("source", json!("other")),
        ("channel", json!("other")),
        ("at", json!("invalid")),
    ] {
        let mut e = event(ID);
        e[field] = value;
        c.lines(EVENTS, &[e]);
        assert_eq!(c.check(0, 0)["excluded"]["unidentified_source"], 1);
    }
    c.lines(EVENTS, &[event(ID)]);
    c.lines(ORIGINALS, &[json!({"id":ID,"text":"xxx"})]);
    assert_eq!(c.check(0, 0)["excluded"]["unidentified_source"], 1);
}

#[test]
fn an_added_pm_line_becomes_a_lesson_after_two_updates() {
    let case = Case::empty();
    fs::create_dir(&case.root).unwrap();
    let result = Command::new(std::env::current_exe().unwrap())
        .env_clear()
        .env("HOME", case.temp.path())
        .env("CAREERBREW_HOME", &case.root)
        .env("CAREERBREW_KEY_FILE", &case.key)
        .env("CAREERBREW_ENCRYPT", "on")
        .args(["--exact", "pm_added_line_child", "--ignored"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        result.status.success() && stdout.contains("1 passed"),
        "{stdout}{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
#[ignore = "runs in a child process with a synthetic data root"]
fn pm_added_line_child() {
    let root = PathBuf::from(std::env::var_os("CAREERBREW_HOME").unwrap());
    let draft = "sample: delivered an example change.";
    let sent = format!("{draft}\nLed the planning meeting with design.");
    let rows = [1, 2].map(
        |i| json!({"day": day(i), "from": "sent", "draft": draft, "shown": draft, "body": sent}),
    );

    for (count, expected) in [(1, json!({})), (2, json!({"meeting": 2}))] {
        let learned = pm_learn::rules(&root, Some(&rows[..count])).unwrap();
        assert_eq!(learned["added"], expected);
    }
}
