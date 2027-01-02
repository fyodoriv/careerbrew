use super::*;
use serde_json::json;
use std::os::unix::fs::PermissionsExt;

const FILE_NAME: &str = "work/restarts.jsonl";
#[path = "fixer.rs"]
mod fixer;

fn duplicate_log(h: &Home, age_seconds: u64, id: &str, mode: u32) {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1796234400);
    let projects = h.home.join(".claude/projects");
    fs::File::open(projects.join("sample/a.jsonl"))
        .unwrap()
        .set_modified(now - Duration::from_secs(12 * 60))
        .unwrap();
    let dir = projects.join("copy");
    fs::create_dir(&dir).unwrap();
    let copy = dir.join("a.jsonl");
    fs::write(&copy, json!({"sessionId":id,"cwd":h.home}).to_string()).unwrap();
    let file = fs::File::open(copy).unwrap();
    file.set_modified(now - Duration::from_secs(age_seconds))
        .unwrap();
    file.set_permissions(fs::Permissions::from_mode(mode))
        .unwrap();
}

#[test]
fn restart_uses_older_readable_copy() {
    let h = fixture("ready");
    duplicate_log(&h, 11 * 60, "a", 0o000);
    output(&mut turn(&h), 0);
    assert!(h.home.join("launches").exists(), "{}", list(&h));
}

#[test]
fn recent_unreadable_copy_blocks_restart() {
    let h = returned();
    duplicate_log(&h, 10, "a", 0o000);
    output(&mut turn(&h), 0);
    assert!(list(&h).contains("The old chat log changed recently."));
    assert!(!h.home.join("launches").exists());
}

#[test]
fn restart_skips_another_chats_folder() {
    for case in ["ready", "folder"] {
        let h = fixture(case);
        duplicate_log(&h, 11 * 60, "other", 0o600);
        output(&mut turn(&h), 0);
        assert_eq!(h.home.join("launches").exists(), case == "ready");
        if case == "folder" {
            assert!(list(&h).contains("The old chat has no verified folder."));
        }
    }
}

#[test]
fn newest_matching_folder_still_needs_the_right_project() {
    let h = fixture("ready");
    duplicate_log(&h, 11 * 60, "a", 0o600);
    output(&mut turn(&h), 0);
    assert!(list(&h).contains("The checkout does not match the project."));
    assert!(!h.home.join("launches").exists());
}

#[test]
fn confirmation_uses_older_copy_without_relaunching() {
    let h = fixture("confirm");
    output(&mut turn(&h), 0);
    assert!(reserved(&h));
    duplicate_log(&h, 11 * 60, "a", 0o000);
    fs::write(h.home.join("working"), "").unwrap();
    output(&mut turn(&h), 0);
    assert!(!reserved(&h));
    assert!(stored(&h, FILE_NAME).contains("Confirmed"));
    let launches = fs::read_to_string(h.home.join("launches")).unwrap();
    assert_eq!(launches.matches("launch\n").count(), 1);
}

#[test]
fn one_launch_per_turn_uses_the_previous_host() {
    let h = fixture("ready");
    let mut claims = rows(&h);
    claims[0]["host"] = "codex".into();
    let mut next = claims[0].clone();
    next["id"] = "b2".into();
    next["task"] = "issue:sample/one#43".into();
    claims.push(next);
    replace(&h, &claims);
    let log = h
        .home
        .join(".codex/sessions/2026/12/02/rollout-sample-a.jsonl");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(
        &log,
        json!({"type":"session_meta","payload":{"id":"a","cwd":h.home.join("one's checkout")}})
            .to_string(),
    )
    .unwrap();
    fs::File::open(log)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1796230000))
        .unwrap();
    output(&mut turn(&h), 0);
    let calls = fs::read_to_string(h.home.join("launches")).unwrap();
    assert_eq!(calls.matches("launch\n").count(), 1);
    assert!(calls.contains("--agent\ncodex\n"));
    assert!(list(&h).contains("Another restart used this turn."));
}

