//! `POST /api/actions/*` asked of a running `careerbrew serve` (#2088): what an
//! action writes, shows and refuses. No Python runs. Synthetic data only.

mod common;
#[path = "common/web.rs"]
mod web;

use common::{repo, with_env, Home};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use web::*;

/// An owner proof is judged by the wall clock too, so the stored synthetic
/// token must not age out.
const FRESH: &str = "web_token_max_days: 36500\n";

/// A home whose checkout is this repository, where actions read their files.
/// The web page comes from the fake build folder.
fn action_home(extra: &str) -> Home {
    let mut home = home(&format!("{FRESH}{extra}"));
    let dist = home.home.join("checkout/web/dist");
    with_env(&mut home, "CAREERBREW_WEB_DIST", dist.to_str().unwrap());
    let repo = repo();
    with_env(&mut home, "CAREERBREW_NATIVE_REPO", repo.to_str().unwrap());
    home
}

fn run(server: &Server, name: &str, body: Value) -> Reply {
    let path = format!("/api/actions/{name}");
    ask(server, "POST", &path, &[token(TOKEN)], &body.to_string())
}

/// The exit code and output of an action that ran.
fn ran(server: &Server, name: &str, body: Value) -> (i64, String) {
    let reply = run(server, name, body);
    assert_eq!(reply.status, 200, "{name}: {}", reply.body);
    let done = reply.json();
    (
        done["exit"].as_i64().unwrap(),
        done["output"].as_str().unwrap().to_owned(),
    )
}

