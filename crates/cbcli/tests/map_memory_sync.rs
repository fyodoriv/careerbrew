//! Project memory sync (#2088 Part A): a memory file
//! edit updates its project, matching work-tool items become dated notes once,
//! and personal events never go there. The expected values are the ones the
//! Python tests assert. Synthetic data only.
mod port_home;
use careerbrew_feed::{feed, ComponentProvider};
use careerbrew_live::live::Provider;
use careerbrew_memory::{memory_sync, research};
use careerbrew_projects::projects;
use port_home::Home;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The clock and the data root are process environment, so one test runs at a
/// time.
static ENV: Mutex<()> = Mutex::new(());
const NOW: &str = "2026-10-21T16:00:00";
const EDIT: &str = "\nstatus: schema frozen, migration next week\ntrackers: PROJ-7\nchannels: #eng-billing\nlinks: search, no-such-project\nPROJ-44 is blocked on the UTF-8 fix (ISO-8601 dates)\n- design doc: https://docs.google.com/document/d/doc-billing-9/edit\n- repo: [billing](https://github.com/acme/billing).\n";
const RULES: &str = "rules:\n  - {name: family, when: {text: [dentist]}, personal: true}\n";
const MENTION: &str = "slack:C0BILL:1792594800.000300";
const LEDGER_MENTION: &str = "slack:C0LED:1792594800.000400";
const CHILD_NOTES: [&str; 2] = [
    "- 2026-10-20 jira: LED-4: Ledger cutover <https://jira.example.com/browse/LED-4>",
    "- 2026-10-21 slack: Mention from ana in #eng-ledger <https://example.slack.com/archives/C0LED/p1>",
];

struct Fx {
    home: Home,
    /// The billing project's memory file, outside the data root.
    mem: PathBuf,
    _env: MutexGuard<'static, ()>,
}

/// The `search` project, and `billing` with an agent's notes file as memory.
fn billing() -> Fx {
    let _env = ENV.lock().unwrap_or_else(PoisonError::into_inner);
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let mem = home.base.join("agent-memory/billing-research-log.md");
    std::fs::create_dir_all(mem.parent().unwrap()).unwrap();
    std::fs::write(&mem, "# billing research log\n\nNotes.\n").unwrap();
    drop(home.front(NOW));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    let fx = Fx { home, mem, _env };
    fx.run(&["work", "project", "add", "search"]);
    fx.source("search", "tracker", "OPS-1");
    fx.run(&[
        "work",
        "project",
        "add",
        "billing",
        "--memory",
        fx.mem.to_str().unwrap(),
    ]);
    fx.source("billing", "tracker", "PROJ-1");
    fx
}

/// `billing` with a channel, a repo, a pattern, a feed and saved evidence.
fn items() -> Fx {
    let fx = billing();
    fx.source("billing", "chat", "#eng-billing");
    fx.source("billing", "repo", "acme/billing");
    fx.home.write(
        "settings.yaml",
        "timezone: Etc/UTC\nproject_priority:\n- billing=*invoice*\n",
    );
    fx.home.write("work/feed-rules.yaml", RULES);
    fx.ingest(&[
        json!({"id": MENTION, "source": "slack", "kind": "mention", "at": "2026-10-21T14:00:00Z",
            "title": "Mention from sam in #eng-billing", "channel": "eng-billing",
            "url": "https://example.slack.com/archives/C0BILL/p1", "to_me": true}),
        json!({"id": "pagerduty:Q9", "source": "pagerduty", "kind": "page", "at": "2026-10-21T15:00:00Z",
            "title": "Page: Invoice export failing",
            "url": "https://example.pagerduty.com/incidents/Q9", "to_me": true}),
        json!({"id": "slack:C0RAND:2", "source": "slack", "kind": "message",
            "at": "2026-10-21T14:10:00Z", "title": "ana in #random", "channel": "random"}),
        json!({"id": "slack:C0BILL:3", "source": "slack", "kind": "message",
            "at": "2026-10-21T14:20:00Z", "title": "monitor in #eng-billing",
            "channel": "eng-billing", "actor": "bot"}),
        json!({"id": "slack:D0PAT:4", "source": "slack", "kind": "dm", "at": "2026-10-21T14:30:00Z",
            "title": "PROJ-1 retro moved", "text": "after the dentist"}),
        json!({"id": "outlook:EVP", "source": "outlook", "kind": "meeting",
            "at": "2026-10-21T12:00:00Z", "title": "Organized: PROJ-1 sync", "actor": "me",
            "personal": true}),
    ]);
    fx.evidence(&[
        (
            "jira:PROJ-7",
            "jira",
            "PROJ-7: Freeze the schema",
            "2026-10-20T12:00:00.000+0000",
            "https://jira.example.com/browse/PROJ-7",
        ),
        (
            "pr:acme/billing#41",
            "pr",
            "feat: invoice export",
            "2026-10-19T10:00:00Z",
            "https://github.com/acme/billing/pull/41",
        ),
        (
            "jira:OPS-9",
            "jira",
            "OPS-9: Reindex",
            "2026-10-20T12:00:00Z",
            "https://jira.example.com/browse/OPS-9",
        ),
        (
            "jira:PROJ-3",
            "jira",
            "PROJ-3: Old work",
            "2026-09-01T12:00:00Z",
            "https://jira.example.com/browse/PROJ-3",
        ),
        (
            "slack:1792594800.000300",
            "slack",
            "Recognition in #eng-billing",
            "2026-10-21T14:00:00Z",
            "https://example.slack.com/archives/C0BILL/p1",
        ),
    ]);
    fx
}

/// `billing`'s child `ledger` has no notes path.
fn ledger() -> Fx {
    let fx = billing();
    fx.run(&["work", "project", "add", "ledger", "--parent", "billing"]);
    fx.source("ledger", "chat", "#eng-ledger");
    fx.source("ledger", "tracker", "LED-4");
    fx.home.write("work/feed-rules.yaml", RULES);
    fx.ingest(&[
        json!({"id": LEDGER_MENTION, "source": "slack", "kind": "mention",
            "at": "2026-10-21T14:00:00Z", "title": "Mention from ana in #eng-ledger",
            "channel": "eng-ledger", "url": "https://example.slack.com/archives/C0LED/p1",
            "to_me": true}),
        json!({"id": "slack:D0PAT:5", "source": "slack", "kind": "dm", "at": "2026-10-21T14:30:00Z",
            "title": "LED-4 retro moved", "text": "after the dentist"}),
    ]);
    fx.evidence(&[(
        "jira:LED-4",
        "jira",
        "LED-4: Ledger cutover",
        "2026-10-20T12:00:00Z",
        "https://jira.example.com/browse/LED-4",
    )]);
    fx
}

fn notes(path: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap();
    let dated = text.lines().filter(|l| l.starts_with("- 2026-"));
    dated.map(str::to_owned).collect()
}

/// The note lines under the `work tools` sections headed with this project.
fn tagged(path: &Path, name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in std::fs::read_to_string(path).unwrap().lines() {
        if line.starts_with('#') {
            inside = line.starts_with("## ")
                && line.contains(" work tools: ")
                && line.ends_with(&format!("(project {name})"));
        } else if inside && line.starts_with("- ") {
            out.push(line.to_owned());
        }
    }
    out
}

