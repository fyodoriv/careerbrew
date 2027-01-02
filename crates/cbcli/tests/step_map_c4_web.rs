//! Part C of the unit test map (#2088): the ranked projects of #198 and the
//! project status of #520, on the command line and on the native web server.
//! All data is made up. No Python runs.

mod port_home;

use port_home::{column, Home, BIN};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const TOKEN: &str = "synthetic-served-token-0123456789";
const NOW: &str = "2026-12-10T09:00:00+00:00";
const RANKED: &str =
    "timezone: Etc/UTC\nproject_priority: ['billing=PROJ-*', 'tooling=*/agentbrew']\n";
const TASKS: &str = "tasks:\n\
- {id: t001, title: PROJ-9 Add retries, impact: 3, urgency: 3, estimate_h: 1, status: open}\n\
- {id: t002, title: PROJ-10 Add a dashboard, impact: 3, urgency: 3, estimate_h: 1, status: open}\n";

struct Server(Child, u16);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn serve(home: &Home, now: &str) -> Server {
    let checkout = home.base.join("checkout");
    std::fs::create_dir_all(checkout.join("web/dist")).unwrap();
    std::fs::write(checkout.join("web/dist/index.html"), "").unwrap();
    let mut child = Command::new(BIN)
        .args(["serve", "--port", "0"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home.base)
        .env("TZ", "UTC")
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&home.data),
        )
        .env("CAREERBREW_KEY_FILE", home.base.join("backup.key"))
        .env("CAREERBREW_NOW", now)
        .env("CAREERBREW_MODEL_SERVERS", "")
        .env("DO_NOT_TRACK", "1")
        .env("CAREERBREW_SERVE_TOKEN", TOKEN)
        .env("CAREERBREW_NATIVE_REPO", &checkout)
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let port = line.split("127.0.0.1:").nth(1).unwrap();
    let port = port.split('/').next().unwrap().parse().unwrap();
    Server(child, port)
}

/// The body of one request and the cache header of the answer.
fn request(server: &Server, path: &str, body: Option<Value>) -> (Value, String) {
    let port = server.1;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    let method = if body.is_some() { "POST" } else { "GET" };
    let body = body.map(|value| value.to_string()).unwrap_or_default();
    write!(
        stream,
        "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nX-Careerbrew-Token: {TOKEN}\r\nSec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").unwrap();
    assert!(head.split(' ').nth(1) == Some("200"), "{path}: {answer}");
    let cache = head
        .lines()
        .filter_map(|line| line.split_once(": "))
        .find(|(name, _)| name.eq_ignore_ascii_case("X-Careerbrew-Cache"))
        .map_or_else(String::new, |(_, value)| value.to_owned());
    (serde_json::from_str(body).unwrap(), cache)
}

fn get(server: &Server, path: &str) -> Value {
    request(server, path, None).0
}

fn act(server: &Server, name: &str, values: Value) -> Value {
    let path = format!("/api/actions/{name}");
    request(server, &path, Some(json!({ "values": values }))).0
}

fn ranked() -> Home {
    Home::new(&[("settings.yaml", RANKED), ("work/tasks.yaml", TASKS)])
}

fn priorities(server: &Server) -> Vec<String> {
    let view = get(server, "/api/priority");
    let rows = column(&view["projects"], "name");
    rows.into_iter().map(str::to_owned).collect()
}

fn add(home: &Home, name: &str, parent: Option<&str>) -> String {
    let mut args = vec!["work", "project", "add", name];
    if let Some(parent) = parent {
        args.extend(["--parent", parent]);
    }
    home.ok(NOW, &args)
}

/// The project rows of the Work page as (name, depth, rank).
fn tree(server: &Server) -> Vec<(String, u64, Option<u64>)> {
    let work = get(server, "/api/work");
    let rows = work["projects"].as_array().unwrap();
    rows.iter()
        .map(|row| {
            (
                row["name"].as_str().unwrap().to_owned(),
                row["depth"].as_u64().unwrap(),
                row["rank"].as_u64(),
            )
        })
        .collect()
}

