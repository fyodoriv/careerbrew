//! Teach me's whole AI course on a work machine, step by step: the two
//! course traversals (#2088). Each step is
//! asked and answered through the web app's own route, in this process.
//! Synthetic homes only.
use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Instant,
};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn yaml(path: &Path) -> Value {
    careerbrew_setup::value::yaml_read(&fs::read_to_string(path).unwrap()).unwrap()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_owned()
}

fn list(value: &Value) -> Vec<String> {
    let rows = value.as_array().cloned().unwrap_or_default();
    rows.iter().map(text).collect()
}

/// The shipped exercises, each with its file, by id.
fn exercises() -> BTreeMap<String, (PathBuf, Value)> {
    fs::read_dir(repo().join("knowledge/exercises"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "yaml"))
        .map(|path| {
            let exercise = yaml(&path);
            (text(&exercise["id"]), (path, exercise))
        })
        .collect()
}

fn areas() -> Vec<Value> {
    let file = repo().join("knowledge/curricula/ai-engineering/areas.yaml");
    yaml(&file)["areas"].as_array().unwrap().clone()
}

fn patterns() -> BTreeSet<String> {
    let areas = areas();
    let found = areas.iter().filter_map(|a| a["pattern"].as_str());
    found.map(str::to_owned).collect()
}

fn tags() -> BTreeSet<String> {
    areas().iter().map(|a| text(&a["card_tag"])).collect()
}

/// These walks check course ordering and saved progress. Return the accepted
/// execution outcome for the exact catalog solution and keep native grading.
struct AcceptedSolution;

impl careerbrew_teacher::seams::Runner for AcceptedSolution {
    fn run(&self, exercise: &Value, code: &str) -> careerbrew_teacher::Result<Value> {
        assert!(
            exercise["solution"].as_str() == Some(code),
            "the walk submitted different code for {}",
            exercise["id"]
        );
        let tests = exercise["tests"].as_array().unwrap();
        assert!(!tests.is_empty(), "no test cases for {}", exercise["id"]);
        let results: Vec<_> = tests
            .iter()
            .enumerate()
            .map(|(i, _)| json!({"i": i, "ok": true}))
            .collect();
        Ok(json!({"results": results, "scale": []}))
    }

    fn grade(
        &self,
        exercise: &Value,
        _: &str,
        outcome: &Value,
    ) -> careerbrew_teacher::Result<Value> {
        Ok(careerbrew_exercises::decide::grade(exercise, outcome, &[]))
    }
}

/// A work-machine home, and this process set to read it.
struct Home {
    dir: tempfile::TempDir,
    state: State,
}

