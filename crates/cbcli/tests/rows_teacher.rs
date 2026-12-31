//! The cases of `tests/unit/test_teacher.py` that `teach_flow.rs` does not
//! hold (#2075). Synthetic homes only.
mod port_home;
use port_home::Home;

use careerbrew_web::http::Request;
use careerbrew_web::server::Outcome;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const MONDAY: &str = "2027-01-04T09:00+00:00";
/// The same instant for the writers that read a plain pinned time only.
const PLAIN_MONDAY: &str = "2027-01-04T09:00:00";
const LATER: &str = "2027-01-07T10:00+00:00";
const CRASH: &str = "def contains_duplicate(nums):\n    return nums[0] in nums[1:]\n";
const GOOD: &str = "def contains_duplicate(nums):\n    seen = set()\n    for x in nums:\n        if x in seen:\n            return True\n        seen.add(x)\n    return False\n";
const PRACTICE: &str = "queue:\n- {id: g, kind: custom, title: Practice, minutes_per_day: 600}\n";

fn pending_retry() -> (Home, String) {
    let (home, dir) = (home(PRACTICE), catalog());
    // New public cards can otherwise fill the day before a review.
    std::fs::create_dir(home.base.join("empty-cards")).unwrap();
    confirm_lesson(&home, &dir);
    for _ in 0..3 {
        solve(&home, &dir, MONDAY, &work(&home, &dir, MONDAY), CRASH);
    }
    (home, dir)
}

#[test]
fn failing_a_retry_without_a_pass_restarts_the_three_day_wait() {
    let (home, dir) = pending_retry();
    let id = "contains-duplicate";
    let retry = work(&home, &dir, LATER);
    assert_eq!(retry["exercise"]["id"], id);
    assert_eq!(retry["exercise"]["hints"], json!([]));
    let done = solve(&home, &dir, LATER, &retry, CRASH);
    assert_eq!(done["result"]["grade"]["correct"], false);

    // As on main, the fourth failure keeps the only exercise out of the
    // curriculum until the next retry. No hints carry over to that retry.
    for now in [LATER, "2027-01-10T09:59+00:00"] {
        let next = work(&home, &dir, now);
        assert!(next["exercise"].is_null(), "{now}: {next}");
        let state: Value = serde_json::from_str(&home.read("teach/state.json")).unwrap();
        assert_eq!(state["retry_later"], json!([id]));
    }
    let back = work(&home, &dir, "2027-01-10T10:00+00:00");
    assert_eq!(back["exercise"]["id"], id);
    assert_eq!(back["exercise"]["hints"], json!([]));
}

#[test]
fn failing_the_due_retry_after_three_review_failures_restarts_the_wait() {
    let (home, dir) = (home(PRACTICE), catalog());
    std::fs::create_dir(home.base.join("empty-cards")).unwrap();
    let id = "contains-duplicate";
    let first = confirm_lesson(&home, &dir);
    let passed = solve(&home, &dir, MONDAY, &first, GOOD);
    assert_eq!(passed["result"]["grade"]["correct"], true);
    let review = "2027-02-01T10:00+00:00";
    for _ in 0..3 {
        let step = work(&home, &dir, review);
        assert_eq!(step["exercise"]["id"], id);
        let done = solve(&home, &dir, review, &step, CRASH);
        assert_eq!(done["result"]["grade"]["correct"], false);
    }
    let due = "2027-02-04T10:00+00:00";
    let retry = work(&home, &dir, due);
    assert_eq!(retry["exercise"]["id"], id);
    assert_eq!(retry["exercise"]["hints"], json!([]));
    let failed = solve(&home, &dir, due, &retry, CRASH);
    assert_eq!(failed["result"]["grade"]["correct"], false);
    let state: Value = serde_json::from_str(&home.read("teach/state.json")).unwrap();
    assert_eq!(state["retry_later"], json!([id]));
    for now in [due, "2027-02-07T09:59+00:00"] {
        assert_ne!(work(&home, &dir, now)["exercise"]["id"], id);
    }
    let back = work(&home, &dir, "2027-02-07T10:00+00:00");
    assert_eq!(back["exercise"]["id"], id);
    assert_eq!(back["exercise"]["hints"], json!([]));
}

