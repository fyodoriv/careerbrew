//! The `careerbrew jobs` cases of job search and issues
//! 715 and 835 (#1812), on the native binary. Synthetic data only.
mod port_home;
use port_home::{column, Home};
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

fn refused(home: &Home, day: &str, args: &[&str], why: &[&str]) {
    let (code, out, err) = home.run(&at(day), args);
    let said = format!("{out}{err}").to_lowercase();
    assert!(code != 0 && code != 64, "{args:?}: {code} {said}");
    for word in why {
        assert!(said.contains(&word.to_lowercase()), "{args:?}: {said}");
    }
}

fn apps(home: &Home, rows: &[(&str, &str, &str)]) {
    let text: String = rows
        .iter()
        .map(|(company, stage, day)| {
            let row = json!({"company": company, "tier": "practice", "stage": stage,
                "at": format!("{day}T10:00:00+00:00"), "origin": "user"});
            format!("{row}\n")
        })
        .collect();
    home.write("jobs/applications.jsonl", &text);
}

fn hours(home: &Home, rows: &[(&str, f64)]) {
    let text: String = rows
        .iter()
        .map(|(day, hours)| format!("{}\n", json!({"day": day, "hours": hours, "kind": "prep"})))
        .collect();
    home.write("jobs/search-hours.jsonl", &text);
}

fn switch_plan(home: &Home, saved: &str, from: &str, weeks: u32, each: Value) {
    let from: chrono::NaiveDate = from.parse().unwrap();
    let rows: Vec<Value> = (0..weeks)
        .map(|n| {
            let date = from + chrono::Days::new(u64::from(n) * 7);
            json!({"week": n + 1, "date": date.to_string(), "stage": "Study", "hours": each})
        })
        .collect();
    let body = json!({"version": 1, "companies": [], "weeks": rows});
    home.write(
        &format!("out/reports/job-switch-{saved}.json"),
        &body.to_string(),
    );
}

fn tripped<'a>(got: &'a Value, id: &str) -> &'a Value {
    let lines = got["lines"].as_array().unwrap();
    lines.iter().find(|line| line["id"] == id).expect(id)
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or_else(|| panic!("{value}"))
}

#[test]
fn the_plan_is_thirteen_dated_weeks_with_one_practice_mix() {
    let home = Home::new(&[]);
    let preview = jobs(&home, START, &["plan"]);
    assert_eq!(preview["preview"], true, "no start yet");
    assert_eq!(preview["weeks"].as_array().unwrap().len(), 13);
    assert!(!home.data.join("jobs/search.json").exists());
    let plan = jobs(&home, START, &["plan", "--start", START]);
    let weeks = plan["weeks"].as_array().unwrap();
    assert_eq!(weeks.len(), 13);
    let numbers: Vec<u64> = weeks.iter().filter_map(|w| w["week"].as_u64()).collect();
    assert_eq!(numbers, (1..=13).collect::<Vec<u64>>());
    assert_eq!(weeks[0]["from"], START);
    assert_eq!(weeks[12]["to"], "2027-02-28");
    assert!(number(&plan["max_week_hours"]) <= 8.0);
    assert!(number(&plan["total_hours"]) <= 78.0);
    let mut phases: Vec<&str> = column(&plan["weeks"], "phase");
    phases.sort_unstable();
    phases.dedup();
    let want = [
        "applications and referrals",
        "interview loops",
        "negotiation",
        "positioning",
        "target list",
    ];
    assert_eq!(phases, want);
    for (index, week) in weeks.iter().enumerate() {
        let steps = week["steps"].as_array().unwrap();
        let commands = column(&week["steps"], "command");
        assert!(
            commands.iter().all(|c| c.starts_with("careerbrew ")),
            "{commands:?}"
        );
        if (5..10).contains(&index) {
            let attendance: Vec<_> = steps
                .iter()
                .filter(|s| s["command"].as_str().unwrap().contains("--kind interview"))
                .collect();
            let [step] = attendance.as_slice() else {
                panic!("expected one attendance step: {week}");
            };
            assert!(number(&step["hours"]) >= 1.0);
            let sum: f64 = steps.iter().map(|s| number(&s["hours"])).sum();
            assert!((sum - number(&week["hours"])).abs() < 1e-9, "{week}");
        }
    }
    let saved: Value = serde_json::from_str(&home.read("jobs/search-plan.json")).unwrap();
    assert_eq!(saved, plan);
    for (counts, stage) in [
        ("20,2,1,1", Some("applied-to-screen")),
        ("20,10,8,1", Some("onsite-to-offer")),
        ("4,2,1,1", Some("applied-to-screen")),
        ("4,0,0,0", Some("applied-to-screen")),
        ("0,0,0,0", None),
        ("4,4,4,4", None),
    ] {
        home.write("settings.yaml", &format!("jobs_last_funnel: [{counts}]\n"));
        let steps = jobs(&home, START, &["plan"])["weeks"][0]["steps"].clone();
        let practised: Vec<&str> = column(&steps, "do")
            .iter()
            .filter(|step| step.contains(": rehearse"))
            .map(|step| step.split(':').next().unwrap())
            .collect();
        assert_eq!(practised, stage.into_iter().collect::<Vec<_>>(), "{counts}");
    }
    for area in ["coding", "system-design", "behavioral"] {
        let mix = format!("jobs_last_funnel: [40,20,2,1]\njobs_weakest_first: [{area}]\n");
        home.write("settings.yaml", &mix);
        let mixed = jobs(&home, START, &["plan"]);
        let mixed_weeks = mixed["weeks"].as_array().unwrap();
        assert_eq!(mixed_weeks.len(), 13, "{area}");
        for (week, old) in mixed_weeks.iter().zip(weeks) {
            let first = week["steps"][0]["do"].as_str().unwrap();
            assert!(first.starts_with(&format!("{area} drill")), "{first}");
            assert_eq!(
                week["steps"][1]["do"],
                "screen-to-onsite: rehearse a recruiter call"
            );
            assert_eq!(week["hours"], old["hours"]);
            assert!(number(&week["steps"][0]["hours"]) > 0.0, "{week}");
            assert!(number(&week["steps"][1]["hours"]) > 0.0, "{week}");
            let steps = week["steps"].as_array().unwrap();
            let sum: f64 = steps.iter().map(|s| number(&s["hours"])).sum();
            assert!((sum - number(&old["hours"])).abs() < 1e-9, "{week}");
        }
        home.ok(&at(START), &["jobs", "plan"]);
        let page: Value = serde_json::from_str(&home.read("out/reports/latest.json")).unwrap();
        let next = page["next"][0]["label"].as_str().unwrap();
        assert!(next.starts_with(&format!("{area} drill")), "{next}");
    }
    for bad in [
        "jobs_weakest_first: [coding, coding]",
        "jobs_weakest_first: [unknown]",
        "jobs_last_funnel: [1, 2, 0, 0]",
        "jobs_last_funnel: [1, 0, -1, 0]",
        "jobs_last_funnel: [1, 0]",
    ] {
        home.write("settings.yaml", bad);
        let key = bad.split(':').next().unwrap();
        refused(&home, START, &["jobs", "plan"], &[key]);
    }
}

