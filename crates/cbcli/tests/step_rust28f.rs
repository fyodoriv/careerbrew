//! rust-28f native handlers: parity with the Python CLI in synthetic homes
//! for "jobs.search-start", "jobs.hours", "jobs.metric", "jobs.week" and
//! "jobs.plan" (the US-116 job search measure).
mod common;

use common::*;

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

fn same(home: &Home, args: &[&str], label: &str) {
    assert_same(home, args, true, label);
}

fn refused(home: &Home, args: &[&str], label: &str) {
    assert!(!assert_same(home, args, false, label), "{label}: served");
}

fn every_metric(h: &Home, label: &str) {
    for name in METRICS {
        same(h, &["jobs", "metric", name], label);
        same(h, &["jobs", "metric", name, "--json"], label);
    }
}

#[test]
fn search_start_matches_python() {
    strict(NOW);
    let h = home("rust28f-start", &[ZONE, PLAIN]);
    same(&h, &["jobs", "search-start"], "search-start default");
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
    refused(
        &h,
        &["jobs", "search-start", "--date", "2026-02-30"],
        "search-start bad date",
    );
    refused(
        &h,
        &["jobs", "search-start", "--date", "2026-12-01"],
        "future search start",
    );
    refused(
        &h,
        &["jobs", "search-start", "--hours-per-week", "9"],
        "search-start over the cap",
    );
    refused(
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
    refused(&h, &["jobs", "hours", "17"], "hours over the range");
    refused(&h, &["jobs", "hours", "abc"], "hours not a number");
    refused(
        &h,
        &["jobs", "hours", "1", "--date", "2026-13-01"],
        "hours bad date",
    );
}

#[test]
fn metric_and_week_match_python() {
    strict(NOW);
    let h = home("rust28f-week", &[ZONE, PLAIN, SETTINGS, HOURS, APPS]);
    every_metric(&h, "metric funnel");
    same(&h, &["jobs", "week", "--json"], "week json funnel");
    refused(&h, &["jobs", "week"], "week run page");
    let offer = home("rust28f-offer", &[ZONE, PLAIN, SETTINGS, HOURS, OFFER]);
    every_metric(&offer, "metric offer");
    same(&offer, &["jobs", "week", "--json"], "week json offer");
    let empty = home("rust28f-empty", &[ZONE, PLAIN]);
    every_metric(&empty, "metric empty");
    same(&empty, &["jobs", "week", "--json"], "week json empty");
    let unset = home("rust28f-unset", &[ZONE, PLAIN, HOURS]);
    same(&unset, &["jobs", "week", "--json"], "week json unset start");
    same(
        &unset,
        &["jobs", "metric", "hours-total"],
        "metric unset start",
    );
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
    refused(
        &h,
        &["jobs", "plan", "--json", "--start", "2026-12-07"],
        "future plan start",
    );
    refused(&h, &["jobs", "plan"], "plan run page");
    refused(
        &h,
        &["jobs", "plan", "--json", "--start", "nope"],
        "plan bad start",
    );
    let fresh = home("rust28f-plan-fresh", &[ZONE, PLAIN]);
    same(&fresh, &["jobs", "plan", "--json"], "plan json fresh");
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
    refused(&tight, &["jobs", "plan", "--json"], "plan over the cap");
}

#[test]
fn tutor_data_and_odd_rows_refuse() {
    strict(NOW);
    let tutor = home(
        "rust28f-tutor",
        &[ZONE, PLAIN, SETTINGS, ("tutor/attempts.jsonl", "")],
    );
    refused(&tutor, &["jobs", "metric", "drill-score"], "metric tutor");
    refused(&tutor, &["jobs", "week", "--json"], "week tutor");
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
    let corporate = prepare_setup(&Setup {
        id: "rust28f-corporate",
        cli: &[&["machine", "set", "corporate"]],
        files: &[ZONE, PLAIN],
    });
    refused(
        &corporate,
        &["jobs", "metric", "hours-total"],
        "metric corporate",
    );
}

#[test]
fn a_saved_job_switch_plan_refuses() {
    // Issue 534: a saved plan's weeks set the target; reading it stays Python.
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
    refused(
        &plan,
        &["jobs", "metric", "hours-per-offer", "--json"],
        "metric switch plan",
    );
    refused(&plan, &["jobs", "week", "--json"], "week switch plan");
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
