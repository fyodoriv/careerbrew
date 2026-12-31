//! `tests/unit/test_issue_147.py`, function by function: each test here keeps
//! the facts of the Python test with the same name (#1835).
mod port_home;

use port_home::Home;
use serde_json::{json, Value};
use std::process::Command;

const NOW: &str = "2026-10-19T09:00:00-04:00";
const ZONE: &str = "timezone: America/Toronto\n";
const WHY: &str = "the synthetic sprint needs it";
const CHORES: [&str; 6] = ["alpha", "beta", "gamma", "delta", "kappa", "sigma"];
const PULL: &str = "https://github.com/acme/shop/pull/12";
// The web front reads the data folder and clock from the test process.
static WEB_HOME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn home(settings: &str) -> Home {
    Home::new(&[("settings.yaml", settings)])
}

/// An agent proposes a task, as Python's `agent_task` does.
fn agent_task(home: &Home, now: &str, title: &str, why: &str, links: &[&str]) {
    let mut args = vec!["work", "task", title, "--source", "agent", "--why", why];
    for link in links {
        args.extend(["--link", link]);
    }
    home.ok(now, &args);
}

fn chores(home: &Home, range: std::ops::Range<usize>) {
    for word in &CHORES[range] {
        agent_task(home, NOW, &format!("Synthetic chore {word}"), WHY, &[]);
    }
}

fn view(home: &Home, now: &str) -> Value {
    let _web = WEB_HOME.lock().unwrap_or_else(|held| held.into_inner());
    let (status, body) = home.get(now, "/api/inbox").expect("native inbox view");
    assert_eq!(status, 200, "{body}");
    body
}

/// One watcher cycle of the inbox, then its web view.
fn cycle(home: &Home, now: &str) -> Value {
    home.ok(now, &["day", "inbox"]);
    view(home, now)
}

/// The open proposals of one kind in a view.
fn proposals(view: &Value, kind: &str) -> Vec<Value> {
    view["inbox"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["type"] == "proposal" && item["kind"] == kind)
        .cloned()
        .collect()
}

fn one_task(view: &Value) -> Value {
    let rows = proposals(view, "agent-task");
    assert_eq!(rows.len(), 1, "{rows:?}");
    rows[0].clone()
}

/// The saved agent-task suggestions, hidden ones too.
fn saved(home: &Home) -> Vec<Value> {
    let items: Value = serde_json::from_str(&home.read("day/inbox.json")).unwrap();
    let items = items
        .as_array()
        .or_else(|| items["items"].as_array())
        .unwrap();
    items
        .iter()
        .filter(|item| item["kind"] == "agent-task")
        .cloned()
        .collect()
}

fn statuses(home: &Home) -> Vec<String> {
    home.read("work/tasks.yaml")
        .lines()
        .filter_map(|line| line.trim().strip_prefix("status: "))
        .map(str::to_owned)
        .collect()
}

fn titles(home: &Home, status: &str) -> Vec<String> {
    let text = home.read("work/tasks.yaml");
    let canon = careerbrew_vault::json_yaml::yaml_read(&text).unwrap();
    let data = careerbrew_setup::value::from_canon(&canon);
    let mut titles: Vec<String> = data["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|task| task["status"] == status)
        .map(|task| task["title"].as_str().unwrap().to_owned())
        .collect();
    titles.sort();
    titles
}

/// The web app's group decision: the status and the body.
fn post(home: &Home, now: &str, path: &str, body: &Value) -> (u16, Value) {
    post_with(home, now, path, body, &[])
}

fn post_with(
    home: &Home,
    now: &str,
    path: &str,
    body: &Value,
    envs: &[(&str, &str)],
) -> (u16, Value) {
    use std::io::Write;
    let mut child = Command::new(port_home::BIN)
        .args(["__web-inbox", path])
        .env_clear()
        .env("HOME", &home.base)
        .env("PATH", "/usr/bin:/bin")
        .env(
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(&home.data),
        )
        .env("CAREERBREW_NOW", now)
        .env("CAREERBREW_NATIVE_PYTHON", "/nonexistent/python")
        .env("DO_NOT_TRACK", "1")
        .envs(envs.iter().copied())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    pipe.write_all(body.to_string().as_bytes()).unwrap();
    drop(pipe);
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{path} {body}: handed over");
    let text = String::from_utf8(out.stdout).unwrap();
    let (status, rest) = text.split_once('\n').expect(&text);
    let body = serde_json::from_str(rest).unwrap_or_else(|_| rest.trim().into());
    (status.parse().unwrap(), body)
}

fn group(view: &Value) -> Value {
    let groups = view["groups"].as_array().unwrap();
    assert_eq!(groups.len(), 1, "{groups:?}");
    groups[0].clone()
}

#[test]
fn a_row_keeps_its_whole_title_and_says_where_it_came_from() {
    let long = "Rewrite the synthetic onboarding checklist so that every step names its owner, its due date, and the page it links to";
    let home = home(ZONE);
    let link = "ticket=https://tickets.example.com/browse/SYN-1";
    agent_task(&home, NOW, long, WHY, &[link]);
    let row = one_task(&view(&home, NOW));
    let said = |key: &str| row[key].as_str().unwrap().to_owned();
    assert!(
        said("text").contains(long) && said("what").contains(long),
        "{row}"
    );
    assert!(!said("text").contains('?'), "{row}");
    assert_eq!(row["added_by"], "an agent");
    assert_eq!(
        row["links"],
        json!([{"label":"ticket","url":"https://tickets.example.com/browse/SYN-1"}])
    );
    assert_eq!(row["lands"], json!({"label":"Week","url":"#/week"}));
    assert!(
        said("accept").starts_with("Moves the task from proposed to open"),
        "{row}"
    );
    assert!(said("dismiss").contains("never planned"), "{row}");
    assert_eq!(row["data"]["task"], "t001");
}

#[test]
fn an_old_cut_title_is_replaced_by_the_whole_one_on_the_next_cycle() {
    let long = "Rewrite the synthetic onboarding checklist so that every step names its owner, its due date, and the page it links to";
    let home = home(ZONE);
    agent_task(&home, NOW, long, WHY, &[]);
    home.ok(NOW, &["day", "inbox"]);
    let mut items: Value = serde_json::from_str(&home.read("day/inbox.json")).unwrap();
    let list = if items.is_array() {
        &mut items
    } else {
        &mut items["items"]
    };
    let item = list
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|item| item["kind"] == "agent-task")
        .unwrap();
    item["text"] = format!("Plan t001 {}? (added by agent: x)", &long[..80]).into();
    item["data"]["title"] = long[..long.len().min(120)].to_owned().into();
    home.write("day/inbox.json", &items.to_string());
    let row = one_task(&cycle(&home, NOW));
    assert!(row["text"].as_str().unwrap().contains(long), "{row}");
    assert_eq!(row["data"]["title"], long);
}

