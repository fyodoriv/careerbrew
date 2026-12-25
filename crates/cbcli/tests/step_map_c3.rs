//! Part C of the unit test map (#2088), agent feed reviews (#425) and sources
//! the agent reads (#184). A flow is made-up files and a script. Python's
//! answers to the whole flow are recorded; a normal run compares the Rust
//! program with them.
//!
//! A script has one command on each line. `$D` is the data folder, `$R` the
//! folder that holds it, and `$ID` the last id shown. `@10-20` sets the clock
//! to that day of 2026.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;

use common::*;
use serde_json::{json, Value};
use std::{fs, path::Path};

const NOW: &str = "2026-10-20T09:00:00+00:00";
const MANIFEST: &str = "../p/careerbrew-plugin.yaml";

/// The words of one line. Single quotes hold a word that has spaces.
fn words(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    for ch in line.chars() {
        match ch {
            '\'' => quoted = !quoted,
            ' ' if !quoted => out.push(String::new()),
            _ => out.last_mut().unwrap().push(ch),
        }
    }
    out
}

fn hex_id(word: &str) -> bool {
    word.len() >= 8
        && word.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && word.bytes().any(|b| b.is_ascii_digit())
        && word.bytes().any(|b| b.is_ascii_alphabetic())
}

/// Hides the temporary folder, the repository and the random project ids.
fn mask(text: &str, home: &Home) -> String {
    let text = text
        .replace(home._dir.path().to_str().unwrap(), "<root>")
        .replace(common::repo().to_str().unwrap(), "<repo>");
    let lines = text
        .split_inclusive('\n')
        .map(|line| match line.split_once("incarnation_id: ") {
            Some((indent, _)) => format!("{indent}incarnation_id: <id>\n"),
            None => line.to_owned(),
        });
    lines.collect()
}

/// The files under the work and day folders.
fn saved(data: &Path, home: &Home) -> Value {
    let mut files = serde_json::Map::new();
    let mut open = vec![data.join("work"), data.join("day")];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(next).into_iter().flatten() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                open.push(path);
            } else if !path.to_str().unwrap().ends_with(".lock") {
                let name = path.strip_prefix(data).unwrap().to_str().unwrap();
                let text = String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned();
                files.insert(name.to_owned(), mask(&text, home).into());
            }
        }
    }
    Value::Object(files)
}

/// The rows of `checkup` about project sources. Its other rows are about this
/// machine.
fn project_rows(data: &Path, home: &Home) -> Value {
    let text = fs::read(data.join("out/reports/latest.json")).unwrap();
    let report: Value = serde_json::from_slice(&text).unwrap();
    let mut rows = Vec::new();
    for key in ["blockers", "done"] {
        for row in report[key].as_array().unwrap() {
            let label = row["label"].as_str().unwrap();
            if label.contains("project sources") {
                rows.push(json!([key, mask(label, home)]));
            }
        }
    }
    json!(rows)
}

