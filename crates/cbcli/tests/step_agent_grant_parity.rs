//! Recorded parity for piped activity and claim JSON under plugin read policy.
mod common;
#[path = "common/oracle.rs"]
mod oracle;
use common::*;
use oracle::{assert_same, compare_live, prepare_setup};

#[test]
fn the_business_grant_controls_piped_agent_and_claim_details() {
    strict("2026-11-20T09:00:00");
    const RESTRICTED: &[&[&str]] = &[&["plugin", "add", "tests/fixtures/plugin-acme"]];
    const GRANTED: &[&[&str]] = &[&["plugin", "add", "tests/fixtures/plugin-1249-business"]];
    for (id, cli, grant) in [
        ("restricted", RESTRICTED, false),
        ("granted", GRANTED, true),
    ] {
        let home = prepare_setup(&Setup {
            id,
            cli,
            files: &[
                (".plaintext", ""),
                ("settings.yaml", "timezone: Etc/UTC\n"),
                (
                    "work/agents/events.jsonl",
                    concat!(
                        r#"{"at":"2026-11-20T08:55:00+00:00","agent":"helper","run":"helper","status":"running","title":"Synthetic résumé title","url":"https://example.com/activity/7","project":""}"#,
                        "\n"
                    ),
                ),
                (
                    "work/sessions.json",
                    r#"{"sessions":[{"id":"sess-1","project":"sample","day":"2026-11-20","started":"2026-11-20T08:00:00+00:00","ended":""}],"claims":[{"resource":"file:synthetic-claim.md","session":"sess-1","at":"2026-11-20T08:55:00+00:00","until":"2026-11-20T09:25:00+00:00"}]}"#,
                ),
            ],
        });
        let (activity, _) = compare_live(
            &home,
            &["work", "agent", "show", "--json"],
            true,
            "piped agent activity",
        );
        assert_eq!(activity.code, Some(0));
        let activity: serde_json::Value = serde_json::from_str(&activity.stdout).unwrap();
        let run = &activity["runs"][0];
        assert_eq!(run["agent"], "helper");
        assert_eq!(run.get("title").is_some(), grant, "{id}");
        assert_eq!(run.get("url").is_some(), grant, "{id}");
        if grant {
            assert_eq!(run["title"], "Synthetic résumé title");
            assert_eq!(run["url"], "https://example.com/activity/7");
        }

        let (claims, _) = compare_live(
            &home,
            &["work", "claim", "list", "--json"],
            true,
            "piped claims",
        );
        assert_eq!(claims.code, Some(0));
        assert!(claims.stdout.contains("sess-1"));
        assert_eq!(claims.stdout.contains("file:synthetic-claim.md"), grant);
    }
}

#[test]
fn a_unicode_agent_event_title_is_saved_as_python_saves_it() {
    strict("2026-11-20T09:00:00");
    let home = prepare_setup(&Setup {
        id: "unicode-activity-event",
        cli: &[],
        files: &[(".plaintext", ""), ("settings.yaml", "timezone: Etc/UTC\n")],
    });
    assert_same(
        &home,
        &[
            "work",
            "agent",
            "event",
            "helper",
            "Synthetic résumé review",
        ],
        true,
        "agent event title",
    );
}
