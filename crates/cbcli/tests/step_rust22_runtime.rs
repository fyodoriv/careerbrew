//! Actual Python solution execution through the native exercise command.
mod common;
use common::{
    observe, observe_current, prepare_setup, restore, strict, with_env, Home, Setup, Side,
};
use serde_json::{json, Value};

const NOW: &str = "2026-11-20T09:00:00+00:00";
const GOOD: &str = "def contains_duplicate(nums):\n    return len(set(nums)) != len(nums)\n";
const BAD: &str = "def contains_duplicate(nums):\n    return False\n";
const TIP: &str =
    "Walk through a failing example by hand and compare each step with what your code does.";
const ATTEMPTS: &str = "tutor/exercise-attempts.jsonl";
const MISTAKES: &str = "tutor/mistakes.jsonl";

/// Every required field, with a solution that does not parse.
const FULL: &str = concat!(
    "id: broken-ref\n",
    "order: 1\n",
    "pattern: arrays and hashing\n",
    "difficulty: easy\n",
    "title: Broken\n",
    "statement: s\n",
    "function: f\n",
    "signature: 'def f(x):'\n",
    "tests:\n",
    "  - {args: [1], expected: 1}\n",
    "solution: 'def f(x) return'\n",
    "hints: [a, b]\n",
    "lesson: l\n",
);

fn rows(home: &Home, path: &str) -> Vec<Value> {
    std::fs::read_to_string(home.data.join(path))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn cli_run(route: &str, status: &str) -> String {
    let version = careerbrew_vault::events::project_version();
    format!(
        r#"command": "{route}";event": "cli.run";status": "{status}";v": "{version}";via": "cli";"#
    )
}

#[test]
fn a_known_exercise_runs_and_records_through_the_native_command() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "exercises-runtime",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "good.py",
                "def contains_duplicate(nums):\r\n    return len(set(nums)) != len(nums)\r\n",
            ),
            ("bad.py", BAD),
            ("broken.yaml", FULL),
        ],
    });
    let catalog = common::repo().join("tests/fixtures/exercises");
    with_env(&mut home, "CAREERBREW_EXERCISES", catalog.to_str().unwrap());

    // Run the real solution harness, but supply a known clean Ruff result.
    use std::os::unix::fs::{symlink, PermissionsExt};
    let repo = home._dir.path().join("practice");
    let interpreter = repo.join(".venv/bin/python");
    std::fs::create_dir_all(interpreter.parent().unwrap()).unwrap();
    symlink(common::repo().join("knowledge"), repo.join("knowledge")).unwrap();
    std::fs::write(
        &interpreter,
        r#"#!/bin/sh
if [ "$2" = "-m" ] && [ "$3" = "ruff" ]; then
    cat >/dev/null
    echo checked >> "$0.log"
    echo '[]'
    exit 0
fi
# The words of a syntax error follow the Python version. A Mac's own `python3` is older
# than the recorded one, so take Homebrew's when the Mac has it.
python=/opt/homebrew/bin/python3
[ -x "$python" ] || python=python3
exec "$python" "$@"
"#,
    )
    .unwrap();
    std::fs::set_permissions(&interpreter, std::fs::Permissions::from_mode(0o700)).unwrap();
    with_env(&mut home, "CAREERBREW_NATIVE_REPO", repo.to_str().unwrap());

    let broken = home.data.join("broken.yaml");
    let checked = observe(
        &home,
        &["exercises", "check", broken.to_str().unwrap()],
        &Side::Native,
    );
    assert_eq!(checked.code, Some(1), "{checked:?}");
    // Expected output and rows from the pinned Python implementation.
    assert_eq!(
        checked.stdout,
        concat!(
            "broken-ref: needs at least 4 tests (include edge cases)\n",
            "broken-ref: reference solution fails to run: SyntaxError: expected ':' (solution.py, line 1)\n",
            "exercises: 1 checked, 2 problem(s)\n",
        )
    );
    assert_eq!(checked.events, [cli_run("exercises.check", "fail")]);
    let check_files = checked.files;

    let checked = observe(&home, &["exercises", "check"], &Side::Native);
    assert_eq!(checked.code, Some(0), "{checked:?}");
    assert_eq!(checked.stdout, "exercises: 1 checked, 0 problem(s)\n");
    assert_eq!(checked.events, [cli_run("exercises.check", "ok")]);
    assert_eq!(checked.files, check_files);

    restore(&home);
    let version = careerbrew_vault::events::project_version();
    let mut attempts = Vec::new();
    let mut mistakes = Vec::new();
    let mut events = Vec::new();
    for (file, code, correct, passed, score, first, repeat) in [
        ("bad.py", BAD, false, 3, 0.42, true, false),
        ("bad.py", BAD, false, 3, 0.42, false, true),
        ("good.py", GOOD, true, 5, 1.0, false, false),
    ] {
        let path = home.data.join(file);
        let answer = observe_current(
            &home,
            &[
                "exercises",
                "submit",
                "contains-duplicate",
                path.to_str().unwrap(),
                "--seconds",
                "60",
            ],
            &Side::Native,
        );
        assert_eq!(answer.code, Some(i32::from(!correct)), "{answer:?}");
        let expected = if correct {
            "5/5 tests · score 1.0 · complexity O(n): ok\n".to_owned()
        } else {
            let prefix = if repeat { "repeat " } else { "" };
            format!("3/5 tests · score 0.42\n{prefix}mistake (wrong-answer): {TIP}\n")
        };
        assert_eq!(answer.stdout, expected);
        attempts.push(json!({
            "exercise": "contains-duplicate", "at": NOW, "seconds": 60, "hints": 0,
            "correct": correct, "score": score, "passed": passed, "total": 5,
            "first": first, "complexity_ok": correct.then_some(true), "code": code,
        }));
        if correct {
            assert_eq!(
                std::fs::read_to_string(interpreter.with_extension("log")).unwrap(),
                "checked\n"
            );
        }
        assert_eq!(rows(&home, ATTEMPTS), attempts);
        if !correct {
            mistakes.push(json!({
                "at": NOW, "source": "contains-duplicate", "pattern": "arrays and hashing",
                "kind": "wrong-answer", "detail": "test 1", "tip": TIP, "repeat": repeat,
            }));
        }
        assert_eq!(rows(&home, MISTAKES), mistakes);
        if first {
            events.push(format!(
                r#"event": "cards.add";status": "ok";v": "{version}";"#
            ));
        }
        let status = if correct { "pass" } else { "fail" };
        events.push(format!(
            r#"event": "exercise.submit";seconds": 60;status": "{status}";v": "{version}";"#
        ));
        events.push(cli_run(
            "exercises.submit",
            if correct { "ok" } else { "fail" },
        ));
        assert_eq!(answer.events, events);
    }
    let deck = std::fs::read_to_string(home.data.join("tutor/decks/mistakes.yaml")).unwrap();
    let question = "[arrays and hashing] You made a wrong answer mistake (test 1). What do you do to prevent it?";
    let digest = careerbrew_policy::canary::sha256_hex(&format!("{}\0", json!(question)));
    assert_eq!(
        careerbrew_setup::value::yaml_read(&deck).unwrap(),
        json!({"cards": [{
            "id": format!("mistakes-{}", &digest[..10]), "question": question, "answer": TIP,
            "topic": "mistakes", "tags": ["mistakes", "arrays and hashing"],
        }]}),
    );
}

