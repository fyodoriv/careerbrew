//! `linkedin-mcp serve|login|status|tools`: the read-only LinkedIn MCP proxy
//! (US-128, `docs/decisions/0011`; `linkedin_mcp.py`). One pinned upstream
//! runs on a browser profile of its own. Deny by default: only allowlisted
//! read tools pass, and only the listed JSON-RPC methods.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use careerbrew_vault::{canon::Canon, transfer::Context};
use serde_json::{json, Value};
use wait_timeout::ChildExt;

const PACKAGE: &str = "mcp-server-linkedin";
/// Moving the pin is a careerbrew change that re-checks the tool names below.
const VERSION: &str = "4.31.0";
const ALLOWED: [&str; 11] = [
    "close_session",
    "get_company_profile",
    "get_job_apply_url",
    "get_job_details",
    "get_my_profile",
    "get_person_profile",
    "get_saved_jobs",
    "get_session_status",
    "search_companies",
    "search_jobs",
    "search_people",
];
/// Tools that write, act for the owner or mark messages as read. Deny by
/// default covers them; they are named so a refusal can say why.
const BLOCKED: [&str; 11] = [
    "archive_conversation",
    "connect_with_person",
    "dismiss_job",
    "get_conversation",
    "get_easy_apply_form",
    "get_inbox",
    "reply_to_conversation",
    "save_job",
    "search_conversations",
    "send_message",
    "submit_easy_apply",
];
const METHODS: [&str; 4] = ["initialize", "ping", "tools/list", "tools/call"];
/// Upstream settings that could undo a fixed flag.
const SCRUBBED: [&str; 5] = [
    "IMPORT_FROM_BROWSER",
    "AUTO_IMPORT_FROM_BROWSER",
    "USER_DATA_DIR",
    "DAEMON_ENABLED",
    "TRANSPORT",
];
/// The upstream's network calls besides LinkedIn, off on every launch (#680).
const OPT_OUT: [(&str, &str); 2] = [
    ("LINKEDIN_MCP_REMOTE_TOOLS", "off"),
    ("LINKEDIN_MCP_CHECK_FOR_UPDATES", "off"),
];
const READ_ONLY: &str = "careerbrew blocks this LinkedIn tool: careerbrew is read-only on LinkedIn. It drafts; you send from LinkedIn yourself.";
const HIDDEN: &str =
    "careerbrew does not offer this LinkedIn tool: only the read tools on its allowlist pass.";
const STOPPED: &str =
    "the LinkedIn server stopped before it answered: start a new agent session to reconnect.";
const STUCK: &str =
    "the LinkedIn server did not stop when asked, so careerbrew ended it and its browser.";
const CORPORATE: &str = "LinkedIn search is personal-only and this machine's role is corporate. Run it on your personal machine (job-hunt data never goes on employer hardware).";

struct NowClock;

impl careerbrew_vault::events::Clock for NowClock {
    fn stamp(&self) -> String {
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        crate::events::stamp(since.map_or(0, |d| d.as_secs()))
    }

    fn version(&self) -> String {
        crate::events::version().to_owned()
    }
}

fn event(name: &str, fields: &[(&str, Canon)]) {
    let Ok(context) = Context::from_env() else {
        return;
    };
    let fields = Canon::Map(
        fields
            .iter()
            .map(|(key, value)| (Canon::Str((*key).into()), value.clone()))
            .collect(),
    );
    let _ = careerbrew_vault::events::emit(
        &context.root,
        std::env::var("CAREERBREW_EVENTS").ok().as_deref(),
        name,
        &fields,
        &NowClock,
    );
}

fn status(value: &str) -> (&'static str, Canon) {
    ("status", Canon::Str(value.into()))
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// The dedicated browser profile: outside the data root.
fn profile() -> PathBuf {
    let home = PathBuf::from(env("HOME").unwrap_or_default());
    if let Some(dir) = env("CAREERBREW_LINKEDIN_PROFILE_DIR") {
        return match dir.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => dir.into(),
        };
    }
    env("XDG_DATA_HOME")
        .map_or_else(|| home.join(".local/share"), PathBuf::from)
        .join("careerbrew/linkedin-browser/profile")
}

