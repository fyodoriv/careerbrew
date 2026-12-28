//! Native rust-10 controls, including 1,000 locked draft interleavings, PR
//! claim identity (#357), the local scope of a saved draft (#401), and the
//! project approval notes a session reads (#429).

#[path = "support/environment.rs"]
mod environment;

use careerbrew_projects::Result;
use careerbrew_sessions::{cli, drafts, prior_selection, sessions, synthetic};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Tests in this binary share the process env. A test that sets it holds
/// this lock until it puts the env back.
static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn newest_thread_and_origin_session_controls() {
    let thread = drafts::messages(&json!({"messages": [
        {"ts": "2", "text": "Deploy started."},
        {"ts": "1", "text": "Can you review this?"},
    ]}))
    .unwrap();
    let answer = drafts::fit(
        &thread,
        Some("Could you change this?"),
        Some(&json!("1")),
        None,
    )
    .unwrap();
    assert_eq!(answer["kind"], "ack");
    assert_eq!(answer["newer"], 1);
    assert_eq!(answer["newest_ts"], "2");
    assert!(!drafts::deploy_started("We will deploy tomorrow."));
    assert!(!drafts::deploy_started("Did the deploy start?"));
    assert!(drafts::deploy_started(
        "Deploy started, will update when done."
    ));

    let record = "a".repeat(32);
    let other = "b".repeat(32);
    let project = "1".repeat(32);
    let rows = vec![
        json!({"day": "2026-11-06", "record_id": record.clone(), "project_incarnation": project.clone(), "status": "done"}),
        json!({"day": "2026-11-06", "record_id": record, "project_incarnation": project.clone()}),
        json!({"day": "2026-11-06", "record_id": other, "project_incarnation": "2".repeat(32)}),
    ];
    let selected = prior_selection::select(
        chrono::NaiveDate::from_ymd_opt(2026, 11, 7).unwrap(),
        &rows,
        &[project],
    )
    .unwrap();
    assert_eq!(selected[0]["reason"], "duplicate_record_id");
    assert_eq!(selected[1]["reason"], "duplicate_record_id");
    assert_eq!(selected[2]["reason"], "unknown_project_id");
}

#[test]
fn clear_save_readback_lock_covers_1000_interleavings() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("data");
    std::fs::create_dir_all(&root).unwrap();
    let _environment = environment::RestoreEnv::capture(&[
        "HOME",
        "CAREERBREW_HOME",
        "CAREERBREW_KEY_FILE",
        "CAREERBREW_EVENTS",
        "CAREERBREW_ENCRYPT",
        "CAREERBREW_NOW",
    ]);
    std::env::set_var("HOME", scratch.path().join("home"));
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", scratch.path().join("backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_ENCRYPT", "off");
    std::env::set_var("CAREERBREW_NOW", "2026-11-02T09:00:00+00:00");

    let lock = drafts::locked("C1/busy.1", Duration::ZERO, &root.join("drafts")).unwrap();
    let busy = drafts::replace(&root, "C1/busy.1", "text", false, "").unwrap_err();
    assert_eq!(busy.class, "DraftBusy");
    assert!(
        busy.message.contains("uses: slack-draft:C1/busy.1"),
        "{}",
        busy.message
    );
    drop(lock);
    assert_eq!(
        drafts::replace(&root, "C1/busy.1", "text", false, "").unwrap()["same"],
        true
    );

    for project in ["billing", "ledger"] {
        careerbrew_projects::projects::add(
            &root,
            project,
            careerbrew_projects::projects::AddOptions::default(),
        )
        .unwrap();
    }
    sessions::open_session(&root, "billing", "sess-a").unwrap();
    sessions::open_session(&root, "ledger", "sess-b").unwrap();
    let observed = synthetic::interleaved_transactions(&root, false).unwrap();
    assert_eq!(observed["operations"], 1000);
    assert_eq!(observed["contentions"], 250);
    assert_eq!(observed["draft_saves"], 250);
    assert_eq!(observed["cross_session_writes"], 0);
    assert_eq!(observed["stale_claims"], 0);
    assert_eq!(observed["conflicting_target_saves"], 0);

    let negative = synthetic::interleaved_transactions(&root, true).unwrap();
    assert_eq!(negative["operations"], 1000);
    assert_eq!(negative["cross_session_writes"], 1);
    assert_eq!(negative["conflicting_target_saves"], 1);
}

