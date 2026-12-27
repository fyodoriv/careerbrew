//! Part C of the unit test map (#2088): what no single command shows. The web
//! controls of the day watcher signal real children of the test (#1498), and a
//! PM send goes to a fake sender. No test reaches Slack. Synthetic data only.
mod port_home;

use careerbrew_vault::transfer::Context;
use careerbrew_web::http::Request;
use careerbrew_web::pm_send::{decide, deliver, Route};
use careerbrew_web::server::Outcome;
use careerbrew_workexec::watch::LOOP_LOCK;
use port_home::Home;
use serde_json::json;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Mutex, MutexGuard};

const NOW: &str = "2026-11-20T10:00";

/// Both tests set the process environment.
fn env() -> MutexGuard<'static, ()> {
    static ENV: Mutex<()> = Mutex::new(());
    ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A child that names each signal it gets and ends when its flag file goes.
struct Listener(Child, BufReader<ChildStdout>, PathBuf);

impl Listener {
    fn new(flag: PathBuf) -> Self {
        std::fs::write(&flag, "").unwrap();
        let script =
            "trap 'echo term' TERM; trap 'echo usr1' USR1; trap 'echo usr2' USR2; echo ready; \
                      while [ -e \"$0\" ]; do sleep 0.05; done; echo end";
        let mut child = Command::new("/bin/sh")
            .args(["-c", script])
            .arg(&flag)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut out = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        assert_eq!(line, "ready\n");
        Listener(child, out, flag)
    }

    /// What the child said from the start to its end.
    fn heard(&mut self) -> String {
        std::fs::remove_file(&self.2).unwrap();
        let mut said = String::new();
        self.1.read_to_string(&mut said).unwrap();
        assert!(said.ends_with("end\n"), "{said:?}");
        said
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn each_web_control_signals_the_live_loop_and_not_the_old_pid() {
    let _held = env();
    // `off` waits for the held watcher lock to open, so it takes ten seconds.
    for (control, signal) in [
        ("on", "usr1"),
        ("off", "term"),
        ("pause", "usr1"),
        ("resume", "usr1"),
        ("reload", "usr2"),
    ] {
        let home = Home::new(&[]);
        let mut live = Listener::new(home.base.join("live"));
        let mut other = Listener::new(home.base.join("other"));
        let state = format!("{{\"state\": \"on\", \"pid\": {}}}", other.0.id());
        home.write("day/watch.json", &state);
        home.write("day/watch.lock", "");
        home.write(LOOP_LOCK, &live.0.id().to_string());
        // The watcher and its loop hold their locks.
        let locks = ["day/watch.lock", LOOP_LOCK].map(|name| {
            let file = std::fs::File::open(home.data.join(name)).unwrap();
            file.lock().unwrap();
            file
        });
        let request = Request {
            method: "POST".into(),
            target: format!("/api/watch/{control}"),
            headers: vec![
                ("Host".into(), "127.0.0.1:4173".into()),
                ("X-Careerbrew-Token".into(), "synthetic-token".into()),
                ("Content-Type".into(), "application/json".into()),
                ("Content-Length".into(), "2".into()),
            ],
            http09: false,
        };
        let Outcome::Answer(response) = home.front(NOW).handle(&request, b"{}") else {
            panic!("{control} went to Python");
        };
        assert_eq!(response.status, 200, "{control}");
        assert_eq!(live.heard(), format!("{signal}\nend\n"), "{control}");
        assert_eq!(other.heard(), "end\n", "{control}");
        drop(locks);
    }
}

#[test]
fn a_failed_event_write_keeps_the_sent_answer_and_its_mark() {
    let _held = env();
    let home = Home::new(&[
        ("settings.yaml", "pm_slack: '#synthetic'\n"),
        (
            "work/connectors.yaml",
            "connectors:\n- {kind: slack, token: 'env:CB_SYNTH_SLACK'}\n",
        ),
    ]);
    // A folder in the log's place: each event write fails.
    std::fs::create_dir_all(home.data.join("logs/events.jsonl")).unwrap();
    // `front` sets the environment of this home.
    drop(home.front(NOW));
    // A shell that turns the log off would skip the write this test needs.
    std::env::set_var("CAREERBREW_EVENTS", "on");
    let ctx = Context::from_env().unwrap();
    let route = Route {
        proxied: false,
        allowed: Some(None),
    };
    let body = json!({"text": "Synthetic update.", "to": "#synthetic"});
    let secret = |_: &str| Some("synthetic".to_owned());
    let mut calls = 0;
    let mut post = || {
        let decided = decide(&ctx, body.as_object().unwrap(), &route, &secret);
        let answer = match decided.expect("native") {
            Ok(message) => deliver(&ctx, &message, &mut |_, _, _| {
                calls += 1;
                Ok(b"{\"ok\": true}".to_vec())
            }),
            Err(refusal) => Err(refusal),
        };
        match answer {
            Ok(sent) => (200, careerbrew_web::json::dumps(&sent)),
            Err(refusal) => refusal,
        }
    };
    let (status, text) = post();
    assert_eq!(status, 200, "{text}");
    assert!(!text.contains("warning"), "{text}");
    let (status, text) = post();
    assert_eq!(status, 409, "{text}");
    assert!(text.contains("already sent to #synthetic"), "{text}");
    assert_eq!(calls, 1);
}
