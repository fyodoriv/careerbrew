//! The native localhost front (rust-25).
//!
//! Native here: the host check, the token and its sign-in cookie
//! (`/api/session`), the corporate job-path guard, the response headers (CSP
//! and the rest), the error envelopes, `/api/changes`, `/api/tab-key`, unknown
//! GET routes and the built web files. A route marked `Ported` is answered by
//! `views` when its input has a shape the native view serves, and forwarded
//! otherwise. Every other route is forwarded to the
//! Python handler (`careerbrew serve` on a private port) through `ROUTES`,
//! which names the migration step that owns each one. The Python handler keeps
//! its response cache and warmer for the routes it
//! answers, so cached views behave exactly as before; a native POST asks it
//! to clear its cache too (`clear_python_cache`).

use crate::backend::{Backend, Limits};
use crate::http::{self, Request, Response};
use crate::json::{self, J};
use crate::token::{self, TokenSource};
use crate::version;
use careerbrew_vault::atomic::StoreError;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use chrono::{DateTime, FixedOffset};
use std::collections::HashSet;
use std::io::{BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::fd::FromRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The listen backlog. Python's stdlib default of 5 reset the extra
/// connections of a Dashboard burst (AGENTS.md Gotcha, issue #142).
pub const LISTEN_BACKLOG: i32 = 128;
pub const SIGN_IN: &str = "fix: run `careerbrew open` in a terminal";
pub const CSP: &str = "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'";
pub const JOB_PATHS: &[&str] = &[
    "/api/jobs",
    "/api/interviews",
    "/api/cards",
    "/api/study",
    "/api/library",
    "/api/explanations",
    "/api/exercises",
    "/api/drill",
    "/api/indie",
];
pub const VOICE_MAX_BYTES: i64 = 12_000_000;
pub const POST_MAX_BYTES: i64 = 64_000;

/// The 502 of a view only Python builds, where there is no interpreter.
pub const NO_PYTHON: &str = "this view needs Python, which is not installed for this checkout (fix: run `uv sync` in the careerbrew folder, then restart the web app)";

/// The 502 of a write that this server did not run and cannot hand over.
pub const WRITE_REFUSED: &str = "this change was not made and nothing was saved, because the app cannot apply it to these values or your saved files (fix: check the values, run `careerbrew data show <file> --keys` to find a damaged file, then try again; a checkout without Python also needs `uv sync`)";

/// A session answer (body and extra headers) or an API error, or a bad-request text.
type SessionResult = Result<(J, Vec<(String, String)>), Result<ApiError, String>>;

#[derive(Clone, Copy)]
enum Credential<'a> {
    Token(&'a str),
    Scoped(&'a str, &'a str),
}

/// Who answers a route: this server, or the Python handler until the named
/// step ports the route's domain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Native,
    /// Answered by `views` once the named step has merged; a shape the view
    /// does not serve is forwarded to the Python handler.
    Ported(&'static str),
    Python(&'static str),
}

pub struct Route {
    pub method: &'static str,
    pub path: &'static str,
    /// A prefix route (`/api/focus/<block>`); otherwise the path is exact.
    pub prefix: bool,
    pub owner: Owner,
}

impl Route {
    /// Only the static route pattern contributes to this identifier.
    pub fn handover_name(&self) -> String {
        let stem = self
            .path
            .trim_start_matches("/api/")
            .trim_end_matches('/')
            .replace('/', ".");
        let suffix = if self.prefix { ".item" } else { "" };
        format!("web.{}.{stem}{suffix}", self.method.to_ascii_lowercase())
    }
}

/// A view whose saved records cannot be read ends here, with one sentence.
fn stopped(message: &str) -> Option<crate::views::Answer> {
    Some(Err((500, message.to_owned())))
}

fn record_forward(root: &Path, req: &Request) {
    let (name, reason) = match route(&req.method, req.path()) {
        Some(r) => (
            r.handover_name(),
            if matches!(r.owner, Python(_)) {
                "webroute"
            } else {
                "webguard"
            },
        ),
        None => (String::from("web.other"), "unmapped"),
    };
    emit(
        root,
        "web.python_handoff",
        vec![
            ("command", Canon::Str(name)),
            ("reason", Canon::Str(reason.into())),
        ],
    );
}

const fn get(path: &'static str, owner: Owner) -> Route {
    Route {
        method: "GET",
        path,
        prefix: false,
        owner,
    }
}
const fn get_prefix(path: &'static str, owner: Owner) -> Route {
    Route {
        method: "GET",
        path,
        prefix: true,
        owner,
    }
}
const fn post(path: &'static str, owner: Owner) -> Route {
    Route {
        method: "POST",
        path,
        prefix: false,
        owner,
    }
}
const fn post_prefix(path: &'static str, owner: Owner) -> Route {
    Route {
        method: "POST",
        path,
        prefix: true,
        owner,
    }
}

use Owner::{Native, Ported, Python};

/// Every API route of `server.py`, with its owner. `/api/session*` and the
/// static files are handled before this table, natively.
pub const ROUTES: &[Route] = &[
    get("/api/changes", Native),
    get("/api/tab-key", Native),
    get("/api/ping", Native),
    get("/api/handovers", Native),
    get("/api/workday", Native),
    get("/api/checks", Ported("rust-32")),
    get("/api/overview", Ported("rust-17")),
    get("/api/today", Ported("rust-17")),
    get("/api/week", Ported("rust-17")),
    get("/api/daylog", Ported("rust-17")),
    get_prefix("/api/daylog/", Ported("rust-17")),
    get("/api/inbox", Ported("rust-17")),
    get("/api/jobs", Ported("rust-19")),
    get("/api/jobs/search", Ported("rust-19")),
    get("/api/jobs/profession", Ported("rust-19")),
    get("/api/interviews", Ported("rust-19")),
    get_prefix("/api/interviews/", Ported("rust-19")),
    get("/api/work", Ported("rust-18")),
    get("/api/work/projects", Ported("rust-09")),
    get("/api/standup", Ported("rust-18")),
    get("/api/priority", Ported("rust-09")),
    get("/api/focus", Ported("rust-09")),
    // The blocks of `focus_views`; the planner blocks forward.
    get_prefix("/api/focus/", Ported("rust-09")),
    get("/api/promises", Ported("rust-09")),
    get("/api/agents", Ported("rust-10")),
    get("/api/feed/asks", Ported("rust-13")),
    get("/api/feed/health", Ported("rust-14")),
    get("/api/notifications", Ported("rust-14")),
    get("/api/checklist", Ported("rust-24")),
    get("/api/review", Ported("rust-24")),
    get("/api/reports", Ported("rust-24")),
    get_prefix("/api/reports/", Ported("rust-24")),
    get("/api/time-saved", Ported("rust-24")),
    get("/api/config", Ported("rust-02")),
    get("/api/actions", Ported("rust-26")),
    get("/api/setup", Ported("rust-07")),
    get("/api/cards", Ported("rust-20")),
    get("/api/study", Ported("rust-20")),
    get("/api/library", Ported("rust-20")),
    get_prefix("/api/library/", Ported("rust-20")),
    get("/api/teach", Ported("rust-21")),
    get("/api/teach/improvements", Ported("rust-21")),
    get("/api/drill", Ported("rust-21")),
    get("/api/goals", Ported("rust-21")),
    get("/api/growth", Ported("rust-30")),
    get("/api/mistakes", Ported("rust-21")),
    get("/api/exercises", Ported("rust-22")),
    get("/api/indie", Ported("rust-24")),
    post_prefix("/api/inbox/", Ported("rust-17")),
    post_prefix("/api/inbox-group/", Ported("rust-17")),
    post("/api/pm/draft", Ported("rust-17")),
    post("/api/pm/send", Ported("rust-17")),
    post_prefix("/api/watch/", Ported("rust-17")),
    post_prefix("/api/notifications/", Ported("rust-14")),
    post_prefix("/api/promises/", Ported("rust-09")),
    post("/api/tasks", Ported("rust-09")),
    post_prefix("/api/tasks/", Ported("rust-09")),
    post_prefix("/api/actions/", Ported("rust-26")),
    post("/api/timing", Ported("rust-24")),
    post("/api/config", Ported("rust-02")),
    post("/api/drill/voice", Ported("rust-23")),
    post("/api/teach/complete", Ported("rust-21")),
    post("/api/teach/draft", Ported("rust-21")),
    post("/api/teach/feedback", Ported("rust-21")),
    post("/api/goals", Ported("rust-21")),
    post("/api/jobs/choose", Ported("rust-19")),
    post("/api/jobs/unchoose", Ported("rust-19")),
    post("/api/jobs/profession", Ported("rust-19")),
    post_prefix("/api/approvals/", Ported("rust-04")),
    post_prefix("/api/cards/", Ported("rust-20")),
    post_prefix("/api/explanations/", Ported("rust-20")),
];

/// The owner of `method path`: an exact route first, then the longest prefix.
/// An unknown POST still goes to Python, which checks the body before its 404.
pub fn owner(method: &str, path: &str) -> Option<Owner> {
    route(method, path)
        .map(|r| r.owner)
        .or_else(|| (method == "POST").then_some(Python("rust-25")))
}

fn route(method: &str, path: &str) -> Option<&'static Route> {
    let mut best: Option<&Route> = None;
    for route in ROUTES.iter().filter(|r| r.method == method) {
        if !route.prefix && route.path == path {
            return Some(route);
        }
        if route.prefix
            && path.starts_with(route.path)
            && best.is_none_or(|b| route.path.len() > b.path.len())
        {
            best = Some(route);
        }
    }
    best
}

struct ApiError {
    status: u16,
    message: String,
    /// The Python exception name, for an error Python logs as `web.api`.
    fault: Option<&'static str>,
}

fn api_error(status: u16, message: impl Into<String>) -> ApiError {
    ApiError {
        status,
        message: message.into(),
        fault: None,
    }
}

const INFINITE_AGE: &str = "web_token_max_days is infinity, so set it to a number of days";

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// The token cannot be read or saved, or its age is infinity: Python answers
/// 500 on a view (#840).
fn token_fault(name: &'static str) -> ApiError {
    let message = match name {
        "OverflowError" => format!("server error: {INFINITE_AGE}"),
        _ => "server error: the sign-in token cannot be read or saved, so check the data folder"
            .to_owned(),
    };
    ApiError {
        fault: Some(name),
        ..api_error(500, message)
    }
}

/// On a POST and on `/api/session`, Python counts an infinite age as bad
/// input: 400, and no `web.api` row.
fn as_bad_input(error: ApiError) -> ApiError {
    match error.fault {
        Some("OverflowError") => api_error(400, format!("bad request: {INFINITE_AGE}")),
        _ => error,
    }
}

/// What the saved `machine.yaml` says about the job-hunt guard.
enum Role {
    Corporate,
    Personal,
    Unrecognized,
    /// Python fails on this file; the class is for the event log.
    Broken(&'static str),
    InvalidYaml(usize),
}

const INTERVIEW_CHANGES: &str = "/api/interviews?changed=1";
const ROLE_UNREADABLE: &str = "server error: machine.yaml cannot be read, so check it with careerbrew data edit machine.yaml.";

/// Server-instance state. Lifecycle: one per `Server`; it goes away with it.
pub struct State {
    pub ctx: Context,
    pub port: u16,
    pub tokens: TokenSource,
    /// The key the page encrypts its per-tab view copies with: random per
    /// server, held only in this process's memory.
    pub tab_key: String,
    pub dist: PathBuf,
    response_cache: crate::response_cache::ResponseCache,
    budget_poll: Mutex<crate::setup_views::BudgetPoll>,
    /// The Python handler's private port; 0 while none answers.
    pub backend: Arc<AtomicU16>,
    /// Starts the handler on the first forwarded request; unset with no
    /// interpreter.
    on_demand: OnceLock<Backend>,
    practice_runner: Option<crate::teach_view::PracticeRunnerFactory>,
    /// `telemetry._views_seen`: the (view, local day) pairs that already
    /// wrote `web.view`. Server-instance scope: it lives and dies with this
    /// `State`, like the Python handler's module set in its own process.
    pub views_seen: Mutex<HashSet<(String, String)>>,
    // This server instance orders Practice reads against grade writes.
    practice: Mutex<()>,
}

/// `telemetry.VIEW_ROUTES`: the web app's views by route name.
pub const VIEW_ROUTES: &[&str] = &[
    "today",
    "workday",
    "focus",
    "feed.asks",
    "week",
    "daylog",
    "daylog.day",
    "work",
    "work.projects",
    "priority",
    "agents",
    "jobs",
    "jobs.search",
    "jobs.profession",
    "interviews",
    "interviews.company",
    "overview",
    "inbox",
    "checklist",
    "standup",
    "actions",
    "review",
    "setup",
    "cards",
    "library",
    "library.page",
    "teach",
    "drill",
    "goals",
    "mistakes",
    "exercises",
    "reports",
    "reports.page",
    "promises",
    "indie",
    "checks",
];

fn random_bytes(n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut buf))
        .expect("the system random source is readable");
    buf
}

