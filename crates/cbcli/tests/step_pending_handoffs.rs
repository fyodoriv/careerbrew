//! The next morning starts where the evening ended (#32, #48): day start
//! lists the pending sessions of the last work day first, and
//! `work session handoff <id> template` fills the handoff sections from what
//! the session saved. Synthetic homes only.
mod port_home;

use port_home::Home;
use serde_json::{json, Value};

const THU: &str = "2026-10-22T09:00:00+00:00";
const FRI: &str = "2026-10-23T09:00:00+00:00";
/// The next work day after `FRI` is a Monday: "yesterday" holds no work.
const MON: &str = "2026-10-26T09:00:00+00:00";
const NEXT: &str = "SYNTHETIC-NEXT-STEP";

fn home(settings: &str) -> Home {
    let settings = format!("work_checkouts: []\nwork_session_cap: 9\n{settings}");
    let h = Home::new(&[("settings.yaml", &settings)]);
    for project in ["alpha", "bravo", "carol", "delta", "echo"] {
        h.ok(THU, &["work", "project", "add", project]);
    }
    h
}

fn open(h: &Home, now: &str, project: &str, id: &str) {
    h.ok(now, &["work", "session", "open", project, "--id", id]);
}

fn finish(h: &Home, now: &str, id: &str, text: &str) {
    h.ok(now, &["work", "session", "handoff", id, text]);
    h.ok(now, &["work", "session", "end", id]);
}

/// Friday evening: `alpha` waits, `bravo` is done, `carol` wrote nothing,
/// `delta` waits but is quiet. `echo` waited on Thursday, an older day.
fn friday(h: &Home) {
    open(h, THU, "echo", "old-echo");
    finish(h, THU, "old-echo", "SYNTHETIC-OLDER-STEP");
    for (project, id) in [
        ("alpha", "s-alpha"),
        ("bravo", "s-bravo"),
        ("carol", "s-carol"),
        ("delta", "s-delta"),
    ] {
        open(h, FRI, project, id);
    }
    finish(h, FRI, "s-alpha", NEXT);
    finish(h, FRI, "s-bravo", "Nothing pending.");
    finish(h, FRI, "s-delta", "SYNTHETIC-QUIET-STEP");
    h.ok(
        FRI,
        &[
            "work",
            "project",
            "set",
            "delta",
            "--quiet-until",
            "2026-11-30",
        ],
    );
}

/// The owner's view: a terminal may show saved text.
fn start_text(h: &Home) -> String {
    let (code, out) = h.tty(MON, &[], &["day", "start"]);
    assert_eq!(code, 0, "{out}");
    out
}

fn carried(start: &Value) -> Vec<&str> {
    let rows = start["carried"].as_array().map(Vec::as_slice);
    rows.unwrap_or_default()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect()
}

#[test]
fn day_start_lists_the_pending_sessions_of_the_last_work_day_first() {
    let h = home("");
    friday(&h);
    let out = start_text(&h);
    let first = out.lines().next().unwrap();
    assert!(first.starts_with("pending from 2026-10-23: 2"), "{out}");
    assert!(out.contains(&format!("alpha (s-alpha): {NEXT}")), "{out}");
    assert!(out.contains("carol (s-carol): no handoff"), "{out}");
    assert!(out.contains("careerbrew work session open alpha"), "{out}");
    assert!(out.contains("open none until the user picks"), "{out}");
    for absent in ["(s-bravo)", "(s-delta)", "(old-echo)"] {
        assert!(!out.contains(absent), "{absent}: {out}");
    }
}

#[test]
fn an_agent_gets_the_ids_and_no_saved_text() {
    let h = home("");
    friday(&h);
    let start = h.json(MON, &["day", "start", "--json"]);
    assert_eq!(carried(&start), ["s-alpha", "s-carol"], "{start}");
    assert!(start["carried"][0].get("project").is_none(), "{start}");
    assert_eq!(start["carried"][0]["day"], json!("2026-10-23"));
    assert_eq!(start["carried"][0]["handoff"], json!(true));
    assert_eq!(start["carried"][1]["handoff"], json!(false));
    assert!(!start.to_string().contains(NEXT), "{start}");
}

