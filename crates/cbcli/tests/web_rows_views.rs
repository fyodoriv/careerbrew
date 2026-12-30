//! Migration #2276 compares each retired API assertion with the native response,
//! the terminal output or the stored row. A refusal must preserve the input.
//! A running native server with no Python (#2088). Synthetic data only.

mod common;

#[path = "common/web.rs"]
mod web;

use common::{repo, with_env, Home};
use serde_json::{json, Value};
use web::{ask, command, home, serve_with, token, Reply, Server, TOKEN};

/// A local time with no offset, as the Python tests pin it. A Monday.
const AT: &str = "2026-10-19T09:00";
const ZONE: &str = "Etc/GMT+4";

fn put(home: &Home, name: &str, text: &str) {
    let path = home.data.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A home whose server reads this checkout's knowledge and exercises.
fn prepared() -> Home {
    let mut home = home("");
    // The server needs a built page, which the repo has only after `npm run build`.
    let checkout = home.home.join("checkout");
    for entry in std::fs::read_dir(repo()).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() != "web" {
            let to = checkout.join(entry.file_name());
            std::os::unix::fs::symlink(entry.path(), to).unwrap();
        }
    }
    with_env(&mut home, "TZ", ZONE);
    put(&home, "settings.yaml", &format!("timezone: {ZONE}\n"));
    home
}

fn start(home: &Home, now: &str) -> Server {
    serve_with(home, now, &[])
}

fn get(server: &Server, path: &str) -> Reply {
    ask(server, "GET", path, &[token(TOKEN)], "")
}

fn post(server: &Server, path: &str, body: &Value) -> Reply {
    ask(server, "POST", path, &[token(TOKEN)], &body.to_string())
}

/// The JSON of a 200 answer.
fn read(server: &Server, path: &str) -> Value {
    let reply = get(server, path);
    assert_eq!(reply.status, 200, "{path}: {}", reply.body);
    reply.json()
}

fn cli(home: &Home, now: &str, args: &[&str]) -> String {
    let out = command(home, now, args).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{args:?}: {said}{error}");
    said
}

/// `work feed add` with one JSON line per event.
fn feed(home: &Home, lines: &str) {
    let file = home.home.join("events.jsonl");
    std::fs::write(&file, lines).unwrap();
    cli(home, AT, &["work", "feed", "add", file.to_str().unwrap()]);
}

/// The made-up asks of the Python tests.
fn fixture_asks(home: &Home) {
    let path = repo().join("tests/fixtures/feed/web-asks.jsonl");
    feed(home, &std::fs::read_to_string(path).unwrap());
}

/// `count` direct messages to me, ten minutes apart, the first at 09:00.
fn many_asks(count: u32) -> String {
    (0..count)
        .map(|i| {
            let minutes = 9 * 60 + 10 * i;
            let (day, minute) = (1 + minutes / 1440, minutes % 1440);
            let at = format!(
                "2026-10-{day:02}T{:02}:{:02}:00-04:00",
                minute / 60,
                minute % 60
            );
            json!({"id": format!("acme:{i}"), "source": "acme", "kind": "dm", "at": at,
                "title": format!("Ask {i}"), "to_me": true})
            .to_string()
                + "\n"
        })
        .collect()
}

