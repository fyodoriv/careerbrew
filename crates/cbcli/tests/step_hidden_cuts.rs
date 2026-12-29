//! #2909: a saved term is hidden before a text is cut, so no part of it shows.
//! Each case puts a made-up term across one cut and runs the command. Python
//! has no answer to compare: it cuts first. No Python runs.
mod port_home;

use careerbrew_web::http::Request;
use careerbrew_web::server::Outcome;
use port_home::{Home, Ran};
use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::process::Stdio;

const NOW: &str = "2026-10-20T09:00:00";
const TERM: (&str, &str) = ("sensitive-terms.txt", "Zorblatt\n");
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");

/// Exercise library entry points in one synthetic data folder.
fn saved_text_and_diagnostics_hide_fragments_but_keep_keys() {
    use careerbrew_feed::{feed, transcript};
    use careerbrew_live::{notify, review};
    let doc = format!(
        "## Problem\n- {}\n## Open questions\n- {}\n",
        across(60),
        across(60)
    );
    let home = home(&[("draft.md", &doc)]);
    let _state = home.front(NOW);
    let event = json!({"id": across(200), "at":"2026-10-20T09:00:00Z",
        "title":across(200), "text":across(20000), "actor_id": across(120)});
    let row = feed::clean(&event, "event").unwrap();
    assert!(row["id"].as_str().unwrap().ends_with("Zorb"));
    assert!(row["actor_id"].as_str().unwrap().ends_with("Zorb"));
    let task = notify::task_record(&home.data, "Plan", "test", &across(300), "open", &[]).unwrap();
    let prd = careerbrew_learn::cli::project_prd(
        &home.data,
        "demo",
        Some(&home.data.join("draft.md")),
        None,
    )
    .unwrap();
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let teacher = careerbrew_teacher::Ctx::from_env(
        &repo,
        careerbrew_teacher::seams::Seams::synthetic(&repo).unwrap(),
    )
    .unwrap();
    let feedback =
        careerbrew_teacher::teacher::feedback(&teacher, &across(2000), "practice", None).unwrap();
    let goals = careerbrew_teacher::goals::set_long_term(
        &teacher,
        &[json!({"id":"raw","text":across(300)})],
    )
    .unwrap();
    let bad_kind =
        careerbrew_workexec::watch::add(&home.data, &across(20), "id", "", "").unwrap_err();
    let bad_id = careerbrew_workexec::watch::stop(&home.data, &across(40), "", false).unwrap_err();
    home.write(
        "commands/standup.md",
        &format!("---\ndescription: {}\n---\n", across(160)),
    );
    let resolved =
        careerbrew_workday::steps::resolve("/standup", std::slice::from_ref(&home.data)).unwrap();
    home.write(
        "commands/standup.md",
        "---\ndescription: Keep Zorblatt. Then stop.\n---\n",
    );
    let short =
        careerbrew_workday::steps::resolve("/standup", std::slice::from_ref(&home.data)).unwrap();
    assert_eq!(short["description"], "Keep Zorblatt.");
    let mut invalid = event.clone();
    invalid["source"] = json!(across(40));
    let mut leaks = Vec::new();
    for (site, shown) in [
        ("workflow", resolved["description"].to_string()),
        (
            "event source",
            feed::clean(&invalid, "event").unwrap_err().message,
        ),
        (
            "live source",
            careerbrew_live::live::check_source(&json!({"name":across(40)}), "source")
                .unwrap_err()
                .message,
        ),
        ("teacher", feedback["text"].to_string()),
        ("goals", goals.to_string()),
        ("kind", bad_kind.message),
        ("id", bad_id.message),
        ("title", row["title"].to_string()),
        ("text", row["text"].to_string()),
        ("why", task["why"].to_string()),
        (
            "source",
            feed::source_name(&across(40)).unwrap_err().message,
        ),
        ("time", feed::utc(&json!(across(40))).unwrap_err().message),
        (
            "since",
            transcript::since_cut(&across(40)).unwrap_err().message,
        ),
        (
            "review",
            review::parse_url(&across(80)).unwrap_err().message,
        ),
        ("prd", prd.stdout),
    ] {
        assert!(shown.contains("qqqq"), "{site} was not reached");
        if shown.to_lowercase().contains("zorb") {
            leaks.push(site);
        }
    }
    assert!(leaks.is_empty(), "partial terms in {leaks:?}");
    let before = home.read("work/tasks.yaml");
    let path = home.data.join(TERM.0);
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(path).unwrap();
    assert!(feed::clean(&event, "event").is_err());
    assert!(notify::task_record(&home.data, "Second", "test", &across(300), "open", &[]).is_err());
    assert_eq!(home.read("work/tasks.yaml"), before);
}

