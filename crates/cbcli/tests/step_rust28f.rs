//! rust-28f native handlers: parity with the Python CLI in synthetic homes
//! for "jobs.search-start", "jobs.hours", "jobs.metric", "jobs.week" and
//! "jobs.plan" (the US-116 job search measure).
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;

use common::*;
use oracle::{assert_same, compare_live, prepare_setup};
use terminal::observe_typed;

/// One clock for every test in this binary (the variable is process-wide).
const NOW: &str = "2026-11-30T10:00:00";
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");

const SETTINGS: (&str, &str) = (
    "jobs/search.json",
    "{\"started\": \"2026-10-05\", \"baseline_hours\": 234, \"baseline_weeks\": 39.0, \"cap_hours_week\": 8.0, \"hours_per_week\": 6.0}",
);

const HOURS: (&str, &str) = (
    "jobs/search-hours.jsonl",
    "{\"day\": \"2026-10-06\", \"hours\": 3.5, \"kind\": \"apply\", \"at\": \"2026-10-06T10:00:00+00:00\"}\n\
     {\"day\": \"2026-10-14\", \"hours\": 9.25, \"kind\": \"prep\", \"at\": \"2026-10-14T10:00:00+00:00\"}\n\
     {\"day\": \"2026-10-21\", \"hours\": 8.5, \"kind\": \"prep\", \"at\": \"2026-10-21T10:00:00+00:00\"}\n\
     {\"day\": \"2026-11-27\", \"hours\": 1.33, \"kind\": \"research\", \"at\": \"2026-11-27T10:00:00+00:00\"}\n\
     {\"day\": \"2026-02-30\", \"hours\": 2, \"kind\": \"other\"}\n\
     {\"day\": null, \"hours\": 1}\n\
     {\"day\": \"2026-12-25\", \"hours\": 4}\n",
);

const APPS: (&str, &str) = (
    "jobs/applications.jsonl",
    "{\"company\": \"Synthetic Co\", \"tier\": \"practice\", \"stage\": \"applied\", \"at\": \"2026-10-07T09:00:00+00:00\"}\n\
     {\"company\": \"synthetic co\", \"tier\": \"practice\", \"stage\": \"screen\", \"at\": \"2026-10-20T09:00:00+00:00\"}\n\
     {\"company\": \"Example Org\", \"tier\": \"target\", \"stage\": \"applied\", \"at\": \"2026-10-08T09:00:00Z\"}\n\
     {\"company\": \"Example Org\", \"tier\": \"target\", \"stage\": \"rejected\", \"at\": \"2026-10-30T09:00:00\"}\n\
     {\"company\": \"Old Corp\", \"tier\": \"dream\", \"stage\": \"onsite\", \"at\": \"2026-09-01T09:00:00+00:00\"}\n\
     {\"company\": \"\", \"stage\": \"applied\", \"at\": \"2026-10-09T09:00:00+00:00\"}\n\
     {\"company\": \"a\", \"stage\": \"offer\", \"at\": \"2026-12-01T00:00:00Z\"}\n\
     {\"company\": \"No Date\", \"stage\": \"applied\"}\n",
);

const OFFER: (&str, &str) = (
    "jobs/applications.jsonl",
    "{\"company\": \"Synthetic Co\", \"tier\": \"practice\", \"stage\": \"applied\", \"at\": \"2026-10-07T09:00:00+00:00\"}\n\
     {\"company\": \"Synthetic Co\", \"tier\": \"practice\", \"stage\": \"offer\", \"at\": \"2026-11-10T09:00:00+00:00\"}\n",
);

const METRICS: &[&str] = &[
    "hours-per-offer",
    "weeks-to-offer",
    "hours-total",
    "hours-week",
    "applied-to-screen",
    "screen-to-onsite",
    "onsite-to-offer",
    "drill-score",
    "card-retention",
];

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

// Intentional difference #3344. Python treated the gap before December 7
// as the last week. Restore just that blocker for the recorded page hashes.
fn before_gap(mut text: String) -> String {
    let html = text.contains("<li>Pivot line crossed: past-target-hours");
    let (start, end, separator) = if html {
        ("<li>", "</li>", "")
    } else {
        ("{", "}", ",\n  ")
    };
    let at = text.find("Pivot line crossed: past-target-hours").unwrap();
    let from = text[..at].rfind(start).unwrap();
    let to = at + text[at..].find(end).unwrap() + end.len();
    let blocker = text[from..to]
        .replace("past-target-hours", "past-target")
        .replace("over 19.5 h", "past week 3")
        .replace("hours target is missed", "target is missed");
    text.insert_str(from, &format!("{blocker}{separator}"));
    text.replace("Blockers (3)", "Blockers (4)")
        .replace(
            "Blockers <span class=\"count\">(3)",
            "Blockers <span class=\"count\">(4)",
        )
        .replace("<b>3</b>lines crossed", "<b>4</b>lines crossed")
        .replace("\"lines_crossed\": 3", "\"lines_crossed\": 4")
}

