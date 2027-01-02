//! `GET` and `POST /api/jobs/profession` answer as Python does: the body, the
//! status, the cache header, the saved report and the event rows (#1280).
//! Record `fixtures/profession.json` again:
//! `the hosted oracle-drivers recording`. Every home is made up.

use careerbrew_career::profession::{self, Marked};
use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::server::{Outcome, State};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const PATH: &str = "/api/jobs/profession";
const PORT: u16 = 8765;
const TOKEN: &str = "synthetic-token-synthetic-token";
const EVENTS: &[&str] = &["jobs.profession", "web.act", "web.api"];
const FIELDS: &[&str] = &[
    "event", "action", "rows", "meanings", "checked", "rules", "route", "status", "cached",
];

fn str_of(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn digest(text: &[u8]) -> String {
    Sha256::digest(text)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// One made-up home, with the process pointed at it.
struct Home {
    _temp: tempfile::TempDir,
    data: PathBuf,
    key: PathBuf,
}

fn home(now: &str, case: &Value) -> Home {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let (data, key) = (base.join("data"), base.join("backup.key"));
    for (name, body) in case["files"].as_object().unwrap() {
        let path = data.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let body = str_of(body).replace("<repo>", repo().to_str().unwrap());
        std::fs::write(path, body).unwrap();
    }
    for (name, value) in [
        (
            "CAREERBREW_HOME",
            careerbrew_vault::test_home::marked(data.to_str().unwrap()),
        ),
        ("CAREERBREW_KEY_FILE", key.to_str().unwrap()),
        ("CAREERBREW_NOW", now),
        ("CAREERBREW_EVENTS", "on"),
        ("HOME", base.to_str().unwrap()),
        ("TZ", case["tz"].as_str().unwrap_or("UTC")),
    ] {
        std::env::set_var(name, value);
    }
    let home = Home {
        _temp: temp,
        data,
        key,
    };
    if case["sealed"] == json!(true) {
        std::fs::remove_file(home.data.join(".plaintext")).unwrap();
        careerbrew_vault::bulk::encrypt_all(&store(&home, &keys(&home))).unwrap();
    }
    home
}

fn keys(home: &Home) -> impl Fn(bool) -> Result<String, careerbrew_vault::atomic::StoreError> + '_ {
    |create| careerbrew_vault::synthetic::key_for_data(&home.data, &home.key, create)
}

fn store<'a>(
    home: &'a Home,
    keys: &'a dyn careerbrew_vault::store::KeyProvider,
) -> careerbrew_vault::store::Store<'a> {
    careerbrew_vault::store::Store::new(&home.data, true, keys)
}

fn server(home: &Home) -> State {
    let ctx = Context::from_env().unwrap();
    State::new(ctx, PORT, Some(TOKEN.to_owned()), home.data.join("dist"))
}

fn send(state: &State, method: &str, body: &str) -> Outcome {
    let mut headers = vec![
        ("Host".to_owned(), format!("127.0.0.1:{PORT}")),
        ("X-Careerbrew-Token".to_owned(), TOKEN.to_owned()),
    ];
    if method == "POST" {
        headers.push(("Content-Length".to_owned(), body.len().to_string()));
    }
    let request = Request {
        method: method.to_owned(),
        target: PATH.to_owned(),
        headers,
        http09: false,
    };
    state.handle(&request, body.as_bytes())
}

fn event_lines(home: &Home) -> Vec<String> {
    std::fs::read_to_string(home.data.join("logs/events.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn events(home: &Home, since: usize) -> Vec<Value> {
    event_lines(home)[since..]
        .iter()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| EVENTS.contains(&str_of(&row["event"])))
        .map(|row| {
            let kept = FIELDS
                .iter()
                .filter_map(|key| Some(((*key).to_owned(), row.get(*key)?.clone())))
                .collect::<Map<_, _>>();
            Value::Object(kept)
        })
        .collect()
}

// Intentional difference from Python (#3348). In two-reports steps 0, 6,
// 7 and 8 the Data scientist sample still needs labels. Check both copies
// on the page and the one saved after each successful label.
const APPLY: &str = "Apply to the three newest openings in the sample and log each one.";
const LABEL: &str = "Label the sample rows before choosing openings.";

/// The name and the plain text digest of every saved report.
fn reports(home: &Home, changes: &[(String, String)]) -> Value {
    let keys = keys(home);
    let store = store(home, &keys);
    let mut out = Map::new();
    for entry in std::fs::read_dir(home.data.join("jobs/profession"))
        .into_iter()
        .flatten()
    {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "json") {
            let mut text = store.read_text(&path, None, false).unwrap().unwrap();
            for (old, new) in changes {
                if new == LABEL {
                    if !path.ends_with("2026-11-20-50290b82.json") {
                        continue;
                    }
                    assert_eq!(text.matches(LABEL).count(), 1);
                }
                assert!(text.contains(new));
                text = text.replace(new, old);
            }
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            out.insert(name, json!(digest(text.as_bytes())));
        }
    }
    Value::Object(out)
}

