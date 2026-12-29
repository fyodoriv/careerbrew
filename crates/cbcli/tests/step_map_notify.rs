//! Unit test map (#2088): the notification cases that
//! no other Rust test holds. A fake notifier logs each call and answers with a click, so no real pop-up
//! shows. All data is made up. No Python runs.

mod port_home;
#[path = "common/web_peer.rs"]
mod web_peer;

use careerbrew_live::notify;
use careerbrew_web::http::Request;
use careerbrew_web::server::Outcome;
use port_home::{Home, Ran};
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;

const NOW: &str = "2026-10-21T10:00:00-04:00";
const FRESH: &str = "2026-10-21T13:30:00Z";
const DM: &str = "Slack: a direct message asks you";
const SETTINGS: &str = "timezone: Etc/GMT+4\nwork_checkouts: []\nnotify_events: true\n\
                        notify_backend: alerter\nnotify_quiet_hours: ''\nnotify_batch_minutes: 0\n";

struct Desk {
    home: Home,
}

impl Desk {
    /// `extra` settings lines win over the defaults above.
    fn new(extra: &str) -> Self {
        let mut settings: Vec<&str> = SETTINGS
            .lines()
            .filter(|line| {
                let key = line.split(':').next().unwrap();
                !extra
                    .lines()
                    .any(|other| other.split(':').next() == Some(key))
            })
            .collect();
        settings.extend(extra.lines());
        let home = Home::new(&[("settings.yaml", &(settings.join("\n") + "\n"))]);
        let desk = Self { home };
        for tool in ["alerter", "terminal-notifier"] {
            desk.tool(tool);
        }
        desk
    }

    fn tool(&self, name: &str) {
        let bin = self.home.base.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let script = "#!/bin/sh\n{ echo \"--- ${0##*/}\"; for a in \"$@\"; do printf '%s\\n' \"$a\"; done; } >> \"$LOG\"\n\
                      [ -z \"$BEFORE\" ] || eval \"$BEFORE\" >/dev/null\necho \"$CLICK\"\n";
        std::fs::write(bin.join(name), script).unwrap();
        std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn envs(&self) -> Vec<(&'static str, String)> {
        let base = self.home.base.display();
        vec![
            ("PATH", format!("{base}/bin:/usr/bin:/bin")),
            ("LOG", format!("{base}/notifier.log")),
            ("CAREERBREW_NOTIFY", "on".into()),
        ]
    }

    fn run(&self, now: &str, more: &[(&str, &str)], args: &[&str]) -> Ran {
        let own = self.envs();
        let mut envs: Vec<(&str, &str)> = own.iter().map(|(k, v)| (*k, v.as_str())).collect();
        envs.extend_from_slice(more);
        self.home.run_with(now, &envs, args)
    }

    fn ok(&self, now: &str, args: &[&str]) -> String {
        let (code, out, err) = self.run(now, &[], args);
        assert_eq!(code, 0, "{args:?}: {out}{err}");
        out
    }

    fn check(&self, now: &str) -> String {
        self.ok(now, &["notify", "check", "--wait"])
    }

    fn click(&self, now: &str, click: &str) {
        let (code, out, err) = self.run(now, &[("CLICK", click)], &["notify", "check", "--wait"]);
        assert_eq!(code, 0, "{out}{err}");
    }

    fn feed(&self, now: &str, events: &[Value]) {
        let file = self.home.base.join("events.jsonl");
        let text: String = events.iter().map(|e| format!("{e}\n")).collect();
        std::fs::write(&file, text).unwrap();
        self.ok(now, &["work", "feed", "add", file.to_str().unwrap()]);
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.home.base.join("notifier.log")).unwrap_or_default()
    }

    fn calls(&self) -> Vec<Vec<String>> {
        let mut out: Vec<Vec<String>> = Vec::new();
        for line in self.log().lines() {
            match line.strip_prefix("--- ") {
                Some(tool) => out.push(vec![tool.to_owned()]),
                None => out.last_mut().unwrap().push(line.to_owned()),
            }
        }
        out
    }

    fn rows(&self, key: &str) -> Vec<Value> {
        let state: Value = serde_json::from_str(&self.home.read("day/notifications.json")).unwrap();
        state[key].as_array().unwrap().clone()
    }

    fn items(&self) -> Vec<Value> {
        self.rows("items")
    }

    fn view(&self, now: &str) -> Value {
        self.home.get(now, "/api/notifications").unwrap().1
    }

    /// An open task an agent proposed, and its inbox item.
    fn propose(&self) {
        self.home.write(
            "work/tasks.yaml",
            "tasks: [{id: t1, title: Review the rollout checklist, status: proposed, source: agent}]\n",
        );
        self.home.write(
            "day/inbox.json",
            r#"{"items":[{"id":"in-1","type":"proposal","kind":"agent-task","status":"open","data":{"task":"t1","title":"Review the rollout checklist"}}]}"#,
        );
    }

    fn task_status(&self) -> String {
        let text = self.home.read("work/tasks.yaml");
        let saved: Value = careerbrew_setup::value::yaml_read(&text).unwrap();
        let task = saved["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "t1")
            .unwrap();
        task["status"].as_str().unwrap().to_owned()
    }

    fn inbox_status(&self) -> Value {
        let saved: Value = serde_json::from_str(&self.home.read("day/inbox.json")).unwrap();
        let item = saved["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "in-1")
            .unwrap();
        assert_eq!(item["data"]["task"], "t1");
        item["status"].clone()
    }
}

fn arg<'a>(call: &'a [String], flag: &str) -> &'a str {
    &call[call.iter().position(|a| a == flag).unwrap() + 1]
}

