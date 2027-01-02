//! The `day` commands in a home like the one the browser tests seed (#2165):
//! a ladder and a target, notification and speech settings, a connector, a
//! saved standup, and `CAREERBREW_EXTRA_KNOWLEDGE=0`. No `day` command
//! reads those settings or the standup. `0` turns the extra knowledge
//! files off; `day plan` and `day next` read company files for an interview
//! goal, and the native reader follows the variable. So each command runs
//! in Rust and answers as Python does.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
// Only `fixture_command` is used here.
#[allow(dead_code)]
#[path = "common/seed.rs"]
mod seed;
use common::{
    assert_refused, day_tools, native_checkout, observe, strict, with_env, Home, Setup, Side,
};
use oracle::{assert_same, prepare_setup};

const NOW: &str = "2026-11-20T09:00:00";

const HOME: Setup = Setup {
    id: "day-seeded",
    cli: &[],
    files: &[
        (".plaintext", ""),
        (
            "settings.yaml",
            "timezone: Etc/UTC\nladder: generic-swe\ntarget_level: senior\nnotify_events: true\nnotify_min_priority: 3\nnotify_quiet_hours: ''\nstt_command: /bin/echo {audio}\n",
        ),
        (
            "work/connectors.yaml",
            "connectors:\n- kind: slack\n  token: env:SYNTHETIC_SLACK_REF\n",
        ),
        (
            "work/standup.json",
            "{\"rows\": [{\"title\": \"Synthetic export\", \"status\": \"In review\", \"owner\": \"me\"}]}",
        ),
    ],
};

fn home() -> Home {
    let mut home = prepare_setup(&HOME);
    // `day log` serves only the checkout the program was built from.
    native_checkout(&mut home);
    with_env(&mut home, "CAREERBREW_EXTRA_KNOWLEDGE", "0");
    home
}

#[test]
fn day_commands_run_natively_in_a_seeded_home() {
    strict(NOW);
    for args in [
        &["day", "check"][..],
        &["day", "history"],
        &["day", "next"],
        &["day", "plan"],
        &["day", "render"],
        &["day", "update", "/careerbrew", "--status", "running"],
        &["day", "question", "recheck"],
        &["day", "question", "check-text", "Ship it now?"],
        &[
            "day",
            "question",
            "stamp",
            "q-synthetic",
            "--evidence",
            "none",
        ],
        &["day", "log"],
        &["day", "pm-grade"],
        &["day", "send"],
    ] {
        assert_same(&home(), args, true, &args.join(" "));
    }
}

/// These three read the checkout's git state, and `day start` fetches and
/// fast-forwards it: a fake git stands in for the developer's checkout.
#[test]
fn day_run_start_and_end_run_natively_in_a_seeded_home() {
    strict(NOW);
    for args in [&["day", "run"][..], &["day", "start"]] {
        assert_same(&tools_home(), args, true, &args.join(" "));
    }
    let h = tools_home();
    let start = oracle::start(&h, &["day", "end"]);
    let want = oracle::answer("day-end", start, || end_result(&h, &Side::Python));
    assert_eq!(end_result(&h, &Side::Native), want, "day end");
}

