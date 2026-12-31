//! Unit test map (#2088): the cases about questions, step descriptions, standup
//! proofs and the suggestion pop-up that no recorded flow holds. All data is
//! made up. No Python runs.

mod port_home;

use careerbrew_workday::{questions, steps};
use port_home::Home;
use serde_json::{json, Value};
use std::path::Path;

/// Work-day questions: the recheck drops a closed ask, keeps a link for the
/// agent and keeps an ask with no recheck, each with its age.
#[test]
fn a_recheck_keeps_links_and_bare_asks_and_shows_each_age() {
    let home = Home::new(&[]);
    let early = "2026-10-28T06:00:00+00:00";
    let late = "2026-10-28T08:30:00+00:00";
    home.ok(early, &["init"]);
    let done = home.base.join("done");
    let until_done = format!("sh -c 'test ! -e {}'", done.display());
    let add = |now, text, recheck: &str| {
        let args = [
            "day",
            "question",
            "add",
            "/careerbrew",
            text,
            "--recheck",
            recheck,
        ];
        home.ok(now, &args);
    };
    add(early, "is the build green?", "true");
    add(early, "already closed?", &until_done);
    add(late, "check the link", "https://example.com/pr/1");
    home.ok(
        late,
        &[
            "day",
            "update",
            "/careerbrew",
            "--status",
            "blocked",
            "--needs-you",
            "no recheck",
        ],
    );
    std::fs::write(&done, "").unwrap();
    let out = home.ok(
        "2026-10-28T09:00:00+00:00",
        &["day", "question", "recheck", "--json"],
    );
    let got: Value = serde_json::from_str(&out).unwrap();
    let sorted = |key: &str| {
        let mut all: Vec<&str> = port_home::column(&got["ask"], key);
        all.sort_unstable();
        all
    };
    assert_eq!(sorted("state"), ["agent", "open", "open"], "{out}");
    assert_eq!(sorted("age"), ["3 h", "30 min", "30 min"], "{out}");
    assert_eq!(port_home::column(&got["dropped"], "age"), ["3 h"], "{out}");
    assert_eq!(got["dropped"][0]["why"], "recheck: closed (exit 1)");
    let asks = got["ask"].as_array().unwrap();
    assert!(asks.iter().all(|q| q.get("text").is_none()));
    let link = asks.iter().find(|q| q["state"] == "agent").unwrap();
    assert_eq!(got["agent"], json!([link["id"]]));
    let day: Value = serde_json::from_str(&home.read("day/work-2026-10-28.json")).unwrap();
    let records = day["questions"].as_array().unwrap();
    assert_eq!(records.len(), 4);
    let closed: Vec<_> = records
        .iter()
        .filter(|q| !q["closed"].as_str().unwrap().is_empty())
        .collect();
    assert_eq!(closed.len(), 1);
    assert_eq!(closed[0]["id"], got["dropped"][0]["id"]);
    assert!(closed[0]["closedAt"]
        .as_str()
        .unwrap()
        .starts_with("2026-10-28T09:00"));
    assert!(
        !out.contains("example.com") && !out.contains("build green"),
        "{out}"
    );
}

/// Work-day questions: a second library add is the same record with the new
/// options and the first age.
#[test]
fn a_second_add_updates_the_open_question_and_keeps_its_age() {
    let home = Home::new(&[]);
    for (name, value) in [
        ("HOME", home.base.clone()),
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(home.data.clone()),
        ),
        ("CAREERBREW_KEY_FILE", home.base.join("backup.key")),
    ] {
        std::env::set_var(name, value);
    }
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("TZ", "UTC");
    let day = careerbrew_workday::day("2026-10-28").unwrap();
    let add = |now: &str, options: Option<&[String]>| {
        std::env::set_var("CAREERBREW_NOW", now);
        questions::add(
            &home.data,
            "/careerbrew",
            "same?",
            options,
            "",
            "",
            "agent",
            day,
        )
        .unwrap()
    };
    let first = add("2026-10-28T07:00:00+00:00", None);
    let options = ["yes".to_owned(), "no".to_owned()];
    let second = add("2026-10-28T09:00:00+00:00", Some(&options));
    assert_eq!(first["id"], second["id"]);
    let saved = questions::records(&home.data, day).unwrap();
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert_eq!(saved[0]["options"], json!(["yes", "no"]));
    let created = saved[0]["createdAt"].as_str().unwrap();
    assert!(created.starts_with("2026-10-28T07:00"), "{created}");
}

