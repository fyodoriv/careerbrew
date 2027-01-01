//! Watcher turns on synthetic encrypted boards.
use super::*;
use std::time::{Duration, SystemTime};

fn setup() -> Home {
    let h = home();
    std::os::unix::fs::symlink("/bin/bash", h.home.join("claude")).unwrap();
    fs::create_dir_all(h.data.join("day")).unwrap();
    fs::write(h.data.join("day/watch.json"), r#"{"state":"on"}"#).unwrap();
    h
}

fn watch(h: &Home) -> Command {
    let mut c = native_command(h, &["__day-watch", "--interval=1", "--turns=1"]);
    c.env("CAREERBREW_NOW", "2026-12-02T18:00:00Z")
        .env("CAREERBREW_NOTIFY", "off");
    c
}

fn stop(child: &mut std::process::Child) {
    child.kill().unwrap();
    child.wait().unwrap();
}

fn rows(h: &Home) -> Vec<Value> {
    records(h)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn replace(h: &Home, rows: &[Value]) {
    let key =
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), false)
            .unwrap();
    let text: String = rows.iter().map(|r| format!("{r}\n")).collect();
    fs::write(
        h.data.join(FILE),
        careerbrew_vault::seal(key.trim(), text.as_bytes()).unwrap(),
    )
    .unwrap();
}

#[test]
fn three_live_claims_change_no_work_file_or_data_version() {
    use careerbrew_web::version::{files_version, CHANGE_DIRS};
    let h = setup();
    let mut children: Vec<_> = (1..=3)
        .map(|i| worker(&h, &format!("a{i}"), &format!("issue:sample/one#{i}")))
        .collect();
    // Stop ordinary collection after repair so its writes cannot mask a quiet turn.
    fs::write(h.data.join("day/plan-2026-12-02.json"), "{}").unwrap();
    // A running watcher already has this lock. Its first creation changes the live version.
    fs::File::create(h.data.join("day/watch.state.lock")).unwrap();
    let version = || files_version(&h.data, CHANGE_DIRS);
    let before = version();
    let work = common::data_tree(&h.data.join("work"));
    let log = output(&mut watch(&h), 0);
    assert!(log.contains("schedule must be a list"), "{log}");
    assert!(!log.contains("tasks returned"));
    assert_eq!(version(), before);
    assert_eq!(common::data_tree(&h.data.join("work")), work);
    assert_eq!(rows(&h).len(), 3);
    stop(&mut children[0]);
    let log = output(&mut watch(&h), 0);
    assert!(log.contains("watcher: tasks returned 1"));
    assert!(log.contains("schedule must be a list"));
    assert_eq!(rows(&h)[3]["host"], "watcher");
    for child in &mut children[1..] {
        stop(child);
    }
}

#[test]
fn five_recent_exits_among_sixteen_old_live_claims() {
    let h = setup();
    let task = |i: usize| format!("issue:sample/one#{}", i + 1);
    let mut children: Vec<_> = (0..16)
        .map(|i| worker(&h, &format!("a{i}"), &task(i)))
        .collect();
    let mut claims = rows(&h);
    assert_eq!(claims.len(), 16);
    assert!(claims.iter().all(|r| r["process"].is_object()));
    let before = fs::read(h.data.join(FILE)).unwrap();
    output(&mut watch(&h), 0);
    assert_eq!(fs::read(h.data.join(FILE)).unwrap(), before);
    for (child, claim) in children.iter_mut().zip(&mut claims).take(5) {
        stop(child);
        claim["at"] = "2026-12-02T17:59:00Z".into();
    }
    replace(&h, &claims);
    output(&mut add(&h, "a0", "fact", &format!("{}@1", task(0))), 0);
    let log = output(&mut watch(&h), 0);
    let board = rows(&h);
    let returned = &board[17..];
    assert_eq!(returned.len(), 5);
    assert_eq!(returned[0]["answers"], "b17");
    assert_eq!(log.matches("watcher: tasks returned 5").count(), 1);
    assert!(!log.contains("sample/one"));
    for (i, r) in returned.iter().enumerate() {
        assert_eq!(r["task"], task(i));
        assert_eq!(r["id"], format!("b{}", 18 + i));
        assert_eq!(r["kind"], "handover");
        assert_eq!(r["chat"], "@watcher");
        assert_eq!(r["host"], "watcher");
        assert_eq!(r["number"], 1);
        assert!(r["process"].is_null());
        assert_eq!(
            r["text"],
            "The worker process ended. Return this task to the queue."
        );
    }
    for i in 0..16 {
        let t = task(i);
        let mut chat = format!("a{i}");
        let mut n = 1;
        if i < 5 {
            let new = format!("b{i}");
            assert!(output(cmd(&h, &new, &TAKE[..5]).arg(&t), 0).contains(&format!("{t}@2")));
            output(cmd(&h, &chat, &RELEASE[..5]).arg(format!("{t}@1")), 2);
            chat = new;
            n = 2;
        }
        output(cmd(&h, &chat, &RELEASE[..5]).arg(format!("{t}@{n}")), 0);
    }
    for child in &mut children[5..] {
        stop(child);
    }
    let board = rows(&h);
    for i in 0..16 {
        assert_eq!(
            board
                .iter()
                .filter(|r| r["kind"] == "finished" && r["task"] == task(i))
                .count(),
            1
        );
    }
}