fn ev(id: &str, kind: &str, more: Value) -> Value {
    let mut event = json!({"id": id, "at": FRESH, "title": format!("title of {id}"), "source": "slack",
        "kind": kind, "actor": "other", "to_me": true, "thread": format!("t-{id}")});
    for (key, value) in more.as_object().unwrap() {
        event[key.as_str()] = value.clone();
    }
    event
}

fn dm(id: &str, at: &str) -> Value {
    ev(id, "dm", json!({"at": at}))
}

fn page() -> Value {
    ev(
        "pagerduty:P1",
        "page",
        json!({"source": "pagerduty", "status": "triggered"}),
    )
}

fn in_process(desk: &Desk, more: &[(&str, &str)]) {
    let base = &desk.home.base;
    for (name, value) in [
        ("HOME", base.display().to_string()),
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(desk.home.data.display().to_string()),
        ),
        (
            "CAREERBREW_KEY_FILE",
            base.join("backup.key").display().to_string(),
        ),
        ("CAREERBREW_NOW", NOW.to_owned()),
        ("CAREERBREW_EVENTS", "off".to_owned()),
        ("TZ", "Etc/GMT+4".to_owned()),
    ] {
        std::env::set_var(name, value);
    }
    for (name, value) in desk.envs() {
        std::env::set_var(name, value);
    }
    for (name, value) in more {
        std::env::set_var(name, value);
    }
}

#[test]
fn each_notification_setting_is_checked() {
    let desk = Desk::new("");
    for (key, bad, fix) in [
        ("notify_quiet_hours", "25:00-08:00", "HH:MM-HH:MM"),
        ("notify_quiet_hours", "08:00-08:00", "different times"),
        ("notify_quiet_hours", "evenings", "HH:MM-HH:MM"),
        ("notify_min_priority", "6", "from 1 to 5"),
        ("notify_daily_cap", "-1", "from 0 to 50"),
        (
            "notify_backend",
            "growl",
            "auto, alerter, terminal-notifier, osascript",
        ),
        ("notify_events", "maybe", "true or false"),
    ] {
        let (code, out, err) = desk.run(NOW, &[], &["config", "set", key, bad]);
        assert!(
            code != 0 && format!("{out}{err}").contains(fix),
            "{key} {bad}: {out}{err}"
        );
    }
    desk.ok(NOW, &["config", "set", "notify_quiet_hours", "22:30-07:00"]);
    assert!(desk.home.read("settings.yaml").contains("22:30-07:00"));
    desk.ok(NOW, &["config", "set", "notify_quiet_hours", "none"]);
    assert!(!desk.home.read("settings.yaml").contains("22:30-07:00"));
    let shown = desk.ok(NOW, &["config", "show"]);
    for key in [
        "notify_events",
        "notify_min_priority",
        "notify_quiet_hours",
        "notify_daily_cap",
        "notify_batch_minutes",
        "notify_snooze_minutes",
        "notify_backend",
    ] {
        assert!(shown.contains(key), "{key}: {shown}");
    }
}

#[test]
fn only_news_at_the_threshold_notifies() {
    let desk = Desk::new("notify_min_priority: 4");
    desk.feed(
        NOW,
        &[
            dm("slack:C1:1.0", FRESH),
            ev("slack:C2:2.0", "mention", json!({})),
            page(),
        ],
    );
    desk.check(NOW);
    let mut kinds: Vec<String> = desk.items().iter().map(|r| r["kind"].to_string()).collect();
    kinds.sort();
    assert_eq!(kinds, ["\"dm\"", "\"page\""]);
}

#[test]
fn priority_five_allows_top_project_messages_and_reviews() {
    let desk = Desk::new("notify_min_priority: 5\nproject_priority: ['nightjar=*invoice*']");
    desk.feed(
        NOW,
        &[
            dm("slack:C1:1.0", FRESH),
            ev("slack:C2:2.0", "dm", json!({"title": "invoice"})),
            ev(
                "gh:rr-12",
                "review-request",
                json!({"source": "github", "title": "invoice", "thread": null,
                    "url": "https://github.example.com/example/project/pull/12"}),
            ),
        ],
    );
    desk.check(NOW);
    let items = desk.items();
    assert_eq!(items.len(), 2, "{items:?}");
    for kind in ["dm", "review"] {
        assert!(items
            .iter()
            .any(|item| item["kind"] == kind && item["priority"] == 5));
    }
    let skill = include_str!("../../../skills/careerbrew-day-watch/SKILL.md");
    assert!(skill.lines().any(|line| {
        line.contains("notify_min_priority")
            && line.contains('5')
            && line.contains("direct messages")
            && line.contains("review requests")
            && line.contains("top-ranked project")
    }));
}

