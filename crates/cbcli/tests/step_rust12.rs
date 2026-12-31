//! rust-12 native handlers: "learn.list", "learn.note", "learn.status" and
//! "learn.next" (and the wave 4 tour cases below) match Python in synthetic
//! homes (stdout, exit code,
//! data-root files, event rows).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
mod seed;
use oracle::assert_same;
use seed::prepare_setup;

use common::*;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

/// One clock for every test in this binary (the variable is per process).
const NOW: &str = "2026-11-20T09:00:00+00:00";

const CONCEPTS: &str = "concepts:\n  - {id: queue, section: core, title: The queue, cites: [file:readme], questions: [{bloom: understand, prompt: \"Why a queue?\", answer: Decoupling.}, {bloom: apply, prompt: \"Enqueue twice?\", answer: Runs twice.}]}\n  - {id: worker, section: core, title: The worker, prereqs: [queue], cites: [file:readme], questions: [{bloom: apply, prompt: \"What pulls jobs?\", answer: The worker.}]}\n  - {id: deploy, section: ops, title: Deploys, cites: [file:readme], questions: [{bloom: analyze, prompt: \"How to ship?\", answer: make ship.}]}\n";

/// A profile with two terms that the learn lines hold: the project name
/// and a word of careerbrew's own text. Python's `say` redacts both.
const TERMS_PROFILE: (&str, &str) = (
    "profile.yaml",
    "name: Synthetic Person\nsensitive:\n  - alpha\n  - concept\n",
);

const START_ALPHA: &[&str] = &["learn", "start", "alpha", "--file", "readme:README.md"];

/// Runs more CLI setup in a prepared home (paths only known at run
/// time), writes files under its HOME, then takes the snapshot again.
fn extend(home: &Home, files: &[(&str, &str)], steps: &[Vec<String>]) {
    extend_at(home, files, steps, None);
}

/// `extend` with the setup commands run at another pinned clock (`at`), so
/// that a retest or a card review is due at `NOW`.
fn extend_at(home: &Home, files: &[(&str, &str)], steps: &[Vec<String>], at: Option<&str>) {
    for (name, text) in files {
        let path = home.home.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    if !steps.is_empty() {
        let normalized: Vec<Vec<String>> = steps
            .iter()
            .map(|s| {
                s.iter()
                    .map(|arg| arg.replace(home.home.to_str().unwrap(), "<home>"))
                    .collect()
            })
            .collect();
        seed::seed(home, serde_json::json!([normalized, at, files]), || {
            for (i, args) in steps.iter().enumerate() {
                let args: Vec<&str> = args.iter().map(String::as_str).collect();
                let mut cmd = seed::fixture_command(home, &args, i);
                if let Some(at) = at {
                    cmd.env("CAREERBREW_NOW", at);
                }
                let done = cmd.output().unwrap();
                assert!(done.status.success(), "setup {args:?}: {done:?}");
            }
        });
    }
    let _ = std::fs::remove_file(home.data.join("logs/events.jsonl"));
    let live = home.home.parent().unwrap().to_path_buf();
    let snap = live.with_file_name("snap");
    std::fs::remove_dir_all(&snap).unwrap();
    copy_tree(&live, &snap);
}

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

fn in_home(home: &Home, name: &str) -> PathBuf {
    home.home.join(name)
}

/// A project with concepts and answers: one concept mastered, one due.
fn studied() -> Home {
    let home = prepare_setup(&Setup {
        id: "studied",
        cli: &[START_ALPHA],
        files: &[],
    });
    let concepts = in_home(&home, "in/concepts.yaml");
    let concepts = concepts.to_str().unwrap();
    let answer = |concept: &str, result: &str, confidence: &str, level: &str, mode: &str| {
        words(&[
            "learn",
            "answer",
            "alpha",
            concept,
            "--result",
            result,
            "--confidence",
            confidence,
            "--level",
            level,
            "--mode",
            mode,
        ])
    };
    extend(
        &home,
        &[("in/concepts.yaml", CONCEPTS)],
        &[
            words(&["learn", "concepts", "alpha", concepts]),
            answer("queue", "dontknow", "low", "understand", "pretest"),
            answer("queue", "correct", "high", "understand", "teach"),
            answer("queue", "correct", "medium", "apply", "quiz"),
            answer("worker", "wrong", "high", "apply", "teach"),
        ],
    );
    home
}

#[test]
fn learn_list_matches_python() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "empty",
        cli: &[],
        files: &[],
    });
    assert_same(&empty, &["learn", "list"], true, "learn.list empty");

    let staged = prepare_setup(&Setup {
        id: "staged",
        cli: &[
            START_ALPHA,
            &["learn", "start", "Zeta Été", "--file", "readme:README.md"],
            &["learn", "start", "beta", "--file", "readme:README.md"],
        ],
        files: &[],
    });
    assert_same(&staged, &["learn", "list"], true, "learn.list staged");

    let mut studied = studied();
    assert_same(&studied, &["learn", "list"], true, "learn.list studied");

    // A pin with no zone is in the machine's zone, as Python reads it (#1995).
    with_env(&mut studied, "CAREERBREW_NOW", "2026-11-20T09:00:00");
    with_env(&mut studied, "TZ", "America/New_York");
    assert_same(&studied, &["learn", "list"], true, "learn.list naive pin");
}

#[test]
fn learn_list_refuses_what_it_cannot_repeat() {
    strict(NOW);
    // Python prints through `privacy.redact`, which reads the profile. A
    // profile that is not a map stops Python: native refuses.
    let odd = prepare_setup(&Setup {
        id: "odd-profile",
        cli: &[],
        files: &[("profile.yaml", "- one\n- two\n")],
    });
    assert_same(&odd, &["learn", "list"], false, "learn.list odd profile");
}

#[test]
fn learn_note_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "notes",
        cli: &[START_ALPHA],
        files: &[],
    });
    let plain = in_home(&home, "in/note.md");
    let wide = in_home(&home, "in/wide.md");
    extend(
        &home,
        &[
            ("in/note.md", "# Core\n\nThe queue decouples work.\n"),
            ("in/wide.md", "Über café: naïve note\n\n"),
        ],
        &[words(&[
            "learn",
            "note",
            "alpha",
            "02-é/über.md",
            "--set",
            wide.to_str().unwrap(),
        ])],
    );
    let plain = plain.to_str().unwrap();
    assert_same(
        &home,
        &["learn", "note", "alpha", "01-core.md", "--set", plain],
        true,
        "learn.note set",
    );
    assert_same(
        &home,
        &[
            "learn",
            "note",
            "alpha",
            "/01-core.md",
            "--set",
            plain,
            "--consume",
        ],
        true,
        "learn.note set consume",
    );
    assert_same(
        &home,
        &["learn", "note", "alpha", "02-é/über.md"],
        true,
        "learn.note read non-ASCII",
    );
    assert_same(
        &home,
        &["learn", "note", "alpha", "02-é/über.md", "--consume"],
        true,
        "learn.note read ignores consume",
    );
}

#[test]
fn learn_note_refuses_what_it_cannot_repeat() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "note-refusals",
        cli: &[START_ALPHA],
        files: &[],
    });
    let crlf = in_home(&home, "in/crlf.md");
    extend(&home, &[("in/crlf.md", "line one\r\nline two\r\n")], &[]);
    let crlf = crlf.to_str().unwrap();
    assert_same(
        &home,
        &["learn", "note", "nobody", "01-core.md"],
        true,
        "learn.note unknown project",
    );
    let served = [
        // `Path.read_text` turns `\r\n` into `\n`.
        vec!["learn", "note", "alpha", "01-core.md", "--set", crlf],
        // Python's errors (exit 2) and its own messages.
        vec!["learn", "note", "alpha", "../x.md"],
        vec!["learn", "note", "alpha", "notes.txt"],
        vec!["learn", "note", "alpha", "missing.md"],
        // `if a.set:` reads an empty value as no value: a read of a missing note.
        vec!["learn", "note", "alpha", "missing.md", "--set", ""],
    ];
    let typo = in_home(&home, "in/no-such.md");
    let typo = typo.to_str().unwrap();
    for args in [
        &["learn", "note", "alpha", "01-core.md", "--set", typo][..],
        &["learn", "note", "nobody", "01-core.md", "--set", crlf],
    ] {
        assert_same(&home, args, true, "learn.note mistake");
    }
    for args in served {
        assert_same(&home, &args, true, "learn.note input");
    }
}

/// Sections whose first appearance is not in sorted order, one with a
/// non-ASCII name.
const UNSORTED: &str = "concepts:\n  - {id: deploy, section: ops, title: Deploys, cites: [file:readme], questions: [{bloom: analyze, prompt: \"How to ship?\", answer: make ship.}]}\n  - {id: queue, section: core, title: The queue, cites: [file:readme], questions: [{bloom: apply, prompt: \"Why a queue?\", answer: Decoupling.}]}\n  - {id: cafe, section: \"Über\", title: \"Café rules\", cites: [file:readme], questions: [{bloom: apply, prompt: \"Où?\", answer: Ici.}]}\n";

