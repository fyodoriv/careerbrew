//! Recorded prep and PM note cases for the Part D unit map (#2088).
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::{Home, Observed, Setup, Side};
use serde_json::{json, Value};
use std::{fs, path::Path};

const NOW: &str = "2026-10-21T10:00:00+00:00";
const DAY: &str = "2026-10-21";
const NOTE: &str = "SYNTHETICWHY";

fn home(id: &'static str, files: &[(&'static str, &'static str)]) -> Home {
    let mut saved = vec![
        (".plaintext", ""),
        (
            "settings.yaml",
            "timezone: Etc/UTC\npm_slack: '#synthetic'\n",
        ),
    ];
    saved.extend_from_slice(files);
    let mut h = oracle::prepare_setup(&Setup {
        id,
        cli: &[],
        files: saved.leak(),
    });
    common::native_checkout(&mut h);
    common::with_env(&mut h, "CAREERBREW_EXTRA_KNOWLEDGE", "0");
    h
}

fn json_out(got: Observed) -> Value {
    assert_eq!(got.code, Some(0), "{got:?}");
    serde_json::from_str(&got.stdout).unwrap()
}

fn json_file(root: &Path, file: &str) -> Value {
    serde_json::from_slice(&fs::read(root.join(file)).unwrap()).unwrap()
}

