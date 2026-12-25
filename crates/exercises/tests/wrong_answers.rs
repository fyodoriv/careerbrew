//! Failed child runs name their cause, and the shipped course stays usable.
//! The child is a shell stand-in, so no learner code runs.

mod common;

use careerbrew_exercises::{catalog, decide, runner};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

const CANARY: &str = "CANARY-PERSON-7Q";
const LINEAR: &str = r#"[{"n":20000,"ms":14.6},{"n":63246,"ms":60.0},{"n":200000,"ms":380.0}]"#;
const QUADRATIC: &str = r#"[{"n":2000,"ms":10.0},{"n":6325,"ms":100.0},{"n":20000,"ms":1000.0}]"#;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Passes the four tests, then does `scale` for the scaling run.
fn stand_in(scale: &str) -> runner::Language {
    let ok = r#"{"results":[{"i":0,"ok":true},{"i":1,"ok":true},{"i":2,"ok":true},{"i":3,"ok":true}],"scale":[]}"#;
    let script = format!(
        "case \"$(cat)\" in *'\"scale\":null'*) echo '{ok}';; *) echo {CANARY} >&2; {scale};; esac"
    );
    runner::Language {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script],
    }
}

fn say(scale: &str) -> String {
    format!(r#"echo '{{"results":[],"scale":{scale}}}'"#)
}

fn exercise() -> Value {
    json!({
        "id": "diagnostic-fixture", "order": 1, "pattern": "arrays and hashing",
        "difficulty": "easy", "title": "Synthetic", "statement": "Synthetic",
        "function": "solve", "signature": "solve(n)",
        "tests": vec![json!({"args": [1], "expected": 1}); 4],
        "solution": "def solve(n):\n    return n\n", "hints": ["one", "two"],
        "lesson": "Synthetic",
        "scale": {"generator": "synthetic", "sizes": [2, 4], "expected": "O(n)"},
    })
}

#[test]
fn each_failed_scaling_run_has_its_own_diagnostic() {
    let ex = exercise();
    let error_row = say(r#"[{"n":2,"error":"synthetic"}]"#);
    let failed = |code: &str| format!("{error_row}; {code}");
    for (scale, category, exit_code, signal) in [
        ("kill -9 $$".to_owned(), "signal_exit", None, Some(9)),
        ("kill -24 $$".to_owned(), "signal_exit", None, Some(24)),
        ("exit 17".to_owned(), "nonzero_exit", Some(17), None),
        ("exit 152".to_owned(), "nonzero_exit", Some(152), None),
        (failed("kill -9 $$"), "signal_exit", None, Some(9)),
        (failed("exit 17"), "nonzero_exit", Some(17), None),
        (format!("echo {CANARY}"), "malformed_result", Some(0), None),
        (":".to_owned(), "malformed_result", Some(0), None),
        ("echo '[]'".to_owned(), "malformed_result", Some(0), None),
        ("echo 42".to_owned(), "malformed_result", Some(0), None),
        (
            format!("echo {CANARY}; kill -9 $$"),
            "malformed_result",
            None,
            Some(9),
        ),
        (error_row.clone(), "scale_error", Some(0), None),
        (say(QUADRATIC), "complexity_rejected", Some(0), None),
    ] {
        let language = stand_in(&scale);
        let out = runner::run(&language, &ex, "synthetic", true).unwrap();
        let diagnostic = &out["diagnostic"];
        assert_eq!(
            *diagnostic,
            json!({
                "category": category, "stage": "scale",
                "exit_code": exit_code, "signal": signal,
                "wall_seconds": decide::SCALE_WALL_SECONDS,
                "cpu_seconds": decide::SCALE_CPU_SECONDS,
                "memory_bytes": decide::MEMORY_BYTES,
            }),
            "{scale}"
        );
        let problems = runner::validate(&language, &ex).unwrap();
        assert_eq!(problems.len(), 1, "{scale}: {problems:?}");
        assert!(problems[0].contains(category), "{problems:?}");
        assert!(!format!("{diagnostic}{problems:?}").contains(CANARY));
        if category == "signal_exit" {
            let said = &problems[0];
            assert!(
                !said.contains("CPU time limit") && !said.contains("OOM"),
                "{said}"
            );
        }
        if category == "complexity_rejected" {
            assert!(problems[0].contains("growth n^2.0") && problems[0].contains("O(n)"));
        }
    }
    // A fast enough run passes, and a diagnostic the child claims is dropped.
    let claimed = format!(
        r#"echo '{{"results":[],"scale":{LINEAR},"diagnostic":{{"category":"{CANARY}"}}}}'"#
    );
    let language = stand_in(&claimed);
    let out = runner::run(&language, &ex, "synthetic", true).unwrap();
    assert_eq!(out.get("diagnostic"), None);
    assert!(runner::validate(&language, &ex).unwrap().is_empty());

    // The wall limit, on one child with a one second limit.
    let language = runner::Language {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), "exec sleep 30".into()],
    };
    let payload = json!({"scale": {"sizes": [2]}});
    let out = runner::child(&language, &payload, Some(1), None).unwrap();
    assert_eq!(out["diagnostic"]["category"], "wall_timeout");
    assert_eq!(out["diagnostic"]["signal"], Value::Null);
    assert_eq!(out["diagnostic"]["exit_code"], Value::Null);
}