/// Each folded style and each plain description.
#[test]
fn a_step_description_reads_every_front_matter_style() {
    let scratch = tempfile::tempdir().unwrap();
    let commands = scratch.path().join("commands");
    std::fs::create_dir(&commands).unwrap();
    let roots = [scratch.path().to_path_buf()];
    let folded = "Check the connector and list the result.";
    let body = "\n  Check the connector and\n  list the result. Then continue.";
    let cases = [
        (format!("description: >{body}"), folded, false),
        (format!("description: >-{body}"), folded, false),
        (format!("description: >+{body}"), folded, false),
        (
            "description: Plain first. Later.".into(),
            "Plain first.",
            false,
        ),
        (
            "description: \"Quoted first. Later.\"".into(),
            "Quoted first.",
            false,
        ),
        (
            "description: Plain first.\ndisable-model-invocation: true".into(),
            "Plain first.",
            true,
        ),
        ("name: synthetic".into(), "", false),
        (
            "description: >-\n  Broken text.\ninvalid: [".into(),
            ">-",
            false,
        ),
    ];
    for (front, description, user_only) in cases {
        std::fs::write(
            commands.join("synthetic.md"),
            format!("---\n{front}\n---\nBody.\n"),
        )
        .unwrap();
        let got = steps::resolve("synthetic", &roots).unwrap();
        assert_eq!(got["description"], description, "{front}");
        assert_eq!(got["user_only"], user_only, "{front}");
    }
}

/// Without the grant, `day run --json` shows the words of
/// built-in steps only.
#[test]
fn a_restricted_day_run_hides_the_words_of_your_own_steps() {
    let home = Home::new(&[(
        "settings.yaml",
        "work_checkouts: []\nwork_steps:\n- {step: /settings-step, about: CANARY-SETTING-7Q}\n",
    )]);
    let now = "2026-10-28T09:00:00+00:00";
    let plugin = home.base.join("synthetic");
    std::fs::create_dir(&plugin).unwrap();
    let manifest = "name: synthetic\nversion: 1.0.0\nwork_steps: [{step: /plugin-step, about: CANARY-PLUGIN-3X}]\n";
    let add = |text: &str| {
        std::fs::write(plugin.join("careerbrew-plugin.yaml"), text).unwrap();
        home.ok(now, &["plugin", "add", plugin.to_str().unwrap()]);
    };
    home.ok(now, &["init"]);
    add(manifest);
    let restricted = home.ok(now, &["day", "run", "--json"]);
    assert!(!restricted.contains("CANARY"), "{restricted}");
    let plan: Value = serde_json::from_str(&restricted).unwrap();
    let builtin = plan["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["step"] == "/careerbrew")
        .unwrap();
    assert!(
        builtin["about"].as_str().is_some_and(|s| !s.is_empty()),
        "{builtin}"
    );
    add(&format!(
        "{manifest}policy:\n  agent_may_read_business: true\n"
    ));
    let allowed = home.ok(now, &["day", "run", "--json"]);
    let plan: Value = serde_json::from_str(&allowed).unwrap();
    for (name, canary) in [
        ("/settings-step", "CANARY-SETTING-7Q"),
        ("/plugin-step", "CANARY-PLUGIN-3X"),
    ] {
        let step = plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["step"] == name)
            .unwrap();
        assert_eq!(step["about"], canary);
    }
}

#[test]
fn a_fallback_command_description_is_visible_only_with_the_grant() {
    use std::fs;
    use std::os::unix::fs::symlink;
    let home = Home::new(&[("settings.yaml", "work_checkouts: []\n")]);
    let now = "2026-10-28T09:00:00+00:00";
    home.ok(now, &["init"]);
    // The resolver finds its checkout from the binary. Leave out the built-in.
    let repo = home.base.join("checkout");
    for dir in [
        "target/release",
        "commands",
        "skills",
        "private/plugins/synthetic/skills/careerbrew-work-day/parts",
    ] {
        fs::create_dir_all(repo.join(dir)).unwrap();
    }
    fs::write(repo.join("Cargo.toml"), "").unwrap();
    symlink(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config"),
        repo.join("config"),
    )
    .unwrap();
    let bin = repo.join("target/release/careerbrew-native");
    fs::copy(port_home::BIN, &bin).unwrap();
    let commands = home.base.join(".agents/commands");
    fs::create_dir_all(&commands).unwrap();
    let fallback = commands.join("careerbrew.md");
    let plugin = home.base.join("grant");
    fs::create_dir(&plugin).unwrap();
    let run = |expected: &str| {
        let result = std::process::Command::new(&bin)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &home.base)
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&home.data),
            )
            .env("CAREERBREW_KEY_FILE", home.base.join("backup.key"))
            .env("CAREERBREW_NOW", now)
            .env("DO_NOT_TRACK", "1")
            .args(["day", "run", "--json"])
            .output()
            .unwrap();
        assert!(result.status.success(), "{result:?}");
        let plan: Value = serde_json::from_slice(&result.stdout).unwrap();
        let step = plan["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["step"] == "/careerbrew")
            .unwrap();
        assert_eq!(step["from"], "careerbrew");
        assert_eq!(step["about"], expected);
        if expected.is_empty() {
            assert!(!plan.to_string().contains("CANARY-FALLBACK"));
        }
    };
    for (path, text) in [
        (&fallback, "CANARY-FALLBACK-9Z."),
        (
            &repo.join("private/plugins/synthetic/skills/careerbrew-work-day/parts/app.md"),
            "CANARY-FALLBACK-2Y.",
        ),
    ] {
        if path != &fallback {
            fs::remove_file(&fallback).unwrap();
            symlink(path, &fallback).unwrap();
        }
        fs::write(path, format!("---\ndescription: >-\n  {text}\n---\n")).unwrap();
        for grant in [false, true] {
            fs::write(
                plugin.join("careerbrew-plugin.yaml"),
                format!(
                    "name: grant\nversion: 1.0.0\npolicy:\n  agent_may_read_business: {grant}\n"
                ),
            )
            .unwrap();
            home.ok(now, &["plugin", "add", plugin.to_str().unwrap()]);
            run(if grant { text } else { "" });
        }
    }
}

