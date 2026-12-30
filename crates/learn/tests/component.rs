// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! Native rust-12 learning-rule and document-validator controls.

use careerbrew_learn::{cards, explain, prd, project, tour};
use careerbrew_projects::projects;
use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;

/// Tests that set the process environment hold this lock.
static ENV: Mutex<()> = Mutex::new(());

#[test]
fn subject_changes_filter_credit_without_rewriting_legacy_answers() {
    let lesson = json!({"id":"queue","title":"The Queue"});
    let same = json!({"id":"queue","title":" THE  queue ","questions":[{"prompt":"Why?"}]});
    let replacement = json!({"id":"queue","title":"Retry limits"});
    let old = json!({"concept":"queue","level":"understand","confidence":"high","result":"correct","mode":"quiz"});
    let mut new = old.clone();
    new["subject"] = json!(project::subject(&lesson));
    new["level"] = json!("apply");
    let log = [old.clone(), new];
    assert!(project::mastered(
        &project::current_rows(&[same], &log)["queue"]
    ));
    assert_eq!(project::current_rows(&[replacement], &log)["queue"], [old]);
}

#[test]
fn mastery_requires_two_counted_answers_and_one_apply_level() {
    let row = |mode, result, confidence, level| json!({"mode": mode, "result": result, "confidence": confidence, "level": level});
    assert!(!project::mastered(&[
        row("pretest", "correct", "high", "apply"),
        row("quiz", "correct", "high", "apply")
    ]));
    assert!(!project::mastered(&[
        row("quiz", "correct", "low", "apply"),
        row("quiz", "correct", "high", "apply")
    ]));
    assert!(!project::mastered(&[
        row("quiz", "correct", "high", "understand"),
        row("quiz", "correct", "high", "understand")
    ]));
    assert!(project::mastered(&[
        row("quiz", "correct", "high", "understand"),
        row("quiz", "correct", "medium", "apply")
    ]));
}

#[test]
fn a_delayed_miss_clears_old_mastery_evidence() {
    let row = |mode, result| json!({"mode": mode, "result": result, "confidence": "high", "level": "apply"});
    assert!(project::mastered(&[
        row("quiz", "correct"),
        row("quiz", "correct")
    ]));
    assert!(!project::mastered(&[
        row("quiz", "correct"),
        row("quiz", "correct"),
        row("retest", "wrong")
    ]));
    assert!(project::mastered(&[
        row("quiz", "correct"),
        row("quiz", "correct"),
        row("retest", "wrong"),
        row("quiz", "correct"),
        row("quiz", "correct")
    ]));
}

#[test]
fn reference_explanations_pass_at_full_and_deep_depths() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let example = std::fs::read_to_string(
        root.join("skills/careerbrew-project-explainer/references/example-careerbrew.md"),
    )
    .unwrap();
    assert!(explain::check(&example, false, false, &[]).is_empty());
    assert!(!explain::check(&example, false, true, &[]).is_empty());
    let deep = example.replace(
        "## Invariants and boundaries",
        "## How it runs\n\n- Start with `uv run careerbrew` [S1].\n\n## Invariants and boundaries",
    );
    assert!(explain::check(&deep, false, true, &[]).is_empty());
}

#[test]
fn short_explanation_keeps_every_cited_source_registered() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let example = std::fs::read_to_string(
        root.join("skills/careerbrew-project-explainer/references/example-careerbrew.md"),
    )
    .unwrap();
    let headings = regex::Regex::new(r"(?m)^## ").unwrap();
    let starts = headings
        .find_iter(&example)
        .map(|found| found.start())
        .collect::<Vec<_>>();
    let mut short = String::new();
    for (index, start) in starts.iter().enumerate() {
        let end = starts.get(index + 1).copied().unwrap_or(example.len());
        let section = &example[*start..end];
        let heading = section[3..].split('\n').next().unwrap_or("").trim();
        if explain::SHORT.contains(&explain::base(heading).as_str()) {
            short.push_str(section);
        }
    }
    assert!(explain::check(&short, true, false, &[]).is_empty());
    let without = short.replace("| S2 | primary | docs/VISION.md@c334531 | c334531 |\n", "");
    let problems = explain::check(&without, true, false, &[]);
    assert!(
        !problems.iter().any(|p| p.contains("headings")),
        "{problems:?}"
    );
}

/// The reference explanation, the base of each broken variant below.
fn example() -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(
        root.join("skills/careerbrew-project-explainer/references/example-careerbrew.md"),
    )
    .unwrap()
}