#[test]
fn day_start_opens_nothing_by_itself() {
    let h = home("");
    friday(&h);
    h.json(MON, &["day", "start", "--json"]);
    let saved = h.json(MON, &["work", "session", "list", "--json"]);
    let today = saved["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["day"] == "2026-10-26")
        .count();
    assert_eq!(today, 0, "{saved}");
}

#[test]
fn the_setting_asks_the_agent_to_reopen_each_one() {
    let h = home("work_session_reopen: true\n");
    friday(&h);
    let out = start_text(&h);
    assert!(out.contains("reopen each one now"), "{out}");
    assert!(!out.contains("open none until the user picks"), "{out}");
}

#[test]
fn the_gate_still_shows_the_handoff_to_the_owner() {
    let h = home("");
    h.ok(FRI, &["day", "handoff", "add", "waiting", NEXT]);
    let (code, out) = h.tty(MON, &[], &["day", "start", "--gate"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains(NEXT), "{out}");
}

#[test]
fn a_recreated_project_does_not_inherit_a_session() {
    // Intentional difference from Python: the same name is not enough.
    let h = home("");
    open(&h, FRI, "alpha", "old-session");
    finish(&h, FRI, "old-session", NEXT);
    h.ok(MON, &["work", "project", "remove", "alpha", "--yes"]);
    h.ok(MON, &["work", "project", "add", "alpha"]);
    let out = start_text(&h);
    assert!(!out.contains("old-session") && !out.contains(NEXT), "{out}");
}

#[test]
fn a_reopened_project_leaves_the_list() {
    let h = home("");
    friday(&h);
    open(&h, MON, "alpha", "s-alpha-2");
    let start = h.json(MON, &["day", "start", "--json"]);
    assert_eq!(carried(&start), ["s-carol"], "{start}");
}

#[test]
fn a_day_with_nothing_pending_adds_nothing() {
    let h = home("");
    open(&h, FRI, "bravo", "s-bravo");
    finish(&h, FRI, "s-bravo", "nothing pending: shipped the report");
    let start = h.json(MON, &["day", "start", "--json"]);
    assert!(start.get("carried").is_none(), "{start}");
    assert!(!start_text(&h).contains("pending from"));
}

#[test]
fn a_session_archived_without_a_handoff_is_named_at_day_start() {
    let h = home("");
    open(&h, FRI, "alpha", "local_a1");
    let folder = h
        .base
        .join("Library/Application Support/Claude/claude-code-sessions/acct/org");
    std::fs::create_dir_all(&folder).unwrap();
    let record = json!({"sessionId": "local_a1", "isArchived": true});
    std::fs::write(folder.join("local_a1.json"), record.to_string()).unwrap();
    let out = start_text(&h);
    assert!(out.contains("handoff missing: session local_a1"), "{out}");
}

#[test]
fn the_template_fills_sections_from_the_session_and_leaves_out_empty_ones() {
    let h = home("");
    open(&h, FRI, "alpha", "s-alpha");
    h.ok(FRI, &["work", "session", "handoff", "s-alpha", NEXT]);
    h.ok(
        FRI,
        &[
            "work",
            "session",
            "ask",
            "s-alpha",
            "SYNTHETIC-ASK",
            "--recheck",
            "https://example.com/thread",
        ],
    );
    let done = json!({"at": FRI, "agent": "claude", "run": "s-alpha", "status": "done",
        "title": "SYNTHETIC-DONE", "url": "https://example.com/pr/1", "project": "alpha"});
    let other = json!({"at": FRI, "agent": "claude", "run": "someone-else", "status": "done",
        "title": "SYNTHETIC-OTHER", "url": "", "project": "alpha"});
    h.write("work/agents/events.jsonl", &format!("{done}\n{other}\n"));
    let before = h.read("work/sessions.json");
    let (code, out) = h.tty(
        FRI,
        &[],
        &["work", "session", "handoff", "s-alpha", "template"],
    );
    assert_eq!(code, 0, "{out}");
    for want in [
        "## First next step",
        NEXT,
        "## Done with links",
        "SYNTHETIC-DONE https://example.com/pr/1",
        "## User asks with draft links",
        "SYNTHETIC-ASK https://example.com/thread",
    ] {
        assert!(out.contains(want), "{want}: {out}");
    }
    for absent in [
        "## Goal and promise",
        "## Owned work",
        "## Watches to re-arm",
        "SYNTHETIC-OTHER",
    ] {
        assert!(!out.contains(absent), "{absent}: {out}");
    }
    assert_eq!(h.read("work/sessions.json"), before, "it saves nothing");
}

/// East of UTC, the early morning is still the day before in UTC (#3059).
#[test]
fn the_template_keeps_the_early_morning_asks_east_of_utc() {
    let h = home("timezone: Europe/Paris\n");
    let early = "2026-10-23T00:30:00";
    open(&h, early, "alpha", "s-alpha");
    h.ok(
        early,
        &[
            "work",
            "session",
            "ask",
            "s-alpha",
            "SYNTHETIC-ASK",
            "--recheck",
            "https://example.com/thread",
        ],
    );
    let (code, out) = h.tty(early, &[], &TEMPLATE);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("SYNTHETIC-ASK"), "{out}");
}

#[test]
fn an_agent_gets_no_template_text() {
    let h = home("");
    open(&h, FRI, "alpha", "s-alpha");
    h.ok(FRI, &["work", "session", "handoff", "s-alpha", NEXT]);
    let (code, out, err) = h.run(FRI, &["work", "session", "handoff", "s-alpha", "template"]);
    assert!(!format!("{out}{err}").contains(NEXT), "{code} {out}{err}");
}

#[test]
fn an_agent_gets_no_project_name_at_day_start() {
    let h = home("");
    h.ok(FRI, &["work", "project", "add", "zulu-project"]);
    open(&h, FRI, "zulu-project", "s-one");
    finish(&h, FRI, "s-one", NEXT);
    for args in [&["day", "start"][..], &["day", "start", "--json"]] {
        let out = h.ok(MON, args);
        assert!(out.contains("s-one"), "{out}");
        assert!(!out.contains("zulu-project"), "{out}");
    }
}

#[test]
fn an_inactive_project_leaves_the_list() {
    let h = home("");
    friday(&h);
    h.ok(
        FRI,
        &["work", "project", "deactivate", "carol", "--reason", "hold"],
    );
    let start = h.json(MON, &["day", "start", "--json"]);
    assert_eq!(carried(&start), ["s-alpha"], "{start}");
}

const TEMPLATE: [&str; 5] = ["work", "session", "handoff", "s-alpha", "template"];

#[test]
fn a_template_request_never_saves_whatever_stops_it() {
    let h = home("");
    open(&h, FRI, "alpha", "s-alpha");
    h.ok(FRI, &["work", "session", "handoff", "s-alpha", NEXT]);
    // The session file and the day's handoff file, as the real handoff left them.
    let saved = || {
        let day = std::fs::read_to_string(h.data.join("day/handoff-2026-10-23.json"));
        (h.read("work/sessions.json"), day.ok())
    };
    let before = saved();
    let unchanged = || assert_eq!(saved(), before);
    // An output setting that other commands hand over on.
    let (code, out) = h.tty(FRI, &[("PYTHONIOENCODING", "utf-8")], &TEMPLATE);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("# Handoff: alpha (s-alpha)"), "{out}");
    unchanged();
    // An early gate of the step.
    let other = [("CAREERBREW_VERSION", "0.0.0-synthetic")];
    let (code, out, err) = h.run_with(FRI, &other, &TEMPLATE);
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.starts_with("error: "), "{out}{err}");
    unchanged();
    // A record the template cannot read.
    h.write("day/loops.json", "{");
    let (code, out) = h.tty(FRI, &[], &TEMPLATE);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("error: "), "{out}");
    unchanged();
}

#[test]
fn the_template_names_no_expired_claim() {
    let h = home("");
    open(&h, FRI, "alpha", "s-alpha");
    let take = |minute: &str, resource: &str| {
        let now = format!("2026-10-23T09:{minute}:00+00:00");
        h.ok(
            &now,
            &["work", "claim", "take", resource, "--session", "s-alpha"],
        );
    };
    take("00", "file:synthetic-old.md");
    take("20", "file:synthetic-live.md");
    let (code, out) = h.tty("2026-10-23T09:40:00+00:00", &[], &TEMPLATE);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("file:synthetic-live.md"), "{out}");
    assert!(!out.contains("file:synthetic-old.md"), "{out}");
}
