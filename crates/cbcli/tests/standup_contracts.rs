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
            .env("CAREERBREW_HOME", root)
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
    )
    .unwrap();
    let notes = standup::parse_notes(&window, &saved, &Value::Null, &input, AT)?;
    standup::build(
        &window,
        standup::Inputs {
            saved: &saved,
            notes: &notes,
            evidence,
            feed: &[],
            ranked: &[],
            me: &[],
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
