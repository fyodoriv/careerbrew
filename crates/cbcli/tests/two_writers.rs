//! Two commands at the same time keep both changes (#3142). Each test holds the
//! lock of the other writer, starts the command, writes as the second session and
//! releases. Linux can see the command wait, so a command that takes no lock
//! fails the test every time.
#![cfg(target_os = "linux")]

mod common;

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use careerbrew_vault::lock::{acquire_exact, lock_path};

const NOW: &str = "2026-11-02T09:00:00+00:00";

fn home(files: &[(&'static str, &'static str)]) -> common::Home {
    common::strict(NOW);
    let mut all = vec![
        (".plaintext", ""),
        ("settings.yaml", "ladder: generic-swe\n"),
    ];
    all.extend_from_slice(files);
    common::prepare_step(
        &common::Setup {
            id: "initial-settings",
            cli: &[],
            files: Box::leak(all.into_boxed_slice()),
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    )
}

/// The lock the other writers of `target` take, held.
fn file_lock(target: &Path) -> (File, PathBuf) {
    let lock = lock_path(target);
    (acquire_exact(&lock).unwrap(), lock)
}

/// Starts `argv` while `held` keeps it out. `other` writes as the second
/// session before the lock is released.
fn behind(h: &common::Home, held: (File, PathBuf), argv: &[&str], other: impl FnOnce()) -> Output {
    let (held, lock) = held;
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, h);
    let child = cmd
        .args(argv)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let waiting = common::waiting_on_lock(&child, &lock);
    other();
    drop(held);
    let out = child.wait_with_output().unwrap();
    assert!(waiting, "{argv:?} must wait for {lock:?}: {out:?}");
    out
}

/// Runs one command that must succeed.
fn run(h: &common::Home, argv: &[&str]) {
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, h);
    let out = cmd.args(argv).stdin(Stdio::null()).output().unwrap();
    assert!(out.status.success(), "{argv:?}: {out:?}");
}

