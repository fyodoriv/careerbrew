//! The mail, day and peer cases of `tests/unit/test_issue_801.py`,
//! `test_issue_811.py`, `test_issue_812.py`, issues 43 and 46 and
//! `test_peers.py` (#1812), with no Python. Synthetic data only. The web front reads
//! process-wide variables, so serialize its requests.
mod port_home;
use port_home::Home;
use serde_json::{json, Value};

#[test]
fn a_null_subject_in_one_account_keeps_the_interview_from_the_other() {
    let account = |name: &str, host: &str| {
        format!("- {{name: {name}, kind: graph, token: 'env:CB_MAIL', api: 'https://{host}'}}\n")
    };
    let mail = format!(
        "accounts:\n{}{}- {{name: fastmail, kind: jmap, token: 'env:CB_MAIL'}}\n",
        account("nulls", "one.example.com"),
        account("work", "two.example.com")
    );
    let home = Home::new(&[("mail.yaml", &mail)]);
    let nulls = json!({"value": [{"id": "g1", "internetMessageId": null,
        "from": {"emailAddress": {"address": null}}, "subject": null, "receivedDateTime": null}]});
    let interview = json!({"value": [{"id": "g2",
        "from": {"emailAddress": {"address": "Talent@Northco.example.com"}},
        "subject": "Interview invite", "receivedDateTime": "2026-10-17T10:00:00Z"}]});
    let fixtures = home.base.join("http");
    for (host, body) in [("one.example.com", nulls), ("two.example.com", interview)] {
        let dir = fixtures.join(host);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("me_mailFolders_inbox_messages.json"),
            body.to_string(),
        )
        .unwrap();
    }
    let session = json!({"primaryAccounts": {"urn:ietf:params:jmap:mail": "acc-1"},
        "apiUrl": "https://api.fastmail.com/jmap/api/"});
    let answers = json!({"methodResponses": [
        ["Mailbox/query", {"ids": ["box1"]}, "0"],
        ["Email/query", {"ids": ["j1"], "total": 1}, "0"],
        ["Email/get", {"list": [{"id": "j1", "messageId": null, "from": null,
            "subject": null, "receivedAt": null}]}, "1"]]});
    let dir = fixtures.join("api.fastmail.com");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("jmap_session.json"), session.to_string()).unwrap();
    std::fs::write(dir.join("jmap_api.json"), answers.to_string()).unwrap();
    let envs = [
        ("CB_MAIL", "synthetic-value"),
        ("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap()),
    ];
    let (code, out, err) = home.run_with(
        "2026-10-18T10:00:00+00:00",
        &envs,
        &["mail", "scan", "--days", "7"],
    );
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("1 interview or recruiter email"), "{out}{err}");
    assert!(
        !format!("{out}{err}").contains("account error"),
        "{out}{err}"
    );
}

const SETTINGS: (&str, &str) = ("settings.yaml", "run_pages: false\n");

fn web(home: &Home, now: &str, path: &str) -> Value {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().unwrap();
    let (status, body) = home.get(now, path).expect("served natively");
    assert_eq!(status, 200, "{body}");
    body
}

fn next(home: &Home, now: &str) -> Value {
    web(home, now, "/api/today")["next"].clone()
}

#[test]
fn today_names_the_study_block_of_the_hour_and_an_urgent_task() {
    let goals = "queue:\n- {id: g1, kind: learn, title: Synthetic graphs, date: '2026-11-06', topics: [graphs, sql], minutes_per_day: 90}\n";
    let tasks =
        "tasks:\n- {id: t001, title: Write a design doc, impact: 3, urgency: 3, estimate_h: 0.5}\n";
    let home = Home::new(&[SETTINGS, ("goals.yaml", goals), ("work/tasks.yaml", tasks)]);
    home.ok("2026-11-02T09:00:00", &["day", "plan"]);
    let plan: Value = serde_json::from_str(&home.read("day/plan-2026-11-02.json")).unwrap();
    let schedule = plan["schedule"].as_array().unwrap();
    let study: Vec<&Value> = schedule
        .iter()
        .filter(|s| s["task"].as_str().unwrap().starts_with("goal:"))
        .collect();
    assert!(study.len() >= 2 && schedule.len() > study.len(), "{plan}");
    assert_eq!(schedule[0], *study[0], "study comes before the open task");
    let got = next(&home, "2026-11-02T09:00:00");
    assert_eq!(got["kind"], "study", "{got}");
    assert_eq!(got["task"], study[0]["task"]);
    assert_eq!(got["title"], study[0]["title"]);
    assert!(got["text"]
        .as_str()
        .unwrap()
        .contains("careerbrew teach next"));
    assert!(got["plain"].as_str().unwrap().contains("Teach me"));
    let mut marked = plan.clone();
    for (i, s) in marked["schedule"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        s["reason"] = json!(format!("block {i}"));
    }
    home.write("day/plan-2026-11-02.json", &marked.to_string());
    let after = |block: &Value| home.ok(&block["end"].as_str().unwrap()[..16], &["day", "next"]);
    let got = after(study[0]);
    assert!(
        got.contains("Study now") && got.contains("why: block 1"),
        "an ended block gives way: {got}"
    );
    let got = after(study[study.len() - 1]);
    assert!(!got.contains("Study now"), "{got}");
    home.write("goals.yaml", "queue: []\n");
    let got = home.ok("2026-11-02T09:00:00", &["day", "next"]);
    assert!(
        !got.contains("Study now"),
        "the goal went after the plan: {got}"
    );
    let tasks = "tasks:\n- {id: t001, title: Refactor a synthetic module, impact: 3, urgency: 3, estimate_h: 2, status: open}\n- {id: t002, title: Send a synthetic thank-you, impact: 5, urgency: 5, estimate_h: 0.5, due: '2026-10-19', status: open, source: user}\n";
    let saved = r#"{"calendar_connected": false, "calendar_errors": [], "calibration": 1.0, "day": "2026-10-19", "focus_minutes": 408, "free_minutes": 510, "meetings": [], "schedule": [{"carry_over": false, "end": "2026-10-19T11:00+00:00", "reason": "impact 3", "start": "2026-10-19T09:00+00:00", "task": "t001", "title": "Refactor a synthetic module"}], "unplaced": []}"#;
    let home = Home::new(&[
        ("work/tasks.yaml", tasks),
        ("day/plan-2026-10-19.json", saved),
    ]);
    let got = home.ok("2026-10-19T12:00:00", &["day", "next"]);
    assert!(
        got.contains("t002") && got.contains("due 2026-10-19"),
        "{got}"
    );
    assert_eq!(home.read("day/plan-2026-10-19.json"), saved);
    let got = next(&home, "2026-10-19T12:00:00");
    assert_eq!(got["task"], "t002", "{got}");
    assert!(
        got["reason"].as_str().unwrap().contains("due 2026-10-19"),
        "{got}"
    );
}