/// Seconds between two tool calls.
fn min_gap() -> Duration {
    let seconds = env("CAREERBREW_LINKEDIN_MIN_GAP")
        .and_then(|raw| raw.trim().parse::<f64>().ok())
        .filter(|value| (0.0..=60.0).contains(value))
        .unwrap_or(3.0);
    Duration::from_secs_f64(seconds)
}

/// The upstream command: the launcher, the fixed flags, then the mode's own.
/// `CAREERBREW_LINKEDIN_UPSTREAM` names a test's server.
fn upstream(mode: &str) -> Option<Command> {
    let launcher = match env("CAREERBREW_LINKEDIN_UPSTREAM") {
        Some(text) if !text.trim().is_empty() => shlex::split(text.trim())?,
        _ => vec!["uvx".to_owned(), format!("{PACKAGE}@{VERSION}")],
    };
    let mut command = Command::new(launcher.first()?);
    command
        .args(&launcher[1..])
        .args(["--no-auto-import", "--no-daemon", "--user-data-dir"])
        .arg(profile());
    match mode {
        "login" => command.arg("--login"),
        "status" => command.arg("--status"),
        _ => command.args([
            "--transport",
            "stdio",
            "--browser-idle-timeout",
            "300",
            "--tool-timeout",
            "120",
        ]),
    };
    for name in SCRUBBED {
        command.env_remove(name);
    }
    command.envs(OPT_OUT);
    Some(command)
}

fn verdict(name: Option<&str>) -> &'static str {
    match name {
        Some(name) if ALLOWED.contains(&name) => "allowed",
        Some(name) if BLOCKED.contains(&name) => "blocked",
        _ => "hidden",
    }
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// The agent's side of the pipe.
#[derive(Clone)]
struct Client(Arc<Mutex<std::io::Stdout>>);

impl Client {
    fn send(&self, message: &Value) {
        if let Ok(mut out) = self.0.lock() {
            let _ = writeln!(out, "{message}").and_then(|()| out.flush());
        }
    }
}

/// What both pump threads share: requests not yet answered, and whether the
/// upstream is gone.
#[derive(Default)]
struct Owed {
    pending: BTreeMap<String, Value>,
    lists: BTreeSet<String>,
    gone: bool,
}

#[derive(Clone)]
struct Proxy {
    client: Client,
    owed: Arc<Mutex<Owed>>,
}

impl Proxy {
    fn owed(&self) -> std::sync::MutexGuard<'_, Owed> {
        self.owed
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// One line from the agent: the message to forward, if any.
    fn agent_line(&self, line: &str) -> Option<Value> {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            self.client
                .send(&error(&Value::Null, -32700, "parse error"));
            return None;
        };
        // A batch could hide a call from the filter: refused whole.
        if !message.is_object() {
            let why = "careerbrew accepts one JSON-RPC message per line, not a batch";
            self.client.send(&error(&Value::Null, -32600, why));
            return None;
        }
        let id = message.get("id").filter(|id| !id.is_null());
        let method = match message.get("method") {
            // A response to the upstream's own request.
            None | Some(Value::Null) => return Some(message),
            Some(method) => method.as_str().unwrap_or(""),
        };
        if !(METHODS.contains(&method) || method.starts_with("notifications/")) {
            if let Some(id) = id {
                let why = format!("careerbrew does not pass this method to LinkedIn: {method}");
                let why: String = why.chars().take(200).collect();
                self.client.send(&error(id, -32601, &why));
            }
            return None;
        }
        if method == "tools/call" {
            let name = message["params"]["name"].as_str();
            let verdict = verdict(name);
            let tool = ("tool", Canon::Str(name.unwrap_or("").into()));
            if verdict != "allowed" {
                event("linkedin.tool", &[tool, status("refused")]);
                if let Some(id) = id {
                    let why = if verdict == "blocked" {
                        READ_ONLY
                    } else {
                        HIDDEN
                    };
                    self.client.send(&error(id, -32602, why));
                }
                return None;
            }
            event("linkedin.tool", &[tool, status("allowed")]);
        }
        if let Some(id) = id {
            let mut owed = self.owed();
            if owed.gone {
                drop(owed);
                self.client.send(&error(id, -32603, STOPPED));
                return None;
            }
            if method == "tools/list" {
                owed.lists.insert(id.to_string());
            }
            owed.pending.insert(id.to_string(), id.clone());
        }
        Some(message)
    }

    /// The upstream ended: answer every request it still owes.
    fn upstream_gone(&self) {
        let pending = {
            let mut owed = self.owed();
            owed.gone = true;
            std::mem::take(&mut owed.pending)
        };
        for id in pending.values() {
            self.client.send(&error(id, -32603, STOPPED));
        }
    }

    /// One line from the upstream: filter a `tools/list` answer, pass the rest.
    /// A line that is no message never reaches the agent.
    fn server_line(&self, line: &str) {
        let Ok(mut message) = serde_json::from_str::<Value>(line) else {
            return;
        };
        if !message.is_object() {
            return;
        }
        let answered = message.get("method").is_none();
        if let Some(key) = message
            .get("id")
            .filter(|id| answered && !id.is_null())
            .map(Value::to_string)
        {
            let list = {
                let mut owed = self.owed();
                owed.pending.remove(&key);
                owed.lists.remove(&key)
            };
            if let Some(result) = message.get_mut("result").filter(|_| list) {
                filter_tools(result);
            }
        }
        self.client.send(&message);
    }
}

