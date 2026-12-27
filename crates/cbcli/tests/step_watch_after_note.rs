//! `day watch once` in the first cycle after a `work note` in a new home
//! (#2509): Python's answer, recorded on Linux. The note fills
//! `work/evidence.jsonl`, so the cycle is a work turn.
mod common;
#[allow(dead_code)]
#[path = "common/oracle.rs"]
mod oracle;
#[allow(dead_code)]
#[path = "common/refresh.rs"]
mod refresh;

use common::*;
use refresh::*;

const NOW: &str = "2026-10-19T09:00:00";
const ONCE: &[&str] = &["day", "watch", "once"];
/// The commands of the report, before the cycle that handed over.
const BEFORE: &[&[&str]] = &[
    &["init"],
    ONCE,
    &["work", "note", "a synthetic note", "--tags", "delivery"],
];

#[test]
fn the_first_cycle_after_a_work_note_needs_no_python() {
    strict(NOW);
    let mut h = home(
        Setup {
            id: "watch-after-note",
            cli: BEFORE,
            files: &[(".plaintext", "")],
        },
        false,
    );
    // The pinned Python runs from another checkout than the built program.
    native_checkout(&mut h);
    let start = oracle::start_with(&h, ONCE, |name, text| {
        if !matches!(name, "day/watch.json" | "day/cursors.json") {
            return text;
        }
        let mut value = serde_json::from_str(&text).unwrap();
        mask_json(&mut value);
        value.to_string()
    });
    let want = oracle::answer(
        "after-note/once",
        serde_json::json!([start]),
        || serde_json::json!({"python": oracle::result(&run(&h, ONCE, &Side::Python, false))}),
    );
    assert_eq!(want["python"]["code"], 0, "{want}");
    let direct = run(&h, ONCE, &Side::Native, false);
    assert_eq!(oracle::result(&direct), want["python"], "{ONCE:?}");
}

/// A turn beside a Slack connector pulls the work feed before it collects
/// evidence, so its asks and mentions reach the feed file. One connector
/// keeps the event order fixed: several are read in parallel.
#[test]
fn a_turn_beside_a_feed_connector_pulls_the_feed() {
    const AT: &str = "2026-10-21T16:00:00";
    strict(AT);
    let mut h = home(
        Setup {
            id: "watch-feed-connector",
            cli: &[&["init"]],
            files: &[
                (".plaintext", ""),
                (
                    "work/connectors.yaml",
                    "connectors:\n- {name: slack, kind: slack, token: 'env:CB_FEED_TEST'}\n",
                ),
            ],
        },
        false,
    );
    native_checkout(&mut h);
    let replies = h._dir.path().join("http-fixtures");
    copy_tree(&repo().join("tests/fixtures/http/feed"), &replies);
    h.oracle_inputs.push(replies.clone());
    with_env(
        &mut h,
        "CAREERBREW_HTTP_FIXTURES",
        replies.to_str().unwrap(),
    );
    with_env(&mut h, "CB_FEED_TEST", "synthetic");
    same(&h, ONCE, false, "watch feed connector");
    let feed = std::fs::read_to_string(h.data.join("work/feed/events.jsonl")).unwrap();
    assert!(feed.contains("Mention from sam in #eng-billing"), "{feed}");
}
