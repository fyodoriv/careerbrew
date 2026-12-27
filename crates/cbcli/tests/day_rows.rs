//! Native day plans, next steps and watcher turns (#2088). Synthetic data only.
mod common;

use std::process::Command;

use common::*;
use serde_json::{json, Value};

const ZONE: &str = "-04:00";
const MONDAY: &str = "2026-10-19";
const PLAIN: (&str, &str) = (".plaintext", "");
const SETTINGS: (&str, &str) = ("settings.yaml", "run_pages: false\ntimezone: Etc/GMT+4\n");

struct Day {
    home: Home,
}

impl Day {
    fn new(id: &'static str) -> Day {
        let mut home = prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[PLAIN, SETTINGS],
        });
        with_env(&mut home, "CAREERBREW_NOTIFY", "off");
        // A watcher turn serves only a caller that names this checkout.
        native_checkout(&mut home);
        let mut day = Day { home };
        day.clock("09:00");
        day
    }

    /// Pin the clock to `time` on Monday 2026-10-19.
    fn clock(&mut self, time: &str) {
        self.stamp(&format!("{MONDAY}T{time}"));
    }

    fn stamp(&mut self, at: &str) {
        self.home.env.retain(|(key, _)| key != "CAREERBREW_NOW");
        let now = if at.len() == 16 {
            format!("{at}:00{ZONE}")
        } else {
            format!("{at}{ZONE}")
        };
        with_env(&mut self.home, "CAREERBREW_NOW", &now);
    }

    fn put(&self, rel: &str, text: &str) {
        let path = self.home.data.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Open tasks `t001`, `t002`, …: (title, impact, hours).
    fn tasks(&self, rows: &[(&str, u8, f64)]) {
        let tasks: Vec<Value> = rows
            .iter()
            .enumerate()
            .map(|(i, (title, impact, hours))| {
                json!({"id": format!("t{:03}", i + 1), "title": title, "impact": impact,
                       "urgency": 3, "estimate_h": hours, "status": "open"})
            })
            .collect();
        self.put("work/tasks.yaml", &json!({ "tasks": tasks }).to_string());
    }

    /// The fixture `.ics` file and the fixture Outlook calendar.
    fn calendars(&mut self) {
        let fixtures = repo().join("tests/fixtures");
        let ics = fixtures.join("calendar/work.ics");
        self.put(
            "day/calendars.yaml",
            &format!(
                "calendars:\n- {{kind: ics, path: '{}'}}\n- {{kind: graph, token: env:CB_GRAPH}}\n",
                ics.display()
            ),
        );
        let http = fixtures.join("http");
        with_env(
            &mut self.home,
            "CAREERBREW_HTTP_FIXTURES",
            http.to_str().unwrap(),
        );
        with_env(&mut self.home, "CB_GRAPH", "test-token");
    }

    fn run(&self, args: &[&str]) -> String {
        let mut command = Command::new(BIN);
        command.args(args);
        base(&mut command, &self.home);
        let done = command.output().unwrap();
        let text = String::from_utf8([done.stdout, done.stderr].concat()).unwrap();
        assert_eq!(done.status.code(), Some(0), "{args:?}: {text}");
        text
    }

    /// The plan `day plan --date` saves for `date`.
    fn plan(&self, date: &str) -> Value {
        self.run(&["day", "plan", "--date", date]);
        let path = self.home.data.join(format!("day/plan-{date}.json"));
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
    }
}

/// `HH:MM` of each row's `key`.
fn times(rows: &Value, key: &str) -> Vec<String> {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|row| row[key].as_str().unwrap()[11..16].to_owned())
        .collect()
}

fn field(rows: &Value, key: &str) -> Vec<Value> {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|row| row[key].clone())
        .collect()
}

#[test]
fn a_plan_merges_the_calendar_file_with_outlook() {
    let mut day = Day::new("day-calendars");
    day.calendars();
    let plan = day.plan(MONDAY);
    assert_eq!(plan["calendar_connected"], true, "{plan}");
    let events = careerbrew_sources::calendar::parse_ics(
        include_str!("../../../tests/fixtures/calendar/work.ics"),
        MONDAY.parse().unwrap(),
        careerbrew_sources::calendar::zone("Etc/GMT+4").unwrap(),
        &[],
    )
    .unwrap();
    let free: Vec<_> = events
        .iter()
        .filter(|e| !e.busy)
        .map(|e| e.title.as_str())
        .collect();
    assert!(free.contains(&"Company holiday in another office") && free.contains(&"Optional talk"));
    assert_eq!(
        field(&plan["meetings"], "title"),
        ["Team standup", "1:1 with manager", "Design review"],
        "{plan}"
    );
    assert_eq!(
        times(&plan["meetings"], "start"),
        ["09:30", "13:00", "15:00"]
    );
}

