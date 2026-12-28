// Named exception to clippy.toml: a test checks that a written stamp is strict RFC 3339 (#2095).
#![allow(clippy::disallowed_methods)]
//! Teach me's order: exercises, then cards and drills, and the hint gates.
//! Also the shape of the shipped study material. Synthetic homes only (#1812).
use careerbrew_teacher::seams::AI_PATTERNS;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
const MONDAY: &str = "2027-01-04T09:00+00:00";
const PLAN: &str = "out/reports/job-switch-2027-01-04.json";
const CRASH: &str = "def contains_duplicate(nums):\n    return nums[0] in nums[1:]\n";

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn yaml(path: &Path) -> Value {
    careerbrew_setup::value::yaml_read(&fs::read_to_string(path).unwrap()).unwrap()
}

/// Every shipped exercise file, by its `id`.
fn exercises() -> BTreeMap<String, Value> {
    let folder = repo().join("knowledge/exercises");
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "yaml") {
            let row = yaml(&path);
            let id = row["id"].as_str().unwrap().to_owned();
            assert!(out.insert(id, row).is_none(), "twice: {}", path.display());
        }
    }
    out
}

fn areas() -> Vec<Value> {
    let file = repo().join("knowledge/curricula/ai-engineering/areas.yaml");
    yaml(&file)["areas"].as_array().unwrap().clone()
}

struct Home {
    dir: tempfile::TempDir,
    env: Vec<(&'static str, String)>,
}

impl Home {
    fn new(goal: &str) -> Self {
        let home = Self {
            dir: tempfile::tempdir().unwrap(),
            env: Vec::new(),
        };
        home.write(".plaintext", "");
        home.write("settings.yaml", "timezone: UTC\n");
        if !goal.is_empty() {
            home.write("goals.yaml", &format!("queue:\n- {goal}\n"));
        }
        home
    }