fn rows(expected: &[(&str, u64, Option<u64>)]) -> Vec<(String, u64, Option<u64>)> {
    expected
        .iter()
        .map(|(name, depth, rank)| (name.to_string(), *depth, *rank))
        .collect()
}

#[test]
fn priority_counts_a_legacy_task_link_without_rewriting_the_file() {
    let tasks = "tasks:\n- id: t001\n  title: Review changes\n  link: https://github.example.com/example/agentbrew/pull/1\n- id: t002\n  title: Review notes\n  link:\n- id: t003\n  title: Review plan\n  link: ''\n";
    let home = Home::new(&[("settings.yaml", RANKED), ("work/tasks.yaml", tasks)]);
    let server = serve(&home, NOW);
    for _ in 0..2 {
        let view = get(&server, "/api/priority");
        assert_eq!(view["projects"][0]["open_tasks"], 0);
        assert_eq!(view["projects"][1]["open_tasks"], 1);
        assert_eq!(home.read("work/tasks.yaml"), tasks);
    }
}

#[test]
fn a_project_can_use_an_older_task_as_its_next_step() {
    for link in ["link: https://example.com/t", "link:", "link: ''"] {
        let tasks = format!("tasks:\n- id: t001\n  title: Review changes\n  {link}\n");
        let home = Home::new(&[("settings.yaml", RANKED), ("work/tasks.yaml", &tasks)]);
        add(&home, "sample", None);
        let server = serve(&home, NOW);
        let values = json!({"name": "sample", "task": "t001"});
        let result = act(&server, "work.project.next", values);
        assert_eq!(result["exit"], 0, "{result}");
        assert!(home.read("work/projects.yaml").contains("t001"));
        let shown = home.ok(NOW, &["work", "project", "show", "sample"]);
        assert!(shown.contains("next: t001"), "{shown}");
        home.ok(
            NOW,
            &["work", "project", "add", "practice", "--kind", "prep"],
        );
        home.ok(NOW, &["checklist"]);
        assert_eq!(home.read("work/tasks.yaml"), tasks);
    }
}

