//! rust-09 native handlers: `"work.task-set"` and `"work.done"` must match
//! the Python console script byte for byte (stdout, exit code, data-root
//! files, event rows) in synthetic homes, and refuse every input
//! they do not port. All task text here is synthetic.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use oracle::{assert_same, compare_live, prepare_setup};

const NOW: &str = "2026-11-20T09:00:00";

/// The exact text `store.write_yaml` writes for these tasks.
const TASKS: &str = "tasks:\n- id: t001\n  title: Write the parser\n  impact: 3\n  urgency: 3\n  estimate_h: 1.0\n- id: t002\n  title: Review the notes\n  impact: 2\n  urgency: 4\n  estimate_h: 2.5\n  status: done\n  actual_h: 2.0\n- id: t003\n  title: Plan the tests\n  impact: 4\n  urgency: 2\n  estimate_h: 0.1\n  status: accepted\n  source: agent\n";

fn python_answer(home: &Home, args: &[&str]) -> Observed {
    let key = format!("control/{}", oracle::next_case());
    oracle::observed(oracle::answer(&key, oracle::start(home, args), || {
        oracle::result(&observe(home, args, &Side::Python))
    }))
}

fn tasks_setup() -> Home {
    prepare_setup(&Setup {
        id: "work-tasks",
        cli: &[],
        files: &[(".plaintext", ""), ("work/tasks.yaml", TASKS)],
    })
}

fn check(home: &Home, words: &[&str], must_serve: bool, label: &str) -> bool {
    assert_same(home, words, must_serve, label)
}

#[test]
fn configured_mail_and_review_defer_before_requests_when_a_proxy_is_set() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "mail-and-review-proxy",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "mail.yaml",
                "accounts: [{kind: graph, token: 'env:MISSING_SYNTHETIC'}]\n",
            ),
            (
                "work/connectors.yaml",
                "connectors: [{kind: github, token: 'env:MISSING_SYNTHETIC'}]\n",
            ),
        ],
    });
    with_env(&mut home, "HTTPS_PROXY", "socks5://127.0.0.1:9");
    for args in [
        &["mail", "scan"][..],
        &[
            "work",
            "review-ask",
            "https://github.com/example/demo/pull/1",
        ],
    ] {
        assert_refused_unwritten(&home, args, "configured proxy");
    }
}

#[test]
fn work_task_commands_refuse_what_they_do_not_port() {
    strict(NOW);
    let sealed = prepare_setup(&Setup {
        id: "work-tasks-sealed",
        cli: &[],
        files: &[("work/tasks.yaml", TASKS)],
    });
    assert_same(
        &sealed,
        &["work", "task-set", "t001", "--impact", "2"],
        true,
        "work-tasks-sealed",
    );
    let odd = prepare_setup(&Setup {
        id: "work-tasks-odd",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/tasks.yaml", "tasks: [{id: t001, impact: 3}]\n"),
        ],
    });
    let linked = prepare_setup(&Setup {
        id: "work-tasks-linked",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  impact: 3\n  link: https://example.com/a\n",
            ),
        ],
    });
    for home in [&odd, &linked] {
        for (words, label) in [
            (
                vec!["work", "task-set", "t001", "--impact", "2"],
                "work.task-set: refused",
            ),
            (vec!["work", "done", "t001", "1"], "work.done: refused"),
        ] {
            assert!(!check(home, &words, false, label), "{label}: served");
        }
    }
    let complete = prepare_setup(&Setup {
        id: "legacy-task-link",
        cli: &[],
        files: &[(".plaintext", ""), ("work/tasks.yaml", "tasks:\n- {id: t001, title: Ping, impact: 4, urgency: 4, estimate_h: 0.5, status: open, source: user, link: 'https://example.com/ticket'}\n")],
    });
    assert_same(
        &complete,
        &["work", "done", "t001", "0.5"],
        true,
        "US-70 migrate link on save",
    );
}

#[test]
fn false_and_zero_legacy_links_leave_no_url_on_save() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "empty-legacy-links",
        cli: &[],
        files: &[(".plaintext", ""), ("work/tasks.yaml", "tasks:\n- {id: t001, title: First, impact: 4, urgency: 4, estimate_h: 1, status: open, source: user, link: false}\n- {id: t002, title: Second, impact: 3, urgency: 3, estimate_h: 1, status: open, source: user, link: 0}\n")],
    });
    let (got, _) = compare_live(
        &home,
        &["work", "done", "t001", "1"],
        true,
        "empty legacy task links",
    );
    assert_eq!(got.code, Some(0), "{got:?}");
    let saved = std::fs::read_to_string(home.data.join("work/tasks.yaml")).unwrap();
    let data = careerbrew_setup::value::yaml_read(&saved).unwrap();
    let rows = data["tasks"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert!(
            row.get("link").is_none() && row.get("links").is_none(),
            "{row}"
        );
    }
}

/// With terms to redact, every `say` line of the `work` commands comes out
/// as Python writes it, errors included.
#[test]
fn work_commands_redact_as_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "work-tasks-redaction",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/tasks.yaml", TASKS),
            ("profile.yaml", "name: urgency\n"),
            (
                "sensitive-terms.txt",
                "planned\nunknown\nconnector\nproject\nexpected impact\n",
            ),
        ],
    });
    for words in [
        &["work", "task-set", "t001", "--impact", "2"][..],
        &["work", "task-set", "t009", "--impact", "2"],
        &["work", "done", "t001", "1"],
        &["work", "impact", "t003", "--who", "ops"],
        &["work", "feed", "pull"],
        &["work", "review-ask", "https://example.com/acme/shop/pull/7"],
        &["work", "priority", "show"],
        &["work", "priority", "set", "acme", "--match", "*acme*"],
    ] {
        check(&home, words, true, "work terms");
        let native = observe(&home, words, &Side::Native);
        assert!(native.stdout.contains("[REDACTED]"), "{}", native.stdout);
    }
}

/// A term with a line break. Its letters match inside one `say` line, and
/// never across two: Python redacts each `say` text on its own.
#[test]
fn a_term_with_a_line_break_redacts_as_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "work-line-break-term",
        cli: RANKED,
        files: &[
            (".plaintext", ""),
            ("work/tasks.yaml", PRIORITY_TASKS),
            (
                "profile.yaml",
                "sensitive:\n- \"rank\\n1 first\"\n- \"today\\nchange it\"\n",
            ),
        ],
    });
    let words = &["work", "priority", "show"];
    check(&home, words, true, "line-break term");
    let native = observe(&home, words, &Side::Native);
    assert!(native.stdout.contains("[REDACTED]"), "{}", native.stdout);
    assert!(
        native.stdout.contains("today\nchange it"),
        "{}",
        native.stdout
    );
}

/// Negative control: two grades differ in stdout and the stored file, so a
/// wrong native answer could not pass as equal.
#[test]
fn task_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = tasks_setup();
    let four = observe(
        &home,
        &["work", "task-set", "t001", "--impact", "4"],
        &Side::Native,
    );
    let five = python_answer(&home, &["work", "task-set", "t001", "--impact", "5"]);
    assert_ne!(four, five);
    assert_ne!(four.files, five.files);
    assert!(four.stdout.starts_with("t001: impact 4"));
    assert_eq!(four.code, Some(0));
}

