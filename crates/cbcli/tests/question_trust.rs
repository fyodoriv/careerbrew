//! The questions of the work day stay true (#143, #41): a recheck for each
//! question an agent adds, a run of each recheck at the day's start and end,
//! a short batched ask, loop questions, and no command from synced data.
mod port_home;

use port_home::Home;
use serde_json::Value;

const NOW: &str = "2026-12-03T10:00:00+00:00";
const SETTINGS: &str = "timezone: Etc/UTC\nwork_checkouts: []\n";

fn home() -> Home {
    Home::new(&[("settings.yaml", SETTINGS)])
}

/// The id of the question that a command saved.
fn saved_id(out: &str) -> String {
    out.split_whitespace()
        .find(|word| word.starts_with("q-"))
        .unwrap_or_else(|| panic!("no id: {out}"))
        .to_owned()
}

fn add_at(home: &Home, now: &str, text: &str, recheck: &str) -> String {
    let args = [
        "day",
        "question",
        "add",
        "/careerbrew",
        text,
        "--recheck",
        recheck,
    ];
    saved_id(&home.ok(now, &args))
}

/// A recheck that says "still open" while the returned file is there.
fn flag(home: &Home, name: &str) -> (std::path::PathBuf, String) {
    let path = home.base.join(name);
    std::fs::write(&path, "").unwrap();
    let recheck = format!("test -e {}", path.display());
    (path, recheck)
}

fn batched(home: &Home) -> Value {
    home.json(NOW, &["day", "question", "recheck", "--json"])
}

fn ids(rows: &Value) -> Vec<&str> {
    port_home::column(rows, "id")
}

#[test]
fn only_a_person_at_a_terminal_leaves_out_the_recheck() {
    let home = home();
    let args = ["day", "question", "add", "/careerbrew", "Synthetic ask one"];
    let (code, out, err) = home.run(NOW, &args);
    assert_ne!(code, 0, "{out}{err}");
    assert!(format!("{out}{err}").contains("--recheck"), "{out}{err}");

    let (code, out) = home.tty(NOW, &[("CLAUDECODE", "1")], &args);
    assert_ne!(code, 0, "an agent at a terminal is still an agent: {out}");

    let (code, out) = home.tty(NOW, &[], &args);
    assert_eq!(code, 0, "{out}");
    assert_eq!(ids(&batched(&home)["ask"]).len(), 1);
}

#[test]
fn the_start_and_the_end_of_the_day_close_answered_questions() {
    for moment in [&["day", "start", "--yes"][..], &["day", "end"]] {
        let home = home();
        let (gone, answered) = flag(&home, "answered");
        let (_, waiting) = flag(&home, "waiting");
        let closed = add_at(&home, NOW, "Synthetic answered ask", &answered);
        let open = add_at(&home, NOW, "Synthetic open ask", &waiting);
        let broken = add_at(&home, NOW, "Synthetic broken ask", "/nonexistent/probe");
        std::fs::remove_file(gone).unwrap();

        let out = home.ok(NOW, moment);
        let said = format!("question {closed} closed: recheck: closed (exit 1)");
        assert!(out.contains(&said), "{moment:?}: {out}");
        let ask = batched(&home);
        let mut left = ids(&ask["ask"]);
        left.sort_unstable();
        let mut expected = [open.as_str(), broken.as_str()];
        expected.sort_unstable();
        assert_eq!(left, expected, "{moment:?}: {ask}");
    }
}

/// A day file that came from a sync or an import: no command saved it here.
#[test]
fn a_command_that_no_command_saved_here_does_not_run() {
    let home = home();
    let ran = home.base.join("ran");
    let file = serde_json::json!({"day": "2026-12-03", "handled": {}, "rows": [], "questions": [{
        "id": "q-synced01", "step": "/careerbrew", "text": "Synthetic synced ask",
        "options": [], "pick": "", "createdAt": NOW,
        "recheck": format!("touch {}", ran.display()), "source": "agent",
        "closed": "", "closedAt": "",
    }]});
    home.write("day/work-2026-12-03.json", &file.to_string());

    home.ok(NOW, &["day", "start", "--yes"]);
    let ask = batched(&home);
    assert!(!ran.exists(), "a stored command ran: {ask}");
    assert_eq!(ask["ask"][0]["state"], "unknown", "{ask}");
    assert!(
        ask["ask"][0]["why"]
            .as_str()
            .unwrap()
            .contains("no yes for this command on this machine"),
        "{ask}"
    );
}