impl Home {
    fn new(goal: &str, catalog: Option<&Path>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join(".plaintext"), "").unwrap();
        fs::write(root.join("settings.yaml"), "timezone: UTC\n").unwrap();
        fs::write(root.join("machine.yaml"), "role: corporate\n").unwrap();
        fs::write(root.join("goals.yaml"), goal).unwrap();
        for (name, value) in [
            ("HOME", root.as_os_str()),
            ("CAREERBREW_HOME", root.as_os_str()),
            ("CAREERBREW_KEY_FILE", root.join("backup.key").as_os_str()),
            ("CAREERBREW_EVENTS", "off".as_ref()),
            ("DO_NOT_TRACK", "1".as_ref()),
            ("TZ", "UTC".as_ref()),
        ] {
            std::env::set_var(name, value);
        }
        match catalog {
            Some(catalog) => std::env::set_var("CAREERBREW_EXERCISES", catalog),
            None => std::env::remove_var("CAREERBREW_EXERCISES"),
        }
        let state = State::new(
            Context::from_env().unwrap(),
            4173,
            Some("synthetic-token".into()),
            repo().join("web/dist"),
        )
        .with_practice_runner(|| Box::new(AcceptedSolution));
        Self { dir, state }
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn send(&self, method: &str, target: &str, body: &str) -> Value {
        let request = Request {
            method: method.into(),
            target: target.into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:4173".into()),
                ("X-Careerbrew-Token".into(), "synthetic-token".into()),
                ("Content-Length".into(), body.len().to_string()),
                ("Content-Type".into(), "application/json".into()),
            ],
            http09: false,
        };
        match self.state.handle(&request, body.as_bytes()) {
            Outcome::Answer(reply) => {
                let said = String::from_utf8(reply.body).unwrap();
                assert_eq!(reply.status, 200, "{target} {}: {said}", {
                    let sent = serde_json::from_str::<Value>(body).unwrap_or_default();
                    careerbrew_teacher::teacher::first_id(&sent["step"])
                });
                serde_json::from_str(&said).unwrap()
            }
            Outcome::Forward(why) => panic!("{target}: the front forwards: {why}"),
        }
    }

    fn next(&self) -> Value {
        self.send("GET", "/api/teach", "")["step"].clone()
    }

    /// What the web app sends for a step: done right, but for the drill the
    /// learner does not know. `took` is the time the step was open.
    fn complete(
        &self,
        mut step: Value,
        took: i64,
        solutions: &BTreeMap<String, (PathBuf, Value)>,
        unknown: &str,
    ) -> Value {
        let result = match step["kind"].as_str().unwrap() {
            "lesson" => json!({"confirmed": true}),
            "card" => json!({"rating": "easy"}),
            "exercise" => {
                json!({"code": solutions[&text(&step["exercise"]["id"])].1["solution"]})
            }
            "drill" if step["drill"]["id"] == unknown => {
                json!({"answer": "I do not know", "met": []})
            }
            "drill" => {
                let criteria = step["drill"]["criteria"].as_array().unwrap();
                let met: Vec<_> = criteria.iter().map(|row| row["id"].clone()).collect();
                json!({"answer": "a synthetic answer", "met": met})
            }
            _ => json!({}),
        };
        let started = chrono::Utc::now() - chrono::Duration::seconds(took);
        step["started"] = json!(started.to_rfc3339_opts(chrono::SecondsFormat::Micros, false));
        let body = json!({"step": step, "result": result}).to_string();
        self.send("POST", "/api/teach/complete", &body)
    }
}