// ---------- work priority ----------

/// Open tasks whose titles the priority globs match (and closed ones).
const PRIORITY_TASKS: &str = "tasks:\n- id: t001\n  title: Write the parser\n  impact: 3\n  urgency: 3\n  estimate_h: 1.0\n- id: t002\n  title: Fix the invoice page\n  impact: 3\n  urgency: 3\n  estimate_h: 1.0\n- id: t003\n  title: Write the invoice parser\n  impact: 3\n  urgency: 3\n  estimate_h: 1.0\n  status: done\n- id: t004\n  title: Read the notes\n  impact: 3\n  urgency: 3\n  estimate_h: 1.0\n  status: open\n- id: t005\n  title: Send the bill1\n  impact: 3\n  urgency: 3\n  estimate_h: 1.0\n";

const RANKED: &[&[&str]] = &[&[
    "config",
    "set",
    "project_priority",
    "billing=*invoice*|*bill?, parsers=*parser*, notes",
]];

fn ranked_home(id: &'static str) -> Home {
    prepare_setup(&Setup {
        id,
        cli: RANKED,
        files: &[(".plaintext", ""), ("work/tasks.yaml", PRIORITY_TASKS)],
    })
}

fn plain_home(id: &'static str) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[(".plaintext", "")],
    })
}

#[test]
fn work_priority_show_matches_python() {
    strict(NOW);
    // "work.priority.show": no ranking yet, then a ranking with counts.
    let empty = plain_home("priority-empty");
    check(
        &empty,
        &["work", "priority", "show"],
        true,
        "work.priority.show: none yet",
    );
    let ranked = ranked_home("priority-ranked");
    check(
        &ranked,
        &["work", "priority", "show"],
        true,
        "work.priority.show: ranked, with open task counts",
    );
}

#[test]
fn work_priority_set_matches_python() {
    strict(NOW);
    let empty = plain_home("priority-set-empty");
    let ranked = ranked_home("priority-set-ranked");
    // "work.priority.set": a first project, a new one, a move, new globs,
    // and each error Python prints.
    let first: Vec<(Vec<&str>, &str)> = vec![
        (vec!["work", "priority", "set", "acme"], "first project"),
        (
            vec!["work", "priority", "set", "acme", "--match", "*acme*"],
            "first project with a glob",
        ),
    ];
    for (words, label) in first {
        check(&empty, &words, true, label);
    }
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (
            vec!["work", "priority", "set", "tools", "--rank", "2"],
            "new project at rank 2",
        ),
        (
            vec!["work", "priority", "set", "notes", "--rank", "1"],
            "move to the top",
        ),
        (
            vec!["work", "priority", "set", "parsers", "--rank", "9"],
            "rank past the end",
        ),
        (
            vec![
                "work",
                "priority",
                "set",
                "billing",
                "--match",
                "*pay*",
                "--match",
                "*Invoice*",
            ],
            "new globs keep the rank",
        ),
        (
            vec![
                "work", "priority", "set", "tools", "--match", "a*", "b*", "--rank", "2",
                "--match", "c*",
            ],
            "grouped and repeated globs in order",
        ),
        (vec!["work", "priority", "set", "tools"], "new project last"),
        (
            vec!["work", "priority", "set", "notes", "--rank", "0"],
            "rank 0",
        ),
        (vec!["work", "priority", "set", "Bad"], "upper-case name"),
        (
            vec!["work", "priority", "set", "p", "--match", "x=y"],
            "a glob with =",
        ),
        (
            vec!["work", "priority", "set", "a,notes"],
            "a comma that lists notes twice",
        ),
    ];
    for (words, label) in cases {
        check(&ranked, &words, true, label);
    }
}

#[test]
fn work_priority_remove_matches_python() {
    strict(NOW);
    let ranked = ranked_home("priority-remove-ranked");
    let one = prepare_setup(&Setup {
        id: "priority-remove-one",
        cli: &[&["config", "set", "project_priority", "acme"]],
        files: &[(".plaintext", "")],
    });
    let empty = plain_home("priority-remove-empty");
    // "work.priority.remove": a middle one, the last one, and unknown ones.
    check(
        &ranked,
        &["work", "priority", "remove", "parsers"],
        true,
        "remove one",
    );
    check(
        &one,
        &["work", "priority", "remove", "acme"],
        true,
        "remove the last one",
    );
    check(
        &ranked,
        &["work", "priority", "remove", "nope"],
        true,
        "unknown project",
    );
    check(
        &empty,
        &["work", "priority", "remove", "nope"],
        true,
        "unknown, none yet",
    );
}

#[test]
fn work_priority_refuses_what_it_does_not_port() {
    strict(NOW);
    let sealed = prepare_setup(&Setup {
        id: "priority-sealed",
        cli: &[],
        files: &[],
    });
    assert_same(
        &sealed,
        &["work", "priority", "show"],
        true,
        "priority-sealed",
    );
    let projects = prepare_setup(&Setup {
        id: "priority-projects",
        cli: RANKED,
        files: &[(".plaintext", ""), ("work/projects.yaml", "projects: {}\n")],
    });
    let results = prepare_setup(&Setup {
        id: "priority-results",
        cli: RANKED,
        files: &[(".plaintext", ""), ("day/2026-11-20.jsonl", "")],
    });
    let ticket = prepare_setup(&Setup {
        id: "priority-ticket",
        cli: RANKED,
        files: &[
            (".plaintext", ""),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: Fix PROJ-12\u{301}\n",
            ),
        ],
    });
    let bracket = prepare_setup(&Setup {
        id: "priority-bracket",
        cli: &[&["config", "set", "project_priority", "acme=[ab]*"]],
        files: &[
            (".plaintext", ""),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: Alpha synthetic task\n",
            ),
        ],
    });
    for home in [&projects, &results, &ticket] {
        for (words, label) in [
            (
                vec!["work", "priority", "show"],
                "work.priority.show: populated",
            ),
            (
                vec!["work", "priority", "set", "zeta"],
                "work.priority.set: populated",
            ),
        ] {
            check(home, &words, true, label);
        }
    }
    for words in [
        &["work", "priority", "show"][..],
        &["work", "priority", "set", "zeta"],
    ] {
        check(&bracket, words, true, "bracket glob");
    }
    check(
        &projects,
        &["work", "priority", "remove", "notes"],
        true,
        "work.priority.remove: populated",
    );
}

/// Negative control: two rankings differ in stdout and settings.yaml.
#[test]
fn priority_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = ranked_home("priority-control");
    let first = observe(
        &home,
        &["work", "priority", "set", "notes", "--rank", "1"],
        &Side::Native,
    );
    let second = python_answer(&home, &["work", "priority", "set", "notes", "--rank", "2"]);
    assert_ne!(first, second);
    assert_ne!(first.files, second.files);
    assert_eq!(first.code, Some(0));
}

// ---------- work impact ----------

