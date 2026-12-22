//! `day log` without Python against what the pinned Python prints, writes and
//! logs for the same synthetic home (#1368). Record `fixtures/day_log.json`
//! again: `uv run python scripts/record-day-log.py`.
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

fn str_of(value: &Value) -> &str {
    value.as_str().unwrap()
}

/// The case's home under `base`; its data files are sealed for a sealed case.
fn home_of(case: &Value, base: &Path) -> (PathBuf, Option<String>) {
    let root = base.join("data");
    std::fs::create_dir_all(&root).unwrap();
    let key = case["sealed"].as_bool().unwrap_or(false).then(|| {
        careerbrew_vault::synthetic::key_for_data(&root, &base.join("backup.key"), true).unwrap()
    });
    for (name, body) in case["files"].as_object().unwrap() {
        let path = root.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let bytes = match &key {
            Some(key) => careerbrew_vault::seal(key, str_of(body).as_bytes()).unwrap(),
            None => str_of(body).as_bytes().to_vec(),
        };
        std::fs::write(path, bytes).unwrap();
    }
    if let Some(ics) = case["ics"].as_str() {
        std::fs::write(base.join("cal.ics"), ics).unwrap();
    }
    (root, key)
}

/// A data file as text; None when it is missing.
fn stored(root: &Path, key: Option<&str>, name: &str) -> Option<String> {
    let bytes = std::fs::read(root.join(name)).ok()?;
    let plain = match key {
        Some(key) => careerbrew_vault::open(Some(key), &bytes).unwrap(),
        None => bytes,
    };
    Some(String::from_utf8(plain).unwrap())
}

/// The planner and day log rows, without clock fields.
fn events(root: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(root.join("logs/events.jsonl")).unwrap_or_default();
    text.lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| ["day.log", "day.plan", "calendar.error"].contains(&str_of(&row["event"])))
        .map(|row| {
            let kept = ["event", "status", "items", "tasks", "meetings"]
                .iter()
                .filter_map(|key| Some(((*key).to_owned(), row.get(*key)?.clone())))
                .collect::<serde_json::Map<_, _>>();
            Value::Object(kept)
        })
        .collect()
}

#[test]
fn day_log_is_native_and_matches_python() {
    let record: Value = serde_json::from_str(include_str!("fixtures/day_log.json")).unwrap();
    let cases = record["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut failed = Vec::new();
    for case in cases {
        let name = str_of(&case["name"]);
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let (root, key) = home_of(case, &base);
        let out = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"))
            .args(["day", "log"])
            .current_dir(&repo)
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &base)
            .env("CAREERBREW_HOME", &root)
            .env("CAREERBREW_KEY_FILE", base.join("backup.key"))
            .env("CAREERBREW_NOW", str_of(&case["now"]))
            .env("CAREERBREW_EVENTS", "on")
            .env("DO_NOT_TRACK", "1")
            .output()
            .unwrap();
        let today = &str_of(&case["now"])[..10];
        let key = key.as_deref();
        let plan = stored(&root, key, &format!("day/plan-{today}.json"))
            .map(|text| serde_json::from_str::<Value>(&text).unwrap());
        let got = json!({
            "code": out.status.code(),
            "stdout": String::from_utf8_lossy(&out.stdout),
            "log": stored(&root, key, &format!("day/log-{today}.md")),
            "plan": plan,
            "events": events(&root),
        });
        let want = json!({
            "code": 0,
            "stdout": case["stdout"],
            "log": case["log"],
            "plan": case["plan"],
            "events": case["events"],
        });
        if got != want {
            failed.push(format!(
                "{name}\n got: {got}\nwant: {want}\nerr: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n\n"));
}
