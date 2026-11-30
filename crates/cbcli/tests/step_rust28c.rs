//! Parity cases for the rust-28c native handlers: `"work.focus"`,
//! `"day.pm-grade"` and `"day.send"`.
//!
//! Each case builds a synthetic home with the Python CLI, then compares the
//! native binary and the console script with Python: stdout, exit code,
//! data-root files and event rows. The port serves only a home with no
//! career data, so every other home must be refused. All cases live in one
//! test: `strict` sets the clock for the whole test binary, and the cases
//! need several clocks.
mod common;

use common::*;

const FORMS: &[&[&str]] = &[
    &["work", "focus"],
    &["day", "pm-grade"],
    &["day", "pm-grade", "--json"],
    &["day", "pm-grade", "--record"],
    &["day", "pm-grade", "--json", "--record"],
    &["day", "send"],
    &["day", "send", "--via", "slack"],
    &["day", "send", "--via", "email"],
];

fn served_everywhere(id: &'static str, cli: &'static [&'static [&'static str]]) {
    let home = prepare_setup(&Setup {
        id,
        cli,
        files: &[],
    });
    for args in FORMS {
        assert!(assert_same(&home, args, true, id));
    }
}

#[test]
fn an_empty_home_is_served_at_every_clock_and_other_homes_are_refused() {
    // Monday inside work hours, before them, after them, a few seconds
    // before the end, a Saturday and a Sunday (the next and previous
    // workdays move), and a pin with no seconds.
    for now in [
        "2026-11-30T10:00:00",
        "2026-12-02T08:00:00",
        "2026-12-02T18:00:00",
        "2026-12-02T17:29:30",
        "2026-12-02T10:00:30",
        "2026-12-05T12:00:00",
        "2026-12-06T12:00:00",
        "2026-12-04T11:15",
    ] {
        strict(now);
        served_everywhere("rust28c-empty", &[]);
    }

    strict("2026-11-30T10:00:00");
    // A second run keeps today's plan, log and shown draft.
    served_everywhere("rust28c-after-focus", &[&["work", "focus"]]);
    served_everywhere("rust28c-after-grade", &[&["day", "pm-grade"]]);

    // Sending, free text, and any career data go to Python.
    let home = prepare_setup(&Setup {
        id: "rust28c-send",
        cli: &[],
        files: &[],
    });
    for args in [
        &["day", "send", "--yes"][..],
        &["day", "send", "--text", "Shipped a synthetic change."],
    ] {
        assert!(!assert_same(&home, args, false, "rust28c-send"));
    }
    let home = prepare_setup(&Setup {
        id: "rust28c-settings",
        cli: &[],
        files: &[("settings.yaml", "work_start: '08:00'\n")],
    });
    for args in FORMS {
        assert!(!assert_same(&home, args, false, "rust28c-settings"));
    }
    let home = prepare_setup(&Setup {
        id: "rust28c-note",
        cli: &[&["work", "note", "Synthetic note for a parity case."]],
        files: &[],
    });
    for args in FORMS {
        assert!(!assert_same(&home, args, false, "rust28c-note"));
    }

    // A pin with an offset is refused: the work hours use the local zone.
    strict("2026-11-30T10:00:00+05:00");
    let home = prepare_setup(&Setup {
        id: "rust28c-offset",
        cli: &[],
        files: &[],
    });
    assert_refused(&home, &["work", "focus"], "rust28c-offset");
}
