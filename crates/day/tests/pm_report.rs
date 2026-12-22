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
    errors_leave_no_file(&cases[0], &workday);
    an_encrypted_home_reads_the_same(&cases[0], &workday);
}

/// A new home with the case's files, sealed when `key` is given.
fn home_of(case: &Value, key: Option<&str>) -> (tempfile::TempDir, std::path::PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("home");
    std::env::set_var("HOME", temp.path());
    std::env::set_var("CAREERBREW_HOME", &root);
    for (name, body) in case["files"].as_object().unwrap() {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bytes = match key {
            Some(key) => careerbrew_vault::seal(key, str_of(body).as_bytes()).unwrap(),
            None => str_of(body).as_bytes().to_vec(),
        };
        std::fs::write(path, bytes).unwrap();
    }
    for (name, seconds) in case["mtimes"].as_object().unwrap() {
        let at = UNIX_EPOCH + Duration::from_secs(seconds.as_u64().unwrap());
        let file = std::fs::File::options().append(true).open(root.join(name));
        file.unwrap().set_modified(at).unwrap();
    }
    (temp, root)
}

fn settings_of(case: &Value) -> Settings<'_> {
    Settings {
        title: str_of(&case["settings"]["title"]),
        via: str_of(&case["settings"]["via"]),
        to: str_of(&case["settings"]["to"]),
        slack_source: case["slack"].as_bool().unwrap(),
        ladder: ("generic-swe", "senior"),
    }
}

fn errors_leave_no_file(case: &Value, workday: &dyn Fn(NaiveDate) -> bool) {
    let day = str_of(&case["d"]["day"]).to_owned();
    let shown = format!("day/pm-shown-{day}.json");
    let ranked = case["ranked"].as_array().unwrap();
    let mut missing = case["d"].clone();
    missing.as_object_mut().unwrap().remove("done");
    let mut null_group = case["d"].clone();
    null_group["done"]["Shipped"] = Value::Null;
    let mut listed = case["d"].clone();
    listed["details"] = json!([1]);
    let mut blockers = case["d"].clone();
    blockers["blockers"] = Value::Null;
    blockers["details"]["blockers"] = json!([]);
    for d in [missing, null_group, listed, blockers] {
        let (_temp, root) = home_of(case, None);
        std::fs::remove_file(root.join(&shown)).ok();
        let error = pm_report::report(&root, &d, &settings_of(case), ranked, workday).unwrap_err();
        assert_eq!(error.class, pm_report::PYTHON_RAISES, "{error:?}");
        assert!(!root.join(&shown).exists(), "{d}");
    }

    // Two labels the owner renamed alike: Rust cannot pick a note.
    let learned = json!({"rename": {"atlas": "Core", "ledger": "Core"}});
    let notes = [("atlas", "one"), ("ledger", "two")]
        .map(|(label, note)| (label.to_owned(), note.to_owned()))
        .into();
    let error = pm_report::why_shown("Core: 1 PR.", &notes, &learned, None).unwrap_err();
    assert_ne!(error.class, pm_report::PYTHON_RAISES, "{error:?}");
}

fn an_encrypted_home_reads_the_same(case: &Value, workday: &dyn Fn(NaiveDate) -> bool) {
    let keys = tempfile::tempdir().unwrap();
    let file = keys.path().join("backup.key");
    let key = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
    std::fs::write(&file, key).unwrap();
    std::env::set_var("CAREERBREW_KEY_FILE", &file);
    std::env::remove_var("CAREERBREW_ENCRYPT");
    let (_temp, root) = home_of(case, Some(key));
    let ranked = case["ranked"].as_array().unwrap();
    let got = pm_report::report(&root, &case["d"], &settings_of(case), ranked, workday);
    assert_eq!(got.as_ref().ok(), case.get("want"), "{got:?}");
    let day = str_of(&case["d"]["day"]);
    let shown = std::fs::read(root.join(format!("day/pm-shown-{day}.json"))).unwrap();
    assert!(shown.starts_with(careerbrew_vault::MAGIC), "sealed draft");
}
