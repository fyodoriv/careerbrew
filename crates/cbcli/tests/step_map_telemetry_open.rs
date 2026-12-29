//! Consent, routing and telemetry delivery after #2558.
//! Every home, key and collector is made here. The only address a send
//! reaches is a listener on this machine.
mod port_home;
#[path = "common/telemetry_wire.rs"]
mod telemetry_wire;

use careerbrew_voice::http::{Fixture, Reply};
use port_home::{Home, Ran};
use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const NOW: &str = "2026-11-20T09:00:00+00:00";
const YES: &str = "2000-01-01T00:00:00Z";
const INSTALL: &str = "0123456789abcdef0123456789abcdef";
const CANARY: &str = "CANARY-EMPLOYER-3X";
const SEND: &[&str] = &["telemetry", "send"];
const DRY_JSON: &[&str] = &["telemetry", "send", "--dry-run", "--json"];
const DRY: &[&str] = &["telemetry", "send", "--dry-run"];
const STATUS: &[&str] = &["telemetry", "status"];
const ON: &[&str] = &["telemetry", "on"];
const TICK: &[&str] = &["machine", "show"];
const EVENTS_ON: (&str, &str) = ("CAREERBREW_EVENTS", "on");
const RELAY: &str = "https://relay.example.invalid";
const POSTHOG_ERROR: &str = "PostHog is disabled on corporate machines";
const UNLISTED: &str =
    "the corporate telemetry host must be listed by name in the plugin policy allowed_hosts";
/// The example settings, which a native start needs, with nothing to launch.
const QUIET_START: &str = "ladder: generic-swe\ntarget_level: senior\nbackup_targets: [~/Backups/careerbrew]\nstart_web: false\nstart_watch: false\n";
const NO_ROLE: &str = "machine.yaml names no known role. Run `careerbrew machine set personal` or `careerbrew machine set corporate`.";
const POLICY_ERROR: &str = "Telemetry is off. Check plugins.lock.json and careerbrew-plugin.yaml. Restore a damaged lock from backup, then run `careerbrew plugin refresh`.";
const YES_SETTINGS: &str = "timezone: Etc/UTC\ntelemetry_consent: 'yes'\n";

fn stamp() -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    careerbrew_cli::events::stamp(now.as_secs() + 2)
}

fn reply(status: u16) -> Reply {
    Reply::Json(status, b"{}".to_vec())
}

fn collector() -> Fixture {
    Fixture::start(vec![reply(200); 8]).unwrap()
}

/// A listener on this machine, and its address. It answers nothing.
fn listener() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    (listener, format!("http://127.0.0.1:{port}"))
}

/// True when no connection was ever opened to the listener.
fn untouched(listener: &TcpListener) -> bool {
    listener.set_nonblocking(true).unwrap();
    matches!(listener.accept(), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock)
}

/// The events of every batch the collector received.
fn sent(server: &Fixture) -> Vec<Value> {
    server
        .seen()
        .into_iter()
        .filter_map(|request| request.body)
        .flat_map(|body| body["batch"].as_array().cloned().unwrap_or_default())
        .collect()
}

fn home(role: &str, settings: &str) -> Home {
    Home::new(&[("machine.yaml", role), ("settings.yaml", settings)])
}

fn opted_in(role: &str) -> Home {
    let home = home(role, YES_SETTINGS);
    let state = json!({"install_id": INSTALL, "telemetry_consent_time": YES, "offset": 0});
    home.write("telemetry.json", &state.to_string());
    home
}

fn state(home: &Home) -> Value {
    serde_json::from_str(&home.read("telemetry.json")).unwrap()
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

/// The local event log, oldest first.
fn logged(home: &Home) -> Vec<Value> {
    let text = fs::read_to_string(home.data.join("logs/events.jsonl")).unwrap_or_default();
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn run_at(home: &Home, url: &str, extra: &[(&str, &str)], args: &[&str]) -> Ran {
    let key = ["phc", "synthetic0000"].join("_");
    let mut env = vec![
        ("CAREERBREW_POSTHOG_KEY", key.as_str()),
        ("CAREERBREW_EVENTS", "off"),
        ("DO_NOT_TRACK", "0"),
    ];
    if !url.is_empty() {
        env.push(("CAREERBREW_TELEMETRY_URL", url));
    }
    env.extend_from_slice(extra);
    home.run_with(NOW, &env, args)
}

fn address(server: &Fixture) -> String {
    server.url().strip_suffix("/v1").unwrap().to_owned()
}

/// Every file under the data folder.
fn files(home: &Home) -> Vec<String> {
    let mut out = Vec::new();
    let mut folders = vec![home.data.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                out.push(path.display().to_string());
            }
        }
    }
    out.sort();
    out
}

fn plugin(home: &Home, name: &str, policy: &str) {
    home.write(
        "plugins.lock.json",
        &json!({"plugins": {name: {}}}).to_string(),
    );
    home.write(
        &format!("plugins/{name}/careerbrew-plugin.yaml"),
        &format!("name: {name}\nversion: 1.0.0\nrequires: '>=0.1.0'\ndescription: Synthetic sink.\npolicy:\n{policy}"),
    );
}

