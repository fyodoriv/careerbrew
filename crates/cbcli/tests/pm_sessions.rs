//! `day send --sources` (#103): the update is written from what the day's
//! sessions did and in the shape of the last sent updates. The afternoon
//! phase (#43) asks for it at a set time and sends nothing. All data here is
//! synthetic.

mod port_home;

use port_home::Home;
use serde_json::Value;

const NOW: &str = "2026-12-02T15:00:00+00:00";

const SENT: &str = "Today
**Orchard**: I merged 2 changes.
**Harbor**: I fixed 1 test.
Tomorrow
**Harbor**: I will ship the importer.
";

const SESSIONS: &str = r#"{"sessions": [
 {"id": "live-1", "project": "orchard", "day": "2026-12-02", "started": "2026-12-02T09:00", "ended": "",
  "handoff": "parser merged; next: docs", "handoff_link": "", "handoff_at": "2026-12-02T11:00"},
 {"id": "archived-2", "project": "harbor", "day": "2026-12-01", "started": "2026-12-01T09:00",
  "ended": "2026-12-02T10:00", "handoff": "", "handoff_link": "", "handoff_at": ""},
 {"id": "old-3", "project": "meadow", "day": "2026-11-30", "started": "2026-11-30T09:00",
  "ended": "2026-11-30T17:00", "handoff": "old work", "handoff_link": "", "handoff_at": "2026-11-30T17:00"}
], "claims": []}"#;

fn home() -> Home {
    let home = Home::new(&[
        ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
        ("work/sessions.json", SESSIONS),
    ]);
    // `day pm-sent` keeps only the text of a shown draft, so write the files.
    for day in ["2026-11-27", "2026-11-30", "2026-12-01"] {
        home.write(&format!("day/pm-sent-{day}.md"), &sent_on(day));
    }
    home
}

/// Each day's text differs, so a swap is seen. An indented line names no project.
fn sent_on(day: &str) -> String {
    format!("{SENT}  seen {day}")
}

fn owner(home: &Home, args: &[&str]) -> Value {
    let (code, out) = home.tty(NOW, &[], args);
    assert_eq!(code, 0, "{out}");
    serde_json::from_str(out.trim()).unwrap_or_else(|error| panic!("{error}: {out}"))
}

#[test]
fn sources_list_todays_sessions_and_the_last_two_sent_updates() {
    let home = home();
    // `--yes` next to `--sources` still sends nothing.
    let got = owner(&home, &["day", "send", "--sources", "--yes"]);
    assert_eq!(
        port_home::column(&got["sessions"], "id"),
        ["live-1", "archived-2"]
    );
    assert_eq!(got["sessions"][0]["handoff"], "parser merged; next: docs");
    assert_eq!(got["sessions"][0]["rebuild"], "");
    let rebuild = got["sessions"][1]["rebuild"].as_str().unwrap();
    assert!(rebuild.contains("session transcript"), "{rebuild}");
    assert_eq!(
        port_home::column(&got["sent"], "day"),
        ["2026-12-01", "2026-11-30"]
    );
    for (at, day) in ["2026-12-01", "2026-11-30"].iter().enumerate() {
        assert_eq!(got["sent"][at]["text"], sent_on(day));
    }
    assert!(got["rules"].to_string().contains("check each claim live"));
    assert!(!home.data.join("day/pm-sending-2026-12-02.json").exists());
}

#[test]
fn sources_hint_at_status_words_project_order_and_dropped_promises() {
    let home = home();
    let draft = "Today
**Orchard**: I merged the parser (done).
**Harbor**: I fixed 2 tests.
Tomorrow
**Harbor**: I will write docs.
**Orchard**: I will add the flag.
";
    let got = owner(&home, &["day", "send", "--sources", "--text", draft]);
    assert_eq!(
        port_home::column(&got["checks"], "rule"),
        ["status-word", "project-order"]
    );
    let dropped = "Today\n**Orchard**: I merged 1 change, see [done](https://example.com/1).\n";
    let got = owner(&home, &["day", "send", "--sources", "--text", dropped]);
    assert_eq!(
        port_home::column(&got["checks"], "rule"),
        ["dropped-promise"]
    );
    assert_eq!(got["checks"][0]["line"], "harbor");
    // A project name inside another word does not keep the promise.
    let inside = "Today\n**Orchard**: I merged the harbormaster fix.\n";
    let got = owner(&home, &["day", "send", "--sources", "--text", inside]);
    assert_eq!(got["checks"][0]["line"], "harbor");
    let got = owner(&home, &["day", "send", "--sources", "--text", SENT]);
    assert_eq!(got["checks"], serde_json::json!([]));
}

