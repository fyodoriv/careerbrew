//! Registration and evidence-identity controls for rust-07.

use std::path::Path;
use std::process::{Command, Output};

/// The owned `migration` command. A run that `heavy-run` holds can be paused,
/// so it gets the same wider capture cap as `scripts/check.sh` sets (#1197).
fn migration(action: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"));
    command
        .args(["migration", action, "--step", "rust-07"])
        .env_remove("CAREERBREW_HOME");
    if std::env::var_os("HEAVY_RUN_HELD").is_some()
        && std::env::var_os("CAREERBREW_TIME_SCALE").is_none()
    {
        command.env("CAREERBREW_TIME_SCALE", "4");
    }
    command
}

/// The JSON record of one run. A refused run writes no record, so the failure
/// names the control and shows the reason from stderr (#1197, #1131).
fn record_of(control: &str, path: &Path, run: &Output) -> serde_json::Value {
    let bytes = std::fs::read(path).unwrap_or_else(|error| {
        let stderr = String::from_utf8_lossy(&run.stderr);
        let reason: String = stderr.chars().take(2000).collect();
        panic!(
            "{control}: no record ({:?}), {}: {reason}",
            error.kind(),
            run.status
        )
    });
    serde_json::from_slice(&bytes).unwrap()
}

#[test]
#[should_panic(expected = "refused: no record (NotFound), exit status: 1: migration verify: ")]
fn a_refused_run_reports_the_verifier_reason() {
    let scratch = tempfile::tempdir().unwrap();
    let out = scratch.path().join("verify.json");
    let run = migration("verify")
        .arg("--out")
        .arg(&out)
        .arg("--test-candidate")
        .arg(scratch.path().join("absent"))
        .output()
        .unwrap();
    record_of("refused", &out, &run);
}

#[test]
fn rust_07_registers_the_release_candidate_and_effective_inputs() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let baseline = std::fs::read_to_string(manifest.join("src/baseline.rs")).unwrap();
    assert!(baseline.contains("id: \"rust-07\""));
    assert!(baseline.contains("target/release/setup-component"));
    for source in [
        "tests/oracles/rust07.py",
        "src/careerbrew/plugins.py",
        "src/careerbrew/machine.py",
        "src/careerbrew/msauth.py",
        "src/careerbrew/workday/mcp_check.py",
        "src/careerbrew/workday/self_update.py",
        "src/careerbrew/workday/workflow_check.py",
        "crates/setup/src/plugins.rs",
        "crates/setup/src/machine.rs",
        "crates/setup/src/oauth.rs",
        "crates/setup/src/preflight.rs",
        "crates/setup/src/cli.rs",
        "crates/setup/src/synthetic.rs",
        "crates/setup/src/bin/setup-component.rs",
        "xtask/src/rust07.rs",
    ] {
        assert!(baseline.contains(source), "missing source binding {source}");
    }
    let measure = std::fs::read_to_string(manifest.join("src/measure.rs")).unwrap();
    assert!(measure.contains("step: \"rust-07\""));
    assert!(measure.contains("target/release/setup-component"));
    let floors = std::fs::read_to_string(manifest.join("src/noise_floor.rs")).unwrap();
    assert_eq!(floors.matches("step: \"rust-07\"").count(), 2);
}

#[test]
fn rust_07_binds_every_current_vault_provider_source() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.parent().unwrap();
    let baseline = std::fs::read_to_string(manifest.join("src/baseline.rs")).unwrap();
    fn collect(folder: &Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                // The candidate is built without the crate's own test files.
                if path.file_name().is_none_or(|name| name != "tests") {
                    collect(&path, out);
                }
            } else if path.extension().is_some_and(|ext| ext == "rs")
                || path.file_name().is_some_and(|name| name == "Cargo.toml")
            {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    collect(&root.join("crates/vault"), &mut files);
    assert!(files.len() >= 23);
    for path in files {
        let relative = path.strip_prefix(root).unwrap().to_string_lossy();
        assert!(
            baseline.contains(relative.as_ref()),
            "unbound vault source {relative}"
        );
    }
}

#[test]
fn rust_07_baseline_verify_measure_and_decide_share_identity() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let candidate = root.join("target/release/setup-component");
    let build = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--offline",
            "--release",
            "-p",
            "careerbrew-setup",
            "--bin",
            "setup-component",
        ])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");
    assert!(candidate.is_file());
    let python = root.join(".venv/bin/python");
    let scratch = tempfile::tempdir().unwrap();
    let base = scratch.path().join("baseline.json");
    let run = migration("baseline")
        .arg("--python")
        .arg(&python)
        .arg("--out")
        .arg(&base)
        .args(["--runs", "1", "--test-allow-few-runs"])
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    let verified = scratch.path().join("verify.json");
    let run = migration("verify")
        .arg("--python")
        .arg(&python)
        .arg("--out")
        .arg(&verified)
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    let measured = scratch.path().join("measure.json");
    let run = migration("measure")
        .arg("--python")
        .arg(&python)
        .arg("--out")
        .arg(&measured)
        .args(["--pairs", "1", "--test-allow-few-pairs"])
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    let out = scratch.path().join("decide.json");
    let run = migration("decide")
        .arg("--baseline")
        .arg(&base)
        .arg("--verify")
        .arg(&verified)
        .arg("--measure")
        .arg(&measured)
        .arg("--out")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(1), "{run:?}");
    let verdict = record_of("decide", &out, &run);
    assert_eq!(verdict["step"], "rust-07");
    assert_eq!(verdict["decision"], "keep-python");
    let reasons = verdict["reasons"].as_array().unwrap();
    assert!(reasons.contains(&serde_json::json!("baseline-below-protocol-minimum")));
    assert!(reasons.contains(&serde_json::json!("too-few-unique-pairs")));

    for (plant, field, failed_case) in [
        ("extra", "side_effect", "component:manifest-policy"),
        ("missing", "missing_writes", "component:plugin-lifecycle"),
        ("duplicate", "duplicate_writes", "component:managed-repair"),
    ] {
        let planted = scratch.path().join(format!("verify-{plant}.json"));
        let run = migration("verify")
            .arg("--python")
            .arg(&python)
            .arg("--out")
            .arg(&planted)
            .args(["--test-plant-home-write", plant])
            .output()
            .unwrap();
        assert_eq!(run.status.code(), Some(1), "{plant}: {run:?}");
        let record = record_of(plant, &planted, &run);
        assert!(!record["passed"].as_bool().unwrap());
        assert!(
            record["violations"][field].as_u64().unwrap() > 0,
            "{plant}: {record}"
        );
        let failed = record["failed_cases"].as_array().unwrap();
        assert!(failed.contains(&serde_json::json!(failed_case)));
        let verdict_path = scratch.path().join(format!("decide-{plant}.json"));
        let run = migration("decide")
            .arg("--baseline")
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
        let verdict = record_of(plant, &verdict_path, &run);
        assert_eq!(verdict["decision"], "keep-python");
        assert!(verdict["reasons"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("verify-violation")));
    }
}
