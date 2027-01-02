//! #3494. Run the real binary in independent synthetic homes.
mod common;
use common::{Home, Setup};
use serde_json::{json, Value};
use std::{fs, process::Output};

const TODAY: &str = "2026-12-03T10:00:00";
const TOMORROW: &str = "2026-12-04T10:00:00";
const SETTINGS: &str = "timezone: Etc/UTC\nrun_pages: false\n";
const FIXED: &[&str] = &[
    ".plaintext",
    "goals.yaml",
    "machine.yaml",
    "metrics.jsonl",
    "plugins.lock.json",
    "profile.yaml",
    "sensitive-terms.txt",
    "settings.yaml",
    "work/checks.yaml",
    "work/connectors.yaml",
    "work/evidence.jsonl",
    "work/live-sources.yaml",
    "work/outlook-auth.json",
    "work/projects.yaml",
    "work/sessions.json",
    "work/sources.yaml",
    "work/standup.json",
    "work/tasks.yaml",
    "work/team.yaml",
    "work/update-chat.json",
    "work/board.jsonl",
    "work/.board.jsonl.lock",
    "work/feed/direct-cycle.json",
    "work/feed/events.jsonl",
    "work/feed/feed-cycle.json",
    "work/feed/originals.jsonl",
    "day/calendars.yaml",
    "day/inbox.json",
    "day/loops.json",
    "day/signal-resets.json",
    "day/suggestions.jsonl",
    "day/work-history.json",
    "growth/days.jsonl",
    "jobs/search.json",
    "jobs/search-plan.json",
    "jobs/target.yaml",
    "tutor/exercise-attempts.jsonl",
    "tutor/synced-solved.json",
];
const FORMS: &[&str] = &[
    "plugins/demo/README.md",
    "ladders/demo.yaml",
    "work/agents/state.json",
    "work/agents/events.jsonl",
    "work/live/state.json",
    "work/live/cycles.jsonl",
    "day/handoff-2026-12-03.json",
    "day/log-2026-12-03.md",
    "day/plan-2026-12-02.json",
    "day/pm-2026-12-03.md",
    "day/pm-sent-2026-12-02.md",
    "day/pm-sent-outcome-2026-12-02.json",
    "day/pm-sent-receipt-2026-12-02.json",
    "day/pm-sending-2026-12-03.json",
    "day/pm-shown-2026-12-02.json",
    "day/pm-edits.jsonl",
    "day/pm-resets.json",
    "day/work-2026-12-03.json",
    "day/2026-12-03.jsonl",
    "out/reports/job-switch-demo.md",
];
const COMMANDS: &[&[&str]] = &[
    &["day", "plan"],
    &["day", "next"],
    &["work", "focus"],
    &["day", "log"],
    &["day", "pm-grade"],
    &["day", "send"],
    &["day", "end"],
    &["day", "run", "--json"],
    &["day", "check"],
    &["day", "history"],
    &["day", "render"],
    &["day", "watch", "once"],
];

#[test]
fn every_input_has_a_fixture() {
    let names = include_str!("../src/steps/rust15.rs")
        .split_once("pub(super) const BOARD_FILES:")
        .unwrap()
        .1
        .split_once("/// True when a day command")
        .unwrap()
        .0;
    let mut actual: Vec<_> = names.split('"').skip(1).step_by(2).collect();
    actual.sort_unstable();
    let mut expected = FIXED.to_vec();
    expected.sort_unstable();
    assert_eq!(actual, expected);
}

