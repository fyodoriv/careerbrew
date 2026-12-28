//! At work the AI lessons stay on AI engineering. When its exercises are
//! done the drills follow, one a day, and no other subject starts.
use careerbrew_teacher::seams::AI_PATTERNS;
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs, path::Path, process::Command};

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
const GOAL: &str = "queue:\n- {id: g, kind: grow, title: Synthetic, topics: [ai engineering], minutes_per_day: 600}\n";

fn run(home: &Path, now: &str, args: &[&str]) -> Value {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let out = Command::new(BIN)
        .args(args)
        .current_dir(repo.canonicalize().unwrap())
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(home))
        .env("CAREERBREW_KEY_FILE", home.join("backup.key"))
        .env("CAREERBREW_EXERCISES", home.join("exercises"))
        .env("CAREERBREW_EVENTS", "off")
        .env("CAREERBREW_NOW", now)
        .env("DO_NOT_TRACK", "1")
        .env("TZ", "UTC")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{args:?} at {now}: {:?} {text}",
        out.status
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn after_the_ai_exercises_every_drill_follows_and_no_other_subject() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    // A small catalog keeps this quick: one solved AI exercise, and an open
    // puzzle, due for another try, that must stay out.
    let catalog = home.join("exercises");
    fs::create_dir(&catalog).unwrap();
    for file in ["201-parse-jsonl-log.yaml", "001-contains-duplicate.yaml"] {
        fs::copy(
            repo.join("knowledge/exercises").join(file),
            catalog.join(file),
        )
        .unwrap();
    }
    for (name, body) in [
        (".plaintext", String::new()),
        ("machine.yaml", "role: corporate\n".into()),
        ("settings.yaml", "timezone: UTC\n".into()),
        ("goals.yaml", GOAL.into()),
        (
            "tutor/synced-solved.json",
            json!({"exercises": ["parse-jsonl-log"]}).to_string(),
        ),
        (
            "teach/state.json",
            json!({"confirmed_patterns": AI_PATTERNS, "retry_later": ["contains-duplicate"]})
                .to_string(),
        ),
        (
            "tutor/exercise-attempts.jsonl",
            json!({"exercise": "contains-duplicate", "at": "2026-12-01T09:00:00+00:00", "correct": false, "score": 0.0, "seconds": 60})
                .to_string()
                + "\n",
        ),
    ] {
        let file = home.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, body).unwrap();
    }
    let areas = fs::read_to_string(repo.join("knowledge/curricula/ai-engineering/areas.yaml"));
    let areas = careerbrew_setup::value::yaml_read(&areas.unwrap()).unwrap();
    let wanted = areas["areas"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|area| area["drills"].as_array().unwrap())
        .map(|id| id.as_str().unwrap().to_owned())
        // A drill about your own past project prepares an interview: never at work.
        .filter(|id| !id.starts_with("ai-deep-"))
        .collect::<BTreeSet<_>>();
    let design = wanted.iter().filter(|id| id.starts_with("ai-sd-"));
    assert_eq!(design.count(), 11, "all system design drills stay");
    let answer = home.join("answer.txt");
    fs::write(&answer, "a synthetic answer").unwrap();
    let answer = answer.to_str().unwrap();
    let mut served = BTreeSet::new();
    let monday = chrono::NaiveDate::from_ymd_opt(2027, 1, 4).unwrap();
    for days in 0..2 * wanted.len() as i64 {
        let day = monday + chrono::Duration::days(days);
        let now = format!("{day}T09:00:00+00:00");
        // Due cards may come first; the day's drill ends it.
        for _ in 0..80 {
            let step = run(home, &now, &["teach", "next", "--json"]);
            let kind = step["kind"].as_str().unwrap();
            assert!(
                ["card", "drill"].contains(&kind),
                "{day}: {}",
                step["title"]
            );
            assert_ne!(step["drill"]["topic"], "ai project deep-dive", "{day}");
            let id = step["id"].as_str().unwrap();
            // One drill the learner keeps failing holds back no other drill.
            let hard = step["drill"]["id"] == "ai-debug-rag-1";
            let met = step["drill"]["criteria"]
                .as_array()
                .filter(|_| !hard)
                .into_iter()
                .flatten()
                .map(|row| row["id"].as_str().unwrap())
                .collect::<Vec<_>>()
                .join(",");
            let mut args = vec!["teach", "complete", id, "--seconds", "1", "--json"];
            if kind == "card" {
                args.extend(["--rating", "easy"]);
            } else {
                args.extend(["--answer-file", answer, "--met", &met]);
            }
            run(home, &now, &args);
            if hard {
                // No quote for any criterion (`--met ''`): the answer earns nothing.
                let log = fs::read_to_string(home.join("tutor/attempts.jsonl")).unwrap();
                let row: Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
                assert_eq!((&row["met"], &row["score"]), (&json!([]), &json!(0.0)));
            }
            if kind == "drill" {
                served.insert(step["drill"]["id"].as_str().unwrap().to_owned());
                break;
            }
        }
        if served == wanted {
            break;
        }
    }
    assert_eq!(served, wanted);
}

/// The skill tells the agent when an answer earns nothing.
#[test]
fn the_lesson_skill_gives_no_credit_for_an_answer_about_something_else() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let skill = fs::read_to_string(repo.join("skills/careerbrew-ai-lessons/SKILL.md")).unwrap();
    assert!(skill.contains("An answer about something else meets no criterion."));
    assert!(skill.contains("No quote at all: `--met ''`"));
}