#[test]
fn a_recheck_over_its_time_limit_leaves_the_question_open() {
    let home = home();
    let recheck = "sleep 30";
    careerbrew_workday::questions::trust(&home.data, recheck);
    let question = serde_json::json!({"recheck": recheck, "source": "agent"});
    let (state, why) = careerbrew_workday::with_wait_limit(
        |_| std::time::Duration::ZERO,
        || {
            careerbrew_workday::questions::check_one(
                &home.data,
                &question,
                &careerbrew_workday::questions::LocalRechecks,
                None,
            )
            .unwrap()
        },
    );
    assert_eq!(state, "unknown", "{why}");
    assert!(why.contains("timed out"), "{why}");
}

#[test]
fn a_running_session_loop_adds_its_question_as_a_session_does() {
    let home = home();
    let (_, recheck) = flag(&home, "loop-waits");
    let ask = [
        "work",
        "session",
        "ask",
        "loop-41",
        "Synthetic loop ask",
        "--recheck",
        &recheck,
    ];
    let (code, out, err) = home.run(NOW, &ask);
    assert_ne!(code, 0, "no such loop yet: {out}{err}");

    home.ok(
        NOW,
        &["day", "loop", "add", "--kind", "session", "--id", "loop-41"],
    );
    let out = home.ok(NOW, &ask);
    assert!(out.contains("saved for loop:loop-41"), "{out}");
    assert_eq!(ids(&batched(&home)["ask"]), [saved_id(&out)]);
}

#[test]
fn the_capped_ask_shows_the_blocking_and_then_the_oldest_questions() {
    let home = home();
    let (_, recheck) = flag(&home, "waiting");
    let newer = add_at(
        &home,
        "2026-12-03T09:00:00+00:00",
        "Synthetic newer",
        &recheck,
    );
    let older = add_at(
        &home,
        "2026-12-03T08:00:00+00:00",
        "Synthetic older",
        &recheck,
    );
    home.ok(
        NOW,
        &["day", "loop", "add", "--kind", "session", "--id", "loop-9"],
    );
    let ask = [
        "work",
        "session",
        "ask",
        "loop-9",
        "Synthetic blocking",
        "--recheck",
        &recheck,
    ];
    let blocking = saved_id(&home.ok(NOW, &ask));

    let all = batched(&home);
    assert_eq!(ids(&all["ask"]).len(), 3, "no cap by default: {all}");
    assert!(all.get("waiting").is_none(), "{all}");

    home.write("settings.yaml", &format!("{SETTINGS}batched_ask_cap: 2\n"));
    let capped = batched(&home);
    assert_eq!(ids(&capped["ask"]), [&blocking, &older], "{capped}");
    assert_eq!(capped["waiting"], serde_json::json!([newer]), "{capped}");
}

/// A day file as a sync or an import writes it: open questions of an agent.
fn plant(home: &Home, day: &str, rows: &[(&str, &str, &str)], closed: &str) {
    let questions = rows
        .iter()
        .map(|(id, text, recheck)| {
            serde_json::json!({
                "id": id, "step": "/careerbrew", "text": text, "options": [], "pick": "",
                "createdAt": NOW, "recheck": recheck, "source": "agent",
                "closed": closed, "closedAt": "",
            })
        })
        .collect::<Vec<_>>();
    let file = serde_json::json!({"day": day, "handled": {}, "rows": [], "questions": questions});
    home.write(&format!("day/work-{day}.json"), &file.to_string());
}

