//! `linkedin-mcp serve|login|status|tools`: the read-only LinkedIn MCP proxy
//! (US-128, `docs/decisions/0011`). One pinned upstream
//! runs on a browser profile of its own. Deny by default: only allowlisted
//! read tools pass, and only the listed JSON-RPC methods.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use careerbrew_vault::{canon::Canon, transfer::Context};
use serde_json::{json, Value};
use wait_timeout::ChildExt;

const PACKAGE: &str = "mcp-server-linkedin";
/// Moving the pin is a careerbrew change that re-checks the tool names below.
const VERSION: &str = "4.31.0";
const DISCOVERY: &str = include_str!("linkedin-tools-4.31.0.json");
/// The release `OPT_OUT` was checked against; a test keeps it at the pin.
#[cfg(test)]
const OPT_OUT_CHECKED_FOR: &str = "4.31.0";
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
const START_FAILED: &str =
    "The LinkedIn server did not finish starting. The next allowed call in this same chat will try again.";
const STUCK: &str =
    "the LinkedIn server did not stop when asked, so careerbrew ended it and its browser.";
const NO_DATA: &str = "careerbrew cannot find its data folder, so it cannot read this machine's role: run `careerbrew init`, or point CAREERBREW_HOME at the folder.";
const NO_ROLE: &str = "machine.yaml is not a mapping such as `role: personal`, so careerbrew cannot read this machine's role. Fix the file.";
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
        // `~user` stays as typed: only the password database knows that folder.
        return crate::events::expand_user(&dir, env("HOME"))
            .map_or_else(|| dir.into(), Into::into);
    }
    env("XDG_DATA_HOME")
        .map_or_else(|| home.join(".local/share"), PathBuf::from)
        .join("careerbrew/linkedin-browser/profile")
}

/// Seconds between two tool calls.
fn min_gap(raw: Option<String>) -> Duration {
    let seconds = raw
        .and_then(|raw| raw.trim().parse::<f64>().ok())
        .filter(|value| (0.0..=60.0).contains(value))
        .unwrap_or(3.0);
    Duration::from_secs_f64(seconds)
}

/// The browser profile's parent, for the owner only.
fn make_profile_parent() {
    use std::os::unix::fs::DirBuilderExt;
    if let Some(parent) = profile().parent() {
        let _ = std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent);
    }
}

/// Say why the upstream did not start, as Python names the error.
fn start_failed(failure: Option<&std::io::Error>) -> String {
    let kind = match failure.map(std::io::Error::kind) {
        Some(std::io::ErrorKind::NotFound) => "FileNotFoundError",
        Some(std::io::ErrorKind::PermissionDenied) => "PermissionError",
        _ => "OSError",
    };
    event(
        "linkedin.start",
        &[status("failed"), ("error", Canon::Str(kind.into()))],
    );
    if failure.is_none() {
        format!("LinkedIn needs uvx or {PACKAGE} {VERSION} on PATH (fix: pipx install --force {PACKAGE}=={VERSION}).")
    } else {
        format!("could not start the LinkedIn server ({kind})")
    }
}

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

extern "C" fn on_interrupt(_: libc::c_int) {
    INTERRUPTED.store(true, Ordering::SeqCst);
}

/// Ctrl-C ends the session in order: the upstream has its own process group,
/// so the terminal's signal does not reach it.
fn catch_interrupt() {
    let handler = on_interrupt as extern "C" fn(libc::c_int);
    // SAFETY: the handler only stores an atomic flag.
    unsafe {
        libc::signal(libc::SIGINT, handler as libc::sighandler_t);
        libc::signal(libc::SIGTERM, handler as libc::sighandler_t);
    }
}

fn executable(name: &str) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

