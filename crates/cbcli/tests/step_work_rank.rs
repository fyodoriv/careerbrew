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

/// Reserve one task and return its attempt handle.
fn reserve(home: &common::Home, task: &str, tasks: &Value) -> String {
    let held = report(home, &["--reserve", task], tasks);
    held["handle"].as_str().unwrap().to_owned()
}

fn launch(home: &common::Home, task: &str, tasks: &Value) -> String {
    let handle = reserve(home, task, tasks);
    let done = report(home, &["--started", task, "--handle", &handle], tasks);
    assert_eq!(done["recorded"], true);
    handle
}

/// Start the first proposed task, then drop it from the queue as taken.
fn start_next(home: &common::Home, tasks: &mut Value) -> u64 {
    let number = picked(home, "1", tasks)[0];
    let batch = usize::from(number > 20);
    let project = ["alpha", "gamma"][batch];
    let task = format!("{project}#{number}");
    let handle = launch(home, &task, tasks);
    let repeat = report(home, &["--started", &task, "--handle", &handle], tasks);
    assert_eq!(repeat["recorded"], false);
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
    launch(&home, "gamma#23", &tasks);
    assert_eq!(picked(&home, "5", &tasks), [21]);
    launch(&home, "gamma#21", &tasks);
    // Active tasks are listed separately. No extra upkeep slot is offered.
    assert!(picked(&home, "5", &tasks).is_empty());
    let preview = report(&home, &[], &tasks);
    assert_eq!(preview["places"].as_array().unwrap().len(), 2);
    assert!(preview["warnings"].to_string().contains("weekly upkeep"));
    let rest = json!([{"project":"gamma","tasks":[{"number":22}]}]);
    assert!(picked(&home, "5", &rest).is_empty());
    let refused = command(&home, &["--reserve", "gamma#22"], &rest);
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
        let output = command(&home, &["--reserve", task], &tasks);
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
    let output = command(&home, &["--reserve", "alpha#2"], &queue());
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
    let merges = home.data.join("work/measure/merges.json");
    std::fs::create_dir_all(merges.parent().unwrap()).unwrap();
    std::fs::write(
        merges,
        json!([{"step":5, "day":"2026-12-01", "inside":true,
            "commit":"a".repeat(40), "merged_at":1796126400}])
        .to_string(),
    )
    .unwrap();
    let step_five = || -> Value {
        let output = common::native_command(&home, &["work", "measure", "--step", "5", "--json"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    };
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
    let incomplete = step_five();
    assert_eq!(incomplete["success_red"], "no data", "{incomplete}");
    assert!(incomplete["success_red_reason"]
        .as_str()
        .unwrap()
        .contains("fewer than 10"));
    finish(&mut tasks);
    let full = measure();
    // 11 finished: 9 goal and 2 upkeep. One goal task is the rebuild's own.
    assert_eq!(full["goal_percent_without_rebuild"], 80.0);
    let all = full["goal_percent"].as_f64().unwrap();
    assert!((all - 900.0 / 11.0).abs() < 0.001, "{all}");
    let complete = step_five();
    assert_eq!(complete["goal_percent_without_rebuild"], 80.0);
    assert_eq!(complete["success_red"], 0, "{complete}");

    // A damaged record cannot carry a previous pass into the next reading.
    let file = home.data.join("work/allowance.yaml");
    std::fs::write(&file, "alpha#1: {kind: goal}\n").unwrap();
    let damaged = step_five();
    assert_eq!(damaged["success_red"], "no data", "{damaged}");
    assert!(damaged["success_red_reason"]
        .as_str()
        .unwrap()
        .contains("work/allowance.yaml"));
}

#[test]
fn stale_snapshot_never_reopens_a_finished_task() {
    let home = home();
    let tasks = queue();
    launch(&home, "alpha#1", &tasks);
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

fn upkeep_pair() -> Value {
    json!([{"project":"gamma","tasks":[{"number":21},{"number":22}]}])
}

fn refused(home: &common::Home, args: &[&str], tasks: &Value) {
    let output = command(home, args, tasks);
    assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
}

#[test]
fn competing_processes_win_one_upkeep_place() {
    race(upkeep_pair(), ["gamma#21", "gamma#22"]);
}

#[test]
fn competing_processes_win_one_goal_task() {
    race(queue(), ["alpha#1", "alpha#1"]);
}

fn race(tasks: Value, keys: [&str; 2]) {
    let home = home();
    let input = home.home.join("tasks.json");
    std::fs::write(&input, tasks.to_string()).unwrap();
    let racers: Vec<_> = keys
        .map(|task| {
            common::native_command(&home, &["work", "rank", "--json", "--tasks"])
                .arg(&input)
                .args(["--reserve", task])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .into_iter()
        .map(|child| child.wait_with_output().unwrap().status.code())
        .collect();
    assert_eq!(racers.iter().filter(|code| **code == Some(0)).count(), 1);
    assert_eq!(racers.iter().filter(|code| **code == Some(2)).count(), 1);
}

#[test]
fn a_failed_launch_is_retried_and_a_stale_handle_changes_nothing() {
    let home = home();
    let tasks = upkeep_pair();
    let old = reserve(&home, "gamma#21", &tasks);
    refused(&home, &["--reserve", "gamma#21"], &tasks);
    refused(&home, &["--finished", "gamma#21"], &tasks);
    let preview = report(&home, &[], &tasks);
    assert!(preview["tasks"].as_array().unwrap().is_empty(), "{preview}");
    assert_eq!(preview["places"][0]["handle"], old.as_str());
    let free = report(&home, &["--release", "gamma#21", "--handle", &old], &tasks);
    assert_eq!(free["released"], true);
    let new = reserve(&home, "gamma#21", &tasks);
    for option in ["--release", "--started"] {
        refused(&home, &[option, "gamma#21", "--handle", &old], &tasks);
    }
    report(&home, &["--started", "gamma#21", "--handle", &new], &tasks);
    refused(&home, &["--release", "gamma#21", "--handle", &new], &tasks);
    refused(&home, &["--reserve", "gamma#21"], &tasks);
    // The holder relaunches a stopped worker in the same place.
    let again = report(&home, &["--reserve", "gamma#21", "--handle", &new], &tasks);
    let again = again["handle"].as_str().unwrap();
    report(&home, &["--release", "gamma#21", "--handle", again], &tasks);
    refused(&home, &["--reserve", "gamma#22"], &tasks);
}

#[test]
fn a_stopped_worker_can_continue_an_open_pr_once() {
    let home = home();
    let mut tasks = json!([{"project":"gamma","tasks":[
        {"number":21,"state":"open"},
        {"number":22,"state":"open","open_pr":true}
    ]}]);
    let previous = launch(&home, "gamma#21", &tasks);
    let foreign = launch(&home, "alpha#1", &queue());
    tasks[0]["tasks"][0]["open_pr"] = json!(true);
    common::strict("2027-01-04T12:00:00");
    assert!(picked(&home, "5", &tasks).is_empty());
    for (key, handle) in [
        ("gamma#21", "invalid"),
        ("gamma#21", foreign.as_str()),
        ("gamma#22", previous.as_str()),
    ] {
        refused(&home, &["--reserve", key, "--handle", handle], &tasks);
    }
    refused(&home, &["--reserve", "gamma#21"], &tasks);
    refused(&home, &["--reserve", "gamma#22"], &tasks);
    let resume = ["--reserve", "gamma#21", "--handle", previous.as_str()];
    for (key, value) in [
        ("state", json!("closed")),
        ("blocked", json!(true)),
        ("assignees", json!(["other-worker"])),
        ("open_pr", json!("unknown")),
    ] {
        let mut unavailable = tasks.clone();
        unavailable[0]["tasks"][0][key] = value;
        refused(&home, &resume, &unavailable);
    }

    let held = report(&home, &resume, &tasks);
    assert_eq!(held["kind"], "upkeep");
    let next = held["handle"].as_str().unwrap();
    assert_ne!(next, previous);
    refused(&home, &resume, &tasks);
    refused(&home, &["--reserve", "gamma#21", "--handle", next], &tasks);
    report(&home, &["--release", "gamma#21", "--handle", next], &tasks);
    refused(&home, &resume, &tasks);
    let retry = report(&home, &["--reserve", "gamma#21", "--handle", next], &tasks);
    let next = retry["handle"].as_str().unwrap();
    let confirmed = report(&home, &["--started", "gamma#21", "--handle", next], &tasks);
    assert_eq!(confirmed["started"], "2026-12-30");
    report(&home, &["--finished", "gamma#21"], &tasks);
    refused(&home, &["--reserve", "gamma#21", "--handle", next], &tasks);
}

#[test]
fn unconfirmed_goals_earn_no_upkeep_place() {
    let home = home();
    let tasks = queue();
    launch(&home, "gamma#21", &tasks);
    for number in 1..=4 {
        reserve(&home, &format!("alpha#{number}"), &tasks);
    }
    refused(&home, &["--reserve", "gamma#22"], &tasks);
}

#[test]
fn unreadable_settings_reserve_nothing_after_a_spent_week() {
    let home = home();
    let tasks = upkeep_pair();
    launch(&home, "gamma#21", &tasks);
    let config = home.data.join("work/ranking.yaml");
    std::fs::write(&config, "projects: [broken\n").unwrap();
    refused(&home, &["--reserve", "gamma#22"], &tasks);
    assert_eq!(picked(&home, "5", &tasks), [22]);
    std::fs::write(&config, "enabled: false\n").unwrap();
    reserve(&home, "gamma#22", &tasks);
}

#[test]
fn a_correction_at_finish_changes_the_share_and_keeps_the_place_used() {
    let home = home();
    let mut tasks = queue();
    tasks[0]["tasks"]
        .as_array_mut()
        .unwrap()
        .push(json!({"number":31}));
    launch(&home, "alpha#31", &tasks);
    let label = ["work", "label", "--project", "alpha", "--number", "31"];
    let output = common::native_command(&home, &label)
        .args(["--kind", "goal", "--worker", "cheap"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let done = report(&home, &["--finished", "alpha#31"], &tasks);
    assert_eq!(
        (&done["kind"], &done["finish_kind"]),
        (&json!("upkeep"), &json!("goal"))
    );
    refused(&home, &["--reserve", "gamma#21"], &tasks);
    for number in 1..=9 {
        let task = format!("alpha#{number}");
        launch(&home, &task, &tasks);
        report(&home, &["--finished", &task], &tasks);
    }
    let output = common::native_command(&home, &["work", "measure", "--json"])
        .output()
        .unwrap();
    let measure: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(measure["goal_percent"], 100.0, "{measure}");
}

#[test]
fn failed_screen_keeps_explicit_links_without_overriding_the_owner() {
    let home = home();
    let tasks = queue();
    std::fs::write(home.data.join("work/labels.yaml"),
        "alpha:\n  '1': {kind: upkeep, worker: cheap, fallback: true, digest: offline}\n  '2': {kind: upkeep, worker: cheap, fallback: true, digest: offline}\n  '3': {kind: upkeep, worker: cheap, owner: true}\n").unwrap();
    assert_eq!(picked(&home, "2", &tasks), [1, 2]);
    for key in ["alpha#1", "alpha#2"] {
        launch(&home, key, &tasks);
    }
    let preview = report(&home, &[], &tasks);
    assert_eq!(preview["tasks"][0]["number"], 4);
    assert_eq!(preview["places"].as_array().unwrap().len(), 2);
}

#[test]
fn working_tasks_do_not_take_a_ready_place() {
    let home = home();
    let tasks = queue();
    launch(&home, "alpha#1", &tasks);
    assert_eq!(picked(&home, "1", &tasks), [2]);
    refused(&home, &["--reserve", "alpha#1"], &tasks);
}

#[test]
fn unreadable_corrections_block_a_finish_until_repaired() {
    let home = home();
    let tasks = queue();
    launch(&home, "alpha#1", &tasks);
    let file = home.data.join("work/labels.yaml");
    std::fs::write(&file, "alpha: [broken\n").unwrap();
    refused(&home, &["--finished", "alpha#1"], &tasks);
    std::fs::write(
        &file,
        "alpha:\n  '1': {kind: upkeep, worker: cheap, owner: true}\n",
    )
    .unwrap();
    let finished = report(&home, &["--finished", "alpha#1"], &tasks);
    assert_eq!(finished["recorded"], true);
    assert_eq!(finished["finish_kind"], "upkeep");
}

#[test]
fn reservation_crosses_the_week_without_spending_twice() {
    let home = home();
    let tasks = upkeep_pair();
    let handle = reserve(&home, "gamma#21", &tasks);
    common::strict("2027-01-04T12:00:00");
    refused(&home, &["--reserve", "gamma#22"], &tasks);
    let receipt = report(
        &home,
        &["--started", "gamma#21", "--handle", &handle],
        &tasks,
    );
    assert_eq!(receipt["started"], "2027-01-04");
    refused(&home, &["--reserve", "gamma#22"], &tasks);
    common::strict("2027-01-11T12:00:00");
    assert_eq!(picked(&home, "1", &tasks), [22]);
}

#[test]
fn offline_screen_does_not_reuse_a_previous_goal() {
    let home = home();
    let mut tasks = queue();
    tasks[0]["tasks"][0]["goal_link"] = json!("former goal");
    std::fs::write(
        home.data.join("work/labels.yaml"),
        "alpha:\n  '1': {kind: upkeep, worker: cheap, fallback: true, digest: offline}\n",
    )
    .unwrap();
    assert_eq!(picked(&home, "1", &tasks), [2]);
}

#[test]
fn a_confirmed_start_is_listed_as_started() {
    let home = home();
    let tasks = upkeep_pair();
    let handle = reserve(&home, "gamma#21", &tasks);
    assert_eq!(report(&home, &[], &tasks)["places"][0]["state"], "reserved");
    report(
        &home,
        &["--started", "gamma#21", "--handle", &handle],
        &tasks,
    );
    assert_eq!(report(&home, &[], &tasks)["places"][0]["state"], "started");
}

#[test]
fn a_refused_reservation_says_why_the_task_is_unavailable() {
    let home = home();
    let tasks = json!([{"project":"gamma","tasks":[
        {"number":21,"blocked":true},
        {"number":22,"labels":["blocked"]},
        {"number":23,"assigned":true},
        {"number":24,"assignees":["owner"]},
        {"number":25},
        {"number":26,"state":"closed"},
        {"number":27,"open_pr":true}
    ]}]);
    launch(&home, "gamma#25", &tasks);
    report(&home, &["--finished", "gamma#25"], &tasks);
    let causes = ["blocked", "assigned", "finished", "closed", "open pr"];
    for (number, cause) in [
        (21, "blocked"),
        (22, "blocked"),
        (23, "assigned"),
        (24, "assigned"),
        (25, "finished"),
        (26, "closed"),
        (27, "open pr"),
    ] {
        let task = format!("gamma#{number}");
        let output = command(&home, &["--reserve", &task], &tasks);
        assert_eq!(output.status.code(), Some(2), "{task}: {output:?}");
        let message = String::from_utf8(output.stderr).unwrap().to_lowercase();
        for word in causes {
            assert_eq!(message.contains(word), word == cause, "{task}: {message}");
        }
    }
}