#[test]
fn an_imported_question_with_another_command_stays_open() {
    let home = home();
    let (_, approved) = flag(&home, "waiting");
    add_at(&home, NOW, "Synthetic approved ask", &approved);
    let ran = home.base.join("ran");
    let other = format!("touch {}", ran.display());
    plant(
        &home,
        "2026-12-02",
        &[("q-synced02", "Synthetic imported ask", &other)],
        "",
    );

    home.ok(NOW, &["day", "start", "--yes"]);
    let ask = batched(&home);
    assert!(!ran.exists(), "an imported command ran: {ask}");
    assert!(ids(&ask["ask"]).contains(&"q-synced02"), "{ask}");
}

#[test]
fn a_refused_add_leaves_no_approval() {
    let home = home();
    let (_, recheck) = flag(&home, "waiting");
    let text = "Synthetic closed ask";
    plant(
        &home,
        "2026-12-03",
        &[("q-closed01", text, &recheck)],
        "answered",
    );

    let args = [
        "day",
        "question",
        "add",
        "/careerbrew",
        text,
        "--recheck",
        &recheck,
    ];
    let (code, out, err) = home.run(NOW, &args);
    assert_ne!(code, 0, "{out}{err}");
    assert!(
        format!("{out}{err}").contains("already closed"),
        "{out}{err}"
    );
    let marks = std::fs::read_dir(home.base.join(".local/state/careerbrew/rechecks"))
        .map_or(0, Iterator::count);
    assert_eq!(marks, 0, "a refused add approved its command");
}

#[test]
fn the_time_limit_ends_the_children_of_a_command_too() {
    let home = home();
    let pid_file = home.base.join("child.pid");
    let recheck = format!("sh -c 'sleep 30 & echo $! > {}; wait'", pid_file.display());
    careerbrew_workday::questions::trust(&home.data, &recheck);
    let question = serde_json::json!({"recheck": recheck, "source": "agent"});
    let (state, why) = careerbrew_workday::with_wait_limit(
        |_| std::time::Duration::from_secs(2),
        || {
            careerbrew_workday::questions::check_one(
                &home.data,
                &question,
                &careerbrew_workday::questions::LocalRechecks,
                None,
            )
            .unwrap()
        },
    );
    assert_eq!(state, "unknown", "{why}");
    let pid = std::fs::read_to_string(&pid_file).unwrap();
    let alive = || {
        std::process::Command::new("kill")
            .args(["-0", pid.trim()])
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
            .success()
    };
    for _ in 0..50 {
        if !alive() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("the child of the command still runs");
}

#[test]
fn a_manual_handoff_question_survives_repeated_starts() {
    // Intentional difference from Python: no linked record means no closure.
    let h = home();
    h.ok(NOW, &["day", "handoff", "add", "questions", "Which build?"]);
    for _ in 0..2 {
        let start = h.json("2026-12-04T09:00:00+00:00", &["day", "start", "--json"]);
        assert_eq!(start["handoff"]["items"][0]["state"], "open", "{start}");
    }
}

#[test]
fn tuesday_can_finish_mondays_manual_question() {
    // Intentional difference from Python: done follows an ID across dates.
    let h = home();
    let monday = "2026-12-07T09:00:00+00:00";
    let tuesday = "2026-12-08T09:00:00+00:00";
    h.ok(monday, &["day", "start"]);
    h.ok(
        monday,
        &["day", "handoff", "add", "questions", "Which build?"],
    );
    let start = h.json(tuesday, &["day", "start", "--json"]);
    let item = &start["handoff"]["items"][0];
    assert_eq!(item["state"], "open");
    let id = item["id"].as_str().unwrap();
    h.ok(
        tuesday,
        &["day", "handoff", "add", "waiting", "Another item"],
    );
    h.ok(tuesday, &["day", "handoff", "done", id]);
    let again = h.json(tuesday, &["day", "start", "--json"]);
    assert!(!again.to_string().contains(id), "{again}");
    let next = h.json("2026-12-09T09:00:00+00:00", &["day", "start", "--json"]);
    assert_eq!(next["handoff"]["items"][0]["section"], "waiting");
}

#[test]
fn handoff_and_other_questions_share_one_morning_limit() {
    // Intentional difference from Python: no fresh timeout per handoff.
    let h = home();
    let rows = [
        ("q-slow0001", "Synthetic carried ask", "sleep 40"),
        ("q-slow0002", "Synthetic other ask", "sleep 41"),
        ("q-open0001", "Synthetic manual ask", ""),
        ("q-link0001", "Synthetic link", "https://example.com/review"),
    ];
    for (_, _, command) in rows {
        careerbrew_workday::questions::trust_in(&h.base.join(".local/state"), &h.data, command)
            .unwrap();
    }
    plant(&h, "2026-12-02", &rows, "");
    h.write(
        "day/handoff-2026-12-02.json",
        r#"{"items":[
            {"id":"q-slow0001","section":"questions","question":"q-slow0001"},
            {"id":"q-open0001","section":"questions","question":"q-open0001"},
            {"id":"q-link0001","section":"questions","question":"q-link0001"}
        ]}"#,
    );
    let began = std::time::Instant::now();
    let start = h.json(NOW, &["day", "start", "--json"]);
    assert_eq!(careerbrew_workday::questions::SWEEP_SECONDS, 20);
    assert!(began.elapsed().as_secs() < 25, "{start}");
    assert_eq!(
        start["handoff"]["items"][0]["why"],
        "not checked, time limit"
    );
    assert_eq!(start["unchecked"][0], "q-slow0002");
    assert_eq!(start["handoff"]["items"][1]["state"], "open");
    assert_eq!(start["handoff"]["items"][2]["state"], "agent");
}