#[test]
fn two_role_keys_never_authorize_in_either_order() {
    let server = collector();
    let url = address(&server);
    for role in [
        "role: Personal\n",
        "role: corporate\nrole: personal\n",
        "role: personal\nrole: corporate\n",
    ] {
        let home = opted_in(role);
        log(&home, [json!({"event":"cli.run","command":"review"})]);
        let (code, out, err) = run_at(&home, &url, &[], STATUS);
        assert_eq!(code, 0, "{role:?}: {out}{err}");
        assert!(out.contains("no known role"), "{role:?}: {out}");
        let (code, out, err) = run_at(&home, &url, &[], ON);
        assert_eq!(code, 2, "{role:?}: {out}{err}");
        assert_eq!(out, format!("error: {NO_ROLE}\n"), "{role:?}");
        let (code, out, err) = run_at(&home, &url, &[], SEND);
        assert_eq!(code, 0, "{role:?}: {out}{err}");
        assert!(out.starts_with("nothing sent: "), "{role:?}: {out}");
        let (code, out, err) = run_at(&home, &url, &[], DRY_JSON);
        assert_eq!(code, 0, "{role:?}: {out}{err}");
        let preview: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(preview["would_send"], false, "{role:?}: {preview}");
        assert_eq!(state(&home)["offset"], 0, "{role:?}");
    }
    assert!(server.seen().is_empty());
}

#[test]
fn a_damaged_plugin_policy_on_a_corporate_machine_names_the_policy_files() {
    for damaged in ["lock", "manifest"] {
        let home = home("role: corporate\n", YES_SETTINGS);
        if damaged == "lock" {
            home.write("plugins.lock.json", "{BAD_POLICY");
        } else {
            home.write("plugins.lock.json", r#"{"plugins":{"test-sink":{}}}"#);
            home.write(
                "plugins/test-sink/careerbrew-plugin.yaml",
                "policy: [BAD_POLICY",
            );
        }
        let (collector, url) = listener();
        let state = json!({"install_id": INSTALL, "telemetry_consent_time": YES, "offset": 0});
        home.write("telemetry.json", &state.to_string());
        log(&home, [json!({"event":"cli.run","command":"review"})]);
        for (args, want) in [(ON, 2), (STATUS, 0), (SEND, 0), (DRY, 0), (DRY_JSON, 0)] {
            let (code, out, err) = run_at(&home, &url, &[], args);
            assert_eq!(code, want, "{damaged} {args:?}: {out}{err}");
            assert_eq!(err, "", "{damaged} {args:?}: {out}");
            assert!(!out.contains("BAD_POLICY"), "{damaged} {args:?}: {out}");
            if args == DRY || args == DRY_JSON {
                let preview: Value = serde_json::from_str(&out).unwrap();
                assert_eq!(preview["would_send"], false, "{damaged}: {out}");
                assert_eq!(preview["why"], POLICY_ERROR, "{damaged}: {out}");
            } else {
                assert_eq!(out, format!("{POLICY_ERROR}\n"), "{damaged} {args:?}");
            }
        }
        assert!(untouched(&collector), "{damaged}");
    }
}

#[test]
fn a_corporate_collector_needs_its_exact_name_and_a_redirect_is_not_followed() {
    // A PostHog host is refused by name: nothing leaves, whatever the case or port.
    for host in ["posthog.com", "US.I.POSTHOG.COM.:443", "eu.posthog.com"] {
        let home = opted_in("role: corporate\n");
        log(&home, [json!({"event":"cli.run","command":"review"})]);
        let url = format!("https://{host}");
        let (code, out, err) = run_at(&home, &url, &[], SEND);
        assert_eq!(code, 0, "{host}: {out}{err}");
        assert_eq!(out, format!("nothing sent: {POSTHOG_ERROR}\n"), "{host}");
        assert_eq!(state(&home)["offset"], 0, "{host}");
    }
    // The two places a collector could redirect to. Both are watched: the
    // unlisted name directly, PostHog through the https proxy.
    let (unlisted, target) = listener();
    let (proxy, proxy_url) = listener();
    let targets = [
        format!("{}/batch/", target.replace("127.0.0.1", "localhost")),
        "https://eu.posthog.com/batch/".to_owned(),
    ];
    for location in targets {
        let answer = format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let server = Fixture::start(vec![Reply::Raw(answer.into_bytes()); 2]).unwrap();
        let url = address(&server);
        let home = home("role: corporate\n", "timezone: Etc/UTC\n");
        // Loopback is not enough on a corporate machine.
        let (code, out, err) = run_at(&home, &url, &[], ON);
        assert_eq!(code, 2, "{out}{err}");
        assert_eq!(out, format!("error: {UNLISTED}\n"));
        plugin(
            &home,
            "test-sink",
            "  allowed_hosts: [127.0.0.1, example.com, posthog.com]\n",
        );
        let (code, out, err) = run_at(&home, RELAY, &[], ON);
        assert_eq!(code, 2, "{out}{err}");
        assert_eq!(out, format!("error: {UNLISTED}\n"));
        // The listed collector can opt in.
        let (code, out, err) = run_at(&home, &url, &[], ON);
        assert_eq!(code, 0, "{out}{err}");
        let (code, out, err) = run_at(&home, &url, &[], STATUS);
        assert_eq!(code, 0, "{out}{err}");
        assert!(out.contains("telemetry: on (on)"), "{out}");
        assert!(server.seen().is_empty());
        log(&home, [json!({"event":"cli.run","command":"review"})]);
        let before = state(&home)["offset"].clone();
        let (code, out, err) = run_at(&home, &url, &[("HTTPS_PROXY", &proxy_url)], SEND);
        assert_eq!(code, 1, "{location}: {out}{err}");
        assert!(out.contains("send failed ("), "{location}: {out}");
        let seen = server.seen();
        assert_eq!(seen.len(), 1, "{location}");
        assert_eq!(seen[0].path, "/batch/");
        assert_eq!(state(&home)["offset"], before, "{location}");
    }
    assert!(untouched(&unlisted), "the unlisted redirect target");
    assert!(untouched(&proxy), "the PostHog redirect target");
    // `users` on a corporate machine refuses the address and opens nothing.
    let (api, api_url) = listener();
    let home = opted_in("role: corporate\n");
    let (code, out, err) = home.run_with(
        NOW,
        &[("CAREERBREW_POSTHOG_API_URL", &api_url)],
        &["telemetry", "users"],
    );
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        err.contains("this machine cannot send to the address in CAREERBREW_POSTHOG_API_URL"),
        "{err}"
    );
    assert!(untouched(&api));
}