fn same(home: &Home, args: &[&str], label: &str) {
    if label == "saved plan week json" && !oracle::recording() {
        let mut case = oracle::replay_case(home, args, label);
        let got = observe(home, args, &Side::Native);
        let expected = &mut case["python"];
        let mut week: serde_json::Value =
            serde_json::from_str(expected["stdout"].as_str().unwrap()).unwrap();
        let target = week["lines"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|line| line["id"] == "past-target")
            .unwrap();
        target["from_week"] = 11.into();
        target["tripped"] = false.into();
        // Intentional difference #3344. The same seven-week gap pauses the 2x clock.
        let pivot = week["lines"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|line| line["id"] == "past-pivot")
            .unwrap();
        pivot["from_week"] = 27.into();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&got.stdout).unwrap(),
            week
        );
        expected["stdout"] = got.stdout.clone().into();
        let event = &mut expected["events"][0];
        *event = event
            .as_str()
            .unwrap()
            .replace("lines\": 4;", "lines\": 3;")
            .into();
        oracle::compare(&case, &got, true, label);
        return;
    }
    // Intentional difference #1317. Compare the recorded page hashes after
    // restoring just the old hour labels on these zero- or one-offer pages.
    if args == ["jobs", "week"] && !oracle::recording() {
        let mut case = oracle::replay_case(home, args, label);
        let mut direct = observe(home, args, &Side::Native);
        if label == "saved plan week page" {
            direct.stdout = direct.stdout.replace("3 blocker(s)", "4 blocker(s)");
            for event in &mut direct.events {
                *event = event
                    .replace("lines\": 3;", "lines\": 4;")
                    .replace("blockers\": 3;", "blockers\": 4;");
            }
        }
        if label == "week step lines" {
            let stdout = &mut case["python"]["stdout"];
            *stdout = stdout
                .as_str()
                .unwrap()
                .strip_prefix("hours-per-offer    22.58 (baseline 234, target 78, pivot 117)\n")
                .unwrap()
                .into();
        }
        for line in &mut direct.files {
            let (path, _) = line.split_once(' ').unwrap();
            if !path.starts_with("out/reports/job-search-week-")
                && !path.starts_with("out/reports/latest.")
            {
                continue;
            }
            let text = std::fs::read_to_string(home.data.join(path)).unwrap();
            let text = if label == "saved plan week page" {
                before_gap(text)
            } else {
                text
            };
            // #769: a missing practice value was a zero on the recorded page.
            let text = text
                // Intentional difference #3343: Python printed zero for empty steps.
                .replace("applied to screen –", "applied to screen 0%")
                .replace("screen to onsite –", "screen to onsite 0%")
                .replace("onsite to offer –", "onsite to offer 0%")
                .replace("to screen \\u2013", "to screen 0%")
                .replace("to onsite \\u2013", "to onsite 0%")
                .replace("to offer \\u2013", "to offer 0%")
                .replace(
                    "drill score no data yet (14 days)",
                    "drill score 0% (14 days)",
                )
                .replace(
                    "card retention no data yet (30 days)",
                    "card retention 0% (30 days)",
                );
            let legacy = portable(text, &home.aliases)
                .replace("Hours per offer: 0.0 (", "Hours so far: 0 (")
                .replace("Hours per offer: ", "Hours so far: ")
                .replace(
                    " for the whole earlier search, target",
                    " per offer, target",
                )
                .replace(" for the whole search, target", " per offer, target")
                .replace(" for the whole [REDACTED], target", " per offer, target")
                .replace("hours logged ", "hours per offer ")
                .replace("[REDACTED] logged ", "[REDACTED] per offer ");
            *line = file_line(path, legacy.as_bytes());
        }
        oracle::compare(&case, &direct, true, label);
        return;
    }
    assert_same(home, args, true, label);
}

fn refused(home: &Home, args: &[&str], label: &str) {
    assert!(!assert_same(home, args, false, label), "{label}: served");
}

fn every_metric(h: &Home, label: &str) {
    for &name in METRICS {
        let text = ["jobs", "metric", name];
        let json = ["jobs", "metric", name, "--json"];
        if !matches!(
            name,
            "drill-score"
                | "card-retention"
                | "applied-to-screen"
                | "screen-to-onsite"
                | "onsite-to-offer"
        ) {
            same(h, &text, label);
            same(h, &json, label);
            continue;
        }
        // #769 and #3343: Keep all recorded fields and events. Only the empty value differs.
        let mut plain = oracle::replay_case(h, &text, label);
        let mut structured = oracle::replay_case(h, &json, label);
        let saved = structured["python"]["stdout"].as_str().unwrap();
        let row: serde_json::Value = serde_json::from_str(saved).unwrap();
        if row["comparison"]["samples"] == 0 {
            let old = plain["python"]["stdout"].as_str().unwrap();
            plain["python"]["stdout"] = old.replace("\n0\n", "\nno data yet\n").into();
            structured["python"]["stdout"] =
                saved.replace("\"value\": 0.0", "\"value\": null").into();
        }
        oracle::compare(&plain, &observe(h, &text, &Side::Native), true, label);
        oracle::compare(&structured, &observe(h, &json, &Side::Native), true, label);
    }
}

#[test]
fn jobs_search_points_to_both_commands_on_stderr() {
    strict(NOW);
    let home = home("jobs-search-hint", &[]);
    let args = ["jobs", "search"];
    same(&home, &args, "US-116 search hint");
    let expected = oracle::answer("jobs/search/stderr", oracle::start(&home, &args), || {
        let out = python(&home, &args).output().unwrap();
        serde_json::json!(String::from_utf8(out.stderr).unwrap())
    });
    let mut cmd = std::process::Command::new(BIN);
    base(&mut cmd, &home);
    let out = cmd.args(args).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        expected.as_str().unwrap()
    );
    assert!(out.stdout.is_empty());
}