#[test]
fn importing_a_solve_keeps_the_three_day_retry() {
    let (home, dir) = pending_retry();
    let fixtures = repo().join("tests/fixtures/http");
    let (code, out, err) = home.run_with(
        "2027-01-05T10:00+00:00",
        &[
            ("CAREERBREW_EXERCISES", &dir),
            ("CAREERBREW_HTTP_FIXTURES", fixtures.to_str().unwrap()),
        ],
        &["exercises", "sync", "--leetcode", "someone"],
    );
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("1 new"), "{out}");
    let step = work(&home, &dir, LATER);
    assert_eq!(step["exercise"]["id"], "contains-duplicate", "{step}");
    assert_eq!(step["retry"], true);
}

fn submitted(home: &Home, dir: &str) -> PathBuf {
    let file = home.base.join("solution.py");
    std::fs::write(&file, GOOD).unwrap();
    let (code, out, err) = home.run_with(
        LATER,
        &[("CAREERBREW_EXERCISES", dir)],
        &[
            "exercises",
            "submit",
            "contains-duplicate",
            file.to_str().unwrap(),
        ],
    );
    assert_eq!(code, 0, "{out}{err}");
    file
}

#[test]
fn a_solve_after_three_failures_starts_the_review_clock() {
    for source in ["submit", "teach"] {
        let (home, dir) = pending_retry();
        let id = "contains-duplicate";
        let submitted_file = if source == "submit" {
            Some(submitted(&home, &dir))
        } else {
            solve(&home, &dir, LATER, &work(&home, &dir, LATER), GOOD);
            None
        };
        assert_ne!(
            work(&home, &dir, "2027-02-03T10:00+00:00")["kind"],
            "exercise",
            "{source}"
        );
        let before = home.read("teach/state.json");
        let review = work(&home, &dir, "2027-02-04T10:00+00:00");
        assert_eq!(review["exercise"]["id"], id, "{source}: {review}");
        assert_eq!(review["attempts"], 0);
        assert_eq!(review["retry"], true);
        if let Some(file) = submitted_file {
            assert_eq!(home.read("teach/state.json"), before);
            std::fs::write(&file, CRASH).unwrap();
            home.run_with(
                "2027-02-04T11:00+00:00",
                &[("CAREERBREW_EXERCISES", &dir)],
                &["exercises", "submit", id, file.to_str().unwrap()],
            );
            assert_eq!(
                rows(&home, "tutor/exercise-attempts.jsonl").last().unwrap()["correct"],
                false
            );
            assert_ne!(
                work(&home, &dir, "2027-02-05T10:00+00:00")["kind"],
                "exercise"
            );
            assert_eq!(
                work(&home, &dir, "2027-02-08T10:00+00:00")["exercise"]["id"],
                id
            );
        }
    }
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn catalog() -> String {
    repo()
        .join("tests/fixtures/exercises")
        .display()
        .to_string()
}

fn home(goals: &str) -> Home {
    Home::new(&[("settings.yaml", "timezone: UTC\n"), ("goals.yaml", goals)])
}

fn yaml(path: &str) -> Value {
    let text = std::fs::read_to_string(repo().join(path)).unwrap();
    careerbrew_setup::value::yaml_read(&text).unwrap()
}

fn rows(home: &Home, name: &str) -> Vec<Value> {
    std::fs::read_to_string(home.data.join(name))
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// A teach command over the exercise catalog in `dir`.
fn teach(home: &Home, dir: &str, now: &str, args: &[&str]) -> Value {
    let mut envs = vec![("CAREERBREW_EXERCISES", dir)];
    let cards = home.base.join("empty-cards");
    if cards.is_dir() {
        envs.push(("CAREERBREW_PUBLIC_CARDS", cards.to_str().unwrap()));
    }
    let (code, out, err) = home.run_with(now, &envs, args);
    assert_eq!(code, 0, "{args:?}: {out}{err}");
    serde_json::from_str(&out).unwrap()
}

fn next(home: &Home, dir: &str, now: &str) -> Value {
    teach(home, dir, now, &["teach", "next", "--json"])
}

fn finish(home: &Home, dir: &str, now: &str, step: &Value, answer: &[&str]) -> Value {
    let id = step["id"].as_str().unwrap();
    let mut args = vec!["teach", "complete", id, "--seconds", "1", "--json"];
    args.extend(answer);
    teach(home, dir, now, &args)
}

fn solve(home: &Home, dir: &str, now: &str, step: &Value, code: &str) -> Value {
    assert_eq!(step["kind"], "exercise", "{step}");
    let file = home.base.join("given.py");
    std::fs::write(&file, code).unwrap();
    finish(
        home,
        dir,
        now,
        step,
        &["--code-file", file.to_str().unwrap()],
    )
}

/// The next step that is not a mistake to acknowledge or a card.
fn work(home: &Home, dir: &str, now: &str) -> Value {
    for _ in 0..10 {
        let step = next(home, dir, now);
        match step["kind"].as_str().unwrap() {
            "mistake" => finish(home, dir, now, &step, &[]),
            "card" => finish(home, dir, now, &step, &["--rating", "easy"]),
            _ => return step,
        };
    }
    panic!("only mistakes and cards at {now}");
}

fn confirm_lesson(home: &Home, dir: &str) -> Value {
    let lesson = next(home, dir, MONDAY);
    assert_eq!(lesson["kind"], "lesson", "{lesson}");
    finish(home, dir, MONDAY, &lesson, &["--confirm", "yes"])["next"].clone()
}

#[test]
fn the_setup_of_a_home_with_no_goal_is_one_command_that_runs() {
    let home = home("queue: []\n");
    let step = next(&home, &catalog(), MONDAY);
    let setup = step["setup"].as_str().unwrap();
    let argv = shlex::split(setup).unwrap();
    assert_eq!(argv[..2], ["careerbrew", "goals"]);
    assert!(
        !setup.contains('(') && !setup.contains("web app"),
        "{setup}"
    );
    std::fs::write(home.base.join(".data.careerbrew-test-owner"), "").unwrap();
    let args: Vec<_> = argv[1..].iter().map(String::as_str).collect();
    let (code, out, err) = home.run_with(PLAIN_MONDAY, &[("CAREERBREW_TEST_OWNER", "1")], &args);
    assert_eq!(code, 0, "{out}{err}");
    assert!(home.read("goals.yaml").contains("<your goal>"));
}

#[test]
fn failed_attempts_name_the_mistake_and_a_pass_marks_the_exercise_solved() {
    let (home, dir) = (home(PRACTICE), catalog());
    let first = confirm_lesson(&home, &dir);
    assert_eq!(first["exercise"]["watch_out"], json!([]));
    let done = solve(&home, &dir, MONDAY, &next(&home, &dir, MONDAY), CRASH);
    assert_eq!(done["result"]["grade"]["correct"], false);
    let message = done["message"].as_str().unwrap();
    assert!(message.contains("hint is unlocked"), "{message}");
    let kind = rows(&home, "tutor/mistakes.jsonl")[0]["kind"].clone();
    assert!(kind == "exception" || kind == "edge-case", "{kind}");
    let deck = home.read("tutor/decks/mistakes.yaml");
    assert!(deck.contains("id:"), "{deck}");

    let step = work(&home, &dir, MONDAY);
    assert_eq!(step["exercise"]["hints"].as_array().unwrap().len(), 1);
    assert!(!step["exercise"]["watch_out"].as_array().unwrap().is_empty());
    solve(&home, &dir, MONDAY, &step, CRASH);
    let repeat = next(&home, &dir, MONDAY);
    assert_eq!(
        (&repeat["kind"], &repeat["mistake"]["repeat"]),
        (&json!("mistake"), &json!(true))
    );
    let after = finish(&home, &dir, MONDAY, &repeat, &[]);
    assert_ne!(after["next"]["kind"], "mistake");

    let done = solve(&home, &dir, MONDAY, &work(&home, &dir, MONDAY), CRASH);
    assert!(!done["result"]["solution"].is_null(), "{done}");
    let back = work(&home, &dir, LATER);
    assert_eq!(back["exercise"]["id"], "contains-duplicate", "{back}");
    let done = solve(&home, &dir, LATER, &back, GOOD);
    assert_eq!(done["result"]["grade"]["correct"], true);
    assert!(done["message"].as_str().unwrap().contains("All tests pass"));
    let (code, list, err) = home.run_with(
        LATER,
        &[("CAREERBREW_EXERCISES", &dir)],
        &["exercises", "list"],
    );
    assert_eq!(code, 0, "{err}");
    let row = list.lines().find(|l| l.contains("contains-duplicate"));
    assert!(row.unwrap().trim_end().ends_with("solved"), "{list}");
}

#[test]
fn the_worked_example_is_the_solved_exercise() {
    let folder = tempfile::tempdir().unwrap();
    let source = repo().join("tests/fixtures/exercises/001-contains-duplicate.yaml");
    let first = std::fs::read_to_string(source).unwrap();
    std::fs::write(folder.path().join("001-contains-duplicate.yaml"), &first).unwrap();
    let second = first
        .replace("id: contains-duplicate", "id: contains-duplicate-2")
        .replace("order: 1", "order: 2")
        .replace("title: Any value twice?", "title: Any value twice, again?");
    std::fs::write(folder.path().join("002-again.yaml"), second).unwrap();
    let (home, dir) = (home(PRACTICE), folder.path().display().to_string());
    let exercise = confirm_lesson(&home, &dir);
    assert_eq!(exercise["kind"], "exercise");
    solve(&home, &dir, MONDAY, &next(&home, &dir, MONDAY), GOOD);
    for _ in 0..2 {
        solve(&home, &dir, MONDAY, &work(&home, &dir, MONDAY), CRASH);
    }
    let step = work(&home, &dir, MONDAY);
    assert_eq!(step["exercise"]["id"], "contains-duplicate-2", "{step}");
    assert_eq!(
        step["exercise"]["worked_example"]["title"],
        "Any value twice?"
    );
}

#[test]
fn a_long_explanation_is_saved_whole() {
    let (home, dir) = (home(PRACTICE), catalog());
    let lesson = next(&home, &dir, MONDAY);
    let file = home.base.join("explanation.txt");
    let words = format!("{} Final exception.", "a".repeat(4000));
    std::fs::write(&file, &words).unwrap();
    let path = file.to_str().unwrap();
    let answer = ["--confirm", "yes", "--explain-file", path];
    let done = finish(&home, &dir, MONDAY, &lesson, &answer);
    let message = done["message"].as_str().unwrap();
    assert!(message.contains("explanation is saved"), "{message}");

    let kept = rows(&home, "teach/explanations.jsonl");
    assert_eq!(kept[0]["text"], words.as_str(), "{kept:?}");
}

#[test]
fn a_lesson_not_yet_asks_for_your_own_words() {
    let (home, dir) = (home(PRACTICE), catalog());
    let lesson = next(&home, &dir, MONDAY);
    let done = finish(&home, &dir, MONDAY, &lesson, &["--confirm", "not-yet"]);
    let message = done["message"].as_str().unwrap();
    assert!(
        message.contains("explain it in your own words"),
        "{message}"
    );
    assert_eq!(rows(&home, "tutor/mistakes.jsonl")[0]["kind"], "concept");
}

/// Two one-minute steps at the two ends of a local day, stamped in UTC.
#[test]
fn a_spent_budget_ends_the_day_and_counts_steps_by_the_local_date() {
    let home = Home::new(&[
        ("settings.yaml", "timezone: Etc/GMT+4\n"),
        (
            "goals.yaml",
            "queue:\n- {id: g, kind: learn, title: Hashing, topics: [arrays and hashing], minutes_per_day: 2}\n",
        ),
    ]);
    let row = |at: &str| {
        let row = json!({"at": at, "kind": "lesson", "outcome": "ok", "seconds": 60, "ref": "", "rules": ""});
        format!("{row}\n")
    };
    // 23:30 and 00:30 of 4 January at UTC-4.
    let log = row("2027-01-05T03:30:00+00:00") + &row("2027-01-04T04:30:00+00:00");
    home.write("teach/steps.jsonl", &log);
    let step = next(&home, &catalog(), "2027-01-04T12:00:00-04:00");
    assert_eq!(step["kind"], "done", "{step}");
    assert_eq!(step["summary"]["steps"], 2);
}

#[test]
fn a_public_leetcode_profile_marks_solved_exercises() {
    let (home, dir) = (home(PRACTICE), catalog());
    let fixtures = repo().join("tests/fixtures/http").display().to_string();
    let sync = |args: &[&str]| {
        let envs = [
            ("CAREERBREW_EXERCISES", dir.as_str()),
            ("CAREERBREW_HTTP_FIXTURES", fixtures.as_str()),
        ];
        let mut all = vec!["exercises", "sync"];
        all.extend(args);
        home.run_with(MONDAY, &envs, &all)
    };
    let (code, out, err) = sync(&["--leetcode", "someone"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        out.contains("marked solved: 1 exercise(s) (1 new; 1 total)")
            && out.contains("not in the curriculum: 1"),
        "{out}"
    );
    let envs = [("CAREERBREW_EXERCISES", dir.as_str())];
    let (_, list, _) = home.run_with(MONDAY, &envs, &["exercises", "list"]);
    assert!(list.trim_end().ends_with("synced"), "{list}");
    let step = next(&home, &dir, MONDAY);
    assert!(
        step["kind"] != "exercise" && step["kind"] != "lesson",
        "{step}"
    );

    let saved = home.read("tutor/synced-solved.json");
    let (code, out, err) = sync(&["--leetcode", "bad name; drop"]);
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("give your public LeetCode username"), "{out}");
    assert_eq!(home.read("tutor/synced-solved.json"), saved);
    let (code, out, err) = sync(&["contains-duplicate"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("(0 new; 1 total)"), "{out}");
}

#[test]
fn an_unreachable_leetcode_says_so_and_the_cookie_is_used_only_when_set() {
    let (home, dir) = (home(PRACTICE), catalog());
    let fixtures = tempfile::tempdir().unwrap();
    let file = fixtures.path().join("leetcode.com/graphql.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let sync = |cookie: &str| {
        let envs = [
            ("CAREERBREW_EXERCISES", dir.as_str()),
            (
                "CAREERBREW_HTTP_FIXTURES",
                fixtures.path().to_str().unwrap(),
            ),
            ("LEETCODE_SESSION", cookie),
        ];
        home.run_with(
            MONDAY,
            &envs,
            &["exercises", "sync", "--leetcode", "someone"],
        )
    };
    std::fs::write(&file, r#"{"__status": 403}"#).unwrap();
    let (code, out, err) = sync("");
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("unreachable"), "{out}");
    assert!(!err.contains("panicked"), "{err}");

    // The public list is empty: only the signed-in list holds the exercise.
    let answer = json!({"data": {"recentAcSubmissionList": [], "questionList":
        {"totalNum": 1, "data": [{"titleSlug": "contains-duplicate"}]}}});
    std::fs::write(&file, answer.to_string()).unwrap();
    let (code, out, _) = sync("");
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("no recent accepted submissions"), "{out}");
    let (code, out, _) = sync("canary-session");
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("marked solved: 1 exercise(s)"), "{out}");
}

#[test]
fn every_teaching_rule_cites_a_known_source() {
    let known = yaml("knowledge/sources.yaml");
    let rules = yaml("knowledge/teaching.yaml");
    let rules = rules["rules"].as_array().unwrap();
    assert!(!rules.is_empty());
    for rule in rules {
        let source = rule["source"].as_str().unwrap();
        assert!(
            source == "written for careerbrew" || known["sources"].get(source).is_some(),
            "{}",
            rule["id"]
        );
    }
}

#[test]
fn an_invalid_tier_is_refused_before_any_write() {
    let home = home("queue: []\n");
    let (code, out, err) = home.run(
        PLAIN_MONDAY,
        &["jobs", "log", "Example", "applied", "applied"],
    );
    assert_eq!(code, 2, "{out}{err}");
    assert!(format!("{out}{err}").contains("tier"), "{out}{err}");
    assert!(rows(&home, "jobs/applications.jsonl").is_empty());
}

/// A POST the web front answers itself.
fn post(home: &Home, now: &str, path: &str, body: &Value) -> Value {
    let body = body.to_string();
    let request = Request {
        method: "POST".into(),
        target: path.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic-token".into()),
            ("Content-Length".into(), body.len().to_string()),
        ],
        http09: false,
    };
    let Outcome::Answer(reply) = home.front(now).handle(&request, body.as_bytes()) else {
        panic!("{path} handed over");
    };
    let text = String::from_utf8_lossy(&reply.body).into_owned();
    assert_eq!(reply.status, 200, "{path}: {text}");
    serde_json::from_str(&text).unwrap()
}

