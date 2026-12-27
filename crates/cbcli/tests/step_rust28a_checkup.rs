//! rust-28a native `checkup` (online with no evidence source, and
//! `--offline`): parity with the Python CLI in
//! synthetic homes. Each case scans this checkout with no terms on both
//! sides. The native side runs with no Python (`CAREERBREW_NATIVE_PYTHON`
//! names a missing file), so a hand-over could not hide a native mismatch.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, compare_live, prepare_setup};

use common::*;

const NOW: &str = "2026-11-30T09:00:00";

/// The exact `work/sources.yaml` that `careerbrew init` copies into every
/// data root: `sources: []` and comments.
const INIT_SOURCES: &str = include_str!("../../../profile/examples/work/sources.yaml");

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    home_cli(id, &[], files)
}

fn home_cli(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    let mut h = prepare_setup(&Setup { id, cli, files });
    oracle::checkup_fixture(&mut h);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    h
}

/// A first run: every row, `checkup.json`, the `checkup` and
/// `report.write` rows and the run page.
#[test]
fn checkup_offline_writes_the_same_page_as_python() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-page",
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    assert_same(&h, &["checkup", "--offline"], true, "checkup");
}

#[test]
fn checkup_reuses_a_saved_zero_coverage_in_the_next_report() {
    strict(NOW);
    let h = home(
        "checkup-zero-coverage",
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    let mut previous_id = serde_json::Value::Null;
    for expected in [
        "promo coverage 0% (first run)",
        "promo coverage 0% (+0 points since last checkup)",
    ] {
        let got = observe_current(&h, &["checkup", "--offline"], &Side::Native);
        assert!(matches!(got.code, Some(0 | 1)), "{got:?}");
        let report: serde_json::Value =
            serde_json::from_slice(&std::fs::read(h.data.join("out/reports/latest.json")).unwrap())
                .unwrap();
        assert_eq!(report["counts"]["checks"], 11, "{report}");
        let done = report["done"].as_array().unwrap();
        let blockers = report["blockers"].as_array().unwrap();
        assert_eq!(done.len() + blockers.len(), 11, "{report}");
        assert!(done.iter().any(|row| row["label"] == expected), "{report}");
        assert_ne!(report["id"], previous_id, "{report}");
        previous_id = report["id"].clone();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(h.data.join("checkup.json")).unwrap()).unwrap();
        assert_eq!(saved["coverage"].as_f64(), Some(0.0), "{saved}");
    }
}

/// A later run with pages off: the step lines and the coverage change
/// since the saved one.
#[test]
fn checkup_offline_prints_the_rows_and_the_change_with_pages_off() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-text",
        &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nrun_pages: false\ntarget_level: staff\n",
            ),
            (
                "checkup.json",
                "{\n  \"at\": \"2026-11-01T09:00:00+00:00\",\n  \"coverage\": 0.25\n}",
            ),
        ],
    );
    assert_same(&h, &["checkup", "--offline"], true, "checkup");
}

/// Earlier run pages of this run and of another run.
#[test]
fn checkup_offline_writes_after_earlier_pages_like_python() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-earlier",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "out/reports/checkup-20261130-090000.json",
                "{\"run\": \"checkup\", \"seq\": 2, \"at\": \"2026-11-30T09:00:00+00:00\"}",
            ),
            ("out/reports/checkup-20261130-090000.html", "<p>old</p>\n"),
            (
                "out/reports/machine-ready-20261101-090000.json",
                "{\"run\": \"machine-ready\", \"seq\": 5, \"at\": \"2026-11-01T09:00:00+00:00\"}",
            ),
        ],
    );
    assert_same(&h, &["checkup", "--offline"], true, "checkup");
}

/// The online run with no evidence source: the collect finds nothing, takes
/// its lock and writes the `work.collect` row. Pages on, then off after an
/// earlier checkup.
#[test]
fn checkup_online_with_no_source_matches_python() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-online-page",
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    assert_same(&h, &["checkup"], true, "checkup online");
    let h = home(
        "rust28a-checkup-online-text",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "checkup.json",
                "{\n  \"at\": \"2026-11-01T09:00:00+00:00\",\n  \"coverage\": 0.5\n}",
            ),
        ],
    );
    assert_same(&h, &["checkup"], true, "checkup online text");
}

/// The online run in a home `careerbrew init` set up: its
/// `work/sources.yaml` lists no source, so the collect finds nothing, as
/// with no file. A plaintext home, then a sealed one (no `.plaintext`)
/// where `data encrypt` sealed every file, the sources file too.
#[test]
fn checkup_online_with_the_init_sources_file_matches_python() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-init-plain",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/sources.yaml", INIT_SOURCES),
            ("work/connectors.yaml", "connectors: []\n"),
        ],
    );
    assert_same(&h, &["checkup"], true, "checkup init sources");
    let h = home_cli(
        "rust28a-checkup-init-sealed",
        &[&["data", "encrypt"]],
        &[
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/sources.yaml", INIT_SOURCES),
        ],
    );
    assert_same(&h, &["checkup"], true, "checkup init sources sealed");
}

