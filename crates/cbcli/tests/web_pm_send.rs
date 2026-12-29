//! `POST /api/pm/send` on the native web front (#1280). The recorded cases
//! replay what `tests/oracles/record_web_pm_send.py` saw Python do, with a
//! fake sender that counts its calls. The hand-over tests call `decide`, which
//! cannot send. No test reaches Slack. Synthetic data only.

use careerbrew_vault::transfer::Context;
use careerbrew_web::json;
use careerbrew_web::pm_send::{decide, deliver, Message, Route};
use serde_json::{json, Map, Value};
use std::path::Path;

const FIXTURE: &str = include_str!("fixtures/web_pm_send.json");
const SETTINGS: &str = "pm_slack: '#synthetic'\n";
const SLACK: &str = "connectors:\n- {kind: slack, token: 'env:CB_SYNTH_SLACK'}\n";

/// Run `call` with the environment the recorder used and `CAREERBREW_HOME` on
/// `root`: the context and the learning step both read it.
fn at<T>(root: &Path, now: &str, call: impl FnOnce(&Context) -> T) -> T {
    with_settings(root, now, &[], call)
}

fn with_settings<T>(
    root: &Path,
    now: &str,
    extra: &[(&str, &str)],
    call: impl FnOnce(&Context) -> T,
) -> T {
    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _held = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut set = vec![
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(root.to_str().unwrap()),
        ),
        ("CAREERBREW_NOW", now),
        ("CAREERBREW_EVENTS", "on"),
        ("CAREERBREW_LLM", "off"),
        ("CAREERBREW_NOTIFY", "off"),
        ("TZ", "UTC"),
    ];
    set.extend_from_slice(extra);
    let old: Vec<_> = set
        .iter()
        .map(|(name, _)| (*name, std::env::var_os(name)))
        .collect();
    for (name, value) in set {
        std::env::set_var(name, value);
    }
    let out = call(&Context::from_env().unwrap());
    for (name, value) in old {
        match value {
            Some(value) => std::env::set_var(name, value),
            None => std::env::remove_var(name),
        }
    }
    out
}

fn home<'a>(files: impl IntoIterator<Item = (&'a str, &'a str)>) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn secret(reference: &str) -> Option<String> {
    (reference == "env:CB_SYNTH_SLACK").then(|| "synthetic".into())
}

fn open_route() -> Route {
    Route {
        proxied: false,
        allowed: Some(None),
    }
}

/// The random outcome revision, as the recorder hides it.
fn still(text: &str) -> String {
    match text.split_once("\"revision\"") {
        Some((head, tail)) => {
            let open = tail.find('"').unwrap() + 1;
            let close = open + tail[open..].find('"').unwrap();
            format!(
                "{head}\"revision\"{}<random>{}",
                &tail[..open],
                &tail[close..]
            )
        }
        None => text.to_owned(),
    }
}

/// Every data file but the event log and the lock files.
fn files(root: &Path, folder: &Path, found: &mut Map<String, Value>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.strip_prefix(root).unwrap().to_str().unwrap();
        if path.is_dir() {
            if name != "logs" {
                files(root, &path, found);
            }
        } else if !name.ends_with(".lock") {
            let text = std::fs::read_to_string(&path).unwrap();
            found.insert(name.to_owned(), still(&text).into());
        }
    }
}

/// The send's own event rows, without their clocks.
fn events(root: &Path) -> Vec<Value> {
    let log = std::fs::read_to_string(root.join("logs/events.jsonl")).unwrap_or_default();
    log.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| {
            let event = row["event"].as_str().unwrap_or("");
            event.starts_with("day.") || event.starts_with("secret.")
        })
        .map(|mut row| {
            let held = row.as_object_mut().unwrap();
            for name in ["ts", "ms", "v"] {
                held.remove(name);
            }
            row
        })
        .collect()
}

/// What the fake sender answers for one recorded reply.
fn answer_of(reply: &Value) -> Result<Vec<u8>, String> {
    if let Some(status) = reply.get("status") {
        return Err(format!("HTTP Error {status}: Internal Server Error"));
    }
    Ok(match reply.get("raw") {
        Some(raw) => raw.as_str().unwrap().into(),
        None => reply["json"].to_string().into_bytes(),
    })
}

