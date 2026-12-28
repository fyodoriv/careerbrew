//! rust-22 slice: the native reference solutions pass the real exercise
//! content check with no Python.
//!
//! Each ported exercise is read from `knowledge/exercises/`, and the
//! runner core validates it with `exercise-reference-runner` as its
//! language: every YAML test, the comparison mode and the scaling decision
//! at the YAML sizes. The planted wrong-class control must be rejected.

mod common;

use careerbrew_exercises::catalog;
use careerbrew_exercises::{decide, reference, runner};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn language() -> runner::Language {
    runner::Language {
        program: PathBuf::from(env!("CARGO_BIN_EXE_exercise-reference-runner")),
        args: Vec::new(),
    }
}

/// The classic curriculum: the AI engineering track has Python references only.
fn catalog() -> Vec<Value> {
    catalog::load(&root().join("knowledge/exercises"))
        .unwrap()
        .into_iter()
        .filter(|row| {
            !row["pattern"]
                .as_str()
                .is_some_and(|p| decide::AI_PATTERNS.contains(&p))
        })
        .collect()
}

#[test]
fn curriculum_and_fixture_have_native_witnesses() {
    let rows = catalog();
    let refs = reference::all();
    assert_eq!(rows.len(), 151);
    assert_eq!(refs.len(), rows.len());
    assert_eq!(
        refs.iter()
            .map(|r| r.function)
            .collect::<BTreeSet<_>>()
            .len(),
        rows.len()
    );
    assert_eq!(
        rows.iter()
            .map(|r| r["tests"].as_array().unwrap().len())
            .sum::<usize>(),
        867
    );
    let mut fixture =
        catalog::read(&root().join("tests/fixtures/exercises/001-contains-duplicate.yaml"))
            .unwrap();
    fixture["solution"] = reference::REFERENCE_CODE.into();
    assert_answers(
        &fixture,
        &runner::run(&language(), &fixture, reference::REFERENCE_CODE, false).unwrap(),
    );
}

#[test]
fn rejects_duplicates_and_unregistered_functions() {
    let mut ex = exercise("contains-duplicate");
    ex["function"] = "two_sum".into();
    let problems = catalog::check_all(&[ex.clone(), ex], &language()).unwrap();
    for message in [
        "duplicate id",
        "duplicate order 1",
        "no native reference for function",
    ] {
        assert!(problems.contains(&format!("contains-duplicate: {message}")));
    }
}

fn exercise(id: &str) -> Value {
    catalog()
        .into_iter()
        .find(|ex| ex["id"] == id)
        .unwrap_or_else(|| panic!("no exercise {id}"))
}

#[test]
fn every_reference_names_a_catalog_exercise_and_its_function() {
    let catalog = catalog();
    for reference in reference::all() {
        let ex = catalog
            .iter()
            .find(|ex| ex["id"] == reference.id)
            .unwrap_or_else(|| panic!("no exercise {}", reference.id));
        assert_eq!(ex["function"], reference.function, "{}", reference.id);
        assert_eq!(
            ex.get("scale").is_some(),
            reference.time.is_some(),
            "{}: a scaling check needs a native generator, and only then",
            reference.id
        );
    }
}

#[test]
fn slice_one_covers_every_arrays_and_hashing_exercise() {
    let wanted: BTreeSet<String> = catalog()
        .iter()
        .filter(|ex| ex["pattern"] == "arrays and hashing")
        .map(|ex| ex["id"].as_str().unwrap().to_owned())
        .collect();
    let ported: BTreeSet<String> = reference::all().iter().map(|r| r.id.to_owned()).collect();
    assert_eq!(wanted.len(), 9);
    assert!(
        wanted.is_subset(&ported),
        "missing {:?}",
        wanted.difference(&ported)
    );
}

#[test]
fn coverage_includes_the_first_four_patterns_and_every_design_test() {
    let catalog = catalog();
    let wanted: BTreeSet<_> = catalog
        .iter()
        .filter(|ex| {
            matches!(
                ex["pattern"].as_str(),
                Some("arrays and hashing" | "two pointers" | "sliding window" | "stack")
            ) || ex["tests"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t.get("ops").is_some())
        })
        .map(|ex| ex["id"].as_str().unwrap())
        .collect();
    let ported: BTreeSet<_> = reference::all().iter().map(|r| r.id).collect();
    assert_eq!(ported.len(), reference::all().len());
    assert_eq!(wanted.len(), 35);
    assert!(
        wanted.is_subset(&ported),
        "missing {:?}",
        wanted.difference(&ported)
    );
    let count: usize = catalog
        .iter()
        .filter(|ex| wanted.contains(ex["id"].as_str().unwrap()))
        .map(|ex| ex["tests"].as_array().unwrap().len())
        .sum();
    assert_eq!(count, 199);
}

