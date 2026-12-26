//! Standup report and Indie privacy proofs for the Part D unit test map (#2088).
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
mod port_home;

use common::{base, repo, Setup};
use serde_json::{json, Value};
use std::process::Command;

const NOW: &str = "2026-10-19T09:00:00-04:00";
const PATH: &str = "/api/standup";
const SETTINGS: &str =
    "timezone: America/Toronto\nstandup_tz: America/Toronto\nstandup_me: ['Jane Doe']\n";
// The native web front reads the data folder and clock from the test process.
static WEB_HOME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn jsonl(rows: &[Value]) -> String {
    rows.iter().map(|row| format!("{row}\n")).collect()
}

#[test]
fn standup_keeps_distinct_actions_and_merges_copies() {
    let _home = WEB_HOME.lock().unwrap();
    common::strict_here(NOW);
    let rows = json!({
        "rows": [
            {"title":"Order <export>", "status":"In review", "owner":"Jane Doe", "keys":["PROJ-21"], "aliases":["export"]},
            {"title":"Billing", "owner":"Sam", "project":"billing"},
            {"title":"No project", "owner":"me", "project":null}
        ],
        "groups": [
            {"label":"Tooling", "repos":["tools"], "never_rows":true},
            {"label":"Reviews", "aliases":["reviewed"]}
        ],
        "saved_at":"2026-10-19T09:00:00-04:00"
    });
    let evidence = |id: &str, kind: &str, repo: &str, title: &str, url: &str| json!({"id":id,"kind":kind,"repo":repo,"title":title,"url":url,"at":"2026-10-16T13:00:00-04:00","tags":[],"origin":"user"});
    let feed = |id: &str, kind: &str, url: &str, title: &str, project: Value| json!({"id":id,"source":"github","kind":kind,"url":url,"title":title,"project":project,"actor":"me","at":"2026-10-16T18:30:00Z"});
    let pr = "https://github.example.com/synthetic/shop/pull/12";
    let evidence_rows = jsonl(&[
        evidence(
            "pr:synthetic/shop#12",
            "pr",
            "synthetic/shop",
            "PROJ-21 Add export endpoint",
            pr,
        ),
        evidence(
            "git:shop:123abc",
            "commit",
            "shop",
            "PROJ-21 Add export endpoint (#12)",
            "",
        ),
        evidence(
            "git:tools:456def",
            "commit",
            "tools",
            "feat: export tool",
            "",
        ),
        evidence(
            "git:shop:111aaa",
            "commit",
            "shop",
            "fix: decode UTF-8 files",
            "",
        ),
        evidence(
            "git:shop:222bbb",
            "commit",
            "shop",
            "fix: decode UTF-8 files",
            "",
        ),
        evidence("note:1", "note", "shop", "Reviewed a queue design", ""),
        evidence("note:2", "note", "shop", "Reviewed a queue design", ""),
    ]);
    let feed_rows = jsonl(&[
        feed(
            "gh:merge:12",
            "merge",
            pr,
            "Merged pull request #12",
            json!(null),
        ),
        feed(
            "gh:1",
            "transition",
            "https://example.com/PROJ-21",
            "Moved a ticket to review",
            json!(""),
        ),
        feed(
            "gh:2",
            "transition",
            "https://example.com/PROJ-22",
            "Moved a ticket to review",
            json!("Billing"),
        ),
        feed(
            "gh:3",
            "transition",
            "https://example.com/PROJ-23",
            "<script>SYNTHETIC</script>",
            json!(""),
        ),
    ]);
    let stored = rows.to_string();
    let files = [
        (".plaintext", ""),
        ("settings.yaml", SETTINGS),
        ("work/standup.json", stored.as_str()),
        ("work/evidence.jsonl", evidence_rows.as_str()),
        ("work/feed/events.jsonl", feed_rows.as_str()),
    ];
    let input = files.map(|(path, body)| (path, &*body.to_owned().leak()));
    let home = oracle::prepare_setup(&Setup {
        id: "standup-reports",
        cli: &[],
        files: Box::leak(Box::new(input)),
    });
    let record = |body: &Value| {
        json!({
            "since": body["window"]["since"], "rows": body["rows"], "groups": body["groups"],
            "hidden": body["hidden"], "counts": body["counts"], "has_rows": body["has_rows"],
        })
    };
    let want = oracle::answer(
        "standup-report",
        oracle::start(&home, &["GET", PATH]),
        || {
            let mut cmd = Command::new(repo().join(".venv/bin/python"));
            base(&mut cmd, &home);
            let output = cmd.args(["-c", "import json; from careerbrew.server import standup_view; print(json.dumps(standup_view()))"]).output().unwrap();
            assert!(output.status.success(), "{output:?}");
            record(&serde_json::from_slice(&output.stdout).unwrap())
        },
    );
    let native = port_home::Home::new(&files);
    let (status, body) = native.get(NOW, PATH).expect("native standup view");
    assert_eq!(status, 200, "{body}");
    assert_eq!(record(&body), want);
    assert!(body["page"]
        .as_str()
        .unwrap()
        .ends_with("/out/standup.html"));

    let (code, printed, err) = native.run(NOW, &["work", "standup", "--show"]);
    assert_eq!(code, 0, "{printed}{err}");
    assert!(
        printed.contains("titles hidden") && printed.contains("out/standup.html"),
        "{printed}"
    );
    assert!(
        !printed.contains("Order <export>") && !printed.contains("Add export endpoint"),
        "{printed}"
    );
    let page = native.read("out/standup.html");
    assert!(
        page.contains("Order &lt;export&gt;") && !page.contains("<script>"),
        "{page}"
    );
}