impl Fx {
    fn root(&self) -> &Path {
        &self.home.data
    }
    fn run(&self, args: &[&str]) -> String {
        self.home
            .ok(&std::env::var("CAREERBREW_NOW").unwrap(), args)
    }
    fn source(&self, name: &str, kind: &str, reference: &str) {
        projects::add_source(self.root(), name, kind, reference).unwrap();
    }
    fn ingest(&self, items: &[Value]) {
        let components: &dyn ComponentProvider = &Provider;
        feed::ingest(self.root(), items, "user", "", &[], components).unwrap();
    }
    fn evidence(&self, rows: &[(&str, &str, &str, &str, &str)]) {
        let text: String = rows
            .iter()
            .map(|(id, kind, title, at, url)| {
                let row = json!({"id": id, "kind": kind, "title": title, "at": at, "url": url});
                format!("{row}\n")
            })
            .collect();
        self.home.write("work/evidence.jsonl", &text);
    }
    fn text(&self) -> String {
        std::fs::read_to_string(&self.mem).unwrap()
    }
    fn append(&self, more: &str) {
        std::fs::write(&self.mem, self.text() + more).unwrap();
    }
    fn project(&self, name: &str) -> Value {
        projects::load(self.root()).unwrap()[name].clone()
    }
    fn sources(&self, name: &str) -> BTreeSet<(String, String)> {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        self.project(name)["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| (text(&s["kind"]), text(&s["ref"])))
            .collect()
    }
    fn has(&self, name: &str, kind: &str, reference: &str) -> bool {
        self.sources(name)
            .contains(&(kind.to_owned(), reference.to_owned()))
    }
    fn memory_source(&self, name: &str) -> Value {
        let project = self.project(name);
        let rows = project["sources"].as_array().unwrap();
        rows.iter().find(|s| s["kind"] == "memory").unwrap().clone()
    }
    fn read(&self) -> Value {
        memory_sync::sync_in(self.root()).unwrap()
    }
    fn write(&self) -> Value {
        memory_sync::sync_out(self.root(), true).unwrap()
    }
    /// A plugin whose policy lets an agent read business data.
    fn let_business(&self) {
        let at = "2026-10-01T09:00:00+00:00";
        let lock = json!({"plugins": {"acme": {"commands": [], "exec_allowed": false,
            "extends": null, "first_installed_at": at, "installed_at": at,
            "local_path": "/synthetic/p", "name": "acme", "origin": "plugin:acme",
            "source": "local-folder", "tree_sha256": "0".repeat(64), "version": "0.1.0"}}});
        self.home.write(
            "plugins/acme/careerbrew-plugin.yaml",
            "name: acme\nversion: 0.1.0\npolicy:\n  agent_may_read_business: true\n",
        );
        self.home.write("plugins.lock.json", &lock.to_string());
    }
    fn mark_personal(&self, id: &str) -> String {
        self.run(&["work", "feed", "mark", id, "personal"])
    }
}

#[test]
fn a_memory_edit_updates_its_project_once() {
    let fx = billing();
    fx.append(EDIT);
    let got = fx.read();
    assert_eq!(
        (&got["files"], &got["links"], &got["status"]),
        (&json!(1), &json!(1), &json!(1)),
        "{got}"
    );
    for (kind, reference) in [
        ("tracker", "PROJ-7"),
        ("tracker", "PROJ-44"),
        ("chat", "#eng-billing"),
        ("doc", "doc-billing-9"),
        ("repo", "acme/billing"),
    ] {
        assert!(fx.has("billing", kind, reference), "{kind} {reference}");
    }
    let refs: Vec<String> = fx.sources("billing").into_iter().map(|s| s.1).collect();
    assert!(
        !refs.iter().any(|r| r == "UTF-8" || r == "ISO-8601"),
        "{refs:?}"
    );
    assert_eq!(fx.project("billing")["links"], json!(["search"]));
    let source = fx.memory_source("billing");
    assert_eq!(source["status"], "schema frozen, migration next week");
    assert!(source["checked_at"]
        .as_str()
        .is_some_and(|at| !at.is_empty()));
    assert_eq!(fx.read()["files"], 0, "parsed once per change");
}

#[test]
fn a_change_is_found_by_content_and_not_by_time() {
    let fx = billing();
    fx.read();
    let time = std::fs::metadata(&fx.mem).unwrap().modified().unwrap();
    let touch = || {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&fx.mem)
            .unwrap();
        file.set_modified(time + std::time::Duration::from_secs(3600))
            .unwrap();
    };
    touch();
    assert_eq!(fx.read()["files"], 0);
    fx.append("trackers: PROJ-8\n");
    touch();
    assert_eq!(fx.read()["files"], 1);
    assert!(fx.has("billing", "tracker", "PROJ-8"));
}

#[test]
fn careerbrews_own_sections_are_never_parsed_back() {
    let fx = billing();
    fx.append("\n## 2026-10-20 work tools: 1 new item(s)\n\n- 2026-10-20 slack: Mention in #x <https://example.slack.com/archives/C0OTHER/p1>\n\n## 2026-10-19 tracker PROJ-1: Billing\n\n- status: In Progress; updated 2026-10-19\n\n## My notes\n\nstatus: green\n");
    fx.read();
    assert!(!fx.has("billing", "chat", "C0OTHER"));
    assert_eq!(fx.memory_source("billing")["status"], "green");
}

#[test]
fn an_older_file_keeps_the_owners_bullets_under_the_old_sections() {
    let fx = billing();
    std::fs::write(&fx.mem, "# notes\n\n## 2026-10-01 doc doc-x: PRD\n\n- Decision: freeze\n- status: blocked on infra\n- repo: https://github.com/acme/ledger\n\n## 2026-10-02 tracker PROJ-1: Billing\n\n- status: In Progress; updated 2026-10-02\n- child PROJ-12: Done\n\n## 2026-10-03 chat #eng-billing: #eng-billing\n\n- 2 message(s) since the last check\n- https://example.slack.com/archives/C0BILL/p9\n\n## 2026-10-04 work tools: 1 new item(s)\n\n- 2026-10-04 slack: Mention in #x <https://example.slack.com/archives/C0OTHER/p1>\n- repo: https://github.com/acme/payments\n").unwrap();
    let got = fx.read();
    assert!(fx.has("billing", "repo", "acme/ledger") && fx.has("billing", "repo", "acme/payments"));
    assert_eq!(fx.memory_source("billing")["status"], "blocked on infra");
    for (kind, reference) in [
        ("tracker", "PROJ-12"),
        ("chat", "C0BILL"),
        ("chat", "C0OTHER"),
    ] {
        assert!(!fx.has("billing", kind, reference), "{kind} {reference}");
    }
    assert_eq!(
        (&got["sources"], &got["status"]),
        (&json!(2), &json!(1)),
        "{got}"
    );
}

#[test]
fn a_write_made_while_the_sync_is_off_is_never_read_back() {
    let fx = billing();
    fx.read();
    fx.home.write(
        "settings.yaml",
        "timezone: Etc/UTC\nproject_memory_sync: false\n",
    );
    fx.append("trackers: PROJ-9\n");
    let lines = ["see https://example.com/from-careerbrew".to_owned()];
    research::write_memory(fx.root(), "billing", "2026-10-21 doc d1: PRD", &lines).unwrap();
    fx.home.write(
        "settings.yaml",
        "timezone: Etc/UTC\nproject_memory_sync: true\n",
    );
    assert_eq!(fx.read()["files"], 1);
    assert!(!fx.has("billing", "url", "https://example.com/from-careerbrew"));
    assert!(fx.has("billing", "tracker", "PROJ-9"));
}

#[test]
fn a_memory_set_later_gets_its_source_and_status() {
    let fx = billing();
    let other = fx.home.base.join("search-notes.md");
    std::fs::write(&other, "status: indexing paused\n").unwrap();
    let path = other.to_str().unwrap();
    fx.run(&["work", "project", "memory", "search", path]);
    fx.read();
    assert!(
        fx.has("search", "memory", path),
        "{:?}",
        fx.sources("search")
    );
    assert_eq!(fx.memory_source("search")["status"], "indexing paused");
}

#[test]
fn a_memory_under_the_data_root_syncs_both_ways_and_stays_encrypted() {
    let fx = billing();
    fx.run(&[
        "work",
        "project",
        "add",
        "ledger",
        "--memory",
        "work/ledger-notes.md",
    ]);
    let path = fx.root().join("work/ledger-notes.md");
    std::fs::remove_file(fx.root().join(".plaintext")).unwrap();
    let context = careerbrew_vault::transfer::Context::from_env().unwrap();
    context
        .store()
        .write_text(&path, "trackers: LED-4\n")
        .unwrap();
    fx.read();
    assert!(fx.has("ledger", "tracker", "LED-4"));
    fx.ingest(&[
        json!({"id": "u:1", "at": "2026-10-21T14:00:00Z", "title": "LED-4 cutover booked"}),
    ]);
    assert_eq!(fx.write()["notes"], 1);
    let raw = std::fs::read(&path).unwrap();
    assert!(raw.starts_with(careerbrew_vault::MAGIC));
    assert!(
        !String::from_utf8_lossy(&raw).contains("cutover"),
        "still ciphertext on disk"
    );
    assert!(context
        .store()
        .read_text(&path, None, false)
        .unwrap()
        .unwrap()
        .contains("LED-4 cutover booked"));
    assert_eq!(fx.read()["files"], 0, "its own write is not a change");
}

#[test]
fn matching_items_become_dated_notes_with_their_link_once() {
    let fx = items();
    let got = fx.write();
    assert_eq!(
        (&got["notes"], &got["projects"]),
        (&json!(4), &json!(1)),
        "{got}"
    );
    assert_eq!(
        notes(&fx.mem),
        [
            "- 2026-10-19 pr: feat: invoice export <https://github.com/acme/billing/pull/41>",
            "- 2026-10-20 jira: PROJ-7: Freeze the schema <https://jira.example.com/browse/PROJ-7>",
            "- 2026-10-21 slack: Mention from sam in #eng-billing <https://example.slack.com/archives/C0BILL/p1>",
            "- 2026-10-21 pagerduty: Page: Invoice export failing <https://example.pagerduty.com/incidents/Q9>",
        ]
    );
    let text = fx.text();
    assert!(
        text.contains("## 2026-10-21 work tools: 4 new item(s)"),
        "{text}"
    );
    for absent in [
        "#random",
        "monitor",
        "OPS-9",
        "PROJ-3",
        "Recognition",
        "retro moved",
        "PROJ-1 sync",
    ] {
        assert!(!text.contains(absent), "{absent}");
    }
    assert_eq!(fx.write()["notes"], 0);
    std::fs::remove_file(fx.root().join("work/memory-sync.json")).unwrap();
    assert_eq!(
        fx.write()["notes"],
        0,
        "a line already in the file is not added again"
    );
    assert_eq!(notes(&fx.mem).len(), 4);
    let before = fx.home.front(NOW);
    drop(before);
    let version = |fx: &Fx| {
        use careerbrew_web::version::{cache_version, files_version, CHANGE_DIRS};
        let live = fx.home.get(NOW, "/api/changes").unwrap().1["version"].clone();
        let files = files_version(fx.root(), CHANGE_DIRS);
        assert_eq!(live, files);
        (files, cache_version(fx.root()))
    };
    let first = version(&fx);
    assert_eq!(fx.write()["notes"], 0);
    assert_eq!(version(&fx), first, "nothing new rewrites no file");
}