#[test]
fn one_change_is_logged_once() {
    let rows = [
        ("commit:a", "10:00", "commit", "feat: invoice export"),
        ("pr:1", "11:00", "pr", "feat: invoice export (#41)"),
        ("commit:b", "11:05", "commit", "Feat:  Invoice export"),
    ]
    .map(|(id, time, kind, title)| {
        let row = json!({"id": id, "at": format!("2026-10-16T{time}"), "kind": kind,
            "title": title, "source": "evidence", "origin": "user"});
        format!("{row}\n")
    })
    .concat();
    let home = Home::new(&[("day/2026-10-16.jsonl", &rows)]);
    home.ok("2026-10-16T16:00:00", &["day", "log"]);
    let log = home.read("day/log-2026-10-16.md");
    let shipped = log
        .split_once("**Shipped**\n")
        .unwrap()
        .1
        .split("\n\n")
        .next()
        .unwrap();
    assert_eq!(shipped, "- feat: invoice export (#41)", "{log}");
}

fn only_task(home: &Home) -> Value {
    let data = careerbrew_vault::json_yaml::yaml_read(&home.read("work/tasks.yaml")).unwrap();
    let tasks = careerbrew_setup::value::from_canon(&data);
    assert_eq!(tasks["tasks"].as_array().unwrap().len(), 1);
    tasks["tasks"][0].clone()
}

