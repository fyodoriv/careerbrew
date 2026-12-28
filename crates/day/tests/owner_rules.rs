//! The owner's inbox rows and PM update rules (#1812). One test owns this
//! binary's environment.
use careerbrew_day::{
    inbox, pm_checks, pm_learn,
    pm_report::{self, Settings},
};
use careerbrew_projects::project_priority;
use careerbrew_vault::transfer::Context;
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use serde_json::{json, Value};
use std::{collections::BTreeSet, env, fs, path::Path, path::PathBuf};

/// A new plaintext data root under `home`, made the current one.
fn root_in(home: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let root = home.join(name);
    for (file, text) in files.iter().chain(&[(".plaintext", "")]) {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    root
}

#[test]
fn inbox_rows_and_pm_update_rules_hold() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    env::set_var("HOME", &home);
    env::set_var("CAREERBREW_KEY_FILE", home.join("keys/backup.key"));
    env::set_var("CAREERBREW_EVENTS", "off");
    env::set_var("CAREERBREW_NOW", "2026-10-21T10:00:00+00:00");
    a_cut_title_is_replaced_by_the_whole_one();
    inbox_rows_explain_links_and_rank(&home);
    a_dismissed_plugin_ranks_last(&home);
    pm_edits_teach_after_two_cuts(&home);
    content_rules_flag_drafts();
    bare_references_are_named();
    a_generated_draft_passes_and_a_saved_edit_is_checked(&home);
    a_generated_draft_of_unlinked_rows_passes(&home);
    a_ticket_pattern_also_matches_a_project_name();
    the_report_names_each_project_and_marks_what_nothing_checked(&home);
}

fn a_cut_title_is_replaced_by_the_whole_one() {
    let long = "Rewrite the synthetic onboarding checklist so that every step names its owner, \
                its due date, and the page it links to";
    let (id, fresh) = inbox::agent_task_item("t001", long, "a reason", &[]).unwrap();
    let (old_id, old) = inbox::agent_task_item("t001", &long[..80], "a reason", &[]).unwrap();
    assert_eq!(id, old_id);
    let (items, status) = inbox::offer(&[], &old, &id, "2026-10-20T09:00:00".into()).unwrap();
    assert_eq!(status, "new");
    let (items, status) = inbox::offer(&items, &fresh, &id, "2026-10-21T10:00:00".into()).unwrap();
    assert_eq!(status, "updated");
    let row = careerbrew_setup::value::from_canon(&items[0]);
    assert!(row["text"].as_str().unwrap().contains(long), "{row}");
    assert_eq!(row["data"]["title"], long);
    assert_eq!(row["created_at"], "2026-10-20T09:00:00");
}

fn open_rows(root: &Path) -> Vec<Value> {
    let context = Context::from_env().unwrap();
    let now: DateTime<Utc> = "2026-10-21T10:00:00Z".parse().unwrap();
    let Ok(rows) = inbox::open_items(&context.store(), root, now) else {
        panic!("the inbox does not read");
    };
    rows.iter()
        .map(careerbrew_setup::value::from_canon)
        .collect()
}