    fn ai(minutes: u32) -> Self {
        Self::new(&format!(
            "{{id: g, kind: learn, title: AI engineering, topics: [ai engineering], minutes_per_day: {minutes}}}"
        ))
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.dir.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn rows(&self, name: &str) -> Vec<Value> {
        fs::read_to_string(self.dir.path().join(name))
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn command(&self, now: &str, args: &[&str]) -> Command {
        let home = self.dir.path();
        let mut command = Command::new(BIN);
        command
            .args(args)
            .current_dir(repo())
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", home)
            .env("CAREERBREW_HOME", careerbrew_vault::test_home::marked(home))
            .env("CAREERBREW_KEY_FILE", home.join("backup.key"))
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NOW", now)
            .env("DO_NOT_TRACK", "1")
            .env("TZ", "UTC")
            .envs(self.env.iter().map(|(k, v)| (k, v)));
        command
    }

    fn json(&self, now: &str, args: &[&str]) -> Value {
        let out = self.command(now, args).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{args:?} at {now}: {out:?}");
        serde_json::from_str(&text).unwrap()
    }

    fn next(&self, now: &str) -> Value {
        self.json(now, &["teach", "next", "--json"])
    }

    /// Finishes `step` the right way, or with `code` for an exercise.
    fn finish(&self, now: &str, step: &Value, code: Option<&str>, seconds: &str) -> Value {
        let id = step["id"].as_str().unwrap();
        let mut args = vec!["teach", "complete", id, "--seconds", seconds, "--json"];
        let file = self.dir.path().join("given.txt");
        let path = file.to_str().unwrap().to_owned();
        let met;
        match step["kind"].as_str().unwrap() {
            "lesson" => args.extend(["--confirm", "yes"]),
            "card" => args.extend(["--rating", "easy"]),
            "exercise" => {
                let exercise = step["exercise"]["id"].as_str().unwrap();
                let solution = exercises()[exercise]["solution"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                fs::write(&file, code.unwrap_or(&solution)).unwrap();
                args.extend(["--code-file", &path]);
            }
            "drill" => {
                fs::write(&file, "a synthetic answer").unwrap();
                let ids = step["drill"]["criteria"].as_array().unwrap();
                met = ids
                    .iter()
                    .map(|row| row["id"].as_str().unwrap())
                    .collect::<Vec<_>>()
                    .join(",");
                args.extend(["--answer-file", &path, "--met", &met]);
            }
            _ => {}
        }
        self.json(now, &args)
    }

    fn confirm(&self, patterns: &[&str]) {
        self.write(
            "teach/state.json",
            &json!({ "confirmed_patterns": patterns }).to_string(),
        );
    }

    fn row(&self, kind: &str, outcome: &str, reference: &str, at: &str, seconds: u32) {
        let row = json!({"at": at, "kind": kind, "outcome": outcome, "seconds": seconds, "ref": reference, "rules": "x"});
        let old = fs::read_to_string(self.dir.path().join("teach/steps.jsonl")).unwrap_or_default();
        self.write("teach/steps.jsonl", &format!("{old}{row}\n"));
    }

    fn plan(&self, drill: &str) {
        let weeks = json!([{"date": "2027-01-04", "main": format!("drill {drill}")}]);
        self.write(PLAN, &json!({"version": 1, "weeks": weeks}).to_string());
    }

    /// Does steps the right way until a drill is next.
    fn until_drill(&self, now: &str) -> Value {
        let mut step = self.next(now);
        for _ in 0..12 {
            if step["kind"] == "drill" {
                break;
            }
            self.finish(now, &step, None, "60");
            step = self.next(now);
        }
        assert_eq!(step["kind"], "drill", "{step}");
        step
    }
}

#[test]
fn a_drill_follows_the_exercise_is_scored_once_and_waits_for_room() {
    // One AI drill a week, after the day's exercise. The second goal names it.
    for planned in [None, Some("ai-sd-evals-1")] {
        let home = Home::ai(600);
        home.confirm(AI_PATTERNS);
        if let Some(drill) = planned {
            home.plan(drill);
        }
        let step = home.until_drill(MONDAY);
        let id = step["drill"]["id"].as_str().unwrap().to_owned();
        assert_eq!(planned.unwrap_or(&id), id);
        let log = home.rows("teach/steps.jsonl");
        assert!(log.iter().any(|row| row["kind"] == "exercise"), "{id}");
        let later = "2027-01-04T09:20+00:00";
        home.finish(later, &step, None, "600");
        assert_eq!(
            home.rows("teach/steps.jsonl").last().unwrap()["seconds"],
            600
        );
        let attempts = home.rows("tutor/attempts.jsonl");
        assert_eq!(attempts.len(), 1, "{id}");
        assert_eq!(
            (&attempts[0]["item"], &attempts[0]["score"]),
            (&json!(id), &json!(1.0))
        );
        assert_ne!(home.next(later)["kind"], "drill", "one AI drill a week");
    }
    // It did not fit: first on the next day, also across the week boundary.
    for (spent_at, now) in [
        ("2027-01-04T09:00:00+00:00", "2027-01-05T09:00+00:00"),
        ("2027-01-10T09:00:00+00:00", "2027-01-11T09:00+00:00"),
    ] {
        let home = Home::ai(30);
        home.plan("ai-sd-evals-1");
        home.confirm(&AI_PATTERNS[..1]);
        home.row("exercise", "pass", "x", spent_at, 1500);
        assert_eq!(home.next(now)["drill"]["id"], "ai-sd-evals-1", "{now}");
    }
}

/// #2152: Python makes no folder when it only reads.
#[test]
fn a_next_step_and_a_refusal_make_no_teach_folder() {
    let home = Home::ai(600);
    let step = home.next(MONDAY);
    let id = step["id"].as_str().unwrap();
    for args in [
        ["teach", "complete", id],
        ["teach", "complete", "lesson:none"],
    ] {
        let out = home.command(MONDAY, &args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
    }
    assert!(!home.dir.path().join("teach").exists());
}

#[test]
fn two_finishes_of_one_step_record_it_once() {
    let home = Home::ai(600);
    let step = home.next(MONDAY);
    let id = step["id"].as_str().unwrap();
    let args = [
        "teach",
        "complete",
        id,
        "--confirm",
        "yes",
        "--seconds",
        "60",
    ];
    let spawn = || {
        let mut command = home.command(MONDAY, &args);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        command.spawn().unwrap()
    };
    // Hold the lock of the finish, so both pass their first check before either writes.
    let lock_file = home.dir.path().join(".teach-complete.lock");
    let lock = careerbrew_vault::lock::acquire_exact(&lock_file).unwrap();
    let mut children = [spawn(), spawn()];
    std::thread::sleep(std::time::Duration::from_secs(3));
    for child in &mut children {
        assert!(child.try_wait().unwrap().is_none(), "did not wait");
    }
    drop(lock);
    let mut codes = BTreeSet::new();
    let mut said = String::new();
    for child in children {
        let out = child.wait_with_output().unwrap();
        codes.insert(out.status.code());
        said.push_str(&String::from_utf8_lossy(&[out.stdout, out.stderr].concat()));
    }
    assert_eq!(codes, BTreeSet::from([Some(0), Some(2)]));
    assert!(said.contains("is not the current step"), "{said}");
    assert_eq!(home.rows("teach/steps.jsonl").len(), 1);
}

#[test]
fn new_cards_follow_solved_exercises_and_taught_areas() {
    let job = "{id: g, kind: job-search, title: AI Engineer, topics: [ai engineering], minutes_per_day: 600}";
    let areas = areas();
    let tag = |n: usize| areas[n]["card_tag"].as_str().unwrap();
    let tags = |step: &Value| step["card"]["tags"].as_array().cloned().unwrap_or_default();

    let home = Home::new(job);
    let mut kinds = Vec::new();
    for n in 0..9 {
        let step = home.next(MONDAY);
        kinds.push(step["kind"].as_str().unwrap().to_owned());
        if step["kind"] == "card" {
            assert!(tags(&step).contains(&json!(tag(0))), "step {n}: {step}");
        }
        home.finish(MONDAY, &step, None, "1");
    }
    let want = "lesson exercise card card exercise card card exercise card";
    assert_eq!(kinds.join(" "), want);
    let back = home.next("2027-02-20T09:00+00:00");
    assert_eq!(
        (&back["kind"], &back["card"]["mode"]),
        (&json!("card"), &json!("review"))
    );

    // After an exercise: which step comes next.
    let first = AI_PATTERNS[0];
    let after = |goal: &str, outcome: &str, patterns: &[&str], reference: &str| {
        let home = Home::new(goal);
        home.confirm(patterns);
        home.row(
            "exercise",
            outcome,
            reference,
            "2027-01-04T09:00:00+00:00",
            0,
        );
        home
    };
    let second = areas[1]["pattern"].as_str().unwrap();
    let solved = exercises()
        .iter()
        .find(|(_, row)| row["pattern"] == second)
        .map(|(id, _)| id.clone())
        .unwrap();
    let step = after(job, "pass", &[first, second], &solved).next(MONDAY);
    assert!(tags(&step).contains(&json!(tag(1))), "{step}");
    let no_topic =
        "{id: g, kind: job-search, title: AI Engineer, topics: [], minutes_per_day: 600}";
    for (goal, outcome, kind) in [(job, "fail", "exercise"), (no_topic, "pass", "lesson")] {
        let step = after(goal, outcome, &[first], "x").next(MONDAY);
        assert_eq!(step["kind"], kind, "{outcome}");
    }
    // Two low ratings of cards, or no new cards a day, stop the new card.
    let low =
        json!({"at": "2027-01-04T09:00:00+00:00", "text": "too many", "step": "card", "rating": 1});
    for (file, text) in [
        ("teach/feedback.jsonl", format!("{low}\n{low}\n")),
        (
            "settings.yaml",
            "timezone: UTC\ncards_new_per_day: 0\n".to_owned(),
        ),
    ] {
        let home = after(job, "pass", &[first], "x");
        assert_eq!(home.next(MONDAY)["kind"], "card", "{file}");
        home.write(file, &text);
        assert_eq!(home.next(MONDAY)["kind"], "exercise", "{file}");
    }
}

#[test]
fn system_design_cards_open_after_every_other_lesson() {
    let home = Home::ai(600);
    let areas = areas();
    let other: Vec<_> = areas
        .iter()
        .filter(|a| a["pattern"].is_string())
        .map(|a| a["card_tag"].clone())
        .collect();
    let public = repo().join("knowledge/cards");
    let root = home.dir.path();
    // The only test here that calls a store reader in process.
    std::env::set_var("CAREERBREW_HOME", careerbrew_vault::test_home::marked(root));
    std::env::set_var("CAREERBREW_KEY_FILE", root.join("backup.key"));
    for (id, card) in careerbrew_tutor::cards::all_cards(root, &public).unwrap() {
        let tags = card["tags"].as_array().cloned().unwrap_or_default();
        if tags.iter().any(|t| other.contains(t)) {
            careerbrew_tutor::cards::suspend(root, &public, &id).unwrap();
        }
    }
    // This week's drill is done.
    home.row(
        "drill",
        "good",
        "ai-debug-rag-1",
        "2027-01-04T08:00:00+00:00",
        0,
    );
    home.confirm(&AI_PATTERNS[1..]);
    home.row("exercise", "pass", "x", "2027-01-04T09:00:00+00:00", 0);
    assert_eq!(
        home.next(MONDAY)["kind"],
        "lesson",
        "one lesson is still open"
    );
    home.confirm(AI_PATTERNS);
    let step = home.next(MONDAY);
    let design = areas.iter().find(|a| !a["pattern"].is_string()).unwrap();
    let tags = step["card"]["tags"].as_array().unwrap();
    assert!(tags.contains(&design["card_tag"]), "{step}");
}

/// A practice goal with a catalog of two copies of one exercise.
fn practice() -> (Home, tempfile::TempDir) {
    let catalog = tempfile::tempdir().unwrap();
    let source = repo().join("knowledge/exercises/001-contains-duplicate.yaml");
    let first = fs::read_to_string(source).unwrap();
    fs::write(catalog.path().join("001-contains-duplicate.yaml"), &first).unwrap();
    let mut home = Home::new("{id: g, kind: custom, title: Practice, minutes_per_day: 600}");
    home.env = vec![(
        "CAREERBREW_EXERCISES",
        catalog.path().to_str().unwrap().to_owned(),
    )];
    (home, catalog)
}

/// The next step that is not a mistake to acknowledge or a due card.
fn next_work(home: &Home, now: &str) -> Value {
    for _ in 0..10 {
        let step = home.next(now);
        if step["kind"] != "mistake" && step["kind"] != "card" {
            return step;
        }
        home.finish(now, &step, None, "1");
    }
    panic!("only mistakes and cards at {now}");
}

#[test]
fn hints_and_the_solution_open_only_after_failed_attempts() {
    let setup = Home::new("").next(MONDAY);
    assert_eq!(setup["kind"], "goal");
    assert_eq!(setup["setup"], "careerbrew goals set \"<your goal>\"");

    let (home, _catalog) = practice();
    let lesson = home.next(MONDAY);
    assert_eq!(
        (&lesson["kind"], &lesson["pattern"]),
        (&json!("lesson"), &json!("arrays and hashing"))
    );
    let next = &home.finish(MONDAY, &lesson, None, "1")["next"];
    assert_eq!(next["kind"], "exercise");
    assert_eq!(next["exercise"]["hints"], json!([]));
    assert!(next["exercise"].get("solution").is_none());

    let mut step = next.clone();
    for tries in 1..=3 {
        let done = home.finish(MONDAY, &step, Some(CRASH), "1");
        assert_eq!(done["result"]["grade"]["correct"], false, "try {tries}");
        assert_eq!(
            !done["result"]["solution"].is_null(),
            tries == 3,
            "try {tries}"
        );
        if tries < 3 {
            let message = done["message"].as_str().unwrap();
            assert!(message.contains("hint is unlocked"), "{message}");
        }
        if tries == 2 {
            let repeat = home.next(MONDAY);
            assert_eq!(repeat["kind"], "mistake", "a repeated mistake is next");
            assert_ne!(
                home.finish(MONDAY, &repeat, None, "1")["next"]["kind"],
                "mistake"
            );
        }
        if tries < 3 {
            step = next_work(&home, MONDAY);
            let hints = step["exercise"]["hints"].as_array().unwrap();
            assert_eq!(hints.len(), tries, "try {tries}");
            let watch = step["exercise"]["watch_out"].as_array().unwrap();
            assert!(!watch.is_empty(), "try {tries}");
        }
    }
    // It comes back after the retry days, and then passes.
    let later = "2027-01-07T10:00+00:00";
    let back = next_work(&home, later);
    assert_eq!(back["exercise"]["id"], "contains-duplicate", "{back}");
    let done = home.finish(later, &back, None, "1");
    assert_eq!(done["result"]["grade"]["correct"], true);
    assert!(done["message"].as_str().unwrap().contains("All tests pass"));
}

#[test]
fn a_failed_second_exercise_shows_the_solved_one_and_a_lesson_comes_back() {
    let (home, catalog) = practice();
    let first = fs::read_to_string(catalog.path().join("001-contains-duplicate.yaml")).unwrap();
    let second = first
        .replace("id: contains-duplicate", "id: contains-duplicate-2")
        .replace("order: 1", "order: 2");
    fs::write(catalog.path().join("002-again.yaml"), second).unwrap();
    let lesson = home.next(MONDAY);
    let exercise = home.finish(MONDAY, &lesson, None, "1")["next"].clone();
    home.finish(MONDAY, &exercise, None, "1");
    for _ in 0..2 {
        let mut step = next_work(&home, MONDAY);
        // The copy has no solution of its own in the shipped bank.
        step["exercise"]["id"] = json!("contains-duplicate");
        home.finish(MONDAY, &step, Some(CRASH), "1");
    }
    let step = next_work(&home, MONDAY);
    assert_eq!(step["exercise"]["id"], "contains-duplicate-2", "{step}");
    assert!(
        step["exercise"]["worked_example"]["title"].is_string(),
        "{step}"
    );

    let (home, _catalog) = practice();
    let id = home.next(MONDAY)["id"].as_str().unwrap().to_owned();
    let args = [
        "teach",
        "complete",
        &id,
        "--confirm",
        "not-yet",
        "--seconds",
        "1",
        "--json",
    ];
    home.json(MONDAY, &args);
    assert_eq!(home.rows("tutor/mistakes.jsonl")[0]["kind"], "concept");
    let mut step = home.next(MONDAY);
    for _ in 0..5 {
        if step["kind"] == "lesson" {
            break;
        }
        step = home.finish(MONDAY, &step, None, "1")["next"].clone();
    }
    assert!(step["example"]["solution"].is_string(), "{step}");
}

#[test]
fn study_material_has_whole_rubrics_real_references_and_fading_order() {
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    let mut rubrics = BTreeSet::new();
    for entry in fs::read_dir(repo().join("knowledge/rubrics")).unwrap() {
        let rubric = yaml(&entry.unwrap().path());
        let name = text(&rubric["id"]);
        let mut ids = BTreeSet::new();
        for row in rubric["criteria"].as_array().unwrap() {
            let keys: Vec<_> = row.as_object().unwrap().keys().cloned().collect();
            assert_eq!(keys, ["cues", "id", "text"], "{name}: quote the text");
            assert!(ids.insert(text(&row["id"])), "{name}");
            assert!(text(&row["text"]).len() > 20, "{name}");
            let cues = row["cues"].as_array().unwrap();
            assert!(!cues.is_empty(), "{name}");
            assert!(
                cues.iter().all(|c| text(c) == text(c).to_lowercase()),
                "{name}"
            );
        }
        rubrics.insert(name);
    }
    let items = yaml(&repo().join("knowledge/topics.yaml"))["items"].clone();
    let mut ids = BTreeSet::new();
    let mut staged = BTreeMap::<String, Vec<(usize, String)>>::new();
    let mut per_rubric = BTreeMap::<String, usize>::new();
    for item in items.as_array().unwrap() {
        let id = text(&item["id"]);
        assert!(ids.insert(id.clone()), "{id} twice");
        for key in ["topic", "teach", "prompt"] {
            assert!(item[key].is_string(), "{id}: {key}");
        }
        assert!(rubrics.contains(&text(&item["rubric"])), "{id}");
        assert!(
            ["coding", "system-design", "behavioral"].contains(&text(&item["round"]).as_str()),
            "{id}"
        );
        *per_rubric.entry(text(&item["rubric"])).or_default() += 1;
        if let Some(stage) = item["stage"].as_str() {
            let order = ["worked", "faded", "solo"]
                .iter()
                .position(|s| *s == stage)
                .unwrap();
            let rows = staged.entry(text(&item["topic"])).or_default();
            rows.push((order, text(&item["teach"])));
        }
    }
    for (rubric, least) in [
        ("staff-system-design", 5),
        ("staff-behavioral", 5),
        ("deep-dive", 3),
    ] {
        assert!(per_rubric[rubric] >= least, "{rubric}");
    }
    assert!(exercises().len() >= 100);
    for (topic, steps) in [
        (
            "staff system design",
            [
                "Scope",
                "Numbers",
                "Design",
                "Trade-off",
                "10x",
                "Operations",
            ],
        ),
        (
            "llm system design",
            ["Scope", "Scoring", "Data", "Flow", "Numbers", "Failure"],
        ),
    ] {
        let rows = &staged[topic];
        assert!(steps.iter().all(|s| rows[0].1.contains(s)), "{topic}");
    }
    for (topic, rows) in &staged {
        let order: Vec<_> = rows.iter().map(|row| row.0).collect();
        assert_eq!(
            (order.first(), order.last()),
            (Some(&0), Some(&2)),
            "{topic}"
        );
        assert!(order.contains(&1) && order.is_sorted(), "{topic}");
    }
    // A new learner of one topic gets the worked example first, then faded ones.
    let mut bank: BTreeMap<String, Value> = items
        .as_array()
        .unwrap()
        .iter()
        .map(|item| (text(&item["id"]), item.clone()))
        .collect();
    let order: Vec<String> = bank.keys().cloned().collect();
    let at = chrono::DateTime::parse_from_rfc3339("2027-01-04T09:00:00+00:00").unwrap();
    let focus = ["staff system design".to_owned()];
    let mut served = Vec::new();
    for _ in 0..3 {
        let next = careerbrew_tutor::engine::select_next(
            &bank,
            &order,
            &BTreeMap::new(),
            &focus,
            at,
            || Ok(false),
            || Ok(Vec::new()),
        )
        .unwrap()
        .unwrap();
        served.push(text(&next["stage"]));
        bank.remove(&text(&next["id"]));
    }
    assert_eq!(served, ["worked", "faded", "faded"]);
    let sources = yaml(&repo().join("knowledge/sources.yaml"))["sources"].clone();
    let strategy = yaml(&repo().join("knowledge/strategy.yaml"));
    for id in [
        "drill-retrieval",
        "drill-spacing",
        "drill-interleave",
        "drill-deliberate",
        "drill-fading",
        "weekly-calibration",
    ] {
        let rules = strategy["rules"].as_array().unwrap();
        let rule = rules.iter().find(|r| r["id"] == id).unwrap();
        let cited = rule["sources"].as_array().unwrap();
        assert!(!cited.is_empty(), "{id}");
        for source in cited {
            let url = sources[text(source)]["url"].as_str().unwrap();
            assert!(url.starts_with("https://"), "{id}");
        }
    }
}

#[test]
fn a_review_in_between_does_not_cancel_the_new_card() {
    let home = Home::ai(600);
    let first = AI_PATTERNS[0];
    let solved = exercises()
        .iter()
        .find(|(_, row)| row["pattern"] == first)
        .map(|(id, _)| id.clone())
        .unwrap();
    home.confirm(&[first]);
    let line = |kind: &str, outcome: &str, reference: &str, new: bool| {
        let at = "2027-01-04T09:00:00+00:00";
        let mut row = json!({"at": at, "kind": kind, "outcome": outcome, "seconds": 0, "ref": reference, "rules": "x"});
        if new {
            row["new"] = json!(true);
        }
        format!("{row}\n")
    };
    home.write(
        "teach/steps.jsonl",
        &[
            line("card", "good", "synthetic-card", true),
            line("exercise", "pass", &solved, false),
            line("card", "good", "synthetic-card", false),
            line("approve", "yes", "", false),
        ]
        .concat(),
    );
    let step = home.next(MONDAY);
    assert_eq!(
        (&step["kind"], &step["card"]["mode"]),
        (&json!("card"), &json!("new")),
        "the solved exercise still earns its card"
    );
    home.finish(MONDAY, &step, None, "1");
    let second = home.next(MONDAY);
    assert_eq!(second["kind"], "card", "this area has more cards: {second}");
    home.finish(MONDAY, &second, None, "1");
    assert_eq!(home.next(MONDAY)["kind"], "exercise", "never a third card");
}
