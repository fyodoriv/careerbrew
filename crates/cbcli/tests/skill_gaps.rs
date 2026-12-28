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
    let home = Home::new(&[]);
    let run = |args: &[&str]| home.run_with(NOW, &[], args);
    let add = ["work", "task", "Synthetic note", "--source", "agent"];
    let (code, out, err) = run(&add);
    assert_ne!(code, 0, "no --why: {out}{err}");
    let (code, out, err) = run(&[&add[..], &["--why", "synthetic cause"]].concat());
    assert_eq!(code, 0, "{out}{err}");
    let planned = || {
        let (code, out, err) = run(&["day", "next"]);
        assert_eq!(code, 0, "{out}{err}");
        out.contains("Synthetic note")
    };
    assert_eq!(run(&["day", "plan"]).0, 0);
    assert!(!planned(), "a waiting task is not in the plan");
    let (code, inbox, err) = run(&["day", "inbox"]);
    assert_eq!(code, 0, "{inbox}{err}");
    let line = inbox
        .lines()
        .find(|line| line.contains("Synthetic note"))
        .unwrap_or_else(|| panic!("not in the inbox: {inbox}"));
    let id = line.split_whitespace().next().unwrap();
    let (code, out, err) = run(&["day", "accept", id]);
    assert_eq!(code, 0, "{inbox}{out}{err}");
    assert_eq!(run(&["day", "plan"]).0, 0);
    assert!(planned(), "the accepted task is in the plan");
    let (code, out, err) = run(&["work", "done", "goal:cards", "0.5"]);
    assert_ne!(code, 0, "a study block has no done command: {out}{err}");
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
            "say `post_blockers: true`",
            "else save a draft",
            "Never post twice in a row",
        ],
    );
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
