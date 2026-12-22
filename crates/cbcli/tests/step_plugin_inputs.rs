//! A signed census plugin and separate synthetic policy restrictions.
mod common;
#[path = "python_need/home.rs"]
mod home;
#[path = "common/oracle.rs"]
mod oracle;
use common::{Home, Side};
use std::{fs, path::Path};

const NOW: &str = "2026-11-20T09:00:00+00:00";

fn fixture(files: &'static [(&'static str, &'static str)]) -> Home {
    common::strict(NOW);
    let mut h = oracle::prepare_setup(&common::Setup {
        id: "plugin-inputs",
        cli: &[],
        files,
    });
    common::native_checkout(&mut h);
    h
}

#[test]
fn signed_plugin_commands_match_python() {
    use careerbrew_vault::{store::Store, synthetic::key_for_data};
    common::strict(NOW);
    let signed = home::snapshot(true);
    let keys = |create| key_for_data(&signed.data, Path::new(&signed.key), create);
    let store = Store::new(&signed.data, true, &keys);
    let text = store
        .read_text(&signed.data.join("plugins.lock.json"), None, false)
        .unwrap()
        .unwrap();
    let mut lock: serde_json::Value = serde_json::from_str(&text).unwrap();
    // Keep the verified release tree. Normalize only per-run signing metadata.
    let release = &mut lock["plugins"]["demo"];
    for (key, value) in [
        ("source", "file:///synthetic/plugin"),
        ("signer", "/synthetic/signers"),
        ("signer_fingerprint", "synthetic"),
        ("tag_oid", "0000000000000000000000000000000000000000"),
    ] {
        assert!(release[key].is_string());
        release[key] = value.into();
    }
    let mut h = fixture(&[
        (".plaintext", ""),
        ("repo/skills/careerbrew-work-day/LESSONS.md", "# Lessons\n"),
        ("work/note.txt", "synthetic note\n"),
        ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
    ]);
    let snap = h._dir.path().join("snap");
    let root = snap.join("data");
    common::copy_tree(&signed.data.join("plugins"), &root.join("plugins"));
    fs::write(root.join("plugins.lock.json"), lock.to_string()).unwrap();
    key_for_data(&root, &snap.join("home/backup.key"), true).unwrap();
    let term = fs::read_to_string(root.join("plugins/demo/terms.txt")).unwrap();
    let term = term.trim();
    // Keep the term out of recorded argv. The plugin scans tracked files.
    let reports = root.join("out/reports");
    fs::create_dir_all(&reports).unwrap();
    let page = serde_json::json!({
        "run":"review", "title":"Review", "status":"ok", "headline":term,
        "at":"2026-11-19T08:00:00", "seq":1, "done":[], "blockers":[], "next":[]
    });
    fs::write(
        reports.join("review-20261119-080000.json"),
        page.to_string(),
    )
    .unwrap();
    let repo = h.data.join("repo");
    common::with_env(&mut h, "CAREERBREW_PEER_ROOT", repo.to_str().unwrap());
    let (got, _) =
        oracle::compare_live(&h, &["report", "latest"], true, "redacted report headline");
    assert!(got.stdout.contains("[REDACTED]") && !got.stdout.contains(term));
    for args in [
        &["report", "list"][..],
        &["report", "public", "--days", "0"],
        &["data", "show", "work/note.txt"],
        &["data", "decrypt"],
        &["data", "encrypt"],
        &["peer", "export"],
        &["jobs", "levels"],
        &["ops", "coverage"],
        &["research", "page", "invalid"],
        &["mail", "scan"],
    ] {
        oracle::assert_same(&h, args, true, &args.join(" "));
    }
    let source = h.home.join("proofs.json");
    fs::write(snap.join("home/proofs.json"),r#"[{"claim":"Built a test suite!", "project":"Sample","date":"2026-11-19","status":"merged","role":"led","verdict":"pass","round":2}]"#).unwrap();
    oracle::assert_same(
        &h,
        &["work", "proofs", "save", "--file", source.to_str().unwrap()],
        true,
        "proof intake",
    );
    let proofs = root.join("work/proofs");
    fs::create_dir_all(&proofs).unwrap();
    fs::write(proofs.join("records.jsonl"), concat!(
        r#"{"id":"p1","claim":"test claim","project":"Sample","status":"merged","role":"led","start":"2026-10-22","end":"2026-11-02","verdict":"pass","round":1,"sources":[]}"#,
        "\n",
    )).unwrap();
    for args in [
        &["work", "proofs", "list"][..],
        &["work", "proofs", "retire", "p1", "--reason", "superseded"],
        &[
            "work", "proofs", "correct", "p1", "--field", "project", "--value", "Example",
            "--reason", "typo",
        ],
    ] {
        oracle::assert_same(&h, args, true, &args.join(" "));
    }

    // An installed checkout with a mismatched pin never starts a download.
    fs::create_dir_all(root.join("checkout/modes")).unwrap();
    fs::write(root.join("checkout/package.json"), "{}").unwrap();
    fs::write(root.join("checkout/modes/_onboarding.md"), "demo").unwrap();
    let checkout = h.data.join("checkout");
    common::with_env(
        &mut h,
        "CAREERBREW_CAREER_OPS_DIR",
        checkout.to_str().unwrap(),
    );
    common::fake_tools(
        &mut h,
        &[
            ("node", "echo v22.13.2"),
            ("git", "echo 1234567890abcdef"),
            ("npm", "exit 17"),
        ],
    );
    for args in [
        &["ops", "mode", "onboarding"][..],
        &["ops", "run", "unknown"],
        &["ops", "install"],
    ] {
        oracle::assert_same(&h, args, true, &args.join(" "));
    }
}

fn policy(text: &str) -> Home {
    let h = fixture(&[
        (".plaintext", ""),
        (
            "plugins.lock.json",
            r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
        ),
        ("work/note.txt", "synthetic business note\n"),
    ]);
    let plugin = h._dir.path().join("snap/data/plugins/demo");
    fs::create_dir_all(&plugin).unwrap();
    fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        format!("name: demo\nversion: '1'\n{text}\n"),
    )
    .unwrap();
    h
}

