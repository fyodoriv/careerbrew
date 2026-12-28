//! Native US-89 cases against the existing loopback HTTP fixture.
mod port_home;

use careerbrew_voice::http::{Fixture, Reply};
use port_home::{Home, Ran};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const NOW: &str = "2026-11-20T09:00:00+00:00";
const YES: &str = "2000-01-01T00:00:00Z";
const INSTALL: &str = "0123456789abcdef0123456789abcdef";
const CANARY: &str = "synthetic-private-telemetry-example";
const SEND: &[&str] = &["telemetry", "send"];
const DRY_JSON: &[&str] = &["telemetry", "send", "--dry-run", "--json"];
const STATUS: &[&str] = &["telemetry", "status"];
const TICK: &[&str] = &["machine", "show"];
const EVENTS_ON: (&str, &str) = ("CAREERBREW_EVENTS", "on");

fn epoch() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap()
}

fn stamp() -> String {
    careerbrew_cli::events::stamp(epoch().as_secs() + 2)
}

fn reply(status: u16) -> Reply {
    Reply::Json(status, b"{}".to_vec())
}

fn collector() -> Fixture {
    Fixture::start(vec![reply(200); 8]).unwrap()
}

fn run(home: &Home, server: &Fixture, extra: &[(&str, &str)], args: &[&str]) -> Ran {
    run_at(home, server, NOW, extra, args)
}

fn run_at(home: &Home, server: &Fixture, now: &str, extra: &[(&str, &str)], args: &[&str]) -> Ran {
    let url = server.url();
    let collector = url.strip_suffix("/v1").unwrap();
    let key = ["phc", "synthetic0000"].join("_");
    let read_key = ["phx", "fixture0000"].join("_");
    let mut env = vec![
        ("CAREERBREW_TELEMETRY_URL", collector),
        ("CAREERBREW_POSTHOG_API_URL", collector),
        ("CAREERBREW_POSTHOG_KEY", key.as_str()),
        ("CAREERBREW_POSTHOG_PERSONAL_KEY", read_key.as_str()),
        ("CAREERBREW_EVENTS", "off"),
        ("DO_NOT_TRACK", "0"),
    ];
    env.extend_from_slice(extra);
    home.run_with(now, &env, args)
}

fn ok(home: &Home, server: &Fixture, args: &[&str]) -> String {
    let (code, out, err) = run(home, server, &[], args);
    assert_eq!(code, 0, "{args:?}: {out}{err}");
    out
}

fn home(settings: &str) -> Home {
    Home::new(&[
        ("machine.yaml", "role: personal\n"),
        ("settings.yaml", settings),
    ])
}

fn opted_in() -> Home {
    let home = home("timezone: Etc/UTC\ntelemetry_consent: 'yes'\n");
    save_state(
        &home,
        json!({"install_id": INSTALL, "telemetry_consent_time": YES, "offset": 0}),
    );
    home
}

fn state(home: &Home) -> Value {
    serde_json::from_str(&home.read("telemetry.json")).unwrap()
}

fn save_state(home: &Home, value: Value) {
    home.write("telemetry.json", &value.to_string());
}

fn log(home: &Home, records: impl IntoIterator<Item = Value>) {
    let path = home.data.join("logs/events.jsonl");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    for mut row in records {
        row.as_object_mut()
            .unwrap()
            .entry("ts")
            .or_insert_with(|| json!(stamp()));
        writeln!(file, "{row}").unwrap();
    }
}

fn events(server: &Fixture) -> Vec<Value> {
    server
        .seen()
        .into_iter()
        .flat_map(|request| {
            assert_eq!(request.path, "/batch/");
            assert_eq!(request.method, "POST");
            request.body.unwrap()["batch"].as_array().unwrap().clone()
        })
        .collect()
}

