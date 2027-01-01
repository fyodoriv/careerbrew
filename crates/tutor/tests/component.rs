//! Native rust-20 FSRS, identity, and privacy controls.

use careerbrew_tutor::{cards, fsrs, notion, public};
use chrono::{DateTime, Duration, FixedOffset, TimeZone, Utc};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

/// Intentional difference #3: the card files hold no value from a private
/// card, so the recorded Python digests of the old files no longer apply.
#[test]
fn every_committed_card_passes_the_public_check() {
    let _guard = lock();
    let _home = deck_home();
    let deck = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../knowledge/cards");
    assert!(public::load(&deck).unwrap().len() > 100);
    assert_eq!(public::check(&deck).unwrap(), Vec::<String>::new());
}

/// Tests that set the process environment or the fuzz source hold this lock.
static ENV: Mutex<()> = Mutex::new(());

fn lock() -> MutexGuard<'static, ()> {
    ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[test]
fn all_registered_depvec_fsrs_vectors_are_present() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../xtask/tests/fixtures/depvec/fsrs.json"
    ))
    .unwrap();
    let report = careerbrew_depvec::run("fsrs", &fixture).unwrap();
    let rows = report["results"].as_array().unwrap();
    assert_eq!(rows.len(), 18);
    assert_eq!(rows[0]["id"], "parameters");
    assert!(rows[..16]
        .iter()
        .all(|row| row["output"].get("error").is_none()));
    assert_eq!(rows[16]["output"], json!({"error": true}));
    assert_eq!(rows[17]["output"], json!({"error": true}));
}

#[test]
fn tutor_scheduler_matches_learning_and_lapse_anchors_without_normalization() {
    let start = Utc
        .with_ymd_and_hms(2026, 1, 5, 9, 0, 0)
        .unwrap()
        .fixed_offset();
    let reviews = [
        (0, 3),
        (10, 3),
        (7_200, 3),
        (43_200, 1),
        (43_210, 3),
        (46_080, 3),
    ];
    let expected = [
        (1, Some(1), 600, "2.31", "2.12"),
        (2, None, 173_400, "2.31", "2.11"),
        (2, None, 1_814_400, "16.19", "2.10"),
        (3, Some(0), 2_592_600, "1.96", "7.39"),
        (2, None, 2_765_400, "1.97", "7.38"),
        (2, None, 3_110_400, "4.01", "7.37"),
    ];
    let mut old = fsrs::CardState::new(7, start);
    for ((minutes, rating), (phase, step, due, stability, difficulty)) in
        reviews.into_iter().zip(expected)
    {
        let at = start + chrono::Duration::minutes(minutes);
        let next = fsrs::next_state(Some(&old), rating, at).unwrap();
        assert_eq!(next.phase.code(), phase);
        assert_eq!(next.step, step);
        assert_eq!(next.due.timestamp() - start.timestamp(), due);
        assert_eq!(format!("{:.2}", next.stability.unwrap()), stability);
        assert_eq!(format!("{:.2}", next.difficulty.unwrap()), difficulty);
        assert_ne!(
            next.due.timestamp() - start.timestamp(),
            due + 1,
            "planted one-second due mismatch must be visible"
        );
        old = next;
    }
}

#[test]
fn old_state_roundtrip_retains_exact_numbers_and_fractional_due() {
    let old = json!({
        "card_id": 424242,
        "state": 2,
        "step": null,
        "stability": 2.3065,
        "difficulty": 2.111214235785395,
        "due": "2026-10-21T09:10:00.123456+00:00",
        "last_review": "2026-10-19T09:10:00+00:00",
    });
    let state = fsrs::CardState::from_json(&old).unwrap();
    assert_eq!(state.to_json(), old);
    assert_eq!(state.difficulty, Some(2.111214235785395));
    assert_eq!(state.to_json()["due"], "2026-10-21T09:10:00.123456+00:00");
}

