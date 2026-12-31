//! day question due (#3160, US-104). Synthetic local clock and probes only.
mod port_home;
use port_home::Home;
use serde_json::Value;
use std::fs;

const TIMES: &str = "work/question-times.json";
const DUE: &[&str] = &["day", "question", "due", "--json"];
fn home() -> Home {
    Home::new(&[("settings.yaml", "timezone: Etc/UTC\nwork_checkouts: []\n")])
}
fn at(time: &str) -> String {
    format!("2026-12-03T{time}:00+00:00")
}
fn add(h: &Home, time: &str, text: &str, urgent: &str, check: &str) {
    let mut args = vec!["day", "question", "add", "plan", text, "--recheck", check];
    if !urgent.is_empty() {
        args.extend(["--urgent", urgent]);
    }
    h.ok(&at(time), &args);
}
fn ask(h: &Home, time: &str) -> Vec<Value> {
    h.json(&at(time), DUE)["ask"].as_array().unwrap().clone()
}
#[test]
fn owner_terminal_transcript() {
    let h = home();
    h.ok(
        &at("08:50"),
        &[
            "day",
            "question",
            "add",
            "plan",
            "Choose a label?",
            "--pick",
            "Blue",
            "--recheck",
            "true",
        ],
    );
    for (time, line) in [
        (
            "09:00",
            "q-de226c5c  /plan  10 min old [open]  Choose a label?; pick: Blue",
        ),
        ("11:30", "1 question waiting until 16:00."),
        (
            "16:00",
            "q-de226c5c  /plan  7 h old [open]  Choose a label?; pick: Blue",
        ),
    ] {
        let (code, out) = h.tty(&at(time), &[], &DUE[..3]);
        assert_eq!(code, 0, "{out}");
        assert_eq!(out.trim(), line, "{time}");
    }
}

#[test]
fn windows_and_private_text() {
    let h = home();
    let marker = h.base.join("seen");
    add(&h, "08:50", "Synthetic first", "", "true");
    // The command runs without a shell. Use an absolute marker in the synthetic home.
    let probe = format!("touch {}", marker.display());
    add(&h, "08:51", "Synthetic marker", "", &probe);
    fs::remove_file(&marker).unwrap();
    assert!(ask(&h, "08:59").is_empty());
    assert!(!marker.exists());
    let rows = ask(&h, "09:00");
    assert!(marker.exists());
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["needs_pick"], true);
    assert!(!format!("{rows:?}").contains("Synthetic"));
    fs::remove_file(&marker).unwrap();
    assert!(ask(&h, "09:20").is_empty());
    assert!(!marker.exists());
    add(&h, "09:30", "Synthetic later", "", "true");
    let line = h.ok(&at("11:30"), &DUE[..3]);
    assert!(line.contains('3') && line.contains("16:00"), "{line}");
    assert!(!marker.exists());
    let (code, out, _) = h.run_with(&at("11:30"), &[("CAREERBREW_WORK_LEGACY", "1")], DUE);
    assert_eq!(code, 0);
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap()["ask"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(ask(&h, "16:00").len(), 3);
    assert_eq!(
        h.json("2026-12-04T09:00:00+00:00", DUE)["ask"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}
#[test]
fn one_chat_wins_a_late_start() {
    let h = home();
    add(&h, "10:00", "Synthetic late", "", "true");
    std::thread::scope(|s| {
        let first = s.spawn(|| ask(&h, "16:30"));
        let second = ask(&h, "16:30");
        assert_eq!(first.join().unwrap().len() + second.len(), 1);
    });
    assert!(ask(&h, "16:31").is_empty());
}
#[test]
fn leak_has_its_own_window_and_no_day_fields() {
    let h = home();
    add(&h, "09:01", "Synthetic leak", "leak", "true");
    assert_eq!(ask(&h, "09:01").len(), 1);
    add(&h, "09:02", "Synthetic normal", "", "true");
    assert_eq!(ask(&h, "09:03").len(), 1);
    add(&h, "10:00", "Synthetic other", "leak", "true");
    assert_eq!(ask(&h, "10:00").len(), 1);
    assert!(ask(&h, "10:05").is_empty());
    assert_eq!(ask(&h, "16:00").len(), 3);
    let day: Value =
        serde_json::from_slice(&fs::read(h.data.join("day/work-2026-12-03.json")).unwrap())
            .unwrap();
    for q in day["questions"].as_array().unwrap() {
        let mut keys = q
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "closed",
                "closedAt",
                "createdAt",
                "id",
                "options",
                "pick",
                "recheck",
                "source",
                "step",
                "text"
            ]
        );
    }
    assert!(!fs::read_to_string(h.data.join(TIMES))
        .unwrap()
        .contains("Synthetic"));
    h.ok(&at("16:01"), &["day", "question", "recheck", "--json"]);
}
#[test]
fn broken_main_with_a_link_goes_to_the_agent_after_an_hour() {
    let h = home();
    add(
        &h,
        "09:00",
        "Synthetic link",
        "main-broken",
        "https://example.com/build",
    );
    assert!(ask(&h, "09:59").is_empty());
    let due = h.json(&at("10:01"), DUE);
    assert_eq!(due["ask"][0]["state"], "agent");
    assert_eq!(due["agent"], serde_json::json!([due["ask"][0]["id"]]));
}