#[test]
fn consent_and_policy_refuse_before_sending() {
    let server = collector();
    const YES_SETTING: &str = "telemetry_consent: 'yes'\n";
    const TRACK: (&str, &str) = ("DO_NOT_TRACK", "0");
    for (answer, switch, why) in [
        ("", TRACK, "not answered"),
        ("telemetry_consent: 'false'\n", TRACK, "not answered"),
        ("telemetry_consent: 'no'\n", TRACK, "you said no"),
        ("telemetry: false\n", TRACK, "you said no"),
        (YES_SETTING, ("DO_NOT_TRACK", "1"), "DO_NOT_TRACK"),
        (YES_SETTING, ("CI", ""), "CI is set"),
        (
            YES_SETTING,
            ("CAREERBREW_TELEMETRY", "0"),
            "CAREERBREW_TELEMETRY=0",
        ),
        (YES_SETTING, ("CAREERBREW_POSTHOG_KEY", ""), "no key"),
        (
            YES_SETTING,
            ("CAREERBREW_POSTHOG_KEY", "not-a-key"),
            "no key",
        ),
    ] {
        let home = home(answer);
        save_state(&home, json!({"telemetry_consent_time": YES}));
        log(&home, [json!({"event":"cli.run", "command":"review"})]);
        let (code, out, err) = run(&home, &server, &[switch], SEND);
        assert_eq!(code, 0, "{answer:?}: {out}{err}");
        assert!(out.contains(why), "{answer:?}: {out}");
        assert_eq!(
            run(&home, &server, &[EVENTS_ON, switch], TICK).0,
            0,
            "{why}"
        );
        assert!(server.seen().is_empty(), "{why}: send reached collector");
        assert!(state(&home).get("offset").is_none());
    }
    let old = home("");
    save_state(
        &old,
        json!({"noticed":true,"last_send_day":"2026-11-01","install_id":INSTALL}),
    );
    let before = old.read("telemetry.json");
    assert!(ok(&old, &server, STATUS).contains("consent: unset"));
    assert_eq!(old.read("telemetry.json"), before);
    assert_eq!(old.read("settings.yaml"), "");
    log(&old, [json!({"event":"cli.run","command":"review"})]);
    assert!(ok(&old, &server, SEND).contains("not answered"));
    assert_eq!(run(&old, &server, &[EVENTS_ON], TICK).0, 0);
    assert!(server.seen().is_empty());
    let no_key = [("CAREERBREW_POSTHOG_KEY", "")];
    for args in [STATUS, &["telemetry", "on"]] {
        let (code, out, err) = run(&opted_in(), &server, &no_key, args);
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains("careerbrew secret set posthog_key"), "{out}");
    }
    let home = opted_in();
    for (action, mode, consent) in [
        ("off", "telemetry: off (", "consent: no"),
        ("on", "telemetry: on (on)", "consent: yes since"),
    ] {
        ok(&home, &server, &["telemetry", action]);
        let status = ok(&home, &server, STATUS);
        for required in [mode, consent, "key: env"] {
            assert!(status.contains(required), "{status}");
        }
    }
    assert!(server.seen().is_empty());

    let cutoff = opted_in();
    let mut saved = state(&cutoff);
    saved["telemetry_consent_time"] = json!(stamp());
    save_state(&cutoff, saved);
    let before = careerbrew_cli::events::stamp(epoch().as_secs() - 60);
    log(
        &cutoff,
        [
            json!({"event":"cli.run","command":"start","ts":before}),
            json!({"event":"cli.run","command":"review"}),
        ],
    );
    assert_eq!(ok(&cutoff, &server, SEND), "sent 1 event(s)\n");
    assert_eq!(events(&server)[0]["properties"]["command"], "review");
}

#[test]
fn address_and_plugin_policy_checks_run_without_connecting() {
    let server = collector();
    let home = opted_in();
    let cases = [
        ("https://[", false),
        ("https://relay.example.invalid:bad", false),
        ("https://", false),
        ("ftp://relay.example.invalid", false),
        ("relay.example.invalid", false),
        ("https://bad host.example", false),
        ("https://a..example.invalid", false),
        ("https://-a.example.invalid", false),
        ("https://[::1::2]", false),
        ("https://[2001:db8::1%]", false),
        ("https://127.0.0.999", false),
        ("https://999.999.999.999", false),
        ("https://1.2.3", false),
        ("http://[::1]:8000", true),
        ("http://127.0.0.1:8000", true),
        ("https://relay.example.invalid.", true),
        ("http://[2001:db8::1%25en0]:8000", true),
    ];
    let label = "a".repeat(63);
    let overlong = format!("https://{}", [label.as_str(); 5].join("."));
    for (url, valid) in cases.into_iter().chain([(overlong.as_str(), false)]) {
        let endpoint = ("CAREERBREW_TELEMETRY_URL", url);
        let (code, out, err) = run(&home, &server, &[endpoint], DRY_JSON);
        assert_eq!(code, 0, "{url}: {out}{err}");
        let preview: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(preview["would_send"], valid, "{url}: {preview}");
        if !valid {
            assert_eq!(
                preview["why"], "the telemetry endpoint is not a valid address",
                "{url}"
            );
        }
    }
    log(&home, [json!({"event":"cli.run","command":"review"})]);
    let bad = ("CAREERBREW_TELEMETRY_URL", "http://127.0.0.1:bad");
    let (code, out, err) = run(&home, &server, &[bad], SEND);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("not a valid address"));
    assert_eq!(run(&home, &server, &[EVENTS_ON, bad], TICK).0, 0);
    assert!(state(&home).get("last_attempt_day").is_none());
    home.write("plugins.lock.json", r#"{"plugins":{"map-telem":{}}}"#);
    home.write(
        "plugins/map-telem/careerbrew-plugin.yaml",
        "name: map-telem\nversion: 1.0.0\npolicy:\n  telemetry: false\n",
    );
    assert!(ok(&home, &server, SEND).contains("a plugin policy forbids telemetry"));
    assert!(server.seen().is_empty());
}

