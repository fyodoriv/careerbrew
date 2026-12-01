//! rust-28c native `machine ready`: parity with the Python CLI in synthetic
//! homes for "machine.ready". Each case scans the checkout with no terms, on
//! both sides, so the file count in the last row is compared too.
mod common;

use common::*;

const NOW: &str = "2026-11-30T09:00:00";

fn home(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    prepare_setup(&Setup { id, cli, files })
}

/// A fresh home: every failed row, the run page, its summary and the
/// `report.write` row; exit 1.
#[test]
fn machine_ready_writes_the_same_page_as_python() {
    strict(NOW);
    let h = home(
        "rust28c-ready-page",
        &[],
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    assert_same(&h, &["machine", "ready"], true, "machine.ready");
}

/// With `run_pages` off the step lines print instead of a page.
#[test]
fn machine_ready_prints_the_rows_with_pages_off() {
    strict(NOW);
    let h = home(
        "rust28c-ready-text",
        &[],
        &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nrun_pages: false\ntarget_level: principal\n",
            ),
            ("jobs/postings.yaml", "[]\n"),
        ],
    );
    assert_same(&h, &["machine", "ready"], true, "machine.ready");
}

/// A corporate role, an unknown ladder and a level of the base ladder.
#[test]
fn machine_ready_reads_the_role_and_ladder_like_python() {
    strict(NOW);
    for (id, settings) in [
        (
            "rust28c-ready-ladder",
            "timezone: Etc/UTC\nladder: no-such\n",
        ),
        (
            "rust28c-ready-level",
            "timezone: Etc/UTC\ntarget_level: staff\nrun_pages: false\n",
        ),
    ] {
        let files: &'static [(&'static str, &'static str)] =
            Box::leak(Box::new([(".plaintext", ""), ("settings.yaml", settings)]));
        let h = home(id, &[&["machine", "set", "corporate"]], files);
        assert_same(&h, &["machine", "ready"], true, "machine.ready");
    }
}

/// A redaction input (a profile) or earlier run pages go to Python.
#[test]
fn machine_ready_refuses_what_it_cannot_match() {
    strict(NOW);
    let h = home(
        "rust28c-ready-profile",
        &[],
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("profile.yaml", "name: Synthetic Person\n"),
        ],
    );
    assert_same(&h, &["machine", "ready"], false, "machine.ready");
    assert_refused(&h, &["machine", "ready"], "machine.ready");
    let h = home(
        "rust28c-ready-earlier",
        &[],
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("out/reports/latest.json", "{}\n"),
        ],
    );
    assert_same(&h, &["machine", "ready"], false, "machine.ready");
    assert_refused(&h, &["machine", "ready"], "machine.ready");
}