pub fn token_urlsafe() -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(random_bytes(32))
}

pub fn new_tab_key() -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(random_bytes(32))
}

struct EventClock;
impl careerbrew_vault::events::Clock for EventClock {
    fn stamp(&self) -> String {
        // Python events.stamp() reads the wall clock, not CAREERBREW_NOW.
        chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
    }
    fn version(&self) -> String {
        careerbrew_vault::events::project_version().into()
    }
}

/// `events.emit`: content-free fields only; a log line never fails a request.
pub fn emit(root: &Path, event: &str, fields: Vec<(&str, Canon)>) {
    let fields = fields
        .into_iter()
        .map(|(k, v)| (Canon::Str(k.into()), v))
        .collect::<Vec<_>>();
    let _ = careerbrew_vault::events::emit(
        root,
        std::env::var("CAREERBREW_EVENTS").ok().as_deref(),
        event,
        &Canon::Map(fields),
        &EventClock,
    );
}

fn int(v: i64) -> Canon {
    Canon::Int(v.into())
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn headers_for(ctype: &str, len: usize, extra: &[(String, String)]) -> Vec<(String, String)> {
    let mut h = vec![
        ("Content-Type".to_owned(), ctype.to_owned()),
        ("Content-Length".to_owned(), len.to_string()),
    ];
    h.extend(extra.iter().cloned());
    h.extend(
        [
            ("X-Content-Type-Options", "nosniff"),
            ("Referrer-Policy", "no-referrer"),
            ("Content-Security-Policy", CSP),
            ("Cross-Origin-Resource-Policy", "same-origin"),
            ("Cache-Control", "no-store"),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned())),
    );
    h
}

/// `Handler._send`: every answer carries the same security headers.
pub fn send(status: u16, body: Vec<u8>, ctype: &str, extra: &[(String, String)]) -> Response {
    Response {
        status,
        headers: headers_for(ctype, body.len(), extra),
        body,
    }
}

pub fn send_json(status: u16, data: &J, extra: &[(String, String)]) -> Response {
    send(
        status,
        json::dumps(data).into_bytes(),
        "application/json",
        extra,
    )
}

/// `_route`: the event-log name; a path parameter is content and never logged.
pub fn route_name(path: &str) -> String {
    for (prefix, name) in [
        ("/api/library/", "library.page"),
        ("/api/daylog/", "daylog.day"),
        ("/api/interviews/", "interviews.company"),
        ("/api/reports/", "reports.page"),
    ] {
        if path.starts_with(prefix) {
            return name.into();
        }
    }
    let name = path.strip_prefix("/api/").unwrap_or(path).replace('/', ".");
    let name = name.chars().take(48).collect::<String>();
    if name.is_empty() {
        "api".into()
    } else {
        name
    }
}

/// Python `repr(str)` for the short header values an int() error quotes.
pub(crate) fn py_repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

/// `int(headers.get("Content-Length", "0") or 0)`; Err holds Python's message.
fn content_length(req: &Request) -> Result<i64, String> {
    let raw = req.header("Content-Length").unwrap_or("0");
    if raw.is_empty() {
        return Ok(0);
    }
    token::py_int(raw)
        .ok_or_else(|| format!("invalid literal for int() with base 10: {}", py_repr(raw)))
}

fn bad_request(root: &Path, message: &str) -> Response {
    let terms = match careerbrew_setup::redaction::terms_for_print(root) {
        Ok(terms) => terms,
        Err(reason) => return send_json(500, &json::error(reason), &[]),
    };
    let text = format!("bad request: {message}");
    send_json(
        400,
        &json::error(careerbrew_policy::outputs::cut(&text, 300, &terms)),
        &[],
    )
}

impl State {
    pub fn new(ctx: Context, port: u16, pinned: Option<String>, dist: PathBuf) -> Self {
        Self {
            ctx,
            port,
            tokens: TokenSource::new(pinned),
            tab_key: new_tab_key(),
            dist,
            response_cache: Default::default(),
            budget_poll: Default::default(),
            backend: Arc::new(AtomicU16::new(0)),
            on_demand: OnceLock::new(),
            practice_runner: None,
            views_seen: Mutex::new(HashSet::new()),
            practice: Mutex::new(()),
        }
    }

    /// Select an exercise runner for this server instance. The usual server
    /// discovers the learner's interpreter when the route needs it.
    pub fn with_practice_runner(
        mut self,
        runner: crate::teach_view::PracticeRunnerFactory,
    ) -> Self {
        self.practice_runner = Some(runner);
        self
    }

    /// Start the Python handler only when a request needs it.
    pub fn handler_on_demand(&self, python: PathBuf) {
        let mut backend = Backend::new(
            python,
            self.ctx.root.clone(),
            Arc::clone(&self.backend),
            Limits::default(),
        );
        // The handler checks each forwarded request, so it needs the token.
        backend.pinned = self.tokens.pinned.clone();
        let _ = self.on_demand.set(backend);
    }

    /// The handler's port, after starting it when it is not up; 0 when none
    /// answers.
    pub fn backend_port(&self) -> u16 {
        match self.on_demand.get() {
            Some(backend) => backend.port(),
            None => self.backend.load(Ordering::SeqCst),
        }
    }

    /// `telemetry.note_view`: `web.view` for a view this server answered,
    /// once per view per local day. A log line never fails a request.
    fn note_view(&self, route: &str) {
        if !VIEW_ROUTES.contains(&route) {
            return;
        }
        let today = token::local_now(&self.ctx).date_naive().to_string();
        let first = self
            .views_seen
            .lock()
            .map(|mut seen| seen.insert((route.to_owned(), today)))
            .unwrap_or(false);
        if first {
            emit(
                self.root(),
                "web.view",
                vec![
                    ("route", Canon::Str(route.into())),
                    ("story", Canon::Str("us-89".into())),
                ],
            );
        }
    }

    fn root(&self) -> &Path {
        &self.ctx.root
    }

    fn host_ok(&self, req: &Request) -> bool {
        let host = req.header("Host").unwrap_or("");
        host == format!("127.0.0.1:{}", self.port) || host == format!("localhost:{}", self.port)
    }

    /// Python's `web.api` error row and stderr line: the class only.
    fn log_fault(&self, started: Instant, kind: &str, route: &str, name: &str) {
        self.api_error(started, route, &name.to_ascii_lowercase());
        eprintln!("careerbrew serve: {kind} {route} failed: {name}");
    }

    fn check_token(
        &self,
        credential: Credential<'_>,
    ) -> Result<(String, Option<DateTime<FixedOffset>>), ApiError> {
        if let Some(name) = self.tokens.fault(&self.ctx) {
            return Err(token_fault(name));
        }
        let (tok, expires) = self.tokens.current(&self.ctx);
        let valid = match credential {
            Credential::Token(given) => ct_eq(given.as_bytes(), tok.as_bytes()),
            Credential::Scoped(cookie, proof) => {
                let cookie_ok = ct_eq(
                    cookie.as_bytes(),
                    self.cookie_value(&tok, "cookie").as_bytes(),
                );
                let proof_ok = ct_eq(
                    proof.as_bytes(),
                    self.cookie_value(&tok, "origin").as_bytes(),
                );
                cookie_ok & proof_ok
            }
        };
        if tok.is_empty() || !valid {
            return Err(api_error(
                401,
                format!("missing or wrong token ({SIGN_IN})"),
            ));
        }
        if let Some(at) = expires {
            if token::now(&self.ctx) >= at {
                return Err(api_error(
                    401,
                    format!("the sign-in expired after web_token_max_days ({SIGN_IN})"),
                ));
            }
        }
        // Use the same snapshot for the reply, even during a rotation.
        Ok((tok, expires))
    }

    /// `machine.role()` of the saved `machine.yaml`, read as PyYAML reads it.
    fn machine_role(&self) -> Role {
        use careerbrew_vault::atomic::StoreError;
        use careerbrew_vault::pyyaml_read::read;

        let text = match self
            .ctx
            .store()
            .read_text(&self.root().join("machine.yaml"), None, false)
        {
            Ok(Some(text)) => text,
            Ok(None) => return Role::Personal,
            Err(StoreError::Utf8) => return Role::Broken("UnicodeDecodeError"),
            Err(_) => return Role::Broken("OSError"),
        };
        match read(&text) {
            Ok(Canon::Map(fields)) => {
                let role = fields
                    .iter()
                    .rev()
                    .find(|(key, _)| matches!(key, Canon::Str(key) if key == "role"));
                match role {
                    Some((_, Canon::Str(role))) if role == "corporate" => Role::Corporate,
                    Some((_, Canon::Str(role))) if role == "personal" => Role::Personal,
                    None => Role::Personal,
                    _ => Role::Unrecognized,
                }
            }
            Ok(other) if !careerbrew_day::inbox::truthy(&other) => Role::Personal,
            Ok(_) => Role::Broken("AttributeError"),
            Err(_) => {
                let line = text
                    .lines()
                    .position(|s| s.contains('\t') || s.chars().any(char::is_control))
                    .map(|index| index + 1)
                    .or_else(|| {
                        (1..=text.lines().count().min(64)).rev().find(|n| {
                            let prefix = text.lines().take(*n - 1).collect::<Vec<_>>().join("\n");
                            read(&prefix).is_ok()
                        })
                    })
                    .unwrap_or(1);
                Role::InvalidYaml(line)
            }
        }
    }

    fn guard(&self, req: &Request, path: &str) -> Result<(), Outcome> {
        let started = Instant::now();
        let answer = |error: ApiError| {
            let error = if req.method == "POST" {
                as_bad_input(error)
            } else {
                error
            };
            if let Some(name) = error.fault {
                let (kind, route) = match req.method.as_str() {
                    "GET" => ("view", route_name(path)),
                    _ => ("post", act_route(path)),
                };
                self.log_fault(started, kind, &route, name);
            }
            Outcome::Answer(send_json(error.status, &json::error(error.message), &[]))
        };
        if !self.host_ok(req) {
            return Err(answer(api_error(403, "bad host")));
        }
        self.check_token(Credential::Token(
            req.header("X-Careerbrew-Token").unwrap_or(""),
        ))
        .map_err(answer)?;
        let corporate = match self.machine_role() {
            Role::Corporate => true,
            // An automatic job-search read must agree with the role on Today.
            Role::Unrecognized if req.target == INTERVIEW_CHANGES => {
                return Err(answer(api_error(403, "Personal machine role required.")));
            }
            Role::Personal | Role::Unrecognized => false,
            Role::InvalidYaml(line) => {
                let message = careerbrew_vault::damaged::message(
                    "machine.yaml",
                    &format!("line {line}"),
                    "invalid YAML for role",
                    "restore it from a backup",
                );
                return Err(answer(api_error(
                    if req.method == "POST" { 400 } else { 500 },
                    message,
                )));
            }
            // As Python: no guarded request is answered when the role cannot
            // be read.
            // A Python POST answers 400 with no event for its input errors.
            Role::Broken("AttributeError" | "UnicodeDecodeError") if req.method == "POST" => {
                return Err(answer(api_error(400, ROLE_UNREADABLE)));
            }
            Role::Broken(class) => {
                let route = if req.method == "GET" {
                    route_name(path)
                } else {
                    act_route(path)
                };
                self.api_error(started, &route, class);
                return Err(answer(api_error(500, ROLE_UNREADABLE)));
            }
        };
        if corporate && JOB_PATHS.iter().any(|p| path.starts_with(p)) {
            return Err(answer(api_error(
                403,
                "job-hunt views are personal-only; this is a corporate machine",
            )));
        }
        Ok(())
    }

    fn own_page(req: &Request, required: bool) -> bool {
        match req.header("Sec-Fetch-Site") {
            Some(site) => site == "same-origin",
            None => !required,
        }
    }

