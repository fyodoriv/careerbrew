//! Next-workday promises (#331). The Tomorrow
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
    let fx = bare(&["billing=*billing*"]);
    fx.run(&["work", "project", "add", "billing", "--title", "Billing"]);
    fx
}

/// A home with these ranking patterns and no project.
fn bare(priorities: &[&str]) -> Fx {
    let _env = ENV.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(".plaintext"), "").unwrap();
    std::env::set_var("HOME", &base);
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", base.join("backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_NOW", "2026-11-02T09:00:00-04:00");
    std::env::set_var("TZ", "America/Toronto");
    std::env::remove_var("CAREERBREW_ENCRYPT");
    let settings = serde_json::json!({
        "timezone": "America/Toronto", "work_checkouts": [], "project_priority": priorities
    });
    std::fs::write(root.join("settings.yaml"), settings.to_string()).unwrap();
    Fx {
        _dir: dir,
        root,
        _env,
    }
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
    fn written(&self) -> std::time::SystemTime {
        let file = self.root.join("work/projects.yaml");
        std::fs::metadata(file).unwrap().modified().unwrap()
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
    let written = fx.written();
    fx.save(TEXT);
    assert_eq!(
        fx.written(),
        written,
        "a repeat save writes no project file"
    );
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
    assert!(
        items
            .iter()
            .all(|r| r["session_project"].as_str().is_some_and(|s| !s.is_empty())),
        "{plan}"
    );
    let covered = || {
        let out = fx.run(&["day", "run", "--json"]);
        let run: Value = serde_json::from_str(&out).unwrap();
        let rows = run["pm_promises"]["items"].as_array().unwrap().clone();
        rows.iter().filter(|r| r["covered"] == true).count()
    };
    assert_eq!(covered(), 0, "no session is open yet");
    careerbrew_sessions::sessions::open_session(&fx.root, "billing", "billing-session").unwrap();
    assert_eq!(covered(), 1, "the open session covers its promise");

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
fn a_workday_without_an_update_keeps_the_last_sent_promises() {
    let fx = setup();
    // Thursday's update; Friday was a day off and has none.
    pm_learn::save_sent(&fx.root, "2026-10-29", TEXT, None, &ProsePromises).unwrap();
    let plan = fx.plan(&[]);
    assert_eq!(plan["missing"], false, "{plan}");
    assert_eq!(plan["from"], "2026-10-29");
    assert_eq!(plan["items"].as_array().unwrap().len(), 3);
}

#[test]
fn an_update_older_than_fourteen_days_is_missing() {
    let fx = setup();
    pm_learn::save_sent(&fx.root, "2026-10-16", TEXT, None, &ProsePromises).unwrap();
    let plan = fx.plan(&[]);
    assert_eq!(plan["missing"], true, "{plan}");
    assert_eq!(plan["from"], PRIOR);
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

    // The PM draft itself, after the owner cut the promise lines twice.
    let raw = fx.draft(None);
    for day in ["2026-10-28", "2026-10-29"] {
        pm_learn::remember(&fx.root, day, &raw, &raw).unwrap();
        pm_learn::record(&fx.root, day, "- Notes: Prototype work", "sent").unwrap();
    }
    let learned = pm_learn::rules(&fx.root, None).unwrap();
    assert!(
        learned["cut"].to_string().contains("Yesterday's promise"),
        "{learned}"
    );
    let weekday = |d| chrono::Datelike::weekday(&d).num_days_from_monday() < 5;
    let settings = pm_report::Settings {
        title: "PM update",
        via: "email",
        to: "",
        slack_source: false,
        ladder: ("generic-swe", "senior"),
    };
    let day = json!({"day": "2026-11-02", "done": {"Notes": ["Prototype work"]}, "details": {}});
    let drafted = pm_report::draft(&fx.root, &day, &settings, &[], &weekday).unwrap();
    let shown = drafted.answer["draft"].as_str().unwrap();
    assert!(shown.contains("Share hiring notes"), "{shown}");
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

impl Fx {
    fn tomorrow(&self, bullets: &[&str]) {
        self.save(&format!("Tomorrow\n- {}", bullets.join("\n- ")));
    }
    fn add(&self, name: &str) {
        self.run(&["work", "project", "add", name]);
    }
    fn source(&self, name: &str, kind: &str, reference: &str) {
        projects::add_source(&self.root, name, kind, reference).unwrap();
    }
    fn records(&self) -> Value {
        projects::load(&self.root).unwrap()
    }
    fn only(&self) -> Value {
        let rows = self.open();
        assert_eq!(rows.len(), 1, "{rows:?}");
        rows[0].clone()
    }
    fn open_names(&self) -> Vec<String> {
        self.open().iter().map(|r| text(&r["name"])).collect()
    }
    fn open_titles(&self) -> BTreeSet<String> {
        self.open().iter().map(|r| text(&r["title"])).collect()
    }
    fn close(&self, name: &str) {
        promises::close(&self.root, name, "done").unwrap();
    }
    /// A promise as an earlier release stored it: no identity proof.
    fn legacy(&self, key: &str, title: &str) -> String {
        let name = promises::name_for(&format!("pm-update:{PRIOR}:{key}"));
        let mut every = self.records();
        let mut row = projects::new_record();
        row["kind"] = json!("promise");
        row["title"] = json!(title.chars().take(200).collect::<String>().trim());
        row["promise"] = json!({"source": "pm-update", "pm_day": PRIOR,
            "event": format!("pm-update:{PRIOR}:{name}"), "due": "2026-11-02", "weight": 100,
            "to": "", "made_at": format!("{PRIOR}T00:00:00"), "steps": {}});
        every[&name] = row;
        projects::save(&self.root, &every).unwrap();
        name
    }
}

/// Project, source kind and reference.
type Source = (&'static str, &'static str, &'static str);

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// The parent and the saved target of one bullet, with these project sources.
fn parent_of(sources: &[(&str, &str, &str)], bullet: &str) -> (String, String) {
    let fx = bare(&[]);
    let mut added = BTreeSet::new();
    for (name, kind, reference) in sources {
        if added.insert(*name) {
            fx.add(name);
        }
        fx.source(name, kind, reference);
    }
    fx.tomorrow(&[bullet]);
    let row = fx.only();
    let record = fx.records()[text(&row["name"])].clone();
    (text(&row["parent"]), text(&record["sources"][0]["ref"]))
}

#[test]
fn a_parent_needs_one_active_project_that_the_link_names() {
    for (archived, expected) in [(false, ""), (true, "second")] {
        let fx = bare(&["first=*export*", "second=*export*"]);
        fx.add("first");
        fx.add("second");
        if archived {
            projects::archive(&fx.root, "first", true, false).unwrap();
        }
        fx.tomorrow(&["Deliver export"]);
        assert_eq!(fx.only()["parent"], expected, "archived: {archived}");
    }
    let fx = bare(&["billing=sample/export"]);
    fx.add("billing");
    fx.tomorrow(&["Review https://github.com/sample/export/pull/12"]);
    assert_eq!(fx.only()["parent"], "billing");
}

#[test]
fn a_wrapped_bullet_keeps_its_continuation_and_the_later_promises() {
    let fx = bare(&[]);
    fx.save("Tomorrow\n- Deliver export\n  and send the result\n- Review rollout");
    assert_eq!(
        fx.open_titles(),
        BTreeSet::from([
            "Deliver export and send the result".to_owned(),
            "Review rollout".to_owned()
        ])
    );
}

#[test]
fn a_parent_scope_uses_the_exact_declared_sources_only() {
    let repo = ("ledger", "repo", "acme/billing");
    let url = "https://tracker.example.test/work/41";
    let full = "https://tracker.example.test/work/41?view=full#summary";
    let thread = "https://example.slack.com/archives/C0123/p111";
    let cases: &[(&[Source], &str, &str)] = &[
        (
            &[repo],
            "Review https://github.com/acme/payroll/pull/12",
            "",
        ),
        (
            &[("ledger", "url", url)],
            "Review https://tracker.example.test/work/42",
            "",
        ),
        (
            &[("ledger", "url", full)],
            "Review https://tracker.example.test/work/41?view=other#summary",
            "",
        ),
        (
            &[("ledger", "url", full)],
            "Review https://tracker.example.test/work/41?view=full#other",
            "",
        ),
        (
            &[("ledger", "tracker", "PROJ-41")],
            "Review https://tracker.example.test/browse/PROJ-42",
            "",
        ),
        (
            &[repo],
            "Review https://unrelated.example.test/ledger-tools/overview",
            "",
        ),
        (
            &[
                ("alpha", "url", "https://github.com/acme/export/pull/12"),
                ("beta", "repo", "acme/export"),
            ],
            "Review https://github.com/acme/export/pull/12",
            "",
        ),
        (
            &[("ledger", "url", thread)],
            "Review https://example.slack.com/archives/C0123/p222",
            "",
        ),
        (
            &[repo],
            "Review https://github.com/acme/billing/pull/12",
            "ledger",
        ),
        (
            &[("ledger", "url", full)],
            "Review https://TRACKER.example.test/work/41?view=full#summary",
            "ledger",
        ),
        (
            &[("ledger", "tracker", "PROJ-41")],
            "Review https://tracker.example.test/browse/PROJ-41",
            "ledger",
        ),
        (
            &[("ledger", "chat", "C0123")],
            "Review https://example.slack.com/archives/C0123/p111",
            "ledger",
        ),
        (
            &[("ledger", "doc", "ExampleDoc42")],
            "Review https://docs.google.com/document/d/ExampleDoc42/edit",
            "ledger",
        ),
        (
            &[repo],
            "Review ledger output https://unrelated.example.test/notes",
            "ledger",
        ),
    ];
    for (sources, bullet, parent) in cases {
        assert_eq!(parent_of(sources, bullet).0, *parent, "{bullet}");
    }
}

#[test]
fn a_url_keeps_its_authority_and_the_explicit_target() {
    let url = "https://tracker.example.test/work/41";
    let query = "https://tracker.example.test/work/41?";
    let fragment = "https://tracker.example.test/work/41#";
    let repo = "acme/billing";
    let done_query = "https://tracker.example.test/work/41?q=done";
    let done_fragment = "https://tracker.example.test/work/41#done";
    let cases = [
        (
            "url",
            url,
            "HTTPS://unrelated.example.test/ledger-tools/overview",
            "",
        ),
        ("url", url, "HTTPS://TRACKER.example.test/work/41", "ledger"),
        ("url", url, "https://tracker.example.test/work/41.", ""),
        ("url", url, "https://tracker.example.test/work/41)", ""),
        (
            "url",
            done_query,
            "https://tracker.example.test/work/41?q=done.",
            "",
        ),
        (
            "url",
            done_fragment,
            "https://tracker.example.test/work/41#done)",
            "",
        ),
        (
            "url",
            "https://tracker.example.test:8443/work/41",
            "https://tracker.example.test:8444/work/41",
            "",
        ),
        (
            "url",
            "https://[2001:DB8::1%25en0]:8443/work/41",
            "https://[2001:db8::1%25en0]:8443/work/41",
            "ledger",
        ),
        (
            "url",
            "https://[2001:db8::1%25en0]:8443/work/41",
            "https://[2001:db8::1%25En0]:8443/work/41",
            "",
        ),
        (
            "url",
            "https://Reader@tracker.example.test/work/41",
            "https://reader@tracker.example.test/work/41",
            "",
        ),
        (
            "url",
            "https://straße.example.test/work/41",
            "https://strasse.example.test/work/41",
            "",
        ),
        ("url", url, query, ""),
        ("url", url, fragment, ""),
        ("url", query, query, "ledger"),
        ("url", fragment, fragment, "ledger"),
        (
            "repo",
            repo,
            "https://notgithub.com/acme/billing/pull/12",
            "",
        ),
        (
            "repo",
            repo,
            "https://github.attacker.test/acme/billing/pull/12",
            "",
        ),
        (
            "repo",
            repo,
            "https://github.com/acme/billing/pull/12",
            "ledger",
        ),
    ];
    for (kind, source, target, parent) in cases {
        let got = parent_of(&[("ledger", kind, source)], &format!("Review <{target}>"));
        assert_eq!(
            got,
            (parent.to_owned(), target.to_owned()),
            "{source} {target}"
        );
    }
}

#[test]
fn a_repository_needs_the_configured_github_origin() {
    let ghe = "https://code.example.test:8443/api/v3";
    let public = "https://api.github.com";
    let cases: &[(&[&str], &str, &str)] = &[
        (&[], "https://notgithub.com", ""),
        (&[], "https://github.attacker.test", ""),
        (&[], "https://github.com", "ledger"),
        (&[ghe], "https://code.example.test:8443", "ledger"),
        (&[ghe], "https://github.com", ""),
        (&[ghe], "https://code.attacker.test:8443", ""),
        (&[ghe], "https://code.example.test:8444", ""),
        (&[public], "https://github.com", "ledger"),
        (&[public, ghe], "https://github.com", ""),
    ];
    for ranked in [false, true] {
        for (apis, host, parent) in cases {
            let patterns: &[&str] = if ranked {
                &["ledger=acme/billing"]
            } else {
                &[]
            };
            let fx = bare(patterns);
            let sources: Vec<Value> = apis
                .iter()
                .map(|api| json!({"kind": "github", "api": api}))
                .collect();
            std::fs::create_dir_all(fx.root.join("work")).unwrap();
            let file = json!({ "sources": sources }).to_string();
            std::fs::write(fx.root.join("work/sources.yaml"), file).unwrap();
            fx.add("ledger");
            if !ranked {
                fx.source("ledger", "repo", "acme/billing");
            }
            fx.tomorrow(&[&format!("Review <{host}/acme/billing/pull/12>")]);
            assert_eq!(
                fx.only()["parent"],
                *parent,
                "{apis:?} {host} ranked: {ranked}"
            );
        }
    }
}

#[test]
fn distinct_url_targets_stay_distinct_promises() {
    for (first, second) in [
        ("/A", "/a"),
        ("/item?q=A", "/item?q=a"),
        ("/item#A", "/item#a"),
    ] {
        let fx = bare(&[]);
        let titles = [first, second].map(|t| format!("Review <https://tracker.example.test{t}>"));
        fx.tomorrow(&[&titles[0], &titles[1]]);
        assert_eq!(fx.open_titles(), titles.iter().cloned().collect());
        let items = fx.items();
        assert_eq!(items.len(), 2);
        assert_ne!(items[0]["promise"], items[1]["promise"]);
        assert_eq!(
            items
                .iter()
                .map(|r| text(&r["title"]))
                .collect::<BTreeSet<_>>(),
            fx.open_titles()
        );
        let draft = fx.draft(None);
        assert!(titles.iter().all(|t| draft.contains(t)), "{draft}");
        assert_eq!(draft.matches("Yesterday's promise:").count(), 2, "{draft}");
    }
    let fx = bare(&[]);
    fx.tomorrow(&["Review <https://tracker.example.test/A>"]);
    let old = text(&fx.only()["name"]);
    fx.close(&old);
    fx.tomorrow(&["Review <https://tracker.example.test/a>"]);
    let row = fx.only();
    assert_ne!(row["name"], old.as_str());
    assert_eq!(row["title"], "Review <https://tracker.example.test/a>");

    drop(fx);
    let fx = bare(&[]);
    fx.tomorrow(&[
        "Review <https://TRACKER.example.test/A>",
        "review <HTTPS://tracker.example.test/A>",
    ]);
    assert_eq!((fx.open().len(), fx.items().len()), (1, 1));
}

#[test]
fn a_promise_from_an_earlier_release_keeps_its_closure_only_for_the_same_target() {
    for (stored, sent, same) in [
        (
            "Review <https://TRACKER.example.test/A>",
            "review <HTTPS://tracker.example.test/A>",
            true,
        ),
        (
            "Review <https://tracker.example.test/A>",
            "Review <https://tracker.example.test/a>",
            false,
        ),
        ("Deliver billing export", "deliver BILLING export", true),
    ] {
        let fx = bare(&[]);
        let name = fx.legacy(&stored.to_lowercase(), stored);
        fx.close(&name);
        fx.tomorrow(&[sent]);
        let item = fx.items()[0].clone();
        assert_eq!(item["promise"] == name.as_str(), same, "{sent}: {item}");
        assert_eq!(item["status"], if same { "done" } else { "still open" });
        assert_eq!(item["title"], if same { stored } else { sent });
    }
    let fx = bare(&[]);
    let title = "Review <https://tracker.example.test/A>";
    let name = fx.legacy(&title.to_lowercase(), title);
    fx.tomorrow(&["Replacement"]);
    fx.tomorrow(&[title]);
    let row = fx.only();
    assert_eq!(
        (text(&row["name"]), text(&row["title"])),
        (name, title.to_owned())
    );
}

#[test]
fn a_malformed_link_is_saved_as_written_and_keeps_its_closure() {
    let bad = "Review <https://[invalid>";
    let fx = bare(&[]);
    fx.tomorrow(&[bad]);
    let row = fx.only();
    assert_eq!((&row["title"], &row["parent"]), (&json!(bad), &json!("")));
    let name = text(&row["name"]);
    assert_eq!(fx.records()[&name]["sources"][0]["ref"], "https://[invalid");
    fx.close(&name);
    fx.tomorrow(&[bad]);
    let item = fx.items()[0].clone();
    assert_eq!(
        (&item["promise"], &item["status"]),
        (&json!(name), &json!("done"))
    );
    assert_eq!(item["title"], bad);
    assert!(fx.open().is_empty());

    drop(fx);
    for titles in [
        [bad, "Review <https://tracker.example.test/A>"],
        ["Review <https://[Invalid>", bad],
    ] {
        let fx = bare(&[]);
        fx.tomorrow(&titles);
        assert_eq!(fx.open_titles(), titles.map(str::to_owned).into());
        let items = fx.items();
        assert_eq!(items.len(), 2);
        assert_ne!(items[0]["promise"], items[1]["promise"]);
        let draft = fx.draft(None);
        assert!(titles.iter().all(|t| draft.contains(t)), "{draft}");
        assert_eq!(draft.matches("Yesterday's promise:").count(), 2, "{draft}");
    }

    let fx = bare(&[]);
    fx.add("ledger");
    std::fs::create_dir_all(fx.root.join("day")).unwrap();
    let sent = fx.root.join(format!("day/pm-sent-{PRIOR}.md"));
    std::fs::write(sent, format!("Tomorrow\n- {bad}")).unwrap();
    let before = fx.file();
    let plan = fx.plan(&[]);
    assert_eq!(plan["needs_recording"], true, "{plan}");
    assert_eq!(plan["items"].as_array().unwrap().len(), 1, "{plan}");
    assert_eq!(plan["items"][0]["title"], bad);
    assert_eq!(fx.file(), before);
}

const REPO: &str = "https://github.com/acme/export";
const PROSE: &str = r#"url-v2:["",["https","github.com","/acme/export","","",false,false],""]"#;

#[test]
fn prose_that_looks_like_a_url_key_never_takes_a_url_identity() {
    let fx = bare(&[]);
    fx.tomorrow(&[REPO, PROSE]);
    assert_eq!(fx.open_titles(), [REPO, PROSE].map(str::to_owned).into());
    let items = fx.items();
    assert_eq!(items.len(), 2);
    assert_ne!(items[0]["promise"], items[1]["promise"]);
    let shown: BTreeSet<String> = items.iter().map(|r| text(&r["title"])).collect();
    assert_eq!(shown, [REPO, PROSE].map(str::to_owned).into());
    let draft = fx.draft(None);
    assert!(draft.contains(REPO) && draft.contains(PROSE), "{draft}");
    assert_eq!(draft.matches("Yesterday's promise:").count(), 2, "{draft}");

    drop(fx);
    let fx = bare(&[]);
    fx.tomorrow(&[REPO]);
    let old = text(&fx.only()["name"]);
    fx.close(&old);
    let history = fx.records()[&old].clone();
    fx.tomorrow(&[PROSE]);
    let row = fx.only();
    assert_ne!(row["name"], old.as_str());
    assert_eq!(row["title"], PROSE);
    assert_eq!(fx.records()[&old], history);
    let item = fx.items()[0].clone();
    assert_eq!(
        (&item["promise"], &item["title"]),
        (&row["name"], &json!(PROSE))
    );
    assert_eq!(item["status"], "still open");
    let draft = fx.draft(None);
    assert!(
        draft.contains(PROSE) && draft.contains("still open"),
        "{draft}"
    );
}

#[test]
fn an_older_url_record_keeps_its_id_beside_the_same_text_as_prose() {
    let fx = bare(&[]);
    let old = fx.legacy(PROSE, REPO);
    fx.close(&old);
    let history = fx.records()[&old].clone();
    fx.tomorrow(&["HTTPS://GITHUB.COM/acme/export"]);
    let item = fx.items()[0].clone();
    assert_eq!(
        (&item["promise"], &item["status"]),
        (&json!(old), &json!("done"))
    );
    assert_eq!(fx.records()[&old], history);
    assert!(fx.open().is_empty());

    fx.tomorrow(&[REPO, PROSE]);
    let row = fx.only();
    assert_ne!(row["name"], old.as_str());
    assert_eq!(row["title"], PROSE);
    let fallback = text(&row["name"]);
    fx.tomorrow(&[PROSE, REPO]);
    assert_eq!(fx.open_names(), std::slice::from_ref(&fallback));
    assert_eq!(fx.records()[&old], history);
    projects::remove(&fx.root, &old).unwrap();
    fx.tomorrow(&[PROSE]);
    fx.tomorrow(&[PROSE]);
    assert_eq!(fx.open_names(), std::slice::from_ref(&fallback));
    assert_eq!(fx.items()[0]["promise"], fallback.as_str());

    drop(fx);
    let fx = bare(&[]);
    let old = fx.legacy(&PROSE.to_lowercase(), PROSE);
    fx.close(&old);
    let history = fx.records()[&old].clone();
    fx.tomorrow(&[PROSE, REPO]);
    let row = fx.only();
    assert_ne!(row["name"], old.as_str());
    assert_eq!(row["title"], REPO);
    assert_eq!(fx.records()[&old], history);
    let got: BTreeSet<String> = fx.items().iter().map(|r| text(&r["promise"])).collect();
    assert_eq!(got, BTreeSet::from([old, text(&row["name"])]));
}

/// The stored, planned, drafted and piped views of one long promise.
fn long_views(fx: &Fx, title: &str, name: &str, status: &str) {
    let record = fx.records()[name].clone();
    let shown = text(&record["title"]);
    let cut: String = title.chars().take(200).collect();
    assert_eq!(shown, cut.trim());
    let item = fx.items()[0].clone();
    assert_eq!(item["promise"], name, "{item}");
    assert_eq!(
        (&item["title"], &item["status"]),
        (&json!(shown), &json!(status))
    );
    let draft = fx.draft(None);
    assert!(draft.contains(&shown) && draft.contains(status), "{draft}");
    if let Some(proof) = record["promise"]["identity_digest"].as_str() {
        assert_eq!(proof.len(), 24);
        assert!(proof.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')));
    }
    let public = fx.run(&["day", "run", "--json"]);
    assert!(
        !public.contains(&shown) && !public.contains("identity_digest"),
        "{public}"
    );
}

#[test]
fn a_long_bullet_keeps_one_identity_past_the_shown_limit() {
    let prose = format!(
        "Deliver the synthetic promise {}ending",
        "details ".repeat(35)
    );
    let late = format!(
        "Review {}https://tracker.example.test/item/A",
        "synthetic details ".repeat(16)
    );
    for title in [prose, late] {
        let fx = bare(&[]);
        fx.tomorrow(&[&title]);
        let name = text(&fx.only()["name"]);
        fx.tomorrow(&[&title]);
        assert_eq!(fx.open_names(), std::slice::from_ref(&name));
        assert!(fx.records()[&name]["promise"]["identity_digest"].is_string());
        long_views(&fx, &title, &name, "still open");
        fx.close(&name);
        let history = fx.records()[&name].clone();
        fx.tomorrow(&[&title]);
        assert!(fx.open().is_empty());
        assert_eq!(fx.records()[&name], history);
        long_views(&fx, &title, &name, "done");
    }
}

#[test]
fn a_long_url_keeps_a_proven_closure_and_a_changed_tail_is_new() {
    let path = format!("{}A", "path".repeat(55));
    let url = format!("https://tracker.example.test/{path}");
    let key =
        format!(r#"url-v2:["",["https","tracker.example.test","/{path}","","",false,false],""]"#);
    let fx = bare(&[]);
    let name = fx.legacy(&key, &url);
    fx.close(&name);
    let history = fx.records()[&name].clone();
    fx.tomorrow(&[&url]);
    assert!(fx.open().is_empty());
    assert_eq!(fx.records()[&name], history);
    long_views(&fx, &url, &name, "done");

    drop(fx);
    let fx = bare(&[]);
    fx.tomorrow(&[&url]);
    let old = text(&fx.only()["name"]);
    fx.close(&old);
    let history = fx.records()[&old].clone();
    let changed = format!("{}a", &url[..url.len() - 1]);
    fx.tomorrow(&[&changed]);
    let new = text(&fx.only()["name"]);
    assert_ne!(new, old);
    assert_eq!(fx.records()[&old], history);
    assert_ne!(
        fx.records()[&new]["promise"]["identity_digest"],
        history["promise"]["identity_digest"]
    );
    long_views(&fx, &changed, &new, "still open");
}

#[test]
fn a_future_section_heading_starts_the_promises_once() {
    for heading in ["Tomorrow (Mon)", "## Tomorrow - Monday:", "**Next week**"] {
        let fx = bare(&[]);
        let body = format!(
            "Today\n- Shipped an earlier sample\n\n{heading}\n- Ship the sample\n\nRisks\n- Do not track this"
        );
        fx.save(&body);
        fx.save(&body);
        let row = fx.only();
        assert_eq!(
            (&row["title"], &row["due"]),
            (&json!("Ship the sample"), &json!("2026-11-02"))
        );
        let items = fx.items();
        assert_eq!(items.len(), 1, "{heading}");
        assert_eq!(
            (&items[0]["promise"], &items[0]["recorded"]),
            (&row["name"], &json!(true))
        );
        assert_eq!(items[0]["title"], "Ship the sample", "{heading}");
        assert_eq!(items[0]["due"], "2026-11-02", "{heading}");
        assert!(fx.draft(None).contains("Ship the sample"), "{heading}");
    }
}

#[test]
fn the_tomorrow_bullets_stop_where_the_python_reader_stopped() {
    let cases: &[(&str, &[&str])] = &[
        (
            "Today\n- Earlier\n*Tomorrow*\n- Keep\nRisks\n- Ignore",
            &["Keep"],
        ),
        (
            "Tomorrow roadmap\n- Ignore\nTomorrow (Monsoon)\n- Ignore\nNext week preview\n- Ignore",
            &[],
        ),
        (
            "Tomorrow\n- Keep\nToday\n- Ignore\nTomorrow\n- Also ignore",
            &["Keep"],
        ),
        (
            "Tomorrow\n- Ship\n  the sample\n\n1. Check\n2. Check",
            &["Ship the sample", "Check"],
        ),
        (
            "Today\n* Tomorrow (Mon)\n- Ignore\n* Next week\n- Also ignore",
            &[],
        ),
        (
            "Tomorrow\n* Tomorrow (Mon)\n- Keep",
            &["Tomorrow (Mon)", "Keep"],
        ),
        ("Tomorrow\n- First\nNext week\n- Second", &["First"]),
        ("Next week\n- First\nTomorrow (Mon)\n- Second", &["First"]),
        ("Next week\n- First\nTomorrow\n- Second", &["First"]),
        ("Tomorrow (Mon)\n- First\nTomorrow\n- Second", &["First"]),
        (
            "Tomorrow\n- First\nTomorrow\n- Second",
            &["First", "Second"],
        ),
    ];
    for (body, expected) in cases {
        assert_eq!(careerbrew_day::promises::bullets(body), *expected, "{body}");
    }
}
