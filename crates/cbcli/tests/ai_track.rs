//! The AI engineering track: a goal with the `ai engineering` topic is taught
//! the AI patterns first, a goal without it keeps today's order, and the native
//! side agrees with Python.
mod common;
use careerbrew_teacher::seams::{catalog, AI_PATTERNS, PATTERNS};
use careerbrew_teacher::teacher::{lesson_check, lesson_name, plain_check};
use common::{
    assert_refused_unwritten, assert_same, compare_live, observe, prepare_setup, repo, strict,
    with_env, Setup, Side,
};

const NOW: &str = "2026-11-20T09:00:00";
const PLAIN: &[(&str, &str)] = &[(
    "goals.yaml",
    "queue:\n- {id: g, kind: job-search, title: Synthetic, topics: []}\n",
)];
const AI_JOB: &[(&str, &str)] = &[(
    "goals.yaml",
    "queue:\n- {id: g, kind: job-search, title: Synthetic, topics: [ai engineering]}\n",
)];
const AI_LEARN: &[(&str, &str)] = &[(
    "goals.yaml",
    "queue:\n- {id: g, kind: learn, title: Synthetic, topics: [ai engineering]}\n",
)];
const AI_CUSTOM: &[(&str, &str)] = &[(
    "goals.yaml",
    "queue:\n- {id: g, kind: custom, title: Synthetic, topics: [ai engineering]}\n",
)];

#[test]
fn the_topic_puts_the_ai_patterns_first() {
    strict(NOW);
    assert_eq!(AI_PATTERNS[0], "python for ai work");
    for (id, files, first) in [
        ("plain", PLAIN, PATTERNS[0]),
        ("ai-job", AI_JOB, "Python for AI work"),
        ("ai-learn", AI_LEARN, "Python for AI work"),
        ("ai-custom", AI_CUSTOM, "Python for AI work"),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        assert_same(&home, &["teach", "next"], true, id);
        let out = observe(&home, &["teach", "next"], &Side::Native).stdout;
        let title = format!("next: Lesson: {first}");
        assert!(out.lines().any(|line| line == title), "{id}: {out}");
    }
}

