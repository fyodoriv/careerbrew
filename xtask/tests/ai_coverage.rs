//! `ai-coverage` passes on a complete course and fails when one part is missing.
use std::{fs, path::Path, process::Command};

fn write(root: &Path, path: &str, body: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, body).unwrap();
}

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
            drills += &format!("  - {{id: {id}{stage}}}\n");
        }
        for _ in 0..cards_each {
            cards += &format!("  - {{tags: [t{area}]}}\n");
        }
    }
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
    write(root, "knowledge/exercises/x.yaml", "pattern: other\n");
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