/// Runs the script. The home stays, for what no command shows.
fn play(files: &[(&str, &str)], script: &str, side: &Side) -> (Value, Home) {
    let mut home = oracle::prepare_setup(&Setup {
        id: "map-c3",
        cli: &[],
        files: &[],
    });
    if files.iter().any(|(name, _)| *name == "work/sources.yaml") {
        // Each read of a source goes to an empty folder of answers: none works.
        let answers = home._dir.path().join("answers");
        fs::create_dir_all(&answers).unwrap();
        with_env(
            &mut home,
            "CAREERBREW_HTTP_FIXTURES",
            answers.to_str().unwrap(),
        );
        with_env(&mut home, "SYNTH_TOKEN", "synthetic");
    }
    if script.contains("checkup") {
        synthetic_index(&mut home);
        fake_tools(&mut home, &[("sysctl", "echo 0")]);
        with_env(&mut home, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    }
    let data = home.data.to_str().unwrap().to_owned();
    let root = home.data.parent().unwrap().to_str().unwrap().to_owned();
    for (name, text) in files {
        let path = home.data.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fs::create_dir_all(&home.data).unwrap();
    fs::write(home.data.join(".plaintext"), "").unwrap();
    let (mut now, mut last, mut said) = (NOW.to_owned(), String::new(), Vec::new());
    for line in script
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        if let Some(day) = line.strip_prefix('@') {
            let time = if day.contains('T') { "" } else { "T09:00" };
            now = format!("2026-{day}{time}:00+00:00");
            continue;
        }
        if let Some(name) = line.strip_prefix("keep ") {
            let text = fs::read_to_string(home.data.join(name)).unwrap();
            said.push(json!({"file": mask(&text, &home)}));
            continue;
        }
        let args: Vec<String> = words(line)
            .iter()
            .map(|arg| {
                arg.replace("$D", &data)
                    .replace("$R", &root)
                    .replace("$ID", &last)
            })
            .collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let got = observe_configured(&home, &args, side, |cmd| {
            cmd.env("CAREERBREW_NOW", &now);
        });
        let handed = got.events.iter().any(|e| e.contains("cli.native_fallback"));
        let native = matches!(side, Side::Native);
        assert!(!(native && handed), "{line} handed over to Python");
        let shown = got.stdout.split(|ch: char| !ch.is_ascii_alphanumeric());
        if let Some(id) = shown.into_iter().find(|word| hex_id(word)) {
            last = id.into();
        }
        said.push(match args[..] {
            ["checkup"] => project_rows(&home.data, &home),
            _ => json!({"code": got.code, "out": mask(&got.stdout, &home)}),
        });
    }
    let files = saved(&home.data, &home);
    (json!({"said": said, "files": files}), home)
}

/// Compares the whole flow with Python and returns the native answer.
fn same(name: &str, files: &[(&str, &str)], script: &str) -> (Value, Home) {
    let inputs = json!([files, script, NOW]);
    let want = oracle::answer(&format!("flow/{name}"), inputs, || {
        play(files, script, &Side::Python).0
    });
    let (got, home) = play(files, script, &Side::Native);
    assert_eq!(got, want, "{name}");
    (got, home)
}

/// The objects of one kind at any depth.
fn find_kind<'a>(value: &'a Value, kind: &str, found: &mut Vec<&'a Value>) {
    match value {
        Value::Object(map) if map.get("kind").is_some_and(|k| k == kind) => found.push(value),
        Value::Object(map) => map.values().for_each(|v| find_kind(v, kind, found)),
        Value::Array(rows) => rows.iter().for_each(|v| find_kind(v, kind, found)),
        _ => {}
    }
}

#[test]
fn a_review_reaches_both_views_and_leaves_them() {
    let business = "name: acme\nversion: 0.1.0\npolicy:\n  agent_may_read_business: true\n";
    let event = "{\"id\":\"sample-1\",\"source\":\"chat\",\"at\":\"2026-12-01T11:00:00Z\",\
                 \"title\":\"Sample event\"}\n";
    let review = |needs: &str| {
        format!(
            "work feed analyze sample-1 --json '{{\"summary\":\"REVIEWCANARY check the sample\",\
             \"project\":\"sample\",\"needs_user\":{needs}}}'"
        )
    };
    let script = format!(
        "@12-01T13:00
         plugin add $R/p
         work feed add $D/events.jsonl
         {}
         work feed add $D/events.jsonl
         work feed retriage
         work feed show --show
         day inbox
         keep day/inbox.json
         {}
         work feed pending
         work feed show --show
         day accept feed-task-$ID
         day inbox",
        review("true"),
        review("false")
    );
    let files = [(MANIFEST, business), ("events.jsonl", event)];
    let (got, _home) = same("425-views", &files, &script);
    let said = got["said"].as_array().unwrap();
    let inbox = |step: usize| said[step]["out"].as_str().unwrap();
    assert!(inbox(6).contains("feed-task-"), "{}", inbox(6));
    assert!(inbox(6).contains("REVIEWCANARY"), "{}", inbox(6));
    let kept: Value = serde_json::from_str(said[7]["file"].as_str().unwrap()).unwrap();
    let mut proposals = Vec::new();
    find_kind(&kept, "feed-task", &mut proposals);
    assert_eq!(proposals.len(), 1, "{kept}");
    assert_eq!(proposals[0]["data"]["project"], "sample", "{kept}");
    assert_eq!(
        proposals[0]["data"]["title"], "REVIEWCANARY check the sample",
        "{kept}"
    );
    // The accept of the reviewed ask is refused.
    assert_eq!(said[11]["code"], 2, "{got}");
    assert!(!inbox(12).contains("feed-task-"), "{}", inbox(12));
}

