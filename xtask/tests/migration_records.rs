use regex::Regex;
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::Path,
    process::{Command, Output},
};
use yaml_rust2::YamlLoader;
fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
}
fn run(dir: &Path, args: &[&str], native: bool, fail: &str) -> Output {
    let mut cmd = if native {
        let mut c = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"));
        c.args(["migration", "records"]);
        c
    } else {
        let mut c = Command::new("bash");
        c.arg(root().join("scripts/migration-records.sh"));
        c
    };
    cmd.current_dir(dir)
        .env_clear()
        .env(
            "PATH",
            format!("{}:{}", dir.display(), std::env::var("PATH").unwrap()),
        )
        .env("HOME", dir)
        .env("MIGRATION_RECORDS_ROOT", dir)
        .env("FAIL", fail)
        .args(args)
        .output()
        .unwrap()
}
fn compare(dir: &Path, args: &[&str], code: i32) -> Output {
    let reference = run(dir, args, false, "");
    assert_eq!(reference.status.code(), Some(code), "{reference:?}");
    assert_eq!(run(dir, args, true, ""), reference, "{args:?}");
    reference
}
fn stub(dir: &Path, name: &str, body: &str) {
    let file = dir.join(name);
    fs::write(&file, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o755)).unwrap();
}
#[test]
fn jobs_and_invalid_arguments() {
    for (args, message) in [
        (
            &["matrix", "rust-99", "false"][..],
            "no registered Rust candidate",
        ),
        (&["matrix", "rust-14;id", "false"], "not a step id"),
        (&["matrix", "rust-14", "yes"], "true or false"),
        (
            &["run", "rust-14", "0", "/tmp/x"],
            "positive number of pairs",
        ),
        (&["run", "rust-14", "30", "relative"], "absolute path"),
        (
            &["run", "rust-14", "30", root().to_str().unwrap()],
            "must be new",
        ),
        (
            &["run", "rust-99", "30", "/tmp/x"],
            "no registered Rust candidate",
        ),
        (&["fetch", "abc"], "needs a run id"),
        (&["fetch", "--dir", "/no/such/folder"], "no such folder"),
    ] {
        let result = compare(root(), args, 2);
        assert!(
            String::from_utf8_lossy(&result.stderr).contains(message),
            "{args:?}"
        );
    }
    for native in [false, true] {
        let result = run(root(), &[], native, "");
        assert_eq!(result.status.code(), Some(2));
        assert!(
            String::from_utf8_lossy(&[result.stdout, result.stderr].concat()).contains("Usage:")
        );
    }
}

#[test]
fn local_artifacts_and_invalid_inputs() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let input = dir.join("incoming");
    fs::create_dir(&input).unwrap();
    let args = ["fetch", "--dir", "incoming"];
    compare(dir, &args, 2);
    for name in ["migration-rust-14", "migration-rust-14-macos-15"] {
        let folder = input.join(name);
        fs::create_dir(&folder).unwrap();
        for key in ["baseline", "verify", "measure", "decide"] {
            fs::write(folder.join(format!("{key}.json")),json!({"schema":format!("careerbrew-migration-{key}-v1"),"step":"rust-14","passed":!name.ends_with("15"),"decision":"keep-python","reasons":["noise-floor-missing"]}).to_string()).unwrap();
        }
    }
    compare(dir, &args, 0);
    let dest = dir.join(".metrics/migration/rust-14");
    let from = input.join("migration-rust-14");
    fs::remove_file(from.join("measure.json")).unwrap();
    let out = run(dir, &args, true, "");
    assert!(out.status.success());
    assert!(!dest.join("measure.json").exists());
    assert!(dest.join("macos-15/measure.json").is_file());
    let before = fs::read(dest.join("verify.json")).unwrap();
    fs::write(from.join("trace.zip"), "unexpected").unwrap();
    compare(dir, &args, 2);
    fs::remove_file(from.join("trace.zip")).unwrap();
    symlink("verify.json", from.join("measure.json")).unwrap();
    compare(dir, &args, 2);
    fs::remove_file(from.join("measure.json")).unwrap();
    fs::write(
        from.join("verify.json"),
        r#"{"schema":"careerbrew-migration-verify-v1","step":"rust-13"}"#,
    )
    .unwrap();
    compare(dir, &args, 2);
    assert_eq!(fs::read(dest.join("verify.json")).unwrap(), before);
}
#[test]
fn workflow_origin_before_download() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    stub(
        dir,
        "gh",
        r#"
case "$2" in
 */artifacts) echo 'migration-rust-14'; echo 'foreign' ;;
 */runs/42) echo ".github/workflows/migration-measure.yml workflow_dispatch $FAIL" ;;
 download) test "$5" = migration-rust-14; mkdir -p "$7"; echo '{"schema":"careerbrew-migration-verify-v1","step":"rust-14","passed":true}' >"$7/verify.json" ;;
 *) exit 2 ;;