/// A synthetic data folder (sealed, as Python's `home` fixture) with the
/// env pointed at it. The caller holds `ENV`.
fn sealed_home(scratch: &Path) -> (PathBuf, environment::RestoreEnv) {
    use std::os::unix::fs::PermissionsExt;
    let restore = environment::RestoreEnv::capture(&[
        "HOME",
        "CAREERBREW_HOME",
        "CAREERBREW_KEY_FILE",
        "CAREERBREW_EVENTS",
        "CAREERBREW_ENCRYPT",
        "CAREERBREW_NOW",
        "CAREERBREW_TEST_OWNER",
        "TZ",
    ]);
    let root = scratch.join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::create_dir_all(scratch.join("home")).unwrap();
    std::env::set_var("HOME", scratch.join("home"));
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", scratch.join("keys/backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_ENCRYPT", "on");
    std::env::set_var("CAREERBREW_NOW", "2026-11-02T09:00:00+00:00");
    std::env::set_var("CAREERBREW_TEST_OWNER", "1");
    std::env::set_var("TZ", "UTC");
    (root, restore)
}

/// `opened` of test_issue_357: projects billing and ledger, with sessions
/// sess-a and sess-b open on them.
fn opened(root: &Path) {
    for project in ["billing", "ledger"] {
        careerbrew_projects::projects::add(
            root,
            project,
            careerbrew_projects::projects::AddOptions::default(),
        )
        .unwrap();
    }
    sessions::open_session(root, "billing", "sess-a").unwrap();
    sessions::open_session(root, "ledger", "sess-b").unwrap();
}

fn holder_session(root: &Path, resource: &str) -> Option<Value> {
    sessions::holder(root, resource)
        .unwrap()
        .map(|claim| claim["session"].clone())
}

/// #357: a PR claim is one resource whatever the case of its owner and
/// repo; the refusal names no project and no handoff text. The CLI and the
/// `work.claim.take` action share `cli::work_claim`.
#[test]
fn pr_claim_identity_history() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let note = "synthetic-private-handoff-357";
    for (original, alias, other) in [
        (
            "pr:Example/Tools#17",
            "pr:example/tools#17",
            "pr:example/tools#18",
        ),
        (
            "pr:Example/Tools#18",
            "pr:EXAMPLE/TOOLS#18",
            "pr:example/tools#17",
        ),
        (
            "pr:Example/Other#17",
            "pr:example/other#17",
            "pr:example/tools#17",
        ),
        ("pr:Org/Repo-1#33", "pr:org/repo-1#33", "pr:org/repo-2#33"),
    ] {
        let scratch = tempfile::tempdir().unwrap();
        let (root, _restore) = sealed_home(scratch.path());
        opened(&root);
        sessions::write_handoff(&root, "sess-a", note, "").unwrap();
        let (code, out) = cli::work_claim(&root, "take", original, "sess-a");
        assert_eq!(code, 0, "{original}: {out}");
        assert!(!out.contains(note), "{out}");
        let (code, out) = cli::work_claim(&root, "take", alias, "sess-b");
        assert_eq!(code, 1, "{alias}: {out}");
        assert!(out.contains("skip it"), "{out}");
        assert!(!out.contains(note) && !out.contains("billing"), "{out}");
        sessions::take(&root, other, "sess-b", None).unwrap();
        assert_eq!(holder_session(&root, alias), Some(json!("sess-a")));
        assert_eq!(
            sessions::take(&root, alias, "sess-a", None).unwrap()["renewed"],
            true
        );
        assert!(sessions::release(&root, alias, "sess-a").unwrap());
        assert_eq!(holder_session(&root, original), None);
        assert_eq!(holder_session(&root, other), Some(json!("sess-b")));
    }
}