#[test]
fn search_start_matches_python() {
    strict(NOW);
    let h = home("rust28f-start", &[ZONE, PLAIN]);
    same(&h, &["jobs", "search-start"], "search-start default");
    same(
        &h,
        &["jobs", "search-start", "--baseline-funnel", "40, 10,4,1"],
        "search-start with a baseline funnel",
    );
    let saved = home(
        "rust28f-start-funnel",
        &[
            ZONE,
            PLAIN,
            (
                "jobs/search.json",
                "{\"started\": \"2026-10-05\", \"baseline_funnel\": {\"applied\": 40, \"screen\": 10, \"onsite\": 4, \"offer\": 1}}",
            ),
            APPS,
        ],
    );
    let odd = home(
        "rust28f-odd-funnel",
        &[
            ZONE,
            PLAIN,
            (
                "jobs/search.json",
                "{\"started\": \"2026-10-05\", \"baseline_funnel\": {}}",
            ),
            APPS,
        ],
    );
    every_metric(&odd, "a saved funnel with no counts");
    same(&odd, &["jobs", "week", "--json"], "odd funnel week");
    every_metric(&saved, "saved funnel");
    same(&saved, &["jobs", "week", "--json"], "saved funnel week");
    same(
        &saved,
        &["jobs", "search-start", "--hours-per-week", "5"],
        "search-start keeps the funnel",
    );
    let rising = ["jobs", "search-start", "--baseline-funnel", "1,2,3,4"];
    same(&h, &rising, "a rising funnel");
    same(
        &h,
        &[
            "jobs",
            "search-start",
            "--date",
            "2026-11-02",
            "--baseline-hours",
            "200",
            "--baseline-weeks",
            "30.5",
            "--hours-per-week",
            "5",
        ],
        "search-start all",
    );
    let set = home("rust28f-start-set", &[ZONE, PLAIN, SETTINGS]);
    same(
        &set,
        &["jobs", "search-start", "--date", "2026-11-16"],
        "search-start keeps the baseline",
    );
    // Issue 827: a baseline change alone keeps the start.
    same(
        &set,
        &["jobs", "search-start", "--baseline-hours", "300"],
        "search-start keeps the start",
    );
    same(
        &h,
        &["jobs", "search-start", "--date", "2026-02-30"],
        "search-start bad date",
    );
    same(
        &h,
        &["jobs", "search-start", "--date", "2026-12-01"],
        "future search start",
    );
    same(
        &h,
        &["jobs", "search-start", "--hours-per-week", "10"],
        "search-start raises the cap for a longer weekly pace",
    );
    same(
        &h,
        &["jobs", "search-start", "--hours-per-week", "169"],
        "search-start refuses more hours than a week contains",
    );
    same(
        &h,
        &["jobs", "search-start", "--baseline-hours", "1e2"],
        "search-start odd number",
    );
}

#[test]
fn hours_matches_python() {
    strict(NOW);
    let h = home("rust28f-hours", &[ZONE, PLAIN, HOURS]);
    same(&h, &["jobs", "hours", "2"], "hours default");
    same(
        &h,
        &[
            "jobs",
            "hours",
            "1.257",
            "--kind",
            "apply",
            "--date",
            "2026-11-20",
        ],
        "hours kind and date",
    );
    let fresh = home("rust28f-hours-fresh", &[ZONE, PLAIN]);
    same(
        &fresh,
        &["jobs", "hours", "0.5", "--kind", "interview"],
        "hours fresh",
    );
    same(&h, &["jobs", "hours", "17"], "hours over the range");
    // Issue 767: a day before a set start prints a note.
    let set = home("rust28f-hours-set", &[ZONE, PLAIN, SETTINGS]);
    same(
        &set,
        &["jobs", "hours", "1", "--date", "2026-10-05"],
        "hours on the start day",
    );
    same(
        &set,
        &["jobs", "hours", "1", "--date", "2026-10-04"],
        "hours before the start",
    );
    same(&h, &["jobs", "hours", "abc"], "hours not a number");
    same(
        &h,
        &["jobs", "hours", "1", "--date", "2026-13-01"],
        "hours bad date",
    );
    same(
        &h,
        &["jobs", "hours", "1", "--date", "20261120"],
        "hours compact date",
    );
    same(
        &h,
        &["jobs", "search-start", "--date", "20261005"],
        "search-start compact date",
    );
    same(
        &h,
        &["jobs", "search-start", "--baseline-funnel", "9,4,2,x"],
        "search-start funnel not a number",
    );
    same(
        &h,
        &["jobs", "search-start", "--baseline-funnel", "1,2,3,4"],
        "search-start funnel order",
    );
}

