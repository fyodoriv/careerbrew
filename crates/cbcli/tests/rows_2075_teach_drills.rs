//! Teach me offers drills, gives design cards on time, and finishes a step
//! from an agent (#2075).
//! Synthetic homes only.
use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const BIN: &str = env!("CARGO_BIN_EXE_careerbrew-native");
const MONDAY: &str = "2027-01-04T09:00+00:00";
const LOG: &str = "teach/steps.jsonl";
const PLAN: &str = "out/reports/job-switch-2027-01-04.json";
const DRILL_TOPICS: [&str; 3] = ["llm system design", "ai debugging", "ai project deep-dive"];

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn yaml(path: &Path) -> Value {
    careerbrew_setup::value::yaml_read(&fs::read_to_string(path).unwrap()).unwrap()
}

/// The shipped exercises, each with its file.
fn exercises() -> Vec<(PathBuf, Value)> {
    fs::read_dir(repo().join("knowledge/exercises"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == "yaml"))
        .map(|path| (path.clone(), yaml(&path)))
        .collect()
}

fn areas() -> Vec<Value> {
    let file = repo().join("knowledge/curricula/ai-engineering/areas.yaml");
    yaml(&file)["areas"].as_array().unwrap().clone()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap().to_owned()
}

fn patterns() -> Vec<String> {
    areas()
        .iter()
        .filter_map(|a| a["pattern"].as_str().map(str::to_owned))
        .collect()
}

fn area_tags() -> Vec<String> {
    areas().iter().map(|a| text(&a["card_tag"])).collect()
}

/// The card tag of the area with drills and no exercises: system design.
fn design_tag() -> String {
    let all = areas();
    let design = all.iter().find(|a| !a["pattern"].is_string()).unwrap();
    text(&design["card_tag"])
}

fn ai_cards() -> Vec<Value> {
    let file = repo().join("knowledge/cards/ai-engineering.yaml");
    yaml(&file)["cards"].as_array().unwrap().clone()
}

fn tags_of(step: &Value) -> Vec<String> {
    let tags = step["card"]["tags"].as_array().cloned().unwrap_or_default();
    tags.iter().map(text).collect()
}

fn solution(step: &Value) -> String {
    let id = &step["exercise"]["id"];
    let found = exercises().into_iter().find(|(_, row)| &row["id"] == id);
    text(&found.unwrap().1["solution"])
}

fn criteria(step: &Value) -> Vec<String> {
    let rows = step["drill"]["criteria"].as_array().unwrap();
    rows.iter().map(|row| text(&row["id"])).collect()
}

struct Home {
    dir: tempfile::TempDir,
    catalog: Option<PathBuf>,
}

impl Home {
    fn bare() -> Self {
        let home = Self {
            dir: tempfile::tempdir().unwrap(),
            catalog: None,
        };
        home.write(".plaintext", "");
        home.write("settings.yaml", "timezone: UTC\n");
        home
    }

    fn goal(kind: &str, minutes: u32) -> Self {
        let home = Self::bare();
        home.set_goal(kind, minutes);
        home
    }

    fn set_goal(&self, kind: &str, minutes: u32) {
        self.write(
            "goals.yaml",
            &format!("queue:\n- {{id: g, kind: {kind}, title: AI engineering, topics: [ai engineering], minutes_per_day: {minutes}}}\n"),
        );
    }

    fn ai(minutes: u32) -> Self {
        Self::goal("learn", minutes)
    }