/// One `learn answer` row: concept, result, confidence, level, mode.
type Answer = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);

/// A started project, then (when `concepts` is not empty) its concepts and
/// the answers, recorded at `at` (or `NOW`).
fn learn_home(id: &'static str, concepts: &str, answers: &[Answer], at: Option<&str>) -> Home {
    let home = prepare_setup(&Setup {
        id,
        cli: &[START_ALPHA],
        files: &[],
    });
    if concepts.is_empty() {
        return home;
    }
    let file = in_home(&home, "in/concepts.yaml");
    let mut steps = vec![words(&[
        "learn",
        "concepts",
        "alpha",
        file.to_str().unwrap(),
    ])];
    for (concept, result, confidence, level, mode) in answers {
        steps.push(words(&[
            "learn",
            "answer",
            "alpha",
            concept,
            "--result",
            result,
            "--confidence",
            confidence,
            "--level",
            level,
            "--mode",
            mode,
        ]));
    }
    extend_at(&home, &[("in/concepts.yaml", concepts)], &steps, at);
    home
}

const EARLY: &str = "2026-11-18T09:00:00+00:00";

const PRETESTS: &[Answer] = &[
    ("queue", "dontknow", "low", "understand", "pretest"),
    ("deploy", "dontknow", "low", "understand", "pretest"),
];

// Intentional differences (#3349): studied and unsorted ask the analyze
// question about deploys. Review asks the worker's apply question.
fn compare_next(home: &Home, args: &[&str], label: &str) {
    let level = match label {
        "learn.next studied" | "learn.next unsorted" | "learn json unsorted" => "analyze",
        "learn.next review" => "apply",
        _ => "understand",
    };
    if level == "understand" || oracle::recording() || args[1] != "next" {
        assert_same(home, args, true, label);
        return;
    }
    let mut case = oracle::replay_case(home, args, label);
    let stdout = case["python"]["stdout"].as_str().unwrap();
    assert_eq!(stdout.matches("understand").count(), 1);
    case["python"]["stdout"] = stdout.replace("understand", level).into();
    oracle::compare(&case, &observe(home, args, &Side::Native), true, label);
}

#[test]
fn learn_status_and_next_match_python() {
    strict(NOW);
    let quiz: Vec<Answer> = PRETESTS
        .iter()
        .copied()
        .chain([("queue", "wrong", "medium", "understand", "teach")])
        .collect();
    let mastered: &[Answer] = &[
        ("queue", "correct", "high", "understand", "teach"),
        ("queue", "correct", "medium", "apply", "quiz"),
    ];
    let mut all: Vec<Answer> = Vec::new();
    for concept in ["queue", "worker", "deploy"] {
        all.push((concept, "correct", "high", "apply", "quiz"));
        all.push((concept, "correct", "medium", "apply", "quiz"));
    }
    let homes = [
        ("fresh", learn_home("next-fresh", "", &[], None)),
        ("imported", learn_home("next-imported", CONCEPTS, &[], None)),
        ("studied", studied()),
        ("teach", learn_home("next-teach", CONCEPTS, PRETESTS, None)),
        ("quiz", learn_home("next-quiz", CONCEPTS, &quiz, None)),
        (
            "retest",
            learn_home("next-retest", CONCEPTS, mastered, Some(EARLY)),
        ),
        (
            "review",
            learn_home(
                "next-review",
                CONCEPTS,
                &[("worker", "wrong", "high", "apply", "teach")],
                Some(EARLY),
            ),
        ),
        ("done", learn_home("next-done", CONCEPTS, &all, None)),
    ];
    for (label, home) in &homes {
        assert_same(
            home,
            &["learn", "status", "alpha"],
            true,
            &format!("learn.status {label}"),
        );
        compare_next(
            home,
            &["learn", "next", "alpha"],
            &format!("learn.next {label}"),
        );
    }
    // The project name as typed, which Python prints, reads the same folder.
    let (_, studied) = &homes[2];
    assert_same(
        studied,
        &["learn", "status", "Alpha"],
        true,
        "learn.status typed name",
    );
    // Sections print in the order their first concept appears.
    let unsorted = learn_home(
        "status-unsorted",
        UNSORTED,
        &[("queue", "correct", "high", "apply", "quiz")],
        None,
    );
    assert_same(
        &unsorted,
        &["learn", "status", "alpha"],
        true,
        "learn.status unsorted sections",
    );
}

#[test]
fn learn_status_and_next_refuse_what_they_cannot_repeat() {
    strict(NOW);
    let home = learn_home("status-refusals", CONCEPTS, PRETESTS, None);
    assert_same(&home, &["learn", "next"], true, "missing project usage");
    // No manifest: Python's error (status) or its "build" line (next).
    for args in [&["learn", "status", "nobody"], &["learn", "next", "nobody"]] {
        assert_same(&home, args, true, "learn.status/next unknown project");
    }
    // An extra word gets argparse's answer.
    let extra = &["learn", "status", "alpha", "extra"];
    assert_same(&home, extra, true, "learn.status usage");
    // Ties between equally weak sections follow their first appearance.
    let unsorted = learn_home("next-unsorted", UNSORTED, &[], None);
    for (home, label) in [(&home, "pretests"), (&unsorted, "unsorted")] {
        for args in [
            &["learn", "status", "alpha", "--json"],
            &["learn", "next", "alpha", "--json"],
        ] {
            compare_next(home, args, &format!("learn json {label}"));
        }
        compare_next(
            home,
            &["learn", "next", "alpha"],
            &format!("learn.next {label}"),
        );
    }
}

/// Python prints each line through `privacy.redact` (`say`). With terms in
/// the profile the native lines are redacted the same way (#302).
#[test]
fn learn_lines_are_redacted_as_say_does() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "redact",
        cli: &[START_ALPHA],
        files: &[TERMS_PROFILE],
    });
    let good = concepts_file(&home, "in/good.yaml", CONCEPTS);
    let cases: [(&[&str], &str); 4] = [
        (&["learn", "list"], "[REDACTED]: 0/0 mastered, 0 due\n"),
        (&["learn", "status", "alpha"], "[REDACTED]: 0/0 mastered "),
        (&["learn", "next", "alpha"], "build: (no [REDACTED]s yet: "),
        (
            &["learn", "concepts", "alpha", &good, "--check"],
            "[REDACTED]s check: pass\n",
        ),
    ];
    for (args, start) in cases {
        assert_same(&home, args, true, "learn redact");
        let native = observe(&home, args, &Side::Native);
        assert!(
            native.stdout.starts_with(start),
            "{args:?}: {}",
            native.stdout
        );
    }
    // A profile with no term in the lines changes nothing.
    let plain = prepare_setup(&Setup {
        id: "redact-none",
        cli: &[START_ALPHA],
        files: &[("profile.yaml", "name: Synthetic Person\n")],
    });
    for args in [["learn", "status", "alpha"], ["learn", "next", "alpha"]] {
        assert_same(&plain, &args, true, "learn profile");
        assert!(!observe(&plain, &args, &Side::Native)
            .stdout
            .contains("[REDACTED]"));
    }
}

/// Negative control: the comparison sees a difference when one exists.
#[test]
fn a_different_home_gives_a_different_observation() {
    strict(NOW);
    let empty = prepare_setup(&Setup {
        id: "control-empty",
        cli: &[],
        files: &[],
    });
    let staged = prepare_setup(&Setup {
        id: "control-staged",
        cli: &[START_ALPHA],
        files: &[],
    });
    let want = oracle::control(&empty, &["learn", "list"]);
    let got = observe(&staged, &["learn", "list"], &Side::Native);
    assert_eq!(got.code, Some(0));
    assert_ne!(got.stdout, want.stdout);
    assert_ne!(got.files, want.files);
}

// ---------- wave 4: "learn.tour.approve" and "learn.tour.export" ----------

#[test]
fn tour_approve_and_export_without_a_tour_match_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "tour-none",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let cases: [(&str, &[&str]); 7] = [
        (
            "learn.tour.export",
            &["learn", "tour", "export", "it's", "intro"],
        ),
        (
            "learn.tour.export",
            &["learn", "tour", "export", "a \\ \"b\" 'c'", "intro"],
        ),
        (
            "learn.tour.approve",
            &["learn", "tour", "approve", "alpha", "intro", "--by", "Rev"],
        ),
        (
            "learn.tour.export",
            &["learn", "tour", "export", "alpha", "intro"],
        ),
        (
            "learn.tour.export",
            &["learn", "tour", "export", "Zeta Ete", "a-1"],
        ),
        (
            "learn.tour.export",
            &["learn", "tour", "export", "alpha", "Bad_Name"],
        ),
        (
            "learn.tour.approve",
            &["learn", "tour", "approve", "it's", "BAD", "--by", "Rev"],
        ),
    ];
    for (label, args) in cases {
        assert_same(&home, args, true, label);
    }
}