// Intentional difference from Python (#1292). Only the two wide estimates
// in the filled home move from the verdict to the inputs table.
fn native_verdicts(want: &str, changes: &mut Vec<(String, String)>) -> String {
    let mut expected = want.to_owned();
    let page: Value = serde_json::from_str(want).unwrap();
    let report = &page["report"];
    for v in report["verdicts"].as_array().into_iter().flatten() {
        let Some(range @ ("0% to 80%" | "0% to 100%")) = v["estimate"].as_str() else {
            continue;
        };
        let name = str_of(&v["name"]);
        let old = str_of(&v["text"]);
        let new = format!("We cannot estimate your chance of an offer as {name} yet because your past applications give too little evidence about your offer rate.");
        let inputs = report["tables"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["title"] == "The inputs behind each estimate")
            .unwrap();
        let row = inputs["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r[0] == name)
            .unwrap();
        let formula = str_of(&row[5]);
        expected = expected
            .replace(old, &new)
            .replace(&format!("\"estimate\": \"{range}\""), "\"estimate\": null")
            .replace(&format!("{range} (estimate)"), "Too uncertain")
            .replace(
                &format!("\"{formula}\""),
                &format!("\"{formula} = {range}\""),
            );
        changes.push((old.to_owned(), new));
    }
    expected
}

// Intentional difference from Python (#3348), filled step 16. All five
// pay marks are wrong. Both meanings need pay, so neither has an estimate.
fn rejected_pay(home: &Home, before: Value, want: &str, body: &[u8]) {
    let mut page: Value = serde_json::from_str(want).unwrap();
    let report = &mut page["report"];
    let saved = filled_report(home);
    let mut expected = before;
    let rows = expected["samples"]["pay"].as_array_mut().unwrap();
    assert_eq!(rows.len(), 5);
    for row in rows {
        row["label"] = json!("wrong");
    }
    for i in 0..2 {
        let name = str_of(&report["verdicts"][i]["name"]).to_owned();
        let text = format!("{name}: not shown. Most sample rows were wrong for pay. Other job titles do not fix this: the program read these rows wrong. Report one of the wrong lines as a problem.");
        report["verdicts"][i] = json!({"name": name, "text": text, "state": "not shown",
            "estimate": null, "first_step": "", "stop_after": null});
        report["tables"][0]["rows"][i][1] = json!("not shown");
        report["tables"][0]["rows"][i][3] = json!(text);
        report["tables"][1]["rows"][i] =
            json!([name, "not shown", "not shown", "not shown", "not shown"]);
        let verdict = &mut expected["result"]["verdicts"][i];
        for (key, value) in report["verdicts"][i].as_object().unwrap() {
            verdict[key.as_str()] = value.clone();
        }
        verdict["stopped"] = json!(["pay"]);
        verdict["waiting"] = json!(["pay"]);
        verdict["gaps"] = json!([]);
        for key in ["jobs_low", "jobs_high", "pay_floor"] {
            verdict["inputs"].as_object_mut().unwrap().remove(key);
        }
        let pay = &mut verdict["pay"];
        pay["status"] = json!("too many wrong");
        pay.as_object_mut().unwrap().remove("floor_share");
        for side in ["base", "total"] {
            let current = pay[side]["current"].clone();
            pay[side] = json!({"postings":null, "low":null, "median":null, "note":"",
                "high":null, "current":current, "change_pct":null});
        }
    }
    for row in report["tables"][2]["rows"].as_array_mut().unwrap() {
        row[3] = json!("-");
        row[9] = json!("too many wrong");
    }
    report["tables"][3]["rows"] = json!([]);
    report["samples"][4]["status"] = json!("too many wrong");
    assert_eq!(serde_json::from_slice::<Value>(body).unwrap(), page);
    // Steps 15 and 17 pin the original digest on either side of this edit.
    expected["result"]["checks"]["pay"] = json!({"found":5, "sampled":5, "labelled":5,
        "right":0, "status":"too many wrong", "value":null, "low":null, "high":null, "share_low":null});
    assert_eq!(saved, expected);
}

fn filled_report(home: &Home) -> Value {
    let path = home.data.join("jobs/profession/2026-11-20-64a87152.json");
    let text = store(home, &keys(home))
        .read_text(&path, None, false)
        .unwrap()
        .unwrap();
    serde_json::from_str(&text).unwrap()
}

fn replay(name: &str, now: &str, case: &Value) {
    let home = home(now, case);
    let state = server(&home);
    for (i, step) in case["steps"].as_array().unwrap().iter().enumerate() {
        let at = format!("{name} step {i}: {}", step["body"]);
        let method = str_of(&step["method"]);
        let all_pay_wrong = name == "filled" && i == 16;
        let before = all_pay_wrong.then(|| filled_report(&home));
        let since = event_lines(&home).len();
        let outcome = send(&state, method, step["body"].as_str().unwrap_or(""));
        let Outcome::Answer(response) = outcome else {
            panic!("{at}: forwarded");
        };
        assert_eq!(json!(response.status), step["status"], "{at}");
        let mut changes = Vec::new();
        let mut expected_events = step["events"].clone();
        match (name, i, step.get("want")) {
            ("filled", 16, Some(want)) => {
                rejected_pay(&home, before.unwrap(), str_of(want), &response.body);
                expected_events[0]["checked"] = json!(5);
            }
            ("two-reports", 0 | 8, Some(want)) => {
                let expected = str_of(want);
                assert_eq!(expected.matches(APPLY).count(), 2);
                assert_eq!(
                    response.body,
                    expected.replace(APPLY, LABEL).as_bytes(),
                    "{at}"
                );
            }
            ("two-reports", 6 | 7, None) => {
                let body = std::str::from_utf8(&response.body).unwrap();
                assert_eq!(body.matches(LABEL).count(), 2, "{at}");
                assert_eq!(
                    json!(digest(body.replace(LABEL, APPLY).as_bytes())),
                    step["want_sha256"],
                    "{at}"
                );
                changes.push((APPLY.into(), LABEL.into()));
            }
            (_, _, Some(want)) => assert_eq!(
                std::str::from_utf8(&response.body),
                Ok(native_verdicts(str_of(want), &mut changes).as_str()),
                "{at}"
            ),
            (_, _, None) => assert_eq!(json!(digest(&response.body)), step["want_sha256"], "{at}"),
        }
        assert_eq!(
            json!(response.header("X-Careerbrew-Cache")),
            step["cache"],
            "{at}"
        );
        assert_eq!(json!(events(&home, since)), expected_events, "{at}");
        if let Some(want) = step.get("reports").filter(|_| !all_pay_wrong) {
            assert_eq!(&reports(&home, &changes), want, "{at}");
        }
    }
}

/// Only a valid check reaches the missing reader and logs a refusal.
fn missing_reader_and_invalid_requests(now: &str, case: &Value) {
    let home = home(now, case);
    let state = server(&home);
    let before = snapshot(&home);
    for body in [
        r#"{"action": "label", "rule": 4, "marks": {"a": "r"}}"#,
        r#"{"action": "label", "rule": "pay", "marks": ["r"]}"#,
        r#"{"action": "label", "rule": "pay", "marks": {"a": 1}}"#,
        "{",
    ] {
        assert!(
            matches!(send(&state, "POST", body), Outcome::Forward(_)),
            "{body}"
        );
    }
    assert_eq!(snapshot(&home), before);

    let check = r#"{"action": "check", "from": "analyst", "to": "AI engineer"}"#;
    let Outcome::Answer(reply) = send(&state, "POST", check) else {
        panic!("a missing reader should give the install command");
    };
    assert_eq!(reply.status, 400);
    let body: Value = serde_json::from_slice(&reply.body).unwrap();
    assert_eq!(
        body["error"],
        "career-ops is not installed; run `careerbrew ops install`"
    );
    assert_eq!(snapshot(&home).0, before.0);
    assert_eq!(
        events(&home, before.1.len()),
        vec![json!({"event": "web.act", "route": "jobs.profession", "status": "refused"})]
    );
}

/// Every file below `dir` but the logs, with its bytes.
fn files_below(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.ends_with("logs") {
            continue;
        }
        if path.is_dir() {
            files_below(&path, out);
        } else {
            let bytes = std::fs::read(&path).unwrap();
            out.insert(path, bytes);
        }
    }
}