#[test]
fn a_yes_saved_with_config_set_starts_at_its_own_time() {
    let server = collector();
    let url = address(&server);
    let home = home("role: personal\n", "timezone: Etc/UTC\n");
    let before = careerbrew_cli::events::stamp(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            - 60,
    );
    log(
        &home,
        [json!({"event":"cli.run","command":"start","ts":before})],
    );
    let set = ["config", "set", "telemetry_consent", "yes"];
    let (code, out, err) = run_at(&home, &url, &[], &set);
    assert_eq!(code, 0, "{out}{err}");
    let (code, out, err) = run_at(&home, &url, &[], STATUS);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("consent: yes since"), "{out}");
    let (code, out, err) = run_at(&home, &url, &[], DRY_JSON);
    assert_eq!(code, 0, "{out}{err}");
    let preview: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(preview["events_pending"], 0, "{preview}");
    assert!(server.seen().is_empty());
    // An event after the yes goes out; the older one stays.
    log(&home, [json!({"event":"cli.run","command":"review"})]);
    let (code, out, err) = run_at(&home, &url, &[], DRY_JSON);
    assert_eq!(code, 0, "{out}{err}");
    let preview: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(preview["events_pending"], 1, "{preview}");
    let (code, out, err) = run_at(&home, &url, &[], SEND);
    assert_eq!(code, 0, "{out}{err}");
    let commands: Vec<Value> = sent(&server)
        .iter()
        .filter(|event| event["event"] == "cli.run")
        .map(|event| event["properties"]["command"].clone())
        .collect();
    assert_eq!(commands, [json!("review")]);
}

#[test]
fn a_dead_collector_costs_one_try_a_day_and_never_fails_the_command() {
    // Nothing listens on this port: the send is refused at once.
    let home = opted_in("role: personal\n");
    log(&home, [json!({"event":"cli.run"})]);
    let url = "http://127.0.0.1:9";
    for _ in 0..2 {
        let (code, out, err) = run_at(&home, url, &[EVENTS_ON], TICK);
        assert_eq!(code, 0, "{out}{err}");
    }
    let failed = logged(&home)
        .into_iter()
        .filter(|row| row["event"] == "telemetry.send" && row["status"] == "fail")
        .count();
    assert_eq!(failed, 1);
    assert_eq!(state(&home)["offset"], 0);
    assert_eq!(state(&home)["last_attempt_day"], "2026-11-20");
}

#[test]
fn keychain_and_collector_share_the_daily_three_seconds() {
    // Intentional difference from Python (#3254): key lookup counts too.
    // Each short step fits alone, but the reply comes after the shared deadline.
    // The longer lookup must be stopped before it can return the key.
    for delay in ["1", "5"] {
        let home = opted_in("role: personal\n");
        log(&home, [json!({"event":"cli.run"})]);
        let requests = Arc::new(Mutex::new(0));
        let count = requests.clone();
        let server = Fixture::respond(move |_| {
            *count.lock().unwrap() += 1;
            std::thread::sleep(Duration::from_millis(2500));
            reply(200)
        })
        .unwrap();
        let url = address(&server);
        command(
            &home.base.join("security"),
            r#"echo lookup >> "$HOME/calls"
/bin/sleep "$DELAY"
echo answer >> "$HOME/calls"
printf '%s_%s\n' phc synthetic0000"#,
        );
        let env = [
            ("PATH", home.base.to_str().unwrap()),
            ("USER", "fixture"),
            ("DELAY", delay),
            ("CAREERBREW_TELEMETRY_URL", &url),
            ("DO_NOT_TRACK", "0"),
            EVENTS_ON,
        ];
        let (code, out, err) = home.run_with(NOW, &env, TICK);
        assert_eq!(code, 0, "{out}{err}");
        let calls = fs::read_to_string(home.base.join("calls")).unwrap();
        let requests = *requests.lock().unwrap();
        if delay == "1" {
            assert_eq!(calls, "lookup\nanswer\n");
            assert_eq!(requests, 1);
        } else {
            assert_eq!(calls, "lookup\n");
            assert_eq!(requests, 0);
        }
        assert_eq!(state(&home)["offset"], 0);
        assert_eq!(state(&home)["last_attempt_day"], "2026-11-20");
    }
}

#[test]
fn the_automatic_send_gives_up_on_a_silent_collector_in_three_seconds() {
    let asked = Arc::new(Mutex::new(Vec::new()));
    let note = asked.clone();
    let server = Fixture::respond(move |_| {
        note.lock().unwrap().push(Instant::now());
        std::thread::sleep(Duration::from_secs(8));
        reply(200)
    })
    .unwrap();
    let url = address(&server);
    let home = opted_in("role: personal\n");
    log(&home, [json!({"event":"cli.run"})]);
    let (code, out, err) = run_at(&home, &url, &[EVENTS_ON], TICK);
    let done = Instant::now();
    assert_eq!(code, 0, "{out}{err}");
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1, "the request came");
    // Three seconds in all, plus the end of the process.
    let waited = done.duration_since(asked[0]);
    assert!(
        (Duration::from_millis(2300)..Duration::from_millis(3600)).contains(&waited),
        "{waited:?}"
    );
    assert_eq!(state(&home)["offset"], 0);
}

