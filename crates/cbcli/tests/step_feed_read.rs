//! `work feed show` and `work feed links` over stored events (#1730),
//! compared with Python, piped and on a terminal.
mod common;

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