esac"#,
    );
    for flag in ["false", "true"] {
        let args = ["fetch", "42"];
        let reference = run(dir, &args, false, flag);
        assert_eq!(reference.status.success(), flag == "true", "{reference:?}");
        assert_eq!(run(dir, &args, true, flag), reference);
        assert_eq!(
            dir.join(".metrics/migration/rust-14/verify.json").exists(),
            flag == "true"
        )
    }
}

#[test]
fn measurement_order_and_failures() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::create_dir_all(dir.join("xtask/src")).unwrap();
    fs::copy(
        root().join("xtask/src/measure.rs"),
        dir.join("xtask/src/measure.rs"),
    )
    .unwrap();
    stub(
        dir,
        "cargo",
        r#"
echo "$*" >> calls
case "$1" in
  build) exit 0 ;;
  metadata) echo '{"packages":[{"name":"example","targets":[{"kind":["bin"],"name":"live-component"}]},{"name":"careerbrew-exercises","targets":[{"kind":["bin"],"name":"exercises-component"},{"kind":["bin"],"name":"exercise-fixture-runner"},{"kind":["lib"],"name":"careerbrew_exercises"}]},{"name":"careerbrew-web","targets":[{"kind":["bin"],"name":"web-component"}]}]}'; exit 0 ;;
esac
[ "$FAIL" != missing ] || exit 0
action=$3
for last do :; done
case "$action" in
  verify) echo '{"passed":true}' > "$last" ;;
  decide) echo '{"decision":"keep-python","reasons":["noise"]}' > "$last"; exit 1 ;;
  *) echo '{}' > "$last" ;;
esac
if [ "$action" = "$FAIL" ]; then exit 1; fi
exit 0"#,
    );
    let target = dir.join("results");
    for (step, fail) in [
        ("rust-14", ""),
        ("rust-14", "baseline"),
        ("rust-14", "measure"),
        ("rust-22", "missing"),
        ("rust-25", "missing"),
        ("rust-22", "baseline"),
        ("rust-22", "measure"),
        ("rust-22", ""),
        ("rust-25", ""),
    ] {
        let invoke = |native| {
            let result = run(
                dir,
                &["run", step, "2", target.to_str().unwrap()],
                native,
                fail,
            );
            assert_eq!(
                result.status.code(),
                Some(i32::from(!fail.is_empty())),
                "{result:?}"
            );
            if fail != "missing" {
                for name in RECORDS {
                    assert!(
                        target.join(format!("{name}.json")).is_file(),
                        "{step} {fail} {name}"
                    );
                }
                assert!(String::from_utf8_lossy(&result.stdout)
                    .contains(&format!("{step} verify=pass decide=keep-python")));
            }
            let calls = fs::read_to_string(dir.join("calls")).unwrap();
            let package = match step {
                "rust-22" => "careerbrew-exercises",
                "rust-25" => "careerbrew-web",
                _ => "example",
            };
            let build = format!("build --locked --release -p {package} --bins");
            assert!(calls.lines().any(|line| line == build));
            assert!(calls.contains("--pairs 2 --test-allow-few-pairs"));
            let helper = "build --locked --release -p careerbrew-cli --bin careerbrew-native";
            assert_eq!(
                calls.lines().filter(|line| *line == helper).count(),
                usize::from(step == "rust-25")
            );
            if step == "rust-25" {
                assert!(
                    calls.find(helper).unwrap() < calls.find("xtask migration verify ").unwrap()
                );
            }
            fs::remove_file(dir.join("calls")).unwrap();
            fs::remove_dir_all(&target).unwrap();
            (result, calls)
        };
        assert_eq!(invoke(false), invoke(true));
    }
}

