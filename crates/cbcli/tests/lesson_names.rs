//! A lesson name without a usable course title. It starts no Python, so its
//! proof outlives the Python code (#2037).
use careerbrew_teacher::seams::AI_PATTERNS;
use careerbrew_teacher::teacher::lesson_name;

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