fn any_has(problems: &[String], part: &str) -> bool {
    problems.iter().any(|problem| problem.contains(part))
}

#[test]
fn missing_citation_wrong_order_and_trailing_subbullet_fail() {
    let bad = example().replace("flags) [S5].", "flags).\n  - see [S5]");
    assert!(any_has(
        &explain::check(&bad, false, false, &[]),
        "no citation"
    ));
    let swapped = example()
        .replace("## Gotchas", "## Tmp")
        .replace("## Read next", "## Gotchas")
        .replace("## Tmp", "## Read next");
    let problems = explain::check(&swapped, false, false, &[]);
    assert!(any_has(&problems, "headings must be exactly"));
}

#[test]
fn sources_rules_kind_locator_unused_and_leads_only() {
    let text = example().replace(
        "| S5 | primary | crates/projects/src/projects.rs | 2026-12-26 |",
        "| S5 | lead | crates/projects/src/projects.rs | 2026-12-26 |\n| S9 | maybe | ??? | |",
    );
    let problems = explain::check(&text, false, false, &[]);
    for part in [
        "backed only by leads",
        "S9: Kind",
        "S9: Locator",
        "S9: Read",
        "S9: unused",
    ] {
        assert!(any_has(&problems, part), "{part}: {problems:?}");
    }
}

#[test]
fn containers_why_and_one_minute_rules() {
    let text = example()
        .replace("| Deploys as |", "| Runs as |")
        .replace(
            "| decided | the owner | 2026-10-18 | [S1] |\n| A rule",
            "| proposed | the owner | 2026-10-18 | [S1] |\n| A rule",
        )
        .replace(
            "| Local-first, models named in one file | proposed",
            "| considering local-first | decided",
        )
        .replace("- Status:", "  - Status:");
    let problems = explain::check(&text, false, false, &[]);
    for part in ["Deploys as", "considering", "exactly 3 flat bullets"] {
        assert!(any_has(&problems, part), "{part}: {problems:?}");
    }
}

#[test]
fn an_acronym_is_defined_inline_and_the_glossary_does_not_count() {
    let text = example().replace("KEEP (met its target) state", "KEEP state");
    assert!(any_has(
        &explain::check(&text, false, false, &[]),
        "define KEEP"
    ));
}

/// A synthetic data root with its key outside it.
fn sealed_home(scratch: &Path) -> std::path::PathBuf {
    let root = scratch.join("data");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::set_permissions(&root, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    std::env::set_var("HOME", scratch.join("home"));
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", scratch.join("keys/backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_ENCRYPT", "on");
    std::env::set_var("CAREERBREW_NOW", "2026-10-26T09:00:00+00:00");
    std::env::set_var("TZ", "UTC");
    root
}

#[test]
fn scaffold_lists_the_project_sources_and_fails_until_filled() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let root = sealed_home(scratch.path());
    projects::add(&root, "billing", projects::AddOptions::default()).unwrap();
    projects::add_source(&root, "billing", "tracker", "PROJ-1").unwrap();
    let doc = explain::scaffold(&root, "billing", false, false).unwrap();
    assert!(doc.contains("| S1 | primary | PROJ-1 | TODO |"), "{doc}");
    assert!(!explain::check(&doc, false, false, &[]).is_empty());
}

#[test]
fn skill_rules_frontmatter_length_and_one_level_references() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let front = regex::Regex::new(r"^---\nname: [\w-]+\ndescription: .+\n---\n").unwrap();
    let mut skills = std::fs::read_dir(root.join("skills"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    skills.sort();
    for skill in skills {
        let name = skill.file_name().unwrap().to_string_lossy().into_owned();
        // Local agent folders such as skills/.claude are git-ignored, not skills.
        if !skill.is_dir() || name.starts_with('.') {
            continue;
        }
        let text = std::fs::read_to_string(skill.join("SKILL.md")).unwrap();
        assert!(front.is_match(&text), "{name}: frontmatter");
        assert!(text.lines().count() < 500, "{name}: body over 500 lines");
        let refs = skill.join("references");
        if refs.exists() {
            let nested = std::fs::read_dir(&refs)
                .unwrap()
                .any(|entry| entry.unwrap().path().is_dir());
            assert!(!nested, "{name}: references nest deeper than one level");
        }
    }
}

#[test]
fn prd_requires_pushback_only_when_estimates_exceed_the_slot() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let example = std::fs::read_to_string(
        root.join("skills/careerbrew-project-explainer/references/example-prd.md"),
    )
    .unwrap();
    assert!(prd::check(&example).is_empty());
    let start = example.find("## Pushback").unwrap();
    let end = example[start..]
        .find("\n## Open questions")
        .map(|end| start + end + 1)
        .unwrap();
    let without = format!("{}{}", &example[..start], &example[end..]);
    assert!(prd::check(&without)
        .iter()
        .any(|problem| problem.contains("requirements need 2.5 dev weeks")));
    assert!(
        prd::check(&without.replace("Plan slot: 1 dev week", "Plan slot: 3 dev weeks")).is_empty()
    );
}