#[test]
fn the_ranked_view_has_the_numbers_of_priority_show() {
    let home = ranked();
    let server = serve(&home, NOW);
    let view = get(&server, "/api/priority");
    let got: Vec<_> = view["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| json!([row["rank"], row["name"], row["open_tasks"], row["today"]]))
        .collect();
    assert_eq!(
        got,
        [json!([1, "billing", 2, 0]), json!([2, "tooling", 0, 0])]
    );
    let out = home.ok(NOW, &["work", "priority", "show"]);
    for (start, counts) in [
        ("1. billing ", "2 open tasks, 0 items today"),
        ("2. tooling ", "0 open tasks, 0 items today"),
    ] {
        let line = out.lines().find(|line| line.contains(start));
        assert!(line.is_some_and(|line| line.ends_with(counts)), "{out}");
    }
}

#[test]
fn a_priority_change_in_another_session_invalidates_put_back() {
    // Intentional difference from Python (#3376). The live poll tracks settings.
    let home = Home::new(&[(
        "settings.yaml",
        "timezone: Etc/UTC\nproject_priority: ['alpha=old-*', 'beta']\n",
    )]);
    let server = serve(&home, NOW);
    let poll = || get(&server, "/api/changes")["version"].clone();
    assert_eq!(priorities(&server), ["alpha", "beta"]);
    assert_eq!(
        get(&server, "/api/priority")["projects"][0]["match"],
        json!(["old-*"])
    );
    let removed = act(&server, "work.priority.remove", json!({"project": "alpha"}));
    assert_eq!(removed["exit"], 0);
    assert_eq!(priorities(&server), ["beta"]);
    let before = poll();
    assert_eq!(poll(), before);

    home.ok(
        NOW,
        &[
            "work", "priority", "set", "alpha", "--rank", "2", "--match", "new-*",
        ],
    );
    let after = poll();
    assert_ne!(after, before);
    let fresh = get(&server, "/api/priority");
    let alpha = &fresh["projects"][1];
    assert_eq!(alpha["name"], "alpha");
    assert_eq!(alpha["rank"], 2);
    assert_eq!(alpha["match"], json!(["new-*"]));
    assert_eq!(poll(), after);

    let settings = home.data.join("settings.yaml");
    std::fs::set_permissions(settings, std::fs::Permissions::from_mode(0o000)).unwrap();
    assert_eq!(poll(), after);
}

#[test]
fn the_web_moves_and_removes_a_ranked_project_and_keeps_its_patterns() {
    let home = ranked();
    let server = serve(&home, NOW);
    let moved = act(
        &server,
        "work.priority.set",
        json!({"project": "tooling", "rank": 1}),
    );
    assert_eq!(moved["exit"], 0, "{moved}");
    let argv = moved["argv"].as_array().unwrap();
    assert_eq!(argv[1..4], [json!("work"), json!("priority"), json!("set")]);
    assert_eq!(priorities(&server), ["tooling", "billing"]);
    let saved = |first: &str, second: &str| {
        format!("timezone: Etc/UTC\nproject_priority:\n- {first}\n- {second}\n")
    };
    let moved = saved("tooling=*/agentbrew", "billing=PROJ-*");
    assert_eq!(home.read("settings.yaml"), moved);

    let removed = act(
        &server,
        "work.priority.remove",
        json!({"project": "billing"}),
    );
    assert_eq!(removed["exit"], 0, "{removed}");
    assert_eq!(priorities(&server), ["tooling"]);
    let undo = json!({"project": "billing", "rank": 1, "match": ["PROJ-*"]});
    assert_eq!(act(&server, "work.priority.set", undo)["exit"], 0);
    assert_eq!(priorities(&server), ["billing", "tooling"]);
    let undone = saved("billing=PROJ-*", "tooling=*/agentbrew");
    assert_eq!(home.read("settings.yaml"), undone);
}

#[test]
fn ranked_projects_lead_the_work_page_and_the_rest_stay() {
    let home = ranked();
    for name in ["payments", "billing", "invoices", "tooling"] {
        add(&home, name, None);
    }
    let server = serve(&home, NOW);
    let expected = rows(&[
        ("billing", 0, Some(1)),
        ("tooling", 0, Some(2)),
        ("invoices", 0, None),
        ("payments", 0, None),
    ]);
    assert_eq!(tree(&server), expected);

    let plain = Home::new(&[]);
    for name in ["b", "a"] {
        add(&plain, name, None);
    }
    let server = serve(&plain, NOW);
    assert_eq!(get(&server, "/api/priority"), json!({"projects": []}));
    assert_eq!(tree(&server), rows(&[("a", 0, None), ("b", 0, None)]));
}

#[test]
fn a_ranked_project_moves_with_its_subtree() {
    let home = ranked();
    for (name, parent) in [
        ("aaa", None),
        ("billing", None),
        ("billing-api", Some("billing")),
        ("billing-db", Some("billing-api")),
        ("tooling", None),
        ("tooling-cli", Some("tooling")),
    ] {
        add(&home, name, parent);
    }
    let expected = rows(&[
        ("billing", 0, Some(1)),
        ("billing-api", 1, None),
        ("billing-db", 2, None),
        ("tooling", 0, Some(2)),
        ("tooling-cli", 1, None),
        ("aaa", 0, None),
    ]);
    assert_eq!(tree(&serve(&home, NOW)), expected);

    let nested = ranked();
    for (name, parent) in [
        ("aaa", None),
        ("billing", Some("aaa")),
        ("billing-api", Some("billing")),
        ("tooling", Some("billing")),
    ] {
        add(&nested, name, parent);
    }
    let expected = rows(&[
        ("billing", 0, Some(1)),
        ("billing-api", 1, None),
        ("tooling", 1, Some(2)),
        ("aaa", 0, None),
    ]);
    assert_eq!(tree(&serve(&nested, NOW)), expected);
}

fn project(home: &Home, now: &str, args: &[&str]) -> (i32, String) {
    let (code, out, err) = home.run(now, &[&["work", "project"], args].concat());
    (code, out + &err)
}

fn listed(home: &Home, args: &[&str]) -> Value {
    home.json(
        NOW,
        &[&["work", "project", "list", "--json"], args].concat(),
    )["projects"]
        .take()
}

fn open(home: &Home, now: &str, name: &str, id: &str) -> (i32, String) {
    let args = ["work", "session", "open", name, "--id", id];
    let (code, out, err) = home.run(now, &args);
    (code, out + &err)
}

/// Lets the command line read business data.
fn grant(home: &Home) {
    let plugin = home.base.join("grant");
    std::fs::create_dir(&plugin).unwrap();
    std::fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: test-policy\nversion: 1.0.0\npolicy:\n  agent_may_read_business: true\n",
    )
    .unwrap();
    home.ok(NOW, &["plugin", "add", plugin.to_str().unwrap()]);
}