/// Two rows as `work note` stores them on a real clock: sorted keys and a
/// zoned `at`. (Under this binary's naive test clock `work note` would
/// write a naive `at`, which promo coverage leaves to Python; a real clock
/// is always zoned.)
const NOTES: &str = "{\"at\": \"2026-11-27T10:00:00+00:00\", \"id\": \"note:0a1b2c3d4e5f\", \"impact\": \"\", \"kind\": \"note\", \"origin\": \"user\", \"tags\": [\"delivery\"], \"title\": \"feat: synthetic launch\"}\n\
{\"at\": \"2026-11-28T15:30:00+00:00\", \"id\": \"note:5f4e3d2c1b0a\", \"impact\": \"cut p99\", \"kind\": \"note\", \"origin\": \"user\", \"tags\": [\"design\"], \"title\": \"Synthetic design review\"}\n";

/// The online run with stored `work note` evidence: the collect reads the
/// stored ids and writes nothing. A plaintext home, then a sealed one
/// where `data encrypt` sealed the evidence file.
#[test]
fn checkup_online_with_stored_notes_matches_python() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-notes-plain",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/evidence.jsonl", NOTES),
        ],
    );
    assert_same(&h, &["checkup"], true, "checkup notes");
    let h = home_cli(
        "rust28a-checkup-notes-sealed",
        &[&["data", "encrypt"]],
        &[
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/evidence.jsonl", NOTES),
        ],
    );
    assert_same(&h, &["checkup"], true, "checkup notes sealed");
}

/// What the native run leaves to Python: `sources: null` (Python raises), an evidence id stored twice (Python
/// rewrites the file), and a projects file. With no
/// Python the hand-over refuses.
#[test]
fn checkup_hands_over_what_it_cannot_match() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-null-sources",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/sources.yaml", "sources:\n"),
        ],
    );
    assert_refused(&h, &["checkup"], "checkup null sources");
    let h = home(
        "rust28a-checkup-twice",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/evidence.jsonl",
                "{\"id\": \"note:same\", \"kind\": \"note\", \"title\": \"Synthetic\"}\n\
                 {\"id\": \"note:same\", \"kind\": \"note\", \"title\": \"Synthetic two\"}\n",
            ),
        ],
    );
    assert_refused(&h, &["checkup"], "checkup id twice");
    let h = home(
        "rust28a-checkup-projects",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/projects.yaml", "projects: [broken]\n"),
        ],
    );
    assert_refused(&h, &["checkup", "--offline"], "checkup");
    let h = home(
        "rust28a-checkup-ladder",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nladder: no-such\n"),
        ],
    );
    let got = common::observe(&h, &["checkup", "--offline"], &common::Side::Native);
    assert_eq!(got.code, Some(1));
    assert!(got.stdout.contains("checkup: blocked"), "{}", got.stdout);
    let report: serde_json::Value =
        serde_json::from_slice(&std::fs::read(h.data.join("out/reports/latest.json")).unwrap())
            .unwrap();
    assert!(
        report["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["label"] == "promo coverage"
                && row.to_string().contains("unknown ladder no-such")),
        "{report}"
    );
    assert!(!h.data.join("checkup.json").exists());
}