#[test]
fn two_asks_on_one_pr_are_one_notification_and_your_review_closes_it() {
    let desk = Desk::new("notify_min_priority: 3");
    let pr = "https://github.example.com/acme/shop/pull/12";
    let gh = |id: &str, kind: &str, link: String, more: Value| {
        let mut event = ev(
            id,
            kind,
            json!({"source": "github", "thread": null, "url": link}),
        );
        for (key, value) in more.as_object().unwrap() {
            event[key.as_str()] = value.clone();
        }
        event
    };
    desk.feed(
        NOW,
        &[
            gh("gh:rr-12", "review-request", pr.into(), json!({})),
            gh(
                "gh:c-12",
                "mention",
                format!("{pr}#issuecomment-3"),
                json!({"at": "2026-10-21T13:40:00Z"}),
            ),
        ],
    );
    desk.check(NOW);
    let items = desk.items();
    assert_eq!(
        (items.len(), items[0]["count"].as_i64()),
        (1, Some(2)),
        "{items:?}"
    );
    let mine = json!({"actor": "me", "to_me": false, "at": "2026-10-21T13:50:00Z"});
    let review = gh(
        "gh:rv-12",
        "review",
        format!("{pr}/files#pullrequestreview-9"),
        mine,
    );
    desk.feed(NOW, &[review]);
    desk.check(NOW);
    let item = &desk.items()[0];
    assert_eq!(
        (&item["status"], &item["resolved"]),
        (&json!("done"), &json!("closed"))
    );
}

#[test]
fn an_accept_click_plans_the_task() {
    let desk = Desk::new("notify_min_priority: 3");
    desk.propose();
    desk.click(NOW, "Accept");
    let calls = desk.calls();
    assert_eq!(
        arg(&calls[0], "-subtitle"),
        "careerbrew: an agent proposes a task"
    );
    assert_eq!(arg(&calls[0], "-actions"), "Accept,Dismiss,Snooze");
    assert_eq!(desk.task_status(), "open");
    assert_eq!(desk.inbox_status(), "accepted");
    assert_eq!(desk.items()[0]["status"], "done");
    assert_eq!(desk.items()[0]["resolved"], "accepted");
}

#[test]
fn priority_five_includes_direct_messages_on_the_top_project() {
    let desk = Desk::new("notify_min_priority: 5\nproject_priority: ['billing=*invoice*']");
    let invoice = json!({"title": "Can you check the invoice?"});
    desk.feed(NOW, &[ev("slack:C3:3.0", "dm", invoice)]);
    desk.check(NOW);
    assert_eq!(desk.items()[0]["priority"], 5);
    assert_eq!(arg(&desk.calls()[0], "-subtitle"), DM);

    let skill = include_str!("../../../skills/careerbrew-day-watch/SKILL.md");
    assert!(!skill.contains("5: pages only"));
    assert!(skill.contains("priority 5") && skill.contains("rank-1 project"));
    assert!(skill.contains("direct messages and review requests"));
}

#[test]
fn a_popup_never_names_your_project_or_the_plugin() {
    let desk = Desk::new("notify_min_priority: 3\nproject_priority: ['nightjar=*invoice*']");
    let plugin = desk.home.base.join("acme");
    std::fs::create_dir(&plugin).unwrap();
    std::fs::write(
        plugin.join("careerbrew-plugin.yaml"),
        "name: acme\nversion: 1.0.0\n",
    )
    .unwrap();
    desk.ok(NOW, &["plugin", "add", plugin.to_str().unwrap()]);
    let invoice = json!({"title": "Mention about the invoice export"});
    desk.feed(NOW, &[ev("slack:C3:3.0", "mention", invoice)]);
    desk.check(NOW);
    let later = "2026-10-21T10:30:00-04:00";
    let suggest = [
        "day",
        "suggest",
        "--plugin",
        "acme",
        "--what",
        "Review the synthetic roadmap doc",
    ];
    let why = [
        "--why",
        "the roadmap doc changed",
        "--accept",
        "Plans time to review it",
    ];
    desk.ok(later, &[suggest.as_slice(), &why].concat());
    desk.check(later);
    let calls = desk.calls();
    let message = "Why: a mention asks you and you have not replied in the thread; it is on your \
                   rank-1 project. Next: reply in the thread in Slack.";
    assert_eq!(arg(&calls[0], "-message"), message);
    assert_eq!(
        arg(&calls[1], "-subtitle"),
        "careerbrew: a plugin suggests something"
    );
    let listed = desk.ok(later, &["notify", "list"]);
    for text in [desk.log(), listed] {
        let text = text.to_lowercase();
        assert!(
            !text.contains("nightjar") && !text.contains("acme"),
            "{text}"
        );
    }
    let view = desk.view(later).to_string();
    assert!(
        view.contains("nightjar, your rank-1 project") && view.contains("plugin acme"),
        "{view}"
    );
}