#[test]
fn an_archived_project_refuses_a_session_until_it_is_back() {
    for already_open in [false, true] {
        let home = Home::new(&[]);
        add(&home, "sample", None);
        if already_open {
            assert_eq!(open(&home, NOW, "sample", "sample-session").0, 0);
        }
        let sessions = ["work", "session", "list", "--json"];
        let before = home.json(NOW, &sessions);
        assert_eq!(project(&home, NOW, &["archive", "sample"]).0, 0);
        let (code, out) = open(&home, NOW, "sample", "sample-session");
        assert_eq!(code, 2, "{out}");
        assert!(out.contains("work project unarchive"), "{out}");
        assert_eq!(home.json(NOW, &sessions), before);
        assert_eq!(project(&home, NOW, &["unarchive", "sample"]).0, 0);
        let (code, out) = open(&home, NOW, "sample", "sample-session");
        assert_eq!(code, 0, "{out}");
        let word = if already_open { "reused" } else { "opened" };
        assert!(
            out.starts_with(&format!("session sample-session {word}")),
            "{out}"
        );
    }
}

#[test]
fn deactivate_needs_one_line_and_activate_brings_sessions_back() {
    let home = Home::new(&[]);
    grant(&home);
    add(&home, "sample", None);
    let long = "x".repeat(501);
    for bad in ["", "   ", "two\nlines", long.as_str()] {
        let (code, out) = project(&home, NOW, &["deactivate", "sample", "--reason", bad]);
        assert_eq!(code, 2, "{bad:?}: {out}");
        assert!(out.contains("one-line reason of 1 to 500"), "{out}");
    }
    let status = |home: &Home| {
        let rows = listed(home, &["--status", "all"]);
        let row = &rows[0];
        json!([
            row["status"],
            row["status_reason"],
            row["status_since"],
            row["archived"]
        ])
    };
    assert_eq!(status(&home)[0], "active");

    let args = ["deactivate", "sample", "--reason", "paused for the quarter"];
    let (code, out) = project(&home, NOW, &args);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("sample is now inactive"), "{out}");
    assert_eq!(
        status(&home),
        json!(["inactive", "paused for the quarter", "2026-12-10", true])
    );
    let (code, out) = open(&home, NOW, "sample", "sample-session");
    assert!(code == 2 && out.contains("work project activate"), "{out}");

    let next = "2026-12-11T09:00:00+00:00";
    let (code, out) = project(&home, next, &["activate", "sample"]);
    assert!(code == 0 && out.contains("sample is now active"), "{out}");
    assert_eq!(status(&home), json!(["active", "", "2026-12-11", false]));
    let (code, out) = open(&home, next, "sample", "sample-session");
    assert!(
        out.starts_with("session sample-session opened"),
        "{code}: {out}"
    );

    let third = "2026-12-12T09:00:00+00:00";
    for reason in ["paused again", "still paused"] {
        let args = ["deactivate", "sample", "--reason", reason];
        assert_eq!(project(&home, third, &args).0, 0);
    }
    assert_eq!(status(&home)[2], "2026-12-12");
}