fn snapshot(home: &Home) -> (BTreeMap<PathBuf, Vec<u8>>, Vec<String>) {
    let mut files = BTreeMap::new();
    files_below(&home.data, &mut files);
    (files, event_lines(home))
}

/// Forward unsupported files without changing the home or log. Malformed
/// report JSON gets a native read error event, as in the recorded replay.
fn hands_over(now: &str, case: &Value) {
    let (report, saved) = case["files"]
        .as_object()
        .unwrap()
        .iter()
        .find(|(name, _)| name.starts_with("jobs/profession/"))
        .unwrap();
    let saved: Value = serde_json::from_str(str_of(saved)).unwrap();
    let row = str_of(&saved["samples"]["pay"][0]["id"]);
    let mark = json!({"action": "label", "rule": "pay", "marks": {row: "r"}}).to_string();
    let numbered = json!({"action": "label", "id": 5, "rule": "pay", "marks": {row: "r"}});
    let changed = |key: &str, value: Value| {
        let mut out = saved.clone();
        out[key] = value;
        out.to_string()
    };
    let huge = format!("current_pay_cad_year: 1{}\n", "0".repeat(400));
    let setting = format!("{{\"hours_per_week\": 1{}}}", "0".repeat(400));
    let report = report.as_str();
    let preferences = "jobs/preferences-2027.yaml";
    let folder = "jobs/profession/x.json/keep";
    let log = "jobs/applications.jsonl";
    let one_item = changed("labels", json!([["education"]]));
    let number = changed("labels", json!(5));
    let naive = changed("at", json!("2026-11-20T09:00:00"));
    let leap = changed("at", json!("2026-11-20T23:59:60+00:00"));
    let zulu = changed("at", json!("2026-11-20T09:00:00z"));
    let broken = || "{".to_owned();
    let mut samples = saved["samples"].clone();
    samples["pay"][0].as_object_mut().unwrap().remove("label");
    let unlabelled = changed("samples", samples);
    let skills = "skills: 1\n".to_owned();
    let without = |key: &str| {
        let mut out = saved.clone();
        out.as_object_mut().unwrap().remove(key);
        out.to_string()
    };
    let first_row = |key: &str, value: Value| {
        let mut rows = saved["rows"].clone();
        rows[0][key] = value;
        changed("rows", rows)
    };
    let pay = json!([{"currency": "CAD", "low": 1, "high": 2, "basis": "base",
        "region": "United States\u{301}", "quote": "board pay field"}]);
    let no_occupations = without("occupations");
    let no_rates = without("rates");
    let region = first_row("pay", pay);
    let location = first_row("location", json!("Toronto, Canada\u{301}"));
    let title = first_row("title", json!("AI Engineer Canada\u{301}"));
    // The name, the file to write, its text and whether the view forwards too.
    let damage = [
        ("a one-item label", report, one_item, false),
        ("labels not a list", report, number, false),
        ("a time without an offset", report, naive, true),
        ("a leap second", report, leap, true),
        ("a lowercase z", report, zulu, true),
        (
            "a damaged report",
            "jobs/profession/broken.json",
            broken(),
            true,
        ),
        (
            "a dotfile report",
            "jobs/profession/.hidden.json",
            broken(),
            true,
        ),
        ("a folder as a report", folder, broken(), true),
        ("a damaged search", "jobs/search.json", broken(), true),
        ("a damaged application log", log, broken(), true),
        ("a huge current pay", preferences, huge, true),
        ("a huge search setting", "jobs/search.json", setting, true),
        ("a sample row without a label", report, unlabelled, true),
        ("skills that are a number", "profile.yaml", skills, true),
        ("no occupations", report, no_occupations, true),
        ("no rates", report, no_rates, true),
        ("a mark after a region", report, region, true),
        ("a mark after a location", report, location, true),
        ("a mark after a place in a title", report, title, true),
    ];
    for (name, file, text, view) in damage {
        let home = home(now, case);
        let path = home.data.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        let state = server(&home);
        let before = snapshot(&home);
        let post = send(&state, "POST", &mark);
        assert!(matches!(post, Outcome::Forward(_)), "{name}: POST");
        if view {
            let get = send(&state, "GET", "");
            if matches!(name, "a damaged report" | "a dotfile report") {
                assert!(
                    matches!(get, Outcome::Answer(reply) if reply.status == 500),
                    "{name}: GET"
                );
            } else {
                assert!(matches!(get, Outcome::Forward(_)), "{name}: GET");
            }
        }
        let after = snapshot(&home);
        assert!(after.0 == before.0, "{name}: data files changed");
        if matches!(name, "a damaged report" | "a dotfile report") {
            assert_eq!(
                events(&home, before.1.len()),
                vec![json!({"event": "web.api", "route": "jobs.profession", "status": "error"})],
                "{name}: GET event"
            );
        } else {
            assert_eq!(after.1, before.1, "{name}: event log");
        }
    }

    // An id that is not text; then the same mark on the whole home is native.
    let home = home(now, case);
    let state = server(&home);
    let before = snapshot(&home);
    let outcome = send(&state, "POST", &numbered.to_string());
    assert!(matches!(outcome, Outcome::Forward(_)), "a numbered id");
    assert_eq!(snapshot(&home), before, "a numbered id");
    let Outcome::Answer(response) = send(&state, "POST", &mark) else {
        panic!("the whole home forwards the mark");
    };
    assert_eq!(response.status, 200);

    keeps_a_read_only_folder(now, case, &mark);
    // A sharp s is read like any other letter (#3096).
    for company in ["Newer Sample", "Stra\u{df}e Sample"] {
        let shown = answer_after_another_save(now, case, report, row, json!(company));
        assert!(shown.contains("zz-newer"), "the older report is shown");
    }
    // A company that is not text cannot be read: the answer comes from the
    // report it marked.
    let held = answer_after_another_save(now, case, report, row, json!(7));
    assert!(!held.contains("zz-newer"), "{held}");
    assert!(held.contains(str_of(&saved["id"])), "{held}");
}

