//! Pinned learner results for the AI exercise catalog.
mod common;
#[path = "common/oracle.rs"]
mod oracle;

use careerbrew_exercises::{catalog, decide, reference, runner};
use serde_json::{json, Value};

fn pinned_language() -> runner::Language {
    let root = common::repo();
    let source = std::fs::read_to_string(root.join("src/careerbrew/tutor/exercises.py")).unwrap();
    let harness = source
        .split_once("HARNESS = r\"\"\"")
        .unwrap()
        .1
        .split_once("\"\"\"")
        .unwrap()
        .0;
    runner::Language {
        program: root.join(".venv/bin/python"),
        args: vec![
            "-P".into(),
            "-s".into(),
            "-B".into(),
            "-c".into(),
            harness.into(),
        ],
    }
}

fn outcomes(language: &runner::Language, exercise: &Value, answers: &[String]) -> Value {
    Value::Array(
        answers
            .iter()
            .map(|code| {
                let outcome = runner::run(language, exercise, code, false).unwrap();
                let error = outcome["error"].as_str().is_some_and(|s| !s.is_empty());
                let cases: Vec<_> = outcome["results"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|row| row["ok"].as_bool().unwrap())
                    .collect();
                json!({"error": error, "cases": cases})
            })
            .collect(),
    )
}

#[test]
fn ai_exercises_accept_the_reference_and_reject_vacuous_answers() {
    // The pin supplies the interpreter and harness. Both runs grade this checkout's inputs.
    let catalog_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../knowledge/exercises")
        .canonicalize()
        .unwrap();
    if oracle::recording() {
        assert!(
            !catalog_dir.starts_with(common::repo()),
            "the recorder must read the edited exercise catalog"
        );
    }
    let exercises = catalog::load(&catalog_dir).unwrap();
    let mut orders = Vec::new();
    let mut functions = 0;
    for ex in exercises.into_iter().filter(|ex| {
        ex["pattern"]
            .as_str()
            .is_some_and(|pattern| decide::AI_PATTERNS.contains(&pattern))
    }) {
        orders.push(ex["order"].as_i64().unwrap());
        let id = ex["id"].as_str().unwrap();
        assert_eq!(decide::structure(&ex), Ok(vec![]), "{id}");
        assert!(ex.get("scale").is_none(), "{id}: add a scaling proof");
        let mut answers = vec![
            ex["solution"].as_str().unwrap().to_owned(),
            format!("{}\n    pass\n", ex["signature"].as_str().unwrap()),
        ];
        if ex["tests"][0].get("ops").is_none() {
            functions += 1;
            answers.push(format!(
                "def {}(*args, **kwargs):\n    return {}\n",
                ex["function"].as_str().unwrap(),
                reference::repr(&ex["tests"][0]["expected"]),
            ));
        }
        let grade = oracle::answer(id, json!([ex, answers]), || {
            outcomes(&pinned_language(), &ex, &answers)
        });
        let grades = grade.as_array().unwrap();
        assert_eq!(grades.len(), answers.len(), "{id}");
        let passes = |grade: &Value| {
            let cases = grade["cases"].as_array().unwrap();
            grade["error"] == false && !cases.is_empty() && cases.iter().all(|row| row == true)
        };
        assert_eq!(
            grades[0]["cases"].as_array().unwrap().len(),
            ex["tests"].as_array().unwrap().len(),
            "{id}"
        );
        assert!(passes(&grades[0]), "{id}: reference solution");
        assert!(grades[1..].iter().all(|grade| !passes(grade)), "{id}");
    }
    orders.sort_unstable();
    assert_eq!(orders, (201..=252).collect::<Vec<_>>());
    assert_eq!(functions, 49);
}