#[test]
fn longest_consecutive_tolerates_one_slow_endpoint_but_rejects_quadratic_growth() {
    let ex = exercise("longest-consecutive-sequence");
    let sizes: Vec<i64> = serde_json::from_value(ex["scale"]["sizes"].clone()).unwrap();
    let sizes = decide::scale_sizes(&sizes);
    let largest = *sizes.last().unwrap();
    let accepts = |cost: fn(f64, bool) -> f64| {
        let rows: Vec<_> = sizes
            .iter()
            .map(|&n| serde_json::json!({"n": n, "ms": cost(n as f64, n == largest)}))
            .collect();
        decide::complexity(ex.get("scale"), &rows).unwrap()["ok"] == true
    };
    // A 5.5x slowdown at the largest size gives the original fit a slope of 1.74.
    assert!(accepts(|n, last| n / 1000.0 * if last { 5.5 } else { 1.0 }));
    assert!(!accepts(|n, _| (n / 1000.0).powi(2)));
}

#[test]
fn last_stone_weight_tolerates_one_slow_endpoint_but_rejects_quadratic_growth() {
    let ex = exercise("last-stone-weight");
    let sizes: Vec<i64> = serde_json::from_value(ex["scale"]["sizes"].clone()).unwrap();
    let sizes = decide::scale_sizes(&sizes);
    let largest = *sizes.last().unwrap();
    let accepts = |cost: &dyn Fn(f64, bool) -> f64| {
        let rows: Vec<_> = sizes
            .iter()
            .map(|&n| serde_json::json!({"n": n, "ms": cost(n as f64, n == largest)}))
            .collect();
        decide::complexity(ex.get("scale"), &rows).unwrap()["ok"] == true
    };
    assert!(accepts(&|n, last| n
        * n.ln()
        * if last { 3.9 } else { 1.0 }
        / 10000.0));
    assert!(!accepts(&|n, _| (n / 1000.0).powi(2)));
}

#[test]
fn stairs_growth_is_independent_of_a_slow_endpoint() {
    let ex = exercise("climbing-stairs");
    let out = runner::run(&language(), &ex, reference::REFERENCE_CODE, true).unwrap();
    assert_answers(&ex, &out);
    let mut rows = out["scale"].as_array().unwrap().clone();
    assert_eq!(rows.len(), 3);
    // Reproduce the reported 1.93 timing slope and increase the load.
    for load in 1..=20 {
        for row in &mut rows {
            let n = row["n"].as_u64().unwrap();
            let slowdown = if n == 20_000 { load as f64 } else { 1.0 };
            row["ms"] = ((n as f64 / 2000.0).powf(1.93) * slowdown).into();
        }
        let cx = decide::complexity(ex.get("scale"), &rows).unwrap();
        assert_eq!(cx["ok"], true, "{cx}");
        assert_eq!(cx["slope"], 1.0);
        for row in &rows {
            assert_eq!(row["steps"], row["n"].as_u64().unwrap() - 1);
        }
    }
    // The same slow timings must still fail for uninstrumented solutions.
    for row in &mut rows {
        row.as_object_mut().unwrap().remove("steps");
    }
    assert_eq!(
        decide::complexity(ex.get("scale"), &rows).unwrap()["ok"],
        false
    );
}

#[test]
fn every_native_reference_passes_its_exercise_content_check() {
    let catalog = catalog();
    let exercises: Vec<_> = reference::all()
        .iter()
        .map(|reference| {
            let mut ex = catalog
                .iter()
                .find(|ex| ex["id"] == reference.id)
                .unwrap()
                .clone();
            ex["solution"] = Value::String(reference::REFERENCE_CODE.into());
            ex
        })
        .collect();

    // One at a time: the check times each reference, and children that run
    // side by side share the runner's caches and change the growth it sees.
    for ex in &exercises {
        let problems = runner::validate(&language(), ex).unwrap();
        assert!(problems.is_empty(), "{}: {problems:?}", ex["id"]);
        let out = runner::run(&language(), ex, reference::REFERENCE_CODE, false).unwrap();
        assert_answers(ex, &out);
    }
}