/// Keep only allowlisted tools in a `tools/list` result.
fn filter_tools(result: &mut Value) {
    let Some(tools) = result.get_mut("tools").and_then(Value::as_array_mut) else {
        *result = json!({"tools": []});
        return;
    };
    let all = tools.len();
    tools.retain(|tool| verdict(tool["name"].as_str()) == "allowed");
    let count = |n: usize| Canon::Int(n.into());
    let shown = tools.len();
    event(
        "linkedin.list",
        &[("shown", count(shown)), ("hidden", count(all - shown))],
    );
}

/// The answer of a corporate machine: a server with no tools.
fn corporate_reply(line: &str) -> Option<Value> {
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Some(error(&Value::Null, -32700, "parse error"));
    };
    if message.get("jsonrpc") != Some(&Value::from("2.0")) {
        return Some(error(&Value::Null, -32600, "invalid request"));
    }
    let method = message.get("method").filter(|method| !method.is_null())?;
    let id = message.get("id")?;
    let result = match method.as_str().unwrap_or("") {
        "initialize" => json!({
            "protocolVersion": "2025-06-18",
            "serverInfo": {"name": "careerbrew-linkedin", "version": env!("CARGO_PKG_VERSION")},
            "capabilities": {"tools": {}},
            "instructions": CORPORATE,
        }),
        "tools/list" => json!({"tools": []}),
        "ping" => json!({}),
        "tools/call" => return Some(error(id, -32602, CORPORATE)),
        _ => return Some(error(id, -32601, "method not found")),
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

fn lines() -> impl Iterator<Item = String> {
    std::io::stdin()
        .lock()
        .lines()
        .map_while(Result::ok)
        .filter(|line| !line.trim().is_empty())
}

/// Signal the upstream's whole process group: the launcher, the server, and
/// the browser it drives.
fn signal(child: &Child, signal: libc::c_int) {
    if let Ok(pid) = libc::pid_t::try_from(child.id()) {
        // SAFETY: `killpg` only sends a signal; the group is the child's own.
        unsafe { libc::killpg(pid, signal) };
    }
}

/// Wait for the upstream to exit; end its group if it lingers. A test shortens
/// both waits with `CAREERBREW_LINKEDIN_STOP_WAIT` (seconds).
fn stop(child: &mut Child) -> Option<i32> {
    let short = env("CAREERBREW_LINKEDIN_STOP_WAIT").and_then(|raw| raw.parse::<u64>().ok());
    for (limit, next) in [(30, libc::SIGTERM), (10, libc::SIGKILL)] {
        match child.wait_timeout(Duration::from_secs(short.unwrap_or(limit).min(limit))) {
            Ok(Some(done)) => return done.code(),
            _ => signal(child, next),
        }
    }
    event(
        "linkedin.start",
        &[
            status("failed"),
            ("error", Canon::Str("upstream_stuck".into())),
        ],
    );
    eprintln!("{STUCK}");
    child.wait().ok()?.code()
}

/// Proxy stdio until the agent closes its side or the upstream ends.
fn serve() -> i32 {
    let client = Client(Arc::new(Mutex::new(std::io::stdout())));
    let profile = profile();
    if let Some(parent) = profile.parent() {
        use std::os::unix::fs::DirBuilderExt;
        let _ = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent);
    }
    let started = upstream("serve").and_then(|mut command| {
        // Its own process group, so a stuck shutdown can end the browser too.
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .process_group(0)
            .spawn()
            .ok()
    });
    let Some(mut child) = started else {
        event(
            "linkedin.start",
            &[status("failed"), ("error", Canon::Str("OSError".into()))],
        );
        eprintln!("could not start the LinkedIn server; is uv installed? (`uvx` runs {PACKAGE})");
        return 2;
    };
    event("linkedin.start", &[status("ok")]);
    let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
        return 2;
    };
    let proxy = Proxy {
        client,
        owed: Arc::default(),
    };
    // The end of either side ends the session: `true` names the upstream.
    let (over, done) = mpsc::channel();
    let (reader, upstream_over) = (proxy.clone(), over.clone());
    let pump = std::thread::spawn(move || {
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            reader.server_line(&line);
        }
        let _ = upstream_over.send(true);
        reader.upstream_gone();
    });
    let writer = proxy.clone();
    std::thread::spawn(move || {
        let gap = min_gap();
        let mut last: Option<Instant> = None;
        for line in lines() {
            let Some(message) = writer.agent_line(&line) else {
                continue;
            };
            if message["method"] == "tools/call" {
                if let Some(wait) = last.and_then(|last| gap.checked_sub(last.elapsed())) {
                    std::thread::sleep(wait);
                }
                last = Some(Instant::now());
            }
            if writeln!(input, "{message}")
                .and_then(|()| input.flush())
                .is_err()
            {
                writer.upstream_gone();
            }
        }
        // Said first, so the upstream's answer to this cannot overtake it.
        let _ = over.send(false);
        // Closing the upstream's input is how it is asked to stop.
        drop(input);
    });
    // The client thread may still wait on the agent: it is never joined.
    let upstream_first = done.recv().unwrap_or(false);
    let code = stop(&mut child);
    let _ = pump.join();
    if upstream_first {
        event(
            "linkedin.start",
            &[
                status("failed"),
                ("error", Canon::Str("upstream_exit".into())),
            ],
        );
        eprintln!("{STOPPED}");
        return 1;
    }
    i32::from(code != Some(0))
}

