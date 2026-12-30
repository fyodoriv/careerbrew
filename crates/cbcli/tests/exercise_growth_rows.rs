//! The growth check of a learner's Python solution (#30, #2088), run by the
//! native runner with `python3`. Synthetic code on the shipped exercises.

use std::path::Path;

use careerbrew_exercises::runner::{self, PythonPractice};
use careerbrew_exercises::{catalog, decide};
use serde_json::{json, Value};

fn practice() -> PythonPractice {
    PythonPractice {
        interpreter: "python3".into(),
    }
}

fn exercise(id: &str) -> Value {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    catalog::load(&root.join("knowledge/exercises"))
        .unwrap()
        .into_iter()
        .find(|ex| ex["id"] == id)
        .unwrap_or_else(|| panic!("no exercise {id}"))
}

/// An exercise with no tests, three sizes and one call per timed run.
fn synthetic(generator: &str) -> Value {
    json!({"function": "f", "tests": [], "scale": {
        "expected": "O(n^2)", "sizes": [2, 3, 4], "max_batch": 1, "generator": generator}})
}

const PLAIN_INPUT: &str = "def make(n):\n    return [n]\n";

/// The scaling rows of one practice run, and the decision on them.
fn scaled(ex: &Value, code: &str) -> (Vec<Value>, Value) {
    let out = practice().run(ex, code).unwrap();
    let rows = out["scale"].as_array().unwrap().clone();
    let decision = decide::complexity(ex.get("scale"), &rows).unwrap();
    (rows, decision)
}

/// The shipped solution under a wrapper: `wrapper` defines `name` and calls
/// `inner`, the solution's own function.
fn wrapped(ex: &Value, name: &str, inner: &str, wrapper: &str) -> String {
    let solution = ex["solution"].as_str().unwrap();
    let renamed = solution.replace(&format!("def {name}("), &format!("def {inner}("));
    assert_ne!(renamed, solution, "{name}");
    renamed + wrapper
}

#[test]
fn slow_samples_of_the_largest_size_do_not_reject_quadratic_growth() {
    // A made-up CPU clock. At n=4 all runs but one cost twice as much, as on a
    // busy machine. The median alone would show cubic growth.
    let clock = "import time\nelapsed = 0.0\nlarge = 0\ntime.process_time = lambda: elapsed\n\ndef make(n):\n    return [n]\n";
    let code = "def f(n):\n    global large, elapsed\n    large += n == 4\n    elapsed += n * n / (64 if n < 4 or large == 1 else 32)\n";
    let (rows, decision) = scaled(&synthetic(clock), code);
    assert_eq!(decision["ok"], true, "{decision} {rows:?}");
    assert_eq!(decision["slope"], json!(2.0), "{rows:?}");
}

#[test]
fn two_sizes_become_three_and_each_size_runs_five_times() {
    let ex = exercise("copy-list-with-random-pointer");
    assert_eq!(ex["scale"]["sizes"].as_array().unwrap().len(), 2);
    let (rows, _) = scaled(&ex, ex["solution"].as_str().unwrap());
    assert_eq!(rows.len(), 3, "{rows:?}");
    for row in &rows {
        let mut runs: Vec<f64> = serde_json::from_value(row["runs"].clone()).unwrap();
        runs.sort_by(f64::total_cmp);
        assert_eq!(runs.len(), 5);
        assert_eq!(row["ms"].as_f64(), Some(runs[2]), "{row}");
    }
}

#[test]
fn time_spent_waiting_for_a_cpu_is_not_growth() {
    let ex = exercise("unique-paths");
    // A run longer than one time slice waits twice as long as it ran.
    let busy = "\nimport time\n\ndef unique_paths(m, n):\n    used = time.process_time()\n    ways = _unique_paths(m, n)\n    used = time.process_time() - used\n    if used > 0.01:\n        time.sleep(2 * used)\n    return ways\n";
    let code = wrapped(&ex, "unique_paths", "_unique_paths", busy);
    let (rows, decision) = scaled(&ex, &code);
    assert_eq!(decision["ok"], true, "{decision} {rows:?}");
}

#[test]
fn the_scaling_run_may_wait_longer_than_one_test_run_may() {
    // 15 timed runs of 1.1 s each: past the 15 s wall limit of a test run.
    let code = "import time\ndef f(n):\n    time.sleep(1.1)\n";
    let (rows, decision) = scaled(&synthetic(PLAIN_INPUT), code);
    assert_eq!(decision["ok"], true, "{decision} {rows:?}");
    assert!(decision["slope"].is_number(), "{decision} {rows:?}");
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(
        rows.iter().all(|row| row.get("error").is_none()),
        "{rows:?}"
    );
}

#[test]
fn the_scaling_runs_together_may_use_more_cpu_than_one_run() {
    // 15 timed runs of 0.45 s of CPU each: past the 6 s limit of a test run.
    let code = "import time\ndef f(n):\n    end = time.process_time() + 0.45\n    while time.process_time() < end:\n        pass\n";
    let (rows, decision) = scaled(&synthetic(PLAIN_INPUT), code);
    assert!(decision["slope"].is_number(), "{decision} {rows:?}");
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(
        rows.iter().all(|row| row.get("error").is_none()),
        "{rows:?}"
    );
}