/// Scripts for the web server and the browser opener. The web folder.
fn stand_in_web(desk: &Desk, port: u16) -> std::path::PathBuf {
    let base = &desk.home.base;
    let dist = base.join("dist");
    std::fs::create_dir_all(&dist).unwrap();
    std::fs::write(dist.join("index.html"), "").unwrap();
    let server = web_peer::server_lines(base, port, 0);
    for (name, body) in [
        ("server", server.as_str()),
        ("open", "echo \"$@\" >> \"$HOME/opened\""),
        ("xdg-open", "echo \"$@\" >> \"$HOME/opened\""),
    ] {
        let path = base.join("bin").join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    dist
}

fn free_port() -> u16 {
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    free.local_addr().unwrap().port()
}

/// `test_alerter_open_click_opens_the_matching_view_through_the_open_flow`:
/// the link with the token goes to the browser, and never to the notifier.
#[test]
fn an_alerter_open_click_gives_the_token_to_the_browser_only() {
    let port = free_port();
    let desk = Desk::new(&format!("serve_port: {port}\nrun_pages: false"));
    let base = desk.home.base.clone();
    let dist = stand_in_web(&desk, port);
    desk.feed(NOW, &[dm("slack:C1:1.0", FRESH)]);
    let server = base.join("bin/server");
    let more = [
        ("CLICK", "@CONTENTCLICKED"),
        ("CAREERBREW_WEB_BIN", server.to_str().unwrap()),
        ("CAREERBREW_WEB_DIST", dist.to_str().unwrap()),
        ("CAREERBREW_NATIVE_PYTHON", "/bin/sh"),
    ];
    let (code, out, err) = desk.run(NOW, &more, &["notify", "check", "--wait"]);
    let pid = std::fs::read_to_string(base.join("pid")).unwrap_or_default();
    let _ = std::process::Command::new("/bin/kill")
        .arg(pid.trim())
        .status();
    assert_eq!(code, 0, "{out}{err}");
    let item = desk.items()[0].clone();
    let id = item["id"].as_str().unwrap();
    let saved: Value = serde_json::from_str(&desk.home.read("day/web-token.json")).unwrap();
    let token = saved["token"].as_str().unwrap();
    assert!(!token.is_empty());
    let opened = std::fs::read_to_string(base.join("opened")).unwrap();
    let want = format!("http://127.0.0.1:{port}/#/notifications/{id}&token={token}");
    assert_eq!(opened.trim_end(), want);
    assert_eq!(item["status"], "read");
    assert!(!desk.log().contains(token) && !desk.log().contains("token="));
}

/// `test_repeats_in_one_thread_are_one_notification_and_never_pop_twice`.
#[test]
fn two_mentions_in_one_thread_are_one_pop_up() {
    let desk = Desk::new("notify_min_priority: 3");
    let mention =
        |id: &str, at: &str| ev(id, "mention", json!({"at": at, "thread": "slack:C2:1.0"}));
    desk.feed(
        NOW,
        &[
            mention("slack:C2:1.0", FRESH),
            mention("slack:C2:1.5", "2026-10-21T13:40:00Z"),
        ],
    );
    desk.check(NOW);
    desk.check(NOW);
    let items = desk.items();
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["count"], 2, "{items:?}");
    assert_eq!(desk.calls().len(), 1);
}

/// `test_alerter_snooze_hides_it_until_the_snooze_ends`.
#[test]
fn a_snooze_shows_no_pop_up_until_it_ends() {
    let desk = Desk::new("notify_snooze_minutes: 60");
    desk.feed(NOW, &[dm("slack:C1:1.0", FRESH)]);
    desk.click(NOW, "Snooze");
    let item = desk.items()[0].clone();
    assert_eq!(item["status"], "snoozed", "{item}");
    let until = item["snooze_until"].as_str().unwrap();
    assert!(until.starts_with("2026-10-21T11:00"), "{until}");
    desk.check("2026-10-21T10:30:00-04:00");
    assert_eq!(desk.calls().len(), 1, "a pop-up during the snooze");
    desk.check("2026-10-21T11:01:00-04:00");
    assert_eq!(desk.calls().len(), 2);
    assert_eq!(desk.items()[0]["status"], "new");
}

#[test]
fn a_terminal_notifier_click_runs_notify_open_without_a_token() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let desk = Desk::new(&format!(
        "notify_backend: terminal-notifier\nserve_port: {port}\nrun_pages: false"
    ));
    desk.feed(NOW, &[dm("slack:C1:1.0", FRESH)]);
    desk.ok(NOW, &["notify", "check"]);
    let calls = desk.calls();
    let id = desk.items()[0]["id"].as_str().unwrap().to_owned();
    let click = arg(&calls[0], "-execute").to_owned();
    let command = click.replace('\'', "");
    assert!(command.ends_with(&format!("notify open {id}")), "{command}");
    assert!(
        command.contains("careerbrew") && !desk.log().contains("token"),
        "{command}"
    );

    // The click runs that line. A script stands for the web server.
    let base = &desk.home.base;
    let dist = stand_in_web(&desk, port);
    let pid = base.join("pid");
    let out = std::process::Command::new("/bin/sh")
        .args(["-c", &click])
        .env_clear()
        .env(
            "PATH",
            format!("{}/bin:/usr/bin:/bin:/usr/sbin", base.display()),
        )
        .env("HOME", base)
        .env("CAREERBREW_NOW", NOW)
        .env("CAREERBREW_WEB_BIN", base.join("bin/server"))
        .env("CAREERBREW_WEB_DIST", &dist)
        .env("CAREERBREW_NATIVE_PYTHON", "/bin/sh")
        .env("DO_NOT_TRACK", "1")
        .output()
        .unwrap();
    let server = std::fs::read_to_string(&pid).unwrap_or_default();
    let _ = std::process::Command::new("/bin/kill")
        .arg(server.trim())
        .status();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    let opened = std::fs::read_to_string(base.join("opened")).unwrap();
    let want = format!("http://127.0.0.1:{port}/#/notifications/{id}");
    assert!(opened.starts_with(&want), "{opened}");
    assert_eq!(desk.items()[0]["status"], "read");
}