fn registry() -> Value {
    let text = std::fs::read_to_string(repo().join("crates/cbcli/registry/registry.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn rows(registry: &Value) -> &Vec<Value> {
    registry["rows"].as_array().unwrap()
}

fn names<'a>(rows: impl IntoIterator<Item = &'a Value>) -> BTreeSet<String> {
    rows.into_iter()
        .map(|row| row["name"].as_str().unwrap().to_owned())
        .collect()
}

/// `actions --json` for agents is the web app's catalog, and `/work app`
/// points agents at it.
#[test]
fn agents_get_the_catalog_the_web_app_shows() {
    let home = action_home("");
    let server = serve(&home, NOW);
    let cli = |args: &[&str]| -> Vec<Value> {
        let out = command(&home, NOW, args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["actions"]
            .as_array()
            .unwrap()
            .clone()
    };
    let page = ask(&server, "GET", "/api/actions", &[token(TOKEN)], "").json();
    let page = page["actions"].as_array().unwrap();
    let agent = cli(&["actions", "--json"]);
    assert_eq!(&agent, page);
    let guide =
        std::fs::read_to_string(repo().join("skills/careerbrew-work-day/parts/app.md")).unwrap();
    assert!(guide.contains("careerbrew actions"));
    let shown = agent.iter().find(|a| a["name"] == "config.show").unwrap();
    assert_eq!(
        shown["help"],
        "every setting, its value, and where it comes from"
    );

    // The agent shortlist leaves out web-only rows, and keeps the rest whole.
    let short = cli(&["actions", "@agent", "--json"]);
    let kept = names(&short);
    let left: Vec<&Value> = agent
        .iter()
        .filter(|a| !kept.contains(a["name"].as_str().unwrap()))
        .collect();
    assert_eq!(left.len(), 20);
    assert!(left
        .iter()
        .all(|a| a["ui"] == true && !a["terminal_only"].is_string()));
    let whole: Vec<Value> = agent
        .iter()
        .filter(|a| kept.contains(a["name"].as_str().unwrap()))
        .cloned()
        .collect();
    assert_eq!(short, whole);
    for name in [
        "backup.verify",
        "backup.restore",
        "sync.export",
        "sync.import",
        "plugin.verify",
        "data.status",
        "notify.check",
    ] {
        assert!(kept.contains(name), "{name}");
    }
    assert!(!kept.contains("config.show"));
    let one = cli(&["actions", "config.show", "--json"]);
    assert_eq!(one, std::slice::from_ref(shown));
}

/// The web app's confirm stands for `--yes`, and the hard-to-undo actions
/// keep asking for it.
#[test]
fn the_registry_keeps_its_confirm_and_list_rules() {
    let registry = registry();
    let with_yes: BTreeSet<String> = names(rows(&registry).iter().filter(|row| {
        row["confirm"].is_string()
            && row.get("route").is_none()
            && row["args"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["name"] == "yes" && a["flag"] == "--yes" && a["kind"] == "flag")
    }));
    assert_eq!(with_yes.len(), 14, "{with_yes:?}");
    for name in ["indie.bet", "indie.goal", "indie.income", "indie.measure"] {
        assert!(with_yes.contains(name), "{name}");
    }
    let noted: BTreeSet<String> = registry["notes"]["yes_from_confirm"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    assert_eq!(with_yes, noted);

    // These lists may grow, never shrink.
    let confirmed = names(rows(&registry).iter().filter(|r| r["confirm"].is_string()));
    for name in [
        "plugin.add",
        "plugin.remove",
        "data.decrypt",
        "data.encrypt",
        "backup.restore",
        "sync.export",
        "sync.import",
        "machine.set",
        "day.send",
        "approvals.decide",
        "exercises.submit",
        "research.page",
    ] {
        assert!(confirmed.contains(name), "{name}");
    }
    // The parser's own list of repeatable options, so a new one is checked.
    let parser: Value = serde_json::from_str(include_str!("../registry/registry.json")).unwrap();
    let mut checked = 0;
    for (name, options) in parser["meta"]["list_options"].as_object().unwrap() {
        let Some(row) = rows(&registry).iter().find(|r| r["name"] == name.as_str()) else {
            continue;
        };
        for arg in options.as_object().unwrap().keys() {
            let many = row["args"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["name"] == arg.as_str() && a["many"] == true);
            assert!(many, "{name} {arg} takes one value only");
            checked += 1;
        }
    }
    assert!(checked >= 20, "{checked}");
}

#[test]
fn decrypt_needs_a_confirm_and_then_opens_the_files() {
    // Keep startup view writes out of the file tree while decrypt scans it.
    let home = action_home("web_cache_seconds: 0\n");
    std::fs::write(home.data.join("profile.yaml"), "name: Synthetic test\n").unwrap();
    let sealed = command(&home, NOW, &["data", "encrypt"]).output().unwrap();
    assert!(sealed.status.success(), "{sealed:?}");
    let profile = || std::fs::read(home.data.join("profile.yaml")).unwrap();
    assert!(profile().starts_with(careerbrew_vault::MAGIC));
    let server = serve(&home, NOW);

    let refused = run(&server, "data.decrypt", json!({"values": {}}));
    assert_eq!(refused.status, 400);
    assert!(refused.body.contains("confirm"), "{}", refused.body);
    assert!(profile().starts_with(careerbrew_vault::MAGIC));

    let body = json!({"values": {}, "confirm": true});
    let (code, output) = ran(&server, "data.decrypt", body);
    assert_eq!(code, 0, "{output}");
    let opened = String::from_utf8(profile()).unwrap();
    assert!(opened.contains("Synthetic test"), "{opened}");
}

#[test]
fn a_failed_ladder_write_reports_only_the_safe_error_to_the_ui() {
    let home = action_home("");
    let log = home.home.join("server-stderr");
    let mut cmd = command(&home, NOW, &["serve", "--port", "0"]);
    cmd.stderr(std::fs::File::create(&log).unwrap());
    let server = start(cmd);
    // A valid id longer than NAME_MAX fails at the filesystem write.
    let id = format!("canary-840-{}", "a".repeat(256));
    let path = home.home.join("ladder.yaml");
    std::fs::write(&path, format!("id: {id}\nlevels: [one]\ncompetencies:\n  - {{id: a, name: A, weight: 1, signals: {{}}, expect: {{one: 1}}}}\n")).unwrap();
    let (code, output) = ran(&server, "ladder.import", json!({"values":{"file":path}}));
    assert_eq!(code, 2, "{output}");
    assert_eq!(
        output,
        "error: could not confirm the ladder write; check ladder list before retrying\n"
    );
    assert!(events(&home).iter().any(|row| row["event"] == "cli.error"
        && row["command"] == "ladder.import"
        && row["error"] == "oserror"
        && row["via"] == "ui"));
    drop(server);
    assert!(std::fs::read_to_string(log).unwrap().is_empty());
}

#[test]
fn failed_actions_hide_usage_and_arguments() {
    // Intentional difference from Python (#3275). Keep the reason without the usage or argv.
    let home = action_home("");
    let server = serve(&home, NOW);
    let reply = run(
        &server,
        "work.project.list",
        json!({"values":{"active":true,"all":true}}),
    );
    assert_eq!(reply.status, 200);
    let done = reply.json();
    assert_eq!(done["exit"], 2);
    assert_eq!(done["argv"], json!([]));
    let reason = done["output"].as_str().unwrap();
    assert!(
        reason.contains("not allowed with argument")
            && reason.contains("--active")
            && reason.contains("--all"),
        "{reason}"
    );
}

#[test]
fn a_bad_value_or_folder_fails_in_the_action_output() {
    let home = action_home("");
    let server = serve(&home, NOW);
    let body = json!({"values": {"name": "demo", "slot": "0"}, "confirm": true});
    assert_eq!(
        ran(&server, "work.project.prd", body),
        (
            2,
            "error: --slot is the plan slot in dev weeks, more than 0 and at most 520 (got 0)\n"
                .to_owned()
        )
    );
    let body = json!({"values": {"active": true, "all": true}});
    let (code, output) = ran(&server, "work.project.list", body);
    assert_eq!(code, 2, "{output}");
    // Intentional difference from Python (#3275). Usage can repeat private arguments.
    assert!(!output.contains("usage:"), "{output}");
    assert!(output.contains("not allowed with argument"), "{output}");
    assert!(!output.lines().any(|line| line == "2"), "{output}");

    let folder = home.data.join("ladder-dir");
    std::fs::create_dir_all(&folder).unwrap();
    let body = json!({"values": {"file": folder.to_str().unwrap()}});
    let (code, output) = ran(&server, "ladder.import", body);
    assert_ne!(code, 0, "{output}");
    assert!(output.contains("that is a folder"), "{output}");
    let logged = events(&home).iter().any(|row| {
        row["event"] == "cli.error"
            && row["command"] == "ladder.import"
            && row["error"] == "isadirectoryerror"
            && row["via"] == "ui"
    });
    assert!(logged, "{:?}", events(&home));
}

#[test]
fn a_failing_action_keeps_its_warning_and_error() {
    let home = action_home("");
    let server = serve(&home, NOW);
    let body = json!({"values": {
        "title": "Synthetic task",
        "link": ["synthetic-link"],
        "due": "notadate"
    }, "confirm": true});
    let (code, output) = ran(&server, "work.task", body);
    assert_eq!(code, 2, "{output}");
    let (warning, error) = output.split_once('\n').unwrap();
    assert!(
        warning.starts_with("warning: --link 'synthetic-link'"),
        "{output}"
    );
    assert!(
        error.contains("due must be a date like") && error.contains("notadate"),
        "{output}"
    );
    assert!(!home.data.join("work/tasks.yaml").exists());
}

#[test]
fn a_confirmed_action_writes_and_a_terminal_only_one_does_not_run() {
    let home = action_home("");
    let server = serve(&home, NOW);
    let refused = run(&server, "secret.set", json!({"values": {"service": "x"}}));
    assert_eq!(refused.status, 400);
    assert!(refused.body.contains("terminal only"), "{}", refused.body);

    let reply = run(
        &server,
        "config.set",
        json!({"values": {"key": "work_end", "value": "18:00"}}),
    )
    .json();
    assert_eq!(reply["exit"], 0, "{reply}");
    assert_eq!(
        reply["argv"],
        json!(["careerbrew", "config", "set", "--", "work_end", "18:00"])
    );
    let output = reply["output"].as_str().unwrap();
    assert!(output.contains("saved to settings.yaml"), "{output}");

    let body = json!({"values": {"role": "corporate"}, "confirm": true});
    let (code, output) = ran(&server, "machine.set", body);
    assert_eq!(code, 0, "{output}");
}

#[test]
fn the_owners_web_app_shows_titles_a_piped_command_does_not() {
    let home = action_home("");
    std::fs::create_dir_all(home.data.join("work")).unwrap();
    std::fs::write(
        home.data.join("work/tasks.yaml"),
        "tasks:\n- {id: t001, title: Ship the invoice export, impact: 4, urgency: 4, estimate_h: 1, status: open}\n",
    )
    .unwrap();
    let server = serve(&home, NOW);
    let (code, output) = ran(&server, "work.focus", json!({"values": {}}));
    assert_eq!(code, 0, "{output}");
    assert!(output.contains("Ship the invoice export"), "{output}");
    let piped = command(&home, NOW, &["work", "focus"]).output().unwrap();
    assert!(piped.status.success(), "{piped:?}");
    let said = String::from_utf8_lossy(&piped.stdout);
    assert!(!said.contains("Ship the invoice export"), "{said}");
}

/// True when a child of `parent` has `word` in its command line.
fn runs_child(parent: u32, word: &str) -> bool {
    let out = std::process::Command::new("ps")
        .args(["-A", "-ww", "-o", "ppid=,args="])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stdout).lines().any(|line| {
        line.trim_start()
            .split_once(' ')
            .is_some_and(|(ppid, args)| ppid == parent.to_string() && args.contains(word))
    })
}

/// One action that waits for the task lock holds up no other request, and
/// each answer has only its own output.
#[test]
fn a_waiting_action_does_not_block_or_mix_with_another() {
    let home = action_home("");
    std::fs::create_dir_all(home.data.join("work")).unwrap();
    std::fs::write(home.data.join("work/tasks.yaml"), "tasks: []\n").unwrap();
    let server = serve(&home, NOW);
    let path = careerbrew_vault::lock::lock_path(&home.data.join("work/tasks.yaml"));
    let held = careerbrew_vault::lock::acquire_exact(&path).unwrap();
    std::thread::scope(|scope| {
        let slow = scope.spawn(|| {
            let body = json!({"values": {"title": "Synthetic task"}, "confirm": true});
            ran(&server, "work.task", body)
        });
        // The slow action must be running before the fast one is sent, or a
        // server that runs one action at a time would pass too.
        let started = (0..300).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            runs_child(server.0.id(), "Synthetic task")
        });
        assert!(started, "the slow action never started");
        let fast = json!({"values": {"key": "work_end", "value": "18:00"}});
        let (code, output) = ran(&server, "config.set", fast);
        assert!(!slow.is_finished(), "the lock did not hold the slow action");
        drop(held);
        assert_eq!(code, 0, "{output}");
        assert!(output.contains("saved to settings.yaml"), "{output}");
        assert!(!output.contains("Synthetic task"), "{output}");
        assert!(!output.contains("added t001"), "{output}");
        let (code, output) = slow.join().unwrap();
        assert_eq!(code, 0, "{output}");
        assert_eq!(output, "added t001\n");
    });
}