#[test]
fn metric_and_week_match_python() {
    strict(NOW);
    let h = home("rust28f-week", &[ZONE, PLAIN, SETTINGS, HOURS, APPS]);
    every_metric(&h, "metric funnel");
    same(&h, &["jobs", "week", "--json"], "week json funnel");
    same(&h, &["jobs", "week"], "week run page");
    same(
        &h,
        &["jobs", "week"],
        "a second week page in the same second",
    );
    let off = home(
        "rust28f-week-off",
        &[
            PLAIN,
            SETTINGS,
            HOURS,
            APPS,
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
        ],
    );
    same(&off, &["jobs", "week"], "week step lines");
    let offer = home("rust28f-offer", &[ZONE, PLAIN, SETTINGS, HOURS, OFFER]);
    every_metric(&offer, "metric offer");
    same(&offer, &["jobs", "week", "--json"], "week json offer");
    let empty = home("rust28f-empty", &[ZONE, PLAIN]);
    every_metric(&empty, "metric empty");
    same(&empty, &["jobs", "week", "--json"], "week json empty");
    let unset = home("rust28f-unset", &[ZONE, PLAIN, HOURS]);
    same(&unset, &["jobs", "week", "--json"], "week json unset start");
    same(&unset, &["jobs", "week"], "week page unset start");
    same(&offer, &["jobs", "week"], "week page offer");
    same(&empty, &["jobs", "week"], "week page empty");
    same(
        &unset,
        &["jobs", "metric", "hours-total"],
        "metric unset start",
    );
}

#[test]
fn a_pace_over_the_weekly_cap_matches_python() {
    strict(NOW);
    let h = home(
        "rust28f-pace",
        &[
            ZONE,
            PLAIN,
            HOURS,
            (
                "jobs/search.json",
                "{\"started\": \"2026-10-05\", \"hours_per_week\": 10, \"cap_hours_week\": 8}",
            ),
        ],
    );
    same(
        &h,
        &["jobs", "metric", "hours-week", "--json"],
        "metric pace",
    );
    same(&h, &["jobs", "week", "--json"], "week json pace");
    same(&h, &["jobs", "week"], "week page pace");
}

#[test]
fn long_searches_cross_the_pivot_lines() {
    strict(NOW);
    let h = home(
        "rust28f-long",
        &[
            ZONE,
            PLAIN,
            (
                "jobs/search.json",
                "{\"started\": \"2026-03-02\", \"baseline_hours\": 100, \"baseline_weeks\": 20}",
            ),
            (
                "jobs/search-hours.jsonl",
                "{\"day\": \"2026-03-03\", \"hours\": 15}\n{\"day\": \"2026-03-04\", \"hours\": 15}\n{\"day\": \"2026-03-05\", \"hours\": 15}\n{\"day\": \"2026-03-06\", \"hours\": 15}\n{\"day\": \"2026-04-03\", \"hours\": 10.125}\n",
            ),
        ],
    );
    same(&h, &["jobs", "week", "--json"], "week json long");
    same(&h, &["jobs", "week"], "week page with blockers");
    every_metric(&h, "metric long");
}

#[test]
fn plan_matches_python() {
    strict(NOW);
    let h = home("rust28f-plan", &[ZONE, PLAIN, SETTINGS]);
    same(&h, &["jobs", "plan", "--json"], "plan json set");
    same(
        &h,
        &["jobs", "plan", "--json", "--start", "2026-11-23"],
        "plan json restart",
    );
    same(
        &h,
        &["jobs", "plan", "--json", "--start", "2026-12-07"],
        "future plan start",
    );
    same(&h, &["jobs", "plan"], "plan run page");
    same(
        &h,
        &["jobs", "plan", "--start", "2026-11-23"],
        "plan page restart",
    );
    same(
        &h,
        &["jobs", "plan", "--json", "--start", "nope"],
        "plan bad start",
    );
    let fresh = home("rust28f-plan-fresh", &[ZONE, PLAIN]);
    // Issue 764: with no start the plan is a preview that saves nothing.
    same(
        &fresh,
        &["jobs", "plan", "--json"],
        "plan json fresh preview",
    );
    same(&fresh, &["jobs", "plan"], "plan page fresh preview");
    let off = home(
        "rust28f-plan-off",
        &[
            PLAIN,
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
        ],
    );
    same(&off, &["jobs", "plan"], "plan preview step lines");
    same(
        &off,
        &["jobs", "plan", "--start", "2026-11-30"],
        "plan step lines",
    );
    same(
        &fresh,
        &["jobs", "plan", "--json", "--start", "2026-11-30"],
        "plan json fresh start",
    );
    let tight = home(
        "rust28f-plan-cap",
        &[
            ZONE,
            PLAIN,
            (
                "jobs/search.json",
                "{\"started\": \"2026-11-02\", \"cap_hours_week\": 5}",
            ),
        ],
    );
    same(&tight, &["jobs", "plan", "--json"], "plan over the cap");
}

