#[path = "support/oracle.rs"]
mod oracle;
use serde_json::{json, Value};
use std::{fs, path::Path, process::Command};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
fn fixture() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    for dir in ["scripts", "docs/proof", ".metrics"] {
        fs::create_dir_all(tmp.path().join(dir)).unwrap();
    }
    for file in ["scripts/metrics.sh", "docs/proof/metrics.json"] {
        fs::copy(Path::new(ROOT).join(file), tmp.path().join(file)).unwrap();
    }
    tmp
}
fn compare(path: &Path, args: &[&str], code: i32) {
    let expected = if args[0] == "metrics" {
        let mut shell = Command::new("bash")
            .arg("scripts/metrics.sh")
            .current_dir(path)
            .env("LC_ALL", "C")
            .output()
            .unwrap();
        // Intentional difference (#2252): Rust retired the growth counter.
        // Only the exact zero row can differ in this empty checkout.
        if let Some(report) = shell
            .stdout
            .strip_prefix(b"product python lines (*.py outside tests/): 0\n")
        {
            shell.stdout = report.to_vec();
        }
        shell
    } else {
        let mut old = oracle::expected("proof", path);
        old.stdout = String::from_utf8(old.stdout)
            .unwrap()
            .replace("scripts/proof.py render", "cargo xtask proof render")
            .into_bytes();
        old
    };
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
    // Replay a stable synthetic report so refreshing the real README cannot change the cases.
    let mut data: Value =
        serde_json::from_str(include_str!("fixtures/oracle/proof-collection.json")).unwrap();
    data["metrics"]
        .as_object_mut()
        .unwrap()
        .retain(|name, _| !name.starts_with("field_"));
    fs::write(&metrics, data.to_string()).unwrap();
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
        // The saved render case stores the complete file in the stdout slot.
        let mut oracle = oracle::expected("proof", root);
        let expected = std::mem::take(&mut oracle.stdout);
        assert!(oracle.status.success());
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
        // A hosted run makes neither of these two, so each keeps its old value and date.
        if name == "unit_tests" || name == "gate_step_pass_rate" {
            assert_eq!(metric["date"], "2026-10-26", "{name}");
        } else {
            let kind = metric["kind"].as_str().unwrap();
            assert!(kind.starts_with("hosted CI run "), "{name}: {kind}");
        }
    }
    let readme = fs::read_to_string(root.join("README.md")).unwrap();
    // The old count sits under a hosted heading, so its own line says where it is from.
    assert!(
        !data["metrics"]["unit_tests"].is_object()
            || readme.contains("unit tests (local run, 2026-10-26, macOS arm64)"),
        "the unit test count has no date in the README"
    );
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
fn stub(root: &Path, name: &str, script: &str) {
    use std::os::unix::fs::PermissionsExt;
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, format!("#!/bin/sh\nset -eu\n{script}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn collect_command(root: &Path, field: Option<&str>) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"));
    cmd.args(["proof", "collect"])
        .current_dir(root)
        .env_clear()
        .env("TZ", "UTC")
        .env("HOME", root)
        .env("PATH", root.join("bin"))
        .env("PROOF_EVENTS", "extra:absent");
    if let Some(field) = field {
        cmd.env("PROOF_FIELD", field);
    }
    cmd
}

fn collect(root: &Path, field: Option<&str>) -> Value {
    let out = collect_command(root, field).output().unwrap();
    assert!(
        out.status.success() && out.stdout.is_empty() && out.stderr.is_empty(),
        "{out:?}"
    );
    let data = fs::read_to_string(root.join("docs/proof/metrics.json")).unwrap();
    assert!(!data.contains("omit-canary"));
    serde_json::from_str(&data).unwrap()
}

