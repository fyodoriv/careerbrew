//! `day plan` follows the phase of the saved job-switch plan (#1595): before
//! the first application week, study comes first and no block applies.
use std::{fs, path::Path, process::Command};

/// The goal blocks of `day plan --date`, in order.
fn goal_blocks(home: &Path, root: &Path, date: &str) -> Vec<String> {
    let output = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .env_clear()
        .env("HOME", home)
        .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root))
        .env("CAREERBREW_KEY_FILE", home.join("keys/backup.key"))
        .env("CAREERBREW_NOW", "2026-12-28T09:00:00")
        .env("CAREERBREW_EVENTS", "off")
        .env("DO_NOT_TRACK", "1")
        .env("PATH", home.join("empty-bin"))
        .args(["day", "plan", "--date", date])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(0), "{date}: {text}");
    text.split_whitespace()
        .filter(|word| word.starts_with("goal:"))
        .map(str::to_owned)
        .collect()
}

const PLAN: &str = r#"{"version": 1, "weeks": [
  {"week": 1, "date": "2027-01-04", "stage": "Study", "hours": 5},
  {"week": 2, "date": "2027-01-18", "stage": "Warm-up", "hours": 5},
  {"week": 3, "date": "2027-01-25", "stage": "Top pick", "hours": 5}
]}"#;

#[test]
fn study_comes_first_until_the_first_application_week() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("records");
    fs::create_dir_all(root.join("out/reports")).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    fs::write(root.join("settings.yaml"), "run_pages: false\n").unwrap();
    fs::write(
        root.join("goals.yaml"),
        "queue:\n- {id: new-job, kind: job-search, title: New job, date: '2027-06-01'}\n",
    )
    .unwrap();
    let applies = ["goal:applications", "goal:exercise", "goal:cards"];
    let studies = ["goal:exercise", "goal:cards"];
    let dates = ["2027-01-05", "2027-01-18", "2027-01-26"];
    // Without a saved plan, the order does not change.
    for date in dates {
        assert_eq!(goal_blocks(&home, &root, date), applies, "no plan, {date}");
    }
    fs::write(root.join("out/reports/job-switch-2026-12-01.json"), PLAN).unwrap();
    for (date, blocks) in dates.into_iter().zip([&studies[..], &applies, &applies]) {
        assert_eq!(goal_blocks(&home, &root, date), blocks, "{date}");
    }
    // A newer file with companies only keeps the older plan's weeks.
    fs::write(
        root.join("out/reports/job-switch-2026-12-20.json"),
        r#"{"version": 1, "companies": []}"#,
    )
    .unwrap();
    assert_eq!(goal_blocks(&home, &root, dates[0]), studies);
}
