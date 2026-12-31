//! `linkedin-mcp`: the read-only proxy in front of a made-up upstream, a
//! `/bin/sh` script. Never real `LinkedIn`; synthetic data only.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const CANARY: &str = "CANARY-LINKEDIN-ARG-7Q";

const UPSTREAM: &str = r#"#!/bin/sh
echo "pid $$" >>"$FAKE_LOG"
echo "argv $*" >>"$FAKE_LOG"
echo "env import=${IMPORT_FROM_BROWSER-unset} remote=$LINKEDIN_MCP_REMOTE_TOOLS updates=$LINKEDIN_MCP_CHECK_FOR_UPDATES" >>"$FAKE_LOG"
echo "overrides auto=${AUTO_IMPORT_FROM_BROWSER-unset} profile=${USER_DATA_DIR-unset} daemon=${DAEMON_ENABLED-unset} transport=${TRANSPORT-unset}" >>"$FAKE_LOG"
case "$*" in *--login|*--status) exit 0 ;; esac
[ "$FAKE_MODE" = ignore-term ] && trap '' TERM
# A grandchild, as the browser is.
[ "$FAKE_MODE" = ignore-term ] && { sleep 60 >/dev/null 2>&1 & echo "child $!" >>"$FAKE_LOG"; }
# This one keeps the output open.
[ "$FAKE_MODE" = holds-output ] && { sleep 20 2>/dev/null & echo "child $!" >>"$FAKE_LOG"; }
# A launcher that exits and leaves a child with the output.
[ "$FAKE_MODE" = leaves-child ] && { sleep 60 2>/dev/null </dev/null & echo "child $!" >>"$FAKE_LOG"; }
while IFS= read -r line; do
  printf 'got %s\n' "$line" >>"$FAKE_LOG"
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"initialize"'*)
      case "$FAKE_MODE" in
        slow-init) sleep 0.2 ;;
        gated-init) if [ "$id" = 0 ]; then
          printf '{"jsonrpc":"2.0","method":"notifications/message","params":{"level":"info","data":"starting"}}\n'
          while [ ! -f "$FAKE_LOG.release" ]; do sleep 0.05; done
        fi ;;
        stuck-init) exec sleep 60 ;;
        interrupt-init) sleep 0.2; kill -TERM "$PPID"; exec sleep 60 ;;
        fail-once) if [ ! -f "$FAKE_LOG.retry" ]; then
          touch "$FAKE_LOG.retry"
          printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32603,"message":"failed"}}\n' "$id"
          exit 1
        fi ;;
      esac
      printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id" ;;
    *'"tools/list"'*)
      [ "$FAKE_MODE" = odd-list ] && { printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":"all"}}\n' "$id"; continue; }
      [ "$FAKE_MODE" = null-list ] && { printf '{"jsonrpc":"2.0","id":%s,"result":null}\n' "$id"; continue; }
      [ "$FAKE_MODE" = recorded-list ] && { printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":%s,"nextCursor":null}}\n' "$id" "$FAKE_TOOLS"; continue; }
      echo 'Downloading chromium...'
      echo '[1, 2]'
      printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"search_jobs"},{"name":"send_message"},{"name":"get_feed"}]}}\n' "$id" ;;
    *'"tools/call"'*)
      case "$FAKE_MODE" in crash-on-call|leaves-child) exit 3 ;; esac
      [ "$FAKE_MODE" = answer-one-then-crash ] && [ "$id" = 2 ] && exit 3
      # Ends its side first, then waits for the end of its input.
      [ "$FAKE_MODE" = closes-output ] && { exec >&-; cat >/dev/null; echo eof >>"$FAKE_LOG"; exit 0; }
      [ "$FAKE_MODE" = slow-after-close ] && { trap '' TERM; exec >&-; while :; do sleep 1; done; }
      printf '{"jsonrpc":"2.0","id":%s,"result":{"done":true}}\n' "$id"
      [ "$FAKE_MODE" = exit-after-answer ] && exit 0 ;;
    *'"id":"s1"'*) : ;;
    *'"id"'*) printf '{"jsonrpc":"2.0","id":%s,"result":{}}\n' "$id" ;;
  esac
done
if [ "$FAKE_MODE" = ignore-term ]; then while :; do sleep 1; done; fi
"#;

struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("data")).unwrap();
        std::fs::write(dir.path().join("data/.plaintext"), "").unwrap();
        std::fs::write(dir.path().join("upstream.sh"), UPSTREAM).unwrap();
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn command(&self, mode: &str, env: &[(&str, &str)]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_careerbrew-native"));
        command
            .args(["linkedin-mcp", mode])
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.path("home"))
            .env("XDG_DATA_HOME", self.path("xdg"))
            .env(
                "CAREERBREW_HOME",
                careerbrew_vault::test_home::marked(self.path("data")),
            )
            .env("CAREERBREW_EVENTS", "on")
            .env("DO_NOT_TRACK", "1")
            .env(
                "CAREERBREW_LINKEDIN_UPSTREAM",
                format!("/bin/sh '{}'", self.path("upstream.sh").display()),
            )
            .env("CAREERBREW_LINKEDIN_MIN_GAP", "0")
            .env("FAKE_LOG", self.path("fake.log"))
            .envs(env.iter().copied());
        command
    }

    /// Send `lines`, close stdin, and wait.
    fn serve(&self, lines: &[String], env: &[(&str, &str)]) -> Output {
        let mut child = self
            .command("serve", env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        for line in lines {
            writeln!(input, "{line}").unwrap();
        }
        drop(input);
        ended(child)
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap_or_default()
    }
}

/// The proxy's output; one that does not end fails the test, never hangs it.
fn ended(child: Child) -> Output {
    let id = child.id().to_string();
    let (said, hear) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = said.send(child.wait_with_output());
    });
    let Ok(output) = hear.recv_timeout(Duration::from_secs(30)) else {
        let _ = Command::new("/bin/kill").args(["-9", &id]).status();
        panic!("the proxy did not end");
    };
    output.unwrap()
}

/// The proxy's first answer; a proxy that says nothing fails, never hangs.
fn first_line(child: &mut Child) -> String {
    let output = child.stdout.take().unwrap();
    let (said, hear) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = BufReader::new(output).read_line(&mut line);
        let _ = said.send(line);
    });
    hear.recv_timeout(Duration::from_secs(20))
        .expect("no answer from the proxy")
}