#[test]
fn a_ranked_project_gives_a_suggestion_its_project_and_priority() {
    let home = home(ZONE);
    home.ok(
        NOW,
        &[
            "config",
            "set",
            "project_priority",
            "syn-platform=SYN-*, syn-other",
        ],
    );
    agent_task(&home, NOW, "Close SYN-12 before the cutover", WHY, &[]);
    agent_task(
        &home,
        NOW,
        "Tidy the synthetic notes",
        "another reason",
        &[],
    );
    let rows = proposals(&view(&home, NOW), "agent-task");
    let of = |title: &str| {
        let row = rows
            .iter()
            .find(|row| row["data"]["title"] == title)
            .unwrap();
        (row["project"].clone(), row["priority"].clone())
    };
    assert_eq!(
        of("Close SYN-12 before the cutover"),
        (json!("syn-platform"), json!(1))
    );
    assert_eq!(of("Tidy the synthetic notes"), (json!(""), Value::Null));
}

const JIRA_NOW: &str = "2026-10-07T09:00:00+00:00";

/// A local stand-in for Jira: PROJ-7 has three children.
fn jira() -> String {
    use std::io::{BufRead, BufReader, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for link in server.incoming() {
            let mut link = link.unwrap();
            let mut lines = BufReader::new(link.try_clone().unwrap()).lines();
            let first = lines.next().unwrap().unwrap();
            while !lines.next().unwrap().unwrap().is_empty() {}
            let body = if first.contains("assignee+%3D") || first.contains("assignee%20%3D") {
                r#"{"issues": []}"#
            } else if first.contains("/search/") {
                r#"{"issues": [{"key": "PROJ-101", "fields": {"summary": "Fix flaky payment retries"}}, {"key": "PROJ-102", "fields": {"summary": "Add the synthetic ledger export"}}, {"key": "PROJ-103", "fields": {"summary": "Document the synthetic rollback"}}]}"#
            } else {
                r#"{"fields": {"summary": "Synthetic parent"}}"#
            };
            let _ = write!(
                link,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    address
}

/// A home whose project `syn-onboarding` was refreshed from PROJ-7.
fn researched() -> Home {
    let home = home("timezone: Etc/UTC\nrun_pages: false\n");
    let plugin = home.base.join("policy-plugin");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: test-policy\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic policy.\npolicy:\n  agent_may_read_business: true\n",
    )
    .unwrap();
    home.ok(JIRA_NOW, &["plugin", "add", plugin.to_str().unwrap()]);
    home.ok(JIRA_NOW, &["work", "project", "add", "syn-onboarding"]);
    home.ok(
        JIRA_NOW,
        &[
            "work",
            "project",
            "source",
            "syn-onboarding",
            "tracker",
            "PROJ-7",
        ],
    );
    home.write(
        "work/connectors.yaml",
        "connectors:\n- kind: jira\n  base_url: http://jira.example.com\n  email: me@example.com\n  token: env:CB_T\n",
    );
    let proxy = jira();
    let env = [("http_proxy", proxy.as_str()), ("CB_T", "synthetic")];
    let (code, out, err) = home.run_with(JIRA_NOW, &env, &["checkup"]);
    assert!(code == 0 || code == 1, "exit {code}: {out}{err}");
    home
}

fn link(key: &str, label: &str) -> Value {
    json!({"label":label,"url":format!("http://jira.example.com/browse/{key}")})
}

#[test]
fn https_research_keeps_both_ticket_links() {
    let home = researched();
    // Fetch through the local stand-in, then regenerate with the HTTPS
    // base the owner uses for links. Regeneration needs no live server.
    home.write(
        "work/connectors.yaml",
        "connectors:\n- kind: jira\n  base_url: https://jira.example.com\n  email: me@example.com\n  token: env:CB_T\n",
    );
    let rows = proposals(&cycle(&home, JIRA_NOW), "source");
    let row = rows
        .iter()
        .find(|row| row["data"]["ref"] == "PROJ-101")
        .expect("child proposal");
    assert_eq!(
        row["links"][0],
        json!({"label":"PROJ-101","url":"https://jira.example.com/browse/PROJ-101"})
    );
    assert_eq!(
        row["links"][1],
        json!({"label":"PROJ-7 (parent)","url":"https://jira.example.com/browse/PROJ-7"})
    );
}

#[test]
fn a_research_proposal_names_the_ticket_its_parent_and_links() {
    let home = researched();
    let shown = cycle(&home, JIRA_NOW);
    let rows = proposals(&shown, "source");
    let mut refs: Vec<&str> = rows
        .iter()
        .filter_map(|row| row["data"]["ref"].as_str())
        .collect();
    refs.sort_unstable();
    assert_eq!(refs, ["PROJ-101", "PROJ-102", "PROJ-103"]);
    let row = rows
        .iter()
        .find(|row| row["data"]["ref"] == "PROJ-101")
        .unwrap();
    assert_eq!(
        row["text"],
        "Add tracker PROJ-101 to project syn-onboarding: Fix flaky payment retries"
    );
    assert_eq!(row["what"], row["text"]);
    assert!(
        row["why"].as_str().unwrap().starts_with(
            "PROJ-101 is a child of PROJ-7, which project syn-onboarding already follows"
        ),
        "{row}"
    );
    assert_eq!(
        row["added_by"],
        "careerbrew: research on project syn-onboarding"
    );
    assert_eq!(
        row["links"].as_array().unwrap()[..2],
        [
            link("PROJ-101", "PROJ-101"),
            link("PROJ-7", "PROJ-7 (parent)")
        ]
    );
    assert_eq!(row["project"], "syn-onboarding");
}

#[test]
fn alike_research_proposals_form_one_group_and_accept_all_adds_each() {
    let home = researched();
    let shown = cycle(&home, JIRA_NOW);
    let groups: Vec<&Value> = shown["groups"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|group| group["kind"] == "source")
        .collect();
    assert_eq!(groups.len(), 1, "{groups:?}");
    let group = groups[0].clone();
    assert_eq!(group["label"], "Add 3 trackers to project syn-onboarding");
    assert_eq!(group["count"], 3);
    assert_eq!(
        group["why"],
        "each is a child of PROJ-7, which project syn-onboarding already follows"
    );
    assert!(
        group["accept"]
            .as_str()
            .unwrap()
            .starts_with("Adds all 3 to the sources of project syn-onboarding"),
        "{group}"
    );
    assert_eq!(group["links"], json!([link("PROJ-7", "PROJ-7 (parent)")]));
    for row in shown["inbox"].as_array().unwrap() {
        if row["kind"] == "source" {
            assert_eq!(row["group"], group["id"], "{row}");
        }
    }

    // The business-data grant of this home does not hand the decision over.
    let id = group["id"].as_str().unwrap();
    let (status, body) = post(
        &home,
        JIRA_NOW,
        &format!("/api/inbox-group/{id}/accept"),
        &json!({"yes":true,"ids":group["ids"]}),
    );
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        body["result"],
        json!({"group":id,"action":"accept","kind":"source","decided":3,"failed":[],"left":0})
    );
    let refs = sources(&home);
    for key in ["PROJ-101", "PROJ-102", "PROJ-103"] {
        assert!(refs.iter().any(|found| found == key), "{refs:?}");
    }
    assert!(proposals(&view(&home, JIRA_NOW), "source").is_empty());
}

/// The refs that project `syn-onboarding` follows.
fn sources(home: &Home) -> Vec<String> {
    let ledger = home.read("work/projects.yaml");
    let ledger = careerbrew_vault::json_yaml::yaml_read(&ledger).unwrap();
    let ledger = careerbrew_setup::value::from_canon(&ledger);
    ledger["projects"]["syn-onboarding"]["sources"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|source| source["ref"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn one_research_proposal_is_decided_on_the_web_with_the_business_grant() {
    let home = researched();
    let rows = proposals(&cycle(&home, JIRA_NOW), "source");
    let id = |key: &str| {
        let row = rows.iter().find(|row| row["data"]["ref"] == key).unwrap();
        row["id"].as_str().unwrap().to_owned()
    };
    for (key, action, status) in [
        ("PROJ-101", "accept", "accepted"),
        ("PROJ-102", "dismiss", "dismissed"),
    ] {
        let path = format!("/api/inbox/{}/{action}", id(key));
        let (code, body) = post(&home, JIRA_NOW, &path, &json!({}));
        assert_eq!(code, 200, "{body}");
        assert_eq!(body["item"]["status"], status, "{body}");
    }
    let refs = sources(&home);
    assert!(refs.iter().any(|found| found == "PROJ-101"), "{refs:?}");
    assert!(!refs.iter().any(|found| found == "PROJ-102"), "{refs:?}");
}

/// A feed that is one event with no calendar around it.
const LONE_EVENT: &str = "BEGIN:VEVENT\r\nUID:lone\r\nDTSTART:20261007T130000Z\r\n\
    DTEND:20261007T140000Z\r\nSUMMARY:Synthetic review\r\nEND:VEVENT\r\n";

/// A calendar server on this machine, and the count of its requests.
fn feed(text: &'static str) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let requests = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = requests.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().map_while(Result::ok) {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|bytes| bytes > 2) {
                line.clear();
            }
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len(),
            );
        }
    });
    (format!("http://{address}/lone.ics"), requests)
}

