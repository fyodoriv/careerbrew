//! The interval turn can use a saved schedule even when planning fails.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use serde_json::{json, Value};
use std::{fs, process::Command};

#[test]
fn an_invalid_start_has_no_python_diagnostic_before_a_saved_suggestion() {
    strict("2026-12-03T09:00:00");
    let h = oracle::prepare_setup(&Setup {
        id: "interval-saved-task",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nwork_start: 9am\nwork_end: '17:30'\n"),
            ("day/watch.json", r#"{"state":"on"}"#),
            ("work/tasks.yaml", "tasks:\n- id: t1\n  title: Check the parser\n  status: open\n  est: 1\n  source: user\n"),
            ("day/plan-2026-12-03.json", r#"{"schedule":[{"task":"t1","start":"09:00","end":"10:00","reason":"scheduled"}],"meetings":[]}"#),
        ],
    });
    let args = ["-m", "careerbrew.day.watch", "--turn", "--interval=1"];
    let saved = oracle::answer(&oracle::next_case(), oracle::start(&h, &args), || {
        restore(&h);
        let mut cmd = Command::new(repo().join(".venv/bin/python"));
        base(&mut cmd, &h);
        let out = cmd
            .args(args)
            .env("CAREERBREW_NATIVE", "off")
            .env("CAREERBREW_NOTIFY", "off")
            .output()
            .unwrap();
        let read =
            |rel| serde_json::from_slice::<Value>(&fs::read(h.data.join(rel)).unwrap()).unwrap();
        json!({
            "code": out.status.code(),
            "stdout": String::from_utf8(out.stdout).unwrap(),
            "stderr": String::from_utf8(out.stderr).unwrap(),
            "last": read("day/watch.json")["last_suggestion"],
            "suggestion": read("day/suggestions.jsonl"),
        })
    });
    assert_eq!(saved["code"], 0, "{saved}");
    assert_eq!(saved["stderr"], "", "{saved}");
    assert_eq!(saved["stdout"], "", "{saved}");
    assert_eq!(saved["last"], "task:t1");
    assert_eq!(saved["suggestion"]["task"], "t1");

    // Python swallowed the plan error. The damage rule stops the turn
    // before the saved suggestion or any other file can change.
    restore(&h);
    assert_damage(&h, &["__day-watch", "--interval=1", "--turns=1"],
        "error: settings.yaml, line 2: work_start is not a time (fix: set work_start to a quoted time such as '09:00'). Nothing was changed.");
}
