//! The `rust-30` native handler (`work growth`, US-133). The report, the idea
//! and the evening counts live only in Rust, so these cases check the native
//! output, not a Python twin. Route key: "work.growth".
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
use common::{
    observe, observe_configured, observe_current, prepare_setup, strict, Home, Observed, Setup,
    Side,
};

const NOW: &str = "2026-11-20T09:00:00";
const CORPORATE: (&str, &str) = ("machine.yaml", "role: corporate\n");
const GOAL: (&str, &str) = (
    "goals.yaml",
    "queue:\n- id: g1\n  kind: grow\n  title: Grow into AI engineering\n  topics: [ai engineering]\n  minutes_per_day: 30\n  set_at: '2026-10-01T09:00:00+00:00'\n",
);
const TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- {id: t001, title: Add LLM timeouts and retries, status: done, actual_h: 1.0, done_at: '2026-11-20T08:00:00'}\n- {id: t002, title: Fix the login redirect, status: done, actual_h: 3.0, done_at: '2026-11-20T08:00:00'}\n- {id: t003, title: Add vector search to the docs, status: open, estimate_h: 2.0}\n- {id: t004, title: Rename a table, status: open, estimate_h: 2.0}\n",
);

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    strict(NOW);
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

fn served(home: &Home, args: &[&str]) -> Observed {
    let got = observe_current(home, args, &Side::Native);
    assert_eq!(got.code, Some(0), "{args:?}: {}", got.stdout);
    got
}

fn has(text: &str, parts: &[&str]) {
    for part in parts {
        assert!(text.contains(part), "missing {part:?} in {text}");
    }
}

/// `work growth --json` on the home as it was built.
fn json(home: &Home) -> String {
    observe(home, &["work", "growth", "--json"], &Side::Native).stdout
}

#[test]
fn without_a_goal_it_only_names_the_command_that_sets_one() {
    let home = home("growth-none", &[CORPORATE]);
    assert_eq!(report(&home).get("lane"), Some(&serde_json::Value::Null));
    has(
        &json(&home),
        &["{\"goal\": null, \"suggest\": \"careerbrew goals set"],
    );
    has(
        &served(&home, &["work", "growth"]).stdout,
        &["No growth goal yet"],
    );
    let idea = served(&home, &["work", "growth", "--propose"]);
    has(&idea.stdout, &["no new growth idea today"]);
    let recorded = served(&home, &["work", "growth", "--record-day"]);
    assert!(!recorded.files.iter().any(|f| f.starts_with("growth/")));
}

const STUDIED: (&str, &str) = (
    "teach/steps.jsonl",
    r#"{"at":"2026-11-20T08:00:00+00:00","outcome":"done","seconds":600}
"#,
);

#[test]
fn the_day_plan_does_not_offer_a_second_budget_after_a_learning_goal() {
    let home = home(
        "growth-study",
        &[CORPORATE, TASKS, STUDIED, (".plaintext", "")],
    );
    let goals = home.data.join("goals.yaml");
    let queue = |date: &str, kind: &str| {
        let first = format!("- {{id: g2, kind: {kind}, title: Study, date: '{date}', topics: [], minutes_per_day: 10}}\n");
        std::fs::write(
            &goals,
            GOAL.1.replacen("queue:\n", &format!("queue:\n{first}"), 1),
        )
        .unwrap();
    };
    queue("2026-11-21", "learn");
    let day = served(&home, &["day", "run", "--json"]);
    let plan: serde_json::Value = serde_json::from_str(&day.stdout).unwrap();
    let growth = &plan["growth"];
    assert!(growth["goal"].is_object(), "{growth}");
    assert!(growth["moves"][0].is_object());
    assert!(growth["order"][0]["id"].is_string());
    assert_eq!(growth.get("lane"), Some(&serde_json::Value::Null));
    has(
        &served(&home, &["teach", "next"]).stdout,
        &["That is today's study time. Well done."],
    );

    for (date, kind) in [
        ("2026-11-19", "learn"),
        ("2026-11-21", "promotion"),
        ("2026-11-21", "custom"),
    ] {
        queue(date, kind);
        let got = served(&home, &["work", "growth", "--json"]);
        let report: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
        assert_eq!(report["lane"]["minutes_left"], 20, "{date} {kind}");
    }
}

#[test]
fn unreadable_goals_do_not_look_like_an_empty_queue() {
    let home = home("growth-bad-goals", &[CORPORATE, ("goals.yaml", "queue: [")]);
    let got = observe_current(&home, &["work", "growth", "--json"], &Side::Native);
    assert_eq!(got.code, Some(1));
    assert!(!got.stdout.contains("goals set"));
}