/// Tasks with competencies, a stored impact (seven links, a "Not sure:"
/// result) and none, in the exact text `store.write_yaml` writes.
const IMPACT_TASKS: &str = "tasks:\n- id: t001\n  title: Write the parser\n  impact: 3\n  urgency: 3\n  estimate_h: 1.0\n  competencies:\n  - delivery\n  - design\n- id: t002\n  title: 'fix: latency in review'\n  impact: 2\n  urgency: 4\n  estimate_h: 2.5\n  expected_impact:\n    who: the team\n    hypothesis: fewer pages\n  measured_impact:\n    result: 'Not sure: maybe'\n    evidence:\n    - https://example.com/a\n    - https://example.com/b\n    - https://example.com/c\n    - https://example.com/d\n    - https://example.com/e\n    - https://example.com/f\n    - https://example.com/g\n    at: '2026-11-19T10:00:00+00:00'\n- id: t003\n  title: Plan the tests\n  impact: 4\n  urgency: 2\n  estimate_h: 0.5\n";

fn impact_home(id: &'static str, extra: &[(&'static str, &'static str)]) -> Home {
    let mut files: Vec<(&'static str, &'static str)> =
        vec![(".plaintext", ""), ("work/tasks.yaml", IMPACT_TASKS)];
    files.extend_from_slice(extra);
    let files: &'static [(&'static str, &'static str)] = Box::leak(files.into_boxed_slice());
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

#[test]
fn work_impact_matches_python() {
    strict(NOW);
    let home = impact_home("impact-tasks", &[]);
    let zoned = impact_home(
        "impact-zoned",
        &[
            ("settings.yaml", "timezone: Asia/Tokyo\n"),
            (
                "work/evidence.jsonl",
                "{\"at\": \"2026-11-01T09:00:00+00:00\", \"id\": \"note:x\", \"impact\": \"\", \"kind\": \"note\", \"origin\": \"user\", \"tags\": [], \"title\": \"Old\"}\n",
            ),
        ],
    );
    // "work.impact": the plan, a result with links, merges, the cap, the
    // "Not sure:" prefix, whitespace, the cut, and each error.
    let long = "word ".repeat(80);
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (
            vec![
                "work",
                "impact",
                "t001",
                "--expect",
                "  fewer   bugs ",
                "--who",
                "the users",
                "--metric",
                "bug count",
            ],
            "expect, who, metric",
        ),
        (vec!["work", "impact", "t003", "--who", "ops"], "who only"),
        (
            vec![
                "work",
                "impact",
                "t001",
                "--result",
                "bugs  down 40%",
                "--evidence",
                "https://example.com/pr/1",
                "--evidence",
                " https://example.com/dash ",
                "--evidence",
                "https://example.com/pr/1",
                "--evidence",
                "  ",
            ],
            "result with links, deduped",
        ),
        (
            vec![
                "work",
                "impact",
                "t002",
                "--result",
                "pages down",
                "--evidence",
                "https://example.com/h",
                "--evidence",
                "https://example.com/i",
                "--evidence",
                "https://example.com/a",
            ],
            "merged links, capped at 8",
        ),
        (
            vec![
                "work",
                "impact",
                "t003",
                "--result",
                "unclear",
                "--not-sure",
            ],
            "not sure",
        ),
        (
            vec![
                "work",
                "impact",
                "t003",
                "--result",
                "Not sure: maybe",
                "--not-sure",
            ],
            "not sure, prefix kept",
        ),
        (
            vec!["work", "impact", "t003", "--result", "   "],
            "a blank result",
        ),
        (
            vec![
                "work",
                "impact",
                "t002",
                "--evidence",
                "https://example.com/z",
            ],
            "evidence only",
        ),
        (
            vec!["work", "impact", "t003", "--expect", long.as_str()],
            "the 300-character cut",
        ),
        (vec!["work", "impact", "t001"], "nothing to record"),
        (
            vec!["work", "impact", "t001", "--evidence", "  "],
            "nothing to record: blank link",
        ),
        (
            vec!["work", "impact", "t009", "--who", "ops"],
            "unknown task",
        ),
    ];
    for (words, label) in cases.iter() {
        check(&home, words, true, label);
    }
    check(
        &zoned,
        &[
            "work",
            "impact",
            "t001",
            "--result",
            "faster",
            "--evidence",
            "https://example.com/q",
        ],
        true,
        "a zone setting and an existing evidence file",
    );
    let dupes = prepare_setup(&Setup {
        id: "impact-dupes",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: A\n  measured_impact:\n    evidence:\n    - https://example.com/a\n    - https://example.com/a\n",
            ),
        ],
    });
    check(
        &dupes,
        &[
            "work",
            "impact",
            "t001",
            "--evidence",
            "https://example.com/b",
        ],
        true,
        "stored duplicate links collapse",
    );
}

#[test]
fn work_impact_refuses_what_it_does_not_port() {
    strict(NOW);
    let sealed = prepare_setup(&Setup {
        id: "impact-sealed",
        cli: &[],
        files: &[("work/tasks.yaml", IMPACT_TASKS)],
    });
    assert_same(
        &sealed,
        &["work", "impact", "t001", "--result", "ok"],
        true,
        "impact-sealed",
    );
    let odd = prepare_setup(&Setup {
        id: "impact-odd",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "work/tasks.yaml",
                "tasks:\n- id: t001\n  title: A\n  measured_impact: done\n",
            ),
        ],
    });
    let redacted = impact_home(
        "impact-redaction",
        &[("profile.yaml", "name: Synthetic Person\n")],
    );
    // Impact redacts the profile terms itself, so this home is served.
    assert!(check(
        &redacted,
        &[
            "work",
            "impact",
            "t001",
            "--result",
            "Synthetic Person approved"
        ],
        true,
        "work.impact: redacted"
    ));
    assert!(!check(
        &odd,
        &["work", "impact", "t001", "--result", "ok"],
        false,
        "work.impact: refused"
    ));
    let home = impact_home("impact-unicode", &[]);
    check(
        &home,
        &["work", "impact", "t001", "--result", "caf\u{e9}"],
        true,
        "work.impact: non-ASCII text",
    );
}

/// Negative control: two results print the same line but store different
/// files (the task and the note), so a wrong write could not pass as equal.
#[test]
fn impact_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = impact_home("impact-control", &[]);
    let first = observe(
        &home,
        &["work", "impact", "t001", "--result", "one"],
        &Side::Native,
    );
    let second = python_answer(&home, &["work", "impact", "t001", "--result", "two"]);
    assert_eq!(first.code, Some(0));
    assert_eq!(first.stdout, second.stdout);
    assert_ne!(first.files, second.files);
}

// ---------- wave 10b: work feed pull and work review-ask with no sources ----------

fn empty_home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