// Plain Thursday, no growth goal, saved plan, send destination or shown draft.
// Each letter names a command that must refuse. All other cells must pass
// with the clean command's status, including a preview's normal exit 2.
// p plan, n next, f focus, l log, g pm-grade, s send, e end, u run,
// c check, h history, r render, w watch, a start without refresh,
// b start with refresh, x Slack send with confirmation.
// Sources: promises::view::sent_day, cli.cmd_start, day.planner, day.log, day.pm_learn,
// workday.plan, workday.questions and day.watch (reader proof #3494).
const READERS: &[(&str, &str)] = &[
    (".plaintext", "pnflgseurchwabx"),
    ("settings.yaml", ""), // the existing settings link exception
    ("goals.yaml", "pnflgseurchwabx"),
    ("machine.yaml", "pnflgseurchwabx"),
    ("metrics.jsonl", "pnflgsewabx"),
    ("plugins.lock.json", "pnflgseurchwabx"),
    ("profile.yaml", "pnflgseurchwabx"),
    ("sensitive-terms.txt", "pnflgseurchwabx"),
    ("work/checks.yaml", "pnflgsewabx"),
    ("work/connectors.yaml", "pnflgsewabx"),
    ("work/evidence.jsonl", "pnflgsewabx"),
    ("work/live-sources.yaml", ""),
    ("work/outlook-auth.json", ""),
    ("work/projects.yaml", "pnflgseurchwabx"),
    ("work/sessions.json", "gseurchx"),
    ("work/sources.yaml", "pnflgsewabx"),
    ("work/standup.json", ""),
    ("work/tasks.yaml", "pnflgsewabx"),
    ("work/team.yaml", "wb"),
    ("work/update-chat.json", ""),
    ("work/board.jsonl", "w"),
    ("work/.board.jsonl.lock", "w"),
    ("work/feed/direct-cycle.json", ""),
    ("work/feed/events.jsonl", "nflgsewabx"),
    ("work/feed/feed-cycle.json", ""),
    ("work/feed/originals.jsonl", "wb"),
    ("day/calendars.yaml", "pnflgsewabx"),
    ("day/inbox.json", "lgsewabx"),
    ("day/loops.json", "eurch"),
    ("day/signal-resets.json", "lgsewabx"),
    ("day/suggestions.jsonl", "wb"),
    ("day/work-history.json", "eurch"),
    ("growth/days.jsonl", ""),
    ("jobs/search.json", "eurch"),
    ("jobs/search-plan.json", ""),
    ("jobs/target.yaml", ""),
    ("tutor/exercise-attempts.jsonl", ""),
    ("tutor/synced-solved.json", ""),
    ("plugins/demo/README.md", ""),
    ("ladders/demo.yaml", "pnflgsewabx"),
    ("work/agents/state.json", ""),
    ("work/agents/events.jsonl", "gseurchx"),
    ("work/live/state.json", ""),
    ("work/live/cycles.jsonl", ""),
    ("day/handoff-2026-12-03.json", "e"),
    ("day/handoff-2026-12-02.json", "ab"),
    ("day/log-2026-12-03.md", "lgseabx"),
    ("day/plan-2026-12-02.json", "pnflgsewabx"),
    ("day/plan-2026-12-03.json", "pnflgsewabx"),
    ("day/pm-2026-12-03.md", "gsex"),
    ("day/pm-sent-2026-12-02.md", "gseurchwbx"),
    ("day/pm-sent-2026-12-03.md", "wbx"),
    ("day/pm-sent-outcome-2026-12-02.json", ""),
    ("day/pm-sent-outcome-2026-12-03.json", "x"),
    ("day/pm-sent-receipt-2026-12-02.json", "gseurchx"),
    ("day/pm-sent-receipt-2026-12-03.json", "x"),
    ("day/pm-sending-2026-12-02.json", "x"),
    ("day/pm-sending-2026-12-03.json", "x"),
    ("day/pm-shown-2026-12-02.json", "gseurchx"),
    ("day/pm-shown-2026-12-03.json", "gsex"),
    ("day/pm-edits.jsonl", "gsewx"),
    ("day/pm-resets.json", "gsewx"),
    ("day/work-2026-12-02.json", "gseurchx"),
    ("day/work-2026-12-03.json", "gseurchwx"),
    ("day/2026-12-01.jsonl", ""),
    ("day/2026-12-02.jsonl", ""),
    ("day/2026-12-03.jsonl", "nflgsewabx"),
    ("day/2026-12-04.jsonl", ""),
    ("day/log-2026-12-02.md", ""),
    ("day/plan-2026-12-01.json", ""),
    ("day/pm-2026-12-02.md", ""),
    ("day/pm-sent-2026-11-29.md", ""),
    ("day/pm-sent-2026-11-18.md", ""),
    ("day/handoff-2026-12-04.json", ""),
    ("out/reports/job-switch-demo.md", ""),
];

const START: &[&str] = &["start", "--no-refresh", "--no-web", "--no-watch"];
const REFRESH: &[&str] = &["start", "--no-web", "--no-watch"];
const POST: &[&str] = &["day", "send", "--yes", "--via", "slack"];

fn wrong_cell(tag: char, rel: &str, refuses: bool, out: &Output, clean: &Output) -> bool {
    if !refuses {
        return out.status != clean.status
            || out.status.code() == Some(2) && out.stdout != clean.stdout;
    }
    let (code, words) = match (tag, rel) {
        ('w', "day/inbox.json") => (
            64,
            "refused: - Manual turn stopped. Cannot build today's inbox from the saved data. Run careerbrew day check.",
        ),
        (
            'a' | 'b',
            "goals.yaml" | "work/connectors.yaml" | "work/sources.yaml" | "work/tasks.yaml" | "day/inbox.json",
        ) => (64, "refused: possible causes; it may be none of these:"),
        ('w', _) => (
            64,
            "refused: - Manual turn stopped. A data file or folder is a link",
        ),
        ('l', "work/evidence.jsonl") => (1, "cannot read the evidence log"),
        ('l', "day/log-2026-12-03.md") => (1, "cannot read the saved day log"),
        ('s' | 'x', "day/log-2026-12-03.md") => (2, "cannot read the saved day log"),
        ('s' | 'x', "work/evidence.jsonl") => (2, "cannot read the evidence log"),
        ('s' | 'x', "day/pm-2026-12-03.md" | "day/pm-shown-2026-12-03.json") => {
            (2, "cannot read the saved PM draft")
        }
        (
            's' | 'x',
            "day/pm-sent-2026-12-02.md"
            | "day/pm-sent-receipt-2026-12-02.json"
            | "day/pm-shown-2026-12-02.json",
        ) => (2, "cannot read the previous workday's sent PM update"),
        ('x', _) if rel.starts_with("day/pm-sen") => (2, "cannot read the PM sent-state record"),
        _ => (64, "refused: - A day input is a symbolic link."),
    };
    let message = if code == 64 { &out.stderr } else { &out.stdout };
    out.status.code() != Some(code) || !String::from_utf8_lossy(message).contains(words)
}