#[test]
fn recheck_return() {
    for (case, reason) in [
        ("live", "The old process is not proven gone."),
        ("newer", "A newer board entry follows the handover."),
    ] {
        let h = fixture("off");
        output(&mut turn(&h), 0);
        let mut board = rows(&h);
        if case == "live" {
            let mut child = worker(&h, "a2", "issue:sample/one#44");
            board[0]["process"] = rows(&h)[2]["process"].clone();
            replace(&h, &board);
            fs::write(
                h.data.join("settings.yaml"),
                "timezone: Etc/UTC\nwork_restart: true\n",
            )
            .unwrap();
            let out = turn(&h).output().unwrap();
            stop(&mut child);
            assert!(out.status.success());
        } else {
            output(&mut add(&h, "a", "fact", TASK), 0);
            fs::write(
                h.data.join("settings.yaml"),
                "timezone: Etc/UTC\nwork_restart: true\n",
            )
            .unwrap();
            output(&mut turn(&h), 0);
        }
        assert!(list(&h).contains(reason));
        assert!(!h.home.join("calls").exists());
    }
}

fn returned() -> Home {
    let h = fixture("off");
    output(&mut turn(&h), 0);
    fs::write(
        h.data.join("settings.yaml"),
        "timezone: Etc/UTC\nwork_restart: true\n",
    )
    .unwrap();
    h
}
fn journal(h: &Home, entries: &[Value]) {
    let key =
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), false)
            .unwrap();
    let text: String = entries.iter().map(|r| format!("{r}\n")).collect();
    fs::write(
        h.data.join(FILE_NAME),
        careerbrew_vault::seal(key.trim(), text.as_bytes()).unwrap(),
    )
    .unwrap();
}
#[test]
fn restart_skips_a_busy_board() {
    let h = returned();
    let lock = fs::File::open(h.data.join("work/.board.jsonl.lock")).unwrap();
    lock.lock().unwrap();
    let mut command = turn(&h);
    let (send, receive) = std::sync::mpsc::channel();
    let handle = std::thread::spawn(move || send.send(command.output().unwrap()).unwrap());
    let result = receive.recv_timeout(Duration::from_secs(5));
    drop(lock);
    handle.join().unwrap();
    assert!(result
        .expect("restart waited for the board lock")
        .status
        .success());
    assert!(!h.data.join(FILE_NAME).exists());
    output(&mut turn(&h), 0);
    assert!(h.home.join("launches").exists());
}

#[test]
fn one_confirmation_per_turn() {
    let h = returned();
    let mut board = rows(&h);
    for i in 0..2 {
        let mut row = board[i].clone();
        row["task"] = "issue:sample/one#43".into();
        row["id"] = format!("b{}", i + 3).into();
        board.push(row);
    }
    replace(&h, &board);
    let mut entries = vec![];
    for (index, day) in [(1, "2026-12-01"), (3, "2026-12-02")] {
        entries.push(json!({"index":index,"day":day,"state":"Pending"}));
        entries.push(json!({"index":index,"day":day,"state":{"Launched":"new"}}));
    }
    journal(&h, &entries);
    fs::write(h.home.join("working"), "").unwrap();
    for n in 1..=2 {
        output(&mut turn(&h), 0);
        assert_eq!(
            fs::read_to_string(h.home.join("calls")).unwrap(),
            "agent list\n".repeat(n)
        );
    }
    assert!(!h.home.join("launches").exists());
}

