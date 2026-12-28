//! The day commands on a day when the clock changes answer as on any other
//! day, and the plan has no block in the hour that does not exist (#3059).
//! Synthetic data.

use std::{fs, path::Path, process::Command};

/// The clock-change days: the zone, the day, a normal day a week before, a
/// time inside the changed hour, and whether the clock skips that hour.
const DAYS: &[(&str, &str, &str, &str, bool)] = &[
    (
        "Europe/Paris",
        "2026-10-25",
        "2026-10-18",
        "02:30:00",
        false,
    ),
    ("Europe/Paris", "2027-03-28", "2027-03-21", "02:30:00", true),
    (
        "America/Toronto",
        "2027-03-14",
        "2027-03-07",
        "02:30:00",
        true,
    ),
    (
        "America/Toronto",
        "2027-11-07",
        "2027-10-31",
        "01:30:00",
        false,
    ),
];

/// The day commands that `step_sealed_day.rs` runs, and `day wrap`.
const COMMANDS: &[&[&str]] = &[
    &["day", "check"],
    &["day", "check", "--json"],
    &["day", "update", "/careerbrew", "--status", "running"],
    &["day", "next"],
    &["day", "render"],
    &["day", "plan"],
    &["day", "question", "add", "/careerbrew", "q"],
    &["day", "history"],
    &["day", "inbox"],
    &["day", "pm-grade"],
    &["day", "send"],
    &["day", "wrap", "--at", "04:45"],
];

/// The exit code and the printed text of one command in a new home, whose
/// work hours cover the changed hour.
fn run(zone: &str, pin: &str, args: &[&str]) -> (Option<i32>, String) {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().canonicalize().unwrap();
    let root = home.join("data");
    fs::create_dir_all(root.join("work")).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    let settings = format!(
        "timezone: {zone}\nrun_pages: false\nwork_days: [0, 1, 2, 3, 4, 5, 6]\n\
         work_start: '00:00'\nwork_end: '05:00'\n"
    );
    fs::write(root.join("settings.yaml"), settings).unwrap();
    let mut tasks = String::from("tasks:\n");
    for n in 1..=8 {
        tasks.push_str(&format!(
            "- id: t00{n}\n  title: Synthetic {n}\n  impact: 3\n  urgency: 3\n  estimate_h: 0.5\n"
        ));
    }
    fs::write(root.join("work/tasks.yaml"), tasks).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(args)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home)
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&root),
        )
        .env("CAREERBREW_KEY_FILE", home.join("synthetic.key"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_NOW", pin)
        .env("DO_NOT_TRACK", "1")
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn the_day_commands_answer_on_a_clock_change_day_as_on_any_other_day() {
    let mut wrong = Vec::new();
    for &(zone, day, plain, inside, _) in DAYS {
        for time in ["00:30:00", inside, "04:30:00"] {
            for args in COMMANDS {
                let (normal, _) = run(zone, &format!("{plain}T{time}"), args);
                let (changed, text) = run(zone, &format!("{day}T{time}"), args);
                if changed != normal || changed == Some(64) {
                    wrong.push(format!(
                        "{zone} {day}T{time} {args:?}: {changed:?}, normal day {normal:?} {text}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The (start, end, task) of each block that `day plan` printed.
fn blocks(text: &str) -> Vec<(String, String, String)> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let (start, end) = words.next()?.split_once('-')?;
            (start.len() == 5 && end.len() == 5)
                .then(|| Some((start.into(), end.into(), words.next()?.into())))?
        })
        .collect()
}

#[test]
fn the_plan_has_no_block_in_a_missing_hour_and_no_double_block() {
    for &(zone, day, _, _, skipped) in DAYS {
        let (code, text) = run(zone, &format!("{day}T00:30:00"), &["day", "plan"]);
        assert_eq!(code, Some(0), "{zone} {day}: {text}");
        let blocks = blocks(&text);
        assert!(
            blocks.iter().any(|block| block.1.as_str() > "03:00"),
            "{zone} {day}: {text}"
        );
        for pair in blocks.windows(2) {
            assert!(pair[0].1 <= pair[1].0, "{zone} {day}: {text}");
        }
        let tasks: std::collections::BTreeSet<_> = blocks.iter().map(|b| &b.2).collect();
        assert_eq!(tasks.len(), blocks.len(), "{zone} {day}: {text}");
        let crosses = blocks
            .iter()
            .any(|b| b.0.as_str() < "03:00" && b.1.as_str() > "02:00");
        assert!(!(skipped && crosses), "{zone} {day}: {text}");
    }
}