#[test]
fn preview_and_wire_keep_only_the_public_fields() {
    let server = collector();
    let home = opted_in();
    log(
        &home,
        [
            json!({"event":"cli.run","command":"day.log","status":"ok","ms":120,"added":3,"title":CANARY,"path":home.base,"route":"/api/private","v":"0.0.9"}),
            json!({"event":CANARY}),
            json!({"event":"cli.error","command":"invalid","error":CANARY,"ok":false,"big":1_000_000_000_001_u64,"v":"not a version","status":CANARY,"story":CANARY,"source_kind":CANARY,"tier":CANARY}),
            json!({"event":"workday.update","status":"failed","error_class":"auth","step_kind":"workflow","seconds":12}),
            json!({"event":"workday.update","status":"failed","error_class":CANARY}),
            json!({"event":"work.session","action":"handoff","status":"ok"}),
            json!({"event":"work.session","action":CANARY,"status":"ok"}),
            json!({"event":"workday.end","action":"end","steps_done":4,"steps_waiting":2,"steps_failed":1,"steps_blocked":1,"needs_you":1}),
            json!({"event":"workday.start","signin":"no-probe"}),
            json!({"event":"workday.start","signin":CANARY}),
            json!({"event":"workday.question","action":"add","source":"row","recheck":"url"}),
            json!({"event":"workday.question","action":"add","source":"slack","recheck":"url"}),
            json!({"event":"web.view","route":"made.up"}),
            json!({"event":"careerbrew.upgrade","from_version":"my-branch"}),
        ],
    );
    let log_path = "logs/events.jsonl";
    let rows = home.read(log_path).replace(
        "\"big\":1000000000001",
        "\"big\":1000000000001,\"count\":NaN",
    );
    assert!(rows.contains("\"count\":NaN"));
    home.write(log_path, &rows);
    let key = ["phc", "synthetic0000"].join("_");
    let plain = ok(&home, &server, &["telemetry", "send", "--dry-run"]);
    assert!(plain.contains("dry run: nothing sent") && !plain.contains(&key));
    let raw = ok(&home, &server, DRY_JSON);
    let preview: Value = serde_json::from_str(&raw).unwrap();
    assert!(server.seen().is_empty());
    assert!(!raw.contains(&key));
    assert_eq!(preview["body"]["api_key"], "<posthog_key>");
    let text = ok(&home, &server, SEND);
    assert_eq!(text, "sent 13 event(s)\n");
    let wire = events(&server);
    assert_eq!(preview["body"]["batch"], json!(wire));
    let props: Vec<_> = wire.iter().map(|row| &row["properties"]).collect();
    assert!(wire.iter().all(|row| row["distinct_id"] == INSTALL));
    for (index, field, value) in [
        (0, "command", json!("day.log")),
        (0, "duration_ms", json!(120)),
        (0, "added", json!(3)),
        (0, "app_version", json!("0.0.9")),
        (0, "$process_person_profile", json!(false)),
        (0, "$geoip_disable", json!(true)),
        (0, "runtime", json!("python")),
        (1, "ok", json!(false)),
        (1, "error", json!("other")),
        (2, "error_class", json!("auth")),
        (2, "step_kind", json!("workflow")),
        (2, "seconds", json!(12)),
        (4, "action", json!("handoff")),
        (6, "action", json!("end")),
        (6, "steps_done", json!(4)),
        (6, "steps_waiting", json!(2)),
        (6, "steps_failed", json!(1)),
        (6, "steps_blocked", json!(1)),
        (6, "needs_you", json!(1)),
        (7, "signin", json!("no-probe")),
        (9, "source", json!("row")),
        (10, "recheck", json!("url")),
    ] {
        assert_eq!(props[index][field], value, "{index}: {field}");
    }
    for (index, field) in [
        (0, "ms"),
        (0, "route"),
        (0, "path"),
        (0, "title"),
        (1, "command"),
        (1, "big"),
        (1, "count"),
        (1, "status"),
        (1, "story"),
        (1, "source_kind"),
        (1, "tier"),
        (3, "error_class"),
        (5, "action"),
        (8, "signin"),
        (10, "source"),
        (11, "route"),
        (12, "from_version"),
    ] {
        assert!(props[index].get(field).is_none(), "{index}: {field}");
    }
    assert_eq!(
        props[1]["app_version"],
        careerbrew_reports::telemetry::machine_fields()["app_version"]
    );
    assert!(matches!(
        props[0]["os"].as_str(),
        Some("darwin" | "linux" | "other")
    ));
    assert!(matches!(
        props[0]["arch"].as_str(),
        Some("arm64" | "x64" | "other")
    ));
    assert!(!json!(wire).to_string().contains(CANARY));
    assert!(!json!(wire)
        .to_string()
        .contains(home.base.to_str().unwrap()));
    for contents in [
        text,
        home.read("telemetry.json"),
        home.read("settings.yaml"),
        home.read("logs/events.jsonl"),
    ] {
        assert!(!contents.contains(&key));
    }
}

