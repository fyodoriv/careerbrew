//! Native live-feed source health and intake (#408, #2088 Part A).
//! These tests use synthetic fixtures.

use careerbrew_live::{cli, live};
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

const NOW: &str = "2026-11-05T12:00:00+00:00";
const QUIET: &str = r#"{"tickets": []}"#;
/// The clock and the data root are process environment, so one test runs at a
/// time.
static ENV: Mutex<()> = Mutex::new(());

struct Home {
    _dir: tempfile::TempDir,
    _lock: MutexGuard<'static, ()>,
    base: PathBuf,
    root: PathBuf,
    inbox: PathBuf,
}

fn at(time: &str) {
    std::env::set_var("CAREERBREW_NOW", time);
}

fn home() -> Home {
    let lock = ENV.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().canonicalize().unwrap();
    let root = base.join("data");
    for path in [&root, &base.join("home")] {
        fs::create_dir_all(path).unwrap();
    }
    fs::write(root.join(".plaintext"), "").unwrap();
    std::env::set_var("HOME", base.join("home"));
    std::env::set_var(
        "CAREERBREW_HOME",
        careerbrew_vault::test_home::marked(&root),
    );
    std::env::set_var("CAREERBREW_KEY_FILE", base.join("backup.key"));
    std::env::set_var("CAREERBREW_EVENTS", "off");
    std::env::set_var("CAREERBREW_NOTIFY", "off");
    std::env::set_var("CB_TEST_TOKEN", "synthetic");
    std::env::remove_var("CAREERBREW_HTTP_FIXTURES");
    at(NOW);
    let inbox = base.join("inbox.json");
    Home {
        _dir: dir,
        _lock: lock,
        base,
        root,
        inbox,
    }
}

fn tickets(h: &Home) -> Value {
    json!({"name": "tickets", "kind": "tickets", "required": true, "inbox": h.inbox})
}

/// One inbox file with this text, dated at this time.
fn write(path: &PathBuf, text: &str, time: &str) {
    fs::write(path, text).unwrap();
    let stamp = careerbrew_live::parse_time(time).unwrap().timestamp();
    let file = fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(stamp as u64))
        .unwrap();
}

fn save(h: &Home, sources: &[Value]) {
    live::save_sources(&h.root, &json!({ "sources": sources }).to_string()).unwrap();
}

/// A home whose required file source holds a quiet reply.
fn source() -> Home {
    let h = home();
    write(&h.inbox, QUIET, NOW);
    let sources = json!({ "sources": [tickets(&h)] }).to_string();
    live::start(&h.root, &sources).unwrap();
    h
}

fn cycle(h: &Home) -> Value {
    live::cycle(&h.root, true).unwrap()
}

fn row(h: &Home) -> Value {
    cycle(h)["sources"]["tickets"].clone()
}

fn state(h: &Home) -> Value {
    live::state(&h.root).unwrap()
}

#[test]
fn a_fresh_reply_validates_and_an_unchanged_one_is_no_failure() {
    let h = source();
    let first = cycle(&h);
    let got = &first["sources"]["tickets"];
    assert_eq!(first["status"], "ok", "{first}");
    assert_eq!(got["health"], "healthy");
    assert_eq!(
        (&got["pulled"], &got["stored"], &got["unchanged"]),
        (&json!(true), &json!(true), &json!(false))
    );
    let before = state(&h);
    let second = cycle(&h);
    assert_eq!(second["status"], "ok", "{second}");
    assert_eq!(second["sources"]["tickets"]["pulled"], false);
    assert_eq!(second["sources"]["tickets"]["stored"], false);
    let after = state(&h);
    for key in ["seen", "cursors", "followed"] {
        assert_eq!(after[key], before[key], "{key}");
    }
}