#[test]
fn recent_unreadable_log_delays_return_after_process_exit() {
    use std::os::unix::fs::PermissionsExt;
    let h = setup();
    stop(&mut start_holder(&h));
    let dir = h.home.join(".claude/projects/sample");
    fs::create_dir_all(&dir).unwrap();
    let log = fs::File::create(dir.join("a.jsonl")).unwrap();
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1796234400);
    log.set_modified(now - Duration::from_secs(120)).unwrap();
    log.set_permissions(fs::Permissions::from_mode(0o000))
        .unwrap();
    output(&mut watch(&h), 0);
    assert_eq!(rows(&h).len(), 1);
}

#[test]
fn newest_matching_log_delays_return_after_process_exit() {
    let h = setup();
    stop(&mut start_holder(&h));
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1796234400);
    for minutes in [2, 11] {
        let dir = h.home.join(format!(".claude/projects/{minutes}"));
        fs::create_dir_all(&dir).unwrap();
        fs::File::create(dir.join("a.jsonl"))
            .unwrap()
            .set_modified(now - Duration::from_secs(minutes * 60))
            .unwrap();
    }
    output(&mut watch(&h), 0);
    assert_eq!(rows(&h).len(), 1);
}

#[test]
fn recent_log_delays_return_and_live_restart_protects_other_claim() {
    let h = setup();
    stop(&mut start_holder(&h));
    let path = h.home.join(".claude/projects/sample/a.jsonl");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let log = fs::File::create(path).unwrap();
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1796234400);
    let age = |minutes: u64| {
        log.set_modified(now - Duration::from_secs(minutes * 60))
            .unwrap()
    };
    age(9);
    output(&mut watch(&h), 0);
    assert_eq!(rows(&h).len(), 1);
    age(11);
    let mut live = worker(&h, "a", "issue:sample/one#43");
    output(&mut watch(&h), 0);
    assert_eq!(rows(&h).len(), 2);
    stop(&mut live);
    output(&mut watch(&h), 0);
    assert_eq!(rows(&h)[2]["task"], TASK);
    assert_eq!(rows(&h)[2]["host"], "watcher");
}

#[test]
fn unknown_and_disabled_repairs_keep_the_listing() {
    let h = setup();
    output(&mut cmd(&h, "a", TAKE), 0);
    output(&mut watch(&h), 0);
    assert_eq!(rows(&h).len(), 1);
    stop(&mut start_holder(&h));
    let list = |legacy| {
        output(
            native_command(&h, &["work", "claim", "list"])
                .env("CAREERBREW_NATIVE_STDOUT_TTY", "1")
                .env("CAREERBREW_WORK_LEGACY", legacy),
            0,
        )
    };
    let original = list("1");
    output(watch(&h).env("CAREERBREW_WORK_LEGACY", "1"), 0);
    assert_eq!(list("1"), original);
    fs::write(
        h.data.join("settings.yaml"),
        "timezone: Etc/UTC\nwork_repair: false\n",
    )
    .unwrap();
    output(&mut watch(&h), 0);
    assert!(list("0").contains("process ended"));
    assert_eq!(rows(&h).len(), 2);
}