#[test]
fn indie_dashboard_reveals_values_only_in_the_owner_view() {
    let _home = WEB_HOME.lock().unwrap();
    let bets = "bets:\n  synthetic:\n    path: /nonexistent/synthetic-indie\n    state: active\n    hypothesis: CANARY-INDIE-HYPOTHESIS\n    goal: CANARY-INDIE-GOAL\n";
    let facts = concat!(
        "{\"bet\":\"synthetic\",\"field\":\"users\",\"source\":\"typed\",\"at\":\"2026-10-15T09:00:00Z\",\"value\":4321}\n",
        "{\"bet\":\"synthetic\",\"field\":\"mrr\",\"source\":\"typed\",\"at\":\"2026-10-15T09:00:00Z\",\"value\":8765}\n",
    );
    let home = port_home::Home::new(&[
        ("indie/bets.yaml", bets),
        ("indie/facts.jsonl", facts),
        (
            "indie/income.jsonl",
            "{\"bet\":\"synthetic\",\"month\":\"2026-09\",\"amount\":27183}\n",
        ),
    ]);
    for args in [
        &["indie", "dashboard"][..],
        &["indie", "dashboard", "--json"],
    ] {
        let (code, out, err) = home.run_with(NOW, &[("CAREERBREW_EVENTS", "on")], args);
        assert_eq!(code, 0, "{args:?}: {out}{err}");
        let log = home.read("logs/events.jsonl");
        assert!(log.contains("indie.dashboard"), "{log}");
        for word in [
            "4321",
            "8765",
            "27183",
            "CANARY-INDIE-HYPOTHESIS",
            "CANARY-INDIE-GOAL",
        ] {
            assert!(!out.contains(word) && !log.contains(word), "leaked {word}");
        }
        if args.contains(&"--json") {
            let view: Value = serde_json::from_str(&out).unwrap();
            for field in ["users", "mrr", "revenue"] {
                assert_eq!(view["projects"][0][field]["known"], true, "{view}");
            }
        }
    }
    let (status, owner) = home.get(NOW, "/api/indie").expect("owner Indie board");
    assert_eq!(status, 200);
    assert_eq!(
        owner["projects"][0]["users"]["value"].as_f64(),
        Some(4321.0)
    );
    assert_eq!(
        owner["projects"][0]["bet"]["hypothesis"],
        "CANARY-INDIE-HYPOTHESIS"
    );
    assert_eq!(owner["projects"][0]["goal"]["value"], "CANARY-INDIE-GOAL");

    for (option, value, problem) in [
        ("--deadline", "next week", "date"),
        ("--mrr-stripe", "CANARY-NOT-A-REFERENCE", "secret reference"),
    ] {
        let (code, out, err) = home.run(NOW, &["indie", "bet", "synthetic", option, value]);
        let diagnostic = format!("{out}{err}");
        assert!(!matches!(code, 0 | 64), "{option}: {code} {diagnostic}");
        assert!(diagnostic.contains(problem), "{diagnostic}");
        assert_eq!(home.read("indie/bets.yaml"), bets);
    }

    home.write("machine.yaml", "role: corporate\n");
    let (code, out, err) = home.run(NOW, &["indie", "dashboard"]);
    assert!(!matches!(code, 0 | 64), "{out}{err}");
    let (status, _) = home.get(NOW, "/api/indie").expect("native role response");
    assert_eq!(status, 403);
}

