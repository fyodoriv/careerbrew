//! The frozen eval set: the selection rule, grading, and the report.

use careerbrew_voice::{canon_value, frozen, host, http::Fixture, judge::ANSWER_SYSTEM};
use serde_json::{json, Value};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn case(id: &str, skill: &str, should: &str, expect: &str) -> Value {
    json!({"id": id, "skill": skill, "should": should, "input": format!("ask {id}"), "expect": [expect]})
}

fn repo_cases() -> Vec<Value> {
    let mut paths: Vec<_> = fs::read_dir(Path::new(ROOT).join("evals/cases"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    paths.sort();
    paths
        .iter()
        .flat_map(|path| {
            careerbrew_vault::json_yaml::strict_documents(&fs::read_to_string(path).unwrap())
                .unwrap()
        })
        .map(|item| canon_value(&item))
        .filter(Value::is_object)
        .collect()
}

#[test]
fn committed_list_is_the_rule_output() {
    let body = fs::read_to_string(Path::new(ROOT).join("evals/frozen.yaml")).unwrap();
    let file = canon_value(&careerbrew_vault::json_yaml::yaml_read(&body).unwrap());
    let cases = repo_cases();
    for half in frozen::HALVES {
        let kinds: Vec<_> = file[half]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| {
                let case = cases.iter().find(|c| c["id"] == *id);
                let case = case.expect("a frozen case was removed or renamed");
                assert!(frozen::judgeable(case), "{id} needs a later turn now");
                case["should"].as_str().unwrap()
            })
            .collect();
        assert_eq!(kinds.iter().filter(|k| **k == "act").count(), 15, "{half}");
        assert_eq!(kinds.len(), 30, "{half}");
    }
    let picked = frozen::pick(&cases);
    let mut reversed = cases.clone();
    reversed.reverse();
    assert_eq!(picked.cases, frozen::pick(&reversed).cases);
    assert!(picked.left_out.iter().any(|id| id == "work-day-end-of-day"));
    // Cases added later never change the list, so compare only on the same pool.
    if file["pool_sha"] == picked.pool_sha.as_str() {
        assert_eq!(frozen::to_json(&picked), file);
    }
}

#[test]
fn only_a_finished_host_reply_counts() {
    let good = json!({"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn",
        "result":"answer","modelUsage":{"claude-haiku-x":{},"claude-sonnet-x":{}}});
    assert_eq!(
        host::parse(&good.to_string(), "sonnet").unwrap(),
        ("answer".into(), "claude-sonnet-x".into())
    );
    for (key, value) in [
        ("is_error", json!(true)),
        ("subtype", json!("error_max_turns")),
        ("stop_reason", json!("max_tokens")),
    ] {
        let mut bad = good.clone();
        bad[key] = value;
        assert!(host::parse(&bad.to_string(), "sonnet").is_err(), "{key}");
    }
    assert!(host::parse("not json", "sonnet").is_err());
}

fn put(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

#[test]
fn grade_offers_frozen_cases_without_the_judge_then_report_counts_errors() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("repo");
    let scratch = tmp.path();
    put(
        &root.join("config/models.yaml"),
        "routes:\n  - {name: local, provider: ollama, base_url: 'http://127.0.0.1:9/v1', model: synthetic-judge, private_data: true}\njudge: {route: local, frozen_answer_model: sonnet}\n",
    );
    put(&root.join("skills/demo/SKILL.md"), "Synthetic skill.");
    let cases = [
        case("outside-the-list", "demo", "act", "Says so"),
        case("one", "demo", "act", "Says so"),
        case("two", "demo", "refrain", "Holds back"),
    ];
    let body: Vec<_> = cases.iter().map(Value::to_string).collect();
    put(&root.join("evals/cases/demo.yaml"), &body.join("\n---\n"));
    put(
        &root.join("evals/frozen.yaml"),
        "tune: [two]\nheld-out: [one]\n",
    );
    let claude = scratch.join("claude");
    put(
        &claude,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >>\"$(dirname \"$0\")/args\"\nprintf '%s' '{\"subtype\":\"success\",\"is_error\":false,\"result\":\"synthetic answer\",\"modelUsage\":{\"claude-sonnet-synthetic\":{}}}'\n",
    );
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    let labels = scratch.join("labels.jsonl");
    let run = |args: &[&str], judge_url: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_eval-cases"))
            .args(args)
            .env("CAREERBREW_RUST23_REPO", &root)
            .env("CAREERBREW_HOME", scratch.join("private"))
            .env("HOME", scratch)
            .env("EVALS_LABELS", &labels)
            .env("EVALS_CACHE", scratch.join("cache"))
            .env("EVALS_CLAUDE", &claude)
            .env("EVALS_LLM_URL", judge_url)
            .env_remove("EVALS_FROZEN")
            .output()
            .unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap())
    };
    let closed = "http://127.0.0.1:9/v1";

    let (code, shown) = run(&["grade"], closed);
    assert_eq!(code, Some(0), "{shown}");
    assert!(
        shown.starts_with("frozen case 1 of 2\ncase: two "),
        "{shown}"
    );
    assert!(shown.contains("synthetic answer"), "{shown}");
    assert!(
        !shown.contains("verdict") && !shown.contains("synthetic-judge"),
        "{shown}"
    );
    let args = fs::read_to_string(scratch.join("args")).unwrap();
    for flag in [
        "--safe-mode",
        "--strict-mcp-config",
        "sonnet",
        "Synthetic skill.",
    ] {
        assert!(args.contains(flag), "{flag}: {args}");
    }
    assert!(args.contains(ANSWER_SYSTEM.split('.').next().unwrap()));

    let (code, second) = run(&["grade", "pass"], closed);
    assert_eq!(code, Some(0), "{second}");
    assert!(second.contains("recorded pass") && second.contains("frozen case 2 of 2\ncase: one "));
    let (code, last) = run(&["grade", "fail"], closed);
    assert_eq!(code, Some(0), "{last}");
    assert!(last.contains("all 2 frozen cases are labeled"), "{last}");
    assert_eq!(
        run(&["grade", "pass"], closed).0,
        Some(1),
        "nothing on screen"
    );
    let rows = fs::read_to_string(&labels).unwrap();
    assert_eq!(
        rows.matches("\"model\": \"claude-sonnet-synthetic\"")
            .count(),
        2,
        "{rows}"
    );

    let reply = |verdict: &str| {
        let content = json!({"verdict": verdict, "evidence": "fixture"}).to_string();
        let body = json!({"choices":[{"finish_reason":"stop","message":{"content":content}}]});
        (200u16, body.to_string().into_bytes())
    };
    // Offered order is two (labeled pass), one (labeled fail): the judge raises a
    // false alarm on the first and misses the failure on the second.
    let server = Fixture::start(vec![reply("FAIL"), reply("PASS")]).unwrap();
    let (code, page) = run(&["report"], &server.url());
    assert_eq!(code, Some(0), "{page}");
    for part in [
        "Answers: claude-sonnet-synthetic (claude-code)",
        "Judge: synthetic-judge (ollama)",
        "Judged pass: 1 of 2",
        "tune: 0 of 1 agree (0%, 95% range 0% to 79%); missed failures 0 of 0; false alarms 1 of 1; \"always pass\" would be right 1 of 1 (100%)",
        "held-out: 0 of 1 agree",
        "missed failures 1 of 1",
        "| demo | 1 | 2 |",
        "not trusted yet",
    ] {
        assert!(page.contains(part), "{part}: {page}");
    }
    assert!(scratch.join("cache/report.md").is_file());
}