#[test]
fn shipped_exercises_have_unique_ids_and_orders_and_https_guides() {
    let rows = catalog::load(&root().join("knowledge/exercises")).unwrap();
    let ids = rows.iter().map(|ex| ex["id"].as_str().unwrap());
    assert_eq!(ids.collect::<BTreeSet<_>>().len(), rows.len());
    let orders = rows.iter().map(|ex| ex["order"].as_i64().unwrap());
    assert_eq!(orders.collect::<BTreeSet<_>>().len(), rows.len());
    for row in &rows {
        assert!(decide::structure(row).unwrap().is_empty(), "{}", row["id"]);
    }
    let mut bad = exercise();
    bad["guides"] = json!([{"title": "Synthetic", "url": "javascript:alert(1)"}]);
    let problems = decide::structure(&bad).unwrap();
    assert!(
        problems.iter().any(|p| p.contains("https://")),
        "{problems:?}"
    );
}

#[test]
fn the_course_script_never_changes_a_folder_it_did_not_make() {
    let temp = tempfile::tempdir().unwrap();
    let course = temp.path().canonicalize().unwrap().join("course");
    // The first guide's name, on the reader's own repository.
    let mine = course.join("agents-course");
    std::fs::create_dir_all(&mine).unwrap();
    // No `GIT_*` variable and no real home: git must see only this folder.
    let isolated = |program: &str| {
        let mut command = Command::new(program);
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("GIT_") {
                command.env_remove(name);
            }
        }
        command
            .env("HOME", temp.path())
            .env("XDG_CONFIG_HOME", temp.path())
            .env("GIT_CONFIG_NOSYSTEM", "1");
        command
    };
    let git = |args: &[&str]| {
        let out = isolated("git")
            .arg("-C")
            .arg(&mine)
            .args(args)
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-q"]);
    git(&["remote", "add", "origin", "https://example.com/mine.git"]);
    let done = isolated("bash")
        .arg(root().join("knowledge/curricula/ai-engineering/start.sh"))
        .arg(&course)
        .env("GIT_ALLOW_PROTOCOL", "file") // No network in a test.
        .output()
        .unwrap();
    assert!(!done.status.success());
    let stderr = String::from_utf8_lossy(&done.stderr);
    assert!(
        stderr.contains(&format!("{} holds something else", mine.display())),
        "{stderr}"
    );
    assert_eq!(
        git(&["config", "remote.origin.url"]),
        "https://example.com/mine.git"
    );
    assert_eq!(std::fs::read_dir(&course).unwrap().count(), 1);
}

fn practice() -> runner::Language {
    runner::PythonPractice {
        interpreter: common::interpreter(),
    }
    .language()
    .unwrap()
}

#[test]
fn a_child_that_fails_keeps_its_answer_and_names_its_exit() {
    let ex = exercise();
    // A good result beside a failed exit stays the verdict; the exit is named.
    for (code, exit_code, signal) in [("exit 17", Some(17), None), ("kill -9 $$", None, Some(9))] {
        let claimed = format!(
            r#"echo '{{"results":[],"scale":{LINEAR},"diagnostic":{{"category":"{CANARY}","exit_code":0}}}}'; {code}"#
        );
        let language = stand_in(&claimed);
        let out = runner::run(&language, &ex, "synthetic", true).unwrap();
        let rows = out["scale"].as_array().unwrap();
        let verdict = decide::complexity(ex.get("scale"), rows).unwrap();
        assert_eq!(verdict["ok"], true, "{code}");
        assert!(runner::validate(&language, &ex).unwrap().is_empty());
        assert_eq!(out["diagnostic"]["exit_code"], json!(exit_code), "{code}");
        assert_eq!(out["diagnostic"]["signal"], json!(signal), "{code}");
        assert!(!out["diagnostic"].to_string().contains(CANARY), "{code}");
    }
    // `null` is no result, and a silent exit still tells the learner why.
    let out = runner::run(&stand_in("echo null"), &ex, "synthetic", true).unwrap();
    assert_eq!(out["diagnostic"]["category"], "malformed_result");
    for scale in ["exit 17", "exit 152"] {
        let out = runner::run(&stand_in(scale), &ex, "synthetic", true).unwrap();
        assert_eq!(out["scale"][0]["error"], "too slow", "{scale}");
        let reason = out["scale"][0]["reason"].as_str().unwrap();
        assert!(!reason.is_empty(), "{scale}");
    }
}

