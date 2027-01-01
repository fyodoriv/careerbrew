use super::*;
use serde_json::json;
use std::os::unix::fs::PermissionsExt;

const FILE_NAME: &str = "work/restarts.jsonl";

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
    let log = h.home.join(".claude/projects/sample/a.jsonl");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    fs::write(
        &log,
        if case == "folder" {
            "{}".to_string()
        } else {
            json!({"sessionId":"a","cwd":folder}).to_string()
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
    if matches!(case, "failed" | "timeout" | "place" | "confirm") {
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
case "$(cat case):$1 $2" in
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
 failed) echo '{}' ;;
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
        let h = fixture("ready");
        let start = || {
            turn(&h)
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        };
        let pair = [start(), start()];
        for child in pair {
            let out = child.wait_with_output().unwrap();
            assert!(
                out.status.success()
                    || String::from_utf8_lossy(&out.stdout)
                        .contains("another watcher is already running"),
                "{out:?}"
            );
        }
        assert!(h.home.join("launches").exists());
        output(&mut turn(&h), 0);
        assert_eq!(fs::read_to_string(h.home.join("launches")).unwrap(),format!("agent\nlaunch\n--agent\nclaude\n--worktree\npath:{}/one's checkout\n--prompt\nTake the claim for sample/one#42 first. Stop if another chat holds it. Then read the newest handover on the issue, git status and the open pull request. Work only on this issue.\n--json\n",h.home.display()));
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
    let p = h.data.join("work/allowance.yaml");
    let key =
        careerbrew_vault::synthetic::key_for_data(&h.data, std::path::Path::new(&h.key), false)
            .unwrap();
    let keys = |_: bool| Ok(key.trim().to_owned());
    let store = careerbrew_vault::store::Store::new(&h.data, true, &keys);
    store
        .read_text_nofollow(&p, false)
        .unwrap()
        .contains("reserved")
}
#[test]
fn launch_result() {
    for (case, word) in [
        ("failed", "Orca refused the launch."),
        ("timeout", "unknown"),
        ("confirm", "restarted"),
    ] {
        let h = fixture(case);
        output(&mut turn(&h), 0);
        assert_eq!(reserved(&h), case != "failed");
        fs::write(h.home.join("working"), "").unwrap();
        output(&mut turn(&h), 0);
        assert_eq!(reserved(&h), case == "timeout");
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
