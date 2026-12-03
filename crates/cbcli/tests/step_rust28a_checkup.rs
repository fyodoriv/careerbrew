//! rust-28a native `checkup` (online with no evidence source, and
//! `--offline`): parity with the Python CLI in
//! synthetic homes. Each case scans this checkout with no terms on both
//! sides. The native side runs with no Python (`CAREERBREW_NATIVE_PYTHON`
//! names a missing file), so a hand-over could not hide a native mismatch.
mod common;

use common::*;

const NOW: &str = "2026-11-30T09:00:00";

/// The exact `work/sources.yaml` that `careerbrew init` copies into every
/// data root: `sources: []` and comments.
const INIT_SOURCES: &str = include_str!("../../../profile/examples/work/sources.yaml");
/// A git source Python reads (and fails on): the collect is not empty.
const GIT_SOURCE: &str = "sources: [{kind: git, path: /nonexistent, authors: [a@example.com]}]\n";

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    home_cli(id, &[], files)
}

fn home_cli(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    let mut h = prepare_setup(&Setup { id, cli, files });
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

/// The online run with stored evidence from `work note`: the collect reads
/// the stored ids and writes nothing. A plaintext home, then a sealed one.
#[test]
fn checkup_online_with_stored_notes_matches_python() {
    strict(NOW);
    let h = home_cli(
        "rust28a-checkup-notes-plain",
        &[
            &["work", "note", "feat: synthetic launch"],
            &["work", "note", "Synthetic incident fix", "--tags", "impact"],
        ],
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    assert_same(&h, &["checkup"], true, "checkup notes");
    let h = home_cli(
        "rust28a-checkup-notes-sealed",
        &[
            &["work", "note", "feat: synthetic launch"],
            &["work", "note", "Synthetic design review"],
            &["data", "encrypt"],
        ],
        &[("settings.yaml", "timezone: Etc/UTC\n")],
    );
    assert_same(&h, &["checkup"], true, "checkup notes sealed");
}

/// What the native run leaves to Python: an evidence source to collect,
/// `sources: null` (Python raises), an evidence id stored twice (Python
/// rewrites the file), a projects file, and an unknown ladder. With no
/// Python the hand-over refuses.
#[test]
fn checkup_hands_over_what_it_cannot_match() {
    strict(NOW);
    let h = home(
        "rust28a-checkup-online",
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/sources.yaml", GIT_SOURCE),
        ],
    );
    assert_refused(&h, &["checkup"], "checkup");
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
            ("work/projects.yaml", "projects: {}\n"),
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
    assert_refused(&h, &["checkup", "--offline"], "checkup");
}
