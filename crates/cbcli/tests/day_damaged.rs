//! Native stops on damaged saved day records (#1995).
mod port_home;
use careerbrew_web::{http::Request, server::Outcome};
use port_home::Home;
use serde_json::{json, Value};

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const NOW: &str = "2026-12-07T10:00:00";
const TASKS: &str = "work/tasks.yaml";
const GOALS: &str = "goals.yaml";
const LOOPS: &str = "day/loops.json";
const ALL: &[&str] = &["end", "log", "next", "plan"];

fn tree(root: &Path) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    let mut entries = vec![];
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            entries.extend(tree(&path));
            entries.push((path, None));
        } else {
            entries.push((path.clone(), Some(fs::read(path).unwrap())));
        }
    }
    entries.sort();
    entries
}

fn fixture(file: &str, text: &str) -> Home {
    let home = Home::new(&[
        ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
        (file, text),
    ]);
    let trap = home.base.join("trap");
    fs::write(
        &trap,
        "#!/bin/sh\necho called >> \"$HOME/called\"\nexit 9\n",
    )
    .unwrap();
    fs::set_permissions(&trap, fs::Permissions::from_mode(0o700)).unwrap();
    for tool in [
        "python", "python3", "open", "xdg-open", "curl", "sendmail", "gh",
    ] {
        std::os::unix::fs::symlink(&trap, home.base.join(tool)).unwrap();
    }
    home
}

fn refuses(file: &str, text: &str, commands: &[&str], detail: &str) -> Home {
    let home = fixture(file, text);
    check_stop(&home, file, commands, detail);
    home
}

fn check_stop(home: &Home, file: &str, commands: &[&str], detail: &str) {
    let before = tree(&home.data);
    let path = format!("{}:/usr/bin:/bin", home.base.display());
    let trap = home.base.join("trap");
    let trap = trap.to_str().unwrap();
    let proxy = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    proxy.set_nonblocking(true).unwrap();
    let url = format!("http://{}", proxy.local_addr().unwrap());
    let env = [
        ("CAREERBREW_NATIVE_PYTHON", trap),
        ("BROWSER", trap),
        ("PATH", path.as_str()),
        ("http_proxy", &url),
        ("https_proxy", &url),
    ];
    for command in commands {
        let (code, out, err) = home.run_with(NOW, &env, &["day", command]);
        assert_eq!(code, 1, "{command}: {out}{err}");
        assert!(out.is_empty(), "{command}: {out}");
        assert_eq!(
            err,
            format!("error: {file}, {detail}. Nothing was changed.\n"),
            "{command}"
        );
        assert_eq!(tree(&home.data), before, "{command}");
        assert!(!home.base.join("called").exists());
        assert!(matches!(proxy.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock));
    }
}

#[test]
fn sealed_tasks_name_the_item_instead_of_a_plaintext_line() {
    let home = fixture(TASKS, "");
    fs::remove_file(home.data.join(".plaintext")).unwrap();
    let key = home.base.join("backup.key");
    let keys = |create| careerbrew_vault::synthetic::key_for_data(&home.data, &key, create);
    let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
    let path = home.data.join(TASKS);
    store
        .write_text(
            &path,
            "tasks:\n- {id: t001, title: First}\n- {id: t002, title: 3}\n",
        )
        .unwrap();
    assert!(fs::read(path).unwrap().starts_with(careerbrew_vault::MAGIC));
    check_stop(
        &home,
        TASKS,
        ALL,
        "item 2, key title: title must be text (fix: write the task title in quotes)",
    );
}

#[test]
fn damaged_tasks_and_goals_stop_before_planning() {
    for id in ["4", "2.5", "''"] {
        refuses(
            TASKS,
            &format!("tasks:\n- title: Private\n  id: {id}\n"),
            ALL,
            "line 3: id must be nonempty text (fix: give the task a unique text id)",
        );
    }
    for title in ["", ", title: 7"] {
        refuses(
            TASKS,
            &format!("tasks:\n- {{id: t001{title}}}\n"),
            ALL,
            "line 2: title must be text (fix: write the task title in quotes)",
        );
    }
    for topics in ["Private", "[ok, 7]"] {
        refuses(
            GOALS,
            &format!("queue:\n- kind: custom\n  topics: {topics}\n"),
            ALL,
            "line 3: topics must be a list of texts (fix: write topics as a list of quoted texts)",
        );
    }
    for minutes in ["'_30'", "'3__0'", "'30_'", "'+_30'"] {
        refuses(GOALS, &format!("queue:\n- kind: custom\n  minutes_per_day: {minutes}\n"), ALL,
            "line 3: minutes_per_day must be a whole number with underscores only between digits (fix: write minutes_per_day: 30)");
    }
    for minutes in ["1000001", "'2000000'", "'1_000_001'", "1.0e+19"] {
        refuses(GOALS, &format!("queue:\n- kind: custom\n  minutes_per_day: {minutes}\n"), ALL,
            "line 3: minutes_per_day must be a whole number from 10 to 600 (fix: write minutes_per_day: 30)");
    }
    for date in ["'2027-13-01'", "2027-02-29"] {
        refuses(
            GOALS,
            &format!("queue:\n- kind: custom\n  date: {date}\n"),
            ALL,
            "line 3: date is not a calendar date (fix: write the date as '2026-12-31')",
        );
    }
    refuses(
        GOALS,
        "upcoming:\n  kind: custom\n  date: '2026-12-07'\n  title: false\n",
        ALL,
        "line 4: title must be text or a whole number (fix: write the goal title in quotes)",
    );
    let home = refuses(
        GOALS,
        "queue:\n- {kind: custom, title: First}\n- title: Later\n",
        ALL,
        "line 3: kind is missing (fix: add kind: custom to the goal)",
    );
    home.write(
        GOALS,
        "queue:\n- {kind: custom, title: First}\n- {title: Later, kind: custom}\n",
    );
    home.ok(NOW, &["day", "plan"]);
}

