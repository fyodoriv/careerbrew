//! US-66 grading and #423 path checks. Each child gets a fresh synthetic repo.
use careerbrew_voice::{
    http::Fixture,
    judge::{self, Judge, Label, Verdict},
    models::{Transport, TransportError},
    Error,
};
use serde_json::{json, Value};
use std::{
    cell::RefCell,
    fs,
    os::unix::fs::{symlink, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
    rc::Rc,
};

const MODEL: &str = "fixture-judge:1b";
const LOCAL: &str = "http://localhost:11434/v1";
const MARKER: &str = "synthetic-private-canary";

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

// Re-exec just the named test so neither the test runner nor other cases
// inherit its config, clock, labels, cache or protected root.
fn isolated(name: &str, url: Option<&str>, check: impl FnOnce(&Path)) {
    if std::env::var("EVAL_TEST_CHILD").as_deref() == Ok(name) {
        let root = std::env::current_dir().unwrap();
        assert_eq!(
            std::env::var_os("CAREERBREW_HOME").unwrap(),
            root.join("protected")
        );
        assert_eq!(std::env::var_os("HOME").unwrap(), root);
        check(&root);
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    put(&root.join("config/models.yaml"), &format!(
        "routes:\n  - name: local\n    provider: ollama\n    base_url: {LOCAL}\n    model: {MODEL}\n    private_data: true\njudge:\n  route: local\n  answer_route: local\n"
    ));
    for folder in ["protected/work", "evals/cases", "skills/start-session"] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    let mut cmd = Command::new(std::env::current_exe().unwrap());
    cmd.args(["--exact", name, "--nocapture"])
        .current_dir(&root)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &root)
        .env("EVAL_TEST_CHILD", name)
        .env("CAREERBREW_RUST23_REPO", &root)
        .env("CAREERBREW_HOME", root.join("protected"))
        .env("CAREERBREW_NOW", "2026-10-22T10:00")
        .env("EVALS_LLM", "0")
        .env("EVALS_LABELS", root.join("labels.jsonl"))
        .env("EVALS_CACHE", root.join("cache"));
    if let Some(url) = url {
        cmd.env("EVALS_LLM_URL", url);
    }
    let output = cmd.output().unwrap();
    assert!(
        output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{output:?}"
    );
}

fn sample(id: &str) -> Value {
    json!({"id":id,"skill":"start-session","suite":"regression","should":"act",
        "input":format!("synthetic request {id}"),"expect":["Proposes a next step"]})
}

fn examples() -> Vec<Value> {
    let mut act = sample("s-act");
    act["input"] = json!("start careerbrew");
    act["expect"] = json!(["Runs review first", "Proposes exactly one next step"]);
    let mut refrain = sample("s-refrain");
    refrain["should"] = json!("refrain");
    refrain["input"] = json!("what is 2 + 2?");
    refrain["expect"] = json!(["Answers directly"]);
    vec![
        act,
        refrain,
        json!({"id":"cli-init","cli":["init"],"expect_regex":"created"}),
    ]
}

#[derive(Default, Clone)]
struct Fake(Rc<RefCell<Vec<(Value, String)>>>);

impl Transport for Fake {
    fn call(&mut self, payload: &Value, url: &str) -> Result<Value, TransportError> {
        self.0.borrow_mut().push((payload.clone(), url.to_owned()));
        let prompt = payload["messages"].as_array().unwrap().last().unwrap()["content"]
            .as_str()
            .unwrap();
        if let Some((_, criterion)) = prompt.split_once("Criterion:") {
            let verdict = if criterion
                .split('\n')
                .next()
                .unwrap()
                .contains("exactly one")
            {
                "FAIL"
            } else {
                "PASS"
            };
            Ok(json!(
                json!({"verdict":verdict,"evidence":"fake judge"}).to_string()
            ))
        } else {
            Ok(json!("<think>plan the reply</think>I would run `careerbrew review` and propose one next step."))
        }
    }
}
impl Fake {
    fn judge(&self) -> Judge {
        Judge::from_config(Some(Box::new(self.clone())), None).unwrap()
    }
}

fn label_all(j: &mut Judge, cases: &[Value], passed: usize) -> Vec<Label> {
    for (i, c) in cases.iter().enumerate() {
        let answer = j.answer(c).unwrap();
        judge::add_label(c, &answer, if i < passed { "pass" } else { "fail" }, None).unwrap();
    }
    let (labels, errors) = judge::read_labels(None, None).unwrap();
    assert!(errors.is_empty());
    labels
}

#[test]
fn verdicts_ignore_thinking_and_require_every_criterion() {
    for (text, verdict, evidence) in [
        (r#"{"verdict":"pass","evidence":"It runs review."}"#, "PASS","It runs review."),
        ("<think>maybe PASS</think>```json\n{\"verdict\":\"FAIL\",\"evidence\":\"no step\"}\n```","FAIL","no step"),
        ("<think>this would PASS</think>looks fine to me","UNKNOWN","the judge gave no verdict"),
    ] {
        assert_eq!(judge::parse_verdict(text).unwrap(),Verdict::new(verdict,evidence));
    }
    assert_eq!(
        judge::parse_verdict("Verdict: UNKNOWN, the answer is cut off")
            .unwrap()
            .verdict,
        "UNKNOWN"
    );
    for (values, expected) in [
        (&["PASS", "PASS"][..], "pass"),
        (&["PASS", "FAIL", "UNKNOWN"], "fail"),
        (&["PASS", "UNKNOWN"], "unknown"),
        (&[], "unknown"),
    ] {
        let votes = values
            .iter()
            .map(|s| Verdict::new(s, ""))
            .collect::<Vec<_>>();
        assert_eq!(judge::case_verdict(&votes), expected);
    }
}

#[test]
fn local_calls_cache_only_the_synthetic_cases() {
    isolated("local_calls_cache_only_the_synthetic_cases", None, |root| {
        let markers = ["CANARY-PERSON-7Q", "CANARY-EMPLOYER-3X", "PROJECTZEBRA"];
        put(
            &root.join("protected/profile.yaml"),
            &format!("name: {}\n", markers.join(" ")),
        );
        let fake = Fake::default();
        let cases = examples();
        let (lines, fails) = judge::run(&cases, &mut fake.judge(), &[], &mut |_| {}).unwrap();
        assert!(fails.is_empty());
        assert!(
            lines[0].starts_with("llm: 2 case(s) answered on route local")
                && lines[0].contains("1 pass, 1 fail, 0 unknown")
        );
        assert!(lines
            .iter()
            .any(|s| s
                == "  s-act: judged fail (criterion 2: FAIL, fake judge) [judge not trusted yet]"));
        assert!(lines
            .last()
            .unwrap()
            .starts_with("decision: COLLECT: 0/20 labels"));
        let mut again = fake.judge();
        judge::run(&cases, &mut again, &[], &mut |_| {}).unwrap();
        assert_eq!(again.calls, 0);
        let labels = label_all(&mut again, &cases[..2], 1);
        judge::run(&cases[..2], &mut again, &labels, &mut |_| {}).unwrap();
        let sent = fake.0.borrow();
        assert_eq!(sent.len(), 5);
        assert_eq!(sent[0].0["temperature"], 0);
        assert_eq!(sent[0].0["max_tokens"], judge::ANSWER_TOKENS);
        assert_eq!(sent[0].0["reasoning_effort"], "none");
        let mut grades = 0;
        for (payload, url) in sent.iter() {
            assert_eq!(url, &format!("{LOCAL}/chat/completions"));
            let prompt = payload["messages"].as_array().unwrap().last().unwrap()["content"]
                .as_str()
                .unwrap();
            if prompt.contains("Criterion:") {
                grades += 1;
                assert_eq!(prompt.matches("Criterion:").count(), 1);
                assert!(!prompt.contains("<think>"));
            }
        }
        assert_eq!(grades, 3);
        let saved = fs::read_to_string(judge::labels_path()).unwrap();
        for marker in markers {
            assert!(!json!(*sent).to_string().contains(marker) && !saved.contains(marker));
        }
    });
}

#[test]
fn trust_needs_twenty_current_labels_and_only_blocks_regressions() {
    isolated(
        "trust_needs_twenty_current_labels_and_only_blocks_regressions",
        None,
        |_| {
            let mut j = Fake::default().judge();
            let mut cases = (0..20)
                .map(|i| sample(&format!("c{i:02}")))
                .collect::<Vec<_>>();
            let few = label_all(&mut j, &cases[..3], 3);
            let a = judge::agreement(&mut j, &few, &cases).unwrap();
            assert_eq!(a.rate(), 1.0);
            assert!(!a.trusted() && a.decision().starts_with("COLLECT: 3/20 labels"));
            for (count, percent, decision, trusted) in [
                (17, 85, "KEEP", true),
                (15, 75, "CALIBRATE", false),
                (13, 65, "PIVOT", false),
            ] {
                let labels = label_all(&mut j, &cases, count);
                let a = judge::agreement(&mut j, &labels, &cases).unwrap();
                assert_eq!((a.n(), a.agree(), a.trusted()), (20, count, trusted));
                let lines = judge::agreement_lines(&a, &j);
                assert_eq!(lines[0],format!("judge agreement: {count}/20 labels agree ({percent}%) on route local ({MODEL})"));
                assert!(lines
                    .iter()
                    .any(|s| s == "  disagree  c19: owner fail, judge pass"));
                assert!(lines
                    .last()
                    .unwrap()
                    .starts_with(&format!("decision: {decision}")));
            }
            let labels = label_all(&mut j, &cases, 20);
            for suite in ["regression", "capability"] {
                let mut case = sample(&format!("bad-{suite}"));
                case["suite"] = json!(suite);
                case["expect"] = json!(["Proposes exactly one step"]);
                cases.push(case);
            }
            let (lines, failed) = judge::run(&cases, &mut j, &labels, &mut |_| {}).unwrap();
            assert_eq!(
                failed,
                ["bad-regression: judged fail (criterion 1: FAIL, fake judge)"]
            );
            assert!(lines
                .iter()
                .any(|s| s == "  bad-capability: judged fail (criterion 1: FAIL, fake judge)"));
            assert!(lines.last().unwrap().starts_with("decision: KEEP"));
            assert!(judge::run(&cases, &mut j, &labels[..19], &mut |_| {})
                .unwrap()
                .1
                .is_empty());
        },
    );
}

#[test]
fn show_tracks_which_answer_was_labeled() {
    isolated("show_tracks_which_answer_was_labeled", None, |_| {
        let mut j = Fake::default().judge();
        let cases = examples();
        let c = &cases[0];
        let answer = j.answer(c).unwrap();
        let text = judge::show_text(c, &answer, &j, &[], &cases).unwrap();
        for expected in [
            "case: s-act (skill start-session, should act, suite regression)",
            "  2. Proposes exactly one next step",
            "I would run `careerbrew review`",
            "label it: evals/run.sh label s-act pass   (or fail)",
            "labels: 0/20",
        ] {
            assert!(text.contains(expected), "{text}");
        }
        assert!(!text.contains("<think>"));
        assert_eq!(judge::next_unlabeled(&[], &cases).as_ref(), Some(c));
        judge::add_label(c, &j.cached_answer(c).unwrap().unwrap(), "pass", None).unwrap();
        let (rows, errors) = judge::read_labels(None, None).unwrap();
        assert!(errors.is_empty());
        assert!(judge::show_text(c, &answer, &j, &rows, &cases)
            .unwrap()
            .contains("your label: pass (2026-10-22)"));
        assert_eq!(
            judge::next_unlabeled(&rows, &cases).as_ref(),
            Some(&cases[1])
        );
    });
}

#[test]
fn edited_answers_invalid_rows_and_changed_criteria() {
    isolated(
        "edited_answers_invalid_rows_and_changed_criteria",
        None,
        |_| {
            let mut j = Fake::default().judge();
            let mut case = sample("s-one");
            let answer = j.answer(&case).unwrap();
            let path = judge::labels_path();
            for lab in ["pass", "fail"] {
                assert_eq!(judge::add_label(&case, &answer, lab, None).unwrap(), 1);
            }
            let row: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(
                row,
                json!({"answer":answer,"answer_sha":judge::digest(&answer),"case":"s-one",
            "expect_sha":judge::expect_digest(&case),"label":"fail","labeled":"2026-10-22"})
            );
            let mut edited = row.clone();
            edited["answer"] = json!(format!("{answer} (edited)"));
            put(&path, &format!("{edited}\n"));
            let (rows, errors) = judge::read_labels(None, None).unwrap();
            assert!(rows.is_empty());
            assert_eq!(errors,["labels.jsonl line 1 (s-one): the answer changed after it was labeled; label it again: `evals/run.sh show s-one`"]);
            assert_eq!(
                judge::read_labels(None, Some("s-one")).unwrap(),
                (vec![], vec![])
            );
            assert_eq!(judge::add_label(&case, &answer, "pass", None).unwrap(), 1);
            let mut updated = row.clone();
            updated["label"] = json!("pass");
            let (rows, errors) = judge::read_labels(None, None).unwrap();
            assert_eq!(json!(rows), json!([updated]));
            assert!(errors.is_empty());
            let broken = format!("{{not json\n{row}\n");
            put(&path, &broken);
            let error = judge::add_label(&case, &answer, "pass", None).unwrap_err();
            assert_eq!(error.class, "ValueError");
            assert!(error
                .message
                .contains("first: labels.jsonl line 1: not JSON"));
            assert_eq!(fs::read_to_string(&path).unwrap(), broken);
            let mut invalid = row.clone();
            invalid["label"] = json!("maybe");
            put(&path, &format!("{row}\n{{not json\n{invalid}\n"));
            let (rows, errors) = judge::read_labels(None, None).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(
                errors,
                [
                    "labels.jsonl line 2: not JSON",
                    "labels.jsonl line 3 (s-one): label must be pass or fail"
                ]
            );
            assert_eq!(
                judge::check_labels(
                    &[rows[0].clone(), rows[0].clone()],
                    std::slice::from_ref(&case)
                ),
                ["labels: s-one is labeled twice; keep one line"]
            );
            assert_eq!(
                judge::check_labels(&rows, &[]),
                ["labels: s-one is not an LLM-judged case in evals/cases/ (renamed or removed?)"]
            );
            case["expect"] = json!(["Proposes a different step"]);
            let changed = std::slice::from_ref(&case);
            let a = judge::agreement(&mut j, &rows, changed).unwrap();
            assert_eq!(a.n(), 0);
            assert_eq!(a.stale, ["s-one"]);
            assert_eq!(judge::next_unlabeled(&rows, changed).as_ref(), Some(&case));
        },
    );
}

#[test]
fn route_errors_name_the_fix() {
    struct Broken(TransportError);
    impl Transport for Broken {
        fn call(&mut self, _: &Value, _: &str) -> Result<Value, TransportError> {
            Err(self.0.clone())
        }
    }
    isolated("route_errors_name_the_fix", None, |_| {
        for (error, fix) in [
            (
                TransportError::Url {
                    reason: "Connection refused".into(),
                    timeout: false,
                },
                format!("nothing answers at {LOCAL}"),
            ),
            (
                TransportError::Http(404, "not found".into()),
                format!("`ollama pull {MODEL}`, or name a model you have"),
            ),
            (
                TransportError::Url {
                    reason: "timed out".into(),
                    timeout: true,
                },
                format!("no reply from {LOCAL} within 300 s"),
            ),
            (
                TransportError::Key("choices".into()),
                "not an OpenAI-style chat completion".into(),
            ),
        ] {
            let mut j = Judge::from_config(Some(Box::new(Broken(error))), None).unwrap();
            let err = judge::run(&examples(), &mut j, &[], &mut |_| {}).unwrap_err();
            assert_eq!(err.class, "LLMError");
            assert!(
                err.message.contains("route local") && err.message.contains(&fix),
                "{err:?}"
            );
        }
    });
}

#[test]
fn local_override_moves_both_routes() {
    isolated(
        "local_override_moves_both_routes",
        Some("http://127.0.0.1:9999/v1"),
        |_| {
            let fake = Fake::default();
            judge::run(&examples()[..1], &mut fake.judge(), &[], &mut |_| {}).unwrap();
            assert_eq!(fake.0.borrow().len(), 3);
            assert!(fake
                .0
                .borrow()
                .iter()
                .all(|(_, url)| url == "http://127.0.0.1:9999/v1/chat/completions"));
        },
    );
}

#[test]
fn remote_override_is_refused() {
    isolated(
        "remote_override_is_refused",
        Some("https://judge.example.com/v1"),
        |_| {
            let err = Judge::from_config(Some(Box::new(Fake::default())), None)
                .err()
                .unwrap();
            assert!(err.message.contains("must be on this machine"));
        },
    );
}

fn refused(error: Error, reason: &str) {
    assert_eq!(error.class, "LLMError");
    assert!(
        error.message.contains(reason) && !error.message.contains(MARKER),
        "{error:?}"
    );
}

fn cli(args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_eval-cases"));
    cmd.args(args).env("EVALS_LLM_URL", "http://127.0.0.1:9/v1");
    cmd
}

fn rejects(cmd: &mut Command, reason: &str) {
    let out = cmd.output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("FAIL  ") && text.contains(reason), "{text}");
    assert!(!text.contains(MARKER) && !String::from_utf8_lossy(&out.stderr).contains(MARKER));
}

#[test]
fn skill_names_and_repository_root_are_checked() {
    isolated(
        "skill_names_and_repository_root_are_checked",
        None,
        |root| {
            for name in [
                "../work",
                "/synthetic/absolute",
                "nested/name",
                "nested\\name",
                "..",
                "",
            ] {
                refused(
                    judge::answer_messages(&json!({"skill":name,"input":"synthetic"})).unwrap_err(),
                    "single skill name",
                );
            }
            assert_eq!(judge::skill_text("missing").unwrap(), "");
            put(&root.join("skills/start-session/SKILL.md"), MARKER);
            put(
                &root.join("evals/cases/case.yaml"),
                &sample("synthetic").to_string(),
            );
            rejects(cli(&["show"]).env("CAREERBREW_HOME", root), "data root");
        },
    );
}

#[test]
fn case_and_skill_links_stay_within_their_designated_folders() {
    isolated(
        "case_and_skill_links_stay_within_their_designated_folders",
        None,
        |root| {
            let case = sample("synthetic");
            let fake = Fake::default();
            let cases = root.join("evals/cases");
            let skills = root.join("skills/start-session");
            let file = cases.join("case.yaml");
            let skill = skills.join("SKILL.md");
            for (target, reason) in [
                ("protected/work/source", "data root"),
                ("external", "repository folder"),
            ] {
                let target = root.join(target);
                put(&target, MARKER);
                symlink(&target, &file).unwrap();
                for args in [&["--list"][..], &["--cli", "/usr/bin/false"], &["show"]] {
                    rejects(&mut cli(args), reason);
                }
                fs::remove_file(&file).unwrap();
                symlink(&target, &skill).unwrap();
                refused(judge::answer_messages(&case).unwrap_err(), reason);
                refused(fake.judge().answer(&case).unwrap_err(), reason);
                rejects(&mut cli(&["--cli", "/usr/bin/false"]), reason);
                assert!(fake.0.borrow().is_empty() && !judge::cache_dir().exists());
                assert_eq!(fs::read_to_string(target).unwrap(), MARKER);
                fs::remove_file(&skill).unwrap();
            }
            put(&cases.join("source.txt"), &case.to_string());
            put(&skills.join("source.txt"), "synthetic skill");
            symlink("source.txt", &file).unwrap();
            symlink("source.txt", &skill).unwrap();
            let out = cli(&["--list"]).output().unwrap();
            assert!(out.status.success(), "{out:?}");
            assert_eq!(
                serde_json::from_slice::<Value>(&out.stdout).unwrap(),
                json!([case])
            );
            let msg = judge::answer_messages(&case).unwrap();
            assert!(msg[0]["content"]
                .as_str()
                .unwrap()
                .contains("synthetic skill"));

            for dir in [&cases, &skills] {
                let other = root.join("alternative");
                fs::rename(dir, &other).unwrap();
                symlink(&other, dir).unwrap();
                if dir == &cases {
                    rejects(&mut cli(&["--list"]), "repository folder");
                } else {
                    refused(
                        judge::skill_text("start-session").unwrap_err(),
                        "repository folder",
                    );
                }
                fs::remove_file(dir).unwrap();
                fs::rename(other, dir).unwrap();
            }
        },
    );
}

#[test]
fn changed_final_entries_fail_closed_before_reading() {
    isolated(
        "changed_final_entries_fail_closed_before_reading",
        None,
        |root| {
            for (path, destination) in [
                ("evals/cases/case.yaml", "external"),
                ("skills/start-session/SKILL.md", "external"),
                ("skills/start-session/SKILL.md", "protected/work/skill"),
                ("outside.json", "protected/work/labels.jsonl"),
            ] {
                let source = root.join(path);
                let other = root.join(destination);
                put(&source, "synthetic original");
                put(&other, MARKER);
                let resolved = judge::source_path(&source, source.parent().unwrap()).unwrap();
                fs::remove_file(&source).unwrap();
                symlink(&other, &source).unwrap();
                refused(judge::read_resolved(&resolved).unwrap_err(), "changed");
                assert_eq!(fs::read_to_string(other).unwrap(), MARKER);
                fs::remove_file(source).unwrap();
            }
        },
    );
}

#[test]
fn command_requires_the_whole_telemetry_consent_paragraph() {
    let text = include_str!("../../../skills/careerbrew-work-day/parts/app.md");
    let reduced = text
        .lines()
        .filter(|line| !line.starts_with("Usage counts:"))
        .collect::<Vec<_>>()
        .join("\n");
    let normalized = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    for instruction in [
        "run `careerbrew telemetry status`",
        "Never answer the consent question for them",
        "run `telemetry on` only after they say yes",
        "typed by the owner with `careerbrew secret set`, never in chat",
    ] {
        assert!(normalized(text).contains(instruction));
        assert!(!normalized(&reduced).contains(instruction));
    }
}

#[test]
fn protected_label_locations_and_empty_roots_are_refused() {
    isolated(
        "protected_label_locations_and_empty_roots_are_refused",
        None,
        |root| {
            let protected = root.join("protected");
            for folder in [
                "work",
                "out",
                "logs",
                "plugins",
                ".edit",
                "learn/demo/replay/123",
            ] {
                let target = protected.join(folder).join("labels.jsonl");
                if folder.starts_with("learn/") {
                    put(&protected.join(folder).join(".git/HEAD"), "synthetic");
                }
                refused(
                    judge::add_label(
                        &sample("synthetic"),
                        "synthetic answer",
                        "pass",
                        Some(&target),
                    )
                    .unwrap_err(),
                    "data root",
                );
                assert!(!target.exists());
                put(&target, MARKER);
                refused(
                    judge::read_labels(Some(&target), None).unwrap_err(),
                    "data root",
                );
                assert_eq!(fs::read_to_string(target).unwrap(), MARKER);
            }
            let target = protected.join("work/labels.jsonl");
            let link = root.join("labels-link");
            symlink(&target, &link).unwrap();
            for labels in [&target, &link] {
                for encryption in ["on", "off"] {
                    for args in [
                        &["show"][..],
                        &["label", "synthetic", "pass"],
                        &["agreement"],
                        &["--cli", "/usr/bin/false"],
                    ] {
                        rejects(
                            cli(args)
                                .env("EVALS_LABELS", labels)
                                .env("CAREERBREW_ENCRYPT", encryption),
                            "data root",
                        );
                    }
                }
            }
            assert_eq!(fs::read_to_string(target).unwrap(), MARKER);
            rejects(
                cli(&["--list"]).env("CAREERBREW_HOME", ""),
                "safely resolve",
            );
        },
    );
}

#[test]
fn protected_cache_is_rejected_before_any_transport() {
    isolated(
        "protected_cache_is_rejected_before_any_transport",
        None,
        |root| {
            let case = sample("synthetic");
            put(&root.join("evals/cases/case.yaml"), &case.to_string());
            let cache = root.join("protected/work/cache");
            let fake = Fake::default();
            let mut j = fake.judge();
            j.cache = cache.clone();
            refused(j.answer(&case).unwrap_err(), "data root");
            let server = Fixture::start(Vec::<(u16, Vec<u8>)>::new()).unwrap();
            rejects(
                cli(&["show", "synthetic"])
                    .env("EVALS_CACHE", &cache)
                    .env("EVALS_LLM_URL", server.url()),
                "data root",
            );
            assert!(server.seen().is_empty() && fake.0.borrow().is_empty() && !cache.exists());

            // Obtain the real cache key from a successful external write.
            j.cache = root.join("external-cache");
            let answer = j.answer(&case).unwrap();
            assert_eq!(answer, j.answer(&case).unwrap());
            assert_eq!(fake.0.borrow().len(), 1);
            let label = root.join("external-labels.jsonl");
            judge::add_label(&case, &answer, "pass", Some(&label)).unwrap();
            let (rows, problems) = judge::read_labels(Some(&label), None).unwrap();
            assert!(problems.is_empty());
            assert_eq!(rows[0]["answer"], answer);
            let entry = fs::read_dir(&j.cache)
                .unwrap()
                .next()
                .unwrap()
                .unwrap()
                .path();
            fs::remove_file(&entry).unwrap();
            let secret = root.join("protected/work/secret.json");
            let sentinel = json!({"text":MARKER}).to_string();
            put(&secret, &sentinel);
            symlink(&secret, entry).unwrap();
            refused(j.answer(&case).unwrap_err(), "data root");
            assert_eq!(fake.0.borrow().len(), 1);
            assert_eq!(fs::read_to_string(secret).unwrap(), sentinel);
        },
    );
}

#[test]
fn cache_link_changed_during_grading_cannot_redirect_a_write() {
    struct Swap {
        link: PathBuf,
        target: PathBuf,
    }
    impl Transport for Swap {
        fn call(&mut self, _: &Value, _: &str) -> Result<Value, TransportError> {
            fs::remove_file(&self.link).unwrap();
            symlink(&self.target, &self.link).unwrap();
            Ok(json!("synthetic reply"))
        }
    }
    isolated(
        "cache_link_changed_during_grading_cannot_redirect_a_write",
        None,
        |root| {
            let target = root.join("protected/work");
            let link = root.join("cache-link");
            let outside = root.join("outside");
            fs::create_dir(&outside).unwrap();
            symlink(&outside, &link).unwrap();
            let swap = Swap {
                link: link.clone(),
                target: target.clone(),
            };
            let mut j = Judge::from_config(Some(Box::new(swap)), Some(link.clone())).unwrap();
            refused(j.answer(&sample("synthetic")).unwrap_err(), "data root");
            assert_eq!(fs::read_link(link).unwrap(), target);
            assert!(fs::read_dir(target).unwrap().next().is_none());
        },
    );
}

#[test]
fn cli_settings_are_scoped_to_the_case_even_after_failure() {
    isolated(
        "cli_settings_are_scoped_to_the_case_even_after_failure",
        None,
        |root| {
            let labels = root.join("protected/work/labels.jsonl");
            put(&labels, MARKER);
            let stub = root.join("stub");
            let seen = root.join("seen");
            let path = root.join("evals/cases/example.yaml");
            put(&root.join("skills/start-session/SKILL.md"),
                "---\nname: start-session\ndescription: Use when testing. Don't use elsewhere.\n---\nFirst, load `careerbrew-best-practices`.\n## Iterate\n");
            put(&root.join("skills/start-session/LESSONS.md"), "synthetic");
            put(
                &root.join("evals/cases/refrain.yaml"),
                &examples()[1].to_string(),
            );
            let mut case = json!({"id":"synthetic","skill":"start-session","should":"act",
            "cli":["fixture"],"expect_regex":"ok","env":{"SYNTHETIC_KEEP":"during","SYNTHETIC_ABSENT":"during"}});
            put(&path, &case.to_string());
            let run = || {
                let mut command = cli(&["--cli", stub.to_str().unwrap()]);
                command
                    .env("SYNTHETIC_KEEP", "before")
                    .env_remove("SYNTHETIC_ABSENT");
                command
            };
            for finish in ["echo ok", "exit 7", "kill -TERM $$"] {
                put(
                    &stub,
                    &format!(
                        r#"#!/bin/sh
set -eu
test "$1" = fixture
printf '%s\n' "$SYNTHETIC_KEEP" "$SYNTHETIC_ABSENT" "$CAREERBREW_HOME" > seen
{finish}
"#
                    ),
                );
                fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
                let before = std::env::vars_os().collect::<std::collections::BTreeMap<_, _>>();
                let out = run().output().unwrap();
                assert_eq!(
                    out.status.code(),
                    Some(i32::from(finish != "echo ok")),
                    "{out:?}"
                );
                let text = String::from_utf8(out.stdout).unwrap();
                match finish {
                    "echo ok" => assert!(!text.contains("output did not match")),
                    "exit 7" => assert!(text.contains("output did not match")),
                    _ => assert!(text.contains("native CLI unavailable")),
                }
                let actual = fs::read_to_string(&seen).unwrap();
                let lines = actual.lines().collect::<Vec<_>>();
                assert_eq!(&lines[..2], ["during", "during"]);
                let scratch = Path::new(lines[2]);
                assert_ne!(scratch, root.join("protected"));
                assert!(!scratch.parent().unwrap().exists());
                assert_eq!(before, std::env::vars_os().collect());
                fs::remove_file(&seen).unwrap();
                // A protected labels file stops the run before case diagnostics are printed.
                rejects(run().env("EVALS_LABELS", &labels), "data root");
                assert_eq!(fs::read_to_string(&labels).unwrap(), MARKER);
                fs::remove_file(&seen).unwrap();
            }
            for suffix in [
                "HOME",
                "EVENTS",
                "LLM",
                "KEY_FILE",
                "BACKUP_DIRS",
                "PAIR_KEY_FILE",
            ] {
                case["env"] = json!({(format!("CAREERBREW_{suffix}")):"blocked"});
                put(&path, &case.to_string());
                rejects(&mut run(), "cannot override synthetic safety settings");
                assert!(!seen.exists());
            }
        },
    );
}