/// The web front reads process-wide variables: these cases share one test.
#[test]
fn web_and_saved_record_cases() {
    std::env::remove_var("CAREERBREW_EXERCISES");
    approvals_come_first_and_only_the_decision_is_recorded();
    predicted_feedback_turns_signals_into_proposals();
    a_confirmed_lesson_keeps_the_explanation_encrypted();
    for tier in ["practice", "target", "dream"] {
        a_resume_application_keeps_its_tier(tier);
    }
    open_review_accepts_a_web_answer_after_submit();
    for interrupted in [false, true] {
        failed_web_review_unlocks_the_next_hint(interrupted);
    }
}

// #3374: after a pass, count the first review try at the new reset second.
// Python reads the older saved cutoff and later excludes that exact second.
fn failed_web_review_unlocks_the_next_hint(interrupted: bool) {
    let (home, dir) = pending_retry();
    submitted(&home, &dir);
    let now = "2027-02-04T10:00+00:00";
    let review = work(&home, &dir, now);
    let id = "contains-duplicate";
    assert_eq!(review["exercise"]["id"], id);
    assert_eq!(review["exercise"]["hints"], json!([]));
    if interrupted {
        home.ok(
            "2027-02-04T10:00:00",
            &["approvals", "request", "Review request"],
        );
        assert_eq!(next(&home, &dir, now)["kind"], "approve");
    }
    std::env::set_var("CAREERBREW_EXERCISES", &dir);
    let done = post(
        &home,
        now,
        "/api/teach/complete",
        &json!({"step":review,"result":{"code":CRASH}}),
    );
    std::env::remove_var("CAREERBREW_EXERCISES");
    assert_eq!(done["result"]["grade"]["correct"], false, "{done}");
    if interrupted {
        std::fs::write(home.base.join(".data.careerbrew-test-owner"), "").unwrap();
        let approval = next(&home, &dir, now);
        post(
            &home,
            now,
            "/api/teach/complete",
            &json!({"step":approval,"result":{"decision":"rejected","note":"skip"}}),
        );
    }
    // Each command starts a fresh process over the same saved history.
    let again = work(&home, &dir, now);
    assert_eq!(again["exercise"]["id"], id, "{interrupted}: {again}");
    let exercise = yaml("tests/fixtures/exercises/001-contains-duplicate.yaml");
    assert_eq!(again["exercise"]["hints"], json!([exercise["hints"][0]]));
    assert_no_saved_retry(&home);
    solve(&home, &dir, now, &again, CRASH);
    let third = work(&home, &dir, now);
    assert_eq!(third["exercise"]["id"], id);
    let done = solve(&home, &dir, now, &third, CRASH);
    assert!(!done["result"]["solution"].is_null(), "{done}");
    assert_ne!(
        work(&home, &dir, "2027-02-07T09:59+00:00")["exercise"]["id"],
        id
    );
    let due = "2027-02-07T10:00+00:00";
    let back = work(&home, &dir, due);
    assert_eq!(back["exercise"]["id"], id);
    let passed = solve(&home, &dir, due, &back, GOOD);
    assert_eq!(passed["result"]["grade"]["correct"], true);
    assert_no_saved_retry(&home);
}