#[test]
fn hours_funnel_and_week_rows_are_counted_again_from_the_logs() {
    let home = Home::new(&[STARTED]);
    for (args, why) in [
        (&["jobs", "hours", "0"][..], "between"),
        (&["jobs", "hours", "17"], "between"),
        (&["jobs", "hours", "nan"], "between"),
        (&["jobs", "hours", "1", "--date", "2026-02-30"], "date"),
    ] {
        refused(&home, "2026-12-03", args, &[why]);
    }
    assert!(!home.data.join("jobs/search-hours.jsonl").exists());
    let said = home.ok(
        &at("2026-12-03"),
        &[
            "jobs",
            "hours",
            "2",
            "--kind",
            "prep",
            "--date",
            "2026-11-20",
        ],
    );
    assert!(
        said.contains("before the search start 2026-11-30"),
        "{said}"
    );
    assert!(
        said.contains("careerbrew jobs search-start --date 2026-11-20"),
        "{said}"
    );
    assert!(said.contains("logged 2 h prep on 2026-11-20"), "{said}");
    let stored = home.read("jobs/search-hours.jsonl");
    let row: Value = serde_json::from_str(&stored).unwrap();
    assert_eq!(row["day"], "2026-11-20", "{row}");
    assert_eq!(row["kind"], "prep", "{row}");
    assert_eq!(number(&row["hours"]), 2.0, "{row}");
    let early = jobs(&home, "2026-12-03", &["week"]);
    assert_eq!(number(&early["values"]["hours-total"]), 0.0);
    let said = home.ok(
        &at("2026-12-03"),
        &[
            "jobs",
            "hours",
            "2",
            "--kind",
            "apply",
            "--date",
            "2026-12-01",
        ],
    );
    assert!(!said.contains("before the search start"), "{said}");
    let other = Home::new(&[STARTED]);
    let on_start = ["jobs", "hours", "1", "--date", START];
    let said = other.ok(&at("2026-12-03"), &on_start);
    assert!(!said.contains("before the search start"), "{said}");
    let got = jobs(&other, "2026-12-03", &["week"]);
    assert_eq!(number(&got["values"]["hours-total"]), 1.0);
    let drill =
        json!({"item": "x", "score": 0.5, "seconds": 1800, "at": "2026-12-02T15:00:00+00:00"});
    home.write("tutor/attempts.jsonl", &format!("{drill}\n"));
    let got = jobs(&home, "2026-12-03", &["week"]);
    assert_eq!(got["values"]["hours-total"], json!(2.5));
    assert_eq!(got["values"]["drill-score"], json!(0.5));
    let sources = got["sources"].as_object().unwrap();
    assert_eq!(sources.len(), 5);
    for (source, hours) in [
        ("log", 2.0),
        ("cards", 0.0),
        ("drills", 0.5),
        ("exercises", 0.0),
        ("lessons", 0.0),
    ] {
        assert_eq!(number(&sources[source]), hours, "{source}");
    }
    apps(
        &home,
        &[
            ("a", "applied", "2026-12-01"),
            ("a", "screen", "2026-12-15"),
            ("a", "rejected", "2026-12-22"),
            ("b", "onsite", "2026-12-08"),
            ("old", "offer", "2026-01-05"),
        ],
    );
    let got = jobs(&home, "2026-12-27", &["week"]);
    assert_eq!(
        got["funnel"],
        json!({"applied": 2, "screen": 2, "onsite": 1, "offer": 0})
    );
    assert_eq!(got["baseline_funnel"]["offer"], 1);
    assert_eq!(number(&got["values"]["applied-to-screen"]), 1.0);
    assert_eq!(number(&got["values"]["screen-to-onsite"]), 0.5);
    for (stage, rows) in [
        ("applied", [1, 1, 0, 0]),
        ("screen", [0, 1, 1, 0]),
        ("onsite", [0, 1, 0, 0]),
        ("offer", [0, 0, 0, 0]),
    ] {
        let weeks = got["weeks"].as_array().unwrap();
        let found: Vec<i64> = weeks.iter().map(|w| w[stage].as_i64().unwrap()).collect();
        assert_eq!(found, rows, "{stage}");
        assert_eq!(
            found.iter().sum::<i64>(),
            got["funnel"][stage].as_i64().unwrap(),
            "{stage}"
        );
    }
    let home = Home::new(&[STARTED]);
    hours(&home, &[("2026-12-01", 3.0)]);
    let got = jobs(&home, "2026-12-13", &["week"]);
    assert_eq!(number(&got["values"]["hours-per-offer"]), 3.0);
    assert_eq!(number(&got["values"]["weeks-to-offer"]), 2.0);
    assert_eq!(got["change_pct"]["hours-per-offer"], Value::Null);
    assert_eq!(got["change_pct"]["weeks-to-offer"], Value::Null);
    assert_eq!(number(&got["used_pct"]["hours"]), 1.3);
    assert_eq!(number(&got["used_pct"]["weeks"]), 5.1);
    hours(&home, &[("2026-12-01", 10.0)]);
    apps(&home, &[("a", "offer", "2026-12-13")]);
    let got = jobs(&home, "2026-12-20", &["week"]);
    assert_eq!(number(&got["change_pct"]["hours-per-offer"]), -95.7);
    assert_eq!(number(&got["values"]["hours-per-offer"]), 10.0);
    assert_eq!(number(&got["values"]["weeks-to-offer"]), 2.0);
    assert_eq!(got["status"], "offer");
    let home = Home::new(&[STARTED]);
    home.write(
        "settings.yaml",
        "jobs_last_funnel: [40,20,2,1]
",
    );
    apps(&home, &[("sample", "screen", "2026-12-01")]);
    let got = jobs(&home, "2026-12-03", &["metric", "funnel"]);
    assert_eq!(number(&got["baseline_rates"]["screen-to-onsite"]), 0.1);
    assert_eq!(number(&got["current_rates"]["applied-to-screen"]), 1.0);
    assert_eq!(number(&got["current_rates"]["screen-to-onsite"]), 0.0);
    assert_eq!(got["current_rates"]["onsite-to-offer"], Value::Null);
}