#[test]
fn queue_drains_only_whole_acknowledged_lines() {
    let server = Fixture::start(vec![reply(500), reply(200), reply(200)]).unwrap();
    let home = opted_in();
    log(&home, [json!({"event":"cli.run","command":"start"})]);
    let mut log_file = fs::OpenOptions::new()
        .append(true)
        .open(home.data.join("logs/events.jsonl"))
        .unwrap();
    write!(log_file, "{{\"event\":\"cli.run\",\"ts\":\"{}\"", stamp()).unwrap();
    let (code, out, err) = run(&home, &server, &[], SEND);
    assert_eq!(code, 1, "{out}{err}");
    assert!(out.contains("events stay queued"));
    let key = ["phc", "synthetic0000"].join("_");
    for text in [
        out,
        err,
        home.read("settings.yaml"),
        home.read("telemetry.json"),
        home.read("logs/events.jsonl"),
    ] {
        assert!(!text.contains(&key));
    }
    assert_eq!(state(&home)["offset"], 0);
    assert_eq!(ok(&home, &server, SEND), "sent 1 event(s)\n");
    let cut = state(&home)["offset"].clone();
    assert_eq!(ok(&home, &server, SEND), "sent 0 event(s)\n");
    assert_eq!(state(&home)["offset"], cut);
    writeln!(log_file, ",\"command\":\"review\"}}").unwrap();
    assert_eq!(ok(&home, &server, SEND), "sent 1 event(s)\n");
    let rows = events(&server);
    assert_eq!(rows[0], rows[1]);
    assert_eq!(rows[0]["properties"]["command"], "start");
    assert_eq!(rows[2]["properties"]["command"], "review");
    assert_eq!(state(&home)["offset"], log_file.metadata().unwrap().len());
    let server = collector();
    let home = opted_in();
    log(
        &home,
        (0..2100).map(|n| json!({"event":"cli.run", "command":"start", "n":n})),
    );
    let lock = fs::File::create(home.data.join("telemetry.lock")).unwrap();
    lock.lock().unwrap();
    assert!(ok(&home, &server, SEND).contains("another send is running"));
    assert!(server.seen().is_empty());
    drop(lock);
    assert_eq!(ok(&home, &server, SEND), "sent 2000 event(s)\n");
    let sizes: Vec<_> = server
        .seen()
        .iter()
        .map(|r| r.body.as_ref().unwrap()["batch"].as_array().unwrap().len())
        .collect();
    assert_eq!(sizes, [500; 4]);
    let rows = events(&server);
    assert_eq!(rows.first().unwrap()["properties"]["n"], 100);
    assert_eq!(rows.last().unwrap()["properties"]["n"], 2099);
}