#[test]
fn tour_approve_and_export_refuse_what_they_cannot_repeat() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "tour-refuse",
        cli: &[],
        files: &[(".plaintext", ""), ("learn/alpha/tours/intro.json", "{}\n")],
    });
    let cases: [(&str, &[&str]); 3] = [
        (
            "learn.tour.export",
            &["learn", "tour", "export", "alpha", "intro"],
        ),
        (
            "learn.tour.approve",
            &["learn", "tour", "approve", "alpha", "intro", "--by", "Rev"],
        ),
        // A tab in the project: `repr` escapes it.
        (
            "learn.tour.export",
            &["learn", "tour", "export", "a\tb", "intro"],
        ),
    ];
    for (label, args) in cases {
        assert_same(&home, args, false, label);
    }
}

/// Negative control: a home with the tour and one without give different
/// observations.
#[test]
fn a_present_tour_gives_a_different_export() {
    strict(NOW);
    let none = prepare_setup(&Setup {
        id: "tour-control-none",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let some = prepare_setup(&Setup {
        id: "tour-control-some",
        cli: &[],
        files: &[(".plaintext", ""), ("learn/alpha/tours/intro.json", "{}\n")],
    });
    let args = ["learn", "tour", "export", "alpha", "intro"];
    let got = observe(&none, &args, &Side::Native);
    let want = oracle::control(&some, &args);
    assert_ne!(got, want);
}

// ---------- wave 7: "learn.concepts" ----------

const BAD_CONCEPTS: &str = "concepts:\n  - {id: queue, title: The queue, cites: [file:readme, note:missing.md], questions: [{bloom: remember, prompt: \"What?\", answer: A queue.}, {bloom: remember, prompt: \"Why?\", answer: \"\"}]}\n  - {id: worker, section: core, prereqs: [queue, ghost], cites: [], questions: []}\n  - section: ops\n    title: No id\n    cites: [file:readme]\n    questions:\n      - {bloom: guess, prompt: Pick one, answer: B, options: [A, B, C], misconceptions: [x]}\n";

const CYCLE: &str = "concepts:\n  - {id: a, section: s, title: A, prereqs: [b], cites: [file:readme], questions: [{bloom: apply, prompt: p, answer: x}]}\n  - {id: b, section: s, title: B, prereqs: [a], cites: [file:readme], questions: [{bloom: apply, prompt: p, answer: x}]}\n";

const IMPORT: &str = "# a comment\nconcepts:\n- id: queue\n  section: Core Ideas\n  title: The queue\n  cites: [file:readme]\n  extra: {weight: 2, ok: true, when: 2026-11-20}\n  questions:\n  - {bloom: understand, kind: choice, prompt: \"  Why a queue?  \", answer: Decoupling., options: [a, b], misconceptions: [m]}\n  - {bloom: apply, kind: open, prompt: \"Enqueue twice?\", answer: Runs twice.}\n- id: deploy\n  section: ops\n  title: Deploys\n  cites: [file:readme, file:readme]\n  questions:\n  - {bloom: analyze, kind: choice, prompt: \"How to ship? It is a long question that runs past the eighty column fold of the dumper for sure\", answer: make ship.}\n";

fn concepts_file(home: &Home, name: &str, text: &str) -> String {
    extend(home, &[(name, text)], &[]);
    in_home(home, name).to_str().unwrap().to_owned()
}

#[test]
fn learn_concepts_check_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "concepts-check",
        cli: &[START_ALPHA],
        files: &[],
    });
    let good = concepts_file(&home, "in/good.yaml", CONCEPTS);
    let bad = concepts_file(&home, "in/bad.yaml", BAD_CONCEPTS);
    let cycle = concepts_file(&home, "in/cycle.yaml", CYCLE);
    let empty = concepts_file(&home, "in/empty.yaml", "");
    let map = concepts_file(&home, "in/map.yaml", "{}\n");
    let other = concepts_file(&home, "in/other.yaml", "title: no concepts here\n");
    let cases: [(&str, &[&str]); 7] = [
        (
            "learn.concepts",
            &["learn", "concepts", "alpha", &good, "--check"],
        ),
        (
            "learn.concepts problems",
            &["learn", "concepts", "alpha", &bad, "--check"],
        ),
        (
            "learn.concepts cycle",
            &["learn", "concepts", "alpha", &cycle, "--check"],
        ),
        (
            "learn.concepts empty",
            &["learn", "concepts", "alpha", &empty, "--check"],
        ),
        (
            "learn.concepts map",
            &["learn", "concepts", "alpha", &map, "--check"],
        ),
        (
            "learn.concepts other",
            &["learn", "concepts", "alpha", &other, "--check"],
        ),
        // No project folder yet: every citation fails, and the folder is made.
        (
            "learn.concepts new project",
            &["learn", "concepts", "Beta Two", &good, "--check"],
        ),
    ];
    for (label, args) in cases {
        assert_same(&home, args, true, label);
    }
    // The import refuses with the same problems (exit 2), writing nothing.
    assert_same(
        &home,
        &["learn", "concepts", "alpha", &bad, "--consume"],
        true,
        "learn.concepts not imported",
    );
}

#[test]
fn learn_concepts_import_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "concepts-import",
        cli: &[START_ALPHA],
        files: &[(".plaintext", "")],
    });
    let good = concepts_file(&home, "in/good.yaml", CONCEPTS);
    let wide = concepts_file(&home, "in/wide.yaml", IMPORT);
    let empty = concepts_file(&home, "in/empty.yaml", "concepts: []\n");
    for (label, args) in [
        (
            "learn.concepts import",
            &["learn", "concepts", "alpha", &good][..],
        ),
        (
            "learn.concepts import consume",
            &["learn", "concepts", "alpha", &wide, "--consume"],
        ),
        (
            "learn.concepts import empty",
            &["learn", "concepts", "alpha", &empty],
        ),
        (
            "learn.concepts plaintext check",
            &["learn", "concepts", "alpha", &wide, "--check"],
        ),
    ] {
        assert_same(&home, args, true, label);
    }
}

/// A second import after the sources changed: it clears the stale list and
/// drops the retests of the concept that is gone. The file has `&` in words
/// and Windows line endings.
#[test]
fn learn_concepts_reimport_matches_python() {
    strict(NOW);
    let mastered: &[Answer] = &[
        ("queue", "correct", "high", "understand", "teach"),
        ("queue", "correct", "medium", "apply", "quiz"),
    ];
    let home = learn_home("concepts-reimport", CONCEPTS, mastered, None);
    let text = "concepts:\r\n- {id: deploy, section: R&D, title: A & B, cites: [file:readme], questions: [{bloom: apply, prompt: \"How?\", answer: make ship.}]}\r\n";
    let file = concepts_file(&home, "in/again.yaml", text);
    // A changed source marks the project stale.
    let changed = in_home(&home, "in/changed.md");
    let source = format!("readme:{}", changed.to_str().unwrap());
    extend(
        &home,
        &[("in/changed.md", "# Changed\n\nA new paragraph.\n")],
        &[words(&["learn", "start", "alpha", "--file", &source])],
    );
    assert_same(
        &home,
        &["learn", "concepts", "alpha", &file],
        true,
        "learn.concepts reimport",
    );
    let typo = in_home(&home, "in/no-such.yaml");
    assert_same(
        &home,
        &["learn", "concepts", "alpha", typo.to_str().unwrap()],
        true,
        "learn.concepts mistyped file",
    );
}

#[test]
fn learn_concepts_refuses_what_it_cannot_repeat() {
    strict(NOW);
    let sealed = prepare_setup(&Setup {
        id: "concepts-sealed",
        cli: &[START_ALPHA],
        files: &[],
    });
    let good = concepts_file(&sealed, "in/good.yaml", CONCEPTS);
    let anchors = concepts_file(
        &sealed,
        "in/anchor.yaml",
        "concepts:\n  - &one {id: a, section: s, title: A, cites: [file:readme], questions: [{bloom: apply, prompt: p, answer: x}]}\n  - *one\n",
    );
    let list = concepts_file(&sealed, "in/list.yaml", "- {id: a}\n");
    let repeated = concepts_file(
        &sealed,
        "in/repeat.yaml",
        "concepts:\n  - {id: a}\n  - {id: a}\n",
    );
    let number = concepts_file(
        &sealed,
        "in/number.yaml",
        "concepts:\n  - {id: 7, section: s}\n",
    );
    assert_same(
        &sealed,
        &["learn", "concepts", "alpha", &good],
        true,
        "learn.concepts sealed import",
    );
    let cases: [(&str, &[&str]); 5] = [
        (
            "learn.concepts anchors",
            &["learn", "concepts", "alpha", &anchors, "--check"],
        ),
        (
            "learn.concepts list",
            &["learn", "concepts", "alpha", &list, "--check"],
        ),
        (
            "learn.concepts repeated",
            &["learn", "concepts", "alpha", &repeated, "--check"],
        ),
        (
            "learn.concepts number id",
            &["learn", "concepts", "alpha", &number, "--check"],
        ),
        (
            "learn.concepts missing file",
            &[
                "learn",
                "concepts",
                "alpha",
                "/nonexistent/x.yaml",
                "--check",
            ],
        ),
    ];
    for (label, args) in cases {
        assert_same(&sealed, args, false, label);
    }
}

