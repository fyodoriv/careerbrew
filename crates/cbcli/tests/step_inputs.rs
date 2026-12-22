//! Parity for the inputs six commands once left to Python (issue #1278):
//! a file or argument that is not JSON, or has another shape than the
//! command reads, and the good shapes of `approvals.request` and
//! `work.feed.research`.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use oracle::assert_same;
#[path = "common/seed.rs"]
pub mod seed;
use seed::prepare_setup;

use common::*;

const NOW: &str = "2026-11-20T09:00:00";
const PLAIN: (&str, &str) = (".plaintext", "");

fn home(id: &'static str, files: &'static [(&'static str, &'static str)]) -> Home {
    strict(NOW);
    prepare_setup(&Setup {
        id,
        cli: &[],
        files,
    })
}

fn path(home: &Home, name: &str) -> String {
    home.data.join(name).display().to_string()
}

/// The request id is random in both languages: eight hex digits after
/// `approval ` and `approvals show `.
fn masked(stdout: &str) -> String {
    let mut out = stdout.to_owned();
    for before in ["approval ", "approvals show "] {
        let Some(at) = out.find(before).map(|at| at + before.len()) else {
            continue;
        };
        if out
            .get(at..at + 8)
            .is_some_and(|id| id.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            out.replace_range(at..at + 8, "<id>");
        }
    }
    out
}

/// A sealed home, so the stored record is compared by its length and the
/// random id does not show.
fn same_request(home: &Home, args: &[&str]) {
    let want = oracle::control(home, args);
    let got = observe(home, args, &Side::Native);
    assert_eq!(got.code, want.code, "{args:?}: {}", got.stdout);
    assert_eq!(masked(&got.stdout), masked(&want.stdout), "{args:?}");
    assert_eq!(got.files, want.files, "{args:?}");
    assert_eq!(got.events, want.events, "{args:?}");
}

#[test]
fn approvals_request_matches_python() {
    let new = home("inputs-approvals-new", &[]);
    same_request(&new, &["approvals", "request", "sample"]);
    let noted = home(
        "inputs-approvals-noted",
        &[(
            "approvals.json",
            r#"[{"id":"aaaaaaaa","title":"Synthetic deploy","detail":"","by":"agent","at":"2026-11-01T09:00:00+00:00","status":"rejected","note":"ask later","decided_at":"2026-11-02T09:00:00+00:00"}]"#,
        )],
    );
    same_request(
        &noted,
        &[
            "approvals",
            "request",
            "  Synthetic \t ask ",
            "--detail",
            " d ",
            "--by",
            "helper",
        ],
    );
}

#[test]
fn concepts_with_no_mapping_matches_python() {
    let home = home(
        "inputs-concepts",
        &[
            PLAIN,
            ("in/text.yaml", "synthetic\n"),
            ("in/number.yaml", "7\n"),
            ("in/list.yaml", "- synthetic\n"),
        ],
    );
    for name in ["in/text.yaml", "in/number.yaml", "in/list.yaml"] {
        let file = path(&home, name);
        assert_same(
            &home,
            &["learn", "concepts", "alpha", &file],
            true,
            "learn.concepts no mapping",
        );
    }
}

#[test]
fn cards_with_no_card_list_matches_python() {
    let home = home(
        "inputs-cards",
        &[
            PLAIN,
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("in/text.yaml", "synthetic\n"),
            ("in/number.yaml", "7\n"),
            ("in/words.yaml", "- synthetic\n"),
            ("in/null.yaml", "cards:\n"),
        ],
    );
    for name in [
        "in/text.yaml",
        "in/number.yaml",
        "in/words.yaml",
        "in/null.yaml",
    ] {
        let file = path(&home, name);
        assert_same(
            &home,
            &["cards", "publish", &file],
            true,
            "cards.publish no card list",
        );
    }
}

#[test]
fn replay_outside_a_repo_matches_python() {
    let home = home(
        "inputs-replay",
        &[
            PLAIN,
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("in/file", "synthetic\n"),
        ],
    );
    for repo in [
        path(&home, "in"),
        path(&home, "in/file"),
        path(&home, "in/none"),
    ] {
        assert_same(
            &home,
            &["learn", "replay", "measure", "--repo", &repo],
            true,
            "learn.replay.measure no repo",
        );
    }
}

#[test]
fn analyze_refuses_bad_json_as_python_does() {
    let home = home("inputs-analyze", &[PLAIN]);
    for text in [
        "sample",
        "",
        "{\"summary\":}",
        "{\"summary\":\"a\",}",
        "01",
        "\"a\nb\"",
        "{} {}",
        "[1]",
        " 7 ",
        "null",
        "\"text\"",
        "[NaN, -Infinity, 1.5e+3]",
    ] {
        assert_same(
            &home,
            &["work", "feed", "analyze", "a", "--json", text],
            true,
            "work.feed.analyze bad json",
        );
    }
}

const ROWS: &str = concat!(
    r#"{"id":"ev-2","at":"2026-11-02T09:00:00+00:00","triage":"noise","links":["https://example.com/a"]}"#,
    "\n",
    r#"{"id":"ev-3","at":"2026-11-03T09:00:00+00:00","triage":"mine","personal":true}"#,
    "\n",
    r#"{"id":"ev-1","at":"2026-11-01T09:00:00+00:00","triage":"act","links":["https://example.com/a","https://example.com/b"]}"#,
    "\n",
);

#[test]
fn research_matches_python() {
    let home = home(
        "inputs-research",
        &[
            PLAIN,
            ("work/feed/events.jsonl", ROWS),
            ("in/text.json", "synthetic\n"),
            ("in/object.json", "{}\n"),
            (
                "in/good.json",
                r#"[{"url":"https://example.com/b","opened":false,"reason":" a  sign-in page "},{"url":"https://example.com/a","summary":"A  synthetic page."}]"#,
            ),
            (
                "in/one.json",
                r#"[{"url":"https://example.com/a","summary":"A page."}]"#,
            ),
            (
                "in/other.json",
                r#"[{"url":"https://example.com/z","summary":"A page."}]"#,
            ),
            ("in/words.json", r#"["synthetic"]"#),
            (
                "in/twice.json",
                r#"[{"url":"https://example.com/a","summary":"A."},{"url":"https://example.com/a","summary":"A."}]"#,
            ),
            (
                "in/reason.json",
                r#"[{"url":"https://example.com/a","opened":false}]"#,
            ),
            (
                "in/lines.json",
                r#"[{"url":"https://example.com/a","summary":"a\nb"}]"#,
            ),
        ],
    );
    for (id, name) in [
        ("ev-1", "in/text.json"),
        ("ev-1", "in/object.json"),
        ("ev-1", "in/good.json"),
        ("ev-1", "in/one.json"),
        ("ev-1", "in/other.json"),
        ("ev-1", "in/words.json"),
        ("ev-1", "in/twice.json"),
        ("ev-1", "in/reason.json"),
        ("ev-1", "in/lines.json"),
        ("ev-2", "in/one.json"),
        ("ev-3", "in/one.json"),
        ("ev-9", "in/one.json"),
    ] {
        let file = path(&home, name);
        assert_same(
            &home,
            &["work", "feed", "research", id, &file],
            true,
            "work.feed.research",
        );
    }
}
