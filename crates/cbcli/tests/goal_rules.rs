//! The goal queue's rules (#1812): which goal drives, the goal day and what a
//! goal must hold.
use careerbrew_teacher::{goals, interview::KnowledgeLoops, seams::Seams, Ctx};
use chrono::NaiveDate;
use serde_json::{json, Value};
use std::{env, fs, path::Path, process::Command};

fn day(text: &str) -> NaiveDate {
    text.parse().unwrap()
}

// One test owns this binary's environment.
#[test]
fn the_nearest_goal_drives_and_bad_goals_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("records");
    fs::create_dir(&root).unwrap();
    fs::write(root.join(".plaintext"), "").unwrap();
    env::set_var("HOME", &home);
    env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    env::set_var("CAREERBREW_KEY_FILE", home.join("keys/backup.key"));
    env::set_var("CAREERBREW_EVENTS", "off");
    env::set_var("CAREERBREW_NOW", "2026-10-19T09:00");
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut seams = Seams::synthetic(&repo).unwrap();
    // A company's loop comes from the public knowledge files.
    let base = repo.join("knowledge");
    seams.loops = Box::new(KnowledgeLoops { base });
    let ctx = Ctx::from_env(&repo, seams).unwrap();

    let queue = [
        json!({"kind": "promotion", "title": "Promotion packet", "date": "2026-12-01"}),
        json!({"kind": "learn", "title": "Learn hashing", "date": "2026-10-25"}),
        json!({"kind": "custom", "title": "Someday"}),
    ];
    let current = |queue: &[Value], on: &str| {
        goals::current(queue, day(on)).map(|goal| goal["title"].clone())
    };
    for (on, title) in [
        ("2026-10-19", "Learn hashing"),
        ("2026-10-26", "Promotion packet"),
        ("2026-12-02", "Someday"),
    ] {
        assert_eq!(current(&queue, on), Some(json!(title)), "{on}");
    }
    // A goal moved earlier drives; a queue of past goals has none.
    let mut moved = queue.clone();
    moved[0]["date"] = json!("2026-10-20");
    assert_eq!(
        current(&moved, "2026-10-19"),
        Some(json!("Promotion packet"))
    );
    assert_eq!(current(&queue[..2], "2027-01-01"), None);

    let onsite = [
        json!({"kind": "interview", "title": "Onsite", "date": "2026-10-19", "minutes_per_day": 60}),
    ];
    let blocks = || goals::study_blocks_for(&ctx, &onsite, Some(day("2026-10-19"))).unwrap();
    let review = blocks();
    assert_eq!(review.len(), 1, "{review:?}");
    assert_eq!(review[0]["id"], "goal:review");
    let earlier = || goals::study_blocks_for(&ctx, &onsite, Some(day("2026-10-10"))).unwrap();
    assert!(!earlier().is_empty(), "a study day before the goal day");
    fs::write(root.join("machine.yaml"), "role: corporate\n").unwrap();
    assert!(blocks().is_empty(), "no job-hunt study at work");
    assert!(earlier().is_empty(), "nor on an earlier day");
    fs::remove_file(root.join("machine.yaml")).unwrap();

    for (goal, reason) in [
        (json!({"kind": "vacation", "title": "x"}), "kind"),
        (json!({"kind": "learn", "title": " "}), "title"),
        (
            json!({"kind": "learn", "title": "x", "date": "next week"}),
            "date",
        ),
        (
            json!({"kind": "learn", "title": "x", "minutes_per_day": 2000}),
            "minutes_per_day",
        ),
    ] {
        let error = goals::clean(&ctx, &goal).unwrap_err().message;
        assert!(error.contains(reason), "{reason}: {error}");
    }
    let twice = [
        json!({"kind": "learn", "title": "A"}),
        json!({"kind": "learn", "title": "A"}),
    ];
    let error = goals::set_queue(&ctx, &twice).unwrap_err().message;
    assert!(error.contains("same title"), "{error}");
    assert!(
        !root.join("goals.yaml").exists(),
        "a refusal writes nothing"
    );

    // Intentional Python difference (#1928). Reject a past date before saving.
    fs::write(home.join(".records.careerbrew-test-owner"), "").unwrap();
    let run = |now: &str, words: &[&str], expected: i32| {
        let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .env_clear()
            .current_dir(&repo)
            .env("HOME", &home)
            .env("PATH", "/usr/bin:/bin")
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(&root),
            )
            .env("CAREERBREW_KEY_FILE", home.join("keys/backup.key"))
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NOW", now)
            .env("CAREERBREW_TEST_OWNER", "1")
            .arg("goals")
            .args(words)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(expected), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let saved = || fs::read_to_string(root.join("goals.yaml")).unwrap();
    let old = ["set", "Old", "--kind", "job-search", "--date", "2026-10-01"];
    let said = run("2026-10-19T09:00", &old, 1);
    assert!(said.contains("2026-10-01 is in the past"), "{said}");
    assert!(!root.join("goals.yaml").exists());
    let set = |now: &str, words: &[&str]| run(now, words, 0);

    // A new minute count keeps the day a goal was set.
    let grow = ["set", "Grow", "--kind", "grow", "--minutes"];
    set("2026-10-19T09:00", &[&grow[..], &["30"]].concat());
    set("2027-01-05T09:00", &[&grow[..], &["45"]].concat());
    let file = careerbrew_setup::value::yaml_read(&saved()).unwrap();
    let queue = file["queue"].as_array().unwrap();
    let goal = queue.iter().find(|goal| goal["title"] == "Grow").unwrap();
    let set_at = goal["set_at"].as_str().unwrap();
    assert!(set_at.starts_with("2026-10-19"), "{set_at}");
    assert_eq!(goal["minutes_per_day"], 45);

    // Removing the last goal says that none is upcoming.
    fs::write(
        root.join("goals.yaml"),
        "queue:\n- {id: g, kind: custom, title: Last}\n",
    )
    .unwrap();
    let said = set("2026-10-19T09:00", &["remove", "g"]);
    assert!(said.contains("There is no upcoming goal."), "{said}");

    // An interview goal studies what the company's loop asks for.
    let onsite = json!({"kind": "interview", "company": "Datadog"});
    let focus = goals::focus(&ctx, Some(&onsite)).unwrap();
    let holds = |key: &str, word: &str| focus[key].as_array().unwrap().contains(&json!(word));
    assert!(holds("activities", "exercise") && holds("activities", "system-design"));
    assert!(holds("card_topics", "system design"), "{focus}");

    // Under an AI goal the first new card is an AI one.
    let ai = json!({"kind": "job-search", "topics": ["ai engineering"]});
    let topics = goals::focus(&ctx, Some(&ai)).unwrap()["card_topics"].clone();
    let topics: Vec<String> = serde_json::from_value(topics).unwrap();
    let at = careerbrew_tutor::now();
    let deck = repo.join("knowledge/cards");
    let cards = careerbrew_tutor::cards::queue(&root, &deck, at, None, 1, &topics).unwrap();
    assert_eq!(cards[0]["topic"], "ai engineering", "{cards:?}");

    // A `grow` goal teaches the AI track.
    let grow = json!({"kind": "grow", "topics": ["ai engineering"]});
    let focus = goals::focus(&ctx, Some(&grow)).unwrap();
    assert_eq!(focus["activities"], json!(["exercise", "lesson", "cards"]));
    assert_eq!(focus["why"], "growing at your current job");
    let patterns = json!(careerbrew_teacher::seams::AI_PATTERNS);
    assert_eq!(focus["patterns"], patterns);
    // It drives study over a promotion goal only at work.
    fs::write(
        root.join("goals.yaml"),
        "queue:\n- {id: p, kind: promotion, title: Promotion case}\n- {id: g, kind: grow, title: Grow, topics: [ai engineering]}\n",
    )
    .unwrap();
    for (role, kind) in [("corporate", "grow"), ("personal", "promotion")] {
        fs::write(root.join("machine.yaml"), format!("role: {role}\n")).unwrap();
        let goal = goals::study_goal(&ctx, Some(day("2026-11-02"))).unwrap();
        assert_eq!(goal.unwrap()["kind"], kind, "{role}");
    }
}
