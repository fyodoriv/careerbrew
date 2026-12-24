//! `ai-coverage` passes on a complete course and fails when one part is missing.
use std::{fs, path::Path, process::Command};

fn write(root: &Path, path: &str, body: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, body).unwrap();
}

const SOURCE: &str = "sources: [{checked: '2000-01-01', url: 'https://docs.example.com/a'}]";

const PLATFORM: &str = "platform_topics:
  - {id: mcp-servers, graded: [x1]}
  - {id: agent-memory, graded: [d0-1, x1]}
  - {id: llm-gateways, graded: [d0-2]}
  - {id: cloud-ai-hosting, graded: [d0-3]}
";
const EXERCISE: &str = "id: x1\npattern: other\ntests: [{args: [], expected: 1}]\n";

/// Ten areas with four drills (one worked), some cards and one guide each.
fn course(root: &Path, cards_each: usize, licence: &str) {
    let (mut areas, mut drills, mut cards) = (
        String::from("areas:\n"),
        String::from("items:\n"),
        String::from("cards:\n"),
    );
    for area in 0..10 {
        let ids = (0..4).map(|n| format!("d{area}-{n}")).collect::<Vec<_>>();
        areas += &format!(
            "  - {{id: a{area}, pattern: null, card_tag: t{area}, drills: [{}], guides: [g], course_section: s{area}}}\n",
            ids.join(", ")
        );
        for (n, id) in ids.iter().enumerate() {
            let stage = if n == 0 { ", stage: worked" } else { "" };
            drills += &format!("  - {{id: {id}{stage}, rubric: r}}\n");
        }
        for n in 0..cards_each {
            cards += &format!("  - {{id: c{area}-{n}, tags: [t{area}], {SOURCE}}}\n");
        }
    }
    areas += PLATFORM;
    let base = "knowledge/curricula/ai-engineering";
    write(root, &format!("{base}/areas.yaml"), &areas);
    write(
        root,
        &format!("{base}/guides.yaml"),
        &format!("guides:\n  - {{name: g, licence: {licence}}}\n"),
    );
    write(root, "knowledge/topics.yaml", &drills);
    let concepts = (0..10)
        .map(|area| format!("  - {{id: c{area}, section: s{area}}}\n"))
        .collect::<String>();
    write(
        root,
        &format!("{base}/concepts.yaml"),
        &format!("concepts:\n{concepts}"),
    );
    write(root, "knowledge/cards/a.yaml", &cards);
    write(root, "knowledge/exercises/x.yaml", EXERCISE);
    write(
        root,
        "knowledge/rubrics/r.yaml",
        "id: r\ncriteria: [{id: one, text: Named it}]\n",
    );
}