/// A repeating meeting that starts in one zone and ends in UTC.
const TWO_ZONES: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:zones\r\n\
    DTSTART;TZID=America/Toronto:20261007T090000\r\nDTEND:20261007T140000Z\r\n\
    RRULE:FREQ=DAILY\r\nSUMMARY:Synthetic sync\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

/// An event that lasts more than a year, from later today, and an ordinary one.
const OVER_A_YEAR: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:long\r\n\
    DTSTART:20261007T130000Z\r\nDTEND:20271201T140000Z\r\nSUMMARY:Synthetic leave\r\n\
    END:VEVENT\r\nBEGIN:VEVENT\r\nUID:short\r\nDTSTART:20261007T110000Z\r\n\
    DTEND:20261007T113000Z\r\nSUMMARY:Synthetic check\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

/// A lone event with a property line after it, which only Python reads.
const AFTER_EVENT: &str = "BEGIN:VEVENT\r\nUID:after\r\nDTSTART:20261007T130000Z\r\n\
    DTEND:20261007T140000Z\r\nSUMMARY:Synthetic review\r\nEND:VEVENT\r\nX-AFTER:1\r\n";

/// A calendar with an `END` that closes nothing open: the file is damaged.
const STRAY_END: &str = "BEGIN:VCALENDAR\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