    fn corporate(self) -> Self {
        self.write("machine.yaml", "role: corporate\n");
        self
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn rows(&self, name: &str) -> Vec<Value> {
        fs::read_to_string(self.path(name))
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
            .env("TZ", "UTC");
        if let Some(catalog) = &self.catalog {
            command.env("CAREERBREW_EXERCISES", catalog);
        }
        command
    }

    /// The exit code and everything the command said.
    fn said(&self, now: &str, args: &[&str]) -> (Option<i32>, String) {
        let out = self.command(now, args).output().unwrap();
        let said = [out.stdout, out.stderr].concat();
        (
            out.status.code(),
            String::from_utf8_lossy(&said).into_owned(),
        )
    }

    fn json(&self, now: &str, args: &[&str]) -> Value {
        let out = self.command(now, args).output().unwrap();
        assert!(out.status.success(), "{args:?} at {now}: {out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    }

    fn next(&self, now: &str) -> Value {
        self.json(now, &["teach", "next", "--json"])
    }

    /// `teach complete` with what a learner gives for a step done right.
    fn finish(&self, now: &str, step: &Value, seconds: u32) -> Value {
        self.answer(now, step, seconds, None)
    }

    fn answer(&self, now: &str, step: &Value, seconds: u32, unknown: Option<&str>) -> Value {
        let (id, seconds) = (text(&step["id"]), seconds.to_string());
        let mut args = vec!["teach", "complete", &id, "--seconds", &seconds, "--json"];
        let file = self.path("given.txt");
        let path = file.to_str().unwrap().to_owned();
        let met;
        match step["kind"].as_str().unwrap() {
            "lesson" => args.extend(["--confirm", "yes"]),
            "card" => args.extend(["--rating", "easy"]),
            "exercise" => {
                fs::write(&file, solution(step)).unwrap();
                args.extend(["--code-file", &path]);
            }
            "drill" => {
                let hard = unknown == step["drill"]["id"].as_str();
                let said = if hard {
                    "I do not know"
                } else {
                    "a synthetic answer"
                };
                fs::write(&file, said).unwrap();
                met = if hard {
                    String::new()
                } else {
                    criteria(step).join(",")
                };
                args.extend(["--answer-file", &path, "--met", &met]);
            }
            _ => {}
        }
        self.json(now, &args)
    }

    fn confirm(&self, confirmed: &[String]) {
        let state = json!({ "confirmed_patterns": confirmed });
        self.write("teach/state.json", &state.to_string());
    }

    fn row(&self, kind: &str, reference: &str, at: &str, seconds: u32) {
        let row = json!({"at": at, "kind": kind, "outcome": "good", "seconds": seconds, "ref": reference, "rules": "x"});
        let old = fs::read_to_string(self.path(LOG)).unwrap_or_default();
        self.write(LOG, &format!("{old}{row}\n"));
    }

    fn plan(&self, drill: &str) {
        let weeks = json!([{"date": "2027-01-04", "main": format!("drill {drill}")}]);
        self.write(PLAN, &json!({"version": 1, "weeks": weeks}).to_string());
    }

    fn last_seconds(&self) -> Value {
        self.rows(LOG).last().unwrap()["seconds"].clone()
    }

    /// Today's minutes of study, as `teacher.summary` counts them.
    fn minutes(&self) -> u64 {
        let rows = self.rows(LOG);
        rows.iter()
            .map(|r| r["seconds"].as_u64().unwrap())
            .sum::<u64>()
            / 60
    }

    /// The job-search hours the product reports.
    fn hours(&self, now: &str) -> Option<f64> {
        self.json(now, &["jobs", "week", "--json"])["values"]["hours-total"].as_f64()
    }

    /// The seconds `search.hour_rows` turns into job-search hours.
    fn study_seconds(&self) -> u64 {
        let mut rows = self.rows(LOG);
        rows.retain(|r| r["kind"] == "lesson");
        for file in ["card-reviews", "attempts", "exercise-attempts"] {
            rows.extend(self.rows(&format!("tutor/{file}.jsonl")));
        }
        assert!(!self.path("jobs/search-hours.jsonl").exists());
        rows.iter().filter_map(|r| r["seconds"].as_u64()).sum()
    }

    fn grade_again(&self, now: &str) {
        let tag = json!(area_tags()[0]);
        let cards = ai_cards();
        let card = cards
            .iter()
            .find(|c| c["tags"].as_array().unwrap().contains(&tag))
            .unwrap();
        let id = text(&card["id"]);
        // `cards grade` reads a plain pinned time only; an offset goes to Python.
        let now = now.trim_end_matches("+00:00");
        let (code, said) = self.said(now, &["cards", "grade", &id, "again"]);
        assert_eq!(code, Some(0), "{said}");
    }
}

#[test]
fn a_first_drill_has_an_ai_topic_and_criteria_and_counts_its_minutes() {
    let home = Home::ai(600);
    home.confirm(&patterns());
    let mut step = home.next(MONDAY);
    for _ in 0..6 {
        if step["kind"] == "drill" {
            break;
        }
        home.finish(MONDAY, &step, 60);
        step = home.next(MONDAY);
    }
    assert_eq!(step["kind"], "drill", "{step}");
    let topic = step["drill"]["topic"].as_str().unwrap();
    assert!(DRILL_TOPICS.contains(&topic), "{step}");
    assert!(!criteria(&step).is_empty(), "{step}");
    assert!(home.rows(LOG).iter().any(|r| r["kind"] == "exercise"));
    let before = home.minutes();
    // The CLI includes the summary on the budget-complete step.
    home.set_goal("learn", 1);
    assert_eq!(home.next(MONDAY)["summary"]["minutes"], before);
    home.set_goal("learn", 600);
    let later = "2027-01-04T09:20+00:00";
    home.finish(later, &step, 600);
    assert_eq!(home.minutes(), before + 10);
    let attempts = home.rows("tutor/attempts.jsonl");
    assert_eq!(attempts.len(), 1);
    assert!(attempts[0].get("owner_grade").is_none());
    assert_eq!(attempts[0]["item"], step["drill"]["id"]);
    assert_eq!(attempts[0]["at"], "2027-01-04T09:20:00+00:00");
    let next = home.next(later);
    assert_ne!(next["kind"], "drill", "one AI drill a week");
    home.set_goal("learn", 1);
    assert_eq!(home.next(later)["summary"]["minutes"], before + 10);
}

#[test]
fn a_drill_answer_stops_on_a_damaged_schedule_before_the_attempt() {
    let home = Home::ai(30);
    home.plan("ai-sd-evals-1");
    home.confirm(&patterns()[..1]);
    home.write(
        LOG,
        "{\"kind\":\"exercise\",\"outcome\":\"pass\",\"ref\":\"x\",\"at\":\"2027-01-04T09:00:00+00:00\",\"seconds\":1500}\n",
    );
    let now = "2027-01-05T09:00+00:00";
    let step = home.next(now);
    assert_eq!(step["drill"]["id"], "ai-sd-evals-1", "{step}");
    let damaged = r#"[{"old":{}}]"#;
    home.write("tutor/cards.json", damaged);
    home.write("given.txt", "I do not know");
    let given = home.path("given.txt");
    let id = text(&step["id"]);
    let args = [
        "teach",
        "complete",
        &id,
        "--seconds",
        "60",
        "--answer-file",
        given.to_str().unwrap(),
        "--met",
        "",
    ];

    let (code, said) = home.said(now, &args);

    assert_ne!(code, Some(0), "{said}");
    assert!(said.contains("cards.json"), "{said}");
    assert!(home.rows("tutor/attempts.jsonl").is_empty());
    let cards = std::fs::read_to_string(home.path("tutor/cards.json")).unwrap();
    assert_eq!(cards, damaged);
}

#[test]
fn a_planned_drill_waits_until_there_is_room_and_scores_once() {
    for (spent_day, new_day) in [("2027-01-04", "2027-01-05"), ("2027-01-10", "2027-01-11")] {
        let home = Home::ai(30);
        home.plan("ai-sd-evals-1");
        home.confirm(&patterns()[..1]);
        home.write(
            LOG,
            &format!(
                "{{\"kind\":\"exercise\",\"outcome\":\"pass\",\"ref\":\"x\",\"at\":\"{spent_day}T09:00:00+00:00\",\"seconds\":1500}}\n"
            ),
        );
        let now = format!("{new_day}T09:00+00:00");
        let step = home.next(&now);
        assert_eq!(step["kind"], "drill", "{step}");
        assert_eq!(step["drill"]["id"], "ai-sd-evals-1", "{step}");
        home.finish(&now, &step, 60);
        let attempts = home.rows("tutor/attempts.jsonl");
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0]["item"], "ai-sd-evals-1");
        assert_eq!(attempts[0]["score"].as_f64(), Some(1.0));
        assert_ne!(home.next(&now)["kind"], "drill");
    }
}

#[test]
fn work_drills_are_ai_drills_and_never_come_from_the_plan() {
    let mut home = Home::ai(600).corporate();
    let catalog = home.path("no-exercises");
    fs::create_dir_all(&catalog).unwrap();
    home.catalog = Some(catalog);
    home.write("settings.yaml", "timezone: UTC\ncards_new_per_day: 0\n");
    home.plan("sd-rate-limiter");
    home.confirm(&patterns());
    let mut served = 0;
    let monday = chrono::NaiveDate::from_ymd_opt(2027, 1, 4).unwrap();
    for week in 0..20 {
        let now = format!("{}T09:00+00:00", monday + chrono::Days::new(7 * week));
        let step = home.next(&now);
        if step["kind"] != "drill" {
            continue;
        }
        let topic = step["drill"]["topic"].as_str().unwrap();
        assert!(DRILL_TOPICS.contains(&topic), "{step}");
        assert_ne!(step["drill"]["id"], "sd-rate-limiter");
        home.answer(&now, &step, 1, step["drill"]["id"].as_str());
        served += 1;
    }
    assert!(served > 0);
}

#[test]
fn the_first_design_drill_opens_the_design_cards() {
    let home = Home::ai(600);
    home.plan("ai-sd-evals-1");
    home.confirm(&patterns()[..1]);
    let design = design_tag();
    let mut step = home.next(MONDAY);
    for _ in 0..12 {
        if step["kind"] == "drill" {
            break;
        }
        assert!(
            !tags_of(&step).contains(&design),
            "before the drill: {step}"
        );
        home.finish(MONDAY, &step, 60);
        step = home.next(MONDAY);
    }
    assert_eq!(step["kind"], "drill", "{step}");
    assert_eq!(step["drill"]["id"], "ai-sd-evals-1", "{step}");
    let mut following = home.finish(MONDAY, &step, 60)["next"].clone();
    let attempts = home.rows("tutor/attempts.jsonl");
    assert_eq!(attempts.len(), 1);
    assert_eq!(attempts[0]["item"], "ai-sd-evals-1");
    assert_eq!(attempts[0]["score"].as_f64(), Some(1.0));
    assert_ne!(following["kind"], "drill");
    for _ in 0..3 {
        if tags_of(&following).contains(&design) {
            return;
        }
        following = home.finish(MONDAY, &following, 60)["next"].clone();
    }
    panic!("no design card within 3 steps of the first design drill");
}

#[test]
fn a_claimed_time_is_cut_to_what_can_be_true() {
    for (now, saved, claimed, credited) in [
        ("2027-01-04T09:00", "", 86_400, 7_200_u64),
        ("2027-01-04T00:10", "", 3_600, 600),
        ("2027-01-04T09:00", "2027-01-04T08:55:00+00:00", 3_600, 300),
    ] {
        let now = format!("{now}+00:00");
        let home = Home::ai(600);
        if !saved.is_empty() {
            home.row("card", "x", saved, 0);
        }
        let step = home.next(&now);
        home.finish(&now, &step, claimed);
        let seconds = home.last_seconds().as_u64().unwrap();
        assert_eq!(seconds, credited, "{now} {saved}");
    }
}

#[test]
fn a_long_step_is_recognised_and_only_part_of_it_is_credited() {
    for (start, submit, claimed, credited) in [
        // A card falls due during three hours of work.
        ("2027-01-04T09:00", "2027-01-04T12:00", 10_800, 7_200),
        // The step crosses midnight, where a skipped lesson comes back.
        ("2027-01-04T23:54", "2027-01-05T00:02", 480, 120),
    ] {
        let (start, submit) = (format!("{start}+00:00"), format!("{submit}+00:00"));
        let home = Home::ai(600);
        let first = text(&home.next(&start)["id"]);
        let skip = ["teach", "complete", &first, "--skip", "--seconds", "0"];
        assert_eq!(home.said(&start, &skip).0, Some(0));
        let step = home.next(&start);
        home.grade_again(&start);
        home.finish(&submit, &step, claimed);
        let last = home.rows(LOG).pop().unwrap();
        let seconds = last["seconds"].as_u64().unwrap();
        assert_eq!(last["ref"], step["pattern"], "{submit}");
        assert_eq!(seconds, credited, "{submit}");
    }
}

#[test]
fn an_unrelated_card_limits_credit_without_consuming_the_open_lesson() {
    let home = Home::ai(10);
    let id = text(&home.next(MONDAY)["id"]);
    home.row("card", "x", "2027-01-04T08:00:00+00:00", 600);
    let args = [
        "teach",
        "complete",
        &id,
        "--confirm",
        "yes",
        "--seconds",
        "86400",
    ];
    let (code, said) = home.said(MONDAY, &args);
    // Intentional difference from Python (#1454). A card changes the
    // remaining budget, but only this lesson can consume its occurrence.
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(home.last_seconds(), 3600);
    assert_eq!(home.said(MONDAY, &args).0, Some(2));
    assert_eq!(home.rows(LOG).len(), 2);
}

#[test]
fn reading_the_input_does_not_hold_the_lock() {
    let home = Home::ai(600);
    let id = text(&home.next(MONDAY)["id"]);
    let args = [
        "teach",
        "complete",
        &id,
        "--confirm",
        "yes",
        "--seconds",
        "60",
        "--explain-file",
        "-",
    ];
    let mut command = home.command(MONDAY, &args);
    command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = command.stderr(Stdio::piped()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(3));
    assert!(
        child.try_wait().unwrap().is_none(),
        "did not wait for input"
    );
    let lock_file = home.path(".teach-complete.lock");
    let (sent, got) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        drop(careerbrew_vault::lock::acquire_exact(&lock_file).unwrap());
        sent.send(()).unwrap();
    });
    let free = got.recv_timeout(std::time::Duration::from_secs(10));
    assert!(free.is_ok(), "the waiting reader holds the lock");
    let mut input = child.stdin.take().unwrap();
    input.write_all(b"in my own words").unwrap();
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    let saved = home.rows("teach/explanations.jsonl");
    assert_eq!(saved.last().unwrap()["text"], "in my own words");
}

