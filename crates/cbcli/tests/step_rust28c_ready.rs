//! rust-28c native `machine ready`: parity with the Python CLI in synthetic
//! homes for "machine.ready". Each case scans the checkout with no terms, on
//! both sides, so the file count in the last row is compared too. A plugin
//! case scans with the plugin's terms.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::{assert_same, prepare_setup};

use common::*;

const NOW: &str = "2026-11-30T09:00:00";

fn home(
    id: &'static str,
    cli: &'static [&'static [&'static str]],
    files: &'static [(&'static str, &'static str)],
) -> Home {
    let mut h = prepare_setup(&Setup { id, cli, files });
    synthetic_index(&mut h);
    h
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

/// Earlier run pages: a page of this run from the same pinned second (the
/// new id takes its seq), another run's page, and a summary Python skips.
#[test]
fn machine_ready_writes_after_earlier_pages_like_python() {
    strict(NOW);
    let h = home(
        "rust28c-ready-earlier",
        &[],
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("out/reports/latest.json", "{}\n"),
            (
                "out/reports/machine-ready-20261130-090000.json",
                "{\"run\": \"machine-ready\", \"seq\": 3, \"at\": \"2026-11-30T09:00:00+00:00\"}",
            ),
            (
                "out/reports/machine-ready-20261130-090000.html",
                "<p>old</p>\n",
            ),
            (
                "out/reports/other-run-20261101-090000.json",
                "{\"run\": \"other-run\", \"seq\": 7, \"at\": \"2026-11-01T09:00:00+00:00\"}",
            ),
        ],
    );
    assert_same(&h, &["machine", "ready"], true, "machine.ready");
}

/// A profile is a redaction input: its name and employer become terms.
#[test]
fn machine_ready_reads_a_profile_like_python() {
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
    assert_same(&h, &["machine", "ready"], true, "machine.ready");
}

/// Writes one file into the home's snapshot, which every run restores.
fn plant(h: &Home, rel: &str, text: &str) {
    let path = h._dir.path().join("snap/data").join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A company plugin made by `plugin new`: its ladder, terms and evidence
/// file are read, and every line and summary field is redacted with its
/// term. Pages on and off.
#[test]
fn machine_ready_reads_an_installed_plugin_like_python() {
    strict(NOW);
    let h = home(
        "rust28c-ready-plugin",
        &[&["plugin", "new", "Zyxquo", "--no-prompt"]],
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    assert_same(&h, &["machine", "ready"], true, "machine.ready");
    let h = home(
        "rust28c-ready-plugin-text",
        &[
            &["machine", "set", "corporate"],
            &["plugin", "new", "Zyxquo", "--no-prompt"],
        ],
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n"),
            (
                "profile.yaml",
                "name: Synthetic Person\nemployer: Zyxquo Labs\nemail: a@example.com\n",
            ),
            ("sensitive-terms.txt", "# synthetic\nQwvortex\n"),
        ],
    );
    assert_same(&h, &["machine", "ready"], true, "machine.ready");
}

/// A short term in the data root and a longer one from the plugin (#700):
/// Python redacts the longer term whole. Synthetic terms.
#[test]
fn machine_ready_redacts_overlapping_terms_longest_first() {
    strict(NOW);
    let h = home(
        "rust28c-ready-overlap",
        &[&["plugin", "new", "Zyxquo", "--no-prompt"]],
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("sensitive-terms.txt", "zyx\n"),
        ],
    );
    assert_same(&h, &["machine", "ready"], true, "machine.ready");
}

/// A plugin edited after its install: a real ladder (verify fails), a
/// per-person evidence entry and a second term.
#[test]
fn machine_ready_reads_an_edited_plugin_like_python() {
    strict(NOW);
    let h = home(
        "rust28c-ready-edited",
        &[&["plugin", "new", "Zyxquo", "--no-prompt"]],
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    let ladder = "plugins/zyxquo/ladders/zyxquo-eng.yaml";
    let text = std::fs::read_to_string(h._dir.path().join("snap/data").join(ladder)).unwrap();
    plant(
        &h,
        ladder,
        &text.replace("window_months: 12", "window_months: 6"),
    );
    plant(
        &h,
        "plugins/zyxquo/evidence.yaml",
        "sources:\n- kind: git\n  path: ~/synthetic/repo\n  authors: [a@example.com]\n",
    );
    plant(
        &h,
        "plugins/zyxquo/sensitive-terms.txt",
        "# synthetic\nZyxquo\nQwvortex\n",
    );
    assert_same(&h, &["machine", "ready"], true, "machine.ready");
}

/// A hidden file in a globbed plugin folder goes to Python.
#[test]
fn machine_ready_refuses_what_it_cannot_match() {
    strict(NOW);
    let h = home(
        "rust28c-ready-hidden",
        &[&["plugin", "new", "Zyxquo", "--no-prompt"]],
        &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    plant(&h, "plugins/zyxquo/ladders/.notes", "synthetic\n");
    assert_same(&h, &["machine", "ready"], false, "machine.ready");
    assert_refused(&h, &["machine", "ready"], "machine.ready");
}

/// The repo scan reads a staged picture, and an index it cannot read is a
/// failed row, both as in Python. Each case uses its own throwaway index.
#[test]
fn machine_ready_scans_the_index_like_python() {
    strict(NOW);
    let shot = "web/visual/__screenshots__/us-04-strategy.spec.ts/season-strategy-phone-linux.png";
    for (id, staged) in [("rust28c-ready-shot", true), ("rust28c-ready-scan", false)] {
        let mut h = common::prepare_setup(&Setup {
            id,
            cli: &[],
            files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
        });
        synthetic_index(&mut h);
        if staged {
            let mut add = std::process::Command::new("git");
            base(&mut add, &h);
            add.envs(h.env.iter().map(|(key, value)| (key, value)));
            assert!(add.args(["add", "--", shot]).status().unwrap().success());
        } else {
            let junk = h._dir.path().join("junk-index");
            std::fs::write(&junk, "not an index").unwrap();
            with_env(&mut h, "GIT_INDEX_FILE", junk.to_str().unwrap());
        }
        common::assert_same(&h, &["machine", "ready"], true, "machine.ready");
    }
}