#[test]
fn broken_main_with_an_untrusted_check_still_reaches_the_owner() {
    let h = home();
    add(
        &h,
        "09:00",
        "Synthetic imported check",
        "main-broken",
        "true",
    );
    // A command changed by a sync has no local approval.
    let path = h.data.join("day/work-2026-12-03.json");
    let mut day: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    day["questions"][0]["recheck"] = serde_json::json!("test -d .");
    fs::write(path, day.to_string()).unwrap();
    assert_eq!(ask(&h, "10:01")[0]["state"], "unknown");
}

#[test]
fn cap_leaves_the_leak_outside_the_two_oldest_normal_asks() {
    let h = home();
    h.write(
        "settings.yaml",
        "timezone: Etc/UTC\nwork_checkouts: []\nbatched_ask_cap: 2\n",
    );
    add(&h, "09:00", "Synthetic oldest", "", "true");
    add(&h, "09:01", "Synthetic second", "", "true");
    add(&h, "09:02", "Synthetic waiting", "", "true");
    add(&h, "09:03", "Synthetic urgent", "leak", "true");
    let due = h.json(&at("09:04"), DUE);
    let rows = due["ask"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    let mut ages: Vec<_> = rows.iter().map(|q| q["age"].as_str().unwrap()).collect();
    ages.sort_unstable();
    assert_eq!(ages, ["1 min", "3 min", "4 min"]);
    assert_eq!(due["waiting"], 1);
    assert!(ask(&h, "09:05").is_empty());
}

#[test]
fn broken_main_requires_more_than_an_hour_and_drops_repaired_checks() {
    let h = home();
    let red = h.base.join("red");
    fs::write(&red, "").unwrap();
    add(&h, "09:00", "Synthetic failing", "main-broken", "true");
    add(
        &h,
        "09:00",
        "Synthetic repaired",
        "main-broken",
        &format!("test -e {}", red.display()),
    );
    fs::remove_file(red).unwrap();
    assert!(ask(&h, "09:59").is_empty());
    assert!(ask(&h, "10:00").is_empty());
    assert_eq!(ask(&h, "10:01").len(), 1);
    assert!(ask(&h, "10:02").is_empty());
    assert_eq!(ask(&h, "16:00").len(), 1);
}
#[test]
fn closed_items_leave_the_window_free() {
    let h = home();
    let flag = h.base.join("open");
    fs::write(&flag, "").unwrap();
    add(
        &h,
        "09:00",
        "Synthetic gone",
        "",
        &format!("test -e {}", flag.display()),
    );
    fs::remove_file(flag).unwrap();
    assert!(ask(&h, "09:01").is_empty());
    add(&h, "09:02", "Synthetic new", "", "true");
    assert!(h.ok(&at("09:03"), &DUE[..3]).contains("suggested answer"));
}
#[test]
fn a_close_between_recheck_and_claim_wins() {
    let h = home();
    let day = h.data.join("day/work-2026-12-03.json");
    let closed = h.base.join("closed.json");
    add(&h, "09:00", "Synthetic first", "", "true");
    // The second probe publishes a concurrent close after the first probe passed.
    let probe = format!(
        "sh -c 'test ! -f \"$1\" || mv \"$1\" \"$2\"' probe {} {}",
        closed.display(),
        day.display()
    );
    add(&h, "09:01", "Synthetic second", "", &probe);
    let mut snapshot: Value = serde_json::from_slice(&fs::read(&day).unwrap()).unwrap();
    snapshot["questions"][0]["closed"] = serde_json::json!("answered");
    snapshot["questions"][0]["closedAt"] = serde_json::json!(at("09:02"));
    fs::write(&closed, snapshot.to_string()).unwrap();
    let rows = ask(&h, "09:02");
    assert!(!closed.exists());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["id"], snapshot["questions"][1]["id"]);
}