fn assert_no_saved_retry(home: &Home) {
    let state: Value = serde_json::from_str(&home.read("teach/state.json")).unwrap();
    assert_eq!(state["retry_later"], json!([]));
}

fn open_review_accepts_a_web_answer_after_submit() {
    let (home, dir) = pending_retry();
    submitted(&home, &dir);
    let now = "2027-02-04T10:00+00:00";
    let review = work(&home, &dir, now);
    assert_eq!(review["exercise"]["id"], "contains-duplicate", "{review}");
    // An approval arrives while the exercise is open in another tab.
    home.ok(
        "2027-02-04T10:00:00",
        &["approvals", "request", "Review request"],
    );
    assert_eq!(next(&home, &dir, now)["kind"], "approve");
    std::env::set_var("CAREERBREW_EXERCISES", &dir);
    let done = post(
        &home,
        now,
        "/api/teach/complete",
        &json!({"step":review,"result":{"code":GOOD}}),
    );
    std::env::remove_var("CAREERBREW_EXERCISES");
    assert_eq!(done["result"]["grade"]["correct"], true, "{done}");
    assert_no_saved_retry(&home);
}

fn approvals_come_first_and_only_the_decision_is_recorded() {
    let home = home("queue: []\n");
    std::fs::write(home.base.join(".data.careerbrew-test-owner"), "").unwrap();
    home.ok(
        PLAIN_MONDAY,
        &["approvals", "request", "Delete the old branch"],
    );
    let saved =
        |home: &Home| -> Value { serde_json::from_str(&home.read("approvals.json")).unwrap() };
    let id = saved(&home)[0]["id"].as_str().unwrap().to_owned();
    let step = next(&home, &catalog(), MONDAY);
    assert_eq!(
        (&step["kind"], step["approval"]["id"].as_str()),
        (&json!("approve"), Some(id.as_str()))
    );
    let body = json!({"step": step, "result": {"decision": "approved", "note": "ok"}});
    post(&home, MONDAY, "/api/teach/complete", &body);
    assert_eq!(saved(&home)[0]["status"], "approved");
    let envs = [("CAREERBREW_TEST_OWNER", "1")];
    let args = ["approvals", "decide", id.as_str(), "rejected"];
    let (code, out, err) = home.run_with(PLAIN_MONDAY, &envs, &args);
    assert!(code != 0 && code != 64, "{code} {out}{err}");
    let said = format!("{out}{err}");
    assert!(said.contains("already approved"), "{said}");
    assert_eq!(saved(&home)[0]["status"], "approved");
}