/// A mark that cannot be written is Python's to report.
fn keeps_a_read_only_folder(now: &str, case: &Value, mark: &str) {
    let home = home(now, case);
    let state = server(&home);
    let folder = home.data.join("jobs/profession");
    let mode = |bits| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(bits));
    mode(0o500).unwrap();
    let before = snapshot(&home);
    let outcome = send(&state, "POST", mark);
    mode(0o700).unwrap();
    assert!(matches!(outcome, Outcome::Forward(_)), "a read-only folder");
    assert_eq!(snapshot(&home), before, "a read-only folder");
}

/// The view after a mark, with a newer report saved between the write and
/// the second read. `company` is in that report.
fn answer_after_another_save(
    now: &str,
    case: &Value,
    report: &str,
    row: &str,
    company: Value,
) -> String {
    let home = home(now, case);
    let ctx = Context::from_env().unwrap();
    let mut newer: Value = serde_json::from_str(str_of(&case["files"][report])).unwrap();
    newer["id"] = json!("zz-newer");
    newer["at"] = json!("2027-01-01T00:00:00+00:00");
    newer["rows"][0]["company"] = company;
    let marks = BTreeMap::from([(row.to_owned(), "r".to_owned())]);
    let save = || {
        let path = home.data.join("jobs/profession/zz-newer.json");
        std::fs::write(path, newer.to_string()).unwrap();
    };
    let marked = profession::mark_then(&ctx.root, &ctx, "latest", "pay", &marks, save);
    let Some(Marked::Saved { view, .. }) = marked else {
        panic!("the mark is not saved");
    };
    careerbrew_vault::json_yaml::json_write(&view).unwrap()
}

