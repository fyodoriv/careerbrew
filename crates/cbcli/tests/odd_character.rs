//! One odd character in one file does not stop a whole page (#3096).
//! Synthetic data only.
mod port_home;
use port_home::Home;
use serde_json::{json, Value};
use std::sync::{Mutex, MutexGuard, PoisonError};

const NOW: &str = "2026-12-07T10:00:00";

/// The web front reads process-wide variables: one test at a time.
fn alone() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

#[track_caller]
fn page(home: &Home, now: &str, path: &str) -> Value {
    let (status, body) = home.get(now, path).expect("served natively");
    assert_eq!(status, 200, "{body}");
    body
}

fn report(company: &str) -> String {
    format!("# Evaluation: {company} — Staff Engineer\n\n**URL:** https://jobs.example.com/1\n**Score:** 4.1/5\n")
}

#[test]
fn a_sharp_s_or_final_sigma_keeps_the_profession_report() {
    let _one = alone();
    let fixture: Value =
        serde_json::from_str(include_str!("../../web/tests/fixtures/profession.json")).unwrap();
    let home = Home::new(&[]);
    let mut changed = false;
    for (name, text) in fixture["homes"]["filled"]["files"].as_object().unwrap() {
        let mut text = text.as_str().unwrap().to_owned();
        if name.starts_with("jobs/profession/") && name.ends_with(".json") {
            let mut saved: Value = serde_json::from_str(&text).unwrap();
            saved["rows"][0]["company"] = json!("Straße Sample");
            saved["rows"][0]["title"] = json!("AI Engineer, Οδός");
            text = saved.to_string();
            changed = true;
        }
        home.write(name, &text);
    }
    assert!(changed);
    let now = fixture["now"].as_str().unwrap();
    // The report shows counts, not the company names, so its id is the proof
    // that every row was read.
    let id = "2026-11-20-64a87152";
    let shown = home.ok(now, &["jobs", "profession", "--json"]);
    let shown: Value = serde_json::from_str(&shown).unwrap();
    assert_eq!(shown["id"], id, "{shown}");
    let view = page(&home, now, "/api/jobs/profession");
    assert_eq!(view["report"]["id"], id, "{view}");
}

#[test]
fn a_no_break_space_in_a_report_is_a_space() {
    let _one = alone();
    for space in ['\u{a0}', '\u{202f}', '\u{2009}', '\u{3000}'] {
        let text = report(&format!("Northwind{space}Sample"));
        let inbox = format!("- [ ] https://jobs.example.com/2{space}\n");
        let home = Home::new(&[
            ("career-ops/reports/001-northwind.md", &text),
            ("career-ops/data/pipeline.md", &inbox),
        ]);
        let got = page(&home, NOW, "/api/jobs/search");
        assert_eq!(got["openings"]["rows"][0]["company"], "Northwind Sample");
        assert_eq!(got["openings"]["scan"]["pending"], 1);
        assert_eq!(got["openings"]["unread"], Value::Null);
        page(&home, NOW, "/api/jobs");
    }
}

#[test]
fn a_report_that_cannot_be_read_is_named_in_its_box() {
    let _one = alone();
    let home = Home::new(&[
        ("career-ops/reports/001-northwind.md", &report("Northwind")),
        ("career-ops/reports/002-tailspin.md", ""),
        (
            "goals.yaml",
            "queue:\n- {title: Staff, kind: job-search, date: '2027-04-05'}\n",
        ),
    ]);
    let bad = home.data.join("career-ops/reports/002-tailspin.md");
    std::fs::write(bad, b"# Evaluation: Tail\xffspin\n").unwrap();
    let got = page(&home, NOW, "/api/jobs/search");
    let unread = json!(["career-ops/reports/002-tailspin.md"]);
    assert_eq!(got["openings"]["unread"], unread);
    assert_eq!(got["openings"]["rows"][0]["company"], "Northwind");
    assert_eq!(got["target"]["start"], "2027-04-05");
    assert_eq!(page(&home, NOW, "/api/jobs")["unread_reports"], unread);
}