/// #357: a malformed PR claim is refused and writes nothing; 200
/// characters is the longest claim.
#[test]
fn invalid_pr_claims_refuse_without_write() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let (root, _restore) = sealed_home(scratch.path());
    opened(&root);
    let before = std::fs::read(sessions::path(&root)).unwrap();
    let long = format!("pr:{}/r#1", "a".repeat(194));
    for value in [
        "pr:tools#17",
        "pr:https://github.com/example/tools/pull/17",
        "pr:github.example.com/example/tools#17",
        "pr:example/tools#0",
        "pr:example/tools#01",
        "pr:/tools#17",
        "pr:example/#17",
        "pr:example/tools #17",
        " pr:example/tools#17",
        "pr:example/tools#17 ",
        "pr:./tools#1",
        "pr:example/..#1",
        "pr:example/tools/extra#1",
        long.as_str(),
    ] {
        let error = sessions::take(&root, value, "sess-a", None).unwrap_err();
        assert_eq!(error.class, "SessionError", "{value}");
        assert_eq!(std::fs::read(sessions::path(&root)).unwrap(), before);
    }
    let value = format!("pr:{}/r#1", "a".repeat(193));
    assert_eq!(value.len(), 200);
    sessions::take(&root, &value, "sess-a", None).unwrap();
    assert_eq!(holder_session(&root, &value), Some(json!("sess-a")));
}

/// #221: the live session's own id again is a reuse; an id held by another
/// project's open session is refused, and the refusal names no project.
#[test]
fn same_id_reopen_is_a_reuse_and_a_foreign_id_names_no_project() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let (root, _restore) = sealed_home(scratch.path());
    opened(&root);
    careerbrew_projects::projects::add(
        &root,
        "search",
        careerbrew_projects::projects::AddOptions::default(),
    )
    .unwrap();
    let again = sessions::open_session(&root, "billing", "sess-a").unwrap();
    assert_eq!(again["id"], "sess-a");
    assert_eq!(again["reused"], true);
    let error = sessions::open_session(&root, "search", "sess-a").unwrap_err();
    assert_eq!(error.class, "SessionError");
    assert!(
        error.message.contains("belongs to another open session"),
        "{}",
        error.message
    );
    assert!(!error.message.contains("billing"), "{}", error.message);
}

/// #357: other resources keep their claim rules: an open session only,
/// renewal, expiry after 30 minutes, release.
#[test]
fn existing_resource_expiry_and_release() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let (root, _restore) = sealed_home(scratch.path());
    opened(&root);
    let error = sessions::take(&root, "browser:sso", "sess-not-open", None).unwrap_err();
    assert_eq!(error.class, "SessionError");
    assert!(
        error.message.contains("no open session"),
        "{}",
        error.message
    );
    assert!(
        error.message.contains("careerbrew work session open"),
        "{}",
        error.message
    );
    sessions::take(&root, "browser:sso", "sess-a", None).unwrap();
    assert_eq!(
        sessions::take(&root, "browser:sso", "sess-a", None).unwrap()["renewed"],
        true
    );
    std::env::set_var("CAREERBREW_NOW", "2026-11-02T09:31:00+00:00");
    assert_eq!(holder_session(&root, "browser:sso"), None);
    sessions::take(&root, "browser:sso", "sess-b", None).unwrap();
    assert!(sessions::release(&root, "browser:sso", "sess-b").unwrap());
}