#[test]
fn a_generator_or_an_answer_that_raises_is_a_scale_error() {
    let language = practice();
    for role in ["make", "target"] {
        let mut ex = exercise();
        ex["scale"]["generator"] = json!("def make(n):\n    return [n]\n");
        if role == "make" {
            ex["scale"]["generator"] =
                json!(format!("def make(n):\n    raise ValueError('{CANARY}')\n"));
        } else {
            ex["solution"] = json!(format!(
                "def solve(n):\n    if n > 1: raise ValueError('{CANARY}')\n    return n\n"
            ));
        }
        let code = ex["solution"].as_str().unwrap();
        let out = runner::run(&language, &ex, code, true).unwrap();
        let diagnostic = &out["diagnostic"];
        assert_eq!(diagnostic["category"], "scale_error", "{role}: {out}");
        assert_eq!(diagnostic["exit_code"], 0, "{role}");
        assert_eq!(diagnostic["stage"], "scale", "{role}");
        assert_eq!(diagnostic["signal"], Value::Null, "{role}");
        let problems = runner::validate(&language, &ex).unwrap();
        assert_eq!(problems.len(), 1, "{role}: {problems:?}");
        assert!(problems[0].contains("scale_error"), "{problems:?}");
        assert!(!format!("{diagnostic}{problems:?}").contains(CANARY));
    }
}

/// The 52 exercises of the AI engineering track.
fn ai_exercises() -> Vec<Value> {
    catalog::load(&root().join("knowledge/exercises"))
        .unwrap()
        .into_iter()
        .filter(|row| (201..=252).contains(&row["order"].as_i64().unwrap()))
        .collect()
}

/// Runs `check` on every row, eight at a time, and keeps what it returns.
fn each_at_once(rows: &[Value], check: impl Fn(&Value) -> Vec<String> + Sync) -> Vec<String> {
    let queue = std::sync::Mutex::new(rows.iter());
    let found = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| loop {
                let Some(row) = queue.lock().unwrap().next() else {
                    break;
                };
                let problems = check(row);
                found.lock().unwrap().extend(problems);
            });
        }
    });
    found.into_inner().unwrap()
}

#[test]
fn every_ai_exercise_passes_the_content_check() {
    let language = practice();
    let rows = ai_exercises();
    assert_eq!(rows.len(), 52);
    let problems = each_at_once(&rows, |ex| {
        let found = runner::validate(&language, ex).unwrap();
        found.iter().map(|p| format!("{}: {p}", ex["id"])).collect()
    });
    assert_eq!(problems, Vec::<String>::new());
}

#[test]
fn no_ai_exercise_accepts_an_empty_or_a_constant_answer() {
    let language = practice();
    let rows = ai_exercises();
    let passes = |ex: &Value, code: &str| {
        let graded = runner::run(&language, ex, code, false).unwrap();
        let results = graded["results"].as_array().cloned().unwrap_or_default();
        let error = graded.get("error").and_then(Value::as_str);
        error.is_none_or(str::is_empty)
            && !results.is_empty()
            && results.iter().all(|r| r["ok"] == true)
    };
    let solution = rows[0]["solution"].as_str().unwrap();
    assert!(passes(&rows[0], solution), "the check can say yes");
    // A class exercise has no single answer to repeat.
    let single = |ex: &Value| ex["tests"][0].get("ops").is_none();
    let functions = rows.iter().filter(|ex| single(ex)).count();
    assert_eq!((rows.len(), functions), (52, 49));
    let accepted = each_at_once(&rows, |ex| {
        let signature = ex["signature"].as_str().unwrap();
        let mut answers = vec![format!("{signature}\n    pass\n")];
        if single(ex) {
            answers.push(format!(
                "def {}(*args, **kwargs):\n    return {}\n",
                ex["function"].as_str().unwrap(),
                careerbrew_exercises::reference::repr(&ex["tests"][0]["expected"]),
            ));
        }
        answers
            .iter()
            .filter(|code| passes(ex, code))
            .map(|code| format!("{}: {code}", ex["id"]))
            .collect()
    });
    assert_eq!(accepted, Vec::<String>::new());
}

/// Words of a job hunt. The course is also read at work.
fn job_hunt(text: &str) -> Vec<String> {
    let words = regex::Regex::new(
        r"(?i)\b(interview(?:ed|ing|ers?)?s?|recruiters?|hiring|résumés?|job\s+(?:search|hunt|offer)s?|linkedin|applicants?)\b",
    )
    .unwrap();
    let found = words.find_iter(text);
    found.map(|m| m.as_str().to_owned()).collect()
}

