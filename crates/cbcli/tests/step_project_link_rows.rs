//! Pinned Python comparisons for saved project links and checkup stdout.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;

use common::*;
use oracle::{assert_same, prepare_setup};

const PLAIN: (&str, &str) = (".plaintext", "");
const ZONE: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\n");
const READING: &[&[&str]] = &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]];

fn home(setup: &Setup) -> Home {
    strict("2026-11-30T09:00:00");
    let mut h = prepare_setup(setup);
    with_env(&mut h, "CAREERBREW_NATIVE_PYTHON", "/nonexistent/python");
    let http = h.data.join("http");
    with_env(&mut h, "CAREERBREW_HTTP_FIXTURES", http.to_str().unwrap());
    h
}

#[test]
fn since_matches_saved_links_and_unicode_aliases() {
    let mut h = home(&Setup {
        id: "saved-project-links",
        cli: READING,
        files: &[
            PLAIN,
            ZONE,
            (
                "work/projects.yaml",
                r#"projects:
  alpha:
    sources:
      - {kind: repo, ref: 'https://git.example.org/demo/synthetic#topic', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: doc, ref: 'https://reader@example.com/a#b#c', checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: tracker, ref: "https://café.example.org/a\tb/browse/SYN-1", checked_at: '2026-11-18T12:00:00+00:00'}
      - {kind: url, ref: 'https://reader@synthetic.slack.com/a'}
"#,
            ),
            (
                "work/connectors.yaml",
                "connectors:\n\
            - {kind: github, token: 'env:CB_SYNTHETIC_TOKEN'}\n\
            - {kind: gdocs, token: 'env:CB_SYNTHETIC_TOKEN'}\n",
            ),
            (
                "http/api.github.com/repos_https_git.example.org_demo_synthetic.json",
                r#"[{"number":1,"updated_at":"2026-11-29T00:00:00Z"}]"#,
            ),
            (
                "http/www.googleapis.com/drive_v3_files_https_reader_example.com_a.json",
                r#"{"name":"Synthetic","modifiedTime":"2026-11-01T00:00:00.000Z"}"#,
            ),
        ],
    });
    with_env(&mut h, "CB_SYNTHETIC_TOKEN", "synthetic");
    assert_same(
        &h,
        &["work", "project", "check", "alpha", "--since"],
        true,
        "saved links",
    );
    assert_same(
        &h,
        &["work", "project", "check", "alpha", "SYN-1", "--since"],
        true,
        "tracker alias",
    );
}

#[test]
fn refresh_reads_a_bracketed_host_with_a_port() {
    let mut h = home(&Setup {
        id: "project-ipv6",
        cli: READING,
        files: &[PLAIN, ZONE,
            ("work/projects.yaml", "projects:\n  alpha:\n    sources:\n      - {kind: url, ref: 'http://[::1]:8080/page'}\n"),
            ("http/[::1]:8080/page.html", "<p>Synthetic note</p>"),
        ],
    });
    oracle::checkup_fixture(&mut h);
    assert_same(&h, &["checkup"], true, "refresh and stamp");
}

#[test]
fn start_and_watch_keep_an_ipv6_source_without_read_permission() {
    strict("2026-11-30T09:00:00");
    for (id, args) in [
        ("project-start-ipv6", ["start", "--no-watch", "--no-web"]),
        ("project-watch-ipv6", ["day", "watch", "once"]),
    ] {
        let mut h = refresh::home(Setup {
            id,
            cli: &[&["init"]],
            files: &[
                PLAIN,
                ("day/log-2026-11-30.md", "# Synthetic log\n"),
                ("work/projects.yaml", "projects:\n  alpha:\n    sources:\n      - {kind: url, ref: 'https://[2001:db8::1]/page', checked_at: null, status: ''}\n    tasks: []\n"),
            ],
        }, false);
        native_checkout(&mut h);
        refresh::same(&h, &args, false, id);
    }
}

#[test]
fn checkup_keeps_the_report_and_prior_lines_on_encoding_failure() {
    const PROJECT: (&str,&str) = ("work/projects.yaml", "projects:\n  Проект:\n    sources:\n      - {kind: url, ref: 'https://example.org/page'}\n");
    const LINES: (&str, &str) = ("settings.yaml", "timezone: Etc/UTC\nrun_pages: false\n");
    for (id, settings, codec) in [
        ("project-ascii", ZONE, "ascii"),
        ("project-latin", LINES, "latin-1"),
        ("project-replace", LINES, "ascii:replace"),
    ] {
        let files = Box::leak(Box::new([PLAIN, settings, PROJECT]));
        let mut h = home(&Setup {
            id,
            cli: &[],
            files,
        });
        oracle::checkup_fixture(&mut h);
        with_env(&mut h, "PYTHONIOENCODING", codec);
        assert_same(&h, &["checkup", "--offline"], true, codec);
    }
}