/// Drills, cards, exercises and lessons add hours, scores and recall.
const DRILLS: (&str, &str) = (
    "tutor/attempts.jsonl",
    "{\"at\": \"2026-11-25T09:00:00+00:00\", \"score\": 0.2, \"seconds\": 1800}\n\
     {\"at\": \"2026-11-28T09:00:00Z\", \"score\": 0.5, \"seconds\": 600}\n\
     {\"at\": \"2026-11-01T09:00:00\", \"score\": 1, \"seconds\": 20000}\n\
     {\"at\": \"2026-10-12T09:00:00+00:00\", \"score\": 0.9, \"seconds\": 450.5}\n\
     {\"at\": \"2026-11-29T09:00:00+00:00\"}\n\
     {\"score\": 0.8, \"seconds\": 60}\n",
);
const DECK: (&str, &str) = (
    "tutor/decks/synthetic.yaml",
    "cards:\n- id: syn-1\n  question: What is a synthetic canary?\n  answer: A made-up value.\n",
);
const REVIEWS: (&str, &str) = (
    "tutor/card-reviews.jsonl",
    "{\"card\": \"syn-1\", \"at\": \"2026-11-20T09:00:00+00:00\", \"rating\": \"good\", \"seconds\": 40}\n\
     {\"card\": \"syn-1\", \"at\": \"2026-11-22T09:00:00+00:00\", \"rating\": \"again\", \"seconds\": 75}\n\
     {\"card\": \"gone\", \"at\": \"2026-11-22T09:00:00+00:00\", \"rating\": \"again\", \"seconds\": 30}\n\
     {\"card\": \"syn-1\", \"at\": \"2026-10-09T09:00:00+00:00\", \"rating\": \"hard\"}\n",
);
const EXERCISES: (&str, &str) = (
    "tutor/exercise-attempts.jsonl",
    "{\"exercise\": \"two-sum\", \"at\": \"2026-11-27T09:00:00+00:00\", \"seconds\": 900}\n",
);
const LESSONS: (&str, &str) = (
    "teach/steps.jsonl",
    "{\"kind\": \"lesson\", \"at\": \"2026-11-26T09:00:00+00:00\", \"seconds\": 1200}\n\
     {\"kind\": \"card\", \"at\": \"2026-11-26T09:00:00+00:00\", \"seconds\": 1200}\n",
);

fn check_practice_page(h: &Home, drill: &str, cards: &str) {
    let out = observe(h, &["jobs", "week"], &Side::Native);
    assert_eq!(out.code, Some(0));
    for ext in ["html", "json"] {
        let page =
            std::fs::read_to_string(h.data.join(format!("out/reports/latest.{ext}"))).unwrap();
        assert!(page.contains(&format!(
            "Practice: drill score {drill} (14 days), card retention {cards} (30 days)"
        )));
    }
}

#[test]
fn week_page_distinguishes_zero_from_an_unreached_stage() {
    strict(NOW);
    let h = home("five-applications", &[ZONE, PLAIN]);
    let mut rows = String::new();
    for i in 1..=5 {
        let row = serde_json::json!({
            "company": format!("Example {i}"), "tier": "target",
            "stage": "applied", "at": "2026-11-30T09:00:00+00:00"
        });
        rows.push_str(&row.to_string());
        rows.push('\n');
    }
    std::fs::create_dir_all(h.data.join("jobs")).unwrap();
    std::fs::write(h.data.join("jobs/applications.jsonl"), rows).unwrap();
    // observe() restores the initial home and would discard these five rows.
    let out = observe_current(&h, &["jobs", "week"], &Side::Native);
    assert_eq!(out.code, Some(0));
    // Intentional Python difference (#3343): no percentage without samples.
    let page = std::fs::read_to_string(h.data.join("out/reports/latest.html")).unwrap();
    assert!(page.contains("Funnel: 5 applied, 0 screen, 0 onsite, 0 offer"));
    assert!(page.contains("applied to screen 0%, screen to onsite –, onsite to offer –"));
}

#[test]
fn empty_practice_has_no_score() {
    strict(NOW);
    let h = home("no-scores", &[ZONE, PLAIN]);
    check_practice_page(&h, "no data yet", "no data yet");
    // Intentional Python difference (#769): an empty sample is not a failed attempt.
    for name in ["drill-score", "card-retention"] {
        let text = observe(&h, &["jobs", "metric", name], &Side::Native);
        assert_eq!(text.code, Some(0));
        assert_eq!(text.stdout.lines().last(), Some("no data yet"));
        let out = observe(&h, &["jobs", "metric", name, "--json"], &Side::Native);
        assert_eq!(out.code, Some(0));
        let row: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
        assert_eq!(row.get("value"), Some(&serde_json::Value::Null));
        assert_eq!(row["comparison"]["samples"], 0);
    }
}

#[test]
fn a_measured_zero_is_still_numeric() {
    strict(NOW);
    let h = home(
        "zero-scores",
        &[
            ZONE,
            PLAIN,
            DECK,
            (
                "tutor/attempts.jsonl",
                r#"{"at":"2026-11-29T09:00:00","score":0}"#,
            ),
            (
                "tutor/card-reviews.jsonl",
                r#"{"at":"2026-11-29T09:00:00","card":"syn-1","rating":"again"}"#,
            ),
        ],
    );
    check_practice_page(&h, "0%", "0%");
    for name in ["drill-score", "card-retention"] {
        let out = observe(&h, &["jobs", "metric", name, "--json"], &Side::Native);
        let row: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
        assert_eq!(row["comparison"]["samples"], 1);
        assert_eq!(row["value"].as_f64(), Some(0.0));
    }
}

#[test]
fn practice_history_matches_python() {
    strict(NOW);
    let h = home(
        "rust28f-practice",
        &[
            ZONE, PLAIN, SETTINGS, HOURS, APPS, DRILLS, DECK, REVIEWS, EXERCISES, LESSONS,
        ],
    );
    every_metric(&h, "practice");
    same(&h, &["jobs", "week", "--json"], "practice week json");
    same(&h, &["jobs", "week"], "practice week page");
    let empty = home(
        "rust28f-practice-empty",
        &[
            ZONE,
            PLAIN,
            SETTINGS,
            ("tutor/attempts.jsonl", ""),
            ("teach/steps.jsonl", ""),
        ],
    );
    every_metric(&empty, "empty practice");
    same(&empty, &["jobs", "week", "--json"], "empty practice week");
}