#[test]
fn a_notes_file_that_is_not_utf8_is_left_as_it_is_and_named() {
    let fx = items();
    fx.write();
    let mut bytes = std::fs::read(&fx.mem).unwrap();
    bytes.extend_from_slice(b"\ncaf\xe9\n");
    std::fs::write(&fx.mem, &bytes).unwrap();
    let said = fx.mark_personal(MENTION);
    assert_eq!(std::fs::read(&fx.mem).unwrap(), bytes, "{said}");
    assert!(
        said.contains("is not UTF-8 text, so it was left as it is"),
        "{said}"
    );
}

#[test]
fn undo_restores_an_eight_day_old_ask_once() {
    // Intentional difference from Python (#3216): Undo survives the seven-day cutoff.
    let fx = items();
    fx.write();
    let mut original = notes(&fx.mem);
    original.sort();
    assert!(fx.text().contains("Mention from sam"));
    drop(fx.home.front("2026-10-29T16:00:00"));
    fx.mark_personal(MENTION);
    assert!(!fx.text().contains("Mention from sam"));
    assert_eq!(fx.write()["notes"], 0);
    fx.run(&["work", "feed", "mark", MENTION, "work"]);
    fx.run(&["work", "project", "sync"]);
    assert!(
        !fx.text().contains("Mention from sam"),
        "business reading is off"
    );
    fx.let_business();
    fx.run(&["work", "project", "sync"]);
    let mut restored = notes(&fx.mem);
    restored.sort();
    assert_eq!(restored, original);
    assert_eq!(fx.write()["notes"], 0);
    fx.mark_personal(MENTION);
    assert!(!fx.text().contains("Mention from sam"));
}

#[test]
fn undo_cancels_a_staged_removal_even_without_business_reading() {
    let fx = items();
    fx.write();
    let before = fx.text();
    let record = || {
        let state: Value = serde_json::from_str(&fx.home.read("work/memory-sync.json")).unwrap();
        state["files"][fx.mem.to_str().unwrap()]["notes"][careerbrew_memory::digest(MENTION)]
            .clone()
    };
    let original = record();
    feed::mark_personal(fx.root(), MENTION, true).unwrap();
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        memory_sync::sync_out_with(fx.root(), true, |_| panic!("stop before rewrite")).unwrap()
    }));
    assert!(stopped.is_err());
    assert_eq!(record()[2], "remove");
    assert_eq!(fx.text(), before);
    fx.run(&["work", "feed", "mark", MENTION, "work"]);
    let result = memory_sync::sync_out(fx.root(), false).unwrap();
    assert_eq!(result["removed"], 0);
    assert_eq!(fx.text(), before);
    assert_eq!(record(), original);
}

#[test]
fn undo_keeps_the_heading_of_a_note_in_a_shared_file() {
    let fx = billing();
    fx.run(&["work", "project", "add", "ledger", "--parent", "billing"]);
    fx.source("billing", "chat", "C0BILL");
    fx.source("ledger", "chat", "C0LED");
    // The owner's mark needs the message in the feed.
    fx.ingest(&[
        json!({"id": MENTION, "source": "slack", "kind": "mention", "at": "2026-10-21T14:00:00Z",
        "title": "Shared reply", "channel": "eng-billing",
        "url": "https://example.com/reply", "to_me": true}),
    ]);
    let row = |id| {
        (
            id,
            "slack",
            "Shared reply",
            NOW,
            "https://example.com/reply",
        )
    };
    fx.evidence(&[row(MENTION), row(LEDGER_MENTION)]);
    assert_eq!(fx.write()["notes"], 2);
    let record = || {
        let state: Value = serde_json::from_str(&fx.home.read("work/memory-sync.json")).unwrap();
        let file = &state["files"][fx.mem.to_str().unwrap()];
        (file["notes"].clone(), file["headings"].clone())
    };
    let original = record();
    let before = fx.text();
    feed::mark_personal(fx.root(), MENTION, true).unwrap();
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        memory_sync::sync_out_with(fx.root(), true, |_| panic!("stop before rewrite")).unwrap()
    }));
    assert!(stopped.is_err());
    fx.run(&["work", "feed", "mark", MENTION, "work"]);
    assert_eq!(
        memory_sync::sync_out(fx.root(), false).unwrap()["removed"],
        0
    );
    assert_eq!(fx.text(), before);
    assert_eq!(record(), original);
}

#[test]
fn undo_survives_a_stop_after_removing_an_eight_day_old_note() {
    // Undo must also work before a retry has cleared the pending line digest.
    for retry in [false, true] {
        let fx = items();
        fx.write();
        drop(fx.home.front("2026-10-29T16:00:00"));
        feed::mark_personal(fx.root(), MENTION, true).unwrap();
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            memory_sync::sync_out_with(fx.root(), true, |_| {
                assert!(fx.text().contains("Mention from sam"), "stop after removal");
                Ok(())
            })
            .unwrap()
        }));
        assert!(stopped.is_err());
        assert!(!fx.text().contains("Mention from sam"));
        if retry {
            fx.write();
        }
        fx.run(&["work", "feed", "mark", MENTION, "work"]);
        assert_eq!(fx.write()["notes"], 1);
        assert_eq!(fx.text().matches("Mention from sam").count(), 1);
    }
}

fn stop_removal_with_owner_copy(after_rewrite: bool) -> (Fx, String) {
    let fx = items();
    fx.write();
    let line = notes(&fx.mem)
        .into_iter()
        .find(|s| s.contains("Mention from sam"))
        .unwrap();
    let copy = format!("\n## My notes\n{line}\n");
    fx.append(&copy);
    feed::mark_personal(fx.root(), MENTION, true).unwrap();
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        memory_sync::sync_out_with(fx.root(), true, |_| {
            if (fx.text().matches(&line).count() == 1) == after_rewrite {
                panic!("stop during removal");
            }
            Ok(())
        })
        .unwrap()
    }));
    assert!(stopped.is_err());
    assert_eq!(
        fx.text().matches(&line).count(),
        if after_rewrite { 1 } else { 2 }
    );
    (fx, copy)
}

fn owner_line_after_rewrite() -> (Fx, String) {
    let fx = items();
    fx.write();
    let line = notes(&fx.mem)
        .into_iter()
        .find(|s| s.contains("Mention from sam"))
        .unwrap();
    feed::mark_personal(fx.root(), MENTION, true).unwrap();
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        memory_sync::sync_out_with(fx.root(), true, |_| {
            assert!(fx.text().contains(&line), "stop after removal");
            Ok(())
        })
        .unwrap()
    }));
    assert!(stopped.is_err());
    assert!(!fx.text().contains(&line));
    (fx, line)
}

fn copied_section_after_stop() -> Fx {
    let fx = items();
    fx.write();
    feed::mark_personal(fx.root(), MENTION, true).unwrap();
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        memory_sync::sync_out_with(fx.root(), true, |_| panic!("stop before rewrite")).unwrap()
    }));
    assert!(stopped.is_err());
    let before = fx.text();
    let (intro, section) = before.split_at(before.find("## ").unwrap());
    // Write in place so both sections match the staged file and text.
    std::fs::write(&fx.mem, format!("{intro}{section}\n{section}")).unwrap();
    fx
}

fn assert_duplicate_kept(fx: &Fx, retry: impl FnOnce() -> String) {
    let note = || {
        let state: Value = serde_json::from_str(&fx.home.read("work/memory-sync.json")).unwrap();
        state["files"][fx.mem.to_str().unwrap()]["notes"][careerbrew_memory::digest(MENTION)]
            .clone()
    };
    let pending = note();
    assert_eq!(pending[2], "remove");
    let before = fx.text();
    assert_eq!(before.matches("Mention from sam").count(), 2);
    let answer = retry();
    assert_eq!(fx.text(), before);
    assert_eq!(note(), pending);
    assert!(
        answer.contains("billing-research-log.md")
            && answer.contains("careerbrew work project sync"),
        "{answer}"
    );
}

#[test]
fn retry_does_not_choose_between_identical_sections() {
    let fx = copied_section_after_stop();
    assert_duplicate_kept(&fx, || fx.mark_personal(MENTION));
}

#[test]
fn undo_does_not_confirm_either_identical_section() {
    let fx = copied_section_after_stop();
    fx.run(&["work", "feed", "mark", MENTION, "work"]);
    assert_duplicate_kept(&fx, || fx.run(&["work", "project", "sync"]));
}