const RECORDS: [&str; 4] = ["baseline", "verify", "measure", "decide"];
const WORKFLOW: &str = include_str!("../../.github/workflows/migration-measure.yml");

#[test]
fn registry_controls_default_and_selected_jobs() {
    let output = compare(root(), &["steps"], 0);
    let text = String::from_utf8(output.stdout).unwrap();
    let steps = text.split_whitespace().collect::<Vec<_>>();
    let unique = steps.iter().copied().collect::<BTreeSet<_>>();
    assert!(unique.contains("rust-14"));
    assert_eq!(unique.len(), steps.len());

    // The baseline and measurement registries are maintained independently.
    let id = Regex::new(r#"id: "(rust-[0-9]{2}[a-z]?)""#).unwrap();
    let mut registered = include_str!("../src/baseline.rs")
        .split_once("pub const STEPS: &[Step] = &[")
        .unwrap()
        .1
        .split("\n    Step {")
        .skip(1)
        .filter(|block| block.contains("candidate: Some("))
        .map(|block| id.captures(block).unwrap()[1].to_owned())
        .collect::<Vec<_>>();
    registered.sort();
    assert_eq!(registered, unique.into_iter().collect::<Vec<_>>());

    let matrix = |selected, mac| {
        let result = compare(root(), &["matrix", selected, mac], 0);
        serde_json::from_slice::<Value>(&result.stdout).unwrap()
    };
    let jobs = matrix("", "false");
    let jobs = jobs["include"].as_array().unwrap();
    assert_eq!(
        jobs.iter()
            .map(|j| j["step"].as_str().unwrap())
            .collect::<Vec<_>>(),
        steps
    );
    assert!(jobs.iter().all(|j| j["os"] == "ubuntu-24.04"));
    assert_eq!(
        matrix("rust-14 rust-03", "true")["include"],
        json!([
            {"step":"rust-14","os":"ubuntu-24.04","artifact":"migration-rust-14"},
            {"step":"rust-14","os":"macos-15","artifact":"migration-rust-14-macos-15"},
            {"step":"rust-03","os":"ubuntu-24.04","artifact":"migration-rust-03"},
            {"step":"rust-03","os":"macos-15","artifact":"migration-rust-03-macos-15"}
        ])
    );
    for part in [
        r#"scripts/migration-records.sh matrix "$STEPS" "$MACOS""#,
        "fromJSON(needs.plan.outputs.matrix)",
        r#"scripts/migration-records.sh run "$STEP" "$PAIRS" "$out""#,
    ] {
        assert!(WORKFLOW.contains(part), "{part}");
    }
}

#[test]
fn only_manual_measurement_uploads_four_records() {
    assert!(WORKFLOW.contains("workflow_dispatch:") && !WORKFLOW.contains("pull_request"));
    assert!(WORKFLOW.contains("permissions:\n  contents: read") && !WORKFLOW.contains("secrets."));
    let runners = Regex::new(r"runs-on: (.+)")
        .unwrap()
        .captures_iter(WORKFLOW)
        .map(|c| c.get(1).unwrap().as_str())
        .collect::<BTreeSet<_>>();
    assert_eq!(
        runners,
        BTreeSet::from(["ubuntu-24.04", "${{ matrix.os }}"])
    );
    let pinned = Regex::new(r"^[\w.-]+/[\w.-]+@[0-9a-f]{40}$").unwrap();
    for action in Regex::new(r"uses: (\S+)").unwrap().captures_iter(WORKFLOW) {
        assert!(pinned.is_match(&action[1]), "unpinned workflow action");
    }
    let docs = YamlLoader::load_from_str(WORKFLOW).unwrap();
    let upload = docs[0]["jobs"]
        .as_hash()
        .unwrap()
        .values()
        .flat_map(|job| job["steps"].as_vec().unwrap())
        .filter(|step| {
            step["uses"]
                .as_str()
                .is_some_and(|s| s.starts_with("actions/upload-artifact@"))
        })
        .collect::<Vec<_>>();
    assert_eq!(upload.len(), 1);
    let prefix = "${{ runner.temp }}/migration/${{ matrix.step }}/";
    let expected = RECORDS.map(|key| format!("{prefix}{key}.json"));
    assert_eq!(
        upload[0]["with"]["path"]
            .as_str()
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        expected
    );
    let paths = Regex::new(&format!(r"{}(\S+)", regex::escape(prefix)))
        .unwrap()
        .captures_iter(WORKFLOW)
        .map(|c| c.get(1).unwrap().as_str())
        .collect::<Vec<_>>();
    assert_eq!(paths, RECORDS.map(|key| format!("{key}.json")));
}

#[test]
fn only_manual_measurement_and_step_recording_can_upload() {
    let workflows = root().join(".github/workflows");
    let uploads = fs::read_dir(&workflows)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| matches!(p.extension().and_then(|s| s.to_str()), Some("yml" | "yaml")))
        .filter(|p| fs::read_to_string(p).unwrap().contains("upload-artifact"))
        .collect::<BTreeSet<_>>();
    assert_eq!(
        uploads,
        BTreeSet::from([
            workflows.join("migration-measure.yml"),
            workflows.join("ci.yml")
        ])
    );

    let ci = fs::read_to_string(workflows.join("ci.yml")).unwrap();
    assert_eq!(ci.matches("upload-artifact").count(), 1);
    // The recorder, and the expressions of a short native-cli run and of a short e2e run: the title,
    // the one job and the names. `gate_parts.rs` checks that no `run` line holds one.
    assert_eq!(ci.matches("inputs.suites").count(), 15);
    let docs = YamlLoader::load_from_str(&ci).unwrap();
    let job = &docs[0]["jobs"]["record-steps"];
    assert_eq!(
        job["if"].as_str().unwrap(),
        "github.event_name == 'workflow_dispatch' && inputs.part == 'record-steps'"
    );
    assert_eq!(job["permissions"].as_hash().unwrap().len(), 1);
    assert_eq!(job["permissions"]["contents"].as_str(), Some("read"));
    let steps = job["steps"].as_vec().unwrap();
    let record = steps
        .iter()
        .find(|s| s["id"].as_str() == Some("record"))
        .unwrap();
    assert_eq!(
        record["env"]["STEP_SUITES"].as_str(),
        Some("${{ inputs.suites }}")
    );
    assert_eq!(
        record["run"].as_str(),
        Some("scripts/step-oracle.sh hosted")
    );
    let upload = steps.last().unwrap();
    assert!(upload["uses"]
        .as_str()
        .unwrap()
        .starts_with("actions/upload-artifact@"));
    assert_eq!(
        upload["if"].as_str(),
        Some("steps.record.outputs.changed == 'true'")
    );
    assert_eq!(
        upload["with"]["path"].as_str(),
        Some("${{ runner.temp }}/step-answers/step_*.json")
    );
}

