//! rust-28e3 native handler: parity with the Python CLI in synthetic homes
//! for "metrics.weekly" (`metrics weekly`, with and without `--dry-run`).
//!
//! The populated home holds job postings and ratings, tutor cards,
//! attempts and card reviews, applications and inbox rows, promotion and
//! estimate metrics, evidence, tasks, day plans, suggestions, watcher CPU
//! history and prep runs, so every review metric but the plugin and loop
//! ones has a value.
mod common;

use common::*;
use std::process::Command;

/// One clock for every test in this binary (the variable is process-wide).
const NOW: &str = "2026-11-20T09:00:00";

const PLAIN: (&str, &str) = (".plaintext", "");
const SETTINGS: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const SHARE_ON: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nmetrics_share: true\n");
/// An existing machine id, so Python makes no random one.
const ID: (&str, &str) = (
    "metrics-share.json",
    "{\"machine_id\": \"0123456789abcdef\"}\n",
);
const PROFILE: (&str, &str) = (
    "profile.yaml",
    "name: Sample Person\nskills:\n  python: 5\n  rust: 3\nwant_to_learn: [kubernetes]\ntarget_salary: 180000\nremote_preference: remote\n",
);

const POSTINGS: (&str, &str) = (
    "jobs/postings.json",
    concat!(
        "{\"p1\": {\"id\": \"p1\", \"company\": \"Example Shop\", \"title\": \"Staff Engineer\", \"location\": \"Remote\", \"remote\": true, \"url\": \"https://jobs.example.com/p1\", \"description\": \"Build distributed systems in Python and Rust.\", \"salary_min\": 200000, \"salary_max\": 240000, \"seniority\": 3, \"skills\": [\"python\", \"rust\"], \"origin\": \"base\", \"tier_hint\": null, \"region\": \"\", \"source_name\": \"\"},",
        " \"p2\": {\"id\": \"p2\", \"company\": \"Example Tools\", \"title\": \"Senior Engineer\", \"location\": \"Remote\", \"remote\": true, \"url\": \"https://jobs.example.com/p2\", \"description\": \"Go services.\", \"salary_min\": 150000, \"salary_max\": 190000, \"seniority\": 3, \"skills\": [\"go\"], \"origin\": \"base\", \"tier_hint\": null, \"region\": \"\", \"source_name\": \"\"},",
        " \"p3\": {\"id\": \"p3\", \"company\": \"Synthetic Labs\", \"title\": \"Staff Backend Engineer\", \"location\": \"Remote\", \"remote\": true, \"url\": \"https://jobs.example.com/p3\", \"description\": \"Python backends.\", \"salary_min\": 220000, \"salary_max\": 260000, \"seniority\": 3, \"skills\": [\"python\"], \"origin\": \"base\", \"tier_hint\": null, \"region\": \"\", \"source_name\": \"\"},",
        " \"p4\": {\"id\": \"p4\", \"company\": \"Acme Example\", \"title\": \"Principal Engineer\", \"location\": \"Remote\", \"remote\": true, \"url\": \"https://jobs.example.com/p4\", \"description\": \"Rust on Kubernetes.\", \"salary_min\": 260000, \"salary_max\": 300000, \"seniority\": 3, \"skills\": [\"rust\", \"kubernetes\"], \"origin\": \"base\", \"tier_hint\": null, \"region\": \"\", \"source_name\": \"\"},",
        " \"p5\": {\"id\": \"p5\", \"company\": \"Sample Corp\", \"title\": \"Engineer\", \"location\": \"Remote\", \"remote\": true, \"url\": \"https://jobs.example.com/p5\", \"description\": \"Java.\", \"salary_min\": 90000, \"salary_max\": 130000, \"seniority\": 3, \"skills\": [\"java\"], \"origin\": \"base\", \"tier_hint\": null, \"region\": \"\", \"source_name\": \"\"}}\n",
    ),
);
const RATINGS: (&str, &str) = (
    "jobs/ratings.jsonl",
    concat!(
        "{\"id\": \"p1\", \"rating\": 5, \"tags\": [], \"at\": \"2026-11-18T10:00:00+00:00\", \"origin\": \"user\"}\n",
        "{\"id\": \"p2\", \"rating\": 2, \"tags\": [], \"at\": \"2026-11-18T10:00:00+00:00\", \"origin\": \"user\"}\n",
        "{\"id\": \"p3\", \"rating\": 4, \"tags\": [], \"at\": \"2026-11-18T10:00:00+00:00\", \"origin\": \"user\"}\n",
        "{\"id\": \"p5\", \"rating\": 1, \"tags\": [], \"at\": \"2026-11-18T10:00:00+00:00\", \"origin\": \"user\"}\n",
    ),
);
const CARDS: (&str, &str) = (
    "tutor/cards.json",
    concat!(
        "{\"arrays-two-pointers-1\": {\"card_id\": 1, \"state\": 2, \"step\": null, \"stability\": 6.5, \"difficulty\": 4.2, \"due\": \"2026-11-16T10:00:00+00:00\", \"last_review\": \"2026-11-10T10:00:00+00:00\"},",
        " \"sd-url-shortener-1\": {\"card_id\": 2, \"state\": 2, \"step\": null, \"stability\": 6.5, \"difficulty\": 4.2, \"due\": \"2026-11-18T10:00:00+00:00\", \"last_review\": \"2026-11-12T10:00:00+00:00\"},",
        " \"beh-conflict-1\": {\"card_id\": 3, \"state\": 2, \"step\": null, \"stability\": 6.5, \"difficulty\": 4.2, \"due\": \"2026-11-21T10:00:00+00:00\", \"last_review\": \"2026-11-15T10:00:00+00:00\"}}\n",
    ),
);
const ATTEMPTS: (&str, &str) = (
    "tutor/attempts.jsonl",
    concat!(
        "{\"item\": \"arrays-two-pointers-1\", \"score\": 0.8, \"rating\": \"good\", \"at\": \"2026-11-10T10:00:00+00:00\"}\n",
        "{\"item\": \"sd-url-shortener-1\", \"score\": 0.55, \"rating\": \"hard\", \"at\": \"2026-11-12T10:00:00+00:00\"}\n",
        "{\"item\": \"beh-conflict-1\", \"score\": 1, \"rating\": \"easy\", \"at\": \"2026-11-15T10:00:00Z\"}\n",
        "{\"item\": \"graphs-bfs-1\", \"score\": 0.2, \"rating\": \"again\", \"at\": \"2026-09-01T10:00:00+00:00\"}\n",
    ),
);
const REVIEWS: (&str, &str) = (
    "tutor/card-reviews.jsonl",
    concat!(
        "{\"card\": \"c1\", \"rating\": \"again\", \"at\": \"2026-11-16T08:00:00+00:00\"}\n",
        "{\"card\": \"c2\", \"rating\": \"good\", \"at\": \"2026-11-17T08:00:00+00:00\"}\n",
    ),
);
const APPLICATIONS: (&str, &str) = (
    "jobs/applications.jsonl",
    concat!(
        "{\"company\": \"Example Shop\", \"tier\": \"practice\", \"stage\": \"applied\", \"at\": \"2026-11-01T10:00:00+00:00\", \"origin\": \"user\"}\n",
        "{\"company\": \"Example Shop\", \"tier\": \"practice\", \"stage\": \"screen\", \"at\": \"2026-11-05T10:00:00+00:00\", \"origin\": \"user\"}\n",
        "{\"company\": \"Example Shop\", \"tier\": \"practice\", \"stage\": \"onsite\", \"at\": \"2026-11-12T10:00:00+00:00\", \"origin\": \"user\"}\n",
        "{\"company\": \"Example Tools\", \"tier\": \"practice\", \"stage\": \"screen\", \"at\": \"2026-11-14T10:00:00+00:00\", \"origin\": \"user\"}\n",
        "{\"company\": \"Sample Corp\", \"tier\": \"practice\", \"stage\": \"rejected\", \"at\": \"2026-11-15T10:00:00+00:00\", \"origin\": \"user\"}\n",
    ),
);
const INBOX: (&str, &str) = (
    "jobs/inbox.jsonl",
    concat!(
        "{\"received\": \"2026-11-04T09:00:00+00:00\", \"subject\": \"Interview\"}\n",
        "{\"received\": \"2026-11-15T09:00:00\", \"subject\": \"Interview 2\"}\n",
    ),
);
const METRICS: (&str, &str) = (
    "metrics.jsonl",
    concat!(
        "{\"metric\": \"promo_coverage\", \"value\": 0.4, \"at\": \"2026-11-05T10:00:00+00:00\"}\n",
        "{\"metric\": \"estimate_ratio\", \"value\": 1.5, \"at\": \"2026-11-05T10:00:00+00:00\"}\n",
        "{\"metric\": \"promo_coverage\", \"value\": 0.55, \"at\": \"2026-11-12T10:00:00+00:00\"}\n",
        "{\"metric\": \"estimate_ratio\", \"value\": 2, \"at\": \"2026-11-06T10:00:00+00:00\"}\n",
        "{\"metric\": \"estimate_ratio\", \"value\": 1.1, \"at\": \"2026-11-07T10:00:00+00:00\"}\n",
        "{\"metric\": \"promo_coverage\", \"value\": 0.6, \"at\": \"2026-11-19T10:00:00+00:00\"}\n",
    ),
);
const EVIDENCE: (&str, &str) = (
    "work/evidence.jsonl",
    concat!(
        "{\"title\": \"Shipped a cache\", \"at\": \"2026-11-12T10:00:00Z\"}\n",
        "{\"title\": \"Mentored\", \"at\": \"2026-11-18T15:30:00+00:00\"}\n",
    ),
);
const TASKS: (&str, &str) = (
    "work/tasks.yaml",
    "tasks:\n- id: t1\n  title: one\n  status: done\n  done_at: '2026-11-18T12:00:00+00:00'\n- id: t2\n  title: two\n  status: open\n- id: t3\n  title: three\n  status: done\n  done_at: '2026-11-17T12:00:00+00:00'\n",
);
const PLAN_18: (&str, &str) = (
    "day/plan-2026-11-18.json",
    "{\"schedule\": [{\"task\": \"t1\"}, {\"task\": \"t2\"}, {\"task\": \"goal:promo\"}]}\n",
);
const PLAN_17: (&str, &str) = (
    "day/plan-2026-11-17.json",
    "{\"schedule\": [{\"task\": \"t3\"}]}\n",
);
const PLAN_10: (&str, &str) = (
    "day/plan-2026-11-10.json",
    "{\"schedule\": [{\"task\": \"t9\"}]}\n",
);
const SUGGESTIONS: (&str, &str) = (
    "day/suggestions.jsonl",
    concat!(
        "{\"task\": \"t1\", \"at\": \"2026-11-18T09:00:00\"}\n",
        "{\"task\": \"t2\", \"at\": \"2026-11-18T09:00:00\"}\n",
        "{\"plugin\": \"x\", \"task\": \"t3\", \"at\": \"2026-11-17T09:00:00\"}\n",
    ),
);
const WATCH: (&str, &str) = (
    "day/watch.json",
    "{\"state\": \"off\", \"version\": 2, \"reloads\": 0, \"cpu_history\": [120, 80.5, 300, 95, 110]}\n",
);
const PREP_A: (&str, &str) = (
    "prep/example-shop.json",
    "{\"runs\": [{\"at\": \"2026-11-15T10:00:00+00:00\", \"score\": 0.7}, {\"at\": \"2026-11-18T10:00:00+00:00\", \"score\": 0.85}]}\n",
);
const PREP_B: (&str, &str) = (
    "prep/example-tools.json",
    "{\"runs\": [{\"at\": \"2026-11-17T10:00:00+00:00\", \"score\": 0.6}]}\n",
);
/// Event rows in, before and after this week (local days 17 and 18).
const LOG: &str = concat!(
    "{\"event\": \"cli.run\", \"ts\": \"2026-11-17T10:00:00Z\"}\n",
    "{\"event\": \"cli.run\", \"ts\": \"2026-11-18T23:30:00Z\"}\n",
    "{\"event\": \"cli.run\", \"ts\": \"2026-11-09T10:00:00Z\"}\n",
);

