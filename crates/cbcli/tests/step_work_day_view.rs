//! Issues #1 and #2: the saved work day has a schema version, a step can be
//! skipped with its reason, and the Work day view keeps one section order.
//! Synthetic data only.
mod port_home;
use port_home::{column, Home};
use serde_json::{json, Value};

const NINE: &str = "2026-10-28T09:00:00+00:00";
const TEN: &str = "2026-10-28T10:00:00+00:00";
const FILE: &str = "day/work-2026-10-28.json";

fn home() -> Home {
    Home::new(&[(
        "settings.yaml",
        "timezone: Etc/UTC\nwork_steps: [/standup, /deploy]\n",
    )])
}

fn saved(home: &Home) -> Value {
    serde_json::from_str(&home.read(FILE)).unwrap()
}

fn step<'a>(report: &'a Value, name: &str) -> &'a Value {
    let steps = report["steps"].as_array().unwrap();
    steps.iter().find(|step| step["step"] == name).unwrap()
}

fn view(home: &Home, now: &str) -> Value {
    let (status, body) = home.get(now, "/api/workday").expect("answered natively");
    assert_eq!(status, 200, "{body}");
    body
}

#[test]
fn a_skipped_step_needs_its_reason_and_the_file_has_its_version() {
    let home = home();
    for args in [
        &["day", "update", "/deploy", "--skip", " "][..],
        &[
            "day", "update", "/deploy", "--skip", "x", "--status", "done",
        ],
    ] {
        let (code, out, err) = home.run(NINE, args);
        assert_ne!(code, 0, "{out}{err}");
        assert!(out.contains("--skip"), "{out}{err}");
    }
    home.ok(
        NINE,
        &["day", "update", "/deploy", "--skip", "release freeze"],
    );
    let document = saved(&home);
    assert_eq!(document["version"], json!(1));
    assert_eq!(document["updated_at"], json!(NINE));
    let report = view(&home, NINE);
    // The planned steps in plan order, the untouched ones waiting.
    assert_eq!(
        column(&report["steps"], "step"),
        ["/careerbrew", "/standup", "/deploy"]
    );
    assert_eq!(
        column(&report["steps"], "status"),
        ["waiting", "waiting", "skipped"]
    );
    assert_eq!(step(&report, "/deploy")["summary"], json!("release freeze"));
    assert_eq!(report["needs_you"], json!([]));
}

#[test]
fn the_view_has_one_section_order_and_old_runs_turn_stale() {
    let home = home();
    home.ok(NINE, &["day", "update", "/standup", "--status", "running"]);
    let report = view(&home, NINE);
    assert_eq!(
        column(&report["sections"], "id"),
        [
            "needs_you",
            "goals",
            "commitments",
            "projects",
            "steps",
            "updates"
        ]
    );
    assert_eq!(step(&report, "/standup")["status"], json!("running"));
    assert_eq!(report["stale_after_minutes"], json!(30));
    // Look again when the run turns stale, then at midnight.
    assert_eq!(report["refresh_in_seconds"], json!(30 * 60 + 1));
    let later = view(&home, TEN);
    assert_eq!(step(&later, "/standup")["status"], json!("stale"));
    assert_eq!(later["refresh_in_seconds"], json!(14 * 60 * 60 + 1));
}

// Intentional difference from Python (#3273): a failed plan cannot authorize saved rows.
#[test]
fn failed_plan_hides_unchecked_steps_and_questions() {
    let home = home();
    block(&home, NINE, "synthetic question");
    for settings in ["work_steps: invalid", "work_steps: ["] {
        home.write("settings.yaml", settings);
        let report = view(&home, TEN);
        assert_eq!(report["steps"], json!([]));
        assert_eq!(report["needs_you"], json!([]));
        for i in [0usize, 4] {
            assert!(report["sections"][i]["warning"]
                .as_str()
                .unwrap()
                .contains("Saved steps and questions are hidden"));
        }
        assert!(!report.to_string().contains("synthetic question"));
    }
}