fn inbox_rows_explain_links_and_rank(home: &Path) {
    let inbox_file = json!({"items": [
        {"id": "a", "type": "proposal", "kind": "agent-task", "status": "open",
         "text": "Plan t001", "why": "w", "data": {"task": "t001", "source": "agent"}},
        {"id": "unranked", "type": "proposal", "kind": "agent-task", "status": "open",
         "text": "Plan t002", "why": "Tidy the notes",
         "data": {"task": "t002", "source": "agent", "title": "Tidy the synthetic notes"}},
        {"id": "b", "type": "proposal", "kind": "source", "status": "open",
         "text": "Add tracker PROJ-101", "why": "w",
         "data": {"kind": "tracker", "ref": "PROJ-101", "parent": "PROJ-7",
                  "project": "onboarding-lab", "title": "Fix flaky payment retries"}},
    ]})
    .to_string();
    let root = root_in(
        home,
        "rows",
        &[
            ("day/inbox.json", &inbox_file),
            (
                "settings.yaml",
                "project_priority: syn-platform=SYN-*, syn-other\n",
            ),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: Close SYN-12 before the cutover\n  status: proposed\n  \
                 source: agent\n  links:\n  - {label: ticket, url: 'https://tickets.example.com/browse/SYN-1'}\n\
                 - id: t002\n  title: Tidy the synthetic notes\n  status: proposed\n  source: agent\n",
            ),
            (
                "work/connectors.yaml",
                "connectors:\n- {kind: jira, token: 'env:CB_T', base_url: 'https://jira.example.com', email: me@example.com}\n",
            ),
        ],
    );
    let rows = open_rows(&root);
    assert_eq!(rows.len(), 3, "{rows:?}");
    let row = |id: &str| rows.iter().find(|row| row["id"] == id).expect(id);
    let task = row("a");
    let source = row("b");
    let unranked = row("unranked");
    assert_eq!(task["added_by"], "an agent");
    assert_eq!(
        task["links"],
        json!([{"label": "ticket", "url": "https://tickets.example.com/browse/SYN-1"}])
    );
    assert_eq!(task["lands"], json!({"label": "Week", "url": "#/week"}));
    assert_eq!(
        (&task["project"], &task["priority"]),
        (&json!("syn-platform"), &json!(1))
    );
    assert_eq!(unranked["project"], "");
    assert_eq!(unranked.get("priority"), Some(&Value::Null));
    assert!(task["accept"]
        .as_str()
        .unwrap()
        .starts_with("Moves the task"));
    assert!(task["dismiss"].as_str().unwrap().contains("never planned"));
    assert_eq!(
        source["what"],
        "Add tracker PROJ-101 to project onboarding-lab: Fix flaky payment retries"
    );
    assert_eq!(
        source["added_by"],
        "careerbrew: research on project onboarding-lab"
    );
    assert_eq!(
        source["links"],
        json!([
            {"label": "PROJ-101", "url": "https://jira.example.com/browse/PROJ-101"},
            {"label": "PROJ-7 (parent)", "url": "https://jira.example.com/browse/PROJ-7"},
        ])
    );
    assert_eq!(source["project"], "onboarding-lab");
    assert_eq!(source["priority"], Value::Null);
}

fn a_dismissed_plugin_ranks_last(home: &Path) {
    let item = |id: &str, plugin: &str, status: &str| {
        json!({"id": id, "type": "proposal", "kind": "plugin", "status": status,
               "origin": format!("plugin:{plugin}"), "text": "idea", "why": "w",
               "data": {"plugin": plugin, "ref": id, "what": "idea", "accept": "ok"},
               "decided_at": "2026-10-20T10:00:00"})
    };
    let mut items: Vec<Value> = (0..4)
        .map(|n| item(&format!("old{n}"), "noisy", "dismissed"))
        .collect();
    items.push(item("new-noisy", "noisy", "open"));
    items.push(item("new-quiet", "quiet", "open"));
    let text = json!({ "items": items }).to_string();
    let root = root_in(home, "rank", &[("day/inbox.json", &text)]);
    let order: Vec<Value> = open_rows(&root)
        .iter()
        .map(|row| row["data"]["plugin"].clone())
        .collect();
    assert_eq!(order, [json!("quiet"), json!("noisy")]);
}

const DRAFT: &str = "billing: export (1 PR); next: retries.\nledger: close the books (1 ticket).\n\
                     tooling: lint fixes (2 commits).\nOther: 3 meetings.";
const CUT_OTHER: &str =
    "billing: export (1 PR); next: retries.\nledger: close the books (1 ticket).\n\
     tooling: lint fixes (2 commits).";