/// Intentional difference from the Python recording (#2767, #23).
/// Read raw output before the comparison maps the advisory to the old row.
#[test]
fn a_day_without_python_needs_no_interpreter_repair() {
    strict(NOW);
    let h = tools_home();
    for action in ["start", "run"] {
        let out = common::native_command(&h, &["day", action, "--json"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let start = if action == "run" {
            &report["start_of_day"]
        } else {
            &report
        };
        let row = start["preflight"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["check"] == "python3")
            .unwrap();
        assert_eq!(row["value"], "missing");
        assert_eq!(row["ok"], true);
        assert_eq!(row["status"], "warn");
        assert_eq!(row["safe"], "Only Python practice exercises need Python 3.");
    }
    let out = common::native_command(&h, &["day", "start"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("warn  python3 missing: Only Python practice exercises need Python 3."));
    assert!(!text.contains("restore it on PATH"));
}

fn tools_home() -> Home {
    let mut home = day_tools(prepare_setup(&HOME));
    with_env(&mut home, "CAREERBREW_EXTRA_KNOWLEDGE", "0");
    home
}

/// `day end` saves when the PM update's file last changed, by the real
/// clock. So the saved day file is compared as text: that time is masked
/// after its form is checked, and the case's folder in the page path.
fn end_result(h: &Home, side: &Side) -> serde_json::Value {
    const WORK: &str = "day/work-2026-11-20.json";
    let mut got = oracle::result(&observe(h, &["day", "end"], side));
    for row in got["files"].as_array_mut().unwrap() {
        if row.as_str().unwrap().starts_with(WORK) {
            *row = WORK.into();
        }
    }
    let text = std::fs::read_to_string(h.data.join(WORK)).unwrap();
    let mut work: serde_json::Value = serde_json::from_str(&text).unwrap();
    let shape: String = work["end"]["pm"]["updated_at"]
        .as_str()
        .unwrap()
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    assert_eq!(shape, "0000-00-00T00:00+00:00", "{text}");
    work["end"]["pm"]["updated_at"] = "<file time>".into();
    let folder = h._dir.path().canonicalize().unwrap();
    let page = work["end"]["page"].as_str().unwrap();
    let page = page.replace(folder.to_str().unwrap(), "<root>");
    let page = page.replace(h._dir.path().to_str().unwrap(), "<root>");
    assert!(page.starts_with("<root>/"), "{text}");
    work["end"]["page"] = page.into();
    // #1: Python files have no schema stamp.
    let map = work.as_object_mut().unwrap();
    map.remove("version");
    map.remove("updated_at");
    got["work"] = work;
    got
}

/// A connector without a token adds no Graph calendar.
const OUTLOOK: Setup = Setup {
    id: "outlook-connector",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        ("work/connectors.yaml", "connectors:\n- kind: outlook\n"),
    ],
};

#[test]
fn day_plan_skips_an_outlook_connector_without_a_token() {
    strict(NOW);
    let h = prepare_setup(&OUTLOOK);
    let got = observe(&h, &["day", "plan"], &Side::Native);
    assert_eq!(got.code, Some(0));
    assert_eq!(got.stdout, concat!(
        "page: <root>/live/data/out/reports/day-plan-20261120-090000.html\n",
        "day-plan: ok: plan for 2026-11-20: 0 meeting(s), 510 free min, 408 focus min, estimates x1.0; ",
        "1 done, 0 blocker(s), 1 next action(s); next: careerbrew data edit day/calendars.yaml (agents: careerbrew report latest --json)\n"
    ));
    let mut files = OUTLOOK
        .files
        .iter()
        .map(|(path, text)| common::file_line(path, text.as_bytes()))
        .collect::<Vec<_>>();
    files.extend(
        [
            "day/plan-2026-11-20.json 204 902fcb6e7f0dc1f0",
            "out/reports/day-plan-20261120-090000.html 4619 ed89d19e968a4894",
            "out/reports/day-plan-20261120-090000.json 892 69e74662ff73aef8",
            "out/reports/latest.html 4619 ed89d19e968a4894",
            "out/reports/latest.json 892 69e74662ff73aef8",
        ]
        .map(str::to_owned),
    );
    files.sort();
    assert_eq!(got.files, files);
    assert_eq!(
        got.events,
        [
            r#"event": "day.plan";meetings": 0;status": "ok";tasks": 0;v": "0.1.0";"#,
            r#"blockers": 0;command": "day-plan";done": 1;event": "report.write";next": 1;status": "ok";v": "0.1.0";"#,
            r#"command": "day.plan";event": "cli.run";saves": "day_plan";status": "ok";v": "0.1.0";via": "cli";"#,
        ]
    );
}

#[test]
fn non_flag_knowledge_values_are_handed_over() {
    strict(NOW);
    for args in [&["day", "log"][..], &["day", "send"]] {
        let mut home = home();
        with_env(&mut home, "CAREERBREW_EXTRA_KNOWLEDGE", "other");
        assert_refused(&home, args, "extra knowledge other");
    }
}

/// Python reads a text estimate as its number, or as 1 hour when it cannot
/// use it (#2047).
const TEXT_ESTIMATES: Setup = Setup {
    id: "text-estimates",
    cli: &[],
    files: &[
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        (
            "work/tasks.yaml",
            "tasks:\n- {id: t001, title: Synthetic number, estimate_h: '2.5'}\n- {id: t002, title: Synthetic spaces, estimate_h: ' 3 '}\n- {id: t003, title: Synthetic word, estimate_h: soon}\n- {id: t004, title: Synthetic large, estimate_h: '200'}\n- {id: t005, title: Synthetic nan, estimate_h: 'nan'}\n- {id: t006, title: Synthetic empty, estimate_h: ''}\n",
        ),
    ],
};

#[test]
fn day_plan_reads_a_text_estimate_as_python_does() {
    strict(NOW);
    for args in [&["day", "plan"][..], &["day", "next"]] {
        let home = prepare_setup(&TEXT_ESTIMATES);
        assert_same(&home, args, true, &args.join(" "));
    }
}

const EMPTY_UTC: Setup = Setup {
    id: "day-offset-pin",
    cli: &[],
    files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
};

/// A test clock may hold the offset of the local zone (#2450).
#[test]
fn day_plan_and_next_read_a_pin_with_the_local_offset() {
    for pin in ["2026-11-20T09:00:00+00:00", "2026-11-20T09:00:00Z"] {
        strict(pin);
        for args in [&["day", "plan"][..], &["day", "next"]] {
            let home = prepare_setup(&EMPTY_UTC);
            let label = format!("{pin} {}", args.join(" "));
            assert_same(&home, args, true, &label);
        }
    }
}

/// Python keeps another offset in the times it prints, so it keeps the home.
#[test]
fn day_plan_hands_over_a_pin_with_another_offset() {
    strict("2026-11-20T09:00:00+02:00");
    let home = common::prepare_setup(&EMPTY_UTC);
    for args in [&["day", "plan"][..], &["day", "next"]] {
        common::assert_refused_unwritten(&home, args, &args.join(" "));
    }
}
