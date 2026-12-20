//! Registration, evidence identity and planted controls for rust-25 (the native web front).

use std::path::Path;
use std::process::Command;

#[test]
fn rust_25_registers_the_release_candidate_and_effective_inputs() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let baseline = std::fs::read_to_string(manifest.join("src/baseline.rs")).unwrap();
    assert!(baseline.contains("id: \"rust-25\""));
    assert!(baseline.contains("target/release/web-component"));
    for source in [
        "tests/oracles/rust25.py",
        "src/careerbrew/server.py",
        "src/careerbrew/config.py",
        "crates/web/src/server.rs",
        "crates/web/src/token.rs",
        "crates/web/src/version.rs",
        "crates/web/src/response_cache.rs",
        "crates/web/src/work_rest.rs",
        "crates/web/src/work_views.rs",
        "crates/web/src/mime.rs",
        "crates/web/src/http.rs",
        "crates/web/src/cases.rs",
        "crates/web/src/bin/web-component.rs",
        "xtask/src/rust25.rs",
        "tests/fixtures/web/rust25-cases.json",
    ] {
        assert!(baseline.contains(source), "missing source binding {source}");
    }
    let measure = std::fs::read_to_string(manifest.join("src/measure.rs")).unwrap();
    assert!(measure.contains("step: \"rust-25\""));
    let floors = std::fs::read_to_string(manifest.join("src/noise_floor.rs")).unwrap();
    assert_eq!(floors.matches("step: \"rust-25\"").count(), 2);
}

fn xtask(args: &[&str], python: &Path, out: &Path, extra: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
        .args(args)
        .arg("--python")
        .arg(python)
        .arg("--out")
        .arg(out)
        .args(extra)
        .env_remove("CAREERBREW_HOME")
        .output()
        .unwrap()
}

#[test]
fn rust_25_verify_passes_and_every_planted_control_fails() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let build = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--offline",
            "--release",
            "-p",
            "careerbrew-web",
            "--bin",
            "web-component",
        ])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    // The Actions view runs an action in the native CLI next to the front.
    let cli = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--offline",
            "--release",
            "-p",
            "careerbrew-cli",
            "--bin",
            "careerbrew-native",
        ])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(cli.status.success(), "{cli:?}");
    let python = root.join(".venv/bin/python");
    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().join("baseline.json");
    let verb = ["migration", "baseline", "--step", "rust-25"];
    let run = xtask(
        &verb,
        &python,
        &base,
        &["--runs", "1", "--test-allow-few-runs"],
    );
    assert!(run.status.success(), "{run:?}");
    let verified = scratch.path().join("verify.json");
    let verb = ["migration", "verify", "--step", "rust-25"];
    let run = xtask(&verb, &python, &verified, &[]);
    assert!(run.status.success(), "{run:?}");
    let record: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&verified).unwrap()).unwrap();
    assert_eq!(record["passed"], true, "{record}");
    assert!(record["case_count"].as_u64().unwrap() >= 30);
    assert_eq!(record["case_count"], record["passed_count"]);
    assert_eq!(
        record["missing_contracts"],
        serde_json::json!(["data", "role"])
    );
    let measured = scratch.path().join("measure.json");
    let verb = ["migration", "measure", "--step", "rust-25"];
    let run = xtask(
        &verb,
        &python,
        &measured,
        &["--pairs", "1", "--test-allow-few-pairs"],
    );
    assert!(run.status.success(), "{run:?}");

    for (plant, failed_case) in [
        ("csp", "http:changes-ok"),
        ("cookie", "http:session-set-ok"),
        ("body", "http:changes-bad-host"),
        ("missing", "http:static-traversal"),
    ] {
        let planted = scratch.path().join(format!("verify-{plant}.json"));
        let verb = ["migration", "verify", "--step", "rust-25"];
        let run = xtask(
            &verb,
            &python,
            &planted,
            &["--test-plant-home-write", plant],
        );
        assert_eq!(run.status.code(), Some(1), "{plant}: {run:?}");
        let record: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&planted).unwrap()).unwrap();
        assert!(!record["passed"].as_bool().unwrap());
        assert!(
            record["violations"]["contract"].as_u64().unwrap() > 0,
            "{plant}"
        );
        let failed = record["failed_cases"].as_array().unwrap();
        assert_eq!(failed, &vec![serde_json::json!(failed_case)], "{plant}");
        let verdict_path = scratch.path().join(format!("decide-{plant}.json"));
        let run = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
            .args(["migration", "decide", "--step", "rust-25", "--baseline"])
            .arg(&base)
            .arg("--verify")
            .arg(&planted)
            .arg("--measure")
            .arg(&measured)
            .arg("--out")
            .arg(&verdict_path)
            .output()
            .unwrap();
        assert_eq!(run.status.code(), Some(1), "{plant}: {run:?}");
        let verdict: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&verdict_path).unwrap()).unwrap();
        assert_eq!(verdict["decision"], "keep-python");
        assert!(verdict["reasons"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("verify-violation")));
    }
}