#[test]
fn the_recorded_cases_answer_send_write_and_log_as_python_does() {
    let record: Value = serde_json::from_str(FIXTURE).unwrap();
    let now = record["now"].as_str().unwrap();
    let cases = record["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 25);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let dir = home(
            case["home"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(name, text)| (name.as_str(), text.as_str().unwrap())),
        );
        let root = dir.path();
        for post in case["posts"].as_array().unwrap() {
            let mut sent = Vec::new();
            let answer = at(root, now, |ctx| {
                if let Some(path) = post["path"].as_str() {
                    return careerbrew_web::acts::post(ctx, path, &post["body"]).expect(name);
                }
                let body = post["body"].as_object().unwrap();
                let decided = decide(ctx, body, &open_route(), &secret);
                let message: Message = match decided.expect(name) {
                    Ok(message) => message,
                    Err(refusal) => return Err(refusal),
                };
                deliver(ctx, &message, &mut |url, token, bytes| {
                    assert_eq!(url, "https://slack.com/api/chat.postMessage");
                    assert_eq!(token, "synthetic");
                    sent.push(bytes.to_owned());
                    answer_of(&post["reply"])
                })
            });
            let (status, text) = match answer {
                Ok(body) => (200, json::dumps(&body)),
                Err((status, message)) => (status, json::dumps(&json::error(message))),
            };
            // Intentional difference from Python (#3273): keep the transport reason but omit parser text
            // when Slack may have accepted the message. Keep the same send mark.
            if matches!(
                name,
                "not-json" | "open-brace" | "json-list" | "json-number"
            ) {
                assert_eq!(status, 502);
                assert_eq!(
                    text,
                    r#"{"error": "Slack delivery is uncertain. Check the conversation before you send again."}"#
                );
            } else if name == "http-error-then-again" && post["status"] == 400 {
                assert_eq!(status, 502);
                assert_eq!(
                    text,
                    r#"{"error": "Slack could not be reached: HTTP Error 500: Internal Server Error. Slack delivery is uncertain. Check the conversation before you send again."}"#
                );
            } else {
                assert_eq!(json!(status), post["status"], "{name}");
                assert_eq!(json!(text), post["answer"], "{name}");
            }
            assert_eq!(json!(sent), post["sent"], "{name}");
        }
        let mut held = Map::new();
        files(root, root, &mut held);
        assert_eq!(Value::Object(held), case["files"], "{name}");
        assert_eq!(json!(events(root)), case["events"], "{name}");
    }
}

/// `decide` on a connected home with `extra` written over it.
fn decided(extra: &[(&str, &str)], text: &str, route: &Route) -> Option<bool> {
    let mut held = vec![
        (".plaintext", ""),
        ("settings.yaml", SETTINGS),
        ("work/connectors.yaml", SLACK),
    ];
    held.extend_from_slice(extra);
    let dir = home(held);
    let body = json!({"text": text, "to": "#synthetic"});
    at(dir.path(), "2026-11-20T10:00", |ctx| {
        decide(ctx, body.as_object().unwrap(), route, &secret).map(|out| out.is_ok())
    })
}

#[test]
fn a_proxy_or_a_host_policy_is_handed_over() {
    let route = |proxied, allowed: Option<Option<&str>>| Route {
        proxied,
        allowed: allowed.map(|hosts| hosts.map(|host| vec![host.to_owned()])),
    };
    // The control: an allowed host is served.
    let served = route(false, Some(Some("slack.com")));
    assert_eq!(decided(&[], "update", &served), Some(true));
    for (why, route) in [
        ("proxy", route(true, Some(None))),
        ("host policy", route(false, Some(Some("example.com")))),
        ("unreadable policy", route(false, None)),
    ] {
        assert_eq!(decided(&[], "update", &route), None, "{why}");
    }
}