fn pm_edits_teach_after_two_cuts(home: &Path) {
    let edit = |root: &Path, day: u32, body: &str, shown: &str| {
        let day = format!("2026-10-{day:02}");
        pm_learn::remember(root, &day, DRAFT, shown).unwrap();
        pm_learn::record(root, &day, body, "web").unwrap();
    };
    let rules = |root: &Path| pm_learn::rules(root, None).unwrap();
    let draft: Vec<String> = DRAFT.lines().map(str::to_owned).collect();
    let applied = |root: &Path| pm_learn::apply(&draft, &BTreeSet::new(), &rules(root));

    let root = root_in(home, "cut", &[]);
    edit(&root, 1, CUT_OTHER, DRAFT);
    assert_eq!(rules(&root)["cut"], json!([]), "one cut is not a rule");
    assert_eq!(applied(&root), draft);
    edit(&root, 2, CUT_OTHER, DRAFT);
    assert_eq!(rules(&root)["cut"], json!(["Other"]));
    assert_eq!(applied(&root), draft[..3]);
    // Saving the shown draft, which hides the line, is no new evidence; one
    // add-back counts double and ends the lesson.
    let shown = applied(&root).join("\n");
    for day in 3..6 {
        edit(&root, day, &format!("{shown}\nplus a note."), &shown);
    }
    assert_eq!(rules(&root)["cut"], json!(["Other"]));
    edit(&root, 6, DRAFT, &shown);
    assert_eq!(rules(&root)["cut"], json!([]));

    let root = root_in(home, "rename", &[]);
    let body = DRAFT.replace("tooling:", "Developer tools:");
    let bold = body.replace("billing:", "**billing**:");
    edit(&root, 1, &bold, DRAFT);
    edit(&root, 2, &bold, DRAFT);
    assert_eq!(
        rules(&root)["rename"],
        json!({"tooling": "Developer tools"}),
        "the owner's label is kept, and bold is no rename"
    );
    assert!(applied(&root).contains(&"Developer tools: lint fixes (2 commits).".to_owned()));
}

fn content_rules_flag_drafts() {
    let done = [(
        "Shipped".to_owned(),
        vec!["feat: export the invoices (#4)".to_owned()],
    )];
    let broken = |line: &str| -> Vec<&'static str> {
        pm_checks::content_checks_for(line, &done, &[], &[])
            .iter()
            .map(|check| check.rule)
            .collect()
    };
    for line in [
        "billing: export done; next: import, ETA Friday.",
        "billing: export done; next: import, about 2 days left.",
        "billing: next: import, should take 3 hours.",
        "billing: next: import (~4h).",
        "billing: next: import, my estimate is one sprint.",
    ] {
        assert_eq!(broken(line), ["time-estimate"], "{line}");
    }
    for line in [
        "billing: export and import (2 PRs in 3 repos); overdue: close the books (due 2026-10-20).",
        "billing: cut the export from 40 to 3 failures a day ([dashboard](https://example.com/d/1)).",
        "billing: led the planning meeting; aligned on the 3 next steps.",
        "billing: cut failures by 90% (https://example.com/d/1).",
        "billing: export the invoices (1 PR); next: import the invoices.",
    ] {
        assert!(broken(line).is_empty(), "{line}");
    }
    for line in [
        "billing: made the export 3x faster.",
        "billing: cut failures by 90%.",
    ] {
        assert_eq!(broken(line), ["number-without-evidence"], "{line}");
    }
    assert_eq!(
        broken("billing: export the invoices (1 PR); next: export the invoices."),
        ["next-done"]
    );
    let line = "billing: export the invoices (1 PR); next: export the invoices.";
    let check = pm_checks::content_checks_for(line, &done, &[], &[]).remove(0);
    assert_eq!(check.line, line);
    assert!(json!(check.fix).to_string().contains("not done"));
}

fn a_generated_draft_passes_and_a_saved_edit_is_checked(home: &Path) {
    let prs = [
        ("shop", "Build the error card".to_owned()),
        ("shop", "Speed up search 3x".to_owned()),
        ("billing", "BILL-1 export".to_owned()),
    ];
    let open =
        json!({"task": "t001", "title": "Plan the next sprint (about 2 days)", "priority": ""});
    let root = root_in(home, "clean", &[]);
    let answer = report(&root, &prs, &[open], &[]);
    assert_eq!(answer["checks"], json!([]), "{answer}");
    let draft = answer["draft"].as_str().unwrap();
    assert!(pm_checks::unlinked_lines(draft, &[]).is_empty(), "{draft}");

    let edit = "shop: next: the error card, ETA Friday.";
    let root = root_in(home, "edited", &[("day/pm-2026-10-21.md", edit)]);
    let answer = report(&root, &prs, &[], &[]);
    assert_eq!(answer["checks"].as_array().unwrap().len(), 1, "{answer}");
    assert_eq!(answer["checks"][0]["rule"], "time-estimate");
}