fn predicted_feedback_turns_signals_into_proposals() {
    let (home, dir) = (home(PRACTICE), catalog());
    confirm_lesson(&home, &dir);
    for _ in 0..3 {
        solve(&home, &dir, MONDAY, &work(&home, &dir, MONDAY), CRASH);
    }
    let body = json!({"text": "hints come too late", "step": "exercise", "rating": 3});
    post(&home, MONDAY, "/api/teach/feedback", &body);
    let (status, got) = home
        .get(MONDAY, "/api/teach/improvements")
        .expect("served natively");
    assert_eq!(status, 200, "{got}");
    let items = got["improvements"].as_array().unwrap();
    for signal in ["stuck-exercise", "repeat-mistake", "written"] {
        assert!(
            items.iter().any(|i| i["signal"] == signal),
            "{signal}: {got}"
        );
    }
    let auto = [
        "repeat-mistake",
        "stuck-exercise",
        "low-confirm",
        "card-leech",
    ];
    assert!(
        items
            .iter()
            .filter(|i| auto.iter().any(|s| i["signal"] == *s))
            .all(|i| i["auto"].as_str().is_some_and(|a| !a.is_empty())),
        "{got}"
    );
}

fn a_confirmed_lesson_keeps_the_explanation_encrypted() {
    let (home, dir) = (home(PRACTICE), catalog());
    std::fs::remove_file(home.data.join(".plaintext")).unwrap();
    let key = home.base.join("backup.key");
    careerbrew_vault::synthetic::key_for_data(&home.data, &key, true).unwrap();
    let lesson = next(&home, &dir, MONDAY);
    assert_eq!(lesson["pattern"], "arrays and hashing");
    let file = home.base.join("explanation.txt");
    let words = "  A set gives O(1) membership,\n so one pass finds a repeat.  ";
    std::fs::write(&file, words).unwrap();
    let path = file.to_str().unwrap();
    let answer = ["--confirm", "yes", "--explain-file", path];
    let done = finish(&home, &dir, MONDAY, &lesson, &answer);
    let message = done["message"].as_str().unwrap();
    assert!(message.contains("explanation is saved"), "{message}");

    let saved = home.data.join("teach/explanations.jsonl");
    let raw = std::fs::read(&saved).unwrap();
    assert!(!raw.windows(8).any(|w| w == b"one pass"), "kept encrypted");
    home.front(MONDAY);
    let vault = careerbrew_vault::transfer::Context::from_env().unwrap();
    let kept: Vec<Value> = vault
        .store()
        .read_jsonl(&saved, false)
        .unwrap()
        .iter()
        .map(careerbrew_setup::value::from_canon)
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0]["pattern"], "arrays and hashing");
    assert_eq!(
        kept[0]["text"],
        "A set gives O(1) membership, so one pass finds a repeat."
    );

    let plain = crate::home(PRACTICE);
    confirm_lesson(&plain, &dir);
    assert!(!plain.data.join("teach/explanations.jsonl").exists());
}