// Keep the data path identical on both sides, since an answer can print it.
// The scratch directory belongs to this test only. Never print response bodies.
fn action_rows(
    root: &Path,
    scratch: &Path,
    python: bool,
    events: bool,
) -> std::collections::BTreeMap<String, String> {
    use std::process::Stdio;
    use wait_timeout::ChildExt;
    for name in ["data", "tmp"] {
        let dir = scratch.join(name);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).unwrap();
        }
        std::fs::create_dir(dir).unwrap();
    }
    let mut command = if python {
        let mut cmd = Command::new(root.join(".venv/bin/python"));
        cmd.args(["-I", "-B", "tests/oracles/rust25.py"]);
        cmd
    } else {
        Command::new(root.join("target/debug/web-component"))
    };
    let capture = scratch.join("responses");
    let mut child = command
        .current_dir(root)
        .arg("--all")
        .env_clear()
        .env("HOME", scratch.join("home"))
        .env("CAREERBREW_HOME", scratch.join("data"))
        .env("TMPDIR", scratch.join("tmp"))
        .env("CAREERBREW_KEY_FILE", scratch.join("keys/backup.key"))
        .env("CAREERBREW_EVENTS", if events { "on" } else { "off" })
        .env("CAREERBREW_LLM", "off")
        .env("CAREERBREW_NOTIFY", "off")
        .env("CAREERBREW_POSTHOG_KEY", "")
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent")
        .env("CAREERBREW_NOW", "2026-11-20T10:00:00+00:00")
        .env("TZ", "UTC")
        .env("LC_ALL", "C")
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(std::fs::File::create(&capture).unwrap())
        .spawn()
        .unwrap();
    let Some(status) = child
        .wait_timeout(std::time::Duration::from_secs(240))
        .unwrap()
    else {
        child.kill().unwrap();
        child.wait().unwrap();
        panic!("action comparison timed out (python={python}, events={events})");
    };
    assert!(
        status.success(),
        "action comparison failed (python={python}, events={events}): {status}"
    );
    let mut rows = std::collections::BTreeMap::new();
    for line in std::fs::read_to_string(capture).unwrap().lines() {
        let row: serde_json::Value = serde_json::from_str(line).unwrap();
        let id = row["case"].as_str().unwrap();
        assert!(
            rows.insert(id.to_owned(), line.to_owned()).is_none(),
            "duplicate {id}"
        );
    }
    rows
}

#[test]
fn action_dispatch_matches_responses_and_event_order() {
    use serde_json::Value;
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let built = Command::new("cargo")
        .current_dir(root)
        .args([
            "build",
            "--locked",
            "--offline",
            "-p",
            "careerbrew-web",
            "-p",
            "careerbrew-cli",
            "--bin",
            "web-component",
            "--bin",
            "careerbrew-native",
        ])
        .status()
        .unwrap();
    assert!(built.success());
    let tmp = tempfile::tempdir().unwrap();
    let scratch = tmp.path();
    for name in ["home", "keys"] {
        std::fs::create_dir(scratch.join(name)).unwrap();
    }
    let fixture: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/web/rust25-cases.json")).unwrap();
    let silent = action_rows(root, scratch, false, false);
    for (id, expected) in [
        ("actions-run-config-show", 200),
        ("actions-run-unknown", 400),
    ] {
        let row: Value = serde_json::from_str(&silent[id]).unwrap();
        assert_eq!(row["status"], expected, "{id}");
    }
    let native = action_rows(root, scratch, false, true);
    let oracle = action_rows(root, scratch, true, true);
    let mut actions = 0;
    let mut compared = 0;
    for case in fixture["cases"].as_array().unwrap() {
        if case["owner"] != "native" {
            continue;
        }
        let id = case["id"].as_str().unwrap();
        if case["path"].as_str().unwrap().starts_with("/api/actions/") {
            actions += 1;
            let row: Value = serde_json::from_str(&silent[id]).unwrap();
            let status = row["status"].as_u64().unwrap();
            assert!(matches!(status, 200 | 400), "{id}");
        } else if !["tasks-add-", "tasks-done-", "approvals-decide-", "teach-"]
            .iter()
            .any(|prefix| id.starts_with(prefix))
        {
            continue;
        }
        assert!(
            native[id] == oracle[id],
            "response or events differ for {id}"
        );
        compared += 1;
    }
    assert!(
        actions >= 18 && compared >= 61,
        "{actions} actions and {compared} comparisons"
    );
    let row: Value = serde_json::from_str(&native["actions-run-config-show"]).unwrap();
    let events = row["events"].as_array().unwrap();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["event"], "cli.run");
    assert_eq!(events[0]["via"], "ui");
    assert_eq!(events[1]["event"], "web.act");
}