/// A text whose plain cut at `limit` keeps the first four letters of the term.
fn across(limit: usize) -> String {
    format!("{} Zorblatt", "q".repeat(limit - 5))
}

/// `across` with a fixed start, for a text that must hold some words.
fn across_after(start: &str, limit: usize) -> String {
    format!("{start}{} Zorblatt", "q".repeat(limit - 5 - start.len()))
}

fn home(files: &[(&str, &str)]) -> Home {
    let mut all = vec![TERM, SETTINGS];
    all.extend_from_slice(files);
    Home::new(&all)
}

/// Every file under `dir`, with its text.
fn texts(dir: &Path, found: &mut Vec<(String, String)>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            texts(&path, found);
        } else {
            let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
            found.push((path.to_string_lossy().into_owned(), text));
        }
    }
}

/// No part of the term in the output, nor in any file but the `seeded` ones.
fn no_part(home: &Home, ran: &Ran, seeded: &[&str]) {
    let (_, out, err) = ran;
    assert!(!out.to_lowercase().contains("zorb"), "stdout: {out}");
    assert!(!err.to_lowercase().contains("zorb"), "stderr: {err}");
    let mut found = Vec::new();
    texts(&home.data, &mut found);
    for (path, text) in found {
        if path.ends_with("sensitive-terms.txt") || seeded.iter().any(|end| path.ends_with(end)) {
            continue;
        }
        assert!(!text.to_lowercase().contains("zorb"), "{path}: {text}");
    }
}

/// The command reached the cut: its text is in the output or in `file`.
fn reached(home: &Home, ran: &Ran, file: &str) {
    let said = if file.is_empty() {
        format!("{}{}", ran.1, ran.2)
    } else {
        std::fs::read_to_string(home.data.join(file))
            .unwrap_or_else(|error| panic!("{file}: {error}: {ran:?}"))
    };
    assert!(said.contains("qqqqqqqq"), "{file}: {said} {ran:?}");
}

fn run(home: &Home, args: &[&str]) -> Ran {
    home.run_with(NOW, &[("CAREERBREW_NATIVE_STDOUT_TTY", "1")], args)
}

/// Run, then check the cut was reached and left no part of the term.
fn hidden_in(home: &Home, args: &[&str], file: &str, seeded: &[&str]) {
    let ran = run(home, args);
    reached(home, &ran, file);
    no_part(home, &ran, seeded);
}

#[test]
fn a_refused_claim_or_agent_name_shows_no_part_of_a_term() {
    let home = home(&[]);
    let resource = across(40);
    let take = ["work", "claim", "take", &resource, "--session", "sess-1"];
    hidden_in(&home, &take, "", &[]);
    let release = ["work", "claim", "release", &resource, "--session", "sess-1"];
    hidden_in(&home, &release, "", &[]);
    let agent = across(60);
    hidden_in(
        &home,
        &["work", "agent", "event", &agent, "Synthetic"],
        "",
        &[],
    );
}