/// Cut before the calendar closes: the parser cannot read it.
const CUT: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:cut\r\nEND:VEVENT\r\n";

#[test]
fn a_decision_fetches_a_feed_once_and_saves_whatever_the_feed_holds() {
    for text in [LONE_EVENT, TWO_ZONES, OVER_A_YEAR, AFTER_EVENT, CUT] {
        let home = researched();
        let rows = proposals(&cycle(&home, JIRA_NOW), "source");
        let id = rows[0]["id"].as_str().unwrap();
        let (url, requests) = feed(text);
        home.write(
            "day/calendars.yaml",
            "calendars:\n- {kind: ics, url: 'env:SYNTHETIC_ICS'}\n",
        );
        // `post_with` fails on a hand-over, which would make Python fetch again.
        let (code, body) = post_with(
            &home,
            JIRA_NOW,
            &format!("/api/inbox/{id}/accept"),
            &json!({}),
            &[("SYNTHETIC_ICS", &url)],
        );
        assert_eq!(code, 200, "{text}: {body}");
        assert_eq!(body["item"]["status"], "accepted", "{body}");
        assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 1);
        let kept = rows[0]["data"]["ref"].as_str().unwrap();
        let refs = sources(&home);
        assert!(refs.iter().any(|found| found == kept), "{refs:?}");
        if text == OVER_A_YEAR {
            let plan = home.read("day/plan-2026-10-07.json");
            assert!(plan.contains("Synthetic leave"), "{plan}");
            assert!(plan.contains("Synthetic check"), "{plan}");
        }
        if text == CUT {
            let plan = home.read("day/plan-2026-10-07.json");
            assert!(
                plan.contains("item 1, line 1") && plan.contains("Subscribe again"),
                "{plan}"
            );
        }
    }
}

const NESTED: &str = "BEGIN:VCALENDAR\r\nBEGIN:VCALENDAR\r\nEND:VCALENDAR\r\nEND:VCALENDAR\r\n";