#[test]
fn work_feed_pull_matches_python_with_no_sources() {
    strict(NOW);
    // "work.feed.pull": no sources or connectors anywhere.
    let plain = empty_home("feed-pull-plain", &[(".plaintext", "")]);
    assert!(check(
        &plain,
        &["work", "feed", "pull"],
        true,
        "work.feed.pull: no sources"
    ));
    let bare = empty_home("feed-pull-bare", &[]);
    assert!(check(
        &bare,
        &["work", "feed", "pull"],
        true,
        "work.feed.pull: no sources, default home"
    ));
    // An empty list is no source; a listed source needs its reader.
    let sources = empty_home(
        "feed-pull-sources",
        &[(".plaintext", ""), ("work/sources.yaml", "sources: []\n")],
    );
    assert!(check(
        &sources,
        &["work", "feed", "pull"],
        true,
        "work.feed.pull: empty sources"
    ));
    // Python reads only the kinds with a feed reader, so a git source is no
    // connector (#1995).
    let listed = empty_home(
        "feed-pull-listed",
        &[
            (".plaintext", ""),
            (
                "work/sources.yaml",
                "sources: [{kind: git, path: /nonexistent}]\n",
            ),
        ],
    );
    assert!(check(
        &listed,
        &["work", "feed", "pull"],
        true,
        "work.feed.pull: a source with no feed reader"
    ));
    // A connector with no token reference needs Python's message.
    let reader = empty_home(
        "feed-pull-reader",
        &[
            (".plaintext", ""),
            ("work/sources.yaml", "sources: [{kind: slack}]\n"),
        ],
    );
    assert_refused_unwritten(
        &reader,
        &["work", "feed", "pull"],
        "a connector with no token",
    );
    let connectors = empty_home(
        "feed-pull-connectors",
        &[
            (".plaintext", ""),
            ("work/connectors.yaml", "connectors: []\n"),
        ],
    );
    assert!(check(
        &connectors,
        &["work", "feed", "pull"],
        true,
        "work.feed.pull: empty connectors"
    ));
}

#[test]
fn work_review_ask_matches_python_without_a_connector() {
    strict(NOW);
    let home = empty_home("review-ask-plain", &[(".plaintext", "")]);
    // "work.review-ask": every case stops before any network read.
    let served: Vec<(Vec<&str>, &str)> = vec![
        (
            vec!["work", "review-ask", "https://example.com/acme/shop/pull/7"],
            "no github connector",
        ),
        (
            vec![
                "work",
                "review-ask",
                "https://example.com/acme/shop/pull/7",
                "--reviewer",
                "pat",
            ],
            "with a reviewer",
        ),
        (
            vec!["work", "review-ask", "http://example.com/a.b/c_d/pull/12/files"],
            "prefix match",
        ),
        (vec!["work", "review-ask", "not a link"], "not a link"),
        (
            vec!["work", "review-ask", "https://example.com/acme/shop/pulls/7"],
            "wrong path",
        ),
        (
            vec!["work", "review-ask", "https://example.com/acme/shop/pull/x"],
            "no number",
        ),
        (
            vec!["work", "review-ask", "https://example.com/ac+me/shop/pull/7"],
            "bad owner",
        ),
        (
            vec![
                "work",
                "review-ask",
                "https://example.com/acme/shop/pull/7/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            ],
            "long link",
        ),
        (
            vec![
                "work",
                "review-ask",
                "xttps://example.com/acme/shop/pull/7/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            ],
            "long bad link is cut at 80",
        ),
        (
            vec!["work", "review-ask", " https://example.com/acme/shop/pull/7 "],
            "spaces around",
        ),
    ];
    for (words, label) in &served {
        assert!(check(&home, words, true, label), "{label}");
    }
    // --check reads a file and then the network: Python runs it.
    assert!(!check(
        &home,
        &[
            "work",
            "review-ask",
            "not a link",
            "--check",
            "/nonexistent/draft.txt"
        ],
        false,
        "work.review-ask: --check refused"
    ));
    let sources = empty_home(
        "review-ask-sources",
        &[(".plaintext", ""), ("work/sources.yaml", "sources: []\n")],
    );
    assert!(check(
        &sources,
        &["work", "review-ask", "not a link"],
        true,
        "work.review-ask: empty sources"
    ));
    assert!(check(
        &home,
        &["work", "review-ask", "caf\u{e9}"],
        true,
        "work.review-ask: non-ASCII link"
    ));
}

/// Negative control: a link and a non-link print different lines, so a
/// wrong branch could not pass as equal.
#[test]
fn review_ask_comparison_detects_a_planted_difference() {
    strict(NOW);
    let home = empty_home("review-ask-control", &[(".plaintext", "")]);
    let link = observe(
        &home,
        &["work", "review-ask", "https://example.com/acme/shop/pull/7"],
        &Side::Native,
    );
    let other = python_answer(&home, &["work", "review-ask", "nope"]);
    assert_eq!(link.code, Some(2));
    assert_eq!(other.code, Some(2));
    assert_ne!(link.stdout, other.stdout);
}

const PLUGIN_LOCK: (&str, &str) = (
    "plugins.lock.json",
    r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
);
const PLUGIN_TERMS: (&str, &str) = ("plugins/example-plugin/terms.txt", "parser\n");

/// The task and priority commands read nothing from a plugin but its terms.
#[test]
fn work_commands_match_python_in_a_plugin_home() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "work-plugin",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/tasks.yaml", PRIORITY_TASKS),
            PLUGIN_LOCK,
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\nsensitive_terms: terms.txt\n",
            ),
            PLUGIN_TERMS,
        ],
    });
    for words in [
        &["work", "task-set", "t001", "--impact", "2"][..],
        &["work", "done", "t001", "1"],
        &["work", "impact", "t002", "--who", "ops"],
        &["work", "priority", "show"],
        &["work", "priority", "set", "parser", "--match", "*parser*"],
    ] {
        assert!(check(&home, words, true, "plugin home"));
    }
    let native = observe(
        &home,
        &["work", "priority", "set", "parser", "--match", "*parser*"],
        &Side::Native,
    );
    assert!(native.stdout.contains("[REDACTED]"), "{}", native.stdout);
    assert_same(&home, &["work", "feed", "pull"], true, "terms only");
    assert_same(
        &home,
        &["work", "review-ask", "https://example.com/acme/shop/pull/7"],
        true,
        "plugin with no connector",
    );
}

#[test]
fn incomplete_plugin_install_refuses_without_writing() {
    strict(NOW);
    let h = empty_home(
        "feed-no-plugin-folder",
        &[
            (".plaintext", ""),
            PLUGIN_LOCK,
            ("work/feed/events.jsonl", "{\"id\":\"existing\"}\n"),
        ],
    );
    for partially_installed in [false, true] {
        if partially_installed {
            std::fs::create_dir_all(h._dir.path().join("snap/data/plugins/example-plugin"))
                .unwrap();
        }
        for args in [
            &["work", "promo"][..],
            &["work", "review-ask", "https://example.com/test/repo/pull/1"],
            &["work", "feed", "pull"],
            &["work", "feed", "add", "/nonexistent/events.jsonl"],
        ] {
            assert_stopped_unwritten(&h, args, "missing registered plugin files");
        }
    }
}

#[test]
fn promo_refuses_a_remote_business_route_before_connecting() {
    strict(NOW);
    assert_remote_business_refused(&["work", "promo"]);
}

