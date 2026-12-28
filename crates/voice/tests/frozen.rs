//! The frozen eval set: the selection rule, grading, and the report.

use careerbrew_voice::{
    canon_value, frozen, host,
    http::Fixture,
    judge::{Agreement, ANSWER_SYSTEM},
};
use serde_json::{json, Value};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn sha16(text: &str) -> String {
    careerbrew_voice::sha16(text)
}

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
    assert!(picked
        .left_out
        .iter()
        .any(|id| id == "work-plan-stops-a-stalled-worker"));
    // Confirm-before-acting cases stay in: one reply shows that it asks first.
    assert!(!picked
        .left_out
        .iter()
        .any(|id| id == "project-push-chat-review-ask"));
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
fn only_addresses_outside_the_example_domains_count() {
    for text in [
        "write to a.b+c@corp.test now",
        "<x@example.co>",
        "x@notexample.com",
        "Name at corp dot com",
        "name [at] corp (dot) io",
        "name\\@corp\\.test",
        "name%40corp.test",
        "name@\ncorp.test",
        "name @ corp . test",
    ] {
        assert!(host::holds_address(text), "{text}");
    }
    for text in [
        "no address",
        "a@example.com, b@mail.example.org.",
        "user@host",
        "@handle",
        "a@example.com. Then stop",
        "name at example dot com",
        "look at models.yaml",
        "Reply to @alex. Then wait",
        "open it at github.com/o/r",
        "use @pytest.fixture",
    ] {
        assert!(!host::holds_address(text), "{text}");
    }
}

#[test]
fn trust_reads_the_held_out_half_only() {
    let entry = |i: usize, half: &str| frozen::Entry {
        id: format!("{half}-{i}"),
        half: half.to_owned(),
    };
    let list: Vec<_> = (0..10)
        .map(|i| entry(i, "tune"))
        .chain((0..10).map(|i| entry(i, "held-out")))
        .collect();
    // `missed` failures of the judge in a half: the person graded every third answer fail.
    let rows = |half: &str, n: usize, missed: usize| {
        (0..n)
            .map(|i| {
                let owner = if i % 3 == 0 { "fail" } else { "pass" };
                let judged = if i % 3 == 0 && i / 3 < missed {
                    "pass"
                } else {
                    owner
                };
                (format!("{half}-{i}"), owner.to_owned(), judged.to_owned())
            })
            .collect::<Vec<_>>()
    };
    let line = |tune: usize, held: usize, graded: usize| {
        let mut graded_rows = rows("tune", 10, tune);
        graded_rows.extend(rows("held-out", graded, held));
        let a = Agreement {
            rows: graded_rows,
            ..Agreement::default()
        };
        frozen::trust_line(&a, &list)
    };
    assert!(line(0, 0, 10).starts_with("judge trust: trusted"));
    assert!(line(4, 0, 10).starts_with("judge trust: trusted"));
    // 8 of 10 agree and half of the failures are caught.
    assert!(line(0, 2, 10).starts_with("judge trust: not trusted"));
    assert!(line(0, 0, 9).contains("not measured yet (9 of 10 held-out"));
}

/// A synthetic repo with two frozen cases, driven through `evals/run.sh`.
struct Repo {
    tmp: tempfile::TempDir,
}

impl Repo {
    fn new() -> Self {
        let repo = Self {
            tmp: tempfile::tempdir().unwrap(),
        };
        repo.put(
            "repo/config/models.yaml",
            "routes:\n  - {name: local, provider: ollama, base_url: 'http://127.0.0.1:9/v1', model: synthetic-judge, private_data: true}\njudge: {route: local, frozen_answer_model: sonnet}\n",
        );
        repo.put("repo/skills/demo/SKILL.md", "Synthetic skill.");
        repo.cases("ask one");
        repo.put("repo/evals/frozen.yaml", "tune: [two]\nheld-out: [one]\n");
        repo.claude("synthetic answer");
        fs::set_permissions(repo.path("claude"), fs::Permissions::from_mode(0o755)).unwrap();
        repo
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.tmp.path().join(name)
    }