fn assert_repair(errors: &Value, key: &str, url: &str) {
    let note = format!("item 2, line 2: invalid calendar component at key {key}. Subscribe again or remove item 2 from day/calendars.yaml.");
    assert_eq!(errors, &json!([note]));
    assert!(!errors.to_string().contains(url));
}

#[test]
fn web_plans_keep_good_meetings_and_show_the_subscription_repair() {
    let _web = WEB_HOME.lock().unwrap_or_else(|held| held.into_inner());
    let home = home("timezone: Etc/UTC\n");
    home.write(
        "day/good.ics",
        &format!("BEGIN:VCALENDAR\r\n{LONE_EVENT}END:VCALENDAR\r\n"),
    );
    let file = home.data.join("day/good.ics");
    home.write(
        "day/calendars.yaml",
        &format!(
        "calendars:\n- {{kind: ics, path: '{}'}}\n- {{kind: ics, url: 'env:SYNTHETIC_PLAN_ICS'}}\n",
        file.display()
    ),
    );
    for path in ["/api/week", "/api/today"] {
        let (url, requests) = feed(NESTED);
        std::env::set_var("SYNTHETIC_PLAN_ICS", &url);
        let (code, body) = home.get(JIRA_NOW, path).expect("native calendar answer");
        std::env::remove_var("SYNTHETIC_PLAN_ICS");
        assert_eq!(code, 200, "{path}");
        assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(!body.to_string().contains(&url));
        let (day, errors) = if path == "/api/week" {
            (&body["days"][0], &body["calendar_errors"])
        } else {
            (&body["plan"], &body["plan"]["calendar_errors"])
        };
        assert!(
            day["meetings"].to_string().contains("Synthetic review"),
            "{path}"
        );
        if path == "/api/week" {
            assert_eq!(errors.as_array().unwrap().len(), 2);
            assert_eq!(
                errors[1],
                "careerbrew could not read a calendar, so it cannot say which tasks fit."
            );
            assert_repair(&json!([errors[0]]), "BEGIN", &url);
        } else {
            assert_repair(errors, "BEGIN", &url);
        }
    }
}

#[test]
fn the_day_log_child_returns_the_repair_for_local_damage() {
    let home = home("timezone: Etc/UTC\n");
    home.write("day/feed.ics", STRAY_END);
    home.write(
        "day/calendars.yaml",
        &format!(
            "calendars:\n- {{kind: ics, path: '{}'}}\n",
            home.data.join("day/feed.ics").display()
        ),
    );
    let (code, body, err) = home.run(JIRA_NOW, &["__web-daylog"]);
    assert_eq!(code, 2, "{err}");
    assert_eq!(body, "error: day/feed.ics, line 2: invalid calendar component at key END (fix: restore it from a backup). Nothing was changed.");
    assert!(!home.data.join("day/plan-2026-10-07.json").exists());
    assert!(!home.data.join("day/log-2026-10-07.md").exists());
}

