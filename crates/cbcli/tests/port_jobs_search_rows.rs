//! More cases of job search (#2088), on the native
//! binary. No Python runs. Synthetic data only.
mod port_home;
use port_home::Home;
use serde_json::{json, Value};

const START: &str = "2026-11-30";
const STARTED: (&str, &str) = ("jobs/search.json", "{\"started\": \"2026-11-30\"}");

fn at(day: &str) -> String {
    format!("{day}T12:00:00+00:00")
}

fn jobs(home: &Home, day: &str, args: &[&str]) -> Value {
    let args: Vec<&str> = [&["jobs"], args, &["--json"]].concat();
    home.json(&at(day), &args)
}

fn log_hours(home: &Home, now: &str, hours: &str, on: &str) {
    let args = ["jobs", "hours", hours, "--kind", "prep", "--date", on];
    home.ok(&at(now), &args);
}

/// The native program answers with a failure that names `why`.
fn refused(home: &Home, day: &str, args: &[&str], why: &str) {
    let (code, out, err) = home.run(&at(day), args);
    let said = format!("{out}{err}");
    assert!(code != 0 && code != 64, "{args:?}: {code} {said}");
    assert!(said.contains(why), "{args:?}: {said}");
}

fn exists(home: &Home, name: &str) -> bool {
    home.data.join(name).exists()
}

fn jsonl(rows: &[Value]) -> String {
    rows.iter().map(|row| format!("{row}\n")).collect()
}

fn switch_plan(home: &Home, weeks: &[Value]) {
    let body = json!({"version": 1, "companies": [], "weeks": weeks});
    home.write("out/reports/job-switch-2026-11-30.json", &body.to_string());
}

/// The cells of each row of the newest run page's only table.
fn table(home: &Home) -> Vec<Vec<String>> {
    let html = home.read("out/reports/latest.html");
    assert_eq!(html.matches("<table").count(), 1, "one table");
    let body = html.split("<tbody>").nth(1).unwrap();
    let body = body.split("</tbody>").next().unwrap();
    body.split("</tr>")
        .filter(|row| row.contains("<td>"))
        .map(|row| {
            row.split("<td>")
                .skip(1)
                .map(|cell| cell.split("</td>").next().unwrap().to_owned())
                .collect()
        })
        .collect()
}

/// The JSON of the newest run page.
fn page(home: &Home, day: &str, args: &[&str]) -> Value {
    home.ok(&at(day), args);
    serde_json::from_str(&home.read("out/reports/latest.json")).unwrap()
}

#[test]
fn bad_practice_settings_and_entries_are_refused_and_saved_nowhere() {
    let home = Home::new(&[STARTED]);
    for (key, bad) in [
        ("jobs_weakest_first", "coding,coding"),
        ("jobs_weakest_first", "unknown"),
        ("jobs_last_funnel", "1,2,0,0"),
        ("jobs_last_funnel", "1,0,-1,0"),
        ("jobs_last_funnel", "1,0"),
    ] {
        refused(&home, START, &["config", "set", key, bad], key);
        assert!(!exists(&home, "settings.yaml"), "{key} {bad}");
    }
    refused(
        &home,
        START,
        &["jobs", "hours", "1", "--kind", "lunch"],
        "invalid choice: 'lunch'",
    );
    assert!(!exists(&home, "jobs/search-hours.jsonl"));
    let (code, out, err) = home.run(&at(START), &["jobs", "metric", "salary"]);
    let said = format!("{out}{err}");
    assert!(code != 0 && code != 64, "{said}");
    let all = "(choose from hours-per-offer, weeks-to-offer, hours-total, hours-week, \
        applied-to-screen, screen-to-onsite, onsite-to-offer, drill-score, card-retention, \
        income-per-hour, funnel)";
    assert!(said.contains(all), "{said}");
}

#[test]
fn hours_logged_with_no_start_set_start_the_search() {
    let home = Home::new(&[]);
    home.ok(
        &at("2026-11-20"),
        &[
            "jobs",
            "hours",
            "2",
            "--kind",
            "apply",
            "--date",
            "2026-11-20",
        ],
    );
    let got = jobs(&home, "2026-11-25", &["week"]);
    assert_eq!(got["started"], "2026-11-20");
    assert_eq!(got["set"], false);
    assert_eq!(got["values"]["hours-total"], 2.0);
}