#[test]
fn two_generated_sections_can_own_the_same_line() {
    for case in ["together", "separate", "reversed", "stopped"] {
        let fx = billing();
        fx.run(&["work", "project", "add", "ledger", "--parent", "billing"]);
        fx.source("billing", "chat", "C0BILL");
        fx.source("ledger", "chat", "C0LED");
        let row = |id| {
            (
                id,
                "slack",
                "Shared reply",
                NOW,
                "https://example.com/reply",
            )
        };
        fx.evidence(&[row(MENTION), row(LEDGER_MENTION)]);
        assert_eq!(fx.write()["notes"], 2);
        // Python reads each saved row as `(line, day)`: the heading of a
        // shared file is saved beside the rows.
        let state: Value = serde_json::from_str(&fx.home.read("work/memory-sync.json")).unwrap();
        let record = &state["files"][fx.mem.to_str().unwrap()];
        let rows = record["notes"].as_object().unwrap();
        assert!(
            rows.values().all(|row| row.as_array().unwrap().len() == 2),
            "{rows:?}"
        );
        let text = fx.text();
        let written = text
            .lines()
            .filter(|line| line.starts_with("## ") && line.contains(" work tools: "))
            .map(careerbrew_memory::digest)
            .collect::<BTreeSet<_>>();
        let saved = record["headings"]
            .as_object()
            .unwrap()
            .values()
            .map(|heading| heading.as_str().unwrap().to_owned())
            .collect::<BTreeSet<_>>();
        assert_eq!(saved, written);
        let lines = notes(&fx.mem);
        assert_eq!(lines[0], lines[1]);
        assert_eq!(fx.text().matches(" work tools: ").count(), 2);
        if case == "together" {
            let ids = BTreeSet::from([MENTION.to_owned(), LEDGER_MENTION.to_owned()]);
            assert_eq!(memory_sync::forget(fx.root(), &ids).unwrap(), 2);
            assert!(notes(&fx.mem).is_empty());
            continue;
        }
        if case == "stopped" {
            fx.ingest(&[MENTION, LEDGER_MENTION].map(|id| {
                json!({"id": id, "source": "slack", "kind": "mention",
                    "at": "2026-10-21T16:00:00Z", "title": "Shared reply",
                    "url": "https://example.com/reply", "to_me": true})
            }));
            feed::mark_personal(fx.root(), MENTION, true).unwrap();
            let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                memory_sync::sync_out_with(fx.root(), true, |_| {
                    if notes(&fx.mem).len() == 1 {
                        panic!("stop after the first rewrite");
                    }
                    Ok(())
                })
                .unwrap()
            }));
            assert!(stopped.is_err());
            assert_eq!(notes(&fx.mem), lines[..1]);
            let answer = fx.mark_personal(LEDGER_MENTION);
            assert!(
                answer.contains("1 project memory note(s) removed"),
                "{answer}"
            );
            assert!(notes(&fx.mem).is_empty());
            assert_eq!(fx.write()["removed"], 0);
            continue;
        }
        // The other event still owns its line when only one is requested,
        // and that line stays in the section of its own project (#3309).
        let order = if case == "separate" {
            [MENTION, LEDGER_MENTION]
        } else {
            [LEDGER_MENTION, MENTION]
        };
        for (left, id) in [1, 0].into_iter().zip(order) {
            let ids = BTreeSet::from([id.to_owned()]);
            assert_eq!(memory_sync::forget(fx.root(), &ids).unwrap(), 1);
            assert_eq!(fx.text().matches(&lines[0]).count(), left);
            if left == 1 {
                assert_eq!(fx.text().contains("ledger"), id == MENTION, "{}", fx.text());
            }
        }
    }
}

#[test]
fn a_copied_section_does_not_block_an_unrelated_removal() {
    let fx = copied_section_after_stop();
    let text = fx.text();
    let (original, _) = text.split_at(text.rfind("## ").unwrap());
    let heading = original.lines().find(|s| s.starts_with("## ")).unwrap();
    let line = original
        .lines()
        .find(|s| s.contains("Mention from sam"))
        .unwrap();
    std::fs::write(&fx.mem, format!("{original}{heading}\n\n{line}\n")).unwrap();
    let answer = fx.mark_personal("pagerduty:Q9");
    assert!(answer.contains("billing-research-log.md"), "{answer}");
    assert!(!fx.text().contains("Invoice export failing"));
    assert_duplicate_kept(&fx, || fx.mark_personal(MENTION));
}

#[test]
fn retry_keeps_a_retyped_line_under_a_generated_heading() {
    let (fx, line) = owner_line_after_rewrite();
    fx.append(&format!("- My own note\n{line}\n"));
    let before = fx.text();
    let answer = fx.run(&["work", "project", "sync"]);
    assert_eq!(fx.text(), before);
    assert!(answer.contains("billing-research-log.md"), "{answer}");
    fx.mark_personal(MENTION);
    assert_eq!(fx.text(), before);
}

#[test]
fn undo_does_not_adopt_a_retyped_line_outside_the_section() {
    let (fx, line) = owner_line_after_rewrite();
    fx.append(&format!("\n## My notes\n{line}\n"));
    let before = fx.text();
    fx.run(&["work", "feed", "mark", MENTION, "work"]);
    let answer = fx.run(&["work", "project", "sync"]);
    fx.mark_personal(MENTION);
    assert_eq!(fx.text(), before);
    assert!(answer.contains("billing-research-log.md"), "{answer}");
}

#[test]
fn retry_after_rewrite_never_adopts_the_owners_copy() {
    for retry in [true, false] {
        let (fx, copy) = stop_removal_with_owner_copy(true);
        if retry {
            let answer = fx.mark_personal(MENTION);
            assert!(!answer.contains("multiple matching lines"), "{answer}");
            let state: Value =
                serde_json::from_str(&fx.home.read("work/memory-sync.json")).unwrap();
            let notes = &state["files"][fx.mem.to_str().unwrap()]["notes"];
            assert_eq!(
                notes[careerbrew_memory::digest(MENTION)],
                json!([null, "2026-10-21"])
            );
        }
        fx.run(&["work", "feed", "mark", MENTION, "work"]);
        assert_eq!(fx.write()["notes"], 0);
        fx.mark_personal(MENTION);
        assert!(fx.text().ends_with(&copy));
        assert_eq!(fx.text().matches("Mention from sam").count(), 1);
    }
}

fn removal_after_edits(after_rewrite: bool, edit_heading: bool) -> Fx {
    let (fx, copy) = stop_removal_with_owner_copy(after_rewrite);
    if edit_heading {
        let edited = fx
            .text()
            .strip_suffix(&copy)
            .unwrap()
            .replace("new item(s)", "new item(s) (reviewed)");
        std::fs::write(&fx.mem, edited).unwrap();
    }
    fx
}

#[test]
fn collect_leaves_an_unclear_removal_for_project_sync() {
    let fx = removal_after_edits(false, true);
    let before = fx.text();
    let file = "billing-research-log.md";
    let record = || {
        let state: Value = serde_json::from_str(&fx.home.read("work/memory-sync.json")).unwrap();
        state["files"][fx.mem.to_str().unwrap()]["notes"][careerbrew_memory::digest(MENTION)]
            .clone()
    };
    let pending = record();
    assert_eq!(pending[2], "remove");
    fx.run(&["config", "set", "run_pages", "false"]);
    let (code, out) = fx.home.tty(NOW, &[], &["work", "collect"]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains(file), "{out}");
    assert_eq!(fx.text(), before);
    assert_eq!(record(), pending);
    let sync = || fx.run(&["work", "project", "sync"]);
    assert_eq!(sync().matches(file).count(), 1);
    assert!(!sync().contains(file));
    assert_eq!(fx.text(), before);
}

#[test]
fn disabled_sync_reports_the_copy_once_before_the_setting() {
    let fx = removal_after_edits(false, true);
    fx.home.write(
        "settings.yaml",
        "timezone: Etc/UTC\nproject_memory_sync: false\n",
    );
    let sync = || fx.run(&["work", "project", "sync"]);
    let file = "billing-research-log.md";
    let answer = sync();
    let (review, _) = answer.split_once("project memory sync is off").unwrap();
    assert_eq!(review.matches(file).count(), 1, "{answer}");
    assert!(!sync().contains(file));
}

#[test]
fn removal_review_redacts_the_file_name() {
    let fx = removal_after_edits(false, true);
    fx.home
        .write("sensitive-terms.txt", "billing-research-log\n");
    let answer = fx.run(&["work", "project", "sync"]);
    assert!(answer.contains("[REDACTED].md"), "{answer}");
    assert!(!answer.contains("billing-research-log"), "{answer}");
}

#[test]
fn finished_removal_reviews_a_possible_owner_copy_only_once() {
    for sync in [true, false] {
        for (after_rewrite, edit_heading, unrelated) in [
            (false, true, false),
            (false, true, true),
            (true, false, false),
            (true, true, false),
        ] {
            let fx = removal_after_edits(after_rewrite, edit_heading);
            if unrelated {
                memory_sync::append(
                    fx.root(),
                    fx.mem.to_str().unwrap(),
                    "2026-10-22 work tools: 1 new item(s)",
                    &["Unrelated item".into()],
                )
                .unwrap();
            }
            let before = fx.text();
            let retry = || {
                if sync {
                    fx.run(&["work", "project", "sync"])
                } else {
                    fx.mark_personal(MENTION)
                }
            };
            let answer = retry();
            let file = "billing-research-log.md";
            let review = edit_heading && !after_rewrite;
            assert_eq!(
                answer.matches(file).count(),
                usize::from(review),
                "{answer}"
            );
            if review {
                assert!(
                    answer.contains("your own copy or an old generated line"),
                    "{answer}"
                );
            }
            assert!(!retry().contains(file));
            assert_eq!(fx.text(), before);
        }
    }
}

