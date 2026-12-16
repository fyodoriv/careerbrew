//! Differential controls run only synthetic stories in throwaway repositories.
use serde_json::Value;
use std::{fs, path::Path, process::Command};

#[derive(Debug, PartialEq)]
struct ResultSet {
    code: Option<i32>,
    lines: Vec<String>,
    err: Vec<u8>,
    runs: String,
    receipt: Option<Value>,
}

fn run(native: bool, share: &str, variant: &str, jobs: &str) -> ResultSet {
    batch(native, share, variant, jobs, false)
}

fn batch(native: bool, share: &str, variant: &str, jobs: &str, gate: bool) -> ResultSet {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for folder in ["scripts", "docs", "tests/e2e"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    for script in [
        "scripts/input-key.sh",
        "scripts/e2e.sh",
        "scripts/check.sh",
        "scripts/metrics.sh",
    ] {
        fs::copy(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join(script),
            root.join(script),
        )
        .unwrap();
    }
    fs::write(root.join(".gitignore"), ".metrics/\nruns\nbroken\n").unwrap();
    fs::write(root.join("docs/metrics.md"),"| 1 | A | tests/e2e/us-01-a.sh |\n| 2 | Again | tests/e2e/us-01-a.sh |\n| 3 | B | tests/e2e/us-02-b.sh |\n").unwrap();
    if variant != "empty" {
        for (name,body) in [
            ("01-a","# e2e: weight: 20\necho a >>runs\nif test -f broken; then echo error >&2; exit 42; fi\n"),
            ("02-b","# e2e: serial: isolation\necho b >>runs\n"),
            ("03-c","# e2e: weight: 30 slow\n# npx playwright\nbrowser_story() { :; }\necho c >>runs\ntest -z \"$E2E_SHARD\"\n"),
            ("04-d","echo d >>runs\n")
        ] {
            let body = if gate {
                format!("test -z \"$CHECK_STEPS$RUST_TEST_GROUP$E2E_SHARD\" || exit 44\n{body}")
            } else {
                body.to_owned()
            };
            fs::write(root.join(format!("tests/e2e/us-{name}.sh")),body).unwrap();
        }
    }
    match variant {
        "browser" => fs::write(root.join("tests/e2e/us-03-c.sh"), "npx playwright\n").unwrap(),
        "drift" => fs::write(root.join("tests/e2e/us-04-d.sh"), "touch changed\n").unwrap(),
        "fail" | "coverage" => fs::write(root.join("broken"), "").unwrap(),
        _ => {}
    }
    if variant != "outside" {
        assert!(Command::new("git")
            .current_dir(root)
            .args(["init", "-q"])
            .status()
            .unwrap()
            .success());
        assert!(Command::new("git")
            .current_dir(root)
            .args(["add", "."])
            .status()
            .unwrap()
            .success());
    }
    let coverage = variant == "coverage";
    let mut cmd = if native {
        Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
    } else {
        Command::new("bash")
    };
    if gate {
        cmd.arg(if native {
            "gate-steps"
        } else {
            "scripts/check.sh"
        })
        .env("CHECK_STEPS", "e2e")
        .env("RUST_TEST_GROUP", "xtask");
    } else if coverage {
        if !native {
            cmd.arg("scripts/metrics.sh");
        }
        cmd.arg("capability-coverage");
        fs::create_dir(root.join(".metrics")).unwrap();
        fs::write(
            root.join(".metrics/e2e-results.json"),
            r#"{"key":"stale","results":{"tests/e2e/us-01-a.sh":"ok"}}"#,
        )
        .unwrap();
    } else {
        cmd.arg(if native { "e2e" } else { "scripts/e2e.sh" });
    }
    let out = cmd
        .current_dir(root)
        .env("E2E_SHARD", share)
        .env("E2E_JOBS", jobs)
        .env("HEAVY_RUN_HELD", "1")
        .env("CAREERBREW_NATIVE_TOOLS", "0")
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    if gate {
        let events = fs::read_to_string(root.join(".metrics/events.jsonl")).unwrap();
        let event: Value = serde_json::from_str(&events).unwrap();
        assert_eq!(event["name"], "e2e");
        assert_eq!(event["ok"], out.status.success());
        assert!(event.get("cached").is_none());
    }
    let mut lines: Vec<_> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| {
            {
                if s.starts_with("e2e: ok ") || s.starts_with("e2e: FAIL ") {
                    s.split(" (").next().unwrap()
                } else {
                    s
                }
            }
            .to_owned()
        })
        .collect();
    let mut runs = fs::read_to_string(root.join("runs")).unwrap_or_default();
    if jobs != "1" {
        assert!(runs.ends_with("b\n"));
        let mut order: Vec<_> = runs.lines().collect();
        order.sort();
        runs = order.join(",");
        lines.sort();
    }
    let receipt = fs::read(root.join(".metrics/e2e-results.json"))
        .ok()
        .map(|r| serde_json::from_slice(&r).unwrap());
    ResultSet {
        code: out.status.code(),
        lines,
        err: out.stderr,
        runs,
        receipt,
    }
}

#[test]
fn schedule_and_cache() {
    for variant in [
        "ok", "outside", "drift", "fail", "empty", "browser", "coverage",
    ] {
        let actual = run(true, "", variant, "1");
        assert_eq!(actual, run(false, "", variant, "1"), "{variant}");
        if variant == "ok" {
            assert_eq!(actual.runs, "c\na\nd\nb\n");
            assert!(actual.receipt.is_some());
        }
        if variant == "drift" || variant == "outside" {
            assert!(actual.receipt.is_none());
        }
        if variant == "coverage" {
            assert_eq!(actual.runs, "a\nb\n");
            assert_eq!(actual.code, Some(1));
        }
    }
    assert_eq!(run(true, "", "ok", "2"), run(false, "", "ok", "2"));
}

#[test]
fn weighted_shares() {
    for share in ["1/2", "2/2", "5/5", "2/1", "01/2", "x"] {
        let result = run(true, share, "ok", "1");
        assert!(result.receipt.is_none());
        assert_eq!(result, run(false, share, "ok", "1"), "{share}");
    }
}

#[test]
fn gate_runs_only_selected_shares_and_preserves_failures() {
    for (share, variant) in [
        ("", "ok"),
        ("", "fail"),
        ("", "drift"),
        ("", "empty"),
        ("", "browser"),
        ("1/2", "ok"),
        ("2/2", "ok"),
        ("5/5", "ok"),
        ("2/1", "ok"),
    ] {
        let actual = batch(true, share, variant, "1", true);
        let expected = batch(false, share, variant, "1", true);
        assert_eq!(actual, expected, "{share} {variant}");
        if variant == "ok" && share != "2/1" {
            assert_eq!(actual.code, Some(0));
        } else if variant == "fail" {
            assert_eq!(actual.code, Some(1));
            assert!(String::from_utf8(actual.err)
                .unwrap()
                .contains("story exit status: 42"));
        }
    }
}
