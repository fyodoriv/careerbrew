//! Host-dependent inputs to the learning and report fixtures.
use serde_json::{json, Value};
use std::path::Path;
use std::{env, fs};

// Intentional differences (#3349). Verify the original collection error
// and a separate in-test failure. Both must pass on the PR commit.
fn grading_calls() -> Value {
    let base = "def add(a, b):\n    return a + b\n";
    let solution = format!("{base}\n\ndef double(n):\n    return 2 * n\n");
    let merged = format!("{base}\n\ndef double(n):\n    return add(n, n)\n");
    let original = "from toy import double\n\n\ndef test_double():\n    assert double(4) == 8\n";
    let inside = "def test_double():\n    from toy import double\n    assert double(4) == 8\n";
    let paths = r#"from pathlib import Path
import pytest

@pytest.mark.parametrize("p", [str(Path(__file__).resolve())])
def test_double(p):
    from toy import double
    assert Path(p).is_file()
    assert double(4) == 8
"#;
    let call = |source: &str, code: i32, test: &str| {
        let args = "-m pytest -q -rA --color=no --no-header -p no:cacheprovider -p no:xdist tests/test_double.py";
        let argv = args.replace(' ', "\0") + "\0";
        let inputs = format!(
            "{}  -\n{}  src/toy/__init__.py\n{}  tests/test_double.py\n",
            super::digest(&argv),
            super::digest(source),
            super::digest(test)
        );
        json!({"input": super::digest(&inputs), "code": code})
    };
    json!([
        call(base, 2, original),
        call(&merged, 0, original),
        call(base, 2, original),
        call(&solution, 0, original),
        call(base, 2, original),
        call(&merged, 0, original),
        call(&solution, 0, original),
        call(base, 1, inside),
        call(&merged, 0, inside),
        call(base, 1, paths),
        call(&merged, 0, paths),
        call(&solution, 0, paths)
    ])
}

pub fn prepare(home: &Path, python: &Path, replay: bool) {
    let dir = home.join("checks");
    fs::create_dir_all(&dir).unwrap();
    let runner = super::root().join("xtask/tests/fixtures/component-pytest.sh");
    if replay {
        // The recorded runner validates the input and returns only an exit
        // code. Supply the corresponding pytest node in this Rust fixture.
        use std::os::unix::fs::PermissionsExt;
        let script = fs::read_to_string(runner).unwrap().replace(
            "exit \"$code\"",
            r#"
case "$code" in
    1) echo 'FAILED tests/test_double.py::test_double' ;;
    0) case "$n" in
        10|11) echo "PASSED tests/test_double.py::test_double[$PWD/tests/test_double.py]" ;;
        *) echo 'PASSED tests/test_double.py::test_double' ;;
    esac ;;
esac
exit "$code""#,
        );
        fs::write(dir.join("runner"), script).unwrap();
        fs::set_permissions(dir.join("runner"), fs::Permissions::from_mode(0o700)).unwrap();
        for (i, call) in grading_calls().as_array().unwrap().iter().enumerate() {
            fs::write(
                dir.join(format!("{i}.expected")),
                format!("{}\n", call["input"].as_str().unwrap()),
            )
            .unwrap();
            fs::write(
                dir.join(format!("{i}.replay")),
                format!("{}\n", call["code"]),
            )
            .unwrap();
        }
    } else {
        std::os::unix::fs::symlink(runner, dir.join("runner")).unwrap();
        fs::write(dir.join("python"), format!("{}\n", python.display())).unwrap();
    }
}