const PLAN: (&str, &str) = (
    "out/reports/job-switch-2026-10-05.json",
    r#"{"version": 1, "weeks": [
        {"week": 2, "date": "2026-10-12", "hours": 6.5},
        {"week": 1, "date": "2026-10-05", "hours": 5},
        {"week": 3, "date": "2026-12-07", "hours": 8}]}"#,
);
const LIST_ONLY: (&str, &str) = (
    "out/reports/job-switch-2026-11-20.json",
    r#"{"version": 1, "companies": []}"#,
);
const HOURLESS: (&str, &str) = (
    "out/reports/job-switch-2026-10-05.json",
    r#"{"version": 1, "weeks": [{"week": 1, "date": "2026-10-05"}]}"#,
);

#[test]
fn saved_plan_target_matches_python() {
    strict(NOW);
    let borrowed = home(
        "rust28f-plan-target",
        &[ZONE, PLAIN, SETTINGS, HOURS, APPS, PLAN, LIST_ONLY],
    );
    every_metric(&borrowed, "saved plan");
    same(
        &borrowed,
        &["jobs", "week", "--json"],
        "saved plan week json",
    );
    same(&borrowed, &["jobs", "week"], "saved plan week page");
    let hourless = home(
        "rust28f-plan-hourless",
        &[ZONE, PLAIN, SETTINGS, HOURS, HOURLESS],
    );
    same(&hourless, &["jobs", "week", "--json"], "hourless plan week");
}

#[test]
fn damaged_practice_and_odd_rows_refuse() {
    strict(NOW);
    let damaged = home(
        "rust28f-practice-damaged",
        &[
            ZONE,
            PLAIN,
            SETTINGS,
            (
                "tutor/attempts.jsonl",
                "{\"at\": \"2026-11-28T09:00:00+00:00\", \"score\": \"high\"}\n",
            ),
        ],
    );
    for args in [
        &["jobs", "metric", "drill-score"][..],
        &["jobs", "week", "--json"],
    ] {
        let got = observe(&damaged, args, &Side::Native);
        assert_eq!(got.code, Some(2), "{args:?}");
        assert!(got.stdout.is_empty() && got.events.is_empty(), "{args:?}");
    }
    let odd = home(
        "rust28f-odd",
        &[
            ZONE,
            PLAIN,
            SETTINGS,
            (
                "jobs/search-hours.jsonl",
                "{\"day\": \"20261020\", \"hours\": 1}\n",
            ),
        ],
    );
    refused(
        &odd,
        &["jobs", "metric", "hours-total"],
        "metric compact date",
    );
}

#[test]
fn corporate_search_commands_return_the_role_error_before_writes() {
    strict(NOW);
    let corporate = prepare_setup(&Setup {
        id: "rust28f-corporate",
        cli: &[&["machine", "set", "corporate"]],
        files: &[ZONE, PLAIN],
    });
    for args in [
        &["jobs", "search-start"][..],
        &["jobs", "hours", "2"],
        &["jobs", "metric", "hours-total"],
        &["jobs", "week"],
        &["jobs", "plan", "--json"],
    ] {
        let (out, _) = compare_live(&corporate, args, true, "corporate job search");
        assert_eq!(out.code, Some(2), "{args:?}");
        assert!(out.stdout.contains("personal-only"), "{args:?}");
    }
}

#[test]
fn a_saved_job_switch_plan_matches_python() {
    // Issue 534: a saved plan's weeks set the target.
    strict(NOW);
    let plan = home(
        "rust28f-switch",
        &[
            ZONE,
            PLAIN,
            SETTINGS,
            (
                "out/reports/job-switch-2026-11-02.json",
                "{\"version\": 1, \"companies\": [], \"weeks\": [{\"week\": 1, \"date\": \"2026-11-02\", \"hours\": 5}]}",
            ),
        ],
    );
    same(
        &plan,
        &["jobs", "metric", "hours-per-offer", "--json"],
        "metric switch plan",
    );
    same(&plan, &["jobs", "week", "--json"], "week switch plan");
    same(&plan, &["jobs", "plan", "--json"], "dated strategy plan");
    let prefs = home(
        "rust28f-prefs",
        &[ZONE, PLAIN, SETTINGS, ("jobs/preferences-2027.yaml", "{}")],
    );
    assert_same(
        &prefs,
        &["jobs", "plan", "--json"],
        false,
        "strategy preferences",
    );
    let other = home(
        "rust28f-other-report",
        &[
            ZONE,
            PLAIN,
            SETTINGS,
            ("out/reports/job-trends-2026-11-02.html", ""),
        ],
    );
    every_metric(&other, "metric other report");
}