#[test]
fn an_echoed_loop_id_or_step_shows_no_part_of_a_term() {
    let home = home(&[]);
    let text = across(40);
    let add = ["day", "loop", "add", "--kind", "cron", "--id", &text];
    hidden_in(&home, &add, "", &[]);
    let step = [
        "day", "loop", "add", "--kind", "cron", "--id", "c9", "--step", &text,
    ];
    hidden_in(&home, &step, "", &[]);
    hidden_in(&home, &["day", "loop", "stop", "--id", &text], "", &[]);
}

#[test]
fn saved_feedback_holds_no_part_of_a_term() {
    let home = home(&[]);
    let (text, step) = (across(2000), across(30));
    let args = ["teach", "feedback", &text, "--step", &step];
    hidden_in(&home, &args, "teach/feedback.jsonl", &[]);
}

#[test]
fn an_unknown_sessions_page_key_shows_no_part_of_a_term() {
    let home = home(&[]);
    let input = json!({"sessions": [], across(40): 1}).to_string();
    let mut command = home.command(NOW, &[], &["day", "sessions-page"]);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let ran = (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    );
    reached(&home, &ran, "");
    no_part(&home, &ran, &[]);
}

#[test]
fn inbox_items_from_a_task_hold_no_part_of_a_term() {
    let (title, why) = (across(500), across(500));
    let tasks = format!(
        "tasks:\n- id: t001\n  title: {title}\n  status: proposed\n  source: agent\n  why: {why}\n"
    );
    let home = home(&[("work/tasks.yaml", &tasks)]);
    hidden_in(
        &home,
        &["day", "inbox"],
        "day/inbox.json",
        &["work/tasks.yaml"],
    );
}

#[test]
fn an_old_task_link_holds_no_part_of_a_term() {
    let link = across_after("https://example.com/", 300);
    let tasks = format!(
        "tasks:\n- id: t001\n  title: Synthetic old task\n  status: open\n  source: user\n  link: {link}\n"
    );
    let home = home(&[("work/tasks.yaml", &tasks)]);
    let args = [
        "work",
        "task",
        "Synthetic new task",
        "--source",
        "agent",
        "--why",
        "Synthetic reason",
    ];
    let ran = run(&home, &args);
    let saved = home.read("work/tasks.yaml");
    // The whole file: YAML folds a long link over two lines.
    assert!(
        saved.contains("https://example.com/qqqqqqqq"),
        "{saved} {ran:?}"
    );
    assert!(!saved.to_lowercase().contains("zorb"), "{saved}");
}

#[test]
fn a_new_agent_task_item_holds_no_part_of_a_term() {
    let home = home(&[]);
    let (title, why) = (across(500), across(300));
    let args = ["work", "task", &title, "--source", "agent", "--why", &why];
    let ran = run(&home, &args);
    reached(&home, &ran, "day/inbox.json");
    let saved = home.read("day/inbox.json");
    assert!(!saved.to_lowercase().contains("zorb"), "{saved}");
}

#[test]
fn a_scanned_promise_holds_no_part_of_a_term() {
    let channel = across(79);
    let said = format!("I will {}.", across(120));
    let event = json!({"id": "e1", "source": "slack", "kind": "message",
        "at": "2026-10-19T09:00:00+00:00", "actor": "me", "channel": channel,
        "thread": "e1", "title": "You wrote"});
    let original = json!({"id": "e1", "text": said});
    let home = home(&[
        ("work/feed/events.jsonl", &format!("{event}\n")),
        ("work/feed/originals.jsonl", &format!("{original}\n")),
    ]);
    hidden_in(
        &home,
        &["work", "promise", "scan"],
        "work/projects.yaml",
        &["work/feed/events.jsonl", "work/feed/originals.jsonl"],
    );
}