#[test]
fn a_late_page_error_keeps_the_first_checkup_and_coverage_delta() {
    use serde_json::Value;
    use std::fs;
    strict(NOW);
    for offline in [true, false] {
        let h = home(
            "checkup-page-error",
            &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\n"),
                ("checkup.json", r#"{"coverage": 0.25}"#),
            ],
        );
        // The dated report succeeds. Updating latest.html must fail even
        // as root, after checkup saved coverage and emitted its event.
        let reports = h.data.join("out/reports");
        fs::create_dir_all(reports.join("latest.html")).unwrap();
        let mut cmd = std::process::Command::new(BIN);
        base(&mut cmd, &h);
        cmd.arg("checkup").env("CAREERBREW_NOW", NOW);
        if offline {
            cmd.arg("--offline");
        }
        let result = cmd.output().unwrap();
        assert_eq!(result.status.code(), Some(1));
        let reason = std::io::Error::from_raw_os_error(libc::EISDIR);
        assert_eq!(
            result.stderr,
            format!("error: the run page could not be written: {reason}\n").as_bytes()
        );
        assert!(result.stdout.is_empty());
        let rows: Vec<Value> = fs::read_to_string(h.data.join("logs/events.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let count = |name: &str| rows.iter().filter(|r| r["event"] == name).count();
        assert_eq!(count("work.collect"), usize::from(!offline));
        assert_eq!(count("checkup"), 1);
        assert_eq!(count("cli.error"), 1);
        assert_eq!(count("report.write") + count("cli.run"), 0);
        let error = rows.last().unwrap();
        assert_eq!(error["command"], "checkup");
        assert_eq!(error["error"], "oserror");

        let state: Value =
            serde_json::from_slice(&fs::read(h.data.join("checkup.json")).unwrap()).unwrap();
        let delta = (state["coverage"].as_f64().unwrap() - 0.25) * 100.;
        assert_ne!(delta, 0.);
        let summaries: Vec<_> = fs::read_dir(&reports)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .collect();
        assert_eq!(summaries.len(), 1);
        let page = fs::read_to_string(&summaries[0]).unwrap();
        assert!(page.contains(&format!("{delta:+.0} points since last checkup")));
    }
}

/// A plugin whose command source prints `rows.jsonl`.
const LOCK: (&str, &str) = (
    "plugins.lock.json",
    "{\"plugins\": {\"synth\": {\"name\": \"synth\", \"origin\": \"plugin:synth\", \"exec_allowed\": true, \"tree_sha256\": \"0\"}}}",
);
const MANIFEST: (&str, &str) = (
    "plugins/synth/careerbrew-plugin.yaml",
    "name: synth\nversion: 0.1.0\ndescription: Synthetic.\nprovides:\n  evidence_sources: evidence.yaml\n",
);
const COMMAND: (&str, &str) = (
    "plugins/synth/evidence.yaml",
    "sources:\n- kind: command\n  run: /bin/cat rows.jsonl\n",
);
/// The stored copy of `a`, equal to the new one only as Python compares.
const STORED: (&str, &str) = (
    "work/evidence.jsonl",
    "{\"id\": \"synth:a\", \"kind\": \"external\", \"state\": 1, \"title\": \"Synthetic design review\", \"at\": \"2026-11-20T10:00:00+00:00\"}\n",
);
const SAVED: (&str, &str) = ("checkup.json", "{\"coverage\": 0.5}");

/// #2162: a time without a zone from a plugin command reads as in Python.
#[test]
fn checkup_reads_naive_rows_as_python_does() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-naive",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            LOCK,
            MANIFEST,
            COMMAND,
            SAVED,
            ("plugins/synth/rows.jsonl", "{\"id\": \"a\", \"title\": \"Synthetic design review\", \"at\": \"2026-11-20T10:00:00\"}\n"),
        ],
    );
    assert_same(&h, &["checkup"], true, "checkup naive");
}

/// #2162: a date only from a plugin command reads as in Python.
#[test]
fn checkup_reads_day_rows_as_python_does() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-day",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            LOCK,
            MANIFEST,
            COMMAND,
            SAVED,
            (
                "plugins/synth/rows.jsonl",
                "{\"id\": \"a\", \"title\": \"Synthetic design review\", \"at\": \"2026-11-20\"}\n",
            ),
        ],
    );
    assert_same(&h, &["checkup"], true, "checkup day");
}

/// #2162: a title that is no text is never stored. Python stops the whole
/// collect on it; the port counts a source error.
#[test]
fn checkup_never_stores_a_title_that_is_no_text() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-title",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            LOCK,
            MANIFEST,
            COMMAND,
            SAVED,
            (
                "plugins/synth/rows.jsonl",
                "{\"id\": \"a\", \"title\": 7, \"at\": \"2026-11-20T10:00:00+00:00\"}\n",
            ),
        ],
    );
    let seen = observe(&h, &["checkup"], &Side::Native);
    assert_ne!(seen.code, Some(64), "{seen:?}");
    assert!(
        seen.events
            .iter()
            .any(|row| row.contains("work.collect.error")),
        "{seen:?}"
    );
    let stored = std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap_or_default();
    assert!(!stored.contains("synth:a"), "{stored}");
}

/// #2162: tags that are no list are never stored. Python stops on a number.
#[test]
fn checkup_never_stores_tags_that_are_no_list() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-tags",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            LOCK,
            MANIFEST,
            COMMAND,
            SAVED,
            (
                "plugins/synth/rows.jsonl",
                "{\"id\": \"a\", \"tags\": 5, \"at\": \"2026-11-20T10:00:00+00:00\"}\n",
            ),
        ],
    );
    let seen = observe(&h, &["checkup"], &Side::Native);
    assert_ne!(seen.code, Some(64), "{seen:?}");
    assert!(
        seen.events
            .iter()
            .any(|row| row.contains("work.collect.error")),
        "{seen:?}"
    );
    let stored = std::fs::read_to_string(h.data.join("work/evidence.jsonl")).unwrap_or_default();
    assert!(!stored.contains("synth:a"), "{stored}");
}

/// #2162: a naive row no competency reads from a plugin command reads as in Python.
#[test]
fn checkup_reads_unmatched_rows_as_python_does() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-unmatched",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            LOCK,
            MANIFEST,
            COMMAND,
            SAVED,
            (
                "plugins/synth/rows.jsonl",
                "{\"id\": \"a\", \"title\": \"zzz\", \"at\": \"2026-11-20T10:00:00\"}\n\
                 {\"id\": \"b\", \"title\": \"Synthetic design review\", \"at\": \"2026-11-20T10:00:00+00:00\"}\n",
            ),
        ],
    );
    assert_same(&h, &["checkup"], true, "checkup unmatched");
}