/// Negative control: a passing and a failing concepts file give different
/// observations.
#[test]
fn a_bad_concepts_file_gives_a_different_check() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "concepts-control",
        cli: &[START_ALPHA],
        files: &[],
    });
    let good = concepts_file(&home, "in/good.yaml", CONCEPTS);
    let bad = concepts_file(&home, "in/bad.yaml", BAD_CONCEPTS);
    let got = observe(
        &home,
        &["learn", "concepts", "alpha", &good, "--check"],
        &Side::Native,
    );
    let want = oracle::control(&home, &["learn", "concepts", "alpha", &bad, "--check"]);
    assert_ne!(got, want);
}

const DECK: &str = "learn/alpha/srs/decks/concepts.yaml";

/// Each shape `learn list` cannot serve gets one sentence with the file, the
/// key or line, and the fix (#2275). Python stops on each of them: it reads
/// `concepts` (learn/project.py `concepts`, `status`), `retests` and
/// `retest_log` (`status`), each log row (`_counts`, `brier`), `sources`
/// (`status`), and each card (tutor/cards.py `all_cards`, `stats`).
#[test]
fn learn_list_names_what_is_wrong_in_a_project() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "deck-shapes",
        cli: &[START_ALPHA],
        files: &[],
    });
    let project = home.data.join("learn/alpha");
    let args = &["learn", "list"][..];
    let fix = "(fix: restore it from a good backup, or move learn/alpha aside)";
    let write = |file: &str, bytes: &[u8]| {
        let path = project.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    };
    let deck = "srs/decks/concepts.yaml";
    let cases: &[(&str, &[u8], &str)] = &[
        (deck, b"5\n", "does not hold a mapping"),
        (deck, b"- one\n", "does not hold a mapping"),
        (deck, b"cards: null\n", "key cards is not a list"),
        (deck, b"cards: words\n", "key cards is not a list"),
        (deck, b"cards: [words]\n", "key cards[0].id is missing"),
        (
            deck,
            b"cards: [{topic: core}]\n",
            "key cards[0].id is missing",
        ),
        (
            deck,
            b"cards: [{id: one}]\n",
            "key cards[0].topic is missing",
        ),
        (
            deck,
            b"cards: [{id: one, topic: [a]}]\n",
            "key cards[0].topic is not a text",
        ),
        (deck, b"cards: []\n# \xff\n", "is not UTF-8 text"),
        (
            "concepts.yaml",
            b"concepts: null\n",
            "key concepts is not a list",
        ),
        (
            "concepts.yaml",
            b"concepts: [{id: a}]\n",
            "key concepts[0].section is missing",
        ),
        ("model.json", b"", "is not valid JSON (line 1)"),
        (
            "model.json",
            b"{\"retests\": null}",
            "key retests is not a mapping",
        ),
        (
            "model.json",
            b"{\"retest_log\": [{}]}",
            "key retest_log is not a list of rows with kind",
        ),
        (
            "log.jsonl",
            b"\n{\"mode\":\"quiz\"}\n",
            "line 2 needs concept, mode and result",
        ),
        (
            "log.jsonl",
            b"{\"concept\":\"a\",\"mode\":\"quiz\",\"result\":\"wrong\"}\n",
            "line 1 needs confidence low, medium or high",
        ),
        (
            "manifest.json",
            b"{\"sources\": null}",
            "key sources is not a list",
        ),
        ("srs/card-state.json", b"[1]", "does not hold a mapping"),
        (
            "srs/card-reviews.jsonl",
            b"x\n",
            "line 1 is not a JSON object",
        ),
    ];
    for &(file, bytes, problem) in cases {
        let want = format!("error: learn/alpha/{file} {problem} {fix}");
        let key = format!("named/{file}/{}", String::from_utf8_lossy(bytes));
        let input = serde_json::json!([NOW, file, bytes]);
        named_where_python_stops(&home, args, &key, input, &want, &|| write(file, bytes));
    }
    let want = format!("error: learn/alpha/{deck} is a folder, not a file {fix}");
    let input = serde_json::json!([NOW, deck, "folder"]);
    named_where_python_stops(&home, args, "named/deck-folder", input, &want, &|| {
        std::fs::create_dir_all(project.join(deck)).unwrap();
    });
    // A file the app cannot open is no damaged file: Python says it.
    assert_hands_over_damaged(&home, args, "no read permission", || {
        write(deck, b"cards: []\n");
        let closed = std::fs::Permissions::from_mode(0o000);
        std::fs::set_permissions(project.join(deck), closed).unwrap();
    });
}

/// Keep the recorded control for a damaged card that now needs repair.
fn repair_with_recorded_control(
    home: &Home,
    args: &[&str],
    key: &str,
    input: serde_json::Value,
    said: &str,
    change: &dyn Fn(),
) {
    let want = oracle::answer(key, input, || {
        restore(home);
        change();
        oracle::result(&observe_current(home, args, &Side::Python))
    });
    assert!(
        want["stdout"].as_str().unwrap().contains(said),
        "{key}: {want}"
    );
    common::assert_repairs(home, args, key, change);
}

/// Native names the damage in one sentence, and Python stops on the same home.
fn named_where_python_stops(
    home: &Home,
    args: &[&str],
    key: &str,
    input: serde_json::Value,
    want: &str,
    damage: &dyn Fn(),
) {
    if key == "yaml-broken"
        || want.contains("is not valid JSON")
        || want.contains("line 1 is not a JSON object")
    {
        common::assert_repairs(home, args, key, damage);
    } else {
        assert_one_sentence(home, args, want, damage);
    }
    let stops = oracle::answer(key, input, || {
        restore(home);
        damage();
        let mut cmd = common::python(home, args);
        cmd.env("CAREERBREW_NATIVE", "off").current_dir(&home.data);
        let out = cmd.output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        serde_json::json!(
            !out.stderr.is_empty() || said.lines().any(|line| line.starts_with("error:"))
        )
    });
    assert_eq!(stops, serde_json::json!(true), "{key}: Python serves it");
}

/// Native serves this input with the recorded Python answer (#2380).
fn served(
    home: &Home,
    args: &[&str],
    key: &str,
    input: serde_json::Value,
    change: &dyn Fn(),
) -> String {
    let run = |side: &Side| {
        restore(home);
        change();
        oracle::result(&observe_current(home, args, side))
    };
    let want = oracle::answer(key, input, || run(&Side::Python));
    assert_eq!(run(&Side::Native), want, "{key}");
    want["stdout"].as_str().unwrap().to_owned()
}