#[test]
fn an_absorbed_file_holds_no_part_of_a_term() {
    let home = home(&[]);
    home.ok(
        NOW,
        &[
            "work",
            "project",
            "add",
            "billing",
            "--memory",
            "work/notes.md",
        ],
    );
    let file = home.base.join("notes.md");
    std::fs::write(&file, format!("{}\n", across_after("decided ", 200))).unwrap();
    let args = [
        "work",
        "project",
        "absorb",
        "billing",
        file.to_str().unwrap(),
    ];
    hidden_in(&home, &args, "work/notes.md", &[]);
}

#[test]
fn an_absorbed_pull_request_title_holds_no_part_of_a_term() {
    for limit in [80, 120] {
        let home = home(&[(
            "work/connectors.yaml",
            "connectors: [{kind: github, token: 'env:CB_SYNTH_ITEM'}]\n",
        )]);
        let replies = home.base.join("replies");
        std::fs::create_dir_all(replies.join("api.github.com")).unwrap();
        let reply = json!({"number": 41, "title": across(limit), "state": "closed",
            "merged_at": "2026-10-19T08:00:00Z", "updated_at": "2026-10-19T08:00:00Z"});
        std::fs::write(
            replies.join("api.github.com/repos_acme_billing_pulls_41.json"),
            reply.to_string(),
        )
        .unwrap();
        home.ok(
            NOW,
            &[
                "work",
                "project",
                "add",
                "billing",
                "--memory",
                "work/notes.md",
            ],
        );
        let envs = [
            ("CAREERBREW_NATIVE_STDOUT_TTY", "1"),
            ("CAREERBREW_HTTP_FIXTURES", replies.to_str().unwrap()),
            ("CB_SYNTH_ITEM", "synthetic"),
        ];
        let url = "https://github.com/acme/billing/pull/41";
        let ran = home.run_with(NOW, &envs, &["work", "project", "absorb", "billing", url]);
        reached(&home, &ran, "work/notes.md");
        // A note line shorter than its cut keeps the whole term, as saved
        // data does. Only a part of it shows a cut before the hiding.
        let notes = home.read("work/notes.md");
        for text in [notes, ran.1.clone(), ran.2.clone()] {
            let rest = text.to_lowercase().replace("zorblatt", "");
            assert!(!rest.contains("zorb"), "{text}");
        }
    }
}

fn standup_rows(home: &Home, row: &Value) -> String {
    let file = home.base.join("rows.json");
    std::fs::write(&file, json!({"rows": [row]}).to_string()).unwrap();
    file.to_str().unwrap().to_owned()
}

/// The saved project, aliases, repos and keys of a row (#2910).
#[test]
fn saved_row_names_hold_no_part_of_a_term() {
    let home = home(&[]);
    let name = across(120);
    let row = json!({"title": "Synthetic row", "status": "In progress", "project": name,
        "aliases": [name], "repos": [name]});
    let rows = standup_rows(&home, &row);
    let args = ["work", "standup", "--rows", &rows];
    hidden_in(&home, &args, "work/standup.json", &[]);
}

/// A key that is not a ticket key is echoed cut at 40.
#[test]
fn a_refused_row_key_shows_no_part_of_a_term() {
    let home = home(&[]);
    let row = json!({"title": "Synthetic row", "status": "In progress", "keys": [across(40)]});
    let rows = standup_rows(&home, &row);
    hidden_in(&home, &["work", "standup", "--rows", &rows], "", &[]);
}

/// A row an older version saved with the plain cut still takes its note.
#[test]
fn a_row_with_an_old_cut_title_is_still_known() {
    let name = across(200);
    let old: String = name.chars().take(200).collect();
    let saved = json!({"saved_at": "2026-10-20T08:00:00+00:00",
        "rows": [{"title": old, "status": "In progress"}], "groups": []});
    let home = home(&[("work/standup.json", &saved.to_string())]);
    let talk = home.base.join("talk.json");
    std::fs::write(&talk, json!({ &name: ["Synthetic point"] }).to_string()).unwrap();
    let (code, out, err) = run(
        &home,
        &["work", "standup", "--talk", talk.to_str().unwrap()],
    );
    assert_eq!(code, 0, "{out}{err}");
}