/// #2162: decimal values in a version field from a plugin command reads as in Python.
#[test]
fn checkup_reads_decimal_rows_as_python_does() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-decimal",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            LOCK,
            MANIFEST,
            COMMAND,
            SAVED,
            STORED, ("plugins/synth/rows.jsonl", "{\"id\": \"a\", \"title\": \"Synthetic design review\", \"at\": \"2026-11-20T10:00:00+00:00\", \"state\": 1.0, \"impact\": 1.5}\n{\"id\": \"b\", \"title\": \"Synthetic launch\", \"at\": \"2026-11-21T10:00:00+00:00\", \"state\": 2.5}\n"),
        ],
    );
    assert_same(&h, &["checkup"], true, "checkup decimal");
}

/// #2162: a damaged feed row is read before any command runs, so the whole
/// run goes to Python with nothing written.
#[test]
fn a_damaged_feed_row_hands_over_before_the_command() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-feed",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            LOCK,
            MANIFEST,
            COMMAND,
            ("plugins/synth/rows.jsonl", "{\"id\": \"a\"}\n"),
            (
                "work/feed/events.jsonl",
                "{\"id\": \"f\", \"evidence\": true, \"title\": 7}\n",
            ),
        ],
    );
    assert_refused(&h, &["checkup"], "checkup damaged feed row");
    assert!(!h.data.join("work/evidence.jsonl").exists());
}

/// A project name or kind outside ASCII and a ref with a control character are
/// read as Python reads them (#1835): the row, the refresh and the page.
const ODD_TEXT: (&str, &str) = (
    "work/projects.yaml",
    r#"projects:
  "Проект café":
    sources:
      - {kind: url, ref: 'https://example.com/page', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: doc, ref: "https://example.com/a\tb", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: "заметки", ref: synthetic}
      - {kind: memory, ref: "two\nlines", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: doc, ref: "bell\a"}
      - {kind: doc, ref: 'https://example.com/café'}
  naïve:
    stale_after_days: 1
    sources:
      - {kind: tracker, ref: "SYN-1\u001b[31m", checked_at: '2026-11-18T12:00:00+00:00'}
"#,
);

const ODD_READ: (&str, &str) = (
    "work/projects.yaml",
    r#"projects:
  "Проект café":
    sources:
      - {kind: url, ref: 'https://example.com/page', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: "заметки", ref: synthetic}
      - {kind: memory, ref: "two\nlines", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: memory, ref: "bell\a"}
  naïve:
    stale_after_days: 1
    sources:
      - {kind: tracker, ref: SYN-1, checked_at: '2026-11-18T12:00:00+00:00'}
"#,
);

#[test]
fn checkup_reads_odd_names_kinds_and_refs_as_python_does() {
    strict(NOW);
    let files: &'static [(&'static str, &'static str)] = &[
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        ODD_TEXT,
    ];
    let h = home("rust28a-checkup-odd-text", files);
    assert_same(&h, &["checkup", "--offline"], true, "offline");
    assert_same(&h, &["checkup"], true, "online, reading off");
    // With reading on, the refs are plain ones: other refs have their own
    // tests below.
    let read_files: &'static [(&'static str, &'static str)] = &[
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\n"),
        ODD_READ,
    ];
    let mut read = home_cli(
        "rust28a-checkup-odd-text-read",
        &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]],
        read_files,
    );
    with_env(&mut read, "CAREERBREW_HTTP_FIXTURES", "/nonexistent/http");
    assert_same(&read, &["checkup"], true, "online, reading on");
}

/// The first stale ref is printed in the fix. A line break splits a private
/// term in it, and odd spaces fold as Python folds them.
const BROKEN_TERM: (&str, &str) = (
    "work/projects.yaml",
    r#"projects:
  atlas:
    sources:
      - {kind: memory, ref: "acme\ncorp"}
"#,
);

const ODD_SPACES: (&str, &str) = (
    "work/projects.yaml",
    r#"projects:
  atlas:
    sources:
      - {kind: memory, ref: "one\_two\vthree\Lfour\x1cfive\Nsix"}
"#,
);

#[test]
fn checkup_redacts_and_folds_a_printed_ref_as_python_does() {
    strict(NOW);
    let terms = ("sensitive-terms.txt", "acmecorp\n");
    for (id, settings, projects) in [
        ("rust28a-checkup-term", "timezone: Etc/UTC\n", BROKEN_TERM),
        (
            "rust28a-checkup-term-lines",
            "timezone: Etc/UTC\nrun_pages: false\n",
            BROKEN_TERM,
        ),
        ("rust28a-checkup-spaces", "timezone: Etc/UTC\n", ODD_SPACES),
    ] {
        let files = vec![
            (".plaintext", ""),
            ("settings.yaml", settings),
            terms,
            projects,
        ];
        let h = home(id, Box::leak(files.into_boxed_slice()));
        assert_same(&h, &["checkup", "--offline"], true, id);
    }
}

