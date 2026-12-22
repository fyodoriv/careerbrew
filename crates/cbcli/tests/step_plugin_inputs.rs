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

fn signed_home(files: &'static [(&'static str, &'static str)]) -> Home {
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
    let h = fixture(files);
    let snap = h._dir.path().join("snap");
    let root = snap.join("data");
    common::copy_tree(&signed.data.join("plugins"), &root.join("plugins"));
    fs::write(root.join("plugins.lock.json"), lock.to_string()).unwrap();
    key_for_data(&root, &snap.join("home/backup.key"), true).unwrap();
    h
}

#[test]
fn signed_plugin_commands_match_python() {
    common::strict(NOW);
    let mut h = signed_home(&[
        (".plaintext", ""),
        ("repo/skills/careerbrew-work-day/LESSONS.md", "# Lessons\n"),
        ("work/note.txt", "synthetic note\n"),
        ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
    ]);
    let snap = h._dir.path().join("snap");
    let root = snap.join("data");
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
    for args in [
        &["work", "feed", "open", "ev-1"][..],
        &["work", "live", "start"],
        &["day", "active"],
        &["work", "promise", "scan"],
    ] {
        refuses(&h, args);
    }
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
            &["work", "team", "add", "Demo"],
            &["work", "live", "start"],
            &["day", "active"],
            &["day", "wrap", "--hold"],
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

#[test]
fn signed_feed_and_day_commands_match_python() {
    common::strict(NOW);
    let h = signed_home(&[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")]);
    let input = h.home.join("invalid.jsonl");
    fs::write(h._dir.path().join("snap/home/invalid.jsonl"), "!invalid\n").unwrap();
    refuses(
        &h,
        &[
            "day", "suggest", "--plugin", "demo", "--what", "w", "--why", "y", "--accept", "a",
        ],
    );
    for args in [
        &["work", "feed", "show"][..],
        &["work", "feed", "links"],
        &["work", "feed", "open", "ev-1"],
        &["work", "feed", "pending"],
        &["work", "feed", "rules"],
        &["work", "feed", "cycle"],
        &["work", "feed", "mark", "ev-1", "done"],
        &["work", "feed", "retriage"],
        &["work", "feed", "transcript", "/nonexistent/session.jsonl"],
        &["work", "feed", "add", input.to_str().unwrap()],
        &["work", "team", "add", "Demo", "--chat", "U0TEST"],
        &["work", "team", "list"],
        &["work", "team", "remove", "Nobody"],
        &["work", "task", "First synthetic task", "--why", "seeded"],
        &["work", "live", "start"],
        &["work", "live", "cycle"],
        &["work", "live", "status"],
        &["notify", "check"],
        &["notify", "act", "n-9999", "read"],
        &["day", "active"],
        &["day", "check"],
        &["day", "update", "/careerbrew", "--status", "running"],
        &["day", "question", "add", "/synth-missing", "q"],
        &["day", "wrap"],
        &["day", "loop", "status"],
        &[
            "day", "suggest", "--plugin", "missing", "--what", "w", "--why", "y", "--accept", "a",
        ],
        &["day", "suggestions"],
        &["day", "accept", "missing"],
        &["day", "dismiss", "missing"],
        &["day", "answer", "missing", "demo"],
        &["day", "reopen", "missing"],
        &["day", "accept-all", "grp-0000000000"],
        &["day", "dismiss-all", "grp-0000000000"],
        &["work", "promise", "add", "send it", "--due", "tomorrow"],
        &["work", "promise", "scan"],
    ] {
        let label = args[..args.len().min(3)].join(" ");
        oracle::assert_same(&h, args, true, &label);
    }
}

#[test]
fn plugin_terms_cover_data_and_proof_text() {
    common::strict(NOW);
    let h = policy("sensitive_terms: terms.txt");
    let root = h._dir.path().join("snap/data");
    fs::write(root.join("plugins/demo/terms.txt"), "fixturetoken\n").unwrap();
    fs::write(root.join("note.txt"), "keep fixturetoken here\n").unwrap();
    fs::create_dir_all(root.join("work/proofs")).unwrap();
    fs::write(root.join("work/proofs/records.jsonl"), r#"{"id":"fixturetoken","claim":"private note","project":"Example","status":"merged","role":"led","start":"2026-10-22","end":"2026-11-02","verdict":"pass","round":1,"sources":[]}"#).unwrap();
    for args in [
        &["data", "show", "note.txt"][..],
        &["work", "proofs", "list"],
    ] {
        let (out, _) = oracle::compare_live(&h, args, true, "redact displayed term");
        assert_eq!(out.code, Some(0));
        assert!(
            out.stdout.contains("[REDACTED]") && !out.stdout.contains("fixturetoken"),
            "{args:?}"
        );
    }
}

#[test]
fn plugin_term_blocks_peer_export() {
    common::strict(NOW);
    let mut h = policy("sensitive_terms: terms.txt");
    let root = h._dir.path().join("snap/data");
    fs::write(root.join("plugins/demo/terms.txt"), "fixturetoken\n").unwrap();
    let lessons = root.join("repo/skills/careerbrew-work-day");
    fs::create_dir_all(&lessons).unwrap();
    fs::write(lessons.join("LESSONS.md"), "# Lessons\n").unwrap();
    fs::create_dir_all(root.join("peer")).unwrap();
    fs::write(root.join("peer/experiments.jsonl"),r#"{"side":"work","closed":"today","change":"check fixturetoken","metric":"step_minutes","baseline":4,"value":3,"lesson":"","verdict":"KEEP"}"#).unwrap();
    let repo = h.data.join("repo");
    common::with_env(&mut h, "CAREERBREW_PEER_ROOT", repo.to_str().unwrap());
    let args = &["peer", "export"];
    refuses(&h, args);
    let (blocked, served) =
        oracle::compare_live(&h, args, false, "plugin term blocks peer transfer");
    assert!(!served);
    assert!(blocked.stdout.is_empty());

    // Change only the policy term. The same lesson must now be exportable.
    fs::write(root.join("plugins/demo/terms.txt"), "unrelatedterm\n").unwrap();
    let (allowed, _) = oracle::compare_live(&h, args, true, "unrelated plugin term");
    assert_eq!(allowed.code, Some(0));
    assert!(allowed.stdout.contains("check fixturetoken"));
}

#[test]
fn plugin_files_and_team_defaults_defer_before_writes() {
    common::strict(NOW);
    let h = policy("live:\n  sources: inputs.yaml\n  team: members.yaml");
    let plugin = h._dir.path().join("snap/data/plugins/demo");
    fs::write(plugin.join("inputs.yaml"), "sources: []\n").unwrap();
    fs::write(plugin.join("members.yaml"), "team: []\n").unwrap();
    refuses(&h, &["work", "live", "start"]);
    refuses(&h, &["work", "live", "status"]);
    refuses(&h, &["work", "feed", "cycle"]);
    refuses(&h, &["work", "team", "add", "Demo", "--chat", "U0TEST"]);
    oracle::assert_same(
        &h,
        &["work", "feed", "rules"],
        true,
        "rules do not load the plugin roster",
    );

    let h = policy("team_settings: teams.yaml\nsettings_defaults:\n  work_end: '15:00'\n  notify_min_priority: 2");
    fs::write(
        h._dir.path().join("snap/data/plugins/demo/teams.yaml"),
        "example: {}\n",
    )
    .unwrap();
    refuses(&h, &["day", "wrap", "--hold"]);
    refuses(&h, &["notify", "check"]);
    oracle::assert_same(
        &h,
        &["day", "active"],
        true,
        "activity reads the day record only",
    );

    let h = policy("work_steps: [/synthetic]");
    refuses(&h, &["day", "update", "/careerbrew", "--status", "running"]);
    oracle::assert_same(
        &h,
        &["day", "active"],
        true,
        "activity does not build a plan",
    );
}

#[test]
fn missing_session_needs_no_utc_timestamp() {
    common::strict(NOW);
    let mut h = signed_home(&[
        (".plaintext", ""),
        ("settings.yaml", "timezone: America/New_York\n"),
    ]);
    common::with_env(&mut h, "CAREERBREW_NOW", "2026-12-03T10:00:00");
    let (out, _) = oracle::compare_live(
        &h,
        &["work", "session", "handoff", "sess-1", "Next is review."],
        true,
        "missing session before the UTC write check",
    );
    assert_eq!(out.code, Some(2));
}
