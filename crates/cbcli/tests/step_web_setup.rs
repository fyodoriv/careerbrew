//! `GET /api/setup` answers as the pinned Python view on an empty, an `init`,
//! a filled and a sealed home (#1280). Synthetic data only.

mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_vault::transfer::Context;
use common::{base, fake_tools, repo, Home, Setup};
use serde_json::Value;

/// A private term of the filled homes: it is also the synthetic plugin's name.
const TERM: &str = "acme";

const CONNECTORS: &str = "connectors:\n- {kind: jira, token: 'env:CB_SYNTH_UNSET', base_url: 'https://jira.example.com'}\n- {kind: github, token: 'keychain:cb-synth-present'}\n- {kind: outlook, auth: device, token: 'keychain:cb-synth-missing'}\n- {kind: slack}\n- {kind: zoom, token: 'op://vault/item/field'}\n- {kind: command, run: 'true'}\n";
const SOURCES: &str =
    "sources:\n- {kind: pagerduty, token: 'env:CB_SYNTH_SET'}\n- {kind: git, path: /nowhere}\n";

/// A private term that only a step text holds.
const STEP_TERM: &str = "atlassian";

const FILES: &[(&str, &str)] = &[
    // The recorded plugin lock must be readable JSON; the sealed home seals
    // it afterwards.
    (".plaintext", ""),
    ("work/connectors.yaml", CONNECTORS),
    ("work/sources.yaml", SOURCES),
    ("work/outlook-auth.json", "{\"reconnect\": true}"),
    ("sensitive-terms.txt", "acme\natlassian\n"),
];

const PLUGIN: &[&str] = &["plugin", "add", "tests/fixtures/plugin-acme"];

/// Seals a prepared home. Sealing after the setup keeps the recorded plugin
/// lock readable, when recording and when replaying.
fn seal(home: &Home) {
    std::fs::remove_file(home.data.join(".plaintext")).unwrap();
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(
            &home.data,
            std::path::Path::new(&home.key),
            create,
        )
    };
    let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
    careerbrew_vault::bulk::encrypt_all(&store).unwrap();
    let lock = std::fs::read(home.data.join("plugins.lock.json")).unwrap();
    assert!(lock.starts_with(b"CBV1"), "the sealed home is not sealed");
}

fn homes() -> [Setup; 4] {
    [
        Setup {
            id: "setup-empty",
            cli: &[],
            files: &[],
        },
        Setup {
            id: "setup-init",
            cli: &[&["init"]],
            files: &[],
        },
        Setup {
            id: "setup-filled",
            cli: &[&["init"], PLUGIN],
            files: FILES,
        },
        Setup {
            id: "setup-sealed",
            cli: &[&["init"], PLUGIN],
            files: FILES,
        },
    ]
}