#[test]
fn a_skipped_lesson_earns_no_time_and_comes_back_the_next_day() {
    let home = Home::ai(600);
    let first = home.next(MONDAY);
    let id = text(&first["id"]);
    let args = [
        "teach",
        "complete",
        &id,
        "--skip",
        "--seconds",
        "14400",
        "--json",
    ];
    let done = home.json(MONDAY, &args);
    assert_eq!(home.last_seconds(), 0);
    assert_eq!(home.study_seconds(), 0);
    assert_eq!(home.hours(MONDAY), Some(0.0));
    assert_ne!(done["next"]["pattern"], first["pattern"]);
    let tomorrow = home.next("2027-01-05T09:00+00:00");
    assert_eq!(tomorrow["pattern"], first["pattern"]);
}

#[test]
fn a_bad_date_in_an_old_attempt_does_not_stop_teaching() {
    let home = Home::ai(600);
    home.write(
        "tutor/attempts.jsonl",
        "{\"item\": \"x\", \"at\": \"bad-date\"}\n",
    );
    assert_eq!(home.next(MONDAY)["kind"], "lesson");
}

#[test]
fn a_refusal_reads_no_file_and_writes_no_record() {
    let home = Home::ai(600);
    let id = text(&home.next(MONDAY)["id"]);
    let missing = home.path("missing.py");
    let missing = missing.to_str().unwrap();
    for (step, want) in [
        (id.as_str(), "--confirm"),
        ("lesson:none", "is not the current step"),
    ] {
        let args = [
            "teach",
            "complete",
            step,
            "--code-file",
            missing,
            "--seconds",
            "60",
        ];
        let (code, said) = home.said(MONDAY, &args);
        assert_eq!(code, Some(2), "{said}");
        assert!(said.contains(want), "{said}");
    }
    assert!(!home.path("teach").exists());
}