/// With `PYTHONIOENCODING` naming UTF-8, odd text prints as without it.
#[test]
fn checkup_reads_odd_names_under_a_utf8_io_encoding() {
    strict(NOW);
    for (id, settings, value) in [
        ("rust28a-checkup-io-utf8", "timezone: Etc/UTC\n", "utf-8"),
        (
            "rust28a-checkup-io-utf8-lines",
            "timezone: Etc/UTC\nrun_pages: false\n",
            "UTF8:replace",
        ),
    ] {
        let files = vec![(".plaintext", ""), ("settings.yaml", settings), ODD_TEXT];
        let mut h = home(id, Box::leak(files.into_boxed_slice()));
        with_env(&mut h, "PYTHONIOENCODING", value);
        assert_same(&h, &["checkup", "--offline"], true, "offline");
        assert_same(&h, &["checkup"], true, "online, reading off");
    }
}

/// Native stdout stays UTF-8 even when Python would escape or reject a name.
#[test]
fn checkup_ignores_python_stdout_settings() {
    strict(NOW);
    let h = home("checkup-utf8-name", &[
        (".plaintext", ""),
        ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
        ("work/projects.yaml", "projects:\n  café:\n    sources:\n      - {kind: url, ref: 'https://example.com/page'}\n"),
    ]);
    for codec in ["ascii:namereplace", "ascii", "latin-1", ""] {
        restore(&h);
        let mut cmd = std::process::Command::new(BIN);
        base(&mut cmd, &h);
        let out = cmd
            .env("PYTHONIOENCODING", codec)
            .env("PYTHONUTF8", "0")
            .env("LC_ALL", "C")
            .args(["checkup", "--offline"])
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{codec}");
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(stdout.contains("stalest: café url"), "{codec}: {stdout}");
        assert!(h.data.join("checkup.json").is_file());
    }
}

type Asked = std::sync::Arc<std::sync::Mutex<Vec<String>>>;

