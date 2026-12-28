//! Parity cases for the `rust-22` native handlers (`src/steps/rust22.rs`):
//! the served route key runs in fresh synthetic homes on both sides, plus
//! cases the handler must refuse and one negative control.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::{strict, Setup};
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-11-20T09:00:00";
const TERMS: (&str, &str) = ("sensitive-terms.txt", "zebrafruit\n");

fn refuses(setup: &Setup, args: &[&str], label: &str) {
    let home = prepare_setup(setup);
    assert!(
        !assert_same(&home, args, false, label),
        "{label}: {args:?} served"
    );
}

const ATTEMPTS: &str = concat!(
    "{\"exercise\": \"two-sum\", \"score\": 0.5, \"correct\": false, \"seconds\": 40}\n",
    "{\"exercise\": \"two-sum\", \"score\": 1, \"correct\": false}\n",
    "{\"exercise\": \"valid-anagram\", \"score\": 1.0, \"correct\": true, \"seconds\": null}\n",
);

#[test]
fn exercises_list_matches_python() {
    strict(NOW);
    // Route key: "exercises.list".
    let home = prepare_setup(&Setup {
        id: "exercises",
        cli: &[],
        files: &[],
    });
    assert_same(&home, &["exercises", "list"], true, "exercises.list fresh");
    let progress = Setup {
        id: "exercises-progress",
        cli: &[],
        files: &[
            ("tutor/exercise-attempts.jsonl", ATTEMPTS),
            (
                "tutor/synced-solved.json",
                "{\"exercises\": [\"contains-duplicate\", \"no-such-one\"]}",
            ),
        ],
    };
    let home = prepare_setup(&progress);
    assert_same(
        &home,
        &["exercises", "list"],
        true,
        "exercises.list progress",
    );
    let bad = Setup {
        id: "exercises-bad",
        cli: &[],
        files: &[(
            "tutor/exercise-attempts.jsonl",
            "{\"exercise\": \"two-sum\", \"correct\": true}\n",
        )],
    };
    refuses(
        &bad,
        &["exercises", "list"],
        "exercises.list row without score",
    );
    let terms = Setup {
        id: "exercises-terms",
        cli: &[],
        files: &[TERMS],
    };
    let h = prepare_setup(&terms);
    assert_same(&h, &["exercises", "list"], true, "exercises.list redaction");
    // `exercises list` reads no machine role (#2900).
    let h = prepare_setup(&Setup {
        id: "exercises-list-work",
        cli: &[],
        files: &[PLAIN, ("machine.yaml", "role: corporate\n")],
    });
    assert_same(
        &h,
        &["exercises", "list"],
        true,
        "exercises.list work machine",
    );
}

const PLAIN: (&str, &str) = (".plaintext", "");

/// Rows that each miss a required field: `validate` stops before it runs
/// the reference solution.
const PARTIAL: &str = concat!(
    "- id: half-done\n",
    "  order: 7\n",
    "  pattern: two pointers\n",
    "  title: Half\n",
    "- order: 8\n",
    "  title: No id\n",
    "- id: 42\n",
);

fn data_path(home: &common::Home, rel: &str) -> String {
    home.data.join(rel).display().to_string()
}

// Incomplete rows never execute a solution. Runner discovery requires
// execute permission. The marker has no executable format.
fn validation_home(setup: &Setup) -> common::Home {
    use std::os::unix::fs::PermissionsExt;

    let mut home = prepare_setup(setup);
    let checkout = home._dir.path().join("validator");
    let interpreter = checkout.join("bin/python3");
    std::fs::create_dir_all(interpreter.parent().unwrap()).unwrap();
    std::fs::write(&interpreter, "discovery only").unwrap();
    std::fs::set_permissions(&interpreter, std::fs::Permissions::from_mode(0o755)).unwrap();
    home.path = format!("{}:{}", checkout.join("bin").display(), home.path);
    home.oracle_inputs.push(interpreter);
    common::with_env(
        &mut home,
        "CAREERBREW_NATIVE_REPO",
        checkout.to_str().unwrap(),
    );
    let catalog = common::repo().join("knowledge/exercises");
    common::with_env(&mut home, "CAREERBREW_EXERCISES", catalog.to_str().unwrap());
    home
}

