//! Hints of the daily update draft that read saved records (#44). One test
//! owns this binary's environment.
use careerbrew_day::{pm_checks::Check, pm_hints};
use serde_json::json;
use std::{env, fs, path::Path, path::PathBuf};

const DAY: &str = "2026-10-21";

/// A new plaintext data root under `home`, made the current one.
fn root_in(home: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = home.join(name);
    for (file, text) in files.iter().chain(&[(".plaintext", "")]) {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    env::set_var("CAREERBREW_HOME", &root);
    root
}

fn board(saved_at: &str) -> String {
    let row = |title: &str, owner: &str, project: &str, status: &str, keys: &[&str]| {
        json!({"title": title, "owner": owner, "project": project, "status": status, "keys": keys,
               "repos": [], "aliases": [], "url": "", "mine": false})
    };
    json!({"saved_at": saved_at, "groups": [], "ticket_projects": [], "rows": [
        row("Retry the billing export", "me", "billing", "In progress", &["SYN-12"]),
        row("Rank the search results", "Sam Doe", "", "Review", &[]),
        row("Close the ledger books", "Kim Roe", "ledger", "In progress", &[]),
    ]})
    .to_string()
}

fn left_out(root: &Path, text: &str) -> Vec<String> {
    pm_hints::for_day(root, DAY, text)
        .into_iter()
        .map(|Check { rule, line, .. }| {
            assert_eq!(rule, "standup-left-out");
            line
        })
        .collect()
}

#[test]
fn the_standup_board_is_the_backbone_of_the_draft() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    env::set_var("HOME", &home);
    env::set_var("CAREERBREW_KEY_FILE", home.join("keys/backup.key"));
    env::set_var("CAREERBREW_EVENTS", "off");
    env::set_var("CAREERBREW_NOW", "2026-10-21T10:00:00+00:00");

    let saved = board("2026-10-21T09:00:00+00:00");
    let root = root_in(
        &home,
        "board",
        &[
            ("work/standup.json", &saved),
            ("settings.yaml", "standup_me: Sam Doe\n"),
        ],
    );
    assert_eq!(
        left_out(&root, "Other: 3 meetings."),
        ["Retry the billing export", "Rank the search results"]
    );
    assert_eq!(
        left_out(&root, "billing: export retries (1 PR)."),
        ["Rank the search results"]
    );
    assert!(left_out(&root, " ").is_empty());
    for named in [
        "billing: retries.\nsearch: ranking tests for the results.",
        "Billing: shipped the retries.\nRank results: done.",
        "SYN-12 is fixed. Search results rank by date now.",
        "I retried the export for billing and ranked search results.",
        "- billing: fix\n- results are ranked in search",
        "[SYN-12](https://example.com/SYN-12) landed; rank of results next.",
        "billing: next: alerts.\nsearch: results page (2 commits).",
        "Today\n- billing: retries\n- search rank tests",
        "Tomorrow\n- billing alerts\n- search results cache",
        "export retries for billing; search results ordering.",
    ] {
        assert!(left_out(&root, named).is_empty(), "{named}");
    }

    let lines = || {
        vec![
            "Yesterday's promise: kept.".to_owned(),
            "tooling: lint fixes (2 commits).".to_owned(),
            "billing: export (1 PR).".to_owned(),
        ]
    };
    assert_eq!(pm_hints::arrange(&root, DAY, lines()), lines());
    fs::write(
        root.join("settings.yaml"),
        "standup_me: Sam Doe\npm_standup_draft: true\n",
    )
    .unwrap();
    assert_eq!(
        pm_hints::arrange(&root, DAY, lines()),
        [
            "Yesterday's promise: kept.",
            "billing: export (1 PR).",
            "Rank the search results: I have this at Review.",
            "tooling: lint fixes (2 commits).",
        ]
    );
    assert_eq!(pm_hints::arrange(&root, "2026-10-22", lines()), lines());

    let old = board("2026-10-20T09:00:00+00:00");
    let root = root_in(&home, "old", &[("work/standup.json", &old)]);
    assert!(left_out(&root, "Other: 3 meetings.").is_empty());
}