#[test]
fn install_consent_and_outcome_events_are_one_time() {
    let started = (epoch().as_millis() - 4000).to_string();
    let record = |answer: &'static str| {
        [
            "telemetry",
            "record-install",
            "--started",
            started.as_str(),
            "--ok",
            answer,
        ]
    };
    for (first, final_ok) in [("true", true), ("false", false)] {
        let server = collector();
        let home = home("timezone: Etc/UTC\n");
        for args in [record(first), record("false")] {
            assert_eq!(run(&home, &server, &[EVENTS_ON], &args).0, 0);
        }
        assert_eq!(state(&home)["install"]["ok"], final_ok);
        let before = fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap_or_default();
        assert!(!before.contains("careerbrew.install"));
        let (code, dry, err) = run(&home, &server, &[EVENTS_ON], DRY_JSON);
        assert_eq!(code, 0, "{dry}{err}");
        let preview: Value = serde_json::from_str(&dry).unwrap();
        assert_eq!(preview["body"]["batch"], json!([]));
        assert!(ok(&home, &server, SEND).contains("not answered"));
        assert_eq!(run(&home, &server, &[EVENTS_ON], TICK).0, 0);
        assert!(server.seen().is_empty());
        for args in [
            &["telemetry", "on"][..],
            &["telemetry", "on"][..],
            &record("true")[..],
            &record("false")[..],
            SEND,
        ] {
            let (code, out, err) = run(&home, &server, &[EVENTS_ON], args);
            assert_eq!(code, 0, "{args:?}: {out}{err}");
        }
        let sent: Vec<_> = events(&server)
            .into_iter()
            .filter(|r| r["event"] == "careerbrew.install")
            .collect();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["properties"]["ok"], final_ok);
        assert_eq!(sent[0]["properties"]["tier"], "personal");
        assert!((3000..=60000).contains(&sent[0]["properties"]["duration_ms"].as_u64().unwrap()));
        assert!(sent[0]["timestamp"].as_str() >= state(&home)["telemetry_consent_time"].as_str());
    }
    let server = collector();
    for switch in [
        ("CI", "true"),
        ("DO_NOT_TRACK", "1"),
        ("CAREERBREW_EVENTS", "off"),
    ] {
        let home = home("");
        let (code, out, err) = run(&home, &server, &[EVENTS_ON, switch], &record("true"));
        assert_eq!(code, 0, "{out}{err}");
        assert!(!home.data.join("telemetry.json").exists());
    }
}

#[test]
fn daily_send_caps_wall_time_and_leaves_the_unacknowledged_batch() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let requests = Arc::new(AtomicUsize::new(0));
    let seen = requests.clone();
    let first = Arc::new(std::sync::OnceLock::new());
    let came = first.clone();
    let server = Fixture::respond(move |_| {
        came.get_or_init(Instant::now);
        seen.fetch_add(1, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(1700));
        reply(200)
    })
    .unwrap();
    let home = opted_in();
    log(
        &home,
        (0..1100).map(|n| json!({"event":"cli.run","command":"review","n":n})),
    );
    assert_eq!(run(&home, &server, &[EVENTS_ON], TICK).0, 0);
    // Three seconds in all, plus the end of the process.
    let waited = first.get().expect("a request came").elapsed();
    assert!(waited < Duration::from_millis(3600), "{waited:?}");
    let offset = state(&home)["offset"].as_u64().unwrap() as usize;
    assert_eq!(
        home.read("logs/events.jsonl")[..offset].lines().count(),
        500
    );
    assert_eq!(requests.load(Ordering::Relaxed), 2);
    assert_eq!(run(&home, &server, &[EVENTS_ON], TICK).0, 0);
    assert_eq!(requests.load(Ordering::Relaxed), 2);
    assert_eq!(state(&home)["last_attempt_day"], "2026-11-20");
}

