//! Synthetic Indie records keep their recorded Python dashboard and file effects.
use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};

#[test]
fn saved_bets_with_missing_checkouts_match_python() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    std::fs::create_dir_all(root.join("indie")).unwrap();
    let records = [
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        ("indie/bets.yaml", "bets:
  sample-proposed:
    path: /nonexistent/synthetic-indie-proposed
  sample-active:
    path: /nonexistent/synthetic-indie-active
    state: active
    deadline: '2026-11-19'
    goal: Publish a sample
    decided_readings: 1
  sample-killed:
    state: killed
"),
        ("indie/goal.yaml", "monthly: 240\nby: '2027-01-31'\n"),
        ("indie/measures.jsonl", concat!(
            "{\"bet\":\"sample-active\",\"status\":\"KEEP\",\"at\":\"2026-11-15T10:00:00+00:00\",\"value\":10}\n",
            "{\"bet\":\"sample-active\",\"status\":\"PIVOT\",\"at\":\"2026-11-16T10:00:00+00:00\",\"value\":5}\n",
            "{\"bet\":\"sample-active\",\"status\":\"KEEP\",\"at\":\"2026-11-17T10:00:00+00:00\",\"value\":30,\"removed\":true}\n",
            "{\"bet\":\"sample-active\",\"status\":\"PIVOT\",\"at\":\"2026-11-18T10:00:00+00:00\",\"value\":4}\n",
        )),
        ("indie/days.jsonl", "{\"bet\":\"sample-active\",\"day\":\"2026-11-15\",\"hours\":1.25}\n"),
        ("indie/facts.jsonl", concat!(
            "{\"bet\":\"sample-active\",\"field\":\"users\",\"source\":\"typed\",\"at\":\"2026-11-15T10:00:00+00:00\",\"value\":5}\n",
            "{\"bet\":\"sample-active\",\"field\":\"users\",\"source\":\"typed\",\"at\":\"2026-11-18T10:00:00+00:00\",\"value\":6}\n",
        )),
        ("indie/income.jsonl", concat!(
            "{\"bet\":\"sample-active\",\"month\":\"2026-10\",\"amount\":120}\n",
            "{\"bet\":\"sample-active\",\"month\":\"2026-09\",\"amount\":30}\n",
        )),
    ];
    for (name, text) in records {
        std::fs::write(root.join(name), text).unwrap();
    }
    std::env::set_var("HOME", home.path());
    std::env::set_var("CAREERBREW_HOME", &root);
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_NOW", "2026-11-20T10:00:00+00:00");
    std::env::set_var("DO_NOT_TRACK", "1");
    let state = State::new(
        Context::from_env().unwrap(),
        4173,
        Some("synthetic".into()),
        home.path().join("dist"),
    );
    let request = Request {
        method: "GET".into(),
        target: "/api/indie".into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic".into()),
        ],
        http09: false,
    };

    let Outcome::Answer(answer) = state.handle(&request, b"") else {
        panic!("the saved Indie board handed over");
    };
    assert_eq!(answer.status, 200);
    assert_eq!(
        std::str::from_utf8(&answer.body).unwrap(),
        include_str!("fixtures/web_indie_board.json").trim_end()
    );
    for (name, text) in records {
        assert_eq!(std::fs::read_to_string(root.join(name)).unwrap(), text);
    }
    active_checkout_matches_python(&state, &request, &root);
}

fn active_checkout_matches_python(state: &State, request: &Request, root: &std::path::Path) {
    use serde_json::{json, Value};
    use std::{fs, process::Command};

    let repo = root.parent().unwrap().join("repo");
    fs::create_dir_all(repo.join(".github/workflows")).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&repo)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", root)
            .env("GIT_AUTHOR_DATE", "2026-11-18T12:00:00Z")
            .env("GIT_COMMITTER_DATE", "2026-11-18T12:00:00Z")
            .args([
                "-c",
                "user.name=Synthetic",
                "-c",
                "user.email=synthetic@example.com",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {:?}", output.stderr);
    };
    git(&["init", "--initial-branch=main"]);
    for (name, text) in [
        ("Cargo.toml", "[workspace]\n"),
        ("LICENSE", "MIT License\n"),
        ("VISION.md", "# Synthetic\nIntro\n\n## Next goal\n- Publish the sample\n"),
        (
            "TASKS.md",
            "## P1\n- [ ] Change A\n  - **ID**: a\n- [ ] Change B\n  - **ID**: b\n  - **Bet**: sample-live\n- [ ] Change C\n  - **Blocked**: yes\n",
        ),
    ] {
        fs::write(repo.join(name), text).unwrap();
    }
    git(&["add", "Cargo.toml", "LICENSE", "VISION.md", "TASKS.md"]);
    git(&["commit", "-m", "feat: add a synthetic feature"]);
    git(&[
        "commit",
        "--allow-empty",
        "-m",
        "docs: explain the synthetic feature",
    ]);
    fs::write(
        root.join("indie/bets.yaml"),
        json!({"bets":{"sample-live":{
            "path": repo, "state":"active", "kind":"product", "hypothesis":"Synthetic interest increases",
            "metric":"readers", "success":5, "pivot":1, "measure":"count reads",
            "deadline":"2026-11-28"
        }}})
        .to_string(),
    )
    .unwrap();
    fs::write(
        root.join("indie/days.jsonl"),
        "{\"bet\":\"sample-live\",\"day\":\"2026-11-18\",\"hours\":2.5}\n",
    )
    .unwrap();
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/web_indie_active.json")).unwrap();
    for (index, expected) in fixture["answers"].as_array().unwrap().iter().enumerate() {
        let Outcome::Answer(answer) = state.handle(request, b"") else {
            panic!("the active Indie board handed over");
        };
        assert_eq!(answer.status, 200);
        assert_eq!(
            std::str::from_utf8(&answer.body).unwrap(),
            expected.as_str().unwrap(),
            "answer {index}"
        );
    }
    let files: Vec<_> = fs::read_dir(root.join("cache")).unwrap().collect();
    assert_eq!(files.len(), 1);
    let cache: Value =
        serde_json::from_str(&fs::read_to_string(files[0].as_ref().unwrap().path()).unwrap())
            .unwrap();
    assert!(cache["at"].is_number());
    assert_eq!(cache["value"], fixture["cache"]);
}