/// Forms Python reads that the app does not write: native counts them as
/// `status` and `stats` do (learn/project.py, tutor/cards.py).
#[test]
fn learn_list_serves_odd_forms_as_python_does() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "deck-odd",
        cli: &[START_ALPHA],
        files: &[],
    });
    let args = &["learn", "list"][..];
    let put = |file: &str, text: &str| {
        let path = home.data.join("learn").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let deck = "alpha/srs/decks/concepts.yaml";
    let concepts = "alpha/concepts.yaml";
    let log = "alpha/log.jsonl";
    let answer = |concept: &str, mode: &str, result: &str, level: &str| {
        format!(
            "{{\"concept\":{concept},\"mode\":\"{mode}\",\"result\":\"{result}\",\
             \"confidence\":\"high\",\"level\":{level}}}\n"
        )
    };
    let good = |concept: &str, level: &str| answer(concept, "quiz", "correct", level);
    let numbers = "concepts: [{id: 1, section: 2}, {id: '1', section: a}]\n";
    let text_id = "concepts: [{id: a, section: s}]\n";
    // `1.0` and `true` are the key `1`; `"1"` is another one.
    let one_key = good("1.0", "\"apply\"") + &good("true", "\"nope\"");
    let missed = good("\"a\"", "\"apply\"")
        + &good("\"a\"", "\"apply\"")
        + &answer("\"a\"", "review", "wrong", "null");
    // The first level that is `apply` ends the search.
    let early = good("\"a\"", "\"apply\"") + &good("\"a\"", "\"nope\"");
    let pretest = |concept: &str| answer(concept, "pretest", "correct", "null");
    let one = |file: &'static str, text: &str| vec![(file, text.to_owned())];
    let state = r#"{"card_id": 1, "state": 2, "step": null, "stability": 1.0,
        "difficulty": 5.0, "due": "2026-01-01T00:00:00+00:00", "last_review": null}"#;
    let states = format!("{{\"7\": {state}, \"1.5\": {state}, \"True\": {state}}}");
    let retests = r#"{"retests": {"a": [
        {"kind": 7, "due": "2026-01-01T00:00:00+00:00"},
        {"kind": "+1d", "due": "2099-01-01T00:00:00+00:00"}]}, "retest_log": {}}"#;
    let cases: Vec<(&str, Vec<(&str, String)>)> = vec![
        (
            "number-ids",
            vec![(concepts, numbers.to_owned()), (log, one_key)],
        ),
        ("concepts-empty-map", one(concepts, "concepts: {}\n")),
        ("cards-empty-map", one(deck, "cards: {}\n")),
        (
            "retests",
            vec![
                (concepts, text_id.to_owned()),
                ("alpha/model.json", retests.to_owned()),
            ],
        ),
        (
            "cards-of-two-decks-due",
            vec![
                (deck, "cards: [{id: 1.5, topic: core}]\n".to_owned()),
                (
                    "alpha/srs/decks/more.yaml",
                    "cards: [{id: 7, topic: x}, {id: true, topic: x}]\n".to_owned(),
                ),
                ("alpha/srs/card-state.json", states),
            ],
        ),
        (
            "replaced-card-without-a-topic",
            vec![
                (
                    deck,
                    "cards: [{id: one}, {id: two, topic: [a]}]\n".to_owned(),
                ),
                (
                    "alpha/srs/decks/more.yaml",
                    "cards: [{id: one, topic: x}, {id: two, topic: x}]\n".to_owned(),
                ),
            ],
        ),
        (
            "missed-review",
            vec![(concepts, text_id.to_owned()), (log, missed)],
        ),
        (
            "level-not-reached",
            vec![(concepts, text_id.to_owned()), (log, early)],
        ),
        (
            "log-number-and-null",
            one(log, &(pretest("7") + &pretest("null"))),
        ),
        (
            "sources-text",
            one("alpha/manifest.json", r#"{"sources": "readme"}"#),
        ),
        (
            "folder-not-a-slug",
            vec![
                ("Other/manifest.json", r#"{"sources": []}"#.to_owned()),
                ("other/manifest.json", r#"{"sources": []}"#.to_owned()),
                ("other/concepts.yaml", text_id.to_owned()),
            ],
        ),
    ];
    for (key, files) in cases {
        let input = serde_json::json!([NOW, files]);
        let said = served(&home, args, key, input, &|| {
            for (file, text) in &files {
                put(file, text);
            }
        });
        assert!(said.contains("learn project(s)"), "{key}: {said}");
    }
}

/// Forms only Python read before (#2380): merge keys, `NaN`, a lone
/// surrogate, and a card id that is a list, a mapping, a date or a time.
#[test]
fn learn_list_serves_what_python_reads_another_way() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "deck-served",
        cli: &[START_ALPHA],
        files: &[],
    });
    let args = &["learn", "list"][..];
    let put = |file: &str, text: &str| {
        let path = home.data.join("learn").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let deck = "alpha/srs/decks/concepts.yaml";
    let log = "alpha/log.jsonl";
    let card = |id: &str| format!("cards: [{{id: {id}, topic: core}}]\n");
    let nan = "{\"concept\":\"a\",\"mode\":\"pretest\",\"n\":NaN,\"m\":-Infinity}\n";
    for (key, file, text) in [
        (
            "yaml-merge-key",
            deck,
            "base: &b {topic: core}\ncards: [{<<: *b, id: one}]\n".to_owned(),
        ),
        ("card-list-id", deck, card("[1, x, 1.5, true, null]")),
        ("card-map-id", deck, card("{k: \"it's\"}")),
        ("card-date-id", deck, card("2026-01-01")),
        ("card-time-id", deck, card("2026-01-01 10:00:00")),
        ("log-nan", log, nan.to_owned()),
        (
            "log-surrogate",
            log,
            "{\"concept\":\"\\ud800\",\"mode\":\"pretest\"}\n".to_owned(),
        ),
        (
            "model-nan",
            "alpha/model.json",
            "{\"x\": NaN, \"y\": Infinity}".to_owned(),
        ),
        (
            "manifest-nan",
            "alpha/manifest.json",
            "{\"sources\": [NaN]}".to_owned(),
        ),
    ] {
        let input = serde_json::json!([NOW, file, text]);
        // A card with an odd id has a saved state that is due, under
        // Python's `str(id)`.
        let id = match key {
            "card-list-id" => Some("[1, 'x', 1.5, True, None]"),
            "card-map-id" => Some("{'k': \"it's\"}"),
            "card-date-id" => Some("2026-01-01"),
            "card-time-id" => Some("2026-01-01 10:00:00"),
            _ => None,
        };
        let change = || {
            put(file, &text);
            if let Some(id) = id {
                let stamp = "2020-01-01T00:00:00+00:00";
                let state = serde_json::json!({id: {"card_id": 1, "state": 2, "step": null,
                    "stability": 1.0, "difficulty": 5.0, "due": stamp, "last_review": stamp}});
                put("alpha/srs/card-state.json", &state.to_string());
            }
        };
        if matches!(key, "card-list-id" | "card-map-id") {
            repair_with_recorded_control(&home, args, key, input, "learn project(s)", &change);
            continue;
        }
        let said = served(&home, args, key, input, &change);
        assert!(said.contains("learn project(s)"), "{key}: {said}");
        if id.is_some() {
            assert!(said.contains("1 due"), "{key}: {said}");
        }
    }
}

/// Python stops with a traceback on these: native says what is wrong (#2380).
#[test]
fn learn_list_names_what_python_stops_on() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "deck-stops",
        cli: &[START_ALPHA],
        files: &[],
    });
    let args = &["learn", "list"][..];
    let put = |file: &str, text: &str| {
        let path = home.data.join("learn").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    for (key, level) in [
        ("level-missing", ""),
        ("level-unknown", ",\"level\":\"zzz\""),
        ("level-number", ",\"level\":5"),
    ] {
        let row = format!(
            "{{\"concept\":\"a\",\"mode\":\"quiz\",\"result\":\"correct\",\
             \"confidence\":\"high\"{level}}}\n"
        );
        let want = "error: learn/alpha/log.jsonl has an answer whose level is not one of";
        let input = serde_json::json!([NOW, level]);
        named_where_python_stops(&home, args, key, input, want, &|| {
            put("alpha/concepts.yaml", "concepts: [{id: a, section: s}]\n");
            put("alpha/log.jsonl", &format!("{row}{row}"));
        });
    }
    let want = "error: learn/alpha/concepts.yaml is not valid YAML";
    let input = serde_json::json!([NOW, "broken yaml"]);
    named_where_python_stops(&home, args, "yaml-broken", input, want, &|| {
        put("alpha/concepts.yaml", "concepts: *nope\n")
    });
}

/// Python reads these, or stops on them another way: native writes nothing.
#[test]
fn learn_list_leaves_what_python_reads_to_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "deck-left",
        cli: &[START_ALPHA],
        files: &[],
    });
    let args = &["learn", "list"][..];
    let put = |file: &str, text: &str| {
        let path = home.data.join("learn").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    // Python writes a date in a list in its own way.
    let text = "cards: [{id: [2026-01-01], topic: core}]\n";
    let input = serde_json::json!([NOW, text]);
    repair_with_recorded_control(
        &home,
        args,
        "card-nested-date",
        input,
        "learn project(s)",
        &|| put("alpha/srs/decks/concepts.yaml", text),
    );
    // Python stops on this one, and says it.
    assert_hands_over_damaged(&home, args, "learn is a file", || {
        std::fs::remove_dir_all(home.data.join("learn")).unwrap();
        std::fs::write(home.data.join("learn"), "").unwrap();
    });
}

#[test]
fn learn_list_reads_a_good_deck_as_python_does() {
    strict(NOW);
    let cases: [(&'static str, &'static [(&'static str, &'static str)]); 4] = [
        (
            "deck-good",
            &[(
                DECK,
                "cards: [{id: one, topic: core, question: Q, answer: A}]\n",
            )],
        ),
        ("deck-empty", &[(DECK, "")]),
        // Keys Python never asks for, a missing optional key and a number as
        // an id (`str(c["id"])`, tutor/cards.py `all_cards`); `_counts` reads
        // no confidence of a pretest or partial row and no level of one good
        // answer (learn/project.py).
        (
            "learn-extra",
            &[
                (DECK, "extra: 1\ncards: [{id: 1, topic: 2}]\n"),
                (
                    "learn/alpha/concepts.yaml",
                    "extra: true\nconcepts: [{id: a, section: s, extra: 1}]\n",
                ),
                (
                    "learn/alpha/model.json",
                    "{\"retests\": {\"gone\": 5}, \"extra\": null}",
                ),
                (
                    "learn/alpha/log.jsonl",
                    "{\"concept\":\"a\",\"mode\":\"pretest\",\"result\":\"wrong\"}\n\n\
                     {\"concept\":\"a\",\"mode\":\"quiz\",\"result\":\"partial\"}\n\
                     {\"concept\":\"a\",\"mode\":\"quiz\",\"result\":\"correct\",\"confidence\":\"high\"}\n",
                ),
            ],
        ),
        // Empty values Python takes: `read_yaml(..) or {}`.
        (
            "learn-empty",
            &[
                ("learn/alpha/concepts.yaml", "{}\n"),
                ("learn/alpha/model.json", "null"),
                ("learn/alpha/log.jsonl", ""),
                ("learn/alpha/srs/card-meta.json", "null"),
            ],
        ),
    ];
    for (id, files) in cases {
        let home = prepare_setup(&Setup {
            id,
            cli: &[START_ALPHA],
            files,
        });
        assert_same(&home, &["learn", "list"], true, id);
    }
}