fn assert_answers(ex: &Value, out: &Value) {
    let rows = out["results"].as_array().unwrap();
    assert_eq!(rows.len(), ex["tests"].as_array().unwrap().len());
    for (i, row) in rows.iter().enumerate() {
        assert_eq!(row["i"], i);
        assert_eq!(row["ok"], true, "{}: {row}", ex["id"]);
    }
}

#[test]
fn wrong_classes_pass_every_test_and_fail_only_on_measured_growth() {
    // Keep debug builds within the CPU budget. Require enough work to clear
    // the exercise floor in release builds too.
    for (id, sizes) in [
        ("contains-duplicate", [3000, 30000]),
        ("3sum", [120, 1100]),
        (
            "lowest-common-ancestor-of-a-binary-search-tree",
            [30000, 500000],
        ),
    ] {
        let mut ex = exercise(id);
        ex["scale"]["sizes"] = serde_json::json!(sizes);
        let out = runner::run(&language(), &ex, reference::WRONG_CLASS_CODE, true).unwrap();
        assert_answers(&ex, &out);
        let scale = out["scale"].as_array().unwrap();
        assert_eq!(scale.len(), 3, "{id}: {scale:?}");
        for row in scale {
            let runs = row["runs"].as_array().unwrap();
            assert_eq!(runs.len(), decide::SCALE_REPEATS as usize);
            let mut ordered: Vec<_> = runs.iter().map(|v| v.as_f64().unwrap()).collect();
            ordered.sort_by(f64::total_cmp);
            assert_eq!(row["ms"].as_f64(), Some(ordered[ordered.len() / 2]));
        }
        let floor = ex["scale"]["floor_ms"].as_f64().unwrap_or(decide::SMALL_MS);
        assert!(scale[2]["ms"].as_f64().unwrap() >= floor, "{id}: {scale:?}");
        let cx = decide::complexity(ex.get("scale"), scale).unwrap();
        assert_eq!(cx["ok"], false, "{id}: {cx} {scale:?}");
        assert!(
            cx["slope"].as_f64().unwrap() > decide::slope_limit(cx["expected"].as_str().unwrap())
        );
        ex["solution"] = Value::String(reference::REFERENCE_CODE.into());
        assert_eq!(
            runner::validate(&language(), &ex).unwrap(),
            Vec::<String>::new()
        );
    }
}

#[test]
fn design_operations_are_ordered_and_bad_calls_do_not_poison_the_next_row() {
    let mut ex = exercise("min-stack");
    ex["compare"] = serde_json::json!("sorted");
    ex["tests"] = serde_json::json!([
        {"ops":["MinStack","push","top"],"args":[[],[5],[]],"expected":[5,null,null]},
        {"ops":["MinStack","top"],"args":[[],[]],"expected":[null,5]},
        {"ops":["MinStack","unknown"],"args":[[],[]],"expected":[null,null]},
        {"ops":["MinStack","push"],"args":[[]],"expected":[null]},
        {"ops":["MinStack","push","top"],"args":[[],[7],[]],"expected":[null,null,7]}
    ]);
    let out = runner::run(&language(), &ex, reference::REFERENCE_CODE, false).unwrap();
    let rows = out["results"].as_array().unwrap();
    assert_eq!(rows.len(), 5);
    assert!(rows[..4].iter().all(|r| r["ok"] == false));
    assert_eq!(rows[1]["error"], "empty stack");
    assert_eq!(rows[4]["ok"], true);
}

#[test]
fn learner_code_and_unknown_functions_are_refused() {
    let language = language();
    let ex = exercise("contains-duplicate");
    let out = runner::run(
        &language,
        &ex,
        "def contains_duplicate(nums):\n    return False\n",
        false,
    )
    .unwrap();
    assert!(out["error"]
        .as_str()
        .unwrap()
        .contains("runs only its own references"));
    let mut other = ex.clone();
    other["function"] = Value::String("not_ported".into());
    let out = runner::run(&language, &other, reference::REFERENCE_CODE, false).unwrap();
    assert_eq!(out["error"], "define not_ported (see the signature)");
    let out = runner::run(
        &language,
        &exercise("two-sum"),
        reference::WRONG_CLASS_CODE,
        false,
    )
    .unwrap();
    assert_eq!(out["error"], "two_sum has no wrong-class control");
}

