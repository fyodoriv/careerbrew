//! `tests/unit/test_task_links.py`: a task's links reach the saved file, the
//! web rows and the day log. No Python runs.
mod port_home;
use careerbrew_projects::{priorities, project_priority};
use port_home::Home;
use serde_json::{json, Value};

const NOW: &str = "2026-10-20T09:00:00";
const FILE: &str = "https://github.example.com/acme/shop/blob/main/src/app.py";
const TICKET: &str = "https://jira.example.com/browse/SHOP-12";
const SHORT: &str = "github.example.com/…/app.py";

#[test]
fn a_link_is_a_url_or_label_equals_url_and_only_http_is_web() {
    for url in [
        FILE,
        "https://x.example.com/search?q=a=b",
        "https://x.example.com/r?next=https://y.example.com/a",
        "https://sso.example.com/login?return_to=http://y.example.com/a",
        "HTTPS://X.EXAMPLE.COM/a",
    ] {
        assert_eq!(
            priorities::parse_link(url),
            json!({"label": "", "url": url})
        );
        assert!(priorities::is_web(url), "{url}");
    }
    for (value, label, url) in [
        (format!("ticket={TICKET}"), "ticket", TICKET),
        (
            "post in #checkout=https://slack.example.com/c".into(),
            "post in #checkout",
            "https://slack.example.com/c",
        ),
        (
            "sign in=https://x.example.com/r?next=https://y.example.com/a".into(),
            "sign in",
            "https://x.example.com/r?next=https://y.example.com/a",
        ),
    ] {
        assert_eq!(
            priorities::parse_link(&value),
            json!({"label": label, "url": url})
        );
        assert!(priorities::is_web(url), "{url}");
    }
    for value in [
        "javascript:alert(1)",
        "click=javascript:alert(1)",
        "data:text/html,<b>x</b>",
        "file:///etc/hosts",
        "https://",
        "src/app.py",
    ] {
        assert_eq!(
            priorities::parse_link(value),
            json!({"label": "", "url": value})
        );
        assert!(!priorities::is_web(value), "{value}");
    }
}

#[test]
fn work_task_saves_the_links_warns_once_and_logs_only_counts() {
    let home = Home::new(&[]);
    // The mark that lets this one home take owner input from a pipe.
    std::fs::write(home.base.join(".data.careerbrew-test-owner"), "").unwrap();
    let ticket = format!("ticket={TICKET}");
    let args = [
        "work",
        "task",
        "Ping CANARY-EMPLOYER-3X",
        "--why",
        "asked in chat",
        "--link",
        FILE,
        "--link",
        &ticket,
        "--link",
        "#checkout",
    ];
    let (code, out, err) = home.run_with(NOW, &[("CAREERBREW_TEST_OWNER", "1")], &args);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("warning: --link '#checkout' is not a full http(s):// URL"),
        "{out}"
    );
    assert_eq!(out.matches("warning").count(), 1, "{out}");
    assert!(out.contains("added t001"), "{out}");
    let saved = careerbrew_setup::value::yaml_read(&home.read("work/tasks.yaml")).unwrap();
    let task = &saved["tasks"][0];
    assert_eq!(
        task["links"],
        json!([{"label": "", "url": FILE}, {"label": "ticket", "url": TICKET}, {"label": "", "url": "#checkout"}])
    );
    assert!(task.get("link").is_none());
    assert_eq!(
        priorities::links(task),
        [
            json!({"label": SHORT, "url": FILE}),
            json!({"label": "ticket", "url": TICKET}),
            json!({"label": "#checkout", "url": "#checkout"}),
        ]
    );
    let raw = home.read("logs/events.jsonl");
    let event = raw
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|event| event["event"] == "work.task")
        .unwrap();
    for (key, value) in [
        ("status", json!("open")),
        ("source_kind", json!("user")),
        ("links", json!(3)),
        ("web_links", json!(2)),
        ("story", json!("us-70")),
    ] {
        assert_eq!(event[key], value, "{key}: {event}");
    }
    for private in ["example.com", "CANARY", "checkout"] {
        assert!(!raw.contains(private), "{private}: {raw}");
    }
}

#[test]
fn a_task_keeps_eight_links_and_says_so() {
    let home = Home::new(&[]);
    let links: Vec<String> = (0..10)
        .map(|n| format!("https://x.example.com/{n}"))
        .collect();
    let mut args = vec!["work", "task", "Many links", "--why", "review"];
    for link in &links {
        args.extend(["--link", link]);
    }
    let out = home.ok(NOW, &args);
    assert!(out.contains("the last 2 were left out"), "{out}");
    let saved = careerbrew_setup::value::yaml_read(&home.read("work/tasks.yaml")).unwrap();
    assert_eq!(saved["tasks"][0]["links"].as_array().unwrap().len(), 8);
}