#[test]
fn learning_identity_uses_python_full_unicode_casefold() {
    assert_eq!(project::slug("Straße"), "strasse");
    assert_eq!(cards::topic_name("Straße"), "strasse");
    assert_eq!(cards::topic_name("\u{A7D0}"), "\u{A7D1}");
    assert_eq!(careerbrew_learn::casefold("\u{A7D0}"), "\u{A7D1}");
}

#[test]
fn retention_excludes_reviews_of_removed_concepts() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("data");
    std::env::set_var("HOME", scratch.path());
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", scratch.path().join("backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_ENCRYPT", "off");
    let folder = project::folder(&root, "Toy");
    let keep = json!({"id": "keep", "question": "Keep?", "answer": "Yes", "tags": ["core"]});
    let removed =
        json!({"id": "removed", "question": "Removed?", "answer": "No", "tags": ["core"]});
    cards::write_deck(&root, &folder, &[keep.clone(), removed.clone()]).unwrap();
    let at = chrono::DateTime::parse_from_rfc3339("2026-10-26T09:00:00+00:00").unwrap();
    for (id, ratings) in [("keep", ["good", "good"]), ("removed", ["good", "again"])] {
        for rating in ratings {
            cards::review(&root, &folder, id, rating, at, None).unwrap();
        }
    }
    cards::write_deck(&root, &folder, &[keep]).unwrap();
    let stats = cards::stats(&root, &folder, at).unwrap();
    assert_eq!(stats["retention_7d"], json!(1.0));
}

#[test]
fn production_route_and_shipped_inventory_stay_untouched_by_the_component() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let routes = std::fs::read_to_string(root.join("config/native-routes.txt")).unwrap();
    let records = routes
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .map(|line| line.split_whitespace().collect::<Vec<_>>())
        .collect::<Vec<_>>();
    assert!(records.iter().all(|record| record.len() == 2));
    let learn = records
        .iter()
        .filter(|record| record[0].starts_with("learn."))
        .collect::<Vec<_>>();
    assert_eq!(learn.len(), 14);
    // The CLI step modules rust12 (the first seven) and rust17 (the last six)
    // serve these through careerbrew-native (`crates/cbcli/src/steps/`);
    // rust28b2 serves learn.replay.measure with no squash-merged PR.
    const NATIVE: [&str; 14] = [
        "learn.replay.measure",
        "learn.list",
        "learn.note",
        "learn.status",
        "learn.next",
        "learn.tour.approve",
        "learn.tour.export",
        "learn.concepts",
        "learn.start",
        "learn.answer",
        "learn.replay.list",
        "learn.replay.start",
        "learn.replay.check",
        "learn.tour.add",
    ];
    for record in &learn {
        let expected = if NATIVE.contains(&record[0]) {
            "native"
        } else {
            "python"
        };
        assert_eq!(record[1], expected, "{}", record[0]);
    }
    // rust24 serves the slot-range error of `work project prd` and the small
    // cases of `work project explain` natively
    // (`crates/cbcli/src/steps/rust24.rs`); this crate still has no route.
    for (action, expected) in [
        ("work.project.explain", "native"),
        ("work.project.prd", "native"),
    ] {
        let route = records.iter().find(|record| record[0] == action).unwrap();
        assert_eq!(route[1], expected);
    }
    let shipped = std::fs::read_to_string(root.join("scripts/rust-shipped-crates.txt")).unwrap();
    assert!(!shipped.lines().any(|line| line.trim() == "crates/learn"));
}