#[test]
fn a_damaged_subscription_saves_the_decision_and_names_the_repair() {
    for (text, key) in [(NESTED, "BEGIN"), (STRAY_END, "END")] {
        let home = researched();
        let rows = proposals(&cycle(&home, JIRA_NOW), "source");
        let id = rows[0]["id"].as_str().unwrap();
        let (url, requests) = feed(text);
        home.write(
            "day/calendars.yaml",
            "calendars:\n- {kind: false}\n- {kind: ics, url: 'env:SYNTHETIC_ICS'}\n",
        );
        let (code, body) = post_with(
            &home,
            JIRA_NOW,
            &format!("/api/inbox/{id}/accept"),
            &json!({}),
            &[("SYNTHETIC_ICS", &url)],
        );
        assert_eq!(requests.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(code, 200);
        assert_eq!(body["item"]["status"], "accepted");
        let kept = rows[0]["data"]["ref"].as_str().unwrap();
        assert!(sources(&home).iter().any(|source| source == kept));
        assert!(!body.to_string().contains(&url));
        let plan = home.read("day/plan-2026-10-07.json");
        assert!(!plan.contains(&url));
        let plan: Value = serde_json::from_str(&plan).unwrap();
        assert_repair(&plan["calendar_errors"], key, &url);
    }
}

#[test]
fn a_decision_with_a_damaged_calendar_file_says_the_file_line_and_repair() {
    let home = researched();
    let rows = proposals(&cycle(&home, JIRA_NOW), "source");
    let id = rows[0]["id"].as_str().unwrap();
    home.write("day/feed.ics", STRAY_END);
    let file = home.data.join("day/feed.ics");
    home.write(
        "day/calendars.yaml",
        &format!("calendars:\n- {{kind: ics, path: '{}'}}\n", file.display()),
    );
    let before = sources(&home);
    let snapshot = || {
        [
            "day/inbox.json",
            "day/plan-2026-10-07.json",
            "day/log-2026-10-07.md",
        ]
        .map(|name| std::fs::read(home.data.join(name)).ok())
    };
    let before_files = snapshot();
    let (code, body) = post_with(
        &home,
        JIRA_NOW,
        &format!("/api/inbox/{id}/accept"),
        &json!({}),
        &[],
    );
    assert_eq!(code, 400, "{body}");
    assert!(before_files == snapshot());
    let said = body.to_string();
    for part in ["day/feed.ics", "line 2", "restore it from a backup"] {
        assert!(said.contains(part), "{part}: {said}");
    }
    assert_eq!(sources(&home), before);
    let items: Value = serde_json::from_str(&home.read("day/inbox.json")).unwrap();
    let items = items.as_array().or_else(|| items["items"].as_array());
    let item = items.unwrap().iter().find(|item| item["id"] == id).unwrap();
    assert_eq!(item["status"], "open", "{item}");
}

#[test]
fn dismiss_all_dismisses_each_agent_task_and_a_smaller_set_stays_rows() {
    let home = home(ZONE);
    chores(&home, 0..3);
    agent_task(
        &home,
        NOW,
        "Synthetic chore with its own reason",
        "a different reason",
        &[],
    );
    let group = group(&view(&home, NOW));
    assert_eq!(group["label"], "Plan 3 tasks an agent added");
    assert_eq!(group["why"], format!("an agent added them: {WHY}"));
    assert!(
        group["dismiss"]
            .as_str()
            .unwrap()
            .contains("Sets all 3 tasks to dismissed"),
        "{group}"
    );
    let id = group["id"].as_str().unwrap();
    let code = home.review(NOW, "dismiss-all", id);
    home.ok(NOW, &["day", "dismiss-all", id, "--yes", &code]);
    let mut all = statuses(&home);
    all.sort();
    assert_eq!(all, ["dismissed", "dismissed", "dismissed", "proposed"]);
    let left = one_task(&view(&home, NOW));
    assert!(left.get("group").is_none(), "{left}");
}

#[test]
fn accept_all_decides_only_the_rows_the_owner_confirmed() {
    let home = home(ZONE);
    chores(&home, 0..3);
    let seen = group(&view(&home, NOW));
    assert_eq!(seen["count"], 3);
    // The same reason: they join the same group after the owner saw three.
    chores(&home, 3..5);
    let grown = group(&view(&home, NOW));
    assert_eq!((&grown["id"], &grown["count"]), (&seen["id"], &json!(5)));
    let id = seen["id"].as_str().unwrap();
    let path = format!("/api/inbox-group/{id}/accept");
    let confirmed = json!({"yes":true,"ids":seen["ids"]});
    let (status, body) = post(&home, NOW, &path, &confirmed);
    assert_eq!(status, 200, "{body}");
    assert_eq!(
        (&body["result"]["decided"], &body["result"]["left"]),
        (&json!(3), &json!(2))
    );
    assert_eq!(
        titles(&home, "proposed"),
        ["Synthetic chore delta", "Synthetic chore kappa"]
    );
    // Three alike rows again: the same group, none of them confirmed.
    chores(&home, 5..6);
    let (status, body) = post(&home, NOW, &path, &confirmed);
    assert_eq!(status, 400, "{body}");
    assert!(
        body.to_string()
            .contains("none of the 3 suggestions you confirmed is still open"),
        "{body}"
    );
    assert_eq!(titles(&home, "proposed").len(), 3);
}

#[test]
fn the_group_size_is_a_setting() {
    let home = home(ZONE);
    chores(&home, 0..3);
    home.ok(NOW, &["config", "set", "inbox_group_min", "4"]);
    assert_eq!(cycle(&home, NOW)["groups"], json!([]));
    let (code, out, err) = home.run(NOW, &["config", "set", "inbox_group_min", "1"]);
    assert_ne!(code, 0, "{out}{err}");
    assert!(
        format!("{out}{err}").contains("from 2 to 100"),
        "{out}{err}"
    );
}

#[test]
fn accept_all_needs_yes_in_the_cli_and_an_agent_never_sees_titles() {
    let home = home(ZONE);
    chores(&home, 0..3);
    let gid = group(&view(&home, NOW))["id"].as_str().unwrap().to_owned();
    let (code, out, err) = home.run(NOW, &["day", "accept-all", &gid]);
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.contains("add --yes --count 3"), "{out}");
    assert!(!out.contains("Synthetic chore"), "{out}");
    assert_eq!(titles(&home, "proposed").len(), 3);
    chores(&home, 3..4);
    let (code, out, err) = home.run(NOW, &["day", "accept-all", &gid, "--yes", "--count", "3"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("now holds 4 suggestions, not 3"), "{out}");
    assert_eq!(titles(&home, "proposed").len(), 4);
    let review = home.review(NOW, "accept-all", &gid);
    let args = ["day", "accept-all", &gid, "--yes", "--count", "4", &review];
    let (code, out, err) = home.run(NOW, &args);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains(&format!("{gid}: 4 accepted")), "{out}");
    assert_eq!(statuses(&home), ["open"; 4]);
    let (code, out, err) = home.run(NOW, &["day", "accept-all", &gid, "--yes"]);
    assert_eq!(code, 1, "a decided group is gone: {out}{err}");
}