#[test]
fn older_reason_and_crash_gaps() {
    let h = returned();
    journal(
        &h,
        &[json!({"index":1,"day":"2026-12-02","state":{"Skip":"Old wording."}})],
    );
    output(&mut turn(&h), 0);
    assert!(h.home.join("launches").exists());
    for gap in ["before", "after", "expired"] {
        let h = returned();
        let pending = json!({"index":1,"day":"2026-11-29","handle":"next","state":"Pending"});
        let mut entries = vec![pending.clone()];
        if gap != "before" {
            fs::write(
                h.data.join("work/allowance.yaml"),
                json!({"one#42":{"handle":"next","reserved":"2026-11-29"}}).to_string(),
            )
            .unwrap();
        }
        if gap == "expired" {
            let mut launch = pending;
            launch["state"] = json!({"Launched":"new"});
            entries.push(launch);
        }
        journal(&h, &entries);
        output(&mut turn(&h), 0);
        assert!(list(&h).contains("unknown"));
        assert!(!h.home.join("calls").exists());
    }
}
#[test]
fn returned_is_separate_and_activity_is_rechecked() {
    for recent in [true, false] {
        let h = returned();
        let mut child = worker(&h, if recent { "a2" } else { "a" }, "issue:sample/one#43");
        if recent {
            fs::File::open(h.home.join(".claude/projects/sample/a.jsonl"))
                .unwrap()
                .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1796234390))
                .unwrap();
        }
        output(&mut turn(&h), 0);
        let plain = output(&mut cmd(&h, "a", &["work", "claim", "list"]), 0);
        let v: Value = serde_json::from_str(&list(&h)).unwrap();
        stop(&mut child);
        assert!(
            plain.contains("claims: 1 held\nreturned issues:\n"),
            "{plain}"
        );
        assert_eq!(v["claims"].as_array().unwrap().len(), 1);
        let reason = if recent {
            "The old chat log changed recently."
        } else {
            "The chat has a newer live process."
        };
        assert!(
            v["returned"][0]["restart"]
                .as_str()
                .unwrap()
                .contains(reason),
            "{v}"
        );
        assert!(!h.home.join("launches").exists());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn newer_chat_row_needs_a_proven_exit() {
    use std::os::unix::ffi::OsStrExt;
    for missing in [true, false] {
        let h = returned();
        // Linux reads the start from /proc/PID/stat as UTF-8. Give this live
        // stand-in an invalid UTF-8 name to make that evidence unreadable.
        let path = h.home.join(std::ffi::OsStr::from_bytes(b"worker-\xff"));
        std::os::unix::fs::symlink("/bin/sleep", &path).unwrap();
        let mut child = Command::new(path).arg("60").spawn().unwrap();
        let mut board = rows(&h);
        let mut next = board[0].clone();
        next["task"] = "issue:sample/one#43".into();
        next["id"] = "b3".into();
        next["process"] = if missing {
            Value::Null
        } else {
            json!({"pid":child.id(),"started_at":"unreadable"})
        };
        board.push(next);
        replace(&h, &board);
        output(&mut turn(&h), 0);
        stop(&mut child);
        assert!(list(&h).contains("A newer process for this chat is not proven gone."));
        assert!(!h.home.join("launches").exists());
    }
}

#[test]
fn a_fast_finish_confirms_the_saved_place() {
    for case in ["confirm", "crash", "mismatch"] {
        let h = fixture("confirm");
        output(&mut turn(&h), 0);
        assert!(reserved(&h));
        if case != "confirm" {
            let text = stored(&h, FILE_NAME);
            let mut pending: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
            assert_eq!(pending["state"], "Pending");
            if case == "mismatch" {
                pending["handle"] = "stale".into();
            }
            journal(&h, &[pending]);
        }
        output(&mut cmd(&h, "b", TAKE), 0);
        output(cmd(&h, "b", &RELEASE[..5]).arg("issue:sample/one#42@2"), 0);
        let before = fs::read(h.data.join(FILE_NAME)).unwrap();
        output(&mut turn(&h), 0);
        assert_eq!(reserved(&h), case == "mismatch");
        if case == "mismatch" {
            assert_eq!(before, fs::read(h.data.join(FILE_NAME)).unwrap());
        } else {
            assert!(stored(&h, "work/allowance.yaml").contains("started"));
            assert!(stored(&h, FILE_NAME).contains("Confirmed"));
            assert!(!list(&h).contains("Cannot read"));
        }
    }
}

fn two_waiting() -> Home {
    let h = fixture("closed");
    let mut board = rows(&h);
    let mut next = board[0].clone();
    next["task"] = "issue:sample/one#43".into();
    next["id"] = "b2".into();
    board.push(next);
    replace(&h, &board);
    h
}

#[test]
fn unchanged_reasons_keep_the_exact_journal() {
    let h = two_waiting();
    output(&mut turn(&h), 0);
    let before = fs::read(h.data.join(FILE_NAME)).unwrap();
    assert_eq!(list(&h).matches("The issue is not open.").count(), 2);
    for _ in 0..2 {
        output(&mut turn(&h), 0);
        assert_eq!(before, fs::read(h.data.join(FILE_NAME)).unwrap());
    }
}