#[test]
fn the_web_app_lists_and_acts_on_notifications() {
    let desk = Desk::new("notify_min_priority: 3");
    desk.propose();
    // The web app accepts only into a task file in the form it writes.
    desk.home.write(
        "work/tasks.yaml",
        "tasks:\n- id: t1\n  title: Review the rollout checklist\n  status: proposed\n  source: agent\n",
    );
    desk.feed(NOW, &[dm("slack:C1:1.0", FRESH)]);
    desk.check(NOW);
    let kind = |view: &Value, kind: &str| {
        let items = view["items"].as_array().unwrap();
        items
            .iter()
            .find(|row| row["kind"] == kind)
            .unwrap()
            .clone()
    };
    let view = desk.view(NOW);
    let (ask, suggestion) = (kind(&view, "dm"), kind(&view, "suggestion"));
    assert_eq!(
        suggestion["actions"],
        json!(["accept", "snooze", "dismiss"])
    );
    assert_eq!(ask["actions"], json!(["snooze", "dismiss"]));
    assert_eq!(ask["link_label"], "Open in Slack");
    assert_eq!(suggestion["url"], "#/today");
    assert_eq!(view["status"]["enabled"], true);
    assert_eq!(view["status"]["unread"], 2);
    let post = |row: &str, action: &str| {
        let request = Request {
            method: "POST".into(),
            target: format!("/api/notifications/{row}/{action}"),
            headers: vec![
                ("Host".into(), "127.0.0.1:4173".into()),
                ("X-Careerbrew-Token".into(), "synthetic-token".into()),
                ("Content-Type".into(), "application/json".into()),
                ("Content-Length".into(), "2".into()),
            ],
            http09: false,
        };
        let Outcome::Answer(response) = desk.home.front(NOW).handle(&request, b"{}") else {
            panic!("{action} went to Python");
        };
        let body: Value = serde_json::from_slice(&response.body).unwrap();
        (response.status, body)
    };
    let id = |row: &Value| row["id"].as_str().unwrap().to_owned();
    let (status, after) = post(&id(&ask), "snooze");
    assert_eq!(
        (status, &kind(&after, "dm")["status"]),
        (200, &json!("snoozed"))
    );
    let (status, after) = post(&id(&suggestion), "accept");
    assert_eq!(status, 200, "{after}");
    assert_eq!(kind(&after, "suggestion")["status"], "done");
    let (status, refused) = post(&id(&suggestion), "dismiss");
    assert!(
        status == 400 && refused.to_string().contains("already done"),
        "{refused}"
    );
    let (status, unknown) = post("n-nope", "read");
    assert!(
        status == 400 && unknown.to_string().contains("no notification"),
        "{unknown}"
    );
}

#[test]
fn osascript_is_the_fallback_without_a_clickable_notifier() {
    let desk = Desk::new("notify_backend: auto");
    desk.feed(NOW, &[dm("slack:C1:1.0", FRESH)]);
    for tool in ["alerter", "terminal-notifier"] {
        std::fs::remove_file(desk.home.base.join("bin").join(tool)).unwrap();
    }
    desk.tool("osascript");
    in_process(&desk, &[("CAREERBREW_RUST14_PLATFORM", "darwin")]);
    assert_eq!(notify::backend(&desk.home.data).unwrap().0, "osascript");
    notify::run(&desk.home.data, false, None).unwrap();
    let said = format!(
        "{DM}. Why: it was sent to you directly and you have not replied. Next: reply in Slack."
    );
    assert_eq!(desk.calls()[0].last(), Some(&said));
}

#[test]
fn an_osascript_pop_up_is_cut_at_180_characters() {
    let desk = Desk::new("notify_backend: auto");
    // Each listed word becomes a longer placeholder.
    desk.home.write(
        "sensitive-terms.txt",
        "you\nSlack\nwas\nhave\nnot\nWhy\nNext\nsent\nreply\nmessage\nasks\ndirect\n",
    );
    desk.feed(NOW, &[dm("slack:C1:1.0", FRESH)]);
    for tool in ["alerter", "terminal-notifier"] {
        std::fs::remove_file(desk.home.base.join("bin").join(tool)).unwrap();
    }
    desk.tool("osascript");
    in_process(&desk, &[("CAREERBREW_RUST14_PLATFORM", "darwin")]);
    notify::run(&desk.home.data, false, None).unwrap();
    let said = desk.calls()[0].last().unwrap().clone();
    assert_eq!(said.chars().count(), 180, "{said}");
    assert!(!said.contains("Slack"), "{said}");
}

#[test]
fn a_personal_mark_removes_its_notification() {
    let desk = Desk::new("");
    desk.feed(NOW, &[dm("slack:C1:1.0", FRESH)]);
    desk.check(NOW);
    desk.ok(NOW, &["work", "feed", "mark", "slack:C1:1.0", "personal"]);
    assert_eq!(desk.view(NOW)["items"], json!([]));
    desk.check(NOW);
    assert_eq!(desk.items()[0]["status"], "done");
}

