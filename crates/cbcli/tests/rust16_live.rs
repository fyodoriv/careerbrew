//! Day-end coverage that reads a real write timestamp and compares live Python.
mod common;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";

const GROW_GOAL: &str = "queue:\n- id: loop\n  kind: interview\n  title: Practice the loop\n  date: '2026-11-30'\n  company: Example Widgets\n  topics: []\n  minutes_per_day: 30\n- id: g1\n  kind: grow\n  title: Grow into AI engineering\n  topics: [ai engineering]\n  minutes_per_day: 30\n  set_at: '2026-10-01T09:00:00+00:00'\n";

const GROW_TASKS: &str = "tasks:\n- {id: t001, title: Add LLM timeouts and retries, status: done, actual_h: 1.0, done_at: '2026-11-20T08:00:00'}\n- {id: t002, title: Fix the login redirect, status: done, actual_h: 3.0, done_at: '2026-11-20T08:00:00'}\n- {id: t003, title: Add vector search to the docs, status: open, estimate_h: 2.0, due: '2026-11-20'}\n";

// Live: `day end` prints the write time of a file that it has just made.
#[test]
fn day_end_with_a_growth_goal_saves_the_counts_like_python() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "end-grow-goal",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            ("goals.yaml", GROW_GOAL),
            ("work/tasks.yaml", GROW_TASKS),
        ],
    });
    with_env(&mut home, "CAREERBREW_NATIVE_BIN", BIN);
    for args in [&["day", "end"][..], &["day", "end", "--json"][..]] {
        let (got, _) = compare_live(&home, args, true, "a first end with a grow goal");
        assert!(got
            .files
            .iter()
            .any(|f| f.starts_with("growth/days.jsonl ")));
        assert!(got.events.iter().any(|row| row.contains("growth.day")));
    }
    restore(&home);
    let first = observe_current(&home, &["day", "end"], &Side::Native);
    assert_eq!(first.code, Some(0), "{first:?}");
    // The ended day is where the next runs start.
    std::fs::remove_file(home.data.join("logs/events.jsonl")).unwrap();
    let live = home.home.parent().unwrap();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    common::copy_tree(live, &snap);
    for args in [&["day", "end"][..], &["day", "end", "--json"][..]] {
        let (got, _) = compare_live(&home, args, true, "a repeated end with a grow goal");
        assert!(got.events.iter().any(|row| row.contains("growth.day")));
    }
}