#[test]
fn unavailable_drafts_and_project_links_warn_only_in_affected_sections() {
    let home = home();
    let clean = view(&home, NINE);
    assert!(!clean.to_string().contains("warning"));
    home.write("work/projects.yaml", "projects:\n");
    assert_eq!(view(&home, NINE)["sections"], clean["sections"]);
    home.write("drafts", "not a directory");
    home.write("work/projects.yaml", "projects: [");
    let report = view(&home, TEN);
    for i in [0usize, 2, 3] {
        assert!(report["sections"][i]["warning"].is_string());
    }
    let warning = report["sections"][0]["warning"].as_str().unwrap();
    assert!(warning.contains("careerbrew work session list"));
    assert!(warning.contains("repair"));
    assert_eq!(report["steps"], clean["steps"]);
}

#[test]
fn a_blocked_step_needs_you_once() {
    let home = home();
    let ask = "approve the draft";
    home.ok(
        NINE,
        &[
            "day",
            "update",
            "/deploy",
            "--status",
            "blocked",
            "--needs-you",
            ask,
        ],
    );
    let report = view(&home, NINE);
    assert_eq!(column(&report["needs_you"], "text"), [ask]);
}

// Intentional differences from Python. Recreate the exact write boundaries
// without depending on process scheduling or changing any recorded answers.
fn block(home: &Home, now: &str, ask: &str) {
    home.ok(
        now,
        &[
            "day",
            "update",
            "/deploy",
            "--status",
            "blocked",
            "--needs-you",
            ask,
        ],
    );
}

#[test]
fn an_interrupted_replacement_shows_the_current_question() {
    use careerbrew_workday::status;
    let home = home();
    block(&home, NINE, "Approve release?");
    home.front(TEN);
    let ask = "Choose rollback time?";
    // Stop after the row commit, before the caller can publish the question.
    status::update(
        &home.data,
        "/deploy",
        &["/deploy".into()],
        &status::Update {
            status: Some("blocked".into()),
            needs_you: Some(ask.into()),
            ..Default::default()
        },
        "2026-10-28".parse().unwrap(),
    )
    .unwrap();
    assert_eq!(column(&saved(&home)["questions"], "text"), [ask]);
    assert_eq!(column(&view(&home, TEN)["needs_you"], "text"), [ask]);
}

#[test]
fn clearing_the_ask_closes_it_at_the_row_commit() {
    use careerbrew_workday::status;
    let home = home();
    block(&home, NINE, "Approve release?");
    home.front(TEN);
    status::update(
        &home.data,
        "/deploy",
        &["/deploy".into()],
        &status::Update {
            status: Some("done".into()),
            needs_you: Some(String::new()),
            ..Default::default()
        },
        "2026-10-28".parse().unwrap(),
    )
    .unwrap();
    let document = saved(&home);
    assert!(!document["questions"][0]["closed"]
        .as_str()
        .unwrap()
        .is_empty());
    assert_eq!(view(&home, TEN)["needs_you"], json!([]));
}

#[test]
fn reruns_keep_the_last_finished_result_until_the_next_finish() {
    let home = home();
    let update = |args: &[&str]| {
        home.ok(
            TEN,
            &[&["day", "update", "/deploy", "--status"][..], args].concat(),
        );
    };
    let history = || home.json(TEN, &["day", "history", "--days", "1", "--json"]);
    home.ok(NINE, &["day", "update", "/deploy", "--status", "running"]);
    update(&["done"]);
    update(&["running"]);
    assert_eq!(history()["days"][0]["done"], 1);
    assert_eq!(history()["steps"][0]["seconds"], 3600);
    update(&["failed", "--error-class", "tool"]);
    update(&["waiting"]);
    let report = history();
    assert_eq!(report["days"][0]["failed"], 1);
    assert_eq!(report["days"][0]["done"], 0);
}