const DATA: &[(&str, &str)] = &[
    PROFILE,
    POSTINGS,
    RATINGS,
    CARDS,
    ATTEMPTS,
    REVIEWS,
    APPLICATIONS,
    INBOX,
    METRICS,
    EVIDENCE,
    TASKS,
    PLAN_18,
    PLAN_17,
    PLAN_10,
    SUGGESTIONS,
    WATCH,
    PREP_A,
    PREP_B,
];

/// Writes a file into the live home and its snapshot.
fn plant(home: &Home, rel: &str, text: &str) {
    let live = home.home.parent().unwrap();
    for root in [live.to_path_buf(), live.with_file_name("snap")] {
        let path = root.join("data").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

fn files(
    head: &[(&'static str, &'static str)],
    data: bool,
) -> &'static [(&'static str, &'static str)] {
    let mut all: Vec<(&'static str, &'static str)> = head.to_vec();
    if data {
        all.extend_from_slice(DATA);
    }
    Box::leak(all.into_boxed_slice())
}

fn home(id: &'static str, head: &[(&'static str, &'static str)], data: bool) -> Home {
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: files(head, data),
    });
    plant(&home, "logs/events.jsonl", LOG);
    home
}

/// A home with no planted event log, so a refusal must leave the log empty.
fn bare_home(id: &'static str, head: &[(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: files(head, false),
    })
}