#[test]
fn a_hang_in_the_scaling_run_is_stopped_and_fails_it() {
    let ex = synthetic(PLAIN_INPUT);
    let code = "import time\ndef f(n):\n    time.sleep(60)\n";
    let language = practice().language().unwrap();
    let out = runner::run_within(&language, &ex, code, true, 2).unwrap();
    let rows = out["scale"].as_array().unwrap();
    assert_eq!(rows[0]["error"], "too slow", "{out}");
    let reason = rows[0]["reason"].as_str().unwrap();
    assert!(reason.contains("longer than 2 s"), "{reason}");
    let decision = decide::complexity(ex.get("scale"), rows).unwrap();
    assert_eq!(decision["ok"], false);
}

#[test]
fn a_cubic_solution_fails_the_quadratic_check() {
    let ex = json!({"function": "triples", "tests": [{"args": [2], "expected": 8}],
        "scale": {"expected": "O(n^2)", "sizes": [60, 300], "generator": PLAIN_INPUT}});
    let code = "def triples(n):\n    c = 0\n    for i in range(n):\n        for j in range(n):\n            for k in range(n):\n                c += 1\n    return c\n";
    let (rows, decision) = scaled(&ex, code);
    // Above the 50 ms floor, so the slope decides.
    let largest = rows.last().unwrap()["ms"].as_f64().unwrap();
    assert!(largest >= 50.0, "{rows:?}");
    assert_eq!(decision["ok"], false, "{decision}");
    assert!(decision["slope"].as_f64().unwrap() > 2.5, "{decision}");
}

#[test]
fn a_cpu_clock_of_whole_milliseconds_cannot_fail_a_correct_solution() {
    let ex = exercise("unique-paths");
    let coarse = "\nimport time\n\n_real = time.process_time\ntime.process_time = lambda: int(_real() * 1000) / 1000\n";
    let code = ex["solution"].as_str().unwrap().to_owned() + coarse;
    let (rows, decision) = scaled(&ex, &code);
    let seen = rows.iter().all(|row| row["ms"].as_f64().unwrap() > 0.0);
    assert!(seen, "{rows:?}");
    assert_eq!(decision["ok"], true, "{decision} {rows:?}");
}

#[test]
fn the_tree_search_reference_passes_and_a_full_walk_is_rejected() {
    let ex = exercise("lowest-common-ancestor-of-a-binary-search-tree");
    let language = practice().language().unwrap();
    let clean = runner::validate(&language, &ex).unwrap();
    assert_eq!(clean, Vec::<String>::new());
    // Correct answers, found by a walk of the whole tree.
    for memoize in ["False", "True"] {
        let walk = format!("\nmemoize = {memoize}\n\ndef walk(node):\n    if node:\n        walk(node.left)\n        walk(node.right)\n\nseen = set()\ndef lca_bst(root, p, q):\n    if not memoize or root.left not in seen:\n        walk(root)\n        if memoize:\n            seen.add(root.left)\n    return reference(root, p, q)\n");
        let mut slow = ex.clone();
        slow["solution"] = wrapped(&ex, "lca_bst", "reference", &walk).into();
        let problems = runner::validate(&language, &slow).unwrap();
        assert_eq!(problems.len(), 1, "{memoize}: {problems:?}");
        let missed = problems[0].contains("misses its own complexity");
        assert!(missed, "{problems:?}");
    }
}

// Intentional difference from the old grader: no tie across the top-five cutoff.
#[test]
fn complete_frequency_buckets_reach_exactly_k() {
    let ex = exercise("top-k-frequent-elements");
    let code = r#"
from collections import Counter

def top_k_frequent(nums, k):
    buckets = [[] for _ in range(len(nums) + 1)]
    for value, count in Counter(nums).items():
        buckets[count].append(value)
    out = []
    while len(out) != k:
        out.extend(buckets.pop())
    return out
"#;
    assert_linear_solution(&ex, code);
}

fn assert_linear_solution(ex: &Value, code: &str) {
    let out = practice().run(ex, code).unwrap();
    let results = out["results"].as_array().unwrap();
    assert_eq!(results.len(), 5);
    assert!(results.iter().all(|row| row["ok"] == true), "{out}");
    let rows = out["scale"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "{out}");
    let decision = decide::complexity(ex.get("scale"), rows).unwrap();
    assert_eq!(decision["ok"], true, "{decision} {out}");
}

// Intentional difference: generator definitions cannot replace learner helpers.
#[test]
fn learner_helpers_keep_their_names_during_scaling() {
    let mut ex = exercise("contains-duplicate");
    assert_linear_solution(
        &ex,
        "def make(xs): return set(xs)\ndef contains_duplicate(nums): return len(make(nums)) != len(nums)",
    );

    ex["scale"]["generator"] =
        json!("def build(n): return list(range(n))\ndef make(n): return [build(n)]");
    assert_linear_solution(
        &ex,
        "def build(xs): return set(xs)\ndef contains_duplicate(nums): return len(build(nums)) != len(nums)",
    );
}