/// The refusal for an unknown session names the target after hiding (#2910).
#[test]
fn an_unknown_handoff_session_shows_no_part_of_a_term() {
    let home = home(&[]);
    let target = across(64);
    let args = ["work", "session", "handoff", &target, "Synthetic handoff"];
    hidden_in(&home, &args, "", &[]);
}

/// A list of terms that cannot be read stops the command before any text.
#[test]
fn unreadable_terms_stop_the_command_and_print_no_value() {
    let home = Home::new(&[SETTINGS]);
    std::fs::create_dir_all(home.data.join("sensitive-terms.txt")).unwrap();
    let text = across(40);
    let ran = run(
        &home,
        &["day", "loop", "add", "--kind", "cron", "--id", &text],
    );
    assert_ne!(ran.0, 0, "{ran:?}");
    let said = format!("{}{}", ran.1, ran.2).to_lowercase();
    assert!(
        !said.contains("zorb") && !said.contains("qqqqqqqq"),
        "{said}"
    );
}

/// The standup rows and the PM draft never fall back to an empty list. The
/// data folder is not `CAREERBREW_HOME` here, so its terms cannot be read.
#[test]
fn the_library_readers_stop_when_the_terms_cannot_be_read() {
    let home = home(&[(
        "work/standup.json",
        r#"{"rows":[{"title":"Synthetic row","status":"In progress"}]}"#,
    )]);
    assert_eq!(careerbrew_day::standup::load_rows(&home.data), None);
    let workday = |_: chrono::NaiveDate| true;
    let built = careerbrew_day::pm_report::build(&home.data, &json!({}), &[], &workday);
    let error = built.expect_err("the draft was built without the terms");
    assert!(
        format!("{error:?}").contains("CAREERBREW_HOME"),
        "{error:?}"
    );
}

/// The front's status for a POST with a JSON body.
fn post(home: &Home, path: &str, body: &Value) -> u16 {
    let body = body.to_string();
    let request = Request {
        method: "POST".into(),
        target: path.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic-token".into()),
            ("Content-Length".into(), body.len().to_string()),
        ],
        http09: false,
    };
    match home.front(NOW).handle(&request, body.as_bytes()) {
        Outcome::Answer(response) => response.status,
        Outcome::Forward(_) => panic!("{path}: forwarded"),
    }
}

/// #3182: unlike Python, keep the whole task address on every save.
fn task_links_survive_import_and_a_web_save() {
    use careerbrew_day::inbox;
    use careerbrew_projects::priorities;

    let home = home(&[]);
    let url = format!("https://example.com/{}z", "a".repeat(280));
    assert_eq!(url.chars().count(), 301);
    let labeled = format!("ticket={url}");
    let suggestion = inbox::suggestion(
        "demo",
        ["plan", "why", "ok", "", "task", &labeled],
        NOW,
        &[],
    )
    .unwrap()
    .unwrap();
    let imported = inbox::cstr(&suggestion.row, "link").unwrap();
    assert_eq!(priorities::parse_link(imported)["url"], url);
    assert_eq!(priorities::parse_link(&url)["url"], url);

    let hidden = across_after("https://example.com/", 300);
    let args = [
        "work", "task", "Plan", "--source", "agent", "--why", "test", "--link", &labeled, "--link",
        &hidden,
    ];
    let ran = run(&home, &args);
    assert_eq!(ran.0, 0, "{ran:?}");
    let read = || careerbrew_setup::value::yaml_read(&home.read("work/tasks.yaml")).unwrap();
    let saved = read();
    let links = &saved["tasks"][0]["links"];
    assert_eq!(links[0]["url"], url);
    assert!(!links[1]["url"].as_str().unwrap().contains("Zorb"));
    assert_eq!(post(&home, "/api/tasks", &json!({"title":"Next"})), 200);
    assert_eq!(read()["tasks"][0]["links"], *links);
    for body in [
        json!({"title":"Lost","link":url}),
        json!({"title":"Lost","links":[url]}),
    ] {
        assert_eq!(post(&home, "/api/tasks", &body), 400);
        assert_eq!(read()["tasks"].as_array().unwrap().len(), 2);
    }
    priorities::add(
        &home.data,
        "Imported",
        3,
        3,
        json!(1),
        None,
        &[imported.to_owned()],
    )
    .unwrap();
    assert_eq!(read()["tasks"][2]["links"][0]["url"], url);
}