// The entry point can prefetch tools even for a probe. Read the installed
// wheel metadata beside the resolved pipx launcher without executing it.
fn pinned_launcher() -> Option<PathBuf> {
    let exe = executable(PACKAGE)?.canonicalize().ok()?;
    let lib = exe.parent()?.parent()?.join("lib");
    let mut versions = Vec::new();
    for dir in std::fs::read_dir(lib).ok()? {
        let dir = dir.ok()?;
        if !dir.file_name().to_string_lossy().starts_with("python3") {
            continue;
        }
        let site = dir.path().join("site-packages");
        if !site.is_dir() {
            continue;
        }
        for item in std::fs::read_dir(site).ok()? {
            let item = item.ok()?;
            let name = item.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("mcp_server_linkedin-") && name.ends_with(".dist-info") {
                let metadata = std::fs::read_to_string(item.path().join("METADATA")).ok()?;
                let headers = || metadata.lines().take_while(|l| !l.is_empty());
                if !headers().any(|l| l == format!("Name: {PACKAGE}")) {
                    return None;
                }
                versions.extend(
                    headers().filter_map(|l| l.strip_prefix("Version: ").map(str::to_owned)),
                );
            }
        }
    }
    (versions == [VERSION]).then_some(exe)
}

/// The upstream command: the launcher, the fixed flags, then the mode's own.
/// `CAREERBREW_LINKEDIN_UPSTREAM` names a test's server.
fn upstream(mode: &str) -> Option<Command> {
    let launcher = match env("CAREERBREW_LINKEDIN_UPSTREAM") {
        Some(text) if !text.trim().is_empty() => shlex::split(text.trim())?,
        _ => match pinned_launcher() {
            Some(path) => vec![path.to_str()?.to_owned()],
            None => vec![
                executable("uvx")?.to_str()?.to_owned(),
                format!("{PACKAGE}@{VERSION}"),
            ],
        },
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

/// One message as Python writes it: printable ASCII only, so no reader can
/// split a line on a character hidden in an argument.
fn wire(message: &Value) -> String {
    let mut line = String::new();
    for c in message.to_string().chars() {
        if (' '..='~').contains(&c) {
            line.push(c);
        } else {
            for unit in c.encode_utf16(&mut [0; 2]) {
                line.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    line
}

/// The agent's side of the pipe.
#[derive(Clone)]
struct Client(Arc<Mutex<std::io::Stdout>>);

impl Client {
    fn send(&self, message: &Value) {
        if let Ok(mut out) = self.0.lock() {
            let _ = writeln!(out, "{}", wire(message)).and_then(|()| out.flush());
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

    /// Once the handshake is in flight, its parameters are fixed. Pass None
    /// then so a later initialize stays in order with the waiting calls.
    fn answer_discovery(&self, message: &Value, init: Option<&mut Value>) -> bool {
        let id = &message["id"];
        if id.is_null() {
            return false;
        }
        let Some(result) = discovery(message, init) else {
            return false;
        };
        let key = id.to_string();
        let mut owed = self.owed();
        owed.pending.remove(&key);
        owed.lists.remove(&key);
        drop(owed);
        self.client
            .send(&json!({"jsonrpc":"2.0","id":id,"result":result}));
        true
    }

    /// A failed startup can retry. Only an established server's exit is final.
    fn fail_pending(&self, reason: &str, gone: bool) {
        let pending = {
            let mut owed = self.owed();
            owed.gone = gone;
            owed.lists.clear();
            std::mem::take(&mut owed.pending)
        };
        for id in pending.values() {
            self.client.send(&error(id, -32603, reason));
        }
    }

    fn upstream_gone(&self) {
        self.fail_pending(STOPPED, true);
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
                filter_tools(result, 0);
            }
        }
        self.client.send(&message);
    }
}

/// Keep only allowlisted tools in a `tools/list` result.
fn filter_tools(result: &mut Value, already_hidden: usize) {
    let Some(tools) = result.get_mut("tools").and_then(Value::as_array_mut) else {
        *result = json!({"tools": []});
        return;
    };
    let all = tools.len() + already_hidden;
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

fn wait_limit(limit: u64) -> Duration {
    let short = env("CAREERBREW_LINKEDIN_STOP_WAIT").and_then(|raw| raw.parse::<u64>().ok());
    Duration::from_secs(short.unwrap_or(limit).min(limit))
}

/// Wait for the upstream to exit; end its group if it lingers. A test shortens
/// the waits with `CAREERBREW_LINKEDIN_STOP_WAIT` (seconds).
fn stop(child: &mut Child) -> Option<i32> {
    for (limit, next) in [(30, libc::SIGTERM), (10, libc::SIGKILL)] {
        match child.wait_timeout(wait_limit(limit)) {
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

/// One agent session. The pipe reader stays alive across startup retries.
struct Inbox {
    lines: mpsc::Receiver<String>,
    queue: VecDeque<Value>,
    closed: bool,
}

impl Inbox {
    fn read(&mut self, proxy: &Proxy, wait: Duration, starting: bool) {
        match self.lines.recv_timeout(wait) {
            Ok(line) => {
                let Some(message) = proxy.agent_line(&line) else {
                    return;
                };
                if starting && proxy.answer_discovery(&message, None) {
                    return;
                }
                if message["method"] == "notifications/cancelled" {
                    let id = &message["params"]["requestId"];
                    if !id.is_null() {
                        if let Some(index) = self
                            .queue
                            .iter()
                            .position(|m| m["id"] == *id && m["method"] == "tools/call")
                        {
                            self.queue.remove(index);
                            proxy.owed().pending.remove(&id.to_string());
                            return;
                        }
                    }
                }
                if message["method"] != "notifications/initialized" {
                    self.queue.push_back(message);
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => self.closed = true,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }

    /// Read cancellations even during the pause between calls.
    fn next(&mut self, proxy: &Proxy, last: Option<Instant>, gap: Duration) -> Option<Value> {
        loop {
            if let Some(front) = self.queue.front() {
                let delay = last
                    .filter(|_| front["method"] == "tools/call")
                    .and_then(|sent| gap.checked_sub(sent.elapsed()));
                let Some(wait) = delay else {
                    return self.queue.pop_front();
                };
                if self.closed {
                    std::thread::sleep(wait);
                } else {
                    self.read(proxy, wait, false);
                }
            } else if self.closed || INTERRUPTED.load(Ordering::SeqCst) {
                return None;
            } else {
                self.read(proxy, Duration::from_millis(100), false);
            }
        }
    }
}

fn discovery(message: &Value, init: Option<&mut Value>) -> Option<Value> {
    match message["method"].as_str()? {
        "initialize" => {
            let init = init?;
            if let Some(params) = message["params"].as_object() {
                init["params"].as_object_mut()?.extend(params.clone());
            }
            // Negotiate the version used to capture the pinned server's tools.
            init["params"]["protocolVersion"] = json!("2025-06-18");
            Some(json!({
                "protocolVersion": init["params"]["protocolVersion"],
                "serverInfo": {"name":"careerbrew-linkedin","version":env!("CARGO_PKG_VERSION")},
                "capabilities": {"tools": {}}
            }))
        }
        "tools/list" => {
            let mut saved: Value =
                serde_json::from_str(DISCOVERY).expect("pinned LinkedIn discovery");
            let hidden = saved["hidden"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or_default();
            let mut result = json!({"tools": saved["tools"].take()});
            filter_tools(&mut result, hidden);
            Some(result)
        }
        "ping" => Some(json!({})),
        _ => None,
    }
}

type Output = BufReader<ChildStdout>;

/// No client call has reached the server yet. Consume only our own reply,
/// keeping the same buffered reader for any bytes that follow it.
fn initialized(mut output: Output, client: &Client) -> Option<Output> {
    let mut line = String::new();
    loop {
        line.clear();
        if output.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let Ok(reply) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if reply.get("method").is_some() {
            client.send(&reply);
        } else if reply["id"] == 0 {
            return reply["result"].is_object().then_some(output);
        }
    }
}

/// A piped client can close stdin immediately after its calls. Drain them on a
/// healthy start, but give a stalled handshake a finite shutdown deadline.
fn handshake(child: &mut Child, init: &Value, proxy: &Proxy, inbox: &mut Inbox) -> Option<Output> {
    let output = BufReader::new(child.stdout.take()?);
    let input = child.stdin.as_mut()?;
    writeln!(input, "{}", wire(init)).ok()?;
    let (tx, rx) = mpsc::channel();
    let client = proxy.client.clone();
    std::thread::spawn(move || {
        let _ = tx.send(initialized(output, &client));
    });
    let deadline = Instant::now() + wait_limit(120);
    let mut closing = None;
    let output = loop {
        if inbox.closed && closing.is_none() {
            closing = Some(deadline.min(Instant::now() + wait_limit(10)));
        }
        let left = closing
            .unwrap_or(deadline)
            .saturating_duration_since(Instant::now());
        if left.is_zero() || INTERRUPTED.load(Ordering::SeqCst) {
            return None;
        }
        let wait = if inbox.closed {
            left.min(Duration::from_millis(100))
        } else {
            Duration::ZERO
        };
        match rx.recv_timeout(wait) {
            Ok(reply) => break reply?,
            Err(mpsc::RecvTimeoutError::Disconnected) => return None,
            Err(mpsc::RecvTimeoutError::Timeout) if !inbox.closed => {
                inbox.read(proxy, Duration::from_millis(10), true)
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    };
    writeln!(
        input,
        r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
    )
    .ok()?;
    Some(output)
}

/// Proxy stdio until the agent closes its side or the upstream ends.
fn serve() -> i32 {
    catch_interrupt();
    let proxy = Proxy {
        client: Client(Arc::new(Mutex::new(std::io::stdout()))),
        owed: Arc::default(),
    };
    let (tx, lines_in) = mpsc::sync_channel(128);
    std::thread::spawn(move || {
        for line in lines() {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut inbox = Inbox {
        lines: lines_in,
        queue: VecDeque::new(),
        closed: false,
    };
    // Direct callers may omit the handshake. Otherwise retain the client's
    // capabilities but use a private request id on the new pipe.
    let mut init = json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{
        "protocolVersion":"2025-06-18","capabilities":{},
        "clientInfo":{"name":"careerbrew-linkedin","version":env!("CARGO_PKG_VERSION")}
    }});
    while let Some(message) = inbox.next(&proxy, None, Duration::ZERO) {
        let id = &message["id"];
        if id.is_null() || message.get("method").is_none() {
            continue;
        }
        if proxy.answer_discovery(&message, Some(&mut init)) {
            continue;
        }
        if message["method"] != "tools/call" {
            continue;
        }
        make_profile_parent();
        let started = upstream("serve").map(|mut command| {
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .process_group(0)
                .spawn()
        });
        let Some(Ok(mut child)) = started else {
            let failure = started.and_then(Result::err);
            proxy.fail_pending(&start_failed(failure.as_ref()), false);
            continue;
        };
        inbox.queue.push_front(message);
        if let Some(output) = handshake(&mut child, &init, &proxy, &mut inbox) {
            event("linkedin.start", &[status("ok")]);
            return forward(proxy, child, output, inbox);
        }
        signal(&child, libc::SIGKILL);
        let _ = child.wait();
        if INTERRUPTED.load(Ordering::SeqCst) {
            proxy.fail_pending("The LinkedIn proxy is shutting down.", true);
            return 0;
        }
        event(
            "linkedin.start",
            &[
                status("failed"),
                ("error", Canon::Str("upstream_exit".into())),
            ],
        );
        // A queued initialize can still set the parameters for a retry.
        for queued in inbox.queue.drain(..) {
            proxy.answer_discovery(&queued, Some(&mut init));
        }
        if inbox.closed {
            proxy.fail_pending(
                "LinkedIn startup failed after the agent closed its input.",
                true,
            );
            return 0;
        }
        proxy.fail_pending(START_FAILED, false);
    }
    0
}

fn forward(proxy: Proxy, mut child: Child, output: Output, mut inbox: Inbox) -> i32 {
    let Some(input) = child.stdin.take() else {
        return 2;
    };
    // The end of either side ends the session: `true` names the upstream.
    let (over, done) = mpsc::channel();
    let (finished, pumped) = mpsc::channel();
    let (reader, upstream_over) = (proxy.clone(), over.clone());
    std::thread::spawn(move || {
        for line in output.lines().map_while(Result::ok) {
            reader.server_line(&line);
        }
        let _ = upstream_over.send(true);
        reader.upstream_gone();
        let _ = finished.send(());
    });
    let writer = proxy.clone();
    let input: Arc<Mutex<Option<ChildStdin>>> = Arc::new(Mutex::new(Some(input)));
    let shared = input.clone();
    std::thread::spawn(move || {
        let gap = min_gap(env("CAREERBREW_LINKEDIN_MIN_GAP"));
        let mut last: Option<Instant> = None;
        while let Some(message) = inbox.next(&writer, last, gap) {
            if message["method"] == "tools/call" {
                last = Some(Instant::now());
            }
            let sent = shared.lock().ok().and_then(|mut input| {
                let input = input.as_mut()?;
                Some(writeln!(input, "{}", wire(&message)).and_then(|()| input.flush()))
            });
            if !matches!(sent, Some(Ok(()))) {
                writer.upstream_gone();
            }
        }
        // Said first, so the upstream's answer to this cannot overtake it.
        let _ = over.send(false);
        // Closing the upstream's input is how it is asked to stop.
        if let Ok(mut input) = shared.lock() {
            input.take();
        }
    });
    // The client thread may still wait on the agent: it is never joined.
    let mut exited: Option<Instant> = None;
    let upstream_first = loop {
        match done.recv_timeout(Duration::from_millis(100)) {
            Ok(upstream) => break upstream,
            Err(mpsc::RecvTimeoutError::Timeout) if !INTERRUPTED.load(Ordering::SeqCst) => {
                // The launcher is gone, but a child of it holds the output
                // open: no end of output will come.
                let gone = matches!(child.try_wait(), Ok(Some(_)));
                if gone && exited.get_or_insert_with(Instant::now).elapsed() >= wait_limit(10) {
                    signal(&child, libc::SIGKILL);
                    break true;
                }
            }
            Err(_) => break false,
        }
    };
    // A write that never returns holds the lock: `stop` ends that upstream.
    if let Ok(mut input) = input.try_lock() {
        input.take();
    }
    let code = stop(&mut child);
    // A grandchild may still hold the upstream's output: Python's 10 s limit.
    if pumped.recv_timeout(wait_limit(10)).is_err() {
        signal(&child, libc::SIGKILL);
        // A child outside the group may still hold it: answer what is owed.
        if pumped.recv_timeout(Duration::from_secs(1)).is_err() {
            proxy.upstream_gone();
        }
    }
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

/// Run one mode and return the exit code. `home`: `main` set the data root.
pub fn main(args: &[String], home: bool) -> i32 {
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
    // The role is read from the data folder: without it, nothing starts.
    let folder = env("CAREERBREW_HOME").is_some_and(|root| std::path::Path::new(&root).is_dir());
    if !(home && folder) {
        eprintln!("{NO_DATA}");
        return 2;
    }
    // Python stops on a `machine.yaml` that is one word or a list.
    if careerbrew_setup::machine::info().is_ok_and(|info| !(info.is_object() || info.is_null())) {
        eprintln!("{NO_ROLE}");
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
    make_profile_parent();
    match upstream(mode).map(|mut command| command.status()) {
        Some(Ok(done)) => {
            let code = done.code().unwrap_or(1);
            event(
                "linkedin.start",
                &[status(if code == 0 { mode } else { "failed" })],
            );
            code
        }
        failed => {
            eprintln!("{}", start_failed(failed.and_then(Result::err).as_ref()));
            2
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_opt_outs_were_checked_for_the_pin() {
        assert_eq!(OPT_OUT_CHECKED_FOR, VERSION);
    }

    #[test]
    fn a_gap_out_of_bounds_is_the_default() {
        let gap = |raw: &str| min_gap(Some(raw.to_owned())).as_secs_f64();
        for bad in ["-1", "61", "nan", "inf", "soon"] {
            assert_eq!(gap(bad), 3.0, "{bad}");
        }
        assert_eq!((gap("0"), gap("60"), gap(" 1.5 ")), (0.0, 60.0, 1.5));
        assert_eq!(min_gap(None).as_secs(), 3);
    }

    #[test]
    fn nothing_is_forwarded_after_the_upstream_has_ended() {
        let proxy = Proxy {
            client: Client(Arc::new(Mutex::new(std::io::stdout()))),
            owed: Arc::default(),
        };
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        assert!(proxy.agent_line(ping).is_some());
        proxy.upstream_gone();
        assert!(proxy.owed().pending.is_empty());
        assert!(proxy.agent_line(ping).is_none());
    }

    #[test]
    fn the_wire_carries_printable_ascii_only() {
        let line = wire(&json!({"a": "x\u{2028}y\u{7f}\u{1f600}"}));
        assert_eq!(line, r#"{"a":"x\u2028y\u007f\ud83d\ude00"}"#);
    }
}
