//! Recorded prep and PM note cases for the Part D unit map (#2088).
#[path = "common/before_784.rs"]
mod before_784;
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::{Home, Observed, Setup, Side};
use serde_json::{json, Value};
use std::{fs, path::Path};

const NOW: &str = "2026-10-21T10:00:00+00:00";
const NOTE: &str = "SYNTHETICWHY";

fn home(id: &'static str, files: &[(&'static str, &'static str)]) -> Home {
    let settings = "timezone: Etc/UTC\npm_slack: '#synthetic'\n";
    let mut saved = vec![(".plaintext", ""), ("settings.yaml", settings)];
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

// Use the same isolated environment as the CLI without changing the recorded output.
fn check_items(h: &Home, company: &str) {
    let mut child = std::process::Command::new(std::env::current_exe().unwrap());
    common::base(&mut child, h);
    let out = child
        .args(["--exact", "inspect_items", "--nocapture"])
        .env("CHECKLIST_COMPANY", company)
        .output()
        .unwrap();
    assert!(
        out.status.success() && String::from_utf8_lossy(&out.stdout).contains("checked all items"),
        "{out:?}"
    );
}

#[test]
fn inspect_items() {
    let Ok(company) = std::env::var("CHECKLIST_COMPANY") else {
        return;
    };
    let items = careerbrew_cli::steps::rust19::prep_checklist_probe(&company).unwrap();
    let ids: std::collections::HashSet<_> = items.iter().map(|i| &i.0).collect();
    assert!(!items.is_empty());
    assert_eq!(ids.len(), items.len());
    if company == "Amazon" {
        let (_, text, done) = items.iter().find(|i| i.0 == "behavioral:stories").unwrap();
        assert!(
            *done && text.contains("now 6 stories, 4 competencies"),
            "{text}"
        );
    }
    println!("checked all items");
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
        oracle::job_case_undone(
            &h,
            &["interview", name, "--show"],
            true,
            name,
            &[],
            &|got| before_784::sourced(&h, got),
        );
    }
    let run = |side| {
        let args = [
            "prep",
            "check",
            "Orbit Test",
            "--yes",
            "logistics",
            "--json",
        ];
        let repeat = ["prep", "check", "OT", "--json"];
        let first = json_out(common::observe(&h, &args, &side));
        let again = json_out(common::observe_current(&h, &repeat, &side));
        json!([first, again, json_file(&h.data, "prep/orbit-test.json")])
    };
    let expected = oracle::answer(
        "alias-prep",
        oracle::start(&h, &["prep", "check", "OT"]),
        || run(Side::Python),
    );
    assert_eq!(run(Side::Native), expected);
    check_items(&h, "OT");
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
        let check = ["prep", "check", "Amazon", "--json"];
        let first = json_out(common::observe(&h, &check, &side));
        let history = h.data.join("prep/amazon.json");
        let first_run = fs::read(&history).unwrap();
        let competencies = "leadership,conflict,impact,ownership";
        for n in 1..=6 {
            let title = format!("Story {n}");
            let args = ["prep", "story", &title, "--competencies", competencies];
            let fields = [
                "--situation",
                "situation",
                "--action",
                "action",
                "--result",
                "result",
            ];
            let got = common::observe_current(&h, &[args.as_slice(), &fields].concat(), &side);
            assert_eq!(got.code, Some(0), "{got:?}");
            if n == 5 {
                let five = json_out(common::observe_current(&h, &check, &side));
                let gaps = five["gaps"].as_array().unwrap();
                assert!(gaps.iter().any(|gap| gap["id"] == "behavioral:stories"
                    && gap["text"]
                        .to_string()
                        .contains("now 5 stories, 4 competencies")));
                fs::write(&history, &first_run).unwrap();
            }
        }
        let answers = unconfirmed_answers(&first);
        let args = ["prep", "check", "Amazon", "--yes", &answers, "--json"];
        let second = json_out(common::observe_current(&h, &args, &side));
        json!([first, second, json_file(&h.data, "prep/amazon.json")])
    };
    let expected = oracle::answer(
        "six-stories",
        oracle::start(&h, &["prep", "check", "Amazon"]),
        || both(Side::Python),
    );
    // Intentional difference (#784): the shared tip uses neutral wording.
    let mut got = both(Side::Native);
    let gap = got[0]["gaps"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|item| item["id"] == "bar-raiser:prep1")
        .unwrap();
    for key in ["text", "action"] {
        assert_eq!(
            gap[key],
            "You practiced this: Prepare one or two stories for each company value."
        );
        gap[key] =
            "You practiced this: Prepare one or two stories for each Leadership Principle.".into();
    }
    assert_eq!(got, expected);
    check_items(&h, "Amazon");
}

#[test]
fn blank_terminal_replies_keep_the_last_answers() {
    common::strict_here(NOW);
    let h = home("blank-prep", &[]);
    let snap = h._dir.path().join("snap/data/prep/stripe.json");
    let seed = |side| {
        let check = ["prep", "check", "Stripe", "--json"];
        let empty = json_out(common::observe(&h, &check, &side));
        let answers = unconfirmed_answers(&empty);
        let args = ["prep", "check", "Stripe", "--yes", &answers, "--json"];
        json_out(common::observe(&h, &args, &side));
        let file = h.data.join("prep/stripe.json");
        fs::create_dir_all(snap.parent().unwrap()).unwrap();
        fs::copy(file, &snap).unwrap();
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
    seed(Side::Native);
    let actual = snapshots(common::native_terminal_typed(&h, &args, &"\n".repeat(32)));
    assert_eq!(actual, expected);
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
    let response = r#"{"ok":true,"channel":"C123ABC456","ts":"1792576800.000001"}"#;
    fs::write(&reply, response).unwrap();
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
        let sent = fs::read_to_string(h.data.join("day/pm-sent-2026-10-21.md")).unwrap();
        json!({"shown":shown,"email":email.stdout, "slack":sent})
    };
    let expected = oracle::answer(
        "pm-delivery",
        oracle::start(&h, &["day", "send", "--yes"]),
        || run(Side::Python),
    );
    let mut checked: Value = serde_json::from_str(response).unwrap();
    checked["__expected_body"] = json!({
        "channel":"#synthetic", "text":expected["slack"].as_str().unwrap().trim_end()
    });
    fs::write(&reply, checked.to_string()).unwrap();
    let transport = careerbrew_sources::transport::Transport::Recorded(replies.clone());
    let mut leaked = checked["__expected_body"].clone();
    leaked["text"] = json!(format!("{}\n{NOTE}", leaked["text"].as_str().unwrap()));
    assert!(transport
        .post_text(
            "https://slack.com/api/chat.postMessage",
            &[],
            &leaked.to_string(),
            None
        )
        .is_err());
    let actual = run(Side::Native);
    assert_eq!(actual, expected);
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
}

fn preview(got: Observed) -> Value {
    assert_eq!(got.code, Some(2), "{got:?}");
    let (sent, why) = got
        .stdout
        .split_once("Why it matters (for you only, never sent):")
        .expect(&got.stdout);
    let has_label = |line: &&str| {
        ["shop:", "Exports:", "Other:"]
            .iter()
            .any(|label| line.starts_with(label))
    };
    let shown = sent.lines().filter(has_label).collect::<Vec<_>>();
    let notes = why
        .lines()
        .map(str::trim)
        .take_while(|line| !line.starts_with("content checks:") && !line.starts_with("not sent:"))
        .filter(has_label)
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
    }
}