/// #3146: the command, the web page and the teacher each kept 2,000 characters.
fn long_feedback_is_saved_whole_by_every_route() {
    let home = home(&[]);
    let words = format!("{} Stop repeating this exercise.", "a".repeat(2000));
    home.ok(NOW, &["teach", "feedback", &words]);
    let body = json!({"text": words, "step": "practice"});
    assert_eq!(post(&home, "/api/teach/feedback", &body), 200);
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let seams = careerbrew_teacher::seams::Seams::synthetic(&repo).unwrap();
    let teacher = careerbrew_teacher::Ctx::from_env(&repo, seams).unwrap();
    careerbrew_teacher::teacher::feedback(&teacher, &words, "practice", None).unwrap();
    let saved = home.read("teach/feedback.jsonl");
    assert_eq!(
        saved.matches("Stop repeating this exercise.").count(),
        3,
        "{saved}"
    );
}

// One test: the front reads process-wide variables.
#[test]
fn web_feedback_titles_and_card_notes_hold_no_part_of_a_term() {
    task_links_survive_import_and_a_web_save();
    reader_cuts();
    long_feedback_is_saved_whole_by_every_route();
    saved_text_and_diagnostics_hide_fragments_but_keep_keys();
    let cards = "cards:\n- id: me-x\n  match: []\n";
    let home = home(&[("tutor/private-explanations.yaml", cards)]);
    // Intentional difference #3203: Python lost instructions after character 200.
    let title = format!("{} — do not deploy before Friday", "a".repeat(200));
    let task = json!({"title": title, "hours": 1});
    assert_eq!(post(&home, "/api/tasks", &task), 200);
    let saved = careerbrew_setup::value::yaml_read(&home.read("work/tasks.yaml")).unwrap();
    assert_eq!(saved["tasks"][0]["title"], title);
    assert_eq!(
        post(
            &home,
            "/api/goals",
            &json!({"long_term":[{"id":"raw","text":across(300)}]})
        ),
        200
    );
    assert!(!home.read("goals.yaml").contains("Zorb"));
    let feedback = json!({"text": across(2000), "step": across(30)});
    assert_eq!(post(&home, "/api/teach/feedback", &feedback), 200);
    assert_eq!(
        post(&home, "/api/tasks", &json!({"title": across(200)})),
        200
    );
    let note = json!({"note": across(500)});
    assert_eq!(post(&home, "/api/explanations/me-x/flag", &note), 200);
    for file in [
        "teach/feedback.jsonl",
        "work/tasks.yaml",
        "tutor/explanation-flags.json",
    ] {
        let saved = home.read(file);
        assert!(saved.contains("qqqqqqqq"), "{file}: {saved}");
        assert!(!saved.to_lowercase().contains("zorb"), "{file}: {saved}");
    }
}

#[test]
fn a_day_log_title_holds_no_part_of_a_term() {
    let row = json!({"id": "pr:1", "at": "2026-10-20T08:00", "kind": "pr",
        "title": across(160), "source": "github", "origin": "user"});
    let rows = format!("{row}\n");
    let home = home(&[("day/2026-10-20.jsonl", &rows)]);
    hidden_in(
        &home,
        &["day", "log"],
        "day/log-2026-10-20.md",
        &["day/2026-10-20.jsonl"],
    );
}