/// A loopback server that stands for the proxy of every request. It keeps
/// each request line. A tunnel for an `https` request is refused.
fn proxy() -> (String, Asked) {
    use std::io::{BufRead, BufReader, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    let asked = Asked::default();
    let seen = std::sync::Arc::clone(&asked);
    std::thread::spawn(move || {
        for link in server.incoming() {
            let Ok(mut link) = link else { continue };
            let seen = std::sync::Arc::clone(&seen);
            std::thread::spawn(move || {
                let mut lines = BufReader::new(link.try_clone().unwrap()).lines();
                let Some(Ok(first)) = lines.next() else {
                    return;
                };
                for line in lines {
                    if !line.is_ok_and(|line| !line.is_empty()) {
                        break;
                    }
                }
                let (status, body) = if first.starts_with("CONNECT ") {
                    ("403 Forbidden", "")
                } else if first.contains("/rest/api/3/search/") {
                    ("200 OK", r#"{"issues": []}"#)
                } else if first.contains("/rest/api/3/issue/") {
                    (
                        "200 OK",
                        r#"{"fields": {"summary": "Synthetic", "status": {"name": "Open"}, "updated": "2026-11-25T10:00:00.000+0000"}}"#,
                    )
                } else if first.contains("/pulls?") {
                    (
                        "200 OK",
                        r#"[{"number": 7, "state": "open", "title": "Synthetic", "updated_at": "2026-11-25T10:00:00Z"}]"#,
                    )
                } else if first.contains(".example/") {
                    (
                        "200 OK",
                        "<title>Plan</title>\n<p>Decision: synthetic</p>\n",
                    )
                } else {
                    ("200 OK", "{}")
                };
                seen.lock().unwrap().push(first);
                let _ = write!(
                    link,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    (address, asked)
}

fn through_proxy(h: &mut Home) -> Asked {
    let (address, asked) = proxy();
    for name in ["http_proxy", "https_proxy"] {
        with_env(h, name, &address);
        // The port differs on each run.
        h.unrecorded.push(name);
    }
    with_env(h, "SYNTH_TOKEN", "synthetic");
    asked
}

/// The request lines of one native run that hold one of `marks`, in the order
/// they arrive. The run starts from `projects`, so it reads every source again.
fn one_run(h: &Home, asked: &Asked, projects: &str, marks: &[&str]) -> Vec<String> {
    std::fs::write(h.data.join("work/projects.yaml"), projects).unwrap();
    std::fs::write(h.data.join("work/notes.md"), "").unwrap();
    asked.lock().unwrap().clear();
    observe(h, &["checkup"], &Side::Native);
    let lines = asked.lock().unwrap();
    lines
        .iter()
        .filter(|line| marks.iter().any(|mark| line.contains(mark)))
        .cloned()
        .collect()
}

fn saved(h: &Home, rel: &str) -> String {
    std::fs::read_to_string(h.data.join(rel)).unwrap()
}

/// A real install: `checkup` hands over a lock that has no file hash.
const READS: &[&[&str]] = &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]];
/// An installed plugin with marks in its allowed hosts. It is written as an
/// install leaves it: the recording tree has no new fixture folder.
const ODD_HOSTS_LOCK: (&str, &str) = (
    "plugins.lock.json",
    r#"{"plugins":{"demo-odd-hosts":{"name":"demo-odd-hosts","version":"1.0.0","origin":"plugin:demo-odd-hosts","tree_sha256":"e8c18470c63f295d68e1fdc28142e7ffef03ac394a3776d12aa3d23b0f27b91a"}}}"#,
);
const ODD_HOSTS: (&str, &str) = (
    "plugins/demo-odd-hosts/careerbrew-plugin.yaml",
    "name: demo-odd-hosts\nversion: 1.0.0\nrequires: \">=0.1.0\"\ndescription: Synthetic allowed hosts with marks outside host names.\npolicy:\n  agent_may_read_business: true\n  allowed_hosts: ['a~b.example', 'café.example', jira.example.com]\n",
);

/// Refs a source reader did not take: a space, a control character, text
/// outside ASCII and other marks, in a tracker, repo and doc ref.
#[test]
fn checkup_refreshes_odd_refs_as_python_sends_them() {
    strict(NOW);
    let mut h = home_cli(
        "rust28a-checkup-odd-refs",
        READS,
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/sources.yaml",
                "sources:\n\
                 - {kind: jira, base_url: 'http://jira.example.com', email: '', token: 'env:SYNTH_TOKEN'}\n\
                 - {kind: github, api: 'http://github.example.com/api', token: 'env:SYNTH_TOKEN'}\n\
                 - {kind: gdocs, token: 'env:SYNTH_TOKEN'}\n",
            ),
            ("work/notes.md", ""),
            (
                "work/projects.yaml",
                r#"projects:
  atlas:
    memory: work/notes.md
    sources:
      - {kind: tracker, ref: "SYN 1", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: tracker, ref: "SYN\t3", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: tracker, ref: "SYN-é", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: tracker, ref: "SYN.2?x=%41:&", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: repo, ref: "acme", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: repo, ref: "acme/bil ling", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: repo, ref: "a/../b", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: doc, ref: "my doc", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: doc, ref: "докум", checked_at: '2026-11-18T12:00:00+00:00'}
"#,
            ),
        ],
    );
    let asked = through_proxy(&mut h);
    let projects = saved(&h, "work/projects.yaml");
    compare_live(&h, &["checkup"], true, "odd refs");
    let records = saved(&h, "work/projects.yaml");
    for said in [
        "tracker could not be read (InvalidURL)",
        "tracker could not be read (UnicodeEncodeError)",
        "repo could not be read (InvalidURL)",
        "doc could not be read (InvalidURL)",
        "doc could not be read (UnicodeEncodeError)",
        "refreshed: ",
    ] {
        assert!(records.contains(said), "{said}: {records}");
    }
    let issue = "GET http://jira.example.com/rest/api/3/issue/SYN.2?x=%41:&?fields=summary,status,updated,duedate HTTP/1.1";
    let children = "GET http://jira.example.com/rest/api/3/search/jql?jql=parent%20%3D%20SYN.2%3Fx%3D%2541%3A%26%20AND%20updated%20%3E%3D%20%272026-11-17%27%20ORDER%20BY%20updated%20DESC&fields=summary,status,updated&maxResults=50 HTTP/1.1";
    let pulls = "/pulls?state=all&sort=updated&direction=desc&per_page=50 HTTP/1.1";
    let marks = ["/rest/api/3/issue/", "parent%20", "/api/repos/"];
    assert_eq!(
        one_run(&h, &asked, &projects, &marks),
        [
            issue.to_owned(),
            children.to_owned(),
            format!("GET http://github.example.com/api/repos/acme{pulls}"),
            format!("GET http://github.example.com/api/repos/a/../b{pulls}"),
        ]
    );
}

/// An empty ref and a ref with `#` are asked for as `urllib` sends them: a
/// plain proxy gets the whole address. A ref is asked for once in a project, so
/// the empty repo ref sends no request after the empty tracker ref.
#[test]
fn checkup_refreshes_empty_refs_and_marks_as_python_does() {
    strict(NOW);
    let mut h = home_cli(
        "rust28a-checkup-empty-refs",
        READS,
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/sources.yaml",
                "sources:\n\
                 - {kind: jira, base_url: 'http://jira.example.com', email: '', token: 'env:SYNTH_TOKEN'}\n\
                 - {kind: github, api: 'http://github.example.com/api', token: 'env:SYNTH_TOKEN'}\n\
                 - {kind: gdocs, token: 'env:SYNTH_TOKEN'}\n\
                 - {kind: slack, token: 'env:SYNTH_TOKEN'}\n",
            ),
            ("work/notes.md", ""),
            (
                "work/projects.yaml",
                r#"projects:
  atlas:
    memory: work/notes.md
    sources:
      - {kind: tracker, ref: "", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: tracker, ref: "SYN#1", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: tracker, ref: "SYN#1#2", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: tracker, ref: "SYN #x", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: repo, ref: "", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: repo, ref: "acme/billing#12", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: repo, ref: "acme/a#b#c", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: doc, ref: "", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: doc, ref: "a#b", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: chat, ref: "", checked_at: '2026-11-18T12:00:00+00:00'}
"#,
            ),
        ],
    );
    let asked = through_proxy(&mut h);
    let projects = saved(&h, "work/projects.yaml");
    compare_live(&h, &["checkup"], true, "empty refs and marks");
    let records = saved(&h, "work/projects.yaml");
    for said in [
        "tracker could not be read (InvalidURL)",
        "doc could not be read (URLError)",
        "refreshed: ",
    ] {
        assert!(records.contains(said), "{said}: {records}");
    }
    let issue = |reference: &str| {
        format!("GET http://jira.example.com/rest/api/3/issue/{reference}?fields=summary,status,updated,duedate HTTP/1.1")
    };
    let pulls = |reference: &str| {
        format!("GET http://github.example.com/api/repos/{reference}/pulls?state=all&sort=updated&direction=desc&per_page=50 HTTP/1.1")
    };
    assert_eq!(
        one_run(
            &h,
            &asked,
            &projects,
            &["/rest/api/3/issue/", "/api/repos/"]
        ),
        [
            issue(""),
            issue("SYN#1"),
            issue("SYN#1#2"),
            pulls("acme/billing#12"),
            pulls("acme/a#b#c"),
        ]
    );
}

/// A chat ref goes into an encoded query, and a doc ref with marks into the
/// path: recorded service answers stand for both.
#[test]
fn checkup_refreshes_odd_chat_and_doc_refs_as_python_does() {
    strict(NOW);
    let mut h = home_cli(
        "rust28a-checkup-odd-chat",
        READS,
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/sources.yaml",
                "sources:\n\
                 - {kind: slack, token: 'env:SYNTH_TOKEN'}\n\
                 - {kind: gdocs, token: 'env:SYNTH_TOKEN'}\n",
            ),
            ("work/notes.md", ""),
            (
                "work/projects.yaml",
                r#"projects:
  atlas:
    memory: work/notes.md
    sources:
      - {kind: chat, ref: "syn room é", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: chat, ref: "a&b=c#d%", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: doc, ref: "a.b:c", checked_at: '2026-11-18T12:00:00+00:00'}
"#,
            ),
            (
                "http/slack.com/api_search.messages.json",
                r#"{"ok": true, "messages": {"matches": [{"ts": "1800000000", "permalink": "https://example.slack.com/p1"}]}}"#,
            ),
            (
                "http/www.googleapis.com/drive_v3_files_a.b_c.json",
                r#"{"name": "Plan", "modifiedTime": "2026-11-25T10:00:00Z"}"#,
            ),
            (
                "http/www.googleapis.com/drive_v3_files_a.b_c_comments.json",
                r#"{"comments": [{"content": "Synthetic comment", "modifiedTime": "2026-11-25T10:00:00Z"}]}"#,
            ),
        ],
    );
    let fixtures = h.data.join("http");
    with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    with_env(&mut h, "SYNTH_TOKEN", "synthetic");
    let projects = saved(&h, "work/projects.yaml");
    compare_live(&h, &["checkup"], true, "odd chat and doc refs");
    let records = saved(&h, "work/projects.yaml");
    assert_eq!(records.matches("refreshed: ").count(), 3, "{records}");
    let notes = saved(&h, "work/notes.md");
    for said in ["chat syn room é", "chat a&b=c#d%", "doc a.b:c"] {
        assert!(notes.contains(said), "{said}: {notes}");
    }
    // Once more with answers that only the exact encoded query finds.
    let answers = fixtures.join("slack.com");
    let answer = std::fs::read(answers.join("api_search.messages.json")).unwrap();
    std::fs::remove_file(answers.join("api_search.messages.json")).unwrap();
    for query in [
        "in%3Asyn%20room%20%C3%A9%20after%3A",
        "in%3Aa%26b%3Dc%23d%25%20after%3A",
    ] {
        let name = format!("api_search.messages@query={query}.json");
        std::fs::write(answers.join(name), &answer).unwrap();
    }
    std::fs::write(h.data.join("work/projects.yaml"), projects).unwrap();
    observe(&h, &["checkup"], &Side::Native);
    let records = saved(&h, "work/projects.yaml");
    assert_eq!(records.matches("refreshed: ").count(), 3, "{records}");
}

