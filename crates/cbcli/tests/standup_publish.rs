//! What a live cycle does with the saved standup. It starts no Python, so its
//! proofs outlive the Python code (#2037).
mod common;

use common::*;

const STARTED_NO_SOURCES: &str = "{\"cursors\": {}, \"cycles\": 4, \"running\": true, \"started_at\": \"2026-11-20T08:00:00Z\"}\n";

/// One file source with no fresh intake.
const SOURCES_YAML: &str = "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  inbox: /nonexistent/synthetic-inbox.json\n";

/// A running feed with these saved standup files beside it.
macro_rules! standup_home {
    ($($file:expr),*) => {
        &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/live/state.json", STARTED_NO_SOURCES),
            ("work/live-sources.yaml", SOURCES_YAML),
            $($file),*
        ]
    };
}

const STANDUP_ROWS: (&str, &str) = (
    "work/standup.json",
    r#"{"rows":[{"title":"Synthetic standup row","status":"In progress"}],"groups":[]}"#,
);

#[test]
fn live_cycle_reports_each_standup_publish_outcome() {
    strict("2026-11-20T09:00:00+00:00");
    let recorded = Setup {
        id: "standup-recorded",
        cli: &[],
        files: standup_home!(STANDUP_ROWS),
    };
    // A folder where the page goes: the publish cannot write it.
    let failed = Setup {
        id: "standup-failed",
        cli: &[],
        files: standup_home!(STANDUP_ROWS, ("out/standup.html/keep", "")),
    };
    let no_rows = Setup {
        id: "standup-no-rows",
        cli: &[],
        files: standup_home!(),
    };
    for (setup, line, published) in [
        (recorded, "standup: 0 rows published (stale)", true),
        (
            failed,
            "standup: failed (StandupError); the cycle goes on",
            false,
        ),
        (no_rows, "standup: skipped, no rows", false),
    ] {
        let id = setup.id;
        let home = prepare_setup(&setup);
        let got = observe(&home, &["work", "live", "cycle"], &Side::Native);
        assert!(got.stdout.contains(line), "{id}: {got:?}");
        let state = std::fs::read_to_string(home.data.join("work/live/state.json")).unwrap();
        let state: serde_json::Value = serde_json::from_str(&state).unwrap();
        if published {
            assert_eq!(state["standup_at"], "2026-11-20T09:00:00+00:00", "{state}");
        } else {
            assert!(state.get("standup_at").is_none(), "{id}: {state}");
        }
    }
}

#[test]
fn live_cycle_publishes_a_matched_row_once_and_then_skips() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "standup-matched",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("settings.yaml", "timezone: Etc/UTC\n"),
            ("work/live/state.json", STARTED_NO_SOURCES),
            (
                "work/standup.json",
                r#"{"rows":[{"title":"Checkout redesign","keys":["SHOP-12"],"aliases":["checkout"],"repos":[],"project":"","status":"In progress"}],"groups":[],"ticket_projects":[]}"#,
            ),
        ],
    });
    // Each observation restores the snapshot, so the fixtures go there.
    let inbox = home._dir.path().join("tickets.json");
    std::fs::write(
        &inbox,
        r#"{"total":1,"tickets":[{"key":"SHOP-12","summary":"SHOP-12 moved to review","created":"2026-11-20T08:55:00Z","actor":"me","kind":"ticket","status":"In Review","url":"https://tickets.example.com/browse/SHOP-12"}]}"#,
    )
    .unwrap();
    std::fs::File::open(&inbox)
        .unwrap()
        .set_times(
            std::fs::FileTimes::new().set_modified(
                std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_795_165_140),
            ),
        )
        .unwrap();
    std::fs::write(
        home._dir.path().join("snap/data/work/live-sources.yaml"),
        format!(
            "sources:\n- name: tickets\n  kind: tickets\n  adapter: file\n  inbox: {}\n",
            inbox.display()
        ),
    )
    .unwrap();
    let args = ["work", "live", "cycle"];
    let published_at = || {
        let state = std::fs::read_to_string(home.data.join("work/live/state.json")).unwrap();
        let state: serde_json::Value = serde_json::from_str(&state).unwrap();
        state["standup_at"].clone()
    };
    let first = observe(&home, &args, &Side::Native);
    assert!(
        first.stdout.contains("standup: 1 rows published (match)"),
        "{first:?}"
    );
    assert_eq!(published_at(), "2026-11-20T09:00:00+00:00", "{first:?}");
    // The second cycle keeps what the first one saved.
    let second = observe_current(&home, &args, &Side::Native);
    assert!(
        second.stdout.contains("standup: skipped, fresh"),
        "{second:?}"
    );
    assert_eq!(published_at(), "2026-11-20T09:00:00+00:00", "{second:?}");
}