fn a_resume_application_keeps_its_tier(tier: &str) {
    let start = "2026-12-01T12:00+00:00";
    let home = Home::new(&[
        ("settings.yaml", "timezone: UTC\ncards_new_per_day: 0\n"),
        (
            "goals.yaml",
            "queue:\n- {id: g, kind: promotion, title: Promotion, minutes_per_day: 60}\n",
        ),
    ]);
    let plan = json!({"tiers": {tier: [{"company": "Northwind", "posting_id": "3"}]}});
    home.write("jobs/strategy.json", &plan.to_string());
    let dir = catalog();
    let step = next(&home, &dir, start);
    assert_eq!(step["kind"], "resume", "{step}");
    assert!(
        step["checklist"].as_array().unwrap().iter().any(|line| {
            let line = line.as_str().unwrap();
            line.contains("careerbrew ops mode pdf") && line.contains('3')
        }),
        "{step}"
    );
    finish(&home, &dir, start, &step, &["--confirm", "yes"]);
    let applied = rows(&home, "jobs/applications.jsonl");
    assert_eq!(applied.len(), 1, "{applied:?}");
    assert_eq!(
        (&applied[0]["tier"], &applied[0]["stage"]),
        (&json!(tier), &json!("applied"))
    );

    // The native jobs view hands over while this hand-written plan is there.
    // The follow-up action comes from the applications only.
    std::fs::remove_file(home.data.join("jobs/strategy.json")).unwrap();
    let week = "2026-12-08T12:00:00";
    let (status, center) = home.get(week, "/api/jobs/search").expect("served natively");
    assert_eq!(status, 200, "{center}");
    let follow = center["next"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["id"] == "follow-up-northwind")
        .unwrap_or_else(|| panic!("{center}"));
    let command = follow["command"].as_str().unwrap();
    let argv = shlex::split(&command.replace("<stage>", "onsite")).unwrap();
    let args: Vec<_> = argv[1..].iter().map(String::as_str).collect();
    home.ok(week, &args);
    let built = home.json(week, &["jobs", "strategy", "--json"]);
    assert_eq!(
        built["pass_rates"][tier],
        json!({"loops": 1, "pass_rate": 1.0}),
        "{built}"
    );
}