/// A damaged file that Python stops on is named, exit 1, with no
/// Python (#1995).
#[test]
fn a_damaged_learn_or_feed_file_is_named() {
    strict("2026-11-20T09:00:00");
    const SESSION: &str = concat!(
        r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"mcp__chat__search"}]}}"#,
        "\n",
        r#"{"type":"user","timestamp":"2026-11-20T08:00:00Z","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"[{\"id\":\"e1\",\"at\":\"2026-11-20T08:00:00Z\",\"title\":\"Synthetic\"}]"}]}}"#,
        "\n",
    );
    const SOURCES: &str = "feed_tool_sources: ['mcp__chat__*=chat']\n";
    let list = &["learn", "list"][..];
    let transcript = &["work", "feed", "transcript", "session.jsonl"][..];
    let cases: &[(&'static str, &[&str], &'static str, &'static str, i32)] = &[
        ("cut-manifest", list, "learn/x/manifest.json", "{\"a\": ", 1),
        ("list-model", list, "learn/x/model.json", "[1]", 1),
        ("cut-log", list, "learn/x/log.jsonl", "{\"a\": ", 1),
        ("text-concepts", list, "learn/x/concepts.yaml", "\"x\"", 1),
        ("list-settings", transcript, "settings.yaml", "[1]\n", 1),
        ("number-settings", transcript, "settings.yaml", "5\n", 1),
        ("number-concepts", list, "learn/x/concepts.yaml", "5", 1),
    ];
    for &(id, args, file, body, code) in cases {
        let mut files = vec![(".plaintext", ""), (file, body)];
        if args == list && file != "learn/x/manifest.json" {
            files.push(("learn/x/manifest.json", r#"{"sources":[]}"#));
        }
        if file == "work/team.yaml" {
            files.push(("settings.yaml", SOURCES));
            files.push(("session.jsonl", SESSION));
        } else if args == transcript {
            files.push(("session.jsonl", SESSION));
        }
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: files.leak(),
        });
        // `learn list` answers only a home that has its key.
        if !std::path::Path::new(&home.key).exists() {
            let key = "MDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDA=";
            std::fs::write(&home.key, key).unwrap();
            std::fs::set_permissions(&home.key, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let start = oracle::start(&home, args);
        let mut cmd = std::process::Command::new(common::BIN);
        cmd.args(args);
        common::base(&mut cmd, &home);
        cmd.current_dir(&home.data);
        let got = cmd.output().unwrap();
        assert_eq!(got.status.code(), Some(code), "{id}");
        if code == 1 {
            if matches!(id, "cut-manifest" | "cut-log") {
                assert!(got.stdout.is_empty());
                let err = String::from_utf8_lossy(&got.stderr);
                assert!(
                    err.starts_with(&format!("error: {file}, "))
                        && err.ends_with("). Nothing was changed.\n"),
                    "{id}: {err}"
                );
                assert!(!home.data.join("logs/events.jsonl").exists());
            } else {
                assert!(got.stderr.is_empty(), "{id}");
                let line = String::from_utf8_lossy(&got.stdout);
                assert!(line.starts_with(&format!("error: {file} ")), "{id} {line}");
                let events = std::fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap();
                let command = if args == list {
                    "learn.list"
                } else {
                    "work.feed"
                };
                let row = format!("\"command\": \"{command}\"");
                assert!(events.contains(&row), "{id} {events}");
            }
            // Python stops on the same home. Its exit code alone does not
            // say so: a transcript with a gap also exits 1, with no error.
            let stops = oracle::answer(&format!("damaged/{id}"), start, || {
                let mut cmd = common::python(&home, args);
                cmd.env("CAREERBREW_NATIVE", "off").current_dir(&home.data);
                let out = cmd.output().unwrap();
                let said = String::from_utf8_lossy(&out.stdout);
                serde_json::json!(
                    !out.stderr.is_empty() || said.lines().any(|line| line.starts_with("error:"))
                )
            });
            assert_eq!(stops, serde_json::json!(true), "{id}: Python serves it");
        }
    }
}

/// Two damaged files and a healthy project before them: the file Python stops
/// on is named, after the healthy project's line.
#[test]
fn the_file_python_stops_on_is_named_after_the_healthy_projects() {
    strict("2026-11-20T09:00:00");
    let home = prepare_setup(&Setup {
        id: "two-damaged",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("learn/a/manifest.json", r#"{"sources":[]}"#),
            ("learn/b/manifest.json", r#"{"sources":[]}"#),
            ("learn/b/model.json", "[1]"),
            ("learn/b/log.jsonl", "{\"a\": "),
        ],
    });
    if !std::path::Path::new(&home.key).exists() {
        let key = "MDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDAwMDA=";
        std::fs::write(&home.key, key).unwrap();
        std::fs::set_permissions(&home.key, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    let mut cmd = std::process::Command::new(common::BIN);
    cmd.args(["learn", "list"]);
    common::base(&mut cmd, &home);
    let got = cmd.output().unwrap();
    assert_eq!(got.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&got.stdout);
    assert!(
        stdout.starts_with("a: 0/0 mastered, 0 due\nerror: learn/b/log.jsonl "),
        "{stdout}"
    );
    assert!(got.stderr.is_empty());
}

/// Python reads `settings.yaml` for the clock in the learn commands and stops
/// on a damaged one, so Python gets each command before any write (#2139).
#[test]
fn a_damaged_settings_file_hands_over_each_learn_command() {
    strict(NOW);
    let home = studied();
    let concepts = in_home(&home, "in/concepts.yaml");
    let concepts = concepts.to_str().unwrap();
    let settings = home.data.join("settings.yaml");
    let commands: [&[&str]; 8] = [
        &["learn", "list"],
        &["learn", "status", "alpha"],
        &["learn", "next", "alpha"],
        &[
            "learn",
            "answer",
            "alpha",
            "queue",
            "--result",
            "correct",
            "--confidence",
            "high",
            "--level",
            "apply",
            "--mode",
            "teach",
        ],
        &["learn", "note", "alpha", "core/queue.md"],
        &["learn", "concepts", "alpha", concepts],
        &["learn", "tour", "export", "alpha", "first"],
        &["learn", "replay", "list", "alpha"],
    ];
    for args in commands {
        for text in [
            "{",
            "[1]\n",
            "5\n",
            "timezone: 5\n",
            "timezone: Not/AZone\n",
        ] {
            assert_hands_over_damaged(&home, args, text, || {
                std::fs::write(&settings, text).unwrap();
            });
        }
    }
}

/// #2904, audit row 20: PyYAML skips one byte order mark.
#[test]
fn learn_concepts_with_a_byte_order_mark_match_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "concepts-bom",
        cli: &[START_ALPHA],
        files: &[(".plaintext", "")],
    });
    let bom = concepts_file(&home, "in/bom.yaml", &format!("\u{feff}{CONCEPTS}"));
    for (label, last) in [
        ("learn.concepts bom check", "--check"),
        ("learn.concepts bom", "--consume"),
    ] {
        assert_same(
            &home,
            &["learn", "concepts", "alpha", &bom, last],
            true,
            label,
        );
    }
}

/// #2904, audit row 21: Python reads `str(Path(..))`, which drops `./`. A
/// relative path is read in the folder of the checkout.
#[test]
fn learn_note_set_with_a_dot_path_matches_python() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "note-dot",
        cli: &[START_ALPHA],
        files: &[(".plaintext", "")],
    });
    extend(&home, &[("in/note.md", "Synthetic note.\n")], &[]);
    let dot = format!("{}/in/./note.md", home.home.to_str().unwrap());
    for (label, source, rest) in [
        ("learn.note dot", dot.as_str(), &["--consume"][..]),
        ("learn.note relative", "./LICENSE", &[][..]),
        ("learn.note missing", "./no-such.md", &[][..]),
    ] {
        let mut args = vec!["learn", "note", "alpha", "01-core.md", "--set", source];
        args.extend_from_slice(rest);
        assert_same(&home, &args, true, label);
    }
    assert_same(
        &home,
        &["learn", "concepts", "alpha", "./no-such.yaml"],
        true,
        "learn.concepts missing dot path",
    );
}