#[test]
fn legacy_records_and_hand_written_dates_list_with_a_status() {
    let record = |name: &str, created: &str, more: &str| {
        format!("  {name}:\n    created_at: '{created}'\n{more}    memory: ''\n    stale_after_days: 7\n    sources: []\n    tasks: []\n")
    };
    let yaml = [
        "projects:\n".to_owned(),
        record(
            "old-archived",
            "2026-10-01T09:00:00+00:00",
            "    archived_at: '2026-11-03T14:30:00+00:00'\n",
        ),
        record("old-active", "2026-10-02T09:00:00+00:00", ""),
        record(
            "hand-edited",
            "2026-10-02T09:00:00+00:00",
            "    status: inactive\n    status_reason: waiting on legal\n    status_since: 2026-11-05\n",
        ),
    ]
    .concat();
    let home = Home::new(&[("work/projects.yaml", &yaml)]);
    grant(&home);
    let all = listed(&home, &["--status", "all"]);
    let row = |name: &str| {
        let rows = all.as_array().unwrap();
        let row = rows.iter().find(|row| row["name"] == name).unwrap();
        json!([row["status"], row["status_reason"], row["status_since"]])
    };
    assert_eq!(
        row("old-archived"),
        json!(["inactive", "archived", "2026-11-03"])
    );
    assert_eq!(row("old-active"), json!(["active", "", "2026-10-02"]));
    assert_eq!(row("hand-edited")[2], "2026-11-05");
    assert_eq!(row("hand-edited")[0], "inactive");

    let inactive = listed(&home, &["--status", "inactive"]);
    assert_eq!(column(&inactive, "name"), ["hand-edited", "old-archived"]);
    assert_eq!(
        column(&inactive, "status_since"),
        ["2026-11-05", "2026-11-03"]
    );
    let (code, out) = open(&home, NOW, "old-archived", "old-session");
    assert!(code == 2 && out.contains("work project activate"), "{out}");
    assert_eq!(project(&home, NOW, &["activate", "old-archived"]).0, 0);
    let all = listed(&home, &["--status", "all"]);
    let rows = all.as_array().unwrap();
    let old = rows
        .iter()
        .find(|row| row["name"] == "old-archived")
        .unwrap();
    assert_eq!(
        json!([old["status"], old["status_reason"], old["status_since"]]),
        json!(["active", "", "2026-12-10"])
    );
}