#[test]
fn an_offer_clears_both_hours_warnings_after_crossing_them() {
    let home = Home::new(&[("jobs/search.json", r#"{"started":"2026-09-07"}"#)]);
    let days: Vec<_> = (8..=17).map(|day| format!("2026-09-{day:02}")).collect();
    let rows: Vec<_> = days.iter().map(|day| (day.as_str(), 13.0)).collect();
    hours(&home, &rows);
    let week = || jobs(&home, "2026-09-27", &["week"]);
    let before = week();
    assert_eq!(number(&before["values"]["hours-total"]), 130.0);
    apps(&home, &[("a", "offer", "2026-09-20")]);
    let after = week();
    assert_eq!(after["status"], "offer");
    for line in ["past-target-hours", "past-pivot-hours"] {
        assert_eq!(tripped(&before, line)["tripped"], true);
        assert_eq!(tripped(&after, line)["tripped"], false);
    }
}

#[test]
fn pivot_lines_and_targets_follow_the_saved_plan() {
    let home = Home::new(&[STARTED]);
    hours(&home, &[("2026-12-01", 9.0), ("2026-12-08", 9.0)]);
    let names: Vec<String> = (0..10).map(|i| format!("c{i}")).collect();
    let rows: Vec<(&str, &str, &str)> = names
        .iter()
        .map(|c| (c.as_str(), "applied", "2026-12-02"))
        .collect();
    apps(&home, &rows);
    let got = jobs(&home, "2027-04-20", &["week"]);
    let rules = got["lines"].as_array().unwrap();
    assert_eq!(rules.len(), 11);
    for (id, crossed) in [
        ("over-cap", true),
        ("few-screens", true),
        ("no-onsite", true),
        ("past-target", true),
        ("past-pivot", true),
        ("past-target-hours", false),
        ("past-pivot-hours", false),
        ("low-screen-to-onsite", false),
        ("low-onsite-to-offer", false),
        ("low-drill-score", false),
        ("low-card-retention", false),
    ] {
        assert_eq!(tripped(&got, id)["tripped"], crossed, "{id}");
    }
    let early = jobs(&home, "2026-12-09", &["week"]);
    assert_eq!(tripped(&early, "over-cap")["tripped"], false, "{early}");
    let lines = early["lines"].as_array().unwrap();
    assert!(
        lines.iter().all(|line| line["tripped"] == false),
        "{lines:?}"
    );
    for (weeks, day, status, pivot_hours) in [
        (16, "2026-12-27", "pivot", true),
        (12, "2026-11-29", "watch", false),
    ] {
        let home = Home::new(&[("jobs/search.json", "{\"started\": \"2026-09-07\"}")]);
        let from: chrono::NaiveDate = "2026-09-07".parse().unwrap();
        let days: Vec<String> = (0..weeks)
            .map(|i| (from + chrono::Days::new(i * 7)).to_string())
            .collect();
        let rows: Vec<(&str, f64)> = days.iter().map(|d| (d.as_str(), 7.9)).collect();
        hours(&home, &rows);
        let got = jobs(&home, day, &["week"]);
        assert_eq!(got["status"], status);
        assert_eq!(tripped(&got, "past-target-hours")["tripped"], true);
        assert_eq!(tripped(&got, "past-pivot-hours")["tripped"], pivot_hours);
        apps(&home, &[("a", "offer", "2026-09-20")]);
        let got = jobs(&home, day, &["week"]);
        assert_eq!(tripped(&got, "past-target-hours")["tripped"], false);
        assert_eq!(tripped(&got, "past-pivot-hours")["tripped"], false);
    }
    for (saved, target, pivot, source) in [
        (None, (78.0, 13.0), (117.0, 19.5), "factor"),
        (Some((24, json!(5))), (120.0, 24.0), (120.0, 24.0), "plan"),
        (Some((12, json!(5))), (60.0, 12.0), (117.0, 19.5), "plan"),
        (
            Some((24, Value::Null)),
            (78.0, 13.0),
            (117.0, 19.5),
            "factor",
        ),
    ] {
        let home = Home::new(&[STARTED]);
        if let Some((weeks, each)) = saved.clone() {
            switch_plan(&home, START, START, weeks, each);
        }
        let got = jobs(&home, "2026-12-03", &["metric", "hours-per-offer"])["baseline"].clone();
        assert_eq!(got["target_source"], source, "{saved:?}");
        assert_eq!(
            (number(&got["target_hours"]), number(&got["target_weeks"])),
            target,
            "{saved:?}"
        );
        if source == "plan" {
            assert_eq!(
                (number(&got["pivot_hours"]), number(&got["pivot_weeks"])),
                pivot,
                "{saved:?}"
            );
        }
    }
    for (weeks, line, from_week, before, after) in [
        (20, "past-pivot", 24, "2027-05-03", "2027-05-24"),
        (12, "past-target", 16, "2027-03-15", "2027-03-29"),
    ] {
        let home = Home::new(&[("jobs/search.json", "{\"started\": \"2026-12-14\"}")]);
        switch_plan(&home, "2026-12-20", "2027-01-04", weeks, json!(5));
        let got = jobs(&home, before, &["week"]);
        if line == "past-pivot" {
            assert_eq!(number(&got["baseline"]["pivot_weeks"]), 20.0);
        } else {
            assert_eq!(got["weeks"].as_array().unwrap().len(), 14);
        }
        assert_eq!(tripped(&got, line)["tripped"], false, "{line}");
        assert_ne!(got["status"], "pivot", "{line}");
        assert_eq!(tripped(&got, line)["from_week"], from_week, "{line}");
        let got = jobs(&home, after, &["week"]);
        assert_eq!(tripped(&got, line)["tripped"], true, "{line}");
        assert_eq!(got["status"] == "pivot", line == "past-pivot", "{line}");
    }
}

#[test]
fn week_22_of_a_24_week_plan_is_still_on_the_plan() {
    let home = Home::new(&[STARTED]);
    switch_plan(&home, START, START, 24, json!(5));
    hours(&home, &[("2026-12-01", 4.0)]);
    let day = "2027-04-26";
    let got = jobs(&home, day, &["week"]);
    for (key, want) in [
        ("target_weeks", 24.0),
        ("pivot_weeks", 24.0),
        ("target_hours", 120.0),
        ("pivot_hours", 120.0),
    ] {
        assert_eq!(number(&got["baseline"][key]), want, "{key}");
    }
    let comparisons = &got["comparisons"];
    assert_eq!(number(&comparisons["weeks-to-offer"]["pivot"]), 24.0);
    assert_eq!(number(&comparisons["hours-per-offer"]["pivot"]), 120.0);
    for line in ["past-pivot", "past-target", "past-pivot-hours"] {
        assert_eq!(tripped(&got, line)["tripped"], false, "{line}");
    }
    assert_ne!(got["status"], "pivot");
    home.ok(&at(day), &["jobs", "week"]);
    let page: Value = serde_json::from_str(&home.read("out/reports/latest.json")).unwrap();
    let done = page["done"].as_array().unwrap();
    let weeks = done.iter().find(|item| item["id"] == "weeks").unwrap();
    let label = weeks["label"].as_str().unwrap();
    assert!(
        label.contains("target 24 from the saved plan, pivot over 24"),
        "{label}"
    );
    let past = jobs(&home, "2027-05-17", &["week"]);
    assert_eq!(tripped(&past, "past-pivot")["tripped"], true);
    assert_eq!(tripped(&past, "past-target")["tripped"], true);
    assert_eq!(
        tripped(&past, "past-pivot")["rule"],
        "past week 24 with no offer: past the saved plan's pivot, pivot the approach"
    );
    assert_eq!(past["status"], "pivot");
}

#[test]
fn a_short_plan_pivots_at_twice_better_than_the_baseline() {
    let home = Home::new(&[STARTED]);
    switch_plan(&home, START, START, 12, json!(5));
    let got = jobs(&home, "2027-04-26", &["week"]);
    for (key, want) in [
        ("target_weeks", 12.0),
        ("pivot_weeks", 19.5),
        ("target_hours", 60.0),
        ("pivot_hours", 117.0),
    ] {
        assert_eq!(number(&got["baseline"][key]), want, "{key}");
    }
    let line = tripped(&got, "past-pivot");
    assert_eq!(line["from_week"], 20);
    assert_eq!(
        line["rule"],
        "past week 19.5 with no offer: under 2x better, pivot the approach"
    );
    assert_eq!(line["tripped"], true);
    assert_eq!(got["status"], "pivot");
}

#[test]
fn only_an_interview_spends_a_company_and_makes_a_loop() {
    let report = "# Evaluation: Example Shop — Staff Engineer\n\n**URL:** https://jobs.example.com/1\n**Score:** 4.6/5\n";
    let home = Home::new(&[STARTED, ("career-ops/reports/001-example-shop.md", report)]);
    let day = "2026-12-07";
    home.write(
        "career-ops/reports/002-northwind.md",
        &report.replace("Example Shop", "Northwind"),
    );
    let plan = |home: &Home| jobs(home, day, &["strategy"]);
    home.ok(&at(day), &["jobs", "choose", "1", "dream"]);
    apps(
        &home,
        &[
            ("Example Shop", "applied", "2026-12-01"),
            ("Example Shop", "rejected", "2026-12-02"),
        ],
    );
    let got = plan(&home);
    assert_eq!(
        column(&got["tiers"]["dream"], "company"),
        ["Example Shop"],
        "the choice stays"
    );
    assert_eq!(got["used_this_season"], json!([]));
    assert_eq!(got["pass_rates"]["practice"]["loops"], 0);
    apps(
        &home,
        &[
            ("example shop", "screen", "2026-12-01"),
            ("Example Shop", "rejected", "2026-12-02"),
        ],
    );
    let got = plan(&home);
    assert_eq!(got["tiers"]["dream"], json!([]));
    assert_eq!(got["used_this_season"], json!(["Example Shop"]));
    let names: Vec<_> = ["tiers", "suggested"]
        .into_iter()
        .flat_map(|group| got[group].as_object().unwrap().values())
        .flat_map(|rows| column(rows, "company"))
        .map(str::to_lowercase)
        .collect();
    assert!(!names.iter().any(|name| name == "example shop"));
    assert!(names.iter().any(|name| name == "northwind"));
    let mut rows: Vec<(&str, &str, &str)> = Vec::new();
    for name in ["A", "B", "C"] {
        rows.extend([
            (name, "applied", "2026-12-01"),
            (name, "rejected", "2026-12-02"),
        ]);
    }
    rows.extend([("D", "onsite", "2026-12-03"), ("E", "offer", "2026-12-04")]);
    rows.extend([
        ("F", "screen", "2026-12-01"),
        ("F", "withdrawn", "2026-12-02"),
    ]);
    apps(&home, &rows);
    let got = plan(&home);
    assert_eq!(
        got["pass_rates"]["practice"],
        json!({"loops": 3, "pass_rate": 0.667})
    );
    assert_eq!(jobs(&home, day, &["week"])["funnel"]["screen"], 3);
    let old = [
        ("Northwind", "screen", "2025-11-01"),
        ("Northwind", "rejected", "2026-01-10"),
    ];
    let again = [
        ("Northwind", "rejected", "2026-12-01"),
        ("Northwind", "applied", "2026-11-20"),
    ];
    for (rows, day, used) in [
        (old.to_vec(), "2026-12-07", true),
        (old.to_vec(), "2027-01-11", false),
        ([&again[..], &old[..]].concat(), "2027-01-11", false),
        (
            vec![("Northwind", "rejected", "2026-06-01")],
            "2026-12-07",
            false,
        ),
    ] {
        apps(&home, &rows);
        let got = jobs(&home, day, &["strategy"])["used_this_season"].clone();
        let want = if used {
            json!(["Northwind"])
        } else {
            json!([])
        };
        assert_eq!(got, want, "{rows:?} on {day}");
    }
    let head = "| # | Date | Company | Role | Score | Status | PDF | Report | Notes |\n|---|---|---|---|---|---|---|---|---|\n";
    let row = |n: u8, company: &str, state: &str| {
        format!(
            "| {n} | 2026-11-2{n} | {company} | Staff | 4.6/5 | {state} | ❌ | — | synthetic |\n"
        )
    };
    let home = Home::new(&[STARTED]);
    for (n, company) in [(1, "Northwind"), (2, "Contoso"), (3, "Fabrikam")] {
        let name = format!("career-ops/reports/00{n}-x.md");
        home.write(&name, &report.replace("Example Shop", company));
    }
    let tracker = [
        row(1, "Northwind", "Rejected"),
        row(2, "Contoso", "Rejected"),
        row(3, "Fabrikam", "Discarded"),
    ]
    .concat();
    home.write(
        "career-ops/data/applications.md",
        &format!("{head}{tracker}"),
    );
    home.write(
        "career-ops/data/status-log.tsv",
        "1\t2026-11-24\tEvaluated\tApplied\tset-status\t\n1\t2026-12-01\tApplied\tRejected\tset-status\t\n2\t2026-11-24\tEvaluated\tApplied\tset-status\t\n2\t2026-11-28\tApplied\tResponded\tset-status\t\n2\t2026-12-02\tResponded\tRejected\tset-status\t\n3\t2026-11-26\tApplied\tDiscarded\tclose-stale\t\n",
    );
    assert_eq!(
        jobs(&home, day, &["strategy"])["used_this_season"],
        json!(["Contoso"])
    );
}

#[test]
fn the_study_plan_and_the_week_page_follow_the_saved_target() {
    // A 34-week, 3-hour study plan moves only the week pivot (issue 763).
    let home = Home::new(&[("jobs/search.json", "{\"started\": \"2026-07-20\"}")]);
    switch_plan(&home, "2026-07-20", START, 34, json!(3));
    let got = jobs(&home, "2026-12-13", &["week"]);
    assert!(number(&got["weeks_elapsed"]) > 19.5, "{got}");
    for (key, want) in [
        ("target_weeks", 34.0),
        ("pivot_weeks", 34.0),
        ("target_hours", 102.0),
        ("pivot_hours", 117.0),
    ] {
        assert_eq!(number(&got["baseline"][key]), want, "{key}");
    }
    assert_eq!(tripped(&got, "past-pivot")["tripped"], false);
    assert_ne!(got["status"], "pivot");
    let days: Vec<String> = (13..21).map(|day| format!("2026-12-{day}")).collect();
    let rows: Vec<(&str, f64)> = days.iter().map(|day| (day.as_str(), 15.0)).collect();
    hours(&home, &rows);
    let over = jobs(&home, "2026-12-21", &["week"]);
    assert_eq!(number(&over["values"]["hours-total"]), 120.0);
    assert!(number(&over["values"]["weeks-to-offer"]) < 34.0, "{over}");
    assert_eq!(tripped(&over, "past-pivot-hours")["tripped"], true);
    assert_eq!(over["status"], "pivot");
    // 126.4 h with no offer is past both hour lines, and the page says so.
    let home = Home::new(&[("jobs/search.json", "{\"started\": \"2026-09-07\"}")]);
    let from: chrono::NaiveDate = "2026-09-07".parse().unwrap();
    let days: Vec<String> = (0..16)
        .map(|i| (from + chrono::Days::new(i * 7)).to_string())
        .collect();
    let rows: Vec<(&str, f64)> = days.iter().map(|day| (day.as_str(), 7.9)).collect();
    hours(&home, &rows);
    let got = jobs(&home, "2026-12-27", &["week"]);
    let total = number(&got["values"]["hours-total"]);
    assert!((total - 126.4).abs() < 1e-6, "{got}");
    assert_eq!(tripped(&got, "past-target-hours")["tripped"], true);
    assert_eq!(tripped(&got, "past-pivot")["tripped"], false);
    assert_eq!(got["status"], "pivot");
    let page = week_page(&home, "2026-12-27");
    let blockers = column(&page["blockers"], "label");
    let crossed = "Pivot line crossed: past-pivot-hours";
    assert!(blockers.contains(&crossed), "{blockers:?}");
    // Week 15 is past the 3x week 13 and inside the plan's 24 weeks.
    let home = Home::new(&[STARTED]);
    switch_plan(&home, START, START, 24, json!(5));
    hours(&home, &[("2026-12-01", 16.0)]);
    let day = "2027-03-08";
    let got = jobs(&home, day, &["week"]);
    let line = tripped(&got, "past-target");
    assert_eq!(line["tripped"], false);
    assert_eq!(line["from_week"], 25);
    let rule = "past week 24 with no offer: the saved plan's target is missed";
    assert_eq!(line["rule"], rule);
    let rule = "over 120 h with no offer: the saved plan's hours target is missed";
    assert_eq!(tripped(&got, "past-target-hours")["rule"], rule);
    let page = week_page(&home, day);
    for (id, said) in [
        ("hours", "target 120 from the saved plan"),
        ("weeks", "target 24 from the saved plan"),
    ] {
        let done = page["done"].as_array().unwrap();
        let item = done.iter().find(|item| item["id"] == id).expect(id);
        let label = item["label"].as_str().unwrap();
        assert!(label.contains(said), "{label}");
    }
    let shown = command_center(&home, day);
    assert_eq!(number(&shown["hours"]["target_total"]), 120.0);
}

fn week_page(home: &Home, day: &str) -> Value {
    home.ok(&at(day), &["jobs", "week"]);
    serde_json::from_str(&home.read("out/reports/latest.json")).unwrap()
}

fn command_center(home: &Home, day: &str) -> Value {
    let now = format!("{day}T10:00:00");
    let (status, body) = home.get(&now, "/api/jobs/search").expect("native");
    assert_eq!(status, 200, "{body}");
    body
}

#[test]
fn the_weekly_target_is_the_saved_plans_hours_for_that_week() {
    let settings = "{\"started\": \"2026-11-30\", \"hours_per_week\": 8}";
    let home = Home::new(&[("jobs/search.json", settings)]);
    let plan = |first: u32| {
        let weeks: Vec<Value> = [
            ("2026-11-30", first),
            ("2026-12-07", 5),
            ("2026-12-14", 8),
            ("2026-12-21", 8),
        ]
        .iter()
        .zip(1..)
        .map(|((date, hours), week)| {
            json!({"week": week, "date": date, "stage": "Study", "hours": hours})
        })
        .collect();
        let body = json!({"version": 1, "companies": [], "weeks": weeks});
        home.write("out/reports/job-switch-2026-11-30.json", &body.to_string());
    };
    let over = || {
        let problems = command_center(&home, START)["switch"]["plan_problems"].to_string();
        problems.contains("over your limit")
    };
    plan(5);
    for (day, want) in [
        ("2026-11-27", 5.0),
        ("2026-11-30", 5.0),
        ("2026-12-13", 5.0),
        ("2026-12-14", 8.0),
        ("2027-01-29", 8.0),
    ] {
        let got = jobs(&home, day, &["week"]);
        let week = &got["comparisons"]["hours-week"];
        assert_eq!(number(&week["target"]), want, "{day}");
        assert_eq!(number(&got["pace"]["plan"]), want, "{day}");
        assert_eq!(number(&week["pivot"]), 8.0, "{day}");
    }
    assert!(!over());
    plan(10);
    let got = jobs(&home, START, &["week"]);
    assert_eq!(number(&got["comparisons"]["hours-week"]["target"]), 8.0);
    assert!(over(), "the Command center names the week");
}

#[test]
fn the_week_events_and_the_job_switch_track_keep_only_what_they_should() {
    let home = Home::new(&[]);
    let on = [("CAREERBREW_EVENTS", "on")];
    let day = at("2026-12-01");
    let log = [
        "jobs",
        "hours",
        "1",
        "--kind",
        "apply",
        "--date",
        "2026-12-01",
    ];
    for args in [&["jobs", "search-start", "--date", START][..], &log] {
        let (code, out, err) = home.run_with(&day, &on, args);
        assert_eq!(code, 0, "{out}{err}");
    }
    let sent: Vec<Value> = home
        .read("logs/events.jsonl")
        .lines()
        .map(|line| {
            let row: Value = serde_json::from_str(line).unwrap();
            careerbrew_reports::telemetry::to_event(&row, "id", "")
        })
        // The command's own `cli.run` row aside, nothing else may be sent.
        .filter(|event| !event.is_null() && event["event"] != "cli.run")
        .collect();
    let names: Vec<&Value> = sent.iter().map(|event| &event["event"]).collect();
    assert_eq!(names, ["search.start", "search.hours"]);
    let text_keys = ["action", "app_version", "os", "arch", "runtime"];
    for event in &sent {
        for (key, value) in event["properties"].as_object().unwrap() {
            let allowed = text_keys.contains(&key.as_str());
            assert!(
                value.is_boolean() || value.is_number() || allowed,
                "{key}: {value}"
            );
        }
    }
    // A drill times itself, so the track asks to log only untimed work (issue 824).
    let job = [("CAREERBREW_WORK_ARGS", "job")];
    let (code, out, err) = home.run_with(&day, &job, &["day", "run", "--json"]);
    assert_eq!(code, 0, "{out}{err}");
    let plan: Value = serde_json::from_str(&out).unwrap();
    let done = plan["mode"]["tracks"][0]["done_when"].as_str().unwrap();
    assert!(done.contains("times itself"), "{done}");
    assert!(done.contains("only untimed work"), "{done}");
    let doc = include_str!("../../../skills/careerbrew-work-day/tracks.md");
    assert!(!doc.contains("Log the time with `careerbrew jobs hours <h>`"));
    assert!(doc.contains("log only untimed work"));
    let row = json!({"item": "x", "score": 1, "seconds": 1800, "at": "2026-12-01T15:00:00+00:00"});
    home.write("tutor/attempts.jsonl", &format!("{row}\n"));
    let got = jobs(&home, "2026-12-02", &["week"]);
    // The hour logged above, plus the half hour on the drill's own clock.
    assert_eq!(number(&got["values"]["hours-total"]), 1.5);
}

// Intentional Python difference (#1317): only the per-offer comparison scales.
#[test]
fn offer_cost_uses_saved_offers_without_rewriting_the_plan() {
    let home = Home::new(&[STARTED]);
    switch_plan(&home, START, START, 12, json!(5));
    let path = "out/reports/job-switch-2026-11-30.json";
    let before = home.read(path);
    hours(&home, &[("2026-12-01", 15.0); 10]);
    apps(&home, &[("a", "offer", "2026-12-10")]);
    let day = "2026-12-11";
    for (offers, divisor) in [(2, 2.0), (0, 1.0), (1, 1.0)] {
        home.write(
            "jobs/search.json",
            &json!({"started":START,"baseline_hours":300,
            "baseline_funnel":{"applied":10,"screen":8,"onsite":4,"offer":offers}})
            .to_string(),
        );
        let metric = jobs(&home, day, &["metric", "hours-per-offer"]);
        assert_eq!(number(&metric["value"]), 150.0);
        assert_eq!(
            number(&metric["change_pct"]),
            if offers == 2 { 0.0 } else { -50.0 }
        );
        let week = jobs(&home, day, &["week"]);
        let rows = &week["comparisons"];
        assert_eq!(metric["comparison"], rows["hours-per-offer"]);
        for (key, total) in [("baseline", 300.0), ("target", 60.0), ("pivot", 150.0)] {
            assert_eq!(number(&metric["comparison"][key]), total / divisor);
            assert_eq!(number(&rows["hours-total"][key]), total);
        }
        if offers == 2 {
            assert_eq!(metric["unit"], "hours per offer");
            home.ok(&at(day), &["jobs", "week"]);
            let page: Value = serde_json::from_str(&home.read("out/reports/latest.json")).unwrap();
            let label = page["done"][0]["label"].as_str().unwrap();
            assert!(
                label.contains("Hours per offer: 150")
                    && label.contains("baseline 150, target 30 from the saved plan, pivot over 75"),
                "{label}"
            );
        }
        assert_eq!(home.read(path), before);
    }
    // Historical logs can populate the funnel display, but cannot change
    // the denominator of a plan without a saved baseline funnel.
    home.write(
        "jobs/search.json",
        &json!({"started":START,"baseline_hours":300}).to_string(),
    );
    apps(
        &home,
        &[("a", "offer", "2026-11-01"), ("b", "offer", "2026-11-02")],
    );
    let week = jobs(&home, day, &["week"]);
    assert_eq!(week["baseline_funnel"]["offer"], 2);
    assert_eq!(
        number(&week["comparisons"]["hours-per-offer"]["baseline"]),
        300.0
    );
    assert_eq!(week["change_pct"]["hours-per-offer"], Value::Null);
    assert_eq!(home.read(path), before);
}

#[test]
fn before_the_first_offer_the_page_and_metric_use_the_rule_limits() {
    let home = Home::new(&[(
        "jobs/search.json",
        r#"{"started":"2026-11-30","baseline_hours":300,"baseline_funnel":{"applied":10,"screen":8,"onsite":4,"offer":2}}"#,
    )]);
    hours(&home, &[("2026-12-01", 10.0); 10]);
    let day = "2026-12-11";
    let week = jobs(&home, day, &["week"]);
    let metric = jobs(&home, day, &["metric", "hours-per-offer"]);
    assert_eq!(number(&metric["value"]), 100.0);
    assert_eq!(metric["change_pct"], Value::Null);
    assert_eq!(tripped(&week, "past-target-hours")["tripped"], false);
    assert_eq!(tripped(&week, "past-pivot-hours")["tripped"], false);
    assert_eq!(number(&metric["comparison"]["pivot"]), 150.0);
    assert_eq!(metric["comparison"], week["comparisons"]["hours-total"]);
    assert_eq!(metric["unit"], "hours");
    home.ok(&at(day), &["jobs", "week"]);
    let page: Value = serde_json::from_str(&home.read("out/reports/latest.json")).unwrap();
    let row = &page["done"][0];
    assert_eq!(
        row["label"],
        "Hours so far: 100.0 (baseline 300 for the whole search, target 100, pivot over 150)"
    );
    assert!(!row.to_string().contains("per offer"), "{row}");
}

#[test]
fn multiple_offers_do_not_relabel_an_unknown_previous_offer_count() {
    let home = Home::new(&[STARTED]);
    hours(&home, &[("2026-12-01", 10.0)]);
    apps(
        &home,
        &[("a", "offer", "2026-12-02"), ("b", "offer", "2026-12-03")],
    );
    home.ok(&at("2026-12-04"), &["jobs", "week"]);
    let page: Value = serde_json::from_str(&home.read("out/reports/latest.json")).unwrap();
    let label = page["done"][0]["label"].as_str().unwrap();
    assert!(
        label.contains("Hours per offer: 5")
            && label.contains("baseline 234 for the whole earlier search"),
        "{label}"
    );
}

/// A saved plan of 20 weeks from `START`: study first, one stage from week 13.
fn study_first(home: &Home, stage: &str, week_13: &str) {
    let from: chrono::NaiveDate = START.parse().unwrap();
    let rows: Vec<Value> = (0..20)
        .map(|n| {
            let date = (from + chrono::Days::new(n * 7)).to_string();
            let date = if n == 12 { week_13.to_owned() } else { date };
            let stage = if n < 12 { "Foundations" } else { stage };
            json!({"week": n + 1, "date": date, "stage": stage, "hours": 5})
        })
        .collect();
    let body = json!({"version": 1, "companies": [], "weeks": rows});
    home.write("out/reports/job-switch-2026-11-30.json", &body.to_string());
}

/// Week 13 of the plan above.
const WEEK_13: &str = "2027-02-22";

/// Issue 1103: the funnel windows count from the plan's first application week.
#[test]
fn a_study_first_plan_counts_the_funnel_windows_from_its_applications() {
    let home = Home::new(&[STARTED]);
    study_first(&home, "  Top   PICK ", WEEK_13);
    let names: Vec<String> = (0..10).map(|i| format!("c{i}")).collect();
    let rows: Vec<(&str, &str, &str)> = names
        .iter()
        .map(|c| (c.as_str(), "applied", WEEK_13))
        .collect();
    apps(&home, &rows);
    for (line, week, before, after) in [
        ("few-screens", 16, "2027-03-14", "2027-03-15"),
        ("no-onsite", 20, "2027-04-11", "2027-04-12"),
    ] {
        for (day, crossed) in [(before, false), (after, true)] {
            let got = jobs(&home, day, &["week"]);
            let got = tripped(&got, line);
            assert_eq!(got["tripped"], crossed, "{line} {day}");
            assert_eq!(got["from_week"], week, "{line}");
            let rule = got["rule"].as_str().unwrap();
            assert!(rule.starts_with(&format!("by week {week}, ")), "{rule}");
        }
    }
    // Weeks 10 and 12 of the study phase: no warning and no action.
    for day in ["2027-02-01", "2027-02-15"] {
        let got = jobs(&home, day, &["week"]);
        assert_eq!(tripped(&got, "no-onsite")["tripped"], false, "{day}");
        let next = command_center(&home, day)["next"].to_string();
        assert!(!next.contains("line-no-onsite"), "{next}");
    }
    // The report page and the next actions name the same week.
    let day = "2027-04-12";
    home.ok(&at(day), &["jobs", "week"]);
    let page = home.read("out/reports/latest.json");
    assert!(page.contains("by week 20, no onsite"), "{page}");
    // The next action names the first crossed line, `few-screens` here.
    let next = command_center(&home, day)["next"].to_string();
    assert!(next.contains("by week 16, 10+ applications"), "{next}");
    for said in [&page, &next] {
        assert!(!said.contains("by week 10"), "{said}");
        assert!(!said.contains("by week 6,"), "{said}");
    }
}

#[test]
fn a_plan_with_no_application_stage_or_a_damaged_one_keeps_the_fixed_weeks() {
    let fixed = |home: &Home, why: Option<&str>| {
        let got = jobs(home, "2027-02-01", &["week"]);
        for (line, week) in [("few-screens", 6), ("no-onsite", 10)] {
            let got = tripped(&got, line);
            assert_eq!(got["from_week"], week, "{line}");
            let rule = got["rule"].as_str().unwrap();
            match why {
                Some(why) => assert!(rule.contains(why), "{rule}"),
                None => assert!(!rule.contains("fixed weeks"), "{rule}"),
            }
        }
        assert_eq!(tripped(&got, "no-onsite")["tripped"], true);
    };
    let home = Home::new(&[STARTED]);
    fixed(&home, None);
    study_first(&home, "Portfolio", WEEK_13);
    fixed(&home, None);
    study_first(&home, "Applications", "someday");
    fixed(&home, Some("an application week has no readable date"));
    home.write("out/reports/job-switch-2026-11-30.json", "{broken");
    fixed(&home, Some("the newest job-switch file cannot be read"));
}

/// #1978: macOS ends `TMPDIR` with `/`, so a data folder under it holds `//`.
#[test]
fn a_repeated_slash_in_the_data_folder_path_is_not_refused() {
    let home = Home::new(&[STARTED]);
    let spelled = format!("{}//data/", home.base.display());
    for args in [
        &["jobs", "strategy"][..],
        &["interview", "Example Shop", "--level", "5"],
    ] {
        let (code, out, err) =
            home.run_with(&at("2026-12-07"), &[("CAREERBREW_HOME", &spelled)], args);
        assert_eq!(code, 0, "{args:?}: {out}{err}");
    }
    assert!(home.data.join("out/strategy.md").is_file());
}

/// #1978: a Mac's `TMPDIR` is below `/var`, a link to `/private/var`. A data
/// folder reached through such a link is not a linked plugin folder.
#[test]
fn a_linked_parent_of_the_data_folder_does_not_refuse_the_day_plan() {
    let home = Home::new(&[]);
    let source = home.base.join("steps-co");
    std::fs::create_dir(&source).unwrap();
    std::fs::write(
        source.join("careerbrew-plugin.yaml"),
        "name: steps-co\nversion: 1.0.0\nwork_steps: [/review-prs]\n",
    )
    .unwrap();
    let (code, out, err) = home.run_with(
        &at("2026-12-07"),
        &[],
        &["plugin", "add", source.to_str().unwrap()],
    );
    assert_eq!(code, 0, "{out}{err}");
    let link = home.base.join("linked");
    std::os::unix::fs::symlink(&home.base, &link).unwrap();
    let spelled = format!("{}/data", link.display());
    let (code, out, err) = home.run_with(
        &at("2026-12-07"),
        &[("CAREERBREW_HOME", &spelled)],
        &["day", "run", "--json"],
    );
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("/review-prs"), "{out}");
}

/// #1978: a link above the data folder is normal. The data folder, its `plugins` folder or
/// one plugin being a link is not: the native day plan leaves it (exit 64).
#[test]
fn a_linked_data_or_plugin_folder_still_refuses_the_day_plan() {
    for linked in ["data", "data/plugins", "data/plugins/steps-co"] {
        let home = Home::new(&[]);
        let source = home.base.join("steps-co");
        std::fs::create_dir(&source).unwrap();
        std::fs::write(
            source.join("careerbrew-plugin.yaml"),
            "name: steps-co\nversion: 1.0.0\nwork_steps: [/review-prs]\n",
        )
        .unwrap();
        let (code, out, err) = home.run_with(
            &at("2026-12-07"),
            &[],
            &["plugin", "add", source.to_str().unwrap()],
        );
        assert_eq!(code, 0, "{linked}: {out}{err}");
        let folder = home.base.join(linked);
        let moved = home.base.join("moved");
        std::fs::rename(&folder, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &folder).unwrap();
        let (code, out, err) = home.run_with(&at("2026-12-07"), &[], &["day", "run", "--json"]);
        assert_eq!(code, 64, "{linked}: {out}{err}");
    }
}

// Intentional differences from Python (#3344). Pending screens used to count as failures.
#[test]
fn pending_screens_do_not_tell_the_owner_to_stop() {
    let home = Home::new(&[]);
    for company in ["Fixture One", "Fixture Two"] {
        home.ok(&at(START), &["jobs", "log", company, "practice", "screen"]);
    }
    let output = home.ok(&at(START), &["review", "--html"]);
    for text in [output, home.read("out/dashboard.html")] {
        assert!(!text.contains("Stop applying"));
    }
    let row: Value = serde_json::from_str(home.read("review.jsonl").trim()).unwrap();
    assert_eq!(row["status"]["practice_pass_rate"], "no-data");
    assert_eq!(
        jobs(&home, START, &["strategy"])["pass_rates"]["practice"],
        json!({"loops":0,"pass_rate":null})
    );

    // A completed five-employer search still gets the same advice.
    apps(
        &home,
        &[
            ("One", "onsite", START),
            ("Two", "offer", START),
            ("Three", "onsite", START),
            ("Four", "screen", START),
            ("Four", "rejected", START),
            ("Five", "screen", START),
            ("Five", "withdrawn", START),
        ],
    );
    assert_eq!(
        jobs(&home, START, &["strategy"])["pass_rates"]["practice"],
        json!({"loops":5,"pass_rate":0.6})
    );
    home.ok(&at(START), &["review", "--html"]);
    let log = home.read("review.jsonl");
    let last: Value = serde_json::from_str(log.lines().last().unwrap()).unwrap();
    assert_eq!(last["status"]["practice_pass_rate"], "KEEP");
}

#[test]
fn a_second_application_keeps_the_open_screen_for_review_and_strategy() {
    let home = Home::new(&[]);
    apps(
        &home,
        &[
            ("Fixture Shop", "screen", START),
            ("Fixture Shop Inc.", "applied", "2026-12-01"),
            ("Fixture Shop", "rejected", "2026-12-02"),
        ],
    );
    let day = "2026-12-02";
    home.ok(&at(day), &["review", "--html"]);
    let row: Value = serde_json::from_str(home.read("review.jsonl").trim()).unwrap();
    assert_eq!(row["values"]["practice_pass_rate"], 0.0);
    assert_eq!(row["status"]["practice_pass_rate"], "PIVOT");
    assert_eq!(
        jobs(&home, day, &["strategy"])["pass_rates"]["practice"],
        json!({"loops":1,"pass_rate":0.0})
    );
}

#[test]
fn a_six_week_break_also_delays_the_later_pivot() {
    let home = Home::new(&[STARTED]);
    switch_plan(&home, START, START, 17, json!(5));
    let path = "out/reports/job-switch-2026-11-30.json";
    home.write(path, &home.read(path).replace("2027-03-22", "2027-05-03"));
    for (day, missed, pivot) in [
        ("2027-05-03", false, false),
        ("2027-05-10", true, false),
        ("2027-05-26", true, false),
        ("2027-05-27", true, true),
    ] {
        let week = jobs(&home, day, &["week"]);
        assert_eq!(tripped(&week, "past-target")["tripped"], missed, "{day}");
        let line = tripped(&week, "past-pivot");
        assert_eq!(line["from_week"], 26);
        assert_eq!(line["tripped"], pivot, "{day}");
    }
}

// Python counted the break as week two.
#[test]
fn a_break_does_not_use_up_the_last_planned_week() {
    let home = Home::new(&[(
        "jobs/search.json",
        r#"{"started":"2026-12-21","baseline_weeks":4}"#,
    )]);
    home.write(
        "out/reports/job-switch-2026-12-21.json",
        r#"{"version":1,"weeks":[
        {"week":2,"date":"2027-01-04","hours":5},
        {"week":1,"date":"2026-12-21","hours":5}]}"#,
    );
    for day in ["2027-01-04", "2027-01-10", "2027-01-11"] {
        let week = jobs(&home, day, &["week"]);
        for id in ["past-target", "past-pivot"] {
            let line = tripped(&week, id);
            assert_eq!(line["from_week"], 4);
            assert_eq!(line["tripped"], day == "2027-01-11");
        }
    }
}