#[test]
fn promotion_and_review_policy_redact_their_reports() {
    strict(NOW);
    let mut h = empty_home(
        "plugin-promo-review",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            PLUGIN_LOCK,
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\nsensitive_terms: terms.txt\npolicy:\n  allowed_connectors: []\n  agent_may_read_business: false\n",
            ),
            ("plugins/example-plugin/terms.txt", "overall coverage\nplugin policy\n"),
        ],
    );
    native_checkout(&mut h);
    with_env(&mut h, "CAREERBREW_LLM", "off");
    for (args, term, code) in [
        (&["work", "promo"][..], "overall coverage", 0),
        (&["work", "promo", "--show"], "overall coverage", 3),
        (
            &["work", "review-ask", "https://example.com/test/repo/pull/1"],
            "plugin policy",
            2,
        ),
    ] {
        let (out, _) = compare_live(&h, args, true, term);
        assert_eq!(out.code, Some(code));
        assert!(out.stdout.contains("[REDACTED]"), "{}", out.stdout);
        assert!(!out.stdout.contains(term));
    }
    assert_same(
        &h,
        &["work", "review-ask", "bad link"],
        true,
        "parse before policy",
    );
}

#[test]
fn plugin_ladder_defers_and_a_plugin_without_github_says_so() {
    strict(NOW);
    let h = empty_home(
        "plugin-ladder-review",
        &[
            (".plaintext", ""),
            (
                "plugins.lock.json",
                r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1","origin":"plugin:example-plugin"}}}"#,
            ),
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\nprovides:\n  ladders: ladder.yaml\n  evidence_sources: inputs.yaml\n",
            ),
            ("plugins/example-plugin/ladder.yaml", "id: demo\n"),
            ("plugins/example-plugin/inputs.yaml", "sources: []\n"),
        ],
    );
    assert_refused_unwritten(&h, &["work", "promo"], "plugin ladder");
    let link = "https://example.com/test/repo/pull/1";
    for args in [
        &["work", "review-ask", link][..],
        &["work", "review-ask", link, "--check", "-"],
        &["work", "review-ask", "bad link"],
    ] {
        assert_same(&h, args, true, "plugin sources without GitHub");
    }
}

#[test]
fn plugin_terms_hide_words_in_the_feed_hint_and_draft_summary() {
    strict(NOW);
    let h = empty_home(
        "plugin-outputs",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            PLUGIN_LOCK,
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\nsensitive_terms: terms.txt\npolicy:\n  agent_may_read_business: false\n  allowed_routes: []\n  allowed_connectors: []\n",
            ),
            ("plugins/example-plugin/terms.txt", "connectors\npublic metrics\n"),
        ],
    );
    for (args, term) in [
        (&["work", "feed", "pull"][..], "connectors"),
        (&["work", "linkedin", "--show"], "public metrics"),
    ] {
        let (out, _) = compare_live(&h, args, true, term);
        assert_eq!(out.code, Some(0));
        assert!(out.stdout.contains("[REDACTED]"), "{}", out.stdout);
        assert!(!out.stdout.contains(term));
    }
}

#[test]
fn plugin_ladder_is_used_for_promotion_validation() {
    strict(NOW);
    let mut h = empty_home(
        "plugin-ladder-validation",
        &[
            (".plaintext", ""),
            (
                "plugins.lock.json",
                r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1","origin":"plugin:example-plugin"}}}"#,
            ),
            ("plugins/example-plugin/careerbrew-plugin.yaml", "name: example-plugin\nversion: '1'\nprovides: {ladders: ladder.yaml}\npolicy: {agent_may_read_business: false}\n"),
            ("plugins/example-plugin/ladder.yaml", "id: demo-steps\nname: Demo steps\nlevels: [senior]\ncompetencies: [{id: review, name: Review, weight: 1, signals: {keywords: [review]}, expect: {senior: 1}}]\n"),
        ],
    );
    native_checkout(&mut h);
    let (out, _) = compare_live(
        &h,
        &[
            "work",
            "promo",
            "--ladder",
            "demo-steps",
            "--level",
            "invalid",
        ],
        true,
        "plugin ladder level",
    );
    assert_eq!(out.code, Some(2));
    assert!(out.stdout.contains("level invalid not in ['senior']"));
}

#[test]
fn promotion_rejects_an_unknown_unicode_level_like_python() {
    strict(NOW);
    let mut home = empty_home("promo-unicode-level", &[(".plaintext", "")]);
    native_checkout(&mut home);
    let (want, _) = compare_live(
        &home,
        &["work", "promo", "--level", "未定"],
        true,
        "unknown Unicode promotion level",
    );
    assert_eq!(want.code, Some(2));
    assert!(want.stdout.contains("level 未定 not in"));
}

#[test]
fn plugin_sources_keep_the_feed_guard_and_hide_linkedin_metrics() {
    strict(NOW);
    let mut h = empty_home(
        "plugin-policy",
        &[
            (".plaintext", ""),
            PLUGIN_LOCK,
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\nprovides:\n  evidence_sources: sources.yaml\npolicy:\n  public_metrics: false\n  agent_may_read_business: true\n",
            ),
            ("plugins/example-plugin/sources.yaml", "sources: []\n"),
            (
                "work/evidence.jsonl",
                concat!(
                    r#"{"at":"2026-11-20T08:00:00+00:00","id":"n1","kind":"note","tags":["impact"],"title":"Reduced response time by 30%"}"#,
                    "\n"
                ),
            ),
        ],
    );
    assert_refused_unwritten(&h, &["work", "feed", "pull"], "plugin sources");
    with_env(&mut h, "CAREERBREW_LLM", "off");
    check(&h, &["work", "linkedin"], true, "metrics hidden");
    check(
        &h,
        &["work", "linkedin", "--role", "Engineer on 3 teams"],
        true,
        "metrics hidden",
    );

    let (shown, _) = compare_live(
        &h,
        &["work", "linkedin", "--show"],
        true,
        "hidden evidence metrics",
    );
    assert_eq!(shown.code, Some(0));
    let block = std::fs::read_to_string(h.data.join("out/linkedin.md")).unwrap();
    for output in [&block, &shown.stdout] {
        assert!(output.contains("Reduced response time"), "{output}");
        assert!(!output.contains("30%"), "{output}");
    }
}

#[test]
fn missing_plugin_folder_stays_missing_for_linkedin() {
    strict(NOW);
    let h = empty_home("feed-no-folder", &[(".plaintext", ""), PLUGIN_LOCK]);
    assert_refused_unwritten(&h, &["work", "linkedin"], "missing plugin folder");
}

#[test]
fn removed_plugin_terms_do_not_appear_in_a_refusal() {
    strict(NOW);
    let h = empty_home(
        "removed-plugin",
        &[
            (".plaintext", ""),
            PLUGIN_LOCK,
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\nsensitive_terms: terms.txt\n",
            ),
            PLUGIN_TERMS,
        ],
    );
    // Keep the lock but take away the entire installation, including the
    // term "parser". A refusal must never copy the role into its message.
    std::fs::rename(h.data.join("plugins"), h._dir.path().join("removed")).unwrap();
    let mut cmd = std::process::Command::new(BIN);
    base(&mut cmd, &h);
    let out = cmd
        .args(["work", "linkedin", "--role", "parser"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(64));
    assert!(out.stdout.is_empty());
    assert!(out.stderr.ends_with(b"native: unsupported work.linkedin\n"));
    assert!(!h.data.join("plugins").exists());
}