#[test]
fn a_lesson_without_a_usable_course_title_keeps_the_pattern_name() {
    let root = std::env::temp_dir().join(format!("ai-lesson-name-{}", std::process::id()));
    let course = root.join("knowledge/curricula/ai-engineering");
    std::fs::create_dir_all(&course).unwrap();
    let file = course.join("areas.yaml");
    let pattern = AI_PATTERNS[0];
    let row = |title: &str| format!("areas: [{{pattern: {pattern}{title}}}]");
    for areas in [
        None,
        Some(String::new()),
        Some("areas: null".to_string()),
        Some(row("")),
        Some(row(", title: null")),
        Some(row(", title: 3")),
        Some(row(", title: ''")),
        Some(row(", title: ' '")),
        Some("areas: [null]".to_string()),
        Some(format!("areas: {{pattern: {pattern}}}")),
    ] {
        match &areas {
            Some(text) => std::fs::write(&file, text).unwrap(),
            None => assert!(!file.exists()),
        }
        assert_eq!(lesson_name(&root, pattern).unwrap(), pattern, "{areas:?}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// Each AI lesson ends with a question about its own trap, not the general one.
#[test]
fn every_ai_lesson_has_its_own_check_question() {
    let mut seen = std::collections::BTreeSet::new();
    for pattern in AI_PATTERNS {
        let check = lesson_check(&repo(), pattern).unwrap();
        assert!(!check.contains("when would you use"), "{pattern}: {check}");
        assert!(seen.insert(check), "{pattern}: a question is used twice");
    }
    assert!(plain_check(AI_PATTERNS[0]).contains("the trap in this lesson"));
    assert_eq!(
        lesson_check(&repo(), "graphs").unwrap(),
        "In one sentence, when would you use graphs?"
    );
}

const AT_WORK: &[(&str, &str)] = &[
    (".plaintext", ""),
    ("machine.yaml", "role: corporate\n"),
    ("settings.yaml", "timezone: UTC\n"),
    ("goals.yaml", TWO_GOALS),
];

const TWO_GOALS: &str = "queue:\n- {id: grow at work, kind: promotion, title: Promotion case, date: '2027-03-01', topics: [], minutes_per_day: 20}\n- {id: g, kind: grow, title: Grow at work, topics: [ai engineering], minutes_per_day: 30}\n";

/// At work the growth goal drives lessons from any place in the queue. The
/// goal list says so, and `goals set` does not tell you to remove a goal first.
#[test]
fn the_goal_list_names_the_goal_that_drives_lessons() {
    strict(NOW);
    let mut home = prepare_setup(&Setup {
        id: "goals-at-work",
        cli: &[],
        files: AT_WORK,
    });
    with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    common::mark_test_owner(&home._dir.path().join("snap/data"));
    assert_same(&home, &["goals", "show"], true, "goals show at work");
    let shown = observe(&home, &["goals", "show"], &Side::Native).stdout;
    assert!(
        shown.contains("upcoming: Promotion case [promotion]"),
        "{shown}"
    );
    assert!(
        shown.ends_with(
            "lessons follow: Grow at work [grow] \u{b7} 30 min/day \u{b7} growing at your current job\n"
        ),
        "{shown}"
    );
    let set = &[
        "goals",
        "set",
        "Grow at work",
        "--kind",
        "grow",
        "--topics",
        "ai engineering",
        "--minutes",
        "45",
    ];
    // A work machine replans natively, its saved time zone included.
    let (said, native) = compare_live(&home, set, false, "goals set at work");
    assert!(
        native,
        "goals set at work fell back to Python: {:?}",
        std::fs::read_to_string("/tmp/goal-trace")
    );
    let said = said.stdout;
    assert!(
        said.contains("Your lessons already follow the new goal."),
        "{said}"
    );
    assert!(!said.contains("remove it"), "{said}");
}

/// The owner removes a goal by its title or id. An agent cannot.
#[test]
fn only_the_owner_removes_a_goal() {
    strict(NOW);
    let setup = Setup {
        id: "goals-remove",
        cli: &[],
        files: &[(".plaintext", ""), ("goals.yaml", TWO_GOALS)],
    };
    let agent = prepare_setup(&setup);
    let ask = &["goals", "remove", "Grow at work"];
    assert_same(&agent, ask, true, "an agent");
    let refused = observe(&agent, ask, &Side::Native);
    assert_eq!(refused.code, Some(1));
    assert!(
        refused.stdout.contains("only you set goals"),
        "{}",
        refused.stdout
    );
    let mut home = prepare_setup(&setup);
    with_env(&mut home, "CAREERBREW_TEST_OWNER", "1");
    common::mark_test_owner(&home._dir.path().join("snap/data"));
    for (name, code, line) in [
        (
            "grow  AT work",
            0,
            "goal removed: Grow at work. Upcoming goal: Promotion case. Today is re-planned.\n",
        ),
        (
            // An exact id wins over the title of another goal.
            "grow at work",
            0,
            "goal removed: Promotion case. Upcoming goal: Grow at work. Today is re-planned.\n",
        ),
        (
            "nothing",
            1,
            "no saved goal has that name. Your goals: Promotion case; Grow at work\n",
        ),
    ] {
        let args = &["goals", "remove", name];
        assert_same(&home, args, true, name);
        let seen = observe(&home, args, &Side::Native);
        assert_eq!((seen.code, seen.stdout.as_str()), (Some(code), line));
    }
}

#[test]
fn drill_next_with_the_topic_starts_with_the_worked_example() {
    strict(NOW);
    let home = prepare_setup(&Setup {
        id: "ai-drill",
        cli: &[],
        files: AI_JOB,
    });
    let (next, _) = compare_live(&home, &["drill", "next"], true, "AI drill topics");
    assert!(next.stdout.starts_with("[learn] ai-sd-support-1-worked "));
}

#[test]
fn drill_tracks_use_only_the_current_goal_and_saved_target() {
    strict(NOW);
    const STAFF: &[(&str, &str)] = &[
        ("settings.yaml", "target_level: Staff-Engineer\n"),
        ("tutor/gap-items.yaml", "items:\n- {id: aaa-staff, topic: staff system design, round: system-design, rubric: behavioral, prompt: Explain}\n"),
    ];
    const PROMOTION: &[(&str, &str)] = &[(
        "goals.yaml",
        "queue: [{id: g, kind: promotion, title: Synthetic, topics: [ai engineering]}]\n",
    )];
    const EXPIRED: &[(&str, &str)] = &[("goals.yaml", "queue: [{id: g, kind: learn, title: Synthetic, date: '2026-11-19', topics: [ai engineering]}]\n")];
    for (id, files, expected) in [
        ("staff", STAFF, "aaa-staff"),
        ("promotion", PROMOTION, "arrays-two-pointers-1"),
        ("expired", EXPIRED, "arrays-two-pointers-1"),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        let (seen, _) = compare_live(&home, &["drill", "next", "--json"], true, id);
        let item: serde_json::Value = serde_json::from_str(&seen.stdout).unwrap();
        assert_eq!(item["id"], expected, "{id}");
    }
    let invalid = prepare_setup(&Setup {
        id: "invalid-topic-list",
        cli: &[],
        files: &[(
            "goals.yaml",
            "queue: [{id: g, kind: learn, title: Synthetic, topics: ai engineering}]\n",
        )],
    });
    assert_refused_unwritten(&invalid, &["drill", "next"], "invalid topic list");
}

#[test]
fn every_ai_pattern_has_four_exercises_and_a_first_guide() {
    let rows = catalog(&repo().join("knowledge/exercises")).unwrap();
    for pattern in AI_PATTERNS {
        let own = rows
            .iter()
            .filter(|row| row["pattern"].as_str() == Some(*pattern))
            .collect::<Vec<_>>();
        assert!(own.len() >= 4, "{pattern}: {} exercises", own.len());
        let url = own[0]["guides"][0]["url"].as_str().unwrap_or_default();
        assert!(url.starts_with("https://"), "{pattern}: no guide");
    }
}