#[test]
fn workflow_preserves_the_failure_through_tee() {
    let docs = YamlLoader::load_from_str(WORKFLOW).unwrap();
    let steps = docs[0]["jobs"]
        .as_hash()
        .unwrap()
        .values()
        .flat_map(|job| job["steps"].as_vec().unwrap())
        .filter(|s| s["name"].as_str() == Some("Baseline, verify, measure and decide"))
        .collect::<Vec<_>>();
    assert_eq!(steps.len(), 1);
    assert!(steps[0]["shell"].is_badvalue());
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("scripts")).unwrap();
    stub(
        root,
        "scripts/migration-records.sh",
        "echo 'rust-22 verify=missing decide=missing'\nexit 1",
    );
    fs::write(root.join("step.sh"), steps[0]["run"].as_str().unwrap()).unwrap();
    let summary = root.join("summary.md");
    let output = Command::new("bash")
        .args(["-e", "step.sh"])
        .current_dir(root)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("RUNNER_TEMP", root)
        .env("GITHUB_STEP_SUMMARY", &summary)
        .env("STEP", "rust-22")
        .env("PAIRS", "1")
        .env("OS", "ubuntu-24.04")
        .env("GITHUB_RUN_ID", "1")
        .env("GITHUB_SHA", "0".repeat(40))
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(fs::read_to_string(summary)
        .unwrap()
        .contains("verify=missing"));
}