#[test]
fn linkedin_with_agent_access_prints_the_scrubbed_draft() {
    strict(NOW);
    let mut h = empty_home(
        "draft-agent-grant",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            PLUGIN_LOCK,
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\npolicy:\n  agent_may_read_business: true\n",
            ),
        ],
    );
    with_env(&mut h, "CAREERBREW_LLM", "off");
    check(&h, &["work", "linkedin", "--show"], true, "agent access");
}

/// Use an IPv4-mapped loopback address outside the local route allowlist.
/// Even a broken guard can only reach the test listener.
fn assert_remote_business_refused(args: &[&str]) {
    let mut h = empty_home(
        "plugin-business-route",
        &[
            (".plaintext", ""),
            ("machine.yaml", "role: personal\n"),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            PLUGIN_LOCK,
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\npolicy:\n  allowed_routes: [local]\n  agent_may_read_business: false\n",
            ),
        ],
    );
    let checkout = h._dir.path().join("checkout");
    std::fs::create_dir_all(checkout.join("config")).unwrap();
    let built = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::os::unix::fs::symlink(built.join("knowledge"), checkout.join("knowledge")).unwrap();
    std::fs::copy(
        built.join("pyproject.toml"),
        checkout.join("pyproject.toml"),
    )
    .unwrap();
    native_checkout(&mut h);
    with_env(&mut h, "CAREERBREW_NATIVE_REPO", checkout.to_str().unwrap());
    with_env(&mut h, "BUILD_ROOT", checkout.to_str().unwrap());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    h.aliases
        .push((format!("[::ffff:127.0.0.1]:{port}"), "<remote-model>"));
    h.oracle_inputs.push(checkout.join("config/models.yaml"));
    let configure = |host: &str| {
        std::fs::write(
            checkout.join("config/models.yaml"),
            format!("routes:\n  - name: local\n    private_data: true\n    base_url: http://{host}:{port}/v1\n"),
        ).unwrap();
    };
    // Rule out an earlier refusal caused by the synthetic checkout.
    configure("127.0.0.1");
    with_env(&mut h, "CAREERBREW_LLM", "off");
    assert_eq!(observe(&h, args, &Side::Native).code, Some(0));
    configure("[::ffff:127.0.0.1]");
    if args == ["work", "promo"] {
        assert_same(&h, args, true, "promotion skips all routes with models off");
    }
    with_env(&mut h, "CAREERBREW_LLM", "on");
    if args == ["work", "promo"] {
        assert_stopped_unwritten(&h, args, "non-local business route");
    } else {
        assert_refused_unwritten(&h, args, "non-local business route");
    }
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn a_granted_remote_business_route_is_served() {
    strict(NOW);
    let mut h = empty_home(
        "plugin-granted-route",
        &[
            (".plaintext", ""),
            ("machine.yaml", "role: personal\n"),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            PLUGIN_LOCK,
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\npolicy:\n  allowed_routes: [local]\n  allowed_hosts: [models.invalid]\n  agent_may_read_business: false\n",
            ),
        ],
    );
    let checkout = h._dir.path().join("checkout");
    std::fs::create_dir_all(checkout.join("config")).unwrap();
    let built = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::os::unix::fs::symlink(built.join("knowledge"), checkout.join("knowledge")).unwrap();
    std::fs::copy(
        built.join("pyproject.toml"),
        checkout.join("pyproject.toml"),
    )
    .unwrap();
    // A reserved name: no run reaches a server, so both sides fall back.
    std::fs::write(
        checkout.join("config/models.yaml"),
        "routes:\n  - name: local\n    private_data: true\n    base_url: https://models.invalid/v1\n",
    )
    .unwrap();
    h.oracle_inputs.push(checkout.join("config/models.yaml"));
    native_checkout(&mut h);
    with_env(&mut h, "CAREERBREW_NATIVE_REPO", checkout.to_str().unwrap());
    with_env(&mut h, "BUILD_ROOT", checkout.to_str().unwrap());
    with_env(&mut h, "CAREERBREW_LLM", "on");
    assert_same(&h, &["work", "promo"], true, "granted remote route");
}

#[test]
fn draft_refuses_a_remote_business_route_before_connecting() {
    strict(NOW);
    assert_remote_business_refused(&["work", "linkedin"]);
}

#[test]
fn work_priority_reads_and_overrides_a_plugin_priority_default() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "work-plugin-priority",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/tasks.yaml", PRIORITY_TASKS),
            PLUGIN_LOCK,
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults: {project_priority: [parsers]}\n",
            ),
            ("plugins/example-plugin/teams.yaml", "team-a: {}\n"),
        ],
    });
    for words in [
        &["work", "priority", "show"][..],
        &["work", "priority", "set", "notes", "--rank", "1"],
        &["work", "priority", "remove", "parsers"],
    ] {
        check(&home, words, true, "plugin default");
    }
}

#[test]
fn work_feed_and_review_ask_match_python_in_an_initialized_home() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "feed-init",
        cli: &[&["init"]],
        files: &[(".plaintext", "")],
    });
    for args in [
        &["work", "feed", "pull"][..],
        &["work", "review-ask", "not a link"],
    ] {
        assert!(check(&home, args, true, "after init"), "{args:?}");
    }
    let args: &[&[&str]] = &[
        &["work", "feed", "pull"],
        &["work", "review-ask", "not a link"],
    ];
    assert_parity_after_init_with(
        prepare_setup,
        assert_same,
        ["feed-terms", "feed-sealed"],
        args,
        args,
    );
}

/// `sources: null` stops Python; `sources: {}` holds no source.
#[test]
fn work_feed_pull_matches_python_with_a_null_or_empty_map() {
    strict(NOW);
    let cases: [(&'static str, &'static [(&'static str, &'static str)]); 2] = [
        (
            "feed-pull-null",
            &[(".plaintext", ""), ("work/sources.yaml", "sources: null\n")],
        ),
        (
            "feed-pull-map",
            &[(".plaintext", ""), ("work/sources.yaml", "sources: {}\n")],
        ),
    ];
    for (id, files) in cases {
        check(&empty_home(id, files), &["work", "feed", "pull"], false, id);
    }
}

/// A sealed source file with no key is refused, and no key is made for it.
#[test]
fn work_feed_pull_makes_no_key_for_a_sealed_source_file() {
    strict(NOW);
    let cases: [(&'static str, &'static [(&'static str, &'static str)]); 2] = [
        (
            "feed-pull-sealed-sources",
            &[("work/sources.yaml", "CBV1\nsynthetic\n")],
        ),
        (
            "feed-pull-sealed-connectors",
            &[("work/connectors.yaml", "CBV1\nsynthetic\n")],
        ),
    ];
    for (id, files) in cases {
        let home = empty_home(id, files);
        assert_refused_unwritten(&home, &["work", "feed", "pull"], id);
        assert!(!std::path::Path::new(&home.key).exists(), "{id}: a new key");
    }
}

