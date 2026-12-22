//! Recorded parity with the signed synthetic plugin used by the census.
mod common;
#[path = "python_need/home.rs"]
mod home;
#[path = "common/oracle.rs"]
mod oracle;

const PROJECTS: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  alpha:\n    title: Synthetic project\n    sources: []\n    tasks: []\n",
);

#[test]
fn signed_plugin_planner_parity() {
    use careerbrew_vault::{store::Store, synthetic::key_for_data};
    use std::path::Path;

    std::env::set_var("CAREERBREW_TEST_ZONE", "UTC");
    common::strict("2026-11-30T10:00:00");
    let signed = home::snapshot(true);
    let keys = |create| key_for_data(&signed.data, Path::new(&signed.key), create);
    let store = Store::new(&signed.data, true, &keys);
    let text = store
        .read_text(&signed.data.join("plugins.lock.json"), None, false)
        .unwrap()
        .unwrap();
    let mut lock: serde_json::Value = serde_json::from_str(&text).unwrap();
    let release = &mut lock["plugins"]["demo"];
    // The fixture verified the signed tag before installing it. Replace
    // fields that depend on the temporary checkout and signing key before
    // recording file digests. Keep the signed tree hash.
    for (key, value) in [
        ("source", "file:///synthetic/plugin"),
        ("signer", "/synthetic/signers"),
        ("signer_fingerprint", "synthetic"),
        ("tag_oid", "0000000000000000000000000000000000000000"),
    ] {
        assert!(release[key].is_string(), "{key}");
        release[key] = value.into();
    }
    let lock = lock.to_string();
    let terms = std::fs::read_to_string(signed.data.join("plugins/demo/terms.txt")).unwrap();
    let term = terms.trim();
    let target = common::prepare_step(
        &common::Setup {
            id: "signed-plugin-planner",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ],
        },
        tempfile::tempdir().unwrap(),
        |target, _| {
            let work = target.data.join("work");
            std::fs::create_dir(&work).unwrap();
            std::fs::write(
                work.join("tasks.yaml"),
                format!("tasks:\n- {{id: {term}, title: Synthetic task, estimate_h: 1}}\n"),
            )
            .unwrap();
            common::copy_tree(&signed.data.join("plugins"), &target.data.join("plugins"));
            std::fs::write(target.data.join("plugins.lock.json"), &lock).unwrap();
        },
    );
    let focus = ["work", "focus"];
    oracle::assert_same(&target, &focus, true, "signed plugin work focus");
    let focus = common::observe(&target, &focus, &common::Side::Native);
    assert!(focus.stdout.contains("[REDACTED]"), "{focus:?}");
    assert!(!focus.stdout.contains(term), "{focus:?}");
    common::restore(&target);
    let mut before = Vec::new();
    common::walk(&target.data, &target.data, &mut before);
    before.sort();
    for args in [&["day", "next"], &["day", "plan"]] {
        let direct = common::observe(&target, args, &common::Side::Native);
        assert_eq!(direct.code, Some(64), "{args:?}: {direct:?}");
        assert!(
            direct.stdout.is_empty() && direct.events.is_empty(),
            "{direct:?}"
        );
        assert_eq!(direct.files, before, "{args:?}: wrote before handing off");
        oracle::assert_same(&target, args, false, "signed plugin planner handoff");
    }
}

#[test]
fn plugin_commands_match_python() {
    common::strict("2026-11-30T10:00:00");
    let mut home = oracle::prepare_setup(&common::Setup {
        id: "plugin-command-parity",
        cli: &[],
        files: &[
            (".plaintext", ""),
            PROJECTS,
            (
                "plugins.lock.json",
                r#"{"plugins":{"demo":{"name":"demo","version":"1.0","source":"local-folder","origin":"plugin:demo"}}}"#,
            ),
            (
                "plugins/demo/careerbrew-plugin.yaml",
                "name: demo\nversion: '1.0'\nsensitive_terms: terms.txt\n",
            ),
            (
                "plugins/demo/terms.txt",
                "goals\ntitle\nrotate\nbet\nreview\n",
            ),
        ],
    });
    // Keep the card catalog fixed when recording against the older tree.
    let cards = home.data.join("public-cards").display().to_string();
    common::with_env(&mut home, "CAREERBREW_PUBLIC_CARDS", &cards);
    for args in [
        &["goals", "set", "Synthetic goal"][..],
        &[
            "work",
            "project",
            "set",
            "alpha",
            "--title",
            "Synthetic title",
        ],
        &["web", "rotate-token"],
        &["indie", "bet", "missing"],
        &["cards", "review", "--count", "0"],
    ] {
        oracle::assert_same(&home, args, true, "installed plugin command parity");
    }
}

fn assert_damaged_lock_refusal(args: &[&str]) {
    common::strict("2026-11-30T10:00:00");
    let mut home = common::prepare_step(
        &common::Setup {
            id: "damaged-plugin-lock",
            cli: &[],
            files: &[(".plaintext", ""), PROJECTS],
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    );
    common::with_env(&mut home, "SYNTHETIC_TOKEN", "synthetic-token");
    let lock = home.data.join("plugins.lock.json");
    for text in [
        "{}",
        r#"{"plugins": null}"#,
        r#"{"plugins": []}"#,
        r#"{"plugins": {"x": 5}}"#,
    ] {
        common::restore(&home);
        std::fs::write(&lock, text).unwrap();
        let files = || {
            let mut rows = Vec::new();
            common::walk(&home.data, &home.data, &mut rows);
            rows.sort();
            rows
        };
        let before = files();
        let mut command = std::process::Command::new(common::BIN);
        common::base(&mut command, &home);
        let out = command
            .env("CAREERBREW_NATIVE_HANDOFF", "1")
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(64), "{args:?} {text}: {out:?}");
        assert!(
            out.stdout.is_empty() && out.stderr.is_empty(),
            "{args:?} {text}: {out:?}"
        );
        assert_eq!(files(), before, "{args:?} {text}: changed files");
        assert!(
            !home.data.join("logs/events.jsonl").exists(),
            "{args:?} {text}: emitted events"
        );
    }
}

#[test]
fn damaged_lock_refuses_tutor() {
    assert_damaged_lock_refusal(&["drill", "answer", "unknown-item"]);
}

#[test]
fn damaged_lock_refuses_connect() {
    assert_damaged_lock_refusal(&[
        "connect",
        "slack",
        "--ref",
        "env:SYNTHETIC_TOKEN",
        "--no-verify",
    ]);
}

#[test]
fn damaged_lock_refuses_work() {
    assert_damaged_lock_refusal(&["work", "project", "set", "alpha", "--title", "New title"]);
}

#[test]
fn damaged_lock_refuses_public_report() {
    assert_damaged_lock_refusal(&["report", "public", "--json"]);
}