const LEGAL_APPS: (&str, &str) = (
    "jobs/applications.jsonl",
    "{\"company\": \"Acme\", \"tier\": \"target\", \"stage\": \"applied\", \"at\": \"2026-10-07T09:00:00+00:00\"}\n\
     {\"company\": \"Acme Inc.\", \"tier\": \"target\", \"stage\": \"screen\", \"at\": \"2026-10-20T09:00:00+00:00\"}\n\
     {\"company\": \"  ACME,  LLC. \", \"tier\": \"target\", \"stage\": \"onsite\", \"at\": \"2026-10-27T09:00:00+00:00\"}\n\
     {\"company\": \"Inc\", \"tier\": \"target\", \"stage\": \"applied\", \"at\": \"2026-10-08T09:00:00+00:00\"}\n\
     {\"company\": \"Bco\", \"tier\": \"target\", \"stage\": \"applied\", \"at\": \"2026-10-08T09:00:00+00:00\"}\n\
     {\"company\": \"B, Co, Ltd\", \"tier\": \"target\", \"stage\": \"screen\", \"at\": \"2026-10-09T09:00:00+00:00\"}\n",
);

const TRACKER: &str = "| # | Date | Company | Role | Score | Status | PDF | Report | Notes |\n\
     |---|---|---|---|---|---|---|---|---|\n\
     | 1 | 2026-10-06 | Example Shop | Staff | 4.6/5 | Applied | x | - | synthetic |\n";

const LINKED_TRACKER: &str =
    "| # | Date | Company | Role | Score | Status | PDF | Report | Notes |\n\
     |---|---|---|---|---|---|---|---|---|\n\
     | 1 | 2026-10-06 | Example Shop | Staff — Web | 4.6/5 | Applied | x | - | café |\n\
     | 2 | 2026-10-12 | ? | Staff | 4.1/5 | Interview | x | [7](reports/007-example-labs.md) | |\n\
     | 3 | 2026-10-13 | | Staff | | Offer | | | |\n\
     | 4 | 2026-10-14 | Gone Co | Staff | | Discarded | | | |\n\
     | 5 | 2026-10-15 | Later Co | Staff | | Evaluated | | | |\n";

const STATUS_LOG: &str = "2\t2026-10-12\tEvaluated\tApplied\tsynthetic\n\
     2\t2026-10-19\tApplied\tResponded\tsynthetic\n\
     4\t2026-10-14\tEvaluated\tDiscarded\tsynthetic\n";

#[test]
fn one_company_under_every_legal_form_matches_python() {
    // Issue 715: "Acme" and "Acme Inc." are one company in the funnel (`strategy.company_key`).
    strict(NOW);
    let h = home("rust28f-legal", &[ZONE, PLAIN, SETTINGS, LEGAL_APPS]);
    every_metric(&h, "metric legal forms");
    same(&h, &["jobs", "week", "--json"], "week legal forms");
}

#[test]
fn a_career_ops_tracker_joins_the_funnel_as_in_python() {
    // Issue 715: the tracker's rows, dated by its status log, join `jobs log`.
    strict(NOW);
    let data = home(
        "rust28f-tracker",
        &[
            ZONE,
            PLAIN,
            SETTINGS,
            LEGAL_APPS,
            ("career-ops/data/applications.md", LINKED_TRACKER),
            ("career-ops/data/status-log.tsv", STATUS_LOG),
            (
                "career-ops/reports/007-example-labs.md",
                "# Evaluation: Example Labs — Staff Engineer\n\n**Score:** 4.1/5\n",
            ),
        ],
    );
    let root = home(
        "rust28f-tracker-root",
        &[
            ZONE,
            PLAIN,
            SETTINGS,
            ("career-ops/applications.md", TRACKER),
        ],
    );
    for h in [&data, &root] {
        every_metric(h, "metric tracker");
        same(h, &["jobs", "week", "--json"], "week tracker");
        same(h, &["jobs", "week"], "week page tracker");
        same(h, &["jobs", "metric", "funnel", "--json"], "funnel tracker");
    }
}

#[test]
fn job_search_with_terms() {
    strict(NOW);
    let h = home(
        "rust28f-terms",
        &[
            ZONE,
            PLAIN,
            SETTINGS,
            HOURS,
            (
                "profile.yaml",
                "sensitive: [hours, search, apply, 2026-10-05, '1.33']\n",
            ),
        ],
    );
    for args in [
        &["jobs", "search-start"][..],
        &["jobs", "hours", "2.5", "--kind", "apply"],
        &["jobs", "metric", "hours-total"],
        &["jobs", "metric", "hours-total", "--json"],
        &["jobs", "metric", "hours-week"],
        &["jobs", "week", "--json"],
        &["jobs", "plan", "--json"],
        &["jobs", "week"],
        &["jobs", "plan"],
    ] {
        same(&h, args, "job search with profile terms");
    }
}

#[test]
fn job_search_with_a_plugin() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "job-search-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[ZONE, PLAIN, SETTINGS],
    });
    for args in [
        &["jobs", "search-start"][..],
        &["jobs", "hours", "2"],
        &["jobs", "metric", "hours-total"],
        &["jobs", "week", "--json"],
        &["jobs", "plan", "--json"],
        &["jobs", "week"],
        &["jobs", "plan"],
    ] {
        same(&h, args, "job-search records with a plugin");
    }
}

