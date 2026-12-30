//! Synthetic Indie records keep their recorded Python dashboard and file effects.
use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use std::{path::Path, process::Command};

fn git(repo: &Path, home: &Path, args: &[&str]) {
    let date = if args.last() == Some(&"feat: export") {
        "2026-11-19T14:00:00+02:00"
    } else {
        "2026-11-18T14:00:00+02:00"
    };
    let output = Command::new("git")
        .current_dir(repo)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("HOME", home)
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_DATE", date)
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
}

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
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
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
    three_checkouts_keep_their_facts_and_refresh_once_each();
    saved_inputs_match_python(&request);
}

/// The answer fields are covered by the recorded fixtures below. This case
/// counts subprocess calls and compares competing sources across three repos.
fn three_checkouts_keep_their_facts_and_refresh_once_each() {
    use serde_json::{json, Value};
    use std::{fs, os::unix::fs::PermissionsExt};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("data");
    let tools = temp.path().join("bin");
    fs::create_dir_all(root.join("indie")).unwrap();
    fs::create_dir(&tools).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    fs::write(root.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    fs::write(
        tools.join("reply.json"),
        include_str!("../../../tests/fixtures/indie/gh-graphql.json"),
    )
    .unwrap();
    let gh = tools.join("gh");
    fs::write(&gh, "#!/bin/sh\nset -eu\ntest \"$1\" = api && test \"$2\" = graphql\nprintf 'call\\n' >> \"${0%/*}/calls\"\ncat \"${0%/*}/reply.json\"\n").unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
    let mut bets = json!({"bets": {}});
    for name in ["alpha", "beta", "gamma"] {
        let path = temp.path().join(name);
        fs::create_dir(&path).unwrap();
        git(&path, temp.path(), &["init", "--initial-branch=main"]);
        git(
            &path,
            temp.path(),
            &[
                "commit",
                "--allow-empty",
                "-m",
                if name == "beta" {
                    "chore: base"
                } else {
                    "feat: sample"
                },
            ],
        );
        // Intentional difference from Python (#3369). Only origin/main shipped.
        if name == "beta" {
            git(
                &path,
                temp.path(),
                &["update-ref", "refs/remotes/origin/main", "HEAD"],
            );
            git(&path, temp.path(), &["checkout", "-b", "feature"]);
            git(
                &path,
                temp.path(),
                &["commit", "--allow-empty", "-m", "feat: export"],
            );
        }
        bets["bets"][name] =
            json!({"path":path,"origin":format!("https://github.com/synthetic-owner/{name}.git")});
    }
    fs::write(temp.path().join("alpha/TASKS.md"), "- [ ] one\n- [ ] two\n").unwrap();
    fs::write(
        temp.path().join("beta/Agentfile.yaml"),
        "task_backend: github-issues\n",
    )
    .unwrap();
    fs::write(
        temp.path().join("gamma/.tasksmd.json"),
        r#"{"backend":"jira"}"#,
    )
    .unwrap();
    fs::write(root.join("indie/bets.yaml"), bets.to_string()).unwrap();
    fs::write(root.join("indie/facts.jsonl"), "{\"bet\":\"alpha\",\"field\":\"users\",\"source\":\"typed\",\"at\":\"2026-11-18T10:00:00+00:00\",\"value\":100}\n").unwrap();
    let old_path = std::env::var_os("PATH").unwrap();
    std::env::set_var(
        "PATH",
        std::env::join_paths(
            std::iter::once(tools.clone()).chain(std::env::split_paths(&old_path)),
        )
        .unwrap(),
    );
    std::env::set_var("HOME", temp.path());
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", temp.path().join("key"));
    let context = Context::from_env().unwrap();
    let board = |refresh| {
        let answer = careerbrew_web::work_rest::indie_dashboard(&context, refresh)
            .expect("native Indie board")
            .unwrap();
        serde_json::from_str::<Value>(&careerbrew_web::json::dumps(&answer.body)).unwrap()
    };
    let calls = || fs::read_to_string(tools.join("calls")).unwrap();
    let first = board(false);
    let project = |board: &Value, id: &str| {
        board["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(calls(), "call\n".repeat(3));
    assert!(board(false)["projects"]
        .as_array()
        .unwrap()
        .iter()
        .all(|row| row["cached"] == true));
    assert_eq!(calls(), "call\n".repeat(3));
    // Intentional difference from Python (#3369). A warm provider cache must
    // never restore an old hold after readings or decisions change.
    assert_eq!(project(&first, "alpha")["bet"]["held"], false);
    for name in ["alpha", "beta"] {
        bets["bets"][name]["state"] = json!("active");
        bets["bets"][name]["success"] = json!(10);
        bets["bets"][name]["pivot"] = json!(5);
    }
    bets["bets"]["beta"]["first_reading"] = json!("2026-11-18");
    fs::write(root.join("indie/bets.yaml"), bets.to_string()).unwrap();
    fs::write(
        root.join("indie/measures.jsonl"),
        r#"{"bet":"alpha","value":1,"status":"PIVOT","at":"2026-11-16T12:00:00+00:00"}
{"bet":"beta","value":1,"status":"PIVOT","at":"2026-11-16T12:00:00+00:00","baseline":true}
{"bet":"alpha","value":2,"status":"PIVOT","at":"2026-11-17T12:00:00+00:00"}
{"bet":"beta","value":2,"status":"PIVOT","at":"2026-11-17T12:00:00+00:00"}
{"bet":"alpha","value":12,"status":"KEEP","at":"2026-11-18T12:00:00+00:00"}
{"bet":"beta","value":3,"status":"PIVOT","at":"2026-11-18T12:00:00+00:00"}
"#,
    )
    .unwrap();
    let updated = board(false);
    let reason = json!("its metric was under the pivot line twice: decide");
    for (name, held) in [("alpha", true), ("beta", false)] {
        let row = project(&updated, name);
        assert_eq!(row["cached"], true);
        assert_eq!(row["bet"]["held"], held, "{name}");
        assert_eq!(
            row["attention"]["reasons"]
                .as_array()
                .unwrap()
                .contains(&reason),
            held,
            "{name}"
        );
    }
    bets["bets"]["alpha"]["decided_readings"] = json!(3);
    fs::write(root.join("indie/bets.yaml"), bets.to_string()).unwrap();
    let decided = project(&board(false), "alpha");
    assert_eq!(decided["cached"], true);
    assert_eq!(decided["bet"]["held"], false);
    assert!(!decided["attention"]["reasons"]
        .as_array()
        .unwrap()
        .contains(&reason));
    assert_eq!(calls(), "call\n".repeat(3));
    board(true);
    assert_eq!(calls(), "call\n".repeat(6));
    for row in first["projects"].as_array().unwrap() {
        let fields = concat!(
            "users mrr revenue open_source license ci rust stars open_prs ",
            "outside_authors release tasks bet goal last_commit outcomes agent_hours"
        );
        for key in fields.split_whitespace() {
            let cell = &row[key];
            let field = if cell["value"].is_null() {
                "why"
            } else {
                "source"
            };
            assert!(
                cell[field].as_str().is_some_and(|text| !text.is_empty()),
                "{key}: {cell}"
            );
        }
        assert!(row["next"]["do"]
            .as_str()
            .is_some_and(|text| !text.is_empty()));
        assert!(matches!(
            row["attention"]["level"].as_str(),
            Some("now" | "soon" | "ok")
        ));
    }
    assert_eq!(project(&first, "beta")["outcomes"]["value"], 0);
    let alpha = project(&first, "alpha");
    for (field, expected) in [
        ("open_source", json!(true)),
        ("license", json!("MIT")),
        ("ci", json!("free (public repo)")),
        ("rust", json!(true)),
        ("stars", json!(7)),
        ("open_prs", json!(2)),
        ("outside_authors", json!(2)),
        ("release", json!("v0.3.0")),
    ] {
        assert_eq!(alpha[field]["value"], expected, "{field}");
    }
    assert_eq!(alpha["ci"]["status"], "red");
    assert_eq!(alpha["ci"]["branch"], "main");
    assert_eq!(alpha["rust"]["share_pct"].as_f64(), Some(25.0));
    assert_eq!(alpha["attention"]["level"], "now");
    assert!(alpha["attention"]["reasons"]
        .to_string()
        .contains("CI is red"));
    assert_eq!(alpha["tasks"]["value"], "tasks-md");
    assert_eq!(alpha["tasks"]["open"]["value"], 2);
    let backend = |answer, name, value, source| {
        let row = project(answer, name);
        assert_eq!(row["tasks"]["value"], value);
        assert_eq!(row["tasks"]["source"], source);
    };
    backend(&first, "beta", "github-issues", "Agentfile.yaml");
    backend(&first, "gamma", "jira", ".tasksmd.json");
    assert_eq!(alpha["users"]["source"], "typed");
    assert_eq!(alpha["users"]["value"].as_f64(), Some(100.0));
    let count = temp.path().join("alpha/users");
    fs::write(&count, "4321").unwrap();
    bets["bets"]["alpha"]["users_command"] = json!("cat users");
    bets["bets"]["alpha"]["mrr_stripe"] = json!("env:SYNTHETIC_STRIPE_KEY");
    let http = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/http");
    std::env::set_var("CAREERBREW_HTTP_FIXTURES", &http);
    std::env::set_var("SYNTHETIC_STRIPE_KEY", "rk_test_synthetic");
    fs::write(root.join("indie/bets.yaml"), bets.to_string()).unwrap();
    fs::write(
        temp.path().join("gamma/Agentfile.yaml"),
        "task_backend: tasks-md\n",
    )
    .unwrap();
    let changed = board(false);
    let alpha = project(&changed, "alpha");
    for (field, number, source) in [("users", 4321.0, "command"), ("mrr", 40.0, "stripe")] {
        assert_eq!(alpha[field]["value"].as_f64(), Some(number), "{field}");
        assert_eq!(alpha[field]["source"], source, "{field}");
    }
    backend(&changed, "gamma", "tasks-md", "Agentfile.yaml");

    // Intentional difference from Python (#3206): a 401 cannot renew the revenue reading.
    let recorded = temp.path().join("stripe-http");
    let subscription = careerbrew_sources::http::fixture_path(
        &recorded,
        "https://api.stripe.com/v1/subscriptions?status=active&limit=100",
        ".json",
    )
    .unwrap();
    fs::create_dir_all(subscription.parent().unwrap()).unwrap();
    let answer = |cents| {
        json!({"data":[{"items":{"data":[{"price":{"unit_amount":cents,"recurring":{"interval":"month"}}}]}}],"has_more":false}).to_string()
    };
    fs::write(&subscription, answer(12000)).unwrap();
    std::env::set_var("CAREERBREW_HTTP_FIXTURES", &recorded);
    let good = project(&board(true), "alpha");
    assert_eq!(good["mrr"]["value"].as_f64(), Some(120.0));
    let bet = &bets["bets"]["alpha"];
    let head =
        careerbrew_sources::transport::git_read(&temp.path().join("alpha"), &["rev-parse", "HEAD"])
            .unwrap();
    let key = [
        json!("indie-dashboard"),
        json!(1),
        json!("alpha"),
        bet["origin"].clone(),
        bet["path"].clone(),
        json!(head),
        bet["users_command"].clone(),
        json!(""),
        bet["mrr_stripe"].clone(),
        json!(true),
    ]
    .map(|v| careerbrew_setup::value::to_canon(&v));
    let file = careerbrew_vault::helpers::cache_path(&root, &key).unwrap();
    let entry = || serde_json::from_slice::<Value>(&fs::read(&file).unwrap()).unwrap();
    let written = entry()["at"].clone();
    let facts = || fs::read_to_string(root.join("indie/facts.jsonl")).unwrap();
    let before = facts();
    assert_eq!(good["ci"]["status"], "red");
    fs::write(&count, "5432").unwrap();
    let reply = tools.join("reply.json");
    let green = fs::read_to_string(&reply)
        .unwrap()
        .replace("FAILURE", "SUCCESS");
    fs::write(reply, green).unwrap();
    // Beta has no cache for this Stripe setting.
    bets["bets"]["beta"]["mrr_stripe"] = json!("env:SYNTHETIC_STRIPE_KEY");
    fs::write(root.join("indie/bets.yaml"), bets.to_string()).unwrap();
    fs::write(&subscription, r#"{"__status":401}"#).unwrap();
    let failed = board(true);
    let saved = project(&failed, "alpha");
    let cold = project(&failed, "beta");
    for row in [&saved, &cold] {
        assert!(row["attention"]["reasons"]
            .to_string()
            .contains("Stripe unavailable"));
    }
    assert_eq!(
        [&saved["ci"]["status"], &cold["ci"]["status"]],
        [&json!("green"), &json!("green")],
        "CI with a saved board and without a saved board"
    );
    assert_eq!(cold["stars"]["value"], 7);
    assert_eq!(saved["users"]["value"].as_f64(), Some(5432.0));
    assert_eq!(saved["mrr"], good["mrr"]);
    let cached = entry();
    assert_eq!(cached["at"], written);
    assert_eq!(cached["stripe_failed"], true);
    assert_eq!(cached["value"]["mrr"].as_f64(), Some(120.0));
    assert_eq!(cached["value"]["users"].as_f64(), Some(5432.0));
    let after = facts();
    let added = after.strip_prefix(&before).unwrap();
    assert_eq!(added.lines().count(), 1);
    let sample: Value = serde_json::from_str(added).unwrap();
    assert_eq!(sample["field"], "users");
    assert_eq!(sample["value"].as_f64(), Some(5432.0));
    fs::write(subscription, answer(15000)).unwrap();
    let before_retry = calls();
    let waiting = board(false);
    assert_eq!(calls(), before_retry);
    for id in ["alpha", "beta"] {
        let row = project(&waiting, id);
        assert_eq!(row["cached"], true);
        assert!(row["attention"]["reasons"]
            .to_string()
            .contains("Stripe unavailable"));
    }
    assert_eq!(facts(), after);
    // Age only alpha. Beta must still wait until explicitly refreshed.
    let mut aged = entry();
    aged["stripe_failed_at"] = json!(aged["stripe_failed_at"].as_f64().unwrap() - 300.0);
    fs::write(&file, aged.to_string()).unwrap();
    let recovered = board(false);
    assert_eq!(calls(), format!("{before_retry}call\n"));
    assert_eq!(
        project(&recovered, "alpha")["mrr"]["value"].as_f64(),
        Some(150.0)
    );
    assert_eq!(project(&recovered, "beta")["cached"], true);
    assert!(entry().get("stripe_failed").is_none());
    assert!(entry().get("stripe_failed_at").is_none());
    let forced = project(&board(true), "beta");
    assert_eq!(forced["mrr"]["value"].as_f64(), Some(150.0));
    assert!(!forced["attention"]["reasons"]
        .to_string()
        .contains("Stripe unavailable"));
    std::env::set_var("PATH", old_path);
    std::env::remove_var("CAREERBREW_HTTP_FIXTURES");
    std::env::remove_var("SYNTHETIC_STRIPE_KEY");
}

/// Cent sums, an ISO week deadline and a checkout under a relative
/// `indie_roots` folder, each in Python's recorded words. It moves the working
/// folder, so it runs last in the only test of this file.
fn saved_inputs_match_python(request: &Request) {
    use serde_json::Value;
    use std::fs;

    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/web_indie_saved_inputs.json")).unwrap();
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("data");
    fs::create_dir_all(root.join("indie")).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    fs::write(
        root.join("settings.yaml"),
        "timezone: Etc/UTC\nindie_roots: synthetic-projects\n",
    )
    .unwrap();
    std::env::set_var("HOME", home.path());
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", home.path().join("key"));
    let state = State::new(
        Context::from_env().unwrap(),
        4173,
        Some("synthetic".into()),
        home.path().join("dist"),
    );

    let repo = home.path().join("synthetic-projects/sample-near");
    fs::create_dir_all(&repo).unwrap();
    fs::write(
        repo.join("TASKS.md"),
        "## P1\n- [ ] Change A\n  - **ID**: a\n",
    )
    .unwrap();
    for args in [
        &["init", "--initial-branch=main"][..],
        &["add", "TASKS.md"],
        &["commit", "-m", "feat: add a synthetic feature"],
    ] {
        git(&repo, &root, args);
    }
    std::env::set_current_dir(home.path()).unwrap();

    for case in ["sums", "week", "relative"] {
        let expected = &fixture[case];
        let records = ["bets", "facts", "days"].map(|name| {
            let file = match name {
                "bets" => "indie/bets.yaml".to_owned(),
                name => format!("indie/{name}.jsonl"),
            };
            let text = expected[name].as_str().unwrap();
            fs::write(root.join(&file), text).unwrap();
            (file, text)
        });
        let Outcome::Answer(answer) = state.handle(request, b"") else {
            panic!("the {case} board handed over");
        };
        assert_eq!(answer.status, 200, "{case}");
        assert_eq!(
            std::str::from_utf8(&answer.body).unwrap(),
            expected["answer"].as_str().unwrap(),
            "{case}"
        );
        for (file, text) in records {
            assert_eq!(fs::read_to_string(root.join(file)).unwrap(), text, "{case}");
        }
    }
    // Only the checkout that exists is cached, as Python caches it.
    let caches: Vec<Value> = fs::read_dir(root.join("cache"))
        .unwrap()
        .map(|file| {
            serde_json::from_str(&fs::read_to_string(file.unwrap().path()).unwrap()).unwrap()
        })
        .collect();
    assert_eq!(caches.len(), 1);
    assert_eq!(caches[0]["value"], fixture["relative"]["cache"]);
}

fn active_checkout_matches_python(state: &State, request: &Request, root: &std::path::Path) {
    use serde_json::{json, Value};
    use std::fs;

    let repo = root.parent().unwrap().join("repo");
    fs::create_dir_all(repo.join(".github/workflows")).unwrap();
    let git = |args: &[&str]| git(&repo, root, args);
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
    compare_active(
        state,
        request,
        root,
        &serde_json::from_str(include_str!("fixtures/web_indie_active.json")).unwrap(),
    );

    // A GitHub backend reads the public facts once and reuses the cached record.
    use std::os::unix::fs::PermissionsExt;
    let fixture: Value =
        serde_json::from_str(include_str!("fixtures/web_indie_github.json")).unwrap();
    let tools = root.parent().unwrap().join("bin");
    fs::create_dir_all(&tools).unwrap();
    let gh = tools.join("gh");
    let script = r#"#!/bin/sh
set -eu
shell_dir=${0%/*}
test "$1" = api && test "$2" = graphql
printf '1\n' >> "$shell_dir/calls"
cat "$shell_dir/reply.json"
"#;
    fs::write(&gh, script).unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(tools.join("reply.json"), fixture["reply"].to_string()).unwrap();
    let old_path = std::env::var_os("PATH").unwrap();
    let path = std::env::join_paths(
        std::iter::once(tools.clone()).chain(std::env::split_paths(&old_path)),
    )
    .unwrap();
    std::env::set_var("PATH", path);
    let bets = root.join("indie/bets.yaml");
    let mut data: Value = serde_json::from_str(&fs::read_to_string(&bets).unwrap()).unwrap();
    data["bets"]["sample-live"]["origin"] = json!("https://github.com/sample/work.git");
    fs::write(&bets, data.to_string()).unwrap();
    fs::write(repo.join("Agentfile.yaml"), "task_backend: github-issues\n").unwrap();
    compare_active(state, request, root, &fixture);
    let warm: Value = serde_json::from_str(include_str!("fixtures/web_indie_warm.json")).unwrap();
    data["bets"]["sample-live"]["users_command"] = json!("measure synthetic-users");
    data["bets"]["sample-live"]["mrr_stripe"] = json!("env:SYNTHETIC_STRIPE");
    fs::write(&bets, data.to_string()).unwrap();
    fs::write(
        root.join("indie/facts.jsonl"),
        warm["facts"].as_str().unwrap(),
    )
    .unwrap();
    let head = careerbrew_sources::transport::git_read(&repo, &["rev-parse", "HEAD"]).unwrap();
    let cache_key = [
        json!("indie-dashboard"),
        json!(1),
        json!("sample-live"),
        json!("https://github.com/sample/work.git"),
        json!(repo),
        json!(head),
        json!("measure synthetic-users"),
        json!(""),
        json!("env:SYNTHETIC_STRIPE"),
        json!(true),
    ]
    .map(|value| careerbrew_setup::value::to_canon(&value));
    let cache_path = careerbrew_vault::helpers::cache_path(root, &cache_key).unwrap();
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let saved = json!({"at": seconds, "value": warm["cache"]}).to_string();
    fs::write(&cache_path, &saved).unwrap();
    compare_active(state, request, root, &warm);
    assert_eq!(fs::read_to_string(cache_path).unwrap(), saved);
    assert_eq!(fs::read_to_string(tools.join("calls")).unwrap(), "1\n");
    let cold: Value = serde_json::from_str(include_str!("fixtures/web_indie_cold.json")).unwrap();
    data["bets"]["sample-live"]["users_command"] = json!("sh metric.sh users");
    data["bets"]["sample-live"]["mrr_command"] = json!("sh metric.sh mrr");
    data["bets"]["sample-live"]
        .as_object_mut()
        .unwrap()
        .remove("mrr_stripe");
    fs::write(&bets, data.to_string()).unwrap();
    fs::remove_file(root.join("indie/facts.jsonl")).unwrap();
    fs::write(
        repo.join("metric.sh"),
        r#"set -eu
printf '%s\n' "$1" >> metric-calls
printf 'measured\n'
case "$1" in
    users) printf '12\n' ;;
    mrr) printf '24.5\n' ;;
esac
"#,
    )
    .unwrap();
    compare_active(state, request, root, &cold);
    assert_eq!(
        fs::read_to_string(repo.join("metric-calls")).unwrap(),
        "users\nmrr\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("indie/facts.jsonl")).unwrap(),
        cold["facts"].as_str().unwrap()
    );
    let stripe: Value =
        serde_json::from_str(include_str!("fixtures/web_indie_stripe.json")).unwrap();
    let recorded = root.parent().unwrap().join("recorded");
    let subscription = careerbrew_sources::http::fixture_path(
        &recorded,
        "https://api.stripe.com/v1/subscriptions?status=active&limit=100",
        ".json",
    )
    .unwrap();
    fs::create_dir_all(subscription.parent().unwrap()).unwrap();
    fs::write(subscription, stripe["stripe"].to_string()).unwrap();
    std::env::set_var("CAREERBREW_HTTP_FIXTURES", &recorded);
    std::env::set_var("CAREERBREW_SYNTHETIC_STRIPE", "synthetic-subscriptions");
    data["bets"]["sample-live"]["mrr_stripe"] = json!("env:CAREERBREW_SYNTHETIC_STRIPE");
    fs::write(&bets, data.to_string()).unwrap();
    fs::remove_file(root.join("indie/facts.jsonl")).unwrap();
    fs::remove_file(repo.join("metric-calls")).unwrap();
    compare_active(state, request, root, &stripe);
    assert_eq!(
        fs::read_to_string(repo.join("metric-calls")).unwrap(),
        "users\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("indie/facts.jsonl")).unwrap(),
        stripe["facts"].as_str().unwrap()
    );
    let red: Value = serde_json::from_str(include_str!("fixtures/web_indie_red_pr.json")).unwrap();
    let github = careerbrew_sources::http::fixture_path(
        &recorded,
        "https://api.github.com/graphql",
        ".json",
    )
    .unwrap();
    fs::create_dir_all(github.parent().unwrap()).unwrap();
    fs::write(github, red["red"].to_string()).unwrap();
    std::env::set_var("CAREERBREW_SYNTHETIC_GITHUB", "synthetic-read-access");
    git(&[
        "remote",
        "add",
        "origin",
        "https://github.com/sample/work.git",
    ]);
    fs::write(
        root.join("settings.yaml"),
        "timezone: Etc/UTC\nindie_red_first: true\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("work")).unwrap();
    fs::write(
        root.join("work/sources.yaml"),
        "sources:\n  - kind: github\n    token: env:CAREERBREW_SYNTHETIC_GITHUB\n",
    )
    .unwrap();
    fs::remove_file(repo.join("Agentfile.yaml")).unwrap();
    let bet = data["bets"]["sample-live"].as_object_mut().unwrap();
    for key in ["users_command", "mrr_command", "mrr_stripe"] {
        bet.remove(key);
    }
    fs::write(bets, data.to_string()).unwrap();
    // The first read had the same inputs. The recorded answers start cold.
    let first_key = [
        json!("indie-dashboard"),
        json!(1),
        json!("sample-live"),
        json!("https://github.com/sample/work.git"),
        json!(repo),
        json!(head),
        json!(""),
        json!(""),
        json!(""),
        json!(true),
    ]
    .map(|value| careerbrew_setup::value::to_canon(&value));
    fs::remove_file(careerbrew_vault::helpers::cache_path(root, &first_key).unwrap()).unwrap();
    compare_active(state, request, root, &red);
    std::env::remove_var("CAREERBREW_SYNTHETIC_GITHUB");
    std::env::remove_var("CAREERBREW_HTTP_FIXTURES");
    std::env::remove_var("CAREERBREW_SYNTHETIC_STRIPE");
    std::env::set_var("PATH", old_path);
    assert_eq!(
        fs::read_to_string(tools.join("calls")).unwrap(),
        "1\n1\n1\n1\n"
    );

    // Keep Git available for local facts while excluding gh from PATH.
    let path = std::env::var_os("PATH").unwrap();
    let git = std::env::split_paths(&path)
        .map(|dir| dir.join("git"))
        .find(|file| file.is_file())
        .unwrap();
    let git_only = root.parent().unwrap().join("git-only");
    fs::create_dir(&git_only).unwrap();
    std::os::unix::fs::symlink(git, git_only.join("git")).unwrap();
    fs::remove_file(root.join("settings.yaml")).unwrap();
    std::env::set_var("PATH", git_only);
    let outcome = state.handle(request, b"");
    std::env::set_var("PATH", path);
    let Outcome::Answer(answer) = outcome else {
        panic!("the owner board with Git but no gh handed over");
    };
    assert_eq!(answer.status, 200);
    let board: Value = serde_json::from_slice(&answer.body).unwrap();
    let row = &board["projects"][0];
    assert_eq!(
        row["license"],
        json!({"value":"MIT","source":"LICENSE file","why":""})
    );
    assert_eq!(row["ci"]["value"], "GitHub Actions");
    assert_eq!(row["rust"]["value"], true);
    assert!(row["open_source"]["value"].is_null(), "{row}");
    assert!(
        row["open_source"]["why"].as_str().unwrap().contains("gh"),
        "{row}"
    );
    assert_eq!(row["goal"]["value"], "Publish the sample");
    assert_eq!(row["goal"]["source"], "VISION.md");
}

fn compare_active(
    state: &State,
    request: &Request,
    root: &std::path::Path,
    fixture: &serde_json::Value,
) {
    use serde_json::Value;
    use std::fs;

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
    let caches: Vec<Value> = fs::read_dir(root.join("cache"))
        .unwrap()
        .map(|file| {
            serde_json::from_str(&fs::read_to_string(file.unwrap().path()).unwrap()).unwrap()
        })
        .collect();
    assert_eq!(caches.len(), fixture["count"].as_u64().unwrap() as usize);
    assert!(caches
        .iter()
        .any(|cache| cache["at"].is_number() && cache["value"] == fixture["cache"]));
}