#[test]
fn the_deadline_is_inclusive_and_a_poll_never_renews_it() {
    let h = source();
    cycle(&h);
    at("2026-11-05T12:15:00+00:00");
    let rec = cycle(&h);
    let got = &rec["sources"]["tickets"];
    assert_eq!(rec["status"], "ok", "{rec}");
    assert_eq!(got["age_seconds"].as_f64(), Some(900.0));
    assert_eq!(
        (&got["unchanged"], &got["acquired_at"]),
        (&json!(true), &json!(NOW))
    );
    at("2026-11-05T12:15:01+00:00");
    let rec = cycle(&h);
    assert_eq!(rec["status"], "failed", "{rec}");
    assert_eq!(rec["not_stored"], json!(["tickets"]));
    assert_eq!(rec["sources"]["tickets"]["health"], "stale");
    assert_eq!(rec["sources"]["tickets"]["stored"], false);
    at("2026-11-05T12:16:00+00:00");
    assert_eq!(row(&h)["age_seconds"].as_f64(), Some(960.0));
}

#[test]
fn each_supported_quiet_reply_stays_healthy() {
    for text in [QUIET, "[]", r#"{"messages": []}"#, r#"{"events": []}"#] {
        let h = source();
        write(&h.inbox, text, NOW);
        assert_eq!(row(&h)["items"], 0, "{text}");
        let got = row(&h);
        assert_eq!(got["health"], "healthy", "{text}: {got}");
        assert_eq!(
            (&got["unchanged"], &got["stored"]),
            (&json!(true), &json!(false))
        );
    }
}

#[test]
fn a_duplicate_pull_renews_without_repeating_a_follow_up() {
    let h = source();
    let event =
        r#"[{"id":"safe1","at":"2026-11-05T10:00:00Z","title":"synthetic action","actor":"me"}]"#;
    write(&h.inbox, event, NOW);
    cycle(&h);
    let before = state(&h);
    let later = "2026-11-05T12:14:00+00:00";
    at(later);
    write(&h.inbox, event, later);
    let got = row(&h);
    assert_eq!(
        (&got["pulled"], &got["stored"]),
        (&json!(true), &json!(true))
    );
    assert_eq!((&got["new"], &got["updated"]), (&json!(0), &json!(0)));
    assert_eq!(got["health"], "healthy");
    assert_eq!(got["age_seconds"].as_f64(), Some(0.0));
    assert_eq!(state(&h)["followed"], before["followed"]);
    at("2026-11-05T12:28:00+00:00");
    assert_eq!(cycle(&h)["status"], "ok");
}

#[test]
fn old_input_is_read_but_never_certifies_freshness() {
    let old = "2026-11-05T11:00:00+00:00";
    let h = source();
    cycle(&h);
    write(
        &h.inbox,
        r#"[{"id":"old","at":"2026-11-04T10:00:00Z","title":"old action"}]"#,
        old,
    );
    let got = row(&h);
    assert_eq!((&got["new"], &got["stored"]), (&json!(1), &json!(true)));
    assert_eq!(got["health"], "stale");
    let status = live::status(&h.root).unwrap();
    assert_eq!(status["last"]["not_stored"], json!(["tickets"]));

    drop(h);
    let h = source();
    write(&h.inbox, QUIET, old);
    assert_eq!(row(&h)["health"], "stale");
}

#[test]
fn a_current_input_failure_overrides_a_good_receipt() {
    for failure in ["missing", "unreadable"] {
        let h = source();
        cycle(&h);
        if failure == "missing" {
            fs::remove_file(&h.inbox).unwrap();
        } else {
            let mode = std::os::unix::fs::PermissionsExt::from_mode(0o0);
            fs::set_permissions(&h.inbox, mode).unwrap();
        }
        let rec = cycle(&h);
        assert_eq!(rec["status"], "failed", "{failure}: {rec}");
        assert_eq!(rec["not_stored"], json!(["tickets"]));
        assert_eq!(rec["sources"]["tickets"]["stored"], false);
    }
}