#[test]
fn a_plan_without_a_calendar_says_it_is_not_connected() {
    let day = Day::new("day-none");
    day.tasks(&[("Short task", 3, 1.0)]);
    let plan = day.plan(MONDAY);
    assert_eq!(plan["calendar_connected"], false, "{plan}");
    assert_eq!(plan["meetings"], json!([]), "{plan}");
}

/// The plan and the log of the day before do not stop the next one.
#[test]
fn a_home_with_no_task_list_plans_its_second_day() {
    let mut day = Day::new("day-plan-second-day");
    day.stamp("2026-10-16T09:00");
    day.run(&["day", "plan"]);
    day.run(&["day", "log"]);
    day.clock("09:00");
    let line = "plan for 2026-10-19: 0 meeting(s), 510 free min, 408 focus min, estimates x1.0\n";
    for _ in 0..2 {
        assert_eq!(day.run(&["day", "plan"]), line);
        assert_eq!(day.run(&["day", "next"]), nothing_fits(510));
        // The second round meets a log of today.
        day.run(&["day", "log"]);
    }
    let saved = std::fs::read_to_string(day.home.data.join("day/plan-2026-10-19.json")).unwrap();
    let saved: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        (&saved["schedule"], &saved["unplaced"]),
        (&json!([]), &json!([]))
    );
}

#[test]
fn only_today_is_planned_from_now() {
    let mut day = Day::new("day-remaining");
    day.clock("15:00");
    day.tasks(&[("Task 1", 3, 2.0), ("Task 2", 3, 2.0), ("Task 3", 3, 2.0)]);
    let today = day.plan(MONDAY);
    assert_eq!(
        (&today["free_minutes"], &today["focus_minutes"]),
        (&json!(150), &json!(120)),
        "{today}"
    );
    assert_eq!(field(&today["schedule"], "task"), ["t001"]);
    assert_eq!(times(&today["schedule"], "start"), ["15:00"]);
    assert_eq!(today["unplaced"], json!(["t002", "t003"]));
    // With no date the plan is today's.
    let saved = day.home.data.join(format!("day/plan-{MONDAY}.json"));
    std::fs::remove_file(&saved).unwrap();
    day.run(&["day", "plan"]);
    let bare: Value = serde_json::from_str(&std::fs::read_to_string(&saved).unwrap()).unwrap();
    for key in ["free_minutes", "focus_minutes", "schedule", "unplaced"] {
        assert_eq!(bare[key], today[key], "{key}: {bare}");
    }
    for other in ["2026-10-18", "2026-10-20"] {
        let plan = day.plan(other);
        assert_eq!(plan["free_minutes"], 510, "{other}: {plan}");
        assert_eq!(times(&plan["schedule"], "start")[0], "09:00");
        assert_eq!(plan["unplaced"], json!([]));
    }
}

#[test]
fn the_rest_of_today_starts_at_the_next_full_minute() {
    let mut day = Day::new("day-minute");
    day.clock("15:00:01");
    day.tasks(&[("Short task", 3, 1.0)]);
    let plan = day.plan(MONDAY);
    assert_eq!(plan["free_minutes"], 149, "{plan}");
    assert_eq!(times(&plan["schedule"], "start"), ["15:01"]);
}