/// #2904: `str(Path(..))` keeps two leading slashes and makes three or more
/// one, and `repr` escapes a no-break space.
#[test]
fn learn_missing_file_names_print_as_python_prints_them() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "missing-names",
        cli: &[START_ALPHA],
        files: &[(".plaintext", "")],
    });
    for (label, source) in [
        ("learn.note two slashes", "//no-such.md"),
        ("learn.note three slashes", "///no-such.md"),
        ("learn.note no-break space", "./no\u{a0}such.md"),
    ] {
        assert_same(
            &home,
            &["learn", "note", "alpha", "01-core.md", "--set", source],
            true,
            label,
        );
    }
    for (label, file) in [
        ("learn.concepts two slashes", "//no-such.yaml"),
        ("learn.concepts no-break space", "no\u{a0}such.yaml"),
    ] {
        assert_same(&home, &["learn", "concepts", "alpha", file], true, label);
    }
}

// Native-only differences from the recorded answers (#3411).
fn recovery_home() -> Home {
    prepare_step(
        &Setup {
            id: "learn-recovery",
            cli: &[],
            files: &[(".plaintext", "")],
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    )
}

fn replay_fixture(body: &str) -> (Home, std::process::Command) {
    let mut home = recovery_home();
    let repo = home.home.join("sample");
    std::fs::create_dir_all(repo.join("tests")).unwrap();
    let git = |args: &[&str]| {
        assert!(std::process::Command::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap()
            .status
            .success())
    };
    git(&["init", "-q"]);
    for (file, subject) in [("README.md", "initial"), ("answer.txt", "exercise (#7)")] {
        std::fs::write(repo.join(file), "sample").unwrap();
        if file == "answer.txt" {
            std::fs::write(repo.join("tests/test_sample.py"), "").unwrap();
        }
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            subject,
        ]);
    }
    fake_tools(&mut home, &[("runner", body)]);
    let runner = home._dir.path().join("fake-bin/runner");
    let command = native_command(
        &home,
        &[
            "learn",
            "replay",
            "start",
            "alpha",
            "7",
            "--repo",
            repo.to_str().unwrap(),
            "--python",
            runner.to_str().unwrap(),
        ],
    );
    (home, command)
}

#[test]
fn replay_reports_each_stage_before_the_slow_runner_starts() {
    let (home, mut start) = replay_fixture(
        r#"
stage=before
if [ -f answer.txt ]; then stage=with; fi
/usr/bin/grep -Fx "Running tests $stage the change." "$HOME/progress" || exit 1
/bin/sleep 0.1
if [ "$stage" = before ]; then
    echo 'ERROR collecting tests/test_sample.py'
    : > "$HOME/collected"
    exit 2
fi
echo 'PASSED tests/test_sample.py::test_sample'
"#,
    );
    let progress = home.home.join("progress");
    let out = start
        .stderr(std::fs::File::create(&progress).unwrap())
        .output()
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(progress).unwrap(),
        "Running tests before the change.\nRunning tests with the change.\n"
    );
    assert!(home.home.join("collected").exists());
    assert!(out.status.success(), "{out:?}");
    assert!(!String::from_utf8(out.stdout)
        .unwrap()
        .contains("Running tests"));
}

#[test]
fn missing_pytest_is_not_a_broken_pr_and_creates_no_task() {
    for (runner, expected) in [
        (
            "echo \"$0: No module named pytest\" >&2; exit 1",
            "pytest is missing",
        ),
        (
            "echo 'ERROR collecting tests/test_sample.py'; exit 2",
            "tests fail on the PR itself",
        ),
    ] {
        let (home, mut start) = replay_fixture(runner);
        let out = start.output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        let message = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
        assert!(message.contains(expected), "{message}");
        if expected == "pytest is missing" {
            assert!(
                message.contains("--python") && !message.contains("fail on the PR"),
                "{message}"
            );
        }
        assert_eq!(
            std::fs::read_dir(home.data.join("learn/alpha/replay"))
                .unwrap()
                .count(),
            0
        );
    }
}

#[test]
fn damaged_deck_is_saved_before_cli_and_web_imports() {
    strict(NOW);
    for via in ["cli", "ui"] {
        let home = staged_recovery_home();
        let folder = home.data.join("learn/alpha");
        let deck = folder.join("concepts.yaml");
        let backup = "concepts-2026-11-20-090000.yaml";
        let saved = folder.join(backup);
        let log = folder.join("log.jsonl");
        let answers="{\"concept\":\"queue\",\"result\":\"correct\"}\n{\"concept\":\"worker\",\"result\":\"wrong\"}\n";
        let broken = "concepts: [unfinished\n";
        std::fs::write(&deck, broken).unwrap();
        std::fs::write(&log, answers).unwrap();
        let input = home.home.join("new.yaml");
        std::fs::write(&input, CONCEPTS).unwrap();
        let mut cmd = native_command(
            &home,
            &[
                "learn",
                "concepts",
                "alpha",
                input.to_str().unwrap(),
                "--consume",
            ],
        );
        if via == "ui" {
            cmd.env("CAREERBREW_NATIVE_VIA", "ui");
        } else {
            cmd.arg("--json");
        }
        std::fs::write(&saved, "earlier backup").unwrap();
        let refused = cmd.output().unwrap();
        assert_eq!(refused.status.code(), Some(2), "{refused:?}");
        assert!(String::from_utf8(refused.stderr).unwrap().contains(backup));
        for (path, content) in [
            (&deck, broken),
            (&log, answers),
            (&input, CONCEPTS),
            (&saved, "earlier backup"),
        ] {
            assert_eq!(std::fs::read_to_string(path).unwrap(), content);
        }
        assert!(!folder.join("srs/decks/concepts.yaml").exists());
        std::fs::remove_file(&saved).unwrap();
        let imported = cmd.output().unwrap();
        assert!(imported.status.success(), "{imported:?}");
        let text = String::from_utf8(imported.stdout).unwrap();
        if via == "ui" {
            assert!(text.contains(backup), "{text}");
        } else {
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&text).unwrap()["backup"],
                backup
            );
        }
        assert_eq!(std::fs::read_to_string(saved).unwrap(), broken);
        assert_eq!(std::fs::read_to_string(log).unwrap(), answers);
        assert!(std::fs::read_to_string(deck).unwrap().contains("The queue"));
        assert!(!input.exists());
    }
}

fn staged_recovery_home() -> Home {
    let home = recovery_home();
    let source = home.home.join("readme.md");
    std::fs::write(&source, "# Sample").unwrap();
    let start = native_command(
        &home,
        &[
            "learn",
            "start",
            "alpha",
            "--file",
            &format!("readme:{}", source.display()),
        ],
    )
    .output()
    .unwrap();
    assert!(start.status.success(), "{start:?}");
    home
}

#[test]
fn invalid_utf8_is_preserved_even_when_a_later_deck_write_fails() {
    strict(NOW);
    for fail_late in [false, true] {
        let home = staged_recovery_home();
        let folder = home.data.join("learn/alpha");
        let broken = b"concepts: [\xff]\n";
        let backup = "concepts-2026-11-20-090000.yaml";
        std::fs::write(folder.join("concepts.yaml"), broken).unwrap();
        let input = home.home.join("new.yaml");
        std::fs::write(&input, CONCEPTS).unwrap();
        if fail_late {
            std::fs::write(folder.join("srs"), "blocks the card deck").unwrap();
        }
        let out = native_command(
            &home,
            &[
                "learn",
                "concepts",
                "alpha",
                input.to_str().unwrap(),
                "--consume",
            ],
        )
        .output()
        .unwrap();
        assert_eq!(
            out.status.code(),
            Some(if fail_late { 2 } else { 0 }),
            "{out:?}"
        );
        let message = if fail_late { out.stderr } else { out.stdout };
        assert!(String::from_utf8(message).unwrap().contains(backup));
        assert_eq!(std::fs::read(folder.join(backup)).unwrap(), broken);
        assert_eq!(input.exists(), fail_late);
        if !fail_late {
            assert!(std::fs::read_to_string(folder.join("concepts.yaml"))
                .unwrap()
                .contains("The queue"));
        }
    }
}

fn toy_git(home: &Home, args: &[&str]) {
    let status = std::process::Command::new("git")
        .current_dir(home.home.join("toyrepo"))
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
        ])
        .args(args)
        .status()
        .unwrap();
    assert!(status.success());
}

fn toy_cli(home: &Home, args: &[&str]) -> String {
    let out = native_command(home, args)
        .current_dir(&home.home)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {out:?}");
    String::from_utf8(out.stdout).unwrap()
}

const START_TOY: &[&str] = &["learn", "start", "toy", "--repo", "./toyrepo"];