#[test]
fn the_list_and_the_event_log_keep_titles_out() {
    let desk = Desk::new("");
    desk.feed(
        NOW,
        &[ev(
            "slack:C1:1.0",
            "dm",
            json!({"title": "CANARYTITLE words", "channel": "CANARYCHANNEL", "from": "CANARYSENDER"}),
        )],
    );
    let on = [("CAREERBREW_EVENTS", "on")];
    let (code, out, err) = desk.run(NOW, &on, &["notify", "check", "--wait"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("1 new, 1 open; 1 pop-up (1 together)"),
        "{out}"
    );
    let listed = desk.ok(NOW, &["notify", "list", "--show"]);
    assert!(
        listed.contains(DM) && listed.contains("reply in Slack"),
        "{listed}"
    );
    assert!(!listed.contains("CANARYTITLE"), "{listed}");
    // The owner's web app does show the title.
    assert_eq!(desk.view(NOW)["items"][0]["title"], "CANARYTITLE words");
    let status = desk.ok(NOW, &["notify", "status"]);
    assert!(
        status.contains("pop-ups: alerter: buttons Open, Accept, Dismiss, and Snooze"),
        "{status}"
    );
    let events = desk.home.read("logs/events.jsonl");
    assert!(!events.contains("CANARYTITLE"));
    let check: Value = events
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|row| row["event"] == "notify.check")
        .unwrap();
    assert_eq!(check["status"], "sent");
    assert_eq!((&check["sent"], &check["new"]), (&json!(1), &json!(1)));
    assert_eq!(check["source_kind"], "alerter");
    // No pop-up argument holds the title, the channel or the sender.
    let shown = desk.log();
    for canary in ["CANARYTITLE", "CANARYCHANNEL", "CANARYSENDER"] {
        assert!(!shown.contains(canary), "{shown}");
    }
    let calls = desk.calls();
    assert_eq!(arg(&calls[0], "-subtitle"), DM);
    let next = "Why: it was sent to you directly and you have not replied. Next: reply in Slack.";
    assert_eq!(arg(&calls[0], "-message"), next);
    assert!(!desk.log().contains("CANARYTITLE") && !desk.log().contains("token"));
}

#[test]
fn a_missing_backend_shows_nothing_and_names_the_fix() {
    let desk = Desk::new("");
    std::fs::remove_file(desk.home.base.join("bin/alerter")).unwrap();
    desk.feed(NOW, &[dm("slack:C1:1.0", FRESH)]);
    desk.check(NOW);
    assert!(desk.calls().is_empty());
    let status = desk.ok(NOW, &["notify", "status"]);
    assert!(
        status.contains("brew install vjeantet/tap/alerter"),
        "{status}"
    );
}

#[test]
fn a_second_burst_waits_for_the_batch_window() {
    let desk = Desk::new("notify_batch_minutes: 10");
    let review = ev("github:pr-1", "review-request", json!({"source": "github"}));
    desk.feed(NOW, &[page(), dm("slack:C1:1.0", FRESH), review]);
    desk.check(NOW);
    let calls = desk.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        arg(&calls[0], "-subtitle"),
        "3 new for you: 1 page, 1 direct message, 1 review request"
    );
    assert_eq!(
        arg(&calls[0], "-message"),
        "Most urgent: PagerDuty: a page is assigned to you. Next: open careerbrew to act on each one."
    );
    assert_eq!(arg(&calls[0], "-actions"), "Open,Snooze");
    let soon = "2026-10-21T10:05:00-04:00";
    desk.feed(
        soon,
        &[
            dm("slack:C5:5.0", "2026-10-21T14:04:00Z"),
            dm("slack:C6:6.0", "2026-10-21T14:04:30Z"),
        ],
    );
    assert!(desk
        .check(soon)
        .ends_with("no pop-up yet: 2 arrive with the next one (notify_batch_minutes)\n"));
    assert_eq!(desk.calls().len(), 1);
    desk.check("2026-10-21T10:11:00-04:00");
    let calls = desk.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(
        arg(&calls[1], "-subtitle"),
        "2 new for you: 2 direct messages"
    );
}

#[test]
fn an_open_click_opens_the_matching_view() {
    let desk = Desk::new("");
    desk.feed(NOW, &[dm("slack:C1:1.0", FRESH)]);
    in_process(&desk, &[("CLICK", "@CONTENTCLICKED")]);
    let opened = std::cell::RefCell::new(Vec::new());
    notify::run_with_browser(&desk.home.data, true, None, &|view| {
        opened.borrow_mut().push(view.to_owned());
        true
    })
    .unwrap();
    let item = &desk.items()[0];
    let id = item["id"].as_str().unwrap();
    let views = opened.borrow();
    assert!(
        views.len() == 1 && views[0].ends_with(&format!("notifications/{id}")),
        "{views:?}"
    );
    assert_eq!(item["status"], "read");
}

#[test]
fn off_by_default_nothing_is_stored_or_shown() {
    let desk = Desk::new("");
    let settings = SETTINGS.replace("notify_events: true\n", "");
    let parsed: Value = careerbrew_setup::value::yaml_read(&settings).unwrap();
    assert!(parsed.get("notify_events").is_none());
    desk.home.write("settings.yaml", &settings);
    desk.feed(NOW, &[dm("slack:C1:1.0", FRESH)]);
    assert!(desk.check(NOW).starts_with("notifications are off:"));
    assert!(!desk.home.data.join("day/notifications.json").exists());
    assert!(desk.calls().is_empty());
}

#[test]
fn an_acknowledged_page_a_mention_and_important_mail_score_three() {
    let desk = Desk::new("notify_min_priority: 1");
    let acknowledged = json!({"source": "pagerduty", "status": "acknowledged"});
    let mail = json!({"source": "outlook", "importance": "high"});
    desk.feed(
        NOW,
        &[
            ev("pagerduty:P2", "page", acknowledged),
            ev("slack:C2:2.0", "mention", json!({})),
            ev("outlook:mail:1", "mail", mail),
        ],
    );
    desk.check(NOW);
    let mut got: Vec<(String, i64)> = desk
        .items()
        .iter()
        .map(|row| {
            let kind = row["kind"].as_str().unwrap().to_owned();
            (kind, row["priority"].as_i64().unwrap())
        })
        .collect();
    got.sort();
    let three = |kind: &str| (kind.to_owned(), 3);
    assert_eq!(got, [three("mail"), three("mention"), three("page")]);
}