#[test]
fn a_bare_less_than_in_the_job_news_is_text() {
    let _one = alone();
    const PAGE: &str = "out/reports/job-trends-2026-11-30.html";
    let news = "<title>Week</title><h2>Pay</h2><ul><li>Pay is < $150k</li><li>a <= b <3</li></ul>";
    let home = Home::new(&[(PAGE, news)]);
    let got = page(&home, NOW, "/api/jobs/search")["news"].clone();
    assert_eq!(
        got["sections"][0]["items"],
        json!(["Pay is < $150k", "a <= b <3"])
    );
    assert_eq!(got["error"], Value::Null);
    // A page that cannot be read keeps its box and names the file.
    std::fs::write(home.data.join(PAGE), b"<p>\xff</p>").unwrap();
    let got = page(&home, NOW, "/api/jobs/search");
    assert_eq!(got["news"]["file"], PAGE);
    assert_eq!(got["news"]["error"], "cannot be read");
    assert!(got["target"].is_object(), "{got}");
}

#[test]
fn a_goal_date_without_quotes_is_that_date() {
    let _one = alone();
    let goal = "queue:\n- {title: Staff, kind: job-search, date: 2027-03-01}\n";
    let home = Home::new(&[("goals.yaml", goal)]);
    let target = page(&home, NOW, "/api/jobs/search")["target"].clone();
    assert_eq!(target["start"], "2027-03-01");
    assert_eq!(target["role"], "Staff");
    // A goals file that cannot be read says so in its box only.
    home.write("goals.yaml", "queue: [\n");
    let got = page(&home, NOW, "/api/jobs/search");
    assert_eq!(
        got["target"]["problems"],
        json!(["goals.yaml cannot be read"])
    );
    assert_eq!(got["next"][0]["command"], "careerbrew data edit goals.yaml");
    assert!(got["openings"].is_object(), "{got}");
}

/// The openings the profession report counts when its first row is saved
/// twice, under these two company names.
fn openings(first: &str, second: &str) -> u64 {
    let fixture: Value =
        serde_json::from_str(include_str!("../../web/tests/fixtures/profession.json")).unwrap();
    let home = Home::new(&[]);
    let mut meaning = String::new();
    for (name, text) in fixture["homes"]["filled"]["files"].as_object().unwrap() {
        let mut text = text.as_str().unwrap().to_owned();
        if name.starts_with("jobs/profession/") && name.ends_with(".json") {
            let mut saved: Value = serde_json::from_str(&text).unwrap();
            let mut row = saved["rows"][0].clone();
            row["company"] = json!(first);
            row["title"] = json!("AI Engineer, Zephyr");
            row["open_here"] = json!(true);
            meaning = row["meaning"].as_str().unwrap().to_owned();
            saved["rows"][0] = row.clone();
            row["company"] = json!(second);
            row["id"] = json!("synthetic-twin");
            saved["rows"].as_array_mut().unwrap().push(row);
            text = saved.to_string();
        }
        home.write(name, &text);
    }
    let now = fixture["now"].as_str().unwrap();
    let shown = home.ok(now, &["jobs", "profession", "--json"]);
    let shown: Value = serde_json::from_str(&shown).unwrap();
    let check = &shown["result"]["checks"][format!("openings:{meaning}")];
    check["found"].as_u64().unwrap()
}

#[test]
fn two_spellings_of_one_company_are_one_group() {
    let _one = alone();
    for (first, second) in [
        ("Stra\u{df}e Sample", "STRASSE Sample"),
        (
            "\u{39f}\u{3b4}\u{3cc}\u{3c2} Sample",
            "\u{39f}\u{3b4}\u{3cc}\u{3c3} Sample",
        ),
    ] {
        let one = openings(first, first);
        assert_eq!(openings(first, second), one, "{first} / {second}");
        assert_eq!(openings(first, "Other Sample"), one + 1, "{first}");
    }
}

#[test]
fn a_choice_is_refused_when_an_unread_report_holds_its_number() {
    let _one = alone();
    let home = Home::new(&[("career-ops/reports/001-northwind.md", &report("Northwind"))]);
    let link = home.data.join("career-ops/reports/001-tailspin.md");
    std::os::unix::fs::symlink("001-northwind.md", &link).unwrap();
    let choose = ["jobs", "choose", "1", "target"];
    let (code, out, err) = home.run(NOW, &choose);
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        format!("{out}{err}").contains("career-ops/reports/001-tailspin.md"),
        "{out}{err}"
    );
    assert!(!home.data.join("jobs/chosen.json").exists());
    // The page still reads the other report.
    let got = page(&home, NOW, "/api/jobs/search");
    assert_eq!(got["openings"]["rows"][0]["company"], "Northwind");
    std::fs::remove_file(link).unwrap();
    home.ok(NOW, &choose);
}