/// #2095: the shared reader takes an `until` that is too short for a byte
/// slice, or that a byte slice would cut inside a character. Each message
/// shows it as Python's `until[11:16]` does.
#[test]
fn an_odd_but_valid_claim_end_is_shown_and_never_panics() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    for (until, shown) in [("2026-12-31T23", "23"), ("2026-12-31\u{e9}23:00", "23:00")] {
        let scratch = tempfile::tempdir().unwrap();
        let (root, _restore) = sealed_home(scratch.path());
        std::env::set_var("CAREERBREW_ENCRYPT", "off");
        opened(&root);
        sessions::take(&root, "slack-draft:C1/busy.1", "sess-a", None).unwrap();
        let store = sessions::path(&root);
        let mut state: Value = serde_json::from_slice(&std::fs::read(&store).unwrap()).unwrap();
        state["claims"][0]["until"] = json!(until);
        std::fs::write(&store, serde_json::to_vec(&state).unwrap()).unwrap();

        let (code, out) = cli::work_claim(&root, "take", "slack-draft:C1/busy.1", "sess-b");
        assert_eq!(code, 1, "{out}");
        assert!(out.contains(&format!("until {shown}: skip it")), "{out}");
        let (code, out) = cli::work_claim_list(&root, false);
        assert_eq!(code, 0, "{out}");
        assert!(out.contains(&format!("until {shown}\n")), "{out}");
        let error = drafts::replace(&root, "C1/busy.1", "text", false, "").unwrap_err();
        assert_eq!(error.class, "DraftClaimed");
        assert!(
            error.message.contains(&format!("until {shown}: skip it")),
            "{}",
            error.message
        );
    }
}

const TARGET: &str = "C9/1700000002.000100";

/// A draft store that keeps the old draft when asked to clear it.
struct KeepsOld(drafts::LocalBackend);

impl drafts::Backend for KeepsOld {
    fn root(&self) -> &Path {
        self.0.root()
    }
    fn clear(&self, _target: &str) -> Result<()> {
        Ok(())
    }
    fn save(&self, target: &str, text: &str) -> Result<()> {
        self.0.save(target, text)
    }
    fn read(&self, target: &str) -> Result<Option<String>> {
        self.0.read(target)
    }
}

/// A draft store that saves only the first three characters.
struct Cuts(drafts::LocalBackend);

impl drafts::Backend for Cuts {
    fn root(&self) -> &Path {
        self.0.root()
    }
    fn clear(&self, target: &str) -> Result<()> {
        self.0.clear(target)
    }
    fn save(&self, target: &str, text: &str) -> Result<()> {
        self.0
            .save(target, &text.chars().take(3).collect::<String>())
    }
    fn read(&self, target: &str) -> Result<Option<String>> {
        self.0.read(target)
    }
}

/// A draft target outside the data folder that answers each read in turn
/// (the last answer repeats); clear and save do nothing.
struct Remote {
    root: PathBuf,
    reads: RefCell<Vec<Option<String>>>,
}

impl drafts::Backend for Remote {
    fn root(&self) -> &Path {
        &self.root
    }
    fn clear(&self, _target: &str) -> Result<()> {
        Ok(())
    }
    fn save(&self, _target: &str, _text: &str) -> Result<()> {
        Ok(())
    }
    fn read(&self, _target: &str) -> Result<Option<String>> {
        let mut reads = self.reads.borrow_mut();
        Ok(if reads.len() > 1 {
            reads.remove(0)
        } else {
            reads[0].clone()
        })
    }
}

fn draft_file(scratch: &Path, text: &str) -> PathBuf {
    let file = scratch.join("draft.txt");
    std::fs::write(&file, text).unwrap();
    file
}

/// #401: a saved draft says it is stored locally, not in the chat tool,
/// in text and in JSON, and never prints the draft.
#[test]
fn draft_save_feedback_names_its_local_scope() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let (root, _restore) = sealed_home(scratch.path());
    let file = draft_file(scratch.path(), "SYNTHCANARY reply");
    let (code, out) = cli::draft_replace(&root, TARGET, &file, "", false);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("stored locally"), "{out}");
    assert!(out.contains("not saved in the chat tool"), "{out}");
    assert!(out.contains("save it there separately"), "{out}");
    assert!(!out.contains("SYNTHCANARY"), "{out}");
    let (code, out) = cli::draft_replace(&root, TARGET, &file, "", true);
    assert_eq!(code, 0, "{out}");
    let answer: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(answer["storage"], "local");
    assert_eq!(answer["chat_tool_saved"], false);
    assert_eq!(answer["same"], true);
    assert!(!out.contains("SYNTHCANARY"), "{out}");
}

