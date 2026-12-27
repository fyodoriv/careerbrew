//! Pinned suggestions when the interval bypasses an invalid work start.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use serde_json::{json, Value};
use std::{fs, process::Command};

const PLAN: &str = "day/plan-2026-12-03.json";

fn turn(h: &Home, mut cmd: Command) -> Value {
    base(&mut cmd, h);
    let plan = fs::read(h.data.join(PLAN)).unwrap();
    let out = cmd
        .env("CAREERBREW_NATIVE", "off")
        .env("CAREERBREW_NOTIFY", "off")
        .output()
        .unwrap();
    assert_eq!(fs::read(h.data.join(PLAN)).unwrap(), plan);
    let state: Value =
        serde_json::from_slice(&fs::read(h.data.join("day/watch.json")).unwrap()).unwrap();
    let rows = fs::read_to_string(h.data.join("day/suggestions.jsonl")).unwrap_or_default();
    let suggestions: Vec<Value> = rows
        .lines()
        .map(|row| serde_json::from_str(row).unwrap())
        .collect();
    json!({
        "code": out.status.code(),
        "stdout": String::from_utf8(out.stdout).unwrap(),
        "stderr": String::from_utf8(out.stderr).unwrap(),
        "last": state["last_suggestion"],
        "planned": state["last_plan_day"],
        "suggestions": suggestions,
    })
}

#[test]
fn an_interval_uses_the_saved_order_and_the_remaining_time() {
    for now in ["2026-12-03T09:00:00", "2026-12-03T17:15:00"] {
        strict_here(now);
        let mut h = oracle::prepare_setup(&Setup {
            id: "interval-saved-task",
            cli: &[],
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\nwork_start: 9am\nwork_end: '17:30'\n"),
                ("day/watch.json", r#"{"state":"on"}"#),
                ("work/tasks.yaml", "tasks:\n- {id: t2, title: Test the parser, status: open, est: 1, impact: 5, source: user}\n- {id: t1, title: Check the parser, status: open, est: 1, impact: 1, source: user}\n"),
                (PLAN, r#"{"schedule":[{"task":"t1","start":"09:00","end":"10:00","reason":"scheduled"}],"meetings":[]}"#),
            ],
        });
        native_checkout(&mut h);
        let args = ["-m", "careerbrew.day.watch", "--turn", "--interval=1"];
        let saved = oracle::answer(&oracle::next_case(), oracle::start(&h, &args), || {
            restore(&h);
            let mut cmd = Command::new(repo().join(".venv/bin/python"));
            cmd.args(args);
            turn(&h, cmd)
        });
        assert_eq!(saved["code"], 0, "{saved}");
        assert!(saved["planned"].is_null());
        if now.contains("T09:") {
            assert_eq!(saved["last"], "task:t1");
            assert_eq!(saved["suggestions"][0]["task"], "t1");
        } else {
            assert!(saved["last"].is_null());
            assert_eq!(saved["suggestions"], json!([]));
        }
    }
}
