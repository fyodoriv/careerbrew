//! The last cases of `tests/unit/test_growth.py` (#1812), with no Python.
//! Synthetic data only.
mod port_home;
use port_home::Home;
use serde_json::{json, Value};

const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
// The watcher path would notify the desktop.
const QUIET: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nnotify_events: false\n");
const GOAL: (&str, &str) = (
    "goals.yaml",
    "queue:\n- {id: grow, kind: grow, title: Grow, topics: [ai engineering], minutes_per_day: 30, set_at: '2026-10-01T09:00:00+00:00'}\n",
);
const NIGHT: &str = "2026-11-02T23:00:00";

/// Finished tasks of the day: `ai` hours of AI work.
fn tasks(ai: u8) -> String {
    format!(
        "tasks:\n- {{id: t001, title: Add LLM timeouts and retries, status: done, actual_h: {ai}, done_at: '2026-11-02T10:00:00+00:00'}}\n"
    )
}

#[track_caller]
fn saved(home: &Home) -> Value {
    let rows = home.read("growth/days.jsonl");
    assert_eq!(rows.lines().count(), 1, "{rows}");
    serde_json::from_str(&rows).unwrap()
}

#[test]
fn an_end_of_day_by_the_owner_saves_the_counts_and_a_second_one_refreshes_them() {
    let home = Home::new(&[SETTINGS, GOAL, ("work/tasks.yaml", &tasks(1))]);
    for hours in [1, 2] {
        home.write("work/tasks.yaml", &tasks(hours));
        home.ok(NIGHT, &["day", "end"]);
        let row = saved(&home);
        assert_eq!(row["day"], "2026-11-02", "{row}");
        assert_eq!(row["ai_h"], json!(f64::from(hours)), "{row}");
    }
}

#[test]
fn an_end_of_day_by_the_clock_saves_the_counts() {
    let home = Home::new(&[QUIET, GOAL, ("work/tasks.yaml", &tasks(1))]);
    // The exit code tells of the live feed, which has no source here.
    home.run("2026-11-02T09:00:00", &["day", "loop", "pass", "--json"]);
    assert!(!home.data.join("growth/days.jsonl").exists());
    let (_, out, err) = home.run(NIGHT, &["day", "loop", "pass", "--json"]);
    let got: Value = serde_json::from_str(&out).expect(&err);
    assert_eq!(got["wrap_up"]["ended"], true, "{out}");
    assert_eq!(saved(&home)["ai_h"], json!(1.0));
}

#[test]
fn without_a_goal_there_is_no_lane() {
    let home = Home::new(&[SETTINGS]);
    let got = home.json(NIGHT, &["work", "growth", "--json"]);
    assert_eq!((&got["goal"], &got["lane"]), (&Value::Null, &Value::Null));
    let suggest = got["suggest"].as_str().unwrap();
    assert!(suggest.contains("careerbrew goals set"), "{got}");
}

#[test]
fn the_owner_removes_a_goal_by_title_or_id() {
    let queue = "queue:\n- {id: g1, kind: grow, title: Grow at work}\n- {id: g2, kind: custom, title: Ship it}\n";
    let home = Home::new(&[("goals.yaml", queue)]);
    std::fs::write(home.base.join(".data.careerbrew-test-owner"), "").unwrap();
    let remove = |name| {
        let owner = [("CAREERBREW_TEST_OWNER", "1")];
        home.run_with(NIGHT, &owner, &["goals", "remove", name])
    };
    let (code, out, _) = remove("Unknown");
    assert!(
        code == 1 && out.contains("Your goals: Grow at work; Ship it"),
        "{out}"
    );
    assert_eq!(remove("grow AT work").0, 0);
    let (code, out, _) = remove("g2");
    assert!(
        code == 0 && out.contains("There is no upcoming goal."),
        "{out}"
    );
    assert!(home.read("goals.yaml").contains("queue: []"));
}
