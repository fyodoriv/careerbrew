//! rust-28e native handlers: parity with the Python CLI in synthetic homes
//! for "metrics.field" (`metrics weekly` is in `step_rust28e3.rs`).
mod common;

use common::*;

/// One clock for every test in this binary (the variable is process-wide).
const NOW: &str = "2026-11-20T09:00:00";

/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");
const SETTINGS: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\ntime_baseline_pm_update: 12\n",
);
/// A synthetic salt that already exists, so Python writes no random one.
const SALT: (&str, &str) = ("field-salt", "0123456789abcdef0123456789abcdef\n");

/// Timed runs, an error, an untimed run, and a row the reader skips.
const LOG: &str = concat!(
    "{\"event\": \"cli.run\", \"status\": \"ok\", \"saves\": \"day_log\", \"ms\": 30000, \"ts\": \"2026-11-10T10:00:00Z\"}\n",
    "{\"event\": \"api.read\", \"route\": \"today\", \"ts\": \"2026-11-17T09:00:00Z\"}\n",
    "{\"event\": \"cli.run\", \"status\": \"ok\", \"saves\": \"pm_update\", \"ms\": 90000, \"ts\": \"2026-11-17T10:00:00Z\"}\n",
    "{\"event\": \"cli.run\", \"status\": \"fail\", \"ms\": 1500, \"ts\": \"2026-11-17T10:05:00Z\"}\n",
    "{\"event\": \"cli.error\", \"command\": \"day\", \"error\": \"valueerror\", \"ts\": \"2026-11-18T08:00:00Z\"}\n",
    "{\"event\": \"cli.run\", \"status\": \"ok\", \"ts\": \"2026-11-09T08:00:00Z\"}\n",
    "{\"event\": \"web.timing\", \"saves\": \"standup\", \"step\": \"copy\", \"seconds\": 15, \"ts\": \"2026-11-18T10:00:15Z\"}\n",
);

fn field_home(id: &'static str, log: bool) -> Home {
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[SETTINGS, PLAIN, SALT],
    });
    if log {
        plant(&home, "logs/events.jsonl", LOG);
    }
    home
}