/// True when the process is still there after 5 s.
fn alive(pid: &str) -> bool {
    (0..50).all(|_| {
        let there = Command::new("/bin/kill")
            .args(["-0", pid])
            .output()
            .unwrap()
            .status
            .success();
        if there {
            std::thread::sleep(Duration::from_millis(100));
        }
        there
    })
}

fn request(id: u32, method: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method}).to_string()
}

fn call(id: u32, name: &str) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
           "params": {"name": name, "arguments": {"text": CANARY}}})
    .to_string()
}

fn replies(output: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn by_id(replies: &[Value], id: u32) -> &Value {
    replies.iter().find(|reply| reply["id"] == id).unwrap()
}

fn refusal(reply: &Value, code: i32, words: &str) {
    assert_eq!(reply["error"]["code"], code, "{reply}");
    let message = reply["error"]["message"].as_str().unwrap();
    assert!(message.contains(words), "{message}");
}

#[test]
fn discovery_and_refusals_start_nothing() {
    for _ in 0..10 {
        let home = Home::new();
        let output = home.serve(
            &[
                request(1, "initialize"),
                request(2, "ping"),
                request(3, "tools/list"),
                call(4, "send_message"),
                call(5, "unknown"),
            ],
            &[],
        );
        assert!(output.status.success());
        let answers = replies(&output);
        assert_eq!(answers.len(), 5);
        assert_eq!(
            by_id(&answers, 1)["result"]["capabilities"],
            json!({"tools":{}})
        );
        assert_eq!(by_id(&answers, 2)["result"], json!({}));
        assert_eq!(
            by_id(&answers, 3)["result"]["tools"]
                .as_array()
                .unwrap()
                .len(),
            11
        );
        refusal(by_id(&answers, 4), -32602, "read-only");
        refusal(by_id(&answers, 5), -32602, "allowlist");
        assert!(!home.path("fake.log").exists());
        assert!(!home.path("xdg").exists());
        let events = home.read("data/logs/events.jsonl");
        assert!(events.contains("linkedin.list"));
        assert!(!events.contains("linkedin.start"));
    }
}

#[test]
fn a_hundred_pipelined_sessions_keep_both_calls_through_eof() {
    for _ in 0..100 {
        let home = Home::new();
        let output = home.serve(
            &[
                request(1, "initialize"),
                call(2, "search_jobs"),
                call(3, "get_job_details"),
            ],
            &[],
        );
        assert!(output.status.success(), "{output:?}");
        let answers = replies(&output);
        assert_eq!(answers.len(), 3);
        for id in [2, 3] {
            assert_eq!(by_id(&answers, id)["result"]["done"], true);
        }
        let log = home.read("fake.log");
        assert_eq!(log.matches("pid ").count(), 1);
        let methods: Vec<_> = log
            .lines()
            .filter_map(|s| s.strip_prefix("got "))
            .map(|s| serde_json::from_str::<Value>(s).unwrap()["method"].clone())
            .collect();
        assert_eq!(
            json!(methods),
            json!([
                "initialize",
                "notifications/initialized",
                "tools/call",
                "tools/call"
            ])
        );
        assert_eq!(
            home.read("data/logs/events.jsonl")
                .matches("linkedin.start")
                .count(),
            1
        );
    }
}

#[test]
fn cancel_during_start_removes_only_the_waiting_call() {
    let home = Home::new();
    let cancel =
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}});
    let output = home.serve(
        &[
            call(1, "search_jobs"),
            call(2, "get_job_details"),
            cancel.to_string(),
        ],
        &[("FAKE_MODE", "slow-init")],
    );
    assert!(output.status.success());
    let answers = replies(&output);
    assert_eq!(answers.len(), 1);
    assert_eq!(by_id(&answers, 2)["result"]["done"], true);
    assert!(!home.read("fake.log").contains("search_jobs"));
}

fn interactive(
    home: &Home,
    env: &[(&str, &str)],
) -> (
    Child,
    std::process::ChildStdin,
    std::sync::mpsc::Receiver<Value>,
) {
    let mut child = home
        .command("serve", env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let input = child.stdin.take().unwrap();
    let out = BufReader::new(child.stdout.take().unwrap());
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in out.lines().map_while(Result::ok) {
            send.send(serde_json::from_str::<Value>(&line).unwrap())
                .unwrap();
        }
    });
    (child, input, receive)
}

/// Send the list request only after the first tool call proves the server is live.
fn live_session(
    home: &Home,
    through_first_call: &[String],
    after: &[String],
    env: &[(&str, &str)],
) -> Vec<Value> {
    let (child, mut input, receive) = interactive(home, env);
    let mut answers = Vec::new();
    for line in through_first_call {
        writeln!(input, "{line}").unwrap();
        answers.push(receive.recv_timeout(Duration::from_secs(10)).unwrap());
    }
    assert_eq!(answers.last().unwrap()["result"]["done"], true);
    for line in after {
        writeln!(input, "{line}").unwrap();
    }
    drop(input);
    assert!(ended(child).status.success());
    answers.extend(receive);
    answers
}