#[test]
fn unusable_current_input_overrides_a_good_receipt() {
    let kept_time = [
        "not JSON",
        "",
        "{}",
        r#""scalar""#,
        r#"{"tickets":[{"bad":true}]}"#,
        r#"[{"id":"partial"}]"#,
        "{\"tickets\":[]}\nbad",
        r#"[{"type":"text","text":"broken"}]"#,
        r#"{"ok":false,"messages":[]}"#,
        r#"{"isError":true,"tickets":[]}"#,
    ];
    for text in kept_time {
        let h = source();
        cycle(&h);
        write(&h.inbox, text, NOW);
        let got = row(&h);
        assert_eq!(got["health"], "error", "{text}: {got}");
        assert_eq!(got["stored"], false, "{text}");
    }
}

#[test]
fn a_clock_that_runs_back_or_ahead_is_unknown() {
    for (clock, health) in [
        ("2026-11-05T11:59:59+00:00", "unknown"),
        ("2026-11-05T08:00:00-04:00", "healthy"),
    ] {
        let h = source();
        cycle(&h);
        at(clock);
        let got = row(&h);
        assert_eq!(got["health"], health, "{clock}: {got}");
        assert_eq!(got["stored"], false);
    }

    let h = source();
    cycle(&h);
    at("2026-11-05T12:16:00+00:00");
    assert_eq!(cycle(&h)["status"], "failed");
    at("2026-11-05T12:14:00+00:00");
    assert_eq!(row(&h)["health"], "unknown");

    drop(h);
    let h = source();
    write(&h.inbox, QUIET, "2026-11-05T12:01:00+00:00");
    assert_eq!(row(&h)["health"], "unknown");
    let again = row(&h);
    assert_eq!(again["health"], "unknown");
    assert_eq!(
        (&again["unchanged"], &again["stored"], &again["pulled"]),
        (&json!(true), &json!(false), &json!(false))
    );

    drop(h);
    let h = source();
    at("2026-11-05T12:00:00.500000+00:00");
    cycle(&h);
    at("2026-11-05T12:00:00.250000+00:00");
    assert_eq!(row(&h)["health"], "unknown", "sub-second high water");

    drop(h);
    let h = source();
    cycle(&h);
    let mut saved = state(&h);
    saved["checked_at"] = json!("invalid");
    live::save_state(&h.root, &saved).unwrap();
    assert_eq!(row(&h)["health"], "unknown");
}

#[test]
fn a_changed_setting_needs_a_current_validation() {
    for change in [
        json!({"kind": "code"}),
        json!({"pull": {"channels": ["synthetic"]}}),
        json!({"max_age_minutes": 1}),
    ] {
        let h = source();
        cycle(&h);
        let mut config = tickets(&h);
        for (key, value) in change.as_object().unwrap() {
            config[key] = value.clone();
        }
        save(&h, &[config]);
        let got = row(&h);
        assert_eq!(
            (&got["pulled"], &got["stored"], &got["unchanged"]),
            (&json!(true), &json!(true), &json!(false)),
            "{change}: {got}"
        );
    }
    let h = source();
    cycle(&h);
    careerbrew_live::set_setting_text(&h.root, "live_source_max_age_minutes", "30").unwrap();
    let got = row(&h);
    assert_eq!(
        (&got["pulled"], &got["unchanged"]),
        (&json!(true), &json!(false))
    );
}

#[test]
fn an_optional_problem_does_not_fail_the_required_coverage() {
    for failure in ["missing", "stale", "malformed"] {
        let h = source();
        let optional = h.base.join("optional.json");
        if failure != "missing" {
            let text = if failure == "malformed" { "bad" } else { "[]" };
            write(&optional, text, "2026-11-05T11:00:00+00:00");
        }
        let chat = json!({"name": "optional", "kind": "chat", "inbox": optional});
        save(&h, &[tickets(&h), chat]);
        let rec = cycle(&h);
        assert_eq!(rec["status"], "ok", "{failure}: {rec}");
        assert_eq!(rec["not_stored"], json!([]));
        assert_eq!(rec["degraded"], json!(["optional"]));
    }
}

