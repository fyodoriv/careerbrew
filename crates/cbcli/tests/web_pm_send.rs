//! `POST /api/pm/send` on the native web front (#1280), with a fake sender
//! that counts its calls: no test reaches Slack. Synthetic data only.

use careerbrew_vault::transfer::Context;
use careerbrew_web::json;
use careerbrew_web::pm_send::{post_with, URL};
use careerbrew_web::views::Answer;
use serde_json::{json, Value};
use std::path::Path;

/// Run `call` with `CAREERBREW_HOME` on `root`, as the server has it: the
/// context and the learning step both read it. The old value goes back.
fn at<T>(root: &Path, call: impl FnOnce(&Context) -> T) -> T {
    static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _held = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let old = std::env::var_os("CAREERBREW_HOME");
    std::env::set_var("CAREERBREW_HOME", root);
    let out = call(&Context::from_env().unwrap());
    match old {
        Some(value) => std::env::set_var("CAREERBREW_HOME", value),
        None => std::env::remove_var("CAREERBREW_HOME"),
    }
    out
}

const SETTINGS: &str = "pm_slack: '#synthetic'\n";
const SLACK: &str = "connectors:\n- {kind: slack, token: 'env:CB_SYNTH_SLACK'}\n";

fn home(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in [(".plaintext", "")].iter().chain(files) {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn connected() -> tempfile::TempDir {
    home(&[("settings.yaml", SETTINGS), ("work/connectors.yaml", SLACK)])
}

/// The answer, and each message the fake sender got.
fn send_to(root: &Path, text: &str, reply: &Result<Value, String>) -> (Option<Answer>, Vec<Value>) {
    let mut calls = Vec::new();
    let body = json!({"text": text});
    let answer = at(root, |ctx| {
        post_with(
            ctx,
            body.as_object().unwrap(),
            &|reference| (reference == "env:CB_SYNTH_SLACK").then(|| "synthetic".into()),
            &mut |url, token, message| {
                assert_eq!((url, token), (URL, "synthetic"));
                calls.push(message.clone());
                reply.clone()
            },
        )
    });
    (answer, calls)
}

fn sent_files(root: &Path) -> usize {
    std::fs::read_dir(root.join("day")).map_or(0, |day| {
        day.filter(|entry| {
            let name = entry.as_ref().unwrap().file_name();
            name.to_string_lossy().starts_with("pm-sent-")
        })
        .count()
    })
}

fn message(answer: Option<Answer>) -> (u16, String) {
    match answer {
        Some(Err(refusal)) => refusal,
        _ => panic!("not a refusal"),
    }
}

#[test]
fn a_send_calls_slack_once_and_keeps_the_text() {
    let dir = connected();
    let reply = Ok(json!({"ok": true, "channel": "C0SYNTH", "ts": "1.2"}));
    let (answer, calls) = send_to(dir.path(), "  the synthetic update\n", &reply);
    let Some(Ok(body)) = answer else {
        panic!("not sent");
    };
    assert_eq!(
        json::dumps(&body),
        r##"{"sent": {"via": "slack", "to": "#synthetic", "ts": "1.2"}}"##
    );
    assert_eq!(
        calls,
        [json!({"channel": "#synthetic", "text": "the synthetic update"})]
    );
    assert!(sent_files(dir.path()) > 0);
}

#[test]
fn a_slack_failure_answers_after_one_call_and_never_forwards() {
    for (reply, words) in [
        (
            Ok(json!({"ok": false, "error": "not_in_channel"})),
            "Slack refused the message: not_in_channel",
        ),
        (
            Err("no route".to_owned()),
            "Slack could not be reached: no route",
        ),
    ] {
        let dir = connected();
        let (answer, calls) = send_to(dir.path(), "the synthetic update", &reply);
        let (code, text) = message(answer);
        assert_eq!(code, 400);
        assert!(text.starts_with(words), "{text}");
        assert_eq!(calls.len(), 1);
        assert_eq!(sent_files(dir.path()), 0);
    }
}

#[test]
fn a_refusal_sends_nothing() {
    let reply = Ok(json!({"ok": true}));
    for (files, text, words) in [
        (
            &[("settings.yaml", SETTINGS), ("work/connectors.yaml", SLACK)][..],
            " \n",
            "the update is empty",
        ),
        (
            &[("work/connectors.yaml", SLACK)][..],
            "update",
            "no Slack destination",
        ),
        (
            &[("settings.yaml", SETTINGS)][..],
            "update",
            "Slack is not connected",
        ),
    ] {
        let dir = home(files);
        let (answer, calls) = send_to(dir.path(), text, &reply);
        let (code, got) = message(answer);
        assert_eq!(code, 400);
        assert!(got.starts_with(words), "{got}");
        assert!(calls.is_empty());
        assert_eq!(sent_files(dir.path()), 0);
    }
}

#[test]
fn what_python_must_do_is_forwarded_with_nothing_sent() {
    let reply = Ok(json!({"ok": true}));
    let ranked = "pm_slack: '#synthetic'\nproject_priority: [synthetic]\n";
    let unset = "connectors:\n- {kind: slack, token: 'env:CB_SYNTH_OTHER'}\n";
    for (extra, text) in [
        (None, "shipped #12"),
        (None, "a\u{2028}b"),
        (Some(("plugins.lock.json", "{}")), "update"),
        (Some(("work/projects.yaml", "projects: {}\n")), "update"),
        (Some(("settings.yaml", ranked)), "update"),
        (Some(("work/connectors.yaml", unset)), "update"),
    ] {
        let dir = connected();
        if let Some((name, held)) = extra {
            std::fs::write(dir.path().join(name), held).unwrap();
        }
        let (answer, calls) = send_to(dir.path(), text, &reply);
        assert!(answer.is_none(), "{extra:?} {text}");
        assert!(calls.is_empty());
        assert_eq!(sent_files(dir.path()), 0);
    }
}
