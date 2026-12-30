//! Command center contracts and
//! issues 708, 715 and 721 on the web front (#1812). Synthetic data only.
//! One test: the front reads process-wide variables.
mod port_home;
use port_home::{column, Home};
use serde_json::{json, Value};
use std::time::{Duration, SystemTime};

const NOW: &str = "2026-12-07T10:00:00";
const PATH: &str = "/api/jobs/search";
const SWITCH: &str = "out/reports/job-switch-2026-12-02.json";
const GOAL: (&str, &str) = (
    "goals.yaml",
    "queue:\n- {title: 'Staff engineer, remote', kind: job-search, date: '2027-04-05'}\n",
);
const STARTED: (&str, &str) = ("jobs/search.json", "{\"started\": \"2026-11-30\"}");

#[track_caller]
fn center(home: &Home, now: &str) -> Value {
    let (status, body) = home.get(now, PATH).expect("served natively");
    assert_eq!(status, 200, "{body}");
    body
}

#[track_caller]
fn switch(home: &Home, file: &Value) -> Value {
    home.write(SWITCH, &file.to_string());
    center(home, NOW)["switch"].clone()
}

fn action<'a>(got: &'a Value, id: &str) -> &'a Value {
    let next = got["next"].as_array().unwrap();
    next.iter().find(|a| a["id"] == id).expect(id)
}

fn fit(pay: u8, ai: u8, dev: u8, world: u8) -> Value {
    json!({"pay": pay, "ai": ai, "dev": dev, "world": world, "remote": 2})
}

fn row(company: &str, fit: Value) -> Value {
    json!({"company": company, "fit": fit, "canada": "yes", "canada_url": "https://jobs.example.com/c"})
}

fn report(home: &Home, num: u8, company: &str, score: &str) {
    let text = format!(
        "# Evaluation: {company} — Staff Engineer\n\n**URL:** https://jobs.example.com/{num}\n**Score:** {score}\n"
    );
    let name = company.to_lowercase().replace(' ', "-");
    home.write(&format!("career-ops/reports/{num:03}-{name}.md"), &text);
}

fn age(home: &Home, name: &str, seconds: u64) {
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    let file = std::fs::File::open(home.data.join(name)).unwrap();
    file.set_modified(time).unwrap();
}

fn stage(company: &str, stage: &str, day: &str) -> String {
    let row = json!({"company": company, "tier": "target", "stage": stage,
        "at": format!("{day}T15:00:00+00:00"), "origin": "user"});
    format!("{row}\n")
}

#[test]
fn the_command_center_cases() {
    follow_ups_rank_by_wait_at_every_size();
    action_rows_preserve_offer_and_onsites();
    oldest_application_still_gets_a_follow_up();
    empty_steps_match_the_funnel_metric();
    empty_and_timeline();
    openings_and_follow_ups();
    scans();
    ranking_and_weeks();
    job_switch_checks();
    tracker_only_pipeline();
    linked_interview();
    follow_ups_and_spent_marks();
    stale_strategy_and_closed_postings();
    tracker_invalidates_strategy();
    broken_switch_views();
    page_rows();
    switch_rows();
    plan_rows();
}