fn run(root: &Path) -> (Option<i32>, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-xtask"))
        .arg("ai-coverage")
        .current_dir(root)
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn a_complete_course_passes_and_a_missing_part_fails() {
    for (cards, licence, code, ready) in [
        (5, "MIT", 0, "ready: 10 of 10 areas"),
        (4, "MIT", 1, "ready: 0 of 10 areas"),
        (5, "none", 1, "ready: 0 of 10 areas"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        course(dir.path(), cards, licence);
        let (status, out) = run(dir.path());
        assert_eq!(status, Some(code), "{out}");
        assert!(out.contains(ready), "{out}");
    }
}

#[test]
fn an_unknown_drill_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    course(dir.path(), 5, "MIT");
    write(dir.path(), "knowledge/topics.yaml", "items: []\n");
    assert_eq!(run(dir.path()).0, Some(2));
}

#[test]
fn repeated_ids_and_a_section_without_concepts_are_refused() {
    let base = "knowledge/curricula/ai-engineering";
    for (file, old, new) in [
        ("areas.yaml", "id: a1,", "id: a0,"),
        ("areas.yaml", "d0-1,", "d0-0,"),
        ("concepts.yaml", "section: s3}", "section: s4}"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        course(dir.path(), 5, "MIT");
        let path = dir.path().join(base).join(file);
        let body = fs::read_to_string(&path).unwrap();
        assert!(body.contains(old), "{old}");
        fs::write(&path, body.replacen(old, new, 1)).unwrap();
        assert_eq!(run(dir.path()).0, Some(2), "{old} -> {new}");
    }
}

#[test]
fn a_guide_link_without_an_entry_is_refused() {
    let base = "knowledge/curricula/ai-engineering";
    let link = |url: &str| format!("pattern: p\nguides:\n  - {{title: t, url: \"{url}\"}}\n");
    let entries = "guides:\n  - {name: g, licence: MIT, repo: o/r}\n\
                   links:\n  - {url: \"https://site.example/a\", licence: MIT, checked: \"2000-01-01\"}\n  - {url: \"https://unchecked.example\"}\n\
                   link_only:\n  - {url: \"https://read.example\"}\n";
    for (url, code) in [
        ("https://github.com/o/r/tree/main/x", 0),
        ("https://site.example/a/b", 0),
        ("https://read.example", 0),
        ("https://github.com/o/r-other", 2),
        ("https://unchecked.example", 2),
        ("https://elsewhere.example", 2),
    ] {
        let dir = tempfile::tempdir().unwrap();
        course(dir.path(), 5, "MIT");
        let path = dir.path().join(base).join("areas.yaml");
        let areas = fs::read_to_string(&path).unwrap();
        fs::write(&path, areas.replacen("pattern: null", "pattern: p", 1)).unwrap();
        write(dir.path(), &format!("{base}/guides.yaml"), entries);
        write(dir.path(), "knowledge/exercises/y.yaml", &link(url));
        assert_eq!(run(dir.path()).0, Some(code), "{url}");
    }
}

#[test]
fn a_course_card_without_a_valid_source_fails() {
    let source =
        |checked: &str, url: &str| format!("sources: [{{checked: '{checked}', url: '{url}'}}]");
    let page = "https://docs.example.com/a";
    for (new, code) in [
        (source("2000-01-02", page), 0),
        ("sources: []".into(), 1),
        ("note: none".into(), 1),
        (source("2000-01-02", "http://docs.example.com/a"), 1),
        (source("2000-01-02", "https://"), 1),
        (source("2000-01-02", "docs.example.com/a"), 1),
        (source("2000-02-30", page), 1),
        (source("2000-1-2", page), 1),
        (source("", page), 1),
        (format!("sources: [{{url: '{page}'}}]"), 1),
    ] {
        let dir = tempfile::tempdir().unwrap();
        course(dir.path(), 5, "MIT");
        let path = dir.path().join("knowledge/cards/a.yaml");
        let deck = fs::read_to_string(&path).unwrap();
        fs::write(&path, deck.replacen(SOURCE, &new, 1)).unwrap();
        let (status, out) = run(dir.path());
        assert_eq!(status, Some(code), "{new}: {out}");
        let count = if code == 0 { 50 } else { 49 };
        assert!(
            out.contains(&format!("card sources: {count} of 50")),
            "{out}"
        );
        assert_eq!(out.contains("card c0-0: "), code == 1, "{out}");
    }
}

#[test]
fn a_card_outside_the_course_needs_no_source() {
    let dir = tempfile::tempdir().unwrap();
    course(dir.path(), 5, "MIT");
    write(
        dir.path(),
        "knowledge/cards/b.yaml",
        "cards:\n  - {id: other, tags: [other]}\n",
    );
    assert_eq!(run(dir.path()).0, Some(0));
}

#[test]
fn a_platform_topic_without_a_graded_item_fails() {
    for (file, old, new, code) in [
        (
            "curricula/ai-engineering/areas.yaml",
            "[d0-1, x1]",
            "[x1]",
            0,
        ),
        ("curricula/ai-engineering/areas.yaml", "[d0-3]", "[]", 1),
        (
            "curricula/ai-engineering/areas.yaml",
            "id: cloud-ai-hosting",
            "id: other",
            1,
        ),
        ("curricula/ai-engineering/areas.yaml", PLATFORM, "", 1),
        // The item itself is gone, or nothing grades it.
        ("exercises/x.yaml", "id: x1", "id: x2", 2),
        (
            "exercises/x.yaml",
            "tests: [{args: [], expected: 1}]",
            "tests: []",
            2,
        ),
        ("topics.yaml", "id: d0-3, rubric: r", "id: d0-3", 2),
    ] {
        let dir = tempfile::tempdir().unwrap();
        course(dir.path(), 5, "MIT");
        let path = dir.path().join("knowledge").join(file);
        let body = fs::read_to_string(&path).unwrap();
        assert!(body.contains(old), "{old}");
        fs::write(&path, body.replacen(old, new, 1)).unwrap();
        let (status, out) = run(dir.path());
        assert_eq!(status, Some(code), "{old} -> {new}: {out}");
        assert_eq!(
            out.contains("topic cloud-ai-hosting: graded items 0 · missing"),
            code == 1,
            "{out}"
        );
    }
}

/// An area counts only the drills that something grades.
#[test]
fn an_area_drill_without_a_rubric_does_not_count() {
    let dir = tempfile::tempdir().unwrap();
    course(dir.path(), 5, "MIT");
    let path = dir.path().join("knowledge/topics.yaml");
    let body = fs::read_to_string(&path).unwrap();
    fs::write(&path, body.replacen("id: d1-3, rubric: r", "id: d1-3", 1)).unwrap();
    let (status, out) = run(dir.path());
    assert_eq!(status, Some(1), "{out}");
    assert!(out.contains("3 drill(s)"), "{out}");
    assert!(out.contains("ready: 9 of 10 areas"), "{out}");
}

#[test]
fn a_drill_without_a_real_rubric_grades_nothing() {
    for rubric in [
        "id: other\ncriteria: [{id: one, text: Named it}]\n",
        "id: r\ncriteria: []\n",
        "id: r\ncriteria: [{id: one}]\n",
        "id: r\ncriteria: [{text: Named it}]\n",
    ] {
        let dir = tempfile::tempdir().unwrap();
        course(dir.path(), 5, "MIT");
        write(dir.path(), "knowledge/rubrics/r.yaml", rubric);
        assert_eq!(run(dir.path()).0, Some(2), "{rubric}");
    }
}