#[test]
fn an_invalid_age_limit_saves_nothing_and_a_valid_one_applies() {
    let h = source();
    let before = live::sources(&h.root).unwrap();
    for limit in [
        "true", "false", "1.5", "'15'", "0", "-1", "10081", ".nan", ".inf", "null",
    ] {
        let text = format!(
            "sources:\n- {{name: bad, kind: chat, inbox: synthetic, max_age_minutes: {limit}}}\n"
        );
        let error = live::save_sources(&h.root, &text).unwrap_err();
        assert!(
            error.message.contains("max_age_minutes"),
            "{limit}: {}",
            error.message
        );
        assert_eq!(live::sources(&h.root).unwrap(), before, "{limit}");
    }
    assert_eq!(row(&h)["max_age_minutes"], 15);
    for limit in [1, 10080] {
        let h2 = &h;
        let saved = careerbrew_live::set_setting_text(
            &h2.root,
            "live_source_max_age_minutes",
            &limit.to_string(),
        )
        .unwrap();
        assert_eq!(saved, limit);
        assert_eq!(row(h2)["max_age_minutes"], limit);
        let mut own = tickets(h2);
        own["max_age_minutes"] = json!(15);
        save(h2, &[own]);
        assert_eq!(row(h2)["max_age_minutes"], 15);
        save(h2, &[tickets(h2)]);
    }
}

#[test]
fn the_cycle_text_explains_unchanged_and_expired() {
    let h = source();
    cycle(&h);
    let shown = |h: &Home| {
        let rec = cycle(h);
        cli::cycle_output(&rec, &live::sources(&h.root).unwrap())
    };
    let (code, out) = shown(&h);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("healthy; unchanged"), "{out}");
    at("2026-11-05T12:16:00+00:00");
    let (code, out) = shown(&h);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("stale; unchanged"), "{out}");
    assert!(out.contains("required source is not healthy"), "{out}");
}

/// A local pager service. The first request runs `during`, then every request
/// answers with no incidents.
fn pager(h: &Home, during: impl FnOnce() + Send + 'static) -> Value {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let api = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let ran = Arc::new(AtomicBool::new(false));
    let mut during = Some(during);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut stream = stream;
            let mut buffer = [0; 4096];
            let _ = stream.read(&mut buffer);
            if !ran.swap(true, Ordering::SeqCst) {
                during.take().expect("once")();
            }
            let body = r#"{"user":{"id":"U1","email":"a@example.test"},"incidents":[],"log_entries":[],"oncalls":[],"more":false}"#;
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let file =
        json!({"connectors": [{"kind": "pagerduty", "token": "env:CB_TEST_TOKEN", "api": api}]});
    fs::create_dir_all(h.root.join("work")).unwrap();
    fs::write(h.root.join("work/connectors.yaml"), file.to_string()).unwrap();
    json!({"name": "pages", "kind": "paging", "required": true, "adapter": "connector", "connector": "pagerduty"})
}

/// Run a cycle whose standup step moves the clock.
fn cycle_then(h: &Home, clock: &'static str) -> Value {
    live::cycle_with_publish(&h.root, true, &live::Provider, |_, _| {
        at(clock);
        json!({"status": "skipped", "reason": "no rows"})
    })
    .unwrap()
}

#[test]
fn a_reply_saved_during_an_earlier_connector_is_fresh() {
    let h = source();
    let inbox = h.inbox.clone();
    let pages = pager(&h, move || {
        at("2026-11-05T12:02:00+00:00");
        write(&inbox, QUIET, "2026-11-05T12:01:00+00:00");
    });
    save(&h, &[pages, tickets(&h)]);
    let rec = cycle(&h);
    assert_eq!(rec["status"], "ok", "{}", rec["sources"]);
    let got = &rec["sources"]["tickets"];
    assert_eq!(got["health"], "healthy");
    assert_eq!(got["age_seconds"].as_f64(), Some(60.0));
    assert_eq!(got["validated_at"], "2026-11-05T12:02:00+00:00");
    assert_eq!(got["checked_at"], "2026-11-05T12:02:00+00:00");
    let again = row(&h);
    assert_eq!(again["health"], "healthy");
    assert_eq!(
        (&again["unchanged"], &again["pulled"], &again["stored"]),
        (&json!(true), &json!(false), &json!(false))
    );
    assert_eq!(again["acquired_at"], "2026-11-05T12:01:00+00:00");
}