/// #401: a failed clear or read-back names the local draft store when it
/// is the store, and the draft target otherwise, never the chat tool or
/// the draft.
#[test]
fn a_failed_draft_save_names_the_store_it_checked() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let (root, _restore) = sealed_home(scratch.path());
    let local = || drafts::LocalBackend::new(&root);
    drafts::Backend::save(&local(), TARGET, "SYNTHCANARY old").unwrap();
    let file = draft_file(scratch.path(), "SYNTHCANARY new");
    let (code, out) = cli::draft_replace_with(&root, TARGET, &file, "", false, &KeepsOld(local()));
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("local draft store"), "{out}");
    assert!(
        !out.contains("chat tool") && !out.contains("SYNTHCANARY"),
        "{out}"
    );
    let file = draft_file(scratch.path(), "SYNTHCANARY reply");
    let (code, out) = cli::draft_replace_with(&root, TARGET, &file, "", false, &Cuts(local()));
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("local draft store"), "{out}");
    assert!(
        !out.contains("chat tool") && !out.contains("SYNTHCANARY"),
        "{out}"
    );
    let elsewhere = scratch.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    for (text, reads) in [
        ("SYNTHCANARY new", vec![Some("SYNTHCANARY old".to_owned())]),
        ("SYNTHCANARY reply", vec![None, Some("other".to_owned())]),
    ] {
        let remote = Remote {
            root: elsewhere.clone(),
            reads: RefCell::new(reads),
        };
        let error = drafts::replace_at(&root, TARGET, text, &remote, drafts::LOCK_WAIT, false, "")
            .unwrap_err();
        assert_eq!(error.class, "DraftMismatch");
        assert!(error.message.contains("draft target"), "{}", error.message);
        assert!(
            !error.message.contains("local draft store") && !error.message.contains("SYNTHCANARY"),
            "{}",
            error.message
        );
    }
}

/// #429: an approval note is its own update kind, shown as the latest
/// update; the restricted watch list never shows its text; an unknown kind
/// is refused.
#[test]
fn project_approval_notes_stay_distinct_and_hidden_in_the_watch_list() {
    use careerbrew_projects::projects;
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let (root, _restore) = sealed_home(scratch.path());
    projects::add(&root, "sample", projects::AddOptions::default()).unwrap();
    projects::record_update(&root, "sample", "approval", "pending example PR").unwrap();
    assert_eq!(
        projects::load(&root).unwrap()["sample"]["updates"][0]["text"],
        "pending example PR"
    );
    projects::record_update(&root, "sample", "approval", "SYNTHCANARY").unwrap();
    let listed = projects::watch_list(&root).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["latest_update"]["kind"], "approval");
    assert!(
        !listed[0].to_string().contains("SYNTHCANARY"),
        "{}",
        listed[0]
    );
    let error = projects::record_update(&root, "sample", "invented", "example").unwrap_err();
    assert!(
        error.message.contains("unknown update kind"),
        "{}",
        error.message
    );
}

#[test]
fn release_reply_follows_the_latest_deploy_and_preserves_approval() {
    let start = json!({"ts": "1", "text": "Deploy started."});
    let rollback = json!({"ts": "2", "text": "Rolled back."});
    let restart = json!({"ts": "3", "text": "Deploying again with the fix."});
    for (messages, expected, keep) in [
        (vec![start.clone()], "ack", true),
        (vec![rollback.clone(), start.clone()], "reply", true),
        (vec![restart, rollback, start.clone()], "ack", true),
    ] {
        let thread = drafts::messages(&json!({"messages": messages})).unwrap();
        let reply = drafts::fit(&thread, Some("LGTM, thanks!"), None, None).unwrap();
        assert_eq!(reply["kind"], expected, "{thread:?}");
        assert_eq!(reply["keep_draft"], keep, "{thread:?}");
    }

    let thread = drafts::messages(&json!({"messages": [start]})).unwrap();
    for (reason, valid) in [("x".repeat(200), true), ("x".repeat(201), false)] {
        let result = drafts::fit(&thread, None, None, Some(&reason));
        if valid {
            assert_eq!(result.unwrap()["kind"], "stop");
        } else {
            assert!(result.is_err());
        }
    }
}

