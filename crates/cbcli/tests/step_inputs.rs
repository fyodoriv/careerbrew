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
/// random id does not show. The answer is recorded with the id masked, so two
/// recordings are equal.
fn same_request(home: &Home, args: &[&str]) {
    let seen = |side: &Side| {
        let mut seen = observe(home, args, side);
        seen.stdout = masked(&seen.stdout);
        oracle::result(&seen)
    };
    let key = oracle::next_case();
    let want = oracle::answer(&key, oracle::start(home, args), || seen(&Side::Python));
    assert_eq!(seen(&Side::Native), want, "{args:?}");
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

/// A note that is not text stops the command before the write: no second
/// request, no event.
#[test]
fn approvals_request_with_an_odd_note_writes_nothing() {
    let odd = home(
        "inputs-approvals-odd",
        &[(
            "approvals.json",
            r#"[{"id":"aaaaaaaa","title":"Synthetic deploy","detail":"","by":"agent","at":"2026-11-01T09:00:00+00:00","status":"rejected","note":5,"decided_at":"2026-11-02T09:00:00+00:00"}]"#,
        )],
    );
    assert_refused_unwritten(&odd, &["approvals", "request", "sample"], "odd note");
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
            ("in/true.yaml", "true\n"),
            ("in/zero.yaml", "0\n"),
            ("in/empty.yaml", "[]\n"),
            ("in/false.yaml", "false\n"),
        ],
    );
    // A falsy document reads as `{}`: the project is not there.
    for name in ["in/zero.yaml", "in/empty.yaml", "in/false.yaml"] {
        let file = path(&home, name);
        assert_same(
            &home,
            &["learn", "concepts", "alpha", &file, "--check"],
            false,
            "learn.concepts falsy",
        );
    }
    for name in [
        "in/text.yaml",
        "in/number.yaml",
        "in/list.yaml",
        "in/true.yaml",
    ] {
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
            ("in/ones.yaml", "- 1\n"),
            ("in/cards-text.yaml", "cards: x\n"),
            ("in/cards-number.yaml", "cards: 7\n"),
        ],
    );
    for name in [
        "in/text.yaml",
        "in/number.yaml",
        "in/words.yaml",
        "in/null.yaml",
        "in/ones.yaml",
        "in/cards-text.yaml",
        "in/cards-number.yaml",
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
        "\u{feff}{}",
        "1.",
        "\"\\x\"",
        "\"a\u{1}b\"",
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

/// A card that passes the bar: five sections and 150 words or more.
fn card() -> String {
    let words = "synthetic ".repeat(32);
    let mut explanation = String::new();
    for section in careerbrew_tutor::public::SECTIONS {
        explanation.push_str(&format!("    {section}\n\n    {words}\n\n"));
    }
    format!(
        "  - question: What does a synthetic queue widget do?\n    answer: It holds synthetic items until a synthetic worker takes them.\n    topic: Backend Dev\n    tags: [Queues]\n    source_id: 0123456789ab\n    explanation: |\n{}",
        explanation
            .lines()
            .map(|line| format!("  {line}\n"))
            .collect::<String>()
    )
}

/// One publish on one side, into a deck folder of its own: what it printed,
/// the deck files and whether the input is gone.
fn published(home: &Home, file: &str, side: &Side) -> serde_json::Value {
    restore(home);
    let deck = home.home.join("deck");
    std::fs::create_dir_all(&deck).unwrap();
    let got = observe_configured(home, &["cards", "publish", file], side, |command| {
        command.env("CAREERBREW_PUBLIC_CARDS", &deck);
    });
    let mut files: Vec<_> = std::fs::read_dir(&deck)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    let files: Vec<_> = files
        .iter()
        .map(|path| {
            (
                path.file_name().unwrap().to_str().unwrap().to_owned(),
                std::fs::read_to_string(path).unwrap(),
            )
        })
        .collect();
    let skips = std::fs::read_to_string(home.data.join("tutor/public-skipped.json")).ok();
    let private = std::fs::read_to_string(home.data.join("tutor/private-explanations.yaml")).ok();
    serde_json::json!({
        "result": oracle::result(&got),
        "deck": files,
        "skips": skips,
        "private": private,
        "input": std::path::Path::new(file).exists(),
    })
}

/// Intended difference (#3): a public card holds no link to a private card and
/// names the version of its prompt `explainer`. The record has the old fields.
fn with_public_fields(mut want: serde_json::Value) -> serde_json::Value {
    for file in want["deck"].as_array_mut().unwrap() {
        let old = "  match:\n  - 0123456789ab\n  prompt: ";
        let text = file[1].as_str().unwrap();
        assert!(text.contains(old), "{text}");
        file[1] = text.replace(old, "  explainer: ").into();
    }
    want
}

#[test]
fn cards_publish_of_good_cards_matches_python() {
    let home = home(
        "inputs-publish",
        &[PLAIN, ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    let skip = "  - {skip: true, source_id: ffff00000000}\n  - {skip: true, source_id: aaaa00000000, reason: a story}\n";
    let text = format!("cards:\n{skip}{}", card());
    let file = path(&home, "in/cards.yaml");
    plant(&home, "in/cards.yaml", &text);
    let want = oracle::answer(
        "publish",
        oracle::start(&home, &["cards", "publish", &file]),
        || published(&home, &file, &Side::Python),
    );
    let got = published(&home, &file, &Side::Native);
    assert_eq!(got, with_public_fields(want));
    assert_eq!(got["result"]["code"], 0, "{got}");
}

/// Markdown, other scripts, private explanations that share one question, and
/// a saved explanation: the order and the bytes are Python's.
#[test]
fn cards_publish_of_marked_and_private_cards_matches_python() {
    let home = home(
        "inputs-publish-private",
        &[
            PLAIN,
            ("settings.yaml", "timezone: Etc/UTC\n"),
            (
                "tutor/private-explanations.yaml",
                "cards:\n- id: me-old\n  question: a saved synthetic question?\n  answer: kept\n  topic: backend dev\n",
            ),
        ],
    );
    let marked = card()
        .replace("synthetic widget", "synthetic *widget* & gadget!")
        .replace("synthetic synthetic synthetic ", "**Zörblatt** — `a << 2` ")
        .replace(
            "does a synthetic queue widget do?",
            "does a *synthetic* queue — do?",
        );
    let private = |source: &str| {
        card()
            .replace("0123456789ab", source)
            .replace("    source_id:", "    private: true\n    source_id:")
    };
    let text = format!(
        "cards:\n{marked}{}{}",
        private("bbbb00000000"),
        private("aaaa00000000")
    );
    let file = path(&home, "in/cards.yaml");
    plant(&home, "in/cards.yaml", &text);
    let want = oracle::answer(
        "publish private",
        oracle::start(&home, &["cards", "publish", &file]),
        || published(&home, &file, &Side::Python),
    );
    let got = published(&home, &file, &Side::Native);
    assert_eq!(got, with_public_fields(want));
    assert_eq!(got["result"]["code"], 0, "{got}");
}

/// A company from the application log and a word the owner keeps out of
/// public text both stop the publish, with Python's lines.
#[test]
fn cards_publish_of_named_cards_matches_python() {
    let home = home(
        "inputs-publish-named",
        &[
            PLAIN,
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("sensitive-terms.txt", "zorblatt\n"),
            (
                "jobs/applications.jsonl",
                "{\"company\": \"Quibblefrost Inc.\"}\n",
            ),
        ],
    );
    let named = card().replace(
        "does a synthetic queue widget do?",
        "does Quibblefrost queue for Zorblatt?",
    );
    let why = card().replace(
        "What does a synthetic queue widget do?",
        "Why Frostquibble?",
    );
    let text = format!("cards:\n{named}{why}");
    let file = path(&home, "in/cards.yaml");
    plant(&home, "in/cards.yaml", &text);
    let want = oracle::answer(
        "publish named",
        oracle::start(&home, &["cards", "publish", &file]),
        || published(&home, &file, &Side::Python),
    );
    let got = published(&home, &file, &Side::Native);
    assert_eq!(got, want);
    assert_eq!(got["result"]["code"], 1, "{got}");
}

fn plant(home: &Home, rel: &str, text: &str) {
    let live = home.home.parent().unwrap();
    for root in [live.to_path_buf(), live.with_file_name("snap")] {
        let path = root.join("data").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// A `git` that fails: its error text is the answer, for a folder that is
/// there and one that is not.
#[test]
fn replay_with_a_failing_git_matches_python() {
    let mut home = home(
        "inputs-replay-git",
        &[PLAIN, ("settings.yaml", "timezone: Etc/UTC\n")],
    );
    fake_tools(
        &mut home,
        &[("git", "echo 'fatal: not a git repository' >&2; exit 128")],
    );
    let repo = home.home.display().to_string();
    let gone = format!("{repo}/no-such-folder");
    for repo in [repo, gone] {
        assert_same(
            &home,
            &["learn", "replay", "measure", "--repo", &repo],
            true,
            "learn.replay.measure failing git",
        );
    }
}