#[test]
fn a_batch_pop_up_takes_snooze_and_no_accept() {
    for (click, status) in [("Accept", "new"), ("Snooze", "snoozed")] {
        let desk = Desk::new("notify_min_priority: 3");
        desk.propose();
        desk.feed(NOW, &[dm("slack:C1:1.0", FRESH)]);
        desk.click(NOW, click);
        assert_eq!(desk.calls().len(), 1);
        let items = desk.items();
        assert_eq!(items.len(), 2, "{items:?}");
        assert!(
            items.iter().all(|row| row["status"] == status),
            "{click}: {items:?}"
        );
        assert_eq!(desk.task_status(), "proposed");
        assert_eq!(desk.inbox_status(), "open");
    }
}

/// What a dismiss in Today leaves: the inbox item and its task.
fn dismissed_in_today(desk: &Desk) -> [(&'static str, String); 2] {
    let tasks = desk
        .home
        .read("work/tasks.yaml")
        .replace("proposed", "dismissed");
    let inbox = desk
        .home
        .read("day/inbox.json")
        .replace("\"open\"", "\"dismissed\"");
    [("work/tasks.yaml", tasks), ("day/inbox.json", inbox)]
}

#[test]
fn a_late_accept_on_a_pop_up_dismissed_elsewhere_plans_nothing() {
    let desk = Desk::new("notify_min_priority: 3");
    desk.propose();
    // The dismiss lands while the pop-up waits for its click.
    let writes: Vec<String> = dismissed_in_today(&desk)
        .iter()
        .map(|(name, text)| {
            let path = desk.home.data.join(name);
            format!("printf '%s' '{text}' > '{}'", path.display())
        })
        .collect();
    let before = writes.join("; ");
    let env = [
        ("CLICK", "Accept"),
        ("BEFORE", before.as_str()),
        ("CAREERBREW_EVENTS", "on"),
    ];
    let (code, out, err) = desk.run(NOW, &env, &["notify", "check", "--wait"]);
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(desk.calls().len(), 1);
    assert_eq!(desk.task_status(), "dismissed");
    let item = &desk.items()[0];
    assert_eq!(
        (&item["status"], &item["resolved"]),
        (&json!("done"), &json!("decided"))
    );
    let events = desk.home.read("logs/events.jsonl");
    assert!(events.contains("notify.check"));
    assert!(!events.contains("notify.act"), "{events}");

    // The command says so too.
    let desk = Desk::new("notify_min_priority: 3");
    desk.propose();
    desk.check(NOW);
    for (name, text) in dismissed_in_today(&desk) {
        desk.home.write(name, &text);
    }
    let id = desk.items()[0]["id"].as_str().unwrap().to_owned();
    let (code, out, err) = desk.run(NOW, &[], &["notify", "act", &id, "accept"]);
    assert_eq!(code, 2, "{out}{err}");
    assert!(out.contains("already decided in the inbox"), "{out}{err}");
    assert_eq!(desk.task_status(), "dismissed");
}

#[test]
fn a_suggestion_dismissed_in_today_shows_closed_with_no_actions() {
    let desk = Desk::new("notify_min_priority: 3");
    desk.propose();
    desk.check(NOW);
    for (name, text) in dismissed_in_today(&desk) {
        desk.home.write(name, &text);
    }
    let item = desk.view(NOW)["items"][0].clone();
    assert_eq!(
        (&item["status"], &item["resolved"], &item["actions"]),
        (&json!("done"), &json!("decided"), &json!([])),
        "{item}"
    );
}

#[test]
fn an_answered_ask_reopens_and_pops_again_for_a_new_ask() {
    let desk = Desk::new("");
    let thread = json!({"thread": "slack:C1"});
    desk.feed(NOW, &[ev("slack:C1:1.0", "dm", thread.clone())]);
    desk.check(NOW);
    let mine = json!({"actor": "me", "to_me": false, "at": "2026-10-21T13:50:00Z",
        "thread": "slack:C1"});
    desk.feed(NOW, &[ev("slack:C1:1.1", "message", mine)]);
    desk.check(NOW);
    let item = &desk.items()[0];
    assert_eq!(
        (&item["status"], &item["resolved"]),
        (&json!("done"), &json!("closed"))
    );
    let later = "2026-10-21T10:30:00-04:00";
    let again = json!({"at": "2026-10-21T14:20:00Z", "thread": "slack:C1"});
    desk.feed(later, &[ev("slack:C1:1.2", "dm", again)]);
    desk.check(later);
    let items = desk.items();
    assert_eq!(items.len(), 1, "{items:?}");
    assert_eq!(items[0]["status"], "new");
    assert_eq!(desk.calls().len(), 2);
}

#[test]
fn a_capped_notification_stays_in_the_list_and_never_pops_later() {
    let desk = Desk::new("notify_daily_cap: 1");
    desk.feed(NOW, &[dm("slack:C1:1.0", FRESH)]);
    desk.check(NOW);
    let later = "2026-10-21T11:00:00-04:00";
    desk.feed(later, &[dm("slack:C2:2.0", "2026-10-21T14:50:00Z")]);
    desk.check(later);
    assert_eq!(desk.calls().len(), 1);
    assert_eq!(desk.view(later)["items"].as_array().unwrap().len(), 2);
    let next_day = "2026-10-22T10:00:00-04:00";
    desk.feed(next_day, &[dm("slack:C3:3.0", "2026-10-22T13:50:00Z")]);
    desk.check(next_day);
    let calls = desk.calls();
    assert_eq!(calls.len(), 2);
    assert_eq!(arg(&calls[1], "-subtitle"), DM);
    let popups = desk.rows("popups");
    let refs = popups.last().unwrap()["refs"].as_object().unwrap();
    assert_eq!(refs.len(), 1);
    assert_eq!(refs.values().next().unwrap(), &json!(["slack:C3:3.0"]));
}

/// `test_the_watcher_cycle_checks_notifications`: a watcher turn runs the
/// check, and a check that fails does not stop the turn.
#[test]
fn a_watcher_turn_checks_notifications_and_survives_a_failed_check() {
    let desk = Desk::new("notify_backend: terminal-notifier\n");
    // The turn's own count pop-up must not reach the real `osascript`.
    desk.tool("osascript");
    let repo = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let turn = || {
        let envs = [("CAREERBREW_NATIVE_REPO", repo)];
        let (code, out, err) = desk.run(NOW, &envs, &["day", "watch", "once"]);
        assert_eq!(code, 0, "{out}{err}");
    };
    let pop_ups = || {
        let calls = desk.calls();
        calls.iter().filter(|c| c[0] == "terminal-notifier").count()
    };
    // A start with `notify_events` set is still Python's, so set it after it.
    let settings = desk.home.read("settings.yaml");
    std::fs::remove_file(desk.home.data.join("settings.yaml")).unwrap();
    // The start takes the plain environment: no offset in the clock, no pop-ups.
    let envs = [
        ("CAREERBREW_NATIVE_REPO", repo),
        ("CAREERBREW_NOTIFY", "off"),
    ];
    let args = ["start", "--no-watch", "--no-web"];
    let (code, out, err) = desk.home.run_with("2026-10-21T10:00:00", &envs, &args);
    assert_eq!(code, 0, "{out}{err}");
    desk.home.write("settings.yaml", &settings);
    let mut state: Value = serde_json::from_str(&desk.home.read("day/watch.json")).unwrap();
    state["state"] = "on".into();
    desk.home.write("day/watch.json", &state.to_string());

    // The `notify.check` events of one turn, the fresh ones only.
    let checks = || {
        let events = desk.home.read("logs/events.jsonl");
        let rows = events.lines().filter(|line| line.contains("notify.check"));
        rows.map(str::to_owned).collect::<Vec<_>>()
    };
    let one_check = || {
        let before = checks().len();
        turn();
        let fresh = checks().split_off(before);
        assert_eq!(fresh.len(), 1, "{fresh:?}");
        fresh[0].clone()
    };

    desk.feed(NOW, &[dm("slack:1", FRESH)]);
    one_check();
    assert_eq!(desk.items().len(), 1);
    assert_eq!(pop_ups(), 1, "{}", desk.log());

    // Notifications at their default, off: one check, and a new ask shows nothing.
    let off = settings.replace("notify_events: true\n", "");
    assert_ne!(off, settings);
    desk.home.write("settings.yaml", &off);
    desk.feed(NOW, &[dm("slack:3", FRESH)]);
    assert!(one_check().contains("\"off\""));
    assert_eq!(pop_ups(), 1, "{}", desk.log());
    assert_eq!(desk.items().len(), 1);
    desk.home.write("settings.yaml", &settings);

    // A folder where the lock file belongs makes the check fail.
    let lock = desk.home.data.join("day/notifications.lock");
    std::fs::remove_file(&lock).unwrap();
    std::fs::create_dir(&lock).unwrap();
    desk.feed(NOW, &[dm("slack:2", FRESH)]);
    turn();
    let events = desk.home.read("logs/events.jsonl");
    assert!(
        events
            .lines()
            .any(|line| line.contains("day.source.error") && line.contains("\"notify\"")),
        "{events}"
    );
    assert_eq!(desk.items().len(), 1, "the failed check saved nothing");
}

/// `test_each_popup_says_what_why_and_next_with_no_titles_names_or_token`,
/// the stored list: a home with encryption keeps no readable text of it.
#[test]
fn the_stored_list_is_encrypted_at_rest() {
    let desk = Desk::new("");
    std::fs::remove_file(desk.home.data.join(".plaintext")).unwrap();
    let key = desk.home.base.join("backup.key");
    careerbrew_vault::synthetic::key_for_data(&desk.home.data, &key, true).unwrap();
    let title = json!({"title": "CANARYTITLE words", "from": "CANARYSENDER"});
    desk.feed(NOW, &[ev("slack:1", "dm", title)]);
    desk.check(NOW);
    let stored = std::fs::read(desk.home.data.join("day/notifications.json")).unwrap();
    let text = String::from_utf8_lossy(&stored);
    for readable in ["CANARYTITLE", "CANARYSENDER", "\"items\"", "slack:1"] {
        assert!(!text.contains(readable), "{readable}: {text}");
    }
    // The owner's web app still reads it.
    assert_eq!(desk.view(NOW)["items"][0]["title"], "CANARYTITLE words");
}

#[test]
fn quiet_hours_without_a_leading_zero_hold_through_the_morning() {
    let early = &NOW.replace("T10:", "T07:");
    for spec in ["19:00-8:00", "19:00-08:00"] {
        let desk = Desk::new(&format!("notify_quiet_hours: '{spec}'"));
        let status = desk.ok(early, &["notify", "status"]);
        assert!(
            status.contains(&format!("quiet hours {spec} (now)")),
            "{status}"
        );
        desk.check(early);
    }
}
