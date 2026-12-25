//! US-133: the ranking compares a due task with its goal-off score, even when
//! the goal takes its `ai-*` tag. One test: `CAREERBREW_HOME` is process-wide.
use careerbrew_projects::priorities;
use chrono::NaiveDate;

#[test]
fn a_due_task_stays_above_when_the_goal_takes_its_ai_tag() {
    let home = std::env::temp_dir().join(format!("careerbrew-growth-rank-{}", std::process::id()));
    std::fs::create_dir_all(home.join("work")).unwrap();
    std::env::set_var("CAREERBREW_HOME", &home);
    std::fs::write(home.join(".plaintext"), "").unwrap();
    std::fs::write(
        home.join("goals.yaml"),
        "queue:\n- {title: Grow into AI engineering, kind: grow, date: '', set_at: '2026-11-01'}\n",
    )
    .unwrap();
    std::fs::write(
        home.join("work/tasks.yaml"),
        "tasks:
- {id: t001, title: Fix the login redirect, status: open, estimate_h: 2.56, due: '2026-11-03', competencies: [ai-evals]}
- {id: t002, title: Add vector search to the docs, status: open, estimate_h: 1.0}
- {id: t003, title: Rename a table, status: open, estimate_h: 1.0}
",
    )
    .unwrap();

    let day = NaiveDate::from_ymd_opt(2026, 11, 2).unwrap();
    let promo = |_: &str, tags: &[String]| {
        if tags.iter().any(|tag| tag == "ai-evals") {
            3.0
        } else {
            0.0
        }
    };
    let ranked = priorities::rank_with(&home, day, &promo).unwrap();
    let seen = ranked
        .iter()
        .map(|row| (row["id"].as_str().unwrap(), row["score"].as_f64().unwrap()))
        .collect::<Vec<_>>();
    assert_eq!(seen, [("t001", 7.5), ("t002", 7.49), ("t003", 6.0)]);
    let plain = ranked[2]["parts"].clone();

    // The reason names every part of the score, the lowered growth bonus too.
    let positions = [("t002".to_string(), 2)].into_iter().collect();
    let why = careerbrew_projects::focus::task_why(&ranked[1], &positions, 2);
    let named = why
        .split("= (")
        .nth(1)
        .unwrap()
        .split(") / sqrt")
        .next()
        .unwrap();
    let shown: f64 = named
        .split_whitespace()
        .filter_map(|word| word.parse::<f64>().ok())
        .sum();
    assert!((shown - 7.49).abs() < 0.005, "{why}");
    // The goal takes the `ai-*` tag from the ladder and names the area.
    assert_eq!(ranked[0]["parts"]["bonus"], 0.0);
    assert_eq!(ranked[1]["parts"]["growth_area"], "retrieval");

    // Without a goal the tag is a ladder dimension and no task has an area.
    std::fs::remove_file(home.join("goals.yaml")).unwrap();
    let ranked = priorities::rank_with(&home, day, &promo).unwrap();
    assert_eq!(ranked[0]["id"], "t001");
    assert_eq!(ranked[0]["parts"]["bonus"], 3.0);
    // Goal off, the AI task has no growth bonus: it scores less than with it.
    assert_eq!(
        (&ranked[0]["score"], &ranked[1]["score"]),
        (&7.5.into(), &6.0.into())
    );
    // The goal changed nothing of the task with no AI in it.
    assert_eq!(ranked[2]["id"], "t003");
    assert_eq!(ranked[2]["parts"], plain);
    assert!(ranked
        .iter()
        .all(|row| row["parts"].get("growth_area").is_none()));
    std::fs::remove_dir_all(&home).unwrap();
}
