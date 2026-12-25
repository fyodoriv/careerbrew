//! Recorded native proofs for the unassigned rows of #2088.

mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::{strict, Setup};
use oracle::{assert_same, prepare_setup};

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
    assert_same(&home, &["day", "inbox"], true, "inbox count after cut");
}
