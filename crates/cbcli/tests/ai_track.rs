//! The AI engineering track: a goal with the `ai engineering` topic is taught
//! the AI patterns first, a goal without it keeps today's order, and the native
//! side agrees with Python.
mod common;
use careerbrew_teacher::seams::{catalog, AI_PATTERNS, PATTERNS};
use careerbrew_teacher::teacher::lesson_name;
use common::{
    assert_refused_unwritten, assert_same, compare_live, observe, prepare_setup, repo, strict,
    Setup, Side,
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