#[test]
fn a_telemetry_command_never_sends_by_itself() {
    let server = collector();
    let url = address(&server);
    let home = opted_in("role: personal\n");
    log(&home, [json!({"event":"cli.run","command":"review"})]);
    let (code, out, err) = run_at(&home, &url, &[EVENTS_ON], STATUS);
    assert_eq!(code, 0, "{out}{err}");
    assert!(server.seen().is_empty());
    assert!(state(&home).get("last_attempt_day").is_none());
    // The command logged its own run, with its time.
    let run = logged(&home)
        .into_iter()
        .rfind(|row| row["event"] == "cli.run" && row["command"] == "telemetry.status")
        .unwrap();
    assert!(run["ms"].is_u64(), "{run}");
}

#[test]
fn a_host_policy_without_the_collector_sends_nothing() {
    let url = "https://telemetry.example.net";
    // Every https connection of the command goes to this listener.
    let refused = b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    let proxy = Fixture::start(vec![Reply::Raw(refused.to_vec()); 4]).unwrap();
    let proxy_url = address(&proxy);
    let through = ("HTTPS_PROXY", proxy_url.as_str());
    let home = opted_in("role: personal\n");
    log(&home, [json!({"event":"cli.run"})]);
    plugin(&home, "hosts", "  allowed_hosts: [jira.example.com]\n");
    let (code, out, err) = run_at(&home, url, &[through], SEND);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("allowed_hosts"), "{out}");
    let (code, out, err) = run_at(&home, url, &[through, EVENTS_ON], TICK);
    assert_eq!(code, 0, "{out}{err}");
    assert!(state(&home).get("last_attempt_day").is_none());
    assert!(proxy.seen().is_empty(), "no connection");
    let blocked = careerbrew_sources::transport::Transport::from_env()
        .post_collector(url, &[], "{}", Some(&["jira.example.com".to_owned()]))
        .unwrap_err();
    assert!(blocked.message.contains("allowed_hosts"), "{blocked:?}");
    plugin(&home, "hosts", "  allowed_hosts: [example.net]\n");
    let (code, out, err) = run_at(&home, url, &[through], STATUS);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("telemetry: on (on)"), "{out}");
    // The listed host is reached, so the listener would have seen the others.
    let (code, out, err) = run_at(&home, url, &[through], SEND);
    assert_eq!(code, 1, "{out}{err}");
    assert!(!proxy.seen().is_empty());
}

#[test]
fn an_opt_in_on_a_corporate_or_unknown_machine_writes_nothing() {
    for role in [
        "role: corporate\n",
        "role: [\n",
        "role: unknown\n",
        "",
        "label: test\n",
    ] {
        let home = home(role, "");
        let before = files(&home);
        let (code, out, err) = run_at(&home, "", &[], ON);
        assert_eq!(code, 2, "{role:?}: {out}{err}");
        assert!(
            out.starts_with("error: ") && out.lines().count() == 1,
            "{out}"
        );
        if matches!(role, "" | "label: test\n" | "role: unknown\n") {
            assert_eq!(out, format!("error: {NO_ROLE}\n"), "{role:?}");
        }
        assert_eq!(files(&home), before, "{role:?}");
    }
}

#[test]
fn a_corporate_machine_is_a_no() {
    let home = home("role: corporate\n", "timezone: Etc/UTC\n");
    log(&home, [json!({"event":"cli.run","command":"start"})]);
    let (code, out, err) = run_at(&home, "", &[], STATUS);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("consent: no"), "{out}");
    let (code, out, err) = run_at(&home, "", &[], SEND);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.starts_with("nothing sent: "), "{out}");
}

#[test]
fn a_canary_in_the_log_or_the_work_record_never_leaves() {
    let server = collector();
    let url = address(&server);
    let home = opted_in("role: personal\n");
    let folder = home.data.display().to_string();
    log(
        &home,
        [json!({"event":"cli.run","command":"start","status":"ok",
            "error":"synthetic-host.example.com","source_kind":"synthetic-user","story":folder.clone()})],
    );
    let task = format!("Prepare {CANARY} offer");
    let (code, out, err) = run_at(
        &home,
        &url,
        &[EVENTS_ON],
        &["work", "task", &task, "--hours", "1", "--why", "synthetic"],
    );
    assert_eq!(code, 0, "{out}{err}");
    let (code, out, err) = run_at(&home, &url, &[], SEND);
    assert_eq!(code, 0, "{out}{err}");
    let sent: Vec<String> = server
        .seen()
        .into_iter()
        .map(|request| request.body.unwrap().to_string())
        .collect();
    assert!(!sent.is_empty());
    for secret in [
        CANARY,
        "synthetic-host.example.com",
        "synthetic-user",
        &folder,
    ] {
        assert!(sent.iter().all(|body| !body.contains(secret)), "{secret}");
    }
}