#[test]
fn wrong_link_expectation_is_detected() {
    common::strict_here(TODAY);
    let h = home();
    let args = ["day", "plan"];
    let clean = run(&home(), &args);
    let rel = "day/2026-12-02.jsonl";
    fs::create_dir_all(h.data.join("day")).unwrap();
    std::os::unix::fs::symlink("../.plaintext", h.data.join(rel)).unwrap();
    let out = run(&h, &args);
    let (_, readers) = READERS.iter().find(|(path, _)| *path == rel).unwrap();
    assert!(wrong_cell('p', rel, !readers.contains('p'), &out, &clean));
}

#[test]
fn linked_records_by_reader() {
    common::strict_here(TODAY);
    let mut samples: Value =
        serde_json::from_str(include_str!("broken_inputs/samples.json")).unwrap();
    for rel in FIXED.iter().chain(FORMS) {
        assert_eq!(
            READERS.iter().filter(|(path, _)| path == rel).count(),
            1,
            "{rel}"
        );
    }
    let mut errors = Vec::new();
    let commands = COMMANDS.iter().copied().chain([START, REFRESH, POST]);
    for (tag, args) in "pnflgseuchrwabx".chars().zip(commands) {
        let clean_home = home();
        let clean = run(&clean_home, args);
        if tag == 'p' {
            let plan = "day/plan-2026-12-03.json";
            samples[plan] = Value::String(fs::read_to_string(clean_home.data.join(plan)).unwrap());
        }
        assert!(
            clean.status.code().is_some() && clean.status.code() != Some(64),
            "{args:?}"
        );
        for &(rel, refuses) in READERS {
            let h = home();
            if rel.starts_with("plugins/") {
                // No lock would represent an interrupted install, even without a link.
                put(&h, "plugins.lock.json", r#"{"plugins":{}}"#);
            }
            let target = h._dir.path().join("linked-input");
            let body = sample(&samples, rel);
            fs::write(&target, &body).unwrap();
            let link = h.data.join(rel);
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            if link.is_file() {
                fs::remove_file(&link).unwrap();
            }
            std::os::unix::fs::symlink(&target, &link).unwrap();
            let out = run(&h, args);
            let stop = refuses.contains(tag);
            if wrong_cell(tag, rel, stop, &out, &clean) {
                errors.push(format!(
                    "{args:?} {rel} refuse={stop} got {:?} {} {}",
                    out.status.code(),
                    String::from_utf8_lossy(&out.stdout)
                        .lines()
                        .next()
                        .unwrap_or_default(),
                    String::from_utf8_lossy(&out.stderr)
                        .lines()
                        .take(2)
                        .collect::<Vec<_>>()
                        .join(" ")
                ));
            }
            assert_eq!(fs::read_to_string(target).unwrap(), body, "{args:?} {rel}");
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn damaged_records_by_reader() {
    common::strict_here(TODAY);
    for (args, rel, expected) in [
        (&["day", "next"][..], "jobs/search.json", 0),
        (&["day", "plan"], "jobs/search.json", 0),
        (&["day", "history"], "day/work-history.json", 0),
        (&["day", "end"], "work/feed/originals.jsonl", 0),
        (START, "work/feed/originals.jsonl", 0),
        (REFRESH, "day/suggestions.jsonl", 0),
    ] {
        let h = home();
        put(&h, rel, "{");
        let out = run(&h, args);
        assert_eq!(out.status.code(), Some(expected), "{args:?} {rel} {out:?}");
    }
}

fn home() -> Home {
    let mut h = common::prepare_step(
        &Setup {
            id: "day-inputs",
            cli: &[],
            files: &[(".plaintext", ""), ("settings.yaml", SETTINGS)],
        },
        tempfile::tempdir().unwrap(),
        |_, _| {},
    );
    common::fake_tools(&mut h, &[("git", "exit 128")]);
    common::with_env(&mut h, "TZ", "UTC");
    h
}

fn put(h: &Home, rel: &str, text: &str) {
    let path = h.data.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn sample(samples: &Value, rel: &str) -> String {
    if rel == "ladders/demo.yaml" {
        return include_str!("../../../knowledge/ladders/generic-swe.yaml")
            .replace("id: generic-swe", "id: demo");
    }
    if rel == "work/update-chat.json" {
        return r#"{"day":"2026-12-03","seconds":10,"pending":false}"#.into();
    }
    if rel == "day/2026-12-03.jsonl" {
        return r#"{"id":"r1","at":"2026-12-03T09:00:00+00:00","kind":"note","text":"Sample note"}"#.to_owned();
    }
    if let Some(s) = samples[rel].as_str() {
        return s.replace("every: weekly", "every: 1w");
    }
    match rel {
        "settings.yaml" => SETTINGS,
        "machine.yaml" => "role: personal\n",
        "work/tasks.yaml" => "tasks: []\n",
        "work/projects.yaml" => "projects: {}\n",
        "work/sources.yaml" => "sources: []\n",
        "day/calendars.yaml" => "calendars: []\n",
        "day/inbox.json" => r#"{"items":[]}"#,
        "day/loops.json" => r#"{"loops":[]}"#,
        "day/handoff-2026-12-03.json" => r#"{"day":"2026-12-03","items":[]}"#,
        "day/work-history.json" => r#"{"days":{}}"#,
        "day/plan-2026-12-02.json" => r#"{"day":"2026-12-02","blocks":[]}"#,
        _ if rel.ends_with(".json") || rel.ends_with(".yaml") => "{}",
        _ => "",
    }
    .to_owned()
}

fn run(h: &Home, args: &[&str]) -> Output {
    common::native_command(h, args).output().unwrap()
}

fn readers(h: &Home, label: &str, now: &str, errors: &mut Vec<String>) {
    common::strict_here(now);
    common::keep(h);
    for args in COMMANDS {
        common::restore(h);
        let out = run(h, args);
        let err = String::from_utf8_lossy(&out.stderr);
        let (expected, sentence) = match (label, *args) {
            (_, ["day", "send"]) => (
                2,
                Some("not sent: add --yes to post it to Slack (agents: only after the user says yes)"),
            ),
            ("loop", ["day", "end"]) => (
                1,
                Some("end of day: PM draft ready (not sent), 0 handoff item(s), 0 loop(s) stopped, 1 running"),
            ),
            _ => (0, None),
        };
        let stdout = String::from_utf8_lossy(&out.stdout);
        if out.status.code() != Some(expected)
            || sentence.is_some_and(|text| !stdout.lines().any(|line| line == text))
        {
            errors.push(format!(
                "{label} {now} {args:?} {} {err} {stdout}",
                out.status
            ));
        }
    }
    common::restore(h);
}

#[test]
fn one_valid_record_at_a_time() {
    let samples: Value = serde_json::from_str(include_str!("broken_inputs/samples.json")).unwrap();
    let mut errors = Vec::new();
    for &rel in FIXED.iter().chain(FORMS) {
        let h = home();
        if rel.starts_with("plugins/") {
            put(&h, "plugins.lock.json", r#"{"plugins":{}}"#);
        }
        put(&h, rel, &sample(&samples, rel));
        readers(&h, rel, TODAY, &mut errors);
    }
    let h = home();
    put(
        &h,
        "day/pm-sending-2026-12-03.json",
        &json!({("0".repeat(64)):{"1":true}}).to_string(),
    );
    readers(&h, "pending send", TODAY, &mut errors);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn invalid_interval_names_the_check_only_when_read() {
    common::strict_here(TODAY);
    let samples: Value = serde_json::from_str(include_str!("broken_inputs/samples.json")).unwrap();
    for args in COMMANDS {
        let h = home();
        put(
            &h,
            "work/checks.yaml",
            samples["work/checks.yaml"].as_str().unwrap(),
        );
        let out = run(&h, args);
        let err = String::from_utf8_lossy(&out.stderr);
        match args[1] {
            "next" | "focus" | "run" | "check" | "history" | "render" => {
                assert!(out.status.success(), "{args:?} {out:?}")
            }
            "watch" => continue, // The steps due in this turn determine the inputs.
            _ => {
                assert_eq!(out.status.code(), Some(1), "{args:?} {out:?}");
                assert!(
                    err.contains("work/checks.yaml") && err.contains("every"),
                    "{args:?} {out:?}"
                );
            }
        }
    }
}

#[test]
fn weekly_check_uses_a_numeric_interval() {
    common::strict_here(TODAY);
    let samples: Value = serde_json::from_str(include_str!("broken_inputs/samples.json")).unwrap();
    let checks = sample(&samples, "work/checks.yaml");
    assert!(checks.contains("every: 1w"));
    let start: &[&str] = &["start", "--no-refresh", "--no-watch", "--no-web"];
    for args in COMMANDS.iter().copied().chain([start]) {
        let h = home();
        put(&h, "work/checks.yaml", &checks);
        if args == ["day", "send"] {
            // Build a mail link. The default transport requires confirmation.
            write(&h, &["day", "send", "--via", "email"]);
        } else {
            write(&h, args);
        }
    }
}

#[test]
fn manual_watch_refuses_a_link_when_the_log_needs_rebuilding() {
    common::strict_here(TODAY);
    let h = home();
    let log = h.data.join("day/log-2026-12-03.md");
    fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink("../.plaintext", &log).unwrap();
    let results = "day/2026-12-03.jsonl";
    put(&h, results, &sample(&Value::Null, results));
    let file = fs::File::open(h.data.join(results)).unwrap();
    file.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(60))
        .unwrap();
    let out = run(&h, &["day", "watch", "once"]);
    assert_eq!(out.status.code(), Some(64), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stderr).contains("A data file or folder is a link"));
    assert!(log.is_symlink());
    assert_eq!(fs::read(h.data.join(".plaintext")).unwrap().len(), 0);
}

#[test]
fn manual_watch_keeps_the_saved_record_diagnostics() {
    common::strict_here(TODAY);
    let once = &["day", "watch", "once"];
    for bytes in [b"[1]".as_slice(), b"3", b"\xff", b"CBV1\nlocked"] {
        let h = home();
        let file = "day/work-today.json";
        put(&h, file, "");
        fs::write(h.data.join(file), bytes).unwrap();
        let out = run(&h, once);
        assert_eq!(out.status.code(), Some(0), "{bytes:?} {out:?}");
    }
    for link in [false, true] {
        let h = home();
        let path = h.data.join("day/suggestions.jsonl");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        if link {
            std::os::unix::fs::symlink("../.plaintext", path).unwrap();
        } else {
            fs::create_dir(path).unwrap();
        }
        let out = run(&h, once);
        assert_eq!(out.status.code(), Some(64), "{link} {out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).lines().any(|line|
            line == "refused: - Manual turn stopped. A data file or folder is a link, or a folder is in the place of a file. Put the real one back."), "{out:?}");
    }
}

#[test]
fn log_and_end_rank_saved_questions_without_rebuilding_suggestions() {
    common::strict_here(TODAY);
    for command in ["log", "end"] {
        let args = &["day", command];
        let h = home();
        put(&h, "day/suggestions.jsonl", "{");
        write(&h, args);
        let h = home();
        put(&h, "day/signal-resets.json", "{");
        let out = run(&h, args);
        assert_eq!(out.status.code(), Some(1), "{args:?} {out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("day/signal-resets.json"));
    }
}

#[test]
fn history_reads_history_and_render_uses_only_the_chat_record() {
    common::strict_here(TODAY);
    let h = home();
    put(&h, "day/work-history.json", "{");
    let out = run(&h, &["day", "history"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    for (file, valid) in [
        (
            "work/update-chat.json",
            r#"{"day":"2026-12-03","seconds":10,"pending":false,"old_day":"2026-12-03"}"#,
        ),
        ("work/update-success.json", r#"{"day":"2026-12-03"}"#),
    ] {
        for text in [valid, "{"] {
            let h = home();
            put(&h, file, text);
            write(&h, &["day", "render"]);
            assert_eq!(fs::read_to_string(h.data.join(file)).unwrap(), text);
        }
        let h = home();
        let stamp = h.data.join(file);
        fs::create_dir_all(stamp.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink("../.plaintext", stamp).unwrap();
        let out = run(&h, &["day", "render"]);
        assert_eq!(out.status.code(), Some(0), "{file} {out:?}");
    }
}

fn stopped(h: &Home, args: &[&str], code: i32, sentence: &str) {
    let out = run(h, args);
    assert_eq!(out.status.code(), Some(code), "{args:?} {out:?}");
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        sentence,
        "{args:?} {out:?}"
    );
    for file in [
        "day/log-2026-12-03.md",
        "day/pm-2026-12-03.md",
        "day/pm-shown-2026-12-03.json",
        "day/work-2026-12-03.json",
        "day/.pm-sent-2026-12-02.lock",
        "work/feed/.lock",
    ] {
        assert!(!h.data.join(file).is_file(), "{args:?} wrote {file}");
    }
}

#[test]
fn pm_checks_agent_rows_before_preview_or_send() {
    common::strict_here(TODAY);
    let file = "work/agents/events.jsonl";
    for bytes in [
        b"{".as_slice(),
        b"{}\n{\"id\":",
        b"\xff",
        b"CBV1\nlocked",
        b"[1]",
        b"3",
        b"",
    ] {
        for args in [
            &["day", "pm-grade"][..],
            &["day", "send"],
            &["day", "send", "--yes"],
        ] {
            let h = home();
            if bytes.is_empty() {
                fs::create_dir_all(h.data.join(file)).unwrap();
            } else {
                put(&h, file, "");
                fs::write(h.data.join(file), bytes).unwrap();
            }
            stopped(
                &h,
                args,
                1,
                "Cannot read work/agents/events.jsonl. Restore it from a good backup.",
            );
        }
    }
}

#[test]
fn previous_sent_text_and_todays_shown_folder_stop_before_writes() {
    common::strict_here(TODAY);
    for bytes in [b"\xff".as_slice(), b"CBV1\nlocked"] {
        for cmd in ["history", "pm-grade", "send"] {
            let h = home();
            let file = "day/pm-sent-2026-12-02.md";
            put(&h, file, "");
            fs::write(h.data.join(file), bytes).unwrap();
            stopped(&h,&["day",cmd],2,"Cannot read the previous workday's sent PM update (day/pm-sent-2026-12-02.md). Restore it from a good backup before sending.");
        }
    }
    let h = home();
    fs::create_dir_all(h.data.join("day/pm-shown-2026-12-03.json")).unwrap();
    stopped(
        &h,
        &["day", "pm-grade"],
        1,
        "Cannot read day/pm-shown-2026-12-03.json. Restore it from a good backup.",
    );
}

#[test]
fn unrelated_names_leave_the_plain_home_answer_unchanged() {
    common::strict_here(TODAY);
    let mut errors = Vec::new();
    for args in [
        &["start", "--no-web", "--no-watch"][..],
        &["start", "--no-refresh", "--no-web", "--no-watch"],
        &["day", "next"],
        &["day", "pm-grade"],
        &["day", "watch", "once"],
        &["work", "focus"],
        &["day", "history"],
    ] {
        let code = |h: &Home| {
            common::native_command(h, args)
                .env("CAREERBREW_NATIVE_PYTHON", h.home.join("no-python"))
                .output()
                .unwrap()
                .status
                .code()
        };
        let plain = code(&home());
        assert_eq!(plain, Some(0), "{args:?}");
        for rel in [
            "day/work-history.json.unreadable-20261201T100000",
            "day/work-history.json.unreadable-20261201T100000-1",
            "day/work-today.json",
            "day/work-notes.md",
            "day/log-notes.md",
            "day/plan-old.json",
            "day/plan-2026-12-02.md",
            "day/pm-old.md",
            "day/handoff-2026-12-02.md",
            "day/2026-13-45.jsonl",
            "day/handoff-old.json",
            "day/handoff-project-notes.json",
            "ladders/.DS_Store",
            "ladders/notes.md",
            "ladders/old/x.yaml",
            "plugins/.DS_Store",
            "plugins/notes.txt",
        ] {
            let h = home();
            put(&h, rel, "[1]");
            let actual = code(&h);
            if actual != plain {
                errors.push(format!("{args:?} {rel}: {actual:?}, expected {plain:?}"));
            }
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn start_accepts_every_sample_with_and_without_refresh() {
    let mut errors = Vec::new();
    common::strict_here(TODAY);
    let samples: Value = serde_json::from_str(include_str!("broken_inputs/samples.json")).unwrap();
    for &rel in FIXED.iter().chain(FORMS) {
        for args in [
            &["start", "--no-web", "--no-watch"][..],
            &["start", "--no-refresh", "--no-web", "--no-watch"],
        ] {
            let h = home();
            if rel.starts_with("plugins/") {
                put(&h, "plugins.lock.json", r#"{"plugins":{}}"#);
            }
            put(&h, rel, &sample(&samples, rel));
            let out = common::native_command(&h, args)
                .env("CAREERBREW_NATIVE_PYTHON", h.home.join("no-python"))
                .output()
                .unwrap();
            if out.status.code() != Some(0) {
                errors.push(format!("{rel} {args:?} {out:?}"));
            }
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn grade_accepts_an_empty_work_week() {
    common::strict_here(TODAY);
    let h = home();
    put(&h, "settings.yaml", &format!("{SETTINGS}work_days: []\n"));
    let out = run(&h, &["day", "pm-grade"]);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
}

#[cfg(unix)]
#[test]
fn sent_walk_stops_at_the_first_update_before_writing() {
    common::strict_here(TODAY);
    for (command, code) in [("send", 2), ("pm-grade", 64)] {
        let args = ["day", command];
        let saved = "day/pm-sent-2026-12-01.md";
        let older = "day/pm-sent-2026-11-30.md";
        let h = home();
        put(&h, saved, "Sent update");
        let clean = run(&h, &args);
        for rel in [saved, older] {
            let h = home();
            put(&h, if rel == saved { older } else { saved }, "Sent update");
            let target = h._dir.path().join("update");
            fs::write(&target, "Earlier update").unwrap();
            std::os::unix::fs::symlink(&target, h.data.join(rel)).unwrap();
            let before = common::data_tree(&h.data);
            let out = run(&h, &args);
            if rel == saved {
                assert_eq!(out.status.code(), Some(code), "{out:?}");
                assert_eq!(before, common::data_tree(&h.data));
                if command == "send" {
                    assert!(String::from_utf8_lossy(&out.stdout)
                        .contains("cannot read the previous workday's sent PM update"));
                }
            } else {
                assert_eq!(out.status, clean.status, "{out:?}");
                assert_eq!(out.stdout, clean.stdout);
            }
            assert_eq!(fs::read_to_string(target).unwrap(), "Earlier update");
        }
    }
}

#[test]
fn sent_walk_reports_a_bad_receipt_once_after_the_link_check() {
    common::strict_here(TODAY);
    for cmd in ["pm-grade", "send"] {
        let h = home();
        put(&h, "day/pm-sent-2026-12-02.md", "Shipped the report.");
        put(&h, "day/pm-sent-receipt-2026-12-02.json", "{");
        let out = run(&h, &["day", cmd]);
        let events = fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
        let count = events
            .lines()
            .filter(|line| {
                let row: Value = serde_json::from_str(line).unwrap();
                row["event"] == "day.source.error" && row["error"] == "invalidreceipt"
            })
            .count();
        assert_eq!(count, 1, "{cmd}: {out:?} {events}");
    }
}

#[test]
fn sent_walk_does_not_log_a_bad_receipt_before_refusing_an_older_link() {
    common::strict_here(TODAY);
    for cmd in ["pm-grade", "send"] {
        let h = home();
        put(&h, "day/pm-sent-2026-12-02.md", "   ");
        put(&h, "day/pm-sent-receipt-2026-12-02.json", "{");
        std::os::unix::fs::symlink("../.plaintext", h.data.join("day/pm-sent-2026-12-01.md"))
            .unwrap();
        let before = common::data_tree(&h.data);
        let out = run(&h, &["day", cmd]);
        assert_eq!(
            out.status.code(),
            Some(if cmd == "send" { 2 } else { 64 }),
            "{out:?}"
        );
        assert_eq!(common::data_tree(&h.data), before);
    }
}

#[test]
fn pm_refuses_linked_outcome_before_logging_bad_receipt() {
    common::strict_here(TODAY);
    for command in ["pm-grade", "send"] {
        let h = home();
        put(&h, "day/pm-sent-2026-12-02.md", "Sent text");
        put(&h, "day/pm-sent-receipt-2026-12-02.json", "{");
        let target = h._dir.path().join("outcome");
        fs::write(&target, "{}").unwrap();
        std::os::unix::fs::symlink(&target, h.data.join("day/pm-sent-outcome-2026-12-02.json"))
            .unwrap();
        let before = common::data_tree(&h.data);
        let out = run(&h, &["day", command]);
        assert_eq!(out.status.code(), Some(64), "{command} {out:?}");
        assert_eq!(common::data_tree(&h.data), before, "{command}");
        assert_eq!(fs::read_to_string(&target).unwrap(), "{}");
    }
}

#[test]
fn slack_send_checks_sent_state_before_logging_a_bad_receipt() {
    common::strict_here(TODAY);
    for rel in [
        "day/pm-sending-2026-12-03.json",
        "day/pm-sending-2026-12-02.json",
        "day/pm-sent-2026-12-03.md",
        "day/pm-sent-receipt-2026-12-03.json",
        "day/pm-sent-outcome-2026-12-03.json",
    ] {
        let h = home();
        put(&h, "day/pm-sent-2026-12-02.md", "Sent text");
        put(&h, "day/pm-sent-receipt-2026-12-02.json", "{");
        let target = h._dir.path().join("sent-state");
        fs::write(&target, "{}").unwrap();
        std::os::unix::fs::symlink(target, h.data.join(rel)).unwrap();
        let out = run(&h, POST);
        assert_eq!(out.status.code(), Some(2), "{rel} {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("cannot read the PM sent-state record"),
            "{rel} {out:?}"
        );
        let events = fs::read_to_string(h.data.join("logs/events.jsonl")).unwrap();
        let errors = events
            .lines()
            .filter(|line| {
                serde_json::from_str::<Value>(line).unwrap()["event"] == "day.source.error"
            })
            .count();
        assert_eq!(errors, 0, "{rel} {events}");
    }
}

#[test]
fn next_and_focus_name_a_broken_log() {
    common::strict_here(TODAY);
    for args in [["day", "next"], ["work", "focus"]] {
        let h = home();
        put(&h, "day/2026-12-03.jsonl", "{\n");
        stopped(
            &h,
            &args,
            1,
            "Cannot read day/2026-12-03.jsonl. Restore it from a good backup.",
        );
    }
}

#[test]
fn linked_inputs_keep_main_stops_before_any_write() {
    common::strict_here(TODAY);
    let feed = "work/feed/events.jsonl";
    let sent = "day/pm-sent-2026-12-02.md";
    let receipt = "day/pm-sent-receipt-2026-12-02.json";
    let grade = ["day", "pm-grade"];
    let end = ["day", "end"];
    for (args, rel, text, code) in [
        (end, "day/handoff-2026-12-03.json", None, 2),
        (end, "day/log-2026-12-03.md", None, 64),
        (end, "day/plan-2026-12-02.json", None, 64),
        (end, "day/pm-2026-12-03.md", None, 64),
        (end, "day/work-2026-12-03.json", None, 2),
        (end, "day/pm-edits.jsonl", None, 64),
        (end, "day/pm-resets.json", None, 64),
        (["day", "next"], feed, Some("{}"), 64),
        (["work", "focus"], feed, Some("{}"), 64),
        (["day", "next"], feed, Some("[1]"), 64),
        (["work", "focus"], feed, Some("[1]"), 64),
        (grade, sent, Some("Shipped the report."), 64),
        (grade, sent, None, 64),
        (grade, receipt, Some("{}"), 64),
        (grade, "day/pm-sent-outcome-2026-12-02.json", Some("{}"), 64),
        (grade, "day/pm-shown-2026-12-02.json", Some("{}"), 64),
        (grade, feed, Some("{}"), 64),
        (["day", "send"], feed, Some("{}"), 64),
        (["day", "send"], "work/feed/originals.jsonl", Some("{}"), 64),
        (grade, "work/feed/originals.jsonl", Some("{}"), 64),
        (["day", "send"], sent, Some("Shipped the report."), 2),
    ] {
        let h = home();
        let target = h._dir.path().join("target");
        if let Some(text) = text {
            fs::write(&target, text).unwrap();
        }
        let link = h.data.join(rel);
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, link).unwrap();
        if args == ["day", "send"] && rel == sent {
            put(&h, receipt, "{");
        }
        if rel.starts_with("work/feed/") && (args == grade || args == ["day", "send"]) {
            put(&h, "settings.yaml", &format!("{SETTINGS}pm_slack: demo\n"));
            put(&h, "day/pm-shown-2026-12-02.json", r#"{"shown":"Draft"}"#);
        }
        if rel == receipt || rel.contains("sent-outcome") {
            put(&h, sent, "Saved update");
        }
        if rel.contains("sent-outcome") {
            put(&h, receipt, r#"{"id":"slack:C1:123.456"}"#);
        }
        if rel.contains("pm-shown") {
            put(&h, "settings.yaml", &format!("{SETTINGS}pm_slack: demo\n"));
        }
        let mut expected = common::data_tree(&h.data);
        let out = run(&h, &args);
        assert_eq!(out.status.code(), Some(code), "{args:?} {rel} {out:?}");
        if code == 64 {
            let error = String::from_utf8_lossy(&out.stderr);
            assert_eq!(
                error.lines().filter(|line| line.starts_with("refused: - ")).collect::<Vec<_>>(),
                ["refused: - A day input is a symbolic link. Replace the link with the original file and retry."],
                "{args:?} {rel} {error}"
            );
            assert!(!error.contains("possible causes"));
        }
        if args == end && code == 2 {
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(),
                format!("error: cannot read {rel}; fix it with `careerbrew data edit {rel}` or restore it from a good backup (breaks US-59)"));
            let log = h.data.join("logs/events.jsonl");
            let bytes = fs::read(&log).unwrap();
            let event: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(event["event"], "cli.run");
            if !expected
                .iter()
                .any(|(path, _)| path == &h.data.join("logs"))
            {
                expected.push((h.data.join("logs"), vec![]));
            }
            expected.push((log, bytes));
            expected.sort();
        }
        assert_eq!(common::data_tree(&h.data), expected, "{args:?} {rel}");
        assert_eq!(fs::read_to_string(&target).ok().as_deref(), text);
        if args == ["day", "send"] && rel == sent {
            assert_eq!(String::from_utf8_lossy(&out.stdout).trim(),
                "error: cannot read the previous workday's sent PM update; restore it from a good backup before sending (breaks US-59)");
        }
    }
}

#[test]
fn focus_reads_feed_asks_in_a_free_window() {
    common::strict_here(TODAY);
    let h = home();
    fs::create_dir_all(h.data.join("work/feed/events.jsonl")).unwrap();
    stopped(
        &h,
        &["work", "focus"],
        1,
        "Cannot read work/feed/events.jsonl. Restore it from a good backup.",
    );
}

#[test]
fn workday_feed_depends_on_the_pm_target_and_shown_text() {
    common::strict_here(TODAY);
    for args in [
        &["day", "history"][..],
        &["day", "check"],
        &["day", "render"],
        &["day", "run", "--json"],
    ] {
        for (file, sentence) in [
            (
                "work/feed/events.jsonl",
                "Cannot read work/feed/events.jsonl. Restore it from a good backup.",
            ),
            (
                "work/feed/originals.jsonl",
                "Cannot read work/feed/originals.jsonl. Restore it from a good backup.",
            ),
            (
                "day/pm-shown-2026-12-02.json",
                "Cannot read day/pm-shown-2026-12-02.json. Restore it from a good backup.",
            ),
        ] {
            for target in [false, true] {
                let h = home();
                if target {
                    put(
                        &h,
                        "settings.yaml",
                        &format!("{SETTINGS}pm_slack: '#demo'\n"),
                    );
                }
                put(&h, "day/pm-shown-2026-12-02.json", r#"{"shown":"Demo"}"#);
                put(&h, file, "{");
                if target {
                    stopped(&h, args, 1, sentence);
                } else {
                    write(&h, args);
                }
            }
        }
    }
}

fn write(h: &Home, args: &[&str]) {
    let out = run(h, args);
    assert!(out.status.success(), "{args:?} {out:?}");
}

#[test]
fn writers_leave_usable_records_for_both_days() {
    let mut errors = Vec::new();
    for writer in [
        "end", "pm-sent", "pm-grade", "accept", "dismiss", "mute", "reset", "handoff", "loop",
        "feed",
    ] {
        common::strict_here(TODAY);
        let h = home();
        match writer {
            "end" => write(&h, &["day", "end"]),
            "pm-sent" => {
                write(&h, &["day", "end"]);
                let path = h.home.join("sent.txt");
                fs::write(
                    &path,
                    "Today\n- shipped the synthetic thing\n\nTomorrow\n- review the demo\n",
                )
                .unwrap();
                write(&h, &["day", "pm-sent", path.to_str().unwrap()]);
            }
            "pm-grade" => write(&h, &["day", "pm-grade", "--record"]),
            "accept" | "dismiss" => {
                put(
                    &h,
                    "day/inbox.json",
                    r#"{"items":[{"created_at":"2026-12-03T09:00:00+00:00","data":{"accept":"Read it","link":"","plugin":"demo","ref":"r1","task":"","what":"Synthetic idea"},"id":"plugin-b49eb357","kind":"plugin","origin":"plugin:demo","status":"open","text":"Synthetic idea (suggested by plugin demo)","type":"proposal","why":"synthetic reason"}]}"#,
                );
                write(&h, &["day", writer, "plugin-b49eb357"]);
            }
            "mute" | "reset" => {
                let items:Vec<_>=(0..3).map(|n|json!({"id":format!("memory-dddd000{n}"),"type":"question","kind":"memory","data":{"project":"billing"},"status":"open","text":"Remember this?","created_at":"2026-12-03T09:00:00"})).collect();
                put(&h, "day/inbox.json", &json!({"items":items}).to_string());
                for n in 0..3 {
                    write(&h, &["day", "dismiss", &format!("memory-dddd000{n}")]);
                }
                if writer == "reset" {
                    write(&h, &["signals", "reset", "memory", "project:billing"]);
                }
            }
            "handoff" => write(&h, &["day", "handoff", "add", "waiting", "Wait for review"]),
            "loop" => write(&h, &["day", "loop", "add", "--kind", "cron", "--id", "c9"]),
            "feed" => {
                let path = h.home.join("feed.jsonl");
                fs::write(
                    &path,
                    r#"{"id":"a","source":"mail","title":"Review","at":"2026-12-03T08:00:00Z"}"#,
                )
                .unwrap();
                write(&h, &["work", "feed", "add", path.to_str().unwrap()]);
                write(&h, &["work", "feed", "cycle", "--require", "mail"]);
            }
            _ => unreachable!(),
        }
        for now in [TODAY, TOMORROW] {
            readers(&h, writer, now, &mut errors);
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}