#[test]
fn exercises_check_matches_python() {
    strict(NOW);
    // Route key: "exercises.check".
    let setup = Setup {
        id: "exercises-check",
        cli: &[],
        files: &[
            PLAIN,
            ("rows.yaml", PARTIAL),
            ("one.yaml", "id: lonely\nlesson: l\n"),
            ("empty-list.yaml", "[]\n"),
            ("scalar.yaml", "just text\n"),
        ],
    };
    let home = validation_home(&setup);
    for rel in ["rows.yaml", "one.yaml", "empty-list.yaml"] {
        let path = data_path(&home, rel);
        assert_same(
            &home,
            &["exercises", "check", &path],
            true,
            &format!("exercises.check {rel}"),
        );
    }
    let gone = data_path(&home, "gone.yaml");
    assert_same(
        &home,
        &["exercises", "check", &gone],
        true,
        "exercises.check missing absolute file",
    );
    assert_same(
        &home,
        &["exercises", "check", "no-such-exercise-file.yaml"],
        true,
        "exercises.check missing relative file",
    );
    // Negative control: a row Python cannot read as a mapping.
    let scalar = data_path(&home, "scalar.yaml");
    assert!(
        !assert_same(&home, &["exercises", "check", &scalar], false, "scalar"),
        "exercises.check scalar served"
    );
    // A path pathlib prints another way: Python's form of it is served.
    assert_same(
        &home,
        &["exercises", "check", "./no-such-exercise-file.yaml"],
        true,
        "exercises.check dot path",
    );
}

/// A home whose catalog is the small fixture one, for both sides.
fn practice_home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> common::Home {
    let mut home = validation_home(&Setup {
        id,
        cli: &[],
        files,
    });
    for (key, dir) in [
        ("CAREERBREW_EXERCISES", "tests/fixtures/exercises"),
        ("CAREERBREW_HTTP_FIXTURES", "tests/fixtures/http"),
    ] {
        let dir = common::repo().join(dir).display().to_string();
        home.oracle_inputs.push(std::path::PathBuf::from(&dir));
        home.env.push((key.to_owned(), dir));
    }
    home
}

#[test]
fn a_leetcode_sync_matches_python() {
    strict(NOW);
    let home = practice_home("exercises-leetcode", &[PLAIN]);
    assert_same(
        &home,
        &["exercises", "sync", "--leetcode", "someone"],
        true,
        "exercises.sync leetcode",
    );
    assert_same(
        &home,
        &["exercises", "sync", "--leetcode", "not a name"],
        true,
        "exercises.sync bad username",
    );
}

#[test]
fn exercises_sync_matches_python() {
    strict(NOW);
    // Route key: "exercises.sync".
    let fresh = Setup {
        id: "exercises-sync",
        cli: &[],
        files: &[PLAIN],
    };
    let home = prepare_setup(&fresh);
    assert_same(
        &home,
        &[
            "exercises",
            "sync",
            "contains-duplicate",
            "two-sum",
            "no-such-slug",
            "no-such-slug",
        ],
        true,
        "exercises.sync fresh",
    );
    assert_same(
        &home,
        &["exercises", "sync"],
        true,
        "exercises.sync nothing",
    );
    let had = Setup {
        id: "exercises-sync-had",
        cli: &[],
        files: &[
            PLAIN,
            (
                "tutor/synced-solved.json",
                "{\"exercises\": [\"zz-old\", \"two-sum\"], \"source\": \"leetcode\", \"at\": \"x\", \"extra\": 1}",
            ),
        ],
    };
    let home = prepare_setup(&had);
    assert_same(
        &home,
        &["exercises", "sync", "two-sum", "valid-anagram"],
        true,
        "exercises.sync merge",
    );
    let empty = Setup {
        id: "exercises-sync-empty",
        cli: &[],
        files: &[PLAIN, ("tutor/synced-solved.json", "[]")],
    };
    let home = prepare_setup(&empty);
    assert_same(
        &home,
        &["exercises", "sync", "two-sum"],
        true,
        "exercises.sync empty list file",
    );
    let sealed = Setup {
        id: "exercises-sync-sealed",
        cli: &[],
        files: &[],
    };
    assert_same(
        &prepare_setup(&sealed),
        &["exercises", "sync", "two-sum"],
        true,
        "sync sealed",
    );
    // A work machine answers with the role refusal (RoleError in Python).
    let corporate = Setup {
        id: "exercises-sync-corporate",
        cli: &[],
        files: &[PLAIN, ("machine.yaml", "role: corporate\n")],
    };
    assert_same(
        &prepare_setup(&corporate),
        &["exercises", "sync", "two-sum"],
        true,
        "sync corporate",
    );
    let bad = Setup {
        id: "exercises-sync-bad",
        cli: &[],
        files: &[
            PLAIN,
            (
                "tutor/synced-solved.json",
                "{\"exercises\": [1, \"two-sum\"]}",
            ),
        ],
    };
    refuses(&bad, &["exercises", "sync", "two-sum"], "sync odd list");
}