#[test]
fn business_denied_stays_hidden() {
    let h = policy("policy:\n  agent_may_read_business: false");
    let (out, _) = oracle::compare_live(
        &h,
        &["data", "show", "work/note.txt"],
        true,
        "business denied",
    );
    assert_eq!(out.code, Some(3));
    assert!(!out.stdout.contains("synthetic business note"));
    oracle::assert_same(
        &h,
        &["work", "proofs", "list", "--json"],
        true,
        "public proof fields",
    );
}

#[test]
fn connector_denied_skips_outlook() {
    let h = policy("policy:\n  allowed_connectors: []");
    fs::write(
        h._dir.path().join("snap/data/work/connectors.yaml"),
        "connectors:\n- kind: outlook\n  token: env:MISSING_SYNTHETIC\n",
    )
    .unwrap();
    let (out, _) = oracle::compare_live(&h, &["mail", "scan"], true, "connector denied");
    assert!(out.stdout.contains("0 account(s)"));
}

#[test]
fn backup_target_denied_creates_no_archive() {
    let h = policy("policy:\n  backup_targets: []");
    let (out, _) = oracle::compare_live(&h, &["backup", "create"], true, "backup denied");
    assert_eq!(out.code, Some(2));
    assert!(out.stdout.contains("no backup target allowed"));
    assert!(!h.home.join("Backups").exists());
}

fn refuses(h: &Home, args: &[&str]) {
    common::restore(h);
    let mut before = Vec::new();
    common::walk(&h.data, &h.data, &mut before);
    before.sort();
    let out = common::observe_current(h, args, &Side::Native);
    assert_eq!(out.code, Some(64), "{args:?}");
    assert!(out.stdout.is_empty() && out.events.is_empty());
    assert_eq!(out.files, before);
    assert!(!h.home.join("Backups").exists());
}

#[test]
fn grant_and_unreadable_policy_defer_before_writing() {
    let h = policy("policy:\n  agent_may_read_business: true");
    refuses(&h, &["data", "show", "work/note.txt"]);
    refuses(&h, &["work", "proofs", "list"]);
    for invalid in ["policy: [", "policy:\n  agent_may_read_business: wrong"] {
        let h = policy(invalid);
        for args in [
            &["mail", "scan"][..],
            &["report", "list"],
            &["backup", "create"],
            &["peer", "export"],
            &["ops", "coverage"],
            &["work", "proofs", "list"],
            &["research", "page", "invalid"],
        ] {
            refuses(&h, args);
        }
    }
}

#[test]
fn plugin_evidence_with_outlook_allowed_defers() {
    let h = policy(
        "provides:\n  evidence_sources: sources.yaml\npolicy:\n  allowed_connectors: [outlook]",
    );
    fs::write(
        h._dir.path().join("snap/data/plugins/demo/sources.yaml"),
        "sources: []\n",
    )
    .unwrap();
    refuses(&h, &["mail", "scan"]);
}
