//! The drill cases of `tests/unit/test_drill_focus.py` (#2088), with no
//! Python. Synthetic data only.
mod port_home;
use careerbrew_tutor::engine;
use port_home::Home;
use serde_json::{json, Value};
use std::path::Path;

const NOW: &str = "2026-11-20T09:00:00+00:00";
const AI: [&str; 3] = ["llm system design", "ai debugging", "ai project deep-dive"];
const GOAL: &str =
    "queue:\n- {id: g, kind: job-search, title: Synthetic, topics: [ai engineering]}\n";

fn repo() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The library reads of this process need a data folder with no plugin.
fn library() {
    static EMPTY: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    EMPTY.get_or_init(|| {
        let empty = tempfile::tempdir().unwrap();
        std::env::set_var("CAREERBREW_HOME", empty.path());
        empty
    });
}

fn next(home: &Home) -> Value {
    home.json(NOW, &["drill", "next", "--json"])
}

fn answer(home: &Home, id: &str, met: &str) {
    home.ok(NOW, &["drill", "answer", id, "--met", met]);
}

/// The criteria ids of an item's rubric, joined as `--met` takes them.
fn all_met(home: &Home, id: &str) -> String {
    library();
    let plugin = engine::resources(&home.data, &repo(), "rubrics").unwrap();
    let rubrics = engine::rubrics(&home.data, &repo(), &plugin).unwrap();
    let items = engine::items(&home.data, &repo(), &[]).unwrap();
    let rubric = &rubrics[items[id]["rubric"].as_str().unwrap()];
    let ids = rubric["criteria"].as_array().unwrap().iter();
    ids.map(|c| c["id"].as_str().unwrap())
        .collect::<Vec<_>>()
        .join(",")
}

/// Grades every item whose topic `wanted` takes, but the ids in `but`.
fn answer_all(home: &Home, wanted: impl Fn(&str) -> bool, but: &[&str]) {
    library();
    for (id, item) in engine::items(&home.data, &repo(), &[]).unwrap() {
        if wanted(item["topic"].as_str().unwrap()) && !but.contains(&id.as_str()) {
            answer(home, &id, "");
        }
    }
}

fn readiness(home: &Home) -> f64 {
    let log = home.read("tutor/readiness.jsonl");
    let last: Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
    last["readiness"].as_f64().unwrap()
}

#[test]
fn next_shows_the_rubric_and_a_partial_answer_scores_its_share() {
    let home = Home::new(&[]);
    let item = next(&home);
    library();
    let plugin = engine::resources(&home.data, &repo(), "rubrics").unwrap();
    let rubrics = engine::rubrics(&home.data, &repo(), &plugin).unwrap();
    let rubric = &rubrics[item["rubric"].as_str().unwrap()];
    let want: Vec<Value> = rubric["criteria"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| json!({"id": c["id"], "text": c["text"]}))
        .collect();
    assert_eq!(item["criteria"], json!(want));
    answer(&home, item["id"].as_str().unwrap(), "clarify, approach");
    let log = home.read("tutor/attempts.jsonl");
    let row: Value = serde_json::from_str(log.lines().next().unwrap()).unwrap();
    assert_eq!(row["score"], 0.4, "{row}");
}

#[test]
fn staff_readiness_shows_in_progress_and_staff_drills_start_early() {
    let home = Home::new(&[("settings.yaml", "target_level: staff\n")]);
    for id in [
        "sd-staff-feed-1-worked",
        "beh-staff-scope-1",
        "deep-dive-overview-1",
    ] {
        answer(&home, id, &all_met(&home, id));
    }
    let latest = readiness(&home);
    assert!(latest > 0.0);
    let said = home.ok(NOW, &["drill", "progress"]);
    let want = format!("readiness {:.0}% over", latest * 100.0);
    assert!(said.contains(&want), "{want}: {said}");
    home.write("settings.yaml", "target_level: senior\n");
    answer(&home, "arrays-two-pointers-1", "");
    assert_eq!(readiness(&home), 0.0);

    let home = Home::new(&[("settings.yaml", "target_level: staff\n")]);
    let staff = (0..5).any(|_| {
        let item = next(&home);
        let staff = item["topic"].as_str().unwrap().starts_with("staff");
        if !staff {
            answer(&home, item["id"].as_str().unwrap(), "");
        }
        staff
    });
    assert!(staff, "only core drills offered");
}

#[test]
fn ties_break_by_id_and_ai_drills_need_the_ai_goal() {
    let home = Home::new(&[]);
    library();
    let items = engine::items(&home.data, &repo(), &[]).unwrap();
    let first = items
        .iter()
        .filter(|(_, item)| !AI.contains(&item["topic"].as_str().unwrap()))
        .map(|(id, _)| id.as_str())
        .min();
    assert_eq!(next(&home)["id"].as_str(), first);
    let core = engine::target_topics("");
    answer_all(&home, |topic| core.iter().any(|t| t == topic), &[]);
    let topic = next(&home)["topic"].as_str().unwrap().to_owned();
    assert!(!AI.contains(&topic.as_str()), "{topic}");
}

#[test]
fn the_faded_example_follows_the_worked_one() {
    let home = Home::new(&[("goals.yaml", GOAL)]);
    let later = ["ai-sd-support-2-faded", "ai-sd-support-3-solo"];
    answer_all(&home, |topic| AI.contains(&topic), &later);
    assert_eq!(next(&home)["id"], later[0]);
}