#[test]
fn a_command_says_where_it_ran() {
    for (name, value, via) in [
        ("", "", "cli"),
        ("CLAUDECODE", "1", "agent"),
        ("CODEX_SANDBOX", "seatbelt", "agent"),
    ] {
        let server = collector();
        let url = address(&server);
        let settings = format!("{QUIET_START}telemetry_consent: 'yes'\n");
        let home = home("role: personal\n", &settings);
        let state = json!({"install_id": INSTALL, "telemetry_consent_time": YES, "offset": 0});
        home.write("telemetry.json", &state.to_string());
        let mut env = vec![EVENTS_ON];
        if !name.is_empty() {
            env.push((name, value));
        }
        // A bare call is the start command.
        let (code, out, err) = run_at(&home, &url, &env, &[]);
        assert_eq!(code, 0, "{out}{err}");
        let (code, out, err) = run_at(&home, &url, &[], SEND);
        assert_eq!(code, 0, "{out}{err}");
        let events = sent(&server);
        let run = events
            .iter()
            .rfind(|e| e["event"] == "cli.run" && e["properties"]["command"] == "start")
            .expect("the bare call was sent");
        assert_eq!(run["properties"]["via"], via, "{run}");
    }
}

fn step(home: &Home, now: &str, args: &[&str]) {
    let mut full = vec!["day", "update", "/alpha"];
    full.extend_from_slice(args);
    let (code, out, err) = home.run_with(now, &[EVENTS_ON], &full);
    assert_eq!(code, 0, "{args:?}: {out}{err}");
}

fn work_day() -> Home {
    home(
        "role: personal\n",
        "timezone: Etc/UTC\nwork_steps: [/alpha, /beta, /gamma]\n",
    )
}

fn rows(home: &Home, event: &str) -> Vec<Value> {
    logged(home)
        .into_iter()
        .filter(|row| row["event"] == event)
        .collect()
}

#[test]
fn completed_steps_send_their_kinds_and_durations_without_their_names() {
    let h = home(
        "role: personal\n",
        "timezone: Etc/UTC\nwork_steps: [/careerbrew, /standup]\n",
    );
    for name in ["/careerbrew", "/standup"] {
        for status in ["running", "done"] {
            let (code, out, err) = h.run_with(
                NOW,
                &[EVENTS_ON],
                &["day", "update", name, "--status", status],
            );
            assert_eq!(code, 0, "{out}{err}");
        }
    }
    let sent = telemetry_wire::properties(&h.data, "workday.update", "/standup");
    for logged in [rows(&h, "workday.update"), sent] {
        let done: Vec<_> = logged
            .iter()
            .filter(|row| row["status"] == "done")
            .collect();
        assert_eq!(done.len(), 2);
        assert_eq!(done[0]["step_kind"], "builtin");
        assert_eq!(done[1]["step_kind"], "workflow");
        assert!(done.iter().all(|row| row["seconds"].is_u64()));
    }
}

#[test]
fn a_step_row_logs_each_move_once_with_its_class_and_run_time() {
    let home = work_day();
    step(&home, NOW, &["--status", "running"]);
    step(
        &home,
        NOW,
        &["--status", "failed", "--error-class", "network"],
    );
    step(&home, NOW, &["--summary", "still broken"]);
    let moves = rows(&home, "workday.update");
    let got: Vec<_> = moves
        .iter()
        .map(|row| (row["status"].clone(), row["changed"].clone()))
        .collect();
    assert_eq!(
        got,
        [
            (json!("running"), json!(true)),
            (json!("failed"), json!(true)),
            (json!("failed"), json!(false)),
        ]
    );
    assert_eq!(moves[1]["error_class"], "network");
    assert_eq!(moves[1]["step_kind"], "workflow");
    assert!(moves[1]["seconds"].is_u64(), "{}", moves[1]);
    assert!(moves[2].get("seconds").is_none(), "{}", moves[2]);
}

#[test]
fn a_step_that_waited_on_the_owner_sends_no_run_time() {
    let home = work_day();
    step(&home, NOW, &["--status", "running"]);
    step(
        &home,
        NOW,
        &["--status", "blocked", "--needs-you", "which branch?"],
    );
    step(&home, NOW, &["--status", "done"]);
    step(&home, NOW, &["--status", "waiting"]);
    let timed: Vec<bool> = rows(&home, "workday.update")
        .iter()
        .map(|row| row.get("seconds").is_some())
        .collect();
    assert_eq!(timed, [false, true, false, false]);
}

#[test]
fn a_timeout_that_fails_a_step_counts_as_a_tool_failure() {
    let home = work_day();
    for (start, check) in [("01", "08"), ("09", "18")] {
        let start = format!("2026-11-20T{start}:00:00+00:00");
        step(&home, &start, &["--status", "running"]);
        let check = format!("2026-11-20T{check}:00:00+00:00");
        let (code, out, err) = home.run_with(&check, &[EVENTS_ON], &["day", "check"]);
        assert_eq!(code, 0, "{out}{err}");
    }
    let last = rows(&home, "workday.update").pop().unwrap();
    assert_eq!(last["status"], "failed", "{last}");
    assert_eq!(last["changed"], true, "{last}");
    assert_eq!(last["error_class"], "tool", "{last}");
}

#[test]
fn a_question_saved_again_is_not_a_second_ask() {
    let home = work_day();
    // A later day update writes the same ask again, with no recheck link.
    for _ in 0..2 {
        step(
            &home,
            NOW,
            &["--status", "blocked", "--needs-you", "which branch?"],
        );
    }
    let asked: Vec<Value> = rows(&home, "workday.question")
        .iter()
        .map(|row| row["action"].clone())
        .collect();
    assert_eq!(asked, [json!("add")]);
}