#[test]
fn a_finished_step_cannot_be_resubmitted() {
    let home = Home::ai(600);
    let first = home.next(MONDAY);
    home.finish(MONDAY, &first, 60);
    let rows = home.rows(LOG);
    assert_eq!(rows.len(), 1);
    let (code, said) = home.said(
        MONDAY,
        &[
            "teach",
            "complete",
            first["id"].as_str().unwrap(),
            "--confirm",
            "yes",
            "--seconds",
            "60",
        ],
    );
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("is not the current step"), "{said}");
    assert_eq!(home.rows(LOG), rows);
}

#[test]
fn a_review_falling_due_does_not_cancel_an_open_validation() {
    let mut home = Home::ai(600);
    home.grade_again(MONDAY);
    let empty = home.path("no-exercises");
    fs::create_dir(&empty).unwrap();
    home.catalog = Some(empty);
    home.write("settings.yaml", "timezone: UTC\ncards_new_per_day: 0\n");
    home.write(
        "tutor/decks/mine.yaml",
        "cards:\n- {id: check-one, question: 'Why jitter?', answer: Spread load., topic: systems}\n",
    );
    let step = home.next(MONDAY);
    assert_eq!(step["id"], "validate:check-one", "{step}");
    let later = "2027-01-04T09:40+00:00";
    assert_eq!(home.next(later)["card"]["mode"], "review");
    let args = [
        "teach",
        "complete",
        "validate:check-one",
        "--confirm",
        "yes",
        "--seconds",
        "2400",
    ];
    let (code, said) = home.said(later, &args);
    assert_eq!(code, Some(0), "{said}");
    let rows = home.rows(LOG);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["outcome"], "keep");
    assert_eq!(rows[0]["seconds"], 2400);
    assert_eq!(home.said(later, &args).0, Some(2));
    assert_eq!(home.rows(LOG), rows);
}

