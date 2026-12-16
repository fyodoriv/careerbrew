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
