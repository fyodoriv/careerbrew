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
            .contains("not saved on this machine"),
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