#[test]
fn skipping_the_current_exercise_needs_no_python() {
    let home = Home::goal("interview", 600);
    home.confirm(&["arrays and hashing".into()]);
    // #3381: isolate both PATH and the checkout's optional interpreter.
    let checkout = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(repo().join("knowledge"), checkout.path().join("knowledge"))
        .unwrap();
    let run = |id: &str, flags: &[&str]| {
        let out = home
            .command(MONDAY, &["teach", "complete", id])
            .args(flags)
            .args(["--seconds", "0"])
            .env("CAREERBREW_NATIVE_REPO", checkout.path())
            .env("PATH", checkout.path())
            .output()
            .unwrap();
        (
            out.status.code(),
            String::from_utf8([out.stdout, out.stderr].concat()).unwrap(),
        )
    };
    let id = "exercise:contains-duplicate";
    let file = home.path("solution.txt");
    home.write(
        "solution.txt",
        &solution(&json!({"exercise":{"id":"contains-duplicate"}})),
    );
    let path = file.to_str().unwrap();
    let (code, said) = run(id, &["--code-file", path]);
    assert_eq!(code, Some(2), "{said}");
    assert_eq!(
        said.trim(),
        format!(
            "error: {}",
            careerbrew_exercises::runner::NO_PRACTICE_PYTHON
        )
    );
    let (code, said) = run("exercise:other", &["--skip"]);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("not the current step"), "{said}");
    let (code, said) = run(id, &["--skip", "--code-file", path]);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("--skip alone"), "{said}");
    assert!(home.rows(LOG).is_empty());

    let (code, said) = run(id, &["--skip"]);
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(said.lines().next(), Some("Skipped for now."));
    let rows = home.rows(LOG);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["ref"], "contains-duplicate");
    assert_eq!(rows[0]["outcome"], "skipped");
    assert_eq!(rows[0]["seconds"], 0);
    assert!(!home.path("tutor/exercise-attempts.jsonl").exists());
}