fn retry_lesson() -> Home {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "retry-lesson",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    let repo = home.home.join("toyrepo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/retry.py"), "RETRIES = 3\n").unwrap();
    std::fs::write(repo.join("README.md"), "Toy\n").unwrap();
    toy_git(&home, &["init", "-q"]);
    toy_git(&home, &["add", "."]);
    toy_git(&home, &["commit", "-qm", "Three retries"]);
    toy_cli(&home, START_TOY);
    std::fs::write(home.home.join("lesson.yaml"), "concepts:\n  - {id: retry, section: core, title: Retries, cites: [repo:toyrepo/src/retry.py], questions: [{bloom: apply, prompt: 'How many retries?', answer: Three}]}\n").unwrap();
    toy_cli(&home, &["learn", "concepts", "toy", "lesson.yaml"]);
    for _ in 0..2 {
        toy_cli(
            &home,
            &[
                "learn",
                "answer",
                "toy",
                "retry",
                "--result",
                "correct",
                "--confidence",
                "high",
                "--level",
                "apply",
                "--mode",
                "quiz",
            ],
        );
    }
    home
}

fn study_records(home: &Home) -> Vec<Vec<u8>> {
    [
        "log.jsonl",
        "model.json",
        "srs/card-state.json",
        "srs/card-reviews.jsonl",
    ]
    .iter()
    .map(|file| std::fs::read(home.data.join("learn/toy").join(file)).unwrap())
    .collect()
}

// Intentional difference from Python: code citations take precedence over docs.
#[test]
fn committed_retry_change_marks_only_the_cited_source() {
    let home = retry_lesson();
    let before = study_records(&home);
    let repo = home.home.join("toyrepo");
    std::fs::write(repo.join("src/retry.py"), "RETRIES = 5\n").unwrap();
    toy_git(&home, &["commit", "-qam", "Five retries"]);
    let result = toy_cli(&home, START_TOY);
    assert!(
        result.contains("changed: repo:toyrepo; unchanged: 0"),
        "{result}"
    );
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.data.join("learn/toy/manifest.json")).unwrap())
            .unwrap();
    assert_eq!(manifest["stale"], serde_json::json!(["repo:toyrepo"]));
    assert_eq!(study_records(&home), before);
}

// Intentional difference from Python: Git diff alone misses untracked steps.
#[test]
fn edited_untracked_tour_step_is_stale_on_export() {
    check_untracked_export(true);
}

#[test]
fn just_approved_untracked_step_does_not_claim_an_edit() {
    check_untracked_export(false);
}

fn check_untracked_export(edit: bool) {
    let home = retry_lesson();
    let before = study_records(&home);
    let demo = home.home.join("toyrepo/demo.py");
    std::fs::write(&demo, "print(3)\n").unwrap();
    std::fs::write(home.home.join("demo.json"),r#"{"repo":"toyrepo","title":"Demo","steps":[{"file":"demo.py","line":1,"description":"Show the count."}]}"#).unwrap();
    toy_cli(&home, &["learn", "tour", "add", "toy", "demo", "demo.json"]);
    toy_cli(
        &home,
        &[
            "learn", "tour", "approve", "toy", "demo", "--by", "Reviewer",
        ],
    );
    if edit {
        std::fs::write(&demo, "print(5)\n").unwrap();
    }
    let out = toy_cli(&home, &["learn", "tour", "export", "toy", "demo"]);
    assert!(out.contains("stale, 0/1"), "{out}");
    let exported: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.data.join("out/tours/toy-demo.tour")).unwrap())
            .unwrap();
    let note = exported["steps"][0]["description"].as_str().unwrap();
    assert!(
        note.contains("Git does not track demo.py, so changes cannot be checked."),
        "{note}"
    );
    assert!(!note.contains("Changed since"), "{note}");
    assert_eq!(study_records(&home), before);
}

#[test]
fn folder_whole_repo_and_note_citations_keep_their_scope() {
    let home = retry_lesson();
    let lesson = home.home.join("lesson.yaml");
    let original = std::fs::read_to_string(&lesson).unwrap();
    let import = |cite: &str| {
        std::fs::write(&lesson, original.replace("repo:toyrepo/src/retry.py", cite)).unwrap();
        toy_cli(&home, &["learn", "concepts", "toy", "lesson.yaml"]);
        let out = toy_cli(&home, START_TOY);
        assert!(out.contains("changed: none"), "{cite}: {out}");
    };
    let repo = home.home.join("toyrepo");
    import("repo:toyrepo/src");
    std::fs::write(repo.join("src/local.rs"), "local").unwrap();
    std::fs::write(repo.join("README.md"), "outside").unwrap();
    assert!(toy_cli(&home, START_TOY).contains("changed: none"));
    std::fs::write(repo.join("src/retry.py"), "RETRIES = 5\n").unwrap();
    assert!(toy_cli(&home, START_TOY).contains("changed: repo:toyrepo"));
    import("repo:toyrepo");
    std::fs::write(repo.join("README.md"), "whole").unwrap();
    assert!(toy_cli(&home, START_TOY).contains("changed: repo:toyrepo"));
    toy_cli(
        &home,
        &["learn", "note", "toy", "retry.md", "--set", "lesson.yaml"],
    );
    import("note:retry.md");
    std::fs::write(repo.join("README.md"), "note").unwrap();
    assert!(toy_cli(&home, START_TOY).contains("changed: repo:toyrepo"));
    let second = home.home.join("second");
    std::fs::create_dir(&second).unwrap();
    std::fs::write(second.join("README.md"), "second").unwrap();
    toy_cli(&home, &["learn", "start", "toy", "--repo", "./second"]);
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(home.data.join("learn/toy/manifest.json")).unwrap())
            .unwrap();
    assert_eq!(manifest["sources"][0]["key"], "repo:second");
    assert_eq!(manifest["sources"][0]["docs"], 1);
}

#[test]
fn unreadable_concepts_keep_the_cited_baseline_until_repair() {
    let home = retry_lesson();
    let before = study_records(&home);
    let file = home.data.join("learn/toy/concepts.yaml");
    let saved = std::fs::read(&file).unwrap();
    let source = || {
        let manifest: serde_json::Value = serde_json::from_slice(
            &std::fs::read(home.data.join("learn/toy/manifest.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(manifest["stale"], serde_json::json!([]));
        manifest["sources"][0].clone()
    };
    let original = source();
    assert!(original["hash"].as_str().unwrap().starts_with("cited:"));
    std::fs::write(&file, "concepts: [").unwrap();
    let out = toy_cli(&home, START_TOY);
    assert_eq!(
        out.matches("learn/toy/concepts.yaml cannot be read")
            .count(),
        1,
        "{out}"
    );
    assert!(out.contains("changes were not checked"), "{out}");
    assert!(out.contains("import the deck again"), "{out}");
    assert!(out.contains("changed: none"), "{out}");
    assert_eq!(source(), original);
    std::fs::write(&file, saved).unwrap();
    let out = toy_cli(&home, START_TOY);
    assert!(out.contains("changed: none"), "{out}");
    assert!(!out.contains("no baseline yet"), "{out}");
    assert_eq!(source()["hash"], original["hash"]);
    std::fs::write(home.home.join("toyrepo/src/retry.py"), "RETRIES = 5\n").unwrap();
    assert!(toy_cli(&home, START_TOY).contains("changed: repo:toyrepo"));
    assert_eq!(study_records(&home), before);
}

#[test]
fn legacy_lesson_explains_missing_baseline_once() {
    let home = retry_lesson();
    let path = home.data.join("learn/toy/manifest.json");
    let mut manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    manifest["sources"][0]["hash"] = serde_json::json!("legacy-document-digest");
    std::fs::write(path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    let out = toy_cli(&home, START_TOY);
    assert!(out.contains("no baseline yet"), "{out}");
    assert!(!toy_cli(&home, START_TOY).contains("no baseline yet"));
}

#[test]
fn folder_cites_without_a_git_file_list_check_repository_documents() {
    for (name, suffix, use_git) in [
        ("slash", "/", true),
        ("plain", "/src", false),
        ("untracked", "/src", true),
    ] {
        let home = retry_lesson();
        let repo = home.home.join(name);
        std::fs::create_dir_all(repo.join("src")).unwrap();
        std::fs::write(repo.join("src/local.rs"), "local").unwrap();
        let readme = repo.join("README.md");
        std::fs::write(&readme, "before").unwrap();
        if use_git {
            assert!(std::process::Command::new("git")
                .args(["init", "-q"])
                .arg(&repo)
                .status()
                .unwrap()
                .success());
        }
        let start = ["learn", "start", "toy", "--repo", name];
        toy_cli(&home, &start);
        let lesson = home.home.join("lesson.yaml");
        let original = std::fs::read_to_string(&lesson).unwrap();
        std::fs::write(
            &lesson,
            original.replace("repo:toyrepo/src/retry.py", &format!("repo:{name}{suffix}")),
        )
        .unwrap();
        toy_cli(&home, &["learn", "concepts", "toy", "lesson.yaml"]);
        let before = study_records(&home);
        let out = toy_cli(&home, &start);
        assert!(out.contains("changed: none"), "{name}: {out}");
        std::fs::write(&readme, "after").unwrap();
        let out = toy_cli(&home, &start);
        assert!(
            out.contains(&format!("changed: repo:{name}")),
            "{name}: {out}"
        );
        assert_eq!(study_records(&home), before);
    }
}