/// Writes a file into the live home and its snapshot.
fn plant(home: &Home, rel: &str, text: &str) {
    let live = home.home.parent().unwrap();
    for root in [live.to_path_buf(), live.with_file_name("snap")] {
        let path = root.join("data").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// A planted log row is itself an event row, so only the exit code and
/// stdout show the refusal.
fn refused_with_log(home: &Home, label: &str) {
    let native = observe(home, &["metrics", "field"], &Side::Native);
    assert_eq!(native.code, Some(64), "{label}: served natively");
    assert!(native.stdout.is_empty(), "{label}");
}

fn same(home: &Home, args: &[&str], label: &str) {
    assert_same(home, args, true, label);
}

#[test]
fn metrics_field_matches_python() {
    strict(NOW);
    // Route key: "metrics.field".
    let empty = field_home("field-empty", false);
    same(&empty, &["metrics", "field"], "metrics.field empty");
    same(
        &empty,
        &["metrics", "field", "--json"],
        "metrics.field empty json",
    );
    let home = field_home("field-log", true);
    same(&home, &["metrics", "field"], "metrics.field log");
    same(
        &home,
        &["metrics", "field", "--json"],
        "metrics.field log json",
    );
    // An earlier report is rewritten in place.
    let stale = field_home("field-stale", true);
    plant(&stale, "out/field.json", "{}\n");
    same(&stale, &["metrics", "field"], "metrics.field stale");
}

#[test]
fn metrics_field_refuses_what_it_cannot_prove() {
    strict(NOW);
    // No salt yet: Python writes a random one.
    let home = prepare_setup(&Setup {
        id: "field-no-salt",
        cli: &[],
        files: &[SETTINGS, PLAIN],
    });
    assert_refused(&home, &["metrics", "field"], "metrics.field no salt");
    // A redaction input: every line goes through `privacy.redact`.
    let home = prepare_setup(&Setup {
        id: "field-redact",
        cli: &[],
        files: &[
            SETTINGS,
            PLAIN,
            SALT,
            ("sensitive-terms.txt", "synthetic\n"),
        ],
    });
    assert_refused(&home, &["metrics", "field"], "metrics.field redact inputs");
    // A NaN run time: Python sums it; the native reader never guesses.
    let home = field_home("field-nan", false);
    plant(
        &home,
        "logs/events.jsonl",
        "{\"event\": \"cli.run\", \"status\": \"ok\", \"ms\": NaN, \"ts\": \"2026-11-17T10:00:00Z\"}\n",
    );
    refused_with_log(&home, "metrics.field NaN");
    // A bool run time counts as a number in Python.
    let home = field_home("field-bool", false);
    plant(
        &home,
        "logs/events.jsonl",
        "{\"event\": \"cli.run\", \"status\": \"ok\", \"ms\": true, \"ts\": \"2026-11-17T10:00:00Z\"}\n",
    );
    refused_with_log(&home, "metrics.field bool ms");
    // A run with no stamp: Python raises a KeyError.
    let home = field_home("field-no-ts", false);
    plant(
        &home,
        "logs/events.jsonl",
        "{\"event\": \"cli.error\", \"command\": \"day\"}\n",
    );
    refused_with_log(&home, "metrics.field no stamp");
}

/// Negative control: an empty log and a full log differ in what is printed.
#[test]
fn the_field_comparison_detects_a_planted_difference() {
    strict(NOW);
    let empty = field_home("field-control-empty", false);
    let full = field_home("field-control-full", true);
    let a = observe(&empty, &["metrics", "field"], &Side::Native);
    let b = observe(&full, &["metrics", "field"], &Side::Native);
    assert_eq!(a.code, Some(0));
    assert_eq!(b.code, Some(0));
    assert_ne!(a.stdout, b.stdout);
    assert_ne!(a.files, b.files);
}
//! rust-28e native handlers: parity with the Python CLI in synthetic homes
//! for "metrics.field" (`metrics weekly` stays on Python).
mod common;

use common::*;

/// One clock for every test in this binary (the variable is process-wide).
const NOW: &str = "2026-11-20T09:00:00";

/// The marker that keeps a data folder plaintext (`Store::encryption_enabled`).
const PLAIN: (&str, &str) = (".plaintext", "");
const SETTINGS: (&str, &str) = (
    "settings.yaml",
    "timezone: Etc/UTC\ntime_baseline_pm_update: 12\n",
);
/// A synthetic salt that already exists, so Python writes no random one.
const SALT: (&str, &str) = ("field-salt", "0123456789abcdef0123456789abcdef\n");

/// Timed runs, an error, an untimed run, and a row the reader skips.
const LOG: &str = concat!(
    "{\"event\": \"cli.run\", \"status\": \"ok\", \"saves\": \"day_log\", \"ms\": 30000, \"ts\": \"2026-11-10T10:00:00Z\"}\n",
    "{\"event\": \"api.read\", \"route\": \"today\", \"ts\": \"2026-11-17T09:00:00Z\"}\n",
    "{\"event\": \"cli.run\", \"status\": \"ok\", \"saves\": \"pm_update\", \"ms\": 90000, \"ts\": \"2026-11-17T10:00:00Z\"}\n",
    "{\"event\": \"cli.run\", \"status\": \"fail\", \"ms\": 1500, \"ts\": \"2026-11-17T10:05:00Z\"}\n",
    "{\"event\": \"cli.error\", \"command\": \"day\", \"error\": \"valueerror\", \"ts\": \"2026-11-18T08:00:00Z\"}\n",
    "{\"event\": \"cli.run\", \"status\": \"ok\", \"ts\": \"2026-11-09T08:00:00Z\"}\n",
    "{\"event\": \"web.timing\", \"saves\": \"standup\", \"step\": \"copy\", \"seconds\": 15, \"ts\": \"2026-11-18T10:00:15Z\"}\n",
);

fn field_home(id: &'static str, log: bool) -> Home {
    let home = prepare_setup(&Setup {
        id,
        cli: &[],
        files: &[SETTINGS, PLAIN, SALT],
    });
    if log {
        plant(&home, "logs/events.jsonl", LOG);
    }
    home
}

/// Writes a file into the live home and its snapshot.
fn plant(home: &Home, rel: &str, text: &str) {
    let live = home.home.parent().unwrap();
    for root in [live.to_path_buf(), live.with_file_name("snap")] {
        let path = root.join("data").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// A planted log row is itself an event row, so only the exit code and
/// stdout show the refusal.
fn refused_with_log(home: &Home, label: &str) {
    let native = observe(home, &["metrics", "field"], &Side::Native);
    assert_eq!(native.code, Some(64), "{label}: served natively");
    assert!(native.stdout.is_empty(), "{label}");
}

fn same(home: &Home, args: &[&str], label: &str) {
    assert_same(home, args, true, label);
}

#[test]
fn metrics_field_matches_python() {
    strict(NOW);
    // Route key: "metrics.field".
    let empty = field_home("field-empty", false);
    same(&empty, &["metrics", "field"], "metrics.field empty");
    same(
        &empty,
        &["metrics", "field", "--json"],
        "metrics.field empty json",
    );
    let home = field_home("field-log", true);
    same(&home, &["metrics", "field"], "metrics.field log");
    same(
        &home,
        &["metrics", "field", "--json"],
        "metrics.field log json",
    );
    // An earlier report is rewritten in place.
    let stale = field_home("field-stale", true);
    plant(&stale, "out/field.json", "{}\n");
    same(&stale, &["metrics", "field"], "metrics.field stale");
}

#[test]
fn metrics_field_refuses_what_it_cannot_prove() {
    strict(NOW);
    // No salt yet: Python writes a random one.
    let home = prepare_setup(&Setup {
        id: "field-no-salt",
        cli: &[],
        files: &[SETTINGS, PLAIN],
    });
    assert_refused(&home, &["metrics", "field"], "metrics.field no salt");
    // A redaction input: every line goes through `privacy.redact`.
    let home = prepare_setup(&Setup {
        id: "field-redact",
        cli: &[],
        files: &[
            SETTINGS,
            PLAIN,
            SALT,
            ("sensitive-terms.txt", "synthetic\n"),
        ],
    });
    assert_refused(&home, &["metrics", "field"], "metrics.field redact inputs");
    // A NaN run time: Python sums it; the native reader never guesses.
    let home = field_home("field-nan", false);
    plant(
        &home,
        "logs/events.jsonl",
        "{\"event\": \"cli.run\", \"status\": \"ok\", \"ms\": NaN, \"ts\": \"2026-11-17T10:00:00Z\"}\n",
    );
    refused_with_log(&home, "metrics.field NaN");
    // A bool run time counts as a number in Python.
    let home = field_home("field-bool", false);
    plant(
        &home,
        "logs/events.jsonl",
        "{\"event\": \"cli.run\", \"status\": \"ok\", \"ms\": true, \"ts\": \"2026-11-17T10:00:00Z\"}\n",
    );
    refused_with_log(&home, "metrics.field bool ms");
    // A run with no stamp: Python raises a KeyError.
    let home = field_home("field-no-ts", false);
    plant(
        &home,
        "logs/events.jsonl",
        "{\"event\": \"cli.error\", \"command\": \"day\"}\n",
    );
    refused_with_log(&home, "metrics.field no stamp");
}

/// Negative control: an empty log and a full log differ in what is printed.
#[test]
fn the_field_comparison_detects_a_planted_difference() {
    strict(NOW);
    let empty = field_home("field-control-empty", false);
    let full = field_home("field-control-full", true);
    let a = observe(&empty, &["metrics", "field"], &Side::Native);
    let b = observe(&full, &["metrics", "field"], &Side::Native);
    assert_eq!(a.code, Some(0));
    assert_eq!(b.code, Some(0));
    assert_ne!(a.stdout, b.stdout);
    assert_ne!(a.files, b.files);
}
