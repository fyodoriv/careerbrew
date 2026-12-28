//! Feedback rules with no command of
//! their own (#2088). Only one test sets this binary's environment.
use careerbrew_day::{inbox, signals};
use careerbrew_setup::value::{from_canon, to_canon};
use careerbrew_vault::{canon::Canon, transfer::Context};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use std::{env, fs};

fn now() -> DateTime<Utc> {
    "2026-10-21T10:00:00Z".parse().unwrap()
}

#[test]
fn signal_sources_counts_and_order_hold() {
    each_kind_has_a_source_of_its_own();
    expired_and_reopened_items_are_not_decisions();
    no_decisions_keep_the_saved_order();
}

fn each_kind_has_a_source_of_its_own() {
    for (item, source) in [
        (
            json!({"kind": "impact", "data": {"source": "github"}}),
            "github",
        ),
        (
            json!({"kind": "impact", "data": {"source": "pr"}}),
            "github",
        ),
        (json!({"kind": "project", "data": {"kind": "repo"}}), "repo"),
        (
            json!({"kind": "competency", "data": {"task": "t1", "source": "agent"}}),
            "agent",
        ),
        (
            json!({"kind": "memory", "data": {"project": "billing"}}),
            "project:billing",
        ),
        (
            json!({"kind": "plugin", "origin": "plugin:acme", "data": {"project": "billing"}}),
            "plugin:acme",
        ),
    ] {
        let Ok((kind, found)) = signals::key(&to_canon(&item)) else {
            panic!("no key for {item}");
        };
        assert_eq!((json!(kind), found), (item["kind"].clone(), source.into()));
    }
}

fn expired_and_reopened_items_are_not_decisions() {
    let row = |status: &str| {
        to_canon(
            &json!({"id": status, "type": "proposal", "kind": "plugin", "status": status,
            "origin": "plugin:acme", "decided_at": "2026-10-20T10:00:00", "keep": true}),
        )
    };
    let count = |rows: &[Canon]| {
        let Ok(counts) = signals::inbox_counts(rows, None, now()) else {
            panic!("the rows do not count");
        };
        counts.len()
    };
    assert_eq!(count(&[row("expired"), row("open")]), 0);
    assert_eq!(count(&[row("dismissed")]), 1);
}

fn no_decisions_keep_the_saved_order() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("data");
    env::set_var("HOME", &home);
    env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    env::set_var("CAREERBREW_KEY_FILE", home.join("keys/backup.key"));
    env::set_var("CAREERBREW_EVENTS", "off");
    let item = |plugin: &str| {
        json!({"id": plugin, "type": "proposal", "kind": "plugin", "status": "open",
               "origin": format!("plugin:{plugin}"), "text": "idea", "why": "w",
               "data": {"plugin": plugin, "ref": plugin, "what": "idea", "accept": "ok"}})
    };
    fs::create_dir_all(root.join("day")).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    let saved = json!({"items": [item("b"), item("a")]}).to_string();
    fs::write(root.join("day/inbox.json"), saved).unwrap();
    let context = Context::from_env().unwrap();
    let Ok(rows) = inbox::open_items(&context.store(), &root, now()) else {
        panic!("the inbox does not read");
    };
    let order: Vec<Value> = rows
        .iter()
        .map(|row| from_canon(row)["id"].clone())
        .collect();
    assert_eq!(order, [json!("b"), json!("a")]);
}

/// Saved resets that Rust cannot read as Python does hand `day inbox` over
/// before it writes a file or asks Jira.
#[test]
fn resets_that_rust_cannot_count_hand_the_inbox_over_first() {
    let decided = json!({"items": [{"id": "a", "type": "proposal", "kind": "plugin",
        "origin": "plugin:demo", "data": {}, "status": "dismissed",
        "decided_at": "2026-10-20T10:00:00"}]});
    let reset = |value: &str| format!("{{\"resets\": {{\"plugin|plugin:demo\": {value}}}}}");
    // With no decided item Python never reads these shapes.
    for shape in ["null", "[]", "0", "\"\""] {
        let text = format!("{{\"resets\": {shape}}}");
        assert_eq!(list_inbox(&text, None), (64, false), "{text}");
    }
    // Python reads `true` and `3` as the earliest time.
    for value in ["true", "3"] {
        assert_eq!(
            list_inbox(&reset(value), Some(&decided)),
            (64, false),
            "{value}"
        );
    }
    // The control: a reset Rust reads lists the inbox and asks Jira.
    let read = reset("\"2026-10-19T10:00:00+00:00\"");
    assert_eq!(list_inbox(&read, Some(&decided)), (0, true));
}

/// `day inbox` with these saved resets and a Jira source on a local port:
/// the exit code, and whether a request reached the port.
fn list_inbox(resets: &str, inbox: Option<&Value>) -> (i32, bool) {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("data");
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let port = server.local_addr().unwrap().port();
    let done = Arc::new(AtomicBool::new(false));
    let asked = {
        let done = done.clone();
        std::thread::spawn(move || loop {
            match server.accept() {
                Ok(_) => return true,
                Err(_) if done.load(Ordering::SeqCst) => return false,
                Err(_) => std::thread::sleep(Duration::from_millis(5)),
            }
        })
    };
    let source = format!(
        "sources:\n- kind: jira\n  base_url: https://127.0.0.1:{port}\n  \
         email: a@example.com\n  token: env:CB_TOKEN\n"
    );
    let saved = inbox.map(Value::to_string);
    let mut files = vec![
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        ("day/signal-resets.json", resets),
        ("work/sources.yaml", source.as_str()),
    ];
    files.extend(saved.as_deref().map(|text| ("day/inbox.json", text)));
    for (name, text) in files {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(["day", "inbox"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&root),
        )
        .env("CAREERBREW_NATIVE_REPO", repo)
        .env("CAREERBREW_NATIVE_PYTHON", "/usr/bin/false")
        .env("CAREERBREW_NOW", "2026-10-21T10:00:00")
        .env("CB_TOKEN", "synthetic")
        .env("TZ", "UTC")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    done.store(true, Ordering::SeqCst);
    let code = out.status.code().unwrap();
    if code == 64 {
        assert!(!root.join("day/inbox.lock").exists(), "{out:?}");
    }
    (code, asked.join().unwrap())
}