/// A home whose data files the Python CLI sealed (`data encrypt`).
fn sealed_home(id: &'static str) -> Home {
    let home = prepare_setup(&Setup {
        id,
        cli: &[&["data", "encrypt"]],
        files: files(&[SETTINGS, ID], true),
    });
    plant(&home, "logs/events.jsonl", LOG);
    home
}

fn same(home: &Home, args: &[&str], label: &str) {
    assert_same(home, args, true, label);
}

/// Python's reading of one data file (decrypted when sealed).
fn plain_text(home: &Home, rel: &str) -> String {
    let mut cmd = Command::new(repo().join(".venv/bin/python"));
    cmd.args([
        "-c",
        "import sys\nfrom careerbrew import paths, store\np = paths.data_root() / sys.argv[1]\nprint(store.read_text(p) if p.exists() else '<missing>')",
        rel,
    ]);
    base(&mut cmd, home);
    let done = cmd.env("CAREERBREW_NATIVE", "off").output().unwrap();
    assert!(done.status.success(), "{done:?}");
    String::from_utf8(done.stdout).unwrap()
}

#[test]
fn metrics_weekly_matches_python() {
    strict(NOW);
    // Route key: "metrics.weekly".
    let empty = home("weekly-empty", &[SETTINGS, PLAIN, ID], false);
    same(&empty, &["metrics", "weekly"], "metrics.weekly empty");
    same(
        &empty,
        &["metrics", "weekly", "--dry-run"],
        "metrics.weekly empty dry run",
    );
    let full = home("weekly-full", &[SETTINGS, PLAIN, ID], true);
    same(&full, &["metrics", "weekly"], "metrics.weekly populated");
    let on = home("weekly-on", &[SHARE_ON, PLAIN, ID], true);
    same(
        &on,
        &["metrics", "weekly", "--dry-run"],
        "metrics.weekly populated dry run",
    );
}

