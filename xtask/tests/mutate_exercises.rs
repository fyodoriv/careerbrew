//! `cargo xtask mutate-exercises`: the output of the retired
//! `scripts/mutate-exercises.py` on made-up exercises, and the AI exercise
//! tests that refuse every nearly right answer.
//!
//! Recording: without `fixtures/oracle/mutate_exercises.json`, the test runs
//! the retired script from git history and compares it with the Rust command,
//! on the made-up and the committed exercises. It then fails and prints the
//! script's answers, to be saved as that file.

use careerbrew_vault::canon::Canon;
use careerbrew_xtask::mutate_exercises::{chosen, exercises, measure, mutants, Limits};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// The last commit that holds the script.
const OLD: &str = "efed3fa9d59a399f5b19879e474351e0ba3ff787:scripts/mutate-exercises.py";

fn checkout() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn write(root: &Path, path: &str, body: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, body).unwrap();
}

fn exercise(root: &Path, id: &str, order: i64, function: &str, tests: &str, solution: &str) {
    let solution = solution
        .lines()
        .map(|line| format!("  {line}\n"))
        .collect::<String>();
    write(
        root,
        &format!("knowledge/exercises/{order}-{id}.yaml"),
        &format!(
            "id: {id}\norder: {order}\nfunction: {function}\ntests: {tests}\nsolution: |\n{solution}"
        ),
    );
}

const WEAK: &str = r#"LIMITS = {2: 3, 4: 5}

def tag(n):
    return lambda f: f

@tag(8)
def clamp(x, low=0, *, high=10):
    one = 1 + 1
    if not x == 7 and x > -1 or x is None:
        return max(low, min(x, high))
    return 1 if x < 2 < 3 else 0"#;

/// Survivors, a listed equivalent, a stale entry, a hanging mutant and a
/// reference solution that fails.
fn made_up(root: &Path) {
    exercise(
        root,
        "weak",
        201,
        "clamp",
        "[{args: [3], expected: 3}]",
        WEAK,
    );
    exercise(
        root,
        "strong",
        202,
        "count",
        "[{args: [3], expected: 3}, {args: [0], expected: 0}]",
        "def count(n):\n    i = 0\n    while i < n:\n        i += 1\n    return i",
    );
    exercise(
        root,
        "broken",
        300,
        "one",
        "[{args: [], expected: 2}]",
        "def one():\n    return 1",
    );
    write(
        root,
        "scripts/mutate-exercises-equivalent.yaml",
        "weak:\n- {line: \"one = 1 + 1\", change: \"1 -> 2\", why: unused}\n\
         strong:\n- {line: \"gone\", change: \"1 -> 2\", why: stale}\n",
    );
}

const RUNS: &[&[&str]] = &[&[], &["strong"], &["weak"], &["unknown-id"], &["broken"]];

fn answer(args: &[&str], output: &std::process::Output) -> Value {
    json!({
        "args": args,
        "code": output.status.code(),
        "stdout": String::from_utf8_lossy(&output.stdout),
        "stderr": String::from_utf8_lossy(&output.stderr),
    })
}

fn native(root: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
        .args(["mutate-exercises", "--root"])
        .arg(root)
        .args(args)
        .env_remove("CAREERBREW_EXERCISES")
        .output()
        .unwrap();
    answer(args, &output)
}

fn uv_python() -> Command {
    let mut command = Command::new("uv");
    command
        .args(["run", "--quiet", "--locked", "python"])
        .current_dir(checkout());
    command
}

/// Run the retired script, copied to `root`, on the exercises in `dir`.
fn retired(root: &Path, dir: &Path, args: &[&str]) -> Value {
    let output = uv_python()
        .arg(root.join("scripts/mutate-exercises.py"))
        .args(args)
        .env("CAREERBREW_EXERCISES", dir)
        .output()
        .unwrap();
    answer(args, &output)
}

fn restore_script(root: &Path) {
    let output = Command::new("git")
        .args(["show", OLD])
        .current_dir(checkout())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "the recording needs the git history that holds {OLD}"
    );
    write(
        root,
        "scripts/mutate-exercises.py",
        &String::from_utf8(output.stdout).unwrap(),
    );
}