#[test]
fn retry_before_rewrite_removes_the_generated_copy_first() {
    let (fx, copy) = stop_removal_with_owner_copy(false);
    std::fs::write(&fx.mem, fx.text().strip_suffix(&copy).unwrap()).unwrap();
    let answer = fx.mark_personal(MENTION);
    assert!(!answer.contains("multiple matching lines"), "{answer}");
    assert!(!fx.text().contains("Mention from sam"));
}

#[test]
fn personal_after_a_stopped_mixed_append_reviews_the_new_note() {
    // A pending addition does not prove who wrote the matching line.
    for gap in ["", "\n", "Owner edit.\n", "  - detail\n", "### More\n"] {
        let fx = items();
        fx.write();
        fx.mark_personal(MENTION);
        drop(fx.home.front("2026-10-29T16:00:00"));
        fx.run(&["work", "feed", "mark", MENTION, "work"]);
        let new = "slack:C0BILL:42";
        let link = "https://example.com/new-question";
        fx.ingest(&[json!({"id": new, "source": "slack", "kind": "mention",
        "at": "2026-10-29T14:00:00Z", "title": "New billing question",
        "url": link, "channel": "eng-billing", "to_me": true})]);
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            memory_sync::sync_out_with(fx.root(), true, |_| {
                assert!(!fx.text().contains(link), "stop after append");
                Ok(())
            })
            .unwrap()
        }));
        assert!(stopped.is_err());
        assert!(fx.text().contains(link));
        let line = notes(&fx.mem).pop().unwrap();
        assert!(line.contains(link));
        std::fs::write(&fx.mem, fx.text().replace(&line, &format!("{gap}{line}"))).unwrap();
        let answer = fx.mark_personal(new);
        assert!(answer.contains("your own copy"), "{answer}");
        assert!(fx.text().contains(gap));
        assert!(fx.text().contains("New billing question"));
        assert!(fx.text().contains(link));
        fx.read();
        assert!(!fx.project("billing")["sources"].to_string().contains(link));
        assert_eq!(fx.text().matches("Mention from sam").count(), 1);
    }
}

#[test]
fn ambiguous_note_warning_hides_the_parent_and_redacts_the_filename() {
    let fx = items();
    fx.write();
    let line = notes(&fx.mem)
        .into_iter()
        .find(|s| s.contains("Mention from sam"))
        .unwrap();
    let edited = fx.text().replace("new item(s)", "new item(s) (reviewed)");
    std::fs::write(&fx.mem, format!("{edited}\n## My notes\n{line}\n")).unwrap();
    fx.home
        .write("sensitive-terms.txt", "billing-research-log\n");
    let answer = fx.mark_personal(MENTION);
    assert!(
        answer.contains("[REDACTED].md has multiple matching lines"),
        "{answer}"
    );
    assert!(
        !answer.contains("agent-memory") && !answer.contains("billing-research-log"),
        "{answer}"
    );
}

#[test]
fn personal_keeps_an_owner_copy_when_undo_stopped_before_append() {
    for case in ["direct", "sync", "legacy", "other section", "same heading"] {
        let fx = items();
        fx.write();
        let line = notes(&fx.mem)
            .into_iter()
            .find(|s| s.contains("Mention from sam"))
            .unwrap();
        fx.mark_personal(MENTION);
        drop(fx.home.front("2026-10-29T16:00:00"));
        let heading = "## 2026-10-29 work tools: 1 new item(s)";
        if case == "same heading" {
            fx.ingest(&[
                json!({"id": "slack:C0BILL:42", "source": "slack", "kind": "mention",
                "at": "2026-10-29T14:00:00Z", "title": "Earlier update",
                "channel": "eng-billing", "to_me": true}),
            ]);
            assert_eq!(fx.write()["notes"], 1);
            assert!(fx.text().contains(heading));
        }
        fx.run(&["work", "feed", "mark", MENTION, "work"]);
        let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            memory_sync::sync_out_with(fx.root(), true, |_| panic!("stop before append")).unwrap()
        }));
        assert!(stopped.is_err());
        assert!(!fx.text().contains(&line));
        let record = || {
            let state: Value =
                serde_json::from_str(&fx.home.read("work/memory-sync.json")).unwrap();
            state["files"][fx.mem.to_str().unwrap()]["notes"][careerbrew_memory::digest(MENTION)]
                .clone()
        };
        if case == "legacy" {
            let mut state: Value =
                serde_json::from_str(&fx.home.read("work/memory-sync.json")).unwrap();
            let note = &mut state["files"][fx.mem.to_str().unwrap()]["notes"]
                [careerbrew_memory::digest(MENTION)];
            *note = json!([
                note[0],
                note[1],
                "add",
                null,
                careerbrew_memory::digest(heading)
            ]);
            fx.home.write("work/memory-sync.json", &state.to_string());
        }
        let mut pending = record();
        assert_eq!(pending[2], "add");
        assert_eq!(pending[4].is_string(), case == "legacy");
        if case == "same heading" {
            fx.append(&format!("{line}\n"));
        } else if case == "other section" {
            memory_sync::append(
                fx.root(),
                fx.mem.to_str().unwrap(),
                "2026-10-23 work tools: 1 new item(s)",
                &[line.strip_prefix("- ").unwrap().to_owned()],
            )
            .unwrap();
        } else {
            fx.append(&format!("\n## My notes\n{line}\n"));
        }
        let before = fx.text();
        if case != "direct" {
            assert_eq!(fx.write()["notes"], 0);
            pending = json!([pending[0], pending[1], "seen"]);
            assert_eq!(record(), pending);
        }
        let answer = fx.mark_personal(MENTION);
        assert!(answer.contains("your own copy"), "{answer}");
        assert_eq!(fx.text(), before);
        assert_eq!(record(), pending);
    }
}

#[test]
fn a_seen_bullet_survives_an_edit_without_a_second_append() {
    let fx = billing();
    fx.source("billing", "chat", "#eng-billing");
    fx.ingest(
        &[json!({"id": MENTION, "source": "slack", "kind": "mention",
        "at": "2026-10-21T14:00:00Z", "title": "Billing update",
        "channel": "eng-billing", "to_me": true})],
    );
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        memory_sync::sync_out_with(fx.root(), true, |_| {
            assert!(!fx.text().contains("Billing update"), "stop after append");
            Ok(())
        })
        .unwrap()
    }));
    assert!(stopped.is_err());
    let line = notes(&fx.mem).pop().unwrap();
    assert_eq!(fx.write()["notes"], 0);
    let edited = fx.text().replace(&line, &format!("{line} (reviewed)"));
    std::fs::write(&fx.mem, &edited).unwrap();
    assert_eq!(fx.write()["notes"], 0);
    assert_eq!(notes(&fx.mem).len(), 1);
    assert!(fx.mark_personal(MENTION).contains("your own copy"));
    assert_eq!(fx.text(), edited);
}

#[test]
fn retry_before_rewrite_removes_a_unique_note_under_an_edited_heading() {
    let fx = items();
    fx.write();
    let edited = fx.text().replace("new item(s)", "new item(s) (reviewed)");
    std::fs::write(&fx.mem, &edited).unwrap();
    feed::mark_personal(fx.root(), MENTION, true).unwrap();
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        memory_sync::sync_out_with(fx.root(), true, |_| panic!("stop before rewrite")).unwrap()
    }));
    assert!(stopped.is_err());
    assert_eq!(fx.text(), edited);
    let state: Value = serde_json::from_str(&fx.home.read("work/memory-sync.json")).unwrap();
    let note =
        &state["files"][fx.mem.to_str().unwrap()]["notes"][careerbrew_memory::digest(MENTION)];
    assert_eq!(note[2], "remove");
    assert_eq!(note[3], 0);
    let answer = fx.mark_personal(MENTION);
    assert!(!answer.contains("multiple matching lines"), "{answer}");
    assert!(fx.text().contains("(reviewed)"));
    assert!(!fx.text().contains("Mention from sam"));
}