#[test]
fn a_source_that_expires_before_completion_is_stale() {
    for delayed in ["later-connector", "standup"] {
        let h = source();
        let pages = pager(&h, move || {
            if delayed == "later-connector" {
                at("2026-11-05T12:16:00+00:00");
            }
        });
        save(&h, &[tickets(&h), pages]);
        let rec = if delayed == "standup" {
            cycle_then(&h, "2026-11-05T12:16:00+00:00")
        } else {
            cycle(&h)
        };
        assert_eq!(rec["status"], "failed", "{delayed}: {rec}");
        let missed = rec["not_stored"].as_array().unwrap();
        assert!(missed.contains(&json!("tickets")), "{delayed}: {rec}");
        let got = &rec["sources"]["tickets"];
        assert_eq!(got["health"], "stale", "{delayed}: {got}");
        assert_eq!(got["age_seconds"].as_f64(), Some(960.0));
        assert_eq!(
            (&got["acquired_at"], &got["validated_at"]),
            (&json!(NOW), &json!(NOW))
        );
        assert_eq!(got["checked_at"], "2026-11-05T12:16:00+00:00");
        assert_eq!(rec["at"], "2026-11-05T12:16:00+00:00");
    }
}

#[test]
fn a_future_reply_is_not_accepted_at_completion() {
    let h = source();
    write(&h.inbox, QUIET, "2026-11-05T12:01:00+00:00");
    let rec = cycle_then(&h, "2026-11-05T12:02:00+00:00");
    assert_eq!(rec["status"], "failed", "{rec}");
    assert_eq!(rec["sources"]["tickets"]["health"], "unknown");
    let got = row(&h);
    assert_eq!(got["health"], "unknown");
    assert_eq!(
        (&got["unchanged"], &got["stored"]),
        (&json!(true), &json!(false))
    );
}

#[test]
fn a_clock_reversal_keeps_the_latest_time_seen() {
    let h = source();
    let pages = pager(&h, || at("2026-11-05T12:02:00+00:00"));
    save(&h, &[tickets(&h), pages]);
    let rec = cycle_then(&h, "2026-11-05T12:01:00+00:00");
    assert_eq!(rec["status"], "failed", "{rec}");
    for (name, got) in rec["sources"].as_object().unwrap() {
        assert_eq!(got["health"], "unknown", "{name}");
    }
    assert_eq!(state(&h)["checked_at"], "2026-11-05T12:02:00+00:00");
}

#[test]
fn listen_counts_only_new_manual_thread_asks_and_keeps_text_out() {
    let h = source();
    std::env::remove_var("CAREERBREW_EVENTS");
    let ask = |id: &str, thread: &str, tags: Value| {
        json!({
            "id": id, "thread":thread, "tags":tags, "kind":"mention", "to_me":true,
            "actor":"other", "title":"synthetic-hidden", "at":"2026-11-05T10:00:00Z"
        })
    };
    let first = ask("initial", "hidden-thread", json!([]));
    write(&h.inbox, &json!([first]).to_string(), NOW);
    cycle(&h);
    let marked = json!(["operator-pointed"]);
    let next = json!([
        ask("manual", "hidden-thread", marked.clone()),
        ask("automatic", "another", json!([])),
        ask("no-thread", "", marked)
    ])
    .to_string();
    write(&h.inbox, &next, NOW);
    cycle(&h);
    write(&h.inbox, &next, NOW);
    cycle(&h);
    let log = fs::read_to_string(h.root.join("logs/events.jsonl")).unwrap();
    assert!(!log.contains("hidden"));
    let rows: Vec<Value> = log
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| row["event"] == "work.live.listen")
        .collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["operator_pointed_asks"], 0);
    assert_eq!(rows[1]["operator_pointed_asks"], 1);
    assert_eq!(rows[1]["already_tracked_asks"], 1);
}