#[test]
fn a_goal_gives_the_share_the_moves_and_the_lane() {
    let home = home("growth-goal", &[CORPORATE, GOAL, TASKS]);
    let report = json(&home);
    has(
        &report,
        &[
            "\"now\": 25, \"now_why\": null, \"open\": 50, \"open_why\": null, \"target\": 20",
            "\"id\": \"t003\", \"area\": \"retrieval\"",
            "\"area\": \"python\", \"move\"",
            "\"lane\": {\"id\": \"ai-lessons\", \"title\": \"AI lessons\", \"minutes\": 30",
        ],
    );
    assert!(!report.contains("Add vector search"), "no task title");
    // Intentional difference from Python (#3161): the daily chat verifies the turn.
    assert!(report.contains("careerbrew work teacher --session"));
    assert!(!report.contains("teach complete"));
    has(
        &served(&home, &["work", "growth"]).stdout,
        &["25%; target 20%", "Next moves:"],
    );
}

#[test]
fn one_idea_a_day_waits_in_the_inbox_and_the_day_keeps_counts() {
    let home = home("growth-keep", &[CORPORATE, GOAL, TASKS]);
    json(&home);
    let first = served(&home, &["work", "growth", "--propose"]);
    has(&first.stdout, &["proposed t005:", "waits in your inbox"]);
    assert!(first.files.iter().any(|f| f.starts_with("day/inbox.json ")));
    has(
        &first.events.join("\n"),
        &["growth.idea", "day.inbox.suggest"],
    );
    let again = served(&home, &["work", "growth", "--propose"]);
    has(&again.stdout, &["no new growth idea today"]);
    served(&home, &["work", "growth", "--record-day"]);
    let twice = served(&home, &["work", "growth", "--record-day"]);
    assert!(twice
        .files
        .iter()
        .any(|f| f.starts_with("growth/days.jsonl ")));
    has(&twice.events.join("\n"), &["growth.day"]);
    has(
        &served(&home, &["work", "growth"]).stdout,
        &["by week, last 4: 0/0, 0/0, 0/0, 1/4"],
    );
}

#[test]
fn an_unreadable_plan_of_yesterday_stops_the_report() {
    let odd = ("day/plan-2026-11-19.json", "{\"schedule\": 5}");
    let home = home(
        "growth-odd-plan",
        Box::leak(Box::new([CORPORATE, GOAL, DUE, odd])),
    );
    let got = observe_current(&home, &["work", "growth", "--json"], &Side::Native);
    assert_eq!(got.code, Some(1), "{}", got.stdout);
}

/// Every growth key the work-day skill and `/work` name is in the real report.
#[test]
fn the_keys_the_agent_docs_name_are_in_the_report() {
    let home = home("growth-keys", &[CORPORATE, GOAL, TASKS]);
    let report: serde_json::Value = serde_json::from_str(&json(&home)).unwrap();
    let roots = [
        "share.", "tasks[", "moves[", "push.", "lane.", "idea.", "order",
    ];
    let mut named = 0;
    for doc in ["commands/work.md", "skills/careerbrew-work-day/SKILL.md"] {
        let text = std::fs::read_to_string(common::repo().join(doc)).unwrap();
        for span in text.split('`').skip(1).step_by(2) {
            if roots.iter().any(|root| span.starts_with(root)) {
                let pointer = format!("/{}", span.replace('[', ".").replace(']', ""));
                let found = report.pointer(&pointer.replace('.', "/"));
                assert!(found.is_some(), "{doc}: `{span}`");
                named += 1;
            }
        }
    }
    assert!(named >= 8, "the docs name the growth keys: {named}");
}

const DUE: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- {id: t001, title: Fix the login redirect, status: open, impact: 3, estimate_h: 1.2, due: '2026-11-21'}\n- {id: t002, title: Add vector search to the docs, status: open, estimate_h: 1.0}\n",
);
const LOW_CEILING: (&str, &str) = ("settings.yaml", "growth_share_max: 0\n");
const TORONTO: (&str, &str) = ("settings.yaml", "timezone: America/Toronto\n");
const EVENING: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- {id: t001, title: Add LLM retries, status: done, actual_h: 1.0, done_at: '2026-11-21T00:30:00+00:00'}\n",
);
const WAITING: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- {id: t001, title: 'Write the script that runs our AI feature''s test cases in Python', status: proposed, source: agent, competencies: [ai-python], added_at: '2026-11-20T08:00:00+00:00', why: kept}\n",
);

fn report(home: &Home) -> serde_json::Value {
    serde_json::from_str(&json(home)).unwrap()
}