#[test]
fn live_sessions_with_handoffs_still_count_at_the_cap() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let (root, _restore) = sealed_home(scratch.path());
    careerbrew_sessions::set_setting(&root, "work_session_cap", 13).unwrap();
    for number in 1..=14 {
        let project = format!("sample-{number}");
        careerbrew_projects::projects::add(&root, &project, Default::default()).unwrap();
        if number <= 13 {
            let id = format!("session-{number}");
            assert_eq!(
                sessions::open_session(&root, &project, &id).unwrap()["id"],
                id
            );
        }
    }

    sessions::write_handoff(&root, "session-1", "Continue the sample tomorrow", "").unwrap();
    let before = sessions::load(&root).unwrap();
    let refused = sessions::open_session(&root, "sample-14", "session-14").unwrap_err();
    assert!(
        refused.message.contains("13 of 13 sessions are live"),
        "{refused:?}"
    );
    assert_eq!(sessions::load(&root).unwrap(), before);
    sessions::end(&root, "session-1", false).unwrap();
    assert_eq!(
        sessions::open_session(&root, "sample-14", "session-14").unwrap()["id"],
        "session-14"
    );
}

/// One saved draft for all writers. `save` is slow, so a writer without the
/// lock clears the text that another writer is about to read back.
struct SlowBackend {
    root: PathBuf,
    saved: std::sync::Mutex<Option<String>>,
}

impl drafts::Backend for SlowBackend {
    fn root(&self) -> &Path {
        &self.root
    }

    fn clear(&self, _target: &str) -> Result<()> {
        *self.saved.lock().unwrap() = None;
        Ok(())
    }

    fn save(&self, _target: &str, text: &str) -> Result<()> {
        *self.saved.lock().unwrap() = Some(text.to_owned());
        std::thread::sleep(Duration::from_millis(20));
        Ok(())
    }

    fn read(&self, _target: &str) -> Result<Option<String>> {
        Ok(self.saved.lock().unwrap().clone())
    }
}

#[test]
fn parallel_replaces_of_one_target_never_interleave() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let (root, _restore) = sealed_home(scratch.path());
    let backend = SlowBackend {
        root: root.join("slow"),
        saved: std::sync::Mutex::new(None),
    };
    let write = |target: &str, text: &str, wait: Duration| {
        drafts::replace_at(&root, target, text, &backend, wait, false, "")
    };
    std::thread::scope(|scope| {
        let writers: Vec<_> = (0..8)
            .map(|n| scope.spawn(move || write("C1/8.0", &format!("draft {n}"), drafts::LOCK_WAIT)))
            .collect();
        for writer in writers {
            writer.join().unwrap().expect("each writer waits its turn");
        }
    });

    // A held target makes a second writer wait, then refuses it. Another
    // target stays free.
    let _held = drafts::locked("C1/held.1", Duration::ZERO, &backend.root).unwrap();
    let wait = Duration::from_millis(200);
    let started = std::time::Instant::now();
    let busy = write("C1/held.1", "second", wait).unwrap_err();
    assert_eq!(busy.class, "DraftBusy");
    assert!(
        busy.message.contains("uses: slack-draft:C1/held.1"),
        "{}",
        busy.message
    );
    assert!(started.elapsed() >= wait);
    assert_eq!(
        write("C1/free.1", "other", Duration::ZERO).unwrap()["same"],
        true
    );
}