#[test]
fn a_personal_event_leaves_the_asks() {
    let event = "{\"id\":\"IDCANARY\",\"at\":\"2026-12-01T11:00:00Z\",\"title\":\"TITLECANARY\"}\n";
    let script = "@12-01T13:00
        work feed add $D/events.jsonl
        work feed pending
        work feed analyze IDCANARY --json '{\"summary\":\"SUMMARYCANARY\",\"project\":\"\",\"needs_user\":true}'
        work feed mark IDCANARY personal
        work feed show";
    let (got, _home) = same("425-personal", &[("events.jsonl", event)], script);
    let out = got["said"][1]["out"].as_str().unwrap();
    assert_eq!(out.trim(), "1 pending event(s)");
    // `day inbox` hands this feed to Python: read what it would list.
    let stored = got["files"]["work/feed/events.jsonl"].as_str().unwrap();
    let rows: Vec<Value> = stored
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let asks = |personal| careerbrew_feed::feed::open_asks_ranked(&rows, personal, &[]);
    assert_eq!(asks(true).len(), 1, "{rows:?}");
    assert!(asks(false).is_empty(), "{rows:?}");
}

#[test]
fn a_source_the_agent_reads_names_the_agent_step() {
    let manifest = "name: acme\nversion: 0.1.0\nagent_reads: [slack]\n\
                    policy:\n  agent_may_read_business: true\n";
    let slack = "sources:\n- {kind: slack, token: 'env:SYNTH_TOKEN'}\n";
    let script = "@10-01
        plugin add $R/p
        work project add billing
        work project source billing chat C0SYNTH1
        @10-20
        checkup
        work project show billing";
    let files = [(MANIFEST, manifest), ("work/sources.yaml", slack)];
    let (got, _home) = same("184-chat", &files, script);
    let stored = got["files"]["work/projects.yaml"].as_str().unwrap();
    assert!(stored.contains("the agent reads chat sources"), "{stored}");
    let show = got["said"][4]["out"].as_str().unwrap();
    assert!(show.contains("read by agent"), "{show}");
    assert!(!show.contains("careerbrew connect"), "{show}");
    let check = "careerbrew work project check billing C0SYNTH1 --status \"<one line>\"";
    assert!(show.contains(check), "{show}");
}

#[test]
fn careerbrew_reads_a_local_doc_when_the_agent_reads_gdocs() {
    let manifest = "name: acme\nversion: 0.1.0\nagent_reads: [gdocs]\n\
                    policy:\n  agent_may_read_business: true\n";
    let notes = "# Billing\n\n- decided: ship the export first\n";
    let script = "@10-01
        plugin add $R/p
        work project add billing
        work project source billing doc $R/notes.md
        @10-20
        checkup
        work project show billing";
    let files = [(MANIFEST, manifest), ("../notes.md", notes)];
    let (got, _home) = same("184-doc", &files, script);
    let show = got["said"][4]["out"].as_str().unwrap();
    assert!(show.contains("read by careerbrew"), "{show}");
    assert!(show.contains("1 note(s)"), "{show}");
}

#[test]
fn housekeeping_names_no_sign_in_link() {
    let goals = "name,trackers\n\
                 goal-1,PROJ-1 https://docs.google.com/spreadsheets/d/s1 \
                 https://outlook.office.com/mail/inbox/id/AAQ1 \
                 https://example.slack.com/archives/C0SYNTH/p1697000000000100\n\
                 goal-2,PROJ-2\n";
    let script = "@10-01
        work project import $D/goals.csv
        @10-20
        day log";
    let (got, _home) = same("70-housekeeping", &[("goals.csv", goals)], script);
    let log = got["files"]["day/log-2026-10-20.md"].as_str().unwrap();
    let section = log.split("## Housekeeping").nth(1).expect("housekeeping");
    assert!(section.contains("PROJ-1"), "{log}");
    assert!(section.contains("PROJ-2"), "{log}");
    for host in ["google.com", "office.com", "slack.com"] {
        assert!(!section.contains(host), "{log}");
    }
}