// Python ignored search-start and returned zeros or the older setting.
#[test]
fn funnel_uses_the_search_start_baseline() {
    let home = Home::new(&[]);
    let day = "2026-12-01";
    home.ok(
        &at(day),
        &[
            "jobs",
            "search-start",
            "--date",
            day,
            "--baseline-funnel",
            "40,20,2,1",
        ],
    );
    for both in [false, true] {
        if both {
            home.ok(
                &at(day),
                &["config", "set", "jobs_last_funnel", "40,10,4,1"],
            );
        }
        let result = jobs(&home, day, &["metric", "funnel"]);
        assert_eq!(
            result["baseline"],
            json!({"applied":40,"screen":20,"onsite":2,"offer":1})
        );
        assert_eq!(result["focus_stage"], "screen-to-onsite");
        assert_eq!(result["baseline_source"], "search-start");
        assert_eq!(result["baseline_rates"]["screen-to-onsite"], 0.1);
        let plan = jobs(&home, day, &["plan"]);
        assert!(plan["weeks"][0]["steps"]
            .to_string()
            .contains("screen-to-onsite: rehearse"));
    }
    home.write("settings.yaml", "jobs_last_funnel: [1,2]\n");
    for args in [
        &["jobs", "metric", "funnel", "--json"][..],
        &["jobs", "plan", "--json"],
    ] {
        let (code, out, err) = home.run(&at(day), args);
        assert_eq!(code, 0, "{err}");
        assert!(out.contains("screen-to-onsite"));
        assert_eq!(err.lines().count(), 1);
        assert!(
            err.contains("jobs_last_funnel") && err.contains("search-start"),
            "{err}"
        );
    }
}

// Python counted both postings in the advice.
#[test]
fn practice_counts_one_employer_but_keeps_both_roles() {
    let home = Home::new(&[]);
    for (id, company, role) in [
        ("1", "Fixture Shop", "Engineer"),
        ("2", "fixture shop Inc.", "Lead"),
    ] {
        home.write(&format!("career-ops/reports/00{id}-role.md"),
            &format!("# Evaluation: {company} — {role}\n\n**URL:** https://jobs.example.com/{id}\n**Score:** 4.6/5\n"));
        home.ok(&at(START), &["jobs", "choose", id, "practice"]);
    }
    let strategy = jobs(&home, START, &["strategy"]);
    assert_eq!(strategy["tiers"]["practice"].as_array().unwrap().len(), 2);
    assert!(strategy["steps"]
        .to_string()
        .contains("apply to 1 practice company;"));
}
