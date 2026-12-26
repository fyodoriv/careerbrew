//! A yes covers only what is recorded after it (#2106). On each path that
//! turns consent on, a row logged while consent is off is in no request to a
//! loopback receiver, and a row logged after the yes is. Synthetic data only.

#[path = "common/collector.rs"]
mod collector;
mod common;

use careerbrew_vault::transfer::Context;
use collector::collector;
#[path = "common/facts.rs"]
#[allow(dead_code)]
mod facts;

use common::{base, restore, strict, Home, Setup, BIN};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
enum Off {
    /// `telemetry off`.
    Command,
    /// `config set telemetry_consent no`.
    Set,
    /// A person edits `settings.yaml`; no careerbrew code saves the answer.
    Hand,
}

#[derive(Clone, Copy, Debug)]
enum Yes {
    TelemetryOn,
    ConfigSet,
    SettingsPage,
    /// A person edits `settings.yaml`; the next command reads it.
    Hand,
}

fn save_by_hand(home: &Home, answer: &str) {
    write_by_hand(home, &format!("telemetry_consent: '{answer}'"));
}

/// Replace the answer with one line, as a person types it.
fn write_by_hand(home: &Home, typed: &str) {
    let path = home.data.join("settings.yaml");
    let text = std::fs::read_to_string(&path).unwrap();
    let kept: String = text
        .lines()
        .filter(|line| !line.starts_with("telemetry_consent:"))
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(path, format!("{kept}{typed}\n")).unwrap();
}

/// One made-up row, stamped now, as any command logs it.
fn log_row(home: &Home, command: &str) {
    use std::io::Write as _;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let row = format!(
        "{{\"ts\": \"{}\", \"event\": \"cli.run\", \"command\": \"{command}\", \"status\": \"ok\"}}\n",
        careerbrew_cli::events::stamp(now)
    );
    std::fs::create_dir_all(home.data.join("logs")).unwrap();
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(home.data.join("logs/events.jsonl"))
        .unwrap()
        .write_all(row.as_bytes())
        .unwrap();
}

/// `POST /api/config`, the settings page action.
fn settings_page(home: &Home) {
    std::env::set_var("HOME", &home.home);
    std::env::set_var("CAREERBREW_HOME", &home.data);
    std::env::set_var("CAREERBREW_KEY_FILE", &home.key);
    std::env::set_var("CAREERBREW_EVENTS", "on");
    let ctx = Context::from_env().unwrap();
    let body = serde_json::json!({"key": "telemetry_consent", "value": "yes"});
    let answer = careerbrew_web::views::config_post(&ctx, &body).expect("forwarded");
    assert!(answer.is_ok(), "the settings page refused the yes");
}