#[test]
fn collect_matches_saved_metrics_and_replaces_only_todays_history() {
    for field in [None, Some("0"), Some("true"), Some("1")] {
        let dir = fixture();
        let root = dir.path();
        stub(
            root,
            "bin/uname",
            r#"case "$1" in -s) echo Linux;; -m) echo fixture;; *) exit 1;; esac"#,
        );
        stub(
            root,
            "scripts/native.sh",
            r#"case "$*" in
"metrics field --json")
    echo called >> field-calls
    echo building >&2
    echo '{"since":"2025-02-02","runs":3,"action_runs":2,"runs_failed":1,"minutes_saved":12,"success_rate":66.7,"minutes_saved_by_week":{"2025-W01":12},"measured_baselines":1,"baselines":3,"machine":"omit-canary"}' ;;
*) exit 2;;
esac"#,
        );
        stub(
            root,
            "evals/run.sh",
            r#"case "$*" in
"") echo '5 CLI cases run, 3 LLM-judged cases listed, 1 failure' >&2 ;;
agreement) echo '2/3 labels' ;;
*) exit 2 ;;
esac"#,
        );
        stub(
            root,
            "scripts/leak-check.sh",
            "echo 'privacy scan: 8 file(s), 1 finding(s)'",
        );
        fs::write(root.join("docs/metrics.md"),"| 1 | tests/e2e/us-04-strategy.sh |\n| 2 | tests/e2e/us-04-strategy.sh |\n| 3 | tests/e2e/us-05-drill.sh |\n").unwrap();
        let results = root.join(".metrics/e2e-results.json");
        fs::write(&results,r#"{"results":{"tests/e2e/us-04-strategy.sh":"ok","tests/e2e/us-05-drill.sh":"failed"}}"#).unwrap();
        fs::File::open(results)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(1704067200))
            .unwrap();
        fs::write(
            root.join(".metrics/events.jsonl"),
            r#"bad
{"event":"other"}
{"event":"check.step","ts":"2025-01-01T00:00","name":"e2e","ok":true,"seconds":2}
"#,
        )
        .unwrap();
        fs::write(
            root.join("extra"),
            r#"{"event":"check.step","ts":"2025-01-02","name":"e2e","ok":true,"seconds":3}
{"event":"check.step","ts":"2025-01-02","name":"e2e","ok":false,"seconds":100}
"#,
        )
        .unwrap();
        fs::write(root.join("docs/proof/metrics.json"),r#"{"metrics":{"eval_cases":{"history":[{"date":"2020-01-01","value":"3/4"}]},"field_recording_since":{"value":"2025-01-01"}}}"#).unwrap();
        let actual = collect(root, field);
        let day = actual["metrics"]["eval_cases"]["date"].as_str().unwrap();
        chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").unwrap();
        let mut expected: Value = serde_json::from_str(
            &include_str!("fixtures/oracle/proof-collection.json").replace("TODAY", day),
        )
        .unwrap();
        // The pinned collection predates retirement. Compare its active metrics.
        expected["metrics"]
            .as_object_mut()
            .unwrap()
            .remove("unit_tests");
        expected["metrics"]["eval_cases"]["history"]
            .as_array_mut()
            .unwrap()
            .insert(0, json!({"date":"2020-01-01","value":"3/4"}));
        if field != Some("1") {
            expected["metrics"]
                .as_object_mut()
                .unwrap()
                .retain(|key, _| !key.starts_with("field_"));
        }
        assert_eq!(actual, expected);
        let second = collect(root, field);
        let next = second["metrics"]["eval_cases"]["date"].as_str().unwrap();
        if next == day {
            assert_eq!(second, expected)
        } else {
            assert_eq!(
                second["metrics"]["eval_cases"]["history"]
                    .as_array()
                    .unwrap()
                    .len(),
                3
            )
        }
        let calls = root.join("field-calls");
        if field == Some("1") {
            assert_eq!(fs::read_to_string(calls).unwrap(), "called\ncalled\n")
        } else {
            assert!(!calls.exists())
        }
    }
}