#[test]
fn saved_goal_minutes_size_the_planned_study_blocks() {
    // Promotion splits the budget equally, with a ten-minute minimum per block.
    for (minutes, first_end, second_end) in [
        ("3_0", "10:15", "10:35"),
        ("'3_0'", "10:15", "10:35"),
        ("'  +4_0  '", "10:20", "10:45"),
        ("' -3_0 '", "10:10", "10:25"),
        ("'1_2_0'", "11:00", "12:05"),
    ] {
        let goal = format!("queue:\n- id: g1\n  kind: promotion\n  title: Practice\n  minutes_per_day: {minutes}\n");
        let home = fixture(GOALS, &goal);
        home.ok(NOW, &["day", "plan"]);
        let plan: Value = serde_json::from_str(&home.read("day/plan-2026-12-07.json")).unwrap();
        let blocks = plan["schedule"].as_array().unwrap();
        assert_eq!(blocks.len(), 2, "{minutes}: {plan}");
        assert_eq!(blocks[0]["task"], "goal:promotion");
        assert_eq!(blocks[1]["task"], "goal:cards");
        assert_eq!(&blocks[0]["start"].as_str().unwrap()[11..16], "10:00");
        assert_eq!(
            &blocks[0]["end"].as_str().unwrap()[11..16],
            first_end,
            "{minutes}"
        );
        assert_eq!(
            &blocks[1]["end"].as_str().unwrap()[11..16],
            second_end,
            "{minutes}"
        );
        assert_eq!(home.read(GOALS), goal);
    }
}

#[test]
fn empty_check_documents_mean_no_checks() {
    for command in ["plan", "log", "end"] {
        for text in ["", "# No recurring checks yet\n"] {
            let home = fixture("work/checks.yaml", text);
            home.ok(NOW, &["day", command]);
            assert_eq!(home.read("work/checks.yaml"), text);
        }
    }
}

#[test]
fn rebuilding_a_dated_log_checks_that_days_plan() {
    let args = ["day", "log", "--date", "2026-12-04"];
    let broken = r#"{"schedule":[{"task":"t001","start":"09:00","end":"10:00"}]}"#;
    let old = "day/plan-2026-12-04.json";
    let home = fixture(old, broken);
    let before = tree(&home.data);
    let (code, _, err) = home.run(NOW, &args);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains(old) && err.contains("invalid reason"), "{err}");
    assert_eq!(tree(&home.data), before);

    let home = fixture("day/plan-2026-12-07.json", broken);
    home.ok(NOW, &args);
    assert!(home.data.join("day/log-2026-12-04.md").is_file());
}