fn artifact(input: &Path, name: &str, step: &str, passed: bool, decision: &str) {
    let path = input.join(name);
    fs::create_dir_all(&path).unwrap();
    for key in RECORDS {
        let mut row = json!({"schema":format!("careerbrew-migration-{key}-v1"),"step":step});
        match key {
            "verify" => row["passed"] = json!(passed),
            "decide" => {
                row["decision"] = json!(decision);
                row["reasons"] = if decision == "keep-python" {
                    json!(["noise-floor-missing"])
                } else {
                    json!([])
                };
            }
            _ => {}
        }
        fs::write(path.join(format!("{key}.json")), row.to_string()).unwrap();
    }
}

#[test]
fn fetch_records_preserves_all_three_summaries_and_files() {
    for native in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let input = root.join("incoming");
        artifact(&input, "migration-rust-14", "rust-14", true, "keep-python");
        artifact(
            &input,
            "migration-rust-14-macos-15",
            "rust-14",
            false,
            "keep-python",
        );
        artifact(&input, "migration-rust-03", "rust-03", true, "activate");
        let result = run(root, &["fetch", "--dir", "incoming"], native, "");
        assert!(result.status.success(), "{result:?}");
        assert_eq!(
            String::from_utf8(result.stdout)
                .unwrap()
                .lines()
                .collect::<Vec<_>>(),
            [
                "rust-03 verify=pass decide=activate",
                "rust-14 verify=pass decide=keep-python reasons=noise-floor-missing",
                "rust-14 (macos-15) verify=fail decide=keep-python reasons=noise-floor-missing",
                "migration-records: wrote 3 artifact(s) into .metrics/migration/",
            ]
        );
        for dest in ["rust-03", "rust-14", "rust-14/macos-15"] {
            for key in RECORDS {
                assert!(root
                    .join(".metrics/migration")
                    .join(dest)
                    .join(format!("{key}.json"))
                    .is_file());
            }
        }
    }
}

#[test]
fn rejected_first_artifact_creates_no_metrics() {
    for (name, step, error) in [
        ("migration-rust-14", "rust-14", "unexpected file"),
        (
            "migration-rust-14",
            "rust-13",
            "not a baseline record of rust-14",
        ),
        (
            "migration-rust-14-windows",
            "rust-14",
            "refused artifact name",
        ),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let input = dir.join("incoming");
        artifact(&input, name, step, true, "keep-python");
        if error == "unexpected file" {
            fs::write(input.join(name).join("trace.zip"), "x").unwrap();
        }
        let result = compare(dir, &["fetch", "--dir", "incoming"], 2);
        assert!(String::from_utf8_lossy(&result.stderr).contains(error));
        assert!(!dir.join(".metrics").exists());
    }
}

fn oracle_pin(script: &str, reader: &str) -> Result<(), &'static str> {
    let mut assignments = script
        .lines()
        .filter_map(|line| line.trim().strip_prefix("pin="));
    let pin = assignments.next().ok_or("missing recorder pin")?;
    if assignments.next().is_some()
        || pin.len() != 40
        || !pin.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err("invalid recorder pin");
    }
    let mut pins = reader
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("const PIN:"));
    if pins.next() != Some(&format!("const PIN: &str = \"{pin}\";")) || pins.next().is_some() {
        return Err("recorder and reader pins differ");
    }
    Ok(())
}

#[test]
fn oracle_pins_match_each_reader() {
    for (name, path) in [
        ("yaml", "crates/cbcli/tests/pyyaml_emitter.rs"),
        ("step", "crates/cbcli/tests/common/oracle.rs"),
        ("release", "xtask/tests/support/release_oracle.rs"),
    ] {
        let script = fs::read_to_string(root().join(format!("scripts/{name}-oracle.sh"))).unwrap();
        let reader = fs::read_to_string(root().join(path)).unwrap();
        oracle_pin(&script, &reader).unwrap_or_else(|err| panic!("{name}: {err}"));
        let changed = format!("pin={}", "0".repeat(40));
        assert_eq!(
            oracle_pin(&changed, &reader),
            Err("recorder and reader pins differ")
        );
    }
}