#[test]
fn first_check_exhausts_the_turn() {
    let h = two_waiting();
    fs::write(h.home.join("case"), "slow").unwrap();
    let mut watcher = turn(&h)
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let start = std::time::Instant::now();
    while !h.home.join("checked").exists() {
        assert!(start.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(10));
    }
    // Suspend just the synthetic child inside its first GitHub check.
    // Its monotonic deadline expires before it can check a second issue.
    let signal = |name: &str| {
        Command::new("kill")
            .arg(name)
            .arg(watcher.id().to_string())
            .status()
            .unwrap()
            .success()
    };
    assert!(signal("-STOP"));
    std::thread::sleep(Duration::from_secs(31));
    assert!(signal("-CONT"));
    assert!(watcher.wait().unwrap().success());
    assert_eq!(fs::read_to_string(h.home.join("checked")).unwrap(), "42\n");
    let claims: Value = serde_json::from_str(&list(&h)).unwrap();
    assert_eq!(
        claims["returned"][0]["restart"],
        "not restarted. This turn ran out of time. A later turn tries again."
    );
    assert!(!claims.to_string().contains("Another restart"));
    fs::write(h.home.join("case"), "ready").unwrap();
    output(&mut turn(&h), 0);
    assert!(fs::read_to_string(h.home.join("launches"))
        .unwrap()
        .contains("#43 first."));
}