#[test]
fn slow_flags_and_history_use_the_same_committed_times() {
    let home = home();
    home.write(
        "day/work-history.json",
        r#"{"days":{
        "2026-10-25":{"/deploy":{"status":"done","seconds":10}},
        "2026-10-26":{"/deploy":{"status":"done","seconds":20}}
    }}"#,
    );
    // The third day committed before the index write.
    home.write(
        "day/work-2026-10-27.json",
        r#"{"rows":[{"step":"/deploy","status":"done","seconds":30}]}"#,
    );
    let history = home.json(TEN, &["day", "history", "--days", "4", "--json"]);
    assert_eq!(history["steps"][0]["median"], 20);
    home.front(TEN);
    let flags = careerbrew_workexec::timing::flags(
        &home.data,
        &[json!({"step":"/deploy","status":"done","seconds":50})],
        "2026-10-28".parse().unwrap(),
    )
    .unwrap();
    assert_eq!(flags["/deploy"]["median"], history["steps"][0]["median"]);
    assert_eq!(flags["/deploy"]["slow"], true);
}

#[test]
fn a_delayed_writer_cannot_replace_a_newer_question() {
    let home = home();
    block(&home, NINE, "Approve build A?");
    let older = saved(&home)["rows"][0].clone();
    let ask = "Approve build B?";
    block(&home, TEN, ask);
    home.front(TEN);
    careerbrew_workday::questions::from_row(
        &home.data,
        &older,
        "2026-10-28".parse().unwrap(),
        true,
    )
    .unwrap();
    assert_eq!(column(&saved(&home)["questions"], "text"), [ask]);
    assert_eq!(column(&view(&home, TEN)["needs_you"], "text"), [ask]);
}

#[test]
fn history_does_not_count_an_uncommitted_completion() {
    let home = home();
    home.ok(
        NINE,
        &["day", "update", "/careerbrew", "--status", "running"],
    );
    let running = home.read(FILE);
    home.ok(TEN, &["day", "update", "/careerbrew", "--status", "done"]);
    let history = || home.json(TEN, &["day", "history", "--days", "1", "--json"]);
    assert_eq!(history()["days"][0]["done"], 1);
    let done = home.read(FILE);
    // The history rename survived, but the day rename did not.
    home.write(FILE, &running);
    assert_eq!(history()["steps"], json!([]));
    // A stop after the day commit but before indexing must also be safe.
    home.write(FILE, &done);
    home.write("day/work-history.json", "{}");
    assert_eq!(history()["days"][0]["done"], 1);
}

#[test]
fn a_goal_line_keeps_character_201() {
    let home = home();
    home.ok(NINE, &["work", "project", "add", "search"]);
    home.ok(
        NINE,
        &["work", "project", "set", "search", "--goal", "Ship search"],
    );
    let line = "a".repeat(201);
    home.ok(
        NINE,
        &[
            "day",
            "update",
            "/deploy",
            "--goal",
            "Ship search",
            "--goal-line",
            &line,
        ],
    );
    assert_eq!(view(&home, NINE)["goal_lines"]["Ship search"], json!(line));
}

#[test]
fn an_unreadable_feed_does_not_prompt_a_second_send() {
    let home = home();
    let reply = home.base.join("reply.txt");
    std::fs::write(&reply, "I will look.").unwrap();
    home.ok(
        NINE,
        &[
            "draft",
            "replace",
            "https://example.com/thread",
            "--file",
            reply.to_str().unwrap(),
        ],
    );
    std::fs::create_dir_all(home.data.join("work/feed/events.jsonl")).unwrap();
    let report = view(&home, TEN);
    let row = &report["needs_you"][0];
    assert!(
        row["text"].as_str().unwrap().contains("not checked"),
        "{report}"
    );
    // The draft badge says "not sent".
    assert_ne!(row["draft"], true);
}

#[test]
fn the_first_goal_changes_the_live_version() {
    let home = home();
    let version = || home.get(NINE, "/api/changes").unwrap().1["version"].clone();
    let before = version();
    assert_eq!(version(), before);
    // Only the owner can run goals add-long-term. Supply its saved file.
    home.write(
        "goals.yaml",
        "long_term:\n- {id: lead, text: Lead a team}\nqueue: []\n",
    );
    assert_ne!(version(), before);
}

