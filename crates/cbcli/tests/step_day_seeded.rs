//! The `day` commands in a home like the one the browser tests seed (#2165):
//! a ladder and a target, notification and speech settings, a connector, a
//! saved standup, and `CAREERBREW_EXTRA_KNOWLEDGE=0`. No `day` command
//! reads the settings, the standup or that variable, so each one runs in
//! Rust and answers as Python does.
mod common;

use common::*;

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
        &["day", "run"],
        &["day", "start"],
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
