//! One process owns a synthetic home for the complete practice session.
use careerbrew_cli::steps::rust22::{submit_practice, sync_profile};
use careerbrew_exercises::runner::PythonPractice;
use careerbrew_teacher::{seams, Ctx};
use serde_json::Value;
use std::path::Path;

// Run the real solution, then simulate a missing style checker on any host.
struct WithoutRuff(PythonPractice);

impl seams::Runner for WithoutRuff {
    fn run(&self, exercise: &Value, code: &str) -> careerbrew_teacher::Result<Value> {
        seams::Runner::run(&self.0, exercise, code)
    }

    fn grade(
        &self,
        exercise: &Value,
        code: &str,
        outcome: &Value,
    ) -> careerbrew_teacher::Result<Value> {
        let missing = PythonPractice {
            interpreter: "/nonexistent/python3".into(),
        };
        let grade = missing.grade(exercise, code, outcome);
        if grade["correct"] == true {
            assert_eq!(grade["style_checked"], false);
            assert_eq!(grade["style"], serde_json::json!([]));
        }
        Ok(grade)
    }
}

#[test]
fn a_practice_session_records_attempts_repeats_and_synced_work() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join(".plaintext"), "").unwrap();
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(home.path()),
    );
    std::env::set_var(
        "CAREERBREW_EXERCISES",
        repo.join("tests/fixtures/exercises"),
    );
    std::env::set_var("CAREERBREW_HTTP_FIXTURES", repo.join("tests/fixtures/http"));
    std::env::set_var("CAREERBREW_NOW", "2026-11-20T09:00:00+00:00");
    std::env::set_var("CAREERBREW_EVENTS", "on");
    std::env::remove_var("LEETCODE_SESSION");
    std::env::remove_var("LEETCODE_CSRF");
    // A leftover application environment must never select the exercise interpreter.
    let stale = home.path().join(".venv/bin");
    std::fs::create_dir_all(&stale).unwrap();
    std::os::unix::fs::symlink("/bin/false", stale.join("python")).unwrap();
    let runner = PythonPractice::find(home.path()).expect("python3");
    assert_eq!(runner.interpreter.file_name().unwrap(), "python3");
    let mut providers = seams::Seams::synthetic(&repo).unwrap();
    // The solutions are Python code. Use the interpreter the product finds.
    providers.runner = Box::new(WithoutRuff(runner));
    let ctx = Ctx::from_env(&repo, providers).unwrap();
    let id = "contains-duplicate";
    let bad = "def contains_duplicate(nums):\n    return False\n";
    for repeat in [false, true] {
        let result = submit_practice(&ctx, id, bad, Some(300)).unwrap();
        assert_eq!(result.code, 1);
        assert!(result.stdout.contains("mistake ("));
        assert_eq!(result.stdout.contains("repeat mistake"), repeat);
    }
    let good = "def contains_duplicate(nums):\n    return len(set(nums)) != len(nums)\n";
    let result = submit_practice(&ctx, id, good, Some(120)).unwrap();
    assert_eq!(result.code, 0, "{}", result.stdout);
    // Intentional difference from Python. No credit for an unchecked style.
    assert!(
        result
            .stdout
            .contains("5/5 tests · score 0.9 · complexity O(n): ok · Style: Not checked"),
        "{}",
        result.stdout
    );
    let rows = seams::attempts(&ctx, Some(id)).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["first"], true);
    assert_eq!(rows[2]["first"], false);
    assert_eq!(rows[2]["style_checked"], false);
    assert_eq!(rows[2]["score"], 0.9);
    assert_eq!(seams::status(&ctx).unwrap()[id]["best_seconds"], 120);
    let sync = sync_profile("someone").unwrap();
    assert_eq!(sync.code, 0, "{}", sync.stdout);
    assert!(
        sync.stdout
            .contains("marked solved: 1 exercise(s) (1 new; 1 total) · not in the curriculum: 1"),
        "{}",
        sync.stdout
    );
    assert_eq!(seams::status(&ctx).unwrap()[id]["synced"], true);
    assert!(seams::next_exercise(&ctx, &[], &[]).unwrap().is_none());
    let log = std::fs::read_to_string(home.path().join("logs/events.jsonl")).unwrap();
    assert_eq!(log.matches("exercise.submit").count(), 3);
    assert_eq!(log.matches("exercise.sync").count(), 1);
    assert!(!log.contains("contains_duplicate"));

    // The story guard itself accepts the isolated grader. Never skip it.
    let blocker = home.path().join("bin/python3");
    let next = home.path().join("next/python3");
    for file in [&blocker, &next] {
        std::fs::create_dir(file.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink("/bin/sh", file).unwrap();
    }
    std::env::set_var(
        "PATH",
        std::env::join_paths([blocker.parent().unwrap(), next.parent().unwrap()]).unwrap(),
    );
    let selected = || {
        careerbrew_exercises::runner::PythonPractice::find(home.path())
            .unwrap()
            .interpreter
    };
    assert_eq!(selected(), blocker);
}
