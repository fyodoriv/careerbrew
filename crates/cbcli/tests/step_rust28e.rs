//! rust-28e native handlers: parity with the Python CLI in synthetic homes
//! for "metrics.field" (`metrics weekly` is in `step_rust28e3.rs`).
mod common;
#[path = "common/oracle.rs"]
#[allow(dead_code)]
mod oracle;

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
    plant(&home, "profile.yaml", "sensitive: [field, wrote]\n");
    same(&home, &["metrics", "field"], "metrics.field redacted text");
    same(
        &home,
        &["metrics", "field", "--json"],
        "metrics.field plain JSON",
    );

    // An earlier report is rewritten in place.
    let stale = field_home("field-stale", true);
    plant(&stale, "out/field.json", "{}\n");
    same(&stale, &["metrics", "field"], "metrics.field stale");
}

/// Real run times seldom add up exactly. Python 3.12 corrects the rounding
/// error of `sum`: these four give a mean of 0.2 s, a plain sum gives 0.21.
#[test]
fn metrics_field_adds_run_times_as_python_does() {
    strict(NOW);
    let home = field_home("field-inexact-sum", false);
    let log: String = [350, 15, 144, 311]
        .map(|ms| {
            format!(
                "{{\"event\": \"cli.run\", \"status\": \"ok\", \"ms\": {ms}, \"ts\": \"2026-11-17T10:00:00Z\"}}\n"
            )
        })
        .concat();
    plant(&home, "logs/events.jsonl", &log);
    same(&home, &["metrics", "field"], "metrics.field inexact sum");
    same(
        &home,
        &["metrics", "field", "--json"],
        "metrics.field inexact sum json",
    );
}

/// What a run with a new salt leaves behind, with the random label masked.
fn new_salt(home: &Home, out: &Observed) -> serde_json::Value {
    use std::os::unix::fs::PermissionsExt;
    let keys = |create| {
        careerbrew_vault::synthetic::key_for_data(
            &home.data,
            std::path::Path::new(&home.key),
            create,
        )
    };
    let store = careerbrew_vault::store::Store::new(&home.data, true, &keys);
    let path = home.data.join("field-salt");
    let salt = store.read_text(&path, None, false).unwrap().unwrap();
    assert_eq!(salt.len(), 32, "token_hex(16)");
    assert!(salt.bytes().all(|b| b.is_ascii_hexdigit()));
    assert!(!out.stdout.contains(&salt), "the salt must not be printed");
    let report = std::fs::read_to_string(home.data.join("out/field.json")).unwrap();
    let value: serde_json::Value = serde_json::from_str(&report).unwrap();
    let label = value["machine"].as_str().unwrap();
    assert!(label.starts_with("m-") && label.len() == 12);
    let raw = std::fs::read(&path).unwrap();
    serde_json::json!({
        "code": out.code,
        "stdout": out.stdout.replace(label, "<machine>"),
        "events": out.events,
        "report": report.replace(label, "<machine>"),
        "sealed": raw.starts_with(careerbrew_vault::MAGIC) || raw.starts_with(b"gAAAAA"),
        "mode": std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
    })
}

#[test]
fn metrics_field_writes_a_new_salt_as_python_does() {
    strict(NOW);
    type Files = &'static [(&'static str, &'static str)];
    let cases: [(&'static str, Files, &[&str]); 3] = [
        ("field-new", &[SETTINGS, PLAIN], &["metrics", "field"]),
        (
            "field-new-json",
            &[SETTINGS, PLAIN],
            &["metrics", "field", "--json"],
        ),
        ("field-new-sealed", &[SETTINGS], &["metrics", "field"]),
    ];
    for (id, files, args) in cases {
        let home = oracle::prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        let want = oracle::answer(&oracle::next_case(), oracle::start(&home, args), || {
            new_salt(&home, &observe(&home, args, &Side::Python))
        });
        // The recorder compares live too.
        let got = observe(&home, args, &Side::Native);
        assert_eq!(new_salt(&home, &got), want, "{id}");
    }
}

#[test]
fn metrics_field_refuses_what_it_cannot_prove() {
    strict(NOW);
    // A refusal comes before the first write, so no salt is made.
    let home = prepare_setup(&Setup {
        id: "field-no-salt-nan",
        cli: &[],
        files: &[SETTINGS, PLAIN],
    });
    plant(
        &home,
        "logs/events.jsonl",
        "{\"event\": \"cli.run\", \"status\": \"ok\", \"ms\": NaN, \"ts\": \"2026-11-17T10:00:00Z\"}\n",
    );
    refused_with_log(&home, "metrics.field NaN without a salt");
    assert!(!home.data.join("field-salt").exists());
    // Unreadable terms must stop the report before it writes.
    let home = prepare_setup(&Setup {
        id: "field-redact",
        cli: &[],
        files: &[SETTINGS, PLAIN, SALT, ("profile.yaml", "sensitive: true\n")],
    });
    assert_refused(
        &home,
        &["metrics", "field"],
        "metrics.field unreadable terms",
    );
    assert!(!home.data.join("out/field.json").exists());
    let home = prepare_setup(&Setup {
        id: "field-missing-profile-key",
        cli: &[],
        files: &[
            SETTINGS,
            SALT,
            ("profile.yaml", "CBV1\ninvalid synthetic record"),
        ],
    });
    assert_refused(&home, &["metrics", "field"], "no key for sealed profile");
    assert!(!std::path::Path::new(&home.key).exists());
    assert!(!home.data.join("out/field.json").exists());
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

#[test]
fn metrics_field_with_a_plugin() {
    strict(NOW);
    let h = prepare_setup(&Setup {
        id: "field-plugin",
        cli: &[&["plugin", "add", "tests/fixtures/plugin-acme"]],
        files: &[
            SETTINGS,
            PLAIN,
            SALT,
            ("profile.yaml", "sensitive: [field]\n"),
        ],
    });
    same(&h, &["metrics", "field"], "field metrics with a plugin");
    same(
        &h,
        &["metrics", "field", "--json"],
        "field metric JSON with a plugin",
    );
}