#[test]
fn slow_checks_resume_with_oldest_unchecked_issue() {
    let h = fixture("slow");
    let mut claims = rows(&h);
    for n in 43..52 {
        let mut row = claims[0].clone();
        row["id"] = format!("b{}", claims.len() + 1).into();
        row["task"] = format!("issue:sample/one#{n}").into();
        claims.push(row);
    }
    replace(&h, &claims);
    output(&mut turn(&h), 0);
    let seen = fs::read_to_string(h.home.join("checked")).unwrap();
    assert!((1..10).contains(&seen.lines().count()));
    let checked = stored(&h, FILE_NAME).lines().count();
    assert_eq!(checked, seen.lines().count());
    fs::write(h.home.join("case"), "ready").unwrap();
    output(&mut turn(&h), 0);
    let launch = fs::read_to_string(h.home.join("launches")).unwrap();
    assert!(
        launch.contains(&format!("#{} first.", 42 + checked)),
        "{launch} {seen}"
    );
}
#[test]
fn successful_restart_needs_a_later_finish() {
    let h = fixture("ready");
    output(&mut turn(&h), 0);
    fs::create_dir_all(h.data.join("work/measure")).unwrap();
    fs::write(h.data.join("work/measure/merges.json"),json!([{"step":6,"day":"2026-12-01","inside":true,"commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","merged_at":1796126400}]).to_string()).unwrap();
    let measure = || {
        let mut c = native_command(&h, &["work", "measure", "--step", "6", "--json"]);
        c.env("CAREERBREW_NOW", "2026-12-02T18:00:00Z");
        serde_json::from_str::<Value>(&output(&mut c, 0)).unwrap()
    };
    let report = measure();
    assert_eq!(report["restarts"], 1);
    assert_eq!(report["restarts_ok"], 0);
    output(&mut cmd(&h, "b", TAKE), 0);
    output(cmd(&h, "b", &RELEASE[..5]).arg("issue:sample/one#42@2"), 0);
    assert_eq!(measure()["restarts_ok"], 1);
}
fn fixture(case: &str) -> Home {
    let h = setup();
    stop(&mut start_holder(&h));
    fs::write(h.data.join("day/plan-2026-12-02.json"), "{}").unwrap();
    let folder = h.home.join("one's checkout");
    fs::create_dir(&folder).unwrap();
    for args in [
        vec!["init", "-q"],
        vec![
            "remote",
            "add",
            "origin",
            if case == "remote" {
                "git@github.com:sample/two.git"
            } else {
                "git@github.com:sample/one.git"
            },
        ],
    ] {
        assert!(Command::new("git")
            .current_dir(&folder)
            .args(args)
            .status()
            .unwrap()
            .success());
    }
    let alias = h.home.join("alias");
    std::os::unix::fs::symlink(&folder, &alias).unwrap();
    let log = h.home.join(".claude/projects/sample/a.jsonl");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(
        &log,
        if case == "folder" {
            "{}".to_string()
        } else {
            json!({"sessionId":"a","cwd":alias}).to_string()
        },
    )
    .unwrap();
    fs::File::open(log)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1796230000))
        .unwrap();
    if case != "off" {
        fs::write(
            h.data.join("settings.yaml"),
            "timezone: Etc/UTC\nwork_restart: true\n",
        )
        .unwrap();
    }
    if case == "corporate" {
        fs::write(h.data.join("machine.yaml"), "role: corporate\n").unwrap();
    }
    if case == "damage" {
        fs::write(h.data.join(FILE_NAME), "broken").unwrap();
    }
    if matches!(
        case,
        "failed" | "empty" | "text" | "operation" | "timeout" | "place" | "confirm"
    ) {
        let mut row = json!({"handle":"first","kind":"goal","started":"2026-12-01","emergency":false,"rebuild":false});
        if case == "place" {
            row["reserved"] = "2026-12-02".into();
        }
        fs::write(
            h.data.join("work/allowance.yaml"),
            json!({"one#42":row}).to_string(),
        )
        .unwrap();
    }
    fs::write(h.home.join("case"), case).unwrap();
    for tool in ["orca", "gh"] {
        let file = h.home.join(tool);
        fs::write(&file,r#"#!/bin/sh
set -eu
cd "$HOME"
echo "$1 $2" >> calls
if test "$(cat case):$1:${3-}" = closed-43:issue:43; then
 echo '{"state":"CLOSED","labels":[],"assignees":[]}'
 exit 0
fi
case "$(cat case):$1 $2" in
 slow:issue*) echo "$3" >> checked; sleep 4; echo '{"state":"CLOSED"}' ;;
 pair:issue*) touch entered; for i in $(seq 1 300); do test ! -f done || break; sleep .01; done; echo '{"state":"OPEN","labels":[],"assignees":[]}' ;;
 blank:issue*) echo '{"state":"OPEN","labels":[{"name":""}],"assignees":[]}' ;;
 closed:issue*) echo '{"state":"CLOSED","labels":[],"assignees":[]}' ;;
 blocked:issue*) echo '{"state":"OPEN","labels":[{"name":"blocked"}],"assignees":[]}' ;;
 assigned:issue*) echo '{"state":"OPEN","labels":[],"assignees":[{"login":"other"}]}' ;;
 *:api*) echo '{"login":"sample"}' ;;
 *:issue*) echo '{"state":"OPEN","labels":[],"assignees":[]}' ;;
 quota:account*) echo '{"ok":true,"result":{"rateLimits":{"claude":{"status":"ok","weekly":{"usedPercent":90}}}}}' ;;
 unreadable:account*) echo '{}' ;;
 *:account*) echo '{"ok":true,"result":{"rateLimits":{"claude":{"status":"ok","weekly":{"usedPercent":89}},"codex":{"status":"ok","weekly":{"usedPercent":51}}}}}' ;;
 *:agent\ list)
 if test -f working || test "$(cat case)" = busy; then
 echo '{"ok":true,"result":{"truncated":false,"agents":[{"state":"working","agent":"claude","orcaSessionId":"new"}]}}'
 else echo '{"ok":true,"result":{"truncated":false,"agents":[]}}'; fi ;;
 *:agent\ launch)
 printf '%s\n' "$@" >> launches
 case "$(cat case)" in
 silent) exit 0 ;;
 failed) echo '{"ok":false}' ;;
 text) echo unreadable ;;
 operation) echo '{"ok":false,"error":{"retry":{"operationId":"op"}}}' ;;
 empty) echo '{}' ;;
 timeout) exec sleep 25 ;;
 *) echo '{"ok":true,"result":{"outcome":{"sessionId":"new"}}}' ;;
 esac ;;
 *) exit 2 ;;
esac
"#).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
    }
    h
}
fn turn(h: &Home) -> Command {
    let mut c = watch(h);
    c.env("PATH", format!("{}:/usr/bin:/bin", h.home.display()));
    c
}
fn list(h: &Home) -> String {
    output(
        cmd(h, "a", &["work", "claim", "list", "--json"])
            .env("CAREERBREW_NOW", "2026-12-02T18:00:00Z"),
        0,
    )
}