/// The pinned Python view's answer, recorded.
fn python_view(home: &Home, id: &str) -> Value {
    let start = oracle::start(home, &["GET", "/api/setup"]);
    oracle::answer(&format!("{id}/setup"), start, || {
        let code = "from careerbrew import server; print(server._encode(server.setup()).decode())";
        let mut cmd = std::process::Command::new(repo().join(".venv/bin/python"));
        base(&mut cmd, home);
        let out = cmd
            .env("CB_SYNTH_SET", "synthetic")
            .args(["-c", code])
            .output()
            .unwrap();
        assert!(out.status.success(), "{id}: {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    })
}

fn native() -> Result<Value, (u16, String)> {
    let ctx = Context::from_env().unwrap();
    let answer = careerbrew_web::setup_views::setup(&ctx).expect("/api/setup was forwarded");
    answer.map(|body| serde_json::from_str(&careerbrew_web::json::dumps(&body)).unwrap())
}

/// `value` with the term redacted, as the native answer must be.
fn without_term(value: &Value) -> Value {
    let text = value.to_string();
    let text = text.replace(TERM, "[REDACTED]");
    serde_json::from_str(&text.replace(STEP_TERM, "[REDACTED]")).unwrap()
}

/// The pinned Python answer, or null when the view fails (a 500).
fn python_outcome(home: &Home, key: &str, text: Option<&str>) -> Value {
    let start = oracle::start(home, &["GET", "/api/setup"]);
    oracle::answer(key, serde_json::json!([start, text]), || {
        let code = "from careerbrew import server; print(server._encode(server.setup()).decode())";
        let mut cmd = std::process::Command::new(repo().join(".venv/bin/python"));
        base(&mut cmd, home);
        cmd.env("CB_SYNTH_SET", "synthetic");
        let out = cmd.args(["-c", code]).output().unwrap();
        if !out.status.success() {
            return Value::Null;
        }
        serde_json::from_slice(&out.stdout).unwrap()
    })
}

/// A damaged input gives Python's answer: the native view forwards, or gives
/// the same body.
fn damaged(home: &Home, label: &str, file: &std::path::Path, text: Option<&str>) {
    let before = std::fs::read(file).ok();
    match text {
        Some(text) => std::fs::write(file, text).unwrap(),
        None => std::fs::remove_file(file).unwrap(),
    }
    let python = python_outcome(home, &format!("damaged/{label}"), text);
    let ctx = Context::from_env().unwrap();
    if let Some(answer) = careerbrew_web::setup_views::setup(&ctx) {
        let body = answer.map(|body| {
            serde_json::from_str::<Value>(&careerbrew_web::json::dumps(&body)).unwrap()
        });
        assert_eq!(body, Ok(without_term(&python)), "{label}");
    }
    match before {
        Some(bytes) => std::fs::write(file, bytes).unwrap(),
        None => std::fs::remove_file(file).unwrap(),
    }
}

fn forwarded(label: &str) {
    let ctx = Context::from_env().unwrap();
    assert!(
        careerbrew_web::setup_views::setup(&ctx).is_none(),
        "{label}: served"
    );
}

/// One test: the view reads the data folder from the process environment.
#[test]
fn setup_answers_as_python_on_every_home() {
    std::env::set_var("CAREERBREW_TEST_NOW", "2026-11-20T09:00:00+00:00");
    std::env::set_var("CAREERBREW_TEST_ZONE", "UTC");
    let path = std::env::var("PATH").unwrap();
    for setup in homes() {
        let id = setup.id;
        std::env::set_var("PATH", &path);
        let mut home = oracle::prepare_setup(&setup);
        // Both sides read one stub keychain: only `cb-synth-present` is there.
        fake_tools(
            &mut home,
            &[(
                "security",
                "case \"$*\" in *cb-synth-present*) echo synthetic;; *) exit 44;; esac",
            )],
        );
        if id == "setup-sealed" {
            seal(&home);
        }
        let python = python_view(&home, id);
        std::env::set_var("PATH", &home.path);
        std::env::set_var("HOME", &home.home);
        std::env::set_var("CAREERBREW_HOME", &home.data);
        std::env::set_var("CAREERBREW_KEY_FILE", &home.key);
        std::env::set_var("CAREERBREW_EVENTS", "off");
        std::env::set_var("CB_SYNTH_SET", "synthetic");

        let filled = !setup.files.is_empty();
        assert_eq!(python.to_string().contains(TERM), filled, "{id}: fixture");
        assert_eq!(
            python["connectors"].as_array().unwrap().len(),
            if filled { 6 } else { 0 },
            "{id}: fixture"
        );
        assert_eq!(
            python.to_string().contains(STEP_TERM),
            filled,
            "{id}: fixture"
        );
        assert_eq!(native(), Ok(without_term(&python)), "{id}");

        if id == "setup-sealed" {
            damaged(&home, "locked-key", std::path::Path::new(&home.key), None);
        }
        if id == "setup-filled" {
            for name in ["settings.yaml", "machine.yaml", "plugins.lock.json"] {
                damaged(&home, name, &home.data.join(name), Some("{[\n"));
            }

            let lock = home.data.join("plugins.lock.json");
            let whole = std::fs::read_to_string(&lock).unwrap();
            let mut short: Value = serde_json::from_str(&whole).unwrap();
            short["plugins"]["acme"]
                .as_object_mut()
                .unwrap()
                .remove("version");
            std::fs::write(&lock, short.to_string()).unwrap();
            forwarded("a plugin entry with no version");
            std::fs::write(&lock, whole).unwrap();

            // The first secret is missing and the second cannot be read: the
            // request goes to Python, and no row is written here.
            let connectors = home.data.join("work/connectors.yaml");
            std::fs::write(
                &connectors,
                "connectors:\n- {kind: jira, token: 'env:CB_SYNTH_UNSET'}\n- {kind: github, token: literal}\n",
            )
            .unwrap();
            let log = home.data.join("logs/events.jsonl");
            // The recorded Python probes wrote their own rows.
            let _ = std::fs::remove_file(&log);
            std::env::set_var("CAREERBREW_EVENTS", "on");
            forwarded("an unreadable second connector");
            let events = std::fs::read_to_string(&log).unwrap_or_default();
            assert!(!events.contains("secret.missing"), "{events}");
            // The same first connector alone is served, and writes its row.
            std::fs::write(
                &connectors,
                "connectors:\n- {kind: jira, token: 'env:CB_SYNTH_UNSET'}\n",
            )
            .unwrap();
            assert!(native().is_ok());
            std::env::set_var("CAREERBREW_EVENTS", "off");
            let events = std::fs::read_to_string(&log).unwrap_or_default();
            assert!(events.contains("secret.missing"), "{events}");
            std::fs::write(&connectors, CONNECTORS).unwrap();
        }
        if filled {
            // A term list that cannot be read stops the answer.
            let terms = home.data.join("sensitive-terms.txt");
            std::fs::remove_file(&terms).unwrap();
            std::fs::create_dir(&terms).unwrap();
            let (status, reason) = native().unwrap_err();
            assert_eq!(status, 500, "{id}");
            assert!(reason.starts_with("server error: "), "{id}: {reason}");
            assert!(!reason.contains(TERM), "{id}: {reason}");
        }
    }
}