#[test]
fn edited_heading_removes_a_unique_note_or_reports_ambiguous_copies() {
    // Editing the heading used to lose the record while leaving the bullet visible.
    for copies in [1, 2] {
        let fx = billing();
        fx.source("billing", "chat", "#eng-billing");
        fx.ingest(
            &[json!({"id": MENTION, "source": "slack", "kind": "mention",
            "at": "2026-10-21T14:00:00Z", "title": "PROJ-1 review",
            "channel": "eng-billing", "to_me": true})],
        );
        assert_eq!(fx.write()["notes"], 1);
        let line = notes(&fx.mem).pop().unwrap();
        let edited = fx.text().replace("new item(s)", "new item(s) (reviewed)");
        std::fs::write(&fx.mem, &edited).unwrap();
        if copies == 2 {
            fx.append(&format!("{line}\n"));
            let before = fx.text();
            let answer = fx.mark_personal(MENTION);
            assert!(answer.contains("billing-research-log.md"), "{answer}");
            assert_eq!(fx.text(), before);
            // Resolve the ambiguity and retry using the retained record.
            std::fs::write(&fx.mem, &edited).unwrap();
        }
        fx.mark_personal(MENTION);
        assert!(fx.text().contains("(reviewed)"));
        assert!(!fx.text().contains(&line));
    }
}

#[test]
fn each_record_removes_one_equal_bullet() {
    // A set of deleted hashes previously left the second tracked copy visible.
    let fx = billing();
    let row = |id| {
        (
            id,
            "jira",
            "PROJ-1: reply",
            "2026-10-21T13:00:00Z",
            "https://example.com/reply",
        )
    };
    fx.evidence(&[row("jira:1"), row("jira:2")]);
    assert_eq!(fx.write()["notes"], 2);
    let line = notes(&fx.mem).pop().unwrap();
    fx.append(&format!("{line}\n## Mine\n{line}\n"));
    let ids = BTreeSet::from(["jira:1".to_owned(), "jira:2".to_owned()]);
    assert_eq!(memory_sync::forget(fx.root(), &ids).unwrap(), 2);
    assert_eq!(fx.text().matches(&line).count(), 2);
    assert!(fx.text().ends_with(&format!("{line}\n## Mine\n{line}\n")));
}

#[test]
fn undo_never_claims_the_owners_copy_of_a_note() {
    for copy_first in [false, true] {
        let fx = items();
        fx.write();
        let line = notes(&fx.mem)
            .into_iter()
            .find(|s| s.contains("Mention from sam"))
            .unwrap();
        let copy = format!("\n## My notes\n{line}\n");
        if copy_first {
            fx.append(&copy);
        }
        fx.mark_personal(MENTION);
        if !copy_first {
            fx.append(&copy);
        }
        fx.run(&["work", "feed", "mark", MENTION, "work"]);
        assert_eq!(fx.write()["notes"], 0);
        fx.mark_personal(MENTION);
        assert!(fx.text().ends_with(&copy));
        assert_eq!(fx.text().matches("Mention from sam").count(), 1);
    }
}

#[test]
fn personal_still_removes_a_day_60_restore_after_the_next_days_sync() {
    let fx = items();
    fx.write();
    fx.mark_personal(MENTION);
    drop(fx.home.front("2026-12-20T16:00:00"));
    fx.run(&["work", "feed", "mark", MENTION, "work"]);
    assert_eq!(fx.write()["notes"], 1);
    assert!(fx.text().contains("Mention from sam"));
    drop(fx.home.front("2026-12-21T16:00:00"));
    fx.ingest(&[
        json!({"id": "slack:C0BILL:42", "source": "slack", "kind": "mention",
        "at": "2026-12-21T14:00:00Z", "title": "New billing question",
        "channel": "eng-billing", "to_me": true}),
    ]);
    assert_eq!(fx.write()["notes"], 1);
    fx.mark_personal(MENTION);
    assert!(!fx.text().contains("Mention from sam"));
    assert!(fx.text().contains("New billing question"));
}

#[test]
fn personal_alias_blocks_undo_of_the_full_feed_id() {
    let fx = items();
    fx.write();
    fx.mark_personal(MENTION);
    drop(fx.home.front("2026-10-29T16:00:00"));
    fx.run(&["work", "feed", "mark", MENTION, "work"]);
    let alias = memory_sync::aliases(MENTION).into_iter().next().unwrap();
    fx.ingest(&[json!({"id": alias, "source": "slack", "kind": "mention",
        "at": "2026-10-21T14:00:00Z", "title": "Private mention", "personal": true})]);
    feed::mark_personal(fx.root(), &alias, true).unwrap();
    assert_eq!(fx.write()["notes"], 0);
    assert!(!fx.text().contains("Mention from sam"));
}

#[test]
fn undo_recovers_after_every_write_without_importing_the_private_link() {
    let url = "https://example.com/unique-note";
    let title = "Private billing question";
    for stop in ["feed", "pending", "append", "commit"] {
        for personal_first in [true, false] {
            let fx = billing();
            fx.source("billing", "chat", "#eng-billing");
            fx.ingest(
                &[json!({"id": MENTION, "source": "slack", "kind": "mention",
                "at": "2026-10-21T14:00:00Z", "title": title, "url": url,
                "channel": "eng-billing", "to_me": true})],
            );
            assert_eq!(fx.write()["notes"], 1);
            fx.mark_personal(MENTION);
            fx.append("Owner edit.\n");
            fx.read(); // Discard ownership of the deleted line.
            drop(fx.home.front("2026-10-29T16:00:00"));
            let undo = || fx.run(&["work", "feed", "mark", MENTION, "work"]);
            let check = |visible: bool| {
                let text = fx.text();
                let case = format!("{stop}, personal first: {personal_first}");
                assert_eq!(text.matches(title).count(), usize::from(visible), "{case}");
                assert_eq!(text.matches(url).count(), usize::from(visible), "{case}");
                assert!(text.contains("Owner edit."), "{case}");
                assert!(
                    !fx.project("billing")["sources"].to_string().contains(url),
                    "{case}"
                );
            };
            undo();
            match stop {
                "feed" => (),
                "commit" => {
                    fx.write();
                }
                _ => {
                    let interrupted =
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            memory_sync::sync_out_with(fx.root(), true, |_| {
                                if fx.text().contains(title) == (stop == "append") {
                                    panic!("stop after {stop}");
                                }
                                Ok(())
                            })
                            .unwrap()
                        }));
                    assert!(interrupted.is_err(), "{stop}");
                    let state: Value =
                        serde_json::from_str(&fx.home.read("work/memory-sync.json")).unwrap();
                    let record = &state["files"][fx.mem.to_str().unwrap()];
                    let note = &record["notes"][careerbrew_memory::digest(MENTION)];
                    assert_eq!(note[2], "add");
                    assert!(record["own"].as_array().unwrap().contains(&note[0]));
                }
            }
            check(matches!(stop, "append" | "commit"));
            if personal_first {
                let answer = fx.mark_personal(MENTION);
                if matches!(stop, "pending" | "append") {
                    assert!(answer.contains("your own copy"), "{answer}");
                }
                check(stop == "append");
            }
            undo();
            fx.read();
            fx.write();
            check(true);
            let answer = fx.mark_personal(MENTION);
            assert_eq!(
                answer.contains("your own copy"),
                stop == "append",
                "{answer}"
            );
            fx.read();
            check(stop == "append");
        }
    }
}

#[test]
fn undo_on_day_61_keeps_the_expired_note_hidden() {
    let fx = items();
    fx.write();
    assert!(fx.text().contains("Mention from sam"));
    fx.mark_personal(MENTION);
    drop(fx.home.front("2026-12-21T16:00:00"));
    fx.run(&["work", "feed", "mark", MENTION, "work"]);
    assert_eq!(fx.write()["notes"], 0);
    assert!(!fx.text().contains("Mention from sam"));
}

#[cfg(target_os = "linux")]
#[test]
fn a_second_personal_mark_wins_while_undo_waits_for_memory() {
    let fx = billing();
    fx.source("billing", "chat", "#eng-billing");
    fx.ingest(
        &[json!({"id": MENTION, "source": "slack", "kind": "mention",
        "at": "2026-10-21T14:00:00Z", "title": "Mention from sam in #eng-billing",
        "channel": "eng-billing", "to_me": true})],
    );
    assert_eq!(fx.write()["notes"], 1);
    drop(fx.home.front("2026-10-29T16:00:00"));
    fx.mark_personal(MENTION);
    fx.run(&["work", "feed", "mark", MENTION, "work"]);
    let lock = fx.root().join("work/.memory-sync.lock");
    let held = careerbrew_vault::lock::acquire_exact(&lock).unwrap();
    let root = fx.root().to_owned();
    let sync = std::thread::spawn(move || memory_sync::sync_out(&root, true).unwrap());
    // No personal items at startup, so the second descriptor is the planned write.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .flatten()
        .filter_map(|fd| std::fs::read_link(fd.path()).ok())
        .filter(|path| path == &lock)
        .count()
        < 2
    {
        assert!(
            std::time::Instant::now() < deadline,
            "sync did not reach the lock"
        );
        std::thread::yield_now();
    }
    feed::mark_personal(fx.root(), MENTION, true).unwrap();
    drop(held);
    assert_eq!(sync.join().unwrap()["notes"], 0);
    assert!(!fx.text().contains("Mention from sam"));
}