const COPY: &str = "def rotate(matrix): return [list(row) for row in zip(*matrix[::-1])]";
const ROTATE_TIP: &str = "Rotate the input matrix in place.";

#[test]
fn rotation_submit_teaches_mutation_only_for_a_copy() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "rotation-submit",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("copy.txt", COPY),
            (
                "exception.txt",
                "def rotate(matrix): raise ValueError('bad row')",
            ),
        ],
    });
    with_env(
        &mut home,
        "CAREERBREW_NATIVE_REPO",
        common::repo().to_str().unwrap(),
    );
    for (file, kind, tip) in [
        ("copy.txt", "in-place", ROTATE_TIP),
        ("exception.txt", "exception", "Swapping in the transpose over the full square swaps every pair twice back; only loop j > i."),
    ] {
        let path = home.data.join(file);
        let answer = observe(
            &home,
            &["exercises", "submit", "rotate-image", path.to_str().unwrap()],
            &Side::Native,
        );
        assert_eq!(answer.code, Some(1), "{answer:?}");
        let saved = rows(&home, MISTAKES);
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0]["kind"], kind);
        assert_eq!(saved[0]["tip"], tip);
        let line = format!("mistake ({kind}): {tip}");
        assert!(answer.stdout.lines().any(|s| s == line), "{answer:?}");
        let deck = std::fs::read_to_string(home.data.join("tutor/decks/mistakes.yaml")).unwrap();
        assert_eq!(careerbrew_setup::value::yaml_read(&deck).unwrap()["cards"][0]["answer"], tip);
    }
}

// Intentional difference: a rotated copy alone used to count as solved.
#[test]
fn rotation_requires_both_the_changed_input_and_the_return_value() {
    use careerbrew_exercises::{catalog, decide, runner::PythonPractice};

    let mut ex = catalog::load(&common::repo().join("knowledge/exercises"))
        .unwrap()
        .into_iter()
        .find(|ex| ex["id"] == "rotate-image")
        .unwrap();
    let practice = PythonPractice {
        interpreter: "python3".into(),
    };
    let out = practice.run(&ex, COPY).unwrap();
    assert_eq!(decide::grade(&ex, &out, &[])["correct"], false, "{out}");
    let square = ex["tests"]
        .as_array()
        .unwrap()
        .iter()
        .position(|case| case["args"][0] == json!([[1, 2], [3, 4]]))
        .unwrap();
    // The web result table prints the failing row's error.
    assert_eq!(out["results"][square]["error"], ROTATE_TIP);

    let tuples = "def rotate(matrix): matrix[:] = zip(*matrix[::-1]); return matrix";
    let out = practice.run(&ex, tuples).unwrap();
    assert_eq!(decide::grade(&ex, &out, &[])["passed"], 6, "{out}");

    let changed = "def rotate(matrix): matrix[:] = [list(row) for row in zip(*matrix[::-1])]";
    let out = practice.run(&ex, changed).unwrap();
    assert_eq!(out["results"][square]["ok"], false);
    let out = practice.run(&ex, ex["solution"].as_str().unwrap()).unwrap();
    assert_eq!(decide::grade(&ex, &out, &[])["passed"], 6, "{out}");

    ex["id"] = json!("rotate-copy");
    let out = practice.run(&ex, COPY).unwrap();
    assert_eq!(decide::grade(&ex, &out, &[])["passed"], 6, "{out}");
}
