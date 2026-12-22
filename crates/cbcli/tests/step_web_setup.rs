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

const FILES: &[(&str, &str)] = &[
    ("work/connectors.yaml", CONNECTORS),
    ("work/sources.yaml", SOURCES),
    ("work/outlook-auth.json", "{\"reconnect\": true}"),
    ("sensitive-terms.txt", "acme\n"),
];

const PLUGIN: &[&str] = &["plugin", "add", "tests/fixtures/plugin-acme"];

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
            cli: &[&["init"], PLUGIN, &["data", "encrypt"]],
            files: FILES,
        },
    ]
}

/// The pinned Python view's answer, recorded.
fn python_view(home: &Home, id: &str) -> Value {
    oracle::answer(&format!("{id}/setup"), || {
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
    serde_json::from_str(&value.to_string().replace(TERM, "[REDACTED]")).unwrap()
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
        assert_eq!(native(), Ok(without_term(&python)), "{id}");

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