#[test]
fn an_empty_old_link_is_no_link() {
    let mut task = json!({"id": "t001", "link": ""});
    priorities::migrate_link(&mut task);
    assert!(task.get("links").is_none(), "{task}");
    assert!(task.get("link").is_none(), "{task}");
}

#[test]
fn a_project_is_matched_through_the_second_link() {
    let task = json!({"id": "t001", "title": "Polish the output",
        "links": [{"label": "", "url": TICKET},
                  {"label": "", "url": "https://github.example.com/acme/dotfiles/issues/3"}]});
    let entries = [json!({"name": "tooling", "rank": 1, "match": ["dotfiles"]})];
    let hit = project_priority::of_task(&task, &serde_json::Map::new(), &entries);
    assert_eq!(hit.unwrap()["name"], "tooling");
}

#[test]
fn the_day_log_takes_the_first_web_link_and_never_a_script_link() {
    let detail = |task: Value| {
        careerbrew_day::log_detail::plan_detail(&task, &serde_json::Map::new(), "planned", &[])
            .unwrap()
    };
    let script = detail(
        json!({"id": "t001", "title": "Ping", "links": [{"label": "", "url": "javascript:alert(1)"}]}),
    );
    assert_eq!(script["url"], "", "{script}");
    let mixed = detail(json!({"id": "t002", "title": "Review the export",
        "links": [{"label": "", "url": "notes.md"}, {"label": "", "url": TICKET}]}));
    assert_eq!(mixed["url"], TICKET, "{mixed}");
    assert!(mixed["related"].to_string().contains("SHOP-12"), "{mixed}");
}

/// The rows of task `id` in `list`.
fn of<'a>(list: &'a Value, id: &str) -> Vec<&'a Value> {
    let rows = list
        .as_array()
        .unwrap_or_else(|| panic!("not a list: {list}"));
    rows.iter()
        .filter(|row| row["task"] == id || row["ref"] == id)
        .collect()
}

#[test]
fn today_week_and_focus_rows_carry_the_links_and_the_tasks_own_why() {
    let tasks = format!(
        "tasks:\n- id: t001\n  title: Tell the owner\n  impact: 5\n  urgency: 5\n  estimate_h: 0.5\n  competencies: []\n  due: null\n  status: open\n  source: user\n  why: the owner asked\n  links:\n  - label: ''\n    url: {FILE}\n  - label: ticket\n    url: {TICKET}\n- id: t002\n  title: An old task\n  impact: 4\n  urgency: 4\n  estimate_h: 0.5\n  competencies: []\n  due: null\n  status: open\n  source: user\n  why: ''\n  link: {TICKET}\n"
    );
    let home = Home::new(&[("work/tasks.yaml", &tasks)]);
    let get = |path: &str| {
        let (status, body) = home.get(NOW, path).expect(path);
        assert_eq!(status, 200, "{path}: {body}");
        body
    };
    let check = |place: &str, row: &Value, links: &Value, why: &str| {
        assert_eq!(&row["links"], links, "{place}: {row}");
        assert_eq!(row["task_why"], json!(why), "{place}: {row}");
    };
    let new = json!([{"label": SHORT, "url": FILE}, {"label": "ticket", "url": TICKET}]);
    let old = json!([{"label": "jira.example.com/…/SHOP-12", "url": TICKET}]);
    let today = get("/api/today");
    assert_eq!(today["next"]["task"], "t001", "{today}");
    check("next", &today["next"], &new, "the owner asked");
    let week = get("/api/week?days=7");
    let focus = get("/api/focus");
    for (id, links, why) in [("t001", &new, "the owner asked"), ("t002", &old, "")] {
        let planned = of(&today["plan"]["schedule"], id);
        assert!(!planned.is_empty(), "today {id}: {today}");
        for row in planned {
            check("today", row, links, why);
        }
        let days = week["days"].as_array().unwrap();
        let weekly: Vec<&Value> = days
            .iter()
            .flat_map(|day| of(&day["schedule"], id))
            .collect();
        assert!(!weekly.is_empty(), "week {id}: {week}");
        for row in weekly {
            check("week", row, links, why);
        }
    }
    let horizons = focus["horizons"].as_array().unwrap();
    for name in ["now", "today"] {
        let horizon = horizons.iter().find(|h| h["id"] == name).expect(name);
        let rows = of(&horizon["items"], "t001");
        assert!(!rows.is_empty(), "{name}: {focus}");
        for row in rows {
            check(name, row, &new, "the owner asked");
            assert!(row["why"].to_string().contains("score"), "{name}: {row}");
        }
    }
}