/// Python's `project_priority.keys` holds the project name, so `SYN-*`
/// matches a project named `syn-onboarding` there too.
fn a_ticket_pattern_also_matches_a_project_name() {
    let ranked = project_priority::entries_from(&json!("syn-platform=SYN-*, syn-other"));
    for (project, name) in [
        ("syn-onboarding", Some("syn-platform")),
        ("onboarding-lab", None),
    ] {
        let keys = project_priority::keys("", "", "", project, &ranked);
        let found = project_priority::matching(&keys, &ranked);
        let found = found.as_ref().and_then(|entry| entry["name"].as_str());
        assert_eq!(found, name, "{project}");
    }
}

fn bare_references_are_named() {
    let named = |text: &str, ranked: &[Value]| pm_checks::unlinked_lines(text, ranked);
    let two = "billing: closed the ledger (#12).\ntooling: faster sync (https://github.example.com/o/r/pull/9).";
    assert_eq!(named(two, &[]), ["billing: closed the ledger (#12)."]);
    assert_eq!(named("billing: BILL-7 is done.", &[]).len(), 1);
    for line in [
        "billing: closed the ledger ([#12](https://github.example.com/o/r/pull/12)).",
        "billing: [BILL-7](https://tracker.example.com/browse/BILL-7) is done.",
        "billing: <https://github.example.com/o/r/pull/12|#12> merged.",
        "billing: https://tracker.example.com/browse/BILL-7 is done.",
        "shop: decode UTF-8 file names and parse ISO-8601 dates.",
        "tooling: wrote C# notes and a Slack <#C123|team> post.",
    ] {
        assert!(named(line, &[]).is_empty(), "{line}");
    }
    let ranked = project_priority::entries_from(&json!("billing=BILL-*"));
    assert!(named("billing: the OPS-3 runbook is ready.", &ranked).is_empty());
    assert_eq!(named("billing: BILL-7 is done.", &ranked).len(), 1);
}

/// Rows with no URL: the generator removes the bare references, and a number
/// that a source title holds needs no link.
fn a_generated_draft_of_unlinked_rows_passes(home: &Path) {
    let root = root_in(home, "unlinked", &[]);
    let rows = [
        "Speed up search 3x (#2)",
        "BILL-1 export (#4)",
        "fix: flaky test (#5)",
    ]
    .map(|title| json!({"kind": "pr", "repo": "acme/shop", "title": title}));
    let answer = report_rows(&root, &rows, &[], &[]);
    assert_eq!(answer["checks"], json!([]), "{answer}");
    let draft = answer["draft"].as_str().unwrap();
    assert!(draft.contains("3x"), "{draft}");
    assert!(pm_checks::unlinked_lines(draft, &[]).is_empty(), "{draft}");
}

/// The PM report of one day whose done rows are these merged PRs.
fn report(root: &Path, prs: &[(&str, String)], planned: &[Value], ranked: &[Value]) -> Value {
    let rows: Vec<Value> = prs
        .iter()
        .enumerate()
        .map(|(n, (repo, title))| {
            json!({"kind": "pr", "repo": format!("acme/{repo}"),
                   "title": format!("{title} (#{})", n + 1),
                   "url": format!("https://github.example.com/acme/{repo}/pull/{}", n + 1)})
        })
        .collect();
    report_rows(root, &rows, planned, ranked)
}

fn report_rows(root: &Path, rows: &[Value], planned: &[Value], ranked: &[Value]) -> Value {
    let titles: Vec<&Value> = rows.iter().map(|row| &row["title"]).collect();
    let day = json!({"day": "2026-10-21", "tomorrow": "2026-10-22",
                     "done": {"Shipped": titles},
                     "details": {"done": {"Shipped": rows}, "planned": planned},
                     "planned": [], "blockers": []});
    let settings = Settings {
        title: "PM update",
        via: "slack",
        to: "#team",
        slack_source: true,
        ladder: ("generic-swe", "senior"),
    };
    let workday = |day: NaiveDate| day.weekday().num_days_from_monday() < 5;
    pm_report::report(root, &day, &settings, ranked, &workday).unwrap()
}

fn notes(answer: &Value) -> Vec<(String, String)> {
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    answer["why"]
        .as_array()
        .unwrap()
        .iter()
        .map(|why| (text(&why["label"]), text(&why["note"])))
        .collect()
}