#[test]
fn feed_pull_reads_a_plugin_outlook_device_source_like_python() {
    strict(NOW);
    let mut h = empty_home(
        "plugin-outlook-device-feed",
        &[
            (".plaintext", ""),
            (
                "plugins.lock.json",
                r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1","origin":"plugin:example-plugin"}}}"#,
            ),
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\nprovides: {evidence_sources: sources.yaml}\npolicy: {agent_may_read_business: false, allowed_connectors: [outlook]}\n",
            ),
            (
                "plugins/example-plugin/sources.yaml",
                "sources: [{kind: outlook, auth: device, client_id: demo-client, token: 'env:CB_PULL_TEST'}]\n",
            ),
        ],
    );
    let fixtures = h._dir.path().join("http-fixtures");
    copy_tree(&repo().join("tests/fixtures/http/feed"), &fixtures);
    let login = fixtures.join("login.microsoftonline.com");
    std::fs::create_dir(&login).unwrap();
    std::fs::write(
        login.join("organizations_oauth2_v2.0_token.json"),
        r#"{"access_token":"synthetic-access","expires_in":3600}"#,
    )
    .unwrap();
    h.oracle_inputs.push(fixtures.clone());
    with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    with_env(&mut h, "CAREERBREW_NOW", "2026-10-22T09:00:00+00:00");
    with_env(&mut h, "CB_PULL_TEST", "synthetic");
    let (out, _) = compare_live(
        &h,
        &["work", "feed", "pull"],
        true,
        "plugin Outlook device feed",
    );
    assert_eq!(out.code, Some(0), "{out:?}");
    assert!(out.stdout.contains("pulled 1 source(s)"));
    let feed = std::fs::read_to_string(h.data.join("work/feed/events.jsonl")).unwrap();
    assert!(feed.contains("plugin:example-plugin"));
    assert!(!feed.contains("synthetic-access"));

    let snap = h._dir.path().join("snap/data");
    std::fs::write(
        snap.join("plugins/example-plugin/careerbrew-plugin.yaml"),
        "name: example-plugin\nversion: '1'\nprovides: {evidence_sources: sources.yaml}\npolicy: {agent_may_read_business: false, allowed_connectors: [outlook, pagerduty]}\n",
    )
    .unwrap();
    std::fs::create_dir_all(snap.join("work")).unwrap();
    std::fs::write(
        snap.join("work/connectors.yaml"),
        "connectors: [{kind: pagerduty, token: 'env:CB_PULL_TEST'}]\n",
    )
    .unwrap();
    // Connector completion can race with another connector or its ingest.
    // Keep file bytes and the relative order of every other event exact.
    let observe_mixed = |side: &Side| {
        let mut result = observe(&h, &["work", "feed", "pull"], side);
        let (mut connectors, rest): (Vec<_>, Vec<_>) = result.events.into_iter().partition(|row| {
            row.split(';')
                .any(|field| field == r#"event": "connector.feed""#)
        });
        assert_eq!(connectors.len(), 2, "{connectors:?}");
        connectors.sort();
        result.events = connectors.into_iter().chain(rest).collect();
        result
    };
    let args = ["work", "feed", "pull"];
    let expected = oracle::answer("feed/mixed", oracle::start(&h, &args), || {
        let mixed = observe_mixed(&Side::Python);
        assert_eq!(observe_mixed(&Side::Console), mixed);
        oracle::result(&mixed)
    });
    let mixed = observe_mixed(&Side::Native);
    assert_eq!(mixed.code, Some(0), "{mixed:?}");
    assert!(mixed.stdout.contains("pulled 2 source(s)"));
    assert_eq!(oracle::result(&mixed), expected);
}