#[test]
fn legal_names_and_aliases_share_prep_history_without_duplicate_gaps() {
    common::strict_here(NOW);
    let h = home(
        "prep-alias",
        &[
            (
                "plugins.lock.json",
                r#"{"plugins":{"synthetic-interview-loops":{"name":"synthetic-interview-loops","origin":"plugin:synthetic-interview-loops","version":"1.0.0","exec_allowed":false,"commands":[]}}}"#,
            ),
            (
                "plugins/synthetic-interview-loops/careerbrew-plugin.yaml",
                include_str!(
                    "../../../tests/fixtures/plugin-2088-interview/careerbrew-plugin.yaml"
                ),
            ),
            (
                "plugins/synthetic-interview-loops/company-orbit.yaml",
                include_str!("../../../tests/fixtures/plugin-2088-interview/company-orbit.yaml"),
            ),
        ],
    );
    let names = ["Orbit Test Inc", "Orbit Test, Inc.", "orbit.test LLC", "OT"];
    for name in names {
        let args = ["interview", name, "--show"];
        oracle::job_case(&h, &args, true, name);
        let seen = common::observe(&h, &args, &Side::Native);
        assert_eq!(seen.code, Some(0));
        assert!(
            seen.stdout.contains("# Interview loop: Orbit Test"),
            "{seen:?}"
        );
    }
    let run = |side| {
        let first = json_out(common::observe(
            &h,
            &[
                "prep",
                "check",
                "Orbit Test",
                "--yes",
                "logistics",
                "--json",
            ],
            &side,
        ));
        let again = json_out(common::observe_current(
            &h,
            &["prep", "check", "OT", "--json"],
            &side,
        ));
        json!([first, again, json_file(&h.data, "prep/orbit-test.json")])
    };
    let expected = oracle::answer(
        "alias-prep",
        oracle::start(&h, &["prep", "check", "OT"]),
        || run(Side::Python),
    );
    let actual = run(Side::Native);
    assert_eq!(actual, expected);
    let gaps = actual[0]["gaps"].as_array().unwrap();
    let ids = gaps
        .iter()
        .map(|gap| gap["id"].as_str().unwrap())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(ids.len(), gaps.len());
    let automatic = gaps
        .iter()
        .filter(|gap| gap["auto"] == true)
        .map(|gap| gap["id"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        automatic,
        [
            "coding-onsite:readiness",
            "behavioral:readiness",
            "behavioral:stories"
        ]
    );
    assert_eq!(
        actual[1]["trend"],
        json!([actual[0]["score"], actual[0]["score"]])
    );
    assert_eq!(actual[2]["runs"][1]["answers"]["logistics"], true);
}

fn unconfirmed_answers(prep: &Value) -> String {
    prep["gaps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["auto"] == false)
        .map(|item| item["id"].as_str().unwrap())
        .collect::<Vec<_>>()
        .join(",")
}

#[test]
fn six_complete_stories_close_the_gate_and_raise_the_saved_score() {
    common::strict_here(NOW);
    let h = home("six-stories", &[]);
    let both = |side| {
        let first = json_out(common::observe(
            &h,
            &["prep", "check", "Amazon", "--json"],
            &side,
        ));
        let history = h.data.join("prep/amazon.json");
        let first_run = fs::read(&history).unwrap();
        for n in 1..=6 {
            let got = common::observe_current(
                &h,
                &[
                    "prep",
                    "story",
                    &format!("Story {n}"),
                    "--competencies",
                    "leadership,conflict,impact,ownership",
                    "--situation",
                    "situation",
                    "--action",
                    "action",
                    "--result",
                    "result",
                ],
                &side,
            );
            assert_eq!(got.code, Some(0), "{got:?}");
            if n == 5 {
                let five = json_out(common::observe_current(
                    &h,
                    &["prep", "check", "Amazon", "--json"],
                    &side,
                ));
                let gate = five["gaps"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|gap| gap["id"] == "behavioral:stories")
                    .expect("five stories leave the gate open");
                assert!(gate["text"]
                    .as_str()
                    .unwrap()
                    .contains("now 5 stories, 4 competencies"));
                fs::write(&history, &first_run).unwrap();
            }
        }
        let second = json_out(common::observe_current(
            &h,
            &[
                "prep",
                "check",
                "Amazon",
                "--yes",
                &unconfirmed_answers(&first),
                "--json",
            ],
            &side,
        ));
        json!([first, second, json_file(&h.data, "prep/amazon.json")])
    };
    let expected = oracle::answer(
        "six-stories",
        oracle::start(&h, &["prep", "check", "Amazon"]),
        || both(Side::Python),
    );
    let actual = both(Side::Native);
    assert_eq!(actual, expected);
    let gaps = |index: usize| actual[index]["gaps"].as_array().unwrap();
    for id in ["behavioral:stories", "coding-onsite:readiness"] {
        assert!(gaps(0).iter().any(|gap| gap["id"] == id), "{id}");
    }
    let weight = |gap: &Value| gap["weight"].as_i64().unwrap();
    assert_eq!(
        weight(&gaps(0)[0]),
        gaps(0).iter().map(weight).max().unwrap()
    );
    assert!(!gaps(1).iter().any(|gap| gap["id"] == "behavioral:stories"));
    assert!(actual[1]["score"].as_f64().unwrap() > actual[0]["score"].as_f64().unwrap());
    assert_eq!(
        actual[1]["trend"],
        json!([actual[0]["score"], actual[1]["score"]])
    );
}

#[test]
fn blank_terminal_replies_keep_the_last_answers() {
    common::strict_here(NOW);
    let h = home("blank-prep", &[]);
    let snap = h._dir.path().join("snap/data/prep/stripe.json");
    let seed = |side| {
        let empty = json_out(common::observe(
            &h,
            &["prep", "check", "Stripe", "--json"],
            &side,
        ));
        let answers = unconfirmed_answers(&empty);
        json_out(common::observe(
            &h,
            &["prep", "check", "Stripe", "--yes", &answers, "--json"],
            &side,
        ));
        let file = h.data.join("prep/stripe.json");
        fs::create_dir_all(snap.parent().unwrap()).unwrap();
        fs::copy(file, &snap).unwrap();
        answers
    };
    let args = ["prep", "check", "Stripe"];
    let snapshots = |got: Observed| {
        assert_eq!(got.code, Some(0), "{got:?}");
        assert!(got.stdout.contains("Enter=y"), "{got:?}");
        json_file(&h.data, "prep/stripe.json")
    };
    let expected = oracle::answer("blank-prep", oracle::start(&h, &args), || {
        seed(Side::Python);
        let result = snapshots(common::observe_typed(&h, &args, &Side::Python, Some("")));
        fs::remove_file(&snap).unwrap();
        result
    });
    let answers = seed(Side::Native);
    let actual = snapshots(common::native_terminal_typed(&h, &args, &"\n".repeat(32)));
    assert_eq!(actual, expected);
    assert_eq!(actual["runs"][0]["answers"], actual["runs"][1]["answers"]);
    assert_eq!(actual["runs"][0]["score"], actual["runs"][1]["score"]);
    for item in answers.split(',') {
        assert_eq!(actual["runs"][1]["answers"][item], true, "{item}");
    }
}

#[test]
fn measured_pm_notes_stay_out_of_the_copy_and_send_paths() {
    common::strict_here(NOW);
    let mut h = home("pm-delivery", &[
        ("work/tasks.yaml", concat!(
            "tasks:\n- id: t001\n  title: Fix the failed exports\n  status: open\n  impact: 4\n  urgency: 4\n  estimate_h: 1\n",
            "  expected_impact: {hypothesis: fewer failed exports, who: SYNTHETICWHY, metric: failed exports per day}\n",
            "  measured_impact: {result: failed exports 40 to 3 per day, at: '2026-10-21T09:00:00+00:00', evidence: ['https://example.com/pr/1']}\n"
        )),
        ("work/connectors.yaml", "connectors:\n- {kind: slack, token: 'env:CB_SYNTH_SLACK'}\n"),
    ]);
    let replies = h._dir.path().join("http");
    let reply = replies.join("slack.com/api_chat.postMessage.json");
    fs::create_dir_all(reply.parent().unwrap()).unwrap();
    fs::write(
        reply,
        r#"{"ok":true,"channel":"C123ABC456","ts":"1792576800.000001"}"#,
    )
    .unwrap();
    common::with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        replies.to_str().unwrap(),
    );
    common::with_env(&mut h, "CB_SYNTH_SLACK", "synthetic");
    let run = |side| {
        let shown = preview(match side {
            Side::Python => common::observe_tty(&h, &["day", "send"], &side),
            _ => common::native_terminal(&h, &["day", "send"]),
        });
        let email = common::observe(&h, &["day", "send", "--via", "email"], &side);
        let slack = common::observe(&h, &["day", "send", "--yes"], &side);
        assert_eq!(email.code, Some(0), "{email:?}");
        assert_eq!(slack.code, Some(0), "{slack:?}");
        let sent = fs::read_to_string(h.data.join(format!("day/pm-sent-{DAY}.md"))).unwrap();
        assert!(!sent.trim().is_empty());
        json!({"shown":shown,"email":email.stdout, "slack":sent})
    };
    let expected = oracle::answer(
        "pm-delivery",
        oracle::start(&h, &["day", "send", "--yes"]),
        || run(Side::Python),
    );
    let actual = run(Side::Native);
    assert_eq!(actual, expected);
    let notes = actual["shown"]["notes"].as_array().unwrap();
    assert_eq!(notes.len(), 1);
    let note = notes[0].as_str().unwrap();
    let label = note.split_once(':').unwrap().0;
    assert!(actual["shown"]["lines"][0]
        .as_str()
        .unwrap()
        .starts_with(&format!("{label}:")));
    assert!(note.contains(NOTE) && note.contains("fewer failed exports"));
    assert!(
        note.contains("checked: failed exports 40 to 3 per day (1 evidence link)"),
        "{note}"
    );
    assert!(
        note.ends_with('.') && note.matches('.').count() == 1,
        "{note}"
    );
    let web = json_out(common::observe(&h, &["__web-daylog"], &Side::Native));
    let pm = &web["pm"];
    assert!(pm["why"][0]["note"].as_str().unwrap().contains(NOTE));
    for field in ["draft", "body", "subject"] {
        let copied = pm[field].as_str().unwrap();
        assert!(
            !copied.contains(NOTE) && !copied.contains("fewer failed exports"),
            "{field}: {copied}"
        );
    }
    for surface in [
        &actual["shown"]["lines"],
        &actual["email"],
        &actual["slack"],
    ] {
        let text = surface.to_string();
        assert!(
            !text.contains(NOTE)
                && !text.contains("fewer failed exports")
                && !text.contains("fewer%20failed%20exports"),
            "{surface}"
        );
    }
}

fn preview(got: Observed) -> Value {
    assert_eq!(got.code, Some(2), "{got:?}");
    let (sent, why) = got
        .stdout
        .split_once("Why it matters (for you only, never sent):")
        .expect(&got.stdout);
    let shown = sent
        .lines()
        .filter(|line| {
            line.starts_with("shop:") || line.starts_with("Exports:") || line.starts_with("Other:")
        })
        .collect::<Vec<_>>();
    let notes = why
        .lines()
        .map(str::trim)
        .take_while(|line| !line.starts_with("content checks:") && !line.starts_with("not sent:"))
        .filter(|line| {
            line.starts_with("shop:") || line.starts_with("Exports:") || line.starts_with("Other:")
        })
        .collect::<Vec<_>>();
    json!({"lines":shown,"notes":notes})
}

#[test]
fn short_pm_lines_keep_every_result_and_notes_follow_renames_and_cuts() {
    common::strict_here(NOW);
    let titles = [
        "Build the error card",
        "Fix the retry loop",
        "Add the export button",
        "Speed up the search page",
    ];
    let events = titles.iter().enumerate().map(|(index, title)| {
        let n = index + 1;
        format!("{}\n", json!({"id":format!("pr:acme/shop#{n}"),"kind":"pr","at":"2026-10-21T09:00:00Z","origin":"user","source":"evidence","repo":"acme/shop","title":format!("{title} (#{n})"),"url":format!("https://example.com/acme/shop/pull/{n}")}))
    }).collect::<String>();
    for (id, label) in [
        ("pm-short", None),
        ("pm-rename", Some("Exports")),
        ("pm-cut", Some("shop")),
    ] {
        let raw = "shop: build the error card.\nOther: next: fix the failed exports.";
        let history = label.map_or_else(String::new, |label| {
            let edited = if label == "Exports" {
                raw.replace("Other:", "Exports:")
            } else {
                raw.lines().next().unwrap().to_owned()
            };
            ["2026-10-19", "2026-10-20"]
                .map(|date| {
                    format!(
                        "{}\n",
                        json!({"day":date,"draft":raw,"shown":raw,"body":edited})
                    )
                })
                .concat()
        });
        let tasks = "tasks:\n- id: t001\n  title: Fix the failed exports\n  status: open\n  impact: 4\n  urgency: 4\n  estimate_h: 1\n  expected_impact: {hypothesis: fewer failed exports, who: SYNTHETICWHY, metric: failed exports per day}\n";
        let h = home(
            id,
            &[
                ("day/2026-10-21.jsonl", events.clone().leak()),
                ("work/tasks.yaml", tasks),
                ("day/pm-edits.jsonl", history.leak()),
            ],
        );
        let args = ["day", "send"];
        let expected = oracle::answer(id, oracle::start(&h, &args), || {
            preview(common::observe_tty(&h, &args, &Side::Python))
        });
        let actual = preview(common::native_terminal(&h, &args));
        assert_eq!(actual, expected, "{id}");
        let line = actual["lines"][0].as_str().unwrap().to_ascii_lowercase();
        for title in titles {
            assert!(line.contains(&title.to_ascii_lowercase()), "{line}");
        }
        assert!(line.contains("(4 prs)"), "{line}");
        let notes = actual["notes"].as_array().unwrap();
        match label {
            Some("Exports") => {
                assert!(actual["lines"]
                    .to_string()
                    .contains("Exports: next: fix the failed exports."));
                assert_eq!(notes.len(), 2);
                assert!(notes[1]
                    .as_str()
                    .unwrap()
                    .starts_with("Exports: Not sure: helps SYNTHETICWHY"));
            }
            Some("shop") => {
                assert_eq!(notes.len(), 1);
                assert!(notes[0].as_str().unwrap().starts_with("shop:"));
            }
            _ => assert_eq!(notes.len(), 2),
        }
        assert!(!actual["lines"].to_string().contains(NOTE));
    }
}
