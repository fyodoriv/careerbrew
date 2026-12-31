//! Native command contract for "work.rank" (US-3163).
mod common;

#[test]
fn failed_reads_take_priority_over_first_time_setup() {
    common::strict("2026-12-30T12:00:00");
    let home = common::prepare_setup(&common::Setup {
        id: "work-rank-first-read",
        cli: &[],
        files: &[("settings.yaml", "project_priority: [alpha]\n")],
    });
    let input = home.home.join("tasks.json");
    std::fs::write(&input, r#"[{"project":"alpha","error":true}]"#).unwrap();
    let output = common::native_command(&home, &["work", "rank", "--json", "--tasks"])
        .arg(input)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["failed_projects"], serde_json::json!(["alpha"]));
    assert_eq!(report["notice"], "Check warnings before retrying the plan.");
}

use serde_json::{json, Value};

fn home() -> common::Home {
    common::strict("2026-12-30T12:00:00");
    common::prepare_setup(&common::Setup {
        id: "work-rank-allowance",
        cli: &[],
        files: &[
            ("settings.yaml", "project_priority: [alpha, gamma]\n"),
            (
                "work/ranking.yaml",
                "projects:\n  alpha: {kind: goal, goal: example}\n  gamma: {kind: upkeep}\n",
            ),
        ],
    })
}

fn command(home: &common::Home, args: &[&str], tasks: &Value) -> std::process::Output {
    let input = home.home.join("tasks.json");
    std::fs::write(&input, tasks.to_string()).unwrap();
    common::native_command(home, &["work", "rank", "--json", "--tasks"])
        .arg(input)
        .args(args)
        .output()
        .unwrap()
}