#[test]
fn day_end_counts_every_planned_step_also_the_ones_never_started() {
    let home = work_day();
    step(&home, NOW, &["--status", "done"]);
    let plan = home.json(NOW, &["day", "run", "--json"]);
    let planned = plan["steps"].as_array().unwrap().len() as u64;
    for name in ["/alpha", "/beta", "/gamma"] {
        let listed = plan["steps"].as_array().unwrap();
        assert!(
            listed.iter().any(|step| step["step"] == name),
            "{name}: {plan}"
        );
    }
    let (code, out, err) = home.run_with(NOW, &[EVENTS_ON], &["day", "end"]);
    assert_eq!(code, 0, "{out}{err}");
    let end = rows(&home, "workday.end")
        .into_iter()
        .find(|row| row["action"] == "end")
        .unwrap();
    for (field, want) in [
        ("steps_done", 1),
        ("steps_waiting", planned - 1),
        ("steps_failed", 0),
        ("steps_blocked", 0),
    ] {
        assert_eq!(end[field], want, "{field}: {end}");
    }
}

#[test]
fn the_ask_lock_is_not_a_change_for_the_web_app() {
    assert!(careerbrew_web::version::CHANGE_SKIP.contains(&"telemetry-ask.lock"));
}

/// The text of every `.rs` file of the program, tests left out.
fn program() -> Vec<String> {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut folders: Vec<_> = fs::read_dir(crates)
        .unwrap()
        .map(|entry| entry.unwrap().path().join("src"))
        .filter(|path| path.is_dir())
        .collect();
    let mut texts = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|x| x == "rs")
                // Fixture programs deliberately construct private examples.
                && !path.ends_with("vault/src/synthetic.rs")
                && !path.ends_with("live/src/synthetic.rs")
                && !path.ends_with("exercise-fixture-runner.rs")
            {
                texts.push(fs::read_to_string(path).unwrap());
            }
        }
    }
    texts
}

/// The text literal that follows `before`, past any white space.
fn literals<'a>(text: &'a str, before: &str) -> impl Iterator<Item = &'a str> {
    let parts: Vec<&str> = text.split(before).skip(1).collect();
    parts.into_iter().filter_map(|rest| {
        let rest = rest.trim_start().strip_prefix('"')?;
        rest.split_once('"').map(|(name, _)| name)
    })
}

// Only accept literal results, including both branches of a choice and
// the string constructors used by the CLI and web event writers.
fn fixed_action(expr: &syn::Expr, found: &mut std::collections::BTreeSet<String>) -> bool {
    use syn::Expr;
    match expr {
        Expr::Lit(lit) => {
            let syn::Lit::Str(id) = &lit.lit else {
                return false;
            };
            let id = id.value();
            if !careerbrew_reports::allowlists::ACTIONS.contains(&id.as_str()) {
                return false;
            }
            found.insert(id);
            true
        }
        Expr::Call(call) if call.args.len() == 1 => {
            string_constructor(&call.func) && fixed_action(&call.args[0], found)
        }
        Expr::MethodCall(call) if call.method == "into" && call.args.is_empty() => {
            fixed_action(&call.receiver, found)
        }
        Expr::If(choice) => {
            fixed_block(&choice.then_branch, found)
                && choice
                    .else_branch
                    .as_ref()
                    .is_some_and(|(_, other)| fixed_action(other, found))
        }
        Expr::Block(block) => fixed_block(&block.block, found),
        Expr::Match(choice) => choice.arms.iter().all(|arm| fixed_action(&arm.body, found)),
        _ => false,
    }
}

fn fixed_block(block: &syn::Block, found: &mut std::collections::BTreeSet<String>) -> bool {
    matches!(block.stmts.as_slice(), [syn::Stmt::Expr(value, None)] if fixed_action(value, found))
}