#[test]
fn completing_by_id_cannot_bypass_the_retry_delay() {
    let home = Home::goal("interview", 600);
    home.write(
        "teach/state.json",
        r#"{"retry_later":["contains-duplicate"]}"#,
    );
    home.write("tutor/exercise-attempts.jsonl", r#"{"exercise":"contains-duplicate","at":"2027-01-03T09:00:00+00:00","correct":false,"score":0.0,"seconds":60}"#);
    let args = [
        "teach",
        "complete",
        "exercise:contains-duplicate",
        "--skip",
        "--seconds",
        "0",
    ];
    let (code, said) = home.said(MONDAY, &args);
    assert_eq!(code, Some(2), "{said}");
    assert!(said.contains("not the current step"), "{said}");
    assert!(home.rows(LOG).is_empty());
    let later = "2027-01-07T09:00+00:00";
    assert_eq!(home.next(later)["id"], args[2]);
    let (code, said) = home.said(later, &args);
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(home.rows(LOG).len(), 1);
}

#[test]
fn a_review_falling_due_does_not_replace_an_open_area_card_or_drill() {
    for kind in ["card", "drill"] {
        let home = Home::ai(600);
        home.confirm(&patterns());
        home.grade_again(MONDAY);
        let home = home.corporate();
        if kind == "drill" {
            home.write("settings.yaml", "timezone: UTC\ncards_new_per_day: 0\n");
        }
        home.write(LOG, "{\"kind\":\"exercise\",\"outcome\":\"pass\",\"ref\":\"x\",\"at\":\"2027-01-04T09:00:00Z\",\"seconds\":60}\n");
        let open = home.next(MONDAY);
        assert_eq!(open["kind"], kind, "{open}");
        let later = "2027-01-04T09:40+00:00";
        let due = home.next(later);
        assert_eq!(due["card"]["mode"], "review", "{due}");
        assert_ne!(open["id"], due["id"]);
        home.finish(later, &open, 2400);
        let saved = home.rows(LOG);
        assert_eq!(saved.len(), 2);
        assert_eq!(saved[1]["ref"], open[kind]["id"]);
        assert_eq!(saved[1]["seconds"], 2400);
        let args = [
            "teach",
            "complete",
            open["id"].as_str().unwrap(),
            "--skip",
            "--seconds",
            "0",
        ];
        let (code, said) = home.said(later, &args);
        assert_eq!(code, Some(2), "{said}");
        assert!(said.contains("not the current step"), "{said}");
        assert_eq!(home.rows(LOG), saved);
    }
}

#[test]
fn a_card_that_falls_due_while_you_work_does_not_refuse_the_step() {
    let home = Home::ai(600);
    home.finish(MONDAY, &home.next(MONDAY), 60);
    let exercise = home.next(MONDAY);
    assert_eq!(exercise["kind"], "exercise");
    home.grade_again(MONDAY);
    let later = "2027-01-04T09:40+00:00";
    assert_eq!(home.next(later)["kind"], "card", "the card is due now");
    home.finish(later, &exercise, 40 * 60);
    assert_eq!(home.rows(LOG).last().unwrap()["kind"], "exercise");
}

#[test]
fn a_lesson_finished_with_its_time_opens_the_exercise() {
    let home = Home::ai(600);
    let step = home.next(MONDAY);
    let done = home.finish(MONDAY, &step, 600);
    let exercise = text(&done["next"]["exercise"]["id"]);
    assert_eq!(done["next"]["id"], format!("exercise:{exercise}"));
    assert_eq!(home.minutes(), 10);
    // With a 10-minute day the lesson spends it, so the step carries the
    // product's own summary.
    home.set_goal("learn", 10);
    assert_eq!(home.next(MONDAY)["summary"]["minutes"], 10);
}

/// `POST /api/teach/complete` on the native front, for a step done right.
fn post(home: &Home, now: &str, step: Value, seconds: i64) -> (u16, String) {
    post_as(home, now, step, seconds, true)
}

fn post_as(home: &Home, now: &str, mut step: Value, seconds: i64, signed: bool) -> (u16, String) {
    let root = home.dir.path();
    for (name, value) in [
        ("HOME", root.as_os_str()),
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(root.as_os_str()),
        ),
        ("CAREERBREW_KEY_FILE", root.join("backup.key").as_os_str()),
        ("CAREERBREW_EVENTS", "off".as_ref()),
        ("CAREERBREW_NOW", now.as_ref()),
        ("TZ", "UTC".as_ref()),
    ] {
        std::env::set_var(name, value);
    }
    let state = State::new(
        Context::from_env().unwrap(),
        4173,
        Some("synthetic-token".into()),
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/dist"),
    );
    let result = match step["kind"].as_str().unwrap() {
        "lesson" => json!({"confirmed": true}),
        "card" => json!({"rating": "easy"}),
        "drill" => json!({"answer":"A synthetic response", "met":criteria(&step)}),
        _ => json!({"code": solution(&step)}),
    };
    let started = chrono::Utc::now() - chrono::Duration::seconds(seconds);
    step["started"] = json!(started.to_rfc3339_opts(chrono::SecondsFormat::Micros, false));
    let body = json!({"step": step, "result": result}).to_string();
    let request = Request {
        method: "POST".into(),
        target: "/api/teach/complete".into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            (
                "X-Careerbrew-Token".into(),
                if signed { "synthetic-token" } else { "" }.into(),
            ),
            ("Content-Length".into(), body.len().to_string()),
            ("Content-Type".into(), "application/json".into()),
        ],
        http09: false,
    };
    match state.handle(&request, body.as_bytes()) {
        Outcome::Answer(response) => (
            response.status,
            String::from_utf8_lossy(&response.body).into_owned(),
        ),
        Outcome::Forward(why) => panic!("the front forwards: {why}"),
    }
}

