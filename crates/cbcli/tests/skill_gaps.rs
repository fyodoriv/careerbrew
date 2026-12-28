//! Five gaps in the skill texts: #220, #822, #29, #16 and #59. Each test
//! holds the rule in the skill that teaches it, and for #822 also runs the
//! commands the day planner names.
mod port_home;

use port_home::Home;

const NOW: &str = "2026-10-28T09:00:00";

fn text(name: &str) -> String {
    let path = format!("{}/../../{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).unwrap()
}

fn holds(name: &str, phrases: &[&str]) {
    let got = text(name);
    for phrase in phrases {
        assert!(got.contains(phrase), "{name}: {phrase}");
    }
}

#[test]
fn the_work_day_repairs_setup_and_starts_while_it_asks() {
    holds(
        "skills/careerbrew-work-day/SKILL.md",
        &[
            "Do each safe setup repair without asking",
            "start the start gate and each ready step in the same turn that asks",
        ],
    );
    holds(
        "commands/work.md",
        &["do each safe setup repair without asking"],
    );
}

#[test]
fn every_day_planner_command_does_what_the_skill_says() {
    holds(
        "skills/careerbrew-day-planner/SKILL.md",
        &[
            "--source agent --why",
            "careerbrew day accept <inbox id>",
            "has no done command",
            "careerbrew work project gate <project> tool",
        ],
    );
    let home = Home::new(&[("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n")]);
    let run = |args: &[&str]| home.run_with(NOW, &[], args);
    let add = ["work", "task", "Synthetic note", "--source", "agent"];
    let (code, out, err) = run(&add);
    assert_ne!(code, 0, "no --why: {out}{err}");
    assert!(
        format!("{out}{err}").contains("an agent-added task needs --why"),
        "{out}{err}"
    );
    let (code, out, err) = run(&[&add[..], &["--why", "synthetic cause"]].concat());
    assert_eq!(code, 0, "{out}{err}");
    // `day plan` prints counts, not titles: read the saved plan.
    let planned = || {
        let (code, out, err) = run(&["day", "plan"]);
        assert_eq!(code, 0, "{out}{err}");
        let plan: serde_json::Value =
            serde_json::from_str(&home.read("day/plan-2026-10-28.json")).unwrap();
        plan["schedule"].to_string().contains("Synthetic note")
    };
    assert!(!planned(), "a waiting task is not in the plan");
    let (code, inbox, err) = run(&["day", "inbox"]);
    assert_eq!(code, 0, "{inbox}{err}");
    let saved: serde_json::Value = serde_json::from_str(&home.read("day/inbox.json")).unwrap();
    let item = saved["items"]
        .as_array()
        .and_then(|items| items.iter().find(|item| item["kind"] == "agent-task"))
        .unwrap_or_else(|| panic!("not in the inbox: {inbox}"));
    let id = item["id"].as_str().unwrap();
    let (code, out, err) = run(&["day", "accept", id]);
    assert_eq!(code, 0, "{inbox}{out}{err}");
    assert!(planned(), "the accepted task is in the plan");
    let task = item["data"]["task"].as_str().unwrap();
    let done = || home.read("work/tasks.yaml").contains("status: done");
    assert!(!done(), "the task is open before work done");
    let (code, out, err) = run(&["work", "done", task, "0.5"]);
    assert_eq!(code, 0, "a task id closes: {out}{err}");
    assert!(done(), "work done saves the status");
    let (code, out, err) = run(&["work", "done", "goal:cards", "0.5"]);
    assert_ne!(code, 0, "a study block has no done command: {out}{err}");
    assert!(
        format!("{out}{err}").contains("unknown task goal:cards"),
        "{out}{err}"
    );
}

#[test]
fn a_finished_session_asks_once_to_wrap_up() {
    for skill in ["careerbrew-work-day", "careerbrew-indie"] {
        holds(
            &format!("skills/{skill}/SKILL.md"),
            &[
                "Never detach a session to sort it",
                "It then saves one \"Wrap up?\" ask",
            ],
        );
    }
}

#[test]
fn a_blocker_is_posted_once_and_only_where_the_owner_allows_it() {
    holds(
        "skills/careerbrew-work-day/SKILL.md",
        &[
            "keep trying safe ways round",
            "Never post a blocker: the owner sends it",
            "Draft it only when the project's standing rules say `post_blockers: true`",
            "One draft per blocker",
            "an edit, not a second post",
        ],
    );
    holds("docs/integrations.md", &["the session never posts it"]);
}

#[test]
fn thread_help_stays_on_the_ask_and_the_judge_checks_it() {
    for skill in ["careerbrew-work-companion", "careerbrew-live-feed"] {
        holds(
            &format!("skills/{skill}/SKILL.md"),
            &[
                "check that the user understands the core problem",
                "Answer only the ask",
                "Draft only when the user asks, or someone asks the user directly",
                "Stop once an owner takes the work over",
            ],
        );
    }
    holds(
        "skills/careerbrew-work-day/SKILL.md",
        &[
            "the user can explain each sentence",
            "answers the question asked, with no unrequested research",
        ],
    );
}
