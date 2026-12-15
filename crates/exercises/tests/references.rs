//! rust-22 slice: the native reference solutions pass the real exercise
//! content check with no Python.
//!
//! Each ported exercise is read from `knowledge/exercises/`, and the
//! runner core validates it with `exercise-reference-runner` as its
//! language: every YAML test, the comparison mode and the scaling decision
//! at the YAML sizes. The planted wrong-class control must be rejected.

use careerbrew_exercises::{reference, runner};
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use yaml_rust2::{Yaml, YamlLoader};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn language() -> runner::Language {
    runner::Language {
        program: PathBuf::from(env!("CARGO_BIN_EXE_exercise-reference-runner")),
        args: Vec::new(),
    }
}

/// `yaml.safe_load` for the plain YAML the exercise files hold.
fn json(yaml: &Yaml) -> Value {
    match yaml {
        Yaml::Null | Yaml::BadValue => Value::Null,
        Yaml::Boolean(v) => Value::Bool(*v),
        Yaml::Integer(v) => Value::from(*v),
        Yaml::Real(text) => serde_json::from_str(text).expect("a YAML float"),
        Yaml::String(text) => Value::String(text.clone()),
        Yaml::Array(items) => Value::Array(items.iter().map(json).collect()),
        Yaml::Hash(items) => {
            let mut out = Map::new();
            for (key, value) in items {
                let key = key.as_str().expect("a text key").to_owned();
                out.insert(key, json(value));
            }
            Value::Object(out)
        }
        other => panic!("unexpected YAML node {other:?}"),
    }
}

fn catalog() -> Vec<Value> {
    let dir = root().join("knowledge/exercises");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yaml"))
        .collect();
    files.sort();
    files
        .iter()
        .map(|path| {
            let text = std::fs::read_to_string(path).unwrap();
            json(&YamlLoader::load_from_str(&text).unwrap()[0])
        })
        .collect()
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
fn every_native_reference_passes_its_exercise_content_check() {
    let language = language();
    for reference in reference::all() {
        let mut ex = exercise(reference.id);
        ex["solution"] = Value::String(reference::REFERENCE_CODE.into());
        let problems = runner::validate(&language, &ex).unwrap();
        assert!(problems.is_empty(), "{}: {problems:?}", reference.id);
        let outcome = runner::run(&language, &ex, reference::REFERENCE_CODE, false).unwrap();
        let rows = outcome["results"].as_array().unwrap();
        assert_eq!(rows.len(), ex["tests"].as_array().unwrap().len());
        assert!(rows.iter().all(|row| row["ok"] == true), "{}", reference.id);
    }
}

#[test]
fn the_wrong_class_control_passes_its_tests_and_is_rejected_on_growth() {
    // Smaller sizes keep the O(n^2) control a few seconds long in a debug
    // build, and still past the 50 ms floor in a release build.
    let mut ex = exercise("contains-duplicate");
    ex["scale"]["sizes"] = serde_json::json!([3000, 30000]);
    ex["solution"] = Value::String(reference::WRONG_CLASS_CODE.into());
    let problems = runner::validate(&language(), &ex).unwrap();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].contains("misses its own complexity (O(n), growth n^")
            || problems[0].contains("scaling failed"),
        "{problems:?}"
    );
    // The same sizes accept the real reference, so growth alone decides.
    ex["solution"] = Value::String(reference::REFERENCE_CODE.into());
    assert_eq!(
        runner::validate(&language(), &ex).unwrap(),
        Vec::<String>::new()
    );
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
    for file in ["src/reference.rs", "src/bin/exercise-reference-runner.rs"] {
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
