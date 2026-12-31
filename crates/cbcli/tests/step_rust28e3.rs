//! rust-28e3 native handler: parity with the Python CLI in synthetic homes
//! for "metrics.weekly" (`metrics weekly`, with and without `--dry-run`).
//!
//! The populated home holds a profile, tutor cards,
//! attempts and card reviews, applications and inbox rows, promotion and
//! estimate metrics, evidence, tasks, day plans, suggestions, watcher CPU
//! history and prep runs, so every review metric but the plugin, loop and
//! career-ops ones has a value.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::assert_same;
use oracle::prepare_setup;

use common::*;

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
/// Issue 835: Sample Corp was rejected before any interview, so it is no
/// loop; the Notion import's `rejected` is one. Issue 838: Example Labs's
/// onsite counts as a practice loop although an older Notion `history` row
/// follows it in the file. Four loops, two passed.
const APPLICATIONS: (&str, &str) = (
    "jobs/applications.jsonl",
    concat!(
        "{\"company\": \"Example Shop\", \"tier\": \"practice\", \"stage\": \"applied\", \"at\": \"2026-11-01T10:00:00+00:00\", \"origin\": \"user\"}\n",
        "{\"company\": \"Example Shop\", \"tier\": \"practice\", \"stage\": \"screen\", \"at\": \"2026-11-05T10:00:00+00:00\", \"origin\": \"user\"}\n",
        "{\"company\": \"Example Shop\", \"tier\": \"practice\", \"stage\": \"onsite\", \"at\": \"2026-11-12T10:00:00+00:00\", \"origin\": \"user\"}\n",
        "{\"company\": \"Example Tools\", \"tier\": \"practice\", \"stage\": \"screen\", \"at\": \"2026-11-14T10:00:00+00:00\", \"origin\": \"user\"}\n",
        "{\"company\": \"Sample Corp\", \"tier\": \"practice\", \"stage\": \"rejected\", \"at\": \"2026-11-15T10:00:00+00:00\", \"origin\": \"user\"}\n",
        "{\"company\": \"Sample Labs\", \"tier\": \"practice\", \"stage\": \"rejected\", \"at\": \"2026-11-16T10:00:00+00:00\", \"origin\": \"notion\"}\n",
        "{\"company\": \"Example Labs\", \"tier\": \"practice\", \"stage\": \"onsite\", \"at\": \"2026-11-13T10:00:00+00:00\", \"origin\": \"user\"}\n",
        "{\"company\": \"Example Labs\", \"tier\": \"history\", \"stage\": \"applied\", \"at\": \"2026-11-02T10:00:00+00:00\", \"origin\": \"notion\"}\n",
    ),
);
const INBOX: (&str, &str) = (
    "jobs/inbox.jsonl",
    concat!(
        "{\"id\": \"m1\", \"received\": \"2025-01-01T09:00:00+00:00\"}\n",
        "{\"id\": \"m1\", \"received\": \"2026-11-04T09:00:00+00:00\", \"subject\": \"Interview\"}\n",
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
        "{\"kind\": \"gate\", \"task\": \"gate:demo:tool\", \"at\": \"2026-11-18T09:00:00\"}\n",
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

/// Intentional difference (#3188): the fixtures ask no question a second
/// time, so retention has no value. The record holds 0.8 and KEEP, and the
/// KEEP share that counts it.
fn as_recorded(text: &str) -> String {
    text.replace("\"retention\": null", "\"retention\": 0.8")
        // Intentional difference #3344. Two of three ended rounds passed.
        .replace(
            "\"practice_pass_rate\": 0.667",
            "\"practice_pass_rate\": 0.5",
        )
        .replace("\"retention\": \"no-data\"", "\"retention\": \"KEEP\"")
        .replace("\"keep_share\": 0.455", "\"keep_share\": 0.5")
        // #3336 intentional difference. Only the recorded review counts
        // the study block as a third task. The weekly export is unchanged.
        .replace("\"plan_done_rate\": 0.5", "\"plan_done_rate\": 0.333")
        .replace(
            "\"plan_done_rate\": \"WATCH\"",
            "\"plan_done_rate\": \"PIVOT\"",
        )
}

fn same(home: &Home, args: &[&str], label: &str) {
    if oracle::recording() {
        assert_same(home, args, true, label);
        return;
    }
    let mut case = oracle::replay_case(home, args, label);
    let mut native = observe(home, args, &Side::Native);
    // Intentional difference #3344. The sole pending screen used to pivot.
    if label == "weekly-non-ascii" {
        // No measured metrics remain, so the export omits the KEEP share.
        let stdout = &mut case["python"]["stdout"];
        *stdout = stdout
            .as_str()
            .unwrap()
            .replace("  \"keep_share\": 0.0,\n", "")
            .into();
        let row = plain_text(home, "review.jsonl")
            .replace(
                "\"practice_pass_rate\": null",
                "\"practice_pass_rate\": 0.0",
            )
            .replace(
                "\"practice_pass_rate\": \"no-data\"",
                "\"practice_pass_rate\": \"PIVOT\"",
            );
        for line in &mut native.files {
            if line.starts_with("review.jsonl ") {
                *line = file_line("review.jsonl", row.as_bytes());
            }
        }
        for event in &mut native.events {
            *event = event.replace("pivots\": 0;", "pivots\": 1;");
        }
    }
    // A home with no answers never had a retention value.
    if home.data.join("tutor/attempts.jsonl").exists() {
        native.stdout = as_recorded(&native.stdout);
        // #3336 The recorded plan was the only pivot in this fixture.
        for event in &mut native.events {
            if event.contains("review.run") {
                assert!(event.contains("pivots\": 0;"), "{event}");
                *event = event.replace("pivots\": 0;", "pivots\": 1;");
            }
        }
        for row in native.files.iter_mut() {
            let name = row.split(' ').next().unwrap().to_owned();
            if name != "review.jsonl" && !name.ends_with("metrics/weekly-2026-W47.json") {
                continue;
            }
            // A sealed row is a length only, so take the recorded one.
            if row.split(' ').count() == 2 {
                let recorded = case["python"]["files"].as_array().unwrap();
                let mut recorded = recorded.iter().filter_map(|row| row.as_str());
                let same = |row: &&str| row.split(' ').next() == Some(name.as_str());
                *row = recorded.find(same).unwrap().to_owned();
            } else {
                *row = file_line(&name, as_recorded(&plain_text(home, &name)).as_bytes());
            }
        }
    }
    oracle::compare(&case, &native, true, label);
}

/// Read the synthetic data with the native store, including sealed rows.
fn plain_text(home: &Home, rel: &str) -> String {
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(
            &home.data,
            std::path::Path::new(&home.key),
            create,
        )
    };
    let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
    store
        .read_text(&home.data.join(rel), None, false)
        .unwrap()
        .unwrap()
}

/// Keep the extra review and sharing outputs as well as the CLI observation.
fn weekly(home: &Home, share: bool, side: &Side) -> serde_json::Value {
    let run = observe(home, &["metrics", "weekly"], side);
    assert_eq!(run.code, Some(0));
    let rows = plain_text(home, "review.jsonl");
    if share {
        let file = home
            .home
            .join(".local/share/careerbrew/metrics/weekly-2026-W47.json");
        serde_json::json!([std::fs::read_to_string(file).unwrap(), rows.lines().count()])
    } else {
        let raw = std::fs::read(home.data.join("review.jsonl")).unwrap();
        assert!(raw.starts_with(b"CBV1\n") || raw.starts_with(b"gAAAAA"));
        serde_json::json!(rows)
    }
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

// #3336 exercises the command and its saved row with the same pinned clock.
fn check_review(files: &[(&str, &str)], metric: &str, status: &str, value: &str) {
    strict(NOW);
    // With pages enabled the command prints only a page path and summary.
    let settings = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
    let h = home("daily-review", &[PLAIN, settings], false);
    for (path, text) in files {
        plant(&h, path, text);
    }
    let result = observe(&h, &["review"], &Side::Native);
    assert_eq!(result.code, Some(0), "{}", result.stdout);
    let key = format!("[{metric}]");
    let line = result
        .stdout
        .lines()
        .find(|line| line.contains(&key))
        .unwrap_or_else(|| panic!("missing {key} in {}", result.stdout));
    assert_eq!(line.split_whitespace().next(), Some(status), "{line}");
    assert_eq!(
        line.split_once(&key).unwrap().1.split_whitespace().next(),
        Some(value),
        "{line}"
    );
    let row: serde_json::Value = serde_json::from_str(&plain_text(&h, "review.jsonl")).unwrap();
    assert_eq!(row["status"][metric], status);
    assert_eq!(
        row["values"][metric].to_string(),
        if value == "None" { "null" } else { value }
    );
}

#[test]
fn review_excludes_study_blocks_and_gates() {
    let path = "day/plan-2026-11-19.json";
    check_review(
        &[
            (TASKS.0, &TASKS.1.replace("11-18", "11-19")),
            (
                path,
                r#"{"schedule":[{"task":"t1"},{"task":"goal:exercise"},{"task":"goal:cards"},{"task":"goal:mistakes"}]}"#,
            ),
        ],
        "plan_done_rate",
        "KEEP",
        "1.0",
    );
    check_review(
        &[(
            path,
            r#"{"schedule":[{"task":"goal:exercise"},{"task":"gate:demo"}]}"#,
        )],
        "plan_done_rate",
        "no-data",
        "None",
    );
}

#[test]
fn review_skips_a_plan_from_before_a_long_break() {
    check_review(
        &[(
            "day/plan-2026-10-27.json",
            r#"{"schedule":[{"task":"t2"}]}"#,
        )],
        "plan_done_rate",
        "no-data",
        "None",
    );
    check_review(
        &[(
            "day/plan-2026-11-13.json",
            r#"{"schedule":[{"task":"t2"}]}"#,
        )],
        "plan_done_rate",
        "PIVOT",
        "0.0",
    );
}

const MAIL: &str = "jobs/inbox.jsonl";
const STEPS: &str = "jobs/applications.jsonl";

#[test]
fn review_waits_two_days_unless_already_followed() {
    let recent = (MAIL, r#"{"id":"a","received":"2026-11-20T08:00:00Z"}"#);
    check_review(&[recent], "interview_followup", "no-data", "None");
    check_review(
        &[
            recent,
            (
                STEPS,
                r#"{"company":"Demo","stage":"screen","tier":"target","at":"2026-11-20T08:30:00Z"}"#,
            ),
        ],
        "interview_followup",
        "KEEP",
        "1.0",
    );
    check_review(
        &[(MAIL, r#"{"received":"2026-11-18T09:00:00Z"}"#)],
        "interview_followup",
        "PIVOT",
        "0.0",
    );
}

#[test]
fn review_matches_the_sender_domains_saved_by_mail_scan() {
    // Keep the four fields written by rust10::interview_rows.
    let inbox = r#"{"id":"m1","sender_domain":"mail.acme.co.uk","subject":"Interview","received":"2026-11-17T09:00:00Z"}
{"id":"m2","sender_domain":"example-tools.com","subject":"Interview","received":"2026-11-17T09:00:00Z"}
{"id":"m3","sender_domain":"example-shop.com","subject":"Interview","received":"2026-11-17T09:00:00Z"}"#;
    let step = (
        STEPS,
        r#"{"company":"Example Tools","stage":"applied","tier":"target","at":"2026-08-01T09:00:00Z"}
{"company":"Example Shop","stage":"applied","tier":"target","at":"2026-10-01T09:00:00Z"}
{"company":"Acme Labs, Inc.","stage":"screen","tier":"target","at":"2026-11-18T09:00:00Z"}"#,
    );
    check_review(
        &[(MAIL, inbox), step],
        "interview_followup",
        "PIVOT",
        "0.333",
    );
    let spelling = inbox.replace("mail.acme.co.uk", "acme-labs.com");
    check_review(
        &[(MAIL, &spelling), step],
        "interview_followup",
        "PIVOT",
        "0.333",
    );
    for provider in ["mail.greenhouse.io", "jobs.ashbyhq.com", "gmail.com"] {
        let shared = spelling.replace("example-shop.com", provider);
        check_review(
            &[(MAIL, &shared), step],
            "interview_followup",
            "WATCH",
            "0.667",
        );
    }
    // An explicit name wins.
    let explicit = spelling.replace(
        r#""sender_domain":"acme-labs.com""#,
        r#""sender_domain":"acme-labs.com","company":"Example Tools""#,
    );
    check_review(
        &[(MAIL, &explicit), step],
        "interview_followup",
        "PIVOT",
        "0.0",
    );
}

fn scanned_followup(domain: &str, company: &str, status: &str, rate: &str) {
    let mail = format!(
        r#"{{"id":"m1","sender_domain":"{domain}","subject":"Interview","received":"2026-11-17T09:00:00Z"}}"#
    );
    let applications = format!(
        r#"{{"company":"Acme Labs","stage":"applied","tier":"target","at":"2026-08-01T09:00:00Z"}}
{{"company":"Acme Tools","stage":"applied","tier":"target","at":"2026-08-02T09:00:00Z"}}
{{"company":"HP","stage":"applied","tier":"target","at":"2026-08-03T09:00:00Z"}}
{{"company":"{company}","stage":"screen","tier":"target","at":"2026-11-18T09:00:00Z"}}"#
    );
    check_review(
        &[(MAIL, &mail), (STEPS, &applications)],
        "interview_followup",
        status,
        rate,
    );
}

#[test]
fn review_accepts_exact_short_employer_names() {
    scanned_followup("hp.com", "HP", "KEEP", "1.0");
    scanned_followup("hp.com", "Example Shop", "PIVOT", "0.0");
    // Two letters inside Acme do not establish a match. Use time alone.
    scanned_followup("ac.com", "Example Shop", "KEEP", "1.0");
}

#[test]
fn review_uses_time_alone_for_an_unknown_sender() {
    scanned_followup("mail.example-scheduler.com", "Acme Labs", "KEEP", "1.0");
}

#[test]
fn review_counts_an_unnamed_step_for_a_known_sender() {
    scanned_followup("hp.com", "", "KEEP", "1.0");
}

#[test]
fn review_accepts_either_matching_employer_but_no_other_step() {
    scanned_followup("mail.acme.co.uk", "Acme Tools", "KEEP", "1.0");
    scanned_followup("mail.acme.co.uk", "Acme Labs", "KEEP", "1.0");
    scanned_followup("mail.acme.co.uk", "Example Shop", "PIVOT", "0.0");
}

#[test]
fn review_matches_each_interview_to_its_company() {
    let inbox = r#"{"company":"Example Shop","received":"2026-11-17T09:00:00Z"}
{"company":"Example Tools","received":"2026-11-17T09:00:00Z"}
{"company":"Example Labs","received":"2026-11-17T09:00:00Z"}"#;
    let step = (
        STEPS,
        r#"{"company":" example  SHOP ","stage":"screen","tier":"target","at":"2026-11-18T09:00:00Z"}"#,
    );
    check_review(
        &[(MAIL, inbox), step],
        "interview_followup",
        "PIVOT",
        "0.333",
    );
    check_review(
        &[(MAIL, &inbox.replace("Tools", "Shop")), step],
        "interview_followup",
        "WATCH",
        "0.667",
    );
    check_review(
        &[
            (MAIL, inbox),
            (
                STEPS,
                r#"{"stage":"screen","tier":"target","at":"2026-11-18T09:00:00Z"}"#,
            ),
        ],
        "interview_followup",
        "KEEP",
        "1.0",
    );
}

#[test]
fn review_requires_two_comparable_promotion_scores() {
    let old = r#"{"metric":"promo_coverage","at":"2026-11-10T09:00:00Z","value":0.4}"#;
    let new = r#"{"metric":"promo_coverage","at":"2026-11-20T09:00:00Z","value":0.6}"#;
    for scores in [
        old.to_owned(),
        new.to_owned(),
        format!("{}\n{new}", old.replace("11-10", "10-10")),
    ] {
        check_review(
            &[("metrics.jsonl", &scores)],
            "gap_closure",
            "no-data",
            "None",
        );
    }
    check_review(
        &[("metrics.jsonl", &format!("{old}\n{new}"))],
        "gap_closure",
        "KEEP",
        "0.2",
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
        "\"score_separation\": null",
        "\"readiness\": 0.",
        // No question was asked a second time (#3188).
        "\"retention\": null",
        "\"practice_pass_rate\": 0.667",
        "\"promo_coverage\": 0.6",
        "\"gap_closure\": 0.05",
        "\"estimate_ratio\": 1.5",
        "\"evidence_freshness_days\": 1.7",
        "\"prep_score\": 0.725",
        "\"interview_followup\": 1.0",
        "\"watcher_cpu_ms\": 300.0",
        "\"suggestion_follow_rate\": 0.5",
        "\"plan_done_rate\": 0.5",
        "\"plan_done_rate\": \"WATCH\"",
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
    let rows = oracle::answer(
        "sealed-rows",
        serde_json::json!([oracle::start(&sealed, &["metrics", "weekly"]), false]),
        || weekly(&sealed, false, &Side::Python),
    );
    let native = weekly(&sealed, false, &Side::Native);
    assert_eq!(
        as_recorded(native.as_str().unwrap()),
        rows.as_str().unwrap()
    );
    assert!(rows.as_str().unwrap().contains("\"readiness\""));
}

/// Sharing on: the written file matches, and so does the second review
/// row Python's `write()` adds.
#[test]
fn the_written_file_matches_python() {
    strict(NOW);
    let on = home("weekly-write", &[SHARE_ON, PLAIN, ID], true);
    // Both hosts restore an empty review log before each run. Linux and
    // macOS each append one row for collect and one for write.
    plant(&on, "review.jsonl", "");
    same(&on, &["metrics", "weekly"], "metrics.weekly write");
    let expected = oracle::answer(
        "shared-rows",
        serde_json::json!([oracle::start(&on, &["metrics", "weekly"]), true]),
        || weekly(&on, true, &Side::Python),
    );
    let mut native = weekly(&on, true, &Side::Native);
    native[0] = as_recorded(native[0].as_str().unwrap()).into();
    assert_eq!(native, expected);
    assert_eq!(expected[1], 2);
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

/// The shared file holds numbers only, under five fixed keys.
#[test]
fn every_shared_metric_is_a_number() {
    strict(NOW);
    let on = home("weekly-numbers", &[SHARE_ON, PLAIN, ID], true);
    assert_eq!(
        observe(&on, &["metrics", "weekly"], &Side::Native).code,
        Some(0)
    );
    let file = on
        .home
        .join(".local/share/careerbrew/metrics/weekly-2026-W47.json");
    let shared: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    let keys: Vec<&String> = shared.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["machine_id", "metrics", "tool", "version", "week"]);
    let metrics = shared["metrics"].as_object().unwrap();
    assert!(!metrics.is_empty());
    for (name, value) in metrics {
        assert!(value.is_number(), "{name}: {value}");
    }
}

#[test]
fn an_invalid_shared_payload_cannot_replace_an_export() {
    use careerbrew_cli::steps::rust28e3::write_private_export;
    use serde_json::json;

    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("records");
    std::fs::create_dir(&root).unwrap();
    let parent = scratch.path().join("shared");
    std::fs::create_dir(&parent).unwrap();
    let name = "weekly-2026-W47.json";
    let file = parent.join(name);
    let valid = json!({
        "tool": "careerbrew",
        "version": "0",
        "week": "2026-W47",
        "machine_id": "synthetic",
        "metrics": {"evidence_items": 1},
    });
    write_private_export(&parent, name, &root, &valid.to_string()).unwrap();
    let original = std::fs::read(&file).unwrap();
    let mut text_metric = valid.clone();
    text_metric["metrics"]["evidence_items"] = json!("synthetic text");
    let mut missing_key = valid;
    missing_key.as_object_mut().unwrap().remove("week");

    for (payload, reason) in [
        (text_metric, "weekly metrics must contain only numbers"),
        (
            missing_key,
            "weekly metrics keys must match the export schema",
        ),
    ] {
        let error = write_private_export(&parent, name, &root, &payload.to_string()).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(error.to_string(), reason);
        assert_eq!(std::fs::read(&file).unwrap(), original);
    }
}

/// A replace that fails keeps what was there and leaves no temporary file.
#[test]
fn a_failed_replace_keeps_the_entry_and_cleans_the_temporary_file() {
    strict(NOW);
    let on = home("weekly-blocked", &[SHARE_ON, PLAIN, ID], true);
    let dir = on.home.join("out");
    let blocked = dir.join("weekly-2026-W47.json");
    std::fs::create_dir_all(&blocked).unwrap();
    std::fs::write(blocked.join("kept"), "synthetic original").unwrap();
    let mut cmd = std::process::Command::new(BIN);
    base(&mut cmd, &on);
    let ran = cmd
        .env("CAREERBREW_METRICS_DIR", &dir)
        .args(["metrics", "weekly"])
        .output()
        .unwrap();
    assert_eq!(ran.status.code(), Some(2), "{ran:?}");
    let entries: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(entries, ["weekly-2026-W47.json"]);
    assert_eq!(
        std::fs::read_to_string(blocked.join("kept")).unwrap(),
        "synthetic original"
    );
}

/// Python refuses only a folder whose files it would encrypt, so `plugins/`
/// and `out/` inside the data folder take the file.
#[test]
fn metrics_weekly_writes_into_the_plaintext_folders_of_the_data_folder() {
    strict(NOW);
    for (id, folder) in [("weekly-plugins", "plugins"), ("weekly-out", "out")] {
        let mut on = home(id, &[SHARE_ON, PLAIN, ID], true);
        let dir = on.data.join(folder).join("metrics");
        with_env(&mut on, "CAREERBREW_METRICS_DIR", dir.to_str().unwrap());
        same(&on, &["metrics", "weekly"], folder);
        assert_eq!(
            observe(&on, &["metrics", "weekly"], &Side::Native).code,
            Some(0)
        );
        let file = on.data.join(folder).join("metrics/weekly-2026-W47.json");
        let mode = std::os::unix::fs::PermissionsExt::mode(&file.metadata().unwrap().permissions());
        assert_eq!(mode & 0o777, 0o600, "{folder}");
    }
}

/// Inputs that once went to Python, compared with it (#1838).
#[test]
fn metrics_weekly_answers_what_went_to_python() {
    strict(NOW);
    let cases: &[(&'static str, (&'static str, &'static str))] = &[
        (
            "weekly-strategy",
            (
                "jobs/strategy.json",
                "{\"tiers\": {\"dream\": [{\"company\": \"Example Shop\"}]}}\n",
            ),
        ),
        ("weekly-gap", ("tutor/gap-items.yaml", "items: []\n")),
        (
            "weekly-non-ascii",
            (
                "jobs/applications.jsonl",
                "{\"company\": \"Stra\\u00dfe Caf\\u00e9 GmbH\", \"tier\": \"practice\", \"stage\": \"screen\", \"at\": \"2026-11-05T10:00:00+00:00\", \"origin\": \"user\"}\n",
            ),
        ),
        ("weekly-term", ("sensitive-terms.txt", "nothing\n")),
        // A naive stamp Python compares with the aware clock (TypeError):
        // both sides leave the review metric out.
        (
            "weekly-naive",
            (
                "tutor/card-reviews.jsonl",
                "{\"card\": \"c1\", \"rating\": \"good\", \"at\": \"2026-11-16T08:00:00\"}\n",
            ),
        ),
    ];
    for (id, extra) in cases {
        let home = bare_home(id, &[SETTINGS, PLAIN, ID, *extra]);
        same(&home, &["metrics", "weekly"], id);
    }
}

/// A file the app never writes stops the run before the first write.
#[test]
fn metrics_weekly_refuses_a_damaged_home() {
    strict(NOW);
    let cases: &[(&'static str, (&'static str, &'static str))] = &[
        // A bool metric value: Python counts it as a number.
        (
            "weekly-bool",
            (
                "metrics.jsonl",
                "{\"metric\": \"promo_coverage\", \"value\": true, \"at\": \"2026-11-19T10:00:00+00:00\"}\n",
            ),
        ),
        // A machine id file with no id.
        ("weekly-no-id", ("metrics-share.json", "{}\n")),
    ];
    for (id, extra) in cases {
        let mut head = vec![SETTINGS, PLAIN];
        if extra.0 != ID.0 {
            head.push(ID);
        }
        head.push(*extra);
        let home = bare_home(id, &head);
        let native = observe(&home, &["metrics", "weekly"], &Side::Native);
        assert_eq!(native.code, Some(1), "{id}");
        assert!(
            native.stdout.starts_with("error: The weekly metrics"),
            "{id}: {}",
            native.stdout
        );
        assert!(
            !home.data.join("review.jsonl").exists(),
            "{id}: a refusal wrote a review row"
        );
    }
}

/// Issue 875: `Acme` and `acme` are one company, as in
/// `strategy.company_key`. One loop that reached onsite, so the practice
/// pass rate is 1.0 on both sides (the raw name gave 2 loops and 0.5).
const SPELLINGS: (&str, &str) = (
    "jobs/applications.jsonl",
    concat!(
        "{\"company\": \"Acme\", \"tier\": \"practice\", \"stage\": \"onsite\", \"at\": \"2026-11-12T10:00:00+00:00\", \"origin\": \"user\"}\n",
        "{\"company\": \"acme\", \"tier\": \"practice\", \"stage\": \"screen\", \"at\": \"2026-11-05T10:00:00+00:00\", \"origin\": \"user\"}\n",
    ),
);

#[test]
fn two_spellings_of_a_company_are_one_loop() {
    strict(NOW);
    let home = bare_home("weekly-spellings", &[SETTINGS, PLAIN, ID, SPELLINGS]);
    same(
        &home,
        &["metrics", "weekly"],
        "metrics.weekly two spellings",
    );
    let native = observe(&home, &["metrics", "weekly"], &Side::Native);
    assert_eq!(native.code, Some(0));
    let row = plain_text(&home, "review.jsonl");
    assert!(row.contains("\"practice_pass_rate\": 1.0"), "{row}");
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

#[test]
fn weekly_metrics_export_keeps_its_file_private_and_replaces_a_hard_link() {
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    strict(NOW);
    let h = home("weekly-safe-write", &[SHARE_ON, PLAIN, ID], true);
    let original = h.data.join("work/original.json");
    fs::create_dir_all(original.parent().unwrap()).unwrap();
    fs::write(&original, "synthetic original").unwrap();
    let dir = h.home.join("export");
    fs::create_dir(&dir).unwrap();
    let output = dir.join("weekly-2026-W47.json");
    fs::hard_link(&original, &output).unwrap();

    let mut cmd = Command::new("/bin/sh");
    base(&mut cmd, &h);
    let run = cmd
        .args([
            "-c",
            "umask 022; exec \"$@\"",
            "sh",
            BIN,
            "metrics",
            "weekly",
        ])
        .env("CAREERBREW_METRICS_DIR", &dir)
        .output()
        .unwrap();
    assert!(run.status.success(), "{run:?}");
    assert_eq!(fs::read_to_string(original).unwrap(), "synthetic original");
    assert_eq!(
        fs::metadata(&output).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let payload: serde_json::Value = serde_json::from_slice(&fs::read(output).unwrap()).unwrap();
    assert!(payload["metrics"].is_object());
}

#[cfg(target_os = "linux")]
#[test]
fn weekly_export_refuses_links_changed_during_the_writers_collection() {
    use careerbrew_vault::lock::{acquire_exact, lock_path};
    use std::{
        fs,
        os::unix::fs::symlink,
        process::{Command, Stdio},
    };

    strict(NOW);
    for parent in [true, false] {
        let h = home("weekly-link-change", &[SHARE_ON, PLAIN, ID], true);
        let protected = h.data.join("work");
        fs::create_dir_all(&protected).unwrap();
        let original = protected.join("existing.json");
        fs::write(&original, "synthetic original").unwrap();
        let before = data_tree(&protected);
        let external = h.home.join("external");
        fs::create_dir(&external).unwrap();
        let link = h.home.join("export");
        symlink(&external, &link).unwrap();
        let output = external.join("weekly-2026-W47.json");

        // The CLI and the writer each append one review. Keep the first
        // open file locked while giving the second append its own lock.
        let review = h.data.join("review.jsonl");
        let path = lock_path(&review);
        let first = acquire_exact(&path).unwrap();
        let mut cmd = Command::new(BIN);
        base(&mut cmd, &h);
        let child = cmd
            .args(["metrics", "weekly"])
            .env("CAREERBREW_METRICS_DIR", &link)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        assert!(waiting_on_lock(&child, &path));
        fs::rename(&path, h.data.join("first.lock")).unwrap();
        let second = acquire_exact(&path).unwrap();
        drop(first);
        assert!(waiting_on_lock(&child, &path));
        assert_eq!(fs::read_to_string(&review).unwrap().lines().count(), 1);
        if parent {
            fs::remove_file(&link).unwrap();
            symlink(&protected, &link).unwrap();
        } else {
            symlink(&original, &output).unwrap();
        }
        let before_export = data_tree(&external);
        drop(second);
        let result = child.wait_with_output().unwrap();
        assert_eq!(result.status.code(), Some(2), "{result:?}");
        assert!(
            result
                .stdout
                .starts_with(b"error: could not write weekly metrics"),
            "{result:?}"
        );
        assert_eq!(fs::read_to_string(review).unwrap().lines().count(), 2);
        assert_eq!(data_tree(&protected), before);
        assert_eq!(data_tree(&external), before_export);
        if !parent {
            assert!(output.is_symlink());
        }
    }
}

#[test]
fn weekly_metrics_declines_protected_and_linked_destinations_before_writing() {
    use std::{fs, os::unix::fs::symlink, process::Command};

    strict(NOW);
    let h = home("weekly-protected-output", &[SHARE_ON, PLAIN, ID], true);
    let protected = h.data.join("work");
    fs::create_dir_all(&protected).unwrap();
    let original = protected.join("original.json");
    fs::write(&original, "synthetic original").unwrap();
    let parent_link = h.home.join("linked-parent");
    symlink(&protected, &parent_link).unwrap();
    let external = h.home.join("external");
    fs::create_dir(&external).unwrap();
    let output_link = external.join("weekly-2026-W47.json");
    symlink(&original, &output_link).unwrap();
    let existing_file = h.home.join("existing-file");
    fs::write(&existing_file, "synthetic file").unwrap();
    let review = h.data.join("review.jsonl");
    let before = fs::read(&review).ok();

    for dir in [
        protected.join("new"),
        parent_link.join("new"),
        existing_file.clone(),
    ] {
        let mut cmd = Command::new(BIN);
        base(&mut cmd, &h);
        let run = cmd
            .args(["metrics", "weekly"])
            .env("CAREERBREW_METRICS_DIR", &dir)
            .output()
            .unwrap();
        assert_eq!(run.status.code(), Some(1), "{dir:?}: {run:?}");
        assert!(
            run.stdout.starts_with(b"error: The weekly metrics"),
            "{dir:?}"
        );
        assert_eq!(fs::read(&review).ok(), before);
        assert_eq!(fs::read_to_string(&original).unwrap(), "synthetic original");
        assert!(!protected.join("new").exists());
        assert!(output_link.is_symlink());
        assert_eq!(
            fs::read_to_string(&existing_file).unwrap(),
            "synthetic file"
        );
    }
    // A link to a record is refused with Python's words, and stays.
    let mut cmd = Command::new(BIN);
    base(&mut cmd, &h);
    let run = cmd
        .args(["metrics", "weekly"])
        .env("CAREERBREW_METRICS_DIR", &external)
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(2), "{run:?}");
    assert!(
        run.stdout
            .starts_with(b"error: metrics output cannot be in a protected data root"),
        "{run:?}"
    );
    assert!(output_link.is_symlink());
    assert_eq!(fs::read_to_string(&original).unwrap(), "synthetic original");
    // The CLI collects once before calling the writer. A refused link must
    // prevent the writer's own collection and its extra saved review.
    let rows = fs::read_to_string(&review).unwrap();
    let row: serde_json::Value = serde_json::from_str(&rows).unwrap();
    assert!(row["values"].is_object());
    assert_eq!(fs::read_dir(&external).unwrap().count(), 1);

    fs::remove_file(&output_link).unwrap();
    let allowed = cmd.output().unwrap();
    assert!(allowed.status.success(), "{allowed:?}");
    assert_eq!(fs::read_to_string(review).unwrap().lines().count(), 3);
    assert!(output_link.is_file());
}

#[cfg(target_os = "linux")]
#[test]
fn weekly_checks_and_collects_in_one_log_pass() {
    activity_child(&["metrics", "weekly", "--dry-run"]);
    strict(NOW);
    let h = home("weekly-empty", &[SETTINGS, PLAIN, ID], false);
    let output = activity_reads(&h, &(old_polls() + LOG), 1);
    assert!(output.contains("\"sessions\": 2"), "{output}");
}