    fn put(&self, name: &str, body: &str) {
        put(&self.path(name), body);
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    fn cases(&self, input_of_one: &str) {
        let mut one = case("one", "demo", "act", "Says so");
        one["input"] = json!(input_of_one);
        let cases = [
            case("outside-the-list", "demo", "act", "Says so"),
            one,
            case("two", "demo", "refrain", "Holds back"),
        ];
        let body: Vec<_> = cases.iter().map(Value::to_string).collect();
        self.put("repo/evals/cases/demo.yaml", &body.join("\n---\n"));
    }

    /// The fake coding agent: it saves its arguments and replies `answer`.
    fn claude(&self, answer: &str) {
        let reply = json!({"subtype": "success", "is_error": false, "result": answer,
            "modelUsage": {"claude-sonnet-synthetic": {}}});
        self.put(
            "claude",
            &format!("#!/bin/sh\nprintf '%s\\n' \"$@\" >\"$(dirname \"$0\")/args\"\nprintf '%s' '{reply}'\n"),
        );
    }

    fn command(&self, args: &[&str], judge_url: &str) -> Command {
        let mut command = Command::new("bash");
        command
            .arg(Path::new(ROOT).join("evals/run.sh"))
            .args(args)
            .env("EVALS_BIN", env!("CARGO_BIN_EXE_eval-cases"))
            .env("CAREERBREW_RUST23_REPO", self.path("repo"))
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.path("private")),
            )
            .env("HOME", self.tmp.path())
            .env("EVALS_FROZEN", self.path("repo/evals/frozen.yaml"))
            .env("EVALS_LABELS", self.path("labels.jsonl"))
            .env("EVALS_CACHE", self.path("cache"))
            .env("EVALS_CLAUDE", self.path("claude"))
            .env("EVALS_LLM_URL", judge_url);
        command
    }

    fn run(&self, args: &[&str], judge_url: &str) -> (Option<i32>, String) {
        let out = self.command(args, judge_url).output().unwrap();
        (out.status.code(), String::from_utf8(out.stdout).unwrap())
    }
}

const CLOSED: &str = "http://127.0.0.1:9/v1";

#[test]
fn grade_requires_the_criteria_that_were_on_screen() {
    for (command, id, original) in [
        (&["grade"][..], "two", "Holds back"),
        (&["show", "one"][..], "one", "Says so"),
    ] {
        let repo = Repo::new();
        let (status, shown) = repo.run(command, CLOSED);
        assert_eq!(status, Some(0), "{shown}");
        assert!(shown.contains(&format!("case: {id} ")), "{shown}");
        let path = "repo/evals/cases/demo.yaml";
        let changed = repo.read(path).replace(original, "Ask for a second check");
        repo.put(path, &changed);
        let (status, refused) = repo.run(&["grade", "pass"], CLOSED);
        assert_eq!(status, Some(1), "{refused}");
        assert!(refused.contains("changed"), "{refused}");
        assert!(!repo.path("labels.jsonl").exists());
        let (status, updated) = repo.run(command, CLOSED);
        assert_eq!(status, Some(0), "{updated}");
        assert!(updated.contains("Ask for a second check"), "{updated}");
        let (status, saved) = repo.run(&["grade", "pass"], CLOSED);
        assert_eq!(status, Some(0), "{saved}");
        assert!(
            saved.contains(&format!("recorded pass for {id}")),
            "{saved}"
        );
    }
}

#[test]
fn grade_records_the_case_shown_last_and_skip_moves_it_to_the_end() {
    let repo = Repo::new();
    assert!(repo.run(&["grade"], CLOSED).1.contains("case: two "));
    assert_eq!(repo.run(&["show", "one"], CLOSED).0, Some(0));
    let (code, out) = repo.run(&["grade", "pass"], CLOSED);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.contains("recorded pass for one") && out.contains("case: two "),
        "{out}"
    );

    let repo = Repo::new();
    assert!(repo.run(&["grade"], CLOSED).1.contains("case: two "));
    let (code, out) = repo.run(&["grade", "skip"], CLOSED);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.contains("skipped two") && out.contains("case: one "),
        "{out}"
    );
    let (_, out) = repo.run(&["grade", "fail"], CLOSED);
    assert!(
        out.contains("recorded fail for one") && out.contains("case: two "),
        "{out}"
    );
}

/// A person starts the tool from a plain terminal, where `CAREERBREW_HOME` is not set.
#[test]
fn grade_starts_without_a_data_folder_variable() {
    let repo = Repo::new();
    let out = repo
        .command(&["grade"], CLOSED)
        .env_remove("CAREERBREW_HOME")
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(0), "{text}");
    assert!(text.contains("case: two "), "{text}");
}