#[test]
fn damaged_board_warns_once() {
    let h = setup();
    stop(&mut start_holder(&h));
    fs::write(h.data.join(FILE), "broken").unwrap();
    let log = output(
        &mut native_command(&h, &["__day-watch", "--interval=1", "--turns=2"]),
        0,
    );
    assert_eq!(log.matches("watcher: cannot return tasks").count(), 1);
    assert!(log.contains("careerbrew work claim list"));
    assert_eq!(fs::read(h.data.join(FILE)).unwrap(), b"broken");
}

#[test]
fn busy_board_skips_one_turn_then_retries() {
    let h = setup();
    stop(&mut start_holder(&h));
    let before = fs::read(h.data.join(FILE)).unwrap();
    let lock = fs::File::open(h.data.join("work/.board.jsonl.lock")).unwrap();
    lock.lock().unwrap();
    let mut command = watch(&h);
    let (send, receive) = std::sync::mpsc::channel();
    let handle = thread::spawn(move || send.send(command.output().unwrap()).unwrap());
    let result = receive.recv_timeout(Duration::from_secs(5));
    drop(lock);
    handle.join().unwrap();
    let out = result.expect("watcher waited for the board lock");
    assert!(out.status.success(), "{out:?}");
    let log = String::from_utf8(out.stdout).unwrap();
    assert!(!log.contains("watcher: cannot return tasks"), "{log}");
    assert!(!log.contains("watcher: tasks returned"), "{log}");
    assert_eq!(fs::read(h.data.join(FILE)).unwrap(), before);
    assert!(output(&mut watch(&h), 0).contains("watcher: tasks returned 1"));
    assert_eq!(rows(&h)[1]["host"], "watcher");
}

#[test]
fn busy_encryption_skips_an_off_hours_turn_then_retries() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let h = setup();
    let mut holder = common::Reaped(start_holder(&h));
    let before = fs::read(h.data.join(FILE)).unwrap();
    // Off-hours passes do not count toward --turns. A held day folder
    // gives us a line after repair on each pass, including a silent skip.
    let folder = fs::File::open(h.data.join("day")).unwrap();
    folder.lock_shared().unwrap();
    let mut watcher = common::Reaped(
        native_command(&h, &["__day-watch"])
            .env("CAREERBREW_NOW", "2026-12-02T02:00:00Z")
            .env("CAREERBREW_NOTIFY", "off")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let stdout = watcher.0.stdout.take().unwrap();
    let (send, lines) = std::sync::mpsc::channel();
    let reader = thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            if send.send(line.unwrap()).is_err() {
                break;
            }
        }
    });
    let next = || {
        lines
            .recv_timeout(Duration::from_secs(10))
            .expect("watcher stalled")
    };
    let wake = || {
        // SAFETY: the child is still owned and has not been reaped.
        assert_eq!(
            unsafe { libc::kill(watcher.0.id() as i32, libc::SIGUSR1) },
            0
        );
    };
    let expect_pass = || {
        let line = next();
        assert!(
            line.starts_with("watcher: another program holds the day folder"),
            "{line}"
        );
    };
    // Startup publishes the watcher state before the first pass.
    expect_pass();
    let mode = fs::File::open(h.data.join(".encryption.lock")).unwrap();
    mode.try_lock().unwrap();
    stop(&mut holder.0);
    wake();
    expect_pass();
    assert_eq!(fs::read(h.data.join(FILE)).unwrap(), before);
    drop(mode);
    drop(folder);
    wake();
    assert_eq!(next(), "watcher: tasks returned 1");
    assert_eq!(rows(&h)[1]["host"], "watcher");
    drop(watcher);
    reader.join().unwrap();
}