#[test]
fn simultaneous_returns() {
    for _ in 0..20 {
        let h = fixture("pair");
        let start = || {
            turn(&h)
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        };
        let first = start();
        let began = std::time::Instant::now();
        while !h.home.join("entered").exists() {
            assert!(began.elapsed() < Duration::from_secs(8));
            std::thread::sleep(Duration::from_millis(10));
        }
        // Give each test watcher its own loop lock but share the journal.
        fs::rename(h.data.join("day/watch.lock"), h.home.join("first.lock")).unwrap();
        let second = start().wait_with_output().unwrap();
        fs::write(h.home.join("done"), "").unwrap();
        assert!(second.status.success(), "{second:?}");
        assert!(first.wait_with_output().unwrap().status.success());
        assert!(h.home.join("launches").exists());
        output(&mut turn(&h), 0);
        assert_eq!(fs::read_to_string(h.home.join("launches")).unwrap(),format!("agent\nlaunch\n--surface\nchat\n--agent\nclaude\n--worktree\npath:{}/one's checkout\n--prompt\nRun careerbrew work claim take --session chat issue:sample/one#42 first. Stop if another chat holds it. Then read the newest handover on the issue, git status and the open pull request. Work only on this issue.\n--json\n",h.home.canonicalize().unwrap().display()));
        assert!(!h.data.join("work/allowance.yaml").exists());
    }
}
#[test]
fn refuses_missing_facts() {
    for (case, reason) in [
        ("off", "Restarts are off."),
        ("corporate", "A personal machine is required."),
        ("folder", "The old chat has no verified folder."),
        ("remote", "The checkout does not match the project."),
        ("busy", "An agent is working in the folder."),
        ("closed", "The issue is not open."),
        ("blocked", "The issue is blocked."),
        ("assigned", "Someone else holds the issue."),
        ("quota", "Weekly usage reached 90 percent."),
        ("unreadable", "Weekly usage is unreadable."),
        ("place", "The place is unavailable."),
        ("damage", "Cannot read work/restarts.jsonl."),
    ] {
        let h = fixture(case);
        output(&mut turn(&h), 0);
        let result = list(&h);
        assert!(result.contains(reason), "{case}: {result}");
        assert!(!h.home.join("launches").exists());
        if matches!(case, "off" | "corporate" | "damage") {
            assert!(!h.home.join("calls").exists());
        }
        if case == "off" {
            assert!(!h.data.join("work/fixers.jsonl").exists());
            assert!(!h.data.join(FILE_NAME).exists());
        }
        if case == "damage" {
            assert_eq!(
                fs::read_to_string(h.data.join(FILE_NAME)).unwrap(),
                "broken"
            );
        }
    }
}
fn reserved(h: &Home) -> bool {
    stored(h, "work/allowance.yaml").contains("reserved")
}
fn stored(h: &Home, file: &str) -> String {
    let p = h.data.join(file);
    let key =
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), false)
            .unwrap();
    let keys = |_: bool| Ok(key.trim().to_owned());
    let store = careerbrew_vault::store::Store::new(&h.data, true, &keys);
    store.read_text_nofollow(&p, false).unwrap()
}
#[test]
fn launch_result() {
    for (case, word) in [
        ("failed", "Orca refused the launch."),
        ("timeout", "unknown"),
        ("empty", "unknown"),
        ("text", "unknown"),
        ("operation", "unknown"),
        ("confirm", "restarted"),
    ] {
        let h = fixture(case);
        output(&mut turn(&h), 0);
        assert_eq!(reserved(&h), case != "failed");
        fs::write(h.home.join("working"), "").unwrap();
        output(&mut turn(&h), 0);
        assert_eq!(reserved(&h), word == "unknown");
        assert!(list(&h).contains(word));
        assert_eq!(
            fs::read_to_string(h.home.join("launches"))
                .unwrap()
                .matches("launch\n")
                .count(),
            1
        );
    }
}

#[test]
fn restart_limits() {
    for (n, reason) in [
        (2, "Two restarts already attempted for this issue."),
        (4, "Four restarts already attempted today."),
    ] {
        let h = fixture("limits");
        let claim = rows(&h).remove(0);
        let mut board = vec![];
        for i in 0..=n {
            let mut row = claim.clone();
            if n == 4 && i < n {
                row["task"] = format!("issue:sample/one#{}", i + 1).into();
            }
            if n == 2 {
                row["number"] = json!(i + 1);
            }
            row["id"] = format!("b{}", board.len() + 1).into();
            board.push(row);
            replace(&h, &board);
            output(&mut turn(&h), 0);
            board = rows(&h);
        }
        assert!(list(&h).contains(reason));
        assert_eq!(
            fs::read_to_string(h.home.join("launches"))
                .unwrap()
                .matches("launch\n")
                .count(),
            n
        );
    }
}