#[test]
fn odd_search_settings_fall_back_to_the_defaults() {
    for raw in [
        r#"["not", "a", "dict"]"#,
        r#"{"baseline_hours": "abc", "cap_hours_week": "nan", "started": 5}"#,
        r#"{"started": "not-a-date"}"#,
    ] {
        let home = Home::new(&[("jobs/search.json", raw)]);
        let got = jobs(&home, "2026-11-25", &["week"]);
        assert_eq!(got["set"], false, "{raw}");
        assert_eq!(got["baseline"]["hours"], 234.0, "{raw}");
        assert_eq!(got["pace"]["cap"], 8.0, "{raw}");
    }
    // Python's `float` reads a number written as text, and `true` as 1.
    let home = Home::new(&[(
        "jobs/search.json",
        r#"{"baseline_hours": " 100 ", "cap_hours_week": true}"#,
    )]);
    let got = jobs(&home, "2026-11-25", &["week"]);
    assert_eq!(got["baseline"]["hours"], 100.0);
    assert_eq!(got["pace"]["cap"], 1.0);
}

#[test]
fn a_stage_keeps_the_day_it_happened_and_a_bad_day_records_nothing() {
    let home = Home::new(&[("settings.yaml", "timezone: Pacific/Kiritimati\n")]);
    // Monday of week 2, in a zone far from UTC: the day must survive UTC.
    let now = "2026-12-07T09:00:00+14:00";
    home.ok(now, &["jobs", "search-start", "--date", START]);
    for (day, why) in [
        ("2026-12-08", "in the future"),
        ("2026-02-30", "not a date"),
        ("next week", "not a date"),
    ] {
        let args = ["jobs", "log", "a", "practice", "screen", "--date", day];
        let (code, out, err) = home.run(now, &args);
        assert!(code != 0 && code != 64, "{day}: {code}");
        assert!(format!("{out}{err}").contains(why), "{day}: {out}{err}");
    }
    assert!(!exists(&home, "jobs/applications.jsonl"));
    for args in [
        &["a", "practice", "applied", "--date", "2026-12-01"][..],
        &["a", "practice", "screen", "--date", "2026-12-03"],
        &["b", "practice", "applied"],
        &["c", "practice", "applied", "--date", "2026-12-07"],
    ] {
        home.ok(now, &[&["jobs", "log"], args].concat());
    }
    let saved = home.read("jobs/applications.jsonl");
    let at: Vec<String> = saved
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["at"].to_string())
        .collect();
    // A past day is local noon; no date, or today, keeps the current stamp.
    assert_eq!(at[1], "\"2026-12-02T22:00:00+00:00\"", "{saved}");
    assert_eq!(at[2], "\"2026-12-06T19:00:00+00:00\"", "{saved}");
    assert_eq!(at[3], "\"2026-12-06T19:00:00+00:00\"", "{saved}");
    let got = home.json(now, &["jobs", "week", "--json"]);
    let weeks: Vec<(i64, i64)> = got["weeks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| {
            (
                w["applied"].as_i64().unwrap(),
                w["screen"].as_i64().unwrap(),
            )
        })
        .collect();
    assert_eq!(weeks, [(1, 1), (2, 0)]);
}