#[test]
fn a_file_without_a_version_loads_and_a_newer_one_is_refused() {
    let home = home();
    home.write(
        FILE,
        r#"{"day":"2026-10-28","rows":[{"step":"/standup","status":"done"}]}"#,
    );
    let report = view(&home, NINE);
    assert_eq!(report["version"], Value::Null);
    assert_eq!(step(&report, "/standup")["status"], json!("done"));

    home.write(FILE, r#"{"day":"2026-10-28","version":2,"rows":[]}"#);
    let (status, body) = home.get(NINE, "/api/workday").unwrap();
    assert_eq!(status, 500, "{body}");
    assert!(body["error"].as_str().unwrap().contains("schema version 2"));
    let (code, out, err) = home.run(NINE, &["day", "update", "/deploy", "--skip", "no"]);
    assert_ne!(code, 0);
    assert!(out.contains("update careerbrew"), "{out}{err}");
}

#[test]
fn a_clock_without_an_offset_reads_the_day_that_was_written() {
    let home = home();
    let nine = "2026-10-28T09:00";
    home.ok(nine, &["day", "update", "/standup", "--status", "done"]);
    let report = view(&home, nine);
    assert_eq!(report["day"], json!("2026-10-28"));
    assert_eq!(step(&report, "/standup")["status"], json!("done"));
}

#[test]
fn the_page_and_day_update_read_one_day_across_utc_midnight() {
    // At any moment one of these zones is on another date than UTC.
    for zone in ["Etc/GMT-14", "Etc/GMT+12"] {
        let home = Home::new(&[(
            "settings.yaml",
            &format!("timezone: {zone}\nwork_steps: [/deploy]\n"),
        )]);
        home.ok("", &["day", "update", "/deploy", "--skip", "freeze"]);
        let report = view(&home, "");
        assert_eq!(
            step(&report, "/deploy")["status"],
            json!("skipped"),
            "{zone}: {report}"
        );
    }
}

#[test]
fn a_closed_question_stays_closed() {
    let home = home();
    let ask = "approve the draft";
    let blocked = [
        "day",
        "update",
        "/deploy",
        "--status",
        "blocked",
        "--needs-you",
        ask,
    ];
    home.ok(NINE, &blocked);
    let ident = saved(&home)["questions"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    home.ok(NINE, &["day", "question", "close", &ident]);
    assert_eq!(view(&home, NINE)["needs_you"], json!([]));
    // A new block asks again.
    home.ok(NINE, &blocked);
    assert_eq!(column(&view(&home, NINE)["needs_you"], "text"), [ask]);
}

#[test]
fn an_older_skip_does_not_close_a_newer_question() {
    let home = home();
    home.ok(
        NINE,
        &[
            "day",
            "update",
            "/deploy",
            "--status",
            "blocked",
            "--needs-you",
            "approve the draft",
        ],
    );
    home.front(NINE);
    let older = json!({"step": "/deploy", "status": "skipped", "needs_you": ""});
    let day = "2026-10-28".parse().unwrap();
    careerbrew_workday::questions::from_row(&home.data, &older, day, false).unwrap();
    assert_eq!(saved(&home)["questions"][0]["closed"], json!(""));
    // The skip that is still the row closes it.
    home.ok(NINE, &["day", "update", "/deploy", "--skip", "freeze"]);
    assert_ne!(saved(&home)["questions"][0]["closed"], json!(""));
}

#[test]
fn a_skip_with_status_done_runs_no_verify() {
    let home = home();
    let marker = home.base.join("verified");
    home.write(
        "settings.yaml",
        &format!(
            "timezone: Etc/UTC\nwork_steps:\n  - step: /deploy\n    verify: /usr/bin/touch {}\n",
            marker.display()
        ),
    );
    let done = ["day", "update", "/deploy", "--status", "done"];
    let (code, out, err) = home.run(NINE, &[&done[..], &["--skip", "x"]].concat());
    assert_ne!(code, 0, "{out}{err}");
    assert!(!marker.exists(), "the verify ran: {out}{err}");
    home.ok(NINE, &done);
    assert!(marker.exists());
}

#[test]
fn a_wrap_move_stamps_the_file_and_refuses_a_newer_one() {
    let home = home();
    home.ok(NINE, &["day", "wrap", "--hold"]);
    assert_eq!(saved(&home)["version"], json!(1));
    assert_eq!(saved(&home)["updated_at"], json!(NINE));
    let newer = r#"{"day":"2026-10-28","version":2}"#;
    home.write(FILE, newer);
    let (code, out, err) = home.run(NINE, &["day", "wrap", "--hold"]);
    assert_ne!(code, 0, "{out}{err}");
    assert_eq!(home.read(FILE), newer);
}

/// Review leftover (#3053): the clock goes back an hour on 2026-11-01.
#[test]
fn the_view_looks_again_at_midnight_on_the_day_of_a_clock_change() {
    let home = Home::new(&[("settings.yaml", "timezone: America/Toronto\n")]);
    for (now, hours) in [
        ("2026-11-01T00:00:00-04:00", 25),
        ("2027-03-14T00:00:00-05:00", 23),
    ] {
        let report = view(&home, now);
        assert_eq!(
            report["refresh_in_seconds"],
            json!(hours * 60 * 60 + 1),
            "{now}"
        );
    }
}

#[test]
fn a_waiting_draft_needs_you_and_one_that_cannot_be_read_warns() {
    let home = home();
    home.write(
        "settings.yaml",
        "timezone: Etc/UTC\nwork_steps: [/deploy]\n",
    );
    home.write("sensitive-terms.txt", "zephyrcorp\n");
    let target = "https://example.com/zephyrcorp/thread";
    let reply = home.base.join("reply.txt");
    std::fs::write(&reply, "I will look.\n").unwrap();
    let reply = reply.to_str().unwrap();
    home.ok(NINE, &["draft", "replace", target, "--file", reply]);
    let report = view(&home, TEN);
    let rows = report["needs_you"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{report}");
    assert_eq!(rows[0]["draft"], json!(true));
    assert_eq!(rows[0]["age"], json!("1h"));
    assert!(!report.to_string().contains("zephyrcorp"), "{report}");
    // A sent draft leaves the page, and opening the page keeps its receipt.
    let receipts = || {
        std::fs::read_dir(home.data.join("drafts/waiting"))
            .unwrap()
            .map(|entry| {
                let path = entry.unwrap().path();
                (path.clone(), std::fs::read(path).unwrap())
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    let before = receipts();
    assert!(!before.is_empty());
    let sent = json!({"url": target, "actor": "me", "at": "2026-10-28T09:30:00+00:00"});
    home.write("work/feed/events.jsonl", &format!("{sent}\n"));
    assert_eq!(view(&home, TEN)["needs_you"], json!([]));
    assert_eq!(receipts(), before);
    home.write("work/feed/events.jsonl", "");
    home.write("drafts/waiting/broken.json", "not a receipt");
    let report = view(&home, TEN);
    let texts = column(&report["needs_you"], "text");
    assert!(texts[1].contains("could not be read"), "{texts:?}");
}

#[test]
fn a_goal_holds_its_projects_and_promises_and_one_status_line() {
    let home = home();
    for args in [
        &["work", "project", "add", "search"][..],
        &["work", "project", "add", "ranking", "--parent", "search"],
        &["work", "project", "add", "docs"],
        &[
            "work",
            "promise",
            "add",
            "Send the numbers",
            "--parent",
            "search",
        ],
        &["work", "project", "set", "search", "--goal", "Ship search"],
    ] {
        home.ok(NINE, args);
    }
    let line = |goal: &str, text: &str| {
        home.run(
            NINE,
            &[
                "day",
                "update",
                "/deploy",
                "--goal",
                goal,
                "--goal-line",
                text,
            ],
        )
    };
    let (code, out, _) = line("No such goal", "x");
    assert_ne!(code, 0);
    assert!(out.contains("no project is under this goal"), "{out}");
    let (code, out, err) = line("Ship search", "index  built");
    assert_eq!(code, 0, "{out}{err}");
    home.ok(NINE, &["day", "update", "/standup", "--status", "done"]);
    let report = view(&home, NINE);
    // The two projects and the promise under them.
    let goals = report["goal_of"].as_object().unwrap();
    assert_eq!(goals.len(), 3, "{report}");
    assert!(goals.values().all(|goal| goal == "Ship search"), "{report}");
    assert_eq!(goals["ranking"], json!("Ship search"));
    assert_eq!(report["goal_lines"], json!({"Ship search": "index built"}));
    // A refused update keeps the line that was there.
    let refused = [
        "day",
        "update",
        "/deploy",
        "--link",
        "invalid",
        "--goal",
        "Ship search",
        "--goal-line",
        "other",
    ];
    assert_ne!(home.run(NINE, &refused).0, 0);
    assert_eq!(
        view(&home, NINE)["goal_lines"],
        json!({"Ship search": "index built"})
    );
    // The goal line alone left the step as it was.
    assert_eq!(step(&report, "/deploy")["status"], json!("waiting"));
    assert_eq!(saved(&home)["version"], json!(1));
    line("Ship search", "");
    home.ok(
        NINE,
        &["work", "project", "set", "search", "--goal", "none"],
    );
    let report = view(&home, NINE);
    assert_eq!(report["goal_of"], json!({}));
    assert_eq!(report["goal_lines"], json!({}));
}

#[test]
fn a_goal_that_cannot_be_checked_runs_no_verify() {
    let home = home();
    let marker = home.base.join("verified");
    home.write(
        "settings.yaml",
        &format!(
            "timezone: Etc/UTC\nwork_steps:\n  - step: /deploy\n    verify: /usr/bin/touch {}\n",
            marker.display()
        ),
    );
    let done = [
        "day",
        "update",
        "/deploy",
        "--status",
        "done",
        "--goal",
        "Ship search",
        "--goal-line",
        "x",
    ];
    assert_ne!(home.run(NINE, &done).0, 0);
    home.write("work/projects.yaml", "projects: [\n");
    assert_ne!(home.run(NINE, &done).0, 0);
    assert!(!marker.exists());
}

#[test]
fn the_view_leaves_out_a_step_of_another_team() {
    let steps = "work_steps:\n  - step: /synth-a\n    teams: [team-a]\n  \
                 - step: /synth-b\n    teams: [team-b]\n";
    for (team, shown, left_out) in [
        ("selected_team: team-a\n", &["/synth-a"][..], "/synth-b"),
        ("", &[][..], "/synth-a"),
    ] {
        let home = Home::new(&[(
            "settings.yaml",
            &format!("timezone: Etc/UTC\n{team}{steps}"),
        )]);
        let report = view(&home, NINE);
        let names = column(&report["steps"], "step");
        for name in shown {
            assert!(names.contains(name), "{names:?}");
        }
        assert!(!names.contains(&left_out), "{names:?}");
    }
}

#[test]
fn a_team_switch_hides_the_saved_rows_and_asks_of_the_other_team() {
    let steps = "work_steps:\n  - step: /synth-a\n    teams: [team-a]\n  \
                 - step: /synth-b\n    teams: [team-b]\n";
    let settings = |team: &str| format!("timezone: Etc/UTC\nselected_team: {team}\n{steps}");
    let home = Home::new(&[("settings.yaml", &settings("team-b"))]);
    home.ok(
        NINE,
        &[
            "day",
            "update",
            "/synth-b",
            "--status",
            "blocked",
            "--needs-you",
            "approve the draft",
        ],
    );
    assert_eq!(
        column(&view(&home, NINE)["needs_you"], "step"),
        ["/synth-b"]
    );
    home.write("settings.yaml", &settings("team-a"));
    let report = view(&home, TEN);
    let names = column(&report["steps"], "step");
    assert!(names.contains(&"/synth-a"), "{names:?}");
    assert!(!names.contains(&"/synth-b"), "{names:?}");
    assert_eq!(report["needs_you"], json!([]));
}

#[test]
fn a_row_written_after_the_file_stamp_counts_as_the_last_update() {
    let home = home();
    // An older program moves a row and keeps the stamp of the file.
    let later = "2026-10-28T11:00:00+00:00";
    home.write(
        FILE,
        &json!({"day": "2026-10-28", "version": 1, "updated_at": NINE, "rows": [
            {"step": "/standup", "status": "done", "at": NINE},
            {"step": "/deploy", "status": "done", "at": later},
        ]})
        .to_string(),
    );
    let report = view(&home, "2026-10-28T11:01:00+00:00");
    assert_eq!(report["updated_at"], json!(later));
    // Stale comes 30 minutes after the newer row, not after the file stamp.
    assert_eq!(report["refresh_in_seconds"], json!(29 * 60 + 1));
}
