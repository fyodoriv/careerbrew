//! Native checks for report fields and the dashboard that consumes them.
use std::{fs, os::unix::fs::symlink, path::Path, process::Command};

use careerbrew_reports::repo_health;
use regex::Regex;
use serde_json::{json, Value};

const DOCS: &str = "{\"ts\":\"2026-10-25T02:00:00Z\",\"event\":\"check.step\",\"name\":\"docs\",\"seconds\":1,\"ok\":true}\n";
const UNIT: &str = "{\"ts\":\"2026-10-25T14:00:00Z\",\"event\":\"check.step\",\"name\":\"unit\",\"seconds\":1,\"ok\":true}\n";
const NONFINITE: &str = "{\"ts\":\"2026-10-25T14:01:00Z\",\"event\":\"check.step\",\"name\":\"docs\",\"seconds\":1e999,\"ok\":false}\n";

#[test]
fn repo_health_validates_rows_and_writes_only_public_dashboard_fields() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let data = root.join("data");
    let repo = root.join("repo");
    fs::create_dir(&data).unwrap();
    fs::write(data.join(".plaintext"), "").unwrap();
    fs::write(data.join("settings.yaml"), "timezone: America/Toronto\n").unwrap();
    let reports = data.join("out/reports");
    fs::create_dir_all(&reports).unwrap();
    fs::write(
        reports.join("repo-checkup-20261025-090000.json"),
        r#"{"run":"repo-checkup","status":"blocked","at":"2026-10-25T09:00:00-04:00","seq":1,"done":[],"blockers":[{"id":"gate","label":"synthetic detail","why":"why synthetic detail"}],"next":[{"id":"pr-12","label":"PR synthetic detail"},{"id":"health-1","label":"Health"}]}"#,
    ).unwrap();
    fs::create_dir_all(repo.join("scripts")).unwrap();
    fs::create_dir(repo.join(".metrics")).unwrap();
    fs::write(
        repo.join("scripts/check.sh"),
        "step docs true\nstep unit true\n",
    )
    .unwrap();
    let events = repo.join(".metrics/events.jsonl");
    fs::write(&events, format!("{DOCS}{UNIT}{NONFINITE}")).unwrap();
    // This binary has one test and every command is restricted to its fixture.
    std::env::set_var("HOME", root);
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&data),
    );
    std::env::set_var("CAREERBREW_REPO_DIR", &repo);
    std::env::set_var("CAREERBREW_NOW", "2026-10-25T12:00:00-04:00");
    std::env::set_var("DO_NOT_TRACK", "1");

    let payload = repo_health::collect(28).unwrap();
    assert_eq!(payload["daily"][0]["day"], "2026-10-24");
    assert_eq!(payload["daily"][0]["gate_runs"], 1);
    assert_eq!(payload["daily"][1]["day"], "2026-10-25");
    assert_eq!(payload["daily"][1]["gate_runs"], 0);
    assert_eq!(payload["summary"]["gate_runs"], 1);
    assert_eq!(payload["summary"]["step_runs"], 2);
    assert_eq!(payload["summary"]["failed_steps"], 0);
    assert_eq!(payload["daily"][1]["step_runs"], 1);
    let docs = payload["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["step"] == "docs")
        .unwrap();
    assert_eq!(docs["runs"], 1);
    assert_eq!(docs["failed"], 0);
    assert_eq!(docs["seconds_avg"].as_f64(), Some(1.0));
    let summary = &payload["summary"];
    assert_eq!(summary["checkup_at"], "2026-10-25T09:00:00-04:00");
    assert_eq!(summary["checkup_status"], "blocked");
    assert_eq!(summary["checkup_blockers"], 1);
    assert_eq!(summary["checkup_next"], 2);
    assert_eq!(summary["open_prs"], 1);
    assert!(!payload.to_string().contains("synthetic detail"));
    for (pointer, replacement) in [
        ("/summary/checkup_status", json!("use a private name")),
        ("/summary/checkup_status", json!("sample-slug")),
        ("/summary/checkup_at", json!("sample-slug")),
        ("/summary/checkup_at", json!("2026-10-25T09:00:00\n")),
        ("/summary/gate_runs", json!(true)),
        ("/summary/gate_runs", json!(-1)),
        ("/summary/gate_runs", serde_json::from_str("1e999").unwrap()),
        (
            "/summary/failure_rate",
            serde_json::from_str("1e999").unwrap(),
        ),
        ("/steps/0/step", json!("sample-slug")),
        ("/steps/0/step", json!("2026-10-25")),
        ("/steps/0/runs", json!([1])),
        ("/daily/0/day", json!("sample-slug")),
        ("/daily/0/day", json!("2026-10-25\n")),
        ("/daily/0/day", json!("2026-13-45")),
        ("/version", json!("1sample-slug")),
        ("/generated_at", json!("unit")),
    ] {
        let mut changed = payload.clone();
        *changed.pointer_mut(pointer).unwrap() = replacement;
        assert!(
            repo_health::validate(&changed).is_err(),
            "{pointer}: {changed}"
        );
    }
    for pointer in ["", "/daily/0"] {
        let mut changed = payload.clone();
        changed.pointer_mut(pointer).unwrap()["extra"] = json!(1);
        assert!(
            repo_health::validate(&changed).is_err(),
            "{pointer}: {changed}"
        );
    }

    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .args(args)
            .output()
            .unwrap()
    };
    let out = root.join("export");
    fs::create_dir(&out).unwrap();
    let protected = data.join("note.md");
    fs::write(&protected, "synthetic note\n").unwrap();
    let summary_path = out.join("summary.json");
    symlink(&protected, &summary_path).unwrap();
    let ran = cli(&["report", "public", "--out", out.to_str().unwrap()]);
    assert_eq!(ran.status.code(), Some(0), "{ran:?}");
    assert_eq!(fs::read_to_string(&protected).unwrap(), "synthetic note\n");
    assert!(!fs::symlink_metadata(&summary_path).unwrap().is_symlink());
    let exported: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    let row = &exported["rows"][0];
    assert_eq!(row["gate_runs"], 1);
    assert_eq!(row["step_runs"], 2);
    assert_eq!(row["failed_steps"], 0);
    let terms = data.join("sensitive-terms.txt");
    fs::write(&terms, "unit\n").unwrap();
    let withheld = root.join("withheld");
    let ran = cli(&["report", "public", "--out", withheld.to_str().unwrap()]);
    assert_eq!(ran.status.code(), Some(1), "{ran:?}");
    assert!(
        String::from_utf8_lossy(&ran.stdout).contains("sensitive terms"),
        "{ran:?}"
    );
    assert!(!withheld.exists());
    fs::remove_file(terms).unwrap();
    for (dest, reason) in [
        (data.join("out"), "outside"),
        (protected.join("rows"), "refused"),
    ] {
        let ran = cli(&["report", "public", "--out", dest.to_str().unwrap()]);
        assert_eq!(ran.status.code(), Some(1), "{ran:?}");
        assert!(
            String::from_utf8_lossy(&ran.stdout).contains(reason),
            "{ran:?}"
        );
        assert!(!dest.join("summary.json").exists());
    }
    let key = "checkup_artifact_url";
    let valid = "https://claude.ai/artifact/QqYYpXSomqh4NTps23YWog";
    assert!(cli(&["config", "set", key, valid]).status.success());
    for invalid in [
        "https://example.com/artifact/abcdefgh",
        "claude.ai/artifact/abcdefgh",
        "https://claude.ai/artifact/../x",
    ] {
        let ran = cli(&["config", "set", key, invalid]);
        assert!(
            ran.status
                .code()
                .is_some_and(|code| code != 0 && code != 64),
            "{ran:?}"
        );
        let setting = fs::read_to_string(data.join("settings.yaml")).unwrap();
        assert!(setting.contains(valid));
    }
    dashboard(&out);
    open_pr_total(&data);
}

