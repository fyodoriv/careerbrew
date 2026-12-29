//! Tests named in `docs/plans/unit-test-proofs.csv` that compared with live
//! Python. Python's answers are recorded, so each proof outlives the Python
//! code (#2037).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::assert_same;
#[path = "common/seed.rs"]
pub mod seed;
use seed::prepare_setup;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");

/// The exact text `store.write_yaml` writes for these tasks.
const TASKS: &str = "tasks:\n- id: t001\n  title: Write the parser\n  impact: 3\n  urgency: 3\n  estimate_h: 1.0\n- id: t002\n  title: Review the notes\n  impact: 2\n  urgency: 4\n  estimate_h: 2.5\n  status: done\n  actual_h: 2.0\n- id: t003\n  title: Plan the tests\n  impact: 4\n  urgency: 2\n  estimate_h: 0.1\n  status: accepted\n  source: agent\n";

fn tasks_setup() -> Home {
    prepare_setup(&Setup {
        id: "work-tasks",
        cli: &[],
        files: &[(".plaintext", ""), ("work/tasks.yaml", TASKS)],
    })
}

#[test]
fn work_task_set_matches_python() {
    strict(NOW);
    let home = tasks_setup();
    let none = prepare_setup(&Setup {
        id: "work-no-tasks",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    // "work.task-set": each field, all at once, and each error.
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["work", "task-set", "t001", "--impact", "4"], "impact"),
        (
            vec!["work", "task-set", "t001", "--urgency", "5"],
            "urgency",
        ),
        (vec!["work", "task-set", "t002", "--hours", "3"], "hours"),
        (
            vec![
                "work",
                "task-set",
                "t003",
                "--impact",
                "1",
                "--urgency",
                "1",
                "--hours",
                "0.5",
            ],
            "every field",
        ),
        (vec!["work", "task-set", "t001"], "nothing to change"),
        (
            vec!["work", "task-set", "t001", "--impact", "9"],
            "impact out of range",
        ),
        (
            vec!["work", "task-set", "t001", "--urgency", "0"],
            "urgency out of range",
        ),
        (
            vec!["work", "task-set", "t009", "--impact", "2"],
            "unknown task",
        ),
        (
            vec!["work", "task-set", "t001", "--hours", "500"],
            "hours out of range",
        ),
    ];
    for (words, label) in cases {
        assert_same(&home, &words, true, label);
    }
    assert_same(
        &none,
        &["work", "task-set", "t001", "--impact", "2"],
        true,
        "no tasks file: unknown task",
    );
}

#[test]
fn work_done_matches_python() {
    strict(NOW);
    let home = tasks_setup();
    // "work.done": done, a capped ratio, an agent's task, and each error.
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["work", "done", "t001", "1.5"], "done"),
        (
            vec!["work", "done", "t001", "0.0625"],
            "halfway estimate ratio",
        ),
        (vec!["work", "done", "t001", "0.3"], "under the estimate"),
        (
            vec!["work", "done", "t003", "4"],
            "capped ratio, agent source",
        ),
        (vec!["work", "done", "t002", "1"], "already done"),
        (vec!["work", "done", "t009", "1"], "unknown task"),
        (vec!["work", "done", "t001", "0.01"], "hours out of range"),
    ];
    for (words, label) in cases {
        assert_same(&home, &words, true, label);
    }
}