#[test]
fn what_python_must_do_is_handed_over() {
    let unset = "connectors:\n- {kind: slack, token: 'env:CB_SYNTH_OTHER'}\n";
    let number = "connectors:\n- {kind: slack, token: 5}\n";
    let sources = "sources:\n- {kind: slack, token: 'env:CB_SYNTH_OTHER'}\n";
    for (extra, text) in [
        (Some(("plugins.lock.json", "{}")), "update"),
        (Some(("settings.yaml", "pm_slack: 5\n")), "update"),
        (Some(("work/connectors.yaml", unset)), "update"),
        (Some(("work/connectors.yaml", number)), "update"),
        // A broken list is Python's even when the other one names Slack.
        (Some(("work/sources.yaml", "sources: 5\n")), "update"),
        (Some(("work/sources.yaml", "- [\n")), "update"),
        (
            Some(("work/sources.yaml", "sources:\n- synthetic\n")),
            "update",
        ),
        // The source row comes first, and its token does not resolve.
        (Some(("work/sources.yaml", sources)), "update"),
    ] {
        let extra: Vec<_> = extra.into_iter().collect();
        assert_eq!(
            decided(&extra, text, &open_route()),
            None,
            "{extra:?} {text:?}"
        );
    }
}

#[test]
fn python_line_breaks_and_word_edges_are_checked_natively() {
    for text in ["a\u{2028}b", "update\u{1c}", "update\u{200d}1"] {
        assert_eq!(decided(&[], text, &open_route()), Some(true), "{text:?}");
    }
    for text in ["shipped #12", "\u{1f}", "Fixed AB-12\u{301}"] {
        assert_eq!(decided(&[], text, &open_route()), Some(false), "{text:?}");
    }
    let target = [("settings.yaml", "pm_slack: \"\\x1f\"\n")];
    assert_eq!(decided(&target, "update", &open_route()), Some(false));
}

#[test]
fn configured_plugin_and_ranked_project_choose_the_expected_slack_source() {
    let dir = home([
        (".plaintext", ""),
        (
            "settings.yaml",
            "pm_slack: '#synthetic'\nproject_priority: ['Synthetic=PLAN-*']\n",
        ),
        ("work/projects.yaml", "projects: {}\n"),
        (
            "plugins.lock.json",
            r#"{"plugins":{"sample":{"name":"sample","version":"1.0.0","origin":"plugin:sample"}}}"#,
        ),
        (
            "plugins/sample/careerbrew-plugin.yaml",
            "name: sample\nversion: 1.0.0\nprovides: {evidence_sources: sources.yaml}\n",
        ),
        ("plugins/sample/sources.yaml", SLACK),
    ]);
    let text = "Shipped [PLAN-3](https://example.com/browse/PLAN-3) after NOTE-9 review";
    let body = json!({"text": text, "to": "#synthetic"});
    at(dir.path(), "2026-11-20T10:00", |ctx| {
        let message = decide(ctx, body.as_object().unwrap(), &open_route(), &secret)
            .expect("native PM route")
            .expect("valid destination and linked content");
        assert_eq!(message.token, "synthetic");
        let body: Value = serde_json::from_str(&message.body).unwrap();
        assert_eq!(body, json!({"text": text, "channel": "#synthetic"}));
    });
}

