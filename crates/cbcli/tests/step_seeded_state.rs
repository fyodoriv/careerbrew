//! Saved files that the app itself writes, with Python's answers recorded
//! (#2166): a queue with `Z` stamps and a saved standup.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
#[path = "common/seed.rs"]
pub mod seed;

use common::*;
use oracle::{assert_same, require_refusal};
use seed::prepare_setup;

const NOW: &str = "2026-11-20T09:00:00";

/// A case file that the test builds: `Setup` takes only static text.
fn text(value: String) -> &'static str {
    value.leak()
}

/// A home with plain settings and one saved file.
fn home(id: &'static str, name: &'static str, content: &'static str) -> Home {
    let files = vec![
        (".plaintext", ""),
        ("settings.yaml", SETTINGS),
        (name, content),
    ];
    prepare_setup(&Setup {
        id,
        cli: &[],
        files: files.leak(),
    })
}

/// The rows as `notify check` writes them: `at` is copied from the feed
/// event, so a UTC event keeps its `Z`.
const QUEUE: &str = r#"{"items":[
{"acted_at":"","at":"2026-11-20T12:30:00Z","count":1,"created_at":"2026-11-20T09:00:00+00:00","headline":"Slack: a direct message asks you","id":"n-0000000001","item":"","key":"feed:slack:D1","kind":"dm","next":"reply in Slack","pending_refs":["slack:D1:1"],"popup":"off","priority":4,"priority_why":"4 for a direct message","refs":["slack:D1:1"],"resolved":"","snooze_until":"","source":"slack","status":"new","sub":"dm","updated_at":"2026-11-20T09:00:00+00:00","why":"it was sent to you directly"},
{"acted_at":"","at":"2026-11-20T08:00:00-04:00","count":2,"created_at":"2026-11-20T09:00:00+00:00","headline":"PagerDuty: a page is assigned to you","id":"n-0000000002","item":"","key":"feed:pagerduty:P1","kind":"page","next":"acknowledge it","pending_refs":["pagerduty:P1"],"popup":"off","priority":4,"priority_why":"4 for a page","refs":["pagerduty:P1"],"resolved":"","snooze_until":"","source":"pagerduty","status":"new","sub":"page","updated_at":"2026-11-20T09:00:00+00:00","why":"an incident on you is open"}
],"popups":[{"at":"2026-11-20T08:00:00Z","id":"p-1","items":[],"launch_state":"shown"}]}"#;

const SETTINGS: &str = "timezone: Etc/UTC\nnotify_events: true\nnotify_min_priority: 3\n";

const STANDUP: &str = r#"{"groups":[],"rows":[{"aliases":[],"keys":[],"mine":false,"owner":"me","project":"","repos":[],"status":"In progress","title":"Rollout plan","url":""}],"saved_at":"2026-11-20T08:30:00+00:00","ticket_projects":[]}"#;

#[test]
fn a_queue_with_utc_stamps_matches_python() {
    strict(NOW);
    tools_without_popups();
    for (id, queue) in [
        ("queue-z", QUEUE),
        (
            "queue-z-fraction",
            text(QUEUE.replace("12:30:00Z", "12:30:00.250Z")),
        ),
    ] {
        let queued = home(id, "day/notifications.json", queue);
        for args in [
            &["notify", "list"][..],
            &["notify", "list", "--all", "--show"],
            &["notify", "check"],
            &["notify", "list", "--all"],
            &["notify", "act", "n-0000000001", "read"],
        ] {
            assert_same(&queued, args, true, id);
        }
    }
}

#[test]
fn a_stamp_with_an_offset_and_z_hands_over() {
    strict(NOW);
    let queue = text(QUEUE.replace("12:30:00Z", "12:30:00+00:00Z"));
    let two = home("queue-two-zones", "day/notifications.json", queue);
    require_refusal(&two, &["notify", "list"], "an offset and a Z");
}

#[test]
fn live_status_with_a_saved_standup_matches_python() {
    strict(NOW);
    let old = text(STANDUP.replace("2026-11-20T08:30", "2026-11-10T08:30"));
    let never = text(STANDUP.replace(r#""saved_at":"2026-11-20T08:30:00+00:00","#, ""));
    let utc = text(STANDUP.replace("08:30:00+00:00", "08:30:00Z"));
    for (id, standup) in [
        ("standup-fresh", STANDUP),
        ("standup-z", utc),
        ("standup-old", old),
        ("standup-undated", never),
    ] {
        let saved = home(id, "work/standup.json", standup);
        for args in [
            &["work", "live", "status"][..],
            &["work", "live", "status", "--json"],
        ] {
            assert_same(&saved, args, true, id);
        }
    }
}