/// The weakest drill area and the last search's funnel take card time.
#[test]
fn practice_settings_shape_the_plan_as_python_does() {
    strict(NOW);
    let cases: [(&str, &str); 4] = [
        (
            "rust28f-weak-area",
            "timezone: Etc/UTC\njobs_weakest_first: [coding, behavioral]\n",
        ),
        (
            "rust28f-weak-stage",
            "timezone: Etc/UTC\njobs_last_funnel: [20, 8, 2, 1]\n",
        ),
        (
            "rust28f-weak-both",
            "timezone: Etc/UTC\njobs_weakest_first: [system-design]\njobs_last_funnel: [10, 9, 1, 0]\n",
        ),
        (
            "rust28f-weak-none",
            "timezone: Etc/UTC\njobs_weakest_first: []\njobs_last_funnel: [0, 0, 0, 0]\n",
        ),
    ];
    for (id, text) in cases {
        let files = Box::leak(Box::new([PLAIN, SETTINGS, ("settings.yaml", text)]));
        let h = home(id, files);
        same(&h, &["jobs", "plan", "--json"], "weighted plan json");
        same(&h, &["jobs", "plan"], "weighted plan page");
        same(&h, &["jobs", "metric", "funnel", "--json"], "funnel json");
        same(&h, &["jobs", "metric", "funnel"], "funnel text");
    }
    let bad = home(
        "rust28f-weak-bad",
        &[
            PLAIN,
            SETTINGS,
            ("settings.yaml", "jobs_weakest_first: [singing]\n"),
        ],
    );
    let got = observe(&bad, &["jobs", "plan", "--json"], &Side::Native);
    assert_eq!(got.code, Some(2), "an unknown drill area");
    assert!(got.stdout.is_empty() && got.events.is_empty());
}

/// The saved job-switch plan sets the weeks and hours of `jobs plan`.
#[test]
fn a_saved_strategy_sets_the_plan_as_in_python() {
    strict(NOW);
    const WHOLE: (&str, &str) = (
        "out/reports/job-switch-2026-11-01.json",
        "{\"version\": 1, \"weeks\": [{\"week\": 2, \"date\": \"2026-11-23\", \"stage\": \"Top   Pick\", \"hours\": 6}, {\"week\": 1, \"date\": \"2026-11-16\", \"stage\": \"private words\", \"hours\": 8}]}",
    );
    const PARTS: (&str, &str) = (
        "out/reports/job-switch-2026-11-01.json",
        "{\"version\": 1, \"weeks\": [{\"week\": 1, \"date\": \"2026-11-16\", \"stage\": \"prep\", \"hours\": 4.1}, {\"week\": 2, \"date\": \"2026-11-23\", \"hours\": 5.2}, {\"week\": 3, \"date\": \"2026-11-30\", \"hours\": 6}]}",
    );
    const LATER: (&str, &str) = (
        "out/reports/job-switch-2026-11-01.json",
        "{\"version\": 1, \"weeks\": [{\"week\": 1, \"date\": \"2027-01-04\", \"hours\": 5}]}",
    );
    for (id, files) in [
        ("rust28f-switch-whole", &[ZONE, PLAIN, WHOLE]),
        ("rust28f-switch-parts", &[ZONE, PLAIN, PARTS]),
    ] {
        let files: &'static [(&str, &str); 3] = Box::leak(Box::new(*files));
        let h = home(id, files);
        same(&h, &["jobs", "plan", "--json"], "strategy plan json");
        same(&h, &["jobs", "plan"], "strategy plan page");
        same(&h, &["jobs", "week"], "strategy week page names the plan");
        same(
            &h,
            &["jobs", "plan", "--start", "2026-11-09"],
            "another start",
        );
    }
    let later = home("rust28f-switch-later", &[ZONE, PLAIN, LATER]);
    same(&later, &["jobs", "plan", "--json"], "a future strategy");
    let empty = home(
        "rust28f-switch-empty",
        &[
            ZONE,
            PLAIN,
            ("out/reports/job-switch-2026-11-01.json", "{\"version\": 1}"),
        ],
    );
    same(
        &empty,
        &["jobs", "plan", "--json"],
        "a strategy with no weeks",
    );
    let over = home(
        "rust28f-switch-over",
        &[
            ZONE,
            PLAIN,
            (
                "out/reports/job-switch-2026-11-01.json",
                "{\"version\": 1, \"weeks\": [{\"week\": 1, \"date\": \"2026-11-16\", \"hours\": 90}]}",
            ),
        ],
    );
    same(&over, &["jobs", "plan"], "a week over the cap");
    let preferred = home(
        "rust28f-preferences",
        &[ZONE, PLAIN, ("jobs/preferences-2027.yaml", "{}\n")],
    );
    same(
        &preferred,
        &["jobs", "plan"],
        "preferences with no strategy",
    );
}

/// `prep check` on a terminal asks each item.
#[test]
fn prep_check_questions_match_python() {
    strict(NOW);
    let mut home = home(
        "prep-check-asked",
        &[
            PLAIN,
            ZONE,
            (
                "prep/stale.json",
                "{\"stripe\": {\"company\": \"Stripe\", \"reason\": \"loop changed\", \"at\": \"2026-11-01\"}}",
            ),
        ],
    );
    native_checkout(&mut home);
    let args = ["prep", "check", "Stripe"];
    let replies = "y, YES ,no,,n,y";
    let want = observe_typed(&home, &args, &Side::Python, replies);
    let direct = observe_typed(&home, &args, &Side::Native, replies);
    assert!(want.stdout.contains("(y/n, Enter=n) "), "{want:?}");
    assert_eq!(direct, want, "prep.check asked");
}