fn text(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

const BUNDLE: &[(&str, &str)] = &[
    (
        "imports/notion/manifest.json",
        r#"{"counts": {"pages": 0, "jobs": 0, "flashcards": 0, "plan": 0, "skills": 1, "stories": 0, "past_job": 0}}"#,
    ),
    ("imports/notion/pages.json", "[]"),
    ("imports/notion/jobs.json", "[]"),
    ("imports/notion/flashcards.json", "[]"),
    ("imports/notion/plan.json", "[]"),
    (
        "imports/notion/skills.json",
        r#"[{"id": "s1", "name": "Rust", "years": 3}]"#,
    ),
    ("imports/notion/stories.json", "[]"),
];

#[test]
fn a_notion_import_keeps_a_work_note_saved_meanwhile() {
    let h = home(BUNDLE);
    let evidence = h.data.join("work/evidence.jsonl");
    let out = behind(&h, file_lock(&evidence), &["import", "notion"], || {
        fs::write(
            &evidence,
            "{\"id\": \"n1\", \"kind\": \"note\", \"title\": \"Saved meanwhile\"}\n",
        )
        .unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    assert!(
        text(&evidence).contains("Saved meanwhile"),
        "{}",
        text(&evidence)
    );
}

#[test]
fn a_notion_import_keeps_an_employer_saved_meanwhile() {
    let mut files = BUNDLE.to_vec();
    files.push(("profile.yaml", "employer: Oldcorp\n"));
    let h = home(&files);
    let profile = h.data.join("profile.yaml");
    let lock = h.data.join(".profile-set.lock");
    let held = (acquire_exact(&lock).unwrap(), lock);
    let out = behind(&h, held, &["import", "notion"], || {
        fs::write(&profile, "employer: Newcorp\n").unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    let saved = text(&profile);
    assert!(
        saved.contains("Newcorp") && !saved.contains("Oldcorp"),
        "{saved}"
    );
    assert!(saved.contains("rust: 3"), "{saved}");
}

#[test]
fn a_draft_claimed_while_a_replace_waits_is_not_replaced() {
    let h = home(&[]);
    let target = "C0SYN/1700000000.000100";
    let file = h.home.join("draft.txt");
    let file_arg = file.to_str().unwrap();
    let replace = ["draft", "replace", target, "--file", file_arg];
    fs::write(&file, "Looks good, approved.").unwrap();
    run(&h, &replace);
    run(&h, &["work", "project", "add", "billing"]);
    run(
        &h,
        &["work", "session", "open", "billing", "--id", "sess-1"],
    );
    fs::write(&file, "Please rename the flag.").unwrap();
    let digest = careerbrew_sessions::digest(target);
    let lock = h.data.join(format!("drafts/.{}.lock", &digest[..24]));
    let held = (acquire_exact(&lock).unwrap(), lock);
    let draft = h.data.join(format!("drafts/{}.txt", &digest[..24]));
    let out = behind(&h, held, &replace, || {
        let claim = format!("slack-draft:{target}");
        run(
            &h,
            &["work", "claim", "take", &claim, "--session", "sess-1"],
        );
    });
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("claimed by session sess-1"), "{out:?}");
    assert!(text(&draft).contains("Looks good"), "{}", text(&draft));
}

/// The synthetic pairing key and bundle of `step_rust06.rs`: the bundle sets
/// `ladder: generic-swe` and `target_level: senior`.
const PAIR_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";
const BUNDLE_TOKEN: &str = "gAAAAABrCk8VrawBtXrKv-XKzm3zpEi_Xj1BviNvXm_pum1ysLSlcpkScYs1zgYKO2Efwxa8iD1nIrChIY4sJtFOHtNdAf6sCfbHWqfhem5xsrhevOH5ouA5lFMxCREiB3Qx40nYPiryZOQFOr-AFlQr_HM-7LwdaYemQwD_WZDrvVuEI95Ibse-InDPNcB9NzLSvO01J6zN_tX3xvF7uLGwnblwmpwXbSbcpeW_Vt94NNS08DW_QoJjMNReSnEELnJhycIZnpOE";

#[test]
fn a_sync_import_keeps_a_setting_saved_meanwhile() {
    let h = home(&[("in.cbsync", BUNDLE_TOKEN)]);
    run(&h, &["pair", "join", PAIR_KEY]);
    run(&h, &["machine", "set", "corporate"]);
    let settings = h.data.join("settings.yaml");
    let file = h.data.join("in.cbsync");
    let argv = ["sync", "import", file.to_str().unwrap()];
    let out = behind(&h, file_lock(&settings), &argv, || {
        fs::write(&settings, "ladder: generic-swe\nwork_end: '16:30'\n").unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    let saved = text(&settings);
    assert!(saved.contains("work_end: '16:30'"), "{saved}");
    assert!(saved.contains("target_level: senior"), "{saved}");
}

/// The prep folder lock, which `prep check` and `changes` take.
fn folder_lock(target: &Path) -> (File, PathBuf) {
    let held = careerbrew_vault::lock::acquire_parent(target).unwrap();
    (held, target.parent().unwrap().to_owned())
}

fn json(path: &Path) -> serde_json::Value {
    serde_json::from_str(&text(path)).unwrap()
}

#[test]
fn a_prep_check_keeps_an_assessment_saved_meanwhile() {
    let h = home(&[]);
    let history = h.data.join("prep/stripe.json");
    let argv = ["prep", "check", "Stripe", "--yes", "logistics", "--json"];
    let out = behind(&h, folder_lock(&history), &argv, || {
        let other =
            r#"{"runs": [{"at": "2026-11-02T08:00:00+00:00", "score": 0.5, "answers": {}}]}"#;
        fs::write(&history, other).unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    let saved = json(&history);
    let runs = saved["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 2, "{saved}");
    assert_eq!(runs[0]["at"], "2026-11-02T08:00:00+00:00", "{saved}");
}

#[test]
fn confirming_a_warning_keeps_a_new_warning_of_another_company() {
    let mark = r#""stripe": {"company": "Stripe", "reason": "page changed", "at": "2026-11-01"}"#;
    let one: &'static str = Box::leak(format!("{{{mark}}}").into_boxed_str());
    let h = home(&[("prep/stale.json", one)]);
    let stale = h.data.join("prep/stale.json");
    let argv = [
        "prep",
        "check",
        "Stripe",
        "--yes",
        "company:changed",
        "--json",
    ];
    let out = behind(&h, folder_lock(&stale), &argv, || {
        let new =
            r#""gitlab": {"company": "GitLab", "reason": "page changed", "at": "2026-11-02"}"#;
        fs::write(&stale, format!("{{{mark}, {new}}}")).unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    let saved = json(&stale);
    assert!(saved.get("gitlab").is_some(), "{saved}");
    assert!(saved.get("stripe").is_none(), "{saved}");
}

#[test]
fn two_cards_added_at_the_same_time_are_both_kept() {
    let h = home(&[]);
    let deck = h.data.join("tutor/decks/mine.yaml");
    fs::create_dir_all(deck.parent().unwrap()).unwrap();
    let held = folder_lock(&h.data.join("tutor/card-meta.json"));
    let argv = ["cards", "add", "Mine?", "Yes."];
    let out = behind(&h, held, &argv, || {
        let other = "cards:\n- {id: c1, question: q, answer: a, topic: x, tags: []}\n";
        fs::write(&deck, other).unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    let saved = text(&deck);
    assert!(saved.contains("id: c1"), "{saved}");
    assert!(saved.contains("Mine?"), "{saved}");
}

#[test]
fn unsuspend_keeps_a_card_suspended_meanwhile() {
    let meta = r#"{"suspended": ["c1"]}"#;
    let h = home(&[
        (
            "tutor/decks/t.yaml",
            "cards:\n- {id: c1, question: q, answer: a, topic: x, tags: []}\n",
        ),
        ("tutor/card-meta.json", meta),
    ]);
    let path = h.data.join("tutor/card-meta.json");
    let argv = ["cards", "unsuspend", "c1"];
    let out = behind(&h, folder_lock(&path), &argv, || {
        fs::write(&path, r#"{"suspended": ["c1", "c2"]}"#).unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    assert_eq!(json(&path)["suspended"], serde_json::json!(["c2"]));
}

#[test]
fn a_feed_stopped_during_a_cycle_stays_stopped() {
    let h = home(&[
        (
            "work/live-sources.yaml",
            "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  inbox: /nonexistent/synthetic-inbox.json\n",
        ),
        ("work/live/state.json", r#"{"running": true}"#),
    ]);
    let path = h.data.join("work/live/state.json");
    let argv = ["work", "live", "cycle"];
    let out = behind(&h, folder_lock(&path), &argv, || {
        fs::write(&path, r#"{"running": false}"#).unwrap();
    });
    let saved = json(&path);
    assert_eq!(saved["cycles"], 1, "{saved} {out:?}");
    assert_eq!(saved["running"], false, "{saved}");
}

#[test]
fn a_concept_import_keeps_a_retest_earned_meanwhile() {
    let h = home(&[]);
    let runbook = h.home.join("runbook.md");
    fs::write(&runbook, "Deploy with make ship.\n").unwrap();
    let concepts = h.home.join("concepts.yaml");
    fs::write(&concepts, "concepts:\n  - {id: deploy, section: ops, title: Deploys, cites: [\"doc:runbook\"], questions: [{bloom: apply, prompt: Why?, answer: Because.}]}\n").unwrap();
    let doc = format!("runbook:{}", runbook.display());
    let file = concepts.display().to_string();
    run(&h, &["learn", "start", "Toy", "--doc", &doc]);
    let argv = ["learn", "concepts", "Toy", &file];
    run(&h, &argv);
    let model = h.data.join("learn/toy/model.json");
    fs::write(&model, r#"{"retests": {"gone": []}}"#).unwrap();
    let out = behind(&h, folder_lock(&model), &argv, || {
        fs::write(&model, r#"{"retests": {"gone": [], "deploy": []}}"#).unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    assert_eq!(json(&model)["retests"], serde_json::json!({"deploy": []}));
}

#[test]
fn a_pretest_keeps_a_retest_earned_meanwhile() {
    let h = home(&[]);
    let runbook = h.home.join("runbook.md");
    fs::write(&runbook, "Deploy with make ship.\n").unwrap();
    let concepts = h.home.join("concepts.yaml");
    fs::write(&concepts, "concepts:\n  - {id: deploy, section: ops, title: Deploys, cites: [\"doc:runbook\"], questions: [{bloom: apply, prompt: Why?, answer: Because.}]}\n").unwrap();
    let doc = format!("runbook:{}", runbook.display());
    let file = concepts.display().to_string();
    run(&h, &["learn", "start", "Toy", "--doc", &doc]);
    run(&h, &["learn", "concepts", "Toy", &file]);
    let model = h.data.join("learn/toy/model.json");
    let argv = [
        "learn",
        "answer",
        "Toy",
        "deploy",
        "--result",
        "correct",
        "--confidence",
        "high",
        "--level",
        "apply",
        "--mode",
        "pretest",
    ];
    let out = behind(&h, folder_lock(&model), &argv, || {
        fs::write(&model, r#"{"retests": {"gone": []}}"#).unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    assert!(
        !json(&model)["retests"]["gone"].is_null(),
        "{}",
        text(&model)
    );
}

#[test]
fn a_notion_import_keeps_a_job_logged_meanwhile() {
    let mut files = BUNDLE.to_vec();
    files.push(("jobs/applications.jsonl", ""));
    let h = home(&files);
    let apps = h.data.join("jobs/applications.jsonl");
    let out = behind(&h, file_lock(&apps), &["import", "notion"], || {
        fs::write(
            &apps,
            "{\"company\": \"Saved meanwhile\", \"tier\": \"a\", \"stage\": \"applied\", \"origin\": \"user\"}\n",
        )
        .unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    assert!(text(&apps).contains("Saved meanwhile"), "{}", text(&apps));
}

const STORY: &str = "stories:\n- {id: s01, title: Saved meanwhile, competencies: [behavioral], situation: '', action: '', result: '', added: '2026-11-02'}\n";

#[test]
fn a_notion_import_keeps_a_story_saved_meanwhile() {
    let h = home(BUNDLE);
    let stories = h.data.join("prep/stories.yaml");
    let out = behind(&h, folder_lock(&stories), &["import", "notion"], || {
        fs::write(&stories, STORY).unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    assert!(
        text(&stories).contains("Saved meanwhile"),
        "{}",
        text(&stories)
    );
}

#[test]
fn a_new_story_keeps_a_story_saved_meanwhile() {
    let h = home(&[]);
    let stories = h.data.join("prep/stories.yaml");
    let argv = ["prep", "story", "Added here"];
    let out = behind(&h, folder_lock(&stories), &argv, || {
        fs::write(&stories, STORY).unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    let saved = text(&stories);
    assert!(
        saved.contains("Saved meanwhile") && saved.contains("Added here"),
        "{saved}"
    );
}

#[test]
fn consume_keeps_the_destination_when_it_is_the_input() {
    // Intentional difference from Python: never unlink the newly saved file.
    let h = home(&[("in/a.md", "Source\n")]);
    let doc = format!("runbook:{}", h.data.join("in/a.md").display());
    run(&h, &["learn", "start", "Toy", "--doc", &doc]);
    let project = h.data.join("learn/toy");
    let note = project.join("notes/a.md");
    fs::create_dir_all(note.parent().unwrap()).unwrap();
    fs::write(&note, "Only copy\n").unwrap();
    run(
        &h,
        &[
            "learn",
            "note",
            "Toy",
            "a.md",
            "--set",
            note.to_str().unwrap(),
            "--consume",
        ],
    );
    assert_eq!(text(&note), "Only copy\n");
    let concepts = project.join("concepts.yaml");
    fs::write(&concepts, "concepts:\n  - {id: deploy, section: ops, title: Deploys, cites: [\"doc:runbook\"], questions: [{bloom: apply, prompt: Why?, answer: Because.}]}\n").unwrap();
    run(
        &h,
        &[
            "learn",
            "concepts",
            "Toy",
            concepts.to_str().unwrap(),
            "--consume",
        ],
    );
    assert!(text(&concepts).contains("deploy"));
}

#[test]
fn concurrent_consuming_starts_keep_both_sources() {
    let h = home(&[("in/a.md", "first"), ("in/b.md", "second")]);
    let a = h.data.join("in/a.md");
    let b = h.data.join("in/b.md");
    let first = format!("A:{}", a.display());
    let second = format!("B:{}", b.display());
    run(
        &h,
        &["learn", "start", "alpha", "--doc", &first, "--consume"],
    );
    let manifest = h.data.join("learn/alpha/manifest.json");
    let saved = text(&manifest);
    fs::remove_file(&manifest).unwrap();
    // Publish the first writer's manifest while the second waits.
    let argv = ["learn", "start", "alpha", "--doc", &second, "--consume"];
    let out = behind(&h, folder_lock(&manifest), &argv, || {
        fs::write(&manifest, saved).unwrap()
    });
    assert!(out.status.success(), "{out:?}");
    assert!(!a.exists() && !b.exists());
    let sources = json(&manifest)["sources"].clone();
    assert_eq!(sources.as_array().unwrap().len(), 2);
    assert_eq!(sources[0]["key"], "doc:a");
    assert_eq!(sources[1]["key"], "doc:b");
}

#[test]
fn consume_keeps_an_edit_made_while_concepts_waits() {
    let h = home(&[("in/a.md", "Source\n")]);
    let doc = format!("runbook:{}", h.data.join("in/a.md").display());
    run(&h, &["learn", "start", "Toy", "--doc", &doc]);
    let input = h.data.join("incoming.yaml");
    let row = "  - {id: deploy, section: ops, title: Deploys, cites: [\"doc:runbook\"], questions: [{bloom: apply, prompt: Why?, answer: Because.}]}\n";
    let first = format!("concepts:\n{row}");
    let edited = format!("{first}{}", row.replace("deploy", "rollback"));
    fs::write(&input, &first).unwrap();
    let argv = [
        "learn",
        "concepts",
        "Toy",
        input.to_str().unwrap(),
        "--consume",
    ];
    let out = behind(
        &h,
        folder_lock(&h.data.join("learn/toy/model.json")),
        &argv,
        || {
            fs::write(&input, &edited).unwrap();
        },
    );
    assert_eq!(fs::read_to_string(&input).ok(), Some(edited), "{out:?}");
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("The input changed during import. Kept the source."),
        "{out:?}"
    );
    fs::write(&input, first).unwrap();
    let gone = behind(
        &h,
        folder_lock(&h.data.join("learn/toy/model.json")),
        &argv,
        || {
            fs::remove_file(&input).unwrap();
        },
    );
    assert!(!gone.status.success());
    let error = String::from_utf8_lossy(&gone.stderr);
    assert!(
        error.contains("cannot read the input") && !error.contains("Kept"),
        "{gone:?}"
    );
}

/// Intentional difference from Python (#3278): only a list can withdraw a ticket.
#[test]
fn a_missing_issue_list_keeps_the_saved_ticket() {
    let fixture = "fixtures/jira.example.invalid/rest_api_3_search_jql.json";
    let mut h = home(&[
        ("work/connectors.yaml", "connectors:\n- {kind: jira, base_url: 'https://jira.example.invalid', token: 'env:SYNTH_JIRA', email: you@example.invalid}\n"),
        (fixture, r#"{"issues":[{"key":"ABC-7","fields":{"summary":"Synthetic ticket"}}]}"#),
    ]);
    let fixtures = h.data.join("fixtures");
    common::with_env(&mut h, "SYNTH_JIRA", "synthetic");
    common::with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    let argv = ["day", "inbox"];
    run(&h, &argv);
    let inbox = h.data.join("day/inbox.json");
    assert!(text(&inbox).contains("ABC-7"));
    let mut saved = json(&inbox);
    saved["items"]
        .as_array_mut()
        .unwrap()
        .retain(|item| item["kind"] == "new-task");
    fs::write(&inbox, saved.to_string()).unwrap();
    fs::write(h.data.join(fixture), r#"{"errorMessages":["Unavailable"]}"#).unwrap();
    let out = common::native_command(&h, &argv).output().unwrap();
    assert!(text(&inbox).contains("ABC-7"), "{out:?}");
    assert!(
        json(&inbox)["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["kind"] == "goal"),
        "{out:?}"
    );
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("Ticket lookup failed. Kept saved ticket suggestions."),
        "{out:?}"
    );
    fs::write(h.data.join(fixture), r#"{"issues":[]}"#).unwrap();
    run(&h, &argv);
    assert!(!text(&inbox).contains("ABC-7"));
}

#[test]
fn a_script_only_page_keeps_the_saved_research() {
    let mut h = home(&[("fixtures/example.com/jobs.html", "Hiring")]);
    let fixtures = h.data.join("fixtures");
    common::with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    let url = "https://example.com/jobs";
    let argv = ["research", "page", url];
    run(&h, &argv);
    let saved = h.data.join(format!(
        "research/pages/{}.json",
        &careerbrew_day::sha256_hex(url)[..24]
    ));
    let good = text(&saved);
    assert!(good.contains("Hiring"));
    let legacy = careerbrew_day::sha256_hex("Hiring boot()");
    fs::write(&saved, serde_json::json!({"sha256":legacy}).to_string()).unwrap();
    fs::write(
        fixtures.join("example.com/jobs.html"),
        "Hiring<script>boot()</script>",
    )
    .unwrap();
    let migrated = common::native_command(&h, &argv).output().unwrap();
    assert!(
        migrated.status.success() && !String::from_utf8_lossy(&migrated.stdout).contains("CHANGED"),
        "{migrated:?}"
    );
    assert_eq!(text(&saved), good);
    fs::write(
        fixtures.join("example.com/jobs.html"),
        "<script>boot()</script>",
    )
    .unwrap();
    let out = common::native_command(&h, &argv).output().unwrap();
    assert_eq!(text(&saved), good, "{out:?}");
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("error: the research page returned no readable text"),
        "{out:?}"
    );
}

#[test]
fn quiet_watch_includes_a_result_saved_while_the_pivot_log_waits() {
    let mut h = home(&[]);
    common::strict("2026-10-19T09:00:00");
    common::with_env(
        &mut h,
        "CAREERBREW_NATIVE_REPO",
        concat!(env!("CARGO_MANIFEST_DIR"), "/../.."),
    );
    common::with_env(&mut h, "CAREERBREW_NOTIFY", "off");
    run(&h, &["start", "--no-watch", "--no-web"]);
    fs::create_dir_all(h.data.join("work")).unwrap();
    fs::write(
        h.data.join("work/tasks.yaml"),
        "tasks:\n- id: t1\n  title: Synthetic follow-up\n  status: open\n  source: user\n",
    )
    .unwrap();
    let log = h.data.join("day/log-2026-10-19.md");
    let results = h.data.join("day/2026-10-19.jsonl");
    let age = || {
        File::open(&log)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH)
            .unwrap()
    };
    let once = ["day", "watch", "once"];
    fs::write(&results, "").unwrap();
    fs::write(&log, "# Earlier log\n").unwrap();
    age();
    run(&h, &once);
    age();
    let pivot = "{\"id\":\"pivot:a\",\"kind\":\"pivot\",\"title\":\"Synthetic pivot\"}\n";
    fs::write(&results, pivot).unwrap();
    // Preflight also locks the log. Wait for the inbox write between the
    // two builds so the second writer interrupts the real save.
    let inbox = h.data.join("day/inbox.lock");
    let gate = acquire_exact(&inbox).unwrap();
    let child = common::native_command(&h, &once)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    assert!(common::waiting_on_lock(&child, &inbox));
    let (held, folder) = folder_lock(&log);
    drop(gate);
    assert!(common::waiting_on_lock(&child, &folder));
    let row = serde_json::json!({
        "id":"note:a", "kind":"note", "title":"Shipped search", "origin":"user",
        "at":"2026-10-19T08:20:00Z", "source":"evidence"
    });
    fs::write(&results, format!("{pivot}{row}\n")).unwrap();
    drop(held);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    run(&h, &once);
    assert_eq!(text(&log).matches("Shipped search").count(), 1);
}

/// One `cards publish` input with a private explanation, outside the data.
fn private_card(h: &common::Home, source: &str) -> String {
    let body = ["word"; 40].join(" ");
    let explanation = [
        "## In plain words",
        "## How it works",
        "## Example",
        "## Common mistakes",
        "## In the interview",
    ]
    .map(|section| format!("{section}\n{body}"))
    .join("\n\n");
    let card = serde_json::json!({"source_id": source, "private": true, "topic": "computer science",
        "question": format!("What did the synthetic {source} do?"),
        "answer": "A synthetic answer that is long enough.", "explanation": explanation});
    let input = h.home.join(format!("{source}.json"));
    fs::write(&input, serde_json::json!({"cards": [card]}).to_string()).unwrap();
    input.to_str().unwrap().to_owned()
}

/// The lock of every writer of the explanations and their reports, held.
fn explanations_lock(h: &common::Home) -> (File, PathBuf) {
    let lock = h.data.join("tutor/.explanations.lock");
    (acquire_exact(&lock).unwrap(), lock)
}

/// `cards publish` with a public deck of the test's own.
fn publish(h: &common::Home, input: &str) -> std::process::Child {
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, h);
    cmd.args(["cards", "publish", input])
        .env("CAREERBREW_PUBLIC_CARDS", h.home.join("public-cards"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn two_publishes_at_the_same_time_keep_both_private_explanations() {
    let h = home(&[]);
    let inputs = [private_card(&h, "first"), private_card(&h, "second")];
    let (held, lock) = explanations_lock(&h);
    let children = inputs.map(|input| publish(&h, &input));
    let waiting = children
        .each_ref()
        .map(|child| common::waiting_on_lock(child, &lock));
    drop(held);
    for child in children {
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    assert_eq!(waiting, [true, true], "both must wait for {lock:?}");
    let saved = text(&h.data.join("tutor/private-explanations.yaml"));
    assert!(
        saved.contains("me-first") && saved.contains("me-second"),
        "{saved}"
    );
}

#[test]
fn a_publish_keeps_a_report_saved_meanwhile() {
    let h = home(&[(
        "tutor/explanation-flags.json",
        r#"{"me-first": {"note": "unclear"}}"#,
    )]);
    let input = private_card(&h, "first");
    let flags = h.data.join("tutor/explanation-flags.json");
    let (held, lock) = explanations_lock(&h);
    let child = publish(&h, &input);
    let waiting = common::waiting_on_lock(&child, &lock);
    fs::write(
        &flags,
        r#"{"me-first": {"note": "unclear"}, "me-other": {"note": "wrong"}}"#,
    )
    .unwrap();
    drop(held);
    let out = child.wait_with_output().unwrap();
    assert!(waiting && out.status.success(), "{out:?}");
    let saved = json(&flags);
    assert!(saved.get("me-first").is_none(), "{saved}");
    assert_eq!(saved["me-other"]["note"], "wrong");
}

#[test]
fn an_evening_record_keeps_a_day_saved_meanwhile() {
    let h = home(&[
        ("machine.yaml", "role: corporate\n"),
        (
            "goals.yaml",
            "queue:\n- id: g1\n  kind: grow\n  title: Grow\n  topics: [ai engineering]\n  minutes_per_day: 30\n  set_at: '2026-10-01T09:00:00+00:00'\n",
        ),
    ]);
    let days = h.data.join("growth/days.jsonl");
    fs::create_dir_all(days.parent().unwrap()).unwrap();
    let folder = days.parent().unwrap().to_owned();
    let held = (
        careerbrew_vault::lock::acquire_parent(&days).unwrap(),
        folder,
    );
    let out = behind(&h, held, &["work", "growth", "--record-day"], || {
        fs::write(
            &days,
            "{\"day\": \"2026-11-01\", \"ai_h\": 1.0, \"hours\": 4.0, \"target\": 20}\n",
        )
        .unwrap();
    });
    assert!(out.status.success(), "{out:?}");
    let saved = text(&days);
    let rows: Vec<serde_json::Value> = saved
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let day = |date: &str| rows.iter().find(|row| row["day"] == date);
    let earlier = day("2026-11-01").expect(&saved);
    assert_eq!(earlier["ai_h"].as_f64(), Some(1.0), "{saved}");
    assert_eq!(earlier["hours"].as_f64(), Some(4.0), "{saved}");
    assert!(day("2026-11-02").is_some(), "{saved}");
}

// Intentional difference from Python (#3350). Pause the first vault write
// after the source read, then edit the source before --consume can unlink it.
#[test]
fn consume_keeps_edits_to_tours_notes_and_documents() {
    let h = home(&[("src/main.txt", "first\nsecond\n")]);
    let repo = h.data.join("src");
    run(
        &h,
        &["learn", "start", "toy", "--repo", repo.to_str().unwrap()],
    );
    let path = h.data.join("tour.json");
    let file = path.to_str().unwrap();
    let doc = format!("guide:{file}");
    let tour = r#"{"repo":"src","title":"A tour","steps":[{"file":"main.txt","line":2,"description":"Synthetic step."}]}"#;
    for argv in [
        vec!["learn", "tour", "add", "toy", "intro", file, "--consume"],
        vec![
            "learn",
            "note",
            "toy",
            "guide.md",
            "--set",
            file,
            "--consume",
        ],
        vec!["learn", "start", "toy", "--doc", &doc, "--consume"],
    ] {
        fs::write(&path, tour).unwrap();
        let lock = h.data.join(careerbrew_vault::lock::MODE_LOCK);
        let held = (acquire_exact(&lock).unwrap(), lock);
        let out = behind(&h, held, &argv, || fs::write(&path, "edited").unwrap());
        assert_eq!(
            fs::read_to_string(&path).as_deref().ok(),
            Some("edited"),
            "{out:?}"
        );
        assert!(!out.status.success(), "{out:?}");
        if argv[1] == "tour" {
            assert!(
                String::from_utf8_lossy(&out.stderr)
                    .contains("The input changed during the import. Kept the source. The earlier version is saved. Check it and retry the import."),
                "{out:?}"
            );
        }
    }
}
