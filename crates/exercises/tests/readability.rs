//! The style notes on a correct answer. They need `ruff`, which only the
//! project's environment holds, so this check is apart from the tests that
//! proofs name (#2037).

use careerbrew_exercises::{catalog, runner};
use std::path::Path;

#[test]
fn a_correct_answer_with_an_unused_import_gets_a_style_note() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let practice = runner::PythonPractice {
        interpreter: root.join(".venv/bin/python"),
    };
    let exercises = catalog::load(&root.join("knowledge/exercises")).unwrap();
    let ex = exercises
        .iter()
        .find(|ex| ex["id"] == "binary-search")
        .unwrap();
    let code = "def search(nums, target):\n    import sys\n    return nums.index(target) if target in nums else -1\n";
    let result = practice.run(ex, code).unwrap();
    let grade = practice.grade(ex, code, &result);
    assert_eq!(grade["correct"], true);
    assert!(grade["style"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c == "F401"));
}
