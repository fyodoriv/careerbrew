//! A promise case that needs a Linux lock list. It runs the native binary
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
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    strict(NOW);
    let home = prepare_setup(&PROMISES);
    let projects = home.data.join("work/projects.yaml");
    let lock = careerbrew_vault::lock::lock_path(&projects);
    let held = careerbrew_vault::lock::acquire_exact(&lock).unwrap();
    let mut cmd = Command::new(common::BIN);
    common::base(&mut cmd, &home);
    let mut child = cmd
        .args([
            "work",
            "promise",
            "add",
            "Synthetic review",
            "--parent",
            "new-parent",
        ])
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
            panic!("the promise writer did not open the project lock");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::fs::write(
        &projects,
        format!("{PROJECTS_YAML}  new-parent:\n    title: New parent\n"),
    )
    .unwrap();
    drop(held);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(std::fs::read_to_string(projects)
        .unwrap()
        .contains("    parent: new-parent"));
}
