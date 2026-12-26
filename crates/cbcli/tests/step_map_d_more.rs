//! Recorded Python answers for more Part D test cases (#2088).
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
mod port_home;

use common::{base, repo, Setup};
use serde_json::{json, Value};
use std::process::Command;

const NOW: &str = "2026-12-07T10:00:00";
const SETTINGS: &str = "timezone: Etc/UTC\n";
// The in-process web front reads the home and clock from its environment.
static WEB_HOME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn home(id: &'static str) -> common::Home {
    home_with(id, &[])
}

fn home_with(id: &'static str, files: &[(&'static str, &'static str)]) -> common::Home {
    let mut seeded = vec![(".plaintext", ""), ("settings.yaml", SETTINGS)];
    seeded.extend_from_slice(files);
    let mut home = oracle::prepare_setup(&Setup {
        id,
        cli: &[],
        files: seeded.leak(),
    });
    common::native_checkout(&mut home);
    home
}

#[test]
fn an_interview_guide_names_its_review_date_only_when_known() {
    common::strict_here(NOW);
    let home = home("guide-date");
    for (name, checked) in [("Stripe", true), ("Nobody Inc", false)] {
        let args = ["interview", name, "--show"];
        oracle::job_case(&home, &args, true, name);
        let got = common::observe(&home, &args, &common::Side::Native);
        assert_eq!(got.code, Some(0));
        assert_eq!(got.stdout.contains("Loop checked:"), checked);
        if checked {
            assert!(got.stdout.contains("Loop checked: 2026-10-18"));
        }
    }
}

