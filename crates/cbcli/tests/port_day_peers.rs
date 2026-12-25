//! The mail, day and peer cases of `tests/unit/test_issue_801.py`,
//! `test_issue_811.py`, `test_issue_812.py`, `test_issues_43_46.py` and
//! `test_peers.py` (#1812), with no Python. Synthetic data only. Only one test
//! here uses the web front, which reads process-wide variables.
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

fn next(home: &Home, now: &str) -> Value {
    let (status, body) = home.get(now, "/api/today").expect("served natively");
    assert_eq!(status, 200, "{body}");
    body["next"].clone()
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
    assert_eq!(
        log.to_lowercase().matches("invoice export").count(),
        1,
        "{log}"
    );
    assert!(
        log.contains("feat: invoice export (#41)"),
        "the PR's line: {log}"
    );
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
        let added = home.read("work/tasks.yaml");
        for part in [
            "status: proposed",
            "source: agent",
            "why: PR review asked for it",
            "added_at:",
        ] {
            assert!(added.contains(part), "{part}: {added}");
        }
        let inbox = home.read("day/inbox.json"); // the reason shows on the item
        assert!(inbox.contains("added by agent: PR review asked for it"));
        let id = said
            .split("(inbox ")
            .nth(1)
            .unwrap()
            .split(';')
            .next()
            .unwrap();
        let planned = || {
            home.ok(now, &["day", "plan"]); // its output hides titles
            home.read("day/plan-2026-10-16.json")
                .contains("Refactor billing")
        };
        assert!(!planned());
        let (code, out, err) = home.run_with(now, &owner, &["day", decision, id]);
        assert_eq!(code, 0, "{out}{err}");
        assert_eq!(planned(), decision == "accept", "{decision}");
        let status = home.read("work/tasks.yaml");
        assert_eq!(
            status.contains("status: dismissed"),
            decision == "dismiss",
            "{status}"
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
    let tasks = home.read("work/tasks.yaml");
    assert!(
        tasks.contains("status: open") && tasks.contains("source: user"),
        "{tasks}"
    );
    let asked = ["work", "task", "Fix flaky test", "--why", "CI failed twice"];
    let said = home.ok(now, &asked);
    let id = said.split("(inbox ").nth(1).unwrap().split(';').next();
    let (code, out, err) = home.run_with(now, &owner, &["day", "accept", id.unwrap()]);
    assert_eq!(code, 0, "{out}{err}");
    home.ok(now, &["day", "log"]);
    let log = home.read("day/log-2026-10-16.md");
    assert!(log.contains("added by agent: CI failed twice"), "{log}");
    assert!(log.contains("Write the design doc"), "{log}");
}

// After the checkout moves, `.venv/bin` scripts still name the old folder.
#[test]
fn the_doctor_names_venv_scripts_from_an_old_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().canonicalize().unwrap().join("moved");
    std::fs::create_dir_all(repo.join("scripts")).unwrap();
    std::fs::create_dir_all(repo.join(".venv/bin")).unwrap();
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/doctor.sh");
    std::fs::copy(script, repo.join("scripts/doctor.sh")).unwrap();
    let doctor = |shebang: &str| {
        std::fs::write(repo.join(".venv/bin/pytest"), format!("#!{shebang}\n")).unwrap();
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