#[test]
fn a_task_due_soon_stays_first_and_one_order_is_printed() {
    let home = home("growth-due", &[CORPORATE, GOAL, DUE]);
    let got = report(&home);
    assert_eq!(got["order"][0]["id"], "t001", "{got}");
    assert_eq!(got["order"][1]["id"], "t002", "{got}");
    // Python's `day run` passes the order its own planner uses.
    let given = |list: &str| {
        observe_configured(&home, &["work", "growth", "--json"], &Side::Native, |cmd| {
            cmd.env("CAREERBREW_GROWTH_RANKED", list);
        })
        .stdout
    };
    has(
        &given("[\"t002\", \"t001\"]"),
        &["\"order\": [{\"id\": \"t002\"}, {\"id\": \"t001\"}]"],
    );
    // Only ids of the list given; an empty list says no task is open.
    has(&given("[\"t002\"]"), &["\"order\": [{\"id\": \"t002\"}]"]);
    has(&given("[]"), &["\"order\": []"]);
}

/// Yesterday's unfinished task goes first, as the day plan orders the tasks.
#[test]
fn a_carried_task_comes_first_in_the_order() {
    let carried = (
        "day/plan-2026-11-19.json",
        "{\"schedule\": [{\"task\": \"t002\"}]}",
    );
    let home = home(
        "growth-carry",
        Box::leak(Box::new([CORPORATE, GOAL, DUE, carried])),
    );
    let got = report(&home);
    assert_eq!(got["order"][0]["id"], "t002", "{got}");
    assert_eq!(got["order"][1]["id"], "t001", "{got}");
}

const PRIVATE_GOAL: (&str, &str) = (
    "goals.yaml",
    "queue:\n- {id: g1, kind: grow, title: Zebrafinch pipeline, topics: [ai engineering, zebrafinch topic], set_at: '2026-10-01T09:00:00+00:00'}\n",
);

#[test]
fn the_goals_own_words_are_hidden_as_task_titles_are() {
    let home = home("growth-words", &[CORPORATE, PRIVATE_GOAL, TASKS]);
    let report = json(&home);
    assert!(report.contains("\"set_at\""), "{report}");
    let screen = served(&home, &["work", "growth"]).stdout;
    for seen in [report, screen] {
        assert!(!seen.to_lowercase().contains("zebrafinch"), "{seen}");
    }
}

#[test]
fn growth_cannot_treat_an_unreadable_policy_as_a_grant() {
    let home = home(
        "growth-unreadable-policy",
        &[
            CORPORATE,
            GOAL,
            TASKS,
            ("plugins.lock.json", "CBV1\nsynthetic\n"),
        ],
    );
    let args = ["work", "growth", "--json"];
    // The exit code and the number of event rows, as Python leaves them.
    let python = oracle::answer(
        "unreadable-policy",
        serde_json::json!([oracle::start(&home, &args)]),
        || {
            let got = observe(&home, &args, &Side::Python);
            serde_json::json!([got.code, got.events.len()])
        },
    );
    let native = observe(&home, &args, &Side::Native);
    assert_eq!(
        serde_json::json!([native.code, native.events.len()]),
        python
    );
    assert_eq!(python[0], 1);
    assert!(native.stdout.is_empty(), "{}", native.stdout);
    assert!(!native.files.iter().any(|f| f.starts_with("growth/")));
    assert!(!home.data.join("day/inbox.json").exists());
}

#[test]
fn a_refused_word_is_in_the_refusal_only() {
    let home = home("growth-refused", &[CORPORATE]);
    let got = observe_configured(&home, &["day", "run", "--json"], &Side::Native, |cmd| {
        cmd.env("CAREERBREW_WORK_ARGS", "interview");
    });
    let mut answer: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
    assert_ne!(answer["mode"]["refused"], "", "{answer}");
    assert_eq!(answer["mode"]["argument"], "", "{answer}");
    answer["mode"]["refused"] = serde_json::Value::Null;
    assert!(!answer.to_string().contains("interview"), "{answer}");
}

const ENDED: (&str, &str) = (
    "day/work-2026-11-20.json",
    "{\"day\": \"2026-11-20\", \"end\": {\"at\": \"2026-11-20T08:30:00+00:00\", \"by\": \"owner\"}}",
);

/// Tasks that cannot be read: the end is handed over before anything is saved.
#[test]
fn a_command_handed_to_python_saves_nothing_first() {
    const DAMAGED: (&str, &str) = ("work/tasks.yaml", "tasks: [unclosed\n");
    let home = home("growth-end-damaged", &[CORPORATE, GOAL, DAMAGED, ENDED]);
    let got = observe_current(&home, &["day", "end", "--json"], &Side::Native);
    assert_eq!(
        got.code,
        Some(careerbrew_cli::UNSUPPORTED),
        "{}",
        got.stdout
    );
    assert!(!got.files.iter().any(|f| f.starts_with("growth/")));
    assert!(!got.events.iter().any(|e| e.contains("growth.day")));
}