#[test]
fn an_agent_without_business_access_gets_counts_only() {
    let home = home();
    let out = home.ok(NOW, &["day", "send", "--sources"]);
    let got: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(got["sessions"], 2);
    assert_eq!(got["without_handoff"], 1);
    assert_eq!(got["sent"], 2);
    for text in ["parser merged", "ship the importer", "archived-2"] {
        assert!(!out.contains(text), "{out}");
    }
}

/// Wednesday; `auto` is an hour before the default work end of 17:30.
const ASK: &str = "2026-12-02T16:35:00+00:00";

fn timed(setting: &str) -> Home {
    let settings = format!("timezone: Etc/UTC\nrun_pages: false\n{setting}");
    Home::new(&[("settings.yaml", &settings)])
}

fn pass(home: &Home, now: &str) -> String {
    let (code, out, err) = home.run(now, &["day", "loop", "pass"]);
    // 1 means a step of the cycle failed; the afternoon tick still ran.
    assert!(code < 2, "{out}{err}");
    out
}

fn day_record(home: &Home) -> Value {
    serde_json::from_str(&home.read("day/work-2026-12-02.json")).unwrap()
}

#[test]
fn the_afternoon_phase_is_off_by_default_and_on_days_off() {
    let off = timed("");
    assert!(!pass(&off, ASK).contains("afternoon update"));
    let early = timed("pm_draft_at: auto\n");
    let out = pass(&early, "2026-12-02T16:25:00+00:00");
    assert!(!out.contains("afternoon update"), "{out}");
    let saturday = timed("pm_draft_at: auto\n");
    let out = pass(&saturday, "2026-12-05T16:35:00+00:00");
    assert!(!out.contains("afternoon update"), "{out}");
}

#[test]
// Intentional difference from Python: only a visible pass can claim the question.
fn silent_catch_up_leaves_the_afternoon_question_for_the_next_pass() {
    let home = timed("pm_draft_at: auto\nwork_end: '17:30'\n");
    home.write(
        "day/loops.json",
        r#"{"next_at":"2026-12-02T16:20:00+00:00"}"#,
    );
    let (code, out, err) = home.run(ASK, &["day", "loop", "catch-up"]);
    assert!(
        code < 2 && out.contains("turn-start catch-up:") && !out.contains("current"),
        "{out}{err}"
    );
    assert!(!out.contains("afternoon update"), "{out}");
    let shown = pass(&home, "2026-12-02T16:36:00+00:00");
    assert!(
        shown.contains("afternoon update since 16:36: ask the user once"),
        "{shown}"
    );
    assert_eq!(day_record(&home)["wrap_control"]["hold"], true);
}

#[test]
fn the_afternoon_phase_asks_once_and_holds_the_wrap_up() {
    let home = timed("pm_draft_at: auto\n");
    let first = pass(&home, ASK);
    assert!(
        first.contains("afternoon update since 16:35: ask the user once"),
        "{first}"
    );
    assert!(
        first.contains("wrap-up held until careerbrew day end"),
        "{first}"
    );
    assert_eq!(day_record(&home)["wrap_control"]["hold"], true);
    // Past the wrap-up time and past the work end: still held, not asked again.
    for now in ["2026-12-02T17:10:00+00:00", "2026-12-02T18:00:00+00:00"] {
        let out = pass(&home, now);
        assert!(out.contains("do not ask again"), "{out}");
        assert!(out.contains("no handoff for tomorrow until"), "{out}");
        assert!(!out.contains("ask the user once"), "{out}");
        assert!(!out.contains("wrap-up since"), "{out}");
        assert!(!out.contains("end of day by clock"), "{out}");
    }
    assert!(!home.data.join("day/pm-sending-2026-12-02.json").exists());
}

#[test]
fn the_afternoon_phase_keeps_the_users_own_wrap_time() {
    let home = timed("pm_draft_at: \"16:00\"\n");
    home.ok(
        "2026-12-02T15:00:00+00:00",
        &["day", "wrap", "--at", "17:15"],
    );
    let out = pass(&home, "2026-12-02T16:05:00+00:00");
    assert!(out.contains("ask the user once"), "{out}");
    // The day still ends by the clock, so the ask promises no hold.
    assert!(!out.contains("wrap-up held"), "{out}");
    assert_eq!(day_record(&home)["wrap_control"]["at"], "17:15");
    assert_eq!(day_record(&home)["wrap_control"]["hold"], false);
}

#[test]
fn the_setting_is_checked_and_listed_only_once_stored() {
    let home = timed("");
    assert!(!home.ok(NOW, &["config"]).contains("pm_draft_at"));
    let (code, out, err) = home.run(NOW, &["config", "set", "pm_draft_at", "4pm"]);
    assert_ne!(code, 0, "{out}{err}");
    home.ok(NOW, &["config", "set", "pm_draft_at", "16:15"]);
    assert!(home.ok(NOW, &["config"]).contains("pm_draft_at"));
}