/// Run one mode and return the exit code.
pub fn main(args: &[String]) -> i32 {
    let mode = args.first().map_or("serve", String::as_str);
    if mode == "tools" {
        println!("upstream: {PACKAGE}=={VERSION}");
        println!("allowed: {}", ALLOWED.join(" "));
        println!("blocked: {}", BLOCKED.join(" "));
        println!("every other tool: hidden and refused");
        println!("profile: {}", profile().display());
        return 0;
    }
    if !matches!(mode, "serve" | "login" | "status") {
        eprintln!("usage: careerbrew-native linkedin-mcp [serve|login|status|tools]");
        return 2;
    }
    if careerbrew_setup::machine::role().map_or(true, |role| role == "corporate") {
        event("linkedin.start", &[status("refused")]);
        eprintln!("{CORPORATE}");
        if mode != "serve" {
            return 3;
        }
        let client = Client(Arc::new(Mutex::new(std::io::stdout())));
        for line in lines() {
            if let Some(reply) = corporate_reply(&line) {
                client.send(&reply);
            }
        }
        return 0;
    }
    if mode == "serve" {
        return serve();
    }
    match upstream(mode).and_then(|mut command| command.status().ok()) {
        Some(done) => {
            let code = done.code().unwrap_or(1);
            event(
                "linkedin.start",
                &[status(if code == 0 { mode } else { "failed" })],
            );
            code
        }
        None => {
            event(
                "linkedin.start",
                &[status("failed"), ("error", Canon::Str("OSError".into()))],
            );
            eprintln!("could not start the LinkedIn server; is uv installed?");
            2
        }
    }
}