/// The host rules read the link's own host, also when it and an
/// `allowed_hosts` entry both hold a mark outside host names.
#[test]
fn checkup_reads_odd_link_hosts_by_the_allowed_hosts_as_python_does() {
    strict(NOW);
    let mut h = home(
        "rust28a-checkup-odd-link-hosts",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ODD_HOSTS_LOCK,
            ODD_HOSTS,
            (
                "work/sources.yaml",
                "sources:\n\
                 - {kind: jira, base_url: 'http://jira.example.com', email: '', token: 'env:SYNTH_TOKEN'}\n",
            ),
            ("work/notes.md", ""),
            (
                "work/projects.yaml",
                r#"projects:
  atlas:
    memory: work/notes.md
    sources:
      - {kind: url, ref: 'http://a~b.example/plan', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: url, ref: 'http://sub.a~b.example/two', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: url, ref: 'http://c~d.example/x', reference: false, checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: url, ref: 'http://e!f.example/x', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: url, ref: 'http://Other-É.example/x', reference: false, checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: tracker, ref: 'http://c~d.example/t', checked_at: '2026-11-18T12:00:00+00:00'}
"#,
            ),
        ],
    );
    let asked = through_proxy(&mut h);
    let projects = saved(&h, "work/projects.yaml");
    compare_live(&h, &["checkup"], true, "odd link hosts");
    let records = saved(&h, "work/projects.yaml");
    for host in ["c~d.example", "other-é.example"] {
        let said = format!("careerbrew may not read {host} links");
        assert!(records.contains(&said), "{said}: {records}");
    }
    assert!(!records.contains("may not read e!f"), "{records}");
    let marks = ["b.example/", "d.example/x", "f.example/"];
    assert_eq!(
        one_run(&h, &asked, &projects, &marks),
        [
            "GET http://a~b.example/plan HTTP/1.1",
            "GET http://sub.a~b.example/two HTTP/1.1",
        ]
    );
}