#[test]
fn refreshing_the_inbox_replaces_the_cut_title_in_storage_and_the_view() {
    let _home = WEB_HOME.lock().unwrap();
    let title = "Rewrite the synthetic onboarding checklist so that every step names its owner, its due date, and the page it links to";
    let (id, _) = careerbrew_day::inbox::agent_task_item("t001", title, "a reason").unwrap();
    let old = json!({"items":[{
        "id":id, "type":"proposal", "kind":"agent-task", "status":"open",
        "text":format!("Plan t001: {}?", &title[..80]), "why":"a reason",
        "data":{"task":"t001","source":"agent","title":&title[..80]},
        "created_at":"2026-10-16T12:00:00-04:00"
    }]});
    let tasks = format!("tasks:\n- id: t001\n  title: {title}\n  status: proposed\n  source: agent\n  why: a reason\n  links:\n  - {{label: ticket, url: 'https://tickets.example.com/browse/SYN-1'}}\n");
    let home = port_home::Home::new(&[
        ("settings.yaml", "timezone: America/Toronto\n"),
        ("day/inbox.json", &old.to_string()),
        ("work/tasks.yaml", &tasks),
    ]);
    home.ok(NOW, &["day", "inbox"]);
    let refreshed: Value = serde_json::from_str(&home.read("day/inbox.json")).unwrap();
    let saved = refreshed["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .unwrap();
    assert_eq!(saved["data"]["title"], title);
    assert_eq!(saved["created_at"], old["items"][0]["created_at"]);
    let (status, body) = home.get(NOW, "/api/inbox").expect("native inbox view");
    assert_eq!(status, 200);
    let row = body["inbox"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == id)
        .unwrap();
    for field in ["text", "what"] {
        let text = row[field].as_str().unwrap();
        assert!(text.contains(title) && !text.contains('?'), "{text}");
    }
    assert_eq!(row["added_by"], "an agent");
    assert_eq!(
        row["links"],
        json!([{"label":"ticket","url":"https://tickets.example.com/browse/SYN-1"}])
    );
    assert_eq!(row["lands"], json!({"label":"Week","url":"#/week"}));
    assert_eq!(row["data"]["task"], "t001");
    assert!(row["accept"]
        .as_str()
        .unwrap()
        .starts_with("Moves the task from proposed to open"));
    assert!(row["dismiss"].as_str().unwrap().contains("never planned"));
}

/// The `test_issue_110.py` cases the recorded view above does not hold.
#[test]
fn standup_merges_across_sources_and_keeps_private_events_out() {
    let _home = WEB_HOME.lock().unwrap();
    common::strict_here(NOW);
    let pull = |n: u32| format!("https://github.example.com/acme/shop/pull/{n}");
    let ticket = |key: &str| format!("https://jira.example.com/browse/{key}");
    let evidence = |id: &str, kind: &str, repo: &str, title: &str, url: String| json!({"id":id,"kind":kind,"repo":repo,"title":title,"url":url,"at":"2026-10-16T13:00:00-04:00","tags":[],"origin":"user"});
    let feed = |id: &str, source: &str, kind: &str, title: &str, url: String| json!({"id":id,"source":source,"kind":kind,"title":title,"url":url,"actor":"me","at":"2026-10-16T17:30:00Z"});
    let evidence_rows = jsonl(&[
        evidence(
            "git:shop:eee555",
            "commit",
            "shop",
            "fix: retry the export (#15)",
            String::new(),
        ),
        evidence("pr:acme/shop#1", "pr", "acme/shop", "fix: typo", pull(1)),
        evidence(
            "git:shop:aaa000",
            "commit",
            "shop",
            "fix: typo",
            String::new(),
        ),
        evidence("pr:acme/shop#2", "pr", "acme/shop", "fix: typo", pull(2)),
        evidence("jira:e1", "jira", "", "Closed a ticket", ticket("PROJ-1")),
        evidence(
            "note:c",
            "note",
            "",
            "Reviewed the queue design",
            String::new(),
        ),
    ]);
    let mut personal = feed(
        "x:1",
        "jira",
        "transition",
        "Dentist booking",
        String::new(),
    );
    personal["personal"] = json!(true);
    let mut other = feed(
        "x:3",
        "jira",
        "transition",
        "Sam moved a ticket",
        String::new(),
    );
    other["actor"] = json!("other");
    let mut early = feed(
        "x:4",
        "jira",
        "transition",
        "Before the window",
        String::new(),
    );
    early["at"] = json!("2026-10-15T15:00:00Z");
    let feed_rows = jsonl(&[
        feed("gh:merge:15", "github", "merge", "Merged PR #15", pull(15)),
        feed(
            "jira:f2",
            "jira",
            "transition",
            "Closed a ticket",
            ticket("PROJ-2"),
        ),
        feed(
            "gdocs:c1",
            "gdocs",
            "comment",
            "Reviewed the queue design",
            String::new(),
        ),
        personal,
        feed("x:2", "slack", "dm", "DM to Sam: lunch?", String::new()),
        other,
        early,
    ]);
    let rows = json!({
        "rows": [{"title":"Order export", "status":"In review", "owner":"me", "aliases":["retry"]}],
        "groups": [],
        "saved_at": "2026-10-19T09:00:00-04:00"
    })
    .to_string();
    let native = port_home::Home::new(&[
        (".plaintext", ""),
        ("settings.yaml", SETTINGS),
        ("work/standup.json", rows.as_str()),
        ("work/evidence.jsonl", evidence_rows.as_str()),
        ("work/feed/events.jsonl", feed_rows.as_str()),
    ]);
    let (status, body) = native.get(NOW, PATH).expect("native standup view");
    assert_eq!(status, 200, "{body}");
    let actions = |section: &Value| section["actions"].as_array().unwrap().clone();
    // A commit and a merge event of one PR are one line with the repo and link.
    let merged = actions(&body["rows"][0]);
    assert_eq!(merged.len(), 1, "{body}");
    assert_eq!(
        (&merged[0]["repo"], &merged[0]["url"], &merged[0]["title"]),
        (
            &json!("acme/shop"),
            &json!(pull(15)),
            &json!("fix: retry the export (#15)")
        )
    );
    // No row names a ticket project, so no title or link gives a ticket key.
    assert!(
        body["groups"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(actions)
            .all(|action| action["keys"] == json!([])),
        "{body}"
    );
    let got: Vec<String> = body["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(actions)
        .map(|action| {
            let ids = action["ids"].as_array().unwrap();
            let ids: Vec<&str> = ids.iter().filter_map(Value::as_str).collect();
            ids.join("+")
        })
        .collect();
    // Two PRs with one title stay two lines, so do two sources with two links.
    // A note and a feed event of one action are one line.
    // Personal, chat, other people's and older events are left out.
    assert_eq!(got.len(), 5, "{body}");
    for alone in ["jira:e1", "jira:f2", "note:c+gdocs:c1"] {
        assert!(got.iter().any(|ids| ids == alone), "{alone}: {got:?}");
    }
    assert!(got.iter().all(|ids| !ids.contains("x:")), "{got:?}");

    let (code, printed, err) = native.run(NOW, &["work", "standup", "--show"]);
    assert_eq!(code, 0, "{printed}{err}");
    assert!(!printed.contains("Order export") && !printed.contains("typo"));
    for line in [
        "rows: 1 shown (",
        "your actions: 6 (1 on rows, 5 in Other work)",
        "out/standup.html",
    ] {
        assert!(printed.contains(line), "{line}: {printed}");
    }
    let page = native.read("out/standup.html");
    let section = page.split("class=\"row mine\"").nth(1).expect(&page);
    let section = section.split("</section>").next().unwrap();
    let at = |class: &str| section.find(class).expect(section);
    assert!(at("class=\"talk\"") < at("class=\"status\""), "{section}");
    assert!(
        at("class=\"status\"") < at("class=\"evidence\""),
        "{section}"
    );
    assert!(!page.contains("<link") && !page.contains("src="), "{page}");
}

/// Python names the fix for each of these and writes nothing. Native hands
/// each one over before any write.
#[test]
fn bad_rows_hand_over_and_keep_the_last_good_rows() {
    let _home = WEB_HOME.lock().unwrap();
    common::strict_here(NOW);
    let good = r#"{"rows":[{"title":"Order export","owner":"me"}]}"#;
    let native = port_home::Home::new(&[(".plaintext", ""), ("settings.yaml", SETTINGS)]);
    let run = |body: &str| {
        std::fs::write(native.data.join("rows.json"), body).unwrap();
        let path = native.data.join("rows.json");
        native.run(NOW, &["work", "standup", "--rows", path.to_str().unwrap()])
    };
    let (code, out, err) = run(good);
    assert_eq!(code, 0, "{out}{err}");
    let saved = native.read("work/standup.json");
    for bad in [
        "",
        "[{title: ok}, {status: x}]",
        "[{title: ok, keys: ['proj 12']}]",
        "{rows: [{title: ok}], groups: [{label: x}]}",
        r#"{"rows": [{"title": "cut off""#,
    ] {
        let (code, out, err) = run(bad);
        assert_eq!(code, 64, "{bad}: {out}{err}");
        assert_eq!(native.read("work/standup.json"), saved, "{bad}");
    }
    let missing = native.data.join("missing.json");
    let args = ["work", "standup", "--rows", missing.to_str().unwrap()];
    assert_eq!(native.run(NOW, &args).0, 64);
}