#[test]
fn the_reference_runner_starts_no_other_program() {
    for file in [
        "src/reference.rs",
        "src/reference/structures.rs",
        "src/reference/trees.rs",
        "src/reference/search.rs",
        "src/reference/graphs.rs",
        "src/reference/greedy.rs",
        "src/reference/dynamic.rs",
        "src/reference/design.rs",
        "src/reference/sequences.rs",
        "src/bin/exercise-reference-runner.rs",
    ] {
        let source =
            std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
        for banned in ["Command", "process::", "exec"] {
            assert!(!source.contains(banned), "{file} names {banned}");
        }
    }
}

#[test]
fn repr_matches_python_for_the_got_field() {
    let value = serde_json::json!([true, null, 1, 2.5, "it's", {"a": [1]}]);
    assert_eq!(
        reference::repr(&value),
        "[True, None, 1, 2.5, \"it's\", {'a': [1]}]"
    );
}

#[test]
fn explicit_python_practice_reports_answers_and_errors() {
    let practice = runner::PythonPractice {
        interpreter: common::interpreter(),
    };
    let ex = exercise("binary-search");
    let code="def search(nums, target):\n    import sys\n    return nums.index(target) if target in nums else -1\n";
    let result = practice.run(&ex, code).unwrap();
    assert_answers(&ex, &result);
    let grade = practice.grade(&ex, code, &result);
    assert_eq!(grade["correct"], true);
    let invalid = practice.run(&ex, "def search(:").unwrap();
    assert_eq!(invalid["line"], 1);
    assert_eq!(
        practice.grade(&ex, "def search(:", &invalid)["correct"],
        false
    );
    let thrown = practice
        .run(&ex, "def search(*args):\n    raise ValueError('example')")
        .unwrap();
    assert_eq!(thrown["results"][0]["line"], 2);
    assert_eq!(thrown["results"][0]["error"], "ValueError: example");
}

#[test]
fn a_full_tree_walk_exceeds_the_lookup_budget_only_with_the_bst_floor() {
    let ex = exercise("lowest-common-ancestor-of-a-binary-search-tree");
    let walk =
        serde_json::json!([{"n":10000,"ms":1.09},{"n":31623,"ms":3.46},{"n":100000,"ms":11.08}]);
    let rows = walk.as_array().unwrap();
    assert_eq!(
        decide::complexity(ex.get("scale"), rows).unwrap()["ok"],
        false
    );
    assert_eq!(
        decide::complexity(Some(&serde_json::json!({"expected":"O(log n)"})), rows).unwrap()["ok"],
        true
    );
}

// Run the validator in a temporary checkout so even the old cache path is synthetic.
#[test]
fn changing_a_runner_input_revalidates_the_same_exercise() {
    const NAME: &str = "changing_a_runner_input_revalidates_the_same_exercise";
    if let Ok(mode) = std::env::var("CB_CHECK_EXERCISE_INPUT") {
        probe_validation(mode == "bypass");
        return;
    }
    for bypass in [false, true] {
        let checkout = tempfile::tempdir().unwrap();
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .current_dir(checkout.path())
            .env_remove("NO_CACHE")
            .env(
                "CB_CHECK_EXERCISE_INPUT",
                if bypass { "bypass" } else { "default" },
            )
            .args(["--exact", NAME]);
        let out = command.output().unwrap();
        assert!(
            out.status.success() && String::from_utf8_lossy(&out.stdout).contains("1 passed"),
            "{out:?}"
        );
    }
}

