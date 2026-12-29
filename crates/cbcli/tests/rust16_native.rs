//! Decision cases that need a Linux lock list. It runs the native binary
//! only. A recorded suite may not hold it, because a recording must have the
//! same cases on every system (#2247).
#![cfg(target_os = "linux")]
mod common;

use common::*;

const PROJECTS_YAML: &str = "projects:\n  promise-aaaa1111:\n    incarnation_id: '00000000000000000000000000000000'\n    created_at: '2026-11-19T10:00:00+00:00'\n    memory: ''\n    stale_after_days: 14\n    sources:\n    - kind: url\n      ref: https://example.com/t/1\n      checked_at: null\n      status: ''\n      reference: true\n    tasks: []\n    kind: promise\n    title: Send the synthetic report\n    promise:\n      event: ''\n      to: Sam\n      due: '2026-11-21'\n      made_at: '2026-11-19T10:00:00+00:00'\n      steps: {}\n  promise-bbbb2222:\n    incarnation_id: '11111111111111111111111111111111'\n    created_at: '2026-11-18T10:00:00+00:00'\n    memory: ''\n    stale_after_days: 14\n    sources: []\n    tasks: []\n    kind: promise\n    title: Review the synthetic plan\n    promise:\n      event: ev1\n      to: ''\n      due: ''\n      made_at: '2026-11-18T10:00:00+00:00'\n      steps:\n        research: '2026-11-18T11:00:00+00:00'\n      pm_removed: '2026-11-19'\n      closed: x\n    updates:\n    - at: '2026-11-18T11:00:00+00:00'\n      kind: project\n      text: 'research: looked'\n  promise-cccc3333:\n    incarnation_id: '22222222222222222222222222222222'\n    created_at: '2026-11-17T10:00:00+00:00'\n    memory: ''\n    stale_after_days: 14\n    sources: []\n    tasks: []\n    kind: promise\n    title: Closed one\n    promise:\n      event: ''\n      to: ''\n      due: ''\n      made_at: '2026-11-17T10:00:00+00:00'\n      steps: {}\n      closed: done\n    archived_at: '2026-11-18T10:00:00+00:00'\n  synthetic-proj:\n    incarnation_id: '33333333333333333333333333333333'\n    created_at: '2026-11-17T10:00:00+00:00'\n    memory: ''\n    stale_after_days: 14\n    sources: []\n    tasks: []\n";

const PROMISES: Setup = Setup {
    id: "promises",
    cli: &[],
    files: &[(".plaintext", ""), ("work/projects.yaml", PROJECTS_YAML)],
};

const NOW: &str = "2026-11-20T09:00:00";

#[test]
fn adding_a_promise_checks_its_parent_after_the_project_lock() {
    strict(NOW);
    let home = prepare_setup(&PROMISES);
    let projects = home.data.join("work/projects.yaml");
    let output = queued(
        &home,
        &[
            "work",
            "promise",
            "add",
            "Synthetic review",
            "--parent",
            "new-parent",
        ],
        &projects,
        &format!("{PROJECTS_YAML}  new-parent:\n    title: New parent\n"),
    );
    assert!(output.status.success(), "{output:?}");
    assert!(std::fs::read_to_string(projects)
        .unwrap()
        .contains("    parent: new-parent"));
}

fn queued(
    home: &Home,
    args: &[&str],
    file: &std::path::Path,
    replacement: &str,
) -> std::process::Output {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let lock = if file.ends_with("notifications.json") {
        file.with_extension("lock")
    } else {
        careerbrew_vault::lock::lock_path(file)
    };
    let held = careerbrew_vault::lock::acquire_exact(&lock).unwrap();
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, home);
    let mut child = cmd
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let fd = format!("/proc/{}/fd", child.id());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !std::fs::read_dir(&fd).is_ok_and(|mut files| {
        files.any(|entry| {
            entry
                .ok()
                .and_then(|entry| std::fs::read_link(entry.path()).ok())
                .as_ref()
                == Some(&lock)
        })
    }) {
        if child.try_wait().unwrap().is_some() || Instant::now() > deadline {
            let _ = child.kill();
            panic!("{args:?} did not open {lock:?}");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::fs::write(file, replacement).unwrap();
    drop(held);
    child.wait_with_output().unwrap()
}

// Intentional differences from Python (#3202). No queued decision may
// overwrite a replacement or report a successful decision.
fn refused(home: &Home, args: &[&str], rel: &str, replacement: &str, message: &str) {
    let file = home.data.join(rel);
    let output = queued(home, args, &file, replacement);
    assert!(!output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains(message),
        "{output:?}"
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), replacement);
}

#[test]
fn completion_keeps_a_replacement_task_and_its_suggestion_open() {
    strict(NOW);
    let home = prepare_setup(&PROMISES);
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/web_inbox.json")).unwrap();
    let tasks = fixture["homes"]["plain"]["files"]["work/tasks.yaml"]
        .as_str()
        .unwrap();
    std::fs::write(home.data.join("work/tasks.yaml"), tasks).unwrap();
    let inbox = home.data.join("day/inbox.json");
    std::fs::create_dir_all(inbox.parent().unwrap()).unwrap();
    let item = r#"{"items":[{"id":"proposal-task","kind":"task-done","type":"proposal","status":"open","text":"Synthetic task decision","data":{"task":"t001","title":"write the synthetic doc"}}]}"#;
    std::fs::write(&inbox, item).unwrap();
    refused(
        &home,
        &["day", "accept", "proposal-task"],
        "work/tasks.yaml",
        &tasks.replace("write the synthetic doc", "a replacement synthetic task"),
        "the task changed",
    );
    assert_eq!(std::fs::read_to_string(inbox).unwrap(), item);
}

#[test]
fn closing_keeps_a_replacement_promise_open() {
    strict(NOW);
    let home = prepare_setup(&PROMISES);
    refused(
        &home,
        &["work", "promise", "done", "promise-aaaa1111"],
        "work/projects.yaml",
        &PROJECTS_YAML.replace("Send the synthetic report", "Review contract"),
        "the promise changed",
    );
}

#[test]
fn dismissing_keeps_a_new_message_unread() {
    strict(NOW);
    let home = prepare_setup(&PROMISES);
    std::fs::create_dir_all(home.data.join("day")).unwrap();
    let rel = "day/notifications.json";
    let mut queue = serde_json::json!({"items":[{"id":"n-0004","kind":"dm","status":"new","count":1,"refs":["first"]}],"popups":[]});
    std::fs::write(home.data.join(rel), queue.to_string()).unwrap();
    queue["items"][0]["refs"] = serde_json::json!(["first", "second"]);
    queue["items"][0]["count"] = serde_json::json!(2);
    refused(
        &home,
        &["notify", "act", "n-0004", "dismiss"],
        rel,
        &queue.to_string(),
        "the notification changed",
    );
}
