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
    let h = policy_only(text);
    let work = h._dir.path().join("snap/data/work");
    fs::create_dir_all(&work).unwrap();
    fs::write(work.join("note.txt"), "synthetic business note\n").unwrap();
    h
}

fn policy_only(text: &str) -> Home {
    let h = fixture(&[
        (".plaintext", ""),
        (
            "plugins.lock.json",
            r#"{"plugins":{"demo":{"name":"demo","version":"1","origin":"plugin:demo"}}}"#,
        ),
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
    let mut h = policy("policy:\n  backup_targets: ['~/approved']");
    let configured = h.home.join("Backups");
    common::with_env(&mut h, "RESTIC_REPOSITORY", configured.to_str().unwrap());
    let out = common::observe(&h, &["backup", "create"], &Side::Native);
    assert_eq!(out.code, Some(2));
    assert!(out.stdout.contains("plugin policy"));
    assert!(!configured.exists());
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

fn assert_recorded_python(h: &Home, args: &[&str], native: &common::Observed) {
    let want = oracle::answer(&oracle::next_case(), oracle::start(h, args), || {
        oracle::result(&common::observe(h, args, &Side::Python))
    });
    assert_eq!(oracle::result(native), want, "{args:?}");
}

#[test]
fn grant_and_unreadable_policy_defer_before_writing() {
    let h = policy("policy:\n  agent_may_read_business: true");
    let result = common::observe(&h, &["data", "show", "work/note.txt"], &Side::Native);
    assert_eq!(result.code, Some(0));
    assert_eq!(result.stdout, "synthetic business note\n");
    let args = ["work", "proofs", "list"];
    let proofs = common::observe(&h, &args, &Side::Native);
    assert_eq!(proofs.code, Some(0), "{proofs:?}");
    assert_recorded_python(&h, &args, &proofs);
    oracle::assert_same(
        &h,
        &["work", "feed", "open", "ev-1"],
        true,
        "feed open with a business grant",
    );
    for args in [
        &["work", "live", "start"][..],
        &["day", "active"],
        &["work", "team", "remove", "Nobody"],
        &["work", "task", "Synthetic task", "--source", "user"],
        &["work", "feed", "cycle"],
    ] {
        let served = common::observe(&h, args, &Side::Native);
        assert_ne!(served.code, Some(64), "{args:?}: {served:?}");
        assert_recorded_python(&h, args, &served);
    }
    for invalid in ["policy: [", "policy:\n  agent_may_read_business: wrong"] {
        let h = policy(invalid);
        for args in [
            &["mail", "scan"][..],
            &["report", "list"],
            &["peer", "export"],
            &["ops", "coverage"],
            &["work", "proofs", "list"],
            &["research", "page", "invalid"],
            &["work", "team", "add", "Demo"],
            &["work", "live", "start"],
            &["day", "active"],
            &["day", "wrap", "--hold"],
            &["work", "promise", "scan"],
            &["day", "inbox"],
            &["day", "accept-all", "grp-0000000000"],
            &["day", "dismiss-all", "grp-0000000000"],
        ] {
            refuses(&h, args);
        }
    }
}

#[test]
fn plugin_outlook_with_an_imap_account_defers_before_reading_mail() {
    let h = policy(
        "provides:\n  evidence_sources: sources.yaml\npolicy:\n  allowed_connectors: [outlook]",
    );
    let saved = h._dir.path().join("snap/data");
    fs::write(
        saved.join("plugins/demo/sources.yaml"),
        "sources: [{kind: outlook, token: 'env:MISSING_SYNTHETIC'}]\n",
    )
    .unwrap();
    fs::write(
        saved.join("mail.yaml"),
        "accounts: [{kind: imap, token: 'env:MISSING_IMAP'}]\n",
    )
    .unwrap();
    refuses(&h, &["mail", "scan"]);
}

#[test]
fn signed_feed_and_day_commands_match_python() {
    common::strict(NOW);
    let h = signed_home(&[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")]);
    check_feed_and_day(h);
}

// Keep notify.check's source_kind independent of host notification tools.
fn fake_notifier(h: &mut Home) {
    common::fake_tools(h, &[("alerter", "exit 1")]);
}

fn check_feed_and_day(mut home: Home) {
    fake_notifier(&mut home);
    let h = &home;
    let input = h.home.join("invalid.jsonl");
    fs::write(
        h._dir.path().join("snap/home").join("invalid.jsonl"),
        "!invalid\n",
    )
    .unwrap();
    // The label is part of the recorded case.
    assert!(oracle::assert_same(
        h,
        &["day", "check"],
        true,
        "Python checks installed workflows"
    ));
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
        &["work", "session", "handoff", "sess-1", "Next is review."],
        &["day", "inbox"],
        &["day", "question", "check-text", "is the page up?"],
        &[
            "day",
            "question",
            "stamp",
            "q-nope",
            "--evidence",
            "https://example.com/x",
        ],
        &["day", "render"],
        &["day", "active"],
        &["day", "question", "recheck"],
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
        oracle::assert_same(h, args, true, &label);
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
    let (blocked, _) = oracle::compare_live(&h, args, true, "plugin term blocks peer transfer");
    assert_eq!(blocked.code, Some(2));
    assert!(blocked.stdout.is_empty());

    // Change only the policy term. The same lesson must now be exportable.
    fs::write(root.join("plugins/demo/terms.txt"), "unrelatedterm\n").unwrap();
    let (allowed, _) = oracle::compare_live(&h, args, true, "unrelated plugin term");
    assert_eq!(allowed.code, Some(0));
    assert!(allowed.stdout.contains("check fixturetoken"));
}

#[test]
fn day_inbox_lists_beside_a_plugin_jira_with_no_token() {
    common::strict(NOW);
    let h = plugin_policy_home("provides:\n  evidence_sources: evidence.yaml");
    let plugin = h._dir.path().join("snap/data/plugins/demo");
    fs::write(
        plugin.join("evidence.yaml"),
        "sources: [{kind: jira, base_url: 'https://example.com', token: 'env:SYNTHETIC_JIRA'}]\n",
    )
    .unwrap();
    // The token has no value, so no program asks Jira. The list still comes (#2540).
    let args = ["day", "inbox"];
    let got = common::observe(&h, &args, &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert!(got.stdout.contains("proposal goal-"), "{got:?}");
    assert_recorded_python(&h, &args, &got);
}

#[test]
fn plugin_files_and_team_defaults_defer_before_writes() {
    common::strict(NOW);
    let h = policy("live:\n  sources: inputs.yaml\n  team: members.yaml");
    let plugin = h._dir.path().join("snap/data/plugins/demo");
    fs::write(plugin.join("inputs.yaml"), "sources: []\n").unwrap();
    fs::write(plugin.join("members.yaml"), "team: []\n").unwrap();
    refuses(&h, &["work", "live", "start"]);
    oracle::assert_same(
        &h,
        &["work", "live", "status"],
        true,
        "status reads an empty plugin source list",
    );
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
    let args = ["day", "wrap", "--hold"];
    let got = common::observe(&h, &args, &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert!(got.stdout.contains("wrap-up: held"), "{got:?}");
    let check = common::observe(&h, &["notify", "check"], &Side::Native);
    assert_eq!(check.code, Some(0), "{check:?}");
    assert!(check.stdout.starts_with("notifications are off"));
    let snooze = common::observe(&h, &["notify", "act", "n-1", "snooze"], &Side::Native);
    assert_eq!(snooze.code, Some(2), "{snooze:?}");
    assert!(snooze.stdout.contains("no notification n-1"));
    oracle::assert_same(
        &h,
        &["day", "active"],
        true,
        "activity reads the day record only",
    );

    let h = plugin_policy_home("work_steps: [/synthetic]");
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
        "missing session with a local clock",
    );
    assert_eq!(out.code, Some(2));
}

fn plugin_policy_home(manifest: &str) -> Home {
    let h = policy_only(manifest);
    let snap = h._dir.path().join("snap");
    let root = snap.join("data");
    fs::write(root.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    careerbrew_vault::synthetic::key_for_data(&root, &snap.join("home/backup.key"), true).unwrap();
    h
}

#[test]
fn business_reading_denied_matches_for_every_feed_and_day_command() {
    common::strict(NOW);
    let h = plugin_policy_home("policy:\n  agent_may_read_business: false");
    check_feed_and_day(h);
}

#[test]
fn connector_denial_matches_before_and_after_a_lock_change() {
    common::strict(NOW);
    let mut h =
        plugin_policy_home("policy:\n  allowed_connectors: []\n  agent_may_read_business: false");
    fake_notifier(&mut h);
    let lock = h._dir.path().join("snap/data/plugins.lock.json");
    let work = h._dir.path().join("snap/data/work");
    fs::create_dir_all(&work).unwrap();
    fs::write(
        work.join("connectors.yaml"),
        "connectors:\n- kind: outlook\n  token: env:MISSING_SYNTHETIC\n",
    )
    .unwrap();
    let args = [
        &["work", "live", "start"][..],
        &["work", "feed", "cycle"],
        &["notify", "check"],
        &["work", "live", "status"],
    ];
    for cmd in args {
        oracle::assert_same(&h, cmd, true, "no connectors allowed");
    }
    // installed() reads the current manifest. Only verify() checks the hash.
    let mut changed: serde_json::Value = serde_json::from_slice(&fs::read(&lock).unwrap()).unwrap();
    changed["plugins"]["demo"]["tree_sha256"] = "0".repeat(64).into();
    fs::write(&lock, changed.to_string()).unwrap();
    for cmd in args {
        oracle::assert_same(&h, cmd, true, "wrong hash cannot override the denial");
    }
    let (out, _) = oracle::compare_live(
        &h,
        &["mail", "scan"],
        true,
        "wrong hash still denies connector",
    );
    assert!(out.stdout.contains("0 account(s)"));
    // Starting a roster records the sources, it does not fetch from them.
    fs::write(
        work.join("live-sources.yaml"),
        "sources:\n- name: messages\n  kind: chat\n  adapter: connector\n  connector: outlook\n",
    )
    .unwrap();
    for cmd in [args[0], args[2], args[3]] {
        oracle::assert_same(&h, cmd, true, "denied connector in the live roster");
    }
    // #3072 intentional difference: a source list with no required source
    // now gets the answer of an empty list.
    common::restore(&h);
    let none = common::observe_current(&h, args[1], &Side::Native);
    assert_eq!(none.code, Some(2), "{}", none.stdout);
    assert_eq!(
        none.stdout,
        "error: no required sources (fix: --require slack,jira,mail, or careerbrew config set feed_tool_sources)\n"
    );
    fs::write(&lock, "{").unwrap();
    for cmd in args {
        refuses(&h, cmd);
    }
}

#[test]
fn local_plugin_checkout_stays_with_python_before_plan_writes() {
    common::strict(NOW);
    let h = plugin_policy_home("policy: {}");
    let checks = [
        &["day", "update", "/careerbrew", "--status", "running"][..],
        &["day", "question", "add", "/careerbrew", "Ask?"],
    ];
    for args in checks {
        oracle::assert_same(&h, args, true, "plan without a local checkout");
    }
    let lock = h._dir.path().join("snap/data/plugins.lock.json");
    let mut change: serde_json::Value = serde_json::from_slice(&fs::read(&lock).unwrap()).unwrap();
    change["plugins"]["demo"]["local_path"] = "/synthetic/checkout".into();
    fs::write(lock, change.to_string()).unwrap();
    oracle::assert_same(
        &h,
        checks[1],
        true,
        "question with a missing local checkout",
    );
    // `day update` builds the plan with a missing checkout, as `day check` does.
    let got = common::observe_current(&h, checks[0], &Side::Native);
    assert_eq!(got.code, Some(0));
    // `day check` reads the plugin itself, a missing checkout included.
    let got = common::observe_current(&h, &["day", "check"], &Side::Native);
    assert_eq!(got.code, Some(0));
    oracle::assert_same(&h, &["day", "active"], true, "no checkout lookup");
}

fn team_home(defaults: &str) -> Home {
    let h = plugin_policy_home(&format!(
        "policy: {{agent_may_read_business: false}}\nteam_settings: teams.yaml\nsettings_defaults: {defaults}\nprovides: {{ladders: ladders}}"
    ));
    let root = h._dir.path().join("snap/data");
    let plugin = root.join("plugins/demo");
    fs::write(plugin.join("teams.yaml"), "example: {}\n").unwrap();
    fs::create_dir_all(plugin.join("ladders")).unwrap();
    fs::write(
        plugin.join("ladders/demo-eng.yaml"),
        "id: demo-eng\nlevels: [one]\ncompetencies:\n- {id: c1, name: Review, weight: 1, signals: {}, expect: {one: Review}}\n",
    )
    .unwrap();
    let work = root.join("work");
    fs::create_dir_all(&work).unwrap();
    fs::write(
        work.join("tasks.yaml"),
        "tasks:\n- {id: t1, title: Review}\n",
    )
    .unwrap();
    fs::write(
        work.join("projects.yaml"),
        "projects:\n  alpha: {title: Review, sources: [], tasks: []}\n",
    )
    .unwrap();
    let day = root.join("day");
    fs::create_dir_all(&day).unwrap();
    let inbox = serde_json::json!({"items":[
        {"id":"q1","type":"question","kind":"competency","status":"open","data":{"task":"t1"}},
        {"id":"p1","type":"proposal","kind":"source","status":"open","data":{"project":"alpha","kind":"chat","ref":"C123"}},
        {"id":"q2","type":"question","kind":"project","status":"open","data":{"kind":"chat","ref":"C123"}}
    ]});
    fs::write(day.join("inbox.json"), inbox.to_string()).unwrap();
    fs::write(
        day.join("notifications.json"),
        r#"{"items":[{"id":"n-1","kind":"dm","status":"new","refs":["f-1"]}]}"#,
    )
    .unwrap();
    h
}

#[test]
fn competency_answer_needs_the_team_ladder() {
    common::strict(NOW);
    let h = team_home("{ladder: demo-eng}");
    let args = &["day", "answer", "q1", "c1"];
    oracle::assert_same(&h, args, true, "Python uses the plugin ladder");
    // Adding a source uses the project record. It does not read the ladder.
    for cmd in [
        &["day", "accept", "p1"][..],
        &["notify", "act", "n-1", "snooze"],
    ] {
        let (out, _) = oracle::compare_live(&h, cmd, true, "unrelated ladder");
        assert_eq!(out.code, Some(0), "{cmd:?}: {}", out.stdout);
    }
}

#[test]
fn competency_answer_preserves_unrecognized_task_content() {
    common::strict(NOW);
    let h = team_home("{ladder: demo-eng}");
    let path = h._dir.path().join("snap/data/work/tasks.yaml");
    for text in [
        "tasks:\n- {id: t1, title: Review}\n# keep this note\n",
        "tasks:\n- {id: t1, title: Review}\nother: keep\n",
        "tasks:\n- {id: t1, title: &topic Review}\n",
    ] {
        fs::write(&path, text).unwrap();
        let out = common::observe(&h, &["day", "answer", "q1", "c1"], &Side::Native);
        assert_ne!(out.code, Some(0));
        assert_eq!(
            fs::read_to_string(h.data.join("work/tasks.yaml")).unwrap(),
            text
        );
        assert_eq!(
            fs::read(h.data.join("day/inbox.json")).unwrap(),
            fs::read(h._dir.path().join("snap/data/day/inbox.json")).unwrap()
        );
    }
}

#[test]
fn broken_team_settings_stop_snooze_and_answer_before_writes() {
    common::strict(NOW);
    let h = team_home("invalid");
    let snooze = &["notify", "act", "n-1", "snooze"];
    let answer = &["day", "answer", "q1", "c1"];
    refuses(&h, snooze);
    oracle::require_refusal(&h, snooze, "bad plugin defaults stop a snooze");
    refuses(&h, answer);
    // A source proposal calls projects.add_source without reading defaults.
    let (out, _) = oracle::compare_live(
        &h,
        &["day", "accept", "p1"],
        true,
        "source with bad defaults",
    );
    assert_eq!(out.code, Some(0), "{}", out.stdout);

    let h = team_home("{}");
    let (out, _) = oracle::compare_live(
        &h,
        &["day", "answer", "q2", "alpha"],
        true,
        "answer a project selection",
    );
    assert_eq!(out.code, Some(0), "{}", out.stdout);
    let root = h._dir.path().join("snap/data");
    fs::write(
        root.join("settings.yaml"),
        "timezone: Etc/UTC\nselected_team: example\n",
    )
    .unwrap();
    fs::remove_file(root.join("plugins/demo/teams.yaml")).unwrap();
    refuses(&h, snooze);
    refuses(&h, answer);
}

#[test]
fn ambiguous_team_stops_snooze_and_answer_before_writes() {
    common::strict(NOW);
    let h = team_home("{}");
    let root = h._dir.path().join("snap/data");
    fs::write(
        root.join("settings.yaml"),
        "timezone: Etc/UTC\nselected_team: example\n",
    )
    .unwrap();
    let other = add_other_plugin(&root, "team_settings: teams.yaml");
    fs::write(other.join("teams.yaml"), "example: {}\n").unwrap();
    refuses(&h, &["notify", "list"]);
    refuses(&h, &["notify", "act", "n-1", "snooze"]);
    refuses(&h, &["day", "answer", "q1", "c1"]);
}

fn add_other_plugin(root: &Path, manifest: &str) -> std::path::PathBuf {
    let other = root.join("plugins/other");
    fs::create_dir_all(&other).unwrap();
    fs::write(
        other.join("careerbrew-plugin.yaml"),
        format!("name: other\nversion: '1'\n{manifest}\n"),
    )
    .unwrap();
    let lock = root.join("plugins.lock.json");
    let mut entries: serde_json::Value = serde_json::from_slice(&fs::read(&lock).unwrap()).unwrap();
    entries["plugins"]["other"] =
        serde_json::json!({"name":"other","version":"1","origin":"plugin:other"});
    fs::write(lock, entries.to_string()).unwrap();
    other
}

#[test]
fn notification_list_checks_default_and_selected_team_settings() {
    common::strict(NOW);
    let args = &["notify", "list"];
    let h = plugin_policy_home("team_settings: teams.yaml\nsettings_defaults:\n  work_end: bogus");
    let root = h._dir.path().join("snap/data");
    fs::write(root.join("plugins/demo/teams.yaml"), "example: {}\n").unwrap();
    refuses(&h, args);
    oracle::require_refusal(&h, args, "notify list rejects invalid work hours");
    let h = plugin_policy_home("team_settings: teams.yaml");
    let root = h._dir.path().join("snap/data");
    fs::write(
        root.join("plugins/demo/teams.yaml"),
        "example: {work_end: bogus}\n",
    )
    .unwrap();
    oracle::assert_same(
        &h,
        args,
        true,
        "unselected team does not affect notifications",
    );
    fs::write(
        root.join("settings.yaml"),
        "timezone: Etc/UTC\nselected_team: example\n",
    )
    .unwrap();
    refuses(&h, args);
    oracle::require_refusal(&h, args, "notify list rejects invalid selected team");
}

#[test]
fn both_plugins_redact_and_empty_files_supply_no_terms() {
    common::strict(NOW);
    let h = output_home();
    let root = h._dir.path().join("snap/data");
    let first = root.join("plugins/demo/terms.txt");
    let second = add_other_plugin(&root, "sensitive_terms: terms.txt").join("terms.txt");
    let args = &["notify", "act", "mintglow-fernleaf", "read"];
    for (a, b, expected) in [
        ("mintglow", "fernleaf", "[REDACTED]-[REDACTED]"),
        ("mintglow", "glow", "[REDACTED]-fernleaf"),
        ("", "fernleaf", "mintglow-[REDACTED]"),
        ("", "", "mintglow-fernleaf"),
    ] {
        fs::write(&first, a).unwrap();
        fs::write(&second, b).unwrap();
        let (out, _) = oracle::compare_live(&h, args, true, "terms from both plugins");
        assert!(out.stdout.contains(expected), "{}", out.stdout);
    }
}

#[test]
fn tied_overlapping_plugin_terms_defer_before_a_notification_lock() {
    common::strict(NOW);
    let h = output_home();
    let root = h._dir.path().join("snap/data");
    let other = add_other_plugin(&root, "sensitive_terms: terms.txt");
    for (a, b, id) in [
        ("mintglow", "glowmist", "mintglowmist"),
        ("GL0Wmist", "mintglow", "mintgl0wmist"),
        ("mintg-lo", "glowmist", "mintg-lowmist"),
    ] {
        fs::write(root.join("plugins/demo/terms.txt"), a).unwrap();
        fs::write(other.join("terms.txt"), b).unwrap();
        refuses(&h, &["notify", "act", id, "read"]);
    }
}

fn inbox_with_terms(h: &Home) {
    let day = h._dir.path().join("snap/data/day");
    fs::create_dir_all(&day).unwrap();
    let rows = serde_json::json!({"items":[
        {"data":{"plugin":"demo","ref":"r1","task":""},"id":"plugin-mintglow","kind":"plugin","origin":"plugin:demo","status":"open","type":"proposal"},
        {"data":{},"id":"note-mintglow","kind":"note","status":"open","type":"question"},
        {"data":{"project":"alpha"},"id":"source-mintglow","kind":"source","status":"expired","type":"proposal","expired":{"at":"2026-11-19T12:00:00+00:00"}}
    ]});
    fs::write(day.join("inbox.json"), rows.to_string()).unwrap();
}

#[test]
fn direct_decisions_use_saved_items_even_with_team_priority() {
    common::strict(NOW);
    let h = plugin_policy_home(
        "team_settings: teams.yaml\nsettings_defaults:\n  project_priority: [alpha]",
    );
    fs::write(
        h._dir.path().join("snap/data/plugins/demo/teams.yaml"),
        "example: {}\n",
    )
    .unwrap();
    inbox_with_terms(&h);
    for args in [
        &["day", "accept", "plugin-mintglow"][..],
        &["day", "dismiss", "plugin-mintglow"],
        &["day", "answer", "note-mintglow", "An answer"],
        &["day", "reopen", "source-mintglow"],
    ] {
        let (out, _) =
            oracle::compare_live(&h, args, true, "single decision with project priority");
        assert_eq!(out.code, Some(0), "{args:?}: {}", out.stdout);
    }
}

fn output_home() -> Home {
    plugin_policy_home("sensitive_terms: terms.txt\npolicy:\n  agent_may_read_business: false")
}

// Change only the term file. The control must print the text that the
// positive case hides, even for commands that print only a fixed message.
fn check_output(h: &Home, probes: &[(&[&str], &str)]) {
    let terms = h._dir.path().join("snap/data/plugins/demo/terms.txt");
    for &(args, term) in probes {
        fs::write(&terms, format!("mintglow\n{term}\n")).unwrap();
        let (out, _) = oracle::compare_live(h, args, true, "plugin term in output");
        assert!(
            out.stdout.contains("[REDACTED]"),
            "{args:?}: {}",
            out.stdout
        );
        assert!(
            !out.stdout.contains(term) && !out.stdout.contains("mintglow"),
            "{args:?}: {}",
            out.stdout
        );
        fs::write(&terms, "unrelatedterm\n").unwrap();
        let (out, _) = oracle::compare_live(h, args, true, "control without the matching term");
        assert!(out.stdout.contains(term), "{args:?}: {}", out.stdout);
    }
}

#[test]
fn day_render_redacts_the_summary_and_keeps_details_on_the_owner_page() {
    common::strict(NOW);
    let h = output_home();
    let root = h._dir.path().join("snap/data");
    let day = root.join("day");
    fs::create_dir_all(&day).unwrap();
    fs::write(
        day.join("work-2026-11-20.json"),
        r#"{"day":"2026-11-20","handled":{},"rows":[{"step":"/careerbrew","status":"done","at":"2026-11-20T08:15:00+00:00","seconds":900,"summary":"synthetic mintglow note"}]}"#,
    ).unwrap();
    for (terms, hidden) in [
        ("mintglow\nnext action\nupdated\n", true),
        ("unrelatedterm\n", false),
    ] {
        fs::write(root.join("plugins/demo/terms.txt"), terms).unwrap();
        let (out, _) = oracle::compare_live(
            &h,
            &["day", "render"],
            true,
            if hidden {
                "plugin term in output"
            } else {
                "control without the matching term"
            },
        );
        assert_eq!(out.code, Some(0), "{}", out.stdout);
        assert_eq!(out.stdout.contains("next action"), !hidden);
        assert_eq!(out.stdout.contains("[REDACTED]"), hidden);
        let page = fs::read_to_string(h.data.join("out/reports/latest.html")).unwrap();
        // report.py keeps details on the local HTML page only.
        assert!(page.contains("synthetic mintglow note"));
        let summary = fs::read_to_string(h.data.join("out/reports/latest.json")).unwrap();
        assert!(!summary.contains("mintglow"));
        assert_eq!(summary.contains("updated 08:15"), !hidden);
        assert_eq!(summary.contains("[REDACTED] 08:15"), hidden);
    }
}

#[test]
fn terms_in_inbox_arguments_and_saved_rows_are_redacted() {
    common::strict(NOW);
    let h = output_home();
    inbox_with_terms(&h);
    check_output(
        &h,
        &[
            (
                &[
                    "day", "suggest", "--plugin", "mintglow", "--what", "w", "--why", "y",
                    "--accept", "a",
                ],
                "mintglow",
            ),
            (&["day", "accept", "plugin-mintglow"], "mintglow"),
            (&["day", "dismiss", "plugin-mintglow"], "mintglow"),
            (&["day", "answer", "note-mintglow", "An answer"], "mintglow"),
            (&["day", "reopen", "source-mintglow"], "mintglow"),
        ],
    );
}

#[test]
fn terms_in_day_and_notification_output_are_redacted() {
    common::strict(NOW);
    let mut h = output_home();
    fake_notifier(&mut h);
    check_output(
        &h,
        &[
            (
                &["day", "update", "/mintglow", "--status", "running"],
                "mintglow",
            ),
            (&["day", "question", "add", "/mintglow", "q"], "mintglow"),
            (&["day", "inbox", "--group", "grp-mintglow"], "mintglow"),
            (
                &["day", "question", "check-text", "mintglow"],
                "exactly one",
            ),
            (
                &[
                    "day",
                    "question",
                    "stamp",
                    "q-mintglow",
                    "--evidence",
                    "https://example.com/x",
                ],
                "no matching question",
            ),
            (&["day", "question", "recheck"], "questions"),
            (&["day", "suggestions"], "plugin suggestions"),
            (&["day", "accept-all", "grp-0000000000"], "grp-0000000000"),
            (&["day", "dismiss-all", "grp-0000000000"], "grp-0000000000"),
            (&["day", "wrap"], "wrap-up"),
            (&["day", "loop", "status"], "watch loop"),
            (&["notify", "check"], "notifications are off"),
            (
                &["work", "session", "handoff", "mintglow", "Next is review."],
                "mintglow",
            ),
        ],
    );
    let day = h._dir.path().join("snap/data/day");
    fs::create_dir_all(&day).unwrap();
    fs::write(
        day.join("notifications.json"),
        r#"{"items":[{"id":"n-mintglow","kind":"dm","status":"new","refs":["f-1"]}]}"#,
    )
    .unwrap();
    check_output(
        &h,
        &[(&["notify", "act", "n-mintglow", "snooze"], "mintglow")],
    );
}

#[test]
fn terms_in_feed_and_live_output_are_redacted() {
    common::strict(NOW);
    let h = output_home();
    let input = h.home.join("invalid.jsonl");
    fs::write(
        h._dir.path().join("snap/home").join("invalid.jsonl"),
        "!mintglow\n",
    )
    .unwrap();
    check_output(
        &h,
        &[
            (
                &["work", "feed", "add", input.to_str().unwrap()],
                "not JSON",
            ),
            (&["work", "feed", "mark", "ev-mintglow", "done"], "mintglow"),
            (&["work", "feed", "show"], "no events yet"),
            (&["work", "feed", "cycle"], "no required sources"),
            (&["work", "feed", "links"], "no kept event"),
            (&["work", "feed", "open", "ev-mintglow"], "stdout"),
            (&["work", "feed", "pending"], "pending"),
            (&["work", "feed", "retriage"], "triaged"),
            (&["work", "feed", "rules"], "own-action"),
            (
                &["work", "feed", "transcript", "/nonexistent/session.jsonl"],
                "no tool map",
            ),
            (&["work", "live", "cycle"], "live feed is stopped"),
        ],
    );
    let root = h._dir.path().join("snap/data");
    let work = root.join("work");
    fs::create_dir_all(&work).unwrap();
    fs::write(
        work.join("live-sources.yaml"),
        "sources:\n- name: mintglow\n  kind: chat\n  adapter: connector\n  connector: outlook\n",
    )
    .unwrap();
    check_output(
        &h,
        &[
            (&["work", "live", "status"], "mintglow"),
            (&["work", "live", "start"], "mintglow"),
        ],
    );
    // A stored feed needs Python. Never print the event during handoff.
    let feed = work.join("feed");
    fs::create_dir_all(&feed).unwrap();
    fs::write(
        feed.join("events.jsonl"),
        r#"{"id":"ev-1","title":"mintglow","source":"demo"}"#,
    )
    .unwrap();
    fs::write(root.join("plugins/demo/terms.txt"), "mintglow\n").unwrap();
    refuses(&h, &["work", "feed", "show"]);
}

#[test]
fn terms_in_task_promise_and_roster_output_are_redacted() {
    common::strict(NOW);
    let h = output_home();
    check_output(
        &h,
        &[
            (
                &["work", "promise", "add", "Review", "--due", "mintglow"],
                "mintglow",
            ),
            (&["work", "promise", "scan"], "promises"),
            (
                &["work", "task", "Review mintglow", "--why", "mintglow"],
                "proposed",
            ),
            (
                &["work", "team", "add", "Demo", "--email", "mintglow"],
                "mintglow",
            ),
            (&["work", "team", "feed"], "no kept teammate"),
        ],
    );
    let work = h._dir.path().join("snap/data/work");
    fs::create_dir_all(&work).unwrap();
    fs::write(
        work.join("team.yaml"),
        "team:\n- name: mintglow\n  chat: U0TEST\n",
    )
    .unwrap();
    check_output(
        &h,
        &[
            (&["work", "team", "list"], "teammate"),
            (
                &["work", "team", "remove", "mintglow"],
                "removed from your team",
            ),
        ],
    );
}

#[test]
fn plugin_preflight_detects_a_missing_legacy_step() {
    common::strict(NOW);
    let h = plugin_policy_home("policy: {}");
    fs::write(
        h._dir.path().join("snap/data/plugins/demo/Agentfile.yaml"),
        "workSteps: [/synthetic-lost]\n",
    )
    .unwrap();
    let args = &["day", "check"];
    let (out, served) =
        oracle::compare_live(&h, args, false, "plugin preflight with a missing step");
    assert!(served);
    assert_eq!(out.code, Some(1));
    assert!(out.stdout.contains("1 missing legacy step"));
}

#[test]
fn team_feed_reads_project_priority_even_with_no_events() {
    common::strict(NOW);
    let h = policy_only("policy:\n  agent_may_read_business: false");
    let args = &["work", "team", "feed"];
    oracle::assert_same(&h, args, true, "no team priority");
    let plugin = h._dir.path().join("snap/data/plugins/demo");
    fs::write(plugin.join("teams.yaml"), "example: {}\n").unwrap();
    fs::write(plugin.join("careerbrew-plugin.yaml"),
        "name: demo\nversion: '1'\npolicy:\n  agent_may_read_business: false\nteam_settings: teams.yaml\nsettings_defaults:\n  project_priority: [alpha]\n",
    ).unwrap();
    let got = common::observe(&h, args, &Side::Native);
    assert_eq!(got.code, Some(0), "{got:?}");
    assert!(got.stdout.starts_with("no kept teammate events"));
}