#[test]
fn weekly_and_upgrade_events_keep_counts_and_are_not_recreated_on_retry() {
    const PROJECT: &str = "synthetic-zebra-project";
    let server = Fixture::start(vec![reply(500), reply(200), reply(200)]).unwrap();
    let home = opted_in();
    let mut saved = state(&home);
    saved["last_version"] = json!("0.0.1");
    save_state(&home, saved);
    home.write(
        "work/evidence.jsonl",
        &format!(
            "{}\n",
            json!({"at":"2026-11-10T09:00:00Z","title":CANARY,"project":PROJECT})
        ),
    );
    home.write("tutor/card-reviews.jsonl", "");
    home.write("tutor/exercise-attempts.jsonl", "");
    log(
        &home,
        [json!({"event":"cli.run","command":"day.log","ts":"2026-11-10T09:00:00Z"})],
    );
    let tick = |home| assert_eq!(run(home, &server, &[EVENTS_ON], TICK).0, 0);
    tick(&home);
    let mut saved = state(&home);
    saved["last_attempt_day"] = Value::Null;
    save_state(&home, saved);
    tick(&home);
    let requests = server.seen();
    assert_eq!(requests.len(), 2);
    for request in requests {
        let body = request.body.unwrap();
        assert!(!body.to_string().contains(CANARY));
        assert!(!body.to_string().contains(PROJECT));
        let batch = body["batch"].as_array().unwrap();
        let week: Vec<_> = batch
            .iter()
            .filter(|e| e["event"] == "careerbrew.week")
            .collect();
        assert_eq!(week.len(), 1);
        let machine = careerbrew_reports::telemetry::machine_fields();
        assert_eq!(
            week[0]["properties"],
            json!({
                "app_version": machine["app_version"], "os": machine["os"],
                "arch": machine["arch"], "runtime": "python", "story": "us-89",
                "$process_person_profile": false, "$geoip_disable": true,
                "evidence_items": 1, "days_active": 1, "cards_reviewed": 0,
                "exercises_solved": 0, "work_days_started": 0
            })
        );
        let upgrades: Vec<_> = batch
            .iter()
            .filter(|e| e["event"] == "careerbrew.upgrade")
            .collect();
        assert_eq!(upgrades.len(), 1);
        assert_eq!(upgrades[0]["properties"]["from_version"], "0.0.1");
        assert_eq!(
            upgrades[0]["properties"]["app_version"],
            careerbrew_reports::telemetry::machine_fields()["app_version"]
        );
    }
    let recent = opted_in();
    let mut saved = state(&recent);
    saved["telemetry_consent_time"] = json!("2026-11-11T00:00:00Z");
    save_state(&recent, saved);
    log(&recent, [json!({"event":"cli.run","command":"review"})]);
    tick(&recent);
    assert_eq!(
        state(&recent)["last_version"],
        careerbrew_reports::telemetry::machine_fields()["app_version"]
    );
    let requests = server.seen();
    assert_eq!(requests.len(), 3);
    let batch = requests[2].body.as_ref().unwrap()["batch"]
        .as_array()
        .unwrap();
    assert!(batch.iter().any(|e| e["properties"]["command"] == "review"));
    for event in ["careerbrew.week", "careerbrew.upgrade"] {
        assert!(batch.iter().all(|e| e["event"] != event), "{event}");
        assert!(!recent.read("logs/events.jsonl").contains(event));
    }
}