/// A learner who answers everything meets every AI area and no other subject,
/// and one hard drill blocks nothing. One exercise an area, and a puzzle that
/// is due for another try and must stay out.
fn the_work_lane_serves_the_whole_ai_course_and_nothing_else() {
    let started = Instant::now();
    let solutions = exercises();
    let patterns = patterns();
    let catalog = tempfile::tempdir().unwrap();
    let mut left: BTreeSet<String> = BTreeSet::new();
    for pattern in &patterns {
        let first = solutions
            .iter()
            .find(|(_, (_, row))| row["pattern"] == pattern.as_str());
        left.insert(first.unwrap().0.clone());
    }
    for id in left
        .iter()
        .map(String::as_str)
        .chain(["contains-duplicate"])
    {
        let file = &solutions[id].0;
        fs::copy(file, catalog.path().join(file.file_name().unwrap())).unwrap();
    }
    let drills: BTreeSet<String> = areas()
        .iter()
        .flat_map(|area| list(&area["drills"]))
        // Those prepare an interview.
        .filter(|id| !id.starts_with("ai-deep-"))
        .collect();
    let home = Home::new(
        "queue:\n- {id: g, kind: grow, title: Grow into AI engineering, topics: [ai engineering], minutes_per_day: 600}\n",
        Some(catalog.path()),
    );
    home.write(
        "teach/state.json",
        r#"{"retry_later": ["contains-duplicate"]}"#,
    );
    home.write(
        "tutor/exercise-attempts.jsonl",
        "{\"exercise\": \"contains-duplicate\", \"at\": \"2026-12-01T09:00:00+00:00\", \"correct\": false, \"score\": 0.0, \"seconds\": 60}\n",
    );
    let mut seen: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let monday = chrono::NaiveDate::from_ymd_opt(2027, 1, 4).unwrap();
    let setup = started.elapsed();
    for day in 0..2 * drills.len() as u64 + 7 {
        let now = format!("{}T09:00+00:00", monday + chrono::Days::new(day));
        std::env::set_var("CAREERBREW_NOW", now);
        let mut step = home.next();
        for turn in 0.. {
            let kind = text(&step["kind"]);
            if kind == "done" {
                break;
            }
            assert!(turn < 200, "a day without an end: {step}");
            let met = seen.entry(kind.clone()).or_default();
            match kind.as_str() {
                "card" => met.extend(list(&step["card"]["tags"])),
                "lesson" => {
                    met.insert(text(&step["pattern"]));
                }
                _ => {
                    met.insert(text(&step[&kind]["id"]));
                }
            }
            let pattern = step["pattern"]
                .as_str()
                .or_else(|| step["exercise"]["pattern"].as_str());
            assert!(pattern.is_none_or(|p| patterns.contains(p)), "{step}");
            step = home.complete(step, 1, &solutions, "ai-debug-rag-1")["next"].clone();
        }
        if seen.get("drill") == Some(&drills) {
            break;
        }
    }
    writeln!(
        std::io::stderr(),
        "work lane setup={setup:?} walk={:?}",
        started.elapsed() - setup
    )
    .unwrap();
    assert_eq!(
        seen["drill"], drills,
        "every drill but the past-project ones is served, system design too"
    );
    assert_eq!(seen["lesson"], patterns);
    assert_eq!(seen["exercise"], left);
    assert!(tags().is_subset(&seen["card"]), "{:?}", seen["card"]);

    // A same-size edit must invalidate a warm catalog, even in the same clock tick.
    let load = || careerbrew_teacher::seams::catalog(catalog.path()).unwrap();
    let extra = catalog.path().join("synthetic.yaml");
    let original = load();
    fs::write(&extra, "id: synthetic-a\n").unwrap();
    let changed = load();
    assert_eq!(changed.len(), original.len() + 1);
    assert_eq!(load(), changed);
    fs::write(&extra, "id: synthetic-b\n").unwrap();
    assert!(load().iter().any(|row| row["id"] == "synthetic-b"));
    fs::write(&extra, "id: [").unwrap();
    assert!(careerbrew_teacher::seams::catalog(catalog.path()).is_err());
    fs::remove_file(extra).unwrap();
    assert_eq!(load(), original);
}