#[test]
fn an_event_marked_personal_later_leaves_memory_and_keeps_the_mode() {
    use std::os::unix::fs::PermissionsExt;
    let fx = items();
    std::fs::set_permissions(&fx.mem, std::fs::Permissions::from_mode(0o600)).unwrap();
    fx.write();
    let said = fx.mark_personal(MENTION);
    assert!(
        said.contains("; 1 project memory note(s) removed"),
        "{said}"
    );
    assert_eq!(
        std::fs::metadata(&fx.mem).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(!fx.text().contains("Mention from sam"));
    assert_eq!(fx.write()["notes"], 0, "it does not come back");
    fx.home.write(
        "work/feed-rules.yaml",
        &format!("{RULES}  - {{name: pages, when: {{source: pagerduty}}, personal: true}}\n"),
    );
    fx.run(&["work", "feed", "retriage"]);
    let removed = fx.write();
    assert_eq!(removed["removed"], 1);
    assert!(!fx.text().contains("Invoice export failing"), "{removed}");
    assert_eq!(notes(&fx.mem).len(), 2);
}

#[test]
fn a_failed_replacement_at_mark_time_is_retried_by_sync() {
    use std::os::unix::fs::PermissionsExt;
    let fx = items();
    fx.write();
    let parent = fx.mem.parent().unwrap();
    let before = fx.text();
    let original = parent.metadata().unwrap().permissions();
    std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o500)).unwrap();
    let said = fx.mark_personal(MENTION);
    std::fs::set_permissions(parent, original).unwrap();
    assert!(!said.contains("project memory note(s) removed"), "{said}");
    assert_eq!(fx.text(), before);
    assert_eq!(fx.write()["removed"], 1);
    assert!(!fx.text().contains("Mention from sam"));
    assert_eq!(fx.write()["removed"], 0);
}

#[test]
fn a_second_mark_finishes_the_failed_replacement_in_the_same_file() {
    use std::os::unix::fs::PermissionsExt;
    let fx = items();
    fx.write();
    let parent = fx.mem.parent().unwrap();
    let before = fx.text();
    let original = parent.metadata().unwrap().permissions();
    std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o500)).unwrap();
    let first = fx.mark_personal(MENTION);
    std::fs::set_permissions(parent, original).unwrap();
    assert!(first.contains("Could not remove the note"), "{first}");
    assert_eq!(fx.text(), before);
    let second = fx.mark_personal("pagerduty:Q9");
    assert!(
        second.contains("2 project memory note(s) removed"),
        "{second}"
    );
    assert!(!fx.text().contains("Mention from sam"));
    assert!(!fx.text().contains("Invoice export failing"));
    assert_eq!(notes(&fx.mem).len(), 2);
    assert_eq!(fx.write()["removed"], 0);
}

#[test]
fn a_rewrite_during_a_removal_keeps_the_other_writers_text() {
    let fx = items();
    fx.write();
    let ids = BTreeSet::from([MENTION.to_owned()]);
    let mem = fx.mem.clone();
    let mut done = false;
    feed::mark_personal(fx.root(), MENTION, true).unwrap();
    let result = memory_sync::sync_out_with(fx.root(), true, |_| {
        if !done {
            done = true;
            let text = std::fs::read_to_string(&mem).unwrap();
            std::fs::write(&mem, format!("# billing\n{text}")).unwrap();
        }
        Ok(())
    })
    .unwrap();
    assert!(done, "no write was observed for {ids:?}");
    assert_eq!(result["removed"], 0);
    assert!(fx.text().contains("Mention from sam"));
    assert!(
        fx.text().starts_with("# billing\n# billing research log"),
        "{}",
        fx.text()
    );
    assert_eq!(fx.write()["removed"], 1);
    assert!(!fx.text().contains("Mention from sam"));
}

#[test]
fn an_agent_append_during_a_removal_is_kept() {
    let fx = items();
    fx.write();
    let mem = fx.mem.clone();
    let mut done = false;
    feed::mark_personal(fx.root(), MENTION, true).unwrap();
    let result = memory_sync::sync_out_with(fx.root(), true, |_| {
        if !done {
            done = true;
            let text = std::fs::read_to_string(&mem).unwrap();
            std::fs::write(&mem, format!("{text}trackers: PROJ-9\n")).unwrap();
        }
        Ok(())
    })
    .unwrap();
    assert!(done);
    assert_eq!(result["removed"], 1);
    // The first call removes the note: check before any second write.
    assert!(!fx.text().contains("Mention from sam"), "{}", fx.text());
    assert!(fx.text().ends_with("trackers: PROJ-9\n"), "{}", fx.text());
    assert_eq!(fx.write()["removed"], 0);
    assert!(!fx.text().contains("Mention from sam"));
    fx.read();
    assert!(
        fx.has("billing", "tracker", "PROJ-9"),
        "read at the next sync"
    );
}

#[test]
fn business_reading_off_and_a_memory_index_write_no_notes() {
    let fx = items();
    let before = fx.text();
    let got = memory_sync::sync_out(fx.root(), false).unwrap();
    assert_eq!(got["notes"], 0);
    assert!(
        got["reason"].as_str().unwrap().contains("business"),
        "{got}"
    );
    assert_eq!(fx.text(), before);

    let index = fx.home.base.join("MEMORY.md");
    std::fs::write(&index, "- [billing](billing.md)\n").unwrap();
    let mut every = projects::load(fx.root()).unwrap();
    every["billing"]["memory"] = json!(index);
    projects::save(fx.root(), &every).unwrap();
    assert_eq!(fx.write()["notes"], 0);
    assert_eq!(
        std::fs::read_to_string(&index).unwrap(),
        "- [billing](billing.md)\n"
    );
}

#[test]
fn the_setting_turns_both_directions_off() {
    let fx = items();
    fx.home.write(
        "settings.yaml",
        "timezone: Etc/UTC\nproject_memory_sync: false\n",
    );
    fx.append("trackers: PROJ-9\n");
    let before = fx.text();
    let got = memory_sync::run(fx.root(), true).unwrap();
    assert_eq!(got["enabled"], false);
    assert_eq!(
        (&got["in"]["files"], &got["out"]["notes"]),
        (&json!(0), &json!(0)),
        "{got}"
    );
    assert_eq!(fx.text(), before);
    assert!(!fx.has("billing", "tracker", "PROJ-9"));
}

#[test]
fn a_watcher_turn_reads_the_memory_edit_and_writes_notes_only_with_a_plugin() {
    let fx = items();
    fx.append("trackers: PROJ-9\n");
    fx.run(&["day", "watch", "once"]);
    assert!(fx.has("billing", "tracker", "PROJ-9"));
    assert_eq!(notes(&fx.mem), Vec::<String>::new());
    fx.let_business();
    fx.run(&["day", "watch", "once"]);
    assert_eq!(notes(&fx.mem).len(), 4, "{}", fx.text());
}

#[test]
fn a_child_gets_its_notes_in_the_parents_file_headed_with_its_name() {
    let fx = ledger();
    fx.run(&["work", "project", "sync"]);
    let collect = || {
        let (code, out) = fx.home.tty(NOW, &[], &["work", "collect"]);
        assert_eq!(code, 0, "{out}");
        fx.run(&["report", "latest"])
    };
    let report = collect();
    assert!(
        report.contains("Updated project memory files: 2 note(s) written to 1 project(s)"),
        "{report}"
    );
    assert!(
        fx.text()
            .contains("## 2026-10-21 work tools: 2 new item(s) (project ledger)"),
        "{}",
        fx.text()
    );
    assert_eq!(tagged(&fx.mem, "ledger"), CHILD_NOTES);
    assert!(!fx.text().contains("retro moved"));
    let again = collect();
    assert!(!again.contains("project memory"), "{again}");
    assert_eq!(notes(&fx.mem), CHILD_NOTES);
    assert_eq!(fx.read()["files"], 0);
    assert!(!fx.has("billing", "chat", "C0LED") && !fx.has("billing", "tracker", "LED-4"));
    let said = fx.mark_personal(LEDGER_MENTION);
    assert!(
        said.contains("; 1 project memory note(s) removed"),
        "{said}"
    );
    assert_eq!(tagged(&fx.mem, "ledger"), CHILD_NOTES[..1]);
    assert_eq!(fx.write()["notes"], 0);
}

#[test]
fn an_item_of_the_parent_or_of_two_children_is_written_once() {
    let fx = ledger();
    fx.source("billing", "chat", "#eng-ledger");
    assert_eq!(fx.write()["notes"], 2);
    let own = format!(
        "## 2026-10-21 work tools: 1 new item(s)\n\n{}\n",
        CHILD_NOTES[1]
    );
    assert!(fx.text().contains(&own), "{}", fx.text());
    assert_eq!(tagged(&fx.mem, "ledger"), CHILD_NOTES[..1]);

    drop(fx);
    let fx = ledger();
    fx.run(&["work", "project", "add", "ledger-ui", "--parent", "billing"]);
    fx.source("ledger-ui", "chat", "#eng-ledger");
    assert_eq!(fx.write()["notes"], 2);
    let both = format!(
        "## 2026-10-21 work tools: 1 new item(s) (projects ledger, ledger-ui)\n\n{}\n",
        CHILD_NOTES[1]
    );
    assert!(fx.text().contains(&both), "{}", fx.text());
    assert_eq!(
        notes(&fx.mem)
            .iter()
            .filter(|n| *n == CHILD_NOTES[1])
            .count(),
        1
    );
}

