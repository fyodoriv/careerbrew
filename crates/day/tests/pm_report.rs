//! Each expected value is what the pinned Python `day/log.py` returned for
//! the same synthetic home and day (#1073). Record `fixtures/pm_report.json`
//! again: `uv run python scripts/record-day-log.py`.
use careerbrew_day::pm_report::{self, Settings};
use chrono::{Datelike, NaiveDate};
use serde_json::{json, Value};
use std::time::{Duration, UNIX_EPOCH};

fn str_of(value: &Value) -> &str {
    value.as_str().unwrap()
}

// The only test here, so it alone sets the data root.
#[test]
fn the_pm_report_reads_and_writes_like_python() {
    let record: Value = serde_json::from_str(include_str!("fixtures/pm_report.json")).unwrap();
    let cases = record["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    let workday = |day: NaiveDate| day.weekday().num_days_from_monday() < 5;
    for (index, case) in cases.iter().enumerate() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("home");
        std::env::set_var("HOME", temp.path());
        std::env::set_var("CAREERBREW_HOME", &root);
        std::env::set_var("CAREERBREW_KEY_FILE", temp.path().join("backup.key"));
        std::env::set_var("CAREERBREW_EVENTS", "off");
        std::env::set_var("CAREERBREW_ENCRYPT", "off");
        for (name, body) in case["files"].as_object().unwrap() {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, str_of(body)).unwrap();
        }
        for (name, seconds) in case["mtimes"].as_object().unwrap() {
            let at = UNIX_EPOCH + Duration::from_secs(seconds.as_u64().unwrap());
            let file = std::fs::File::options().append(true).open(root.join(name));
            file.unwrap().set_modified(at).unwrap();
        }
        let settings = Settings {
            title: str_of(&case["settings"]["title"]),
            via: str_of(&case["settings"]["via"]),
            to: str_of(&case["settings"]["to"]),
            slack_source: case["slack"].as_bool().unwrap(),
            ladder: ("generic-swe", "senior"),
        };
        let ranked = case["ranked"].as_array().unwrap();
        let got = pm_report::report(&root, &case["d"], &settings, ranked, &workday);
        assert_eq!(got.as_ref().ok(), case.get("want"), "case {index}: {got:?}");
        if got.is_err() {
            continue;
        }
        let lines = pm_report::lines(&root, &case["d"], ranked, &workday, false).unwrap();
        assert_eq!(json!(lines), case["lines"], "case {index}");
        let day = str_of(&case["d"]["day"]);
        let shown = std::fs::read_to_string(root.join(format!("day/pm-shown-{day}.json"))).unwrap();
        let shown: Value = serde_json::from_str(&shown).unwrap();
        assert_eq!(shown, case["shown"], "case {index}");
    }
}