/// One commit in a synthetic repo, with hooks and signing off.
fn commit(repo: &Path, files: &[(&str, &str)]) {
    for (relative, text) in files {
        let path = repo.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    for args in [
        &["add", "-A"][..],
        &["commit", "-q", "-m", "feat: double a number (#7)"],
    ] {
        let status = Command::new("git")
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
            .arg("-C")
            .arg(repo)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    }
}

/// The parts of the tour flow the rust-12 parity rows do not read: a faded
/// tour keeps its other steps word for word, and the stored tour reads back.
#[test]
fn an_approved_tour_keeps_other_steps_and_the_stored_tour_is_sealed() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let root = sealed_home(scratch.path());
    let repo = scratch.path().join("toyrepo");
    std::fs::create_dir_all(&repo).unwrap();
    let init = Command::new("git")
        .args(["init", "-q", "-b", "main"])
        .arg(&repo)
        .status()
        .unwrap();
    assert!(init.success());
    commit(
        &repo,
        &[
            ("README.md", "# Toy\nHello.\n"),
            (
                "src/toy/__init__.py",
                "def add(a, b):\n    return a + b\n\n\ndef double(n):\n    return add(n, n)\n",
            ),
        ],
    );
    let staged = repo.to_string_lossy().into_owned();
    project::start(&root, "Toy", &[("repo".into(), staged)], false).unwrap();
    let concept = json!({"id": "double", "section": "core", "title": "Doubling", "cites": ["repo:toyrepo/src/toy/__init__.py"], "questions": [{"bloom": "apply", "prompt": "double(3)?", "answer": "6"}]});
    project::import_concepts(&root, "Toy", &[concept]).unwrap();
    let valid = json!({"repo": "toyrepo", "title": "How doubling works", "steps": [{"file": "src/toy/__init__.py", "line": 5, "description": "double reuses add.", "concept": "double"}, {"file": "README.md", "line": 1, "description": "The project name."}]});
    assert_eq!(
        tour::check(&root, "Toy", &valid).unwrap(),
        Vec::<String>::new()
    );
    tour::add(&root, "Toy", "doubling", &valid).unwrap();
    let raw = std::fs::read(project::folder(&root, "Toy").join("tours/doubling.json")).unwrap();
    let plain = b"The project name";
    assert!(!raw.windows(plain.len()).any(|part| part == plain));
    let stored = tour::load(&root, "Toy", "doubling").unwrap();
    assert_eq!(stored["title"], "How doubling works");
    for level in ["understand", "apply"] {
        project::answer(
            &root, "Toy", "double", "correct", "high", level, "quiz", "open", None, None,
        )
        .unwrap();
    }
    tour::approve(&root, "Toy", "doubling", "maintainer").unwrap();
    let (out, info) = tour::export(&root, "Toy", "doubling").unwrap();
    assert_eq!(
        (info["state"].as_str(), info["faded"].as_u64()),
        (Some("approved"), Some(1))
    );
    let data: Value = serde_json::from_str(&std::fs::read_to_string(out).unwrap()).unwrap();
    let first = data["steps"][0]["description"].as_str().unwrap();
    assert!(first.starts_with("Predict before you read"), "{first}");
    assert_eq!(data["steps"][1]["description"], "The project name.");
}

#[test]
fn uncited_readme_and_legacy_lesson_freshness() {
    let _env = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let scratch = tempfile::tempdir().unwrap();
    let root = sealed_home(scratch.path());
    let repo = scratch.path().join("toyrepo");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    std::fs::write(repo.join("src/retry.py"), "RETRIES = 3\n").unwrap();
    std::fs::write(repo.join("README.md"), "Before").unwrap();
    let specs = [("repo".into(), repo.to_string_lossy().into_owned())];
    let stage = || project::start(&root, "Toy", &specs, false).unwrap();
    let legacy = stage();
    let concept = json!({"id":"retry","section":"core","title":"Retries","cites":["repo:toyrepo/src/retry.py#L1"],"questions":[{"bloom":"apply","prompt":"How many retries?","answer":"Three"}]});
    project::import_concepts(&root, "Toy", &[concept]).unwrap();
    std::fs::write(repo.join("README.md"), "After").unwrap();
    let current = stage();
    assert_eq!(current["freshness"]["changed"], json!([]));
    assert_eq!(current["stale"], json!([]));
    std::fs::write(repo.join("README.md"), "Before").unwrap();
    careerbrew_learn::write_json(&root, "learn/toy/manifest.json", &legacy).unwrap();
    assert_eq!(stage()["freshness"]["changed"], json!(["repo:toyrepo"]));
    assert_eq!(stage()["freshness"]["unchanged"], json!(["repo:toyrepo"]));
    std::fs::remove_file(repo.join("src/retry.py")).unwrap();
    assert_eq!(stage()["freshness"]["changed"], json!(["repo:toyrepo"]));
}