fn probe_validation(bypass: bool) {
    use std::fs;
    let dir = std::env::current_dir().unwrap();
    let cache = dir.join(".metrics/exercise-check.json");
    fs::create_dir(dir.join(".metrics")).unwrap();
    let original = br#"{"synthetic-old-key": []}"#;
    fs::write(&cache, original).unwrap();

    // This exercise has no scale pass. Each validation must start exactly
    // one child. A marker outside the checkout changes the runner result.
    let external = tempfile::tempdir().unwrap();
    let calls = external.path().join("calls");
    let broken = external.path().join("broken");
    let shim = r#"set -eu
echo valid-sudoku >> "$1/calls"
if [ -e "$1/broken" ]; then
    cat >/dev/null
    echo '{"results":[{"i":0,"ok":false}]}'
else
    exec "$2"
fi"#;
    let lang = runner::Language {
        program: "/bin/sh".into(),
        args: vec![
            "-c".into(),
            shim.into(),
            "runner".into(),
            external.path().to_str().unwrap().into(),
            env!("CARGO_BIN_EXE_exercise-reference-runner").into(),
        ],
    };
    let row = exercise("valid-sudoku");
    let check = |rows: &[Value]| {
        let mut errors = catalog::check_all(rows, &lang).unwrap();
        // This one-row catalog omits the other registered exercises.
        errors.retain(|e| !e.ends_with(": missing exercise"));
        errors
    };
    assert!(check(std::slice::from_ref(&row)).is_empty());
    assert_eq!(fs::read_to_string(&calls).unwrap(), "valid-sudoku\n");
    fs::write(broken, "").unwrap();
    // Only this case runs in the child. Start both modes with the cache enabled.
    if bypass {
        std::env::set_var("NO_CACHE", "1");
    }
    let failure = "valid-sudoku: reference solution fails tests [0]";
    assert_eq!(check(std::slice::from_ref(&row)), [failure]);
    assert_eq!(
        fs::read_to_string(&calls).unwrap(),
        "valid-sudoku\nvalid-sudoku\n"
    );
    assert_eq!(fs::read(&cache).unwrap().as_slice(), original);
    assert_eq!(
        check(&[row.clone(), row]),
        [
            failure,
            "valid-sudoku: duplicate id",
            "valid-sudoku: duplicate order 8",
            failure
        ]
    );
}

#[test]
fn growth_is_fitted_from_three_sizes_and_noise_stays_in_its_class() {
    let slope = |ms: [f64; 3]| decide::growth_slope(&[(1e3, ms[0]), (1e4, ms[1]), (1e5, ms[2])]);
    assert!((slope([1.0, 10.0, 100.0]) - 1.0).abs() < 1e-9);
    assert!((slope([1.0, 100.0, 10000.0]) - 2.0).abs() < 1e-9);
    assert_eq!(
        decide::scale_sizes(&[20000, 200000]),
        [20000, 63246, 200000]
    );
    assert_eq!(decide::scale_sizes(&[2, 3, 4]), [2, 3, 4]);
    let accepts = |expected: &str, rows: [(i64, f64); 3]| {
        let rows = rows.map(|(n, ms)| serde_json::json!({"n": n, "ms": ms}));
        let spec = serde_json::json!({"expected": expected});
        decide::complexity(Some(&spec), &rows).unwrap()["ok"] == true
    };
    // The big run is 26 times the small one: allocation cost, still linear.
    let linear = [(20000, 14.6), (63246, 60.0), (200000, 380.0)];
    assert!(accepts("O(n)", linear));
    let quadratic = [(2000, 10.0), (6325, 100.0), (20000, 1000.0)];
    assert!(!accepts("O(n)", quadratic));
}

/// One exercise's decision on fixed timings: per size, the median and the lowest run.
/// The lowest run is the one at place `at` of five.
fn accepts(id: &str, at: usize, sizes: Value, rows: [(f64, f64); 3]) -> bool {
    let mut ex = exercise(id);
    ex["scale"]["sizes"] = sizes;
    let sizes = decide::scale_sizes(&[
        ex["scale"]["sizes"][0].as_i64().unwrap(),
        ex["scale"]["sizes"][1].as_i64().unwrap(),
    ]);
    let rows: Vec<_> = sizes
        .iter()
        .zip(rows)
        .map(|(n, (median, lowest))| {
            let mut runs = [median; 5];
            runs[at] = lowest;
            serde_json::json!({"n": n, "ms": median, "runs": runs})
        })
        .collect();
    decide::complexity(ex.get("scale"), &rows).unwrap()["ok"] == true
}

/// #3026: a busy runner slowed most runs of the smallest size of a quadratic
/// solution, and the medians gave slope 1.56 under the limit of 1.6.
#[test]
fn a_slow_small_size_does_not_hide_quadratic_growth() {
    assert!(!accepts(
        "last-stone-weight",
        2,
        serde_json::json!([1000, 10000]),
        [(13.8, 5.0), (50.0, 50.0), (500.0, 500.0)],
    ));
}