// Intentional Python difference (#3398): rank by wait even when every row fits.
fn follow_ups_rank_by_wait_at_every_size() {
    let now = "2027-01-11T18:00:00";
    let started = ("jobs/search.json", r#"{"started":"2027-01-01"}"#);
    for size in [3, 12, 13] {
        let home = Home::new(&[GOAL, started]);
        let mut rows = stage("Tailspin", "onsite", "2027-01-04");
        rows.push_str(&stage("Litware", "applied", "2027-01-02"));
        rows.push_str(&stage("Fabrikam", "applied", "2027-01-01"));
        let mut table = vec!["Tailspin".to_owned()];
        for i in 1..=size - 3 {
            let company = format!("Example {i:02}");
            rows.push_str(&stage(&company, "applied", "2027-01-11"));
            table.push(company);
        }
        // Leave room for both selected applications after the recent rows.
        table.truncate(10);
        table.extend(["Litware".to_owned(), "Fabrikam".to_owned()]);
        home.write("jobs/applications.jsonl", &rows);
        let got = center(&home, now);
        assert_eq!(column(&got["pipeline"]["live"], "company"), table, "{size}");
        assert_eq!(
            column(&got["next"], "id"),
            ["prep-tailspin", "follow-up-fabrikam", "follow-up-litware"],
            "{size}"
        );
    }

    // Ties keep stage then company order, even with reversed input.
    let home = Home::new(&[GOAL, started]);
    let rows = [
        stage("Litware", "applied", "2027-01-01"),
        stage("Fabrikam", "applied", "2027-01-01"),
        stage("Tailspin", "onsite", "2027-01-01"),
    ];
    home.write("jobs/applications.jsonl", &rows.concat());
    let got = center(&home, now);
    assert_eq!(
        column(&got["pipeline"]["live"], "company"),
        ["Tailspin", "Fabrikam", "Litware"]
    );
    assert_eq!(
        column(&got["next"], "id"),
        ["prep-tailspin", "follow-up-tailspin", "follow-up-fabrikam"]
    );
}

fn action_rows_preserve_offer_and_onsites() {
    let home = Home::new(&[GOAL, ("jobs/search.json", r#"{"started":"2027-01-01"}"#)]);
    let mut rows = stage("Northwind", "offer", "2027-01-08");
    rows.push_str(&stage("Tailspin", "onsite", "2027-01-10"));
    rows.push_str(&stage("Contoso", "onsite", "2027-01-09"));
    rows.push_str(&stage("Fabrikam", "applied", "2027-01-01"));
    rows.push_str(&stage("Litware", "applied", "2027-01-02"));
    for i in 1..=10 {
        rows.push_str(&stage(&format!("Example {i:02}"), "applied", "2027-01-04"));
    }
    home.write("jobs/applications.jsonl", &rows);
    let got = center(&home, "2027-01-11T18:00:00");
    let pipeline = &got["pipeline"];
    assert_eq!(
        column(&pipeline["live"], "company"),
        [
            "Northwind",
            "Tailspin",
            "Contoso",
            "Example 01",
            "Example 02",
            "Example 03",
            "Example 04",
            "Example 05",
            "Example 06",
            "Example 07",
            "Litware",
            "Fabrikam",
        ]
    );
    assert_eq!(
        column(&got["next"], "id"),
        ["prep-tailspin", "follow-up-fabrikam", "follow-up-litware"]
    );
    assert_eq!(column(&pipeline["lines"], "rule"),
        ["3 more applications. See the career-ops tracker and jobs/applications.jsonl for all entries."]);
}

// Intentional Python differences (#3343): the page limit cannot hide a due
// action, and only stages with observations have a rate.
fn oldest_application_still_gets_a_follow_up() {
    let home = Home::new(&[("jobs/search.json", r#"{"started":"2027-01-04"}"#)]);
    let mut rows = stage("Fabrikam", "applied", "2027-01-04");
    for i in 1..=12 {
        rows.push_str(&stage(&format!("Example {i}"), "applied", "2027-01-11"));
    }
    home.write("jobs/applications.jsonl", &rows);
    let got = center(&home, "2027-01-11T18:00:00");
    let pipeline = &got["pipeline"];
    assert_eq!(pipeline["funnel"]["applied"], 13);
    assert_eq!(pipeline["live"].as_array().unwrap().len(), 12);
    assert_eq!(pipeline["live"][11]["company"], "Fabrikam");
    assert_eq!(pipeline["live"][11]["quiet_days"], 7);
    assert_eq!(
        action(&got, "follow-up-fabrikam")["do"],
        "Follow up with Fabrikam"
    );
    assert_eq!(column(&pipeline["lines"], "rule"),
        ["1 more application. See the career-ops tracker and jobs/applications.jsonl for all entries."]);
}

fn empty_steps_match_the_funnel_metric() {
    let now = "2027-01-11T18:00:00";
    let home = Home::new(&[]);
    home.write(
        "jobs/applications.jsonl",
        &stage("Fabrikam", "applied", "2027-01-11"),
    );
    let got = center(&home, now);
    let rates = &got["pipeline"]["rates"];
    let metric = home.json(now, &["jobs", "metric", "funnel", "--json"]);
    assert_eq!(rates, &metric["current_rates"]);
    assert_eq!(rates["applied-to-screen"], 0.0);
    assert_eq!(rates.get("screen-to-onsite"), Some(&Value::Null));
    assert_eq!(rates.get("onsite-to-offer"), Some(&Value::Null));
    assert_eq!(got["pipeline"]["lines"], json!([]));
}

/// Rows of the Python file that the cases above do not assert.
fn page_rows() {
    let home = Home::new(&[]);
    let got = center(&home, NOW);
    assert_eq!(got["news"], Value::Null);
    assert_eq!(got["target"]["milestones"], json!([]));
    let first = got["next"][0]["command"].as_str().unwrap();
    assert!(first.starts_with("careerbrew goals set"), "{first}");
    // The newest trends page is read as text: its script never shows.
    let old = "<html><title>Old week</title><h2>Changes this week</h2><ul><li>old</li></ul></html>";
    let new = concat!(
        "<html><head><title>Job trends: Mon Nov 30</title><script>var x='CANARYSCRIPT'</script>",
        "</head><body><h2>Changes this week</h2><ul><li>Remote staff roles up</li><li>b</li>",
        "<li>c</li><li>d</li></ul><h2>Companies to watch</h2><p>Northwind</p></body></html>"
    );
    let home = Home::new(&[
        ("out/reports/job-trends-2026-11-23.html", old),
        ("out/reports/job-trends-2026-11-30.html", new),
    ]);
    let news = center(&home, NOW)["news"].clone();
    assert_eq!(news["date"], "2026-11-30");
    assert_eq!(news["days_old"], 7);
    assert_eq!(news["title"], "Job trends: Mon Nov 30");
    let first =
        json!({"heading": "Changes this week", "items": ["Remote staff roles up", "b", "c"]});
    assert_eq!(news["sections"][0], first);
    assert!(!news.to_string().contains("CANARYSCRIPT"), "{news}");
    let home = Home::new(&[GOAL, STARTED]);
    let target = center(&home, NOW)["target"].clone();
    assert_eq!(target["role"], "Staff engineer, remote");
    assert_eq!(target["start"], "2027-04-05");
    assert_eq!(target["milestones"][0]["state"], "next");
    report(&home, 1, "Tailspin", "4.1/5");
    let open = center(&home, NOW)["openings"].clone();
    assert_eq!(open["scan"]["pending"], 0);
    assert_eq!(open["scan"]["date"], open["scanned"]);
    assert!(open["scanned"].is_string(), "{open}");
    assert_eq!(open["rows"][0]["where"], "");
    assert_eq!(open["rows"][0]["advertised_comp"], Value::Null);
    // A fresh scan writes no report. Indented or bare boxes are not pending.
    let inbox = "- [ ] https://jobs.example.com/101\n- [ ] https://jobs.example.com/102\n";
    let loose = "  - [ ] https://jobs.example.com/1\n- [ ]https://jobs.example.com/2\n";
    for (text, pending, evaluate) in [(inbox, 2, 1), (loose, 0, 0), ("", 0, 0)] {
        let home = Home::new(&[GOAL, STARTED]);
        for (name, text) in [
            ("career-ops/data/scan-history.tsv", "url\tfirst_seen\n"),
            ("career-ops/data/pipeline.md", text),
        ] {
            home.write(name, text);
            age(&home, name, 1_796_644_800);
        }
        let got = center(&home, NOW);
        let want = json!({"date": "2026-12-07", "days_old": 0, "pending": pending});
        assert_eq!(got["openings"]["scan"], want);
        assert_eq!(got["openings"]["scanned"], Value::Null);
        let ids = column(&got["next"], "id");
        assert!(!ids.contains(&"scan"), "{ids:?}");
        assert_eq!(ids.iter().filter(|id| **id == "evaluate").count(), evaluate);
    }
    // An old scan still asks, after a report evaluated from it today.
    let home = Home::new(&[GOAL, STARTED]);
    home.write("career-ops/data/scan-history.tsv", "url\tfirst_seen\n");
    age(&home, "career-ops/data/scan-history.tsv", 1_795_780_800);
    report(&home, 1, "Tailspin", "4.1/5");
    let got = center(&home, NOW);
    assert_eq!(
        got["openings"]["scan"],
        json!({"date":"2026-11-27","days_old":10,"pending":0})
    );
    assert!(!column(&got["next"], "id").contains(&"evaluate"));
    assert_eq!(
        action(&got, "scan")["why"],
        "the last career-ops scan is 10 days old"
    );
    assert_eq!(action(&got, "scan")["command"], "careerbrew ops run scan");
    let tiers = json!({"tiers": {"dream": [{"company": "A", "ev": 4.0}],
        "target": [{"company": "B", "ev": 9.0}], "practice": []}, "phase": "target list"});
    home.write("jobs/strategy.json", &tiers.to_string());
    let got = center(&home, NOW);
    assert_eq!(column(&got["companies"], "company"), ["B", "A"]);
    assert_eq!(got["companies_chosen"], true);
    assert_eq!(got["phase"], "target list");
    // The role changes under one running server.
    let home = Home::new(&[]);
    let server = home.front(NOW);
    let request = careerbrew_web::http::Request {
        method: "GET".into(),
        target: PATH.into(),
        headers: vec![
            ("Host".into(), "127.0.0.1:4173".into()),
            ("X-Careerbrew-Token".into(), "synthetic-token".into()),
        ],
        http09: false,
    };
    let status = || match server.handle(&request, b"") {
        careerbrew_web::server::Outcome::Answer(answer) => {
            if answer.status == 200 {
                let body: Value = serde_json::from_slice(&answer.body).unwrap();
                assert!(body["next"].is_array());
            }
            answer.status
        }
        _ => 0,
    };
    assert_eq!(status(), 200);
    home.write("machine.yaml", "role: corporate\n");
    assert_eq!(status(), 403);
}

/// `base` with the keys of `extra`.
fn with(mut base: Value, extra: Value) -> Value {
    for (key, value) in extra.as_object().unwrap() {
        base[key] = value.clone();
    }
    base
}

fn values(rows: &Value, key: &str) -> Vec<Value> {
    let rows = rows.as_array().unwrap();
    rows.iter().map(|row| row[key].clone()).collect()
}

fn study_weeks(n: u64) -> Value {
    let start: chrono::NaiveDate = "2026-12-07".parse().unwrap();
    (0..n)
        .map(|i| {
            let date = (start + chrono::Days::new(7 * i)).to_string();
            let main = format!("main {}", i + 1);
            json!({"week": i + 1, "date": date, "stage": "Study", "main": main, "hours": 5})
        })
        .collect()
}

fn full_plan() -> Value {
    let plain = |name: &str, pay, ai| row(name, fit(pay, ai, 1, 1));
    let weeks = [(2, "2026-12-14"), (1, "2026-12-07"), (3, "2026-12-21")].map(|(n, date)| {
        json!({"week": n, "date": date, "stage": "Foundations", "main": format!("main {n}"), "hours": 5})
    });
    let companies = [
        with(
            plain("Fabrikam", 2, 1),
            json!({"pay_known": true, "canada": "region",
                "canada_url": "https://jobs.example.com/f", "post_date": "2026-11-01"}),
        ),
        with(
            plain("Northwind", 2, 2),
            json!({"pay_known": true, "canada_url": "javascript:alert(1)"}),
        ),
        with(plain("Contoso", 2, 1), json!({"pay_known": true})),
        row("Adatum", fit(0, 2, 2, 2)),
        with(
            plain("Litware", 2, 2),
            json!({"canada": "ask", "ask_by": "2027-03-22"}),
        ),
        with(
            plain("Proseware", 2, 2),
            json!({"canada": "no", "evidence": "0 of 12 open posts name Canada"}),
        ),
        json!({"company": "Broken", "fit": {"pay": 3}, "canada": "yes"}),
    ];
    json!({"version": 1, "companies": companies, "weeks": weeks,
        "phases": [{"weeks": "1-3", "dates": "Mon Dec 7 - Sun Dec 27", "stage": "Foundations",
            "do": "Basics", "check": "8 stories"}],
        "measures": [{"metric": "Study hours per week", "baseline": "0 h", "target": "5 h",
            "pivot": "under 3 h", "command": "careerbrew jobs metric hours-week"}],
        "before_start": "Block 5 hours a week.",
        "loop_coverage": {"system_design": [1, 3], "behavioral": [2], "deep_dive": [3]},
        "learning_rules": [{"rule": "Space each topic over several weeks",
            "cite": "Cepeda et al. 2006", "source": "https://rules.example.com/spacing"}]})
}

fn switch_rows() {
    let home = Home::new(&[GOAL, STARTED]);
    let plan = full_plan();
    let old = json!({"version": 1, "companies": [row("Old", fit(2, 2, 1, 1))]});
    home.write("out/reports/job-switch-2026-11-30.json", &old.to_string());
    let got = switch(&home, &plan);
    assert_eq!(got["date"], "2026-12-02");
    assert_eq!(got["days_old"], 5);
    let ranked = ["Northwind", "Adatum", "Contoso", "Fabrikam"];
    assert_eq!(column(&got["ranked"], "company"), ranked);
    assert_eq!(values(&got["ranked"], "rank"), [1, 2, 3, 4]);
    assert_eq!(got["ranked"][0]["score"], 8);
    assert_eq!(column(&got["ask"], "company"), ["Litware"]);
    assert_eq!(got["ask"][0]["ask_by"], "2027-03-22");
    assert_eq!(column(&got["excluded"], "company"), ["Proseware"]);
    let counts = json!({"yes": 3, "region": 1, "ask": 1, "no": 1});
    assert_eq!(got["counts"], counts);
    let bad = [
        "companies[1]: canada_url is missing or not an https link",
        "companies[6]: fit is missing or wrong",
    ];
    assert_eq!(got["problems"], json!(bad));
    assert_eq!(got["ranked"][3]["canada_url"], "https://jobs.example.com/f");
    assert_eq!(got["ranked"][3]["post_date"], "2026-11-01");
    assert_eq!(got["ranked"][0]["canada_url"], Value::Null);
    // The study plan is in date order, with this week marked.
    assert_eq!(got["plan_problems"], json!([]));
    assert_eq!(values(&got["weeks"], "week"), [1, 2, 3]);
    assert_eq!(values(&got["weeks"], "now"), [true, false, false]);
    assert_eq!(got["this_week"], 1);
    assert_eq!(got["starts"], "2026-12-07");
    assert_eq!(
        got["measures"][0]["command"],
        "careerbrew jobs metric hours-week"
    );
    assert_eq!(got["phases"][0]["stage"], "Foundations");
    let early = center(&home, "2026-12-01T10:00:00");
    assert_eq!(early["switch"]["this_week"], Value::Null);
    let parts = ["system_design", "behavioral", "deep_dive"];
    assert_eq!(values(&got["loop_coverage"], "part"), parts);
    let drilled = [json!([1, 3]), json!([2]), json!([3])];
    assert_eq!(values(&got["loop_coverage"], "weeks"), drilled);
    assert_eq!(got["learning_rules"], plan["learning_rules"]);
    let mut file = plan.clone();
    file["loop_coverage"] = json!({"system_design": [1, 9], "behavioral": []});
    file["learning_rules"] = json!([
        {"rule": "Retrieve, do not reread", "source": "http://rules.example.com/x"},
        {"source": "https://rules.example.com/y"}]);
    let got = switch(&home, &file);
    let problems = [
        "loop_coverage.system_design: week 9 is not in the plan",
        "loop_coverage: no week drills behavioral (scope and influence)",
        "loop_coverage: no week drills technical deep dive",
        "learning_rules[0]: source is missing or not an https link",
        "learning_rules[1]: rule is missing",
    ];
    assert_eq!(got["plan_problems"], json!(problems));
    assert_eq!(got["loop_coverage"][0]["weeks"], json!([1]));
    assert_eq!(got["learning_rules"][0]["source"], Value::Null);
    let got = switch(
        &home,
        &json!({"version": 1, "companies": plan["companies"]}),
    );
    assert_eq!(
        got["plan_problems"],
        json!([]),
        "no weeks, no coverage asked"
    );
    switch_extras(&home, &plan);
}

fn switch_extras(home: &Home, plan: &Value) {
    let question = json!({"question": "Does Litware hire remote in Canada?",
        "next": "Ask the recruiter", "by": "2027-03-22"});
    let resources = json!([
        {"gap": "System design", "resource": "A design primer", "cost": "free", "hours": "20",
            "link": "https://learn.example.com/design", "checked": "2027-03-01"},
        {"gap": "Behavioral", "resource": "Story bank", "link": "http://learn.example.com/stories"}]);
    let extra = json!({"open_questions": [question], "resources": resources});
    let got = switch(home, &with(plan.clone(), extra));
    let shown = with(question, json!({"overdue": false}));
    assert_eq!(got["open_questions"], json!([shown]));
    let links = [json!("https://learn.example.com/design"), Value::Null];
    assert_eq!(values(&got["resources"], "link"), links);
    let checked = [json!("2027-03-01"), Value::Null];
    assert_eq!(values(&got["resources"], "checked"), checked);
    // Python dropped such a link with no word (#768).
    let dropped = "resources[1]: link is missing or not an https link";
    assert_eq!(got["plan_problems"], json!([dropped]));
    let bad = json!({"metric": "Mocks passed", "baseline": "0", "target": "3",
        "pivot": "under 2", "command": "rm -rf ~"});
    let file = with(
        plan.clone(),
        json!({"measures": [plan["measures"][0], bad]}),
    );
    let got = switch(home, &file);
    let problem = "measures[1]: the command is not a careerbrew command";
    assert_eq!(got["plan_problems"], json!([problem]));
    assert_eq!(got["measures"].as_array().unwrap().len(), 2);
    // Every must-have first, then no post, then pay under the floor.
    let odd: Vec<Value> = [
        ("Plain", 0, 1, json!({"canada": "region"})),
        ("Fine", 1, 1, json!({"misses": []})),
        ("Odd", 2, 2, json!({"misses": ["salary"]})),
        ("Underpaid", 2, 2, json!({"misses": ["pay"]})),
        ("Closed", 2, 1, json!({"misses": ["post"]})),
        ("Both", 2, 2, json!({"misses": ["pay", "post"]})),
    ]
    .map(|(name, pay, ai, extra)| with(row(name, fit(pay, ai, 1, 1)), extra))
    .into();
    let got = switch(home, &json!({"version": 1, "companies": odd}));
    let order = ["Odd", "Fine", "Plain", "Closed", "Underpaid", "Both"];
    assert_eq!(column(&got["ranked"], "company"), order);
    assert_eq!(got["problems"], json!(["companies[2]: misses is wrong"]));
    home.write(SWITCH, "{not json CANARYBROKEN");
    let got = center(home, NOW)["switch"].clone();
    let broken = "the file is not a version 1 job-switch object";
    assert_eq!(got["problems"], json!([broken]));
    // Intentional difference from Python (#3273): both sections lost this report.
    assert_eq!(got["plan_problems"], json!([broken]));
    assert_eq!(got["ranked"], json!([]));
    assert_eq!(got["weeks"], json!([]));
    assert!(!got.to_string().contains("CANARYBROKEN"));
    let got = switch(home, &json!({"version": 2, "companies": plan["companies"]}));
    assert_eq!(got["ranked"], json!([]));
    // Long table cells keep 15 words; the card keeps the whole text.
    let fifteen = "one two three four five six seven eight nine ten eleven twelve thirteen \
        fourteen fifteen";
    for (text, cell) in [
        (fifteen.to_owned(), fifteen.to_owned()),
        (format!("{fifteen} sixteen"), format!("{fifteen} \u{2026}")),
    ] {
        let one = with(
            row("Example", fit(1, 1, 1, 1)),
            json!({"where_remote": text, "when": text}),
        );
        let got = switch(home, &json!({"version": 1, "companies": [one]}));
        let shown = &got["ranked"][0];
        assert_eq!(shown["where_remote_cell"], cell.as_str());
        assert_eq!(shown["when_cell"], cell.as_str());
        assert_eq!(shown["where_remote"], text.as_str());
    }
    let long = (0..40).map(|n| format!("word{n}")).collect::<Vec<_>>();
    let one = with(
        row("Example", fit(1, 1, 1, 1)),
        json!({"where_remote": long.join(" "), "when":"Apply in week 3"}),
    );
    let got = switch(home, &json!({"version":1,"companies":[one]}));
    let shown = &got["ranked"][0];
    assert_eq!(
        shown["where_remote_cell"],
        format!("{} …", long[..15].join(" "))
    );
    assert_eq!(shown["where_remote"], long.join(" "));
    assert_eq!(shown["when_cell"], "Apply in week 3");
    assert_eq!(shown["when"], shown["when_cell"]);
    // A file name with no real day is named, and a good file is still read.
    let home = Home::new(&[]);
    home.write("out/reports/job-switch-2026-13-45.json", &plan.to_string());
    let got = center(&home, NOW)["switch"].clone();
    let named =
        "job-switch-2026-13-45.json: the date in its name is not a real day, so it is not read";
    assert_eq!(got["problems"], json!([named]));
    assert_eq!(got["ranked"], json!([]));
    assert_eq!(got["weeks"], json!([]));
    assert_eq!(got["date"], Value::Null);
    let got = switch(&home, plan);
    assert_eq!(got["date"], "2026-12-02");
    assert_eq!(got["ranked"].as_array().unwrap().len(), 4);
    assert_eq!(got["problems"][0], named);
}

/// The baseline numbers, which hold the target of a saved plan.
fn baseline(home: &Home) -> Value {
    let args = ["jobs", "metric", "hours-per-offer", "--json"];
    home.json(NOW, &args)["baseline"].clone()
}

fn bad_rows_are_named() {
    let ok = || fit(1, 1, 1, 1);
    let measure = |pivot: &str| {
        json!({"metric": "Mocks passed", "baseline": "0", "target": "3", "pivot": pivot,
            "command": "careerbrew jobs metric mocks"})
    };
    let body = json!({"version": 1,
        "companies": [
            "not a row",
            {"company": "", "fit": ok(), "canada": "yes"},
            {"company": "Tailspin", "fit": ok(), "canada": "maybe"},
            {"company": "Wingtip", "fit": ok(), "canada": "yes",
                "canada_url": "http://jobs.example.com/w",
                "loop_source": "https://loops.example.com/w"},
            {"company": "wingtip", "fit": ok(), "canada": "yes"}],
        "weeks": [{"week": true, "date": "2026-12-07"}, {"week": 1, "date": "not a day"},
            {"week": 1, "date": "2026-12-07", "hours": 5}, {"week": 1, "date": "2026-12-14"}],
        "phases": ["not a phase"],
        "measures": ["not a measure", measure(""), measure("change the drill")],
        "open_questions": [{"next": "no question"}],
        "resources": [{"gap": "System design"}]});
    let got = switch(&Home::new(&[]), &body);
    let bad = [
        "companies[0]: company is missing or wrong",
        "companies[1]: company is missing or wrong",
        "companies[2]: canada is missing or wrong",
        "companies[3]: canada_url is missing or not an https link",
        "companies[4]: canada_url is missing or not an https link",
        "companies: wingtip is listed twice",
    ];
    assert_eq!(got["problems"], json!(bad));
    let unknown = "careerbrew does not know this command or one of its arguments";
    let bad = [
        "weeks[0]: week or date is missing or wrong".to_owned(),
        "weeks[1]: week or date is missing or wrong".to_owned(),
        "weeks[3]: week 1 is listed twice".to_owned(),
        "phases[0]: not a phase".to_owned(),
        "measures[0]: not a measure".to_owned(),
        "measures[1]: pivot missing".to_owned(),
        format!("measures[1]: {unknown}"),
        "measures[2]: the pivot has no number".to_owned(),
        format!("measures[2]: {unknown}"),
        "open_questions[0]: question is missing".to_owned(),
        "resources[0]: gap or resource is missing".to_owned(),
        "loop_coverage: missing; say which weeks drill system design, behavioral and technical \
            deep dive"
            .to_owned(),
        "learning_rules: missing; cite the learning rule each practice follows".to_owned(),
    ];
    assert_eq!(got["plan_problems"], json!(bad));
    assert_eq!(column(&got["ranked"], "company"), ["Wingtip"]);
    assert_eq!(got["counts"]["yes"], 1);
    assert_eq!(got["ranked"][0]["canada_url"], Value::Null);
    assert_eq!(
        got["ranked"][0]["loop_source"],
        "https://loops.example.com/w"
    );
    assert_eq!(got["measures"].as_array().unwrap().len(), 2);
}

fn plan_rows() {
    bad_rows_are_named();
    let plan = full_plan();
    // Hours that are not finite numbers are left out.
    let home = Home::new(&[]);
    home.write(
        SWITCH,
        r#"{"version": 1, "weeks": [{"week": 1, "date": "2026-11-30", "hours": NaN}, {"week": 2, "date": "2026-12-07", "hours": Infinity}]}"#,
    );
    let got = center(&home, NOW);
    assert_eq!(
        values(&got["switch"]["weeks"], "hours"),
        [Value::Null, Value::Null]
    );
    let problems = &got["switch"]["plan_problems"];
    for week in 0..2 {
        let want = format!("weeks[{week}].hours: not a number of hours above 0");
        assert_eq!(problems[week], want.as_str(), "{problems}");
    }
    assert_eq!(problems.as_array().unwrap()[2..],["loop_coverage: missing; say which weeks drill system design, behavioral and technical deep dive","learning_rules: missing; cite the learning rule each practice follows"]);
    assert!(!got["next"].to_string().contains("nan"));
    // A zero-hour week gives no target of zero hours.
    let home = Home::new(&[STARTED]);
    home.write(
        "jobs/search-hours.jsonl",
        "{\"day\": \"2026-12-01\", \"hours\": 5}\n",
    );
    let week = json!({"week": 1, "date": "2026-12-07", "hours": 0});
    let zero = switch(&home, &json!({"version": 1, "weeks": [week]}));
    let problem = "weeks[0].hours: not a number of hours above 0";
    assert!(zero["plan_problems"].to_string().contains(problem));
    assert_eq!(baseline(&home)["target_source"], "factor");
    assert_eq!(baseline(&home)["target_hours"], 78.0);
    let hours = center(&home, NOW)["hours"].clone();
    assert_eq!(hours["target_total"], 78.0);
    assert_eq!(hours["used_pct"], 6.4);
    // A bad week's hours is named, and gives no target.
    let not_hours = "not a number of hours above 0";
    for (value, problem) in [
        (Some(json!("5")), not_hours),
        (Some(json!(-40)), not_hours),
        (Some(json!(0)), not_hours),
        (None, "missing"),
    ] {
        let mut weeks = study_weeks(20);
        match value {
            Some(value) => weeks[3]["hours"] = value,
            None => drop(weeks[3].as_object_mut().unwrap().remove("hours")),
        }
        let got = switch(&home, &with(plan.clone(), json!({"weeks": weeks})));
        let named: Vec<Value> = got["plan_problems"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p.as_str().unwrap().starts_with("weeks["))
            .cloned()
            .collect();
        assert_eq!(named, [json!(format!("weeks[3].hours: {problem}"))]);
        assert!(!got["plan_problems"].to_string().contains("-40"));
        assert_eq!(got["weeks"][3]["hours"], Value::Null);
        assert_eq!(baseline(&home)["target_source"], "factor");
    }
    newer_and_older_files(&plan);
    borrowed_shortlist_date();
    late_check_and_recheck(&plan);
}

// Intentional difference from Python (#3346): saving weeks does not check employers.
fn borrowed_shortlist_date() {
    let home = Home::new(&[GOAL, STARTED]);
    let companies = json!({"version": 1, "companies": [row("Tailspin", fit(2, 2, 1, 1))]});
    home.write(
        "out/reports/job-switch-2026-12-15.json",
        &companies.to_string(),
    );
    let weeks = json!({"version": 1, "weeks": [{"week": 1, "date": "2026-12-29", "main": "Review", "hours": 5}]});
    home.write("out/reports/job-switch-2026-12-29.json", &weeks.to_string());
    let got = center(&home, "2026-12-29T10:00:00");
    assert_eq!(got["switch"]["date"], "2026-12-15"); // Checked Tue Dec 15.
    assert_eq!(got["switch"]["days_old"], 14);
    assert_eq!(
        action(&got, "recheck")["do"],
        "Re-check the shortlist: postings, ask-by dates and open questions"
    );
}

fn late_check_and_recheck(plan: &Value) {
    // The late check follows the job-switch weeks, not the generic plan.
    let home = Home::new(&[GOAL]);
    home.ok(NOW, &["jobs", "plan", "--start", "2026-11-30"]);
    let got = center(&home, NOW);
    assert_eq!(got["target"]["plan_end"], "2027-02-28");
    assert_eq!(got["target"]["plan_late_days"], 0);
    assert!(column(&got["next"], "id").contains(&"plan-step"), "{got}");
    let file = with(plan.clone(), json!({"weeks": study_weeks(20)}));
    home.write(SWITCH, &file.to_string());
    let got = center(&home, NOW);
    let milestones = got["target"]["milestones"].as_array().unwrap();
    let offer = milestones.iter().find(|m| m["id"] == "offer").unwrap();
    let offer: chrono::NaiveDate = offer["date"].as_str().unwrap().parse().unwrap();
    let end: chrono::NaiveDate = "2027-04-25".parse().unwrap();
    assert_eq!(got["target"]["plan_end"], "2027-04-25");
    let late = (end - offer).num_days();
    assert!(late > 0);
    assert_eq!(got["target"]["plan_late_days"], late);
    assert!(!column(&got["next"], "id").contains(&"plan-step"), "{got}");
    // Passed dates on a 60-day-old shortlist ask for a re-check.
    let mut old = with(
        plan.clone(),
        json!({"weeks": study_weeks(3), "open_questions": [
            {"question": "Remote in Canada?", "next": "Ask", "by": "2026-12-01"},
            {"question": "Pay?", "next": "Ask", "by": "2027-01-04"}]}),
    );
    old["companies"][4]["ask_by"] = json!("2026-11-20");
    let home = Home::new(&[GOAL, STARTED]);
    home.write("out/reports/job-switch-2026-10-08.json", &old.to_string());
    let got = center(&home, NOW);
    assert_eq!(got["switch"]["days_old"], 60);
    assert_eq!(values(&got["switch"]["ask"], "overdue"), [true]);
    let overdue = values(&got["switch"]["open_questions"], "overdue");
    assert_eq!(overdue, [true, false]);
    let recheck = action(&got, "recheck");
    let why = "2 ask-by or open-question dates passed; the shortlist is 60 days old";
    assert_eq!(recheck["why"], why);
    assert_eq!(recheck["skill"], "careerbrew-company-shortlist");
    let fresh = with(plan.clone(), json!({"weeks": study_weeks(3)}));
    home.write("out/reports/job-switch-2026-12-05.json", &fresh.to_string());
    let got = center(&home, NOW);
    assert!(!column(&got["next"], "id").contains(&"recheck"), "{got}");
}

/// The plan target's weekly `pace`, and the week its `from` date gives the
/// target line: the search started one week before the plan.
fn assert_target_pace_and_start(home: &Home) {
    let week = home.json(NOW, &["jobs", "week", "--json"]);
    assert_eq!(week["pace"]["plan"], json!(5.0));
    let lines = week["lines"].as_array().expect("lines");
    let line = lines.iter().find(|line| line["id"] == "past-target");
    assert_eq!(line.expect("past-target")["from_week"], 5);
}

fn newer_and_older_files(plan: &Value) {
    let home = Home::new(&[STARTED]);
    let before = switch(&home, plan);
    assert_target_pace_and_start(&home);
    let saved = baseline(&home);
    assert_eq!(saved["target_hours"], 15.0);
    assert_eq!(saved["target_weeks"], 3.0);
    assert_eq!(saved["target_source"], "plan");
    let one = |name: &str| json!({"version": 1, "companies": [row(name, fit(2, 2, 1, 1))]});
    let newer = "out/reports/job-switch-2026-12-05.json";
    home.write(newer, &one("Tailspin").to_string());
    let got = center(&home, NOW)["switch"].clone();
    assert_target_pace_and_start(&home);
    assert_eq!(got["date"], "2026-12-05");
    assert_eq!(column(&got["ranked"], "company"), ["Tailspin"]);
    for key in [
        "weeks",
        "phases",
        "measures",
        "loop_coverage",
        "learning_rules",
        "before_start",
        "this_week",
    ] {
        assert_eq!(got[key], before[key], "{key}");
    }
    assert_eq!(baseline(&home), saved);
    let lent =
        "it has no study plan, so the plan comes from job-switch-2026-12-02.json: copy that \
        plan into this file";
    assert_eq!(got["plan_problems"], json!([lent]));
    assert_eq!(got["problems"], json!([]));
    let mut plan_only = plan.clone();
    plan_only.as_object_mut().unwrap().remove("companies");
    home.write(
        "out/reports/job-switch-2026-12-06.json",
        &plan_only.to_string(),
    );
    let got = center(&home, NOW)["switch"].clone();
    assert_eq!(column(&got["ranked"], "company"), ["Tailspin"]);
    assert_eq!(got["weeks"], before["weeks"]);
    assert_eq!(got["date"], "2026-12-05");
    assert_eq!(got["days_old"], 2);
    let lent = "it has no companies, so they come from job-switch-2026-12-05.json: copy them into \
        this file";
    assert_eq!(got["problems"], json!([lent]));
    assert_eq!(got["plan_problems"], json!([]));
    let home = Home::new(&[("out/reports/job-switch-2026-11-01.json", "{broken")]);
    let old = "out/reports/job-switch-2026-11-02.json";
    home.write(old, &one("Old").to_string());
    home.write(newer, &one("Tailspin").to_string());
    let got = center(&home, NOW)["switch"].clone();
    for key in ["weeks", "plan_problems", "problems"] {
        assert_eq!(got[key], json!([]), "{key}");
    }
    assert_eq!(baseline(&home)["target_source"], "factor");
}

fn empty_and_timeline() {
    let home = Home::new(&[]);
    let got = center(&home, NOW);
    assert_eq!(got["target"]["start"], Value::Null);
    assert_eq!(got["openings"]["total"], 0);
    assert_eq!(column(&got["next"], "id"), ["target", "start", "scan"]);
    assert_eq!(got["hours"]["income_per_hour"]["value"], Value::Null);
    assert_eq!(got["switch"], Value::Null);
    for bad in ["[]", "soon"] {
        let target = format!("notice_weeks: 4\nmax_gap_weeks: 2\nloop_weeks: {bad}\n");
        let home = Home::new(&[GOAL, ("jobs/target.yaml", &target)]);
        let got = center(&home, NOW)["target"].clone();
        let dates = [
            ("offer", "2027-03-08"),
            ("onsite", "2027-03-01"),
            ("screen", "2027-02-08"),
            ("leave", "2027-03-22"),
        ];
        for (id, date) in dates {
            let milestones = got["milestones"].as_array().unwrap();
            let found = milestones.iter().find(|m| m["id"] == id).expect(id);
            assert_eq!(found["date"], date, "{id}");
        }
        let problem = "loop_weeks must be a number of weeks from 1 to 12";
        assert_eq!(got["problems"], json!([problem]));
        assert_eq!(got["milestones"][0]["state"], "next");
        assert_eq!(got["role"], "Staff engineer, remote");
        assert_eq!(got["start"], "2027-04-05");
    }
    let home = Home::new(&[]);
    home.write("goals.yaml", &GOAL.1.replace("2027-04-05", "2026-11-01"));
    let past = center(&home, NOW);
    assert_eq!(past["target"]["start"], Value::Null, "a past goal");
    let role = Home::new(&[("machine.yaml", "role: corporate\n")]);
    let status = role.get(NOW, PATH).map(|(status, _)| status);
    assert_eq!(status, Some(403));
}

fn openings_and_follow_ups() {
    let home = Home::new(&[GOAL, STARTED]);
    let summary = "4.2/5\n\n## Machine Summary\n\n```yaml\nposting_location: \"Halifax, NS\"\nadvertised_comp: \"80–90k CAD/year\"\n```";
    report(&home, 1, "Northwind", summary);
    report(&home, 2, "Contoso", "4.8/5");
    report(&home, 3, "Fabrikam", "N/A");
    let ledger =
        stage("Contoso", "screen", "2026-12-01") + &stage("Contoso", "rejected", "2026-12-02");
    home.write("jobs/applications.jsonl", &ledger);
    let open = center(&home, NOW)["openings"].clone();
    assert_eq!(open["total"], 2);
    assert_eq!(open["by_source"], json!({"career-ops": 2}));
    let order = column(&open["rows"], "company");
    assert_eq!(order, ["Northwind", "Contoso"], "a spent company goes last");
    let first = &open["rows"][0];
    assert_eq!(first["id"], "1");
    assert_eq!(first["want"], json!(84.0));
    assert_eq!(first["where"], "Halifax, NS");
    assert_eq!(first["advertised_comp"], "80–90k CAD/year");
    assert_eq!(open["rows"][1]["spent"], true);
    assert_eq!(open["rows"][1]["where"], "");
    assert_eq!(open["rows"][1]["advertised_comp"], Value::Null);
    assert!(open["scanned"].is_string());
    home.write(
        "jobs/applications.jsonl",
        &stage("Northwind", "applied", "2026-11-28"),
    );
    let got = center(&home, NOW);
    let live = &got["pipeline"]["live"][0];
    assert_eq!(live["company"], "Northwind");
    assert_eq!(live["quiet_days"], 9);
    assert_eq!(live["follow_up"], true);
    let ids = column(&got["next"], "id");
    assert!(
        ids.contains(&"follow-up-northwind") && ids.len() <= 3,
        "{ids:?}"
    );
    let ledger =
        stage("Northwind", "screen", "2026-12-03") + &stage("Contoso", "onsite", "2026-12-05");
    home.write("jobs/applications.jsonl", &ledger);
    let got = center(&home, NOW);
    assert!(!column(&got["next"], "id").contains(&"prep-northwind"));
    assert!(got["next"].as_array().unwrap().len() <= 3);
    let next = got["next"][0].clone();
    assert_eq!(next["id"], "prep-contoso");
    assert_eq!(next["do"], "Prep for Contoso onsite");
    assert_eq!(next["command"], "careerbrew ops mode interview-prep");
    assert_eq!(next["skill"], "careerbrew-interview-drill");
    for (at, day) in [
        ("screen", "2026-11-10"),
        ("applied", "2026-12-03"),
        ("rejected", "2026-12-03"),
    ] {
        home.write("jobs/applications.jsonl", &stage("Northwind", at, day));
        let got = center(&home, NOW);
        let prep = column(&got["next"], "id")
            .iter()
            .any(|id| id.starts_with("prep-"));
        assert!(!prep, "{at} on {day}");
    }
}

fn scans() {
    let inbox = "## Pending\n- [ ] https://jobs.example.com/101 | Northwind\n- [ ] https://jobs.example.com/102 | Contoso\n- [ ] ~~https://jobs.example.com/103~~\nnot a posting - [ ] https://jobs.example.com/104\n\n## Processed\n- [x] #001 | https://jobs.example.com/100\n- [!] https://jobs.example.com/105 | could not fetch\n";
    let empty = "## Pending\n\n## Processed\n";
    for (at, inbox, pending, days_old) in [
        (1_796_644_800u64, inbox, 2, 0),
        (1_795_780_800, empty, 0, 10),
    ] {
        let home = Home::new(&[GOAL, STARTED]);
        let files = [
            ("career-ops/data/scan-history.tsv", "url\tfirst_seen\n"),
            ("career-ops/data/pipeline.md", inbox),
        ];
        for (name, text) in files {
            home.write(name, text);
            age(&home, name, at);
        }
        let got = center(&home, NOW);
        let scan = &got["openings"]["scan"];
        assert_eq!(scan["pending"], pending);
        assert_eq!(scan["days_old"], days_old);
        let other = if pending > 0 { "scan" } else { "evaluate" };
        assert!(!column(&got["next"], "id").contains(&other), "{other}");
        if pending > 0 {
            let found = action(&got, "evaluate");
            assert_eq!(found["do"], "Evaluate 2 new postings from the last scan");
            assert_eq!(found["command"], "careerbrew ops mode pipeline");
        } else {
            let found = action(&got, "scan");
            assert_eq!(found["why"], "the last career-ops scan is 10 days old");
            assert_eq!(found["command"], "careerbrew ops run scan");
        }
    }
}

fn ranking_and_weeks() {
    let home = Home::new(&[GOAL]);
    let ask = |company: &str, by: Value| json!({"company": company, "fit": fit(1, 1, 1, 1), "canada": "ask", "ask_by": by});
    let got = switch(
        &home,
        &json!({"version": 1, "companies": [
            row("Alpha", fit(2, 0, 2, 2)), row("Zeta", fit(2, 2, 1, 1)),
            ask("Bravo", Value::Null), ask("Echo", json!("2027-01-04")),
        ]}),
    );
    assert_eq!(
        column(&got["ranked"], "company"),
        ["Zeta", "Alpha"],
        "a tie falls to AI points"
    );
    assert_eq!(
        column(&got["ask"], "company"),
        ["Echo", "Bravo"],
        "no ask date goes last"
    );
    let mut row_a = row("Row A", fit(2, 1, 1, 1));
    row_a["pay_known"] = json!(false);
    let mut row_b = row("Row B", fit(1, 1, 1, 1));
    row_b["pay_known"] = json!(true);
    let rows = [row_a, row_b, row("Row C", fit(2, 1, 1, 1))];
    let got = switch(&home, &json!({"version": 1, "companies": rows}));
    assert_eq!(
        column(&got["ranked"], "company"),
        ["Row B", "Row A", "Row C"],
        "unposted pay"
    );
    let ranked = got["ranked"].as_array().unwrap();
    for (company, (pay, score)) in ranked.iter().zip([(1, 6), (0, 5), (0, 5)]) {
        assert_eq!(company["fit"]["pay"], pay);
        assert_eq!(company["score"], score);
    }
    let rows = [
        ("Underpaid", json!(["pay"])),
        ("Closed", json!(["post"])),
        ("Both", json!(["pay", "post"])),
        ("Fine", json!([])),
    ]
    .map(|(name, misses)| {
        let mut one = row(name, fit(2, 2, 2, 2));
        one["misses"] = misses;
        one
    });
    let got = switch(&home, &json!({"version": 1, "companies": rows}));
    assert_eq!(
        column(&got["ranked"], "company"),
        ["Fine", "Closed", "Underpaid", "Both"]
    );
    assert_eq!(got["ranked"][3]["misses"], json!(["post", "pay"]));
    assert!(got["rule"].as_str().unwrap().contains("ranks last"));
    let weeks = [(2, "2026-12-14"), (1, "2026-12-07"), (3, "2026-12-21")]
        .map(|(n, date)| json!({"week": n, "date": date, "main": format!("main {n}"), "hours": 5}));
    let companies = [row("Alpha", fit(2, 2, 2, 2))];
    let plan = json!({"version": 1, "companies": companies, "weeks": weeks, "before_start": "Block 5 hours a week."});
    home.write(SWITCH, &plan.to_string());
    home.write(STARTED.0, STARTED.1);
    for (day, week) in [
        ("2026-12-07", json!(1)),
        ("2026-12-13", json!(1)),
        ("2026-12-14", json!(2)),
        ("2026-12-27", json!(3)),
        ("2026-12-28", Value::Null),
    ] {
        let got = center(&home, &format!("{day}T10:00:00"));
        assert_eq!(got["switch"]["this_week"], week, "{day}");
        if week.is_null() {
            assert_eq!(got["switch"]["ended"], "2026-12-28");
            assert_eq!(got["switch"]["weeks"].as_array().unwrap().len(), 3);
            let actions = column(&got["next"], "id");
            assert!(!actions.contains(&"study-week") && !actions.contains(&"study-start"));
        } else {
            assert_eq!(got["switch"]["ended"], Value::Null, "{day}");
        }
    }
    let got = center(&home, NOW);
    let week = action(&got, "study-week");
    assert_eq!(week["do"], "Study week 1: main 1");
    assert!(week["why"].as_str().unwrap().contains("5 h planned"));
    let ids = column(&got["next"], "id");
    assert!(!ids.contains(&"choose"), "the shortlist is the choice");
    let early = center(&home, "2026-12-01T10:00:00")["next"][0].clone();
    assert_eq!(early["id"], "study-start");
    assert_eq!(early["date"], "2026-12-07");
    assert_eq!(early["why"], "Block 5 hours a week.");
}

fn job_switch_checks() {
    let home = Home::new(&[]);
    let measure = |command: &str, pivot: &str| json!({"metric": "m", "baseline": "0", "target": "3", "pivot": pivot, "command": command});
    let clean = json!({"version": 1,
        "companies": [row("Fabrikam", fit(2, 2, 1, 1)), row("Contoso", fit(2, 2, 1, 1))],
        "weeks": [{"week": 1, "date": "2026-12-07", "hours": 5}, {"week": 2, "date": "2026-12-14", "hours": 5}],
        "measures": [measure("careerbrew jobs metric hours-week", "under 3 h"), measure("careerbrew jobs week --json", "missed 2 weeks")],
        "loop_coverage": {"system_design": [1], "behavioral": [2], "deep_dive": [1, 2]},
        "learning_rules": [{"rule": "Space each topic", "cite": "a cited study", "source": "https://rules.example.com/spacing"}]});
    let got = switch(&home, &clean);
    assert_eq!(got["problems"], json!([]));
    assert_eq!(got["plan_problems"], json!([]));
    assert_eq!(column(&got["ranked"], "company"), ["Contoso", "Fabrikam"]);
    let unknown = "careerbrew does not know this command or one of its arguments";
    let not_ours = "the command is not a careerbrew command";
    for (command, pivot, want) in [
        (
            "rm -rf ~",
            "change the drill",
            vec!["the pivot has no number", not_ours],
        ),
        (
            "careerbrew jobs metric not-a-metric",
            "under 2",
            vec![unknown],
        ),
        (
            "careerbrew jobs metric hours-week; rm -rf ~",
            "under 2",
            vec![unknown],
        ),
        ("careerbrew jobs not-a-command", "under 2", vec![unknown]),
        ("careerbrew jobs", "under 2", vec![unknown]),
        ("careerbrew jobs metric --help", "under 2", vec![unknown]),
        (
            "careerbrew jobs metric mock-score",
            "under 2",
            vec![unknown],
        ),
        (
            "careerbrew jobs metric design-docs --json",
            "under 2",
            vec![unknown],
        ),
        (
            "careerbrew jobs metric drill-score --json",
            "under 2",
            vec![],
        ),
        ("careerbrew 'unclosed", "under 2", vec![not_ours]),
        (
            "careerbrewx jobs metric hours-week",
            "under 2",
            vec![not_ours],
        ),
    ] {
        let mut file = clean.clone();
        file["measures"] = json!([measure(command, pivot)]);
        let want: Vec<String> = want.iter().map(|w| format!("measures[0]: {w}")).collect();
        let got = switch(&home, &file);
        assert_eq!(got["plan_problems"], json!(want), "{command}");
    }
    for (pace, hours, over) in [
        (None, vec![6.0, 7.0], vec![2]),
        (Some(5), vec![4.0, 5.0, 6.0, 7.5], vec![3, 4]),
        (Some(10), vec![10.0], vec![]),
    ] {
        // `search.start` raises the weekly cap to a pace above 8 h.
        let saved = pace.map_or(json!({}), |p: u64| {
            json!({"started": "2026-12-07", "hours_per_week": p, "cap_hours_week": p.max(8)})
        });
        home.write(STARTED.0, &saved.to_string());
        let mut file = clean.clone();
        file["measures"] = json!([]);
        let weeks = hours.iter().enumerate().map(|(i, h)| {
            json!({"week": i + 1, "date": format!("2026-12-{:02}", 7 + 7 * i), "hours": h})
        });
        file["weeks"] = weeks.collect();
        file["loop_coverage"] = json!({"system_design": [1], "behavioral": [1], "deep_dive": [1]});
        let limit = pace.unwrap_or(6);
        let want: Vec<String> = over
            .iter()
            .map(|n: &usize| {
                format!(
                    "week {n}: {} h is over your limit of {limit} h a week",
                    hours[n - 1]
                )
            })
            .collect();
        let got = switch(&home, &file);
        assert_eq!(got["plan_problems"], json!(want), "pace {pace:?}");
        if pace == Some(10) {
            let plan = home.json(NOW, &["jobs", "plan", "--json"]);
            assert_eq!(plan["max_week_hours"].as_f64(), Some(10.0));
        }
    }
    for (weeks, logged, total, used) in [
        (json!([]), [13, 13, 13], 78.0, 50.0),
        (
            json!([{"week": 1, "date": "2026-12-07", "hours": 12}, {"week": 2, "date": "2026-12-14", "hours": 8}]),
            [3, 1, 1],
            20.0,
            25.0,
        ),
    ] {
        let home = Home::new(&[STARTED]);
        home.write(SWITCH, &json!({"version": 1, "weeks": weeks}).to_string());
        let rows: String = (1..)
            .zip(logged)
            .map(|(day, hours)| format!("{{\"day\": \"2026-12-0{day}\", \"hours\": {hours}}}\n"))
            .collect();
        home.write("jobs/search-hours.jsonl", &rows);
        let got = center(&home, NOW)["hours"].clone();
        assert_eq!(
            got["total"].as_f64(),
            Some(f64::from(logged.iter().sum::<i32>()))
        );
        assert_eq!(got["target_total"], json!(total), "{weeks}");
        assert_eq!(got["used_pct"], json!(used), "{weeks}");
    }
}

// Intentional difference from Python (#3346): a number alone cannot break a tie.
fn linked_interview() {
    let home = Home::new(&[STARTED]);
    report(&home, 7, "B", "4.1/5");
    let prep = |company: &str, link: &str| {
        home.write("career-ops/data/applications.md", &format!(
            "| # | Date | Company | Status | Report |\n| 7 | 2026-12-05 | {company} | Interview | {link} |\n"
        ));
        center(&home, NOW)["next"][0]["do"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let missing = "[007](reports/007-missing.md)";
    assert_eq!(prep("?", "—"), "Prep for ? #7 onsite");
    assert_eq!(prep("?", missing), "Prep for B onsite");

    report(&home, 7, "A", "4.2/5");
    assert_eq!(prep("?", "—"), "Prep for ? #7 onsite");
    assert_eq!(prep("?", "[007](reports/007-a.md)"), "Prep for A onsite");
    assert_eq!(prep("A", "[007](reports/007-b.md)"), "Prep for B onsite");
    for link in ["[007]", missing] {
        for company in ["?", ""] {
            assert_eq!(
                prep(company, link),
                "Prep for ambiguous reports 007-a.md, 007-b.md onsite"
            );
        }
        assert_eq!(prep("A", link), "Prep for A onsite");
        let (status, jobs) = home.get(NOW, "/api/jobs").expect("native");
        assert_eq!(status, 200);
        let plan = &jobs["strategy"];
        assert_eq!(plan["used_this_season"], json!(["A"]));
        let suggested: Vec<_> = plan["suggested"]
            .as_object()
            .unwrap()
            .values()
            .flat_map(|rows| column(rows, "company"))
            .collect();
        assert_eq!(suggested, ["B"], "{link}");
    }

    report(&home, 10, "Synthetic Ten", "5/5");
    for (link, expected) in [
        ("—", "Prep for Alias onsite"),
        ("[#011]", "Prep for Alias onsite"),
        ("[#010]", "Prep for Synthetic Ten onsite"),
        (
            "[#010](reports/010-missing.md)",
            "Prep for Synthetic Ten onsite",
        ),
    ] {
        assert_eq!(prep("Alias", link), expected, "{link}");
    }
    let (code, out, _) = home.run(NOW, &["jobs", "choose", "10", "dream"]);
    assert_eq!(code, 1);
    assert!(out.contains("used its interview loop this season"), "{out}");
}

fn tracker_only_pipeline() {
    let home = Home::new(&[STARTED]);
    report(&home, 1, "Northwind", "4.0/5");
    report(&home, 2, "Contoso", "4.8/5");
    report(&home, 3, "Tailspin", "3.0/5"); // no tracker row
    home.write(
        "career-ops/data/applications.md",
        "| # | Date | Company | Role | Score | Status | PDF | Report | Notes |\n|---|---|---|---|---|---|---|---|---|\n| 1 | 2026-12-01 | Northwind Inc. | Staff | 4.6/5 | Applied | ❌ | [001](reports/001-northwind.md) | synthetic |\n| 2 | 2026-12-02 | Contoso | Senior | 3.8/5 | Interview | ❌ | — | synthetic |\n| 3 | 2026-12-03 | Fabrikam | Platform | 3.1/5 | Discarded | ❌ | — | synthetic |\n",
    );
    let got = center(&home, NOW);
    let funnel = &got["pipeline"]["funnel"];
    assert_eq!(
        funnel,
        &json!({"applied": 3, "screen": 1, "onsite": 1, "offer": 0})
    );
    let live = &got["pipeline"]["live"];
    assert_eq!(column(live, "company"), ["Contoso", "Northwind"]);
    assert_eq!(column(live, "stage"), ["onsite", "applied"]);
    assert_eq!(column(live, "origin"), ["career-ops", "career-ops"]);
    let week = home.json(NOW, &["jobs", "week", "--json"]);
    assert_eq!(week["weeks"][0]["applied"], 3);
    let open = got["openings"]["rows"].as_array().unwrap();
    let spent = open.iter().filter(|row| row["spent"] == true);
    assert_eq!(
        spent.map(|row| &row["company"]).collect::<Vec<_>>(),
        ["Contoso"]
    );
    home.write(
        "jobs/applications.jsonl",
        &stage("TAILSPIN, LLC", "screen", "2026-12-04"),
    );
    home.write(
        "career-ops/data/status-log.tsv",
        "1\t2026-12-05\tApplied\tInterview\tset-status\t\n",
    );
    let got = center(&home, NOW);
    let rows = got["openings"]["rows"].as_array().unwrap();
    assert!(
        rows.len() == 3 && rows.iter().all(|row| row["spent"] == true),
        "{rows:?}"
    );
}

fn follow_ups_and_spent_marks() {
    let started = ("jobs/search.json", "{\"started\": \"2026-11-02\"}");
    let home = Home::new(&[started]);
    let head = "| # | Date | Company | Role | Score | Status | PDF | Report | Notes |\n|---|---|---|---|---|---|---|---|---|\n";
    let first = "| 1 | 2026-11-10 | Northwind | Staff | 4.6/5 | Applied | x | - | a |\n";
    home.write("career-ops/data/applications.md", &format!("{head}{first}"));
    home.write(
        "jobs/applications.jsonl",
        &stage("Contoso", "applied", "2026-12-07"),
    );
    let got = center(&home, "2026-12-20T10:00:00");
    let command = |id| action(&got, id)["command"].clone();
    assert_eq!(
        command("follow-up-northwind"),
        "careerbrew ops mode followup"
    );
    assert_eq!(
        command("follow-up-contoso"),
        "careerbrew jobs log 'Contoso' target <stage>"
    );
    // A row with no company is named by its number.
    let unnamed = "| 2 | 2026-11-21 | ? | Staff | 4.6/5 | Applied | x | - | b |\n";
    let tracker = format!("{head}{first}{unnamed}");
    home.write("career-ops/data/applications.md", &tracker);
    let got = center(&home, "2026-12-20T10:00:00");
    let live = &got["pipeline"]["live"];
    let companies = column(live, "company");
    assert!(companies.contains(&"? #2"), "{companies:?}");
    let origin = |name| {
        let rows = live.as_array().unwrap();
        let row = rows.iter().find(|row| row["company"] == name);
        row.expect(name)["origin"].clone()
    };
    assert_eq!(origin("Northwind"), "career-ops");
    assert_eq!(origin("Contoso"), "user");
    report(&home, 1, "Example Shop", "4.6/5");
    for (at, spent) in [("applied", false), ("screen", true)] {
        let rows = stage("Example Shop", at, "2026-12-01")
            + &stage("Example Shop", "rejected", "2026-12-02");
        home.write("jobs/applications.jsonl", &rows);
        let open = center(&home, NOW)["openings"]["rows"][0].clone();
        assert_eq!(open["spent"], spent, "{at}");
    }
    // `test_d3_…`: an imported loop with no date never blocks its company.
    for at in ["screen", "offer"] {
        let row = json!({"company": "Example Shop", "tier": "history", "stage": at,
            "at": "", "origin": "notion"});
        home.write("jobs/applications.jsonl", &format!("{row}\n"));
        let open = center(&home, NOW)["openings"]["rows"][0].clone();
        assert_eq!(open["spent"], false, "{at}");
    }
}

fn files(home: &Home) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let (mut found, mut folders) = (Vec::new(), vec![home.data.clone()]);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if !path.starts_with(home.data.join("logs")) {
                let bytes = std::fs::read(&path).unwrap();
                found.push((path, bytes));
            }
        }
    }
    found.sort();
    found
}

// Intentional difference from Python (#3346): tracker edits alone change eligibility.
fn tracker_invalidates_strategy() {
    let home = Home::new(&[(
        "profile.yaml",
        "name: Sam Example\nemployer: Example Corp\n",
    )]);
    report(&home, 7, "Example Shop", "4.6/5");
    home.ok(NOW, &["jobs", "strategy"]);
    for name in [
        "career-ops/reports",
        "career-ops/reports/007-example-shop.md",
    ] {
        age(&home, name, 1_699_999_940);
    }
    age(&home, "jobs/strategy.json", 1_700_000_000);
    let jobs = || {
        let (status, body) = home.get(NOW, "/api/jobs").expect("native");
        assert_eq!(status, 200, "{body}");
        body["strategy"].clone()
    };
    assert_eq!(jobs()["suggested"]["dream"][0]["posting_id"], "7");
    let tracker = "career-ops/data/applications.md";
    home.write(tracker, "| # | Date | Company | Status | Report |\n| 7 | 2026-12-05 | Example Shop | Responded | [007](reports/007-example-shop.md) |\n");
    age(&home, tracker, 1_700_000_000);
    let before = files(&home);
    let plan = jobs();
    assert!(
        plan["suggested"]
            .as_object()
            .unwrap()
            .values()
            .all(|rows| rows == &json!([])),
        "{plan}"
    );
    assert_eq!(plan["used_this_season"], json!(["Example Shop"]));
    assert_eq!(center(&home, NOW)["openings"]["rows"][0]["spent"], true);
    assert_eq!(files(&home), before);

    // Older strategies have no cooldown list. Only a spent suggestion is stale.
    let mut legacy = json!({"phase": "saved", "suggested": {"dream": [{"company": "Other Shop"}]}});
    home.write("jobs/strategy.json", &legacy.to_string());
    assert_eq!(jobs(), legacy);
    assert_eq!(center(&home, NOW)["phase"], "saved");
    legacy["suggested"]["dream"][0]["company"] = json!("Example Shop Inc.");
    home.write("jobs/strategy.json", &legacy.to_string());
    assert_eq!(jobs()["suggested"]["dream"], json!([]));

    // A malformed suggestion neither forces a handoff nor hides a spent employer.
    for suggested in [
        json!("broken"),
        json!({"dream": "broken"}),
        json!({"dream": ["broken"]}),
        json!({"dream": [{"company": 7}]}),
    ] {
        legacy["suggested"] = suggested;
        home.write("jobs/strategy.json", &legacy.to_string());
        assert_eq!(jobs(), legacy);
    }
    legacy["suggested"] = json!({
        "dream": "broken",
        "target": ["broken", {"company": 7}, {"company": "Example Shop"}]
    });
    home.write("jobs/strategy.json", &legacy.to_string());
    let refreshed = jobs();
    assert_eq!(refreshed["used_this_season"], json!(["Example Shop"]));
    assert_eq!(refreshed["suggested"]["target"], json!([]));
}

fn stale_strategy_and_closed_postings() {
    let home = Home::new(&[(
        "profile.yaml",
        "name: Sam Example\nemployer: Example Corp\n",
    )]);
    let jobs = |home: &Home| home.get(NOW, "/api/jobs").expect("native").1["strategy"].clone();
    assert_eq!(jobs(&home), json!({}), "no report and nothing saved");
    let old = [
        (1, "Example Shop", "4.6/5"),
        (2, "Synthetic Labs", "3.8/5"),
        (3, "Acme Example", "3.1/5"),
    ];
    for (num, company, score) in old {
        report(&home, num, company, score);
    }
    home.ok(NOW, &["jobs", "choose", "2", "target"]);
    home.ok(NOW, &["jobs", "strategy"]);
    for name in [
        "career-ops/reports",
        "career-ops/reports/001-example-shop.md",
        "career-ops/reports/002-synthetic-labs.md",
        "career-ops/reports/003-acme-example.md",
    ] {
        age(&home, name, 1_699_999_940);
    }
    age(&home, "jobs/strategy.json", 1_700_000_000);
    let modified = || {
        home.data
            .join("jobs/strategy.json")
            .metadata()
            .unwrap()
            .modified()
            .unwrap()
    };
    let before = modified();
    let initial = jobs(&home);
    assert!(initial["suggested"]
        .as_object()
        .unwrap()
        .values()
        .all(|rows| !column(rows, "posting_id").contains(&"4")));
    report(&home, 4, "Northwind Example", "4.9/5");
    age(
        &home,
        "career-ops/reports/004-northwind-example.md",
        1_700_000_600,
    );
    // Only the new report is newer. No liveness file or directory change can trigger this refresh.
    age(&home, "career-ops/reports", 1_699_999_940);
    let refreshed = jobs(&home);
    assert_eq!(refreshed["suggested"]["dream"][0]["posting_id"], "4");
    assert_eq!(modified(), before);
    home.ok(NOW, &["jobs", "strategy"]);
    age(&home, "jobs/strategy.json", 1_700_000_700);
    let before = modified();
    home.write(
        "career-ops/data/liveness-checks.tsv",
        "url\tchecked_at\tresult\nhttps://jobs.example.com/1\t2026-11-01\tactive\nhttp://JOBS.example.com/1/?utm_source=x#apply\t2026-12-01T10:00:00+00:00\texpired\nhttps://jobs.example.com/2\t2026-12-02T10:00:00+00:00\texpired\nhttps://jobs.example.com/3\t2026-12-02T10:00:00+00:00\texpired\nhttps://jobs.example.com/3?gh_src=1\t2026-12-03T09:00:00\tactive\nhttps://jobs.example.com/2\t2026-12-01\tactive\nhttps://jobs.example.com/3\tnot-a-date\texpired\nhttps://jobs.example.com/3\t2026-12-05\tuncertain\nhttps://jobs.example.com/3?id=9\t2026-12-03\texpired\nhttps://jobs.example.com/1\t2026-12-09\tuncertain\nlocal:jds/e\t2026-12-01\texpired\nhttps://jobs.example.com/f\n",
    );
    age(&home, "career-ops/data/liveness-checks.tsv", 1_700_000_800);
    let saved = files(&home);
    let plan = jobs(&home);
    assert_eq!(
        plan["suggested"]["dream"][0]["company"],
        "Northwind Example"
    );
    let suggested: Vec<&str> = plan["suggested"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|rows| column(rows, "posting_id"))
        .collect();
    assert!(
        suggested.contains(&"4") && suggested.contains(&"3"),
        "{suggested:?}"
    );
    assert!(!suggested.contains(&"1"), "a closed posting loses its rank");
    let chosen = &plan["tiers"]["target"][0];
    assert_eq!(chosen["posting_id"], "2");
    assert_eq!(
        chosen["expired"], true,
        "a chosen closed posting stays, marked"
    );
    let got = center(&home, NOW);
    let order = column(&got["openings"]["rows"], "id");
    assert_eq!(order, ["4", "3", "1", "2"], "closed postings go last");
    assert_eq!(got["companies"][0]["expired"], true, "only the chosen one");
    let marks: Vec<&Value> = got["openings"]["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| &row["expired"])
        .collect();
    assert_eq!(marks, [false, false, true, true]);
    assert_eq!(files(&home), saved, "a read writes nothing");
    assert_eq!(modified(), before);
    home.write("jobs/chosen.json", "{}");
    let ranked = center(&home, NOW)["companies"].clone();
    assert!(column(&ranked, "company").contains(&"Northwind Example"));
    home.write("jobs/chosen.json", r#"{"2":"target"}"#);
    home.ok(NOW, &["jobs", "strategy"]);
    let page = home.read("out/strategy.md");
    assert!(page.contains("Synthetic Labs (posting closed)"), "{page}");
    let mut fresh: Value = serde_json::from_str(&home.read("jobs/strategy.json")).unwrap();
    fresh["phase"] = json!("saved-marker");
    home.write("jobs/strategy.json", &fresh.to_string());
    assert_eq!(jobs(&home)["phase"], "saved-marker", "read as saved");
}

fn broken_switch_views() {
    let home = Home::new(&[]);
    let bad = |key: &str, value: Value| {
        let mut one = row("Fine", fit(1, 1, 1, 1));
        one[key] = value;
        json!({"version": 1, "companies": [one]})
    };
    let week = |key: &str, value: Value| {
        let mut one = json!({"week": 1, "date": "2026-12-07", "hours": 5});
        one[key] = value;
        json!({"version": 1, "weeks": [one]})
    };
    let twice = json!({"week": 1, "date": "2026-12-07", "hours": 5});
    home.write(SWITCH, &bad("company", json!("Fine")).to_string());
    assert!(home.get(NOW, PATH).is_some(), "a valid file is served");
    for file in [
        bad("company", json!("")),
        bad("canada", json!("maybe")),
        bad("canada_url", json!("http://jobs.example.com/c")),
        bad("fit", json!({"pay": 3})),
        bad("misses", json!(["salary"])),
        week("hours", json!(0)),
        week("hours", json!("five")),
        week("date", json!("not a day")),
        json!({"version": 1, "weeks": [twice, twice]}),
        json!({"version": 2, "companies": []}),
        json!({"version": 1, "loop_coverage": {"behavioral": ["1"]}}),
    ] {
        home.write(SWITCH, &file.to_string());
        assert!(home.get(NOW, PATH).is_some(), "{file}");
    }
    home.write(SWITCH, "{not json CANARY");
    assert!(home.get(NOW, PATH).is_some(), "a broken file is served");
    let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
    let got = switch(&home, &json!({"version": 1}));
    assert_eq!(got["problems"], json!([]));
    home.write(SWITCH, &format!("{{\"version\": 1, \"deep\": {deep}}}"));
    let got = center(&home, NOW)["switch"].clone();
    let said = got["problems"][0].as_str().unwrap();
    assert!(said.contains("nesting deeper than 100 levels"), "{said}");
    // Text that holds no object is a broken file, as in Python, however deep.
    for text in ["[".repeat(200_000), format!(" \n{deep}")] {
        home.write(SWITCH, &text);
        let got = center(&home, NOW)["switch"].clone();
        let want = json!(["the file is not a version 1 job-switch object"]);
        assert_eq!(got["problems"], want, "{got}");
    }
    // A surrogate pair is one character; a half pair is not read.
    let pair =
        r#"{"version": 1, "weeks": [{"week": 1, "date": "2026-12-07", "main": "\ud83d\ude00"}]}"#;
    home.write(SWITCH, pair);
    let got = center(&home, NOW)["switch"].clone();
    assert_eq!(got["weeks"][0]["main"], "\u{1f600}", "{got}");
    home.write(SWITCH, r#"{"version": 1, "note": "\ud83d"}"#);
    let got = center(&home, NOW)["switch"].clone();
    let said = got["problems"][0].as_str().unwrap();
    assert!(said.contains("escape"), "{said}");
    older_file_past_limits();
    saved_dates(&home);
    huge_numbers(&home);
    second_marks();
    for target in ["loop_weeks: 2\n", "loop_weeks: soon\n"] {
        let home = Home::new(&[("jobs/target.yaml", target)]);
        assert!(home.get(NOW, PATH).is_some(), "{target}");
    }
    let home = Home::new(&[("jobs/target.yaml", "loop_weeks: \"\u{662}\"\n")]);
    let problem = "loop_weeks must be a number of weeks from 1 to 12";
    let got = center(&home, NOW)["target"]["problems"].clone();
    assert_eq!(got, json!([problem]), "digits outside ASCII");
}

/// An older file that is not read is named where its plan would have come
/// from.
fn older_file_past_limits() {
    let home = Home::new(&[(
        "out/reports/job-switch-2026-11-02.json",
        r#"{"version": 1, "note": "\ud83d", "weeks": [{"week": 1, "date": "2026-12-07"}]}"#,
    )]);
    let got = switch(&home, &json!({"version": 1}));
    let said = got["plan_problems"].to_string();
    assert!(
        said.contains("job-switch-2026-11-02.json: the file is not read"),
        "{said}"
    );
}

/// The date forms of `date.fromisoformat` in CPython 3.12, on the first ten
/// characters of a saved value.
fn saved_dates(home: &Home) {
    let read = |date: Value| {
        let weeks = json!([{"week": 1, "date": date, "hours": 5}]);
        switch(home, &json!({"version": 1, "weeks": weeks}))["weeks"][0]["date"].clone()
    };
    for date in [
        json!("20261207"),
        json!(20261207),
        json!(20261207.0),
        json!("2026120700"),
        json!("20261207T0900"),
        json!("2026-W50-1"),
        json!("2026W501"),
        json!("2026-W50"),
        json!("2026W50"),
    ] {
        assert_eq!(read(date.clone()), "2026-12-07", "{date}");
    }
    assert_eq!(read(json!("2026-W53-7")), "2027-01-03");
    for date in [
        "2025-W53-1",
        "9999-W52-7",
        "2026-W50x1",
        "2026W5012",
        "2026-1207",
        "202612-07",
        "2026-12-7",
        "2026120",
        "20261301",
        "00000101",
    ] {
        assert_eq!(read(json!(date)), Value::Null, "{date}");
    }
}

/// A week or hours integer past `i64` makes its row broken; a huge target
/// setting is out of range.
fn huge_numbers(home: &Home) {
    let plan = |key: &str, value: Value| {
        let mut week = json!({"week": 1, "date": "2026-12-07", "hours": 5});
        week[key] = value;
        switch(home, &json!({"version": 1, "weeks": [week]}))
    };
    let got = plan("week", json!(u64::MAX));
    assert_eq!(got["weeks"], json!([]));
    let got = plan("hours", json!(u64::MAX));
    let wrong = "weeks[0].hours: too large a number";
    assert_eq!(got["plan_problems"][0], wrong);
    for (hours, shown) in [
        (json!(1_000_000), "1e+06"),
        (json!(12_345_678.5), "1.23457e+07"),
        (json!(i64::MAX), "9.22337e+18"),
    ] {
        let got = plan("hours", hours);
        let said = got["plan_problems"][0].as_str().unwrap();
        let start = format!("week 1: {shown} h is over your limit of ");
        assert!(said.starts_with(&start), "{said}");
    }
    let home = Home::new(&[("jobs/target.yaml", "loop_weeks: 9223372036854775807\n")]);
    let problem = "loop_weeks must be a number of weeks from 1 to 12";
    let got = center(&home, NOW)["target"]["problems"].clone();
    assert_eq!(got, json!([problem]));
}

/// A second byte-order mark: the page names the file and does not read it.
fn second_marks() {
    let marked = "\u{feff}\u{feff}loop_weeks: 2\n";
    for file in ["jobs/target.yaml", "goals.yaml"] {
        let home = Home::new(&[(file, marked)]);
        let got = center(&home, NOW);
        let line =
            format!("{file} holds a second byte-order mark, so it is not read: delete the mark");
        assert_eq!(got["target"]["problems"], json!([line]));
        let first = got["next"][0]["command"].as_str().unwrap();
        let asks_to_fix = first == "careerbrew data edit goals.yaml";
        assert_eq!(asks_to_fix, file == "goals.yaml", "{first}");
    }
    let home = Home::new(&[("jobs/preferences-2027.yaml", marked)]);
    let got = center(&home, NOW)["hours"]["income_per_hour"].clone();
    assert!(got.to_string().contains("second byte-order mark"), "{got}");
}

// #2136 review: a link with no host handed the whole strategy to Python.
#[test]
fn a_web_link_with_no_host_marks_nothing() {
    let verdicts = "https://\t2026-12-02\texpired\nhttp://:80/x\t2026-12-02\texpired\n";
    for link in ["https://", "http://?q=1", "https://:443/a"] {
        let report =
            format!("# Evaluation: Northwind — Staff\n\n**Score:** 4.5/5\n**URL:** {link}\n");
        let home = Home::new(&[
            ("career-ops/reports/001-a.md", &report),
            ("career-ops/data/liveness-checks.tsv", verdicts),
        ]);
        let said = home.ok(NOW, &["jobs", "strategy"]);
        assert!(said.contains("1 (Want 90.0)"), "{link}: {said}");
    }
}