/// #1310: a lesson, an exercise and a card, once through the web route and
/// once through `teach complete`. The one test here that sets the process env.
#[test]
fn the_command_and_the_web_route_end_in_the_same_step_with_the_same_hours() {
    // Intentional difference from Python (#1454). The web checks the same
    // lock, credit and occurrence as the command, even without a CLI id.
    let home = Home::ai(600);
    let mut lesson = home.next(MONDAY);
    lesson.as_object_mut().unwrap().remove("id");
    let lock = careerbrew_vault::lock::acquire_exact(&home.path(".teach-complete.lock")).unwrap();
    let since = std::time::Instant::now();
    let (status, body) = post(&home, MONDAY, lesson.clone(), 9000);
    assert_eq!(status, 409, "{body}");
    assert!(
        body.contains("try again") && since.elapsed().as_secs() < 7,
        "{body}"
    );
    assert!(!home.path(LOG).exists());
    drop(lock);
    let (status, body) = post(&home, MONDAY, lesson.clone(), 9000);
    assert_eq!(status, 200, "{body}");
    assert_eq!(home.last_seconds(), 7200);
    let (status, body) = post(&home, MONDAY, lesson, 9000);
    assert_eq!(status, 400, "{body}");
    assert!(body.contains("current step"), "{body}");
    assert_eq!(home.rows(LOG).len(), 1);

    let run = |web: bool| {
        let home = Home::ai(600);
        let mut kinds = Vec::new();
        for minute in ["00", "20", "40"] {
            let now = format!("2027-01-04T09:{minute}+00:00");
            let step = home.next(&now);
            kinds.push(text(&step["kind"]));
            if web {
                let (status, body) = post(&home, &now, step, 600);
                assert_eq!(status, 200, "{body}");
            } else {
                home.finish(&now, &step, 600);
            }
        }
        let after = home.next("2027-01-04T09:40+00:00");
        let hours = home.hours("2027-01-04T09:40+00:00");
        let seconds = home.study_seconds();
        // Under 1818 s the job hours still round to 0.5, as Python compares them.
        assert!((1800..1818).contains(&seconds), "half an hour: {seconds}");
        (kinds, text(&after["id"]), hours)
    };
    let (by_web, by_command) = (run(true), run(false));
    assert_eq!(by_web.0, ["lesson", "exercise", "card"]);
    assert_eq!(by_command, by_web);
    assert_eq!(by_command.2, Some(0.5));
    // Keep all in-process web calls in this one environment-writing test.
    web_drill_credit(false);
    web_drill_credit(true);
}

