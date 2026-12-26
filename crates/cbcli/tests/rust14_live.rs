//! rust-14 live cycles that stay compared with a running Python (#2247).
//!
//! Each case reads an inbox file in its temporary folder. The saved source
//! identity is a digest of that path, so no recording can match a replay.
mod common;

use common::*;

const STARTED_NO_SOURCES: &str = "{\"cursors\": {}, \"cycles\": 4, \"running\": true, \"started_at\": \"2026-11-20T08:00:00Z\"}\n";

#[test]
fn configured_live_cycle_saves_python_fractional_timestamps() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "cycle-fractional-clock",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/live/state.json", STARTED_NO_SOURCES),
        ],
    });
    let reply = home._dir.path().join("reply.json");
    std::fs::write(&reply, r#"{"messages":[]}"#).unwrap();
    let acquired_at = chrono::DateTime::parse_from_rfc3339("2026-11-20T08:59:00+00:00").unwrap();
    std::fs::File::open(&reply)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(
            std::time::UNIX_EPOCH + std::time::Duration::from_secs(acquired_at.timestamp() as u64),
        ))
        .unwrap();
    std::fs::write(
        home._dir.path().join("snap/data/work/live-sources.yaml"),
        format!(
            "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  required: true\n  inbox: {}\n",
            reply.display(),
        ),
    )
    .unwrap();
    let clock = "2026-11-20T09:00:00.125000+00:00";
    with_env(&mut home, "CAREERBREW_NOW", clock);
    let args = ["work", "live", "cycle"];
    let run = |side| {
        let output = observe(&home, &args, &side);
        let saved = |path| {
            let text = std::fs::read_to_string(home.data.join(path)).unwrap();
            serde_json::from_str::<serde_json::Value>(&text).unwrap()
        };
        (
            output,
            saved("work/live/cycles.jsonl"),
            saved("work/live/state.json"),
        )
    };
    let (python, python_cycle, python_state) = run(Side::Python);
    let (native, native_cycle, native_state) = run(Side::Native);
    assert_eq!(python.code, Some(0), "{python:?}");
    assert_eq!(native.code, python.code);
    assert_eq!(native.stdout, python.stdout);
    assert_eq!(native.events, python.events);
    assert_eq!(native_cycle, python_cycle);
    assert_eq!(native_state, python_state);
    assert_eq!(native_cycle["sources"]["chat"]["health"], "healthy");
    assert_eq!(native_cycle["at"], clock);
    assert_eq!(native_state["last"]["at"], clock);
}

#[test]
fn live_cycle_reuses_the_python_inbox_fingerprint() {
    strict("2026-11-20T09:00:00+00:00");
    let home = prepare_setup(&Setup {
        id: "live-cycle-python-fingerprint",
        cli: &[],
        files: &[
            (".plaintext", ""),
            ("work/live/state.json", STARTED_NO_SOURCES),
        ],
    });
    let inbox = home._dir.path().join("reply.json");
    std::fs::write(&inbox, r#"{"messages":[]}"#).unwrap();
    std::fs::write(
        home._dir.path().join("snap/data/work/live-sources.yaml"),
        format!(
            "sources:\n- name: chat\n  kind: chat\n  adapter: file\n  inbox: {}\n",
            inbox.display()
        ),
    )
    .unwrap();
    let args = ["work", "live", "cycle"];
    let first = observe(&home, &args, &Side::Python);
    assert_eq!(first.code, Some(0), "{first:?}");
    assert!(first.stdout.contains("0 item(s), 0 new"));
    let second = observe_current(&home, &args, &Side::Native);
    assert_eq!(second.code, Some(0), "{second:?}");
    assert!(second.stdout.contains("no new intake"), "{second:?}");
    assert!(second.stdout.contains("unchanged"), "{second:?}");
}

#[test]
fn live_cycle_opens_public_links_and_reports_private_links_like_python() {
    strict("2026-11-20T09:00:00+00:00");
    let mut home = prepare_setup(&Setup {
        id: "live-open-links",
        cli: &[],
        files: &[
            (".plaintext", ""),
            (
                "settings.yaml",
                "timezone: Etc/UTC\nlive_open_links: true\n",
            ),
            ("work/live/state.json", STARTED_NO_SOURCES),
            (
                "work/feed-rules.yaml",
                "rules: [{name: synthetic, when: {source: chat}, triage: fyi}]\n",
            ),
        ],
    });
    let reply = home._dir.path().join("reply.json");
    std::fs::write(
        &reply,
        r#"[{"id":"link-demo","at":"2026-11-20T08:50:00Z","title":"Synthetic links","source":"chat","kind":"message","text":"Read https://1.1.1.1/budget and http://127.0.0.1/status"}]"#,
    )
    .unwrap();
    std::fs::File::open(&reply)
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
            "sources: [{{name: chat, kind: chat, adapter: file, inbox: {}}}]\n",
            reply.display()
        ),
    )
    .unwrap();
    let fixtures = home._dir.path().join("http-fixtures");
    std::fs::create_dir_all(fixtures.join("1.1.1.1")).unwrap();
    std::fs::write(
        fixtures.join("1.1.1.1/budget.html"),
        "<html><head><title>Synthetic budget</title></head><body><p>Launch is due next month.</p></body></html>",
    )
    .unwrap();
    with_env(
        &mut home,
        "CAREERBREW_HTTP_FIXTURES",
        fixtures.to_str().unwrap(),
    );
    let args = ["work", "live", "cycle"];
    assert_same_tty(&home, &args, "recorded public and private links");
    let saved = std::fs::read_to_string(home.data.join("work/feed/events.jsonl")).unwrap();
    assert!(saved.contains("Synthetic budget"));
    assert!(saved.contains("private or local address"));
}