/// A `/careerbrew` file that is not a declared workflow of
/// the repository is never public, inside the repository or out of it.
#[test]
fn only_a_declared_workflow_of_the_repository_is_public() {
    let home = Home::new(&[]);
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let about = |from: &str, path: &Path| {
        let step = json!({"from": from, "path": path, "about": "CANARY-FALLBACK-9Z"});
        careerbrew_cli::steps::public_about(&step, &home.data, &repo, &home.base)
    };
    let declared = repo.join("skills/careerbrew-work-day/parts/app.md");
    assert_eq!(about("careerbrew", &declared), "CANARY-FALLBACK-9Z");
    for from in ["settings", "plugin:synthetic"] {
        assert_eq!(about(from, &declared), "", "{from}");
    }
    for path in [
        home.base.join("skills/careerbrew-work-day/parts/app.md"),
        repo.join("private/plugins/synthetic/skills/careerbrew-work-day/parts/app.md"),
        repo.join("docs/README.md"),
    ] {
        assert_eq!(about("careerbrew", &path), "", "{}", path.display());
    }
}

/// A proof file of the wrong shape writes no notes (#271).
#[test]
fn a_bad_proof_file_writes_no_notes() {
    let rows = r#"[{"title": "Order export", "owner": "me"}]"#;
    let home = Home::new(&[]);
    let now = "2026-10-19T09:40:00+00:00";
    home.ok(now, &["init"]);
    let file = home.base.join("in.json");
    let path = file.to_str().unwrap();
    // A complete action before any row is saved.
    let action = r#"[{"title": "Ranking sync", "kind": "meeting", "at": "2026-10-16T15:00"}]"#;
    std::fs::write(&file, action).unwrap();
    let (code, out, err) = home.run(now, &["work", "standup", "--extra", path]);
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.contains("no rows to report on yet"), "{out}{err}");
    assert!(!home.data.join("work/standup-notes.json").exists());
    std::fs::write(&file, rows).unwrap();
    home.ok(now, &["work", "standup", "--rows", path]);
    let notes = home.data.join("work/standup-notes.json");
    let saved = home.read("work/standup.json");
    std::fs::write(&file, "").unwrap();
    let (code, out, err) = home.run(now, &["work", "standup", "--rows", path]);
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.contains("no rows"), "{out}{err}");
    assert_eq!(home.read("work/standup.json"), saved);
    std::fs::write(&file, r#"{"rows": 5}"#).unwrap();
    let (code, out, err) = home.run(now, &["work", "standup", "--rows", path]);
    assert_eq!(code, 64, "{out}{err}");
    assert!(err.contains("The --rows input cannot be used"), "{err}");
    assert!(!err.contains("A standup note needs repair"), "{err}");
    assert!(!notes.exists());
    assert_eq!(home.read("work/standup.json"), saved);

    // A bad proof also leaves the encrypted rows intact.
    std::fs::write(&file, r#"{"Order export":{"verdict":"maybe","proofs":[]}}"#).unwrap();
    let (code, out, err) = home.run(now, &["work", "standup", "--proof", path]);
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.contains("verdict is pass or fail"), "{out}");
    assert!(!notes.exists());
    assert_eq!(home.read("work/standup.json"), saved);
    // The same command takes a good proof file.
    std::fs::write(
        &file,
        r#"{"Order export": {"verdict": "fail", "proofs": []}}"#,
    )
    .unwrap();
    home.ok(now, &["work", "standup", "--proof", path]);
    assert!(notes.exists());
}

/// Work-day questions: an unclosed quote in `--recheck` saves no question.
#[test]
fn an_unclosed_recheck_quote_is_refused_with_the_fix() {
    let home = Home::new(&[]);
    let now = "2026-10-28T09:00:00+00:00";
    home.ok(now, &["init"]);
    let args = |recheck| {
        [
            "day",
            "question",
            "add",
            "/careerbrew",
            "x?",
            "--recheck",
            recheck,
        ]
    };
    let (code, out, err) = home.run(now, &args("sh -c 'open"));
    assert_eq!(code, 2, "{out}{err}");
    assert_eq!(out,"error: The --recheck command has an unclosed quote, so close the quote and add the question again. (breaks US-104)\n");
    assert!(err.is_empty(), "{err}");
    let list = ["day", "question", "list", "--json"];
    let kept = || home.json(now, &list)["questions"].as_array().unwrap().len();
    assert_eq!(kept(), 0);
    home.ok(now, &args("sh -c 'true'"));
    assert_eq!(kept(), 1);
}