#[test]
fn a_prep_story_needs_every_star_field_and_counts_each_competency_once() {
    common::strict_here(NOW);
    let complete = json!({"situation":"situation", "action":"action", "result":"result"});
    let mut legacy = complete.clone();
    legacy["competencies"] = json!(["leadership", " Leadership", "LEADERSHIP ", "conflict", " "]);
    for field in ["situation", "action", "result"] {
        let mut incomplete = complete.clone();
        incomplete[field] = json!(" \t");
        incomplete["competencies"] = json!(["ownership"]);
        let mut rows = vec![legacy.clone(); 5];
        rows.push(incomplete);
        let stories = json!({"stories": rows}).to_string();
        let home = home_with(field, &[("prep/stories.yaml", stories.leak())]);
        let args = ["prep", "check", "Amazon", "--json"];
        oracle::job_case(&home, &args, true, field);
        let got = common::observe(&home, &args, &common::Side::Native);
        assert_eq!(got.code, Some(0));
        let result: Value = serde_json::from_str(&got.stdout).unwrap();
        let gate = result["gaps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == "behavioral:stories")
            .unwrap();
        assert_eq!(gate["done"], false, "{field}: {gate}");
        assert!(
            gate["text"]
                .as_str()
                .unwrap()
                .contains("now 5 stories, 2 competencies"),
            "{field}: {gate}"
        );
        let hint = gate["action"].as_str().unwrap().split('`').nth(1).unwrap();
        let words = shlex::split(hint).unwrap();
        assert_eq!(&words[..3], ["careerbrew", "prep", "story"]);
        assert!(!words[3].is_empty() && words[3] != "add");
        for option in ["--competencies", "--situation", "--action", "--result"] {
            assert!(
                words.windows(2).any(|pair| pair[0] == option
                    && !pair[1].is_empty()
                    && !pair[1].starts_with("--")),
                "{option}: {hint}"
            );
        }
        let command = words[1..].iter().map(String::as_str).collect::<Vec<_>>();
        let saved = common::observe(&home, &command, &common::Side::Native);
        assert_eq!(saved.code, Some(0), "{hint}: {saved:?}");
    }
}

#[test]
fn standup_settings_validate_values_and_keep_the_saved_owner_names() {
    common::strict_here(NOW);
    let home = home("standup-settings");
    let (shown, _) =
        oracle::compare_live(&home, &["config", "show"], true, "standup settings table");
    for (key, bad) in [
        ("standup_time", "25:00"),
        ("standup_tz", "Mars/Base"),
        ("standup_minutes", "0"),
        ("standup_days", "7"),
    ] {
        assert!(shown.stdout.contains(key), "missing {key}");
        let (got, _) = oracle::compare_live(&home, &["config", "set", key, bad], true, key);
        assert_ne!(got.code, Some(0), "{key} accepted {bad}");
    }
    assert!(shown.stdout.contains("standup_me"));
    for (key, value) in [
        ("standup_tz", "Europe/Berlin"),
        ("standup_me", "Jane Doe, jane@example.com"),
    ] {
        let (got, _) = oracle::compare_live(&home, &["config", "set", key, value], true, key);
        assert_eq!(got.code, Some(0), "{key}: {got:?}");
    }
}

#[test]
fn the_pm_preview_keeps_an_unchecked_note_for_the_owner() {
    common::strict_here(NOW);
    let home = home_with("pm-preview", &[("work/tasks.yaml", concat!(
        "tasks:\n- id: t001\n  title: Fix the failed exports\n  status: open\n  impact: 4\n  urgency: 4\n  estimate_h: 1\n",
        "  expected_impact: {hypothesis: fewer failed exports, who: SYNTHETICWHY, metric: failed exports per day}\n",
        "  measured_impact: {result: 'Not sure: support seems happier', at: '2026-12-07T09:00:00+00:00', evidence: []}\n",
    ))]);
    let args = ["day", "send"];
    let shown = |got: common::Observed| {
        assert_eq!(got.code, Some(2), "{got:?}");
        let (body, notes) = got
            .stdout
            .split_once("Why it matters (for you only, never sent):")
            .expect(&got.stdout);
        assert!(!body.contains("SYNTHETICWHY"));
        let note = notes
            .lines()
            .find(|line| line.contains("SYNTHETICWHY"))
            .unwrap()
            .trim();
        assert!(
            note.contains("Other: Not sure: helps SYNTHETICWHY"),
            "{note}"
        );
        assert!(
            note.contains("measured by failed exports per day"),
            "{note}"
        );
        assert!(!note.contains("checked"), "{note}");
        json!(note)
    };
    let expected = oracle::answer("owner-pm-preview", oracle::start(&home, &args), || {
        shown(common::observe_tty(&home, &args, &common::Side::Python))
    });
    assert_eq!(shown(common::native_terminal(&home, &args)), expected);
    let agent = common::observe(&home, &args, &common::Side::Native);
    assert_eq!(agent.code, Some(2), "{agent:?}");
    assert!(agent.stdout.contains("why it matters: 1 note"));
    assert!(!agent.stdout.contains("SYNTHETICWHY"));
}

#[test]
fn the_indie_board_puts_a_project_that_needs_attention_first() {
    let _web = WEB_HOME.lock().unwrap_or_else(|error| error.into_inner());
    common::strict_here(NOW);
    let home = home("indie-attention");
    let checkout = home._dir.path().join("sample-project");
    std::fs::create_dir(&checkout).unwrap();
    let bets = format!(
        "bets:\n  a-soon: {{path: '{}'}}\n  z-now: {{path: '{}/missing'}}\n",
        checkout.display(),
        checkout.display()
    );
    let saved = home._dir.path().join("snap/data/indie/bets.yaml");
    std::fs::create_dir_all(saved.parent().unwrap()).unwrap();
    std::fs::write(saved, &bets).unwrap();
    common::restore(&home);
    let projection = |body: &Value| {
        body["projects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| json!([row["id"], row["attention"]["level"]]))
            .collect::<Value>()
    };
    let target = "/api/indie";
    let expected = oracle::answer(
        "indie-attention",
        oracle::start(&home, &["GET", target]),
        || {
            let mut cmd = Command::new(repo().join(".venv/bin/python"));
            base(&mut cmd, &home);
            let out = cmd.args(["-c", "import json; from careerbrew.server import indie_view; print(json.dumps(indie_view()))"]).output().unwrap();
            assert!(out.status.success(), "{out:?}");
            projection(&serde_json::from_slice(&out.stdout).unwrap())
        },
    );
    assert_eq!(expected, json!([["z-now", "now"], ["a-soon", "soon"]]));
    let native = port_home::Home::new(&[("settings.yaml", SETTINGS), ("indie/bets.yaml", &bets)]);
    let (status, got) = native.get(NOW, target).expect("native Indie board");
    assert_eq!(status, 200);
    assert_eq!(projection(&got), expected);
}

#[test]
fn the_command_center_reads_the_latest_news_as_text_without_writing() {
    let _web = WEB_HOME.lock().unwrap_or_else(|error| error.into_inner());
    common::strict_here(NOW);
    let inputs = [
        ("goals.yaml", "queue:\n- {title: 'Staff engineer, remote', kind: job-search, date: '2027-04-05'}\n"),
        ("out/reports/job-trends-2026-11-23.html", "<html><title>Old week</title><h2>Changes this week</h2><ul><li>old</li></ul></html>"),
        ("out/reports/job-trends-2026-11-30.html", concat!(
            "<html><head><title>Job trends: Mon Nov 30</title></head><body>",
            "<h2>Changes this week</h2><ul><li>Remote staff roles up</li><li>b</li><li>c</li><li>d</li></ul>",
            "<h2>Companies to watch</h2><p>Northwind</p></body></html>"
        )),
    ];
    let home = home_with("job-news", &inputs);
    let target = "/api/jobs/search";
    let expected = oracle::answer("job-news", oracle::start(&home, &["GET", target]), || {
        let mut cmd = Command::new(repo().join(".venv/bin/python"));
        base(&mut cmd, &home);
        let out = cmd.args(["-c", "import json; from careerbrew.server import job_search; print(json.dumps(job_search()['news']))"]).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    });
    assert_eq!(expected["date"], "2026-11-30");
    assert_eq!(expected["days_old"], 7);
    assert_eq!(expected["title"], "Job trends: Mon Nov 30");
    assert_eq!(
        expected["sections"][0],
        json!({"heading":"Changes this week", "items":["Remote staff roles up", "b", "c"]})
    );
    let native = port_home::Home::new(&inputs);
    native.write("settings.yaml", SETTINGS);
    let before = snapshot(&native.data);
    for _ in 0..2 {
        let (status, got) = native.get(NOW, target).expect("native Command center");
        assert_eq!(status, 200);
        assert_eq!(got["news"], expected);
    }
    assert_eq!(snapshot(&native.data), before);
}

/// What the pinned Python prints for `code` in `home`, recorded as `key`.
fn python(home: &common::Home, key: &str, code: &str) -> Value {
    oracle::answer(key, oracle::start(home, &["GET", key]), || {
        let mut cmd = Command::new(repo().join(".venv/bin/python"));
        base(&mut cmd, home);
        let out = cmd.args(["-c", code]).output().unwrap();
        assert!(out.status.success(), "{key}: {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    })
}

#[test]
fn job_news_reads_markup_and_references_as_python_does() {
    let _web = WEB_HOME.lock().unwrap_or_else(|error| error.into_inner());
    common::strict_here(NOW);
    const PAGE: &str = "out/reports/job-trends-2026-11-30.html";
    let pages = [
        (
            "news-six-cases",
            concat!(
                "<html><head><title>Trends &mdash; week</title><style>p { color: red }</style></head><body>",
                "<h2>Changes</h2><script>if (1 < 2) { document.title = '</p>'; }</script>",
                "<ul><li>Staff &#8212; remote</li><li>Pay &#x2014; up</li><li>R&D grows</li></ul></body></html>"
            ),
        ),
        (
            "news-edge-references",
            concat!(
                "<title><b>Kept</b> &amp; text</title>",
                "<h2>A&notit &copy2026 &#128; &#x110000; &#1;x &bogus; & &#; &#xZ</h2>",
                "<p>in<SCRIPT>x</p></Script >side</p><p><iframe><b>&amp;</b></iframe></p>",
                "<p>a<textarea></p>&lt;</textarea>b<script/>c<style></style>d</p>"
            ),
        ),
        (
            "news-open-script",
            "<title>Open</title><h2>One</h2><p>kept</p><script>never closed <p>lost</p>",
        ),
    ];
    let code = "import json; from careerbrew.server import job_search; print(json.dumps(job_search()['news']))";
    for (key, page) in pages {
        let home = home_with(key, &[(PAGE, page)]);
        let expected = python(&home, key, code);
        let native = port_home::Home::new(&[(PAGE, page), ("settings.yaml", SETTINGS)]);
        let (status, got) = native
            .get(NOW, "/api/jobs/search")
            .expect("native Command center");
        assert_eq!(status, 200, "{key}");
        assert_eq!(got["news"], expected, "{key}");
        let news = &got["news"];
        let text = news.to_string();
        match key {
            "news-six-cases" => {
                assert_eq!(news["title"], "Trends \u{2014} week");
                let items = ["Staff \u{2014} remote", "Pay \u{2014} up", "R&D grows"];
                assert_eq!(
                    news["sections"],
                    json!([{"heading": "Changes", "items": items}])
                );
                assert!(
                    !text.contains("color") && !text.contains("document"),
                    "{text}"
                );
            }
            "news-edge-references" => {
                assert_eq!(news["title"], "<b>Kept</b> & text");
                assert_eq!(news["sections"][0]["items"][0], "inside");
            }
            _ => assert_eq!(
                news["sections"],
                json!([{"heading": "One", "items": ["kept"]}])
            ),
        }
    }
}

#[test]
fn week_and_today_keep_an_older_task_with_an_invalid_due_date() {
    let _web = WEB_HOME.lock().unwrap_or_else(|error| error.into_inner());
    common::strict_here(NOW);
    const TASKS: &str = "tasks:
- {id: t001, title: Legacy words, impact: 3, urgency: 3, estimate_h: 1, competencies: [], due: notadate}
- {id: t002, title: Legacy weekday, impact: 3, urgency: 3, estimate_h: 1, competencies: [], due: next Wednesday}
- {id: t003, title: Legacy day, impact: 3, urgency: 3, estimate_h: 1, competencies: [], due: '2026-02-30'}
- {id: t004, title: Legacy month, impact: 3, urgency: 3, estimate_h: 1, competencies: [], due: '2026-12-8'}
- {id: t005, title: Legacy year, impact: 3, urgency: 3, estimate_h: 1, competencies: [], due: '0000-12-08'}
- {id: t006, title: Due tomorrow, impact: 3, urgency: 3, estimate_h: 1, competencies: [], due: '2026-12-08'}
";
    let home = home_with("old-due", &[("work/tasks.yaml", TASKS)]);
    let code = "import json; from careerbrew import server; week = server.week(7); today = server.today(); print(json.dumps({'week': week, 'plan': today['plan'], 'next': today['next']}))";
    let expected = python(&home, "old-due", code);
    let native = port_home::Home::new(&[("settings.yaml", SETTINGS), ("work/tasks.yaml", TASKS)]);
    let (status, week) = native.get(NOW, "/api/week").expect("native Week");
    assert_eq!(status, 200);
    assert_eq!(week, expected["week"]);
    let (status, today) = native.get(NOW, "/api/today").expect("native Today");
    assert_eq!(status, 200);
    assert_eq!(today["plan"], expected["plan"]);
    assert_eq!(today["next"], expected["next"]);
    // The effect: the invalid text is printed and adds no urgency.
    let text = week.to_string();
    for due in [
        "notadate",
        "next Wednesday",
        "2026-02-30",
        "2026-12-8",
        "0000-12-08",
    ] {
        assert!(text.contains(&format!("due {due}")), "{due}: {text}");
    }
    assert_eq!(week["days"][0]["schedule"][0]["task"], "t006", "{text}");
    assert_eq!(native.read("work/tasks.yaml"), TASKS);
}

#[test]
fn job_news_reads_unquoted_values_and_comment_ends_as_python_does() {
    let _web = WEB_HOME.lock().unwrap_or_else(|error| error.into_inner());
    common::strict_here(NOW);
    const PAGE: &str = "out/reports/job-trends-2026-11-30.html";
    let pages = [
        (
            "news-unquoted-values",
            concat!(
                "<title>Values</title><h2>One</h2><script type=text/javascript>var hidden = 1;</script>",
                "<script src=/a.js></script><p class=a/b data-x==1 id=x`y>kept</p><p data-a=b/>also</p>"
            ),
        ),
        (
            "news-comment-bang",
            "<title>Bang</title><h2>One</h2><p><!-- a --!><script>--> leaked</script>kept</p>",
        ),
        (
            "news-comment-arrow",
            "<title>Arrow</title><h2>One</h2><p><!--> a -->kept</p><p><!---> b -->more</p>",
        ),
        (
            "news-comment-alone",
            "<title>Alone</title><h2>One</h2><p><!-->kept</p><p><!--->more</p>",
        ),
        (
            "news-comment-empty",
            "<title>Empty</title><h2>One</h2><p><!---->kept</p><p><!-- a -- > b --->more</p>",
        ),
        (
            "news-comment-open",
            "<title>Open</title><h2>One</h2><p>kept</p><p><!-- never closed</p><h2>Two</h2>",
        ),
    ];
    let code = "import json; from careerbrew.server import job_search; print(json.dumps(job_search()['news']))";
    // Every page is checked before the test fails.
    let mut wrong = Vec::new();
    for (key, page) in pages {
        let home = home_with(key, &[(PAGE, page)]);
        let expected = python(&home, key, code);
        assert!(
            !expected.to_string().contains("leaked"),
            "{key}: {expected}"
        );
        let native = port_home::Home::new(&[(PAGE, page), ("settings.yaml", SETTINGS)]);
        let got = native.get(NOW, "/api/jobs/search");
        if !matches!(&got, Some((200, got)) if got["news"] == expected) {
            wrong.push((
                key,
                got.map(|(status, body)| (status, body["news"].clone())),
            ));
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn focus_blocks_and_the_dashboard_keep_an_older_invalid_due_date() {
    let _web = WEB_HOME.lock().unwrap_or_else(|error| error.into_inner());
    common::strict_here(NOW);
    const TASKS: &str = "tasks:
- {id: t001, title: Legacy words, impact: 3, urgency: 3, estimate_h: 5, competencies: [], due: notadate}
- {id: t002, title: Due tomorrow, impact: 3, urgency: 3, estimate_h: 1, competencies: [], due: '2026-12-08'}
";
    let home = home_with("old-due-views", &[("work/tasks.yaml", TASKS)]);
    let code = concat!(
        "from careerbrew import server\n",
        "names = ['now', 'today', 'week', 'month', 'tomorrow']\n",
        "views = {n: server.focus_block(n) for n in names}\n",
        "views['dashboard'] = server.focus()\n",
        "print(server._encode(views).decode())",
    );
    let expected = python(&home, "old-due-views", code);
    // The effect: the task with the invalid date is still shown.
    let today = expected["today"].to_string();
    assert!(
        today.contains("Legacy words") && today.contains("(impact 3 + urgency 3) / sqrt(5h)"),
        "{today}"
    );
    let native = port_home::Home::new(&[("settings.yaml", SETTINGS), ("work/tasks.yaml", TASKS)]);
    for (name, view) in expected.as_object().unwrap() {
        let path = match name.as_str() {
            "dashboard" => "/api/focus".into(),
            block => format!("/api/focus/{block}"),
        };
        let (status, got) = native.get(NOW, &path).expect("native Dashboard view");
        assert_eq!(status, 200, "{name}");
        assert_eq!(&got, view, "{name}");
    }
    assert_eq!(native.read("work/tasks.yaml"), TASKS);
}

/// Every odd saved `due` that the native planner can print.
const ODD_DUES: &str = "tasks:
- {id: t001, title: Number day, estimate_h: 0.25, competencies: [], due: 20261208}
- {id: t002, title: Plain date, estimate_h: 0.25, competencies: [], due: 2026-12-08}
- {id: t003, title: Week day, estimate_h: 0.25, competencies: [], due: 2026-W50-2}
- {id: t004, title: Short week, estimate_h: 0.25, competencies: [], due: '2026W502'}
- {id: t005, title: Week only, estimate_h: 0.25, competencies: [], due: 2026-W50}
- {id: t006, title: A time, estimate_h: 0.25, competencies: [], due: 2026-12-08T10:00:00Z}
- {id: t007, title: A float, estimate_h: 0.25, competencies: [], due: 1.5}
- {id: t008, title: A yes, estimate_h: 0.25, competencies: [], due: true}
- {id: t009, title: A zero, estimate_h: 0.25, competencies: [], due: 0}
- {id: t010, title: A no, estimate_h: 0.25, competencies: [], due: false}
- {id: t011, title: No items, estimate_h: 0.25, competencies: [], due: []}
- {id: t012, title: A list, estimate_h: 0.25, competencies: [], due: [soon, 2]}
- {id: t013, title: A mapping, estimate_h: 0.25, competencies: [], due: {b: 2, a: x}}
- {id: t014, title: Not finite, estimate_h: 0.25, competencies: [], due: .nan}
";

#[test]
fn day_plan_and_day_next_read_every_saved_due_as_python_does() {
    common::strict_here(NOW);
    let home = home_with("odd-due-day", &[("work/tasks.yaml", ODD_DUES)]);
    for args in [["day", "plan"], ["day", "next"]] {
        // The numeric date is valid. The timestamp on line 7 is not an API date.
        // Retain the recorded successful Python result as the old behavior.
        let baseline = oracle::answer(
            &oracle::next_case(),
            json!([oracle::start(&home, &args), args[1]]),
            || {
                let raw = common::observe(&home, &args, &common::Side::Python);
                json!({"python": oracle::result(&oracle::job_output(raw))})
            },
        );
        assert_eq!(baseline["python"]["code"], 0);
        common::restore(&home);
        let mut cmd = Command::new(port_home::BIN);
        base(&mut cmd, &home);
        let stopped = cmd.args(args).output().unwrap();
        assert_eq!(stopped.status.code(), Some(1));
        assert!(stopped.stdout.is_empty());
        assert_eq!(stopped.stderr, b"error: work/tasks.yaml, line 7: due must be a date (fix: write the date as 2026-12-31). Nothing was changed.\n");
    }
}

#[test]
fn the_planner_views_read_every_saved_due_as_python_does() {
    let _web = WEB_HOME.lock().unwrap_or_else(|error| error.into_inner());
    common::strict_here(NOW);
    let home = home_with("odd-due", &[("work/tasks.yaml", ODD_DUES)]);
    let code = concat!(
        "from careerbrew import server\n",
        "today = server.today()\n",
        "views = {'days': server.week(7), 'plan': today['plan'], 'next': today['next']}\n",
        "views |= {n: server.focus_block(n) for n in ['now', 'today', 'week', 'month', 'tomorrow']}\n",
        "views['dashboard'] = server.focus()\n",
        "print(server._encode(views).decode())",
    );
    let expected = python(&home, "odd-due", code);
    // The effect: a true value is printed, and only a date counts a day.
    let text = expected["days"].to_string();
    for due in [
        "20261208",
        "2026-12-08",
        "2026-W50-2",
        "2026W502",
        "2026-W50",
        "2026-12-08 10:00:00+00:00",
        "1.5",
        "True",
        "['soon', 2]",
        "{'b': 2, 'a': 'x'}",
        "nan",
    ] {
        assert!(text.contains(&format!("due {due};")), "{due}: {text}");
    }
    for absent in ["due 0;", "due False", "due [];"] {
        assert!(!text.contains(absent), "{absent}: {text}");
    }
    let native =
        port_home::Home::new(&[("settings.yaml", SETTINGS), ("work/tasks.yaml", ODD_DUES)]);
    let (status, week) = native.get(NOW, "/api/week").expect("native Week");
    assert_eq!(status, 500);
    assert!(week["error"]
        .as_str()
        .unwrap()
        .contains("work/tasks.yaml, line 13: due"));
    let (status, today) = native.get(NOW, "/api/today").expect("native Today");
    assert_eq!(status, 500);
    assert_eq!(today, week);
    for block in ["now", "today", "week", "month", "tomorrow"] {
        let (status, got) = native
            .get(NOW, &format!("/api/focus/{block}"))
            .expect("native Dashboard block");
        assert_eq!(status, 200, "{block}");
        assert_eq!(got, expected[block], "{block}");
    }
    let (status, dashboard) = native.get(NOW, "/api/focus").expect("native Dashboard");
    assert_eq!(status, 200);
    assert_eq!(dashboard, expected["dashboard"]);
    assert_eq!(native.read("work/tasks.yaml"), ODD_DUES);
}

/// One native focus block through the server, with its cache.
fn focus(state: &careerbrew_web::server::State, block: &str) -> Value {
    let request = careerbrew_web::http::Request {
        method: "GET".into(),
        target: format!("/api/focus/{block}"),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic-token".into()),
        ],
        http09: false,
    };
    let careerbrew_web::server::Outcome::Answer(answer) = state.handle(&request, b"") else {
        panic!("{block} was forwarded");
    };
    assert_eq!(answer.status, 200, "{block}");
    serde_json::from_slice(&answer.body).unwrap()
}

#[test]
fn ladder_blocks_of_one_build_share_one_promotion_assessment() {
    let _web = WEB_HOME.lock().unwrap_or_else(|error| error.into_inner());
    common::strict_here(NOW);
    const EVIDENCE: &str = "work/evidence.jsonl";
    // Both rows have one length. The first names no competency.
    const BEFORE: &str = "{\"title\": \"synthetic\", \"tags\": [\"zzzzzzzz\"], \"at\": \"2026-11-02T10:00:00+00:00\"}\n";
    const AFTER: &str = "{\"title\": \"synthetic\", \"tags\": [\"delivery\"], \"at\": \"2026-11-02T10:00:00+00:00\"}\n";
    let home = home_with("shared-ladder", &[(EVIDENCE, BEFORE)]);
    // Rewrite in place with the old time: the data version does not move.
    let code = concat!(
        "import json, os; from careerbrew import server, paths\n",
        "cache = server.ResponseCache(); server.focus_block('quarter', cache)\n",
        "path = paths.data_root() / 'work' / 'evidence.jsonl'; was = path.stat()\n",
        "def swap(old, new):\n",
        "    path.write_text(path.read_text().replace(old, new))\n",
        "    os.utime(path, ns=(was.st_atime_ns, was.st_mtime_ns))\n",
        "swap('zzzzzzzz', 'delivery')\n",
        "shared = server.focus_block('company', cache)\n",
        "fresh = server.focus_block('company', server.ResponseCache())\n",
        "swap('delivery', 'zzzzzzzz')\n",
        "print(json.dumps({'shared': shared, 'fresh': fresh}))",
    );
    let expected = python(&home, "shared-ladder", code);
    assert_ne!(expected["shared"], expected["fresh"], "no visible effect");
    let native = port_home::Home::new(&[("settings.yaml", SETTINGS), (EVIDENCE, BEFORE)]);
    let state = native.front(NOW);
    focus(&state, "quarter");
    let path = native.data.join(EVIDENCE);
    let was = std::fs::metadata(&path).unwrap().modified().unwrap();
    native.write(EVIDENCE, AFTER);
    let file = std::fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(was).unwrap();
    assert_eq!(focus(&state, "company"), expected["shared"]);
    assert_eq!(focus(&native.front(NOW), "company"), expected["fresh"]);
}

fn snapshot(root: &std::path::Path) -> Vec<(std::path::PathBuf, std::time::SystemTime, Vec<u8>)> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        // Python's files_version excludes the server's web.view event log.
        if path.file_name().is_some_and(|name| name == "logs") && root.ends_with("data") {
            continue;
        }
        if path.is_dir() {
            files.extend(snapshot(&path));
        } else {
            let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
            let data = std::fs::read(&path).unwrap();
            files.push((path, modified, data));
        }
    }
    files.sort_unstable();
    files
}
