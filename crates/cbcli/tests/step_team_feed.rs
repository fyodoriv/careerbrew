//! Team feed visibility, ordering, project matching and research.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;

use common::*;
use oracle::{compare_live, prepare_setup};
use terminal::{assert_same_tty, observe_tty};
const NOW: &str = "2026-11-20T09:00:00+00:00";
const EVENTS: (&str, &str) = (
    "work/feed/events.jsonl",
    r#"{"id":"old","at":"2026-11-13T08:59:59Z","team":["T"],"title":"Expired"}
{"id":"first","at":"2026-11-13T09:00:00Z","team":["T"],"title":"Boundary"}
{"id":"direct","at":"2026-11-19T11:00:00Z","source":"chat","channel":"garden","team":["T","R"],"title":"Check SyntheticBirch","research":[{"url":"https://example.com/a","opened":true,"summary":"SyntheticBirch"},{"url":"https://example.com/b","opened":false,"reason":"offline"}],"links":["https://example.com/a","https://example.com/b","https://example.com/c"]}
{"id":"other","at":"2026-11-20T08:25:00Z","team":[],"title":"Unrelated"}
{"id":"noise","at":"2026-11-20T08:26:00Z","team":["T"],"triage":"noise","title":"Noise"}
{"id":"personal","at":"2026-11-20T08:27:00Z","team":["T"],"personal":true,"title":"Personal"}
"#,
);
const PROJECTS:(&str,&str)=("work/projects.yaml","projects:\n  garden:\n    sources: [{kind: chat, ref: '#garden'}]\n  retired:\n    archived_at: '2026-11-01'\n    sources: [{kind: chat, ref: '#garden'}]\n");
const PLAIN: (&str, &str) = (".plaintext", "");
fn home(files: &'static [(&'static str, &'static str)]) -> Home {
    strict(NOW);
    prepare_setup(&Setup {
        id: "team-feed",
        cli: &[],
        files,
    })
}

#[test]
fn pipe_hides_titles_and_terminal_limits_after_counting() {
    let h=home(&[PLAIN,EVENTS,PROJECTS,
        ("plugins.lock.json",r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#),
        ("plugins/example-plugin/careerbrew-plugin.yaml","name: example-plugin\nversion: '1'\nsensitive_terms: terms.txt\npolicy:\n  agent_may_read_business: false\n"),
        ("plugins/example-plugin/terms.txt","SyntheticBirch\n")]);
    let args = ["work", "team", "feed", "--days", "7", "--top", "1"];
    let (out, _) = compare_live(&h, &args, true, "counts only");
    assert_eq!(out.code, Some(0));
    assert!(out
        .stdout
        .starts_with("2 teammate event(s) in the last 7 day(s): 1 match a project"));
    assert!(out.stdout.contains("1 link(s) to research\ntitles hidden"));
    assert!(!out.stdout.contains("direct"));
    assert_same_tty(&h, &args, "one event with research");
    let shown = observe_tty(&h, &args, &Side::Native).stdout;
    assert!(shown.contains("Check [REDACTED]  [garden]  (direct)"));
    assert!(shown.contains("not researched yet"));
    assert!(!shown.contains("SyntheticBirch") && !shown.contains("Boundary"));
}

#[test]
fn short_window_empty_and_bad_feed_untouched() {
    let h = home(&[PLAIN, EVENTS]);
    let args = ["work", "team", "feed", "--days", "0"];
    let (out, _) = compare_live(&h, &args, true, "empty window");
    assert!(out.stdout.starts_with("no kept teammate events"));
    let h = home(&[PLAIN, ("work/feed/events.jsonl", "{")]);
    assert_refused_unwritten(&h, &args, "broken events");
}

#[test]
fn project_patterns_match_ticket_keys_inside_titles() {
    let h = home(&[
        PLAIN,
        ("settings.yaml", "project_priority: ['garden=PROJ-*']\n"),
        ("work/projects.yaml", "projects: {garden: {sources: []}}\n"),
        (
            EVENTS.0,
            r#"{"id":"ticket","at":"2026-11-20T08:20:00Z","team":["T"],"title":"Fix PROJ-42"}
"#,
        ),
    ]);
    let args = ["work", "team", "feed", "--days", "7"];
    let (out, _) = compare_live(&h, &args, true, "ticket key");
    assert!(out.stdout.contains("1 match a project"));
    assert_same_tty(&h, &args, "ticket key on terminal");
    assert!(observe_tty(&h, &args, &Side::Native)
        .stdout
        .contains("Fix PROJ-42  [garden]"));
}

#[test]
fn a_standard_becomes_a_ticket_only_for_a_named_prefix() {
    const ISO: (&str, &str) = (
        EVENTS.0,
        r#"{"id":"ticket","at":"2026-11-20T08:20:00Z","team":["T"],"title":"Fix ISO-42"}
"#,
    );
    const GARDEN: (&str, &str) = ("work/projects.yaml", "projects: {garden: {sources: []}}\n");
    let args = ["work", "team", "feed", "--days", "7"];
    let h = home(&[
        PLAIN,
        ISO,
        GARDEN,
        ("settings.yaml", "project_priority: ['garden=ISO-*']\n"),
    ]);
    let (out, _) = compare_live(&h, &args, true, "configured standard");
    assert!(out.stdout.contains("1 match a project"));
    let h = home(&[
        PLAIN,
        ISO,
        GARDEN,
        ("settings.yaml", "project_priority: ['garden=IS?-*']\n"),
    ]);
    let (out, _) = compare_live(&h, &args, true, "unnamed standard");
    assert!(out.stdout.contains("0 match a project"));
}