/// The job-hunt words of every text below `value`, source fields aside.
fn words(value: &Value, cards: bool, field: &str, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                if !["url", "cites", "repo", "source"].contains(&key.as_str()) {
                    words(child, cards, key, found);
                }
            }
        }
        Value::Array(rows) => {
            for child in rows {
                words(child, cards, field, found);
            }
        }
        Value::String(text) if cards && field == "explanation" => {
            // Every card explanation has this heading.
            let heading = regex::Regex::new(r"(?m)^## In the interview[ \t]*$").unwrap();
            found.extend(job_hunt(&heading.replace_all(text, "")));
        }
        Value::String(text) => found.extend(job_hunt(text)),
        _ => {}
    }
}

fn knowledge(name: &str) -> Value {
    catalog::read(&root().join("knowledge").join(name)).unwrap()
}

#[test]
fn the_ai_course_does_not_talk_about_a_job_hunt() {
    let in_value = |value: Value, cards: bool| {
        let mut found = Vec::new();
        words(&value, cards, "", &mut found);
        found
    };
    let asked = "Interviewers ask in an interview about a job search on LinkedIn.";
    assert!(!job_hunt(asked).is_empty());
    assert!(job_hunt("Resume the run for each candidate.").is_empty());
    assert_eq!(job_hunt("Plan your job\nhunt"), ["job\nhunt"]);
    let said = json!({"explanation": "Ask about ## In the interview today."});
    assert_eq!(in_value(said, true), ["interview"]);
    let answer = json!({"answer": "## In the interview"});
    assert_eq!(in_value(answer, true), ["interview"]);
    let rubric = json!({"rubric": {"explanation": "## In the interview"}});
    assert_eq!(in_value(rubric, false), ["interview"]);
    let heading = json!({"explanation": "Text.\n## In the interview\nMore."});
    assert!(in_value(heading, true).is_empty());

    let topics = knowledge("topics.yaml");
    let drills: Vec<Value> = topics["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| {
            let id = item["id"].as_str().unwrap();
            ["ai-sd-", "ai-debug-", "ai-deep-"]
                .iter()
                .any(|p| id.starts_with(p))
        })
        .cloned()
        .collect();
    assert!(!drills.is_empty());
    let concepts = knowledge("curricula/ai-engineering/concepts.yaml");
    let mut texts = vec![
        ("cards".to_owned(), knowledge("cards/ai-engineering.yaml")),
        ("concepts".to_owned(), concepts),
    ];
    let rubrics: BTreeSet<&str> = drills.iter().filter_map(|d| d["rubric"].as_str()).collect();
    for rubric in rubrics {
        let file = format!("rubrics/{rubric}.yaml");
        texts.push((rubric.to_owned(), knowledge(&file)));
    }
    texts.push(("drills".to_owned(), Value::Array(drills.clone())));
    for exercise in ai_exercises() {
        texts.push((exercise["id"].to_string(), exercise));
    }
    let said: Vec<_> = texts
        .into_iter()
        .filter_map(|(name, text)| {
            let found = in_value(text, name == "cards");
            (!found.is_empty()).then_some((name, found))
        })
        .collect();
    assert_eq!(said, Vec::new());
}

#[test]
fn each_agent_platform_topic_has_a_concept_with_a_source_from_the_library() {
    let course = knowledge("curricula/ai-engineering/concepts.yaml");
    let library = knowledge("curricula/ai-engineering/guides.yaml");
    let guides: BTreeSet<&str> = library["guides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["name"].as_str().unwrap())
        .collect();
    for topic in ["mcp server", "agent memory", "llm gateway", "cloud ai"] {
        let found: Vec<&Value> = course["concepts"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|concept| {
                let mut text = concept["title"].as_str().unwrap().to_owned();
                for question in concept["questions"].as_array().unwrap() {
                    for key in ["prompt", "answer"] {
                        text.push(' ');
                        text.push_str(question[key].as_str().unwrap());
                    }
                }
                text.to_lowercase().contains(topic)
            })
            .collect();
        assert!(!found.is_empty(), "{topic}");
        for concept in found {
            let cites = concept["cites"].as_array().unwrap();
            assert!(!cites.is_empty(), "{topic}");
            for cite in cites {
                let name = cite
                    .as_str()
                    .unwrap()
                    .strip_prefix("repo:")
                    .and_then(|rest| rest.split('/').next());
                assert!(name.is_some_and(|n| guides.contains(n)), "{topic}: {cite}");
            }
        }
    }
}
