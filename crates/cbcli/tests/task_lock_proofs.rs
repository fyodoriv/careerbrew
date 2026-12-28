//! Task writers: each returned ID keeps its title, every writer waits for the
//! task lock, and a late Inbox decision cannot reopen a finished task (issue
//! 810). Ports the asserts of tests/unit/test_issue_810.py. Synthetic data only.

use serde_json::{json, Value};
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");

struct Home(tempfile::TempDir);

impl Home {
    fn new() -> Self {
        let home = Self(tempfile::tempdir().unwrap());
        home.write(".plaintext", "");
        home.write("settings.yaml", "timezone: UTC\n");
        home.write("work/tasks.yaml", "tasks: []\n");
        home
    }

    fn root(&self) -> &Path {
        self.0.path()
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.root().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut command = Command::new(BIN);
        command
            .args(args)
            .current_dir(repo)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.root())
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.root()),
            )
            .env("CAREERBREW_KEY_FILE", self.root().join("backup.key"))
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NOW", "2027-01-04T09:00:00+00:00")
            .env("DO_NOT_TRACK", "1")
            .env("TZ", "UTC")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn run(&self, args: &[&str]) -> String {
        let out = self.command(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn tasks(&self) -> Vec<Value> {
        let text = fs::read_to_string(self.root().join("work/tasks.yaml")).unwrap();
        let value = careerbrew_setup::value::yaml_read(&text).unwrap();
        value["tasks"].as_array().unwrap().clone()
    }

    fn inbox(&self) -> Value {
        let text = fs::read_to_string(self.root().join("day/inbox.json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    /// Runs `args` while this test holds the task lock: the command must wait,
    /// leave the tasks file alone, and keep the edit made while it waited.
    fn waits_for_the_lock(&self, args: &[&str]) {
        let tasks = self.root().join("work/tasks.yaml");
        // Each writer starts from the same estimate, so its own edit shows.
        let text = fs::read_to_string(&tasks).unwrap();
        let before = text.replace("estimate_h: 7.0", "estimate_h: 1.0");
        fs::write(&tasks, &before).unwrap();
        let lock = careerbrew_vault::lock::lock_path(&tasks);
        let held = careerbrew_vault::lock::acquire_exact(&lock).unwrap();
        let mut child = self.command(args).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(700));
        let waited = child.try_wait().unwrap().is_none();
        let untouched = fs::read_to_string(&tasks).unwrap() == before;
        assert!(before.contains("estimate_h: 1.0"), "{before}");
        fs::write(&tasks, before.replace("estimate_h: 1.0", "estimate_h: 7.0")).unwrap();
        drop(held);
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        assert!(waited && untouched, "{args:?} skipped the task lock");
        assert_eq!(self.tasks()[0]["estimate_h"], 7.0, "{args:?}");
    }

    fn propose(&self) -> String {
        self.run(&[
            "work", "task", "proposal", "--source", "agent", "--why", "review", "--hours", "1",
        ]);
        self.tasks()[0]["id"].as_str().unwrap().to_owned()
    }
}

#[test]
fn concurrent_adds_keep_each_returned_id_with_its_title() {
    let home = Home::new();
    // The library reads the data root from the environment.
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(home.root()),
    );
    for _ in 0..10 {
        home.write("work/tasks.yaml", "tasks: []\n");
        let added: Vec<(String, String)> = std::thread::scope(|scope| {
            let writers = ["a", "b"].map(|prefix| {
                let home = &home;
                scope.spawn(move || {
                    (0..15)
                        .map(|at| {
                            let title = format!("{prefix}-{at}");
                            let added = careerbrew_projects::priorities::add(
                                home.root(),
                                &title,
                                3,
                                3,
                                json!(1),
                                None,
                                &[],
                            )
                            .unwrap();
                            let id = added["id"].as_str().unwrap().to_owned();
                            (title, id)
                        })
                        .collect::<Vec<_>>()
                })
            });
            writers
                .into_iter()
                .flat_map(|writer| writer.join().unwrap())
                .collect()
        });
        let stored = home.tasks();
        assert_eq!(stored.len(), 30);
        let mut ids: Vec<&str> = stored.iter().map(|t| t["id"].as_str().unwrap()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 30);
        for (title, id) in &added {
            assert!(
                stored
                    .iter()
                    .any(|t| t["id"] == id.as_str() && t["title"] == title.as_str()),
                "{title} lost {id}"
            );
        }
    }
}

#[test]
fn every_task_writer_waits_for_the_task_lock() {
    let home = Home::new();
    let tid = home.propose();
    let mut inbox = home.inbox();
    let proposal = inbox["items"][0]["id"].as_str().unwrap().to_owned();
    inbox["items"].as_array_mut().unwrap().push(json!({
        "id": "q1", "type": "question", "kind": "competency", "status": "open",
        "title": "Which competency?", "data": {"task": tid},
    }));
    home.write("day/inbox.json", &inbox.to_string());

    home.waits_for_the_lock(&["day", "accept", &proposal]);
    assert_eq!(home.tasks()[0]["status"], "open");
    home.waits_for_the_lock(&["day", "answer", "q1", "design"]);
    home.waits_for_the_lock(&["work", "task-set", &tid, "--impact", "5"]);
    home.waits_for_the_lock(&["work", "impact", &tid, "--expect", "less waiting"]);
    home.waits_for_the_lock(&["work", "done", &tid, "1"]);

    let task = home.tasks()[0].clone();
    assert_eq!(task["status"], "done", "{task}");
    assert_eq!(task["competencies"], json!(["design"]), "{task}");
    assert_eq!(task["impact"], 5, "{task}");
}

#[test]
fn a_late_inbox_decision_cannot_reopen_a_finished_task() {
    let home = Home::new();
    let tid = home.propose();
    let proposal = home.inbox()["items"][0].clone();
    home.run(&["work", "done", &tid, "1"]);
    // The item as it was before the task was finished.
    home.write("day/inbox.json", &json!({"items": [proposal]}).to_string());

    home.run(&["day", "accept", proposal["id"].as_str().unwrap()]);

    assert_eq!(home.tasks()[0]["status"], "done");
}