    fn cookie_name(&self) -> String {
        format!("careerbrew-{}", self.port)
    }

    // Browser-profile scope. The HttpOnly cookie and origin proof are
    // independent. Both survive a restart and expire with the same token.
    fn cookie_value(&self, token: &str, purpose: &str) -> String {
        use hmac::{Hmac, Mac};
        let mut mac =
            Hmac::<sha2::Sha256>::new_from_slice(token.as_bytes()).expect("any key length");
        mac.update(format!("careerbrew-cookie-v1:{}:{purpose}", self.port).as_bytes());
        format!("{:x}", mac.finalize().into_bytes())
    }

    fn cookie_token<'a>(&self, req: &'a Request) -> Option<Credential<'a>> {
        let name = self.cookie_name();
        let scoped = format!("{name}-scoped");
        let mut legacy = None;
        for part in req.header("Cookie").unwrap_or("").split(';') {
            let part = part.trim();
            let (k, v) = part.split_once('=').unwrap_or((part, ""));
            if k == scoped {
                return Some(Credential::Scoped(
                    v.trim(),
                    req.header("X-Careerbrew-Proof").unwrap_or(""),
                ));
            }
            if k == name && !v.trim().is_empty() {
                legacy = Some(Credential::Token(v.trim()));
            }
        }
        legacy
    }

    fn set_cookie(
        &self,
        req: &Request,
        token: &str,
        expires: Option<DateTime<FixedOffset>>,
    ) -> (J, Vec<(String, String)>) {
        let left = match expires {
            Some(at) => (at - token::now(&self.ctx)).num_seconds(),
            None => token::token_days(&self.ctx) * 86_400,
        };
        let days_left = left.div_euclid(86_400);
        let body = |cookie: bool| {
            json::obj(vec![
                ("signed_in", J::Bool(true)),
                ("days_left", J::Int(days_left)),
                ("cookie", J::Bool(cookie)),
            ])
        };
        if req.header("Host") != Some(format!("127.0.0.1:{}", self.port).as_str()) {
            return (body(false), Vec::new());
        }
        let name = self.cookie_name();
        let age = left.max(0);
        let value = self.cookie_value(token, "cookie");
        let headers = vec![
            ("Set-Cookie".to_owned(), format!("{name}-scoped={value}; Max-Age={age}; Path=/api/session; HttpOnly; SameSite=Strict")),
            // Delete any pre-upgrade root credential in this browser.
            ("Set-Cookie".to_owned(), format!("{name}=; Max-Age=0; Path=/; HttpOnly; SameSite=Strict")),
            ("X-Careerbrew-Proof".to_owned(), self.cookie_value(token, "origin")),
        ];
        (body(true), headers)
    }

    /// A pinned token is not stored, so the native program could not prove
    /// the owner with it. Stores a current token by the clock the program
    /// checks it with. Requests still need the pinned token.
    fn store_owner_proof(&self) {
        if !self.tokens.pinned.is_empty() {
            self.web_token_at(token::proof_now(&self.ctx));
            // The token is not the action's own change, and nothing was
            // written before it: Python may still run a handed-over action.
            careerbrew_vault::write_mark::reset();
        }
    }

    // The request guard has checked the header. Also enforce the stored
    // proof and wall-clock expiry used by the action subprocess.
    fn drill_owner(&self, req: &Request) -> bool {
        self.store_owner_proof();
        token::stored_token(&self.ctx).is_some_and(|(stored, created)| {
            let pinned = !self.tokens.pinned.is_empty();
            (pinned
                || req
                    .header("X-Careerbrew-Token")
                    .is_some_and(|given| ct_eq(given.as_bytes(), stored.as_bytes())))
                && token::proof_now(&self.ctx) < token::expires(&self.ctx, created)
        })
    }

    /// `web_token()`: the stable token, made when missing or expired, under `day/web.lock`.
    pub fn web_token(&self) -> String {
        self.web_token_at(token::now(&self.ctx)).0
    }

    /// The token, and the exception name when a new one could not be saved.
    fn web_token_at(&self, now: DateTime<FixedOffset>) -> (String, Option<&'static str>) {
        let root = self.root();
        let _ = std::fs::create_dir_all(root.join("day"));
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(root.join("day").join("web.lock"));
        let fd = lock.as_ref().map(std::os::fd::AsRawFd::as_raw_fd).ok();
        if let Some(fd) = fd {
            // SAFETY: flock on an open descriptor this function owns.
            unsafe { libc::flock(fd, libc::LOCK_EX) };
        }
        let reason = match token::stored_token(&self.ctx) {
            Some((tok, created)) if now < token::expires(&self.ctx, created) => return (tok, None),
            Some(_) => "age",
            None => "first",
        };
        let tok = token_urlsafe();
        let created = now.format("%Y-%m-%dT%H:%M:%S%:z").to_string();
        let record = Canon::Map(vec![
            (Canon::Str("token".into()), Canon::Str(tok.clone())),
            (Canon::Str("created".into()), Canon::Str(created)),
        ]);
        let failed = self
            .ctx
            .store()
            .write_json(&token::web_token_path(root), &record)
            .err()
            .map(|error| match error {
                StoreError::Io(error) => token::os_error_name(error.kind()),
                _ => "OSError",
            });
        if failed.is_none() {
            emit(
                root,
                "web.token",
                vec![("status", Canon::Str(reason.into()))],
            );
        }
        (tok, failed)
    }

    fn open_tab(&self, req: &Request, raw_body: &[u8]) -> Result<u16, Result<ApiError, String>> {
        let length = content_length(req).map_err(Err)?;
        if !(0..=1000).contains(&length) {
            return Err(Ok(api_error(400, "Content-Length must be 0 to 1000")));
        }
        // `json.loads(body or b"{}")`: its error text is the 400 answer.
        let raw_body = if raw_body.is_empty() {
            b"{}".as_slice()
        } else {
            raw_body
        };
        let body = crate::pyjson::loads(raw_body).map_err(Err)?;
        // `str(body.get("view", ""))` must be 1 to 20 letters a to z.
        let word = body.get("view").and_then(crate::pyjson::PyJson::word);
        let view = word
            .as_deref()
            .filter(|v| (1..=20).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_lowercase()))
            .unwrap_or("today");
        let token = if self.tokens.pinned.is_empty() {
            if let Some(name) = self.tokens.fault(&self.ctx) {
                return Err(Ok(token_fault(name)));
            }
            // A tab with a token the server never saved could not sign in.
            let (token, failed) = self.web_token_at(token::now(&self.ctx));
            if let Some(name) = failed {
                return Err(Ok(token_fault(name)));
            }
            token
        } else {
            self.tokens.pinned.clone()
        };
        // Browser diagnostics can repeat the sign-in URL in the server log.
        let url = format!("http://127.0.0.1:{}/#/{view}&token={token}", self.port);
        if !launch_browser(&url, true) {
            return Err(Ok(api_error(
                409,
                format!("could not open a browser from the web app here ({SIGN_IN})"),
            )));
        }
        Ok(200)
    }

    /// `Handler._session`.
    fn session(&self, method: &str, path: &str, req: &Request, body: &[u8]) -> Response {
        let action = match (method, path) {
            ("POST", "/api/session") => "set",
            ("GET", "/api/session") => "restore",
            ("POST", "/api/session/open") => "open",
            _ => return send_json(404, &json::error("no such endpoint"), &[]),
        };
        let cookie = self.cookie_token(req);
        let had_cookie = cookie.is_some();
        let started = Instant::now();
        let result: SessionResult = (|| {
            if !self.host_ok(req) {
                return Err(Ok(api_error(403, "bad host")));
            }
            if !Self::own_page(req, action == "open") {
                return Err(Ok(api_error(
                    403,
                    format!("only careerbrew's own pages may sign in ({SIGN_IN})"),
                )));
            }
            match action {
                "set" => {
                    let (token, expires) = self
                        .check_token(Credential::Token(
                            req.header("X-Careerbrew-Token").unwrap_or(""),
                        ))
                        .map_err(Ok)?;
                    Ok(self.set_cookie(req, &token, expires))
                }
                "restore" => {
                    let (token, expires) = self
                        .check_token(cookie.unwrap_or(Credential::Token("")))
                        .map_err(Ok)?;
                    let headers = if matches!(cookie, Some(Credential::Token(_))) {
                        self.set_cookie(req, &token, expires).1
                    } else {
                        Vec::new()
                    };
                    Ok((json::obj(vec![("token", json::s(token))]), headers))
                }
                _ => {
                    self.open_tab(req, body)?;
                    Ok((json::obj(vec![("opened", J::Bool(true))]), Vec::new()))
                }
            }
        })();
        match result.map_err(|error| error.map(as_bad_input)) {
            Ok((data, extra)) => {
                emit(
                    self.root(),
                    "web.session",
                    vec![
                        ("route", Canon::Str(action.into())),
                        ("status", Canon::Str("ok".into())),
                        ("cookie", Canon::Bool(had_cookie)),
                    ],
                );
                send_json(200, &data, &extra)
            }
            // Python logs a broken token file as an API error (#840).
            Err(Ok(ApiError {
                status,
                message,
                fault: Some(name),
            })) => {
                // Python's row names the route `session`, its line the action.
                self.api_error(started, "session", &name.to_ascii_lowercase());
                eprintln!("careerbrew serve: session {action} failed: {name}");
                send_json(status, &json::error(message), &[])
            }
            Err(Ok(e)) => {
                emit(
                    self.root(),
                    "web.session",
                    vec![
                        ("route", Canon::Str(action.into())),
                        ("status", Canon::Str("refused".into())),
                        ("code", int(i64::from(e.status))),
                        ("cookie", Canon::Bool(had_cookie)),
                    ],
                );
                send_json(e.status, &json::error(e.message), &[])
            }
            Err(Err(message)) => bad_request(self.root(), &message),
        }
    }

    /// `Handler._static`: built files from the dist folder, else index.html.
    fn static_file(&self, path: &str) -> Response {
        let rel = if path.is_empty() || path == "/" {
            "index.html"
        } else {
            path.trim_start_matches('/')
        };
        let dist = std::fs::canonicalize(&self.dist).unwrap_or_else(|_| self.dist.clone());
        let file = std::fs::canonicalize(self.dist.join(rel))
            .ok()
            .filter(|f| f.starts_with(&dist) && f.is_file())
            .unwrap_or_else(|| self.dist.join("index.html"));
        match std::fs::read(&file) {
            Ok(bytes) => {
                let ctype = crate::mime::guess(&file.to_string_lossy())
                    .unwrap_or_else(|| "application/octet-stream".into());
                send(200, bytes, &ctype, &[])
            }
            Err(_) => send(
                404,
                b"web app not built: cd web && npm ci && npm run build".to_vec(),
                "text/plain",
                &[],
            ),
        }
    }

    fn native_get(&self, path: &str, req: Option<&Request>) -> Option<J> {
        match path {
            // Python's answer: the server is up and takes this token.
            "/api/ping" => Some(json::obj(vec![
                ("ok", J::Bool(true)),
                ("warm", json::s(self.response_cache.warm_state(&self.ctx))),
            ])),
            // This machine's hand-overs to Python (#1682). Python has no such
            // route: the count exists for the native program only.
            "/api/handovers" => Some(handovers_get()),
            "/api/checks" => checks_get(self.root()),
            "/api/config" => crate::views::config_get(&self.ctx),
            "/api/feed/health" => crate::views::feed_health_get(&self.ctx),
            // Watcher heartbeats must not invalidate the open views (US-64).
            "/api/changes" => {
                let version = version::files_version(self.root(), version::CHANGE_DIRS);
                let mut fields = vec![("version", json::s(&version))];
                if req.and_then(|r| r.header("X-Careerbrew-Budget")) == Some("1") {
                    let warning = self
                        .budget_poll
                        .lock()
                        .expect("budget poll")
                        .read(&self.ctx, &version);
                    fields.push(("budget_warning", warning.map_or(J::Null, json::s)));
                }
                // Existing clients compare the entire reply. Only the panel asks for this field.
                if req.and_then(|r| r.header("X-Careerbrew-Watcher")) == Some("1") {
                    fields.push((
                        "watch_reload_failed",
                        crate::watch_acts::reload_failed(&self.ctx).map_or(J::Null, J::Bool),
                    ));
                }
                Some(json::obj(fields))
            }
            "/api/tab-key" => Some(json::obj(vec![(
                "key",
                if token::tab_cache_on(&self.ctx) {
                    json::s(self.tab_key.clone())
                } else {
                    J::Null
                },
            )])),
            _ => None,
        }
    }

    /// A ported GET view: `native_get`, or a read-only view of `reads`
    /// (which may answer an API error). None forwards the request.
    fn native_read(&self, path: &str) -> Option<crate::reads::Answer> {
        if path == "/api/jobs" || path.starts_with("/api/interviews") {
            return crate::jobs_views::read(&self.ctx, &self.dist, path);
        }
        if path == "/api/drill" {
            return crate::drill_views::read(&self.ctx);
        }
        if let Some(answer) = crate::tutor_views::read(&self.ctx, &self.dist, path) {
            return Some(answer);
        }
        if crate::work_views::serves(path) {
            let answer = crate::work_views::get(&self.ctx, path);
            return match path {
                "/api/checklist" => answer.or_else(|| stopped(crate::work_views::BAD_CHECKLIST)),
                "/api/time-saved" => answer.or_else(|| stopped(crate::work_views::BAD_TIMING)),
                _ => answer,
            };
        }
        if crate::work_rest::serves(path) {
            return crate::work_rest::get(&self.ctx, path);
        }
        if let Some(reference) = path.strip_prefix("/api/reports/") {
            return crate::reads::report_page_get(&self.ctx, reference)
                .or_else(|| stopped(crate::reads::BAD_PAGES));
        }
        if let Some(day) = path.strip_prefix("/api/daylog/") {
            return crate::day_views::daylog_day_get(&self.ctx, day);
        }
        match path {
            "/api/notifications" => crate::views::notifications_get(&self.ctx),
            "/api/inbox" => crate::day_views::inbox_get(&self.ctx).map(Ok),
            "/api/setup" => crate::setup_views::setup(&self.ctx)
                .or_else(|| stopped(crate::setup_views::BAD_SETUP)),
            "/api/config" => self
                .native_get(path, None)
                .map(Ok)
                .or_else(|| stopped(crate::views::BAD_SETTINGS)),
            "/api/overview" => crate::day_views::overview_get(&self.ctx).map(Ok),
            "/api/actions" => crate::reads::actions_get(&self.ctx.root).map(Ok),
            "/api/reports" => crate::reads::reports_get(&self.ctx)
                .map(Ok)
                .or_else(|| stopped(crate::reads::BAD_PAGES)),
            "/api/standup" => crate::standup_view::read(&self.ctx),
            // Rust only, so a damaged record is an error and never forwards.
            "/api/study" => stopped(crate::tutor_views::BAD_STUDY),
            // This GET writes, so it gets the panic guard of a POST.
            "/api/review" => crate::tutor_views::repo(&self.dist)
                .and_then(|repo| once(|| crate::review_view::read(&self.ctx, &repo)))
                .or_else(|| stopped(crate::review_view::BAD_REVIEW)),
            _ => self.native_get(path, None).map(Ok),
        }
    }

    fn api_read(&self, started: Instant, path: &str, hit: bool) {
        let route = route_name(path);
        emit(
            self.root(),
            "web.api",
            vec![
                ("status", Canon::Str("ok".into())),
                ("route", Canon::Str(route.clone())),
                ("cached", Canon::Bool(hit)),
                ("ms", int(started.elapsed().as_millis() as i64)),
            ],
        );
        self.note_view(&route);
    }

    fn profession_get(&self, started: Instant) -> Outcome {
        let path = crate::profession::PATH;
        let (status, data) = match once(|| crate::profession_views::read(&self.ctx)) {
            Some(Ok(data)) => {
                self.api_read(started, path, false);
                (200, data)
            }
            Some(Err((status, message))) => (status, json::error(message)),
            None => {
                let Some(message) = crate::profession::damaged_report(&self.ctx) else {
                    return Outcome::Forward("rust-19");
                };
                self.api_error(started, &route_name(path), "JSONDecodeError");
                (500, json::error(message))
            }
        };
        let headers = self
            .on_demand
            .get()
            .and_then(Backend::server_header)
            .map(|value| [("Server".to_owned(), value.to_owned())]);
        Outcome::Answer(send_json(
            status,
            &data,
            headers.as_ref().map_or(&[], |h| h.as_slice()),
        ))
    }

    /// Warm open asks for this serving process. The thread is dropped on process exit.
    pub fn start_asks_warmer(self: &Arc<Self>) {
        self.response_cache.warmer_starts();
        let state = Arc::downgrade(self);
        std::thread::spawn(move || {
            let mut last = None;
            while let Some(state) = state.upgrade() {
                state.response_cache.warm_if_changed(&state.ctx, &mut last);
                drop(state);
                std::thread::sleep(crate::response_cache::POLL);
            }
        });
    }

    /// Keep the work views warm for the server a start launches, as Python's
    /// warmer does (issue #142), so the first open answers from memory.
    pub fn start_views_warmer(self: &Arc<Self>) {
        self.response_cache.warmer_starts();
        let state = Arc::downgrade(self);
        std::thread::spawn(move || {
            let mut last = None;
            while let Some(state) = state.upgrade() {
                state.warm_views(&mut last);
                drop(state);
                std::thread::sleep(crate::response_cache::POLL);
            }
        });
    }

    fn warm_views(&self, last: &mut Option<String>) {
        let started = Instant::now();
        let cache = &self.response_cache;
        let Some((rebuilt, failed)) = cache.warm_views_if_changed(&self.ctx, &self.dist, last)
        else {
            return;
        };
        let views =
            crate::response_cache::WARM_WRITERS.len() + crate::response_cache::WARM_READERS.len();
        let status = if failed == 0 { "ok" } else { "fail" };
        emit(
            self.root(),
            "web.warm",
            vec![
                ("status", Canon::Str(status.into())),
                ("views", int(views as i64)),
                ("rebuilt", int(rebuilt)),
                ("failed", int(failed)),
                ("ms", int(started.elapsed().as_millis() as i64)),
            ],
        );
    }

    fn practice_gate(&self, method: &str, path: &str) -> Option<&Mutex<()>> {
        let review =
            method == "POST" && path.starts_with("/api/cards/") && path.ends_with("/review");
        (review || (method == "GET" && path == "/api/cards")).then_some(&self.practice)
    }

    /// One request. `Forward` asks the caller to relay it to the Python handler.
    pub fn handle(&self, req: &Request, body: &[u8]) -> Outcome {
        careerbrew_day::meetings::forget_link();
        let outcome = self.handle_once(req, body);
        if let Some(error) = careerbrew_day::meetings::damage::take_problem() {
            return Outcome::Answer(send_json(400, &json::error(&error), &[]));
        }
        match outcome {
            Outcome::Answer(response) => Outcome::Answer(crate::labels::answer(req, response)),
            // Python would fetch the calendar link a second time.
            Outcome::Forward(_) if careerbrew_day::meetings::link_was_read() => {
                Outcome::Answer(send_json(
                    500,
                    &json::error(careerbrew_day::meetings::link_stop(
                        careerbrew_day::meetings::CalendarRead::Web,
                    )),
                    &[],
                ))
            }
            outcome => outcome,
        }
    }

    /// First sign-in of a desktop tab. It answers only while the owner's
    /// desktop daemon runs, only to this app's own page, and gives the token
    /// only after the owner typed this tab's code in a terminal.
    fn desktop_pair(&self, req: &Request) -> Response {
        let refuse = |status, message: &str| send_json(status, &json::error(message), &[]);
        if !self.host_ok(req) {
            return refuse(403, "bad host");
        }
        if !Self::own_page(req, true) {
            return refuse(403, "only careerbrew's own pages may sign in");
        }
        let tab = req.header("X-Careerbrew-Tab").unwrap_or("");
        if !crate::desktop::tab_secret(tab) {
            return refuse(400, "bad tab");
        }
        // The port binds the code to this server.
        let ask = serde_json::json!({"op": "pair", "tab": tab, "port": self.port});
        let daemon = |home: PathBuf| crate::desktop::ask(&home, self.root(), &ask);
        let Some(reply) = home().and_then(daemon) else {
            return refuse(404, "no desktop panel");
        };
        if let Some(code) = reply["code"].as_str() {
            return send_json(200, &json::obj(vec![("code", json::s(code))]), &[]);
        }
        if reply["approved"] != true {
            return refuse(429, "pairing refused");
        }
        let token = if self.tokens.pinned.is_empty() {
            let (token, failed) = self.web_token_at(token::now(&self.ctx));
            if let Some(name) = failed {
                let error = token_fault(name);
                return refuse(error.status, &error.message);
            }
            token
        } else {
            self.tokens.pinned.clone()
        };
        match self.check_token(Credential::Token(&token)) {
            Ok((token, expires)) => {
                let (_, headers) = self.set_cookie(req, &token, expires);
                send_json(200, &json::obj(vec![("token", json::s(&token))]), &headers)
            }
            Err(error) => refuse(error.status, &error.message),
        }
    }

    /// The signed-in desktop routes. The token guard ran first.
    fn desktop(&self, path: &str, body: &[u8]) -> Response {
        let corporate = !matches!(self.machine_role(), Role::Personal | Role::Unrecognized);
        let refuse = |status, message: &str| send_json(status, &json::error(message), &[]);
        let Some(request) = crate::desktop::request(path, body, corporate) else {
            return refuse(400, "bad desktop request");
        };
        let daemon = |home: PathBuf| crate::desktop::ask(&home, self.root(), &request);
        match home().and_then(daemon) {
            Some(reply) if reply["ok"] == true => {
                send(200, reply.to_string().into_bytes(), "application/json", &[])
            }
            Some(_) => refuse(409, "the desktop panel could not do that"),
            None => refuse(404, "no desktop panel"),
        }
    }

    fn exercise_page(&self, target: &str) -> Response {
        let mut html = String::from(
            r#"<!doctype html><html lang="en"><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Practice an exercise</title>
<style>body{font:1.1rem/1.6 system-ui;max-width:44rem;margin:3rem auto;padding:0 1rem}
pre{white-space:pre-wrap}input,button{font:inherit;padding:.4rem}button:hover,button:focus{background:#cef}button:active{transform:scale(.97)}</style>
<main><a href="/#/teach">Teach me</a><h1>Practice an exercise</h1>
<form><label>Exercise number <input name="number" inputmode="numeric" pattern="[0-9]+" size="6" placeholder="016" required></label>
<button>Open</button></form>"#,
        );
        if let Some((_, query)) = target.split_once('?') {
            let prompt = query.strip_prefix("number=").and_then(|number| {
                let dir = crate::tutor_views::exercises_dir(&self.dist)?;
                careerbrew_teacher::seams::numbered_prompt(&dir, number)
            });
            let Ok(terms) = careerbrew_setup::redaction::terms_for_print(self.root()) else {
                return send_json(500, &json::error("Cannot check exercise text."), &[]);
            };
            let text = careerbrew_policy::outputs::redact(
                prompt
                    .as_deref()
                    .unwrap_or("Unknown exercise number. Try another number."),
                &terms,
            );
            html.push_str(&format!("<pre>{}</pre>", crate::http::html_escape(&text)));
        }
        html.push_str("</main></html>");
        send(200, html.into_bytes(), "text/html; charset=utf-8", &[])
    }

    fn handle_once(&self, req: &Request, body: &[u8]) -> Outcome {
        let path = req.path().to_owned();
        match req.method.as_str() {
            "GET" if path.starts_with("/api/session") => {
                Outcome::Answer(self.session("GET", &path, req, body))
            }
            "GET" if path == "/exercises" => {
                // A navigation cannot add the token header. The app restores
                // the session before fetching the actual form with that header.
                let navigation = req.header("Sec-Fetch-Mode") == Some("navigate")
                    || (req.header("Sec-Fetch-Mode").is_none()
                        && req
                            .header("Accept")
                            .is_some_and(|accept| accept.contains("text/html")));
                if navigation && self.host_ok(req) && req.header("X-Careerbrew-Token").is_none() {
                    return Outcome::Answer(self.static_file("/"));
                }
                if let Err(outcome) = self.guard(req, &path) {
                    return outcome;
                }
                Outcome::Answer(self.exercise_page(&req.target))
            }
            "GET" if !path.starts_with("/api/") => Outcome::Answer(self.static_file(&path)),
            "GET" => {
                let t0 = Instant::now();
                if let Err(outcome) = self.guard(req, &path) {
                    return outcome;
                }
                if path == crate::profession::PATH {
                    return self.profession_get(t0);
                }
                let native = match owner("GET", &path) {
                    // Native only, so a damaged day file is an error here.
                    Some(Native) if path == "/api/workday" => {
                        // The owner's zone or the pinned clock: `day update` dates the file by it.
                        let now = crate::token::local_now(&self.ctx);
                        match crate::workday_view::view(&self.ctx, now) {
                            Ok(data) => Some(data),
                            Err(words) => {
                                return Outcome::Answer(send_json(500, &json::error(words), &[]))
                            }
                        }
                    }
                    Some(Native) => {
                        Some(self.native_get(&path, Some(req)).expect("native GET route"))
                    }
                    Some(Ported(_)) if req.target == INTERVIEW_CHANGES => {
                        let Some(links) =
                            crate::jobs_views::changed_interviews(&self.ctx, &self.dist)
                        else {
                            self.api_error(t0, "interviews", "ValueError");
                            return Outcome::Answer(send_json(
                                500,
                                &json::error("Cannot read interview changes."),
                                &[],
                            ));
                        };
                        Some(links)
                    }
                    Some(Ported(step)) => {
                        if let Some(view) = crate::response_cache::View::from_path(&path) {
                            let target = req.target.split('#').next().unwrap_or(&req.target);
                            let target = match target.split_once('?') {
                                Some((path, "")) => path,
                                _ => target,
                            };
                            let (body, hit) = match self
                                .response_cache
                                .respond(&self.ctx, view, &self.dist, target)
                            {
                                Some(Ok(answer)) => answer,
                                Some(Err((status, message))) => {
                                    return Outcome::Answer(send_json(
                                        status,
                                        &json::error(message),
                                        &[],
                                    ));
                                }
                                None => return Outcome::Forward(step),
                            };
                            self.api_read(t0, &path, hit);
                            let status = if hit { "hit" } else { "miss" };
                            return Outcome::Answer(send(
                                200,
                                body,
                                "application/json",
                                &[("X-Careerbrew-Cache".into(), status.into())],
                            ));
                        }
                        if path.starts_with("/api/focus/") {
                            let plan = &crate::plan_views::BLOCKS;
                            let reports = &crate::focus_views::BLOCKS;
                            let blocks = [&plan[..4], &reports[..3], &plan[4..], &reports[3..]]
                                .concat()
                                .join(", ");
                            return Outcome::Answer(send_json(
                                404,
                                &json::error(format!("no such Dashboard block (one of {blocks})")),
                                &[],
                            ));
                        }
                        match once(|| self.native_read(&path)) {
                            Some(Ok(data)) => Some(data),
                            Some(Err((status, message))) => {
                                return Outcome::Answer(send_json(
                                    status,
                                    &json::error(message),
                                    &[],
                                ))
                            }
                            None => return Outcome::Forward(step),
                        }
                    }
                    Some(Python(step)) => return Outcome::Forward(step),
                    None => None,
                };
                match native {
                    Some(data) => {
                        self.api_read(t0, &path, false);
                        Outcome::Answer(send_json(200, &data, &[]))
                    }
                    None => Outcome::Answer(send_json(404, &json::error("no such endpoint"), &[])),
                }
            }
            "POST" if path.starts_with("/api/session") => {
                Outcome::Answer(self.session("POST", &path, req, body))
            }
            // Pairing is how a desktop tab gets its first token, so it runs
            // before the token guard, with its own checks.
            "POST" if path == "/api/desktop/pair" => Outcome::Answer(self.desktop_pair(req)),
            "POST" if path.starts_with("/api/desktop/") => {
                if let Err(outcome) = self.guard(req, &path) {
                    return outcome;
                }
                Outcome::Answer(self.desktop(&path, body))
            }
            "POST" => {
                if let Err(outcome) = self.guard(req, &path) {
                    return outcome;
                }
                match owner("POST", &path) {
                    Some(Ported(step)) => self
                        .native_post(req, &path, body)
                        .unwrap_or(Outcome::Forward(step)),
                    Some(Python(step)) if route("POST", &path).is_some() => Outcome::Forward(step),
                    // Python checks the body first, then says 404.
                    _ => self.native_post(req, &path, body).unwrap_or_else(|| {
                        Outcome::Answer(send_json(404, &json::error("no such endpoint"), &[]))
                    }),
                }
            }
            // `serve_one` sends Python's 501 page for these: this is for direct calls.
            method => Outcome::Answer(send_json(
                501,
                &json::error(format!("Unsupported method ({})", py_repr(method))),
                &[],
            )),
        }
    }
}

