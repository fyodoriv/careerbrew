//! `work feed show` and `work feed links` over stored events (#1730),
//! compared with Python, piped and on a terminal.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/terminal.rs"]
mod terminal;

use oracle::{assert_same, prepare_setup};
use terminal::assert_same_tty;

use common::*;

const EVENTS: &str = concat!(
    r#"{"id":"ev-1","at":"2026-11-17T10:00:00+00:00","source":"slack","kind":"message","actor":"other","title":"Synthetic ask – café","triage":"act","links":["https://example.com/a","https://example.com/b"],"team":["Synthetic Lead"]}"#,
    "\n",
    r#"{"id":"ev-2","at":"2026-11-18T10:00:00+00:00","source":"outlook","kind":"mail","actor":"other","title":"Synthetic notice","triage":"fyi","evidence":true,"links":["https://example.com/c"],"research":[{"url":"https://example.com/c","opened":true,"summary":"read"}]}"#,
    "\n",
    r#"{"id":"ev-3","at":"2026-11-19T10:00:00+00:00","source":"slack","kind":"message","actor":"other","title":"Synthetic reviewed","triage":"fyi","agent_analysis":{"summary":"Synthetic follow-up","project":"synth","needs_user":true}}"#,
    "\n",
    r#"{"id":"ev-4","at":"2026-11-19T11:00:00+00:00","source":"pagerduty","kind":"page","actor":"bot","title":"Synthetic closed","triage":"act","agent_analysis":{"summary":"Synthetic no action","project":"","needs_user":false}}"#,
    "\n",
    r#"{"id":"ev-5","at":"2026-11-19T12:00:00+00:00","source":"slack","kind":"message","actor":"other","title":"Synthetic private","triage":"act","personal":true,"links":["https://example.com/p"]}"#,
    "\n",
);

fn assert_shown(home: &Home, text: &str, label: &str) {
    let seen = observe(home, &["work", "feed", "show"], &Side::Native);
    assert_eq!(seen.code, Some(0), "{label}: {}", seen.stdout);
    assert!(seen.stdout.contains(text), "{label}: {}", seen.stdout);
}

const FORMS: &[&[&str]] = &[
    &["work", "feed", "show"],
    &["work", "feed", "show", "--show"],
    &["work", "feed", "show", "--show", "--open"],
    &[
        "work",
        "feed",
        "show",
        "--show",
        "--triage",
        "fyi",
        "--personal",
    ],
    &[
        "work", "feed", "show", "--show", "--source", "slack", "--top", "1",
    ],
    &["work", "feed", "links"],
    &["work", "feed", "links", "--pending", "--top", "1"],
];

#[test]
fn feed_show_and_links_with_events_match_python() {
    strict("2026-11-20T15:00:00");
    for (id, files) in [
        (
            "feed-read",
            &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\n"),
                ("work/feed/events.jsonl", EVENTS),
            ][..],
        ),
        (
            "feed-read-terms",
            &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\n"),
                ("profile.yaml", "sensitive: [notice, slack]\n"),
                ("work/feed/events.jsonl", EVENTS),
            ][..],
        ),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli: &[],
            files,
        });
        for args in FORMS {
            assert_same(&home, args, true, id);
            assert_same_tty(&home, args, id);
        }
    }
}

/// An ask on a tracker ticket outside the configured prefixes, and a later
/// reply of mine on the same ticket.
const TRACKER_EVENTS: &str = concat!(
    r#"{"id":"ev-1","at":"2026-11-17T10:00:00+00:00","source":"slack","kind":"message","actor":"other","title":"Synthetic ask","triage":"act","url":"https://tracker.example.com/browse/OTHER-5"}"#,
    "\n",
    r#"{"id":"ev-2","at":"2026-11-18T10:00:00+00:00","source":"jira","kind":"comment","actor":"me","title":"Synthetic reply","triage":"mine","url":"https://tracker.example.com/browse/OTHER-5"}"#,
    "\n",
);

#[test]
fn a_reply_on_a_tracker_link_outside_the_prefixes_closes_the_ask() {
    strict("2026-11-20T15:00:00");
    let home = prepare_setup(&Setup {
        id: "feed-read-tracker",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nproject_priority:\n- synth=PROJ-*\n",
            ),
            ("work/feed/events.jsonl", TRACKER_EVENTS),
        ],
    });
    assert_same(&home, &["work", "feed", "show"], true, "counts");
    assert_same_tty(&home, &["work", "feed", "show", "--show", "--open"], "open");
}

#[test]
fn feed_links_with_top_zero_stays_with_python_and_writes_nothing() {
    strict("2026-11-20T15:00:00");
    let home = prepare_setup(&Setup {
        id: "feed-read-top",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/feed/events.jsonl", EVENTS),
        ],
    });
    restore(&home);
    let mut before = Vec::new();
    walk(&home.data, &home.data, &mut before);
    before.sort();
    let args = ["work", "feed", "links", "--top", "0"];
    let got = observe(&home, &args, &Side::Native);
    assert_eq!(got.code, Some(64));
    assert!(got.stdout.is_empty() && got.events.is_empty());
    assert_eq!(got.files, before);
}

#[test]
fn feed_show_reads_plugin_work_hours_unlike_python() {
    strict("2026-11-20T15:00:00");
    let home = prepare_setup(&Setup {
        id: "feed-read-plugin",
        cli: &[],
        files: &[
            (
                "plugins.lock.json",
                r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
            ),
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults: {feed_ask_overdue_hours: 1}\n",
            ),
            ("plugins/example-plugin/teams.yaml", "team-a: {}\n"),
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/feed/events.jsonl", EVENTS),
        ],
    });
    // An intentional difference from Python (#3072): the feed is shown.
    assert_shown(&home, "over 1 work hours", "plugin hours");
}

#[test]
fn feed_show_reads_a_saved_team_work_start_unlike_python() {
    strict("2026-11-20T15:00:00");
    let home = prepare_setup(&Setup {
        id: "feed-read-team",
        cli: &[],
        files: &[
            (
                "plugins.lock.json",
                r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
            ),
            (
                "plugins/example-plugin/careerbrew-plugin.yaml",
                "name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\n",
            ),
            (
                "plugins/example-plugin/teams.yaml",
                "team-a: {work_start: '07:00'}\n",
            ),
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nselected_team: team-a\n",
            ),
            ("work/feed/events.jsonl", EVENTS),
        ],
    });
    // An intentional difference from Python (#3072): the feed is shown.
    assert_shown(&home, "work feed: 5 event(s)", "team work start");
}

#[test]
fn feed_show_with_an_unreadable_zone_stays_with_python() {
    strict("2026-11-20T15:00:00");
    let home = prepare_setup(&Setup {
        id: "feed-read-zone",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Europe/Pariss\n"),
            ("work/feed/events.jsonl", EVENTS),
        ],
    });
    assert_refused(&home, &["work", "feed", "show"], "unreadable zone");
}