#[test]
fn a_bad_baseline_funnel_or_a_future_start_keeps_the_saved_search() {
    let home = Home::new(&[]);
    let start = [
        "jobs",
        "search-start",
        "--date",
        START,
        "--baseline-funnel",
        "4,2,1,0",
    ];
    home.ok(&at("2026-12-02"), &start);
    home.ok(
        &at("2026-12-02"),
        &["jobs", "search-start", "--baseline-funnel", "4,2,1,0"],
    );
    let saved = home.read("jobs/search.json");
    let state: Value = serde_json::from_str(&saved).unwrap();
    assert_eq!(state["started"], START);
    for bad in ["2,3,1,0", "3,2,1,-1", "3,2", "4,x,1,0", ""] {
        let args = [
            "jobs",
            "search-start",
            "--date",
            "2026-12-01",
            "--baseline-funnel",
            bad,
        ];
        refused(&home, "2026-12-02", &args, "baseline funnel");
        assert_eq!(home.read("jobs/search.json"), saved, "{bad}");
    }
    let future = ["jobs", "search-start", "--date", "2026-12-03"];
    refused(&home, "2026-12-02", &future, "future");
    assert_eq!(home.read("jobs/search.json"), saved);
    home.ok(
        &at("2026-12-02"),
        &["jobs", "search-start", "--date", START],
    );
    let funnel =
        |text: &str| serde_json::from_str::<Value>(text).unwrap()["baseline_funnel"].clone();
    assert!(funnel(&saved).is_object(), "{saved}");
    assert_eq!(funnel(&home.read("jobs/search.json")), funnel(&saved));
}

#[test]
fn a_start_after_the_local_day_is_refused() {
    // 02:00 UTC is still 1 December at UTC-4.
    let home = Home::new(&[("settings.yaml", "timezone: Etc/GMT+4\n")]);
    let now = "2026-12-02T02:00:00+00:00";
    home.ok(now, &["jobs", "search-start", "--date", "2026-12-01"]);
    let saved = home.read("jobs/search.json");
    let tomorrow = ["jobs", "search-start", "--date", "2026-12-02"];
    let (code, out, err) = home.run(now, &tomorrow);
    assert!(code != 0 && code != 64, "{code} {out}{err}");
    assert!(format!("{out}{err}").contains("future"), "{out}{err}");
    assert_eq!(home.read("jobs/search.json"), saved);
}

#[test]
fn a_new_baseline_keeps_the_search_start_and_its_hours() {
    let home = Home::new(&[STARTED]);
    let day = "2026-12-14";
    log_hours(&home, day, "2", "2026-12-01");
    let said = home.ok(
        &at(day),
        &["jobs", "search-start", "--baseline-hours", "300"],
    );
    assert!(said.contains("search start kept 2026-11-30"), "{said}");
    assert!(said.contains("--date"), "{said}");
    let got = jobs(&home, day, &["week"]);
    assert_eq!(got["started"], START);
    assert_eq!(got["baseline"]["hours"], 300.0);
    assert_eq!(got["values"]["hours-total"], 2.0);
    let said = home.ok(&at(day), &["jobs", "search-start", "--date", "2026-12-07"]);
    assert!(said.contains("search started 2026-12-07"), "{said}");
    let got = jobs(&home, day, &["week"]);
    assert_eq!(got["started"], "2026-12-07");
    assert_eq!(got["baseline"]["hours"], 300.0, "a new start keeps it");
}

#[test]
fn a_preview_plan_writes_no_search_and_a_start_saves_the_plan() {
    let home = Home::new(&[]);
    let preview = jobs(&home, START, &["plan"]);
    assert_eq!(preview["preview"], true);
    assert_eq!(preview["weeks"].as_array().unwrap().len(), 13);
    assert!(!exists(&home, "jobs/search.json"));
    assert!(!exists(&home, "jobs/search-plan.json"));
    assert_eq!(jobs(&home, START, &["week"])["set"], false);
    let plan = jobs(&home, START, &["plan", "--start", START]);
    assert!(plan.get("preview").is_none(), "{plan}");
    assert_eq!(plan["started"], START);
    let outcomes = plan["weeks"].as_array().unwrap();
    assert!(outcomes
        .iter()
        .all(|week| !week["outcome"].as_str().unwrap().is_empty()));
    let state: Value = serde_json::from_str(&home.read("jobs/search.json")).unwrap();
    assert_eq!(state["started"], START);
    let kept: Value = serde_json::from_str(&home.read("jobs/search-plan.json")).unwrap();
    assert_eq!(kept, plan);
}

#[test]
fn weekly_hours_wait_for_seven_search_days() {
    let home = Home::new(&[STARTED]);
    log_hours(&home, START, "6", START);
    let early = jobs(&home, "2026-12-01", &["week"]);
    assert_eq!(early["change_pct"]["hours-week"], Value::Null);
    let full = jobs(&home, "2026-12-06", &["week"]);
    assert_eq!(full["change_pct"]["hours-week"], 0.0);
}