/// Intentional difference from Python (#3279): a repeated slug cannot complete a sync.
#[test]
fn duplicate_solved_rows_leave_the_profile_unchanged() {
    let (home, dir) = (home(PRACTICE), catalog());
    let fixtures = tempfile::tempdir().unwrap();
    let file = fixtures.path().join("leetcode.com/graphql.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    for slug in ["two-sum", "contains-duplicate"] {
        let row = json!({"titleSlug":slug});
        let answer = json!({"data":{"recentAcSubmissionList":[], "questionList":{"totalNum":2,"data":[row,row]}}});
        std::fs::write(&file, answer.to_string()).unwrap();
        let (code, out, err) = home.run_with(
            MONDAY,
            &[
                ("CAREERBREW_EXERCISES", dir.as_str()),
                (
                    "CAREERBREW_HTTP_FIXTURES",
                    fixtures.path().to_str().unwrap(),
                ),
                ("LEETCODE_SESSION", "synthetic"),
            ],
            &["exercises", "sync", "--leetcode", "someone"],
        );
        assert_eq!(code, 1, "{out}{err}");
        assert!(
            out.contains("Incomplete solved list. Nothing changed."),
            "{out}{err}"
        );
        assert!(!home.data.join("tutor/synced-solved.json").exists());
    }
}