/// Intentional difference from Python. A cut must never expose half a term.
/// Run with the other front cases because they share process variables.
fn reader_cuts() {
    use careerbrew_voice::judge;
    let news = format!("<title>{}</title>", across(240));
    let plan = json!({"version":1, "before_start":across(600),
        "measures":[{"pivot":across(600)+" 2","command":"careerbrew jobs week"}],
        "resources":[{"gap":"a","resource":"b","link":"https://example.com/Zorblatt"}]});
    let good = home(&[
        ("out/reports/job-trends-2026-10-10.html", &news),
        ("out/reports/job-switch-2026-10-10.json", &plan.to_string()),
    ]);
    let (status, body) = good.get(NOW, "/api/jobs/search").expect("native center");
    assert_eq!(status, 200, "{body}");
    let plan = &body["switch"];
    assert_eq!(plan["resources"][0]["link"], "https://example.com/Zorblatt");
    assert!(!plan["plan_problems"]
        .to_string()
        .contains("pivot has no number"));
    let reply = json!({"verdict":"PASS","evidence":across(300)}).to_string();
    let terms = careerbrew_setup::redaction::terms_for_print(&good.data).unwrap();
    let evidence = judge::parse_verdict(&reply).unwrap().evidence;
    let fallback = judge::parse_verdict(&across_after("FAIL ", 300))
        .unwrap()
        .evidence;
    let detail = careerbrew_setup::preflight::failure_detail("1", across(200).as_bytes(), &terms);
    let script = format!("echo '{}'", across(199));
    let board = careerbrew_day::board::text(
        &["/bin/sh", "-c", &script],
        careerbrew_day::board::DEADLINE,
        &terms,
    );
    for shown in [
        body["news"]["title"].as_str().unwrap(),
        plan["before_start"].as_str().unwrap(),
        plan["measures"][0]["pivot"].as_str().unwrap(),
        &detail,
        &board,
        &evidence,
        &fallback,
    ] {
        assert!(shown.contains("qqqq") && !shown.contains("Zorb"), "{shown}");
    }

    for file in [
        "job-trends-2026-10-10.html",
        "job-switch-2026-10-10.json",
        "indie",
    ] {
        let bad = Home::new(&[SETTINGS]);
        std::fs::create_dir_all(bad.data.join(TERM.0)).unwrap();
        let path = if file == "indie" {
            "/api/indie"
        } else {
            bad.write(
                &format!("out/reports/{file}"),
                &good.read(&format!("out/reports/{file}")),
            );
            "/api/jobs/search"
        };
        let (status, body) = bad.get(NOW, path).expect("never forward a privacy error");
        assert_eq!(status, 500, "{file} {body}");
        repair_message(&body.to_string());
    }
    let bad = Home::new(&[SETTINGS]);
    std::fs::create_dir_all(bad.data.join(TERM.0)).unwrap();
    let _state = bad.front(NOW);
    repair_message(&judge::parse_verdict(&reply).unwrap_err().message);
    for args in [&["__board"][..], &["day", "start", "--update-only"]] {
        let (code, out, err) = run(&bad, args);
        assert_ne!(code, 0);
        repair_message(&format!("{out}{err}"));
    }
}

fn repair_message(text: &str) {
    assert!(
        text.contains("sensitive-terms.txt") && text.contains("fix:"),
        "{text}"
    );
    assert!(!text.contains("qqqq") && !text.contains("Zorb"));
}

#[test]
fn indie_terminal_hides_both_overlapping_terms() {
    let home = Home::new(&[
        SETTINGS,
        ("sensitive-terms.txt", "indie dashboard\ndashboard: 0\n"),
    ]);
    let text = home.ok(NOW, &["indie", "dashboard"]);
    assert!(text.starts_with("[REDACTED] project(s)"), "{text}");
}
