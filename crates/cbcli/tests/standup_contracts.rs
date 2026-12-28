//! Standup windows and speaking notes (#200, #307).
use careerbrew_career::{standup, when};
use serde_json::{json, Value};
use std::{fs, process::Command};

#[test]
fn the_report_names_the_comparison_day_before_during_and_after_standup() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    fs::write(root.join(".plaintext"), "").unwrap();
    for (now, mode, day) in [
        ("2026-10-19T10:31", None, "Thu Oct 15"),
        ("2026-10-20T08:00", None, "Mon Oct 19"),
        ("2026-10-20T10:05", None, "Mon Oct 19"),
        ("2026-10-20T23:59", None, "Mon Oct 19"),
        ("2026-10-19T10:31", Some("since-last"), "Mon Oct 19"),
        ("2026-10-19T10:05", Some("since-last"), "Thu Oct 15"),
    ] {
        let mut settings = String::from("timezone: Etc/UTC\n");
        if now.starts_with("2026-10-19") {
            settings.push_str("standup_days: [0,1,2,3]\n");
        }
        if let Some(mode) = mode {
            settings.push_str(&format!("standup_window: {mode}\n"));
        }
        fs::write(root.join("settings.yaml"), settings).unwrap();
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
        cmd.env_clear()
            .env("HOME", root)
            .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root))
            .env("PATH", root)
            .env("CAREERBREW_EVENTS", "off")
            .env("DO_NOT_TRACK", "1")
            .env("CAREERBREW_NOW", now)
            .args(["work", "standup"]);
        if let Some(zone) = std::env::var_os("TZ") {
            cmd.env("TZ", zone);
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{now} {out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        let mode = mode.unwrap_or("previous-day");
        assert!(
            text.contains(&format!("standup since {day}, 10:00 (")),
            "{now} {text}"
        );
        assert!(
            text.contains(&format!(
                "compares against the {day} standup (standup_window {mode})"
            )),
            "{now} {text}"
        );
    }
}

#[test]
fn standup_window_is_listed_and_validated() {
    let input = json!({"vectors":[
        {"id":"default","op":"get","input":{"key":"standup_window"}},
        {"id":"listed","op":"effective","input":{}},
        {"id":"bad","op":"set","input":{"key":"standup_window","raw":"yesterday"}},
        {"id":"good","op":"set","input":{"key":"standup_window","raw":"since-last"}}
    ]});
    let result = careerbrew_purevec::run("settings", &input).unwrap();
    let answer = |i: usize| &result["results"][i]["output"]["ok"];
    assert_eq!(answer(0)["value"]["v"], "previous-day");
    assert!(answer(1).as_array().unwrap().iter().any(|r| r["v"]
        .as_array()
        .unwrap()
        .iter()
        .any(|pair| pair[0]["v"] == "key" && pair[1]["v"] == "standup_window")));
    assert_eq!(answer(2)["raised"], "ValueError");
    assert!(answer(2)["message"]
        .as_str()
        .unwrap()
        .contains("previous-day"));
    assert_eq!(answer(3)["value"]["v"], "since-last");
}

const POINTS: [&str; 3] = [
    "Shipped the API (2 PRs)",
    "Next: the CSV format",
    "Ask: a review from the data team",
];
const AT: &str = "2026-10-19T09:00:00-04:00";

fn report(input: Value, evidence: &[Value]) -> Option<standup::Report> {
    let zone = when::zone("America/Toronto").unwrap();
    let at = |s| when::attach(when::parse(s).unwrap().0, zone);
    let window = standup::Window {
        start: at("2026-10-16T10:00:00"),
        end: at(AT),
        zone,
        minutes: 60,
    };
    let saved = standup::parse_rows(
        &json!([{"title":"Order export","owner":"me","aliases":["Order export"]}]),
        AT,
        &[],
    )
    .unwrap();
    let notes = standup::parse_notes(&window, &saved, &Value::Null, &input, AT, &[])?;
    standup::build(
        &window,
        standup::Inputs {
            saved: &saved,
            notes: &notes,
            evidence,
            feed: &[],
            ranked: &[],
            me: &[],
            terms: &[],
        },
    )
}