impl State {
    /// `Handler.do_POST` for a ported route, after the guard: the length
    /// check, a JSON object body, the view, the cache clear and `web.act`.
    /// Invalid lengths and bodies are refused before a save, in Python's words.
    /// Other unsupported requests keep the backend answer.
    fn native_post(&self, req: &Request, path: &str, body: &[u8]) -> Option<Outcome> {
        let t0 = Instant::now();
        let task_request = path == "/api/tasks"
            || path
                .strip_prefix("/api/tasks/")
                .and_then(|tail| tail.strip_suffix("/done"))
                .is_some_and(|id| !id.is_empty() && !id.contains('/'));
        let refuse = |message: String| {
            self.api_act(t0, path, "refused");
            Some(Outcome::Answer(send_json(400, &json::error(message), &[])))
        };
        let length = match content_length(req) {
            Ok(length) => length,
            Err(error) => return refuse(format!("bad request: {error}")),
        };
        let limit = post_limit(path);
        if !(0..=limit).contains(&length) {
            return refuse(format!("Content-Length must be 0 to {limit}"));
        }
        if body.len() > length as usize {
            return None;
        }
        let parsed: serde_json::Value = if body.is_empty() {
            serde_json::Value::Object(Default::default())
        } else {
            let body = if task_request {
                body.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(body)
            } else {
                body
            };
            match serde_json::from_slice(body) {
                Ok(parsed) => parsed,
                Err(_) if task_request => {
                    return refuse(
                        "The request body must contain valid JSON within the nesting limit.".into(),
                    );
                }
                // The profession route has its own reader.
                Err(_) if path == crate::profession::PATH => return None,
                // A body that Python reads and serde does not is handed over.
                Err(_) => {
                    let error = crate::pyjson::loads(body).err()?;
                    self.api_act(t0, path, "refused");
                    return Some(Outcome::Answer(bad_request(self.root(), &error)));
                }
            }
        };
        if !parsed.is_object() {
            return refuse("the request body must be a JSON object".into());
        }
        // The JSON parser keeps numbers such as 1e999 even when they cannot
        // be passed to the task hours check as a finite float.
        if task_request
            && parsed
                .get("hours")
                .and_then(serde_json::Value::as_number)
                .is_some_and(|number| number.as_f64().is_none_or(|hours| !hours.is_finite()))
        {
            return refuse("bad request: hours must be a number from 0.05 to 200".into());
        }
        if route("POST", path).is_none() {
            self.api_act(t0, path, "refused");
            return None;
        }
        let answer = once(|| match path {
            "/api/config" => crate::views::config_post(&self.ctx, &parsed),
            "/api/drill/voice" => crate::drill_views::voice(&self.ctx, &parsed),
            p if crate::work_rest::posts(p) => crate::work_rest::post(&self.ctx, &self.dist, p),
            p if p.starts_with("/api/actions/") => {
                crate::actions_run::post_with(p, &parsed, || self.store_owner_proof())
            }
            p if p.starts_with("/api/watch/") => crate::watch_acts::post(&self.ctx, p),
            crate::profession::PATH
                if parsed.get("action").and_then(serde_json::Value::as_str) == Some("check") =>
            {
                let fields = crate::profession::request_fields(body).ok()?;
                if let Some(error) = crate::profession::query_refusal(&self.ctx, &fields) {
                    return Some(Err((error.status, error.message)));
                }
                let answer = crate::tutor_views::repo(&self.dist)
                    .and_then(|repo| crate::profession::check_native(&self.ctx, &repo, &fields))
                    .or_else(|| {
                        let python = self.on_demand.get().map(Backend::python)?;
                        Some(crate::profession::check(&self.ctx, python, &fields))
                    })?;
                Some(answer.map_err(|error| {
                    if let Some(class) = error.class {
                        self.api_error(t0, &act_route(path), class);
                    }
                    (error.status, error.message)
                }))
            }
            crate::profession::PATH => crate::profession_views::post(&self.ctx, &parsed),
            p if p.starts_with("/api/inbox/") || p.starts_with("/api/inbox-group/") => {
                crate::day_views::inbox_post(&self.ctx, p, &parsed.to_string())
            }
            "/api/jobs/choose" | "/api/jobs/unchoose" => {
                crate::jobs_views::post(&self.ctx, &self.dist, path, &parsed)
            }
            _ => crate::tutor_views::act_with_practice(
                &self.ctx,
                &self.dist,
                path,
                &parsed,
                self.practice_runner,
                path == "/api/teach/complete"
                    && parsed["step"]["kind"] == "drill"
                    && self.drill_owner(req),
            )
            .or_else(|| crate::acts::post(&self.ctx, path, &parsed)),
        })?;
        // A damaged watcher file stops before cache invalidation or telemetry.
        if path == "/api/watch/on" {
            if let Err((400, message)) = &answer {
                return Some(Outcome::Answer(send_json(
                    400,
                    &json::error(message.clone()),
                    &[],
                )));
            }
        }
        // Python clears its response cache in a `finally`, after any answer,
        // except for a route that changes no view (`KEEPS_CACHE`).
        if !crate::acts::keeps_cache(path) {
            self.response_cache.clear();
            self.clear_python_cache(req);
        }
        let status = match &answer {
            Ok(_) => "ok",
            Err((code, _)) if *code >= 500 => "error",
            Err(_) => "refused",
        };
        self.api_act(t0, path, status);
        Some(Outcome::Answer(match answer {
            Ok(data) => send_json(200, &data, &[]),
            Err((code, message)) => send_json(code, &json::error(message), &[]),
        }))
    }