fn take_removal(home: &Home, args: &[&str], side: &Side) -> (Vec<String>, Observed, String) {
    let mut seen = observe_current(home, args, side);
    assert_eq!(seen.code, Some(0), "{args:?}: {seen:?}");
    let line = seen
        .stdout
        .lines()
        .find_map(|l| l.strip_prefix("undo: "))
        .unwrap();
    let command = careerbrew_voice::shlex::split(line).unwrap();
    assert_eq!(
        &command[..5],
        ["careerbrew", "work", "project", "source", "--undo-remove"]
    );
    let token = command[5].clone();
    assert_eq!(token.len(), 32);
    assert!(token
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    assert_eq!(token.as_bytes()[12], b'4');
    assert!(b"89ab".contains(&token.as_bytes()[16]));
    let yaml = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
    assert!(yaml.contains(&token));
    seen.stdout = seen.stdout.replace(&token, "<token>");
    seen.files.retain(|f| !f.starts_with("work/projects.yaml "));
    (command, seen, mask_uuid(&yaml, &token))
}

fn mask_uuid(yaml: &str, token: &str) -> String {
    // A UUID made only of digits needs quotes in YAML. They belong
    // to the generated value, not to the rest of the saved document.
    yaml.replace(&format!("'{token}'"), "<token>")
        .replace(token, "<token>")
}

#[test]
fn the_project_watch_list_preserves_pages_links_and_other_sources() {
    strict(NOW);
    const URL: &str = "https://github.example.com/pages/sample/site/index.html?view=full#top";
    let home = prepare_setup(&Setup {
        id: "repair-pages",
        cli: &[
            &["work", "project", "add", "demo"],
            &["work", "project", "source", "demo", "repo", "pages/sample"],
            &["work", "project", "source", "demo", "tracker", "PROJ-12"],
        ],
        files: &[ZONE, PLAIN],
    });
    let run = |side| {
        restore(&home);
        let (undo, removed, yaml) = take_removal(
            &home,
            &[
                "work",
                "project",
                "source",
                "demo",
                "--remove",
                "pages/sample",
            ],
            &side,
        );
        let added = observe_current(
            &home,
            &["work", "project", "source", "demo", "repo", URL],
            &side,
        );
        assert_eq!(added.code, Some(0), "{added:?}");
        let list = observe_current(&home, &["work", "project", "list", "--json"], &side);
        assert_eq!(list.code, Some(0), "{list:?}");
        let answer: serde_json::Value = serde_json::from_str(&list.stdout).unwrap();
        let rows = answer
            .get("projects")
            .unwrap_or(&answer)
            .as_array()
            .unwrap();
        assert_eq!(rows.len(), 1);
        let sources = rows[0]["sources"].as_array().unwrap();
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0]["kind"], "tracker");
        assert_eq!(sources[0]["ref"], "PROJ-12");
        assert_eq!(sources[1]["kind"], "url");
        assert_eq!(sources[1]["ref"], URL);
        let saved = std::fs::read_to_string(home.data.join("work/projects.yaml")).unwrap();
        serde_json::json!([
            oracle::result(&removed),
            yaml,
            added.stdout,
            list.stdout,
            list.events,
            mask_uuid(&saved, &undo[5]),
        ])
    };
    // Python's answer, and the console script's, are recorded once.
    let case = oracle::answer(
        &oracle::next_case(),
        serde_json::json!([oracle::start(&home, &[]), URL]),
        || {
            let python = run(Side::Python);
            assert_eq!(run(Side::Console), python, "via the console script");
            python
        },
    );
    let mut case = case;
    common::named_json_list(&["work", "project", "list", "--json"], &mut case[3]);
    assert_eq!(run(Side::Native), case);

    let empty = prepare_setup(&Setup {
        id: "pages-absorb",
        cli: &[&["work", "project", "add", "demo"]],
        files: &[ZONE, PLAIN],
    });
    let link = "https://github.example.com/pages/demo/issues/42/report.html?q=1#section";
    let args = ["work", "project", "absorb", "demo", link];
    assert_same(&empty, &args, true, "an item-shaped Pages link");
    let added = observe(&empty, &args, &Side::Native);
    assert_eq!(added.code, Some(0), "{added:?}");
    let yaml = std::fs::read_to_string(empty.data.join("work/projects.yaml")).unwrap();
    let saved = careerbrew_setup::value::yaml_read(&yaml).unwrap();
    let source = &saved["projects"]["demo"]["sources"][0];
    assert_eq!(source["kind"], "url");
    assert_eq!(source["ref"], link);
}