// Intentional difference from Python (#3202). Equal counts do not prove membership.
#[test]
fn a_group_confirmation_refuses_a_same_size_swap() {
    for action in ["accept-all", "dismiss-all"] {
        let home = home(ZONE);
        chores(&home, 0..3);
        let seen = group(&view(&home, NOW));
        let id = seen["id"].as_str().unwrap();
        let removed = seen["ids"][2].as_str().unwrap();
        let confirm = ["day", action, id, "--yes", "--count", "3"];
        let first = home.review(NOW, action, id);
        home.ok(NOW, &["day", "dismiss", removed]);
        chores(&home, 3..4);
        let current = group(&view(&home, NOW));
        let added = current["ids"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| !seen["ids"].as_array().unwrap().contains(row))
            .unwrap()
            .as_str()
            .unwrap();
        let second = home.review(NOW, action, id);
        assert_eq!(home.run(NOW, &confirm).0, 1, "review required");
        let stale = ["day", action, id, "--yes", "--count", "3", &first];
        let (code, out, err) = home.run(NOW, &stale);
        assert_eq!(code, 1, "{out}{err}");
        assert!(
            out.contains(&format!("look again (careerbrew day {action} {id})")),
            "{out}"
        );
        assert_eq!(titles(&home, "proposed").len(), 3);
        let pending = group(&view(&home, NOW));
        assert!(pending["ids"].as_array().unwrap().contains(&json!(added)));
        home.ok(NOW, &["day", action, id, "--yes", "--count", "3", &second]);
        assert!(titles(&home, "proposed").is_empty());
    }
}

#[test]
fn the_web_app_needs_yes_for_a_group() {
    for names in [["alpha", "beta", "gamma", "delta"], ["1", "2", "3", "4"]] {
        let home = home(ZONE);
        let task =
            |word: &str| agent_task(&home, NOW, &format!("Synthetic chore {word}"), WHY, &[]);
        for word in &names[..3] {
            task(word);
        }
        let seen = group(&view(&home, NOW));
        let path = format!("/api/inbox-group/{}/accept", seen["id"].as_str().unwrap());
        for (body, said) in [
            (json!({}), "confirm it"),
            (json!({"yes":true}), "send their ids"),
        ] {
            let (status, answer) = post(&home, NOW, &path, &body);
            assert_eq!(status, 400, "{answer}");
            assert!(answer.to_string().contains(said), "{answer}");
        }
        // A row joins while the page asks "Accept all 3?".
        task(names[3]);
        let (status, out) = post(&home, NOW, &path, &json!({"yes":true,"ids":seen["ids"]}));
        assert_eq!(status, 200, "{out}");
        assert_eq!(
            (&out["result"]["decided"], &out["result"]["left"]),
            (&json!(3), &json!(1))
        );
        assert_eq!(out["groups"], json!([]), "{out}");
        assert!(!out["inbox"].is_null(), "{out}");
        assert_eq!(
            titles(&home, "proposed"),
            [format!("Synthetic chore {}", names[3])]
        );
    }
}

fn feed_add(home: &Home, event: Value) {
    let mut row = json!({"source":"github","title":"synthetic event"});
    for (key, value) in event.as_object().unwrap() {
        row[key] = value.clone();
    }
    let file = home.base.join("feed.jsonl");
    std::fs::write(&file, format!("{row}\n")).unwrap();
    home.ok(NOW, &["work", "feed", "add", file.to_str().unwrap()]);
}

fn review(id: &str, at: &str) -> Value {
    json!({"id":id,"at":at,"kind":"review","actor":"me","url":PULL})
}

#[test]
fn a_review_you_gave_expires_the_review_ask_and_bring_back_keeps_it() {
    let home = home(ZONE);
    agent_task(
        &home,
        NOW,
        "Review acme/shop#12 for the release",
        WHY,
        &[PULL],
    );
    let mut done = review("gh:review:1", "2026-10-19T10:30");
    done["url"] = format!("{PULL}#pullrequestreview-1").into();
    feed_add(&home, done);
    let shown = cycle(&home, NOW);
    assert!(proposals(&shown, "agent-task").is_empty(), "{shown}");
    // Kept, never deleted.
    let items = saved(&home);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["status"], "expired");
    assert_eq!(items[0]["expired"]["what"], "you gave a review (github)");
    let hidden = shown["expired"].as_array().unwrap();
    assert_eq!(hidden.len(), 1, "{shown}");
    assert!(
        hidden[0]["what"].as_str().unwrap().starts_with("Plan task"),
        "{shown}"
    );
    assert!(
        hidden[0]["expired"]["url"]
            .as_str()
            .unwrap()
            .starts_with(PULL),
        "{shown}"
    );
    let id = items[0]["id"].as_str().unwrap().to_owned();
    home.ok(NOW, &["day", "reopen", &id]);
    let back = one_task(&cycle(&home, NOW));
    assert!(back.get("maybe_done").is_none(), "{back}");
    assert_eq!(saved(&home)[0]["keep"], true);
    let (code, out, err) = home.run(NOW, &["day", "reopen", &id]);
    assert_ne!(code, 0, "{out}{err}");
    assert!(
        format!("{out}{err}").contains("only a suggestion careerbrew hid"),
        "{out}{err}"
    );
}