/// The saved total wins: the list of next steps is cut when it is long (#3345).
fn open_pr_total(data: &Path) {
    let next: Vec<Value> = (1..=11)
        .map(|n| json!({"id": format!("pr-{n}")}))
        .chain([json!({"id": "more"})])
        .collect();
    let path = data.join("out/reports/repo-checkup-20261025-100000.json");
    for (saved, shown) in [
        (json!(13), 13),
        (json!(0), 0),
        (Value::Null, 11),
        (json!(-1), 11),
        (json!(13.5), 11),
        (json!("13"), 11),
        (json!(true), 11),
    ] {
        let summary = json!({
            "run": "repo-checkup", "status": "blocked", "at": "2026-10-25T10:00:00-04:00",
            "seq": 2, "next": next, "counts": {"open_prs": saved},
        });
        fs::write(&path, summary.to_string()).unwrap();
        let payload = repo_health::collect(28).unwrap();
        assert_eq!(payload["summary"]["open_prs"], shown, "saved total {saved}");
    }
}

fn dashboard(out: &Path) {
    let template = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/repo-health-dashboard");
    let page = fs::read_to_string(template.join("index.html")).unwrap();
    let spec: Value =
        serde_json::from_slice(&fs::read(template.join("datasets.json")).unwrap()).unwrap();
    let datasets = spec["datasets"].as_object().unwrap();
    assert_eq!(datasets.len(), 3);
    let checks = [
        ("summary", r#"data-source="summary"\s+data-field="([^"]+)""#),
        ("steps", r#"<th data-field="([^"]+)""#),
    ];
    let read = |name: &str| {
        assert_eq!(datasets[name]["file"], format!("{name}.json"));
        serde_json::from_slice::<Value>(&fs::read(out.join(format!("{name}.json"))).unwrap())
            .unwrap()
    };
    for (name, pattern) in checks {
        let exported = read(name);
        for captures in Regex::new(pattern).unwrap().captures_iter(&page) {
            let column = &captures[1];
            assert!(
                exported["rows"][0].get(column).is_some(),
                "missing {name}.{column}"
            );
        }
    }
    let daily = read("daily");
    assert!(daily["rows"][0].get("day").is_some());
    let exports = [read("summary"), read("steps"), daily];
    for matched in Regex::new(r"\br\.(\w+)").unwrap().captures_iter(&page) {
        let field = &matched[1];
        assert!(
            field == "rate"
                || exports
                    .iter()
                    .any(|dataset| dataset["rows"][0].get(field).is_some()),
            "missing {field}"
        );
    }
    let calc = Regex::new(r#"dash\.calc\("([^"]+)""#).unwrap();
    let calculated: Vec<_> = calc
        .captures_iter(&page)
        .map(|matched| matched.get(1).unwrap().as_str())
        .collect();
    for matched in Regex::new(r#"data-source="([^"]+)""#)
        .unwrap()
        .captures_iter(&page)
    {
        for source in matched[1].split_whitespace() {
            assert!(
                datasets.contains_key(source) || calculated.contains(&source),
                "missing {source}"
            );
        }
    }
    assert!(!page.contains("innerHTML = r") && !page.contains(".html("));
}