/// A plugin that allows hosts with other characters.
const HOSTS: (&str, &str) = (
    "plugins/synth/careerbrew-plugin.yaml",
    "name: synth\nversion: 0.1.0\ndescription: Synthetic.\npolicy:\n  allowed_hosts: ['b\u{fc}cher.example', 'a~b.example', 'a%2fb.example', 'c%2Fd.example']\n",
);
/// Three links those entries allow, and two that they do not.
const HOST_LINKS: (&str, &str) = (
    "work/projects.yaml",
    "projects:\n  atlas:\n    sources:\n      - {kind: url, ref: 'https://docs.B\u{dc}cher.example/plan'}\n      - {kind: url, ref: 'https://a~b.example/plan'}\n      - {kind: url, ref: 'https://other~b.example/plan'}\n      - {kind: url, ref: 'https://a%2Fb.example/plan'}\n      - {kind: url, ref: 'https://c%2Fd.example/plan'}\n",
);

#[test]
fn checkup_matches_an_odd_allowed_host_as_python_does() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-odd-hosts",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            LOCK,
            HOSTS,
            HOST_LINKS,
        ],
    );
    assert_same(&h, &["checkup", "--offline"], true, "odd allowed hosts");
}

/// The refresh asks the tracker, then the collect meets a `gh` answer that is
/// no JSON. A hand-over would ask the tracker again, so the run ends natively.
#[test]
fn checkup_asks_the_tracker_once_when_a_collect_source_fails() {
    strict(NOW);
    let mut h = home_cli(
        "rust28a-checkup-sent-then-bad-gh",
        READS,
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "work/sources.yaml",
                "sources:\n\
                 - {kind: jira, base_url: 'http://jira.example.com', email: '', token: 'env:SYNTH_TOKEN'}\n\
                 - {kind: gh, author: '@me', limit: 5}\n",
            ),
            ("work/notes.md", ""),
            (
                "work/projects.yaml",
                "projects:\n  atlas:\n    memory: work/notes.md\n    sources:\n      - {kind: tracker, ref: SYN-1, checked_at: '2026-11-18T12:00:00+00:00'}\n",
            ),
        ],
    );
    fake_tools(&mut h, &[("gh", "echo 'not json'")]);
    let asked = through_proxy(&mut h);
    let projects = saved(&h, "work/projects.yaml");
    compare_live(&h, &["checkup"], true, "a bad gh answer after a request");
    let issue = "/rest/api/3/issue/SYN-1?";
    assert_eq!(one_run(&h, &asked, &projects, &[issue]).len(), 1);
}

/// A plain proxy gets no host outside ASCII: the policy allows it in small
/// letters, then the address does not encode.
#[test]
fn checkup_reads_an_allowed_host_in_other_letters_as_python_does() {
    strict(NOW);
    let mut h = home(
        "rust28a-checkup-capital-host",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ODD_HOSTS_LOCK,
            ODD_HOSTS,
            (
                "work/projects.yaml",
                "projects:\n  atlas:\n    sources:\n      - {kind: url, ref: 'http://CAF\u{c9}.example/plan', checked_at: '2026-11-18T12:00:00+00:00'}\n",
            ),
        ],
    );
    let asked = through_proxy(&mut h);
    compare_live(&h, &["checkup"], true, "a host in capitals");
    let records = saved(&h, "work/projects.yaml");
    assert!(records.contains("(UnicodeEncodeError)"), "{records}");
    assert!(sent_nothing(&asked));
}

fn sent_nothing(asked: &Asked) -> bool {
    asked.lock().unwrap().is_empty()
}