#[test]
fn exercises_submit_matches_python() {
    strict(NOW);
    // Route key: "exercises.submit".
    let setup = Setup {
        id: "exercises-submit",
        cli: &[],
        files: &[PLAIN, ("answer.py", "def f(x):\n    return x\n")],
    };
    let home = prepare_setup(&setup);
    assert_same(
        &home,
        &["exercises", "submit", "two-sum", "no-such-answer.py"],
        true,
        "exercises.submit missing file",
    );
    let answer = data_path(&home, "answer.py");
    assert_same(
        &home,
        &["exercises", "submit", "no-such-exercise", &answer],
        true,
        "exercises.submit unknown id",
    );
    assert_same(
        &home,
        &[
            "exercises",
            "submit",
            "no-such-exercise",
            &answer,
            "--seconds",
            "30",
        ],
        true,
        "exercises.submit unknown id with seconds",
    );
    // pathlib drops `.` parts and doubled slashes before the read (#2900).
    for path in ["./gone.py", ".//no-such-folder/./gone.py/"] {
        assert_same(
            &home,
            &["exercises", "submit", "two-sum", path],
            true,
            "exercises.submit dotted path",
        );
    }
    for id in ["na\u{ef}ve-sum", "cafe\u{301}"] {
        assert_same(
            &home,
            &["exercises", "submit", id, &answer],
            true,
            "exercises.submit id outside ASCII",
        );
    }
    // An id with a quote: KeyError's repr quotes it another way.
    assert!(
        !assert_same(
            &home,
            &["exercises", "submit", "it's", &answer],
            false,
            "quoted id"
        ),
        "exercises.submit quoted id served"
    );
    let terms = Setup {
        id: "exercises-submit-terms",
        cli: &[],
        files: &[PLAIN, TERMS],
    };
    let h = prepare_setup(&terms);
    assert_same(
        &h,
        &[
            "exercises",
            "submit",
            "no-such-exercise",
            "no-such-answer.py",
        ],
        true,
        "submit redaction",
    );
    let corporate = Setup {
        id: "exercises-submit-corporate",
        cli: &[],
        files: &[PLAIN, ("machine.yaml", "role: corporate\n")],
    };
    assert_same(
        &prepare_setup(&corporate),
        &[
            "exercises",
            "submit",
            "no-such-exercise",
            "no-such-answer.py",
        ],
        true,
        "submit corporate",
    );
}

#[test]
fn exercise_outputs_with_matching_terms() {
    strict(NOW);
    let h = validation_home(&Setup {
        id: "exercise-matching-terms",
        cli: &[],
        files: &[
            PLAIN,
            (
                "sensitive-terms.txt",
                "missing\nno-such-answer\ntwo-sum\nmarked solved\n",
            ),
            ("rows.yaml", PARTIAL),
        ],
    });
    let rows = data_path(&h, "rows.yaml");
    for args in [
        &["exercises", "list"][..],
        &["exercises", "check", &rows],
        &[
            "exercises",
            "submit",
            "no-such-exercise",
            "no-such-answer.py",
        ],
        &["exercises", "sync", "two-sum"],
    ] {
        assert_same(&h, args, true, "exercise output with matching terms");
    }
}

#[test]
fn exercises_use_plugin_terms() {
    strict(NOW);
    let h = validation_home(&Setup {
        id: "exercises-plugin-terms",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[PLAIN, ("partial.yaml", "id: PROJECTZEBRA\n")],
    });
    let path = data_path(&h, "partial.yaml");
    for args in [
        &["exercises", "list"][..],
        &["exercises", "check", &path],
        &["exercises", "submit", "two-sum", "PROJECTZEBRA.py"],
        &["exercises", "sync", "two-sum"],
    ] {
        assert_same(&h, args, true, "exercises with an installed plugin");
    }
}