#[test]
fn day_scans_skip_a_temp_name_renamed_after_listing() -> std::io::Result<()> {
    use careerbrew_cli::steps::day_entry;
    let dir = tempfile::tempdir()?;
    let target = dir.path().join("pm-shown-2026-10-02.json");
    let tmp = careerbrew_vault::atomic::tmp_for(&target);
    std::fs::write(&tmp, "{}")?;
    let listed = std::fs::read_dir(dir.path())?.next().unwrap()?.path();
    std::fs::rename(&tmp, &target)?;
    assert_eq!(
        listed.symlink_metadata().unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    assert!(day_entry(&listed)?.is_none());
    assert!(day_entry(&target)?.unwrap().is_file());
    assert!(day_entry(&dir.path().join(".other.tmp")).is_err());
    Ok(())
}

#[test]
fn day_plan_returns_the_date_correction_for_bad_input() {
    let home = action_home("");
    store(&home, TOKEN, &chrono::Utc::now().to_rfc3339());
    let server = serve(&home, NOW.trim_end_matches("+00:00"));
    let reply = run(&server, "day.plan", json!({"values":{"date":"nope"}}));
    assert_eq!(reply.status, 400, "{}", reply.body);
    assert!(
        reply
            .body
            .contains("enter a valid calendar or ISO week date"),
        "{}",
        reply.body
    );
    assert!(!reply.body.contains("checkup"));
    assert!(!reply.body.contains("nope"));
}

#[test]
fn day_check_names_a_refused_feed_lock() {
    let home = action_home("");
    std::fs::write(home.data.join("settings.yaml"), "timezone: Etc/UTC\n").unwrap();
    store(&home, TOKEN, &chrono::Utc::now().to_rfc3339());
    std::fs::create_dir_all(home.data.join("work/feed/.lock")).unwrap();
    let server = serve(&home, NOW.trim_end_matches("+00:00"));
    let reply = run(&server, "day.check", json!({"values": {}}));
    assert_eq!(reply.status, 502, "{}", reply.body);
    assert!(reply.body.contains("lock path"), "{}", reply.body);
    assert!(reply.body.contains("careerbrew checkup"), "{}", reply.body);
    assert!(!reply.body.contains("damaged"), "{}", reply.body);
}

/// Each action that needs no value and no confirm, in a fresh home, ends with
/// an exit code and no crash. A hand-over to Python fails here.
#[test]
fn every_action_without_a_value_or_confirm_runs_from_the_web_app() {
    let registry = registry();
    let free: Vec<&str> = rows(&registry)
        .iter()
        .filter(|row| {
            row["ui"] == true
                && row["confirm"].is_null()
                && row.get("route").is_none()
                && !row["args"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|a| a["required"] == true)
        })
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert!(free.len() >= 121, "{}", free.len());
    let mut failed = Vec::new();
    for name in free.into_iter().chain(["day.check", "day.plan"].repeat(2)) {
        // As in Python, the home has no settings of its own: the day actions
        // hand over for keys outside their shape. The token is dated today.
        let home = action_home("");
        let zone = "timezone: Etc/UTC\n";
        let quiet = "start_watch: false\nstart_web: false\n";
        let settings = if name == "start" {
            format!("{zone}{quiet}{FRESH}")
        } else {
            zone.to_owned()
        };
        std::fs::write(home.data.join("settings.yaml"), settings).unwrap();
        store(&home, TOKEN, &chrono::Utc::now().to_rfc3339());
        let fixtures = repo().join("tests/fixtures/http");
        let commands = home.home.join("commands");
        let empty_catalog = home.home.join("empty-exercise-catalog");
        let mut envs = vec![
            ("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap()),
            ("CAREERBREW_NOTIFY", "off"),
            ("CAREERBREW_COMMANDS_DIR", commands.to_str().unwrap()),
            ("BROWSER", "/bin/false"),
        ];
        if name == "exercises.check" {
            // The route census checks dispatch and the reply. Exercise
            // execution has separate tests, so give this action no code to run.
            std::fs::create_dir(&empty_catalog).unwrap();
            envs.push(("CAREERBREW_EXERCISES", empty_catalog.to_str().unwrap()));
        }
        // Python pins a time with no offset; the planner reads no other pin.
        let server = serve_with(&home, NOW.trim_end_matches("+00:00"), &envs);
        // A read past its time limit panics; the other actions still run.
        let asked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let path = format!("/api/actions/{name}");
            let body = json!({"values": {}}).to_string();
            ask_within(&server, 60, "POST", &path, &[token(TOKEN)], &body)
        }));
        if name == "work.live.start" {
            let _ = command(&home, NOW, &["work", "live", "stop"]).output();
        }
        let Ok(reply) = asked else {
            failed.push(format!("{name}: no answer"));
            continue;
        };
        let done: Value = serde_json::from_str(&reply.body).unwrap_or(Value::Null);
        if matches!(name, "day.check" | "day.plan") {
            assert_eq!(done["exit"], 0, "{name}: {}", reply.body);
        }
        let ended = reply.status == 200
            && done["exit"].is_i64()
            && !done["output"].as_str().unwrap_or("").contains("panicked");
        if ended && name == "exercises.check" {
            let out = done["output"].as_str().unwrap();
            match done["exit"].as_i64().unwrap() {
                0 => assert_eq!(out, "exercises: 0 checked, 0 problem(s)\n"),
                1 => assert_eq!(
                    out,
                    format!(
                        "error: {}\n",
                        careerbrew_exercises::runner::NO_PRACTICE_PYTHON
                    )
                ),
                code => panic!("exercises.check exited {code}: {out}"),
            }
        }
        if !ended {
            // #2539: one 502 had no recorded cause. Ask the program the same
            // thing again, and list the home it saw.
            let words: Vec<&str> = name.split('.').collect();
            let again = command(&home, NOW.trim_end_matches("+00:00"), &words)
                .envs(envs.iter().copied())
                .env("CAREERBREW_NATIVE_VIA", "ui")
                .env("CAREERBREW_NATIVE_STDOUT_TTY", "0")
                .output();
            let mut files = Vec::new();
            common::walk(&home.data, &home.data, &mut files);
            failed.push(format!(
                "{name}: {} {}\nrun again: {again:?}\nfiles: {files:?}",
                reply.status, reply.body
            ));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
fn saving_a_job_search_plan_keeps_the_day_actions_available() {
    let home = action_home("");
    let server = serve(&home, NOW);
    let empty = json!({"values": {}});
    let (code, before) = ran(&server, "work.focus", empty.clone());
    assert_eq!(code, 0, "{before}");
    let start = json!({"values": {"start": &NOW[..10]}});
    let (code, output) = ran(&server, "jobs.plan", start);
    assert_eq!(code, 0, "{output}");
    let path = home.data.join("jobs/search-plan.json");
    let saved = std::fs::read(&path).unwrap();
    for name in ["work.focus", "day.pm-grade"] {
        let (code, output) = ran(&server, name, empty.clone());
        assert_eq!(code, 0, "{name}: {output}");
    }
    let send = json!({"values": {}, "confirm": true});
    let (code, output) = ran(&server, "day.send", send);
    assert_eq!(code, 2, "{output}");
    assert!(
        output.contains("careerbrew config set pm_slack"),
        "{output}"
    );
    day_command(
        &home,
        &["start", "--no-refresh", "--no-web", "--no-watch"],
        0,
    );
    assert_eq!(std::fs::read(path).unwrap(), saved);
}

fn day_command(home: &Home, args: &[&str], expected: i32) -> String {
    let now = NOW.trim_end_matches("+00:00");
    let result = command(home, now, args).output().unwrap();
    assert_eq!(result.status.code(), Some(expected), "{args:?}: {result:?}");
    String::from_utf8(result.stdout).unwrap()
}

#[test]
fn day_commands_still_work_after_a_live_cycle_and_a_sent_update() {
    let home = action_home("telemetry_consent: 'yes'\n");
    day_command(&home, &["work", "agent", "event", "reviewer", "Review"], 0);
    day_command(
        &home,
        &["work", "check", "add", "Review", "--every", "1d"],
        0,
    );
    let files = [
        ("jobs/target.yaml", "notice_weeks: 2\n"),
        ("work/outlook-auth.json", "{\"reconnect\":true}"),
        ("work/update-success.json", r#"{"at":1790931600,"clients":{},"heads":{},"root":"sample"}"#),
        ("day/signal-resets.json", r#"{"resets":{"impact|demo":"2026-10-01T09:00:00+00:00"}}"#),
        ("work/live-sources.yaml", "sources: []\n"),
        ("work/live/cycles.jsonl", "{\"cycle\":1,\"ok\":true}\n"),
        ("work/live/review-sessions.json", "{}"),
        ("work/feed/direct-cycle.json", "{\"required\":[\"chat\"]}"),
        ("day/pm-edits.jsonl", "{\"day\":\"2026-10-01\"}\n"),
        ("day/pm-sent-2026-10-01.md", "Review complete\n"),
        ("day/2026-10-01.jsonl", "{\"at\":\"2026-10-01T12:00:00+00:00\",\"id\":\"note:1\",\"kind\":\"note\",\"origin\":\"user\",\"source\":\"evidence\",\"title\":\"Review\"}\n"),
    ];
    for (name, text) in files {
        let path = home.data.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let send = day_command(&home, &["day", "send", "--yes"], 2);
    assert!(send.contains("careerbrew config set pm_slack"), "{send}");
    for args in [
        &["work", "focus"][..],
        &["day", "pm-grade"],
        &["day", "plan"],
        &["start", "--no-refresh", "--no-web", "--no-watch"],
        &["day", "next"],
        &["day", "run"],
        &["day", "history"],
        &["day", "end"],
    ] {
        day_command(&home, args, 0);
    }
    for (name, text) in files {
        assert_eq!(
            std::fs::read_to_string(home.data.join(name)).unwrap(),
            text,
            "{name}"
        );
    }
}

#[test]
fn a_saved_web_draft_and_imported_ladder_survive_the_next_day() {
    let home = action_home("");
    let server = serve(&home, NOW);
    let body = json!({"day": "2026-10-01", "text": "Review complete"});
    let reply = ask(
        &server,
        "POST",
        "/api/pm/draft",
        &[token(TOKEN)],
        &body.to_string(),
    );
    assert_eq!(reply.status, 200, "{}", reply.body);
    let path = home.home.join("ladder.yaml");
    std::fs::write(&path, "id: demo-eng\nlevels: [one]\ncompetencies:\n  - {id: delivery, name: Delivery, weight: 1, signals: {}, expect: {one: 1}}\n").unwrap();
    let (code, output) = ran(&server, "ladder.import", json!({"values":{"file":path}}));
    assert_eq!(code, 0, "{output}");
    drop(server);
    for args in [
        &["start", "--no-refresh", "--no-web", "--no-watch"][..],
        &["work", "focus"],
        &["day", "pm-grade"],
        &["day", "run"],
        &["day", "history"],
        &["day", "end"],
    ] {
        day_command(&home, args, 0);
    }
    assert_eq!(
        std::fs::read_to_string(home.data.join("day/pm-2026-10-01.md")).unwrap(),
        "Review complete"
    );
    assert!(home.data.join("ladders/demo-eng.yaml").is_file());
}

#[test]
fn a_team_plugin_allows_personal_previews_and_corporate_pm_updates() {
    let home = action_home("");
    day_command(
        &home,
        &["plugin", "add", "tests/fixtures/plugin-1249-team"],
        0,
    );
    let preview = day_command(&home, &["jobs", "plan"], 0);
    assert!(preview.contains("nothing was saved"), "{preview}");
    assert!(!home.data.join("jobs/search-plan.json").exists());
    day_command(&home, &["machine", "set", "corporate"], 0);
    day_command(&home, &["day", "pm-grade"], 0);
    let send = day_command(&home, &["day", "send", "--yes"], 2);
    assert!(send.contains("careerbrew config set pm_slack"), "{send}");
    day_command(&home, &["jobs", "plan"], 2);
}

#[test]
fn confirming_an_empty_indie_form_only_shows_progress() {
    let home = action_home("");
    let server = serve(&home, NOW);
    for (name, file) in [
        ("indie.goal", "goal.yaml"),
        ("indie.income", "income.jsonl"),
    ] {
        let (code, output) = ran(&server, name, json!({"values": {}, "confirm": true}));
        assert_eq!(code, 0, "{name}: {output}");
        assert!(!home.data.join("indie").join(file).exists());
    }
}

/// The web form's confirm is the owner's yes for the goal, an income and a
/// typed reading.
#[test]
fn indie_writes_from_the_web_app_need_a_confirm() {
    let home = action_home("");
    let indie = home.data.join("indie");
    std::fs::create_dir_all(&indie).unwrap();
    let bets = "bets:\n  alpha:\n    path: /nonexistent/synthetic-alpha\n    state: active\n";
    std::fs::write(indie.join("bets.yaml"), bets).unwrap();
    let server = serve(&home, NOW);
    for (name, values) in [
        ("indie.goal", json!({"monthly": 2})),
        ("indie.income", json!({"month": "2026-10", "amount": 0})),
        ("indie.measure", json!({"id": "alpha", "value": 0})),
    ] {
        let refused = run(&server, name, json!({ "values": values }));
        assert_eq!(refused.status, 400, "{name}: {}", refused.body);
        assert!(refused.body.contains("confirm to run"), "{}", refused.body);
        let body = json!({"values": values, "confirm": true});
        let (code, output) = ran(&server, name, body);
        assert_eq!(code, 0, "{name}: {output}");
    }
    let rows = |file: &str| -> Vec<Value> {
        let text = std::fs::read_to_string(indie.join(file)).unwrap();
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    };
    let income = rows("income.jsonl");
    assert_eq!(income.len(), 1, "{income:?}");
    assert_eq!(income[0]["month"], "2026-10");
    let readings = rows("measures.jsonl");
    assert_eq!(readings.last().unwrap()["value"].as_f64(), Some(0.0));
}

/// The web action moves and holds the clock that the command line reads.
#[test]
fn the_day_wrap_action_moves_and_holds_the_same_clock() {
    let home = action_home("");
    let server = serve(&home, NOW);
    let view = || -> Value {
        let out = command(&home, NOW, &["day", "wrap", "--json"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let (code, output) = ran(&server, "day.wrap", json!({"values": {"at": "18:10"}}));
    assert_eq!(code, 0, "{output}");
    let moved = view();
    let at = moved["at"].as_str().unwrap();
    assert!(at.starts_with("2026-10-02T18:10"), "{moved}");
    assert_eq!(moved["hold"], false, "{moved}");
    let (code, output) = ran(&server, "day.wrap", json!({"values": {"hold": true}}));
    assert_eq!(code, 0, "{output}");
    let held = view();
    assert_eq!(held["phase"], "held", "{held}");
    assert_eq!(held["hold"], true, "{held}");
}

/// Only the Boolean confirms, and empty text clears a bet's command (#1793).
#[test]
fn a_bet_command_is_cleared_by_empty_text_and_the_word_false_is_no_yes() {
    let home = action_home("");
    let indie = home.data.join("indie");
    std::fs::create_dir_all(&indie).unwrap();
    let bets = "bets:\n  alpha:\n    path: /nonexistent/synthetic-alpha\n    state: proposed\n    measure: echo 5\n";
    let file = indie.join("bets.yaml");
    std::fs::write(&file, bets).unwrap();
    let server = serve(&home, NOW);
    let values = json!({"id": "alpha", "measure": "", "yes": true});
    for confirm in [json!("false"), json!("true"), json!(1)] {
        let body = json!({"values": values, "confirm": confirm});
        let refused = run(&server, "indie.bet", body);
        assert_eq!(refused.status, 400, "{confirm}: {}", refused.body);
        assert!(refused.body.contains("confirm to run"), "{}", refused.body);
    }
    assert!(std::fs::read_to_string(&file).unwrap().contains("echo 5"));
    let body = json!({"values": values, "confirm": true});
    let (code, output) = ran(&server, "indie.bet", body);
    assert_eq!(code, 0, "{output}");
    let saved = std::fs::read_to_string(&file).unwrap();
    assert!(!saved.contains("echo 5"), "{saved}");
}

#[test]
fn damaged_board_keeps_live_file_claims_in_cli_and_web_output() {
    let home = action_home("");
    let work = home.data.join("work");
    std::fs::create_dir_all(&work).unwrap();
    let sessions = json!({
        "sessions":[{"id":"worker","project":"sample","day":"2026-10-02","started":NOW,"ended":""}],
        "claims":[{"resource":"file:notes.md","session":"worker","at":NOW,"until":"2026-10-02T10:00:00+00:00"}]
    });
    std::fs::write(work.join("sessions.json"), sessions.to_string()).unwrap();
    let list = |json: bool| {
        let mut cmd = command(&home, NOW, &["work", "claim", "list"]);
        cmd.env("CAREERBREW_NATIVE_STDOUT_TTY", "1");
        if json {
            cmd.arg("--json");
        }
        cmd.output().unwrap()
    };
    let before = [list(false), list(true)];
    std::fs::write(work.join("board.jsonl"), b"{\"id\":").unwrap();
    for (json, original) in [false, true].into_iter().zip(before) {
        assert!(original.status.success());
        assert!(String::from_utf8_lossy(&original.stdout).contains("file:notes.md"));
        let partial = list(json);
        assert_eq!(partial.status.code(), Some(1));
        assert_eq!(partial.stdout, original.stdout);
        assert!(String::from_utf8_lossy(&partial.stderr).contains("damaged"));
    }
    let server = serve(&home, NOW);
    let (code, output) = ran(&server, "work.claim.list", json!({"values":{}}));
    assert_eq!(code, 1);
    assert!(
        output.contains("file:notes.md") && output.contains("damaged"),
        "{output}"
    );
}