#[test]
fn the_first_design_step_opens_the_worked_lesson_without_an_attempt() {
    let home = Home::new(&[]);
    let plan = jobs(&home, START, &["plan", "--start", START]);
    let matches: Vec<_> = plan["weeks"][0]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|step| step["do"].as_str().unwrap().contains("system design"))
        .collect();
    let [step] = matches.as_slice() else {
        panic!("expected one system-design step: {matches:?}");
    };
    assert!(
        step["do"].as_str().unwrap().contains("worked example"),
        "{step}"
    );
    let command = step["command"].as_str().unwrap();
    let args: Vec<&str> = command.split(' ').skip(1).collect();
    let said = home.ok(&at(START), &args);
    assert!(said.contains("sd-staff-feed-1-worked"), "{said}");
    assert!(said.contains("Lesson: Worked example"), "{said}");
    assert!(!exists(&home, "tutor/attempts.jsonl"));
}

#[test]
fn week_six_reports_each_comparison_and_its_crossed_line() {
    let home = Home::new(&[]);
    let day = "2027-01-08";
    home.ok(
        &at(day),
        &[
            "jobs",
            "search-start",
            "--date",
            START,
            "--baseline-hours",
            "24",
            "--baseline-weeks",
            "10",
            "--baseline-funnel",
            "40,20,8,2",
        ],
    );
    for logged in ["2026-12-01", "2026-12-08", day] {
        log_hours(&home, day, "9", logged);
    }
    let apps: Vec<Value> = (0..30)
        .map(|i| {
            let stage = match i {
                0 => "onsite",
                1..=4 => "screen",
                _ => "applied",
            };
            json!({"company": format!("c{i}"), "tier": "practice", "stage": stage,
                "at": "2026-12-10T12:00:00Z", "origin": "user"})
        })
        .collect();
    home.write("jobs/applications.jsonl", &jsonl(&apps));
    let added = home.ok(
        &at(day),
        &["cards", "add", "Synthetic question", "Synthetic answer"],
    );
    let card = added.split_whitespace().nth(2).unwrap().to_owned();
    let days = [("2026-11-28", 0.75, "good"), ("2027-01-07", 0.0, "again")];
    let attempts: Vec<Value> = days
        .iter()
        .map(|(d, score, _)| json!({"at": format!("{d}T12:00:00Z"), "score": score}))
        .collect();
    home.write("tutor/attempts.jsonl", &jsonl(&attempts));
    let reviews: Vec<Value> = days
        .iter()
        .map(|(d, _, rating)| {
            json!({"at": format!("{d}T12:00:00Z"), "card": card, "rating": rating})
        })
        .collect();
    home.write("tutor/card-reviews.jsonl", &jsonl(&reviews));
    let got = jobs(&home, day, &["week"]);
    assert_eq!(got["weeks"].as_array().unwrap().len(), 6);
    let names = |key: &str| {
        let mut names: Vec<&String> = got[key].as_object().unwrap().keys().collect();
        names.sort();
        names
    };
    assert_eq!(names("comparisons"), names("values"));
    for (name, line, baseline) in [
        ("hours-total", "past-pivot-hours", None),
        ("hours-per-offer", "past-pivot-hours", None),
        ("weeks-to-offer", "past-pivot", None),
        ("hours-week", "over-cap", None),
        ("applied-to-screen", "few-screens", Some(0.5)),
        ("screen-to-onsite", "low-screen-to-onsite", Some(0.4)),
        ("onsite-to-offer", "low-onsite-to-offer", Some(0.25)),
        ("drill-score", "low-drill-score", Some(0.75)),
        ("card-retention", "low-card-retention", Some(1.0)),
    ] {
        let comparison = &got["comparisons"][name];
        assert_eq!(comparison["line"], line, "{name}");
        let tripped = got["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["id"] == line && row["tripped"] == true);
        assert!(tripped, "{name}: {line}");
        for field in ["baseline", "target", "pivot"] {
            assert!(comparison[field].is_number(), "{name}: {comparison}");
        }
        if let Some(baseline) = baseline {
            assert_eq!(comparison["baseline"], baseline, "{name}");
        }
    }
}

#[test]
fn a_ratio_with_no_observations_trips_no_line() {
    let home = Home::new(&[]);
    home.ok(
        &at(START),
        &[
            "jobs",
            "search-start",
            "--date",
            START,
            "--baseline-funnel",
            "0,0,0,0",
        ],
    );
    let got = jobs(&home, "2027-01-08", &["week"]);
    let crossed: Vec<&Value> = got["lines"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|line| line["tripped"] == true)
        .map(|line| &line["id"])
        .collect();
    for name in [
        "applied-to-screen",
        "screen-to-onsite",
        "onsite-to-offer",
        "drill-score",
        "card-retention",
    ] {
        let comparison = &got["comparisons"][name];
        assert_eq!(comparison["baseline"], Value::Null, "{name}");
        assert!(!crossed.contains(&&comparison["line"]), "{name}");
    }
}

#[test]
fn a_saved_strategy_schedule_is_the_plan() {
    let home = Home::new(&[STARTED]);
    let first: chrono::NaiveDate = "2027-01-04".parse().unwrap();
    let rows: Vec<Value> = (0..34u64)
        .map(|i| {
            let stage = match i {
                0 => "Foundations",
                13 => "Applications",
                _ => "private-stage-canary",
            };
            let date = (first + chrono::Days::new(i * 7)).to_string();
            json!({"week": i + 1, "date": date, "hours": if i < 8 { 4 } else { 3 }, "stage": stage})
        })
        .collect();
    switch_plan(&home, &rows);
    let said = home.ok(&at(START), &["jobs", "plan", "--json"]);
    assert!(!said.contains("private-stage-canary"), "{said}");
    let got: Value = serde_json::from_str(&said).unwrap();
    let weeks = got["weeks"].as_array().unwrap();
    assert_eq!(weeks.len(), 34);
    assert_eq!(got["total_hours"].as_f64(), Some(110.0));
    for (week, row) in weeks.iter().zip(&rows) {
        assert_eq!(week["from"], row["date"]);
        assert_eq!(week["hours"].as_f64(), row["hours"].as_f64());
        assert_eq!(week["steps"], json!([]));
    }
    assert_eq!(weeks[0]["phase"], "foundations");
    let waves: Vec<&Value> = weeks
        .iter()
        .filter(|week| week["phase"] == "applications")
        .collect();
    assert_eq!(waves.len(), 1);
    assert_eq!(waves[0]["from"], "2027-04-05");
}

#[test]
fn preferences_with_no_strategy_say_how_to_make_a_plan() {
    for prefs in [
        "{}\n",
        "current_pay_cad_year: [90000, 110000]\ncurrent_hours_week: 40\n",
        "notice_weeks: 3\n",
    ] {
        let home = Home::new(&[("jobs/preferences-2027.yaml", prefs)]);
        for why in [
            "jobs/preferences-2027.yaml",
            "starter plan",
            "dated weeks",
            "careerbrew-switch-strategy",
            "careerbrew jobs plan",
        ] {
            refused(&home, START, &["jobs", "plan"], why);
        }
        assert!(!exists(&home, "jobs/search.json"));
        assert!(!exists(&home, "jobs/search-plan.json"));
        let rows = [
            json!({"week": 1, "date": "2026-11-30", "hours": 5, "stage": "Study"}),
            json!({"week": 2, "date": "2026-12-07", "hours": 5, "stage": "Study"}),
        ];
        switch_plan(&home, &rows);
        let plan = jobs(&home, START, &["plan"]);
        assert_eq!(plan["weeks"].as_array().unwrap().len(), 2);
        assert_eq!(plan["total_hours"].as_f64(), Some(10.0));
        assert_eq!(home.read("jobs/preferences-2027.yaml"), prefs);
    }
}

#[test]
fn an_unusable_strategy_leaves_the_start_and_the_saved_plan() {
    let home = Home::new(&[]);
    jobs(&home, START, &["plan", "--start", START]);
    let saved = home.read("jobs/search-plan.json");
    let search = home.read("jobs/search.json");
    switch_plan(
        &home,
        &[json!({"week": 1, "date": "2027-01-04", "hours": null, "stage": "Study"})],
    );
    let args = ["jobs", "plan", "--start", "2027-01-04"];
    refused(&home, START, &args, "strategy");
    assert_eq!(home.read("jobs/search-plan.json"), saved);
    assert_eq!(home.read("jobs/search.json"), search);
}

#[test]
fn run_pages_show_activity_and_never_call_a_week_done() {
    let home = Home::new(&[]);
    let day = "2026-12-13";
    home.ok(
        &at(day),
        &[
            "jobs",
            "search-start",
            "--date",
            START,
            "--hours-per-week",
            "5",
        ],
    );
    log_hours(&home, day, "1.5", "2026-12-07");
    for args in [&["jobs", "plan"][..], &["jobs", "week"]] {
        let got = page(&home, day, args);
        let rows = table(&home);
        if args[1] == "plan" {
            assert_eq!(rows.len(), 13);
        } else {
            let logged: Vec<&str> = rows.iter().map(|row| row[2].as_str()).collect();
            assert_eq!(logged, ["0", "1.5"]);
        }
        let done = got["done"].as_array().unwrap();
        assert!(
            done.iter()
                .all(|item| !item["id"].as_str().unwrap().starts_with("week-")),
            "{got}"
        );
        if args[1] == "week" {
            let pace = done.iter().find(|item| item["id"] == "pace").unwrap();
            assert!(pace["label"].as_str().unwrap().contains("(plan 5, cap 8)"));
        }
    }
    let got = jobs(&home, day, &["week"]);
    let hours: Vec<f64> = got["weeks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|week| week["hours"].as_f64().unwrap())
        .collect();
    assert_eq!(hours, [0.0, 1.5]);
}

#[test]
fn a_report_stops_at_the_end_of_the_requested_local_day() {
    // A fixed UTC-4 zone: local midnight is 04:00 UTC.
    let home = Home::new(&[STARTED, ("settings.yaml", "timezone: Etc/GMT+4\n")]);
    let apps = [
        json!({"company": "a", "tier": "practice", "stage": "screen",
            "at": "2026-12-03T03:59:00+00:00", "origin": "user"}),
        json!({"company": "a", "tier": "practice", "stage": "offer",
            "at": "2026-12-03T04:00:00+00:00", "origin": "user"}),
    ];
    home.write("jobs/applications.jsonl", &jsonl(&apps));
    let got = jobs(&home, "2026-12-02", &["week"]);
    assert_eq!(
        got["funnel"],
        json!({"applied": 1, "screen": 1, "onsite": 0, "offer": 0})
    );
    let weeks = got["weeks"].as_array().unwrap();
    assert_eq!(weeks.last().unwrap()["offer"], 0);
    assert_eq!(got["status"], "on-track");
    assert_eq!(got["change_pct"]["weeks-to-offer"], Value::Null);
    assert_eq!(jobs(&home, "2026-12-03", &["week"])["offers"], 1);
}

#[test]
fn hour_rows_outside_the_bounds_or_with_no_clock_are_not_counted() {
    let home = Home::new(&[STARTED]);
    let rows: Vec<Value> = [json!(0.01), json!(0.05), json!(16), json!(17), json!(true)]
        .iter()
        .map(|hours| json!({"day": START, "hours": hours}))
        .collect();
    home.write("jobs/search-hours.jsonl", &jsonl(&rows));
    let reviews = [
        json!({"at": START, "card": "synthetic"}),
        json!({"at": "2026-12-01T12:00:00Z", "seconds": 600}),
    ];
    home.write("tutor/card-reviews.jsonl", &jsonl(&reviews));
    use careerbrew_career::search;
    let _state = home.front(&at(START));
    let ctx = careerbrew_vault::transfer::Context::from_env().unwrap();
    let io = search::Io {
        ctx: &ctx,
        root: home.data.clone(),
    };
    let logged = search::log_rows(&io).unwrap();
    let day = search::day_number(START).unwrap();
    assert_eq!(
        logged
            .iter()
            .map(|row| (row.day, row.hours))
            .collect::<Vec<_>>(),
        [(Some(day), 0.05), (Some(day), 16.0)]
    );
    let got = jobs(&home, START, &["week"]);
    assert_eq!(got["sources"]["log"].as_f64(), Some(16.05));
    assert_eq!(got["sources"]["cards"].as_f64(), Some(0.0));
}

#[test]
fn study_week_counts_screen_time_once_and_card_time_only_from_reviews() {
    let home = Home::new(&[STARTED]);
    let now = at(START);
    home.write(
        "tutor/card-reviews.jsonl",
        &jsonl(&[json!({"card":"c1","study_id":"s2","at":now,"seconds":60,"rating":"good"})]),
    );
    let before = jobs(&home, START, &["week"]);
    assert_eq!(before["values"]["hours-week"], 0.02);
    home.write(
        "tutor/study-log.jsonl",
        &jsonl(&[
            json!({"kind":"ask","id":"s1","item":"screen:q1","at":now}),
            json!({"kind":"answer","id":"s1","at":now,"seconds":60}),
            json!({"kind":"ask","id":"s2","item":"card:c1","source":"card","at":now}),
            json!({"kind":"answer","id":"s2","at":now,"seconds":60}),
        ]),
    );
    let got = jobs(&home, START, &["week"]);
    assert_eq!(got["sources"]["cards"], 0.02);
    assert_eq!(got["sources"]["drills"], 0.02);
    // 120 seconds rounded once to hundredths of an hour.
    assert_eq!(got["values"]["hours-week"], 0.03);
    assert_eq!(got["values"]["hours-total"], 0.03);
}

#[test]
fn screen_time_uses_practice_bounds_and_skips_closed_questions() {
    let home = Home::new(&[STARTED]);
    let now = at(START);
    let mut rows = Vec::new();
    for (id, kind, seconds) in [
        ("s1", "close", 3600),
        ("s2", "answer", -3600),
        ("s3", "answer", 14401),
        ("s4", "answer", 14400),
    ] {
        rows.push(json!({"kind":"ask","id":id,"item":"screen:q1","source":"screen","at":now}));
        rows.push(json!({"kind":kind,"id":id,"at":now,"seconds":seconds}));
    }
    home.write("tutor/study-log.jsonl", &jsonl(&rows));
    let got = jobs(&home, START, &["week"]);
    assert_eq!(got["sources"]["drills"], 4.0);
    assert_eq!(got["values"]["hours-week"], 4.0);
}

#[test]
fn damaged_study_log_refuses_week_like_damaged_attempts() {
    let run = |file: &str| {
        let home = Home::new(&[STARTED]);
        home.write(file, "{broken\n");
        home.run(&at(START), &["jobs", "week", "--json"])
    };
    let expected = run("tutor/attempts.jsonl");
    assert_eq!(expected.0, 2);
    assert!(expected.1.is_empty());
    assert_eq!(run("tutor/study-log.jsonl"), expected);
}

#[test]
fn exercises_and_lessons_count_as_hours_once() {
    let home = Home::new(&[STARTED]);
    let at_time = "2026-12-02T15:00:00+00:00";
    home.write(
        "tutor/exercise-attempts.jsonl",
        &jsonl(&[json!({"exercise": "x", "at": at_time, "seconds": 3600, "correct": true})]),
    );
    // The teach log repeats the exercise and the card. Only its lesson is new.
    let teach: Vec<Value> = [
        ("lesson", 1800),
        ("exercise", 3600),
        ("card", 60),
        ("approve", 900),
    ]
    .iter()
    .map(|(kind, seconds)| {
        json!({"at": at_time, "kind": kind, "outcome": "done", "seconds": seconds, "ref": "x"})
    })
    .collect();
    home.write("teach/steps.jsonl", &jsonl(&teach));
    let got = jobs(&home, "2026-12-03", &["week"]);
    for (source, hours) in [
        ("log", 0.0),
        ("cards", 0.0),
        ("drills", 0.0),
        ("exercises", 1.0),
        ("lessons", 0.5),
    ] {
        assert_eq!(got["sources"][source].as_f64(), Some(hours), "{source}");
    }
    assert_eq!(got["values"]["hours-week"].as_f64(), Some(1.5));
    assert_eq!(got["values"]["hours-total"].as_f64(), Some(1.5));
}