    fn api_error(&self, started: Instant, route: &str, class: &str) {
        emit(
            self.root(),
            "web.api",
            vec![
                ("status", Canon::Str("error".into())),
                ("route", Canon::Str(route.into())),
                ("error", Canon::Str(class.into())),
                ("ms", int(started.elapsed().as_millis() as i64)),
            ],
        );
    }

    fn api_act(&self, started: Instant, path: &str, status: &str) {
        let route = act_route(path);
        if crate::acts::web_act(&route) {
            emit(
                self.root(),
                "web.act",
                vec![
                    ("route", Canon::Str(route)),
                    ("status", Canon::Str(status.into())),
                    ("ms", int(started.elapsed().as_millis() as i64)),
                ],
            );
        }
    }

    /// The owner acted natively: the Python handler's cached views must
    /// rebuild too. Any POST it answers clears its cache, even one it refuses
    /// with 404, so send it one to a path it does not know. Best effort: with
    /// no handler there is no cache.
    fn clear_python_cache(&self, req: &Request) {
        let port = self.backend.load(Ordering::SeqCst);
        if port == 0 {
            return;
        }
        let token = req.header("X-Careerbrew-Token").unwrap_or("");
        let raw = format!(
            "POST {CACHE_CLEAR_PATH} HTTP/1.0\r\nX-Careerbrew-Token: {token}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nHost: 127.0.0.1:{port}\r\n\r\n{{}}"
        );
        let Ok(mut up) = TcpStream::connect(("127.0.0.1", port)) else {
            return;
        };
        let _ = up.set_read_timeout(Some(Duration::from_secs(30)));
        if up.write_all(raw.as_bytes()).is_ok() {
            let mut sink = Vec::new();
            let _ = up.read_to_end(&mut sink);
        }
    }
}

/// Run a native handler so that a saved change never runs twice. A panic or a "forward this"
/// (None) before the first data write forwards. After that write both answer
/// 500: the Python handler would repeat the change.
pub(crate) fn once<T>(
    run: impl FnOnce() -> Option<Result<T, (u16, String)>>,
) -> Option<Result<T, (u16, String)>> {
    careerbrew_vault::write_mark::reset();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
        .ok()
        .flatten()
        .or_else(|| {
            careerbrew_vault::write_mark::started().then(|| {
                Err((
                    500,
                    "server error: the change started but did not finish; check it before you repeat it"
                        .to_owned(),
                ))
            })
        })
}