#[test]
fn feed_pull_keeps_stored_rows_and_obeys_the_connector_policy() {
    strict(NOW);
    const OLD: (&str, &str) = (
        "work/feed/events.jsonl",
        "{\"id\":\"prior\",\"at\":\"2026-10-20T12:00:00Z\",\"source\":\"mail\",\"title\":\"Earlier\",\"triage\":\"fyi\",\"personal\":false}\n",
    );
    const PAGES: (&str, &str) = (
        "work/connectors.yaml",
        "connectors:\n- kind: pagerduty\n  token: env:CB_PULL_TEST\n",
    );
    const CHAT: (&str, &str) = (
        "work/connectors.yaml",
        "connectors:\n- kind: slack\n  token: env:CB_PULL_TEST\n",
    );
    const OUTLOOK: (&str, &str) = (
        "work/connectors.yaml",
        "connectors:\n- kind: outlook\n  token: env:CB_PULL_TEST\n",
    );
    const PLAIN: (&str, &str) = (".plaintext", "");
    const ARGS: &[&str] = &["work", "feed", "pull"];
    const ORIGINAL: (&str, &str) = (
        "work/feed/originals.jsonl",
        r#"{"id":"prior","at":"2026-10-20T12:00:00Z","original":{"counter":18446744073709551617}}
"#,
    );
    const EMPTY_QUERIES: (&str, &str) = (
        "work/connectors.yaml",
        "connectors: [{kind: slack, token: 'env:CB_PULL_TEST', feed_queries: []}]",
    );
    let fixtures = repo().join("tests/fixtures/http/feed");
    for (label, mut h) in [
        ("page", empty_home("page", &[PLAIN, OLD, ORIGINAL, PAGES])),
        ("default searches", empty_home("default-searches", &[PLAIN, OLD, EMPTY_QUERIES])),
        ("chat", empty_home("chat", &[PLAIN, OLD, CHAT])),
        ("outlook", empty_home("outlook", &[PLAIN, OLD, OUTLOOK])),
        ("granted", empty_home("feed-pull-granted", &[
            PLAIN, OLD, PAGES, PLUGIN_LOCK,
            ("plugins/example-plugin/careerbrew-plugin.yaml",
             "name: example-plugin\nversion: '1'\npolicy: {agent_may_read_business: true}\n"),
        ])),
        ("denied", empty_home("denied", &[
            PLAIN, OLD, PAGES, PLUGIN_LOCK,
            ("plugins/example-plugin/careerbrew-plugin.yaml",
             "name: example-plugin\nversion: '1'\nsensitive_terms: terms.txt\npolicy:\n  agent_may_read_business: false\n  allowed_connectors: []\n"),
            ("plugins/example-plugin/terms.txt", "pagerduty\n"),
        ])),
    ] {
        h.oracle_inputs.push(fixtures.clone());
        with_env(&mut h, "CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap());
        with_env(&mut h, "CAREERBREW_NOW", "2026-10-22T09:00:00+00:00");
        with_env(&mut h, "CB_PULL_TEST", "synthetic");
        let (out, _) = compare_live(&h, ARGS, true, label);
        let saved = std::fs::read_to_string(h.data.join(OLD.0)).unwrap();
        assert!(saved.contains("prior"));
        if label == "page" {
            let originals = std::fs::read_to_string(h.data.join(ORIGINAL.0)).unwrap();
            assert!(originals.contains("18446744073709551617"));
        }
        if label == "denied" {
            assert_eq!(out.code, Some(1));
            assert_eq!(saved, OLD.1);
            assert!(out.stdout.contains("not allowed by plugin policy (allowed: [])"));
            assert!(out.stdout.contains("[REDACTED]"));
            assert!(!out.stdout.contains("pagerduty"));
        } else {
            assert_eq!(out.code, Some(0), "{}", out.stdout);
            assert!(saved.lines().count() > 1);
        }
    }
    let mut h = empty_home("revoked", &[PLAIN, OLD, CHAT]);
    let fixtures = h._dir.path().join("http-fixtures");
    let chat = fixtures.join("slack.com");
    std::fs::create_dir_all(&chat).unwrap();
    std::fs::write(
        chat.join("api_auth.test.json"),
        r#"{"ok":false,"error":"token_revoked"}"#,
    )
    .unwrap();
    h.oracle_inputs.push(fixtures.clone());
    with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    with_env(&mut h, "CB_PULL_TEST", "synthetic");
    let (out, _) = compare_live(&h, ARGS, true, "revoked");
    assert_eq!(out.code, Some(1));
    assert!(out
        .stdout
        .contains("slack error: token_revoked (fix: a user token with search:read)"));
    let h = empty_home(
        "bad-batch",
        &[PLAIN, OLD, PAGES, ("work/feed/feed-cycle.json", "{")],
    );
    assert_refused_unwritten(&h, ARGS, "broken feed batch before connector read");
}

#[test]
fn proxy_hands_over_before_recording_a_failed_pull() {
    strict(NOW);
    // There is no token. Even a regression cannot make a network call.
    let mut h = empty_home(
        "proxy-pull",
        &[
            (".plaintext", ""),
            (
                "work/connectors.yaml",
                "connectors: [{kind: slack, token: 'env:UNSET_SYNTHETIC_TOKEN'}]",
            ),
        ],
    );
    with_env(&mut h, "HTTPS_PROXY", "socks5://proxy.example.invalid:8080");
    assert_refused_unwritten(&h, &["work", "feed", "pull"], "proxy before source read");
}

#[test]
fn a_promise_due_today_uses_the_local_day_of_the_message() {
    strict(NOW);
    let mut h = empty_home(
        "local-promise",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: America/Toronto\n"),
            (
                "work/connectors.yaml",
                "connectors: [{kind: slack, token: 'env:CB_PULL_TEST'}]",
            ),
        ],
    );
    let fixtures = h._dir.path().join("http-fixtures");
    let chat = fixtures.join("slack.com");
    std::fs::create_dir_all(&chat).unwrap();
    std::fs::write(
        chat.join("api_auth.test.json"),
        r#"{"ok":true,"user_id":"U1"}"#,
    )
    .unwrap();
    std::fs::write(chat.join("api_search.messages.json"),
        r#"{"ok":true,"messages":{"matches":[{"ts":"1797904800.000001","user":"U1","text":"I'll send the draft today","channel":{"id":"D1","is_im":true}}]}}"#).unwrap();
    h.oracle_inputs.push(fixtures.clone());
    with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    with_env(&mut h, "CAREERBREW_NOW", "2026-12-22T14:00:00+00:00");
    with_env(&mut h, "CB_PULL_TEST", "synthetic");
    let run = |side| {
        let mut out = observe(&h, &["work", "feed", "pull"], &side);
        assert_eq!(out.code, Some(0), "{out:?}");
        // Each new project has its own random incarnation. Compare the
        // complete parsed record after removing that one value.
        let yaml = std::fs::read_to_string(h.data.join("work/projects.yaml")).unwrap();
        let mut data = careerbrew_setup::value::yaml_read(&yaml).unwrap();
        let projects = data["projects"].as_object_mut().unwrap();
        assert_eq!(projects.len(), 1);
        let project = projects.values_mut().next().unwrap();
        assert_eq!(project["promise"]["due"], "2026-12-21");
        assert_eq!(
            project
                .as_object_mut()
                .unwrap()
                .remove("incarnation_id")
                .unwrap()
                .as_str()
                .unwrap()
                .len(),
            32
        );
        out.files
            .retain(|file| !file.starts_with("work/projects.yaml "));
        (out, data)
    };
    let args = ["work", "feed", "pull"];
    let receipt = |(out, data)| serde_json::json!([oracle::result(&out), data]);
    let expected = oracle::answer("feed/local-promise", oracle::start(&h, &args), || {
        let python = run(Side::Python);
        assert_eq!(run(Side::Console), python);
        receipt(python)
    });
    assert_eq!(receipt(run(Side::Native)), expected);
}

#[test]
fn python_priority_globs_count_matching_tasks() {
    strict(NOW);
    const TASK: (&str, &str) = (
        "work/tasks.yaml",
        "tasks:\n- id: t001\n  title: Alpha synthetic Beta\n",
    );
    const PATTERNS: &[(&str, &[&[&str]], bool)] = &[
        (
            "double-star",
            &[&["config", "set", "project_priority", "acme=alpha**beta"]],
            true,
        ),
        (
            "range",
            &[&["config", "set", "project_priority", "acme=[a-c]*"]],
            true,
        ),
        (
            "negated",
            &[&["config", "set", "project_priority", "acme=[!b-d]*"]],
            true,
        ),
        (
            "reversed",
            &[&["config", "set", "project_priority", "acme=[z-a]*"]],
            false,
        ),
        (
            "unclosed",
            &[&["config", "set", "project_priority", "acme=[alpha*"]],
            false,
        ),
    ];
    for (id, cli, matched) in PATTERNS {
        let home = prepare_setup(&Setup {
            id,
            cli,
            files: &[(".plaintext", ""), TASK],
        });
        let (seen, _) = compare_live(&home, &["work", "priority", "show"], true, id);
        assert_eq!(
            seen.stdout.contains("1 open task"),
            *matched,
            "{id}: {seen:?}"
        );
    }
}

#[test]
fn unicode_priority_patterns_match_python_when_written_read_and_removed() {
    strict(NOW);
    const TASKS: &[(&str, &str)] = &[
        (".plaintext", ""),
        (
            "work/tasks.yaml",
            "tasks:\n- id: t001\n  title: Réviser le plan\n",
        ),
    ];
    let home = prepare_setup(&Setup {
        id: "unicode-priority-set",
        cli: &[],
        files: TASKS,
    });
    let (seen, _) = compare_live(
        &home,
        &["work", "priority", "set", "acme", "--match", "ré*"],
        true,
        "write a Unicode priority pattern",
    );
    assert!(seen.stdout.contains("1 open task"), "{seen:?}");
    let ranked = prepare_setup(&Setup {
        id: "unicode-priority-read",
        cli: &[&["config", "set", "project_priority", "acme=ré*"]],
        files: TASKS,
    });
    let (seen, _) = compare_live(
        &ranked,
        &["work", "priority", "show"],
        true,
        "read a Unicode priority pattern",
    );
    assert!(seen.stdout.contains("1 open task"), "{seen:?}");
    compare_live(
        &ranked,
        &["work", "priority", "remove", "acme"],
        true,
        "remove a Unicode priority pattern",
    );
}
