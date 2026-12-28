//! `day next` with a saved plan: a task due today, added after the plan was
//! saved, becomes the next step only when it fits and ranks higher. The
//! expected lines are what Python prints for the same homes (ported from
//! `tests/unit/test_issue_812.py`, #303).
use std::process::Command;

const OLD: &str = "tasks:
- id: t001
  title: Refactor a synthetic module
  impact: 3
  urgency: 3
  estimate_h: 2
  status: open
";

const PLAN: &str = r#"{"calendar_connected": false, "calendar_errors": [], "calibration": 1.0, "day": "2026-10-19", "focus_minutes": 408, "free_minutes": 510, "meetings": [], "schedule": [{"carry_over": false, "end": "2026-10-19T11:00+00:00", "reason": "closes promotion gap ; impact 3", "start": "2026-10-19T09:00+00:00", "task": "t001", "title": "Refactor a synthetic module"}], "unplaced": []}"#;

/// The added task as (due day, hours, impact and urgency, source), then
/// whether it takes over. Estimates run 1.6 times long, so 3.5 hours do not
/// fit, and an agent's task waits for acceptance.
const CASES: &[(&str, &str, u8, &str, bool)] = &[
    ("2026-10-19", "0.5", 5, "user", true),
    ("2026-10-18", "0.5", 5, "user", true),
    ("2026-10-20", "0.5", 5, "user", false),
    ("2026-10-19", "3.5", 5, "user", false),
    ("2026-10-19", "3", 1, "user", false),
    ("2026-10-19", "0.5", 5, "agent", false),
];

#[test]
fn only_an_eligible_due_task_overtakes_the_saved_plan() {
    for &(due, hours, rank, source, takes_over) in CASES {
        let status = if source == "user" { "open" } else { "proposed" };
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let data = base.join("data");
        std::fs::create_dir_all(data.join("work")).unwrap();
        std::fs::create_dir_all(data.join("day")).unwrap();
        let added = format!(
            "- id: t002\n  title: Send a synthetic thank-you\n  impact: {rank}\n  urgency: {rank}\n  estimate_h: {hours}\n  due: '{due}'\n  status: {status}\n  source: {source}\n"
        );
        for (name, body) in [
            (".plaintext", String::new()),
            ("work/tasks.yaml", format!("{OLD}{added}")),
            (
                "metrics.jsonl",
                "{\"metric\": \"estimate_ratio\", \"value\": 1.6}\n".to_owned(),
            ),
            ("day/plan-2026-10-19.json", PLAN.to_owned()),
        ] {
            std::fs::write(data.join(name), body).unwrap();
        }
        let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .args(["day", "next"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &base)
            .env("TZ", "UTC")
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&data),
            )
            .env("CAREERBREW_KEY_FILE", base.join("backup.key"))
            .env("CAREERBREW_NOW", "2026-10-19T12:00:00+00:00")
            .env("CAREERBREW_ENCRYPT", "off")
            .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
            .env("DO_NOT_TRACK", "1")
            .output()
            .unwrap();
        let want = if takes_over {
            format!("next: Work on t002 now (330 min free).\nwhy: due {due}; impact 5\n")
        } else {
            // #816 repairs the empty reason in the saved Python plan.
            "next: Work on t001 now (330 min free).\nwhy: closes promotion gap quality; impact 3\n"
                .into()
        };
        assert_eq!(
            out.status.code(),
            Some(0),
            "{due} {hours} {source}: {out:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            want,
            "{due} {hours} {source}"
        );
    }
}

/// `machine set` writes `machine.yaml`, so `day next` plans a home that holds it
/// (#2251). A file that is no mapping still goes to Python, and nothing is saved.
#[test]
fn a_damaged_machine_file_gets_no_plan() {
    for (machine, served) in [
        ("role: personal\n", true),
        ("role: [\n", false),
        ("- personal\n", false),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let data = base.join("data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join(".plaintext"), "").unwrap();
        std::fs::write(data.join("machine.yaml"), machine).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .args(["day", "next"])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &base)
            .env("TZ", "UTC")
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&data),
            )
            .env("CAREERBREW_KEY_FILE", base.join("backup.key"))
            .env("CAREERBREW_NOW", "2026-10-19T10:00:00")
            .env("CAREERBREW_EVENTS", "off")
            .output()
            .unwrap();
        let code = if served { 0 } else { 64 };
        assert_eq!(out.status.code(), Some(code), "{machine:?}: {out:?}");
        assert_eq!(
            data.join("day/plan-2026-10-19.json").exists(),
            served,
            "{machine:?}"
        );
    }
}
