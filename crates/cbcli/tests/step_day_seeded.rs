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
    got["work"] = work;
    got
}

/// Where no calendar is fetched, an Outlook connector is still Python's.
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
fn an_outlook_connector_is_handed_over() {
    strict(NOW);
    assert_refused(&prepare_setup(&OUTLOOK), &["day", "plan"], "outlook");
}

#[test]
fn other_extra_knowledge_values_are_handed_over() {
    strict(NOW);
    for args in [&["day", "log"][..], &["day", "send"]] {
        let mut home = home();
        with_env(&mut home, "CAREERBREW_EXTRA_KNOWLEDGE", "1");
        assert_refused(&home, args, "extra knowledge 1");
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