#[test]
fn owner_notes_stay_out_of_the_slack_request() {
    use careerbrew_day::pm_report::{self, Settings};
    let task = "tasks:\n- id: t001\n  title: Plan the next sprint\n  status: open\n";
    let impact = concat!(
        "  expected_impact: {hypothesis: fewer failed exports, who: SYNTHETICWHY, metric: failures per day}\n",
        "  measured_impact: {at: '2026-10-21T09:00:00+00:00', result: fewer failures, evidence: ['https://example.com/pr/1']}\n"
    );
    for extra in ["", impact] {
        let tasks = format!("{task}{extra}");
        let dir = home([
            (".plaintext", ""),
            ("settings.yaml", SETTINGS),
            ("work/connectors.yaml", SLACK),
            ("work/tasks.yaml", tasks.as_str()),
        ]);
        at(dir.path(), "2026-10-21T10:00", |ctx| {
            let title = "Build the error card (#1)";
            let day = json!({
                "day":"2026-10-21", "tomorrow":"2026-10-22", "done":{"Shipped":[title]},
                "details":{"done":{"Shipped":[{"kind":"pr","repo":"acme/shop","title":title,
                    "url":"https://github.example.com/acme/shop/pull/1"}]},
                    "planned":[{"task":"t001","title":"Plan the next sprint","priority":""}]},
                "planned":[], "blockers":[]
            });
            let settings = Settings {
                title: "PM update",
                via: "slack",
                to: "#synthetic",
                slack_source: true,
                ladder: ("generic-swe", "senior"),
            };
            let pm = pm_report::report(dir.path(), &day, &settings, &[], &|_| true).unwrap();
            let notes = pm["why"].as_array().unwrap();
            assert_eq!(notes.len(), 2, "{pm}");
            assert!(!pm["draft"].as_str().unwrap().is_empty());
            if extra.is_empty() {
                assert!(
                    notes.iter().all(|row| row["note"]
                        == "Not sure: no impact recorded yet (careerbrew work impact)."),
                    "{pm}"
                );
                return;
            }
            assert!(pm["why"].to_string().contains("SYNTHETICWHY"), "{pm}");
            let body = json!({"text":pm["body"], "to":"#synthetic"});
            let message = decide(ctx, body.as_object().unwrap(), &open_route(), &secret)
                .unwrap()
                .unwrap();
            let mut sent = Vec::new();
            deliver(ctx, &message, &mut |_, _, bytes| {
                sent.push(serde_json::from_str::<Value>(bytes).unwrap());
                Ok(br#"{"ok":true}"#.to_vec())
            })
            .unwrap();
            assert_eq!(sent.len(), 1);
            let text = sent[0]["text"].as_str().unwrap();
            assert_eq!(text, pm["body"]);
            assert!(!text.contains("SYNTHETICWHY") && !text.contains("fewer failed exports"));
        });
    }
}

#[test]
fn a_friday_slack_send_uses_team_work_days_for_tomorrow() {
    for (personal, due) in [
        ("", "2026-11-21"),
        ("work_days: [0, 1, 2, 3, 4]\n", "2026-11-23"),
    ] {
        let settings = format!("pm_slack: '#synthetic'\nselected_team: sample\n{personal}");
        let dir = home([
            (".plaintext", ""),
            ("settings.yaml", settings.as_str()),
            ("work/connectors.yaml", SLACK),
            ("day/slack-preview.json", "{}"),
            (
                "plugins.lock.json",
                r#"{"plugins":{"sample":{"name":"sample","version":"1.0.0","origin":"plugin:sample"}}}"#,
            ),
            (
                "plugins/sample/careerbrew-plugin.yaml",
                "name: sample\nversion: 1.0.0\nteam_settings: teams.yaml\n",
            ),
            (
                "plugins/sample/teams.yaml",
                "sample: {work_days: [0, 1, 2, 3, 4, 5]}\n",
            ),
        ]);
        let body = json!({"text": "Tomorrow:\n- Review the plan", "to": "#synthetic"});
        at(dir.path(), "2026-11-20T10:00", |ctx| {
            let message = decide(ctx, body.as_object().unwrap(), &open_route(), &secret)
                .expect("native PM send")
                .expect("valid destination");
            deliver(ctx, &message, &mut |_, _, _| Ok(br#"{"ok":true}"#.to_vec()))
                .expect("sent through the fake Slack transport");
        });
        // A page send ends the preview a command saved.
        assert!(!dir.path().join("day/slack-preview.json").exists());
        let projects = std::fs::read_to_string(dir.path().join("work/projects.yaml")).unwrap();
        let projects = careerbrew_vault::json_yaml::yaml_read(&projects).unwrap();
        let projects = careerbrew_setup::value::from_canon(&projects);
        let promise = projects["projects"]
            .as_object()
            .unwrap()
            .values()
            .find(|project| project["title"] == "Review the plan")
            .expect("saved promise");
        assert_eq!(promise["promise"]["due"], due);
    }
}

#[test]
fn an_unavailable_delivery_record_refuses_without_a_send_or_write() {
    for file in [
        "day/pm-sending-2026-11-20.json",
        "day/pm-sending-2026-11-19.json",
    ] {
        let dir = home([
            (".plaintext", ""),
            ("settings.yaml", SETTINGS),
            ("work/connectors.yaml", SLACK),
        ]);
        let first = if file.contains("2026-11-19") {
            "2026-11-19T23:59"
        } else {
            "2026-11-20T09:59"
        };
        let mut calls = 0;
        assert_eq!(post_once(dir.path(), first, &mut calls).0, 200);
        let path = dir.path().join(file);
        let saved = std::fs::read(&path).unwrap();
        std::fs::write(&path, r#"{"synthetic": "incomplete"}"#).unwrap();
        let mut before = Map::new();
        files(dir.path(), dir.path(), &mut before);
        let prior_events = events(dir.path());

        let (status, message) = post_once(dir.path(), "2026-11-20T10:00", &mut calls);
        assert_eq!(status, 503);
        assert!(message.contains("PM delivery record"), "{message}");
        let mut after = Map::new();
        files(dir.path(), dir.path(), &mut after);
        assert_eq!(after, before);
        assert_eq!(events(dir.path()), prior_events);

        std::fs::write(&path, saved).unwrap();
        assert_eq!(post_once(dir.path(), "2026-11-20T10:01", &mut calls).0, 409);
        assert_eq!(calls, 1);
    }
}

#[test]
fn a_send_across_midnight_is_recorded_on_the_day_it_arrived() {
    let dir = home([
        (".plaintext", ""),
        ("settings.yaml", SETTINGS),
        ("work/connectors.yaml", SLACK),
    ]);
    let body = json!({"text": "update", "to": "#synthetic"});
    let sent = at(dir.path(), "2026-11-20T23:59", |ctx| {
        let message = decide(ctx, body.as_object().unwrap(), &open_route(), &secret)
            .unwrap()
            .ok()
            .unwrap();
        deliver(ctx, &message, &mut |_, _, _| {
            std::env::set_var("CAREERBREW_NOW", "2026-11-21T00:01");
            Ok(br#"{"ok":true}"#.to_vec())
        })
        .is_ok()
    });
    assert!(sent);
    let day = dir.path().join("day");
    assert!(day.join("pm-sent-2026-11-21.md").exists());
    assert!(!day.join("pm-sent-2026-11-20.md").exists());
}

#[test]
fn network_failure_keeps_the_reason_without_the_token_or_address() {
    let dir = home([
        (".plaintext", ""),
        ("settings.yaml", SETTINGS),
        ("work/connectors.yaml", SLACK),
    ]);
    at(dir.path(), "2026-11-20T10:00", |ctx| {
        let body = json!({"text": "update", "to": "#synthetic"});
        let message = decide(ctx, body.as_object().unwrap(), &open_route(), &secret)
            .unwrap()
            .unwrap();
        let (status, error) = deliver(ctx, &message, &mut |_, token, _| {
            Err(format!(
                "connection timed out. https://example.invalid/?key=canary {token}"
            ))
        })
        .unwrap_err();
        assert_eq!(status, 502);
        assert!(error.starts_with("Slack could not be reached: connection timed out"));
        assert!(error.ends_with("Check the conversation before you send again."));
        for hidden in ["synthetic", "example.invalid", "canary"] {
            assert!(!error.contains(hidden));
        }
    });
}

/// Send `update` once at `now` on `root`; the status, or 200 with the body.
fn post_once(root: &Path, now: &str, calls: &mut usize) -> (u16, String) {
    post_update(root, now, calls, false)
}

fn post_update(root: &Path, now: &str, calls: &mut usize, again: bool) -> (u16, String) {
    let mut body = json!({"text": "update", "to": "#synthetic"});
    if again {
        body["again"] = json!(true);
    }
    at(root, now, |ctx| {
        let answer = match decide(ctx, body.as_object().unwrap(), &open_route(), &secret).unwrap() {
            Ok(message) => deliver(ctx, &message, &mut |_, _, _| {
                *calls += 1;
                Ok(br#"{"ok":true}"#.to_vec())
            }),
            Err(refusal) => Err(refusal),
        };
        match answer {
            Ok(body) => (200, json::dumps(&body)),
            Err(refused) => refused,
        }
    })
}

#[test]
fn a_send_around_midnight_is_not_posted_twice() {
    let dir = home([
        (".plaintext", ""),
        ("settings.yaml", SETTINGS),
        ("work/connectors.yaml", SLACK),
    ]);
    let mut calls = 0;
    assert_eq!(post_once(dir.path(), "2026-11-20T23:59", &mut calls).0, 200);
    assert_eq!(post_once(dir.path(), "2026-11-21T00:01", &mut calls).0, 409);
    assert_eq!(calls, 1);
    assert_eq!(
        post_update(dir.path(), "2026-11-21T00:01", &mut calls, true).0,
        200
    );
    assert_eq!(calls, 2);
}

#[test]
fn the_pm_route_requires_confirmation_before_repeating_a_send() {
    let dir = home([
        (".plaintext", ""),
        ("settings.yaml", SETTINGS),
        ("work/connectors.yaml", SLACK),
    ]);
    let replies = tempfile::tempdir().unwrap();
    let reply = replies.path().join("slack.com/api_chat.postMessage.json");
    std::fs::create_dir_all(reply.parent().unwrap()).unwrap();
    let settings = [
        ("CAREERBREW_HTTP_FIXTURES", replies.path().to_str().unwrap()),
        ("CB_SYNTH_SLACK", "synthetic"),
    ];
    with_settings(dir.path(), "2026-11-20T10:00", &settings, |ctx| {
        let post = |body: &Value| {
            careerbrew_web::acts::post(ctx, "/api/pm/send", body).expect("native send")
        };
        for (bad, fix) in [
            (json!({"text":"update"}), "reload the page"),
            (
                json!({"text":"update","to":"#old-channel"}),
                "destination is now #synthetic",
            ),
        ] {
            assert!(matches!(post(&bad), Err((400, message)) if message.contains(fix)));
        }
        let deliver_once = |body: &Value, ts: &str| {
            std::fs::write(&reply, json!({"ok":true,"ts":ts}).to_string()).unwrap();
            let answer = post(body).unwrap();
            let sent: Value = serde_json::from_str(&json::dumps(&answer)).unwrap();
            assert_eq!(sent["sent"]["ts"], ts);
            std::fs::remove_file(&reply).unwrap();
        };
        let mut body = json!({"text":"update","to":"#synthetic"});
        deliver_once(&body, "1700000000.000100");
        assert!(matches!(post(&body), Err((409, _))));
        body["again"] = json!(true);
        deliver_once(&body, "1700000000.000200");
    });
}

#[test]
fn a_missing_connector_refuses_before_resolving_a_secret() {
    let dir = home([(".plaintext", ""), ("settings.yaml", SETTINGS)]);
    let body = json!({"text": "Synthetic update", "to": "#synthetic"});
    let reply = at(dir.path(), "2026-11-20T10:00", |ctx| {
        decide(ctx, body.as_object().unwrap(), &open_route(), &|_| {
            panic!("missing connector tried to resolve a credential")
        })
        .expect("native answer")
        .err()
        .expect("send refused")
    });
    assert_eq!(reply.0, 400);
    assert!(reply.1.contains("connect slack"), "{reply:?}");
}

#[test]
fn an_event_append_failure_keeps_the_mark_and_success_response() {
    let dir = home([
        (".plaintext", ""),
        ("settings.yaml", SETTINGS),
        ("work/connectors.yaml", SLACK),
    ]);
    std::fs::create_dir_all(dir.path().join("logs/events.jsonl")).unwrap();
    let mut calls = 0;
    let (status, body) = post_once(dir.path(), "2026-11-20T10:00", &mut calls);
    assert_eq!(status, 200, "{body}");
    let answer: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(answer["sent"]["via"], "slack");
    assert!(!body.contains("warning"), "{body}");
    let (status, body) = post_once(dir.path(), "2026-11-20T10:00", &mut calls);
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("already sent"), "{body}");
    assert_eq!(calls, 1);
}

#[test]
fn a_failed_receipt_write_after_the_post_still_reads_as_sent() {
    let dir = home([
        (".plaintext", ""),
        ("settings.yaml", SETTINGS),
        ("work/connectors.yaml", SLACK),
    ]);
    // A folder where the sent text belongs: the save fails.
    std::fs::create_dir_all(dir.path().join("day/pm-sent-2026-11-20.md")).unwrap();
    let mut calls = 0;
    let (status, body) = post_once(dir.path(), "2026-11-20T10:00", &mut calls);
    assert_eq!(status, 200, "{body}");
    assert!(
        body.contains(
            "sent, but the receipt was not saved. Check the conversation before you send again."
        ),
        "{body}"
    );
    assert_eq!(post_once(dir.path(), "2026-11-20T10:00", &mut calls).0, 409);
    assert_eq!(calls, 1);
}

/// The real route: with a proxy the server hands the request over before it
/// writes or sends anything.
#[test]
fn the_route_hands_a_proxied_send_to_python() {
    use careerbrew_web::http::Request;
    use careerbrew_web::server::{Outcome, State};
    let dir = home([
        (".plaintext", ""),
        ("settings.yaml", SETTINGS),
        ("work/connectors.yaml", SLACK),
    ]);
    let root = dir.path();
    let forwarded = at(root, "2026-11-20T10:00", |_| {
        std::env::set_var("HTTPS_PROXY", "http://127.0.0.1:9");
        // With a token, only the proxy guard can hand this request over.
        std::env::set_var("CB_SYNTH_SLACK", "synthetic");
        let state = State::new(
            Context::from_env().unwrap(),
            8765,
            Some("synthetic-token".into()),
            root.join("dist"),
        );
        let request = Request {
            method: "POST".to_owned(),
            target: "/api/pm/send".to_owned(),
            headers: vec![
                ("Host".to_owned(), "127.0.0.1:8765".to_owned()),
                (
                    "X-Careerbrew-Token".to_owned(),
                    "synthetic-token".to_owned(),
                ),
                ("Content-Type".to_owned(), "application/json".to_owned()),
            ],
            http09: false,
        };
        let out = state.handle(&request, br##"{"text":"update","to":"#synthetic"}"##);
        std::env::remove_var("HTTPS_PROXY");
        std::env::remove_var("CB_SYNTH_SLACK");
        matches!(out, Outcome::Forward(_))
    });
    assert!(forwarded);
    assert!(!root.join("day").exists());
}

/// Issue #227 on the save: the ranked projects' patterns say which words are
/// ticket keys, and a refused text is neither saved nor logged.
#[test]
fn a_draft_save_refuses_bare_refs_of_the_ranked_projects() {
    let ranked = "project_priority: ['billing=BILL-*']\n";
    let dir = home([("settings.yaml", ranked), (".plaintext", "")]);
    let saved = dir.path().join("day/pm-2026-10-16.md");
    let save = |text: &str| {
        at(dir.path(), "2026-10-16T16:00:00", |ctx| {
            let body = json!({"day": "2026-10-16", "text": text});
            let answer = careerbrew_web::acts::post(ctx, "/api/pm/draft", &body);
            answer.expect("native save").map(|_| ())
        })
    };
    for (text, named) in [
        (
            "billing: secret-canary closed the ledger (#12).\ntooling: faster sync (https://github.example.com/o/r/pull/9).",
            "billing: secret-canary closed the ledger (#12).",
        ),
        ("billing: BILL-7 is done.", "billing: BILL-7 is done."),
    ] {
        let (status, message) = save(text).unwrap_err();
        assert_eq!(status, 400);
        assert!(message.contains("link") && message.contains(named), "{message}");
        assert!(!message.contains("tooling"), "{message}");
        assert!(!saved.exists(), "{text}");
    }
    let log = std::fs::read_to_string(dir.path().join("logs/events.jsonl")).unwrap();
    assert!(!log.contains("secret-canary"), "{log}");
    assert_eq!(events(dir.path())[0]["unlinked"], 1);
    // OPS names no ticket project, so it is a word.
    let word = "billing: the OPS-3 runbook is ready.";
    save(word).unwrap();
    assert_eq!(std::fs::read_to_string(&saved).unwrap(), word);
}