fn serves_with_an_unrelated_report_and_no_tracker(now: &str, case: &Value) {
    let home = home(now, case);
    let reports = home.data.join("career-ops/reports");
    std::fs::create_dir_all(&reports).unwrap();
    std::fs::write(
        reports.join("01-synthetic.md"),
        "# Synthetic Company - Engineer\r\n\r\nSynthetic report.\r\n",
    )
    .unwrap();
    let Outcome::Answer(response) = send(&server(&home), "GET", "") else {
        panic!("an unrelated report made the profession view forward");
    };
    assert_eq!(response.status, 200);
    let body: Value = serde_json::from_slice(&response.body).unwrap();
    assert!(body["report"]["id"].is_string(), "{body}");
}

/// One test: the process environment names the home.
#[test]
fn profession_routes_answer_as_python_does() {
    let recorded: Value = serde_json::from_str(include_str!("fixtures/profession.json")).unwrap();
    let now = str_of(&recorded["now"]);
    let homes = recorded["homes"].as_object().unwrap();
    for name in [
        "new",
        "inputs-only",
        "filled",
        "two-reports",
        "assumed",
        "sealed",
        "plugin",
        "far-zone",
        "team",
        "damaged",
    ] {
        replay(name, now, &homes[name]);
    }
    missing_reader_and_invalid_requests(now, &homes["filled"]);
    hands_over(now, &homes["filled"]);
    serves_with_an_unrelated_report_and_no_tracker(now, &homes["filled"]);
}