/// Walks every step: every card of each area is out by the last exercise, a
/// second card never breaks the limit, no job-search wording.
fn the_whole_course_on_a_corporate_machine() {
    let started = Instant::now();
    let solutions = exercises();
    let patterns = patterns();
    let ai: BTreeSet<&String> = solutions
        .iter()
        .filter(|(_, (_, row))| patterns.contains(row["pattern"].as_str().unwrap_or_default()))
        .map(|(id, _)| id)
        .collect();
    let job_words = regex::Regex::new(
        "(?i)interview|recruiter|hiring|résumé|job search|job hunt|job offer|linkedin|applicant",
    )
    .unwrap();
    let home = Home::new(
        "queue:\n- {id: g, kind: learn, title: AI engineering, topics: [ai engineering], minutes_per_day: 90}\n",
        None,
    );
    let mut solved = BTreeSet::new();
    let mut seen: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut hits = BTreeSet::new();
    let mut crossed = BTreeSet::new();
    let mut days = 0_usize;
    let mut day = chrono::NaiveDate::from_ymd_opt(2027, 1, 4).unwrap();
    let pin = |at: chrono::NaiveDateTime| {
        std::env::set_var(
            "CAREERBREW_NOW",
            at.format("%Y-%m-%dT%H:%M:%S+00:00").to_string(),
        );
    };
    let setup = started.elapsed();
    while solved.len() < ai.len() && days < 120 {
        let mut now = day.and_hms_opt(13, 0, 0).unwrap();
        pin(now);
        let mut step = home.next();
        let mut spent = 0;
        let mut previous = String::new();
        for _ in 0..60 {
            let kind = text(&step["kind"]);
            if let Some(found) = job_words.find(&step.to_string()) {
                hits.insert(format!("{kind}: {}", found.as_str()));
            }
            if kind == "done" || solved.len() == ai.len() {
                break;
            }
            let took = match kind.as_str() {
                "drill" => step["drill"]["minutes"].as_i64().unwrap() * 60,
                "lesson" => 600,
                "card" => 60,
                "exercise" => 1200,
                _ => 30,
            };
            now += chrono::Duration::seconds(took);
            pin(now);
            let card = text_or_empty(&step["card"]["id"]);
            let tagged = list(&step["card"]["tags"]);
            let exercise = text_or_empty(&step["exercise"]["id"]);
            let done = home.complete(step, took, &solutions, "");
            if let Some(found) = job_words.find(&done["message"].to_string()) {
                hits.insert(format!("reply to {kind}: {}", found.as_str()));
            }
            if kind == "card" {
                for tag in tagged {
                    seen.entry(tag).or_default().insert(card.clone());
                }
                let limit = 90 * 60;
                if previous == "card" && spent < limit && limit <= spent + took {
                    crossed.insert(day);
                }
            }
            let log = fs::read_to_string(home.dir.path().join("teach/steps.jsonl")).unwrap();
            let last: Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
            if kind == "exercise" && ai.contains(&exercise) && last["outcome"] == "pass" {
                solved.insert(exercise);
            }
            spent += took;
            previous = kind;
            step = done["next"].clone();
        }
        days += 1;
        day = day.succ_opt().unwrap();
    }
    writeln!(
        std::io::stderr(),
        "corporate setup={setup:?} walk={:?} days={days}",
        started.elapsed() - setup
    )
    .unwrap();
    assert_eq!(solved.len(), ai.len(), "after {days} days");
    let deck = yaml(&repo().join("knowledge/cards/ai-engineering.yaml"));
    let deck = deck["cards"].as_array().unwrap();
    for tag in tags() {
        let all = deck.iter().filter(|c| list(&c["tags"]).contains(&tag));
        assert_eq!(
            seen.get(&tag).map_or(0, BTreeSet::len),
            all.count(),
            "{tag}"
        );
    }
    assert!(crossed.len() * 10 <= days, "{crossed:?} of {days} days");
    assert!(hits.is_empty(), "{hits:#?}");
}

/// A card of another subject that falls due again stays off a work machine.
fn a_work_machine_shows_only_cards_of_the_ai_areas() {
    let home = Home::new(
        "queue:\n- {id: g, kind: learn, title: AI engineering, topics: [ai engineering], minutes_per_day: 600}\n",
        None,
    );
    // Graded while the machine was personal: a behavioural card.
    home.write("machine.yaml", "role: personal\n");
    std::env::set_var("CAREERBREW_NOW", "2027-01-04T09:00");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
        .args(["cards", "grade", "kb-182800cfcc4c", "again"])
        .current_dir(repo())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    home.write("machine.yaml", "role: corporate\n");
    std::env::set_var("CAREERBREW_NOW", "2027-01-06T09:00+00:00");
    let step = home.next();
    let tags = tags();
    let of_the_areas = list(&step["card"]["tags"]).iter().any(|t| tags.contains(t));
    assert!(step["kind"] != "card" || of_the_areas, "{step}");
}

fn text_or_empty(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// Each walk sets this process's environment, so one runs at a time under
/// `cargo test`. nextest gives each its own process.
fn own_environment() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[test]
fn the_work_lane_walk_is_complete() {
    let _env = own_environment();
    the_work_lane_serves_the_whole_ai_course_and_nothing_else();
}

#[test]
fn the_corporate_walk_is_complete() {
    let _env = own_environment();
    the_whole_course_on_a_corporate_machine();
}

#[test]
fn a_work_machine_keeps_other_cards_off() {
    let _env = own_environment();
    a_work_machine_shows_only_cards_of_the_ai_areas();
}