fn web_drill_credit(proved: bool) {
    let home = Home::ai(600);
    home.plan("ai-sd-evals-1");
    // A passed exercise makes the drill due without an earlier lesson credit.
    let exercise = json!({"at":"2027-01-04T08:55:00Z","kind":"exercise","ref":"synthetic","outcome":"pass","seconds":60});
    home.write(LOG, &format!("{exercise}\n"));
    let step = home.next(MONDAY);
    assert_eq!(step["kind"], "drill", "{step}");
    if !proved {
        // The pinned sign-in still works, but cannot store an owner proof.
        fs::create_dir_all(home.path("day/web-token.json")).unwrap();
    }
    home.write(
        "work/measure/merges.json",
        r#"[{"step":3,"day":"2027-01-03","inside":true,"commit":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","merged_at":1798977600}]"#,
    );
    home.write(
        "work/measure/starts.jsonl",
        "{\"day\":739985,\"result\":1}\n",
    );
    let days =
        || home.json(MONDAY, &["work", "measure", "--step", "3", "--json"])["study_days"].clone();
    let (status, body) = post_as(&home, MONDAY, step.clone(), 60, false);
    assert_eq!(status, 401, "{body}");
    assert!(home.rows("tutor/attempts.jsonl").is_empty());
    assert_eq!(days(), 0);
    let (status, body) = post(&home, MONDAY, step, 60);
    assert_eq!(status, 200, "{body}");
    let rows = home.rows("tutor/attempts.jsonl");
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].get("owner_grade").and_then(Value::as_bool),
        proved.then_some(true)
    );
    assert_eq!(days(), u64::from(proved));
}

#[test]
fn legacy_skips_and_invalid_dates_do_not_spend_the_budget() {
    let home = Home::ai(30);
    let skipped = json!({"kind":"lesson","ref":"old","outcome":"skipped",
        "seconds":3600,"at":"2027-01-04T08:55:00Z"});
    home.write(LOG, &format!("{skipped}\n"));
    assert_eq!(home.hours(MONDAY), Some(0.0));
    let mut invalid = skipped.clone();
    invalid["at"] = json!("bad-date");
    let mut missing = skipped.clone();
    missing.as_object_mut().unwrap().remove("at");
    home.write(LOG, &format!("{skipped}\n{invalid}\n{missing}\n"));
    let lesson = home.next(MONDAY);
    assert_eq!(lesson["kind"], "lesson");
    home.finish(MONDAY, &lesson, 9000);
    assert_eq!(home.last_seconds(), 300);
}

#[test]
fn a_day_that_starts_at_one_credits_only_the_elapsed_half_hour() {
    let home = Home::ai(600);
    home.write("settings.yaml", "timezone: America/Sao_Paulo\n");
    let now = "2018-11-04T01:30:00-02:00";
    home.finish(now, &home.next(now), 9000);
    assert_eq!(home.last_seconds(), 1800);
}