// Walk token groups so macro arguments (vec! and json!) are inspected too.
// Ignore comments, string contents and similarly named non-event records.
fn check_emissions(
    stream: proc_macro2::TokenStream,
    inside: bool,
    found: &mut std::collections::BTreeSet<String>,
) -> Result<(), String> {
    use proc_macro2::{Delimiter, TokenTree};
    let tokens: Vec<_> = stream.into_iter().collect();
    // Change::Save can carry event: Some(event). Its two possible vectors
    // live in sibling brace groups of the same let statement.
    let mut event_choice = false;
    for (i, token) in tokens.iter().enumerate() {
        if matches!(token, TokenTree::Punct(p) if p.as_char() == ';') {
            event_choice = false;
        } else if matches!(&tokens[i..],
            [TokenTree::Ident(binding), TokenTree::Ident(name), TokenTree::Punct(eq), TokenTree::Ident(choice), ..]
            if binding == "let" && name == "event" && eq.as_char() == '=' && choice == "if"
        ) {
            event_choice = true;
        }
        let TokenTree::Group(group) = token else {
            continue;
        };
        let previous = |n| {
            i.checked_sub(n)
                .and_then(|j| tokens.get(j))
                .filter(|t| !matches!(t, TokenTree::Group(_)))
                .map(ToString::to_string)
        };
        let name = previous(1).unwrap_or_default();
        // The inbox and LinkedIn event helpers start with a fixed event
        // name. transcript::event takes a feed object instead.
        let named_event = name == "event"
            && matches!(
                group.stream().into_iter().next(),
                Some(TokenTree::Literal(_))
            );
        let call = group.delimiter() == Delimiter::Parenthesis
            && (name == "emit" || name.starts_with("emit_") || named_event);
        let staged = (name == "push" && previous(3).as_deref() == Some("events"))
            || (name == "Some" && previous(3).as_deref() == Some("event"))
            || (name == "!"
                && previous(2).as_deref() == Some("vec")
                && ((matches!(previous(4).as_deref(), Some("fields" | "events"))
                    && previous(3).as_deref() == Some(":"))
                    || (group.stream().to_string().starts_with("(\"action\",")
                        && previous(4).as_deref() == Some("fields"))));
        // In event("cli.run", timestamp, ...), the arguments are not a
        // field tuple. Still descend into the call to check its fields.
        let tuple = group.delimiter() == Delimiter::Parenthesis
            && !matches!(
                i.checked_sub(1).and_then(|j| tokens.get(j)),
                Some(TokenTree::Ident(_))
            );
        if inside && (tuple || group.delimiter() == Delimiter::Brace) {
            let mut parts = group.stream().into_iter();
            while let Some(token) = parts.next() {
                let TokenTree::Literal(key) = token else {
                    continue;
                };
                let Ok(key) = syn::parse_str::<syn::LitStr>(&key.to_string()) else {
                    continue;
                };
                let sep = if group.delimiter() == Delimiter::Brace {
                    ':'
                } else {
                    ','
                };
                if !matches!(parts.next(),Some(TokenTree::Punct(p)) if p.as_char()==sep) {
                    continue;
                }
                let value: proc_macro2::TokenStream = parts
                    .by_ref()
                    .take_while(|t| !matches!(t,TokenTree::Punct(p) if p.as_char()==','))
                    .collect();
                let key = key.value();
                if key == "action" {
                    if !syn::parse2(value.clone()).is_ok_and(|expr| fixed_action(&expr, found)) {
                        return Err(format!("dynamic or unknown action: {value}"));
                    }
                } else if text_field(&key, &value) && !allowed_text(&key) {
                    return Err(format!("unapproved text field {key}: {value}"));
                }
                if sep == ',' {
                    break;
                }
            }
        }
        let branch = event_choice && group.delimiter() == Delimiter::Brace;
        check_emissions(group.stream(), inside || call || staged || branch, found)?;
    }
    Ok(())
}

fn string_constructor(func: &syn::Expr) -> bool {
    let syn::Expr::Path(path) = func else {
        return false;
    };
    let name = path.path.segments.last().unwrap().ident.to_string();
    [
        "Id", "Str", "str", "S", "Text", "quoted", "quote", "text", "s", "key", "ckey",
    ]
    .contains(&name.as_str())
}

fn text_field(key: &str, value: &proc_macro2::TokenStream) -> bool {
    use syn::Expr;
    match syn::parse2::<Expr>(value.clone()) {
        Ok(Expr::Lit(lit)) => matches!(lit.lit, syn::Lit::Str(_)),
        Ok(Expr::Call(call)) => string_constructor(&call.func),
        Ok(Expr::Macro(_) | Expr::If(_) | Expr::Match(_)) => true,
        // Bare variables have no type at the call site. Only the known
        // counters and booleans can use that form without a text key.
        Ok(Expr::Path(_) | Expr::Reference(_)) => !matches!(
            key,
            "ms" | "duration_ms"
                | "seconds"
                | "hours"
                | "share"
                | "score"
                | "live"
                | "changed"
                | "unknown"
                | "failed"
                | "interval"
                | "closed"
                | "open"
                | "fast_forwarded"
                | "not_touched"
                | "traps"
                | "ok"
                | "prs"
                | "questions"
        ),
        _ => false,
    }
}

fn allowed_text(key: &str) -> bool {
    use careerbrew_setup::value::{from_canon, to_canon};
    let probe = json!({(key): "webroute"});
    from_canon(&careerbrew_vault::events::clean(&to_canon(&probe)).unwrap()) == probe
}

#[test]
fn staged_project_actions_must_be_fixed_in_both_branches() {
    let source = r#"
        let event = if command == "work.project.gate" {
            vec![("action", quoted("gate")), ("status", quoted("ok"))]
        } else {
            vec![("action", quoted("quiz")), ("status", quoted("ok"))]
        };
        Some(Change::Save { yaml, out, event: Some(event) })
    "#;
    let mut found = std::collections::BTreeSet::new();
    check_emissions(source.parse().unwrap(), false, &mut found).unwrap();
    assert_eq!(found, ["gate", "quiz"].map(String::from).into());
    for action in [r#"quoted("gate")"#, r#"quoted("quiz")"#] {
        let bad = source.replace(action, "quoted(name)");
        let error = check_emissions(bad.parse().unwrap(), false, &mut found).unwrap_err();
        assert!(error.contains("dynamic or unknown action"), "{error}");
    }
}