fn the_report_names_each_project_and_marks_what_nothing_checked(home: &Path) {
    let lines = |answer: &Value| -> Vec<String> {
        let draft = answer["draft"].as_str().unwrap();
        draft.lines().map(str::to_owned).collect()
    };

    // One line for each project, with no cap; a note on every line.
    let root = root_in(home, "projects", &[]);
    let repos = [
        "alpha", "bravo", "charlie", "delta", "echo", "foxtrot", "golf",
    ];
    let prs: Vec<(&str, String)> = repos
        .iter()
        .map(|repo| (*repo, format!("Build the {repo} widget")))
        .collect();
    let answer = report(&root, &prs, &[], &[]);
    let labels: Vec<String> = lines(&answer)
        .iter()
        .map(|line| line.split(':').next().unwrap().to_owned())
        .collect();
    assert_eq!(labels, repos);
    let unknown = "Not sure: no impact recorded yet (careerbrew work impact).";
    let found = notes(&answer);
    assert_eq!(found.len(), repos.len());
    assert!(found.iter().all(|(_, note)| note == unknown), "{found:?}");

    // A busy project names the first eight results, then how many more.
    let root = root_in(home, "busy", &[]);
    let prs: Vec<(&str, String)> = ('a'..='l')
        .map(|n| ("shop", format!("Ship shop change {n}")))
        .collect();
    let line = lines(&report(&root, &prs, &[], &[])).remove(0);
    assert_eq!(line.matches("hip shop change").count(), 8, "{line}");
    assert!(line.contains("and 4 more (12 PRs)"), "{line}");

    // The note says what was expected, and whether a result was checked.
    let task = "tasks:\n- id: t001\n  title: Fix the failed exports\n  status: open\n  \
         expected_impact: {hypothesis: fewer failed exports, who: the support team, metric: failed exports per day}\n";
    let done = "  measured_impact: {at: '2026-10-21T09:00:00+00:00', result: failed exports 40 to 3 per day, evidence: ['https://example.com/pr/1']}\n";
    let shop = [("shop", "Build the error card".to_owned())];
    for (name, measured, prefix, holds, lacks) in [
        (
            "expected",
            "",
            "Not sure: helps the support team; expected: fewer failed exports",
            "measured by failed exports per day",
            "checked",
        ),
        (
            "measured",
            done,
            "Helps the support team",
            "checked: failed exports 40 to 3 per day (1 evidence link)",
            "Not sure",
        ),
    ] {
        let tasks = format!("{task}{measured}");
        let root = root_in(home, name, &[("work/tasks.yaml", &tasks)]);
        let open = json!({"task": "t001", "title": "Fix the failed exports", "priority": ""});
        let answer = report(&root, &shop, &[open], &[]);
        let found = notes(&answer);
        let labels: Vec<String> = lines(&answer)
            .iter()
            .map(|line| line.split(':').next().unwrap().to_owned())
            .collect();
        let noted: Vec<&String> = found.iter().map(|(label, _)| label).collect();
        assert_eq!(noted, labels.iter().collect::<Vec<_>>(), "{name}");
        // Each note belongs to its line: the task's to Other, not to shop.
        for (label, note) in &found {
            if label == "Other" {
                assert!(
                    note.starts_with(prefix) && note.contains(holds) && !note.contains(lacks),
                    "{name}: {note}"
                );
            } else {
                assert_eq!((label.as_str(), note.as_str()), ("shop", unknown));
            }
        }
        assert!(labels.contains(&"Other".to_owned()), "{name}: {labels:?}");
        // The note is for the owner: the text to send never holds it.
        for key in ["body", "draft", "subject"] {
            let sent = answer[key].as_str().unwrap();
            assert!(!sent.contains("support team"), "{key}: {sent}");
        }
    }

    // A ranked project says its place.
    let root = root_in(home, "ranked", &[]);
    let ranked = project_priority::entries_from(&json!("billing=acme/billing, shop=acme/shop"));
    let prs = [
        ("shop", "Build the error card".to_owned()),
        ("billing", "Close the books".to_owned()),
    ];
    let found = notes(&report(&root, &prs, &[], &ranked));
    for (label, note) in [
        ("billing", "Not sure: project 1 of 2 in your priority."),
        ("shop", "Not sure: project 2 of 2 in your priority."),
    ] {
        assert!(
            found.contains(&(label.to_owned(), note.to_owned())),
            "{found:?}"
        );
    }
}