#[test]
fn an_unsure_match_only_says_maybe_done() {
    let home = home(ZONE);
    agent_task(&home, NOW, "Write release notes for acme/shop#12", WHY, &[]);
    home.write(
        "work/evidence.jsonl",
        &format!(
            "{}\n",
            json!({"id":"pr:acme/shop#12","kind":"pr","title":"Ship the cart","url":PULL,"at":"2026-10-18T09:00:00Z","state":"MERGED"})
        ),
    );
    let row = one_task(&cycle(&home, NOW));
    assert_eq!(row["status"], "open", "{row}");
    // Notes are not a merge: the row stays, with its reason.
    assert_eq!(row["maybe_done"]["what"], "PR acme/shop#12 merged", "{row}");
}

#[test]
fn ci_green_expires_a_ci_ask_only_while_it_is_the_latest_run() {
    let home = home(ZONE);
    agent_task(
        &home,
        NOW,
        "Fix the failing build on acme/shop#12",
        WHY,
        &[],
    );
    let run = |id: &str, at: &str, status: &str| {
        feed_add(
            &home,
            json!({"id":id,"at":at,"kind":"ci","status":status,"title":"CI on acme/shop#12"}),
        );
    };
    let state = || {
        saved(&home)
            .iter()
            .map(|item| item["status"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    run("ci:1", "2026-10-19T10:00", "success");
    run("ci:2", "2026-10-19T11:00", "failure");
    home.ok(NOW, &["day", "inbox"]);
    assert_eq!(state(), ["open"], "a later red run: still failing");
    run("ci:3", "2026-10-19T12:00", "success");
    home.ok(NOW, &["day", "inbox"]);
    assert_eq!(state(), ["expired"]);
}

#[test]
fn a_review_before_the_ask_is_only_maybe_done() {
    let home = home(ZONE);
    feed_add(&home, review("gh:review:0", "2026-10-18T10:30"));
    agent_task(&home, NOW, "Review acme/shop#12 again", WHY, &[]);
    let row = one_task(&cycle(&home, NOW));
    assert_eq!(
        row["maybe_done"]["what"], "you gave a review (github)",
        "{row}"
    );
}

#[test]
fn expiry_is_a_setting_and_only_uses_data_already_read() {
    let home = home(ZONE);
    agent_task(&home, NOW, "Review acme/shop#12", WHY, &[]);
    feed_add(&home, review("gh:review:1", "2026-10-19T10:30"));
    home.ok(NOW, &["config", "set", "inbox_expire_done", "false"]);
    home.ok(NOW, &["day", "inbox"]);
    assert_eq!(saved(&home).len(), 1);
    assert_eq!(saved(&home)[0]["status"], "open");
}

#[test]
fn the_checklist_marks_steps_from_data_and_hides_when_asked() {
    let home = home(ZONE);
    let checklist = || {
        let _web = WEB_HOME.lock().unwrap_or_else(|held| held.into_inner());
        let (status, body) = home.get(NOW, "/api/checklist").expect("native checklist");
        assert_eq!(status, 200, "{body}");
        body
    };
    let first = checklist();
    assert_eq!(
        (&first["done"], &first["total"], &first["show"]),
        (&json!(0), &json!(6), &json!(true)),
        "{first}"
    );
    // The owner's own task, as Python's `priorities.add`; the switch counts
    // only beside the fixture's empty marker.
    std::fs::write(home.base.join(".data.careerbrew-test-owner"), "").unwrap();
    let owner = [("CAREERBREW_TEST_OWNER", "1")];
    let (code, out, err) = home.run_with(NOW, &owner, &["work", "task", "Synthetic first task"]);
    assert_eq!(code, 0, "{out}{err}");
    home.ok(NOW, &["config", "set", "pm_slack", "#syn-updates"]);
    let steps = checklist();
    let done: Vec<&str> = steps["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|step| step["done"] == true)
        .filter_map(|step| step["id"].as_str())
        .collect();
    assert_eq!(done, ["task", "pm"]);
    let out = home.ok(NOW, &["checklist"]);
    for said in [
        "getting started: 2 of 6 done",
        "[x] Add your first task",
        "[ ] Turn on the day watcher: careerbrew day watch on",
    ] {
        assert!(out.contains(said), "{said}: {out}");
    }
    home.ok(NOW, &["config", "set", "first_run_checklist", "false"]);
    assert_eq!(checklist()["show"], false);
}
