//! The style notes on a correct answer: what `grade` asks `ruff` for, and what it
//! does with the reply. The learner's code runs in `python3`. A stand-in answers
//! for `ruff`, so the check needs no project environment (#2463).

use careerbrew_exercises::{catalog, runner};
use std::{fs, os::unix::fs::PermissionsExt, path::Path};

/// Passes each call to `python3`, except the calls that name `ruff`. It knows one:
/// that one must carry the learner's code on stdin, and reports one note in
/// `ruff`'s JSON shape with `ruff`'s exit status for findings. Any other fails.
const INTERPRETER: &str = r#"#!/bin/sh
case "$*" in
  "-I -m ruff check --no-cache --select E,F,B,SIM,C4 --ignore E501 --output-format json -")
    if grep -q "import sys"; then
      echo '[{"code":"F401","message":"sys imported but unused"}]'
      exit 1
    fi
    echo '[]' ;;
  *ruff*) exit 1 ;;
  *) exec python3 "$@" ;;
esac
"#;

#[test]
fn a_correct_answer_with_an_unused_import_gets_a_style_note() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let folder = tempfile::tempdir().unwrap();
    let interpreter = folder.path().join("python3-with-ruff");
    fs::write(&interpreter, INTERPRETER).unwrap();
    fs::set_permissions(&interpreter, fs::Permissions::from_mode(0o755)).unwrap();
    let practice = runner::PythonPractice { interpreter };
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