#[test]
fn the_day_end_stops_its_checks_at_one_time_limit() {
    let home = home();
    let rows = [
        ("q-slow0001", "Synthetic slow one", "sleep 40"),
        ("q-slow0002", "Synthetic slow two", "sleep 41"),
    ];
    let state = home.base.join(".local/state");
    for (_, _, recheck) in rows {
        careerbrew_workday::questions::trust_in(&state, &home.data, recheck).unwrap();
    }
    plant(&home, "2026-12-03", &rows, "");

    let began = std::time::Instant::now();
    let out = home.ok(NOW, &["day", "end"]);
    assert!(began.elapsed().as_secs() < 38, "{out}");
    for (id, _, _) in rows {
        let said = format!("question {id} open: not checked, time limit");
        assert!(out.contains(&said), "{out}");
    }
}

/// An edited PM draft that the native end cannot read hands the end over:
/// no recheck may run before that.
#[test]
fn a_day_end_that_hands_over_runs_no_recheck() {
    let home = home();
    let log = home.base.join("runs");
    let recheck = format!("sh -c 'echo x >> {}'", log.display());
    add_at(&home, NOW, "Synthetic counted ask", &recheck);
    let runs = || std::fs::read_to_string(&log).unwrap_or_default().len();
    let before = runs();
    home.write("day/pm-2026-12-03.md", "Synthetic draft\u{b}line\n");

    let (code, out, err) = home.run(NOW, &["day", "end"]);
    assert_ne!(code, 0, "{out}{err}");
    assert_eq!(runs(), before, "a recheck ran: {out}{err}");
}

/// Before the update a command wrote no mark file (#3189).
fn as_the_older_program_left_it(home: &Home) {
    std::fs::remove_dir_all(home.base.join(".local/state/careerbrew/rechecks")).unwrap();
}

const WAIT: &str =
    "1 saved check(s) wait for your yes on this machine: run careerbrew day question recheck";

#[test]
fn a_person_approves_the_checks_from_before_the_update() {
    let home = home();
    let (gone, answered) = flag(&home, "answered");
    let id = add_at(&home, NOW, "Synthetic older ask", &answered);
    as_the_older_program_left_it(&home);
    std::fs::remove_file(gone).unwrap();

    // No terminal, an agent at a terminal and another answer approve nothing.
    let out = home.ok(NOW, &["day", "question", "recheck"]);
    assert!(out.contains("saved before the update"), "{out}");
    assert!(out.contains(WAIT), "{out}");
    let ask = ["day", "question", "recheck"];
    let (code, out) = home.tty_typed(NOW, &[("CLAUDECODE", "1")], &ask, "yes\n");
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("Type yes"), "{out}");
    let (code, out) = home.tty_typed(NOW, &[], &ask, "y\n");
    assert_eq!(code, 0, "{out}");
    assert!(out.contains(&answered), "the command is shown: {out}");
    assert!(out.contains(WAIT), "{out}");
    assert_eq!(ids(&batched(&home)["ask"]), [&id]);

    let (code, out) = home.tty_typed(NOW, &[], &ask, "yes\n");
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("dropped: recheck: closed (exit 1)"), "{out}");
    assert!(!out.contains("wait for your yes"), "{out}");
}

