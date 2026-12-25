//! `linkedin-mcp`: the read-only proxy in front of a made-up upstream, a
//! `/bin/sh` script. Never real `LinkedIn`; synthetic data only.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const CANARY: &str = "CANARY-LINKEDIN-ARG-7Q";

const UPSTREAM: &str = r#"#!/bin/sh
echo "pid $$" >>"$FAKE_LOG"
echo "argv $*" >>"$FAKE_LOG"
echo "env import=${IMPORT_FROM_BROWSER-unset} remote=$LINKEDIN_MCP_REMOTE_TOOLS updates=$LINKEDIN_MCP_CHECK_FOR_UPDATES" >>"$FAKE_LOG"
case "$*" in *--login|*--status) exit 0 ;; esac
[ "$FAKE_MODE" = ignore-term ] && trap '' TERM
while IFS= read -r line; do
  printf 'got %s\n' "$line" >>"$FAKE_LOG"
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  case "$line" in
    *'"tools/list"'*)
      echo 'Downloading chromium...'
      printf '{"jsonrpc":"2.0","id":%s,"result":{"tools":[{"name":"search_jobs"},{"name":"send_message"},{"name":"get_feed"}]}}\n' "$id" ;;
    *'"tools/call"'*)
      [ "$FAKE_MODE" = crash-on-call ] && exit 3
      printf '{"jsonrpc":"2.0","id":%s,"result":{"done":true}}\n' "$id" ;;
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
            .env("CAREERBREW_HOME", self.path("data"))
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
        child.wait_with_output().unwrap()
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap_or_default()
    }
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
fn a_session_passes_only_the_read_tools() {
    let home = Home::new();
    let lines = [
        request(1, "initialize"),
        request(2, "tools/list"),
        call(3, "search_jobs"),
        call(4, "send_message"),
        call(5, "get_conversation"),
        call(6, "brand_new_tool"),
        request(7, "resources/read"),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
        json!([{"jsonrpc": "2.0", "id": 8, "method": "tools/call"}]).to_string(),
        "not json".to_owned(),
    ];
    let env = [
        ("IMPORT_FROM_BROWSER", "chrome"),
        ("LINKEDIN_MCP_REMOTE_TOOLS", "on"),
    ];
    let output = home.serve(&lines, &env);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let replies = replies(&output);
    assert_eq!(by_id(&replies, 1)["result"], json!({}));
    assert_eq!(
        by_id(&replies, 2)["result"]["tools"],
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
    assert!(log.contains("notifications/initialized"));
    for hidden in [
        "send_message",
        "get_conversation",
        "brand_new_tool",
        "resources/read",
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
    let mut reply = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut reply)
        .unwrap();
    refusal(&serde_json::from_str(&reply).unwrap(), -32603, "stopped");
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
    let output = home.serve(&[request(1, "ping")], &env);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(replies(&output).len(), 1);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("did not stop when asked"), "{stderr}");
    assert!(!stderr.contains("--user-data-dir"));
    let log = home.read("fake.log");
    let pid = log.lines().find_map(|l| l.strip_prefix("pid ")).unwrap();
    let alive = Command::new("/bin/kill")
        .args(["-0", pid])
        .output()
        .unwrap();
    assert!(!alive.status.success(), "the upstream is still alive");
}

#[test]
fn tool_calls_keep_a_human_pace() {
    let home = Home::new();
    let started = Instant::now();
    let lines = [call(1, "search_jobs"), call(2, "get_job_details")];
    let output = home.serve(&lines, &[("CAREERBREW_LINKEDIN_MIN_GAP", "1")]);
    assert_eq!(replies(&output).len(), 2);
    assert!(started.elapsed() >= Duration::from_secs(1));
}

#[test]
fn a_corporate_machine_gets_no_tools_and_no_upstream() {
    let home = Home::new();
    std::fs::write(home.path("data/machine.yaml"), "role: corporate\n").unwrap();
    let lines = [
        request(1, "initialize"),
        request(2, "tools/list"),
        call(3, "search_jobs"),
        request(4, "ping"),
    ];
    let output = home.serve(&lines, &[]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let replies = replies(&output);
    let hello = &by_id(&replies, 1)["result"];
    assert_eq!(hello["protocolVersion"], "2025-06-18");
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
    }
    assert!(!home.path("fake.log").exists());
    assert!(!home.path("xdg").exists());
}

#[test]
fn login_and_status_pass_their_flag_and_tools_names_the_pin() {
    let home = Home::new();
    for mode in ["login", "status"] {
        let output = home.command(mode, &[]).output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{mode}: {output:?}");
        assert!(home.read("fake.log").contains(&format!("--{mode}\n")));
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
    assert!(allowed.iter().all(|name| !blocked.contains(name)));
    let session = ["close_session", "get_session_status"];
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
}