#[test]
fn an_agent_task_is_planned_only_after_the_owner_accepts_it() {
    let now = "2026-10-16T10:00:00";
    let owner = [("CAREERBREW_TEST_OWNER", "1")];
    for decision in ["accept", "dismiss"] {
        let home = Home::new(&[SETTINGS]);
        let task = ["work", "task", "Refactor billing"];
        let (code, out, err) = home.run(now, &task);
        let said = format!("{out}{err}");
        assert!(code == 2 && said.contains("--why"), "no why: {said}");
        let claimed = [&task[..], &["--source", "user"]].concat();
        assert_eq!(
            home.run(now, &claimed).0,
            3,
            "an agent cannot claim to be the user"
        );
        let link = "https://github.example.com/o/r/pull/9";
        let asked = [
            &task[..],
            &["--why", "PR review asked for it", "--link", link],
        ]
        .concat();
        let said = home.ok(now, &asked);
        assert!(said.contains("waits in the inbox"), "{said}");
        let added = only_task(&home);
        assert_eq!(added["status"], "proposed");
        assert_eq!(added["source"], "agent");
        assert_eq!(added["why"], "PR review asked for it");
        assert!(added["added_at"].as_str().is_some_and(|s| !s.is_empty()));
        let id = said
            .split("(inbox ")
            .nth(1)
            .unwrap()
            .split(';')
            .next()
            .unwrap();
        home.ok(now, &["day", "inbox"]);
        let inbox: Value = serde_json::from_str(&home.read("day/inbox.json")).unwrap();
        let item = inbox["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap();
        assert_eq!(item["kind"], "agent-task");
        assert_eq!(item["status"], "open");
        assert!(item["text"].as_str().unwrap().contains(task[2]));
        assert!(item["text"]
            .as_str()
            .unwrap()
            .contains("added by agent: PR review asked for it"));
        let planned = || {
            home.ok(now, &["day", "plan"]); // its output hides titles
            let plan: Value = serde_json::from_str(&home.read("day/plan-2026-10-16.json")).unwrap();
            plan["schedule"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["task"] == added["id"])
        };
        assert!(!planned());
        let (code, out, err) = home.run_with(now, &owner, &["day", decision, id]);
        assert_eq!(code, 0, "{out}{err}");
        assert_eq!(planned(), decision == "accept", "{decision}");
        let task = only_task(&home);
        assert_eq!(task["id"], added["id"]);
        assert_eq!(
            task["status"],
            if decision == "dismiss" {
                "dismissed"
            } else {
                "open"
            }
        );
    }
}

#[test]
fn an_owner_task_is_planned_at_once_and_the_log_names_the_agent_one() {
    let now = "2026-10-16T17:45:00"; // after work hours: both are Monday's
    let owner = [("CAREERBREW_TEST_OWNER", "1")];
    let home = Home::new(&[SETTINGS]);
    // The switch counts only beside the fixture's empty marker.
    std::fs::write(home.base.join(".data.careerbrew-test-owner"), "").unwrap();
    let task = ["work", "task", "Write the design doc", "--hours", "1"];
    let (code, out, err) = home.run_with(now, &owner, &task);
    assert_eq!(code, 0, "{out}{err}");
    let task = only_task(&home);
    assert_eq!(task["status"], "open");
    assert_eq!(task["source"], "user");
    let asked = ["work", "task", "Fix flaky test", "--why", "CI failed twice"];
    let said = home.ok(now, &asked);
    let id = said.split("(inbox ").nth(1).unwrap().split(';').next();
    let (code, out, err) = home.run_with(now, &owner, &["day", "accept", id.unwrap()]);
    assert_eq!(code, 0, "{out}{err}");
    home.ok(now, &["day", "log"]);
    let log = home.read("day/log-2026-10-16.md");
    let plan = log
        .split_once("## Plan for ")
        .unwrap()
        .1
        .split("\n## ")
        .next()
        .unwrap();
    assert!(
        plan.lines().any(|line| line.contains("Fix flaky test")
            && line.contains("added by agent: CI failed twice")),
        "{log}"
    );
    assert!(plan.contains("Write the design doc"), "{log}");
}

// After the checkout moves, `.venv/bin` scripts still name the old folder.
#[test]
fn the_doctor_names_venv_scripts_from_an_old_folder() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().canonicalize().unwrap().join("moved");
    std::fs::create_dir_all(repo.join("scripts")).unwrap();
    std::fs::create_dir_all(repo.join(".venv/bin")).unwrap();
    // The doctor reads the script header without running the interpreter.
    let fake_python = repo.join(".venv/bin/py");
    std::fs::write(
        &fake_python,
        "#!/bin/sh\ntouch interpreter-started\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake_python, std::fs::Permissions::from_mode(0o755)).unwrap();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/doctor.sh");
    std::fs::copy(script, repo.join("scripts/doctor.sh")).unwrap();
    let doctor = |shebang: &str| {
        std::fs::write(repo.join(".venv/bin/careerbrew"), format!("#!{shebang}\n")).unwrap();
        let mut bash = std::process::Command::new("bash");
        bash.env_clear() // nothing of the runner's own setup
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", tmp.path());
        let out = bash.arg("scripts/doctor.sh").current_dir(&repo).output();
        String::from_utf8_lossy(&out.unwrap().stdout).into_owned()
    };
    let old = "/old/place/.venv/bin/py";
    let said = doctor(old);
    let want = format!("FAIL  venv scripts point at another folder ({old})");
    assert!(said.contains(&want), "{said}");
    assert!(said.contains("uv sync --reinstall"), "{said}");
    let said = doctor(&format!("{}/.venv/bin/py", repo.display()));
    assert!(
        said.contains("ok    venv scripts point at this repo"),
        "{said}"
    );
    assert!(!repo.join("interpreter-started").exists());
}

fn history(days: &[(u32, u32)]) -> String {
    let mut out = serde_json::Map::new();
    for &(from, failed) in days {
        let count = if from == 10 { 10 } else { 5 };
        for n in 0..count {
            let status = if n < failed { "failed" } else { "done" };
            let row = json!({"build": {"status": status, "seconds": 120}});
            out.insert(format!("2026-11-{}", from + n), row);
        }
    }
    json!({"days": out}).to_string()
}
const STARTED_AT: &str = "2026-11-19T10:00:00+00:00";
const CLOSED_AT: &str = "2026-11-24T10:00:00+00:00";
const LESSONS: &str = "skills/careerbrew-work-day/LESSONS.md";

fn peer(home: &Home, now: &str, args: &[&str]) -> (i32, String) {
    let root = home.base.join("checkout");
    std::fs::create_dir_all(root.join("skills/careerbrew-work-day")).unwrap();
    std::fs::write(root.join(LESSONS), "# Lessons\n").unwrap();
    let envs = [("CAREERBREW_PEER_ROOT", root.to_str().unwrap())];
    let (code, out, err) = home.run_with(now, &envs, &[&["peer"], args].concat());
    (code, out + &err)
}

fn start<'a>(change: &'a str, lesson: &'a str) -> Vec<&'a str> {
    let mut args = vec!["experiment", "--side", "work", "--start", change];
    args.extend(["--metric", "step_fail_rate"]);
    if !lesson.is_empty() {
        args.extend(["--lesson", lesson]);
    }
    args
}