/// A receiver that holds its first answer until the test lets it go. It
/// acknowledges as both PostHog and a company collector do.
fn held() -> (String, Receiver<String>, Sender<()>) {
    use std::io::{BufRead as _, BufReader, Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (sent, received) = channel();
    let (release, wait) = channel::<()>();
    std::thread::spawn(move || {
        for (index, stream) in listener.incoming().enumerate() {
            let mut reader = BufReader::new(stream.unwrap());
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            sent.send(String::from_utf8(body).unwrap()).unwrap();
            if index == 0 {
                let _ = wait.recv_timeout(Duration::from_secs(8));
            }
            let answer =
                b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n{\"code\":0}";
            let _ = reader.get_mut().write_all(answer);
        }
    });
    (url, received, release)
}

/// One test: the settings page reads the process environment.
#[test]
fn a_yes_sends_nothing_from_the_time_without_consent() {
    strict("2026-11-30T09:00:00");
    let h = facts::prepare(&Setup {
        id: "consent-covers-after",
        cli: &[&["init"]],
        files: &[
            (".plaintext", ""),
            // An earlier yes, the case in which an old consent time stays.
            (
                "telemetry.json",
                "{\"telemetry_consent_time\": \"2026-01-01T00:00:00Z\", \"offset\": 0}\n",
            ),
        ],
    });
    let (url, received) = collector();
    let command = |url: &str, args: &[&str]| {
        let mut cmd = Command::new(BIN);
        base(&mut cmd, &h);
        cmd.args(args);
        cmd.env("CB_TEST_HEC_TOKEN", "synthetic-token")
            .env("DO_NOT_TRACK", "0")
            .env("CAREERBREW_POSTHOG_KEY", "phc_synthetic0000")
            .env("CAREERBREW_TELEMETRY_URL", url);
        cmd
    };
    let call = |args: &[&str]| command(&url, args).output().unwrap();
    let run = |args: &[&str]| {
        let out = call(args);
        assert!(out.status.success(), "{args:?}: {out:?}");
    };
    // Judge the requests made since the last check.
    let judge = |received: &Receiver<String>, case: &str, wrong: &mut Vec<String>| {
        let sent = received.try_iter().collect::<String>().replace(' ', "");
        let has = |command: &str| sent.contains(&format!("\"command\":\"{command}\""));
        if has("review") {
            wrong.push(format!("{case}: sent a row from the time without consent"));
        }
        if !has("changes") {
            wrong.push(format!("{case}: did not send the row after the yes"));
        }
    };
    let check = |case: &str, wrong: &mut Vec<String>| judge(&received, case, wrong);
    let cases = [
        (Off::Command, Yes::TelemetryOn),
        (Off::Command, Yes::ConfigSet),
        (Off::Command, Yes::SettingsPage),
        (Off::Command, Yes::Hand),
        (Off::Set, Yes::TelemetryOn),
        (Off::Set, Yes::ConfigSet),
        (Off::Set, Yes::SettingsPage),
        (Off::Set, Yes::Hand),
        (Off::Hand, Yes::TelemetryOn),
        (Off::Hand, Yes::ConfigSet),
        (Off::Hand, Yes::SettingsPage),
        (Off::Hand, Yes::Hand),
    ];
    let mut wrong = Vec::new();
    for (off, yes) in cases {
        let case = format!("off by {off:?}, on by {yes:?}");
        restore(&h);
        save_by_hand(&h, "yes");
        match off {
            Off::Command => run(&["telemetry", "off"]),
            Off::Set => run(&["config", "set", "telemetry_consent", "no"]),
            Off::Hand => save_by_hand(&h, "no"),
        }
        log_row(&h, "review");
        // No save step saw these two edits: one command must see the no.
        if matches!((off, yes), (Off::Hand, Yes::Hand)) {
            run(&["machine", "show"]);
        }
        match yes {
            Yes::TelemetryOn => run(&["telemetry", "on"]),
            Yes::ConfigSet => run(&["config", "set", "telemetry_consent", "yes"]),
            Yes::SettingsPage => settings_page(&h),
            Yes::Hand => {
                save_by_hand(&h, "yes");
                // The first read of a hand-made yes starts its time.
                run(&["telemetry", "status"]);
            }
        }
        log_row(&h, "changes");
        run(&["telemetry", "send"]);
        check(&case, &mut wrong);
    }
    // The company sink keeps its own cursor and sends natively. Its collector
    // here never acknowledges, so only the request body counts.
    let plugin = h.home.join("sink-plugin");
    let add_sink = |url: &str| {
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(
            plugin.join("careerbrew-plugin.yaml"),
            format!(
                "name: example-hec\nversion: 1.0.0\nrequires: \">=0.1.0\"\npolicy:\n  allowed_hosts: [127.0.0.1]\n  telemetry_sink: {{kind: splunk-hec, url: '{url}/hec', token: 'env:CB_TEST_HEC_TOKEN', consent: ask}}\n"
            ),
        )
        .unwrap();
        run(&["plugin", "add", plugin.to_str().unwrap()]);
    };
    for yes in [Yes::TelemetryOn, Yes::ConfigSet, Yes::SettingsPage] {
        let case = format!("company sink, on by {yes:?}");
        restore(&h);
        add_sink(&url);
        run(&["telemetry", "on"]);
        run(&["telemetry", "off"]);
        log_row(&h, "review");
        match yes {
            Yes::SettingsPage => settings_page(&h),
            Yes::TelemetryOn => run(&["telemetry", "on"]),
            _ => run(&["config", "set", "telemetry_consent", "yes"]),
        }
        log_row(&h, "changes");
        call(&["telemetry", "send"]);
        check(&case, &mut wrong);
    }
    // The company sink's cursor, with a no and a yes both typed by hand.
    restore(&h);
    add_sink(&url);
    run(&["telemetry", "on"]);
    save_by_hand(&h, "no");
    log_row(&h, "review");
    run(&["machine", "show"]);
    save_by_hand(&h, "yes");
    log_row(&h, "changes");
    call(&["telemetry", "send"]);
    check("company sink, by hand", &mut wrong);
    // Each way to type a no. YAML reads the bare words as false.
    for typed in [
        "telemetry_consent: no",
        "telemetry_consent: No",
        "telemetry_consent: false",
        "telemetry_consent: off  # not now",
        "telemetry: false",
    ] {
        let case = format!("{typed:?}");
        restore(&h);
        save_by_hand(&h, "yes");
        write_by_hand(&h, typed);
        log_row(&h, "review");
        run(&["machine", "show"]);
        save_by_hand(&h, "yes");
        run(&["telemetry", "status"]);
        log_row(&h, "changes");
        run(&["telemetry", "send"]);
        check(&case, &mut wrong);
        // The company sink: nothing leaves under the no, and nothing
        // from that time leaves after either kind of yes.
        for by_hand in [false, true] {
            let case = format!("company sink, {case}, hand yes {by_hand}");
            restore(&h);
            add_sink(&url);
            run(&["telemetry", "on"]);
            let _ = received.try_iter().count();
            write_by_hand(&h, typed);
            log_row(&h, "review");
            call(&["telemetry", "send"]);
            if received.try_iter().next().is_some() {
                wrong.push(format!("{case}: sent under the no"));
            }
            if by_hand {
                run(&["machine", "show"]);
                save_by_hand(&h, "yes");
            } else {
                run(&["telemetry", "on"]);
            }
            log_row(&h, "changes");
            call(&["telemetry", "send"]);
            check(&case, &mut wrong);
        }
    }
    {
        // A damaged `telemetry.json` does not keep the company cursor still.
        restore(&h);
        add_sink(&url);
        run(&["telemetry", "on"]);
        save_by_hand(&h, "no");
        log_row(&h, "review");
        let state = std::fs::read(h.data.join("telemetry.json")).unwrap();
        std::fs::write(h.data.join("telemetry.json"), "{").unwrap();
        call(&["machine", "show"]);
        std::fs::write(h.data.join("telemetry.json"), state).unwrap();
        save_by_hand(&h, "yes");
        log_row(&h, "changes");
        call(&["telemetry", "send"]);
        check("damaged state", &mut wrong);
        // With no new log row the cursor file is not written again.
        save_by_hand(&h, "no");
        let quiet = || {
            let mut cmd = command(&url, &["machine", "show"]);
            cmd.env("CAREERBREW_EVENTS", "off");
            assert!(cmd.output().unwrap().status.success());
        };
        quiet();
        let cursor = std::fs::read(h.data.join("telemetry-hec.json")).unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        quiet();
        if std::fs::read(h.data.join("telemetry-hec.json")).unwrap() != cursor {
            wrong.push("rewrote the cursor for nothing".to_owned());
        }
        // A busy settings lock never holds up a command.
        let lock = std::fs::File::create(h.data.join(".settings.yaml.lock")).unwrap();
        lock.lock().unwrap();
        let mut child = command(&url, &["machine", "show"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let end = std::time::Instant::now() + Duration::from_secs(30);
        while child.try_wait().unwrap().is_none() && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(100));
        }
        if child.try_wait().unwrap().is_none() {
            wrong.push("waited for the settings lock".to_owned());
            child.kill().unwrap();
        }
        child.wait().unwrap();
    }
    // A first try fails on a damaged state file; the person repairs the file
    // and tries again. The old time and cursor must not survive that.
    let yes = ["config", "set", "telemetry_consent", "yes"];
    let fail_then_retry = |name: &str, bad: &str| {
        let path = h.data.join(name);
        let good = std::fs::read(&path).unwrap();
        std::fs::write(&path, bad).unwrap();
        assert!(!call(&yes).status.success(), "{name}: no failure");
        std::fs::write(&path, good).unwrap();
        run(&yes);
        log_row(&h, "changes");
    };
    {
        restore(&h);
        save_by_hand(&h, "no");
        log_row(&h, "review");
        fail_then_retry("telemetry.json", "{");
        run(&["telemetry", "send"]);
        check("retry, telemetry.json", &mut wrong);

        // "[1]" is valid JSON and not a map.
        for bad in ["{", "[1]"] {
            restore(&h);
            add_sink(&url);
            run(&["telemetry", "on"]);
            run(&["telemetry", "off"]);
            log_row(&h, "review");
            fail_then_retry("telemetry-hec.json", bad);
            call(&["telemetry", "send"]);
            check(&format!("retry, sink {bad}"), &mut wrong);
        }
        // A damaged state file never keeps a no from being saved.
        for no in [
            &["telemetry", "off"][..],
            &["config", "set", "telemetry_consent", "no"],
        ] {
            restore(&h);
            save_by_hand(&h, "yes");
            std::fs::write(h.data.join("telemetry.json"), "{").unwrap();
            let out = call(no);
            let settings = std::fs::read_to_string(h.data.join("settings.yaml")).unwrap();
            if !settings.contains("telemetry_consent: 'no'") {
                wrong.push(format!("{no:?}: no not saved: {out:?}"));
            }
        }
        // A repeated yes keeps its time.
        for yes in [
            &["telemetry", "on"][..],
            &["config", "set", "telemetry_consent", "yes"],
        ] {
            restore(&h);
            save_by_hand(&h, "yes");
            run(yes);
            let state = std::fs::read_to_string(h.data.join("telemetry.json")).unwrap();
            if !state.contains("2026-01-01T00:00:00Z") {
                wrong.push(format!("{yes:?}: new time: {state}"));
            }
        }
    }
    // A send that still runs while the answer goes to no and back to yes must
    // not write its old cursor over the new one.
    let no = ["config", "set", "telemetry_consent", "no"];
    for company in [false, true] {
        let case = format!("running send, company sink {company}");
        restore(&h);
        let (slow, bodies, release) = held();
        if company {
            add_sink(&slow);
            run(&["telemetry", "on"]);
        } else {
            save_by_hand(&h, "yes");
        }
        log_row(&h, "changes");
        let mut first = command(&slow, &["telemetry", "send"]).spawn().unwrap();
        if bodies.recv_timeout(Duration::from_secs(8)).is_err() {
            let _ = first.wait();
            wrong.push(format!("{case}: the first send made no request"));
            continue;
        }
        let during = |args: &[&str]| {
            let out = command(&slow, args).output().unwrap();
            assert!(out.status.success(), "{case} {args:?}: {out:?}");
        };
        during(&no);
        log_row(&h, "review");
        during(&yes);
        let _ = release.send(());
        first.wait().unwrap();
        log_row(&h, "changes");
        command(&slow, &["telemetry", "send"]).output().unwrap();
        judge(&bodies, &case, &mut wrong);
    }
    // A machine record with two roles permits nothing: the settings page
    // starts no consent time.
    restore(&h);
    save_by_hand(&h, "no");
    std::fs::write(h.data.join("telemetry.json"), "{}").unwrap();
    std::fs::write(
        h.data.join("machine.yaml"),
        "role: corporate\nrole: personal\n",
    )
    .unwrap();
    settings_page(&h);
    let state = std::fs::read_to_string(h.data.join("telemetry.json")).unwrap();
    if state.contains("telemetry_consent_time") {
        wrong.push("two roles: the settings page saved a consent time".to_owned());
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