/// The review row carries a value for each measured metric.
#[test]
fn the_populated_review_row_has_values() {
    strict(NOW);
    let full = home("weekly-values", &[SETTINGS, PLAIN, ID], true);
    let native = observe(&full, &["metrics", "weekly"], &Side::Native);
    assert_eq!(native.code, Some(0));
    let row = plain_text(&full, "review.jsonl");
    for value in [
        "\"want_agreement\": 0.8",
        "\"readiness\": 0.",
        "\"retention\": 0.8",
        "\"practice_pass_rate\": 0.333",
        "\"promo_coverage\": 0.6",
        "\"gap_closure\": 0.05",
        "\"estimate_ratio\": 1.5",
        "\"evidence_freshness_days\": 1.7",
        "\"prep_score\": 0.725",
        "\"eligible_postings\": 5.0",
        "\"interview_followup\": 1.0",
        "\"watcher_cpu_ms\": 300.0",
        "\"suggestion_follow_rate\": 0.5",
        "\"plan_done_rate\": 0.333",
    ] {
        assert!(row.contains(value), "{value} in {row}");
    }
}

/// Sealed data: the rows are compared after decryption, since each
/// encryption differs.
#[test]
fn sealed_data_decrypts_to_the_same_rows() {
    strict(NOW);
    let sealed = sealed_home("weekly-sealed");
    same(&sealed, &["metrics", "weekly"], "metrics.weekly sealed");
    let mut rows = Vec::new();
    for side in [Side::Python, Side::Native] {
        let seen = observe(&sealed, &["metrics", "weekly"], &side);
        assert_eq!(seen.code, Some(0));
        let raw = std::fs::read(sealed.data.join("review.jsonl")).unwrap();
        assert!(raw.starts_with(b"CBV1\n") || raw.starts_with(b"gAAAAA"));
        rows.push(plain_text(&sealed, "review.jsonl"));
    }
    assert_eq!(rows[0], rows[1]);
    assert!(rows[0].contains("\"readiness\""));
}