#[test]
fn one_peer_trial_at_a_time_ends_by_its_number() {
    let change = "Give every step a verify command";
    let close = ["experiment", "--side", "work", "--close", "--json"];
    for (failed_after, lesson, verdict, write) in [
        (Some(1), "", "KEEP", "- [L-work-1] Give every step a verify command (metric step_fail_rate: 0.4 -> 0.2, KEEP)"),
        (Some(3), "L-indie-1", "REVERT", "- [L-indie-1] declined: Give every step a verify command (metric step_fail_rate: 0.4 -> 0.6, REVERT)"),
        (Some(2), "", "NEUTRAL", ""),
        (None, "L-indie-1", "NO-DATA", ""),
        (Some(3), "", "REVERT", ""),
    ] {
        let home = Home::new(&[("day/work-history.json", &history(&[(10, 4)]))]);
        let (code, said) = peer(&home, STARTED_AT, &start(change, lesson));
        assert!(code == 0 && said.contains("baseline 0.4"), "{said}");
        let (code, said) = peer(&home, STARTED_AT, &start("A second change at once", ""));
        assert!(code == 2 && said.contains("one change at a time"), "{said}");
        let (code, said) = peer(&home, STARTED_AT, &close);
        assert!(code == 2 && said.contains("needs at least 3"), "{said}");
        let indie = ["experiment", "--side", "indie", "--start", "Batch every ask daily", "--metric", "asks_per_outcome"];
        let (code, said) = peer(&home, STARTED_AT, &indie);
        assert!(code == 0 && said.contains("x-indie-1"), "each side has its slot: {said}");
        if let Some(failed) = failed_after {
            home.write("day/work-history.json", &history(&[(10, 4), (20, failed)]));
        }
        let (code, said) = peer(&home, CLOSED_AT, &close);
        assert_eq!(code, 0, "{said}");
        let got: Value = serde_json::from_str(&said).unwrap();
        assert_eq!(got["verdict"], verdict, "{said}");
        assert_eq!(got["write"], write, "{said}");
    }
}

#[test]
fn bad_peer_input_names_the_story_and_status_runs_on_a_corporate_machine() {
    let home = Home::new(&[]);
    let long = "A long enough change";
    for args in [
        &[
            "experiment",
            "--side",
            "indie",
            "--start",
            "short",
            "--metric",
            "hours_per_outcome",
        ][..],
        &[
            "experiment",
            "--side",
            "indie",
            "--start",
            long,
            "--metric",
            "step_fail_rate",
        ],
        &["experiment", "--start", long],
        &[
            "experiment",
            "--side",
            "work",
            "--start",
            long,
            "--metric",
            "step_fail_rate",
            "--lesson",
            "L-work-9",
        ],
    ] {
        let (code, said) = peer(&home, STARTED_AT, args);
        assert!(
            code == 2 && said.contains("breaks US-113"),
            "{args:?}: {said}"
        );
    }
    assert!(!home.data.join("peer/experiments.jsonl").exists());
    home.write("machine.yaml", "role: corporate\n");
    let (code, said) = peer(&home, STARTED_AT, &["status", "--for", "work"]);
    assert!(code == 0 && said.contains("the operator"), "{said}");
}

