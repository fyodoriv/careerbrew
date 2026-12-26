//! Actual Python solution execution through the native exercise command.
mod common;
use common::{observe, prepare_setup, strict, with_env, Setup, Side};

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

#[test]
fn a_known_exercise_runs_and_records_through_the_native_command() {
    strict("2026-11-20T09:00:00");
    let mut home = prepare_setup(&Setup {
        id: "exercises-runtime",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "good.py",
                "def contains_duplicate(nums):\r\n    return len(set(nums)) != len(nums)\r\n",
            ),
            (
                "bad.py",
                "def contains_duplicate(nums):\n    return False\n",
            ),
            ("broken.yaml", FULL),
        ],
    });
    let catalog = common::repo().join("tests/fixtures/exercises");
    with_env(&mut home, "CAREERBREW_EXERCISES", catalog.to_str().unwrap());

    let broken = home.data.join("broken.yaml");
    let checked = observe(
        &home,
        &["exercises", "check", broken.to_str().unwrap()],
        &Side::Native,
    );
    assert_eq!(checked.code, Some(1), "{checked:?}");
    assert!(
        checked.stdout.contains("reference solution fails to run"),
        "{checked:?}"
    );

    let checked = observe(&home, &["exercises", "check"], &Side::Native);
    assert_eq!(checked.code, Some(0), "{checked:?}");
    assert!(checked.stdout.contains("0 problem(s)"), "{checked:?}");

    for (file, exit) in [("bad.py", 1), ("good.py", 0)] {
        let path = home.data.join(file);
        let answer = observe(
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
        assert_eq!(answer.code, Some(exit), "{answer:?}");
        assert!(answer
            .files
            .iter()
            .any(|file| file.starts_with("tutor/exercise-attempts.jsonl ")));
        assert!(answer
            .events
            .iter()
            .any(|row| row.contains("exercise.submit")));
    }
}