#[test]
fn speaking_notes_keep_their_shape_in_the_report_and_html() {
    let many = report(json!({"talk":{"Order export":POINTS}}), &[]).unwrap();
    assert_eq!(many.rows[0]["talking_points"], json!(POINTS));
    assert_eq!(many.rows[0]["talking_point"], POINTS.join(" "));
    let items = POINTS.map(|point| format!("<li>{point}</li>")).join("");
    assert!(many
        .sections
        .join("")
        .contains(&format!(r#"<ul class="talk">{items}</ul>"#)));
    let one = report(
        json!({"talk":{"Order export":"  Shipped\n the API.  "}}),
        &[],
    )
    .unwrap();
    assert_eq!(one.rows[0]["talking_points"], json!(["Shipped the API."]));
    assert!(one
        .sections
        .join("")
        .contains(r#"<p class="talk">Shipped the API."#));
}

#[test]
fn speaking_notes_accept_five_folded_bullets_of_up_to_two_hundred_characters() {
    let mut bullets = vec!["x".repeat(200); 5];
    bullets[0] = " one\n two ".into();
    let got = report(json!({"talk":{"Order export":bullets}}), &[]).unwrap();
    bullets[0] = "one two".into();
    assert_eq!(got.rows[0]["talking_points"], json!(bullets));
}

#[test]
fn the_latest_three_evidence_items_become_separate_bullets() {
    let evidence: Vec<_> = (0..4)
        .map(|n| {
            json!({"id":format!("note-{n}"),"kind":"note",
        "title": format!("Order export: shipped stage {n}"),
        "at":format!("2026-10-16T14:0{n}:00-04:00"),"tags":[],"origin":"user"})
        })
        .collect();
    let got = report(json!({}), &evidence).unwrap();
    let points = got.rows[0]["talking_points"].as_array().unwrap();
    assert_eq!(points.len(), 3);
    for (point, n) in points.iter().zip([3, 2, 1]) {
        let text = point.as_str().unwrap();
        assert!(text.contains(&format!("stage {n}")) && !text.contains("stage 0"));
    }
}

#[test]
fn missing_proof_identifies_only_the_row_with_work() {
    let got = monday(
        "America/Toronto",
        json!([{"title":"Order export","owner":"me","keys":["PROJ-21"]},
               {"title":"Billing ledger","owner":"me"}, {"title":"Search ranking"}]),
        json!({"proof":{}}),
        &[done("a", "Ship PROJ-21", "2026-10-16T12:00:00-04:00")],
        &[],
    );
    assert!(got.rows.is_empty());
    assert_eq!(got.hidden, 2);
    assert_eq!(got.failed.len(), 1);
    let failed = &got.failed[0];
    assert_eq!(failed.row, 1);
    assert_eq!(failed.title, "Order export");
    assert_eq!(failed.errors, ["no proof for this row"]);
    assert_eq!(failed.reason.as_deref(), Some(""));
}

#[test]
fn speaking_notes_cannot_publish_a_row_that_failed_proof() {
    let got = report(
        json!({"talk":{"Order export":POINTS},
        "proof":{"Order export":{"verdict":"fail","proofs":[],"reason":"missing live proof"}}}),
        &[],
    )
    .unwrap();
    assert!(got.rows.is_empty());
    assert_eq!(got.failed.len(), 1);
}

#[test]
fn invalid_speaking_notes_refuse_the_report_and_explain_the_fix() {
    for value in [
        json!([]),
        json!(vec!["one"; 6]),
        json!(["x".repeat(201)]),
        json!("x".repeat(201)),
        json!([""]),
        json!(["one", 2]),
    ] {
        assert!(report(json!({"talk":{"Order export":value}}), &[]).is_none());
        let hint = standup::parse_talk(&value).unwrap_err();
        assert!(hint.contains("fix:"), "{hint}");
    }
}

#[test]
fn the_window_follows_the_days_the_length_and_the_standup_zone() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path();
    fs::write(root.join(".plaintext"), "").unwrap();
    let la = "standup_tz: America/Los_Angeles\nstandup_time: '09:30'\nstandup_window: since-last\n";
    let last = "standup_window: since-last\n";
    let long = "standup_window: since-last\nstandup_minutes: 30\n";
    for (now, extra, since) in [
        ("2026-10-19T09:00", "", "Fri Oct 16, 10:00"),
        (
            "2026-10-19T09:00",
            "standup_days: [0,2]\n",
            "Wed Oct 14, 10:00",
        ),
        ("2026-10-19T10:15", last, "Mon Oct 19, 10:00"),
        ("2026-10-19T10:20", long, "Fri Oct 16, 10:00"),
        ("2026-10-20T12:30-04:00", la, "Mon Oct 19, 09:30"),
        ("2026-10-20T13:00-04:00", la, "Tue Oct 20, 09:30"),
    ] {
        let settings = format!("timezone: America/Toronto\n{extra}");
        fs::write(root.join("settings.yaml"), settings).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .env_clear()
            .env("HOME", root)
            .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root))
            .env("PATH", root)
            .env("CAREERBREW_EVENTS", "off")
            .env("DO_NOT_TRACK", "1")
            .env("CAREERBREW_NOW", now)
            .args(["work", "standup"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{now} {out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        let line = format!("standup since {since} (");
        assert!(text.contains(&line), "{now} {extra}{text}");
    }
}

/// A report over these rows, from Friday's standup to Monday 09:00.
fn monday(
    zone: &str,
    saved: Value,
    notes: Value,
    evidence: &[Value],
    me: &[String],
) -> standup::Report {
    let zone = when::zone(zone).unwrap();
    let at = |s| when::attach(when::parse(s).unwrap().0, zone);
    let window = standup::Window {
        start: at("2026-10-16T10:00:00"),
        end: at("2026-10-19T09:00:00"),
        zone,
        minutes: 60,
    };
    let stamp = "2026-10-19T09:00:00-04:00";
    let saved = standup::parse_rows(&saved, stamp, &[]).unwrap();
    let notes = standup::parse_notes(&window, &saved, &Value::Null, &notes, stamp, &[]).unwrap();
    let inputs = standup::Inputs {
        saved: &saved,
        notes: &notes,
        evidence,
        feed: &[],
        ranked: &[],
        me,
        terms: &[],
    };
    standup::build(&window, inputs).unwrap()
}

fn done(id: &str, title: &str, at: &str) -> Value {
    json!({"id": id, "kind": "external", "title": title, "at": at, "tags": [], "origin": "user"})
}

#[test]
fn work_matches_by_project_then_ticket_then_repo_then_whole_word() {
    let saved = json!({"rows": [
        {"title": "By word", "owner": "me", "aliases": ["export", "log"]},
        {"title": "By repo", "owner": "Sam Lee", "repos": ["acme/shop"]},
        {"title": "By key", "owner": "jane doe", "keys": ["PROJ-7"]},
        {"title": "By project", "owner": "me", "project": "payments"},
        {"title": "No update", "owner": "me"},
    ], "groups": [{"label": "Tooling", "repos": ["agentbrew"], "never_rows": true}]});
    let with = |mut row: Value, key: &str, value: &str| {
        row[key] = json!(value);
        row
    };
    let a = done("a", "Export totals for PROJ-7", "2026-10-16T12:00:00-04:00");
    let b = done("b", "Export rows for PROJ-7", "2026-10-16T12:01:00-04:00");
    let c = done("c", "Export fixes", "2026-10-16T12:02:00-04:00");
    let tool = done("t", "Export skill", "2026-10-16T12:05:00-04:00");
    let evidence = [
        with(with(a, "repo", "acme/shop"), "project", "Payments"),
        with(b, "repo", "acme/shop"),
        with(c, "repo", "acme/shop"),
        done("d", "Export fixes, round two", "2026-10-16T12:03:00-04:00"),
        done("e", "Cleaned the catalog page", "2026-10-16T12:04:00-04:00"),
        with(tool, "repo", "agentbrew"),
    ];
    let me = ["Jane Doe".to_owned()];
    let got = monday("America/Toronto", saved, json!({}), &evidence, &me);
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    let vias: Vec<(String, Vec<String>)> = got
        .rows
        .iter()
        .map(|row| {
            let actions = row["actions"].as_array().unwrap();
            let via = actions.iter().map(|a| text(&a["via"])).collect();
            (text(&row["title"]), via)
        })
        .collect();
    let shown = [
        ("By word", "word \"export\""),
        ("By repo", "repo acme/shop"),
        ("By key", "ticket PROJ-7"),
        ("By project", "project Payments"),
    ]
    .map(|(title, via)| (title.to_owned(), vec![via.to_owned()]));
    assert_eq!(vias, shown);
    let mine: Vec<&Value> = got.rows.iter().map(|row| &row["mine"]).collect();
    assert_eq!(mine, [true, false, true, true]);
    assert_eq!((got.yours, got.hidden), (3, 1));
    assert_eq!(
        got.groups,
        [("Tooling".to_owned(), 1), ("Other work".to_owned(), 1)]
    );
    // The page: the talking point, then the status, then the evidence.
    let section = &got.sections[0];
    let at = |mark: &str| section.find(mark).expect("a part of the section");
    assert!(at("class=\"talk\"") < at("class=\"status\""));
    assert!(at("class=\"status\"") < at("class=\"evidence\""));
}

#[test]
fn a_time_with_no_offset_is_read_in_the_standup_zone() {
    let evidence = [
        done("in", "Moved the ledger job", "2026-10-16T10:30:00"),
        done("out", "Drafted the rollback plan", "2026-10-16T09:30:00"),
    ];
    let zone = "America/Los_Angeles";
    let got = monday(zone, json!([]), json!({}), &evidence, &[]);
    assert_eq!(got.actions, 1);
    let first = &got.group_data[0]["actions"][0];
    assert_eq!(first["title"], "Moved the ledger job");
}

#[test]
fn agent_notes_replace_the_line_add_actions_and_fall_to_other_work() {
    let saved = json!([
        {"title": "Order export", "owner": "me"},
        {"title": "Billing ledger", "owner": "me"},
        {"title": "Search ranking", "owner": "Ana"},
    ]);
    let notes = json!({
        "talk": {"Order export": "Said on the call."},
        "extra": [
            {"title": "Agreed the schema", "at": "2026-10-16T14:00:00", "kind": "meeting", "row": "Billing ledger"},
            {"title": "Demo for support", "at": "2026-10-16T16:00:00", "kind": "mail"},
        ],
    });
    let got = monday("America/Toronto", saved, notes, &[], &[]);
    let titles: Vec<&Value> = got.rows.iter().map(|row| &row["title"]).collect();
    assert_eq!(titles, ["Order export", "Billing ledger"]);
    assert_eq!(got.rows[0]["talking_point"], "Said on the call.");
    assert_eq!(got.rows[0]["agent_written"], true);
    assert_eq!(
        got.rows[1]["talking_point"],
        "Agreed the schema (1 meeting)."
    );
    assert_eq!(got.rows[1]["actions"][0]["via"], "an agent");
    assert_eq!(got.groups, [("Other work".to_owned(), 1)]);
    assert_eq!((got.talked, got.extra, got.hidden), (1, 2, 1));
}

#[test]
fn passing_one_input_keeps_the_other_in_the_same_window() {
    let zone = when::zone("America/Toronto").unwrap();
    let at = |s| when::attach(when::parse(s).unwrap().0, zone);
    let window = |start, end| standup::Window {
        start: at(start),
        end: at(end),
        zone,
        minutes: 15,
    };
    let now = window("2026-10-16T10:00:00", "2026-10-19T09:00:00");
    let next = window("2026-10-19T10:00:00", "2026-10-20T11:00:00");
    let stamp = "2026-10-19T09:00:00-04:00";
    let saved = json!({"rows": [{"title": "Order export"}]});
    let talk = json!({"talk": {"Order export": "Said on the call."}});
    let extra = json!({"extra": [{"title": "Ledger sync", "at": "2026-10-16T14:00:00", "kind": "meeting"}]});
    let first = standup::parse_notes(&now, &saved, &Value::Null, &talk, stamp, &[]).unwrap();
    let both = standup::parse_notes(&now, &saved, &first, &extra, stamp, &[]).unwrap();
    assert_eq!(both["talk"]["Order export"], "Said on the call.");
    assert_eq!(both["extra"][0]["title"], "Ledger sync");
    let later = json!({"talk": {}});
    let new = standup::parse_notes(&next, &saved, &both, &later, stamp, &[]).unwrap();
    assert_eq!(new["extra"], json!([]), "a new window starts empty");
}