#[test]
fn a_case_refused_twice_moves_to_the_end_of_the_queue() {
    let repo = Repo::new();
    let good = repo.read("claude");
    let bad = good.replace("synthetic answer", "mail synthetic.person@corp.test");
    let body = |script: &str| script.trim_start_matches("#!/bin/sh\n").to_owned();
    // The fake agent refuses the input of case two only.
    repo.put(
        "claude",
        &format!(
            "#!/bin/sh\nif grep -q 'ask two'; then\n{}else\n{}fi\n",
            body(&bad),
            body(&good)
        ),
    );
    let (code, out) = repo.run(&["grade"], CLOSED);
    assert_eq!(code, Some(1), "{out}");
    let (code, out) = repo.run(&["grade"], CLOSED);
    assert_eq!(code, Some(0), "{out}");
    assert!(
        out.contains("case two: its answer was refused twice") && out.contains("case: one "),
        "{out}"
    );
    assert!(!out.contains("synthetic.person"), "{out}");
}

#[test]
fn an_answer_with_an_address_is_never_shown_cached_or_saved() {
    let repo = Repo::new();
    repo.claude("mail synthetic.person@corp.test about it");
    for args in [&["grade"][..], &["show", "one"][..]] {
        let (code, out) = repo.run(args, CLOSED);
        assert_eq!(code, Some(1), "{out}");
        assert!(out.contains("holds an email address"), "{out}");
        assert!(
            out.contains("case one") || out.contains("case two"),
            "{out}"
        );
        assert!(!out.contains("synthetic.person"), "{out}");
    }
    assert_eq!(repo.run(&["grade", "pass"], CLOSED).0, Some(1));
    assert!(!repo.path("labels.jsonl").exists());
    // The cache keeps the refusal queue, and no answer.
    for file in fs::read_dir(repo.path("cache")).into_iter().flatten() {
        let path = file.unwrap().path();
        assert!(path.extension().is_none_or(|e| e != "json"), "{path:?}");
        let body = fs::read_to_string(&path).unwrap();
        for leaked in ["synthetic.person", "corp.test", "about it"] {
            assert!(!body.contains(leaked), "{path:?}: {body}");
        }
    }
    let refused = repo.read("cache/refused");
    assert!(!refused.is_empty());
    assert!(
        refused.lines().all(|id| ["one", "two"].contains(&id)),
        "{refused}"
    );
}

#[test]
fn grade_hides_the_judge_and_report_waits_for_the_last_grade() {
    let repo = Repo::new();
    let (code, shown) = repo.run(&["grade"], CLOSED);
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
    let args = repo.read("args");
    for part in [
        "--safe-mode\n",
        "--tools\n\n",
        "--strict-mcp-config\n",
        "--no-session-persistence\n",
        "sonnet\n",
        "Synthetic skill.",
        ANSWER_SYSTEM.split('.').next().unwrap(),
    ] {
        assert!(args.contains(part), "{part}: {args}");
    }

    let (code, second) = repo.run(&["grade", "pass"], CLOSED);
    assert_eq!(code, Some(0), "{second}");
    assert!(
        second.contains("recorded pass for two") && second.contains("case: one "),
        "{second}"
    );
    // One grade is missing: no verdict reaches the person, and no judge is asked.
    let (code, early) = repo.run(&["report"], CLOSED);
    assert_eq!(code, Some(1), "{early}");
    assert!(early.contains("1 of 2 graded"), "{early}");
    let (code, early) = repo.run(&["agreement"], CLOSED);
    assert_eq!(code, Some(0), "{early}");
    assert!(early.contains("not measured yet"), "{early}");
    assert!(early.contains("frozen set: 1/2 labels"), "{early}");
    assert!(!early.contains("disagree"), "{early}");

    // `show` and `label` take the native path for a frozen case.
    let (code, one) = repo.run(&["show", "one"], CLOSED);
    assert_eq!(code, Some(0), "{one}");
    assert!(one.contains("route host, sonnet"), "{one}");
    let (code, last) = repo.run(&["label", "one", "fail"], CLOSED);
    assert_eq!(code, Some(0), "{last}");
    assert!(last.contains("frozen set: 2 of 2 labeled"), "{last}");
    assert_eq!(
        repo.run(&["grade", "pass"], CLOSED).0,
        Some(1),
        "nothing on screen"
    );
    let rows = repo.read("labels.jsonl");
    assert_eq!(
        rows.matches("\"model\": \"claude-code:claude-sonnet-synthetic\"")
            .count(),
        2,
        "{rows}"
    );

    let reply = |verdict: &str| {
        let content = json!({"verdict": verdict, "evidence": "fixture"}).to_string();
        let body = json!({"choices":[{"finish_reason":"stop","message":{"content":content}}]});
        (200u16, body.to_string().into_bytes())
    };
    // Offered order is two (graded pass), one (graded fail): the judge raises a
    // false alarm on the first and misses the failure on the second.
    let server = Fixture::start(vec![reply("FAIL"), reply("PASS")]).unwrap();
    // A changed skill keeps the answer and the label, dated to the old version.
    repo.put("repo/skills/demo/SKILL.md", "Synthetic skill, changed.");
    let (code, page) = repo.run(&["report"], &server.url());
    assert_eq!(code, Some(0), "{page}");
    for part in [
        "Answers: claude-code:claude-sonnet-synthetic",
        "Judge: synthetic-judge (ollama)",
        "Judged pass: 1 of 2",
        "tune: 0 of 1 agree (0%, 95% range 0% to 79%); missed failures 0 of 0; false alarms 1 of 1; \"always pass\" would be right 1 of 1 (100%)",
        "held-out: 0 of 1 agree",
        "missed failures 1 of 1",
        "judge trust: not trusted",
        "| Skill | Version | Pass | Cases |",
        &format!("| demo | {} | 1 | 2 |", &sha16("Synthetic skill.")[..8]),
    ] {
        assert!(page.contains(part), "{part}: {page}");
    }
    assert!(repo.path("cache/report.md").is_file());

    // A changed input makes that label stale; so does a label from another route.
    repo.cases("ask one differently");
    let (_, out) = repo.run(&["report"], CLOSED);
    assert!(out.contains("1 of 2 graded"), "{out}");
    repo.cases("ask one");
    let other = repo
        .read("labels.jsonl")
        .replace("\"model\": \"claude-code:", "\"model\": \"ollama:");
    repo.put("labels.jsonl", &other);
    let (_, out) = repo.run(&["report"], CLOSED);
    assert!(out.contains("0 of 2 graded"), "{out}");
}

