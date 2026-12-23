//! #1382: the model guard on the Python side. These cases start live Python,
//! so this file holds no recorded answers: a suite with them runs without it.
mod common;
#[path = "common/model.rs"]
mod model;
use common::*;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::Ordering;

/// Prints the route that answered: `fallback` when none did.
const ASK: &str = "from careerbrew import models\n\
    print(models.complete('synthetic', 'personal', lambda: '')[1])";

fn ask(home: &Home, flags: &[&str]) -> String {
    let mut cmd = Command::new(repo().join(".venv/bin/python"));
    base(&mut cmd, home);
    let done = cmd.args(flags).args(["-c", ASK]).output().unwrap();
    assert!(done.status.success(), "{done:?}");
    String::from_utf8(done.stdout).unwrap().trim().to_owned()
}

/// A server the case does not declare is not reached. Without the guard, or
/// with a start that ignores `PYTHONPATH`, the server counts the request.
#[test]
fn python_cannot_reach_an_undeclared_model_server() {
    let (port, asked) = model::fake_reply(serde_json::json!({
        "choices": [{"message": {"role": "assistant", "content": "Synthetic."}}]
    }));
    let mut home = prepare_setup(&Setup {
        id: "model-guard-python",
        cli: &[],
        files: &[(".plaintext", "")],
    });
    model::model_repo(&mut home, port, true);
    let declared = home.env.clone();
    let mut requests = 0;
    // No flags, and the isolation flags the step tests give their Python.
    for flags in [&[][..], &["-P", "-s", "-B"][..]] {
        home.env.clone_from(&declared);
        assert_eq!(ask(&home, flags), "local", "{flags:?}");
        requests += 1;
        assert_eq!(asked.load(Ordering::SeqCst), requests, "{flags:?}");
        home.env.retain(|(key, _)| key != MODEL_SERVERS);
        assert_eq!(ask(&home, flags), "fallback", "{flags:?}");
        assert_eq!(asked.load(Ordering::SeqCst), requests, "{flags:?}");
    }
}

/// The string literals in `text` that are Python flags, alone or joined, with
/// `I`, `E` or `S` among them.
fn past_guard_flags(text: &str) -> usize {
    text.split("\"-")
        .skip(1)
        .filter_map(|rest| rest.split_once('"'))
        .filter(|(flag, _)| {
            flag.chars().all(|c| "bBdEiIOPqsSuvx".contains(c)) && flag.contains(['I', 'E', 'S'])
        })
        .count()
}

/// `-I` and `-E` drop `PYTHONPATH`, and `-S` skips `sitecustomize`: each
/// turns the guard off without a word, so no test may pass one. `cli.rs`
/// keeps its three probes: they build their own environment and only parse
/// the arguments or render help.
#[test]
fn no_test_starts_python_past_the_guard() {
    fn visit(dir: &Path, seen: &mut usize) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            if path.is_dir() {
                visit(&path, seen);
            } else if name.ends_with(".rs") && name != "model_guard.rs" {
                let text = std::fs::read_to_string(&path).unwrap();
                let found = past_guard_flags(&text);
                let allowed = if name == "cli.rs" { 3 } else { 0 };
                assert_eq!(found, allowed, "{name}: use -P and -s, not -I, -E or -S");
                *seen += 1;
            }
        }
    }
    for flag in ["-I", "-IB", "-Es", "-sS", "-BI"] {
        assert_eq!(past_guard_flags(&format!("arg(\"{flag}\")")), 1, "{flag}");
    }
    for flag in ["-P", "-B", "--json", "-I x"] {
        assert_eq!(past_guard_flags(&format!("arg(\"{flag}\")")), 0, "{flag}");
    }
    let mut seen = 0;
    visit(&repo().join("crates/cbcli/tests"), &mut seen);
    assert!(seen > 50, "{seen}");
}
