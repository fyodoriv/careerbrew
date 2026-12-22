//! Host-dependent inputs to the learning and report fixtures.
use serde_json::{json, Value};
use std::path::Path;
use std::{env, fs};

pub fn prepare(home: &Path, python: &Path, replay: bool) {
    let dir = home.join("checks");
    fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(
        super::root().join("xtask/tests/fixtures/component-pytest.sh"),
        dir.join("runner"),
    )
    .unwrap();
    if replay {
        let record = super::component_answer("rust12");
        for (i, call) in record["pytest"].as_array().unwrap().iter().enumerate() {
            fs::write(
                dir.join(format!("{i}.expected")),
                format!("{}\n", call["input"].as_str().unwrap()),
            )
            .unwrap();
            fs::write(
                dir.join(format!("{i}.replay")),
                format!("{}\n", call["code"]),
            )
            .unwrap();
        }
    } else {
        fs::write(dir.join("python"), format!("{}\n", python.display())).unwrap();
    }
}

pub fn calls(home: &Path) -> Value {
    let dir = home.join("checks");
    let mut calls = Vec::new();
    for i in 0.. {
        let code = dir.join(format!("{i}.code"));
        if !code.exists() {
            break;
        }
        let code: i32 = fs::read_to_string(code).unwrap().trim().parse().unwrap();
        let inputs = fs::read_to_string(dir.join(format!("{i}.inputs"))).unwrap();
        calls.push(json!({"input":super::digest(&inputs), "code":code}));
    }
    // Initial attempt, fix, measurement before and after, then the CLI check.
    assert_eq!(calls.len(), 5, "missing or extra nested pytest run");
    Value::Array(calls)
}

// Python maps the machine's OS and architecture to these public labels.
// Check them before replacing just those fields in the compact report.
pub fn portable_report(text: &str, report: &Value) -> String {
    let os = match env::consts::OS {
        "macos" => "darwin",
        "linux" => "linux",
        _ => "other",
    };
    let arch = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        _ => "other",
    };
    let row = report["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "telemetry-allowlist")
        .unwrap();
    let events = row["result"]["events"].as_array().unwrap();
    let mut count = 0;
    for event in events.iter().filter(|event| !event.is_null()) {
        assert_eq!(event["properties"]["os"], os, "unexpected OS");
        assert_eq!(event["properties"]["arch"], arch, "unexpected architecture");
        count += 1;
    }
    assert!(count > 0);
    let mut result = text.to_owned();
    for (key, value) in [("os", os), ("arch", arch)] {
        let pair = format!(r#""{key}":"{value}""#);
        assert_eq!(result.matches(&pair).count(), count);
        result = result.replace(&pair, &format!(r#""{key}":"<host>""#));
    }
    result
}

#[test]
#[should_panic(expected = "unexpected OS")]
fn recorded_component_rejects_a_wrong_os() {
    let report = json!({"cases":[{"id":"telemetry-allowlist","result":{"events":[{"properties":{"os":"wrong"}}]}}]});
    portable_report(&report.to_string(), &report);
}

#[test]
fn recorded_component_rejects_a_changed_pytest_input() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    fs::create_dir_all(home.join("src/toy")).unwrap();
    fs::create_dir(home.join("tests")).unwrap();
    fs::write(home.join("src/toy/__init__.py"), "changed").unwrap();
    fs::write(home.join("tests/test_double.py"), "changed").unwrap();
    fs::create_dir(home.join("checks")).unwrap();
    fs::write(home.join("checks/0.expected"), "wrong\n").unwrap();
    fs::write(home.join("checks/0.replay"), "0\n").unwrap();
    std::os::unix::fs::symlink(
        super::root().join("xtask/tests/fixtures/component-pytest.sh"),
        home.join("checks/runner"),
    )
    .unwrap();
    let status = std::process::Command::new(home.join("checks/runner"))
        .current_dir(&home)
        .env("PYTHONPATH", format!("{0}/src:{0}", home.display()))
        .args(["-m", "pytest", "tests/test_double.py"])
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(125));
    assert!(!home.join("checks/0.code").exists());
}