#[test]
fn command_and_action_ids_survive_the_log_and_the_sender() {
    use careerbrew_reports::{allowlists, telemetry};
    let names = telemetry::command_names();
    for name in ["day.log", "telemetry.send", "review"] {
        assert!(names.contains(name));
    }
    assert!(!names.contains("nope.nope"));
    for &name in allowlists::USER_COMMANDS {
        assert!(name == "start" || names.contains(name), "{name}");
    }
    let mut actions = std::collections::BTreeSet::new();
    check_emissions(
        r#"let events = vec![event("cli.run", "1970-01-02T00:00:00Z", "start")];
           transcript::event(&json!({"id": stamp, "title":"bad"}), "chat");
           let events = vec![json!({"id":"incoming"})];
           emit(root, "workday.update", json!({"seconds":seconds}));"#
            .parse()
            .unwrap(),
        false,
        &mut actions,
    )
    .unwrap();
    for bad in [
        r#"emit(root, "day.inbox.accept", vec![("kind", Canon::Str(kind))]);"#,
        r#"events.push(event("work.project", vec![("action", name)]));"#,
        r#"emit(ctx, "work.project", &[("action", name)]);"#,
        r#"emit_json(ctx, "work.project", &[("action", quoted("private"))]);"#,
        r#"emit(root, "work.session", json!({"title":"private"}));"#,
        r#"emit(ctx, "work.project", &[("title", name)]);"#,
    ] {
        assert!(
            check_emissions(bad.parse().unwrap(), false, &mut actions).is_err(),
            "{bad}"
        );
    }
    let errors: Vec<_> = program()
        .into_iter()
        .filter(|text| text.contains("emit") || text.contains("event"))
        .filter_map(|text| check_emissions(text.parse().unwrap(), false, &mut actions).err())
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    for id in [
        "add", "set", "remove", "import", "update", "handoff", "close", "gate", "quiz",
    ] {
        assert!(actions.contains(id), "{id}");
    }
    for action in actions {
        let fields = json!({"action":action,"status":"ok"});
        let row = careerbrew_vault::events::record(
            "work.project",
            &careerbrew_setup::value::to_canon(&fields),
            &stamp(),
            "0.1.0",
        )
        .unwrap();
        let row = careerbrew_setup::value::from_canon(&row);
        let got = telemetry::to_event(&row, INSTALL, YES);
        for key in ["action", "status"] {
            assert_eq!(row[key], fields[key]);
            assert_eq!(got["properties"][key], fields[key]);
        }
    }
}

/// The sender finds a word with a sorted search: a word out of order is lost.
#[test]
fn every_telemetry_list_is_sorted_without_repeats() {
    use careerbrew_reports::allowlists as lists;
    for (name, list) in [
        ("event names", lists::EVENT_NAMES),
        ("statuses", lists::STATUSES),
        ("source kinds", lists::SOURCE_KINDS),
        ("tiers", lists::TIERS),
        ("view routes", lists::VIEW_ROUTES),
        ("web acts", lists::WEB_ACTS),
        ("actions", lists::ACTIONS),
        ("step errors", lists::STEP_ERRORS),
        ("errors", lists::ERRORS),
        ("user commands", lists::USER_COMMANDS),
    ] {
        for pair in list.windows(2) {
            assert!(pair[0] < pair[1], "{name}: {pair:?}");
        }
    }
}

#[test]
fn every_literal_event_name_the_program_emits_is_listed() {
    use careerbrew_reports::allowlists::EVENT_NAMES;
    let mut names = Vec::new();
    for text in program() {
        for before in ["emit(ctx,", "emit_json(ctx,", "emit_json(\n        ctx,"] {
            names.extend(literals(&text, before).map(str::to_owned));
        }
    }
    assert!(names.len() > 5, "{names:?}");
    for name in names {
        assert!(EVENT_NAMES.contains(&name.as_str()), "event {name}");
    }
}

/// Setup's trap, run from a copy outside the checkout.
fn trap(home: &Home, path: &str) -> std::process::Output {
    let folder = home.base.join("trap");
    fs::create_dir_all(&folder).unwrap();
    let script = folder.join("s.sh");
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/telemetry-install.sh");
    fs::write(
        &script,
        format!(
            "set -euo pipefail\nsource \"{}\"\ntelemetry_install_begin\nexit 7\n",
            source.display()
        ),
    )
    .unwrap();
    std::process::Command::new("/bin/bash")
        .arg(script)
        .env_clear()
        .env("PATH", path)
        .env("HOME", &folder)
        .current_dir(&folder)
        .output()
        .unwrap()
}

fn command(path: &std::path::Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn the_setup_trap_keeps_the_exit_code_and_uses_only_the_checkout_command() {
    let bare = Home::new(&[]);
    let got = trap(&bare, "/usr/bin:/bin");
    assert_eq!(got.status.code(), Some(7));
    assert!(got.stdout.is_empty() && got.stderr.is_empty(), "{got:?}");
    let files: Vec<_> = fs::read_dir(bare.base.join("trap"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(files, ["s.sh"]);

    let own = Home::new(&[]);
    let called = own.base.join("called");
    let body = format!(
        "[ \"$CAREERBREW_NATIVE_REPO\" = \"$PWD\" ] || exit 91\necho \"$@\" > \"{}\"\nexit 3",
        called.display()
    );
    command(
        &own.base.join("trap/target/release/careerbrew-native"),
        &body,
    );
    assert_eq!(trap(&own, "/usr/bin:/bin").status.code(), Some(7));
    let line = fs::read_to_string(&called).unwrap();
    let started = line
        .strip_prefix("telemetry record-install --started ")
        .and_then(|rest| rest.strip_suffix(" --ok false\n"))
        .unwrap_or_else(|| panic!("{line}"));
    assert_eq!(started.len(), 13, "{line}");
    assert!(started.bytes().all(|b| b.is_ascii_digit()), "{line}");

    let other = Home::new(&[]);
    let called = other.base.join("called");
    let body = format!("echo \"$@\" > \"{}\"", called.display());
    command(&other.base.join("bin/careerbrew"), &body);
    command(&other.base.join("trap/.venv/bin/careerbrew"), &body);
    let path = format!("{}:/usr/bin:/bin", other.base.join("bin").display());
    assert_eq!(trap(&other, &path).status.code(), Some(7));
    assert!(!called.exists(), "a stale launcher can write other data");
}