/// Python compares the syntax tree of every Rust mutant of every committed
/// exercise with the tree of the script's mutant at the same place.
fn same_trees_as_the_script(script: &Path) {
    let root = checkout();
    let all = exercises(&root).unwrap();
    let mut rust = serde_json::Map::new();
    for (_, exercise) in &all {
        let Canon::Map(pairs) = exercise else {
            panic!("an exercise is not a mapping")
        };
        let text = |key: &str| {
            pairs
                .iter()
                .find_map(|(k, v)| match (k, v) {
                    (Canon::Str(k), Canon::Str(v)) if k == key => Some(v.clone()),
                    _ => None,
                })
                .unwrap()
        };
        let rows = mutants(&text("solution"))
            .unwrap()
            .into_iter()
            .map(|m| json!([m.line, m.change, m.code]))
            .collect::<Vec<_>>();
        rust.insert(text("id"), Value::Array(rows));
    }
    let program = r#"
import ast, importlib.util, json, sys
from careerbrew.tutor import exercises
spec = importlib.util.spec_from_file_location("m", sys.argv[1])
m = importlib.util.module_from_spec(spec)
spec.loader.exec_module(m)
rust = json.load(sys.stdin)
dump = lambda code: ast.dump(ast.parse(code))
rows = exercises.load()
assert len(rows) == len(rust), (len(rows), len(rust))
for e in rows:
    want = list(m.mutants(e["solution"]))
    got = rust[e["id"]]
    assert [[l, c] for l, c, _ in want] == [[l, c] for l, c, _ in got], (e["id"], [w[:2] for w in want], [g[:2] for g in got])
    for (line, change, code), (_, _, mine) in zip(want, got):
        assert dump(code) == dump(mine), (e["id"], line, change, code, mine)
"#;
    let mut child = uv_python()
        .args(["-c", program])
        .arg(script)
        .env_remove("CAREERBREW_EXERCISES")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(Value::Object(rust).to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn prints_what_the_retired_script_printed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    made_up(root);
    let fixture = checkout().join("xtask/tests/fixtures/oracle/mutate_exercises.json");
    if let Ok(saved) = fs::read_to_string(&fixture) {
        let saved: Vec<Value> = serde_json::from_str(&saved).unwrap();
        assert_eq!(saved.len(), RUNS.len());
        for (args, want) in RUNS.iter().zip(saved) {
            assert_eq!(native(root, args), want, "{args:?}");
        }
        return;
    }
    restore_script(root);
    let exercises_dir = root.join("knowledge/exercises");
    let recorded = RUNS
        .iter()
        .map(|args| {
            let want = retired(root, &exercises_dir, args);
            assert_eq!(native(root, args), want, "{args:?}");
            want
        })
        .collect::<Vec<_>>();
    same_trees_as_the_script(&root.join("scripts/mutate-exercises.py"));
    let answers = serde_json::to_string_pretty(&recorded).unwrap();
    // Printed before the last comparison, so a difference there keeps them.
    eprintln!("The answers on the made-up exercises:\n{answers}");
    // The committed exercises, with the committed list of equivalents.
    write(
        root,
        "scripts/mutate-exercises-equivalent.yaml",
        &fs::read_to_string(checkout().join("scripts/mutate-exercises-equivalent.yaml")).unwrap(),
    );
    let committed = checkout().join("knowledge/exercises");
    assert_eq!(native(&checkout(), &[]), retired(root, &committed, &[]));
    panic!(
        "Rust and the retired script agree. Save this as {}:\n{answers}",
        fixture.display()
    );
}

/// A solution reads its input mapping in the order of the file.
#[test]
fn test_inputs_keep_the_key_order_of_the_file() {
    let dir = tempfile::tempdir().unwrap();
    exercise(
        dir.path(),
        "ordered",
        201,
        "names",
        "[{args: [{zeta: 1, alpha: 2}], expected: [zeta, alpha]}]",
        "def names(schema):\n    return list(schema)",
    );
    write(
        dir.path(),
        "scripts/mutate-exercises-equivalent.yaml",
        "{}\n",
    );
    let got = native(dir.path(), &["ordered"]);
    assert_eq!(got["stderr"], "");
    assert!(
        got["stdout"]
            .as_str()
            .unwrap()
            .starts_with("201-ordered: mutants 0, killed 0, survivors 0\n"),
        "{got}"
    );
}

/// A run that exits with success before it runs a test is not a pass.
#[test]
fn a_run_without_a_test_result_fails() {
    for (name, printed) in [("missing", "{}"), ("empty", r#"{"results": []}"#)] {
        let dir = tempfile::tempdir().unwrap();
        exercise(
            dir.path(),
            name,
            201,
            "leave",
            "[{args: [], expected: 1}]",
            &format!("print('{printed}', flush=True)\nraise SystemExit(0)"),
        );
        write(
            dir.path(),
            "scripts/mutate-exercises-equivalent.yaml",
            "{}\n",
        );
        let got = native(dir.path(), &[name]);
        assert_eq!(got["code"], 1, "{got}");
        assert_eq!(
            got["stderr"],
            format!("{name}: the reference solution fails its own tests\n")
        );
    }
}

/// One quarter of the AI exercises, so that the runner can run them side by side.
fn refuses(part: i64) {
    let root = checkout();
    let mut rows = chosen(&root, &[]).unwrap();
    assert_eq!(rows.len(), 51);
    rows.retain(|(order, _)| order % 4 == part);
    let mut failures = Vec::new();
    measure(&root, &rows, Limits { cpu: 2, wall: 15 }, |report| {
        // Add a test, or list the change in the file of equivalent mutants.
        for row in &report.survivors {
            failures.push(format!("{} survives: {row}", report.id));
        }
        for row in &report.stale {
            failures.push(format!("{} stale equivalent entry: {row}", report.id));
        }
    })
    .unwrap();
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn ai_exercise_tests_refuse_a_nearly_right_answer_part_0() {
    refuses(0);
}

#[test]
fn ai_exercise_tests_refuse_a_nearly_right_answer_part_1() {
    refuses(1);
}

#[test]
fn ai_exercise_tests_refuse_a_nearly_right_answer_part_2() {
    refuses(2);
}

#[test]
fn ai_exercise_tests_refuse_a_nearly_right_answer_part_3() {
    refuses(3);
}
