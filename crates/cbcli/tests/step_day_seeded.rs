//! The `day` commands in a home like the one the browser tests seed (#2165):
//! a ladder and a target, notification and speech settings, a connector, a
//! saved standup, and `CAREERBREW_EXTRA_KNOWLEDGE=0`. No `day` command
//! reads the settings, the standup or that variable, so each one runs in
//! Rust and answers as Python does.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
// Only `fixture_command` is used here.
#[allow(dead_code)]
#[path = "common/seed.rs"]
mod seed;
use common::{native_checkout, observe, strict, with_env, Home, Setup, Side};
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
        &["day", "end"],
    ] {
        assert_same(&home(), args, true, &args.join(" "));
    }
}

/// These two print what the checkout's git state holds, which differs in the
/// tree that records Python's answers. So only the native run is checked.
#[test]
fn day_run_and_start_run_natively_in_a_seeded_home() {
    strict(NOW);
    for args in [&["day", "run"][..], &["day", "start"]] {
        let got = observe(&home(), args, &Side::Native);
        assert_eq!(got.code, Some(0), "{args:?}: {}", got.stdout);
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