/// #431: the same noise on the largest size rejected an O(n) solution, with
/// slope 1.74 from the medians.
#[test]
fn a_slow_large_size_does_not_reject_linear_growth() {
    assert!(accepts(
        "longest-consecutive-sequence",
        4,
        serde_json::json!([2000, 200000]),
        [(1.0, 1.0), (10.0, 10.0), (3020.0, 100.0)],
    ));
}

/// A slow spell covers some seconds. Each size is timed once per round, so
/// one spell cannot cover all runs of one size only (#431, #3026).
#[test]
fn the_practice_runner_times_the_sizes_in_turns() {
    let practice = runner::PythonPractice {
        interpreter: common::interpreter(),
    };
    let folder = tempfile::tempdir().unwrap();
    let log = folder.path().join("calls");
    let mut ex = exercise("contains-duplicate");
    ex["scale"] = serde_json::json!({
        "expected": "O(n)",
        "sizes": [10, 1000],
        "max_batch": 1,
        "generator": format!(
            "def make(n):\n    with open({:?}, 'a') as log:\n        log.write(f'{{n}} ')\n    return [list(range(n))]\n",
            log.to_str().unwrap()
        ),
    });
    let code = ex["solution"].as_str().unwrap().to_owned();
    let out = practice.run(&ex, &code).unwrap();
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "10 100 1000 ".repeat(5)
    );
    let rows = out["scale"].as_array().unwrap();
    assert_eq!(
        rows.iter()
            .map(|row| row["n"].as_u64().unwrap())
            .collect::<Vec<_>>(),
        [10, 100, 1000]
    );
    assert!(rows
        .iter()
        .all(|row| row["runs"].as_array().unwrap().len() == 5));
}

/// The first run of a size is dropped when the batch grows. A later size that
/// raises in the first round must not take the rows of the earlier sizes.
#[test]
fn a_raising_third_size_keeps_the_rows_of_the_earlier_sizes() {
    let practice = runner::PythonPractice {
        interpreter: common::interpreter(),
    };
    let mut ex = exercise("contains-duplicate");
    ex["scale"] = serde_json::json!({
        "expected": "O(n)",
        "sizes": [10, 1000],
        "generator": "def make(n):\n    if n == 1000:\n        raise ValueError\n    return [list(range(n))]\n",
    });
    let code = ex["solution"].as_str().unwrap().to_owned();
    let out = practice.run(&ex, &code).unwrap();
    let rows = out["scale"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert!(rows[..2]
        .iter()
        .all(|row| row["runs"].as_array().unwrap().len() == 1));
    assert_eq!(rows[0]["n"], 10);
    assert_eq!(rows[1]["n"], 100);
    assert_eq!(
        rows[2],
        serde_json::json!({"n": 1000, "error": "ValueError"})
    );
}

/// The naive answer scans the whole list for the two heaviest stones in every
/// round. Small sizes keep the real run short; the slope is still near 2.
#[test]
fn a_quadratic_last_stone_weight_passes_its_tests_and_fails_scaling() {
    let practice = runner::PythonPractice {
        interpreter: common::interpreter(),
    };
    let mut ex = exercise("last-stone-weight");
    ex["scale"]["sizes"] = serde_json::json!([1000, 10000]);
    let code = "def last_stone_weight(stones):
    stones = list(stones)
    while len(stones) > 1:
        x = max(stones)
        stones.remove(x)
        y = max(stones)
        stones.remove(y)
        if x != y:
            stones.append(x - y)
    return stones[0] if stones else 0
";
    let out = practice.run(&ex, code).unwrap();
    assert!(out["results"]
        .as_array()
        .unwrap()
        .iter()
        .all(|case| case["ok"] == true));
    let scale = out["scale"].as_array().unwrap();
    let cx = decide::complexity(ex.get("scale"), scale).unwrap();
    assert_eq!(cx["ok"], false, "{cx} {scale:?}");
    if cx["slope"].is_null() {
        // Without a slope, only a run that a limit stopped is a rejection.
        let limited =
            |row: &serde_json::Value| row["reason"].as_str().is_some_and(|r| r.contains("limit"));
        assert!(scale.iter().any(limited), "{scale:?}");
    }
}