#[test]
fn public_lint_and_leak_controls_reject_remote_http_and_canaries() {
    let explanation = public::SECTIONS
        .iter()
        .map(|section| format!("{section}\n{}", vec!["word"; 40].join(" ")))
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut card = json!({
        "id": "kb-test",
        "question": "What is a heap?",
        "answer": "A tree where each parent is ordered before its children.",
        "topic": "computer science",
        "explanation": format!("{explanation}\n`proxy_pass http://localhost:8080;`"),
    });
    assert!(public::lint(&card).is_empty());
    card["explanation"] = json!(format!("{explanation} http://evil.test/x"));
    assert!(public::lint(&card)
        .iter()
        .any(|problem| problem.contains("plain http")));
    card["explanation"] = json!(format!(
        "{explanation}\n`<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">`"
    ));
    assert!(public::lint(&card).is_empty());
    assert!(!careerbrew_policy::find_leaks("At zzcorporation", &["Zzcorp".into()]).is_empty());
}

#[test]
fn malformed_persisted_fsrs_values_are_refused() {
    let valid = json!({
        "card_id": 42,
        "state": 2,
        "step": null,
        "stability": 5.0,
        "difficulty": 5.0,
        "due": "2026-01-01T00:00:00.900000+00:00",
        "last_review": "2026-01-01T00:00:00.900000+00:00",
    });
    assert!(fsrs::CardState::from_json(&valid).is_ok());
    for (key, value) in [
        ("last_review", json!("not-a-time")),
        ("last_review", json!(123)),
        ("step", json!("not-a-step")),
        ("stability", json!("not-a-number")),
        ("difficulty", json!("not-a-number")),
    ] {
        let mut broken = valid.clone();
        broken[key] = value;
        assert!(
            fsrs::CardState::from_json(&broken).is_err(),
            "{key}: {broken}"
        );
    }
    for key in ["step", "stability", "difficulty", "last_review"] {
        let mut missing = valid.clone();
        missing.as_object_mut().unwrap().remove(key);
        assert!(
            fsrs::CardState::from_json(&missing).is_err(),
            "missing {key}"
        );
    }
}

#[test]
fn fractional_last_review_matches_python_elapsed_day_semantics() {
    let last = Utc
        .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
        .unwrap()
        .fixed_offset()
        + chrono::Duration::microseconds(900_000);
    let at = Utc
        .with_ymd_and_hms(2026, 1, 2, 0, 0, 0)
        .unwrap()
        .fixed_offset()
        + chrono::Duration::microseconds(100_000);
    let old = fsrs::CardState {
        card_id: 42,
        phase: fsrs::Phase::Review,
        step: None,
        stability: Some(5.0),
        difficulty: Some(5.0),
        due: last,
        last_review: Some(last),
    };
    let next = fsrs::next_state(Some(&old), 3, at).unwrap();
    assert_eq!(next.stability, Some(5.0));
    assert_eq!(next.due, at + chrono::Duration::days(5));
    assert_eq!(fsrs::retrievability(&old, at), 1.0);
}

#[test]
fn generated_card_ids_do_not_collide_at_one_fixed_review_time() {
    let at = Utc
        .with_ymd_and_hms(2026, 1, 5, 9, 0, 0)
        .unwrap()
        .fixed_offset();
    let first = fsrs::CardState::generated(at);
    let second = fsrs::CardState::generated(at);
    assert_ne!(first.card_id, second.card_id);
    assert_eq!(first.due, at);
    assert_eq!(second.due, at);
}

#[test]
fn notion_plain_text_and_rating_boundaries_match_the_contract() {
    assert_eq!(notion::plain("**What is a \\^heap?**"), "What is a ^heap?");
    assert_eq!(notion::plain("__Why__ `useMemo`?"), "Why useMemo?");
    let names = [0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0]
        .into_iter()
        .map(fsrs::score_to_rating)
        .collect::<Vec<_>>();
    assert_eq!(names, [1, 2, 2, 3, 3, 4, 4]);
}

#[test]
fn public_company_check_matches_the_python_rule() {
    // Issue 344: the native `cards public-check` refuses a "Why <company>?" card outside the samples.
    let samples: std::collections::BTreeSet<String> = ["stripe", "google"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let hit = |q: &str| !public::company_hits(&json!({"question": q}), &samples).is_empty();
    for q in [
        "Why do you want to join Zentrovia?",
        "Why Zentrovia?",
        "Why did you apply to Zentrovia?",
        "Why are you interested in working at Zentrovia?",
    ] {
        assert!(hit(q), "{q}");
    }
    for q in [
        "Why Kafka over RabbitMQ?",
        "Why do you want to join Stripe's team?",
        "Why do you want to join Google Cloud?",
        "Why do you want to work with Kubernetes?",
        "Why this company?",
    ] {
        assert!(!hit(q), "{q}");
    }
    let message = public::company_hits(&json!({"question": "Why Zentrovia?"}), &samples).join(" ");
    assert!(!message.contains("Zentrovia"), "content-free");
}

#[test]
fn review_fuzz_matches_py_fsrs_fuzzed_intervals() {
    let _env = lock();
    // py-fsrs 6.3 `Scheduler()._get_fuzzed_interval` with `random()` fixed at 0, 0.5 and ~1.
    for (days, expected) in [
        (2, [2, 2, 2]),
        (3, [2, 4, 5]),
        (8, [6, 8, 11]),
        (21, [18, 22, 25]),
        (100, [93, 100, 108]),
    ] {
        let got = [0.0, 0.5, 0.999_999_999_9].map(|draw| fsrs::fuzzed_days(days, draw));
        assert_eq!(got, expected, "{days} days");
    }
    let at = Utc
        .with_ymd_and_hms(2026, 1, 5, 9, 0, 0)
        .unwrap()
        .fixed_offset();
    let review = fsrs::CardState {
        card_id: 7,
        phase: fsrs::Phase::Review,
        step: None,
        stability: Some(5.0),
        difficulty: Some(5.0),
        due: at + chrono::Duration::days(8),
        last_review: Some(at),
    };
    // The fuzz source has process scope; this test sets each source it reads.
    fsrs::set_fuzz(fsrs::Fuzz::Draw(0.0));
    assert_eq!(
        fsrs::fuzz(review.clone(), at).unwrap().due,
        at + chrono::Duration::days(6)
    );
    let mut learning = review.clone();
    learning.phase = fsrs::Phase::Learning;
    assert_eq!(fsrs::fuzz(learning, at).unwrap().due, review.due);
    fsrs::set_fuzz(fsrs::Fuzz::Off);
    assert_eq!(fsrs::fuzz(review.clone(), at).unwrap().due, review.due);
    fsrs::set_fuzz(fsrs::Fuzz::Random);
    let (low, high) = fsrs::fuzz_range(8);
    for _ in 0..32 {
        let days = (fsrs::fuzz(review.clone(), at).unwrap().due - at).num_days();
        assert!((low..=high + 1).contains(&days), "{days}");
    }
}

/// A sealed synthetic data root and an empty public deck folder.
struct Deck {
    _dir: tempfile::TempDir,
    root: PathBuf,
    public: PathBuf,
}

fn deck_home() -> Deck {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("data");
    let public = dir.path().join("public-cards");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::create_dir_all(&public).unwrap();
    std::env::set_var("HOME", dir.path().join("home"));
    std::env::set_var("CAREERBREW_HOME", &root);
    std::env::set_var("CAREERBREW_KEY_FILE", dir.path().join("key/backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_ENCRYPT", "on");
    std::env::set_var("TZ", "UTC");
    Deck {
        _dir: dir,
        root,
        public,
    }
}

fn t0() -> DateTime<FixedOffset> {
    Utc.with_ymd_and_hms(2026, 10, 19, 9, 0, 0)
        .unwrap()
        .fixed_offset()
}

/// `_deck` of tests/unit/test_cards.py: `n` cards per topic.
fn synthetic_deck(n: usize, topics: &[&str]) -> Vec<Value> {
    let mut out = Vec::new();
    for topic in topics {
        for i in 0..n {
            out.push(json!({"id": format!("{}-{i}", &topic[..3]), "question": format!("{topic} q{i}"), "answer": format!("{topic} a{i}"), "topic": topic, "tags": [topic]}));
        }
    }
    out
}

const TOPICS: [&str; 3] = ["coding", "behavioral", "system design"];

fn queue(d: &Deck, at: DateTime<FixedOffset>, cap: Option<i64>) -> Vec<Value> {
    cards::queue(&d.root, &d.public, at, cap, 50, &[]).unwrap()
}

fn ids(rows: &[Value]) -> BTreeSet<String> {
    rows.iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect()
}

fn review(d: &Deck, id: &str, rating: &str, at: DateTime<FixedOffset>) -> Value {
    cards::review(&d.root, &d.public, id, rating, at, None).unwrap()
}

#[test]
fn add_and_list_a_card() {
    let _env = lock();
    let d = deck_home();
    let tags = ["Computer Science".to_owned()];
    let card = cards::add(
        &d.root,
        "What is a heap?",
        "A tree with the heap property.",
        &tags,
        "mine",
    )
    .unwrap();
    assert_eq!(card["topic"], "computer science");
    let id = card["id"].as_str().unwrap();
    assert!(cards::all_cards(&d.root, &d.public)
        .unwrap()
        .contains_key(id));
}

#[test]
fn a_card_needs_a_question_and_an_answer() {
    let _env = lock();
    let d = deck_home();
    let no_question = cards::add(&d.root, "  ", "x", &[], "mine").unwrap_err();
    assert_eq!(no_question.class, "ValueError");
    assert!(no_question.message.contains("question"));
    let no_answer = cards::add(&d.root, "q", "", &[], "mine").unwrap_err();
    assert_eq!(no_answer.class, "ValueError");
    assert!(no_answer.message.contains("answer"));
}

#[test]
fn new_cards_are_interleaved_by_topic_and_capped_per_day() {
    let _env = lock();
    let d = deck_home();
    cards::write_deck(&d.root, "test", &synthetic_deck(3, &TOPICS)).unwrap();
    let rows = queue(&d, t0(), Some(5));
    assert_eq!(rows.len(), 5, "daily new-card cap");
    let topics = rows
        .iter()
        .map(|row| row["topic"].clone())
        .collect::<Vec<_>>();
    assert!(
        topics[0] != topics[1] && topics[1] != topics[2],
        "consecutive cards come from different topics"
    );
}

#[test]
fn concurrent_card_reviews_keep_every_state_and_log_entry() {
    let _env = lock();
    let deck = synthetic_deck(20, &["coding"]);
    let ids: BTreeSet<_> = deck.iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), 20);
    for round in 1..=50 {
        let d = deck_home();
        cards::write_deck(&d.root, "test", &deck).unwrap();
        let start = std::sync::Barrier::new(ids.len());
        std::thread::scope(|scope| {
            for &id in &ids {
                let (d, start) = (&d, &start);
                scope.spawn(move || {
                    start.wait();
                    review(d, id, "good", t0());
                });
            }
        });
        let states = cards::states(&d.root).unwrap();
        assert_eq!(
            states.keys().map(String::as_str).collect::<BTreeSet<_>>(),
            ids,
            "states in round {round}"
        );
        let rows = cards::reviews(&d.root).unwrap();
        assert_eq!(rows.len(), ids.len(), "reviews in round {round}");
        assert_eq!(
            rows.iter()
                .map(|r| r["card"].as_str().unwrap())
                .collect::<BTreeSet<_>>(),
            ids,
            "log in round {round}"
        );
    }
}

#[test]
fn ordinary_review_checks_history_before_writing_state() {
    let _env = lock();
    let d = deck_home();
    let deck = synthetic_deck(1, &TOPICS);
    cards::write_deck(&d.root, "test", &deck).unwrap();
    let id = deck[0]["id"].as_str().unwrap();
    review(&d, id, "good", t0());
    let path = d.root.join("tutor/card-state.json");
    for (day, bad) in [(2, "7\n"), (4, "[]\n"), (6, "{")] {
        let before = std::fs::read(&path).unwrap();
        careerbrew_tutor::write_text(&d.root, "tutor/card-reviews.jsonl", bad).unwrap();
        let result = cards::review(
            &d.root,
            &d.public,
            id,
            "easy",
            t0() + Duration::days(day),
            None,
        );
        if bad != "{" {
            let grade = result.unwrap();
            assert_eq!(grade["rating"], "easy");
            assert_eq!(grade["lapses"], 0);
            assert_ne!(std::fs::read(&path).unwrap(), before);
            let history = cards::reviews(&d.root).unwrap();
            assert_eq!(history.len(), 2);
            assert_eq!(history[1], grade);
            continue;
        }
        let err = result.unwrap_err();
        assert!(err.message.contains("card-reviews.jsonl"));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn reviewed_cards_come_back_when_due_and_the_new_cap_counts_today() {
    let _env = lock();
    let d = deck_home();
    cards::write_deck(&d.root, "test", &synthetic_deck(1, &TOPICS)).unwrap();
    let first = queue(&d, t0(), Some(2));
    for card in &first {
        review(&d, card["id"].as_str().unwrap(), "good", t0());
    }
    let soon = queue(&d, t0() + Duration::minutes(1), Some(2));
    assert!(soon.is_empty(), "both new slots used today");
    let later = queue(&d, t0() + Duration::days(30), Some(2));
    assert!(ids(&first).is_subset(&ids(&later)), "due cards return");
    assert!(later
        .iter()
        .all(|card| card["mode"] == "review" || card["mode"] == "new"));
}

#[test]
fn grades_change_the_interval() {
    let _env = lock();
    let d = deck_home();
    let mut deck = synthetic_deck(1, &["coding"]);
    deck.push(json!({"id": "x2", "question": "q", "answer": "a", "topic": "coding"}));
    cards::write_deck(&d.root, "test", &deck).unwrap();
    let easy = review(&d, "cod-0", "easy", t0());
    let again = review(&d, "x2", "again", t0());
    assert!(easy["due"].as_str().unwrap() > again["due"].as_str().unwrap());
}

#[test]
fn an_unknown_rating_or_card_is_refused() {
    let _env = lock();
    let d = deck_home();
    cards::write_deck(&d.root, "test", &synthetic_deck(1, &["coding"])).unwrap();
    let rating = cards::review(&d.root, &d.public, "cod-0", "meh", t0(), None).unwrap_err();
    assert_eq!(rating.class, "ValueError");
    assert!(rating.message.contains("rating"));
    let unknown = cards::review(&d.root, &d.public, "nope", "good", t0(), None).unwrap_err();
    assert_eq!(unknown.class, "KeyError");
}

#[test]
fn a_leech_is_suspended_after_repeated_lapses() {
    let _env = lock();
    let d = deck_home();
    cards::write_deck(&d.root, "test", &synthetic_deck(1, &["coding"])).unwrap();
    let (mut at, mut row) = (t0(), Value::Null);
    // Learn it, then forget it, again and again.
    for _ in 0..cards::LEECH_LAPSES {
        review(&d, "cod-0", "good", at);
        at += Duration::days(30);
        review(&d, "cod-0", "good", at);
        at += Duration::days(60);
        row = review(&d, "cod-0", "again", at);
        at += Duration::days(1);
    }
    assert_eq!(row["leech"], true);
    let later = at + Duration::days(30);
    assert!(!ids(&queue(&d, later, None)).contains("cod-0"));
    cards::unsuspend(&d.root, &d.public, "cod-0").unwrap();
    assert!(ids(&queue(&d, later, None)).contains("cod-0"));
}

#[test]
fn stats_report_due_retention_and_topics() {
    let _env = lock();
    let d = deck_home();
    cards::write_deck(
        &d.root,
        "test",
        &synthetic_deck(2, &["coding", "behavioral"]),
    )
    .unwrap();
    review(&d, "cod-0", "good", t0());
    review(&d, "cod-1", "again", t0());
    let stats = cards::stats(&d.root, &d.public, t0()).unwrap();
    assert_eq!(stats["total"].as_u64(), Some(4));
    assert_eq!(stats["new"].as_u64(), Some(2));
    assert_eq!(stats["reviewed_today"].as_u64(), Some(2));
    assert_eq!(stats["retention_30d"].as_f64(), Some(0.5));
    assert_eq!(stats["by_topic"]["coding"]["total"].as_u64(), Some(2));
}

#[test]
fn rewriting_a_deck_keeps_review_history() {
    let _env = lock();
    let d = deck_home();
    let deck = synthetic_deck(1, &["coding"]);
    cards::write_deck(&d.root, "notion", &deck).unwrap();
    review(&d, "cod-0", "good", t0());
    cards::write_deck(&d.root, "notion", &deck).unwrap();
    let stats = cards::stats(&d.root, &d.public, t0()).unwrap();
    assert_eq!(stats["reviewed_today"].as_u64(), Some(1));
    let soon = queue(&d, t0() + Duration::minutes(1), None);
    assert!(
        !ids(&soon).contains("cod-0"),
        "scheduling state survives a re-import"
    );
}

/// Values py-fsrs 6.3.2 writes: a first review of each rating, then good,
/// good 30 s later, good 5 days later, again 40 days after the first.
#[test]
fn memory_values_match_py_fsrs_to_the_last_bit() {
    let at = DateTime::from_timestamp(1_000_000_000, 0)
        .unwrap()
        .fixed_offset();
    let new = fsrs::CardState::new(1, at);
    let good = fsrs::next_state(Some(&new), 3, at).unwrap();
    assert_eq!((good.phase.code(), good.step), (1, Some(1)));
    assert_eq!(good.stability, Some(2.3065));
    assert_eq!(good.difficulty, Some(2.118103970459016));
    assert_eq!(good.due, at + Duration::seconds(600));
    let wait = |rating| fsrs::next_state(Some(&new), rating, at).unwrap().due - at;
    assert_eq!(wait(1), Duration::seconds(60));
    assert_eq!(wait(2), Duration::seconds(330));
    let two = fsrs::next_state(Some(&good), 3, at + Duration::seconds(30)).unwrap();
    assert_eq!((two.phase.code(), two.step), (2, None));
    assert_eq!(two.difficulty, Some(2.111214235785395));
    assert_eq!(two.due, at + Duration::seconds(30) + Duration::days(2));
    let three = fsrs::next_state(Some(&two), 3, at + Duration::days(5)).unwrap();
    assert_eq!(three.stability, Some(16.18802282851261));
    assert_eq!(three.difficulty, Some(2.1043313908464483));
    let four = fsrs::next_state(Some(&three), 1, at + Duration::days(40)).unwrap();
    assert_eq!((four.phase.code(), four.step), (3, Some(0)));
    assert_eq!(four.stability, Some(2.055073891063532));
    assert_eq!(four.difficulty, Some(7.389975788014609));
    assert_eq!(four.due, at + Duration::days(40) + Duration::seconds(600));
}

/// The synthetic Notion bundle with one JSON file edited.
fn notion_bundle(to: &std::path::Path, file: &str, edit: impl FnOnce(&mut Value)) {
    let from = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/notion-bundle");
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
    }
    let path = to.join(file);
    let mut value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    edit(&mut value);
    std::fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
}

#[test]
fn a_notion_manifest_must_count_every_kind() {
    let _env = lock();
    let _home = deck_home();
    let bundle = tempfile::tempdir().unwrap();
    notion_bundle(bundle.path(), "manifest.json", |manifest| {
        manifest["counts"] = json!({});
    });
    std::fs::remove_file(bundle.path().join("stories.json")).unwrap();

    let error = notion::load(bundle.path()).unwrap_err();

    assert!(error.message.contains("counts"), "{}", error.message);
}

#[test]
fn a_notion_job_without_a_title_names_the_file_and_row() {
    let _env = lock();
    let _home = deck_home();
    let bundle = tempfile::tempdir().unwrap();
    notion_bundle(bundle.path(), "jobs.json", |jobs| {
        jobs[1].as_object_mut().unwrap().remove("title");
    });

    let error = notion::load(bundle.path()).unwrap_err();

    assert!(
        error.message.contains("jobs.json row 2 lacks title"),
        "{}",
        error.message
    );
}

/// An application with no date never blocks a company
/// (`step_map_d_jobs::a_rejection_alone_from_each_source`).
#[test]
fn a_notion_job_with_a_broken_date_is_imported_with_no_date() {
    let _env = lock();
    let d = deck_home();
    std::env::set_var("CAREERBREW_ENCRYPT", "off");
    let bundle = tempfile::tempdir().unwrap();
    notion_bundle(bundle.path(), "jobs.json", |jobs| {
        jobs[2]["created"] = json!("garbage");
    });
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");

    notion::run(&d.root, bundle.path(), &repo, false).unwrap();

    let rows = std::fs::read_to_string(d.root.join("jobs/applications.jsonl")).unwrap();
    let job = rows
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|row| row["company"] == "Zzgamma")
        .unwrap();
    assert_eq!(job["at"], "");
}

// Intentional differences from Python (#3350). A legacy question hash alone
// cannot identify a programming language or an operator.
#[test]
fn legacy_links_cannot_join_distinct_signs() {
    let _env = lock();
    let d = deck_home();
    for (mine, other) in [
        ("C", "C++"),
        ("C", "C#"),
        ("C++", "C#"),
        ("NET", ".NET"),
        ("a b", "a * b"),
        ("a * b", "a ** b"),
        ("B tree", "B+ tree"),
    ] {
        let hash = public::qhash(mine);
        assert_eq!(hash, public::qhash(other));
        let row = json!({"id":"other","question":other,"answer":"Other","topic":"cs","match":[hash],"explanation":"Other explanation"});
        std::fs::write(
            d.public.join("cs.yaml"),
            serde_json::to_string(&json!({"cards":[row]})).unwrap(),
        )
        .unwrap();
        cards::write_deck(
            &d.root,
            "mine",
            &[json!({"id":"mine","question":mine,"answer":"Mine","topic":"cs"})],
        )
        .unwrap();
        assert!(
            public::explanation_for(&d.root, &d.public, mine)
                .unwrap()
                .is_none(),
            "{mine} vs {other}"
        );
        let rows = queue(&d, t0(), None);
        assert_eq!(rows.len(), 2, "{rows:?}");
        let own = rows.iter().find(|c| c["id"] == "mine").unwrap();
        assert_eq!(own["explanation_id"], "");
        assert!(
            public::explanation_for(&d.root, &d.public, &format!("{}?", other.to_lowercase()))
                .unwrap()
                .is_some()
        );
    }
}

#[test]
fn measure_splits_in_the_committed_public_deck() {
    let _env = lock();
    let _home = deck_home();
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../knowledge/cards");
    let deck = public::load(&dir).unwrap();
    let mut groups = std::collections::BTreeMap::new();
    for card in &deck {
        let question = card["question"].as_str().unwrap();
        groups
            .entry(public::qhash(question))
            .or_insert_with(Vec::new)
            .push(question);
    }
    let splits: Vec<_> = groups
        .values()
        .filter(|group| {
            group
                .iter()
                .any(|q| public::comparison_key(q) != public::comparison_key(group[0]))
        })
        .collect();
    let count: usize = splits.iter().map(|group| group.len()).sum();
    assert!(
        count * 100 <= deck.len(),
        "{count}/{} split: {splits:?}",
        deck.len()
    );
}

#[test]
fn notion_rejects_repeated_card_ids_before_writing() {
    let _env = lock();
    let _home = deck_home();
    let bundle = tempfile::tempdir().unwrap();
    notion_bundle(bundle.path(), "flashcards.json", |rows| {
        rows[0]["id"] = json!("f1");
        rows[2]["id"] = json!("f1");
    });
    let error = notion::load(bundle.path()).unwrap_err();
    assert_eq!(
        error.message,
        "Duplicate flashcard ID f1 in rows 1 and 3. Nothing imported."
    );
    assert_eq!(
        notion::plain("**Use** `2 ** 3` and `__name__`"),
        "Use 2 ** 3 and __name__"
    );
    assert_eq!(
        notion::plain("**Use**\n```\n* ** ***\n```"),
        "Use\n\n* ** ***"
    );
}

#[test]
fn publishing_does_not_replace_the_other_tree() {
    let _env = lock();
    let d = deck_home();
    let file = d.public.join("trees.yaml");
    let old = "cards:\n- {id: kb-50c67ccba5d9, question: 'What is a B+ tree?', answer: Plus, topic: trees}\n";
    std::fs::write(&file, old).unwrap();
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let error = public::publish(
        &d.root,
        &d.public,
        &repo,
        &[json!({"question":"What is a B tree?"})],
        false,
    )
    .unwrap_err();
    assert!(
        error
            .message
            .contains("another question already uses this ID"),
        "{}",
        error.message
    );
    assert_eq!(std::fs::read_to_string(file).unwrap(), old);
}

#[test]
fn later_plain_tree_cannot_take_private_notes() {
    let _env = lock();
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let [plain, plus] = ["B tree", "B+ tree"];
    let hash = public::qhash(plus);
    let notes = public::SECTIONS
        .iter()
        .map(|section| format!("{section}\n{}", ["detail"; 40].join(" ")))
        .collect::<Vec<_>>()
        .join("\n\n");
    for order in [[plain, plus], [plus, plain]] {
        let d = deck_home();
        let deck = |questions: &[&str]| {
            let rows = questions
                .iter()
                .map(|q| json!({"id":q,"question":q,"answer":"Hidden","topic":"trees"}))
                .collect::<Vec<_>>();
            cards::write_deck(&d.root, "mine", &rows).unwrap();
        };
        deck(&[plus]);
        let publish = |row| public::publish(&d.root, &d.public, &repo, &[row], false).unwrap();
        publish(json!({"source_id":hash,"skip":true}));
        publish(
            json!({"source_id":hash,"private":true,"question":"How do leaves connect?","topic":"trees","answer":"Links connect adjacent leaves.","explanation":notes}),
        );
        let mut saved = public::private_cards(&d.root).unwrap();
        // Only source_key is new. Older readers still have id, match and the original content.
        assert_eq!(saved[0]["source_key"], public::comparison_key(plus));
        assert_eq!(saved[0]["id"], format!("me-{hash}"));
        assert_eq!(saved[0]["match"], json!([hash]));
        assert_eq!(saved[0]["question"], "How do leaves connect?");
        let notes = format!("{notes}\n");
        assert_eq!(saved[0]["explanation"], notes);
        deck(&order);
        let pending = || public::explain_queue(&d.root, &d.public, &repo, None).unwrap();
        let shown = |q: &str| public::explanation_for(&d.root, &d.public, q).unwrap();
        let rows = pending();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["question"], plain);
        assert_ne!(rows[0]["source_id"], hash);
        assert_eq!(rows[0]["hint"], "");
        assert!(shown(plain).is_none());
        assert_eq!(shown(plus).unwrap()["explanation"], notes);

        // Intentional Python difference. Ambiguous old notes are visible but complete neither card.
        saved[0].as_object_mut().unwrap().remove("source_key");
        let file = "tutor/private-explanations.yaml";
        careerbrew_tutor::write_yaml(&d.root, file, &json!({"cards":saved})).unwrap();
        let bytes = || std::fs::read(d.root.join(file)).unwrap();
        let before = bytes();
        assert_eq!(pending().len(), 2);
        for q in order {
            assert_eq!(shown(q).unwrap()["explanation"], notes);
        }
        deck(&[plus]);
        assert!(pending().is_empty());
        assert_eq!(shown(plus).unwrap()["explanation"], notes);
        // A public spelling cannot claim a private link or create another private job.
        let shared = d.public.join("trees.yaml");
        std::fs::write(
            &shared,
            json!({"cards":[{
                "id":format!("kb-{hash}"), "question":plain, "topic":"trees",
                "answer":"Shared", "explanation":"Public notes"
            }]})
            .to_string(),
        )
        .unwrap();
        assert!(pending().iter().all(|row| row["private"] != true));
        assert_eq!(shown(plus).unwrap()["explanation"], notes);
        assert_eq!(shown(plain).unwrap()["explanation"], "Public notes");
        assert_eq!(bytes(), before);
    }
}

#[test]
fn shared_id_updates_the_saved_plus_question_in_place() {
    check_shared_update("B+ tree");
}

#[test]
fn shared_id_accepts_the_saved_rewording_again() {
    check_shared_update("How do leaves connect?");
}

fn check_shared_update(question: &str) {
    let _env = lock();
    let d = deck_home();
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for q in ["B tree", "B+ tree"] {
        cards::add(&d.root, q, "Original", &[], "mine").unwrap();
    }
    let hash = public::qhash("B+ tree");
    let id = format!("me-{hash}");
    careerbrew_tutor::write_yaml(
        &d.root,
        "tutor/private-explanations.yaml",
        &json!({"cards":[{
            "id":id,"match":[hash],"question":question,"topic":"trees",
            "answer":"Links connect adjacent leaves.","explanation":"Original notes"
        }]}),
    )
    .unwrap();
    let notes = public::SECTIONS
        .iter()
        .map(|section| format!("{section}\n{}", ["updated"; 40].join(" ")))
        .collect::<Vec<_>>()
        .join("\n\n");
    let row = json!({"source_id":hash,"private":true,"question":question,"topic":"trees",
        "answer":"Links connect adjacent leaves.","explanation":notes});
    public::publish(&d.root, &d.public, &repo, &[row], false).unwrap();
    let saved = public::private_cards(&d.root).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0]["id"], id);
    let shown = public::explanation_for(&d.root, &d.public, "B+ tree")
        .unwrap()
        .unwrap();
    assert_eq!(shown["explanation"], format!("{notes}\n"));
}

#[test]
fn older_client_shared_id_follows_the_submitted_spelling() {
    let _env = lock();
    for (question, other) in [("B+ tree", "B tree"), ("B tree", "B+ tree")] {
        check_shared_id(question, Some(other));
    }
}

#[test]
fn older_client_shared_id_refuses_an_unknown_question() {
    let _env = lock();
    // Include a third spelling with the same hash as well as unrelated wording.
    for question in ["B* tree", "How does branching work?"] {
        check_shared_id(question, None);
    }
}

fn check_shared_id(question: &str, remaining: Option<&str>) {
    let d = deck_home();
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    for q in ["B tree", "B+ tree"] {
        cards::add(&d.root, q, "Original", &[], "mine").unwrap();
    }
    let hash = public::qhash("B tree");
    let old = json!({"id":format!("me-{hash}"),"match":[hash],"question":"How do leaves connect?",
        "topic":"trees","answer":"Links connect adjacent leaves.","explanation":"Original notes"});
    let file = "tutor/private-explanations.yaml";
    careerbrew_tutor::write_yaml(&d.root, file, &json!({"cards":[old]})).unwrap();
    careerbrew_tutor::write_json(
        &d.root,
        "tutor/public-skipped.json",
        &json!({(hash.clone()):"personal"}),
    )
    .unwrap();
    let before = std::fs::read(d.root.join(file)).unwrap();
    let notes = public::SECTIONS
        .iter()
        .map(|section| format!("{section}\n{}", ["detail"; 40].join(" ")))
        .collect::<Vec<_>>()
        .join("\n\n");
    let row = json!({"source_id":hash,"private":true,"question":question,"topic":"trees",
        "answer":"Links connect adjacent leaves.","explanation":notes});
    let result = public::publish(&d.root, &d.public, &repo, &[row], false);
    if let Some(other) = remaining {
        result.unwrap();
        let pending = public::explain_queue(&d.root, &d.public, &repo, None).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0]["question"], other);
        let shown = public::explanation_for(&d.root, &d.public, question)
            .unwrap()
            .unwrap();
        assert_eq!(shown["source_key"], public::comparison_key(question));
        assert_ne!(shown["id"], old["id"]);
        assert!(public::private_cards(&d.root).unwrap().contains(&old));
    } else {
        assert!(result.unwrap_err().message.contains("explain-queue"));
        assert_eq!(std::fs::read(d.root.join(file)).unwrap(), before);
    }
}

#[test]
fn ambiguous_rewrites_and_new_notes_keep_separate_ids() {
    let _env = lock();
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let [plain, plus] = ["B tree", "B+ tree"];
    let hash = public::qhash(plus);
    let old = json!({"id":format!("me-{hash}"),"match":[hash],"question":"How do leaves connect?",
        "topic":"trees","answer":"Links connect adjacent leaves.","explanation":"Original notes"});
    let notes = public::SECTIONS
        .iter()
        .map(|section| format!("{section}\n{}", ["detail"; 40].join(" ")))
        .collect::<Vec<_>>()
        .join("\n\n");
    for order in [[plain, plus], [plus, plain]] {
        let d = deck_home();
        for q in order {
            cards::add(&d.root, q, "Original", &[], "mine").unwrap();
        }
        let file = "tutor/private-explanations.yaml";
        let restore =
            || careerbrew_tutor::write_yaml(&d.root, file, &json!({"cards":[old]})).unwrap();
        restore();
        careerbrew_tutor::write_json(
            &d.root,
            "tutor/public-skipped.json",
            &json!({(hash.clone()):"personal"}),
        )
        .unwrap();
        let pending = || public::explain_queue(&d.root, &d.public, &repo, None).unwrap();
        let publish = |mut row: Value| {
            row["answer"] = old["answer"].clone();
            row["explanation"] = json!(notes);
            public::publish(&d.root, &d.public, &repo, &[row], false).unwrap();
        };
        publish(
            json!({"rewrite":old["id"],"source_id":hash,"private":true,"topic":"trees","question":"How are leaves linked?"}),
        );
        let rewritten = public::private_cards(&d.root).unwrap();
        assert_eq!(rewritten[0]["question"], "How are leaves linked?");
        assert!(rewritten[0].get("source_key").is_none());
        assert_eq!(pending().len(), 2);

        restore();
        for (q, count) in [(plain, 2), (plus, 1)] {
            let rows = pending();
            assert_eq!(rows.len(), count);
            let row = rows.into_iter().find(|r| r["question"] == q).unwrap();
            publish(row);
        }
        assert!(pending().is_empty());
        let saved = public::private_cards(&d.root).unwrap();
        assert_eq!(saved.len(), 3);
        assert!(saved.contains(&old));
        for q in order {
            let shown = public::explanation_for(&d.root, &d.public, q)
                .unwrap()
                .unwrap();
            assert_eq!(shown["source_key"], public::comparison_key(q));
            assert_ne!(shown["id"], old["id"]);
        }
    }
}

#[test]
fn private_rewording_beats_exact_public_links_and_finishes_one_tree() {
    let _env = lock();
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let [plain, plus] = ["What is a B tree?", "What is a B+ tree?"];
    let hash = public::qhash(plain);
    for order in [[plain, plus], [plus, plain]] {
        let d = deck_home();
        for q in order {
            cards::add(&d.root, q, "Hidden answer", &[], "mine").unwrap();
        }
        let rows = order.map(|q| {
            json!({
                "id":format!("public-{q}"), "question":q, "topic":"trees",
                "answer":"Shared answer", "explanation":"Shared", "match":[hash]
            })
        });
        std::fs::write(
            d.public.join("trees.yaml"),
            json!({"cards":rows}).to_string(),
        )
        .unwrap();
        careerbrew_tutor::write_json(
            &d.root,
            "tutor/public-skipped.json",
            &json!({(hash.clone()):"personal"}),
        )
        .unwrap();
        let pending = || {
            let rows = public::explain_queue(&d.root, &d.public, &repo, None).unwrap();
            assert!(rows.iter().all(|r| r["hint"] == ""));
            rows.into_iter()
                .filter(|r| r.get("rewrite").is_none())
                .collect::<Vec<_>>()
        };
        let before = pending();
        assert_eq!(before.len(), 2);
        assert!(before
            .iter()
            .all(|r| r["private"] == true && r["hint"] == ""));
        careerbrew_tutor::write_yaml(
            &d.root,
            "tutor/private-explanations.yaml",
            &json!({"cards":[{
                "id":"me-tree", "question":"How does branching work?", "match":[hash],
                "topic":"trees", "explanation":"My notes", "source_key":public::comparison_key(plain)
            }]}),
        )
        .unwrap();
        // Intentional difference from Python: the plain link completes only its owner.
        let after = pending();
        assert_eq!(after.len(), 1);
        assert_eq!(after[0]["question"], plus);
        assert_eq!(after[0]["private"], true);
        assert_eq!(after[0]["hint"], "");
        let study = queue(&d, t0(), Some(10));
        for (q, expected) in [(plain, "My notes"), (plus, "Shared")] {
            let direct = public::explanation_for(&d.root, &d.public, q)
                .unwrap()
                .unwrap();
            assert_eq!(direct["explanation"], expected);
            let row = study.iter().find(|row| row["question"] == q).unwrap();
            assert_eq!(row["explanation"], expected);
            assert_eq!(row["explanation_id"], direct["id"]);
        }
    }
}

#[test]
fn reworded_links_follow_each_tree_in_both_file_orders() {
    let _env = lock();
    let d = deck_home();
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let questions = ["What is a B tree?", "What is a B+ tree?"];
    let mut sources = public::SourceIds::default();
    let mut reviews = Vec::new();
    for (i, q) in questions.iter().enumerate() {
        sources.include(q);
        let card = cards::add(&d.root, q, "Original", &[], "mine").unwrap();
        if i == 1 {
            reviews = vec![
                json!({"card":card["id"],"rating":"again","at":"2026-10-18T10:00:00+00:00"});
                3
            ];
        }
    }
    careerbrew_tutor::write_jsonl(&d.root, "tutor/card-reviews.jsonl", &reviews).unwrap();
    let mut public_rows:Vec<_>=questions.iter().enumerate().map(|(i,q)|json!({
        "id":format!("tree-{i}"),"question":format!("Reworded number {i}?"),"topic":"trees",
        "answer":"Public answer","match":[sources.id(q)],"explanation":format!("Explanation {i}")
    })).collect();
    for _ in 0..2 {
        std::fs::write(
            d.public.join("trees.yaml"),
            json!({"cards":public_rows}).to_string(),
        )
        .unwrap();
        let rows = queue(&d, t0(), Some(10));
        assert_eq!(rows.len(), 2);
        for (i, q) in questions.iter().enumerate() {
            let card = rows.iter().find(|c| c["question"] == *q).unwrap();
            assert_eq!(card["explanation_id"], format!("tree-{i}"));
            assert_eq!(
                public::explanation_for(&d.root, &d.public, q)
                    .unwrap()
                    .unwrap()["id"],
                format!("tree-{i}")
            );
        }
        let items = public::explain_queue(&d.root, &d.public, &repo, None).unwrap();
        assert!(
            items.iter().any(|row| row["rewrite"] == "tree-1"
                && row["reason"]
                    .as_str()
                    .unwrap()
                    .starts_with("learners keep failing")),
            "{items:?}"
        );
        public_rows.reverse();
    }
    careerbrew_tutor::write_json(
        &d.root,
        "tutor/public-skipped.json",
        &json!({"50c67ccba5d9":"personal"}),
    )
    .unwrap();
    let items = public::explain_queue(&d.root, &d.public, &repo, None).unwrap();
    assert_eq!(
        items
            .iter()
            .filter(|r| r["private"] == true && r["hint"] == "")
            .count(),
        2
    );
}
