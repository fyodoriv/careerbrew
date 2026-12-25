//! Failed child runs name their cause, and the shipped course stays usable.
//! The child is a shell stand-in, so no learner code runs.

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
        stderr.contains("agents-course holds something else"),
        "{stderr}"
    );
    assert_eq!(
        git(&["config", "remote.origin.url"]),
        "https://example.com/mine.git"
    );
    assert_eq!(std::fs::read_dir(&course).unwrap().count(), 1);
}
