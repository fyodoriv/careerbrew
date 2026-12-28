//! `day send --sources` (#103): the update is written from what the day's
//! sessions did and in the shape of the last sent updates. All data here is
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
    for day in ["2026-11-27", "2026-11-30", "2026-12-01"] {
        let file = home.base.join(format!("sent-{day}.txt"));
        std::fs::write(&file, SENT).unwrap();
        home.ok(
            NOW,
            &["day", "pm-sent", file.to_str().unwrap(), "--day", day],
        );
    }
    home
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