#[test]
fn unavailable_local_time_does_not_hide_a_broken_loop() {
    let home = fixture(LOOPS, r#"{"loops":[1]}"#);
    home.write(
        "settings.yaml",
        "timezone: America/Toronto\nrun_pages: false\n",
    );
    // The local clock skips this minute at the spring transition.
    let (code, _, err) = home.run("2026-03-08T02:30:00", &["day", "log"]);
    assert_eq!(code, 1, "{err}");
    assert!(err.contains(LOOPS), "{err}");
}

#[test]
fn loops_stop_log_and_end_until_restored() {
    let home = refuses(LOOPS, r#"{"loops":[1]}"#, &["end","log"],
        "item 1, key loops: invalid loops field in the loop record (fix: restore the file from a backup)");
    refuses(
        LOOPS,
        "{\n\"loops\":[{\"id\":\"private\",\n\"kind\":\"bad\"}]}",
        &["end", "log"],
        "line 3: invalid kind field in the loop record (fix: restore the file from a backup)",
    );
    home.write(LOOPS, r#"{"loops":[]}"#);
    home.ok(NOW, &["day", "log"]);
}

#[test]
fn proposed_ids_are_text_and_unique() {
    let row = |id: &str| {
        format!("- {{id: {id}, title: Private, source: agent, why: Synthetic, status: proposed}}\n")
    };
    for id in ["1", "2.3", "true", "null"] {
        refuses(
            TASKS,
            &format!("tasks:\n{}", row(id)),
            &["inbox"],
            "line 2: id must be text (fix: give the task a unique text id)",
        );
    }
    refuses(
        TASKS,
        &format!(
            "tasks:\n{}- {{id: t001, title: Existing, status: open}}\n",
            row("t001")
        ),
        &["inbox"],
        "line 2: id repeats another task id (fix: give the task a unique text id)",
    );
    let home = refuses(
        TASKS,
        &format!("tasks:\n{0}{0}", row("t001")),
        &["inbox"],
        "line 3: id repeats another task id (fix: give the task a unique text id)",
    );
    home.write(TASKS, &format!("tasks:\n{}{}", row("t001"), row("t002")));
    home.ok(NOW, &["day", "inbox"]);

    let shown = fixture(TASKS, &format!("tasks:\n{}", row(r#""private\nprivate""#)));
    let plugin = shown.base.join("test-policy");
    fs::create_dir(&plugin).unwrap();
    fs::write(plugin.join("careerbrew-plugin.yaml"), "name: test-policy\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic policy.\npolicy:\n  agent_may_read_business: true\n").unwrap();
    shown.ok(NOW, &["plugin", "add", plugin.to_str().unwrap()]);
    check_stop(
        &shown,
        TASKS,
        &["inbox"],
        "line 2: id contains a line break (fix: write the id on one line)",
    );
}

fn post_task(home: &Home, due: &Value) {
    let body = serde_json::to_vec(&json!({"title":"Example","due": due})).unwrap();
    let request = Request {
        method: "POST".into(),
        target: "/api/tasks".into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("Content-Length".into(), body.len().to_string()),
            ("X-Careerbrew-Token".into(), "synthetic-token".into()),
        ],
        http09: false,
    };
    let Outcome::Answer(response) = home.front(NOW).handle(&request, &body) else {
        panic!("forwarded due {due}");
    };
    assert_eq!(response.status, 200, "{due}");
    let reply: Value = serde_json::from_slice(&response.body).unwrap();
    let saved = careerbrew_setup::value::yaml_read(&home.read(TASKS)).unwrap();
    assert_eq!(reply["task"].get("due"), Some(due));
    assert_eq!(saved["tasks"][1].get("due"), Some(due));
}

#[test]
fn api_dates_raise_urgency_and_empty_values_leave_the_order_alone() {
    for (due, tomorrow) in [
        (json!(20261208), true),
        (json!("20261208"), true),
        (json!("2026-W50-2"), true),
        (json!("2026-12-08"), true),
        (json!(null), false),
        (json!(""), false),
        (json!(false), false),
        (json!(0), false),
        (json!(0.0), false),
        (json!([]), false),
        (json!({}), false),
    ] {
        // Only the three-point bonus can beat the first task's urgency of five.
        let home = fixture(TASKS, "tasks:\n- id: t001\n  title: Control\n  impact: 3\n  urgency: 5\n  estimate_h: 1.0\n  status: open\n");
        post_task(&home, &due);
        let before = home.read(TASKS);
        home.ok(NOW, &["day", "plan"]);
        let plan: Value = serde_json::from_str(&home.read("day/plan-2026-12-07.json")).unwrap();
        let schedule = &plan["schedule"];
        let index = usize::from(!tomorrow);
        assert_eq!(schedule[index]["task"], "t002", "{due}: {plan}");
        assert_eq!(schedule[1 - index]["task"], "t001");
        let reason = if tomorrow {
            format!(
                "due {}; impact 3",
                due.as_str().map_or_else(|| due.to_string(), str::to_owned)
            )
        } else {
            "impact 3".to_owned()
        };
        assert_eq!(schedule[index]["reason"], reason);
        if tomorrow {
            let (status, focus) = home.get(NOW, "/api/focus/now").unwrap();
            assert_eq!(status, 200);
            let first = &focus["horizon"]["items"][0];
            assert_eq!(first["ref"], "t002");
            assert!(
                first["why"]
                    .as_str()
                    .unwrap()
                    .contains("urgency 3 + 3 because it is due in 1 day"),
                "{focus}"
            );
        }
        home.ok(NOW, &["day", "next"]);
        for path in ["/api/week", "/api/today"] {
            assert_eq!(home.get(NOW, path).unwrap().0, 200, "{path}: {due}");
        }
        assert_eq!(home.read(TASKS), before);
    }
}