#[test]
fn discovery_replies_before_the_first_call_can_finish() {
    let home = Home::new();
    let (child, mut input, receive) = interactive(&home, &[("FAKE_MODE", "gated-init")]);
    let next = || receive.recv_timeout(Duration::from_secs(10)).unwrap();
    writeln!(input, "{}", call(1, "search_jobs")).unwrap();
    assert_eq!(next()["params"]["data"], "starting");

    // A later initialize must keep its place behind the first call.
    writeln!(input, "{}", request(4, "initialize")).unwrap();
    writeln!(input, "{}", request(2, "ping")).unwrap();
    writeln!(input, "{}", request(3, "tools/list")).unwrap();
    let early = [next(), next()];
    assert_eq!(by_id(&early, 2)["result"], json!({}));
    // Intentional difference from Python: use the pinned list during startup.
    assert_eq!(
        by_id(&early, 3)["result"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        11
    );

    std::fs::write(home.path("fake.log.release"), "").unwrap();
    drop(input);
    assert!(ended(child).status.success());
    let rest = receive.into_iter().collect::<Vec<_>>();
    assert_eq!(rest.len(), 2);
    assert_eq!(rest[0]["id"], 1);
    assert_eq!(rest[0]["result"]["done"], true);
    assert_eq!(rest[1]["id"], 4);
    assert_eq!(rest[1]["result"], json!({}));
    let log = home.read("fake.log");
    assert!(!log.contains("tools/list"));
    assert!(!log.contains("ping"));
}

#[test]
fn a_failed_handshake_answers_once_and_the_next_call_retries() {
    let home = Home::new();
    let (child, mut input, receive) = interactive(&home, &[("FAKE_MODE", "fail-once")]);
    writeln!(input, "{}", call(1, "search_jobs")).unwrap();
    let failed = receive.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(failed["id"], 1);
    refusal(&failed, -32603, "same chat");
    writeln!(input, "{}", call(2, "search_jobs")).unwrap();
    drop(input);
    assert!(ended(child).status.success());
    let rest = receive.into_iter().collect::<Vec<_>>();
    assert_eq!(rest.len(), 1);
    assert_eq!(by_id(&rest, 2)["result"]["done"], true);
    assert_eq!(home.read("fake.log").matches("pid ").count(), 2);
}

#[test]
fn sigterm_during_start_ends_the_group_and_fails_waiting_calls_once() {
    let home = Home::new();
    let output = home.serve(
        &[call(1, "search_jobs"), call(2, "get_job_details")],
        &[("FAKE_MODE", "interrupt-init")],
    );
    assert!(output.status.success());
    let answers = replies(&output);
    assert_eq!(answers.len(), 2);
    for id in [1, 2] {
        refusal(by_id(&answers, id), -32603, "shutting down");
    }
    let log = home.read("fake.log");
    assert_eq!(log.matches("pid ").count(), 1);
    assert!(!log.contains("tools/call"));
    let pid = log.lines().find_map(|l| l.strip_prefix("pid ")).unwrap();
    assert!(!alive(pid));
}

#[test]
fn startup_times_out_with_agent_input_still_open() {
    let home = Home::new();
    let mut child = home
        .command(
            "serve",
            &[
                ("FAKE_MODE", "stuck-init"),
                ("CAREERBREW_LINKEDIN_STOP_WAIT", "1"),
            ],
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let start = Instant::now();
    writeln!(input, "{}", call(1, "search_jobs")).unwrap();
    let answer: Value = serde_json::from_str(&first_line(&mut child)).unwrap();
    assert!(start.elapsed() >= Duration::from_secs(1));
    assert_eq!(answer["id"], 1);
    refusal(&answer, -32603, "same chat");
    drop(input);
    assert!(ended(child).status.success());
}

#[test]
fn eof_bounds_a_stalled_handshake() {
    let home = Home::new();
    let output = home.serve(
        &[json!({"jsonrpc":"2.0","method":"initialize","params":{"protocolVersion":"unknown"},"id":0}).to_string(),
          call(1, "search_jobs"), request(2,"ping"), request(3,"tools/list")],
        &[
            ("FAKE_MODE", "stuck-init"),
            ("CAREERBREW_LINKEDIN_STOP_WAIT", "1"),
        ],
    );
    let answers = replies(&output);
    assert_eq!(answers.len(), 4);
    assert_eq!(
        by_id(&answers, 0)["result"]["protocolVersion"],
        "2025-06-18"
    );
    refusal(by_id(&answers, 1), -32603, "closed its input");
    assert_eq!(by_id(&answers, 2)["result"], json!({}));
    assert_eq!(
        by_id(&answers, 3)["result"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        11
    );
    let log = home.read("fake.log");
    assert!(!log.contains("unknown"));
    assert!(!alive(
        log.lines().find_map(|l| l.strip_prefix("pid ")).unwrap()
    ));
}

#[test]
fn a_missing_launcher_reports_each_attempt_once() {
    let home = Home::new();
    let output = home.serve(
        &[call(1, "search_jobs"), call(2, "search_jobs")],
        &[("CAREERBREW_LINKEDIN_UPSTREAM", "/nowhere/uvx")],
    );
    let answers = replies(&output);
    assert_eq!(answers.len(), 2);
    for id in [1, 2] {
        refusal(by_id(&answers, id), -32603, "FileNotFoundError");
    }
    assert_eq!(
        home.read("data/logs/events.jsonl")
            .matches("linkedin.start")
            .count(),
        2
    );
}

#[test]
fn a_session_passes_only_the_read_tools() {
    let home = Home::new();
    let startup = [
        request(1, "initialize"),
        request(2, "tools/list"),
        call(3, "search_jobs"),
    ];
    let lines = [
        request(9, "tools/list"),
        call(4, "send_message"),
        call(5, "get_conversation"),
        call(6, "brand_new_tool"),
        request(7, "resources/read"),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
        json!({"jsonrpc": "2.0", "id": "s1", "result": {}}).to_string(),
        json!({"jsonrpc": "2.0", "method": "resources/subscribe"}).to_string(),
        json!([{"jsonrpc": "2.0", "id": 8, "method": "tools/call"}]).to_string(),
        "not json".to_owned(),
    ];
    let env = [
        ("IMPORT_FROM_BROWSER", "chrome"),
        ("LINKEDIN_MCP_REMOTE_TOOLS", "on"),
        ("LINKEDIN_MCP_CHECK_FOR_UPDATES", "on"),
        ("AUTO_IMPORT_FROM_BROWSER", "true"),
        ("USER_DATA_DIR", "/elsewhere"),
        ("DAEMON_ENABLED", "true"),
        ("TRANSPORT", "streamable-http"),
    ];
    let replies = live_session(&home, &startup, &lines, &env);
    assert_eq!(replies.len(), 10, "{replies:?}");
    assert_eq!(
        by_id(&replies, 1)["result"]["protocolVersion"],
        "2025-06-18"
    );
    assert_eq!(
        by_id(&replies, 2)["result"]["tools"]
            .as_array()
            .unwrap()
            .len(),
        11
    );
    assert_eq!(
        by_id(&replies, 9)["result"]["tools"],
        json!([{"name": "search_jobs"}])
    );
    assert_eq!(by_id(&replies, 3)["result"], json!({"done": true}));
    refusal(by_id(&replies, 4), -32602, "read-only");
    refusal(by_id(&replies, 5), -32602, "read-only");
    refusal(by_id(&replies, 6), -32602, "allowlist");
    refusal(by_id(&replies, 7), -32601, "resources/read");
    let unnamed: Vec<&Value> = replies.iter().filter(|r| r["id"].is_null()).collect();
    assert_eq!(unnamed.len(), 2, "{replies:?}");
    refusal(unnamed[0], -32600, "batch");
    refusal(unnamed[1], -32700, "parse error");

    let log = home.read("fake.log");
    let profile = home.path("xdg/careerbrew/linkedin-browser/profile");
    assert!(log.contains(&format!(
        "argv --no-auto-import --no-daemon --user-data-dir {} --transport stdio",
        profile.display()
    )));
    assert!(log.contains("env import=unset remote=off updates=off"));
    assert!(log.contains("overrides auto=unset profile=unset daemon=unset transport=unset"));
    assert!(!profile.starts_with(home.path("data")));
    assert!(log.contains("notifications/initialized"));
    assert!(log
        .lines()
        .filter_map(|line| line.strip_prefix("got "))
        .any(|line| {
            serde_json::from_str::<Value>(line).unwrap()
                == json!({"jsonrpc": "2.0", "id": "s1", "result": {}})
        }));
    for hidden in [
        "send_message",
        "get_conversation",
        "brand_new_tool",
        "resources/read",
        "resources/subscribe",
    ] {
        assert!(!log.contains(hidden), "{hidden} reached the upstream");
    }

    let events = home.read("data/logs/events.jsonl");
    assert!(!events.contains(CANARY), "{events}");
    let rows: Vec<Value> = events
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let has = |want: &[(&str, Value)]| {
        rows.iter()
            .any(|row| want.iter().all(|(key, value)| &row[*key] == value))
    };
    assert!(has(&[
        ("event", json!("linkedin.tool")),
        ("tool", json!("send_message")),
        ("status", json!("refused")),
    ]));
    assert!(has(&[
        ("event", json!("linkedin.tool")),
        ("tool", json!("search_jobs")),
        ("status", json!("allowed")),
    ]));
    assert!(has(&[
        ("event", json!("linkedin.list")),
        ("shown", json!(1)),
        ("hidden", json!(2)),
    ]));
}

#[test]
fn an_upstream_crash_answers_the_pending_call_and_ends_the_proxy() {
    let home = Home::new();
    let mut child = home
        .command("serve", &[("FAKE_MODE", "crash-on-call")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Stdin stays open: only the upstream's end may end the session.
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "{}", call(2, "search_jobs")).unwrap();
    let reply = first_line(&mut child);
    let reply: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply["id"], 2);
    refusal(&reply, -32603, "stopped");
    let output = child.wait_with_output().unwrap();
    drop(input);
    assert_eq!(output.status.code(), Some(1));
    assert!(!String::from_utf8_lossy(&output.stderr).contains(CANARY));
}

#[test]
fn a_stuck_upstream_is_killed_with_its_group() {
    let home = Home::new();
    let env = [
        ("FAKE_MODE", "ignore-term"),
        ("CAREERBREW_LINKEDIN_STOP_WAIT", "1"),
    ];
    let output = home.serve(&[call(1, "search_jobs")], &env);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(replies(&output).len(), 1);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("did not stop when asked"), "{stderr}");
    assert!(!stderr.contains("--user-data-dir"));
    let profile = home.path("xdg/careerbrew/linkedin-browser/profile");
    assert!(!stderr.contains(profile.to_str().unwrap()), "{stderr}");
    let log = home.read("fake.log");
    for who in ["pid ", "child "] {
        let pid = log.lines().find_map(|l| l.strip_prefix(who)).unwrap();
        assert!(!alive(pid), "{who} is still alive");
    }
}

#[test]
fn tool_calls_keep_a_human_pace() {
    let home = Home::new();
    let mut child = home
        .command("serve", &[("CAREERBREW_LINKEDIN_MIN_GAP", "3")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    writeln!(input, "{}", request(0, "ping")).unwrap();
    let pong: Value =
        serde_json::from_str(&receive.recv_timeout(Duration::from_secs(10)).unwrap()).unwrap();
    assert_eq!(pong["id"], 0);
    assert_eq!(pong["result"], json!({}));
    let mut ask = |id| {
        let start = Instant::now();
        writeln!(input, "{}", call(id, "search_jobs")).unwrap();
        let line = receive.recv_timeout(Duration::from_secs(10)).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(reply["id"], id);
        assert_eq!(reply["result"], json!({"done": true}));
        start.elapsed()
    };
    let first = ask(1);
    assert!(first < Duration::from_secs(2), "first call took {first:?}");
    std::thread::sleep(Duration::from_secs(1));
    let second = ask(2);
    assert!(
        (Duration::from_millis(1400)..Duration::from_millis(2800)).contains(&second),
        "second call took {second:?}, expected the remaining 2 s"
    );
    std::thread::sleep(Duration::from_secs(3));
    let third = ask(3);
    assert!(third < Duration::from_secs(1), "third call took {third:?}");
    drop(input);
    assert_eq!(ended(child).status.code(), Some(0));
}

#[test]
fn a_corporate_machine_gets_no_tools_and_no_upstream() {
    let home = Home::new();
    std::fs::write(home.path("data/machine.yaml"), "role: corporate\n").unwrap();
    let lines = [
        request(1, "initialize"),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
        request(2, "tools/list"),
        call(3, "search_jobs"),
        request(4, "ping"),
    ];
    let output = home.serve(&lines, &[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let replies = replies(&output);
    assert_eq!(replies.len(), 4, "{replies:?}");
    let hello = &by_id(&replies, 1)["result"];
    assert_eq!(hello["protocolVersion"], "2025-06-18");
    assert_eq!(hello["capabilities"], json!({"tools": {}}));
    assert!(hello["instructions"]
        .as_str()
        .unwrap()
        .contains("personal-only"));
    assert_eq!(by_id(&replies, 2)["result"], json!({"tools": []}));
    refusal(by_id(&replies, 3), -32602, "personal-only");
    assert_eq!(by_id(&replies, 4)["result"], json!({}));
    for mode in ["login", "status"] {
        let output = home.command(mode, &[]).output().unwrap();
        assert_eq!(output.status.code(), Some(3), "{mode}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("personal-only"), "{mode}: {stderr}");
    }
    assert!(!home.path("fake.log").exists());
    assert!(!home.path("xdg").exists());
}

#[test]
fn login_and_status_pass_their_flag_and_tools_names_the_pin() {
    let home = Home::new();
    for mode in ["login", "status"] {
        let output = home
            .command(
                mode,
                &[
                    ("LINKEDIN_MCP_REMOTE_TOOLS", "on"),
                    ("LINKEDIN_MCP_CHECK_FOR_UPDATES", "on"),
                ],
            )
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{mode}: {output:?}");
        let log = home.read("fake.log");
        assert!(log.contains(&format!(
            "argv --no-auto-import --no-daemon --user-data-dir {} --{mode}\n",
            home.path("xdg/careerbrew/linkedin-browser/profile")
                .display()
        )));
        assert!(log.contains("env import=unset remote=off updates=off"));
        let folder = home.path("xdg/careerbrew/linkedin-browser");
        let bits = std::fs::metadata(folder).unwrap().permissions().mode();
        assert_eq!(bits & 0o777, 0o700, "{mode}");
    }
    let output = home.command("tools", &[]).output().unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(
        said.contains("upstream: mcp-server-linkedin==4.31.0"),
        "{said}"
    );
    let output = home.command("nothing", &[]).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
}

/// The recorded tool list of the pinned release (issue #679): every allowed
/// read tool is marked read-only there, and every other tool that changes
/// state is blocked by name.
#[test]
fn the_lists_match_the_pinned_release() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let recorded: Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("tests/fixtures/linkedin/tools-list-4.31.0.json"))
            .unwrap(),
    )
    .unwrap();
    let output = Home::new().command("tools", &[]).output().unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    let list = |prefix: &str| -> Vec<String> {
        let line = said.lines().find_map(|l| l.strip_prefix(prefix)).unwrap();
        line.split(' ').map(str::to_owned).collect()
    };
    let (allowed, blocked) = (list("allowed: "), list("blocked: "));
    assert_eq!(allowed.len(), 11);
    assert_eq!(recorded["upstream"], "mcp-server-linkedin");
    assert!(said.contains(&format!(
        "upstream: mcp-server-linkedin=={}",
        recorded["version"].as_str().unwrap()
    )));
    assert!(allowed.iter().all(|name| !blocked.contains(name)));
    let session = ["close_session", "get_session_status"];
    assert!(session.iter().all(|name| allowed.iter().any(|a| a == name)));
    for name in [
        "send_message",
        "reply_to_conversation",
        "connect_with_person",
        "submit_easy_apply",
        "save_job",
        "dismiss_job",
        "get_conversation",
        "get_inbox",
        "search_conversations",
    ] {
        assert!(blocked.iter().any(|b| b == name), "{name}");
        assert!(!allowed.iter().any(|a| a == name), "{name} is allowed");
    }
    let tools = recorded["tools"].as_array().unwrap();
    for name in &allowed {
        let tool = tools.iter().find(|t| t["name"] == name.as_str()).unwrap();
        assert!(
            session.contains(&name.as_str()) || tool["annotations"]["readOnlyHint"] == true,
            "{name}"
        );
    }
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        if tool["annotations"]["readOnlyHint"] != true && !session.contains(&name) {
            assert!(blocked.iter().any(|b| b == name), "{name} is not blocked");
        }
    }
    let agentfile = std::fs::read_to_string(root.join("Agentfile.yaml")).unwrap();
    assert!(agentfile.contains("linkedin-mcp serve"));
    assert!(!agentfile.contains("mcp-server-linkedin"));

    let home = Home::new();
    let mut requests = vec![request(1, "tools/list")];
    for (index, name) in blocked.iter().enumerate() {
        requests.push(call(u32::try_from(index).unwrap() + 2, name));
    }
    let unknown = json!([
        "brand_new_write_tool",
        "get_feed",
        "search_posts",
        "",
        null,
        5,
        "SEND_MESSAGE"
    ]);
    let unknown_start = u32::try_from(requests.len()).unwrap() + 1;
    for (index, name) in unknown.as_array().unwrap().iter().enumerate() {
        requests.push(
            json!({
                "jsonrpc": "2.0", "id": unknown_start + u32::try_from(index).unwrap(),
                "method": "tools/call", "params": {"name": name, "keywords": CANARY},
            })
            .to_string(),
        );
    }
    let output = home.serve(&requests, &[]);
    assert_eq!(output.status.code(), Some(0));
    let answers = replies(&output);
    assert_eq!(answers.len(), requests.len());
    let mut listed: Vec<_> = by_id(&answers, 1)["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    listed.sort_unstable();
    assert_eq!(
        listed,
        allowed.iter().map(String::as_str).collect::<Vec<_>>()
    );
    // Intentional difference from Python: discovery returns the pinned schemas
    // even if there is no upstream. Changing the pin requires a new capture.
    let saved: Value = serde_json::from_str(
        &std::fs::read_to_string(root.join("crates/cbcli/src/linkedin-tools-4.31.0.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["version"], recorded["version"]);
    assert_eq!(saved["tools"], by_id(&answers, 1)["result"]["tools"]);
    for tool in saved["tools"].as_array().unwrap() {
        assert_eq!(tool["inputSchema"]["type"], "object");
        let original = tools.iter().find(|t| t["name"] == tool["name"]).unwrap();
        assert_eq!(original["title"], tool["title"]);
        assert_eq!(original["annotations"], tool["annotations"]);
    }
    for id in 2..unknown_start {
        refusal(by_id(&answers, id), -32602, "read-only");
    }
    for id in unknown_start..=u32::try_from(answers.len()).unwrap() {
        refusal(by_id(&answers, id), -32602, "allowlist");
    }
    assert!(!home.read("fake.log").contains("tools/call"));
    assert!(!String::from_utf8_lossy(&output.stdout).contains(CANARY));
}

/// An install as `Agentfile.yaml` meets it: a checkout with the built program
/// in it, and no `CAREERBREW_HOME`.
struct Checkout {
    home: Home,
}

impl Checkout {
    fn new(role: &str) -> Self {
        let home = Home::new();
        let repo = home.path("repo");
        for folder in ["target/release", "config", "private"] {
            std::fs::create_dir_all(repo.join(folder)).unwrap();
        }
        for file in [
            "config/native-routes.txt",
            "Cargo.toml",
            "private/.plaintext",
        ] {
            std::fs::write(repo.join(file), "").unwrap();
        }
        std::fs::write(repo.join("private/machine.yaml"), format!("role: {role}\n")).unwrap();
        careerbrew_vault::test_home::marked(repo.join("private"));
        std::fs::copy(
            env!("CARGO_BIN_EXE_careerbrew-native"),
            repo.join("target/release/careerbrew-native"),
        )
        .unwrap();
        Self { home }
    }

    fn command(&self, mode: &str) -> Command {
        let base = self.home.command(mode, &[]);
        let mut command = Command::new(self.home.path("repo/target/release/careerbrew-native"));
        command.args(["linkedin-mcp", mode]).env_clear();
        for (name, value) in base.get_envs() {
            if let Some(value) = value.filter(|_| name != "CAREERBREW_HOME") {
                command.env(name, value);
            }
        }
        command
    }

    fn tools(&self) -> Value {
        let mut child = self
            .command("serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        writeln!(input, "{}", request(1, "tools/list")).unwrap();
        drop(input);
        let output = child.wait_with_output().unwrap();
        replies(&output)[0]["result"]["tools"].clone()
    }
}

#[test]
fn a_personal_machine_needs_no_careerbrew_home() {
    let checkout = Checkout::new("personal");
    assert_eq!(checkout.tools().as_array().unwrap().len(), 11);
    for mode in ["login", "status"] {
        let output = checkout.command(mode).output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{mode}: {output:?}");
    }
    let events = checkout.home.read("repo/private/logs/events.jsonl");
    assert!(events.contains("linkedin.start"), "{events}");
}

/// As a user starts it: nothing but `PATH` and `HOME`.
#[test]
fn only_path_and_home_are_enough() {
    let checkout = Checkout::new("corporate");
    let output = Command::new(checkout.home.path("repo/target/release/careerbrew-native"))
        .args(["linkedin-mcp", "status"])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", checkout.home.path("home"))
        .output()
        .unwrap();
    // The checkout's own role was read, so it refuses as corporate.
    assert_eq!(output.status.code(), Some(3), "{output:?}");
}

#[test]
fn a_corporate_machine_needs_no_careerbrew_home() {
    let checkout = Checkout::new("corporate");
    assert_eq!(checkout.tools(), json!([]));
    for mode in ["login", "status"] {
        let output = checkout.command(mode).output().unwrap();
        assert_eq!(output.status.code(), Some(3), "{mode}: {output:?}");
    }
    assert!(!checkout.home.path("fake.log").exists());
    let events = checkout.home.read("repo/private/logs/events.jsonl");
    assert!(events.contains("refused"), "{events}");
}

#[test]
fn a_tilde_data_folder_keeps_its_corporate_role() {
    let home = Home::new();
    std::fs::create_dir_all(home.path("home/data")).unwrap();
    careerbrew_vault::test_home::marked(home.path("home/data"));
    std::fs::write(home.path("home/data/.plaintext"), "").unwrap();
    std::fs::write(home.path("home/data/machine.yaml"), "role: corporate\n").unwrap();
    let env = [("CAREERBREW_HOME", "~/data")];
    let output = home.serve(&[call(1, "search_jobs")], &env);
    refusal(&replies(&output)[0], -32602, "personal-only");
    for mode in ["login", "status"] {
        let output = home.command(mode, &env).output().unwrap();
        assert_eq!(output.status.code(), Some(3), "{mode}: {output:?}");
    }
    assert!(!home.path("fake.log").exists());
}

#[test]
fn a_machine_file_that_is_no_mapping_starts_nothing() {
    for text in ["corporate\n", "- role: corporate\n", "[]\n"] {
        let home = Home::new();
        std::fs::write(home.path("data/machine.yaml"), text).unwrap();
        for mode in ["serve", "login", "status"] {
            let output = home.command(mode, &[]).output().unwrap();
            assert_eq!(output.status.code(), Some(2), "{text:?} {mode}: {output:?}");
        }
        assert!(!home.path("fake.log").exists(), "{text:?}");
    }
}

#[test]
fn a_data_folder_that_is_not_there_starts_nothing() {
    let home = Home::new();
    let env = [("CAREERBREW_HOME", "~/no-such-folder")];
    for mode in ["serve", "login", "status"] {
        let output = home.command(mode, &env).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{mode}: {output:?}");
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(said.contains("cannot find its data folder"), "{said}");
    }
    let checkout = Checkout::new("personal");
    std::fs::remove_dir_all(checkout.home.path("repo/private")).unwrap();
    for mode in ["serve", "login", "status"] {
        let output = checkout.command(mode).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{mode}: {output:?}");
    }
    assert!(!home.path("fake.log").exists());
    assert!(!checkout.home.path("fake.log").exists());
    // Nothing made a folder that others could read.
    assert!(!checkout.home.path("repo/private").exists());
}

#[test]
fn a_launcher_that_leaves_a_child_with_the_output_ends_the_session() {
    let home = Home::new();
    let env = [
        ("FAKE_MODE", "leaves-child"),
        ("CAREERBREW_LINKEDIN_STOP_WAIT", "1"),
    ];
    let mut child = home
        .command("serve", &env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // Stdin stays open: the agent is still there.
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "{}", call(2, "search_jobs")).unwrap();
    let output = ended(child);
    drop(input);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    refusal(&replies(&output)[0], -32603, "stopped");
    let log = home.read("fake.log");
    let left = log.lines().find_map(|l| l.strip_prefix("child ")).unwrap();
    assert!(!alive(left), "the child is still alive");
}

#[test]
fn an_upstream_that_ends_its_side_first_gets_end_of_input() {
    let home = Home::new();
    let mut child = home
        .command("serve", &[("FAKE_MODE", "closes-output")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "{}", call(2, "search_jobs")).unwrap();
    let output = ended(child);
    drop(input);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(home.read("fake.log").contains("eof\n"));
}

#[test]
fn an_empty_careerbrew_home_stops_the_run() {
    let home = Home::new();
    let output = home.serve(&[], &[("CAREERBREW_HOME", "")]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    assert!(!home.path("fake.log").exists());
}

#[test]
fn a_tool_list_that_is_not_a_list_becomes_empty() {
    for mode in ["odd-list", "null-list"] {
        let home = Home::new();
        let answers = live_session(
            &home,
            &[call(2, "search_jobs")],
            &[request(1, "tools/list")],
            &[("FAKE_MODE", mode)],
        );
        assert_eq!(by_id(&answers, 1)["result"], json!({"tools": []}));
    }
}

#[test]
fn a_late_call_is_answered_while_the_upstream_is_shutting_down() {
    let home = Home::new();
    let mut child = home
        .command(
            "serve",
            &[
                ("FAKE_MODE", "slow-after-close"),
                ("CAREERBREW_LINKEDIN_STOP_WAIT", "3"),
            ],
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let output = child.stdout.take().unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    });
    let answer = |id| {
        let line = receive.recv_timeout(Duration::from_secs(10)).unwrap();
        let value: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["id"], id);
        refusal(&value, -32603, "stopped");
    };
    writeln!(input, "{}", call(1, "search_jobs")).unwrap();
    answer(1);
    writeln!(input, "{}", call(2, "get_job_details")).unwrap();
    answer(2);
    drop(input);
    assert_eq!(ended(child).status.code(), Some(1));
}

#[test]
fn audit_events_keep_verdicts_and_counts_without_tool_content() {
    let home = Home::new();
    let tools = json!([{"name": "search_jobs", "description": CANARY}]).to_string();
    let answers = live_session(
        &home,
        &[call(1, "search_jobs")],
        &[call(2, "send_message"), request(3, "tools/list")],
        &[("FAKE_MODE", "recorded-list"), ("FAKE_TOOLS", &tools)],
    );
    assert_eq!(answers.len(), 3);
    let log = home.read("data/logs/events.jsonl");
    assert!(!log.contains(CANARY));
    let rows: Vec<Value> = log
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|row| {
            matches!(
                row["event"].as_str(),
                Some("linkedin.tool" | "linkedin.list")
            )
        })
        .collect();
    assert_eq!(rows.len(), 3);
    for (row, tool, verdict) in [
        (&rows[0], "search_jobs", "allowed"),
        (&rows[1], "send_message", "refused"),
    ] {
        assert_eq!(row["event"], "linkedin.tool");
        assert_eq!(row["tool"], tool);
        assert_eq!(row["status"], verdict);
    }
    assert_eq!(rows[2]["event"], "linkedin.list");
    assert_eq!(rows[2]["shown"], 1);
    assert_eq!(rows[2]["hidden"], 0);
}

#[test]
fn an_answered_call_is_not_answered_again_when_the_upstream_ends() {
    let home = Home::new();
    let mut child = home
        .command("serve", &[("FAKE_MODE", "answer-one-then-crash")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "{}", call(1, "search_jobs")).unwrap();
    writeln!(input, "{}", call(2, "get_job_details")).unwrap();
    let output = ended(child);
    drop(input);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let replies = replies(&output);
    assert_eq!(replies.len(), 2);
    assert_eq!(by_id(&replies, 1)["result"], json!({"done": true}));
    refusal(by_id(&replies, 2), -32603, "stopped");
}

#[test]
fn a_grandchild_that_keeps_the_output_does_not_hold_the_proxy() {
    let home = Home::new();
    let env = [
        ("FAKE_MODE", "holds-output"),
        ("CAREERBREW_LINKEDIN_STOP_WAIT", "1"),
    ];
    let started = Instant::now();
    let output = home.serve(&[call(1, "search_jobs")], &env);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(started.elapsed() < Duration::from_secs(15));
    let log = home.read("fake.log");
    let child = log.lines().find_map(|l| l.strip_prefix("child ")).unwrap();
    assert!(!alive(child), "the grandchild is still alive");
}

#[test]
fn ctrl_c_ends_the_upstream_too() {
    let home = Home::new();
    let mut child = home
        .command("serve", &[])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "{}", call(1, "search_jobs")).unwrap();
    first_line(&mut child);
    let interrupt = Command::new("/bin/kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(interrupt.success());
    let ended = child.wait().unwrap();
    drop(input);
    assert_eq!(ended.code(), Some(0), "{ended:?}");
    let log = home.read("fake.log");
    let pid = log.lines().find_map(|l| l.strip_prefix("pid ")).unwrap();
    assert!(!alive(pid));
}

fn script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn an_existing_uvx_install_keeps_the_pinned_server() {
    let home = Home::new();
    let bin = home.path("bin");
    std::fs::create_dir(&bin).unwrap();
    script(&bin.join("uvx"), r#"exec /bin/sh "$FAKE_SCRIPT" "$@""#);
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let upstream = home.path("upstream.sh");
    let env = [
        ("CAREERBREW_LINKEDIN_UPSTREAM", ""),
        ("PATH", path.as_str()),
        ("FAKE_SCRIPT", upstream.to_str().unwrap()),
    ];
    for mode in ["login", "status"] {
        let out = home.command(mode, &env).output().unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    let out = home.serve(&[request(1, "ping"), call(2, "search_jobs")], &env);
    assert!(out.status.success(), "{out:?}");
    let answers = replies(&out);
    assert_eq!(by_id(&answers, 1)["result"], json!({}));
    assert_eq!(by_id(&answers, 2)["result"], json!({"done":true}));
    let log = home.read("fake.log");
    let calls: Vec<_> = log
        .lines()
        .filter(|line| line.starts_with("argv "))
        .collect();
    assert_eq!(calls.len(), 3, "{log}");
    for (call, mode) in calls
        .iter()
        .zip(["--login", "--status", "--transport stdio"])
    {
        assert!(
            call.starts_with(
                "argv mcp-server-linkedin@4.31.0 --no-auto-import --no-daemon --user-data-dir "
            ),
            "{call}"
        );
        assert!(call.contains(mode), "{call}");
    }
}

#[test]
fn the_installed_server_starts_directly() {
    let home = Home::new();
    let bin = home.path("bin");
    std::fs::create_dir(&bin).unwrap();
    script(
        &bin.join("mcp-server-linkedin"),
        "exec /bin/sh \"$FAKE_SCRIPT\" \"$@\"",
    );
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let upstream = home.path("upstream.sh");
    let env = [
        ("CAREERBREW_LINKEDIN_UPSTREAM", ""),
        ("PATH", path.as_str()),
        ("FAKE_SCRIPT", upstream.to_str().unwrap()),
        ("LINKEDIN_MCP_REMOTE_TOOLS", "on"),
        ("LINKEDIN_MCP_CHECK_FOR_UPDATES", "on"),
    ];
    let info = home.path("lib/python3.12/site-packages/mcp_server_linkedin-4.31.0.dist-info");
    std::fs::create_dir_all(&info).unwrap();
    let metadata = info.join("METADATA");
    for version in ["4.31.01", "4.31.0rc1", "4.30.0"] {
        std::fs::write(
            &metadata,
            format!("Name: mcp-server-linkedin\nVersion: {version}\n"),
        )
        .unwrap();
        let discovery = home.serve(&[request(1, "tools/list"), call(2, "search_jobs")], &env);
        let answers = replies(&discovery);
        assert!(by_id(&answers, 1)["result"]["tools"].is_array());
        refusal(
            by_id(&answers, 2),
            -32603,
            "pipx install --force mcp-server-linkedin==4.31.0",
        );
        assert!(!home.path("fake.log").exists());
        for mode in ["login", "status"] {
            let out = home.command(mode, &env).output().unwrap();
            assert_eq!(out.status.code(), Some(2), "{out:?}");
            let said = String::from_utf8(out.stderr).unwrap();
            assert_eq!(said.lines().count(), 1);
            assert!(
                said.contains("pipx install --force mcp-server-linkedin==4.31.0"),
                "{said}"
            );
            assert!(!home.path("fake.log").exists());
        }
    }
    std::fs::write(metadata, "Name: mcp-server-linkedin\nVersion: 4.31.0\n").unwrap();
    for mode in ["login", "status"] {
        let output = home.command(mode, &env).output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
    }
    let output = home.serve(&[call(1, "search_jobs")], &env);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(by_id(&replies(&output), 1)["result"], json!({"done":true}));
    let log = home.read("fake.log");
    let prefix = format!(
        "argv --no-auto-import --no-daemon --user-data-dir {} ",
        home.path("xdg/careerbrew/linkedin-browser/profile")
            .display()
    );
    let (started, optouts): (Vec<_>, Vec<_>) = (
        log.lines()
            .filter_map(|line| line.strip_prefix(&prefix))
            .collect(),
        log.lines()
            .filter(|line| line.starts_with("env "))
            .collect(),
    );
    assert_eq!(started.len(), 3, "{log}");
    assert_eq!(&started[..2], &["--login", "--status"]);
    assert!(started[2].starts_with("--transport stdio"), "{log}");
    assert!(!log.contains(" --auto-import") && !log.contains(" --import-from-browser"));
    assert_eq!(optouts, ["env import=unset remote=off updates=off"; 3]);
}

#[test]
fn missing_installed_server_names_the_pinned_install() {
    let home = Home::new();
    let env = [
        ("CAREERBREW_LINKEDIN_UPSTREAM", ""),
        ("PATH", "/nonexistent"),
    ];
    let out = home.command("status", &env).output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("pipx install --force mcp-server-linkedin==4.31.0"),
        "{out:?}"
    );
}

#[test]
fn a_missing_launcher_is_named() {
    let home = Home::new();
    let env = [("CAREERBREW_LINKEDIN_UPSTREAM", "/nowhere/uvx")];
    let output = home.command("status", &env).output().unwrap();
    assert_eq!(output.status.code(), Some(2), "{output:?}");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("(FileNotFoundError)"), "{said}");
}

/// The `Agentfile.yaml` line itself, with a made-up `careerbrew` and `uv`.
#[test]
fn the_agentfile_line_starts_what_the_checkout_has() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let agentfile = std::fs::read_to_string(root.join("Agentfile.yaml")).unwrap();
    let entry = agentfile
        .split("- name: careerbrew-linkedin")
        .nth(1)
        .unwrap();
    let args = entry
        .lines()
        .find_map(|line| line.trim().strip_prefix("args: "))
        .unwrap();
    let line = serde_json::from_str::<Vec<String>>(args).unwrap().remove(1);
    let dir = tempfile::tempdir().unwrap();
    let (repo, bin) = (dir.path().join("repo"), dir.path().join("bin"));
    let built = repo.join("target/release");
    for folder in [&built, &repo.join("src/careerbrew"), &bin] {
        std::fs::create_dir_all(folder).unwrap();
    }
    script(
        &bin.join("careerbrew"),
        &format!("echo '{}'", repo.display()),
    );
    let run = || {
        Command::new("/bin/sh")
            .args(["-c", &line])
            .env_clear()
            .env("PATH", &bin)
            .output()
            .unwrap()
    };
    // Neither can start: the person is told how to build.
    let output = run();
    assert_eq!(output.status.code(), Some(127));
    assert!(String::from_utf8_lossy(&output.stderr).contains("scripts/build-native.sh"));
    // With no launcher there is no checkout to name.
    let launcher = std::fs::read_to_string(bin.join("careerbrew")).unwrap();
    std::fs::remove_file(bin.join("careerbrew")).unwrap();
    let said = String::from_utf8(run().stderr).unwrap();
    assert!(said.contains("launcher was not found"), "{said}");
    assert!(
        said.contains("scripts/install-launcher.sh --native"),
        "{said}"
    );
    std::fs::write(bin.join("careerbrew"), launcher).unwrap();
    std::fs::set_permissions(
        bin.join("careerbrew"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    // Even an installed legacy server must not answer for a missing or old build.
    script(&bin.join("uv"), "echo unexpected");
    std::fs::write(repo.join("src/careerbrew/linkedin_mcp.py"), "").unwrap();
    for old in [false, true] {
        if old {
            script(&built.join("careerbrew-native"), "exit 64");
        }
        let output = run();
        assert_eq!(output.status.code(), Some(127));
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("scripts/build-native.sh"));
    }
    // Built: the program.
    script(
        &built.join("careerbrew-native"),
        "echo \"native $* $CAREERBREW_NATIVE_REPO\"",
    );
    let said = String::from_utf8(run().stdout).unwrap();
    assert!(
        said.ends_with(&format!("native linkedin-mcp serve {}\n", repo.display())),
        "{said}"
    );
}