#[test]
fn failed_native_field_collection_keeps_the_last_report() {
    let dir = fixture();
    let root = dir.path();
    stub(root, "bin/uname", "echo fixture");
    stub(root, "evals/run.sh", "exit 1");
    stub(root, "scripts/leak-check.sh", "exit 1");
    stub(root, "bin/uv", "exit 1");
    fs::write(root.join(".metrics/e2e-results.json"), r#"{"results":{}}"#).unwrap();
    let report = root.join("docs/proof/metrics.json");
    let before = r#"{"metrics":{"field_actions_done":{"value":7}}}"#;
    fs::write(&report, before).unwrap();
    let valid = json!({
        "since":"2026-12-01", "runs":1, "action_runs":1, "runs_failed":0,
        "minutes_saved":12, "minutes_saved_by_week":{"2026-W49":12},
        "success_rate":100, "measured_baselines":1, "baselines":3
    });
    let mut responses = vec![
        "echo omit-canary; exit 1".to_owned(),
        "echo omit-canary".to_owned(),
        "echo '{}'".to_owned(),
    ];
    for key in valid.as_object().unwrap().keys() {
        let mut partial = valid.clone();
        partial.as_object_mut().unwrap().remove(key);
        responses.push(format!("echo '{partial}'"));
    }
    for key in ["minutes_saved", "success_rate", "minutes_saved_by_week"] {
        let mut invalid = valid.clone();
        invalid[key] = Value::Null;
        responses.push(format!("echo '{invalid}'"));
    }
    for response in responses {
        stub(root, "scripts/native.sh", &response);
        let out = collect_command(root, Some("1")).output().unwrap();
        assert!(!out.status.success());
        assert!(!String::from_utf8_lossy(&out.stderr).contains("omit-canary"));
        assert_eq!(fs::read_to_string(&report).unwrap(), before);
    }
}

#[test]
fn empty_field_and_unavailable_counts_stay_unmeasured() {
    let dir = fixture();
    let root = dir.path();
    stub(root, "bin/uname", "echo fixture");
    stub(root, "evals/run.sh", "exit 1");
    stub(root, "scripts/leak-check.sh", "exit 1");
    stub(
        root,
        "scripts/native.sh",
        r#"case "$*" in *field*) echo '{"since":null,"runs":0,"action_runs":0,"runs_failed":0,"minutes_saved":0,"success_rate":null,"minutes_saved_by_week":{},"measured_baselines":0,"baselines":3}' ;; esac"#,
    );
    fs::remove_file(root.join("docs/proof/metrics.json")).unwrap();
    fs::write(root.join("docs/metrics.md"), "").unwrap();
    fs::write(root.join(".metrics/e2e-results.json"), r#"{"results":{}}"#).unwrap();
    let data = collect(root, Some("1"));
    let m = &data["metrics"];
    for name in [
        "field_time_saved",
        "field_actions_done",
        "field_success_rate",
        "field_errors_per_run",
        "judge_labels",
    ] {
        assert_eq!(m[name].get("value"), Some(&Value::Null), "{name}");
    }
    assert_eq!(m["field_machine"]["since"], Value::Null);
    assert_eq!(m["e2e_stories"]["value"], "0/0");
    for name in [
        "gate_step_pass_rate",
        "e2e_seconds",
        "eval_cases",
        "leak_findings",
    ] {
        assert!(m.get(name).is_none())
    }
    let public = collect(root, None);
    assert!(public["metrics"]
        .as_object()
        .unwrap()
        .keys()
        .all(|name| !name.starts_with("field_")));
}

#[test]
fn wrapper_stops_on_a_failed_stage() {
    for fail in ["collect", "render", "check", "none"] {
        let dir = fixture();
        let root = dir.path();
        stub(
            root,
            "bin/cargo",
            r#"echo "$*" >> calls
[ "$3" != "$FAIL_STAGE" ] || exit 9"#,
        );
        let out = Command::new("/bin/bash")
            .args(["scripts/metrics.sh", "proof"])
            .current_dir(root)
            .env_clear()
            .env("HOME", root)
            .env("PATH", format!("{}/bin:/usr/bin:/bin", root.display()))
            .env("FAIL_STAGE", fail)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(if fail == "none" { 0 } else { 9 }),
            "{out:?}"
        );
        let mut expected = String::new();
        for stage in ["collect", "render", "check"] {
            expected.push_str(&format!("xtask proof {stage}\n"));
            if stage == fail {
                break;
            }
        }
        assert_eq!(fs::read_to_string(root.join("calls")).unwrap(), expected);
    }
}

// The real `agreement` refuses without a data folder (run 51269193397 gave no label count).
const EVALS: &str = r#"case "${1:-}" in agreement) [ -n "${CAREERBREW_HOME:-}" ] || exit 1; echo '0/20 labels';; *) echo '4 CLI cases run, 1 LLM-judged cases listed, 0 failure';; esac"#;
const SCAN: &str = "echo 'privacy scan: 9 file(s), 0 finding(s)'";
const E2E_EVENT: &str = r#"{"ts":"2026-01-02T00:00:00Z","event":"check.step","name":"e2e","seconds":90,"ok":true}
"#;

/// A hosted run with every input present and every command green.
fn hosted() -> tempfile::TempDir {
    let dir = fixture();
    let root = dir.path();
    stub(
        root,
        "bin/uname",
        r#"case "$1" in -s) echo Linux;; -m) echo fixture;; esac"#,
    );
    stub(root, "evals/run.sh", EVALS);
    stub(root, "scripts/leak-check.sh", SCAN);
    fs::write(
        root.join("docs/metrics.md"),
        "| 1 | A | tests/e2e/us-01-a.sh |\n",
    )
    .unwrap();
    fs::write(
        root.join(".metrics/e2e-results.json"),
        r#"{"results":{"tests/e2e/us-01-a.sh":"ok"}}"#,
    )
    .unwrap();
    fs::write(root.join(".metrics/events.jsonl"), E2E_EVENT).unwrap();
    dir
}

fn hosted_collect(root: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
        .args(["proof", "collect"])
        .current_dir(root)
        .env_clear()
        .env("TZ", "UTC")
        .env("PATH", root.join("bin"))
        .env("GITHUB_RUN_ID", "4242")
        .output()
        .unwrap()
}

fn assert_refused(root: &Path, case: &str) {
    let report = root.join("docs/proof/metrics.json");
    let before = fs::read(&report).unwrap();
    let out = hosted_collect(root);
    assert!(!out.status.success(), "{case}: {out:?}");
    assert_eq!(fs::read(&report).unwrap(), before, "{case}");
}

#[test]
fn a_hosted_run_names_itself() {
    let dir = hosted();
    let root = dir.path();
    let out = hosted_collect(root);
    assert!(out.status.success(), "{out:?}");
    let data: Value =
        serde_json::from_slice(&fs::read(root.join("docs/proof/metrics.json")).unwrap()).unwrap();
    let metrics = data["metrics"].as_object().unwrap();
    assert!(!metrics.contains_key("gate_step_pass_rate"));
    assert_eq!(metrics["e2e_seconds"]["value"], 90);
    for (name, metric) in metrics {
        let kind = metric["kind"].as_str().unwrap();
        assert!(
            kind.starts_with("hosted CI run 4242, ") && kind.contains("Linux fixture"),
            "{name}: {kind}"
        );
    }
}

#[test]
fn a_hosted_run_without_an_e2e_time_is_refused() {
    let dir = hosted();
    fs::remove_file(dir.path().join(".metrics/events.jsonl")).unwrap();
    assert_refused(dir.path(), "no e2e event");
}

#[test]
fn a_failed_command_gives_no_number() {
    let agreement_fails = r#"case "${1:-}" in agreement) echo '0/20 labels'; exit 1;; *) echo '4 CLI cases run, 1 LLM-judged cases listed, 0 failure';; esac"#;
    for (file, script) in [
        ("evals/run.sh", format!("{EVALS}; exit 1")),
        ("evals/run.sh", agreement_fails.to_owned()),
        ("scripts/leak-check.sh", format!("{SCAN}; exit 1")),
    ] {
        let dir = hosted();
        stub(dir.path(), file, &script);
        assert_refused(dir.path(), &script);
    }
}

#[test]
fn a_missing_story_results_file_is_refused() {
    let dir = hosted();
    fs::remove_file(dir.path().join(".metrics/e2e-results.json")).unwrap();
    assert_refused(dir.path(), "no results file");
}

#[test]
fn an_import_replaces_both_files_or_none() {
    let line = |text: &str| format!("part\tstep\t2026-01-02T00:00:00Z PROOF-JSON {text}\n");
    let entry = |value: &str| {
        format!(
            r#"    "e2e_stories": {{"value": {value}, "unit": "e2e story files pass", "date": "2026-01-02", "kind": "hosted CI run 4242, x", "command": "scripts/e2e.sh"}}"#
        )
    };
    let report = |value: &str| {
        vec![
            "{".to_owned(),
            r#"  "metrics": {"#.to_owned(),
            entry(value),
            "  }".to_owned(),
            "}".to_owned(),
        ]
    };
    let log = |lines: &[String]| lines.iter().map(|t| line(t)).collect::<String>();
    let whole = report("\"1/1\"");
    let complete = log(&whole);
    let cut = log(&whole[..3]);
    let null_count = log(&report("null"));
    for (case, conclusion, log, taken) in [
        ("failed run", "failure", &complete, false),
        ("cancelled run", "cancelled", &complete, false),
        ("unfinished run", "", &complete, false),
        ("cut log", "success", &cut, false),
        ("null count", "success", &null_count, false),
        ("green run", "success", &complete, true),
    ] {
        let dir = fixture();
        let root = dir.path();
        stub(
            root,
            "bin/gh",
            r#"case "$*" in *conclusion*) echo "$CONCLUSION" ;; *--log*) cat log ;; *) exit 2 ;; esac"#,
        );
        // `cargo xtask <args>` runs the real binary in the folder the script chose.
        stub(
            root,
            "bin/cargo",
            &format!(
                "shift\nexec '{}' \"$@\"",
                env!("CARGO_BIN_EXE_careerbrew-xtask")
            ),
        );
        fs::write(root.join("log"), log).unwrap();
        let readme = root.join("README.md");
        fs::write(
            &readme,
            "above\n<!-- proof:start -->old<!-- proof:end -->\nbelow\n",
        )
        .unwrap();
        let metrics = root.join("docs/proof/metrics.json");
        let before = (
            fs::read_to_string(&metrics).unwrap(),
            fs::read_to_string(&readme).unwrap(),
        );
        let out = Command::new("/bin/bash")
            .args(["scripts/metrics.sh", "proof", "4242"])
            .current_dir(root)
            .env_clear()
            .env("HOME", root)
            .env("PATH", format!("{}/bin:/usr/bin:/bin", root.display()))
            .env("CONCLUSION", conclusion)
            .output()
            .unwrap();
        let after = (
            fs::read_to_string(&metrics).unwrap(),
            fs::read_to_string(&readme).unwrap(),
        );
        assert_eq!(out.status.success(), taken, "{case}: {out:?}");
        if taken {
            assert_eq!(after.0, whole.join("\n") + "\n");
            assert!(after.1.contains("All stories: 1/1"), "{}", after.1);
            assert!(after.1.starts_with("above\n") && after.1.ends_with("\nbelow\n"));
        } else {
            assert_eq!(after, before, "{case}");
        }
        let left = fs::read_dir(root.join(".metrics")).unwrap().count();
        assert_eq!(left, 0, "{case}: a staging folder stayed");
    }
}