#[test]
fn peer_status_counts_only_commits_in_the_peer_sources() {
    let home = Home::new(&[]);
    let root = home.base.join("repo");
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .env_clear() // no GIT_* from the runner
            .arg("-C")
            .arg(&root)
            .args(["-c", "user.name=Sam", "-c", "user.email=sam@example.com"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    let commit = |file: &str, text: &str| {
        std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        std::fs::write(root.join(file), text).unwrap();
        git(&["add", file]);
        git(&["commit", "-qm", "chore: synthetic"]);
    };
    std::fs::create_dir_all(&root).unwrap();
    git(&["init", "-q"]);
    commit("README.md", "one\n");
    let mark = git(&["rev-parse", "HEAD"]);
    commit("README.md", "two\n");
    commit("skills/careerbrew-work-day/SKILL.md", "work only\n");
    std::fs::create_dir_all(root.join("skills/careerbrew-indie")).unwrap();
    let mine = format!("Peer source reviewed at: {mark}\n");
    std::fs::write(root.join("skills/careerbrew-indie/LESSONS.md"), mine).unwrap();
    std::fs::write(root.join(LESSONS), "# Lessons\n").unwrap();
    let envs = [("CAREERBREW_PEER_ROOT", root.to_str().unwrap())];
    let args = ["peer", "status", "--for", "indie", "--json"];
    let (code, out, err) = home.run_with(STARTED_AT, &envs, &args);
    assert_eq!(code, 0, "{out}{err}");
    let got: Value = serde_json::from_str(&out).unwrap();
    let commits = got["sides"][0]["peer_commits"].as_array().unwrap();
    assert_eq!(commits.len(), 1, "the README commit does not count: {out}");
}

#[test]
fn day_send_checks_the_saved_draft_and_an_agent_sees_only_the_count() {
    let draft = "shop: next: the secret-canary card, ETA Friday.";
    let home = Home::new(&[("day/pm-2026-10-21.md", draft)]);
    let (code, out, err) = home.run("2026-10-21T10:00:00", &["day", "send"]);
    assert_eq!(code, 2, "{out}{err}");
    let (_, after) = out
        .split_once("content checks: 1 (time-estimate)")
        .expect(&out);
    assert!(!after.contains("secret-canary"), "{out}");
}

/// Git in a made-up repository, with both commit dates set.
fn git(root: &std::path::Path, date: &str, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .env_clear() // no GIT_* from the runner
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_DATE", date)
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=Sam", "-c", "user.email=sam@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn commit(root: &std::path::Path, date: &str, file: &str, text: &str, subject: &str) {
    std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
    std::fs::write(root.join(file), text).unwrap();
    git(root, date, &["add", file]);
    git(root, date, &["commit", "-qm", subject]);
}

const INDIE: &str = "skills/careerbrew-indie/LESSONS.md";

/// `peer ...` against a checkout these tests keep (`peer` above resets it).
fn kept(home: &Home, now: &str, args: &[&str]) -> (i32, String) {
    let root = home.base.join("kept");
    let envs = [("CAREERBREW_PEER_ROOT", root.to_str().unwrap())];
    let (code, out, err) = home.run_with(now, &envs, &[&["peer"], args].concat());
    (code, out + &err)
}

fn status(home: &Home, now: &str, side: &str) -> Value {
    let (code, said) = kept(home, now, &["status", "--for", side, "--json"]);
    assert_eq!(code, 0, "{said}");
    serde_json::from_str::<Value>(&said).unwrap()["sides"][0].clone()
}

fn checkout(home: &Home) -> std::path::PathBuf {
    let root = home.base.join("kept");
    std::fs::create_dir_all(&root).unwrap();
    git(&root, STARTED_AT, &["init", "-q"]);
    commit(&root, STARTED_AT, INDIE, "# Lessons\n", "docs: indie");
    commit(&root, STARTED_AT, LESSONS, "# Lessons\n", "docs: work");
    root
}

#[test]
fn a_side_reads_its_peers_lessons_marker_and_persona() {
    let home = Home::new(&[]);
    let root = checkout(&home);
    let add = |file: &str, text: &str| commit(&root, STARTED_AT, file, text, "docs: synthetic");
    let head = || git(&root, STARTED_AT, &["rev-parse", "--short", "HEAD"]);
    let start = head();
    add(
        LESSONS,
        "- [L-work-1] Prove each step (metric step_fail_rate: 0.2 -> 0.1, KEEP)\n",
    );
    add("commands/work.md", "changed\n");
    add("README.md", "not a work source\n");
    let got = status(&home, STARTED_AT, "indie");
    assert_eq!(got["unreviewed_lessons"], json!(["L-work-1"]), "{got}");
    assert_eq!(got["peer_commits"].as_array().unwrap().len(), 3, "{got}");
    assert_eq!(got["peer"], "work", "{got}");
    let next = got["next"][0].as_str().unwrap();
    assert!(next.contains("--lesson L-work-1"), "{got}");
    for (key, word) in [("persona", "founder"), ("peer_persona", "operator")] {
        assert!(got[key].as_str().unwrap().contains(word), "{got}");
    }
    let asks = ["asks_per_outcome", "hours_per_outcome", "outcomes_per_week"];
    let steps = ["step_blocked_rate", "step_fail_rate", "step_minutes"];
    for (key, names) in [("metrics", asks), ("peer_metrics", steps)] {
        let mut keys: Vec<&String> = got[key].as_object().unwrap().keys().collect();
        keys.sort();
        assert_eq!(keys, names, "{got}");
    }
    let got = status(&home, STARTED_AT, "work");
    assert_eq!(got["unreviewed_lessons"], json!([]), "{got}");

    let declined = "- [L-work-1] declined: no verify step yet\n";
    add(
        INDIE,
        &format!("{declined}Peer source reviewed at: {start}\n"),
    );
    let got = status(&home, STARTED_AT, "indie");
    assert_eq!(got["unreviewed_lessons"], json!([]), "{got}");
    assert_eq!(
        (&got["declined"], &got["reviewed_at"]),
        (&json!(1), &json!(start))
    );
    // The lesson and the command change; the README commit is not a work source.
    assert_eq!(got["peer_commits"].as_array().unwrap().len(), 2, "{got}");

    let seen = head();
    let mine = "- [L-indie-1] Try each new bet once first\n";
    add(
        INDIE,
        &format!("{declined}{mine}Peer source reviewed at: {seen}\n"),
    );
    let got = status(&home, STARTED_AT, "indie");
    assert_eq!(
        (&got["peer_commits"], &got["next"]),
        (&json!([]), &json!([]))
    );
    let got = status(&home, STARTED_AT, "work");
    assert_eq!(got["unreviewed_lessons"], json!(["L-indie-1"]), "{got}");
}

#[test]
fn a_trial_shows_its_lesson_then_joins_the_list() {
    let home = Home::new(&[("day/work-history.json", &history(&[(10, 4)]))]);
    checkout(&home);
    let (code, said) = kept(
        &home,
        STARTED_AT,
        &start("Try each new step once", "L-indie-1"),
    );
    assert_eq!(code, 0, "{said}");
    let got = status(&home, STARTED_AT, "work");
    assert_eq!(got["open_trial"]["lesson"], "L-indie-1", "{got}");
    home.write("day/work-history.json", &history(&[(10, 4), (20, 3)]));
    let close = ["experiment", "--side", "work", "--close"];
    let (code, said) = kept(&home, CLOSED_AT, &close);
    let line =
        "- [L-indie-1] declined: Try each new step once (metric step_fail_rate: 0.4 -> 0.6, REVERT)";
    assert!(code == 0 && said.contains(line), "{said}");
    let got = status(&home, CLOSED_AT, "work");
    assert_eq!(got["open_trial"], Value::Null, "{got}");
    let (code, said) = kept(&home, CLOSED_AT, &["experiment", "--json"]);
    assert_eq!(code, 0, "{said}");
    let got: Value = serde_json::from_str(&said).unwrap();
    assert_eq!(got["experiments"][0]["verdict"], "REVERT", "{said}");
}

#[test]
fn a_zero_work_baseline_and_missing_times_are_read_as_they_are() {
    for (failed, verdict) in [(0, "NEUTRAL"), (1, "REVERT")] {
        let home = Home::new(&[("day/work-history.json", &history(&[(10, 0)]))]);
        let (code, said) = peer(&home, STARTED_AT, &start("Verify each step first", ""));
        assert!(code == 0 && said.contains("baseline 0"), "{said}");
        // Days 20 to 24 only.
        home.write("day/work-history.json", &history(&[(20, failed)]));
        let close = ["experiment", "--side", "work", "--close"];
        let (code, said) = peer(&home, CLOSED_AT, &close);
        assert!(code == 0 && said.contains(verdict), "{failed}: {said}");
    }
    let mut days = serde_json::Map::new();
    for n in 0..10 {
        let status = if n == 0 { "blocked" } else { "done" };
        let row = json!({"build": {"status": status}});
        days.insert(format!("2026-11-{}", 10 + n), row);
    }
    let history = json!({"days": days}).to_string();
    let home = Home::new(&[("day/work-history.json", &history)]);
    checkout(&home);
    let got = status(&home, STARTED_AT, "work");
    let metrics = &got["metrics"];
    assert_eq!(
        metrics["step_minutes"],
        Value::Null,
        "no run has a time: {got}"
    );
    assert_eq!(metrics["step_blocked_rate"], json!(0.1), "{got}");
}

/// A home with one active bet whose repository has a `feat:` commit per date.
fn bet_home(dates: &[String]) -> Home {
    let home = Home::new(&[]);
    let repo = home.base.join("alpha");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, STARTED_AT, &["init", "-q"]);
    let first = "2026-10-01T09:00:00+00:00";
    commit(&repo, first, "a", "0", "chore: start");
    for date in dates {
        ship(&home, date);
    }
    let bets = format!(
        "bets:\n  alpha: {{state: active, path: '{}'}}\n",
        repo.display()
    );
    home.write("indie/bets.yaml", &bets);
    home
}

fn ship(home: &Home, date: &str) {
    commit(&home.base.join("alpha"), date, "a", date, "feat: synthetic");
}

fn november(n: usize) -> Vec<String> {
    let at = |i| format!("2026-11-1{i}T09:00:00+00:00");
    (0..n).map(at).collect()
}

#[test]
fn hours_per_outcome_counts_only_the_outcomes_of_recorded_bet_days() {
    // Commits on 10, 11 and 12 November; the recorded day is the 12th.
    let home = bet_home(&november(3));
    checkout(&home);
    let day = |day: &str, asks: u8| {
        let row = json!({"id": format!("{day}:alpha"), "day": day, "bet": "alpha",
            "hours": 1.5, "asks": asks, "session": ""});
        home.write("indie/days.jsonl", &format!("{row}\n"));
        status(&home, STARTED_AT, "indie")["metrics"].clone()
    };
    let got = day("2026-11-12", 3);
    assert_eq!(
        got["hours_per_outcome"],
        json!(1.5),
        "one recorded day: {got}"
    );
    assert_eq!(got["asks_per_outcome"], json!(3.0), "{got}");
    assert_eq!(got["outcomes_per_week"], json!(1.5), "every outcome: {got}");
    let got = day("2026-11-17", 0);
    assert_eq!(
        got["hours_per_outcome"],
        Value::Null,
        "no data, not zero: {got}"
    );
}

#[test]
fn an_indie_trial_wants_more_outcomes_not_fewer() {
    // At the close (10 December) only the later commits are inside the window.
    for (before, after, verdict) in [(0, 4, "KEEP"), (4, 3, "REVERT"), (4, 8, "KEEP")] {
        let home = bet_home(&november(before));
        let mut args = vec!["experiment", "--side", "indie", "--start"];
        args.extend(["Ship smaller changes", "--metric", "outcomes_per_week"]);
        let (code, said) = peer(&home, STARTED_AT, &args);
        assert_eq!(code, 0, "{said}");
        for i in 1..=after {
            ship(&home, &format!("2026-12-0{i}T09:00:00+00:00"));
        }
        let close = ["experiment", "--side", "indie", "--close", "--json"];
        let (code, said) = peer(&home, "2026-12-10T10:00:00+00:00", &close);
        assert_eq!(code, 0, "{said}");
        let got: Value = serde_json::from_str(&said).unwrap();
        assert_eq!(got["verdict"], verdict, "{before} -> {after}: {said}");
    }
}

#[test]
fn closed_work_trials_are_carried_once_to_a_personal_machine() {
    let trial = |change: &str, closed: &str| {
        let row = json!({"id": change, "side": "work", "change": change, "started": STARTED_AT, "closed": closed,
            "lesson": "",
            "metric": "step_fail_rate", "value": 0.2, "baseline": 0.4, "verdict": "KEEP"});
        format!("{row}\n")
    };
    let rows = [
        trial("Verify each step before closing", CLOSED_AT),
        trial("Check each result before sharing", CLOSED_AT),
        trial("Still on trial right now", ""),
        // A reverted change that tried no peer lesson is not carried.
        trial("Skip the review of each step", CLOSED_AT).replace("KEEP", "REVERT"),
    ]
    .concat();
    let corporate = ("machine.yaml", "role: corporate\n");
    let home = Home::new(&[("peer/experiments.jsonl", &rows), corporate]);
    let root = checkout(&home);
    let (code, lines) = kept(&home, CLOSED_AT, &["export"]);
    assert_eq!(code, 0, "{lines}");
    assert_eq!(lines.matches("- [L-work-").count(), 2, "{lines}");
    assert!(!lines.contains("Still on trial"), "{lines}");
    let file = home.base.join("carry.txt");
    let import = ["import", "--file", file.to_str().unwrap()];
    std::fs::write(&file, &lines).unwrap();
    let (code, said) = kept(&home, CLOSED_AT, &import);
    assert!(code == 2 && said.contains("personal machine"), "{said}");

    home.write("machine.yaml", "role: personal\n");
    let before = std::fs::read(root.join(LESSONS)).unwrap();
    std::fs::write(&file, format!("{lines}Peer source reviewed at: abc1234\n")).unwrap();
    let (code, said) = kept(&home, CLOSED_AT, &import);
    assert!(
        code == 2 && said.contains("closed work trial lesson line"),
        "{said}"
    );
    assert_eq!(std::fs::read(root.join(LESSONS)).unwrap(), before);
    std::fs::write(&file, &lines).unwrap();
    for count in ["imported 2 ", "imported 0 "] {
        let (code, said) = kept(&home, CLOSED_AT, &import);
        assert!(code == 0 && said.contains(count), "{said}");
    }
    let (code, said) = kept(&home, CLOSED_AT, &["export"]);
    assert!(
        code == 0 && said.is_empty(),
        "nothing left to carry: {said}"
    );
    let got = status(&home, CLOSED_AT, "indie");
    assert_eq!(got["unreviewed_lessons"], json!(["L-work-1", "L-work-2"]));
    let declined =
        "- [L-indie-2] declined: Review each step (metric step_fail_rate: 0.2 -> 0.4, REVERT)\n";
    std::fs::write(&file, declined).unwrap();
    let (code, said) = kept(&home, CLOSED_AT, &import);
    assert!(code == 0 && said.contains("imported 1 "), "{said}");
    let got = status(&home, CLOSED_AT, "work");
    assert_eq!(got["declined"], 1, "{got}");
}

#[test]
fn a_trial_with_no_baseline_is_never_a_keep() {
    let home = Home::new(&[]);
    let change = "Give every step a verify command";
    let (code, said) = peer(&home, STARTED_AT, &start(change, ""));
    assert_eq!(code, 0, "{said}");
    home.write("day/work-history.json", &history(&[(20, 2)]));
    let close = ["experiment", "--side", "work", "--close", "--json"];
    let (code, said) = peer(&home, CLOSED_AT, &close);
    assert_eq!(code, 0, "{said}");
    let got: Value = serde_json::from_str(&said).unwrap();
    assert_eq!(got["baseline"], Value::Null, "{said}");
    assert!(got["value"].is_number(), "{said}");
    assert_eq!(got["verdict"], "NO-DATA", "{said}");
}

/// The private term is only in the second lesson, so a scan of the first line
/// alone would let the batch through.
#[test]
fn one_private_term_refuses_the_whole_carried_batch() {
    let changes = [
        "Verify each check before closing",
        "Verify SyntheticCanary before closing",
    ];
    let line = "(metric step_fail_rate: 0.2 -> 0.1, KEEP)";
    let rows: String = changes
        .iter()
        .map(|change| {
            let row = json!({"id": change, "side": "work", "change": change,
                "started": STARTED_AT, "closed": CLOSED_AT, "lesson": "",
                "metric": "step_fail_rate", "value": 0.1, "baseline": 0.2, "verdict": "KEEP"});
            format!("{row}\n")
        })
        .collect();
    let home = Home::new(&[
        ("peer/experiments.jsonl", &rows),
        ("machine.yaml", "role: personal\n"),
        ("sensitive-terms.txt", "SyntheticCanary\n"),
    ]);
    let root = checkout(&home);
    let file = home.base.join("carry.txt");
    let lines = format!(
        "- [L-work-1] {} {line}\n- [L-work-2] {} {line}\n",
        changes[0], changes[1]
    );
    std::fs::write(&file, lines).unwrap();
    let before = std::fs::read(root.join(LESSONS)).unwrap();
    for args in [
        &["export"][..],
        &["import", "--file", file.to_str().unwrap()],
    ] {
        let (code, said) = kept(&home, CLOSED_AT, args);
        assert_eq!(code, 2, "{said}");
        assert!(!said.contains("SyntheticCanary"), "{said}");
        assert!(!said.contains("Verify each check"), "{said}");
    }
    assert_eq!(std::fs::read(root.join(LESSONS)).unwrap(), before);
}

/// The paths each side names in `peer status` are real files of this checkout.
#[test]
fn each_side_names_a_skill_and_sources_that_exist() {
    let home = Home::new(&[]);
    checkout(&home);
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for side in ["indie", "work"] {
        let next = status(&home, STARTED_AT, side)["next"].to_string();
        let (_, rest) = next.split_once(" -- ").expect("the peer's sources");
        let (sources, rest) = rest.split_once("), then move the marker line in ").unwrap();
        let (skill, _) = rest.split_once("/LESSONS.md").unwrap();
        assert!(repo.join(skill).join("SKILL.md").is_file(), "{skill}");
        for source in sources.split(' ') {
            assert!(repo.join(source).exists(), "{source}");
        }
    }
}

// Intentional Python difference (#1562): name inferred promotion dimensions
// and include project and growth terms in the terminal's arithmetic.
fn check_sum(text: &str, promo: bool, project: bool, growth: bool) {
    let line = text
        .split_once("score ")
        .unwrap_or_else(|| panic!("{text}"))
        .1;
    let (score, formula) = line.split_once(" = (").unwrap();
    let (terms, size) = formula.split_once(") / sqrt(").unwrap();
    let hours: f64 = size.split_once("h)").unwrap().0.parse().unwrap();
    let mut sum = 0.0;
    for term in terms.split(" + ") {
        let value = term
            .split_whitespace()
            .find_map(|s| s.parse::<f64>().ok())
            .unwrap();
        sum += value;
        if term.contains("bonus") {
            assert!(
                !term.split_once(" for ").unwrap().1.trim().is_empty(),
                "{term}"
            );
        }
    }
    assert!(
        (sum / hours.sqrt() - score.parse::<f64>().unwrap()).abs() <= 0.01,
        "{text}"
    );
    assert_eq!(terms.contains("promotion bonus"), promo, "{text}");
    assert_eq!(terms.contains("project bonus"), project, "{text}");
    assert_eq!(terms.contains("growth bonus"), growth, "{text}");
    if promo {
        assert!(terms.contains("delivery"), "{text}");
    }
}

const CASES: [(bool, bool, bool); 4] = [
    (true, false, false),
    (false, true, false),
    (false, false, true),
    (true, true, true),
];

#[test]
fn dashboard_and_terminal_ranks_add_up() {
    for (promo, project, growth) in CASES {
        let title = match (promo, growth) {
            (true, true) => "Ship vector search",
            (true, false) => "Ship a table",
            (false, true) => "Add vector search",
            _ => "Rename a table",
        };
        let task =
            json!({"id":"t001","title":title,"status":"open","estimate_h":4,"competencies":[]});
        let home = Home::new(&[("work/tasks.yaml", &format!("tasks:\n- {task}\n"))]);
        if project {
            home.write("settings.yaml", "project_priority: ['garden=*']\n");
        }
        if growth {
            home.write(
                "goals.yaml",
                "queue:\n- {id: g1, kind: grow, title: Grow at work}\n",
            );
        }
        let now = "2026-11-30T10:00:00+00:00";
        // The growth goal fills Today's three slots with study blocks.
        let path = if growth {
            "/api/focus/week"
        } else {
            "/api/focus/today"
        };
        let body = web(&home, now, path);
        let why = body["horizon"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["ref"] == "t001")
            .and_then(|item| item["why"].as_str())
            .unwrap_or_else(|| panic!("{body}"));
        check_sum(why, promo, project, growth);
        let (code, out) = home.tty(now, &[], &["work", "focus"]);
        assert_eq!(code, 0, "{title}: {out}");
        check_sum(&out, promo, project, growth);
    }
}

#[test]
fn experiment_counts_a_failed_rerun_saved_before_the_index() {
    // Intentional difference from Python: the committed day wins over the index.
    let home = Home::new(&[("day/work-history.json", &history(&[(10, 5)]))]);
    let (code, said) = peer(&home, STARTED_AT, &start("Verify each work step", ""));
    assert!(code == 0 && said.contains("baseline 0.5"), "{said}");
    home.write(
        "day/work-history.json",
        r#"{"days":{"2026-11-22":{"build":{"status":"done"}}}}"#,
    );
    home.write(
        "day/work-2026-11-22.json",
        r#"{"rows":[{"step":"build","status":"failed"}]}"#,
    );
    let (code, said) = peer(
        &home,
        "2026-11-22T10:00:00+00:00",
        &["experiment", "--side", "work", "--close", "--json"],
    );
    assert_eq!(code, 0, "{said}");
    let got: Value = serde_json::from_str(&said).unwrap();
    assert_eq!(got["value"], 1.0, "{said}");
    assert_eq!(got["verdict"], "REVERT", "{said}");
}