pub fn calls(home: &Path) -> Value {
    let dir = home.join("checks");
    let mut calls = Vec::new();
    for i in 0.. {
        let code = dir.join(format!("{i}.code"));
        if !code.exists() {
            break;
        }
        let code: i32 = fs::read_to_string(code).unwrap().trim().parse().unwrap();
        let inputs = fs::read_to_string(dir.join(format!("{i}.inputs"))).unwrap();
        calls.push(json!({"input":super::digest(&inputs), "code":code}));
    }
    if home.ends_with("rust") {
        assert_eq!(Value::Array(calls), grading_calls());
        let recorded = super::component_answer("rust12")["pytest"].take();
        assert_eq!(
            recorded
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v["code"].as_i64().unwrap())
                .collect::<Vec<_>>(),
            [2, 0, 2, 0, 0]
        );
        return recorded;
    }
    // Initial attempt, fix, measurement before and after, then the CLI check.
    assert_eq!(calls.len(), 5, "missing or extra nested pytest run");
    Value::Array(calls)
}

// Python maps the machine's OS and architecture to these public labels.
// Check them before replacing just those fields in the compact report.
pub fn portable_report(text: &str, report: &Value) -> String {
    let os = match env::consts::OS {
        "macos" => "darwin",
        "linux" => "linux",
        _ => "other",
    };
    let arch = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        _ => "other",
    };
    let row = report["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "telemetry-allowlist")
        .unwrap();
    let events = row["result"]["events"].as_array().unwrap();
    let mut count = 0;
    for event in events.iter().filter(|event| !event.is_null()) {
        assert_eq!(event["properties"]["os"], os, "unexpected OS");
        assert_eq!(event["properties"]["arch"], arch, "unexpected architecture");
        count += 1;
    }
    assert!(count > 0);
    let mut result = text.to_owned();
    for (key, value) in [("os", os), ("arch", arch)] {
        let pair = format!(r#""{key}":"{value}""#);
        assert_eq!(result.matches(&pair).count(), count);
        result = result.replace(&pair, &format!(r#""{key}":"<host>""#));
    }
    result
}

#[test]
#[should_panic(expected = "unexpected OS")]
fn recorded_component_rejects_a_wrong_os() {
    let report = json!({"cases":[{"id":"telemetry-allowlist","result":{"events":[{"properties":{"os":"wrong"}}]}}]});
    portable_report(&report.to_string(), &report);
}

#[test]
fn recorded_component_rejects_a_changed_pytest_input() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    fs::create_dir_all(home.join("src/toy")).unwrap();
    fs::create_dir(home.join("tests")).unwrap();
    fs::write(home.join("src/toy/__init__.py"), "changed").unwrap();
    fs::write(home.join("tests/test_double.py"), "changed").unwrap();
    fs::create_dir(home.join("checks")).unwrap();
    fs::write(home.join("checks/0.expected"), "wrong\n").unwrap();
    fs::write(home.join("checks/0.replay"), "0\n").unwrap();
    std::os::unix::fs::symlink(
        super::root().join("xtask/tests/fixtures/component-pytest.sh"),
        home.join("checks/runner"),
    )
    .unwrap();
    let status = std::process::Command::new(home.join("checks/runner"))
        .current_dir(&home)
        .env("PYTHONPATH", format!("{0}/src:{0}", home.display()))
        .args(["-m", "pytest", "tests/test_double.py"])
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(125));
    assert!(!home.join("checks/0.code").exists());
}

// The feed fixture removes TZ before reading this timestamp. Use the system
// zone for the date in the fixture, independent of the replay process's TZ.
fn system_zone() -> chrono_tz::Tz {
    fs::canonicalize("/etc/localtime")
        .ok()
        .and_then(|path| {
            path.to_str()?
                .split_once("/zoneinfo/")?
                .1
                .parse::<chrono_tz::Tz>()
                .ok()
        })
        .unwrap_or(chrono_tz::UTC)
}

fn system_time() -> String {
    use chrono::TimeZone;
    system_zone()
        .with_ymd_and_hms(2026, 10, 21, 16, 0, 0)
        .single()
        .unwrap()
        .to_rfc3339()
}

// Keep the original byte comparison while recording. Only the digest uses
// the UTC and Linux spelling, after checking the host's exact values.
fn checked_field(text: &str, expected: &str, canonical: &str, count: usize) -> String {
    assert_eq!(
        text.matches(expected).count(),
        count,
        "unexpected host field {expected}"
    );
    text.replace(expected, canonical)
}

fn feed(text: &str, system: &str) -> String {
    checked_field(
        text,
        &format!(r#""system": "{system}""#),
        r#""system": "2026-10-21T16:00:00+00:00""#,
        1,
    )
}

// Only the unpinned header reads the wall clock. A run spanning midnight
// may write either day's header. Leave the pinned dates and counts intact.
pub fn memory(
    text: &str,
    started: chrono::DateTime<chrono::Utc>,
    ended: chrono::DateTime<chrono::Utc>,
) -> String {
    let zone = system_zone();
    let header = |stamp: chrono::DateTime<chrono::Utc>| {
        format!(
            r###""unpinned_header": "## {} work tools"###,
            stamp.with_timezone(&zone).date_naive()
        )
    };
    let first = header(started);
    let expected = if text.contains(&first) {
        first
    } else {
        header(ended)
    };
    checked_field(
        text,
        &expected,
        r###""unpinned_header": "## <today> work tools"###,
        1,
    )
}

// The exercise runner sets a 768 MiB limit. Linux enforces it. On macOS
// the kernel refuses the request and the runner inherits the soft limit.
fn exercise_limits() -> (&'static str, i32) {
    if !cfg!(target_os = "macos") {
        return ("limited", libc::SIGKILL);
    }
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit writes to a valid, exclusively borrowed structure.
    assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_AS, &mut limit) }, 0);
    let memory = match limit.rlim_cur {
        libc::RLIM_INFINITY => "unlimited",
        805_306_368 => "limited",
        _ => "other",
    };
    (memory, libc::SIGXCPU)
}