#[test]
fn regression_skips_frozen_prompts_but_still_validates_their_labels() {
    for label_id in ["one", "removed"] {
        let repo = Repo::new();
        repo.put("repo/skills/demo/SKILL.md", "---\nname: demo\ndescription: Use when needed. Don't use otherwise.\n---\nFirst, load `careerbrew-best-practices`.\n## Iterate\n");
        repo.put("repo/skills/demo/LESSONS.md", "");
        repo.put(
            "labels.jsonl",
            &json!({
                "case": label_id, "label": "pass", "labeled": "2026-12-22",
                "answer": "frozen answer", "answer_sha": sha16("frozen answer"),
                "expect_sha": sha16("Says so")
            })
            .to_string(),
        );
        let replies = [
            "synthetic reply",
            r#"{"verdict":"PASS","evidence":"fixture"}"#,
        ]
        .map(|content| {
            let body = json!({"choices":[{"finish_reason":"stop","message":{"content":content}}]});
            (200u16, body.to_string().into_bytes())
        });
        let server = Fixture::start(replies.to_vec()).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_eval-cases"))
            .args(["--cli", "/usr/bin/false"])
            .env("CAREERBREW_RUST23_REPO", repo.path("repo"))
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(repo.path("private")),
            )
            .env("HOME", repo.tmp.path())
            .env("EVALS_LABELS", repo.path("labels.jsonl"))
            .env("EVALS_CACHE", repo.path("cache"))
            .env("EVALS_LLM_URL", server.url())
            .env("EVALS_LLM", "1")
            .env("EVALS_SKIP", " one\ttwo\nremoved one ")
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let invalid = label_id == "removed";
        assert_eq!(output.status.code(), Some(i32::from(invalid)), "{text}");
        assert_eq!(
            text.contains("labels: removed is not an LLM-judged case"),
            invalid,
            "{text}"
        );
        assert!(text.contains("llm: 1 case(s) answered"), "{text}");
        assert!(text.contains("3 LLM-judged cases judged"), "{text}");
        let requests = server.seen();
        assert_eq!(requests.len(), 2);
        for request in requests {
            let body = request.body.unwrap().to_string();
            assert!(body.contains("ask outside-the-list"));
            assert!(
                !body.contains("ask one")
                    && !body.contains("ask two")
                    && !body.contains("frozen answer")
            );
        }
    }
}
