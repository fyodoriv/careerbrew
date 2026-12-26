//! Recorded native proofs for the unassigned rows of #2088.

mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{observe, strict, Setup, Side};
use oracle::{answer, prepare_setup, result, start};

#[test]
fn work_project_show_matches_python() {
    strict("2026-11-20T09:00:00");
    let home = prepare_setup(&Setup {
        id: "map-2088-project-show",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/projects.yaml",
                concat!(
                    "projects:\n  alpha:\n    memory: ''\n    stale_after_days: 7\n",
                    "    sources: []\n    tasks:\n    - t1\n    - t2\n",
                ),
            ),
            (
                "work/tasks.yaml",
                concat!(
                    "tasks:\n- id: t1\n  title: Synthetic open task\n  status: open\n",
                    "- id: t2\n  title: Synthetic done task\n  status: done\n",
                ),
            ),
        ],
    });
    let args = &["work", "project", "show", "alpha"];
    let want = answer("project-show-next", start(&home, args), || {
        result(&observe(&home, args, &Side::Python))
    });
    let native = observe(&home, args, &Side::Native);
    assert_eq!(native.code, Some(0), "{native:?}");
    assert!(native.stdout.lines().any(|line| line.trim() == "next: t1"));
    assert!(!native.stdout.contains("next: t2"));
    assert_eq!(result(&native), want);
}

#[test]
fn an_inbox_cut_counts_the_hidden_items_and_names_the_total() {
    strict("2026-11-30T09:00:00");
    let mut tasks = String::from("tasks:\n");
    for n in 1..=105 {
        tasks.push_str(&format!(
            "- id: t{n}\n  title: Synthetic task {n}\n  status: proposed\n  source: agent\n  why: reason {n}\n"
        ));
    }
    let files: &'static [(&str, &str)] = Box::leak(Box::new([
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        ("work/tasks.yaml", Box::leak(tasks.into_boxed_str()) as &str),
    ]));
    let home = prepare_setup(&Setup {
        id: "map-2088-unowned-inbox",
        cli: &[],
        files,
    });
    let args = &["day", "inbox"];
    // The pinned console adds a dispatch event before calling the Python
    // handler. Compare the two handlers' answers, files and events directly.
    let want = answer("inbox-count", start(&home, args), || {
        result(&observe(&home, args, &Side::Python))
    });
    let native = observe(&home, args, &Side::Native);
    assert_eq!(native.code, Some(0), "{native:?}");
    assert_eq!(result(&native), want);
}
