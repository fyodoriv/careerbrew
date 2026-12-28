//! Hints of the daily update draft that read saved records (#44, #252). One
//! test owns this binary's environment.
use careerbrew_day::{pm_checks, pm_checks::Check, pm_hints};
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
        row("Rank the search results", "Sam Doe", "search", "Review", &[]),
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
            ("settings.yaml", "standup_me: [Sam Doe]\n"),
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
    assert_eq!(pm_hints::arrange(&root, DAY, &[], lines()), lines());
    fs::write(
        root.join("settings.yaml"),
        "standup_me: [Sam Doe]\npm_standup_draft: true\n",
    )
    .unwrap();
    assert_eq!(
        pm_hints::arrange(&root, DAY, &[], lines()),
        [
            "Yesterday's promise: kept.",
            "billing: export (1 PR).",
            "search: I have rank the search results at review.",
            "tooling: lint fixes (2 commits).",
        ]
    );
    assert_eq!(
        pm_hints::arrange(
            &root,
            DAY,
            &[json!({"name": "search"}), json!({"name": "billing"})],
            lines()
        ),
        [
            "Yesterday's promise: kept.",
            "search: I have rank the search results at review.",
            "billing: export (1 PR).",
            "tooling: lint fixes (2 commits).",
        ]
    );
    assert_eq!(
        pm_hints::arrange(&root, "2026-10-22", &[], lines()),
        lines()
    );

    owners_match_as_the_standup_report_does(&home);
    a_made_line_passes_the_day_send_check(&home);

    let old = board("2026-10-20T09:00:00+00:00");
    let root = root_in(&home, "old", &[("work/standup.json", &old)]);
    assert!(left_out(&root, "Other: 3 meetings.").is_empty());

    a_plugin_format_names_each_difference(&home);
}

/// One board of the day with the given `(title, owner, status)` rows.
fn board_of(rows: &[(&str, &str, &str)]) -> String {
    let rows = rows
        .iter()
        .map(|(title, owner, status)| {
            json!({"title": title, "owner": owner, "project": "billing", "status": status,
                   "keys": [], "repos": [], "aliases": [], "url": "", "mine": false})
        })
        .collect::<Vec<_>>();
    json!({"saved_at": "2026-10-21T09:00:00+00:00", "groups": [], "ticket_projects": [],
           "rows": rows})
    .to_string()
}

/// Lower case, as the standup report compares: `Gross` is not `Groß`.
fn owners_match_as_the_standup_report_does(home: &Path) {
    let saved = board_of(&[
        ("Close the ledger books", "Groß", "Review"),
        ("Rank the search results", "GROSS", "Review"),
    ]);
    let root = root_in(
        home,
        "owners",
        &[
            ("work/standup.json", &saved),
            ("settings.yaml", "standup_me: [Gross]\n"),
        ],
    );
    assert_eq!(
        left_out(&root, "Other: 3 meetings."),
        ["Rank the search results"]
    );
}

fn a_made_line_passes_the_day_send_check(home: &Path) {
    let saved = board_of(&[("PROJ-12: fix export #42", "me", "Review (#7)")]);
    let root = root_in(
        home,
        "refs",
        &[
            ("work/standup.json", &saved),
            ("settings.yaml", "pm_standup_draft: true\n"),
        ],
    );
    let made = pm_hints::arrange(&root, DAY, &[], Vec::new());
    assert_eq!(made, ["billing: I have fix export at review."]);
    assert!(pm_checks::unlinked_lines(&made.join("\n"), &[]).is_empty());
}

fn rules(root: &Path, text: &str) -> Vec<(&'static str, String)> {
    pm_hints::for_day(root, DAY, text)
        .into_iter()
        .map(|check| (check.rule, check.line))
        .collect()
}

fn a_plugin_format_names_each_difference(home: &Path) {
    let root = root_in(home, "format", &[]);
    let source = home.join("acme");
    fs::create_dir_all(&source).unwrap();
    let format = "sections: [Today, Tomorrow]\nmax_lines: 4\nmax_line_chars: 40\n";
    fs::write(source.join("pm-format.yaml"), format).unwrap();
    fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: acme\nversion: 1.0.0\npm_format: pm-format.yaml\n",
    )
    .unwrap();
    careerbrew_setup::plugins::add(&source, false).unwrap();

    for good in [
        "Today\n- retries\nTomorrow\n- alerts",
        "today:\n- retries\ntomorrow:\n- alerts",
        "# Today\n- retries\n# Tomorrow\n- alerts",
        "**Today**\n- retries\n**Tomorrow**\n- alerts",
        "*Today:*\n- retries\n*Tomorrow:*\n- alerts",
        "Today\n\n- retries\n\nTomorrow\n\n- alerts",
        "Today\n- #12 is fixed\nTomorrow\n- alerts",
        "Today\n- *bold* word inside\nTomorrow\n- alerts",
        "Today\nTomorrow",
        "Today\n- Tomorrow is a holiday\nTomorrow",
    ] {
        assert!(rules(&root, good).is_empty(), "{good}");
    }

    let long = "- a synthetic line that is far too long for the format";
    let text = format!("Tomorrow\n- alerts\nToday\n# Extra\n{long}");
    assert_eq!(
        rules(&root, &text),
        [
            ("format-section-order", "line 3: Today".to_owned()),
            ("format-unknown-section", "line 4: # Extra".to_owned()),
            ("format-too-long", format!("line 5: {long}")),
            ("format-too-long", format!("line 5: {long}")),
        ]
    );
    assert_eq!(
        rules(&root, "Today\n- retries"),
        [(
            "format-missing-section",
            "missing section: Tomorrow".to_owned()
        )]
    );

    let installed = root.join("plugins/acme/pm-format.yaml");
    for broken in ["sections: [Today", "sections: Today\n", "order: [a]\n", ""] {
        fs::write(&installed, broken).unwrap();
        assert_eq!(
            rules(&root, "Today\n- retries"),
            [("format-file", "plugin acme: pm_format".to_owned())],
            "{broken}"
        );
    }
}