fn report(home: &common::Home, args: &[&str], tasks: &Value) -> Value {
    let output = command(home, args, tasks);
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

fn picked(home: &common::Home, limit: &str, tasks: &Value) -> Vec<u64> {
    report(home, &["--limit", limit], tasks)["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| task["number"].as_u64().unwrap())
        .collect()
}

/// Goal tasks 1 to 12 in alpha, upkeep tasks 21 to 24 in gamma.
fn queue() -> Value {
    let goals: Vec<_> = (1..=12)
        .map(|number| json!({"number":number,"goal_link":"example"}))
        .collect();
    let upkeep: Vec<_> = (21..=24).map(|number| json!({"number":number})).collect();
    json!([{"project":"alpha","tasks":goals},{"project":"gamma","tasks":upkeep}])
}

/// Start the first proposed task, then drop it from the queue as taken.
fn start_next(home: &common::Home, tasks: &mut Value) -> u64 {
    let number = picked(home, "1", tasks)[0];
    let batch = usize::from(number > 20);
    let project = ["alpha", "gamma"][batch];
    let task = format!("{project}#{number}");
    let first = report(home, &["--started", &task], tasks);
    assert_eq!(first["recorded"], true);
    assert_eq!(
        report(home, &["--started", &task], tasks)["recorded"],
        false
    );
    tasks[batch]["tasks"]
        .as_array_mut()
        .unwrap()
        .retain(|row| row["number"] != number);
    number
}

#[test]
fn one_task_batches_share_the_week_and_previews_spend_nothing() {
    let home = home();
    let mut tasks = queue();
    for _ in 0..3 {
        assert_eq!(picked(&home, "5", &tasks), [1, 2, 3, 4, 21]);
    }
    let started: Vec<_> = (0..10).map(|_| start_next(&home, &mut tasks)).collect();
    assert_eq!(started, [1, 2, 3, 4, 21, 5, 6, 7, 8, 22]);
}

#[test]
fn urgent_work_takes_no_slot_and_upkeep_alone_gets_one() {
    let home = home();
    let tasks = json!([{"project":"gamma","tasks":[
        {"number":21},{"number":22},{"number":23,"urgent":true}]}]);
    assert_eq!(picked(&home, "5", &tasks), [23, 21]);
    report(&home, &["--started", "gamma#23"], &tasks);
    assert_eq!(picked(&home, "5", &tasks), [23, 21]);
    report(&home, &["--started", "gamma#21"], &tasks);
    // 21 keeps its own slot. No second ordinary upkeep task joins it.
    assert_eq!(picked(&home, "5", &tasks), [23, 21]);
    let rest = json!([{"project":"gamma","tasks":[{"number":22}]}]);
    assert!(picked(&home, "5", &rest).is_empty());
    let refused = command(&home, &["--started", "gamma#22"], &rest);
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");
    common::strict("2027-01-04T12:00:00");
    assert_eq!(picked(&home, "5", &rest), [22]);
}

#[test]
fn removed_projects_and_unknown_tasks_are_not_recorded() {
    let home = home();
    let tasks = json!([
        {"project":"beta","tasks":[{"number":1}]},
        {"project":"alpha","tasks":[{"number":2,"blocked":true}]}
    ]);
    for task in ["beta#1", "alpha#2", "alpha#3", "alpha"] {
        let output = command(&home, &["--started", task], &tasks);
        assert_eq!(output.status.code(), Some(2), "{task}: {output:?}");
    }
    let output = command(&home, &["--finished", "alpha#2"], &tasks);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(!home.data.join("work/allowance.yaml").exists());
}

#[test]
fn a_damaged_record_stops_upkeep_and_stays_unchanged() {
    let home = home();
    let file = home.data.join("work/allowance.yaml");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "alpha#1: {kind: goal}\n").unwrap();
    let found = report(&home, &[], &queue());
    assert!(found["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .all(|task| task["kind"] == "goal"));
    assert!(found["warnings"]
        .to_string()
        .contains("work/allowance.yaml"));
    let output = command(&home, &["--started", "alpha#2"], &queue());
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(file).unwrap(),
        "alpha#1: {kind: goal}\n"
    );
}

#[test]
fn finished_tasks_give_the_goal_share_after_ten_outside_the_rebuild() {
    let home = home();
    let mut tasks = queue();
    tasks[0]["tasks"][0]["labels"] = json!([{"name":"work-revamp"}]);
    let measure = || -> Value {
        let output = common::native_command(&home, &["work", "measure", "--json"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    };
    assert_eq!(measure()["goal_percent"], "no data");
    let finish = |tasks: &mut Value| {
        let number = start_next(&home, tasks);
        let project = if number > 20 { "gamma" } else { "alpha" };
        let task = format!("{project}#{number}");
        for recorded in [true, false] {
            let done = report(&home, &["--finished", &task], tasks);
            assert_eq!(done["recorded"], recorded);
        }
    };
    for _ in 0..10 {
        finish(&mut tasks);
    }
    let early = measure();
    assert_eq!(early["goal_percent"], "no data");
    assert!(early["goal_percent_reason"].is_string(), "{early}");
    finish(&mut tasks);
    let full = measure();
    // 11 finished: 9 goal and 2 upkeep. One goal task is the rebuild's own.
    assert_eq!(full["goal_percent_without_rebuild"], 80.0);
    let all = full["goal_percent"].as_f64().unwrap();
    assert!((all - 900.0 / 11.0).abs() < 0.001, "{all}");
}

#[test]
fn stale_snapshot_never_reopens_a_finished_task() {
    let home = home();
    let tasks = queue();
    report(&home, &["--started", "alpha#1"], &tasks);
    report(&home, &["--finished", "alpha#1"], &tasks);
    assert_eq!(picked(&home, "1", &tasks), [2]);
}

#[test]
fn blocked_labels_keep_tasks_out_even_without_a_separate_flag() {
    let home = home();
    let tasks = json!([{"project":"alpha","tasks":[
        {"number":1,"labels":[{"name":"blocked"}],"urgent":true},
        {"number":2,"labels":["blocked"]},
        {"number":3,"labels":["ready"],"goal_link":"example"}
    ]}]);
    assert_eq!(picked(&home, "5", &tasks), [3]);
}
