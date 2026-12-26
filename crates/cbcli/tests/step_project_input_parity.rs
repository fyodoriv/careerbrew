//! Synthetic CLI parity for stale PM records and authorized local source reads.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;

use common::*;
use oracle::{assert_same, compare_live, prepare_setup};
use terminal::{assert_same_tty, observe_tty};

const NOW: &str = "2026-11-20T09:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const PLAIN: (&str, &str) = (".plaintext", "");

#[test]
fn an_unbound_decision_needs_review_without_exposing_a_resolution() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "unbound-decision",
        cli: &[],
        files: &[
            PLAIN,
            ZONE,
            ("day/.pm-sent-2026-11-19.lock", ""),
            ("work/feed/.lock", ""),
            ("work/projects.yaml", "projects:\n  p-one:\n    kind: promise\n    promise:\n      made_at: '2026-11-19T08:00:00+00:00'\n      pm_decision:\n        day: '2026-11-19'\n        state: done\n"),
        ],
    });
    let (seen, _) = compare_live(
        &home,
        &["work", "promise", "outcomes", "--json"],
        true,
        "unbound decision",
    );
    assert!(seen.stdout.contains("decision-needs-review"));
    assert!(seen.stdout.contains("\"resolutions\": []"));
    assert_same(
        &home,
        &["work", "promise", "stats", "--days", "30", "--json"],
        true,
        "unbound decision stats",
    );
}

#[test]
fn a_local_document_gets_a_checked_stamp_without_printing_its_body() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "local-doc-absorb",
        cli: &[],
        files: &[
            PLAIN,
            ZONE,
            (
                "work/projects.yaml",
                "projects:\n  alpha:\n    sources: []\n    tasks: []\n",
            ),
            (
                "work/local-notes.md",
                "- Decided to use the synthetic canary.\nThis is ordinary text.\n",
            ),
        ],
    });
    let path = home.data.join("work/local-notes.md");
    let args = ["work", "project", "absorb", "alpha", path.to_str().unwrap()];
    assert_same_tty(&home, &args, "authorized local document");
    let observed = observe_tty(&home, &args, &Side::Native);
    assert!(observed.stdout.contains("no memory path"));
    assert!(!observed.stdout.contains("synthetic canary"));
}

#[test]
fn replacing_a_draft_saves_unix_line_endings() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "crlf-draft-replace",
        cli: &[],
        files: &[PLAIN, ZONE, ("reply.txt", "First\r\nSecond\r\n")],
    });
    let reply = home.data.join("reply.txt");
    let args = [
        "draft",
        "replace",
        "C123/1",
        "--file",
        reply.to_str().unwrap(),
    ];
    let (saved, _) = compare_live(&home, &args, true, "CRLF draft replacement");
    assert_eq!(saved.code, Some(0));
    let drafts = std::fs::read_dir(home.data.join("drafts")).unwrap();
    let contents: Vec<_> = drafts
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "txt"))
        .map(|path| std::fs::read_to_string(path).unwrap())
        .collect();
    assert_eq!(contents, ["First\nSecond\n"]);
}

#[test]
fn the_owner_can_add_a_task_without_an_inbox_proposal() {
    strict(NOW);
    let mut home = prepare_step(
        &Setup {
            id: "owner-task",
            cli: &[],
            files: &[ZONE, PLAIN],
        },
        tempfile::tempdir().unwrap(),
        |home, _| {
            let name = home.data.file_name().unwrap().to_str().unwrap();
            std::fs::write(
                home.data
                    .with_file_name(format!(".{name}.careerbrew-test-owner")),
                "",
            )
            .unwrap();
        },
    );
    let name = home.data.file_name().unwrap().to_str().unwrap();
    home.oracle_inputs.push(
        home._dir
            .path()
            .join("snap")
            .join(format!(".{name}.careerbrew-test-owner")),
    );
    with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    with_env(&mut home, "TZ", "UTC");
    let (seen, _) = compare_live(
        &home,
        &["work", "task", "Synthetic owner task", "--hours", "2"],
        true,
        "owner adds a task",
    );
    assert_eq!(seen.stdout, "added t001\n");
    assert!(seen
        .files
        .iter()
        .any(|file| file.starts_with("work/tasks.yaml ")));
    assert!(!seen.files.iter().any(|file| file.starts_with("day/inbox")));
}