#[test]
fn damaged_or_unwritable_times_never_lose_an_ask() {
    let h = home();
    add(&h, "09:00", "Synthetic first", "", "true");
    h.write(TIMES, "{");
    let (code, out, err) = h.run(&at("09:05"), DUE);
    assert_eq!(code, 0);
    assert!(out.contains("q-") && err.contains(TIMES), "{out}{err}");
    assert!(ask(&h, "09:06").is_empty());
    fs::remove_file(h.data.join(TIMES)).unwrap();
    fs::create_dir(h.data.join(TIMES)).unwrap();
    let (code, out, err) = h.run(&at("10:00"), DUE);
    assert_eq!(code, 0);
    assert!(out.contains("q-"));
    assert_eq!(err.lines().count(), 1, "{err}");
    let (code, _, err) = h.run(
        &at("10:05"),
        &[
            "day",
            "question",
            "add",
            "plan",
            "Synthetic leak",
            "--recheck",
            "true",
            "--urgent",
            "leak",
        ],
    );
    assert_eq!(code, 0);
    assert!(err.contains("now") && err.lines().count() == 1, "{err}");
}
#[test]
fn saving_a_batch_prunes_closed_and_expired_marks() {
    let h = home();
    add(&h, "09:00", "Synthetic release", "leak", "true");
    let id = ask(&h, "09:01")[0]["id"].as_str().unwrap().to_owned();
    h.ok(&at("09:02"), &["day", "question", "close", &id]);
    add(&h, "09:03", "Synthetic cleanup", "leak", "true");
    let saved = || serde_json::from_str::<Value>(&h.read(TIMES)).unwrap();
    assert_eq!(saved()["urgent"].as_object().unwrap().len(), 1);
    h.ok(
        "2026-12-17T10:00:00+00:00",
        &[
            "day",
            "question",
            "add",
            "plan",
            "Synthetic deadline",
            "--urgent",
            "leak",
            "--recheck",
            "true",
        ],
    );
    assert_eq!(saved()["urgent"].as_object().unwrap().len(), 1);
}

#[test]
fn due_has_the_web_confirmation_of_recheck() {
    let registry: Value = serde_json::from_str(include_str!("../registry/registry.json")).unwrap();
    let row = |name: &str| {
        registry["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["name"] == name)
            .unwrap()
    };
    let due = row("day.question.due");
    assert_eq!(due["ui"], true);
    assert!(due["confirm"].is_string());
    assert_eq!(due["confirm"], row("day.question.recheck")["confirm"]);
}

#[test]
fn stale_urgent_mark_does_not_follow_a_reused_id() {
    let h = home();
    add(&h, "09:00", "Synthetic same", "leak", "true");
    let old = fs::read(h.data.join(TIMES)).unwrap();
    let id = ask(&h, "09:01")[0]["id"].as_str().unwrap().to_owned();
    h.ok(&at("09:02"), &["day", "question", "close", &id]);
    h.ok(
        "2026-12-04T08:30:00+00:00",
        &[
            "day",
            "question",
            "add",
            "plan",
            "Synthetic same",
            "--recheck",
            "true",
        ],
    );
    fs::write(h.data.join(TIMES), old).unwrap();
    assert_eq!(
        h.json("2026-12-04T08:31:00+00:00", DUE)["ask"],
        serde_json::json!([])
    );
}

#[test]
fn ordinary_add_names_the_two_hours() {
    let out = home().ok(
        &at("08:50"),
        &[
            "day",
            "question",
            "add",
            "plan",
            "Choose a label?",
            "--recheck",
            "true",
        ],
    );
    assert!(
        out.contains("asked at 09:00 or 16:00: careerbrew day question due"),
        "{out}"
    );
    assert!(!out.contains("day question recheck"), "{out}");
}

#[test]
fn urgent_add_names_only_its_own_deadline() {
    for (kind, when) in [
        ("leak", "now"),
        ("main-broken", "after an hour if still broken"),
    ] {
        let out = home().ok(
            &at("08:50"),
            &[
                "day",
                "question",
                "add",
                "plan",
                "Pause?",
                "--recheck",
                "true",
                "--urgent",
                kind,
            ],
        );
        assert!(
            out.contains(&format!("asked {when}: careerbrew day question due")),
            "{out}"
        );
        assert!(!out.contains("09:00") && !out.contains("16:00"), "{out}");
    }
}

#[test]
fn day_run_routes_both_instructions_to_due() {
    let plan = home().json(&at("08:50"), &["day", "run", "--json"]);
    for field in ["questions", "sessions"] {
        let text = plan[field].as_str().unwrap();
        assert!(
            text.contains("careerbrew day question due"),
            "{field}: {text}"
        );
        assert!(!text.contains("after the last step"), "{field}: {text}");
    }
}

#[test]
fn list_only_gives_a_command_for_open_questions() {
    let h = home();
    let list = || h.ok(&at("08:50"), &["day", "question", "list"]);
    assert_eq!(list().trim(), "questions: 0 open");
    add(&h, "08:50", "Choose a label?", "", "true");
    assert!(list().contains("asked at 09:00 and 16:00: careerbrew day question due"));
}