#[test]
fn a_childs_own_memory_wins_and_a_parent_index_takes_no_notes() {
    let fx = ledger();
    let own = fx.home.base.join("ledger-notes.md");
    std::fs::write(&own, "# ledger\n").unwrap();
    fx.run(&["work", "project", "memory", "ledger", own.to_str().unwrap()]);
    assert_eq!(fx.write()["notes"], 2);
    assert_eq!(notes(&own), CHILD_NOTES);
    assert!(!std::fs::read_to_string(&own)
        .unwrap()
        .contains("(project ledger)"));
    assert!(notes(&fx.mem).is_empty());

    drop(fx);
    let fx = ledger();
    let index = fx.home.base.join("MEMORY.md");
    std::fs::write(&index, "- [billing](billing.md)\n").unwrap();
    let mut every = projects::load(fx.root()).unwrap();
    every["billing"]["memory"] = json!(index);
    projects::save(fx.root(), &every).unwrap();
    assert_eq!(fx.write()["notes"], 0);
    assert_eq!(
        std::fs::read_to_string(&index).unwrap(),
        "- [billing](billing.md)\n"
    );
}

#[test]
fn careerbrews_writes_are_not_read_back_but_the_owners_lines_are() {
    let fx = items();
    fx.read();
    assert_eq!(fx.write()["notes"], 4);
    assert_eq!(fx.read()["files"], 0);
    let lines = ["Decision: freeze on 2026-10-20 https://example.com/x".to_owned()];
    research::write_memory(
        fx.root(),
        "billing",
        "2026-10-21 doc doc-billing-9: PRD",
        &lines,
    )
    .unwrap();
    assert_eq!(fx.read()["files"], 0, "research writes are recorded too");
    assert!(!fx.has("billing", "url", "https://example.com/x"));

    drop(fx);
    let fx = items();
    fx.write();
    fx.append("status: blocked on the infra review\n- repo: https://github.com/acme/ledger\n");
    fx.read();
    assert_eq!(
        fx.memory_source("billing")["status"],
        "blocked on the infra review"
    );
    assert!(fx.has("billing", "repo", "acme/ledger"));
    assert!(!fx.has("billing", "chat", "C0BILL"));
}

#[test]
fn an_edit_made_just_before_a_write_is_not_lost() {
    let fx = items();
    fx.read();
    fx.append("trackers: PROJ-9\n");
    fx.write();
    assert!(fx.has("billing", "tracker", "PROJ-9"));
}

#[test]
fn the_sync_command_reads_without_business_reading() {
    let fx = items();
    let out = fx.run(&["work", "project", "sync"]);
    assert!(out.contains("memory in: 1 changed file(s)"), "{out}");
    assert!(out.contains("business reading is off"), "{out}");
    assert!(notes(&fx.mem).is_empty());
}

#[test]
fn collect_on_a_terminal_writes_the_notes_and_the_report_counts_them() {
    let fx = items();
    let out = fx.run(&["work", "project", "sync"]);
    assert!(out.contains("memory in: 1 changed file(s)"), "{out}");
    assert!(notes(&fx.mem).is_empty());
    let (code, out) = fx.home.tty(NOW, &[], &["work", "collect"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(notes(&fx.mem).len(), 4, "{}", fx.text());
    // The notes are on the page, not in what the run printed.
    assert!(!out.contains("project memory"), "{out}");
    let report = fx.run(&["report", "latest"]);
    assert!(
        report.contains("Updated project memory files: 4 note(s) written to 1 project(s)"),
        "{report}"
    );
    let again = fx.run(&["work", "project", "sync"]);
    assert!(again.contains("memory in: 0 changed file(s)"), "{again}");
    assert_eq!(memory_counts(&fx), (4, 0));

    // A new rule makes one noted event personal: the next collect removes it.
    make_pages_personal(&fx);
    let (code, out) = fx.home.tty(NOW, &[], &["work", "collect"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(memory_counts(&fx), (0, 1));
    let report = fx.run(&["report", "latest"]);
    assert!(
        report.contains("Updated project memory files: 1 note(s) of events now personal removed"),
        "{report}"
    );
}

#[test]
fn collect_with_pages_off_prints_its_project_memory_lines() {
    let fx = items();
    fx.run(&["work", "project", "sync"]);
    fx.run(&["config", "set", "run_pages", "false"]);
    let (code, out) = fx.home.tty(NOW, &[], &["work", "collect"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("project memory: 4 note(s) written to 1 project(s)"),
        "{out}"
    );
    make_pages_personal(&fx);
    let (code, out) = fx.home.tty(NOW, &[], &["work", "collect"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("project memory: 1 note(s) of events now personal removed"),
        "{out}"
    );
}

/// The `memory_notes` and `memory_removed` counts of the newest run.
fn memory_counts(fx: &Fx) -> (u64, u64) {
    let summary: Value = serde_json::from_str(&fx.run(&["report", "latest", "--json"])).unwrap();
    let count = |key: &str| summary["counts"][key].as_u64().unwrap();
    (count("memory_notes"), count("memory_removed"))
}

fn make_pages_personal(fx: &Fx) {
    fx.home.write(
        "work/feed-rules.yaml",
        &format!("{RULES}  - {{name: pages, when: {{source: pagerduty}}, personal: true}}\n"),
    );
    fx.run(&["work", "feed", "retriage"]);
}

#[test]
fn the_sync_events_hold_no_content() {
    let fx = items();
    fx.append(EDIT);
    fx.let_business();
    // The command logs the sync events.
    fx.run(&["work", "project", "sync"]);
    let log = fx.home.read("logs/events.jsonl");
    let names: BTreeSet<String> = log
        .lines()
        .map(|l| {
            serde_json::from_str::<Value>(l).unwrap()["event"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert!(
        names.contains("work.memory.in") && names.contains("work.memory.out"),
        "{names:?}"
    );
    for leak in ["eng-billing", "Invoice", "schema frozen", "PROJ-7", "acme"] {
        assert!(!log.contains(leak), "{leak}");
    }
}

/// #3023: the person saves the notes file between the read and the write.
/// Their edit stays, inside and outside the data folder, and the next sync
/// imports it.
#[test]
fn an_edit_between_the_read_and_the_write_is_kept() {
    let fx = billing();
    let root = fx.home.data.clone();
    let inside = root.join("notes/billing.md");
    std::fs::create_dir_all(inside.parent().unwrap()).unwrap();
    for (memory, file) in [
        ("notes/billing.md", inside),
        (fx.mem.to_str().unwrap(), fx.mem.clone()),
    ] {
        std::fs::write(&file, "# billing\n").unwrap();
        memory_sync::append_locked(
            &root,
            memory,
            "2026-10-21 test",
            &["one".to_owned()],
            || {
                std::fs::write(&file, "# billing\ntrackers: PROJ-9\n").unwrap();
                Ok(())
            },
        )
        .unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            text.starts_with("# billing\ntrackers: PROJ-9\n") && text.contains("- one"),
            "{memory}: {text}"
        );
        assert!(memory_sync::unread_edit(&root, memory).unwrap(), "{memory}");
    }
}

/// #3035: the person saves a data-folder notes file after it was read again
/// and before it is replaced. No line of theirs is lost.
#[test]
fn a_save_just_before_the_replace_is_kept() {
    let fx = billing();
    let root = fx.home.data.clone();
    let file = root.join("notes/billing.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "# billing\n").unwrap();
    let mut saved = false;
    memory_sync::append_file_with(&root, &file, "# billing\n", "- one\n", || {
        if !saved {
            saved = true;
            std::fs::write(&file, "# billing\n- owner\n")?;
        }
        Ok(())
    })
    .unwrap();
    assert!(saved);
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "# billing\n- owner\n- one\n"
    );
}

/// #3035: a stop on either side of the save of the projects. The next run
/// ends as one unbroken run does: 20 added and 1 proposed, also when older
/// proposals were waiting.
#[test]
fn a_stop_during_the_import_adds_no_proposed_source() {
    let links = |last: usize| -> String {
        (1..=last)
            .map(|n| format!("https://github.com/acme/repo-{n}\n"))
            .collect()
    };
    for (older, stop_at) in [(false, 1), (false, 2), (true, 1), (true, 2)] {
        let fx = billing();
        if older {
            fx.append(&links(41));
            fx.read();
            fx.append("One more line.\n");
        } else {
            fx.read();
            fx.append(&links(21));
        }
        let sources = fx.sources("billing").len();
        let mut calls = 0;
        let stopped = memory_sync::sync_in_with(fx.root(), || {
            calls += 1;
            if calls == stop_at {
                return Err(careerbrew_projects::ProjectError::value("stop"));
            }
            Ok(())
        });
        assert!(stopped.is_err());
        fx.read();
        let proposed = fx.project("billing")["proposed"].clone();
        let at = format!("older {older}, stop {stop_at}: {proposed}");
        assert_eq!(fx.sources("billing").len(), sources + 20, "{at}");
        assert_eq!(proposed.as_array().map(Vec::len), Some(1), "{at}");
    }
}
