//! Synthetic work records must survive a native refusal without fallback.
use std::fs;
use std::path::Path;
use std::process::Command;

const TASKS: &str = "tasks:\n- id: t1\n  title: Synthetic task\n  impact: 3\n  urgency: 3\n  estimate_h: 2.0\n  status: open\n";
const AGENT_EVENTS: &str =
    "{\"at\":\"2026-11-20T08:00:00+00:00\",\"agent\":\"helper\"}\n{\"at\":\n";
const SESSIONS: &str = "{\"sessions\":[{\"id\":\"sess-1\"}],\"claims\":";

fn native(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
    cmd.env_clear()
        .env("HOME", root.parent().unwrap())
        .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root))
        .env("CAREERBREW_NOW", "2026-11-20T09:00:00")
        .env("CAREERBREW_EVENTS", "off");
    cmd
}

fn run(root: &Path, args: &[&str], expected: &str) {
    let result = native(root).args(args).output().unwrap();
    assert_eq!(result.status.code(), Some(2), "{args:?}: {result:?}");
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(stderr.contains(expected), "{args:?}: {stderr}");
    assert!(result.stdout.is_empty());
}

fn used_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    fs::create_dir_all(root.join("work/agents")).unwrap();
    fs::create_dir_all(root.join("day")).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    fs::write(root.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    fs::write(root.join("work/tasks.yaml"), TASKS).unwrap();
    home
}

#[test]
fn partial_agent_and_session_records_are_preserved() {
    let home = used_home();
    let root = home.path().join("data");
    let log = root.join("work/agents/events.jsonl");
    let sessions = root.join("work/sessions.json");
    fs::write(&log, AGENT_EVENTS).unwrap();
    fs::write(&sessions, SESSIONS).unwrap();
    run(
        &root,
        &["work", "agent", "event", "helper", "Synthetic activity"],
        "agent event log",
    );
    for verb in ["take", "release"] {
        run(
            &root,
            &[
                "work",
                "claim",
                verb,
                "file:notes.md",
                "--session",
                "sess-1",
            ],
            "session records",
        );
    }
    assert_eq!(fs::read_to_string(log).unwrap(), AGENT_EVENTS);
    assert_eq!(fs::read_to_string(sessions).unwrap(), SESSIONS);
}

#[test]
fn invalid_inbox_lock_keeps_the_task_and_inbox_intact() {
    let home = used_home();
    let root = home.path().join("data");
    let inbox = "{\"items\":[]}";
    fs::write(root.join("day/inbox.json"), inbox).unwrap();
    fs::create_dir(root.join("day/inbox.lock")).unwrap();
    run(
        &root,
        &[
            "work",
            "task",
            "Synthetic proposal",
            "--hours",
            "2",
            "--why",
            "Synthetic reason",
        ],
        "task inbox lock",
    );
    assert_eq!(
        fs::read_to_string(root.join("work/tasks.yaml")).unwrap(),
        TASKS
    );
    assert_eq!(
        fs::read_to_string(root.join("day/inbox.json")).unwrap(),
        inbox
    );
}

#[test]
fn damaged_tasks_and_metrics_cannot_trigger_partial_updates() {
    let home = used_home();
    let root = home.path().join("data");
    let task_file = root.join("work/tasks.yaml");
    let damaged = format!("{TASKS}  pending: [\n");
    fs::write(&task_file, &damaged).unwrap();
    let done = ["work", "done", "t1", "1"];
    run(
        &root,
        &["work", "task-set", "t1", "--impact", "4"],
        "task records",
    );
    run(&root, &done, "task records");
    assert_eq!(fs::read_to_string(&task_file).unwrap(), damaged);
    assert!(!root.join("metrics.jsonl").exists());

    fs::write(&task_file, TASKS).unwrap();
    let metrics_file = root.join("metrics.jsonl");
    let metrics = "{\"metric\":\"estimate_ratio\",\"value\":1.0}\n{\"value\":\n";
    fs::write(&metrics_file, metrics).unwrap();
    run(&root, &done, "estimate metrics");
    assert_eq!(fs::read_to_string(task_file).unwrap(), TASKS);
    assert_eq!(fs::read_to_string(metrics_file).unwrap(), metrics);
}

#[cfg(target_os = "linux")]
#[test]
fn two_waiting_agent_writers_keep_both_events() {
    let home = used_home();
    let root = home.path().join("data");
    let lock_path = root.canonicalize().unwrap().join("work/agents/.lock");
    let lock = careerbrew_vault::lock::acquire_exact(&lock_path).unwrap();
    let mut writers = ["first", "second"].map(|name| {
        native(&root)
            .args(["work", "agent", "event", name, "Synthetic activity"])
            .spawn()
            .unwrap()
    });

    // Both children must open the lock while the parent still holds it.
    // At that point, the old implementation has read the same empty log twice.
    let waiting = wait_for_lock(&lock_path, &writers);
    drop(lock);
    let statuses = writers.each_mut().map(|child| child.wait().unwrap().code());
    assert!(waiting, "both writers must reach the same lock");
    assert_eq!(statuses, [Some(0), Some(0)]);

    let log = fs::read_to_string(root.join("work/agents/events.jsonl")).unwrap();
    let mut agents: Vec<_> = log
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .map(|row| row["agent"].as_str().unwrap().to_owned())
        .collect();
    agents.sort_unstable();
    assert_eq!(agents, ["first", "second"]);
}

#[cfg(target_os = "linux")]
fn wait_for_lock(path: &Path, children: &[std::process::Child]) -> bool {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        if children.iter().all(|child| {
            fs::read_dir(format!("/proc/{}/fd", child.id()))
                .into_iter()
                .flatten()
                .filter_map(Result::ok)
                .any(|fd| fs::read_link(fd.path()).is_ok_and(|held| held == path))
        }) {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_waiting_claim_rechecks_the_expiry_under_the_lock() {
    let home = used_home();
    let root = home.path().join("data");
    let path = root.join("work/sessions.json");
    let lock_path = careerbrew_vault::lock::lock_path(&path);
    let lock = careerbrew_vault::lock::acquire_exact(&lock_path).unwrap();
    let now = chrono::Utc::now();
    let expires = now + chrono::Duration::seconds(6);
    let days = now.date_naive();
    fs::write(root.join("work/projects.yaml"), "projects: {sample: {}}\n").unwrap();
    let row = |id: &str| {
        serde_json::json!({
            "day": days.to_string(), "ended": "", "id": id, "project": "sample",
            "started": now.to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
        })
    };
    fs::write(
        &path,
        serde_json::json!({
            "sessions": [row("holder"), row("waiter")],
            "claims": [{
                "resource": "file:notes.md", "session": "holder",
                "at": now.to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
                "until": expires.to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
            }],
        })
        .to_string(),
    )
    .unwrap();
    let mut child = [native(&root)
        .env_remove("CAREERBREW_NOW")
        .args([
            "work",
            "claim",
            "take",
            "file:notes.md",
            "--session",
            "waiter",
        ])
        .spawn()
        .unwrap()];
    let waited_before_expiry = wait_for_lock(&lock_path, &child) && chrono::Utc::now() < expires;
    if let Ok(wait) = (expires - chrono::Utc::now()).to_std() {
        std::thread::sleep(wait + std::time::Duration::from_millis(100));
    }
    drop(lock);
    let status = child[0].wait().unwrap();
    assert!(
        waited_before_expiry,
        "claim command must wait on the lock before expiry"
    );
    assert!(status.success(), "{status:?}");
    let records: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    assert_eq!(records["claims"][0]["session"], "waiter");
}