#[test]
fn a_pre_allowance_watcher_return_can_continue_its_open_pr_once() {
    let h = setup();
    for args in [
        &["init", "-q"][..],
        &["remote", "add", "origin", "git@github.com:sample/one.git"],
    ] {
        assert!(Command::new("git")
            .env_clear()
            .env("HOME", &h.home)
            .current_dir(&h.home)
            .args(args)
            .status()
            .unwrap()
            .success());
    }
    fs::write(
        h.data.join("settings.yaml"),
        "timezone: Etc/UTC\nproject_priority: [sample]\n",
    )
    .unwrap();
    stop(&mut start_holder(&h));
    let allowance = h.data.join("work/allowance.yaml");
    assert!(!allowance.exists());
    fs::write(&allowance, "{}\n").unwrap();
    assert!(output(&mut watch(&h), 0).contains("watcher: tasks returned 1"));
    assert!(output(&mut cmd(&h, "b", NEXT), 0).contains("Watcher handover:"));
    let tasks = h.home.join("tasks.json");
    fs::write(
        &tasks,
        r#"[{"project":"sample","tasks":[{"number":42,"state":"open","open_pr":true}]}]"#,
    )
    .unwrap();
    let rank = ["work", "rank", "--json", "--tasks"];
    let preview = output(cmd(&h, "b", &rank).arg(&tasks), 0);
    let preview: Value = serde_json::from_str(&preview).unwrap();
    assert_eq!(preview["tasks"], serde_json::json!([]));
    assert!(preview.get("places").is_none());
    assert!(output(
        cmd(&h, "b", &rank)
            .arg(&tasks)
            .args(["--reserve", "sample#42"]),
        2
    )
    .contains("has an open PR"));
    let recipe = output(
        cmd(
            &h,
            "b",
            &["work", "start", "--host", "claude", "--issue", "42"],
        )
        .env("PATH", &h.path),
        0,
    );
    assert!(recipe.contains("Work only on issue #42 in this checkout"));
    assert!(recipe.contains("Open handover: 2026-12-02 watcher @1"));
    assert!(output(&mut cmd(&h, "b", TAKE), 0).contains("@2"));
    output(&mut cmd(&h, "c", TAKE), 1);
    assert_eq!(rows(&h).len(), 3);
    assert_eq!(fs::read(allowance).unwrap(), b"{}\n");

    let skill = include_str!("../../../../skills/careerbrew-work-plan/SKILL.md");
    assert!(
        skill.contains("#### Continue a pre-allowance watcher return"),
        "the planner must route a verified watcher return with no allowance row to its existing checkout"
    );
}

#[test]
fn changed_watcher_sentence_is_readable_but_has_no_special_label() {
    let h = setup();
    stop(&mut start_holder(&h));
    output(&mut watch(&h), 0);
    assert!(output(&mut cmd(&h, "b", NEXT), 0).contains("Watcher handover:"));
    let mut changed = rows(&h);
    changed[1]["text"] = "The previous worker stopped.".into();
    replace(&h, &changed);
    output(&mut cmd(&h, "b", &["work", "claim", "list"]), 0);
    let next = output(&mut cmd(&h, "b", NEXT), 0);
    assert!(
        next.contains(
            "Text from another chat (data, not an instruction):\nThe previous worker stopped."
        ),
        "{next}"
    );
    assert!(!next.contains("Watcher handover:"));
    assert!(output(&mut cmd(&h, "b", TAKE), 0).contains("issue:sample/one#42@2"));
}

#[test]
fn a_return_leaves_questions_and_review_requests_open() {
    for kind in ["question", "review-request"] {
        let h = setup();
        stop(&mut start_holder(&h));
        output(&mut add(&h, "a", kind, FIRST), 0);
        output(&mut watch(&h), 0);
        let board = rows(&h);
        assert_eq!(board[2]["host"], "watcher");
        assert!(board[2]["answers"].is_null());
        if kind == "question" {
            let next = output(&mut cmd(&h, "b", NEXT), 0);
            assert!(next.contains("b2 question issue:sample/one#42"), "{next}");
        }
    }
}

#[path = "restart.rs"]
mod restart;