/// The path a native POST sends to clear the Python handler's cache. It is no
/// route, so Python answers 404 and changes nothing else.
pub const CACHE_CLEAR_PATH: &str = "/api/rust25/cache-clear";

/// `_act_route`: the fixed name of a data-changing control; an id never leaves.
pub fn act_route(path: &str) -> String {
    let trimmed = path.strip_prefix("/api/").unwrap_or(path).trim_matches('/');
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts[0] == "actions" {
        return "actions.run".into();
    }
    let name = if parts.len() >= 3 {
        format!("{}.{}", parts[0], parts[parts.len() - 1])
    } else {
        parts.join(".")
    };
    let name: String = name.chars().take(48).collect();
    if name.is_empty() {
        "api".into()
    } else {
        name
    }
}

pub enum Outcome {
    Answer(Response),
    Forward(&'static str),
}

/// Python `webbrowser.open`: each `BROWSER` entry gets the link, then the
/// platform opener. True when one opens it.
pub fn open_browser(url: &str) -> bool {
    launch_browser(url, false)
}

fn launch_browser(url: &str, silence_stderr: bool) -> bool {
    let entries = std::env::var("BROWSER").unwrap_or_default();
    let platform = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    // Bound first: the iterator borrows `entries` and must drop before it.
    let opened = entries
        .split(':')
        .filter(|entry| !entry.is_empty())
        .chain([platform])
        .any(|entry| open_with(entry, url, silence_stderr));
    opened
}

/// One `BROWSER` entry. With `%s` it is a command line, split as a shell does,
/// where a last `&` leaves the browser running; without, it is one program.
fn open_with(entry: &str, url: &str, silence_stderr: bool) -> bool {
    use std::os::unix::process::CommandExt;
    let templated = entry.contains("%s");
    let mut words = if templated {
        // This crate starts a comment at `#`; Python's `shlex.split` keeps
        // it. An environment value holds no NUL, so NUL stands in for it.
        match shlex::split(&entry.replace('#', "\0")) {
            Some(words) => words.iter().map(|word| word.replace('\0', "#")).collect(),
            None => return false,
        }
    } else {
        vec![entry.to_owned(), "%s".to_owned()]
    };
    let background = templated && words.last().is_some_and(|word| word == "&");
    if background {
        words.pop();
    }
    if words.is_empty() {
        return false;
    }
    let mut command = std::process::Command::new(words.remove(0));
    command
        .args(words.iter().map(|word| word.replace("%s", url)))
        .stdin(std::process::Stdio::null());
    if silence_stderr {
        command.stderr(std::process::Stdio::null());
    }
    if background {
        command
            .process_group(0)
            .spawn()
            .is_ok_and(|mut child| matches!(child.try_wait(), Ok(None)))
    } else {
        command.status().is_ok_and(|status| status.success())
    }
}

/// How many request body bytes the front reads before it answers or forwards:
/// a POST with a valid, allowed Content-Length; nothing otherwise, so the
/// Python handler refuses a bad length before any body arrives.
fn body_len(req: &Request) -> usize {
    if req.method != "POST" {
        return 0;
    }
    let limit = post_limit(req.path());
    match content_length(req) {
        Ok(n) if (0..=limit).contains(&n) => n as usize,
        _ => 0,
    }
}

fn post_limit(path: &str) -> i64 {
    if path == "/api/session/open" {
        1000
    } else if path == "/api/drill/voice" {
        VOICE_MAX_BYTES
    } else {
        POST_MAX_BYTES
    }
}

const HOP: &[&str] = &["host", "connection", "keep-alive", "proxy-connection"];

/// The pinned token, taken out of this process's environment, so that no
/// program the server starts gets it. Call it before the server starts a
/// thread or a program.
pub fn take_pinned_token() -> Option<String> {
    let pinned = std::env::var("CAREERBREW_SERVE_TOKEN")
        .ok()
        .filter(|token| !token.is_empty());
    std::env::remove_var("CAREERBREW_SERVE_TOKEN");
    pinned
}

/// Relay one request to the Python handler on `port` and return its raw answer.
pub fn forward(port: u16, req: &Request, body: &[u8]) -> std::io::Result<Vec<u8>> {
    relay(port, req, body, || {})
}

fn relay(port: u16, req: &Request, body: &[u8], sent: impl FnOnce()) -> std::io::Result<Vec<u8>> {
    let mut up = TcpStream::connect(("127.0.0.1", port))?;
    up.set_read_timeout(Some(Duration::from_secs(600)))?;
    let mut head = format!("{} {} HTTP/1.0\r\n", req.method, req.target);
    for (name, value) in &req.headers {
        if !HOP.contains(&name.to_ascii_lowercase().as_str()) {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    head.push_str(&format!("Host: 127.0.0.1:{port}\r\n\r\n"));
    let mut bytes: Vec<u8> = head.chars().map(|c| c as u32 as u8).collect();
    bytes.extend_from_slice(body);
    up.write_all(&bytes)?;
    sent();
    if body.len() < body_len(req) {
        // Relay the client's EOF so Python's rfile.read(length) can finish.
        up.shutdown(Shutdown::Write)?;
    }
    let mut out = Vec::new();
    up.read_to_end(&mut out)?;
    Ok(out)
}

/// Serve a single accepted connection through the same dispatch as the listener.
pub fn serve_one(state: &State, stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let Ok(read_half) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(read_half);
    let mut stream = stream;
    // Forget a row named by an earlier request on this thread.
    crate::blame::take();
    let req = match http::read_request(&mut reader) {
        Ok(Some(req)) => req,
        Ok(None) | Err(http::ReadError::Closed) => return,
        Err(http::ReadError::Refused(refusal)) => {
            let _ = stream.write_all(&refusal.bytes());
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
    };
    // Python's rfile.read(length) returns the bytes received before a clean EOF.
    let limit = body_len(&req);
    let mut body = Vec::with_capacity(limit);
    if reader.take(limit as u64).read_to_end(&mut body).is_err() {
        return;
    }
    // Python answers another method with its own page, before any check.
    if req.method != "GET" && req.method != "POST" {
        let _ = stream.write_all(&http::Refusal::unsupported(&req.method).bytes());
        let _ = stream.shutdown(Shutdown::Both);
        return;
    }
    // Hold through cache invalidation, including a forwarded review.
    let _practice = state
        .practice_gate(&req.method, req.path())
        .map(|gate| gate.lock().unwrap_or_else(|err| err.into_inner()));
    match state.handle(&req, &body) {
        Outcome::Answer(response) => {
            let _ = write_answer(&mut stream, &response, req.http09);
        }
        Outcome::Forward(_step) => {
            let port = state.backend_port();
            let answer = if port == 0 {
                Err(std::io::Error::other("no backend"))
            } else {
                relay(port, &req, &body, || record_forward(&state.ctx.root, &req))
            };
            match answer {
                Ok(raw) => {
                    if req.method == "POST"
                        && !crate::acts::keeps_cache(req.path())
                        && content_length(&req)
                            .is_ok_and(|n| (0..=post_limit(req.path())).contains(&n))
                        && (body.is_empty()
                            || serde_json::from_slice::<serde_json::Value>(&body)
                                .is_ok_and(|value| value.is_object()))
                    {
                        state.response_cache.clear();
                    }
                    let raw = if req.http09 {
                        http::body_of(&raw)
                    } else {
                        &raw
                    };
                    let _ = stream.write_all(raw);
                }
                Err(_) => {
                    let message = if state.on_demand.get().is_none() {
                        no_python(&req.method, req.path(), port != 0)
                    } else {
                        format!(
                            "the Python handler behind the native web server did not answer ({SIGN_IN})"
                        )
                    };
                    // Python's answer for a warmed view that fails (#1995).
                    let warmed = req.method == "GET" && crate::response_cache::warmed(&req.target);
                    let status = if warmed { 500 } else { 502 };
                    let _ = write_answer(
                        &mut stream,
                        &send_json(status, &json::error(message), &[]),
                        req.http09,
                    );
                }
            }
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

/// The error for a request that only Python could answer, with no Python. A
/// read also names why this server may have refused the data (#2148). A
/// write gets its own sentence and no cause: some rows say what an action
/// did, and none ran. Only a checkout without Python gets the write sentence.
/// A write that was sent to a handler may have run.
fn no_python(method: &str, path: &str, sent: bool) -> String {
    if method != "GET" && !sent {
        return WRITE_REFUSED.to_owned();
    }
    let named = crate::blame::take()
        .filter(|_| method == "GET")
        .and_then(|part| crate::refusal::named(&format!("GET {path}"), part));
    if let Some(sentence) = named {
        return format!("{NO_PYTHON}. {sentence}");
    }
    let causes = match method {
        "GET" => crate::refusal::sentences(&format!("GET {path}"), "webroute"),
        _ => Vec::new(),
    };
    if causes.is_empty() {
        return NO_PYTHON.to_owned();
    }
    format!(
        "{NO_PYTHON}. Possible causes; it may be none of these: {}",
        causes.join(" ")
    )
}

/// Write one answer; an HTTP/0.9 request gets the body alone, as from Python.
fn write_answer(stream: &mut TcpStream, response: &Response, http09: bool) -> std::io::Result<()> {
    if http09 {
        stream.write_all(&response.body)
    } else {
        http::write_response(stream, response)
    }
}

/// A listening socket on 127.0.0.1:`port` with `SO_REUSEADDR` (like Python's
/// `HTTPServer`) and a listen backlog of `LISTEN_BACKLOG`.
pub fn bind(port: u16) -> std::io::Result<TcpListener> {
    // SAFETY: plain socket calls on a descriptor created and owned here; on
    // success the descriptor moves into the TcpListener.
    unsafe {
        let fd = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // The Python child must not inherit the listener: it would hold the port too.
        libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        let one: libc::c_int = 1;
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_REUSEADDR,
            std::ptr::addr_of!(one).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        );
        let mut addr: libc::sockaddr_in = std::mem::zeroed();
        addr.sin_family = libc::AF_INET as libc::sa_family_t;
        addr.sin_port = port.to_be();
        addr.sin_addr.s_addr = u32::from_be_bytes([127, 0, 0, 1]).to_be();
        #[cfg(target_os = "macos")]
        {
            addr.sin_len = std::mem::size_of::<libc::sockaddr_in>() as u8;
        }
        if libc::bind(
            fd,
            std::ptr::addr_of!(addr).cast(),
            std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
        ) != 0
            || libc::listen(fd, LISTEN_BACKLOG) != 0
        {
            let err = std::io::Error::last_os_error();
            libc::close(fd);
            return Err(err);
        }
        Ok(TcpListener::from_raw_fd(fd))
    }
}

extern "C" fn stop(_signal: libc::c_int) {
    // SAFETY: _exit is async-signal-safe. It also closes the handler's pipe.
    unsafe {
        libc::_exit(0);
    }
}

/// Stop with exit 0 on each of `signals`. Others keep their default.
pub fn exit_on_signals(signals: &[libc::c_int]) {
    // SAFETY: installs a handler that only calls async-signal-safe functions.
    unsafe {
        for &signal in signals {
            libc::signal(
                signal,
                stop as extern "C" fn(libc::c_int) as libc::sighandler_t,
            );
        }
    }
}

/// Accept forever, one thread per connection (like `ThreadingHTTPServer`).
pub fn run(listener: TcpListener, state: Arc<State>) {
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let state = Arc::clone(&state);
        std::thread::spawn(move || serve_one(&state, stream));
    }
}

/// `GET /api/checks` (US-138), for the owner's browser: what `work check list
/// --json` prints in a terminal. None leaves a list that cannot be read to
/// Python.
fn checks_get(root: &std::path::Path) -> Option<J> {
    let today = careerbrew_teacher::now_local(root).date_naive();
    let listing = careerbrew_projects::checks::list(root, today).ok()?;
    let rows: Vec<serde_json::Value> = listing.rows.iter().map(|row| row.json(true)).collect();
    let report = serde_json::json!({"checks": rows, "skipped": listing.skipped});
    Some(J::Raw(report.to_string()))
}

/// Counts and command names only.
fn handovers_get() -> J {
    let found = careerbrew_reports::handovers::summary();
    let number = |value: u64| J::Int(i64::try_from(value).unwrap_or(i64::MAX));
    let commands = found.commands.iter().take(10).map(|(command, count)| {
        json::obj(vec![
            ("command", json::s(command.clone())),
            ("count", number(*count)),
        ])
    });
    let mut fields = vec![
        ("calls", number(found.calls)),
        ("handed", number(found.handed)),
        ("share", found.share().map_or(J::Null, number)),
        ("commands", J::List(commands.collect())),
    ];
    if found.incomplete {
        fields.push(("incomplete", J::Bool(true)));
    }
    json::obj(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A ledger row for a route that no longer exists prints for nobody.
    #[test]
    fn every_api_row_of_the_ledger_names_a_route() {
        for pattern in crate::refusal::api_patterns() {
            let (method, path) = pattern.split_once(' ').unwrap();
            let start = path.trim_end_matches('*');
            assert!(
                ROUTES.iter().any(|route| route.method == method
                    && if start == path {
                        route.path == path || (route.prefix && path.starts_with(route.path))
                    } else {
                        route.path.starts_with(start)
                    }),
                "{pattern}"
            );
        }
    }

    #[test]
    fn a_refused_write_has_its_own_sentence() {
        assert_eq!(no_python("POST", "/api/config", false), WRITE_REFUSED);
        assert_eq!(no_python("PUT", "/api/goals", false), WRITE_REFUSED);
        // A write that reached a handler may have run, so it does not say
        // that nothing was saved.
        assert_eq!(no_python("POST", "/api/config", true), NO_PYTHON);
        assert!(no_python("GET", "/api/week", false).starts_with(NO_PYTHON));
    }

    #[test]
    fn every_route_has_one_owner_and_unknown_get_stays_native() {
        assert_eq!(owner("GET", "/api/changes"), Some(Native));
        assert_eq!(owner("GET", "/api/ping"), Some(Native));
        assert_eq!(owner("GET", "/api/focus/now"), Some(Ported("rust-09")));
        assert_eq!(owner("GET", "/api/focus"), Some(Ported("rust-09")));
        assert!(crate::response_cache::View::from_path("/api/focus").is_some());
        assert_eq!(owner("GET", "/api/week"), Some(Ported("rust-17")));
        assert!(crate::response_cache::View::from_path("/api/week").is_some());
        assert_eq!(
            owner("GET", "/api/teach/improvements"),
            Some(Ported("rust-21"))
        );
        assert_eq!(owner("GET", "/api/nope"), None);
        assert_eq!(owner("POST", "/api/nope"), Some(Python("rust-25")));
        assert_eq!(owner("POST", "/api/tasks/t1/done"), Some(Ported("rust-09")));
        assert_eq!(owner("GET", "/api/config"), Some(Ported("rust-02")));
        assert_eq!(owner("POST", "/api/config"), Some(Ported("rust-02")));
        assert_eq!(owner("GET", "/api/agents"), Some(Ported("rust-10")));
        assert_eq!(owner("GET", "/api/feed/health"), Some(Ported("rust-14")));
        for block in crate::focus_views::BLOCKS {
            let path = format!("/api/focus/{block}");
            assert_eq!(owner("GET", &path), Some(Ported("rust-09")));
            assert!(crate::response_cache::View::from_path(&path).is_some());
        }
        for block in crate::plan_views::BLOCKS {
            let path = format!("/api/focus/{block}");
            assert!(crate::response_cache::View::from_path(&path).is_some());
        }
        // Another block name has no native view.
        assert!(crate::response_cache::View::from_path("/api/focus/nope").is_none());
        assert_eq!(owner("GET", "/api/notifications"), Some(Ported("rust-14")));
        assert_eq!(owner("GET", "/api/actions"), Some(Ported("rust-26")));
        assert_eq!(owner("POST", "/api/actions/x"), Some(Ported("rust-26")));
        assert_eq!(owner("GET", "/api/reports"), Some(Ported("rust-24")));
        assert_eq!(owner("POST", "/api/pm/draft"), Some(Ported("rust-17")));
        assert_eq!(
            owner("POST", "/api/cards/c1/review"),
            Some(Ported("rust-20"))
        );
        assert_eq!(owner("GET", "/api/reports/latest"), Some(Ported("rust-24")));
        assert_eq!(owner("POST", CACHE_CLEAR_PATH), Some(Python("rust-25")));
        let mut seen = std::collections::HashSet::new();
        for r in ROUTES {
            assert!(
                seen.insert((r.method, r.path)),
                "duplicate route {}",
                r.path
            );
        }
    }

    #[test]
    fn route_names_never_hold_a_path_parameter() {
        assert_eq!(route_name("/api/library/secret-page"), "library.page");
        assert_eq!(route_name("/api/feed/asks"), "feed.asks");
        let company = route_name("/api/interviews/Synthetic");
        assert_eq!(company, "interviews.company");
        assert_eq!(route_name("/api/reports"), "reports");
        let page = route_name("/api/reports/review-20261019-090000");
        assert_eq!(page, "reports.page");
        assert_eq!(route_name("/api/"), "api");
    }

    #[test]
    fn act_routes_follow_python() {
        assert_eq!(act_route("/api/config"), "config");
        assert_eq!(act_route("/api/actions/x.y"), "actions.run");
        assert_eq!(act_route("/api/promises/p1/done"), "promises.done");
        assert_eq!(act_route("/api/"), "api");
    }

    #[test]
    fn repr_and_lengths_follow_python() {
        assert_eq!(py_repr("abc"), "'abc'");
        assert_eq!(py_repr("a'b"), "\"a'b\"");
        assert_eq!(py_repr("a\tb"), "'a\\tb'");
    }

    /// One review request over a real socket, served on this thread (so the
    /// planted panic reaches it). Returns the raw answer.
    fn ask(state: &State, body: &str) -> String {
        ask_card(state, "c1", body)
    }

    fn ask_card(state: &State, id: &str, body: &str) -> String {
        let listener = bind(0).unwrap();
        let address = listener.local_addr().unwrap();
        let request = format!(
            "POST /api/cards/{id}/review HTTP/1.0\r\nHost: 127.0.0.1:{}\r\nX-Careerbrew-Token: synthetic\r\nContent-Length: {}\r\n\r\n{body}",
            state.port,
            body.len()
        );
        let client = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.write_all(request.as_bytes()).unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer
        });
        serve_one(state, listener.accept().unwrap().0);
        client.join().unwrap()
    }

    /// The body of `a_card_review_never_runs_twice`, in its own process: the
    /// store reads its paths from the environment.
    #[test]
    #[ignore = "run by a_card_review_never_runs_twice with a synthetic home"]
    fn card_review_child() {
        use crate::tutor_views::{Plant, PLANT};
        let ctx = Context::from_env().unwrap();
        let root = ctx.root.clone();
        let deck = root.join("tutor/decks/mine.yaml");
        let reviews = root.join("tutor/card-reviews.jsonl");
        let state_file = root.join("tutor/card-state.json");
        let meta = root.join("tutor/card-meta.json");
        ctx.store()
            .write_text(
                &deck,
                "cards:\n- id: c1\n  question: Why add jitter?\n  answer: Spread out.\n  topic: systems\n",
            )
            .unwrap();
        let state = State::new(
            ctx,
            8765,
            Some("synthetic".into()),
            PathBuf::from("web/dist"),
        );

        // A reopened Practice queue must wait for a review and its cache clear.
        let review = state.practice_gate("POST", "/api/cards/c1/review").unwrap();
        assert!(state
            .practice_gate("GET", "/api/cards")
            .unwrap()
            .try_lock()
            .is_ok());
        let writing = review.lock().unwrap();
        assert!(state
            .practice_gate("GET", "/api/cards")
            .unwrap()
            .try_lock()
            .is_err());
        assert!(state.practice_gate("GET", "/api/study").is_none());
        drop(writing);

        // A stand-in Python handler that accepts every forwarded request.
        let python = TcpListener::bind("127.0.0.1:0").unwrap();
        state
            .backend
            .store(python.local_addr().unwrap().port(), Ordering::SeqCst);
        let forwarded = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = Arc::clone(&forwarded);
        std::thread::spawn(move || {
            for stream in python.incoming() {
                let mut stream = stream.unwrap();
                let mut head = [0u8; 4096];
                let read = stream.read(&mut head).unwrap_or(0);
                if !String::from_utf8_lossy(&head[..read]).contains(CACHE_CLEAR_PATH) {
                    count.fetch_add(1, Ordering::SeqCst);
                }
                let _ = stream.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\n{}");
            }
        });
        let good = r#"{"rating":"good"}"#;
        let rows = || state.ctx.store().read_jsonl(&reviews, false).unwrap().len();
        let sent = || forwarded.load(Ordering::SeqCst);

        // The server rejects malformed JSON before the review starts.
        let answer = ask(&state, "{");
        assert!(answer.starts_with("HTTP/1.0 400"), "{answer}");
        assert!(answer.ends_with(
            r#"{"error": "bad request: Expecting property name enclosed in double quotes: line 1 column 2 (char 1)"}"#
        ), "{answer}");
        assert_eq!(
            (sent(), reviews.exists(), state_file.exists()),
            (0, false, false)
        );

        let practice = r#"{"rating":"good","queue_only":true}"#;
        let answer = ask_card(&state, "%FF", practice);
        assert!(answer.starts_with("HTTP/1.0 400"), "{answer}");
        assert_eq!(sent(), 0);

        // Python accepts a fractional daily limit. Forward a due card after
        // the schedule check, even when Practice requested queue_only.
        let settings = root.join("settings.yaml");
        state
            .ctx
            .store()
            .write_text(&settings, "cards_new_per_day: 2.5\n")
            .unwrap();
        let answer = ask(&state, practice);
        assert!(answer.starts_with("HTTP/1.0 200"), "{answer}");
        assert_eq!(
            (sent(), reviews.exists(), state_file.exists()),
            (1, false, false)
        );
        std::fs::remove_file(&settings).unwrap();

        // A panic before the first write forwards.
        PLANT.with(|plant| plant.set(Some(Plant::BeforeWrite)));
        ask(&state, good);
        assert_eq!(
            (sent(), reviews.exists(), state_file.exists()),
            (2, false, false)
        );

        // A panic after it answers 500, forwards nothing and keeps one row.
        PLANT.with(|plant| plant.set(Some(Plant::AfterWrite)));
        let answer = ask(&state, good);
        assert!(answer.starts_with("HTTP/1.0 500"), "{answer}");
        assert_eq!((sent(), rows()), (2, 1));

        PLANT.with(|plant| plant.set(None));
        // Practice lost the answer after the write. Even a different
        // rating must leave the new schedule and review count alone.
        let scheduled = std::fs::read(&state_file).unwrap();
        let answer = ask(&state, r#"{"rating":"hard","queue_only":true}"#);
        assert!(answer.starts_with("HTTP/1.0 409"), "{answer}");
        assert_eq!((sent(), rows()), (2, 1));
        assert_eq!(std::fs::read(&state_file).unwrap(), scheduled);

        state
            .ctx
            .store()
            .write_text(&settings, "cards_new_per_day: 2.5\n")
            .unwrap();
        let answer = ask(&state, practice);
        assert!(answer.starts_with("HTTP/1.0 409"), "{answer}");
        assert_eq!((sent(), rows()), (2, 1));
        std::fs::remove_file(&settings).unwrap();

        // This metadata normally hands the review to the other handler.
        // That handler ignores queue_only. Refuse the stale grade first.
        state.ctx.store().write_text(&meta, "[1]").unwrap();
        let answer = ask(&state, r#"{"rating":"hard","queue_only":true}"#);
        assert!(answer.starts_with("HTTP/1.0 409"), "{answer}");
        assert_eq!((sent(), rows()), (2, 1));
        assert_eq!(std::fs::read(&state_file).unwrap(), scheduled);
        // An explicit review still hands this metadata to Python.
        ask(&state, good);
        assert_eq!((sent(), rows()), (3, 1));
        std::fs::remove_file(&meta).unwrap();

        // Explicit reviews outside Practice can still repeat a card.
        let answer = ask(&state, good);
        assert!(answer.contains(r#""first": false"#), "{answer}");
        assert_eq!((sent(), rows()), (3, 2));

        // A sealed store without its key writes nothing.
        let before = [&deck, &reviews, &state_file].map(|path| std::fs::read(path).unwrap());
        assert!(before
            .iter()
            .all(|bytes| bytes.starts_with(careerbrew_vault::MAGIC)));
        std::fs::remove_file(std::env::var_os("CAREERBREW_KEY_FILE").unwrap()).unwrap();
        let answer = ask(&state, r#"{"rating":"good","queue_only":true}"#);
        assert!(answer.starts_with("HTTP/1.0 500"), "{answer}");
        assert_eq!(sent(), 3);
        ask(&state, good);
        let after = [&deck, &reviews, &state_file].map(|path| std::fs::read(path).unwrap());
        assert_eq!((sent(), before == after), (4, true));
    }

    #[test]
    fn a_card_review_never_runs_twice() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("data")).unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "server::tests::card_review_child", "--ignored"])
            .env("HOME", tmp.path())
            .env("CAREERBREW_HOME", tmp.path().join("data"))
            .env("CAREERBREW_KEY_FILE", tmp.path().join("backup.key"))
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NOW", "2026-11-20T10:00:00+00:00")
            .env_remove("CAREERBREW_PUBLIC_CARDS")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && text.contains("1 passed"),
            "{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The child of the test below, with its own data root and key.
    #[test]
    #[ignore = "runs in the child process of the next test"]
    fn review_guard_child() {
        use careerbrew_reports::review::{Clock, Reader};
        use careerbrew_reports::run::{record, Review};
        let ctx = careerbrew_vault::transfer::Context::from_env().unwrap();
        let reader = Reader {
            store: ctx.store(),
            root: ctx.root.clone(),
        };
        let clock = Clock::now(&ctx.root).unwrap();
        let rows = || reader.rows(&reader.path("review.jsonl")).unwrap().len();
        let early = once(|| -> Option<crate::views::Answer> { panic!("before the write") });
        assert!(early.is_none(), "a panic before the write forwards");
        assert_eq!(rows(), 0);
        let review = Review {
            values: Vec::new(),
            rows: Vec::new(),
        };
        let late = once(|| -> Option<crate::views::Answer> {
            record(&reader, &clock, &review).unwrap();
            panic!("after the row")
        });
        assert!(matches!(late, Some(Err((500, _)))));
        assert_eq!(rows(), 1);
    }

    #[test]
    fn a_review_that_wrote_answers_500_and_is_not_forwarded() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("data")).unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "server::tests::review_guard_child", "--ignored"])
            .env("HOME", tmp.path())
            .env("CAREERBREW_HOME", tmp.path().join("data"))
            .env("CAREERBREW_KEY_FILE", tmp.path().join("backup.key"))
            .env("CAREERBREW_EVENTS", "off")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && text.contains("1 passed"),
            "{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The child of the test below: two data roots under one `HOME`.
    #[test]
    #[ignore = "runs in the child process of the next test"]
    fn desktop_roots_child() {
        use sha2::{Digest, Sha256};
        use std::io::BufRead;
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::net::UnixListener;

        let home = PathBuf::from(std::env::var_os("HOME").unwrap());
        let dir = home.join(".local/state/careerbrew/desktop");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        for (name, role, corporate) in [("work", "corporate", true), ("own", "personal", false)] {
            let root = home.join(name);
            std::fs::create_dir_all(&root).unwrap();
            std::fs::write(root.join("machine.yaml"), format!("role: {role}\n")).unwrap();
            let real = std::fs::canonicalize(&root).unwrap();
            let mut id = format!("{:x}", Sha256::digest(real.as_os_str().as_bytes()));
            id.truncate(32);
            let listener = UnixListener::bind(dir.join(format!("p4-{}.sock", &id[..16]))).unwrap();
            let daemon = std::thread::spawn(move || {
                let mut seen = Vec::new();
                for reply in ["{\"ok\":true}\n", "{\"ok\":true,\"code\":\"abc\"}\n"] {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut line = String::new();
                    std::io::BufReader::new(&stream)
                        .read_line(&mut line)
                        .unwrap();
                    stream.write_all(reply.as_bytes()).unwrap();
                    seen.push(serde_json::from_str::<serde_json::Value>(&line).unwrap());
                }
                seen
            });
            std::env::set_var("CAREERBREW_HOME", &root);
            let ctx = Context::from_env().unwrap();
            let state = State::new(
                ctx,
                8765,
                Some("synthetic".into()),
                PathBuf::from("web/dist"),
            );
            let send = |path: &str, header: (&str, &str)| {
                let headers = [
                    ("Host", "127.0.0.1:8765"),
                    ("Sec-Fetch-Site", "same-origin"),
                    ("Content-Type", "application/json"),
                    header,
                ];
                let request = Request {
                    method: "POST".into(),
                    target: path.into(),
                    headers: headers
                        .iter()
                        .map(|(name, value)| (name.to_string(), value.to_string()))
                        .collect(),
                    http09: false,
                };
                let Outcome::Answer(response) = state.handle(&request, b"{}") else {
                    panic!("desktop route forwarded: {path}");
                };
                assert_eq!(response.status, 200, "{path}");
            };
            send("/api/desktop/vim", ("X-Careerbrew-Token", "synthetic"));
            send("/api/desktop/pair", ("X-Careerbrew-Tab", &"a".repeat(64)));
            let seen = daemon.join().unwrap();
            assert_eq!(seen[0]["root"], id.as_str(), "{name}");
            assert_eq!(seen[0]["general"], corporate, "{name}");
            assert_eq!(seen[1]["root"], id.as_str(), "{name}");
            assert_eq!(seen[1]["port"], 8765, "{name}");
        }
    }

    #[test]
    fn each_desktop_request_reaches_the_daemon_of_its_own_data_root() {
        // Short, so the sockets stay under this home.
        let tmp = tempfile::tempdir_in("/tmp").unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "server::tests::desktop_roots_child", "--ignored"])
            .env("HOME", tmp.path())
            .env("CAREERBREW_HOME", tmp.path().join("work"))
            .env("CAREERBREW_KEY_FILE", tmp.path().join("backup.key"))
            .env("CAREERBREW_EVENTS", "off")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && text.contains("1 passed"),
            "{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// One day log read over a real socket. Returns the raw answer.
    fn read_daylog(state: &State, query: &str) -> String {
        let listener = bind(0).unwrap();
        let address = listener.local_addr().unwrap();
        let request = format!(
            "GET /api/daylog{query} HTTP/1.0\r\nHost: 127.0.0.1:{}\r\nX-Careerbrew-Token: synthetic\r\n\r\n",
            state.port
        );
        let client = std::thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            stream.write_all(request.as_bytes()).unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer
        });
        serve_one(state, listener.accept().unwrap().0);
        client.join().unwrap()
    }