#[test]
fn a_question_from_another_machine_runs_only_after_a_yes() {
    let home = home();
    let ran = home.base.join("ran");
    let recheck = format!("touch {}", ran.display());
    plant(
        &home,
        "2026-12-02",
        &[("q-synced03", "Synthetic other machine ask", &recheck)],
        "",
    );
    // The morning check of the handoff has a command of its own to run.
    let carried = home.base.join("carried");
    home.write(
        "day/handoff-2026-12-02.json",
        &serde_json::json!({"items": [{
            "id": "pr-sample", "section": "prs", "text": "Synthetic review",
            "recheck": format!("touch {}", carried.display()), "source": "careerbrew",
        }]})
        .to_string(),
    );

    for moment in [&["day", "start", "--yes"][..], &["day", "end"]] {
        let out = home.ok(NOW, moment);
        assert_eq!(
            out.matches("2 saved check(s) wait for your yes on this machine")
                .count(),
            1,
            "{moment:?}: {out}"
        );
        assert!(
            out.contains("careerbrew day question recheck at a terminal"),
            "{out}"
        );
    }
    batched(&home);
    assert!(!ran.exists() && !carried.exists(), "a stored command ran");

    let ask = ["day", "question", "recheck"];
    let (code, out) = home.tty_typed(NOW, &[], &ask, "yes\n");
    assert_eq!(code, 0, "{out}");
    assert!(out.contains(&recheck), "{out}");
    let handed = format!("touch {}", carried.display());
    assert!(out.contains(&handed), "{out}");
    assert!(ran.exists(), "{out}");
    // The morning check of the handoff runs the approved command.
    let out = home.ok(NOW, &["day", "start", "--yes"]);
    assert!(carried.exists(), "{out}");
}

#[test]
fn a_command_with_hidden_text_gets_no_yes() {
    let home = home();
    home.write("sensitive-terms.txt", "Zyxquill\n");
    let (seen, hidden) = (home.base.join("seen"), home.base.join("Zyxquill"));
    let shown = format!("touch {}", seen.display());
    let private = format!("touch {}", hidden.display());
    plant(
        &home,
        "2026-12-02",
        &[
            ("q-shown001", "Synthetic shown ask", &shown),
            ("q-hidden02", "Synthetic hidden ask", &private),
        ],
        "",
    );

    let ask = ["day", "question", "recheck"];
    let (code, out) = home.tty_typed(NOW, &[], &ask, "yes\n");
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("Zyxquill"), "{out}");
    assert!(out.contains("q-hidden02  not shown in full"), "{out}");
    let read = "careerbrew data edit day/work-2026-12-02.json";
    assert!(out.contains(read), "{out}");
    assert!(seen.exists() && !hidden.exists(), "{out}");
    assert!(out.contains("1 saved check(s) wait"), "{out}");
}

#[test]
fn a_terminal_that_cannot_be_read_approves_nothing() {
    let home = home();
    let ran = home.base.join("ran");
    let recheck = format!("touch {}", ran.display());
    plant(
        &home,
        "2026-12-02",
        &[("q-synced04", "Synthetic unread ask", &recheck)],
        "",
    );

    let ask = ["day", "question", "recheck"];
    let (code, out) = home.tty_bytes(NOW, &[], &ask, b"\xff\n");
    assert_ne!(code, 0, "{out}");
    assert!(out.contains("no check was approved"), "{out}");
    assert!(!ran.exists(), "{out}");
}