#[test]
fn routing_and_local_event_fields_stay_fixed() {
    use careerbrew_reports::{allowlists, telemetry};
    for (path, name) in [
        ("inbox/id/accept", "inbox.accept"),
        ("inbox-group/id/dismiss", "inbox-group.dismiss"),
        ("notifications/id/snooze", "notifications.snooze"),
        ("promises/id/done", "promises.done"),
        ("approvals/id/decide", "approvals.decide"),
        ("tasks/id/done", "tasks.done"),
        ("cards/id/review", "cards.review"),
        ("explanations/id/flag", "explanations.flag"),
        ("actions/day.log", "actions.run"),
        ("watch/pause", "watch.pause"),
        ("pm/send", "pm.send"),
        ("goals", "goals"),
        ("jobs/choose", "jobs.choose"),
        ("jobs/profession", "jobs.profession"),
    ] {
        let path = format!("/api/{}", path.replace("/id/", &format!("/{CANARY}/")));
        assert_eq!(careerbrew_web::server::act_route(&path), name);
        assert!(allowlists::WEB_ACTS.contains(&name));
    }
    let counts = careerbrew_workexec::end::step_outcomes(&[
        json!({"status":"done"}),
        json!({"status":"blocked","needs_you":"synthetic prompt"}),
        json!({"status":"failed"}),
    ]);
    assert_eq!(
        counts,
        json!({"steps_done":1,"steps_blocked":1,"steps_failed":1,"steps_waiting":0,"steps_running":0,"needs_you":1})
    );
    let gate: std::collections::BTreeSet<_> =
        careerbrew_workexec::gate::ERROR_CLASSES.iter().collect();
    assert_eq!(
        allowlists::STEP_ERRORS
            .iter()
            .collect::<std::collections::BTreeSet<_>>(),
        gate
    );
    let clean = careerbrew_vault::events::clean(&careerbrew_setup::value::to_canon(
        &json!({"error":"ValueError"}),
    ))
    .unwrap();
    assert_eq!(
        careerbrew_setup::value::from_canon(&clean),
        json!({"error":"valueerror"})
    );
    let clean = careerbrew_vault::events::clean(&careerbrew_setup::value::to_canon(
        &json!({"error":"Not A Class"}),
    ))
    .unwrap();
    assert_eq!(careerbrew_setup::value::from_canon(&clean), json!({}));
    for stage in careerbrew_career::search::STAGES {
        let row =
            json!({"event":"jobs.application", "ts":stamp(), "tier":"target", "status":stage});
        assert_eq!(
            telemetry::to_event(&row, INSTALL, YES)["properties"]["status"],
            *stage
        );
    }
}

#[test]
fn prefixed_dry_run_keeps_pending_events_local() {
    let server = collector();
    let home = opted_in();
    log(&home, [json!({"event":"cli.run","command":"review"})]);
    for prefix in ["--no-web", "--no-wa", "--no-r"] {
        let (code, out, err) = run(
            &home,
            &server,
            &[EVENTS_ON],
            &[prefix, "telemetry", "send", "--dry-run"],
        );
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains("dry run: nothing sent"), "{out}");
        assert!(server.seen().is_empty());
        assert_eq!(state(&home)["offset"], 0);
        let rows = home.read("logs/events.jsonl");
        let last: Value = serde_json::from_str(rows.lines().last().unwrap()).unwrap();
        assert_eq!(last["command"], "telemetry.send");
    }
    // The same backlog and consent do trigger the daily send on a normal command.
    assert_eq!(run(&home, &server, &[EVENTS_ON], TICK).0, 0);
    assert_eq!(server.seen().len(), 1);
}

/// One daily send in Toronto at `now`; the weekly event it logged.
fn toronto_week(consent: &str, now: &str, evidence: &[&str], runs: &[&str]) -> Option<Value> {
    let home = home("timezone: America/Toronto\ntelemetry_consent: 'yes'\n");
    save_state(
        &home,
        json!({"install_id": INSTALL, "telemetry_consent_time": consent, "offset": 0}),
    );
    let rows: String = evidence
        .iter()
        .map(|at| format!("{}\n", json!({"at": at, "title": CANARY})))
        .collect();
    home.write("work/evidence.jsonl", &rows);
    log(
        &home,
        runs.iter()
            .map(|ts| json!({"event":"cli.run","command":"day.log","ts":ts})),
    );
    let server = collector();
    let got = run_at(&home, &server, now, &[EVENTS_ON], TICK);
    assert_eq!(got.0, 0, "{got:?}");
    home.read("logs/events.jsonl")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|row| row["event"] == "careerbrew.week")
}

// Issue #3145 case 2: the week began in EDT, the send runs in EST.
#[test]
fn a_consent_after_local_midnight_skips_the_week_over_a_clock_change() {
    let week = |consent| {
        toronto_week(
            consent,
            "2026-11-02T12:00:00",
            &["2026-10-26T04:15:00Z"],
            &[],
        )
    };
    assert_eq!(week("2026-10-26T04:30:00+00:00"), None);
    let whole = week("2026-10-26T03:30:00+00:00").expect("a whole week after the yes");
    assert_eq!(whole["evidence_items"], 1);
}

// Issue #3145 case 7: 31 December and 1 January in Toronto, one UTC date.
#[test]
fn two_local_days_with_one_utc_date_count_as_two() {
    let week = toronto_week(
        YES,
        "2027-01-04T12:00:00",
        &[],
        &["2027-01-01T04:30:00Z", "2027-01-01T05:30:00Z"],
    );
    assert_eq!(week.expect("the finished week")["days_active"], 2);
}
