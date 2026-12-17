use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
fn fixture() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    for dir in ["scripts", "docs/proof", ".metrics"] {
        fs::create_dir_all(tmp.path().join(dir)).unwrap();
    }
    for file in [
        "scripts/metrics.sh",
        "scripts/proof.py",
        "docs/proof/metrics.json",
    ] {
        fs::copy(Path::new(ROOT).join(file), tmp.path().join(file)).unwrap();
    }
    tmp
}
fn compare(path: &Path, args: &[&str], code: i32) {
    let mut old = if args[0] == "metrics" {
        let mut c = Command::new("bash");
        c.arg("scripts/metrics.sh");
        c
    } else {
        let mut c = Command::new("python3");
        c.arg("scripts/proof.py").args(&args[1..]);
        c
    };
    let expected = old.current_dir(path).env("LC_ALL", "C").output().unwrap();
    let actual = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
        .args(args)
        .current_dir(path)
        .output()
        .unwrap();
    assert_eq!(expected.status.code(), Some(code), "{expected:?}");
    assert_eq!(actual, expected);
}

#[test]
fn report_includes_cached_and_failed_runs() {
    let tmp = fixture();
    let root = tmp.path();
    compare(root, &["metrics"], 0);
    fs::write(
        root.join(".metrics/a.jsonl"),
        r#"{"name":"lint","seconds":97.0,"ok":true}
{"name":"lint","seconds":151.9,"ok":false}
{"name":"zz","seconds":1,"ok":true}
{"event":"other"}
"#,
    )
    .unwrap();
    fs::write(
        root.join(".metrics/b.jsonl"),
        r#"{"name":"lint","seconds":0,"ok":true,"cached":true}
{"name":"aa","seconds":1,"ok":false}
"#,
    )
    .unwrap();
    compare(root, &["metrics"], 0);
}

#[test]
fn public_and_local_proof_preserve_the_surrounding_document() {
    let dir = fixture();
    let root = dir.path();
    let readme = root.join("README.md");
    let metrics = root.join("docs/proof/metrics.json");
    let mut data: Value = serde_json::from_slice(&fs::read(&metrics).unwrap()).unwrap();
    fs::write(&readme, "No markers\n").unwrap();
    compare(root, &["proof", "check"], 1);
    for mode in ["public", "since", "weekly", "missing"] {
        let m = &mut data["metrics"];
        match mode {
            "since" => {
                m["field_recording_since"] = json!({"value":"2026-01-01","kind":"synthetic","unit":"day","date":"2026-01-01","command":"fixture"})
            }
            "weekly" => {
                m["field_time_saved"] = json!({"value":7,"kind":"synthetic","unit":"minutes","date":"2026-01-01","command":"fixture","by_week":{"2026-01":1,"2026-02":6}})
            }
            "missing" => m["unit_tests"]["command"] = Value::Null,
            _ => {}
        }
        fs::write(&metrics, data.to_string()).unwrap();
        let before = "above\n<!-- proof:start -->old<!-- proof:end -->\nbelow\n";
        fs::write(&readme, before).unwrap();
        compare(root, &["proof", "check"], 1);
        let oracle = Command::new("python3")
            .args(["scripts/proof.py", "render"])
            .current_dir(root)
            .output()
            .unwrap();
        let expected = fs::read(&readme).unwrap();
        assert!(oracle.status.success());
        fs::write(&readme, before).unwrap();
        let actual = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
            .args(["proof", "render"])
            .current_dir(root)
            .output()
            .unwrap();
        assert_eq!(actual, oracle);
        assert_eq!(
            fs::read_to_string(&readme).unwrap(),
            String::from_utf8(expected).unwrap(),
            "{mode}"
        );
        compare(root, &["proof", "check"], i32::from(mode == "missing"));
    }
}

fn proof_command(dir: &Path, action: &str, code: i32) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
        .args(["proof", action])
        .current_dir(dir)
        .env_remove("PROOF_FIELD")
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn public_proof_matches_readme_and_contains_no_field_totals() {
    let root = Path::new(ROOT);
    proof_command(root, "check", 0);
    let data: Value =
        serde_json::from_slice(&fs::read(root.join("docs/proof/metrics.json")).unwrap()).unwrap();
    for (name, metric) in data["metrics"].as_object().unwrap() {
        assert!(!name.starts_with("field_"), "{name}");
        assert!(
            metric["history"].as_array().is_some_and(|h| !h.is_empty()),
            "{name}"
        );
        assert!(
            metric["value"].is_number() || metric["value"].is_string(),
            "{name}"
        );
        assert!(!metric.to_string().contains("private/"), "{name}");
    }
    let readme = fs::read_to_string(root.join("README.md")).unwrap();
    let table = readme
        .split_once("<!-- proof:start -->")
        .unwrap()
        .1
        .split_once("**Engineering health**")
        .unwrap()
        .0;
    assert_eq!(
        table
            .matches("your own number: run `careerbrew metrics field`")
            .count(),
        4
    );
    assert!(!table.contains("Machines so far"));
    assert!(!table.to_lowercase().contains("field recording on since"));
    // Collection still lives in the script. Verify its opt-in default independently of rendering.
    let default = Command::new("python3")
        .args([
            "-I",
            "-c",
            "import runpy; print(runpy.run_path('scripts/proof.py')['FIELD'])",
        ])
        .current_dir(root)
        .env_remove("PROOF_FIELD")
        .output()
        .unwrap();
    assert!(default.status.success());
    assert_eq!(default.stdout, b"False\n");
}

#[test]
fn incomplete_proof_reports_each_gap_and_never_substitutes_unit_counts() {
    let tmp = fixture();
    let root = tmp.path();
    let readme = root.join("README.md");
    fs::write(&readme, "<!-- proof:start --><!-- proof:end -->").unwrap();
    let metrics = root.join("docs/proof/metrics.json");
    fs::write(
        &metrics,
        json!({"metrics":{"unit_tests":{"value":5,"unit":"unit tests","date":"","kind":null}}})
            .to_string(),
    )
    .unwrap();
    proof_command(root, "render", 0);
    assert_eq!(
        proof_command(root, "check", 1),
        "proof: unit_tests: no date\nproof: unit_tests: no kind\nproof: unit_tests: no command\nproof: 3 problem(s)\n"
    );
    let since = json!({"metrics": {
        "field_recording_since": {"value": "2026-10-26"},
        "unit_tests": {"value": 1345, "unit": "unit tests"}
    }});
    fs::write(metrics, since.to_string()).unwrap();
    proof_command(root, "render", 0);
    let output = fs::read_to_string(readme).unwrap();
    let table = output.split_once("**Engineering health**").unwrap().0;
    assert_eq!(
        table
            .matches("not measured yet (field recording on since 2026-10-26)")
            .count(),
        4
    );
    assert!(!table.contains("1345"));
}