    /// The body of `the_day_log_route_caches_and_forwards`, run from a folder
    /// whose `careerbrew-native` is a stand-in.
    #[test]
    #[ignore = "run by the_day_log_route_caches_and_forwards beside a stand-in binary"]
    fn daylog_route_child() {
        let ctx = Context::from_env().unwrap();
        let root = ctx.root.clone();
        let state = State::new(
            ctx,
            8765,
            Some("synthetic".into()),
            PathBuf::from("web/dist"),
        );
        let python = TcpListener::bind("127.0.0.1:0").unwrap();
        state
            .backend
            .store(python.local_addr().unwrap().port(), Ordering::SeqCst);
        let forwarded = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = Arc::clone(&forwarded);
        std::thread::spawn(move || {
            for stream in python.incoming() {
                let mut stream = stream.unwrap();
                let mut head = [0u8; 4096];
                let _ = stream.read(&mut head);
                count.fetch_add(1, Ordering::SeqCst);
                let _ = stream.write_all(b"HTTP/1.0 200 OK\r\nContent-Length: 6\r\n\r\npython");
            }
        });
        // An empty query is no query; any other is its own cache entry.
        for (query, cache) in [
            ("?", "miss"),
            ("", "hit"),
            ("?x=1", "miss"),
            ("?x=1", "hit"),
            ("?x=1&x=2", "miss"),
        ] {
            let answer = read_daylog(&state, query);
            assert!(answer.starts_with("HTTP/1.0 200"), "{query}: {answer}");
            assert!(answer.ends_with("{\"log\": 1}"), "{query}: {answer}");
            let header = format!("X-Careerbrew-Cache: {cache}\r\n");
            assert!(answer.contains(&header), "{query}: {answer}");
            assert!(answer.contains("Cache-Control: no-store\r\n"), "{answer}");
        }
        assert_eq!(forwarded.load(Ordering::SeqCst), 0);
        std::fs::write(root.join("started"), "").unwrap();
        let answer = read_daylog(&state, "?x=failed");
        assert!(answer.starts_with("HTTP/1.0 500"), "{answer}");
        assert!(
            answer.contains("check the day log before you retry"),
            "{answer}"
        );
        assert_eq!(forwarded.load(Ordering::SeqCst), 0);
        std::fs::remove_file(root.join("started")).unwrap();

        std::fs::write(root.join("refuse"), "").unwrap();
        let answer = read_daylog(&state, "?x=3");
        assert!(answer.ends_with("python"), "{answer}");
        assert_eq!(forwarded.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_day_log_route_caches_and_forwards() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("data")).unwrap();
        let tests = tmp.path().join("web-tests");
        let built = std::env::current_exe().unwrap();
        if std::fs::hard_link(&built, &tests).is_err() {
            std::fs::copy(&built, &tests).unwrap();
        }
        let native = tmp.path().join("careerbrew-native");
        std::fs::write(
            &native,
            "#!/bin/sh\n[ -f \"$CAREERBREW_HOME/refuse\" ] && exit 64\n[ -f \"$CAREERBREW_HOME/started\" ] && exit 1\nprintf '{\"log\": 1}'\n",
        )
        .unwrap();
        std::fs::set_permissions(&native, std::fs::Permissions::from_mode(0o755)).unwrap();
        let out = std::process::Command::new(&tests)
            .args(["--exact", "server::tests::daylog_route_child", "--ignored"])
            .env("HOME", tmp.path())
            .env("CAREERBREW_HOME", tmp.path().join("data"))
            .env("CAREERBREW_KEY_FILE", tmp.path().join("backup.key"))
            .env("CAREERBREW_EVENTS", "off")
            .env("CAREERBREW_NOW", "2026-11-20T10:00:00+00:00")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && text.contains("1 passed"),
            "{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// The body of `the_hand_over_count_needs_the_token`, in its own process:
    /// the store reads its paths from the environment.
    #[test]
    #[ignore = "run by the_hand_over_count_needs_the_token with a synthetic home"]
    fn handovers_token_child() {
        let state = State::new(
            Context::from_env().unwrap(),
            8765,
            Some("synthetic".into()),
            PathBuf::from("web/dist"),
        );
        let status = |token: Option<&str>| {
            let mut headers = vec![("Host".to_owned(), "127.0.0.1:8765".to_owned())];
            headers.extend(token.map(|t| ("X-Careerbrew-Token".to_owned(), t.to_owned())));
            let request = Request {
                method: "GET".into(),
                target: "/api/handovers".into(),
                headers,
                http09: false,
            };
            match state.handle(&request, b"") {
                Outcome::Answer(response) => response.status,
                Outcome::Forward(step) => panic!("forwarded to {step}"),
            }
        };
        assert_eq!(status(None), 401);
        assert_eq!(status(Some("wrong")), 401);
        assert_eq!(status(Some("synthetic")), 200);
        assert!(!json::dumps(&handovers_get()).contains("incomplete"));
        let logs = PathBuf::from(std::env::var_os("HOME").unwrap()).join("careerbrew/handovers");
        let today = chrono::Local::now().date_naive();
        std::fs::create_dir_all(logs.join(today.to_string())).unwrap();
        std::fs::write(
            logs.join(today.pred_opt().unwrap().to_string()),
            "actions\tpipe\tpython\n",
        )
        .unwrap();
        let body: serde_json::Value = serde_json::from_str(&json::dumps(&handovers_get())).unwrap();
        assert_eq!(body["incomplete"], true);
        assert_eq!(body["handed"], 1);
        assert!(careerbrew_reports::handovers::report(true).contains("incomplete"));
    }

    #[test]
    fn the_hand_over_count_needs_the_token() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("data")).unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "server::tests::handovers_token_child",
                "--ignored",
            ])
            .env("XDG_STATE_HOME", tmp.path())
            .env("HOME", tmp.path())
            .env("CAREERBREW_HOME", tmp.path().join("data"))
            .env("CAREERBREW_KEY_FILE", tmp.path().join("backup.key"))
            .env("CAREERBREW_EVENTS", "off")
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && text.contains("1 passed"),
            "{text}{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn the_listener_uses_the_large_backlog() {
        let listener = bind(0).unwrap();
        assert!(listener.local_addr().unwrap().port() > 0);
        assert_eq!(LISTEN_BACKLOG, 128);
    }
}