#[test]
fn a_free_text_reason_shows_only_to_the_owner_and_never_in_events() {
    let home = Home::new(&[]);
    add(&home, "sample", None);
    let args = ["deactivate", "sample", "--reason", "secret pause reason"];
    assert_eq!(project(&home, NOW, &args).0, 0);
    add(&home, "plain-archived", None);
    assert_eq!(project(&home, NOW, &["archive", "plain-archived"]).0, 0);

    let inactive = listed(&home, &["--status", "inactive"]);
    assert_eq!(column(&inactive, "name"), ["plain-archived", "sample"]);
    assert_eq!(column(&inactive, "status"), ["inactive", "inactive"]);
    assert_eq!(column(&inactive, "status_reason"), ["archived", ""]);
    let (_, text) = project(&home, NOW, &["list", "--status", "inactive"]);
    assert!(!text.contains("secret pause reason"), "{text}");

    let server = serve(&home, NOW);
    let owner = act(
        &server,
        "work.project.list",
        json!({"status": "inactive", "json": true}),
    );
    assert_eq!(owner["exit"], 0, "{owner}");
    assert!(owner["output"]
        .as_str()
        .unwrap()
        .contains("secret pause reason"));
    let events = home.read("logs/events.jsonl");
    assert!(events.contains(r#""action": "archive""#), "{events}");
    assert!(!events.contains("secret pause reason"), "{events}");
}

#[test]
fn a_promise_keeps_its_own_way_to_close() {
    let home = Home::new(&[]);
    let promise = |home: &Home, text: &str| {
        let out = home.ok(
            NOW,
            &[
                "work",
                "promise",
                "add",
                text,
                "--to",
                "Sam",
                "--due",
                "2026-12-11",
            ],
        );
        let name = out
            .split_whitespace()
            .find(|word| word.starts_with("promise-"));
        name.unwrap().to_owned()
    };
    let name = promise(&home, "Send the synthetic rollout notes");
    home.ok(NOW, &["work", "promise", "dropped", &name]);
    for args in [
        &["deactivate", name.as_str(), "--reason", "pause"][..],
        &["activate", name.as_str()][..],
    ] {
        let (code, out) = project(&home, NOW, args);
        assert!(
            code == 2 && out.contains("use the promise commands"),
            "{out}"
        );
    }
    assert_eq!(project(&home, NOW, &["archive", &name]).0, 0);
    let saved = home.read("work/projects.yaml");
    assert!(saved.contains("closed: dropped"), "{saved}");
    assert!(!saved.contains("status:"), "{saved}");
    assert_eq!(project(&home, NOW, &["unarchive", &name]).0, 0);
    let saved = home.read("work/projects.yaml");
    assert!(!saved.contains("closed:"), "{saved}");
    assert_eq!(project(&home, NOW, &["archive", &name]).0, 0);
    let saved = home.read("work/projects.yaml");
    assert!(saved.contains("closed: done"), "{saved}");

    add(&home, "rollout-helper", None);
    let args = ["deactivate", "rollout-helper", "--reason", "paused"];
    assert_eq!(project(&home, NOW, &args).0, 0);
    let warned = add(&home, "rollout-notes", None);
    assert!(warned.contains("overlaps an inactive project"), "{warned}");
    let billing = promise(&home, "Check the billing dashboards");
    assert_eq!(project(&home, NOW, &["archive", &billing]).0, 0);
    let quiet = add(&home, "billing-dashboards", None);
    assert!(!quiet.contains("overlaps"), "{quiet}");
    // Archived promises are named `promise-<hex>`; they are not projects.
    let quiet = add(&home, "promise-tracker", None);
    assert!(!quiet.contains("overlaps"), "{quiet}");
}

#[test]
fn a_prep_project_waits_for_its_gates_unless_forced() {
    let home = Home::new(&[]);
    let args = [
        "add",
        "event-prep",
        "--kind",
        "prep",
        "--event-on",
        "2026-12-15",
    ];
    let (code, out) = project(&home, NOW, &args);
    assert_eq!(code, 0, "{out}");
    let status = |home: &Home| listed(home, &["--status", "all"])[0]["status"].clone();
    let args = ["deactivate", "event-prep", "--reason", "paused"];
    let (code, out) = project(&home, NOW, &args);
    assert!(code == 2 && out.contains("gate(s) open"), "{out}");
    assert_eq!(status(&home), "active");
    let (code, out) = project(&home, NOW, &["archive", "event-prep", "--force"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(status(&home), "inactive");
    assert_eq!(project(&home, NOW, &["activate", "event-prep"]).0, 0);
    assert_eq!(status(&home), "active");
}

#[test]
fn a_new_project_warns_when_it_overlaps_an_inactive_one() {
    let home = Home::new(&[]);
    home.ok(
        NOW,
        &["work", "project", "add", "payments", "--group", "q4"],
    );
    add(&home, "payments-api", Some("payments"));
    let args = ["deactivate", "payments-api", "--reason", "paused"];
    assert_eq!(project(&home, NOW, &args).0, 0);
    add(&home, "active-search", None);
    for (name, parent, warns) in [
        ("payments-ui", None, true),
        ("fresh-child", Some("payments-api"), true),
        ("sibling", Some("payments"), true),
        ("active-search-v2", None, false),
        ("unrelated", Some("none"), false),
    ] {
        let out = add(&home, name, parent);
        assert_eq!(out.contains("overlaps"), warns, "{name}: {out}");
        assert_eq!(out.contains("overlaps an inactive project"), warns, "{out}");
    }
}

#[test]
fn the_list_filters_by_status() {
    let home = Home::new(&[]);
    let (code, out) = project(&home, NOW, &["list", "--status", "inactive"]);
    assert_eq!((code, out.trim()), (0, "no inactive projects"));
    assert_eq!(listed(&home, &["--status", "inactive"]), json!([]));
    add(&home, "one", None);
    add(&home, "two", None);
    let args = ["deactivate", "two", "--reason", "paused"];
    assert_eq!(project(&home, NOW, &args).0, 0);
    for (flags, names) in [
        (&[][..], &["one"][..]),
        (&["--status", "active"][..], &["one"][..]),
        (&["--status", "inactive"][..], &["two"][..]),
        (&["--status", "all"][..], &["one", "two"][..]),
        (&["--all"][..], &["one", "two"][..]),
    ] {
        assert_eq!(column(&listed(&home, flags), "name"), names, "{flags:?}");
    }
    for flag in ["--all", "--active"] {
        let (code, out) = project(&home, NOW, &["list", "--status", "active", flag]);
        assert!(
            code == 2 && out.contains("not allowed with argument"),
            "{out}"
        );
    }
}

#[test]
fn the_projects_page_lists_each_once_and_is_fresh_after_an_action() {
    let home = Home::new(&[]);
    let args = [
        "add",
        "active-one",
        "--title",
        "Active title",
        "--group",
        "q4",
    ];
    assert_eq!(project(&home, NOW, &args).0, 0);
    let args = ["update", "active-one", "team", "Saw a change"];
    assert_eq!(project(&home, NOW, &args).0, 0);
    add(&home, "paused-one", None);
    let args = ["deactivate", "paused-one", "--reason", "waiting on legal"];
    assert_eq!(project(&home, NOW, &args).0, 0);
    let legacy = "  legacy-archived:\n    created_at: '2026-10-01T09:00:00+00:00'\n    archived_at: '2026-11-03T10:00:00+00:00'\n    memory: ''\n    stale_after_days: 7\n    sources: []\n    tasks: []\n";
    let saved = home.read("work/projects.yaml") + legacy;
    home.write("work/projects.yaml", &saved);
    home.ok(NOW, &["work", "promise", "add", "Send the synthetic notes"]);

    let server = serve(&home, NOW);
    let page = || request(&server, "/api/work/projects", None);
    let row = |value: &Value, name: &str| {
        let rows = value["projects"].as_array().unwrap();
        rows.iter().find(|row| row["name"] == name).unwrap().clone()
    };
    let status = |value: &Value, name: &str| {
        let row = row(value, name);
        json!([row["status"], row["status_reason"]])
    };
    let (first, cache) = page();
    assert_eq!(cache, "miss");
    assert_eq!(page(), (first.clone(), "hit".to_owned()));
    assert_eq!(
        column(&first["projects"], "name"),
        ["active-one", "legacy-archived", "paused-one"]
    );
    let active = row(&first, "active-one");
    assert_eq!(
        json!([active["status"], active["title"], active["group"]]),
        json!(["active", "Active title", "q4"])
    );
    assert_eq!(active["last_update"], "2026-12-10T09:00:00+00:00");
    assert_eq!(
        status(&first, "paused-one"),
        json!(["inactive", "waiting on legal"])
    );
    assert_eq!(row(&first, "paused-one")["status_since"], "2026-12-10");
    assert_eq!(
        status(&first, "legacy-archived"),
        json!(["inactive", "archived"])
    );
    assert_eq!(row(&first, "legacy-archived")["status_since"], "2026-11-03");

    let done = act(
        &server,
        "work.project.activate",
        json!({"name": "paused-one"}),
    );
    assert_eq!(done["exit"], 0, "{done}");
    let (next, cache) = page();
    assert_eq!(cache, "miss");
    assert_eq!(status(&next, "paused-one"), json!(["active", ""]));
    let values = json!({"name": "active-one", "reason": "paused from the page"});
    let done = act(&server, "work.project.deactivate", values);
    assert_eq!(done["exit"], 0, "{done}");
    assert_eq!(
        status(&page().0, "active-one"),
        json!(["inactive", "paused from the page"])
    );
}
