//! Grade a native reference result with and without a lint finding (#2463).

use careerbrew_exercises::{catalog, reference, runner};
use std::{fs, os::unix::fs::PermissionsExt, path::Path};

/// Accept only the lint command. A finding uses the linter's nonzero exit status.
const INTERPRETER: &str = r#"#!/bin/sh
case "$*" in
  "-I -m ruff check --no-cache --select E,F,B,SIM,C4 --ignore E501 --output-format json -")
    code=$(cat)
    case "$code" in
      *bad_json*) echo '[{' ; exit 1 ;;
      *missing_code*) echo '[{}]' ; exit 1 ;;
      *empty_code*) echo '[{"code":""}]' ; exit 1 ;;
      *wrong_success*) echo '[{"code":"F401"}]' ; exit 0 ;;
      *wrong_failure*) echo '[]' ; exit 1 ;;
    esac
    if echo "$code" | grep -q "import sys"; then
      echo '[{"code":"F401","message":"sys imported but unused"}]'
      exit 1
    fi
    echo '[]' ;;
  *) exit 91 ;;
esac
"#;

#[test]
fn a_correct_answer_with_an_unused_import_gets_a_style_note() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let folder = tempfile::tempdir().unwrap();
    let interpreter = folder.path().join("lint-only");
    fs::write(&interpreter, INTERPRETER).unwrap();
    fs::set_permissions(&interpreter, fs::Permissions::from_mode(0o755)).unwrap();
    let practice = runner::PythonPractice { interpreter };
    let exercises = catalog::load(&root.join("knowledge/exercises")).unwrap();
    let ex = exercises
        .iter()
        .find(|ex| ex["id"] == "binary-search")
        .unwrap();
    let code = "def search(nums, target):\n    import sys\n    return nums.index(target) if target in nums else -1\n";
    let language = runner::Language {
        program: env!("CARGO_BIN_EXE_exercise-reference-runner").into(),
        args: Vec::new(),
    };
    let result = runner::run(&language, ex, reference::REFERENCE_CODE, false).unwrap();
    let grade = practice.grade(ex, code, &result);
    assert_eq!(grade["correct"], true);
    assert_eq!(grade["style"], serde_json::json!(["F401"]));
    let clean = practice.grade(ex, &code.replace("    import sys\n", ""), &result);
    assert_eq!(clean["correct"], true);
    assert_eq!(clean["style"], serde_json::json!([]));
    for case in [
        "bad_json",
        "missing_code",
        "empty_code",
        "wrong_success",
        "wrong_failure",
    ] {
        let skipped = practice.grade(ex, &format!("# {case}\n{code}"), &result);
        assert_eq!(skipped["correct"], true, "{case}");
        assert_eq!(skipped["style_checked"], false, "{case}");
        assert_eq!(skipped["style"], serde_json::json!([]), "{case}");
        // 0.7 for correctness, 0.2 for complexity and exactly zero for style.
        assert_eq!(skipped["score"], serde_json::json!(0.9), "{case}");
    }
}
