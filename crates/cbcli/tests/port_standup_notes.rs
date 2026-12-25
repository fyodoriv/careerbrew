//! The cases of `tests/unit/test_issue_229.py` (#1812), with no Python: agent
//! talking points and actions in the standup. Synthetic data only.
mod port_home;
use port_home::{column, Home};
use serde_json::{json, Value};

/// A Monday: the window starts at Friday's standup.
const MONDAY: &str = "2026-10-19T09:00:00+00:00";
const TUESDAY: &str = "2026-10-20T11:00:00+00:00";

fn standup(home: &Home, now: &str, flags: &[(&str, Value)]) -> String {
    let mut args = vec!["work".to_owned(), "standup".to_owned()];
    for (flag, value) in flags {
        let path = home.base.join(format!("{}.json", &flag[2..]));
        std::fs::write(&path, value.to_string()).unwrap();
        args.extend([flag.to_string(), path.to_str().unwrap().to_owned()]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (code, out, err) = home.run_with(now, &[("CAREERBREW_EVENTS", "on")], &args);
    assert_eq!(code, 0, "{args:?}: {out}{err}");
    out
}

fn view(home: &Home, now: &str) -> Value {
    let (status, body) = home.get(now, "/api/standup").expect("answered natively");
    assert_eq!(status, 200, "{body}");
    body
}

fn extra(title: &str, hour: u8, kind: &str, row: Option<&str>) -> Value {
    let at = format!("2026-10-16T{hour}:00:00");
    let mut action = json!({"title": title, "at": at, "kind": kind});
    if let Some(row) = row {
        action["row"] = json!(row);
    }
    action
}

#[test]
fn agent_notes_add_work_stay_sealed_and_end_with_the_window() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    std::fs::remove_file(home.data.join(".plaintext")).unwrap();
    let rows = json!([{"title": "Order export", "owner": "me"},
        {"title": "Billing ledger", "owner": "me"}, {"title": "Search ranking", "owner": "Ana"}]);
    standup(&home, MONDAY, &[("--rows", rows)]);
    assert_eq!(view(&home, MONDAY)["rows"], json!([]));

    let finance = "Agreed the ledger schema with finance";
    let meeting = extra(finance, 14, "meeting", Some("Billing ledger"));
    standup(&home, MONDAY, &[("--extra", json!([meeting]))]);
    let report = view(&home, MONDAY);
    assert_eq!(column(&report["rows"], "title"), ["Billing ledger"]);
    let row = &report["rows"][0];
    assert_eq!(column(&row["actions"], "title"), [finance]);
    let action = &row["actions"][0];
    assert_eq!(action["nouns"], json!(["meeting"]));
    assert_eq!(
        (&action["via"], &action["extra"]),
        (&json!("an agent"), &json!(true))
    );
    assert_eq!(row["talking_point"], format!("{finance} (1 meeting)."));
    for key in ["actions", "on_rows", "extra"] {
        assert_eq!(report["counts"][key], 1, "{key}: {report}");
    }

    let url = "https://slack.example.com/archives/C1/p1";
    let mut thread = extra(
        "Reviewed the ranking thread",
        15,
        "slack",
        Some("Search ranking"),
    );
    thread["url"] = json!(url);
    standup(&home, MONDAY, &[("--extra", json!([thread]))]);
    let report = view(&home, MONDAY);
    assert_eq!(column(&report["rows"], "title"), ["Search ranking"]);
    let action = &report["rows"][0]["actions"][0];
    assert_eq!(
        (&action["url"], &action["nouns"]),
        (&json!(url), &json!(["thread"]))
    );
    assert_eq!(report["hidden"], 2);

    let demo = extra("Order export demo for support", 16, "mail", None);
    standup(&home, MONDAY, &[("--extra", json!([demo]))]);
    let report = view(&home, MONDAY);
    assert_eq!(report["rows"], json!([]));
    let groups = report["groups"].as_array().unwrap();
    let other: Vec<&str> = groups
        .iter()
        .flat_map(|g| column(&g["actions"], "title"))
        .collect();
    assert_eq!(other, ["Order export demo for support"]);

    let talk = json!({"Order export": "Said PROJECTZEBRA on the call."});
    let sync = extra("PROJECTOKAPI sync", 14, "meeting", Some("Billing ledger"));
    let out = standup(
        &home,
        MONDAY,
        &[("--talk", talk), ("--extra", json!([sync]))],
    );
    assert!(
        out.contains("agent notes: 1 talking point, 1 extra action (kept until the next standup)"),
        "{out}"
    );
    assert!(!out.contains("PROJECT"), "{out}");
    let kept = std::fs::read(home.data.join("work/standup-notes.json")).unwrap();
    assert!(!String::from_utf8_lossy(&kept).contains("PROJECT"));
    let log = home.read("logs/events.jsonl");
    assert!(
        log.contains("work.standup.notes") && !log.contains("PROJECT"),
        "{log}"
    );
    let report = view(&home, MONDAY);
    assert_eq!(
        column(&report["rows"], "title"),
        ["Order export", "Billing ledger"]
    );
    assert_eq!(report["rows"][0]["agent_written"], true);
    assert_eq!(
        report["rows"][1]["actions"][0]["title"],
        "PROJECTOKAPI sync"
    );
    assert_eq!(report["counts"]["talked"], 1);
    let page = home.read("out/standup.html");
    assert!(page.contains("written by an agent"), "{page}");
    let stdin = ["work", "standup", "--extra", "-", "--rows", "-"];
    assert_eq!(home.run(MONDAY, &stdin).0, 2, "stdin feeds one input only");

    let next = view(&home, TUESDAY);
    assert_eq!(next["rows"], json!([]));
    assert_eq!(
        (&next["counts"]["extra"], &next["counts"]["talked"]),
        (&json!(0), &json!(0))
    );
    standup(&home, TUESDAY, &[]);
    assert!(!home.data.join("work/standup-notes.json").exists());
}

/// Each input Python refuses stays refused: no success and no notes. The good
/// input at the end proves that the notes path is the one a save writes.
#[test]
fn a_bad_talk_or_extra_input_is_not_saved() {
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\n")]);
    let rows = json!([{"title": "Order export", "owner": "me"}]);
    standup(&home, MONDAY, &[("--rows", rows)]);
    let at = "2026-10-16T14:00:00";
    let action = json!({"title": "x", "at": at, "kind": "meeting"});
    let with = |key: &str, value: &str| {
        let mut bad = action.clone();
        bad[key] = json!(value);
        ("--extra", json!([bad]))
    };
    let cases = [
        ("--talk", json!({"Order export": "x".repeat(201)})),
        ("--talk", json!({"Nope": "said"})),
        ("--talk", json!({"Order export": ""})),
        ("--talk", json!(["not a mapping"])),
        ("--extra", json!([{"at": at, "kind": "meeting"}])),
        with("at", "soon"),
        with("at", "2026-10-10T14:00:00"),
        ("--extra", json!([{"title": "x", "at": at}])),
        with("row", "Nope"),
        ("--extra", json!({"title": "x"})),
    ];
    let notes = home.data.join("work/standup-notes.json");
    let input = home.base.join("in.json");
    let save = |flag: &str, value: &Value| {
        std::fs::write(&input, value.to_string()).unwrap();
        let file = input.to_str().unwrap();
        home.run(MONDAY, &["work", "standup", flag, file])
    };
    for (flag, value) in cases {
        let (code, out, err) = save(flag, &value);
        assert_ne!(code, 0, "{flag} {value}: {out}{err}");
        assert!(!notes.exists(), "{flag} {value}");
    }
    let (code, out, err) = save("--extra", &json!([action]));
    assert_eq!(code, 0, "{out}{err}");
    assert!(notes.exists());
}