fn ids(answer: &Value) -> Vec<String> {
    let asks = answer["asks"].as_array().unwrap();
    asks.iter()
        .map(|ask| ask["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn every_view_answers_and_the_interviews_count_five_companies() {
    let home = prepared();
    let calendar = repo().join("tests/fixtures/calendar/work.ics");
    put(
        &home,
        "day/calendars.yaml",
        &format!(
            "calendars:\n  - {{kind: ics, path: '{}'}}\n",
            calendar.display()
        ),
    );
    let server = start(&home, AT);
    let added = post(
        &server,
        "/api/tasks",
        &json!({"title": "write design doc", "hours": 1, "competencies": ["design"]}),
    );
    assert_eq!(added.status, 200, "{}", added.body);
    // `work note` reads the ladders, so it takes the built checkout, not the
    // linked copy the server serves.
    let noted = command(
        &home,
        AT,
        &["work", "note", "feat: shipped search", "--tags", "delivery"],
    )
    .env("CAREERBREW_NATIVE_REPO", repo())
    .output()
    .unwrap();
    assert!(noted.status.success(), "{noted:?}");
    for path in [
        "/api/overview",
        "/api/today",
        "/api/jobs",
        "/api/interviews/Stripe",
        "/api/work",
        "/api/focus",
        "/api/review",
        "/api/setup",
    ] {
        read(&server, path);
    }
    let week = read(&server, "/api/week?days=3");
    let days = week["days"].as_array().unwrap();
    assert_eq!(days.len(), 3);
    let meetings = days[0]["meetings"].as_array().unwrap();
    assert!(
        !meetings.is_empty(),
        "plan ahead uses calendar facts: {week}"
    );
    let interviews = read(&server, "/api/interviews");
    assert_eq!(interviews["patterns"]["companies"], 5, "{interviews}");
    // A blank company is a bad request, not a server error.
    assert_eq!(get(&server, "/api/interviews/%20").status, 400);
}

#[test]
fn imported_cards_pages_and_jobs_are_served_and_reviews_are_checked() {
    let mut home = prepared();
    std::fs::remove_file(home.data.join(".plaintext")).unwrap();
    // Only the imported cards, without the public deck of this checkout.
    let deck = home.home.join("no-public-cards");
    with_env(&mut home, "CAREERBREW_PUBLIC_CARDS", deck.to_str().unwrap());
    let from = repo().join("tests/fixtures/notion-bundle");
    let to = home.data.join("imports/notion");
    std::fs::create_dir_all(&to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
    }
    cli(&home, AT, &["import", "notion"]);
    let sealed = std::fs::read(home.data.join("library/notion/career-p-root.md")).unwrap();
    assert!(sealed.starts_with(b"CBV1\n"));
    let server = start(&home, AT);
    let cards = read(&server, "/api/cards");
    assert_eq!(cards["stats"]["total"], 4, "{cards}");
    let id = cards["queue"][0]["id"].as_str().expect("a queued card");
    let review = format!("/api/cards/{id}/review");
    let good = post(&server, &review, &json!({"rating": "good", "seconds": 7}));
    assert_eq!(good.status, 200, "{}", good.body);
    let meh = post(&server, &review, &json!({"rating": "meh"}));
    assert_eq!(meh.status, 400, "{}", meh.body);
    let nope = post(
        &server,
        "/api/cards/nope/review",
        &json!({"rating": "good"}),
    );
    assert_eq!(nope.status, 404, "{}", nope.body);
    let library = read(&server, "/api/library");
    let pages = library["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 11, "{library}");
    assert_eq!(pages[0]["id"], "p-root");
    let page = read(&server, "/api/library/p-root");
    assert_eq!(page["markdown"], "# Goal\nSample goal sentence one.");
    assert_eq!(get(&server, "/api/library/missing").status, 404);
    // Intentional difference (#3274): Python substitutes empty text for a lost page.
    let file = home.data.join("library/notion/career-p-root.md");
    std::fs::write(&file, "").unwrap();
    assert_eq!(read(&server, "/api/library/p-root")["markdown"], "");
    std::fs::write(&file, [0xff]).unwrap();
    let invalid = get(&server, "/api/library/p-root");
    assert_eq!(invalid.status, 500);
    assert_eq!(
        invalid.json()["error"],
        "The saved page is not valid UTF-8. Run `careerbrew import notion` and retry."
    );
    std::fs::remove_file(&file).unwrap();
    let missing = get(&server, "/api/library/p-root");
    assert_eq!(missing.status, 404);
    assert_eq!(
        missing.json()["error"],
        "The saved page is missing. Run `careerbrew import notion` and retry."
    );
    let jobs = read(&server, "/api/jobs");
    assert_eq!(jobs["board"].as_array().unwrap().len(), 4, "{jobs}");
}

#[test]
fn a_problem_report_on_a_public_explanation_is_echoed() {
    let mut home = prepared();
    let deck = home.home.join("public-cards");
    with_env(&mut home, "CAREERBREW_PUBLIC_CARDS", deck.to_str().unwrap());
    let body = ["word"; 40].join(" ");
    let explanation = [
        "## In plain words",
        "## How it works",
        "## Example",
        "## Common mistakes",
        "## In the interview",
    ]
    .map(|section| format!("{section}\n{body}"))
    .join("\n\n");
    let question = "What is a heap?";
    let text = format!("{}\0", json!("what is a heap"));
    let card = json!({"source_id": &careerbrew_day::sha256_hex(&text)[..12],
        "question": question, "topic": "computer science", "tags": ["heap"],
        "answer": "A tree where each parent is ordered before its children.",
        "explanation": explanation});
    let input = home.home.join("cards.json");
    std::fs::write(&input, json!({"cards": [card]}).to_string()).unwrap();
    cli(&home, AT, &["cards", "publish", input.to_str().unwrap()]);
    let server = start(&home, AT);
    let library = read(&server, "/api/library");
    let id = library["pages"][0]["id"].as_str().expect("the public card");
    let flag = post(
        &server,
        &format!("/api/explanations/{id}/flag"),
        &json!({"note": "unclear"}),
    );
    assert_eq!(flag.status, 200, "{}", flag.body);
    assert_eq!(flag.json()["flag"]["note"], "unclear");
    let unknown = post(
        &server,
        "/api/explanations/kb-nope/flag",
        &json!({"note": "x"}),
    );
    assert_eq!(unknown.status, 404, "{}", unknown.body);
}

#[test]
fn the_coaching_views_and_writes_answer_with_no_python() {
    let home = prepared();
    let server = start(&home, AT);
    let teach = read(&server, "/api/teach");
    let kind = teach["step"]["kind"].as_str().unwrap().to_owned();
    assert!(
        ["goal", "lesson", "exercise", "card", "done"].contains(&kind.as_str()),
        "{teach}"
    );
    let version = teach["rules_version"].as_str().expect("rules digest");
    assert_eq!(version.len(), 8);
    assert!(version.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let goal = json!({"upcoming": {"kind": "learn", "title": "Hashing",
        "topics": ["arrays and hashing"], "minutes_per_day": 45}});
    let saved = post(&server, "/api/goals", &goal);
    assert_eq!(saved.status, 200, "{}", saved.body);
    let goals = || std::fs::read(home.data.join("goals.yaml")).unwrap();
    let before = goals();
    let bad = json!({"upcoming":{"kind":"nope","title":"x"}});
    assert_eq!(post(&server, "/api/goals", &bad).status, 502);
    assert_eq!(goals(), before);
    let task = saved.json()["plan"]["schedule"][0]["task"].clone();
    assert!(
        task.as_str().is_some_and(|t| t.starts_with("goal:")),
        "a goal change plans the day again: {}",
        saved.body
    );
    // The goal change may replace the step. Finish the one offered now.
    let current = read(&server, "/api/teach");
    let done = json!({"step": current["step"], "result": {"skip": true}});
    let complete = post(&server, "/api/teach/complete", &done);
    assert_eq!(complete.status, 200, "{}", complete.body);
    assert!(complete.json().get("next").is_some(), "{}", complete.body);
    assert_eq!(
        post(&server, "/api/teach/complete", &json!({"step":"x"})).status,
        502
    );
    let feedback = post(
        &server,
        "/api/teach/feedback",
        &json!({"text": "too slow", "rating": 3}),
    );
    assert_eq!(feedback.status, 200, "{}", feedback.body);
    read(&server, "/api/teach/improvements");
    read(&server, "/api/mistakes");
    let exercises = read(&server, "/api/exercises");
    assert_eq!(exercises["exercises"][0]["id"], "contains-duplicate");
    let choose = post(
        &server,
        "/api/jobs/choose",
        &json!({"posting_id": "gh:Nope:1", "tier": "dream"}),
    );
    assert_eq!(choose.status, 404, "{}", choose.body);

    let draft = json!({"id": "contains-duplicate", "code": "x = 1\n"});
    let kept = post(&server, "/api/teach/draft", &draft);
    assert_eq!(kept.status, 200, "{}", kept.body);
    let drafts = std::fs::read_to_string(home.data.join("teach/drafts.json")).unwrap();
    let drafts: Value = serde_json::from_str(&drafts).unwrap();
    assert_eq!(drafts, json!({"contains-duplicate": "x = 1\n"}));
    let empty = post(&server, "/api/teach/draft", &json!({"id": "", "code": ""}));
    assert_eq!(empty.status, 400, "{}", empty.body);
}

#[test]
fn overlapping_exercise_saves_keep_both_drafts_and_times() {
    let home = prepared();
    let server = start(&home, AT);
    let drafts = home.data.join("teach/drafts.json");
    let times = home.data.join("teach/draft-times.json");
    // Hold the first writer just before it publishes both files. The second
    // request must wait even when neither file exists yet.
    let writer = careerbrew_vault::lock::acquire_parent(&drafts).unwrap();
    let first = "contains-duplicate";
    let second = "minimum-window-substring";
    let stamp = "2026-10-19T12:59:00+00:00";
    std::thread::scope(|scope| {
        let (tx, rx) = std::sync::mpsc::channel();
        let server = &server;
        scope.spawn(move || {
            let body = json!({"id": second, "code": "window = {}"});
            tx.send(post(server, "/api/teach/draft", &body)).unwrap();
        });
        let early = rx.recv_timeout(std::time::Duration::from_secs(1));
        put(
            &home,
            "teach/drafts.json",
            &json!({(first): "seen = set()"}).to_string(),
        );
        put(
            &home,
            "teach/draft-times.json",
            &json!({(first): stamp}).to_string(),
        );
        drop(writer);
        let reply = early.unwrap_or_else(|_| rx.recv().unwrap());
        assert_eq!(reply.status, 200, "{}", reply.body);
    });
    let codes: Value = serde_json::from_slice(&std::fs::read(drafts).unwrap()).unwrap();
    let saved: Value = serde_json::from_slice(&std::fs::read(times).unwrap()).unwrap();
    assert_eq!(
        codes,
        json!({(first): "seen = set()", (second): "window = {}"})
    );
    assert_eq!(saved[first], stamp);
    assert!(saved[second].as_str().is_some_and(|s| !s.is_empty()));
}

#[test]
fn a_damaged_draft_time_file_saves_nothing_and_says_so() {
    let home = prepared();
    std::fs::create_dir_all(home.data.join("teach/draft-times.json")).unwrap();
    let server = start(&home, AT);
    let draft = json!({"id": "contains-duplicate", "code": "x = 1\n"});
    let reply = post(&server, "/api/teach/draft", &draft);
    assert_eq!(reply.status, 500, "{}", reply.body);
    assert!(
        reply.body.contains("the code is not saved"),
        "{}",
        reply.body
    );
    assert!(!home.data.join("teach/drafts.json").exists());
}

#[test]
fn a_draft_time_file_of_the_wrong_shape_saves_nothing() {
    let home = prepared();
    let times = r#"[{"minimum-window-substring":"2026-12-01T09:00:00+00:00"}]"#;
    put(&home, "teach/draft-times.json", times);
    let server = start(&home, AT);
    let draft = json!({"id": "contains-duplicate", "code": "return False"});
    let reply = post(&server, "/api/teach/draft", &draft);
    assert_eq!(reply.status, 500, "{}", reply.body);
    assert!(
        reply.body.contains("the code is not saved"),
        "{}",
        reply.body
    );
    assert!(!home.data.join("teach/drafts.json").exists());
    let kept = std::fs::read_to_string(home.data.join("teach/draft-times.json")).unwrap();
    assert_eq!(kept, times);
}

#[test]
fn the_change_version_moves_with_each_kind_of_data_write() {
    let home = prepared();
    let server = start(&home, AT);
    let version = || read(&server, "/api/changes")["version"].clone();
    let first = version();
    assert_eq!(version(), first, "no write, no change");
    let note = command(
        &home,
        AT,
        &["work", "note", "feat: shipped search", "--tags", "delivery"],
    )
    .env("CAREERBREW_NATIVE_REPO", repo())
    .output()
    .unwrap();
    assert!(note.status.success(), "{note:?}");
    let mut last = version();
    assert_ne!(last, first, "new evidence");
    for (name, text) in [
        (
            "day/inbox.json",
            r#"[{"id":"q1","type":"question","kind":"q","text":"synthetic?","status":"open"}]"#,
        ),
        ("day/log-2026-10-19.md", "# synthetic\n"),
    ] {
        put(&home, name, text);
        let next = version();
        assert_ne!(next, last, "{name}");
        last = next;
    }
    let wrong = ask(&server, "GET", "/api/changes", &[token("wrong")], "");
    assert_eq!(wrong.status, 401, "{}", wrong.body);
}

#[test]
fn open_asks_are_listed_newest_first_with_their_wait_and_never_their_text() {
    let home = prepared();
    let server = start(&home, AT);
    let empty = read(&server, "/api/feed/asks");
    assert_eq!(
        empty,
        json!({"asks": [], "total": 0, "limit": 1000, "events": 0,
            "overdue_hours": 8, "closed_today": 0})
    );
    fixture_asks(&home);
    let data = read(&server, "/api/feed/asks");
    let dana = "slack:D0DANA:1792410900.000400";
    let budget = "outlook:AAMk-budget";
    assert_eq!(ids(&data), [dana, budget]);
    let row = &data["asks"][1];
    assert_eq!(row["url"], "https://outlook.example.com/mail/AAMk-budget");
    assert_eq!(row["source"], "outlook");
    // Thursday 16:30 to Monday 09:00 is 9 h 30 min of work time.
    assert_eq!(
        (
            &row["waiting_minutes"],
            &row["work_minutes"],
            &row["overdue"]
        ),
        (&json!(5310), &json!(570), &json!(true))
    );
    // 08:15 is before the workday starts.
    let row = &data["asks"][0];
    assert_eq!(
        (
            &row["waiting_minutes"],
            &row["work_minutes"],
            &row["overdue"]
        ),
        (&json!(45), &json!(0), &json!(false))
    );
    assert_eq!((&data["total"], &data["events"]), (&json!(2), &json!(6)));
    let text = data.to_string();
    assert!(data["asks"][1].get("text").is_none(), "{text}");
    assert!(!text.contains("Synthetic"), "{text}");

    let shown = cli(&home, AT, &["work", "feed", "show"]);
    assert!(
        shown.contains("open asks=2 (1 waiting over 8 work hours)"),
        "{shown}"
    );
    cli(
        &home,
        AT,
        &["config", "set", "feed_ask_overdue_hours", "24"],
    );
    let shown = cli(&home, AT, &["work", "feed", "show"]);
    assert!(
        shown.contains("open asks=2 (0 waiting over 24 work hours)"),
        "{shown}"
    );
    assert_eq!(read(&server, "/api/feed/asks")["overdue_hours"], 24);
}

#[test]
fn a_long_ask_list_pages_from_the_newest_and_clamps_a_bad_limit() {
    let home = prepared();
    feed(&home, &many_asks(60));
    let server = start(&home, AT);
    let data = read(&server, "/api/feed/asks");
    let listed = ids(&data);
    assert_eq!((&data["total"], listed.len()), (&json!(60), 50));
    assert_eq!(listed[..3], ["acme:59", "acme:58", "acme:57"]);
    assert!((50..60).all(|i| listed.contains(&format!("acme:{i}"))));
    assert_eq!(data["limit"], 1000);
    let every = read(&server, "/api/feed/asks?limit=60");
    let all: Vec<String> = (0..60).rev().map(|i| format!("acme:{i}")).collect();
    assert_eq!((ids(&every), &every["total"]), (all, &json!(60)));
    assert_eq!(ids(&read(&server, "/api/feed/asks?limit=0")).len(), 1);
    assert_eq!(ids(&read(&server, "/api/feed/asks?limit=nope")).len(), 50);
}

#[test]
fn past_the_cap_the_terminal_command_lists_the_oldest_asks() {
    let home = prepared();
    feed(&home, &many_asks(1003));
    let server = start(&home, AT);
    let data = read(&server, "/api/feed/asks?limit=5000");
    let listed = ids(&data);
    assert_eq!(
        (listed.len(), &data["total"], &data["limit"]),
        (1000, &json!(1003), &json!(1000))
    );
    let oldest = ["acme:0", "acme:1", "acme:2"];
    assert!(oldest.iter().all(|id| !listed.iter().any(|x| x == id)));
    // The page names this command for the owner's terminal.
    let (mut reader, terminal) = common::terminal_pair();
    let mut shown = command(
        &home,
        AT,
        &["work", "feed", "show", "--show", "--open", "--top", "1003"],
    )
    .stdin(terminal.try_clone().unwrap())
    .stdout(terminal)
    .stderr(std::process::Stdio::null())
    .spawn()
    .unwrap();
    let out = common::read_terminal(&mut reader);
    assert_eq!(shown.wait().unwrap().code(), Some(0));
    for id in oldest {
        assert!(out.contains(&format!("({id})")), "{id}: {out}");
    }
}

#[test]
fn marking_an_ask_personal_from_today_runs_the_cli_action() {
    let home = prepared();
    fixture_asks(&home);
    let server = start(&home, AT);
    let dana = "slack:D0DANA:1792410900.000400";
    let mark = |id: &str, value: &str| {
        let body = json!({"values": {"id": id, "value": value}});
        let reply = post(&server, "/api/actions/work.feed.mark", &body);
        assert_eq!(reply.status, 200, "{}", reply.body);
        reply.json()
    };
    let out = mark(dana, "personal");
    assert_eq!(out["exit"], 0, "{out}");
    assert_eq!(
        out["argv"],
        json!(["careerbrew", "work", "feed", "mark", "--", dana, "personal"])
    );
    let left = read(&server, "/api/feed/asks");
    assert_eq!(ids(&left), ["outlook:AAMk-budget"]);
    let saved = std::fs::read_to_string(home.data.join("work/feed/events.jsonl")).unwrap();
    let row = saved
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|row| row["id"] == dana)
        .expect("the ask is kept");
    assert_eq!(row["personal_by"], "owner", "{row}");
    assert_eq!(mark(dana, "work")["exit"], 0);
    assert_eq!(ids(&read(&server, "/api/feed/asks")).len(), 2, "undo");
    let out = mark("slack:nope", "personal");
    assert_eq!(out["exit"], 2, "{out}");
    let said = out["output"].as_str().unwrap();
    assert!(said.contains("no feed event slack:nope"), "{out}");
}

#[test]
fn an_ask_is_overdue_after_eight_work_hours_and_follows_the_settings() {
    for (asked, checked, work_minutes, overdue) in [
        ("2026-10-18T16:30:00-04:00", "2026-10-19T09:00", 0, false),
        ("2026-10-16T17:00:00-04:00", "2026-10-17T01:00", 30, false),
        ("2026-10-16T17:00:00-04:00", "2026-10-19T17:15", 525, true),
        ("2026-10-19T08:00:00-04:00", "2026-10-19T17:00", 480, false),
        ("2026-10-19T12:00:00Z", "2026-10-19T09:30", 30, false),
        ("2026-10-30T17:00:00-04:00", "2026-11-02T10:00", 90, false),
    ] {
        let home = prepared();
        let event = json!({"id": "acme:1", "source": "acme", "kind": "dm", "at": asked,
            "title": "Ask", "to_me": true});
        feed(&home, &event.to_string());
        // A token of that day, so that it has not run out.
        let created = format!("{}T00:00:00+00:00", &checked[..10]);
        web::store(&home, TOKEN, &created);
        let server = start(&home, checked);
        let data = read(&server, "/api/feed/asks");
        let row = &data["asks"][0];
        assert_eq!(
            (&row["work_minutes"], &row["overdue"]),
            (&json!(work_minutes), &json!(overdue)),
            "{asked} seen {checked}"
        );
        let shown = cli(&home, checked, &["work", "feed", "show"]);
        let count = format!("({} waiting over", u8::from(overdue));
        assert!(shown.contains(&count), "{shown}");
    }

    let home = prepared();
    let event = json!({"id": "acme:1", "source": "acme", "kind": "dm",
        "at": "2026-10-18T08:00:00-04:00", "title": "Ask", "to_me": true});
    feed(&home, &event.to_string());
    let server = start(&home, AT);
    let row = read(&server, "/api/feed/asks")["asks"][0].clone();
    assert_eq!(row["work_minutes"], 0, "Sunday is not a workday");
    cli(&home, AT, &["config", "set", "work_days", "0,1,2,3,4,6"]);
    cli(&home, AT, &["config", "set", "work_end", "18:00"]);
    let row = read(&server, "/api/feed/asks")["asks"][0].clone();
    assert_eq!(
        (&row["work_minutes"], &row["overdue"]),
        (&json!(540), &json!(true)),
        "with Sunday as a workday, 09:00 to 18:00 counts"
    );
}

#[test]
fn an_actionable_ask_never_exposes_a_script_link() {
    let home = prepared();
    let event = json!({"id":"x1","source":"acme","kind":"dm","at":"2026-10-19T08:00:00-04:00",
        "title":"Ask","to_me":true,"url":"javascript:alert(1)"});
    feed(&home, &event.to_string());
    let saved = std::fs::read_to_string(home.data.join("work/feed/events.jsonl")).unwrap();
    let row: Value = serde_json::from_str(saved.trim()).unwrap();
    assert_eq!(row["id"], "x1");
    assert_eq!(row["triage"], "act");
    let server = start(&home, AT);
    let data = read(&server, "/api/feed/asks");
    assert_eq!(ids(&data), ["x1"]);
    assert_eq!(data["asks"][0]["url"], "");
}

#[test]
fn damaged_inputs_stay_private_and_unchanged_on_reads_and_writes() {
    for (file, text, route) in [
        ("jobs/strategy.json", r#"{"tiers":[CANARY-841"#, "/api/jobs"),
        (
            "work/projects.yaml",
            "projects: [CANARY-840\n",
            "/api/promises",
        ),
        (
            "work/projects.yaml",
            "projects: [CANARY-1054\n",
            "/api/promises/p1/done",
        ),
    ] {
        let home = prepared();
        put(&home, file, text);
        let errors = home.home.join("diagnostics");
        let mut cmd = command(&home, AT, &["serve", "--port", "0"]);
        cmd.env("CAREERBREW_EVENTS", "on")
            .stderr(std::fs::File::create(&errors).unwrap());
        let server = web::start(cmd);
        let reply = if route.ends_with("/done") {
            post(&server, route, &json!({}))
        } else {
            get(&server, route)
        };
        // A refused request has no backend. No handler ran, so it cannot
        // report a completed act or put the damaged value in a diagnostic.
        assert_eq!(reply.status, 502, "{route}: {}", reply.body);
        let body = reply.json();
        let error = body["error"].as_str().unwrap();
        assert!(!error.is_empty() && !error.contains("check what you entered"));
        let events = web::events(&home);
        assert!(!events
            .iter()
            .any(|r| r["event"] == "web.act" && r["status"] == "ok"));
        drop(server);
        for output in [
            reply.body,
            std::fs::read_to_string(errors).unwrap(),
            json!(web::events(&home)).to_string(),
        ] {
            assert!(!output.contains("CANARY-"), "{route}");
        }
        assert_eq!(std::fs::read_to_string(home.data.join(file)).unwrap(), text);
    }
}

// Intentional difference from Python: US-46 can reopen a solved exercise.
#[test]
fn numbered_exercise_hides_the_solution_and_reviews_space_out() {
    let home = prepared();
    put(
        &home,
        "goals.yaml",
        "queue:\n- id: g\n  kind: learn\n  title: Practice\n  topics: [sliding window]\n",
    );
    let passed_code = "return previous_solution";
    let save_draft = |code: &str| {
        put(
            &home,
            "teach/drafts.json",
            &json!({"minimum-window-substring":code}).to_string(),
        )
    };
    save_draft(passed_code);
    let attempts = [
        "longest-substring-without-repeating-characters",
        "minimum-window-substring",
    ]
    .map(|id| {
        json!({"exercise":id,"correct":true,"code":passed_code,"at":"2026-09-21T13:00Z"})
            .to_string()
    })
    .join("\n");
    put(&home, "tutor/exercise-attempts.jsonl", &attempts);
    let next = |now| {
        serde_json::from_str::<Value>(&cli(&home, now, &["teach", "next", "--json"])).unwrap()
    };
    assert_ne!(next("2026-10-18T09:00")["kind"], "exercise");
    let due = next(AT);
    assert_eq!(due["exercise"]["order"], 19, "{due}");
    assert_eq!(due["exercise"]["hints"], json!([]));
    assert!(due["exercise"].get("solution").is_none());
    let server = start(&home, AT);
    let page = get(&server, "/exercises?number=016");
    assert_eq!(page.status, 200, "{}", page.body);
    for prompt in [
        page.body,
        cli(&home, AT, &["exercises", "list", "--number", "016"]),
    ] {
        assert!(prompt.contains("length_of_longest_substring"), "{prompt}");
        assert!(!prompt.contains("last[c]") && !prompt.contains("Grow a window"));
    }
    let skipped = json!({"kind":"exercise","outcome":"skipped","ref":"minimum-window-substring","at":"2026-10-19T13:00:00+00:00","seconds":0});
    put(&home, "teach/steps.jsonl", &format!("{skipped}\n"));
    assert_ne!(next(AT)["retry"], true);
    put(&home, "teach/steps.jsonl", "");
    let failed =
        json!({"exercise":"minimum-window-substring","correct":false,"at":"2026-10-19T13:00Z"});
    put(
        &home,
        "tutor/exercise-attempts.jsonl",
        &format!("{attempts}\n{failed}\n"),
    );
    let retry = next(AT);
    assert_eq!(retry["exercise"]["order"], 19);
    assert_eq!(retry["attempts"], 1);
    assert_eq!(retry["exercise"]["hints"].as_array().unwrap().len(), 1);
    assert!(retry["exercise"].get("solution").is_none());
    // A terminal failure leaves the old editor draft in place.
    let starter = &due["exercise"]["starter"];
    assert!(starter.as_str().unwrap().contains("pass"));
    assert_eq!(&retry["exercise"]["starter"], starter);
    assert_eq!(
        &read(&server, "/api/teach")["step"]["exercise"]["starter"],
        starter
    );
    let unfinished = "return current_guess";
    save_draft(unfinished);
    assert_eq!(next(AT)["exercise"]["starter"], unfinished);
    assert_eq!(
        read(&server, "/api/teach")["step"]["exercise"]["starter"],
        unfinished
    );

    let second = json!({"exercise":"minimum-window-substring","correct":true,"at":"2026-10-19T13:00:00+00:00"});
    put(
        &home,
        "tutor/exercise-attempts.jsonl",
        &format!("{attempts}\n{second}\n"),
    );
    // No second review before midnight in the learner's time zone.
    assert_ne!(next("2026-10-20T03:59Z")["exercise"]["order"], 16);
    assert_eq!(next("2026-10-20T04:00Z")["exercise"]["order"], 16);
    assert_eq!(next("2026-11-16T09:00")["exercise"]["order"], 16);
}

#[test]
fn a_review_keeps_the_unfinished_code_after_a_reload() {
    let home = prepared();
    put(
        &home,
        "goals.yaml",
        "queue:\n- id: g\n  kind: learn\n  title: Practice\n  topics: [sliding window]\n",
    );
    let passed = "def solve(s):\n    return len(set(s))";
    let attempts = [
        "longest-substring-without-repeating-characters",
        "minimum-window-substring",
    ]
    .map(|id| {
        json!({"exercise":id,"correct":true,"code":passed,"at":"2026-09-21T13:00:00+00:00"})
            .to_string()
    })
    .join("\n");
    put(&home, "tutor/exercise-attempts.jsonl", &attempts);
    // A draft from before the save times stays hidden: it may be the old answer.
    put(
        &home,
        "teach/drafts.json",
        &json!({"minimum-window-substring":"half_done_before_the_pass"}).to_string(),
    );
    let server = start(&home, AT);
    let starter = || read(&server, "/api/teach")["step"]["exercise"]["starter"].clone();
    let catalog = starter();
    assert!(catalog.as_str().unwrap().contains("pass"), "{catalog}");
    let save = |code: &str| {
        let draft = json!({"id":"minimum-window-substring","code":code});
        assert_eq!(post(&server, "/api/teach/draft", &draft).status, 200);
    };
    let unfinished = "def solve(s):\n    seen = {}  # by letter";
    save(unfinished);
    assert_eq!(starter(), unfinished);
    // A passed answer never shows, also with another comment or a blank line.
    save("def solve(s):\n\n    # again\n    return len(set(s))  # done\n");
    assert_eq!(starter(), catalog);
}

#[test]
fn solved_reviews_stay_on_the_goal_track() {
    let home = prepared();
    for (topic, id) in [
        ("sliding window", "parse-jsonl-log"),
        ("ai engineering", "minimum-window-substring"),
        ("graphs", "minimum-window-substring"),
    ] {
        put(
            &home,
            "goals.yaml",
            &format!("queue:\n- id: g\n  kind: learn\n  title: Practice\n  topics: [{topic}]\n"),
        );
        let solved = json!({"exercise":id,"correct":true,"at":"2026-09-01T13:00Z"});
        put(
            &home,
            "tutor/exercise-attempts.jsonl",
            &format!("{solved}\n"),
        );
        let next: Value =
            serde_json::from_str(&cli(&home, AT, &["teach", "next", "--json"])).unwrap();
        assert_ne!(next["exercise"]["id"], id, "{topic}: {next}");
    }
}

fn practice_home() -> Home {
    let mut home = prepared();
    let public = home.home.join("empty-deck");
    std::fs::create_dir_all(&public).unwrap();
    with_env(
        &mut home,
        "CAREERBREW_PUBLIC_CARDS",
        public.to_str().unwrap(),
    );
    let mut deck = String::from("cards:\n- {id: due, topic: other, question: Review, answer: First}\n- {id: extra, topic: algorithms, question: Extra, answer: Later}\n");
    for n in 0..20 {
        deck.push_str(&format!("- {{id: goal{n:02}, topic: ai engineering, question: Question {n}, answer: Example}}\n"));
    }
    put(&home, "tutor/decks/mine.yaml", &deck);
    put(
        &home,
        "tutor/card-state.json",
        r#"{"due":{"card_id":1,"state":2,"step":null,"stability":3.5,"difficulty":5.0,"due":"2026-10-18T10:00:00+00:00","last_review":"2026-10-16T10:00:00+00:00"}}"#,
    );
    home
}

// Intentional difference from Python: both queues follow the study goal.
fn check_practice_order(get_queue: impl Fn(&Home) -> Value) {
    let home = practice_home();
    let original = get_queue(&home);
    assert_eq!(original[0]["id"], "due");
    assert_eq!(original[1]["id"], "goal00");
    assert_eq!(original[2]["id"], "extra");
    put(
        &home,
        "goals.yaml",
        "queue:\n- id: g\n  kind: job-search\n  title: Study\n  topics: [ai engineering]\n",
    );
    let queue = get_queue(&home);
    assert_eq!(queue[0], original[0]);
    assert_eq!(queue.as_array().unwrap().len(), 21);
    assert!(queue.as_array().unwrap()[1..]
        .iter()
        .all(|row| row["topic"] == "ai engineering" && row["mode"] == "new"));
    put(&home, "goals.yaml", "queue: []\n");
    assert_eq!(get_queue(&home), original);
}

#[test]
fn practice_page_orders_new_cards_by_goal() {
    check_practice_order(|home| read(&start(home, AT), "/api/cards")["queue"].clone());
}

#[test]
fn cards_next_orders_new_cards_by_goal() {
    check_practice_order(|home| {
        serde_json::from_str::<Value>(&cli(
            home,
            AT,
            &["cards", "next", "--count", "21", "--json"],
        ))
        .unwrap()["cards"]
            .take()
    });
}

// Intentional difference: the rule is visible before hints or feedback.
#[test]
fn the_initial_subtree_question_states_the_empty_tree_rule() {
    let home = prepared();
    let server = start(&home, AT);
    let page = get(&server, "/exercises?number=051");
    assert_eq!(page.status, 200, "{}", page.body);
    for prompt in [
        page.body,
        cli(&home, AT, &["exercises", "list", "--number", "051"]),
    ] {
        let (statement, _) = prompt.split_once("def is_subtree").unwrap();
        assert!(
            statement.contains("An empty subtree is a subtree of every tree."),
            "{prompt}"
        );
    }
}