/// Sharing on: the written file matches, and so does the second review
/// row Python's `write()` adds.
#[test]
fn the_written_file_matches_python() {
    strict(NOW);
    let on = home("weekly-write", &[SHARE_ON, PLAIN, ID], true);
    same(&on, &["metrics", "weekly"], "metrics.weekly write");
    let file = on
        .home
        .join(".local/share/careerbrew/metrics/weekly-2026-W47.json");
    let mut seen = Vec::new();
    for side in [Side::Python, Side::Native] {
        let run = observe(&on, &["metrics", "weekly"], &side);
        assert_eq!(run.code, Some(0));
        seen.push((
            std::fs::read_to_string(&file).unwrap(),
            plain_text(&on, "review.jsonl").lines().count(),
        ));
    }
    assert_eq!(seen[0], seen[1]);
    // Python is the oracle for the row count (2 on macOS, 3 on the hosted
    // Linux runner); the native side must only match it.
    assert!(seen[0].1 >= 2, "at least two review rows");
}

/// First run: Python writes a random machine id, so only the native side
/// is checked: it stores 16 hex digits and prints the same id.
#[test]
fn the_first_run_makes_a_machine_id() {
    strict(NOW);
    let first = home("weekly-first", &[SETTINGS, PLAIN], true);
    let native = observe(&first, &["metrics", "weekly"], &Side::Native);
    assert_eq!(native.code, Some(0));
    let stored = plain_text(&first, "metrics-share.json");
    let id = stored.split('"').nth(3).unwrap().to_owned();
    assert_eq!(id.len(), 16);
    assert!(id.bytes().all(|b| b.is_ascii_hexdigit()));
    assert!(native.stdout.contains(&format!("\"machine_id\": \"{id}\"")));
}

#[test]
fn metrics_weekly_refuses_what_it_cannot_prove() {
    strict(NOW);
    let cases: &[(&'static str, (&'static str, &'static str))] = &[
        // A naive stamp Python compares with the aware clock (TypeError).
        (
            "weekly-naive",
            (
                "tutor/card-reviews.jsonl",
                "{\"card\": \"c1\", \"rating\": \"good\", \"at\": \"2026-11-16T08:00:00\"}\n",
            ),
        ),
        // A dream company: `interview.find_company` reads research files.
        (
            "weekly-strategy",
            (
                "jobs/strategy.json",
                "{\"tiers\": {\"dream\": [{\"company\": \"Example Shop\"}]}}\n",
            ),
        ),
        // A bool metric value: Python counts it as a number.
        (
            "weekly-bool",
            (
                "metrics.jsonl",
                "{\"metric\": \"promo_coverage\", \"value\": true, \"at\": \"2026-11-19T10:00:00+00:00\"}\n",
            ),
        ),
        // Generated tutor items.
        (
            "weekly-gap",
            ("tutor/gap-items.yaml", "items: []\n"),
        ),
        // A machine id file with no id: Python rewrites it.
        ("weekly-no-id", ("metrics-share.json", "{}\n")),
        // A sensitive term that matches the closing note.
        ("weekly-term", ("sensitive-terms.txt", "nothing\n")),
    ];
    for (id, extra) in cases {
        let mut head = vec![SETTINGS, PLAIN];
        if extra.0 != ID.0 {
            head.push(ID);
        }
        head.push(*extra);
        let home = bare_home(id, &head);
        let native = observe(&home, &["metrics", "weekly"], &Side::Native);
        assert_eq!(native.code, Some(64), "{id}: served natively");
        assert!(native.stdout.is_empty(), "{id}");
        assert!(
            !home.data.join("review.jsonl").exists(),
            "{id}: a refusal wrote a review row"
        );
        // Python writes a random machine id for the no-id case, so two
        // Python runs differ; the native refusal is checked above.
        if *id != "weekly-no-id" {
            assert_same(&home, &["metrics", "weekly"], false, id);
        }
    }
}

/// Negative control: an empty and a populated home differ in what is
/// printed and written.
#[test]
fn the_weekly_comparison_detects_a_planted_difference() {
    strict(NOW);
    let empty = home("weekly-control-empty", &[SETTINGS, PLAIN, ID], false);
    let full = home("weekly-control-full", &[SETTINGS, PLAIN, ID], true);
    let a = observe(&empty, &["metrics", "weekly"], &Side::Native);
    let b = observe(&full, &["metrics", "weekly"], &Side::Native);
    assert_eq!(a.code, Some(0));
    assert_eq!(b.code, Some(0));
    assert_ne!(a.stdout, b.stdout);
    assert_ne!(a.files, b.files);
}