#[test]
fn a_goal_leaves_the_other_forms_of_day_start_native() {
    let home = home("growth-start", &[CORPORATE, GOAL]);
    let got = observe_current(
        &home,
        &["day", "start", "--fix", "--update-only"],
        &Side::Native,
    );
    assert_eq!(got.code, Some(2), "{}", got.stdout);
}

#[test]
fn a_stored_ceiling_of_zero_is_the_default() {
    let home = home("growth-ceiling", &[CORPORATE, GOAL, TASKS, LOW_CEILING]);
    assert_eq!(report(&home)["share"]["target"], 20);
}

#[test]
fn an_evening_task_counts_on_the_local_day() {
    let home = home("growth-zone", &[CORPORATE, GOAL, EVENING, TORONTO]);
    // 7:30 p.m. on November 20 in Toronto, stored in UTC on November 21.
    assert_eq!(report(&home)["share"]["now"], 100);
}

#[test]
fn todays_idea_is_the_real_one_and_a_lost_inbox_entry_comes_back() {
    let home = home("growth-idea", &[CORPORATE, GOAL, WAITING]);
    let got = report(&home);
    assert_eq!(got["idea"]["state"], "proposed today", "{got}");
    assert_eq!(got["idea"]["id"], "t001");
    let repaired = served(&home, &["work", "growth", "--propose"]);
    has(&repaired.stdout, &["no new growth idea today"]);
    assert!(repaired
        .files
        .iter()
        .any(|f| f.starts_with("day/inbox.json ")));
    has(&repaired.events.join("\n"), &["day.inbox.suggest"]);
}

#[test]
fn an_area_offers_its_next_move_when_the_first_one_waits() {
    let home = home("growth-more", &[CORPORATE, GOAL, WAITING]);
    let got = report(&home);
    let moves = got["moves"].as_array().unwrap();
    assert!(moves
        .iter()
        .all(|m| m["move"] != "Write the script that runs our AI feature's test cases in Python"));
    let work = std::fs::read_to_string(
        common::repo().join("knowledge/curricula/ai-engineering/work.yaml"),
    )
    .unwrap();
    assert_eq!(work.matches("      - move: ").count(), 4);
}

#[test]
fn a_waiting_first_move_offers_the_second_one() {
    let home = home("growth-second", &[CORPORATE, GOAL]);
    let work = std::fs::read_to_string(
        common::repo().join("knowledge/curricula/ai-engineering/work.yaml"),
    )
    .unwrap();
    let second =
        "Put one gateway in front of our model calls, with a cost limit and a backup model";
    let third =
        "Run one agent on the cloud AI service we already pay for, with logs and a way back";
    // Every other move waits in the inbox, so only production can offer one.
    let mut tasks = "tasks:\n".to_owned();
    for (i, line) in work
        .lines()
        .filter_map(|line| {
            line.trim_start()
                .trim_start_matches("- ")
                .strip_prefix("move: ")
        })
        .filter(|line| ![second, third].contains(&line.trim_matches('"')))
        .enumerate()
    {
        tasks.push_str(&format!(
            "- {{id: t{i:03}, title: {line}, status: proposed, source: agent}}\n"
        ));
    }
    observe(&home, &["work", "growth", "--json"], &Side::Native);
    std::fs::create_dir_all(home.data.join("work")).unwrap();
    std::fs::write(home.data.join("work/tasks.yaml"), tasks).unwrap();
    let got = observe_current(&home, &["work", "growth", "--json"], &Side::Native);
    let report: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
    let moves = report["moves"].as_array().unwrap();
    assert_eq!(moves.len(), 1, "{report}");
    assert_eq!(moves[0]["move"], second, "{report}");
}

/// A task file nobody can read stops before the first write, with what to do.
#[test]
fn damaged_records_are_refused_with_the_next_step() {
    let home = home("growth-damaged", &[GOAL, TASKS]);
    std::fs::write(home.data.join("work/tasks.yaml"), "{[\n").unwrap();
    let got = observe_current(&home, &["work", "growth", "--propose"], &Side::Native);
    assert_eq!(got.code, Some(1), "{}", got.stdout);
    assert!(got.stdout.is_empty(), "{}", got.stdout);
    assert_eq!(
        std::fs::read_to_string(home.data.join("work/tasks.yaml")).unwrap(),
        "{[\n"
    );
    assert!(!home.data.join("day/inbox.json").exists());
}