#[test]
fn an_untimed_inbox_accept_leaves_the_calibration_unchanged() {
    let day = Day::new("day-untimed");
    day.tasks(&[("Measured task", 3, 1.0); 6]);
    for (id, hours) in [("t001", "1.5"), ("t002", "1.8"), ("t003", "2.0")] {
        day.run(&["work", "done", id, hours]);
    }
    let metrics = day.home.data.join("metrics.jsonl");
    let measured = std::fs::read_to_string(&metrics).unwrap();
    let ratios: Vec<_> = measured
        .lines()
        .map(|line| {
            serde_json::from_str::<Value>(line).unwrap()["value"]
                .as_f64()
                .unwrap()
        })
        .collect();
    assert_eq!(ratios, [1.5, 1.8, 2.0]);
    assert_eq!(day.plan(MONDAY)["calibration"], 1.8);
    let items: Vec<Value> = ["t004", "t005", "t006"]
        .iter()
        .map(|task| {
            json!({"id": format!("untimed-{task}"), "type": "proposal", "kind": "task-done",
                   "status": "open", "data": {"task": task}})
        })
        .collect();
    day.put("day/inbox.json", &json!({ "items": items }).to_string());
    for task in ["t004", "t005", "t006"] {
        day.run(&["day", "accept", &format!("untimed-{task}")]);
    }
    assert_eq!(std::fs::read_to_string(&metrics).unwrap(), measured);
    assert_eq!(day.plan(MONDAY)["calibration"], 1.8);
    let tasks = day.home.data.join("work/tasks.yaml");
    let tasks = careerbrew_setup::value::yaml_read(&std::fs::read_to_string(tasks).unwrap());
    let tasks = tasks.unwrap();
    let inbox: Value = serde_json::from_str(
        &std::fs::read_to_string(day.home.data.join("day/inbox.json")).unwrap(),
    )
    .unwrap();
    for id in ["t004", "t005", "t006"] {
        let item = inbox["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == format!("untimed-{id}"))
            .unwrap();
        assert_eq!(item["status"], "accepted");
        let task = tasks["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == id)
            .unwrap();
        assert_eq!(task["status"], "done", "{task}");
        assert!(
            task["done_at"].as_str().is_some_and(|at| !at.is_empty())
                && task.get("actual_h").is_none(),
            "{task}"
        );
    }
}

#[test]
fn a_plan_avoids_meetings_scales_estimates_and_carries_open_tasks_over() {
    let mut day = Day::new("day-blocks");
    day.calendars();
    day.tasks(&[
        ("write design doc", 3, 2.0),
        ("fix flaky test", 3, 1.0),
        ("huge migration", 5, 9.0),
    ]);
    day.put(
        "metrics.jsonl",
        "{\"metric\": \"estimate_ratio\", \"value\": 1.5, \"at\": \"2026-10-10\"}\n",
    );
    let plan = day.plan(MONDAY);
    assert_eq!(plan["calibration"], 1.5, "{plan}");
    assert_eq!(
        field(&plan["meetings"], "title"),
        ["Team standup", "1:1 with manager", "Design review"]
    );
    assert!(
        plan["unplaced"]
            .as_array()
            .unwrap()
            .contains(&json!("t003")),
        "{plan}"
    );
    let starts = times(&plan["schedule"], "start");
    let early = plan["schedule"]
        .as_array()
        .unwrap()
        .iter()
        .zip(&starts)
        .any(|(block, start)| {
            start.as_str() < "13:00" && (block["task"] == "t001" || block["task"] == "t002")
        });
    assert!(early, "{plan}");
    let meetings = plan["meetings"].as_array().unwrap();
    assert!(!plan["schedule"].as_array().unwrap().is_empty());
    for block in plan["schedule"].as_array().unwrap() {
        for meeting in meetings {
            let before = block["end"].as_str() <= meeting["start"].as_str();
            let after = block["start"].as_str() >= meeting["end"].as_str();
            assert!(before || after, "{block} {meeting}");
        }
    }
    let next = day.plan("2026-10-20");
    assert_eq!(next["schedule"][0]["carry_over"], true, "{next}");
}

#[test]
fn the_next_step_follows_the_meetings_and_the_work_hours() {
    let mut day = Day::new("day-next");
    day.calendars();
    day.tasks(&[("fix flaky test", 3, 0.5)]);
    day.plan(MONDAY);
    for (time, want) in [
        ("09:22", "next: Meeting in 8 min"),
        ("09:35", "next: You are in a meeting."),
        ("10:00", "next: Work on t001 now"),
        ("18:30", "next: Work hours are over."),
    ] {
        day.clock(time);
        let said = day.run(&["day", "next"]);
        assert!(said.starts_with(want), "{time}: {said}");
        assert_eq!(said.contains("why: "), time == "10:00", "{said}");
    }
}

const ASK_AT: &str = "2026-10-19T15:00:00-04:00";
const URL: &str = "https://example.com/next-step/";

fn row(id: &str, kind: &str) -> Value {
    json!({"id": id, "kind": kind, "at": ASK_AT, "title": format!("Synthetic next step {id}"),
           "url": format!("{URL}{id}"), "to_me": true})
}

/// A home at 17:16, 14 minutes before the end of work, with these feed rows.
fn feed(id: &'static str, rows: &[Value]) -> Day {
    let mut day = Day::new(id);
    day.clock("17:16");
    // One event a line, outside the data folder.
    let file = day.home.home.join("rows.jsonl");
    let lines: String = rows.iter().map(|row| format!("{row}\n")).collect();
    std::fs::write(&file, lines).unwrap();
    day.run(&["work", "feed", "add", file.to_str().unwrap()]);
    day
}

fn owner(day: &mut Day) -> String {
    with_env(&mut day.home, "CAREERBREW_NATIVE_STDOUT_TTY", "1");
    day.run(&["day", "next"])
}

fn nothing_fits(minutes: u32) -> String {
    format!("next: {minutes} min free and nothing fits: review a PR or clear your inbox.\n")
}

#[test]
fn the_oldest_open_ask_is_the_next_step_in_either_order() {
    let ask = row("ask-a", "dm");
    let mut review = row("review", "review");
    review["at"] = "2026-10-19T15:01:00-04:00".into();
    let other = row("ask-b", "dm");
    for (rows, want) in [
        (
            vec![ask.clone()],
            "next: Read and respond to this ask (5 min). — Synthetic next step ask-a\n",
        ),
        (
            vec![review.clone()],
            "next: Start reviewing this request (10 min). — Synthetic next step review\n",
        ),
        (
            vec![other.clone(), ask.clone(), review.clone()],
            "next: Read and respond to this ask (5 min). — Synthetic next step ask-a\n",
        ),
        (
            vec![review, ask, other],
            "next: Read and respond to this ask (5 min). — Synthetic next step ask-a\n",
        ),
    ] {
        let mut day = feed("day-ask", &rows);
        assert_eq!(owner(&mut day), want);
        // `work feed add` sorts its input, so reverse the saved rows too.
        let saved = day.home.data.join("work/feed/events.jsonl");
        let text = std::fs::read_to_string(&saved).unwrap();
        let reversed: String = text.lines().rev().map(|line| format!("{line}\n")).collect();
        std::fs::write(&saved, reversed).unwrap();
        assert_eq!(owner(&mut day), want);
    }
}

#[test]
fn a_piped_run_gives_the_instruction_without_the_title_or_link() {
    let day = feed("day-piped", &[row("cli", "dm")]);
    let said = day.run(&["day", "next"]);
    assert_eq!(said, "next: Read and respond to this ask (5 min).\n");
    assert!(!day.home.data.join("day/suggestions.jsonl").exists());
}

#[test]
fn answered_done_and_personal_asks_are_not_offered() {
    let thread = |mut row: Value| {
        row["thread"] = "synthetic-thread".into();
        row
    };
    let mut reply = thread(row("reply", "message"));
    reply["actor"] = "me".into();
    reply["to_me"] = false.into();
    reply["at"] = "2026-10-19T15:01:00-04:00".into();
    let mut open = row("open", "dm");
    open["at"] = "2026-10-19T15:10:00-04:00".into();
    let mut day = feed(
        "day-closed",
        &[
            thread(row("answered", "dm")),
            reply,
            row("marked", "dm"),
            row("personal", "dm"),
            open,
        ],
    );
    day.run(&["work", "feed", "mark", "marked", "done"]);
    day.run(&["work", "feed", "mark", "personal", "personal"]);
    let said = owner(&mut day);
    assert!(said.ends_with("— Synthetic next step open\n"), "{said}");
}

#[test]
fn an_ask_with_an_unsafe_missing_or_odd_link_or_time_is_not_offered() {
    let ids = ["unsafe", "credentials", "no-link", "malformed"];
    let mut day = feed("day-invalid", &ids.map(|id| row(id, "dm")));
    // `work feed add` checks a row, so change the saved copies.
    let saved = day.home.data.join("work/feed/events.jsonl");
    let text = std::fs::read_to_string(&saved).unwrap();
    let changed: String = text
        .lines()
        .map(|line| {
            let mut row: Value = serde_json::from_str(line).unwrap();
            let title = row["title"].as_str().unwrap().to_owned();
            let (key, value) = match title.rsplit(' ').next().unwrap() {
                "unsafe" => ("url", "javascript:void(0)"),
                "credentials" => ("url", "https://sample:sample@example.com/next-step/c"),
                "no-link" => ("url", ""),
                _ => ("at", "invalid-timestamp"),
            };
            row[key] = value.into();
            format!("{row}\n")
        })
        .collect();
    assert_eq!(changed.lines().count(), 4, "{text}");
    std::fs::write(&saved, changed).unwrap();
    assert_eq!(owner(&mut day), nothing_fits(14));
}

#[test]
fn a_review_needs_ten_minutes_and_a_message_five() {
    for (kind, time, minutes, fits) in [
        ("review", "17:21", 9, false),
        ("review", "17:20", 10, true),
        ("dm", "17:26", 4, false),
        ("dm", "17:25", 5, true),
    ] {
        let mut day = feed("day-minutes", &[row(kind, kind)]);
        day.clock(time);
        let said = day.run(&["day", "next"]);
        if fits {
            assert!(said.ends_with(&format!("({minutes} min).\n")), "{said}");
        } else {
            assert_eq!(said, nothing_fits(minutes));
        }
    }
}

#[test]
fn a_meeting_the_end_of_day_a_task_and_shipped_work_come_before_an_ask() {
    let ask = {
        let mut ask = row("priority-ask", "dm");
        ask["at"] = "2026-10-19T08:00:00-04:00".into();
        ask
    };
    for (time, setup, want) in [
        ("09:35", "calendar", "next: You are in a meeting."),
        ("09:22", "calendar", "next: Meeting in 8 min"),
        ("17:30", "", "next: Work hours are over."),
        ("09:00", "task", "next: Work on t001 now"),
        (
            "17:16",
            "shipped",
            "next: You shipped work today with no note yet",
        ),
    ] {
        let mut day = feed("day-priority", std::slice::from_ref(&ask));
        day.clock(time);
        match setup {
            "calendar" => day.calendars(),
            "task" => day.tasks(&[("Synthetic fitting task", 3, 0.5)]),
            "shipped" => day.put(
                &format!("day/{MONDAY}.jsonl"),
                "{\"id\": \"pr:1\", \"at\": \"2026-10-19T17:00:00-04:00\", \"kind\": \"pr\", \"title\": \"Synthetic shipped work\"}\n",
            ),
            _ => {}
        }
        let said = day.run(&["day", "next"]);
        assert!(said.starts_with(want), "{time} {setup}: {said}");
    }
}

/// An open prep gate comes before an ask that would fit.
#[test]
fn an_open_prep_gate_is_the_next_step_before_an_ask() {
    let mut ask = row("priority-ask", "dm");
    ask["at"] = "2026-10-19T08:00:00-04:00".into();
    let mut day = feed("day-gate", &[ask]);
    day.stamp("2026-11-03T09:00");
    day.run(&[
        "work",
        "project",
        "add",
        "demo",
        "--kind",
        "prep",
        "--event-on",
        // On the event day a gate needs the start time.
        "2026-11-03T16:00",
    ]);
    let said = day.run(&["day", "next"]);
    assert!(
        said.starts_with("next: Close this prep gate now ("),
        "{said}"
    );
    assert!(!said.contains("ask"), "{said}");
    let saved = day.home.data.join("day/plan-2026-11-03.json");
    let plan: Value = serde_json::from_str(&std::fs::read_to_string(saved).unwrap()).unwrap();
    assert_eq!(plan["schedule"][0]["task"], "gate:demo:tool", "{plan}");
}

/// One manual turn counts a new work note, and the next turn counts none.
#[test]
fn a_manual_watch_turn_counts_a_new_work_note_once() {
    let day = Day::new("day-watch-once");
    day.run(&[
        "work",
        "note",
        "shipped the synthetic export",
        "--tags",
        "delivery",
    ]);
    let first = day.run(&["day", "watch", "once"]);
    assert!(first.starts_with("cycle: 1 new result(s), "), "{first}");
    let file = day.home.data.join("day/2026-10-19.jsonl");
    let saved = std::fs::read_to_string(&file).unwrap();
    let rows: Vec<Value> = saved
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["kind"], "note");
    assert_eq!(rows[0]["title"], "shipped the synthetic export");
    let status = day.run(&["day", "watch", "status"]);
    assert!(status.contains("state: off"), "{status}");
    assert!(status.contains("today: note=1"), "{status}");
    let second = day.run(&["day", "watch", "once"]);
    assert!(second.starts_with("cycle: 0 new result(s), "), "{second}");
    assert_eq!(std::fs::read_to_string(file).unwrap(), saved);
    let cursors = std::fs::read_to_string(day.home.data.join("day/cursors.json")).unwrap();
    let cursors: Value = serde_json::from_str(&cursors).unwrap();
    for source in ["evidence", "calendar"] {
        assert!(!cursors[source].is_null(), "{source}: {cursors}");
    }
}

#[test]
fn the_plan_and_prep_gate_notices_are_private_and_run_once() {
    const EMPLOYER: &str = "PrivateProfileCanary";
    const TITLE: &str = "SecretTitle";
    if let Ok(pass) = std::env::var("PREP_NOTICE_PASS") {
        let notices = std::cell::RefCell::new(Vec::new());
        let code = careerbrew_cli::steps::rust28a::watch_turn_with_notifier(&|args| {
            notices.borrow_mut().push(args.last()?.clone());
            Some(())
        });
        assert_eq!(code, 0);
        let messages = notices.into_inner();
        if pass == "first" {
            assert_eq!(messages.len(), 2, "{messages:?}");
            assert!(
                messages[0].starts_with("Today's plan is ready: "),
                "{messages:?}"
            );
            assert_eq!(
                messages[1],
                "Next: close the open prep gate in today's plan."
            );
            for message in &messages {
                for private in [EMPLOYER, TITLE, "demo"] {
                    assert!(!message.contains(private), "private text in watcher notice");
                }
            }
        } else {
            assert!(messages.is_empty(), "{messages:?}");
        }
        return;
    }
    let mut day = Day::new("prep-notices");
    day.stamp("2026-11-02T09:00");
    day.put("profile.yaml", &format!("employer: {EMPLOYER}\n"));
    day.tasks(&[(&format!("{TITLE} {EMPLOYER}"), 1, 1.0)]);
    day.put("day/watch.json", r#"{"state":"on"}"#);
    day.run(&[
        "work",
        "project",
        "add",
        "demo",
        "--kind",
        "prep",
        "--event-on",
        "2026-11-03",
    ]);
    for pass in ["first", "repeat"] {
        let mut child = Command::new(std::env::current_exe().unwrap());
        base(&mut child, &day.home);
        let out = child
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env("PREP_NOTICE_PASS", pass)
            .env("CAREERBREW_NOTIFY", "on")
            .env("CAREERBREW_NATIVE_PYTHON", "off")
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    let saved = std::fs::read_to_string(day.home.data.join("day/suggestions.jsonl")).unwrap();
    let row: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(row["kind"], "gate");
    assert_eq!(row["task"], "gate:demo:tool");
}

/// A feed ask stays on the next-step screen and out of watcher suggestions.
#[test]
fn a_watch_turn_suggests_nothing_for_a_feed_ask() {
    // The watcher installs signal handlers, so run each turn in its own process.
    if let Some(expected) = std::env::var_os("EXPECTED_SUGGESTIONS") {
        let calls = std::cell::Cell::new(0);
        let code = careerbrew_cli::steps::rust28a::watch_turn_with_notifier(&|_| {
            calls.set(calls.get() + 1);
            Some(())
        });
        assert_eq!(code, 0);
        assert_eq!(calls.get().to_string(), expected.to_str().unwrap());
        return;
    }
    let mut day = feed("day-watch-ask", &[row("cli", "dm")]);
    day.home.env.retain(|(name, _)| name != "CAREERBREW_NOTIFY");
    with_env(&mut day.home, "CAREERBREW_NOTIFY", "on");
    day.tasks(&[]);
    day.put(
        "day/watch.json",
        r#"{"state":"on","last_plan_day":"2026-10-19","last_suggestion":"task:previous"}"#,
    );
    let said = day.run(&["day", "next"]);
    assert_eq!(said, "next: Read and respond to this ask (5 min).\n");
    assert_eq!(
        owner(&mut day),
        "next: Read and respond to this ask (5 min). — Synthetic next step cli\n"
    );
    let turn = |expected: &str| {
        let mut child = Command::new(std::env::current_exe().unwrap());
        base(&mut child, &day.home);
        use wait_timeout::ChildExt;
        let mut watcher = child
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env("EXPECTED_SUGGESTIONS", expected)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        if watcher
            .wait_timeout(std::time::Duration::from_secs(30))
            .unwrap()
            .is_none()
        {
            let _ = watcher.kill();
        }
        let out = watcher.wait_with_output().unwrap();
        let log = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{log}");
        assert!(
            !log.contains("step failed") && !log.contains("Python"),
            "{log}"
        );
        let state: Value =
            serde_json::from_slice(&std::fs::read(day.home.data.join("day/watch.json")).unwrap())
                .unwrap();
        assert!(state["last_cycle"].is_object());
        state
    };
    let state = turn("0");
    assert_eq!(state["last_suggestion"], "task:previous");
    assert!(day
        .run(&["day", "next"])
        .contains("Synthetic next step cli"));
    let suggestions = day.home.data.join("day/suggestions.jsonl");
    if suggestions.try_exists().unwrap() {
        assert!(std::fs::read(suggestions).unwrap().is_empty());
    }
    // A shipped change in the same home must reach the callback on Linux too.
    day.put(&format!("day/{MONDAY}.jsonl"),
        "{\"id\":\"pr:1\",\"at\":\"2026-10-19T17:00:00-04:00\",\"kind\":\"pr\",\"title\":\"Synthetic shipped work\"}\n");
    assert_eq!(turn("1")["last_suggestion"], "log:");
}

const SUBJECT: &str = "Zebraquartz technical interview invitation";
const SENDER: &str = "private-sender@example.invalid";
const MAIL_NOTICE: &str =
    "1 new interview email(s). Log each stage with: careerbrew jobs log <company> <tier> <stage>";

fn graph_message(provider_id: &str) -> Value {
    json!({
        "id": provider_id, "internetMessageId": "shared-interview",
        "subject": SUBJECT, "receivedDateTime": "2026-10-19T12:30:00Z",
        "from": {"emailAddress": {"address": SENDER}}
    })
}

fn graph_reply(message: &Value) -> (u16, Vec<u8>) {
    (200, json!({"value":[message]}).to_string().into_bytes())
}

fn mail_watcher(id: &'static str, accounts: &[(String, &str)]) -> Day {
    let mut day = Day::new(id);
    with_env(&mut day.home, "TEST_MAIL_TOKEN", "synthetic-dev-token");
    day.put("day/watch.json", r#"{"state":"on"}"#);
    let accounts: Vec<Value> = accounts
        .iter()
        .enumerate()
        .map(|(index, (api, machine))| {
            json!({"kind":"graph", "name":format!("mailbox-{index}"), "api":api,
                "machine":machine, "token":"env:TEST_MAIL_TOKEN"})
        })
        .collect();
    day.put("mail.yaml", &json!({"accounts":accounts}).to_string());
    day
}

fn mail_notices(day: &Day) -> Vec<String> {
    use std::process::Stdio;
    use std::time::Duration;
    use wait_timeout::ChildExt;
    let mut command = Command::new(std::env::current_exe().unwrap());
    base(&mut command, &day.home);
    let mut child = command
        .args(["--exact", "capture_mail_watcher_turn", "--nocapture"])
        .env("WATCH_MAIL_CHILD", "1")
        .env("CAREERBREW_NOTIFY", "on")
        .env("CAREERBREW_NATIVE_PYTHON", "off")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    if child
        .wait_timeout(Duration::from_secs(60))
        .unwrap()
        .is_none()
    {
        child.kill().unwrap();
        let out = child.wait_with_output().unwrap();
        panic!("native mail turn timed out: {out:?}");
    }
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(stdout.contains("NATIVE_MAIL_TURN_DONE"), "{stdout}");
    stdout
        .lines()
        .filter_map(|line| line.strip_prefix("MAIL_NOTICE="))
        .map(str::to_owned)
        .collect()
}

#[test]
fn capture_mail_watcher_turn() {
    if std::env::var_os("WATCH_MAIL_CHILD").is_none() {
        return;
    }
    let code = careerbrew_cli::steps::rust28a::watch_turn_with_notifier(&|args| {
        let message = args.last()?;
        assert!(!message.contains(SUBJECT) && !message.contains(SENDER));
        assert!(!message.contains("Zebraquartz") && !message.contains("example.invalid"));
        if message.contains("interview email") {
            println!("\nMAIL_NOTICE={message}");
        }
        Some(())
    });
    assert_eq!(code, 0);
    println!("NATIVE_MAIL_TURN_DONE");
}

fn saved_mail_rows(day: &Day, path: &str) -> Vec<Value> {
    let path = day.home.data.join(path);
    match std::fs::read_to_string(&path) {
        Ok(text) => text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(error) => panic!("{}: {error}", path.display()),
    }
}

fn mail_checkpoint(day: &Day) -> Value {
    let text = std::fs::read_to_string(day.home.data.join("day/cursors.json")).unwrap();
    let cursors: Value = serde_json::from_str(&text).unwrap();
    cursors["mail"].clone()
}

/// Mail throttling uses wall time. Move only its last attempt back to
/// model an elapsed interval without changing the last successful window.
fn mail_attempt_is_due(day: &Day) {
    let text = std::fs::read_to_string(day.home.data.join("day/cursors.json")).unwrap();
    let mut cursors: Value = serde_json::from_str(&text).unwrap();
    let earlier = chrono::Local::now().naive_local() - chrono::Duration::minutes(16);
    cursors["mail"]["at"] = earlier.format("%Y-%m-%dT%H:%M:%S").to_string().into();
    day.put("day/cursors.json", &cursors.to_string());
}

#[test]
fn the_watcher_notifies_once_for_an_interview_in_two_mailboxes() {
    use careerbrew_voice::http::Fixture;
    let first = Fixture::start(vec![graph_reply(&graph_message("first-copy")); 3]).unwrap();
    let second = Fixture::start(vec![graph_reply(&graph_message("second-copy")); 3]).unwrap();
    let mut day = mail_watcher(
        "duplicate-watch-mail",
        &[(first.url(), "any"), (second.url(), "any")],
    );
    assert_eq!(mail_notices(&day), [MAIL_NOTICE]);
    assert_eq!(first.seen().len(), 1);
    assert_eq!(second.seen().len(), 1);
    let inbox = saved_mail_rows(&day, "jobs/inbox.jsonl");
    assert_eq!(inbox.len(), 1, "{inbox:?}");
    assert_eq!(inbox[0]["id"], "shared-interview");
    assert_eq!(inbox[0]["subject"], SUBJECT);
    assert_eq!(inbox[0]["sender_domain"], "example.invalid");
    let first_day = saved_mail_rows(&day, "day/2026-10-19.jsonl");
    let row: Vec<_> = first_day
        .iter()
        .filter(|r| r["kind"] == "mail-interview")
        .collect();
    assert_eq!(row.len(), 1, "{first_day:?}");
    assert_eq!(row[0]["title"], SUBJECT);

    day.clock("09:10");
    assert!(mail_notices(&day).is_empty());
    assert_eq!(first.seen().len(), 1);
    assert_eq!(second.seen().len(), 1);

    day.stamp("2026-10-20T09:00");
    mail_attempt_is_due(&day);
    assert!(mail_notices(&day).is_empty());
    assert_eq!(first.seen().len(), 2);
    assert_eq!(second.seen().len(), 2);
    assert!(saved_mail_rows(&day, "day/2026-10-20.jsonl")
        .iter()
        .all(|r| r["kind"] != "mail-interview"));
    day.run(&["mail", "scan"]);
    assert_eq!(first.seen().len(), 3);
    assert_eq!(second.seen().len(), 3);
    assert_eq!(saved_mail_rows(&day, "jobs/inbox.jsonl"), inbox);
}

#[test]
fn the_corporate_watcher_polls_work_mail_and_leaves_the_job_inbox_empty() {
    use careerbrew_voice::http::Fixture;
    let work = Fixture::start(vec![graph_reply(&graph_message("work-copy"))]).unwrap();
    let personal = Fixture::start(vec![graph_reply(&graph_message("personal-copy"))]).unwrap();
    let day = mail_watcher(
        "corporate-watch-mail",
        &[(work.url(), "corporate"), (personal.url(), "personal")],
    );
    day.put("machine.yaml", "role: corporate\n");
    assert!(mail_notices(&day).is_empty());
    assert_eq!(work.seen().len(), 1);
    assert!(personal.seen().is_empty());
    assert_eq!(mail_checkpoint(&day)["ok"], true);
    assert!(!day.home.data.join("jobs").exists());
    assert!(saved_mail_rows(&day, "day/2026-10-19.jsonl")
        .iter()
        .all(|row| row["kind"] != "mail-interview"));
}

fn a_partial_mail_scan_then_recovery(day: &mut Day) {
    let earlier = chrono::Local::now().naive_local() - chrono::Duration::days(2);
    let last_good = earlier.format("%Y-%m-%dT%H:%M:%S").to_string();
    day.put(
        "day/cursors.json",
        &json!({"mail":{"at":last_good,"last_good":last_good,"ok":true}}).to_string(),
    );

    assert_eq!(mail_notices(day), [MAIL_NOTICE]);
    let partial = mail_checkpoint(day);
    assert_eq!(partial["ok"], false);
    assert_eq!(partial["error"], "RuntimeError");
    assert_eq!(partial["last_good"], last_good);
    let inbox = saved_mail_rows(day, "jobs/inbox.jsonl");
    assert_eq!(inbox.len(), 1, "{inbox:?}");
    assert_eq!(inbox[0]["id"], "shared-interview");
    assert_eq!(inbox[0]["subject"], SUBJECT);
    let results = saved_mail_rows(day, "day/2026-10-19.jsonl");
    assert_eq!(results.len(), 1, "{results:?}");
    assert_eq!(results[0]["kind"], "mail-interview");
    assert_eq!(results[0]["title"], SUBJECT);

    assert!(mail_notices(day).is_empty());
    assert_eq!(mail_checkpoint(day), partial);

    day.clock("09:16");
    mail_attempt_is_due(day);
    assert!(mail_notices(day).is_empty());
    assert_eq!(saved_mail_rows(day, "jobs/inbox.jsonl"), inbox);
    assert_eq!(saved_mail_rows(day, "day/2026-10-19.jsonl"), results);
    let recovered = mail_checkpoint(day);
    assert_eq!(recovered["ok"], true);
    assert!(recovered.get("error").is_none(), "{recovered}");
    let saved = recovered["last_good"].as_str().unwrap();
    assert!(saved > last_good.as_str(), "{recovered}");
    assert!(saved <= recovered["at"].as_str().unwrap(), "{recovered}");
}

#[test]
fn the_watcher_keeps_an_interview_when_another_mail_account_fails() {
    use careerbrew_voice::http::Fixture;
    let message = graph_message("same-copy");
    let healthy = Fixture::start(vec![graph_reply(&message); 2]).unwrap();
    let failed = Fixture::start(vec![
        (401, b"{}".to_vec()),
        (200, br#"{"value":[]}"#.to_vec()),
    ])
    .unwrap();
    let mut day = mail_watcher(
        "retry-failed-mail-account",
        &[(healthy.url(), "any"), (failed.url(), "any")],
    );
    a_partial_mail_scan_then_recovery(&mut day);
    for server in [&healthy, &failed] {
        let seen = server.seen();
        assert_eq!(seen.len(), 2, "{seen:?}");
        assert!(seen[0].path.contains("2026-10-16T13:00:00Z"), "{seen:?}");
        assert!(seen[1].path.contains("2026-10-16T13:16:00Z"), "{seen:?}");
    }
}

#[test]
fn the_watcher_keeps_an_interview_when_mail_paging_is_cut_off() {
    use careerbrew_voice::http::{Fixture, Reply};
    let message = graph_message("same-copy");
    let cut_page = |value: Value| {
        let body = json!({
            "value":value, "@odata.nextLink":"http://127.0.0.1:{port}/next"
        });
        Reply::Raw(format!("HTTP/1.0 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{body}").into_bytes())
    };
    let server = Fixture::start(vec![
        cut_page(json!([message])),
        cut_page(json!([])),
        cut_page(json!([])),
        cut_page(json!([])),
        cut_page(json!([])),
        Reply::from(graph_reply(&message)),
    ])
    .unwrap();
    let mut day = mail_watcher("retry-cut-off-mail", &[(server.url(), "any")]);
    a_partial_mail_scan_then_recovery(&mut day);

    let seen = server.seen();
    assert_eq!(seen.len(), 6, "{seen:?}");
    assert!(seen[0].path.contains("2026-10-16T13:00:00Z"), "{seen:?}");
    assert!(seen[5].path.contains("2026-10-16T13:16:00Z"), "{seen:?}");
    assert!(
        seen[1..5].iter().all(|request| request.path == "/next"),
        "{seen:?}"
    );
}