fn exercises(text: &str, (memory, signal): (&str, i32)) -> String {
    let text = checked_field(text, &format!(r#";as={memory}""#), r#";as=limited""#, 4);
    let (before, cpu) = text.split_once(r#""label":"cpu-limit","#).unwrap();
    let cpu = checked_field(
        cpu,
        &format!(r#""signal":{signal},"stage":"tests""#),
        r#""signal":9,"stage":"tests""#,
        1,
    );
    format!(r#"{before}"label":"cpu-limit",{cpu}"#)
}

// US-133 added one command, two events and one goal kind after the recorded pin.
// Drop exactly that text, once for each list that holds it, before the digest.
fn without(text: &str, added: &str, list: &str) -> String {
    if !text.contains(added) {
        return text.to_owned();
    }
    checked_field(text, added, "", text.matches(list).count())
}

/// Drops an added event that is also a command: only the event list loses it.
fn without_event(text: &str, name: &str) -> String {
    const LIST: &str = r#""event_names":["#;
    let mut parts = text.split(LIST);
    let mut kept = parts.next().unwrap().to_owned();
    for part in parts {
        let (events, rest) = part.split_once(']').unwrap();
        let events = checked_field(events, &format!(r#""{name}","#), "", 1);
        kept.push_str(&format!("{LIST}{events}]{rest}"));
    }
    kept
}

#[test]
fn recorded_component_keeps_a_command_with_the_name_of_an_added_event() {
    let list = r#"{"command_names":["a","b.c","d"],"sets":{"event_names":["a","b.c","d"]}}"#;
    let old = r#"{"command_names":["a","b.c","d"],"sets":{"event_names":["a","d"]}}"#;
    assert_eq!(without_event(list, "b.c"), old);
    assert!(std::panic::catch_unwind(|| without_event(list, "b.x")).is_err());
}

#[test]
fn recorded_component_drops_only_the_added_names() {
    let list = r#"{"command_names":["work.gaps","work.growth","work.impact"]}"#;
    let old = r#"{"command_names":["work.gaps","work.impact"]}"#;
    assert_eq!(
        without(list, r#""work.growth","#, r#""command_names""#),
        old
    );
    assert_eq!(without(old, r#""work.growth","#, r#""command_names""#), old);
    let twice = format!("{list}{}", r#""work.growth","#);
    assert!(std::panic::catch_unwind(|| without(
        &twice,
        r#""work.growth","#,
        r#""command_names""#
    ))
    .is_err());
}

// The judge case hashes one real skill, and its text may change after the pin.
// Check both hashes against the file, then use the hashes of the pinned text.
// A pin with another skill text needs a new pair here.
const PINNED_SKILL: [&str; 2] = [
    "0ffac96964c0ed6a787a2968d545ce508774350195cf3fc0380e3ebf81b9222f",
    "56b53bc33389db4acc69b1d53171553e1c0b8c032f56c79ed74c1a334e5e224d",
];

fn judged_skill(text: &str, skill: &str) -> String {
    // A recording reads the skill of the pinned checkout.
    if PINNED_SKILL.iter().all(|hash| text.contains(hash)) {
        return text.to_owned();
    }
    let report: Value = serde_json::from_str(text).unwrap();
    let cases = report["cases"].as_array().unwrap();
    let row = cases.iter().find(|r| r["id"] == "judge-text").unwrap();
    // This answer names no real skill, so it holds only the system text.
    let system = row["result"]["answer_messages"][0]["content"]
        .as_str()
        .unwrap();
    let first = Value::from(format!("{system}{skill}"));
    let answer = format!(
        r#"[{{"content": {first}, "role": "system"}}, {{"content": "teach me", "role": "user"}}]"#
    );
    let mut text = text.to_owned();
    for (key, real, pinned) in [
        ("real_skill_sha", skill, PINNED_SKILL[0]),
        ("real_answer_sha", answer.as_str(), PINNED_SKILL[1]),
    ] {
        let field = |hash: &str| format!(r#""{key}": "{hash}""#);
        text = checked_field(&text, &field(&super::digest(real)), &field(pinned), 1);
    }
    text
}

#[test]
fn recorded_component_checks_the_judged_skill() {
    let report = |skill: &str, answer: &str| {
        format!(
            r#"{{"cases": [{{"id": "judge-text", "result": {{"answer_messages": [{{"content": "system "}}], "real_answer_sha": "{answer}", "real_skill_sha": "{skill}"}}}}]}}"#
        )
    };
    let skill = "a \"new\" text\n";
    let answer = super::digest(
        r#"[{"content": "system a \"new\" text\n", "role": "system"}, {"content": "teach me", "role": "user"}]"#,
    );
    let pinned = report(PINNED_SKILL[0], PINNED_SKILL[1]);
    assert_eq!(
        judged_skill(&report(&super::digest(skill), &answer), skill),
        pinned
    );
    assert_eq!(judged_skill(&pinned, skill), pinned);
    for wrong in [
        report(&super::digest("old"), &answer),
        report(&super::digest(skill), &super::digest("old")),
        report(PINNED_SKILL[0], &answer),
    ] {
        assert!(std::panic::catch_unwind(|| judged_skill(&wrong, skill)).is_err());
    }
}

pub fn report_digest(bin: Option<&str>, text: &str) -> String {
    match bin {
        Some("feed-component") => super::digest(&feed(text, &system_time())),
        Some("exercises-component") => super::digest(&exercises(text, exercise_limits())),
        Some("reports-component") => {
            let text = without(text, r#""work.growth","#, r#""command_names""#);
            let events = r#""growth.day","growth.idea","#;
            let text = without(&text, events, r#""event_names""#);
            // Native only (#1): the Work day view.
            let routes = r#""work.projects","workday"]"#;
            let text = if text.contains(routes) {
                checked_field(&text, routes, r#""work.projects"]"#, 1)
            } else {
                text
            };
            // Native only (#223): a judged draft writes its own event.
            let text = without_event(&text, "draft.judge");
            // #414 intentional difference: the levels.fyi sign-in and its scans.
            let text = without_event(&text, "jobs.levels");
            let text = without_event(&text, "jobs.levels_sign_in");
            // Native only: the size check of the crucial docs, and two action names.
            let text = without(&text, r#""day.budget","#, r#""command_names""#);
            let text = without(&text, r#""day.question.due","#, r#""command_names""#);
            let text = without(&text, r#""crucial","#, r#""actions":["#);
            let text = without(&text, r#""fill","#, r#""actions":["#);
            // Native only: the levels.fyi sign-in, and the page of the work day.
            let text = without(&text, r#""jobs.levels-sign-in","#, r#""command_names""#);
            let text = without(&text, r#""work.brief","#, r#""command_names""#);
            let text = without(&text, r#""work.start","#, r#""command_names""#);
            let text = without(&text, r#""work.chat","#, r#""command_names""#);
            // #3162 adds a top-level command as well as its two subcommands.
            let text = without(&text, r#""board","board.add","board.next","#, r#""command_names""#);
            let text = without(&text, r#""study","study.answer","study.next","study.stats","#, r#""command_names""#);
            let text = without(&text, r#""work.measure","#, r#""command_names""#);
            let text = without(&text, r#""work.rank","#, r#""command_names""#);
            let text = without(&text, r#""work.label","#, r#""command_names""#);
            let text = without(&text, r#""work.teacher","#, r#""command_names""#);
            let text = without(&text, r#","workday""#, r#""view_routes":["#);
            // Native only (#2002): a clicked Open that did not open the web app.
            super::digest(&without(&text, r#""weblaunch","#, r#""command_names""#))
        }
        Some("teacher-component") => {
            let text = without(text, ", grow", "kind must be one of");
            // Intentional difference (#3146): a feedback of 2,100 letters stays whole.
            super::digest(&text.replace(&"x".repeat(2100), &"x".repeat(2000)))
        }
        // Intentional difference (#27): the repair text now asks before it changes the login.
        Some("setup-component") => super::digest(&checked_field(
            text,
            "the desktop app and GitHub CLI use different credentials. Keep the current setting if intentional. Only after the owner approves using the gh login, run careerbrew day start --fix --yes, reconnect and recheck",
            "the desktop app and GitHub CLI use different credentials; reconnect the GitHub connector and recheck",
            text.matches(r#""GitHub credential mismatch""#).count(),
        )),
        Some("voice-component") => {
            let file = super::root().join("skills/careerbrew-teacher/SKILL.md");
            super::digest(&judged_skill(text, &fs::read_to_string(file).unwrap()))
        }
        _ => super::digest(text),
    }
}

#[test]
fn recorded_component_checks_system_offset_and_limits() {
    let local = r#""system": "2026-10-21T16:00:00-04:00""#;
    let utc = r#""system": "2026-10-21T16:00:00+00:00""#;
    assert_eq!(feed(local, "2026-10-21T16:00:00-04:00"), utc);
    assert!(std::panic::catch_unwind(|| feed(local, "2026-10-21T16:00:00+00:00")).is_err());
    let sample = |memory: &str, signal: i32| {
        json!({"checks": vec![format!("probe;as={memory}"); 4],
               "label":"cpu-limit","signal":signal,"stage":"tests"})
        .to_string()
    };
    let mac = sample("unlimited", 24);
    let linux = sample("limited", 9);
    assert_eq!(exercises(&mac, ("unlimited", 24)), linux);
    assert_eq!(exercises(&linux, ("limited", 9)), linux);
    for wrong in [
        linux.replacen(";as=limited", ";as=unlimited", 1),
        sample("limited", 24),
    ] {
        assert!(std::panic::catch_unwind(|| exercises(&wrong, ("limited", 9))).is_err());
    }
}

#[test]
fn recorded_component_checks_unpinned_day() {
    let now = chrono::Utc::now();
    let header = |stamp: chrono::DateTime<chrono::Utc>| {
        format!(
            r###""unpinned_header": "## {} work tools: 1 new item(s)""###,
            stamp.with_timezone(&system_zone()).date_naive()
        )
    };
    let later = now + chrono::Duration::days(2);
    assert_eq!(
        memory(&header(now), now, now),
        memory(&header(later), later, later)
    );
    assert!(std::panic::catch_unwind(|| memory(&header(now), later, later)).is_err());
}
