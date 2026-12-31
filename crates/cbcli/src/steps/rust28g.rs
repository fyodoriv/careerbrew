//! Native CLI handlers owned by `rust-28g` (see `steps/mod.rs`): commands
//! added to `main` after the rust-28 ports, served where the Rust side can
//! match Python byte for byte.
//!
//! - `telemetry users` (`cmd_telemetry`, `telemetry.users`): the whole
//!   command: the argument checks, the read key (environment, then the
//!   Keychain) and the one PostHog query. A corporate machine is told no
//!   before any read of a key. Unusable proxy settings, an unreadable plugin, a slow
//!   Keychain and a `CAREERBREW_POSTHOG_API_URL` override (except a plain
//!   HTTP address on 127.0.0.1 with a role that may send) each end with one
//!   sentence and exit 1.
//! - `career gains` (`career_gains.gains` and `count`): the whole list, text
//!   and `--json`.
//! - `career gain add` and `career gain judge` (`rust28g_gains.rs`): the
//!   evidence checks, the save, the budget check, the judge models and the
//!   task after two unconfirmed rounds.
//! - `indie dashboard`, text and `--json`: the board the web app builds
//!   (`careerbrew_web::work_rest::indie_dashboard`), with the live `gh`, `git`
//!   and Stripe reads and `--refresh`.
//!
//! A corporate machine gets Python's role error. A record, folder or role file
//! that cannot be read ends with one sentence and exit 1 before the first
//! write.
use super::Ctx;
use crate::args::{Parsed, Value};
use crate::Outcome;
use careerbrew_sources::transport::Transport;
use careerbrew_vault::canon::Canon;
use careerbrew_web::json::J;
use std::time::Duration;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28g.rs`.
pub const COMMANDS: &[&str] = &[
    "telemetry.users",
    "indie.dashboard",
    "career.gain.add",
    "career.gain.judge",
    "career.gains",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-28g",
    commands: COMMANDS,
    run,
};

const STORY: &str = "US-120";
pub(super) const BAD_GAINS: &str =
    "career/gains.jsonl holds a row this command cannot read, so check it with `careerbrew data show career/gains.jsonl --keys` and fix it with `careerbrew data edit career/gains.jsonl`.";
const BAD_INDIE: &str =
    "a saved Indie record or project cannot be read safely, so check the files in indie/ with `careerbrew data show <file> --keys` and fix the damaged one.";
const USERS_NOTE: &str = "counts public installs only: distinct installs that sent cli.run to PostHog EU in the window; corporate use never reaches PostHog";
const READ_NO_KEY: &str = "no read key: set a PostHog personal API key (scope query:read) with `careerbrew secret set posthog_personal_key`";
const POSTHOG_HOST: &str = "eu.posthog.com";
const LOOPBACK: &str = "127.0.0.1";
const READ_TIMEOUT: Duration = Duration::from_secs(20);
/// A count past this is not a real one.
const MAX_COUNT: u64 = 1_000_000_000_000;
const BAD_PROJECT: &str = "the project must be a PostHog project id (digits) or @current";
const BAD_ADDRESS: &str = "the PostHog API address is not a valid address";
const BAD_ROLE_FILE: &str = "machine.yaml cannot be read safely, so run `careerbrew machine set personal` or `careerbrew machine set corporate`.";
const OTHER_ADDRESS: &str =
    "this machine cannot send to the address in CAREERBREW_POSTHOG_API_URL, so unset it and retry.";
const SLOW_KEYCHAIN: &str = "the Keychain did not answer in time, so unlock it and retry.";
const PROXY: &str =
    "the proxy settings cannot be used, so set HTTPS_PROXY to an http proxy address or unset them and retry.";
const BAD_PLUGINS: &str =
    "the installed plugins cannot be read, so fix or remove the broken plugin and retry.";
pub(super) const BAD_EVIDENCE: &str = "the evidence is a public PR or commit URL (https://github.com/<owner>/<repo>/pull/N), an event id (event:<name>@<ts>, from logs/events.jsonl), or a drill score id (drill:<item>@<at>)";

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Python prints the count with plain `print`, so no redaction applies.
    if name == "telemetry.users" {
        return users(args, ctx);
    }
    if !ctx.root.is_absolute() {
        return None;
    }
    match super::rust19::corporate(ctx) {
        Some(false) => {}
        Some(true) => {
            let group = if name == "indie.dashboard" {
                "indie"
            } else {
                "jobs"
            };
            let why = careerbrew_setup::machine::guard_decision(group, "corporate")?;
            // Python names both `career gain` actions by their parent command.
            let command = if name.starts_with("career.gain.") {
                "career.gain"
            } else {
                name
            };
            return ctx.python_error(command, "roleerror", &why);
        }
        None => return stopped(BAD_ROLE_FILE),
    }
    if name == "indie.dashboard" {
        return match careerbrew_setup::redaction::terms_for_print(&ctx.root) {
            Ok(terms) => dashboard(args, ctx, &terms),
            Err(reason) => stopped(&reason),
        };
    }
    let terms = ctx.say_terms()?;
    match name {
        "career.gains" => gains(args, ctx, &terms),
        "career.gain.judge" => super::rust28g_gains::judge(args, ctx, &terms),
        "career.gain.add" => super::rust28g_gains::add(args, ctx, &terms),
        _ => None,
    }
}

/// Rust ends the command itself: one sentence, exit 1, nothing written.
pub(super) fn stopped(why: &str) -> Option<Outcome> {
    out(String::new(), format!("error: {why}\n"), 1)
}

fn printable(text: &str) -> bool {
    text.chars().all(|c| (' '..='~').contains(&c))
}

pub(super) fn out(stdout: String, stderr: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr,
        code,
        emit_event: true,
    })
}

/// `say(f"error: {e} (breaks US-120)")`, exit 2.
pub(super) fn gain_error(message: &str) -> Option<Outcome> {
    out(
        format!("error: {message} (breaks {STORY})\n"),
        String::new(),
        2,
    )
}

pub(super) fn quote(text: &str) -> String {
    let mut s = String::new();
    crate::render::py_string(text, &mut s);
    s
}

// ---------- telemetry users ----------

fn users(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // `_users_days`: whole ASCII digits from 1 to 365 (argparse refuses others).
    let days = match args.get("days") {
        Value::Text(text) | Value::Number(text) => text.as_str(),
        _ => return None,
    };
    if days.is_empty() || days.len() > 6 || !days.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let days: u32 = days.parse().ok()?;
    if !(1..=365).contains(&days) {
        return None;
    }
    let project = args.text("project")?;
    let note = format!("{USERS_NOTE} (last {days} days)\n");
    let valid = project == "@current"
        || (!project.is_empty()
            && project.len() <= 12
            && project.bytes().all(|b| b.is_ascii_digit()));
    if !valid {
        return out(String::new(), format!("{note}error: {BAD_PROJECT}\n"), 1);
    }
    let fail = |why: &str| out(String::new(), format!("{note}error: {why}\n"), 1);
    // Python checks that the address is http or https before it checks the
    // role (`users_url`, then `_destination_block`).
    let address = std::env::var_os("CAREERBREW_POSTHOG_API_URL");
    if let Some(raw) = &address {
        let lower = raw.to_string_lossy().to_ascii_lowercase();
        if !(lower.starts_with("http://") || lower.starts_with("https://")) {
            return fail(BAD_ADDRESS);
        }
    }
    if super::rust24::posthog_destination("CAREERBREW_POSTHOG_API_URL") {
        match super::rust24::posthog_refusal(ctx) {
            Some(Some(why)) => return fail(why),
            Some(None) => {}
            None => return fail(BAD_ROLE_FILE),
        }
    }
    let base = match address {
        None => format!("https://{POSTHOG_HOST}"),
        Some(raw) => {
            let Some(base) = raw.to_str().and_then(loopback) else {
                return fail(OTHER_ADDRESS);
            };
            if super::rust24::posthog_refusal(ctx) != Some(None) {
                return fail(OTHER_ADDRESS);
            }
            base
        }
    };
    let Some(key) = read_key(ctx) else {
        return fail(SLOW_KEYCHAIN);
    };
    // Python takes a key with one line break at its end, then cannot send it.
    if key.strip_suffix('\n').is_some_and(is_read_key) {
        return fail("could not read PostHog (ValueError)");
    }
    if !is_read_key(&key) {
        return out(String::new(), format!("{note}error: {READ_NO_KEY}\n"), 2);
    }
    let transport = Transport::from_env().within(READ_TIMEOUT);
    if transport.requires_proxy_handoff() {
        return fail(PROXY);
    }
    let Ok(allowed) = careerbrew_sources::allowed_hosts() else {
        return fail(BAD_PLUGINS);
    };
    let url = format!("{base}/api/projects/{project}/query/");
    match count(&transport, &key, &url, days, allowed.as_deref()) {
        Ok(count) => out(format!("{count}\n"), note, 0),
        Err(why) => out(String::new(), format!("{note}error: {why}\n"), 1),
    }
}

/// `telemetry.READ_KEY` without the line break that `$` allows.
fn is_read_key(key: &str) -> bool {
    key.strip_prefix("phx_")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric()))
}

/// An API address that is plain HTTP on this machine, without a path.
fn loopback(raw: &str) -> Option<String> {
    let url = careerbrew_sources::http::parse_url(raw).ok()?;
    (raw.starts_with("http://") && url.host == LOOPBACK && url.path.trim_matches('/').is_empty())
        .then(|| raw.trim_end_matches('/').to_owned())
}

/// `telemetry.read_key`: the variable when it is set (empty means no key),
/// else the Keychain entry. Empty when neither gives one.
fn read_key(ctx: &Ctx) -> Option<String> {
    if let Some(value) = std::env::var_os("CAREERBREW_POSTHOG_PERSONAL_KEY") {
        return Some(value.into_string().unwrap_or_default());
    }
    Some(
        match careerbrew_sources::transport::secret("keychain:posthog_personal_key") {
            Ok(value) => value,
            // Python waits for a slow Keychain, so it reads this one.
            Err(error) if error.class == "TimeoutError" => return None,
            Err(error) => {
                if error.class == "MissingSecretError" {
                    emit(ctx, "secret.missing", &[("source_kind", quote("keychain"))]);
                }
                String::new()
            }
        },
    )
}

/// The distinct installs that sent `cli.run` in the last `days` days.
fn count(
    transport: &Transport,
    key: &str,
    url: &str,
    days: u32,
    allowed: Option<&[String]>,
) -> Result<u64, String> {
    let query = format!("SELECT count(DISTINCT distinct_id) FROM events WHERE event = 'cli.run' AND timestamp >= now() - INTERVAL {days} DAY");
    let headers = [
        ("Authorization", format!("Bearer {key}")),
        (
            "User-Agent",
            format!("careerbrew/{}", crate::events::version()),
        ),
    ];
    let answer = transport
        .post_json(
            url,
            &headers,
            &serde_json::json!({"query": {"kind": "HogQLQuery", "query": query}}),
            allowed,
        )
        .map_err(|error| match (error.class, error.status) {
            ("HTTPError", Some(code)) => {
                let hint = if matches!(code, 401 | 403 | 404) {
                    " (check the key's query:read scope and the project)"
                } else {
                    ""
                };
                format!("PostHog answered {code}{hint}")
            }
            ("ConnectorError", _) => error.message,
            ("ValueError", _) => "could not read PostHog (JSONDecodeError)".to_owned(),
            (class, _) => format!("could not read PostHog ({class})"),
        })?;
    // `answer["results"][0][0]`; Python also indexes into a string.
    let first = |value: &serde_json::Value| match value {
        serde_json::Value::Array(items) => items.first().cloned(),
        serde_json::Value::String(text) => text.chars().next().map(|c| c.to_string().into()),
        _ => None,
    };
    let value = answer
        .get("results")
        .and_then(first)
        .as_ref()
        .and_then(first)
        .ok_or("PostHog sent an answer with no count")?;
    value
        .as_u64()
        .filter(|count| *count <= MAX_COUNT)
        .ok_or_else(|| "PostHog sent a count that is not a whole number".to_owned())
}

// ---------- indie dashboard ----------

/// The owner's numbers: never in an agent's JSON.
const MONEY: [&str; 3] = ["users", "mrr", "revenue"];

fn dashboard(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let show = ctx.business_visibility()?;
    let Ok(vault) = careerbrew_vault::transfer::Context::from_env() else {
        return stopped(BAD_INDIE);
    };
    let board = careerbrew_web::work_rest::indie_dashboard_with_terms(
        &vault,
        args.flag("refresh"),
        Some(terms),
    );
    let body = match board {
        Some(Ok(board)) => board.body,
        Some(Err((_, why))) => return stopped(&why),
        None if careerbrew_web::work_rest::take_proxy_stop() => return stopped(PROXY),
        None => return stopped(BAD_INDIE),
    };
    if args.flag("json") {
        let mut body = body;
        if !show {
            redact(&mut body);
        }
        return out(
            format!("{}\n", careerbrew_web::json::dumps(&body)),
            String::new(),
            0,
        );
    }
    let data: serde_json::Value = serde_json::from_str(&careerbrew_web::json::dumps(&body)).ok()?;
    let mut text = String::new();
    for project in data["projects"].as_array()? {
        text.push_str(&super::say_union(&project_line(project, show), terms));
        if let Some(reasons) = project["attention"]["reasons"].as_array() {
            for reason in reasons.iter().filter_map(serde_json::Value::as_str) {
                if reason.starts_with("Stripe ") {
                    text.push_str(&super::say_union(reason, terms));
                }
            }
        }
    }
    let totals = &data["totals"];
    let last = format!(
        "indie dashboard: {} project(s), {} need you now, {} with green CI, {} open task(s); web: careerbrew open --view indie",
        totals["projects"], totals["needs_you"], totals["ci_green"], totals["open_tasks"]
    );
    text.push_str(&super::say_union(&last, terms));
    out(text, String::new(), 0)
}

/// Python's `str(value)` for the plain values of one board cell.
fn shown(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(text) => text.clone(),
        serde_json::Value::Null => "None".to_owned(),
        other => other.to_string(),
    }
}

/// Python's `f"{x:g}"`.
pub(super) fn general(value: f64) -> String {
    careerbrew_career::search::fmt_g(value).unwrap_or_else(|| {
        let sci = format!("{value:.5e}");
        let Some((mantissa, exponent)) = sci.split_once('e') else {
            return sci;
        };
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        let exponent: i32 = exponent.parse().unwrap_or(0);
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{mantissa}e{sign}{:02}", exponent.abs())
    })
}

fn project_line(p: &serde_json::Value, show: bool) -> String {
    let number = |field: &str| -> String {
        let cell = &p[field];
        let Some(value) = cell["value"].as_f64() else {
            return "unknown".to_owned();
        };
        if !show {
            return "set".to_owned();
        }
        let change = cell["change_pct"].as_f64().map_or(String::new(), |pct| {
            let sign = if pct.is_sign_negative() { "" } else { "+" };
            format!(" ({sign}{}%)", general(pct))
        });
        format!("{}{change}", general(value))
    };
    let word = |value: &serde_json::Value, none: &str| match value {
        serde_json::Value::Null => none.to_owned(),
        serde_json::Value::String(text) if text.is_empty() => none.to_owned(),
        other => shown(other),
    };
    let visibility = match p["open_source"]["value"].as_bool() {
        Some(true) => "open source",
        Some(false) => "private",
        None => "visibility unknown",
    };
    let ci = &p["ci"];
    let checks = match word(&ci["value"], "").as_str() {
        "" => "unknown".to_owned(),
        value => format!("{value} {}", shown(&ci["status"])),
    };
    let open = match &p["tasks"]["open"]["value"] {
        serde_json::Value::Null => "?".to_owned(),
        value => shown(value),
    };
    let deadline = match word(&p["bet"]["deadline"], "").as_str() {
        "" => String::new(),
        day => format!(" (deadline {day})"),
    };
    format!(
        "  {:<13} {:<22} users {}, mrr {}, revenue {}; {visibility}, license {}, CI {checks}, tasks {} {open} open, bet {}{deadline}",
        shown(&p["attention"]["label"]),
        shown(&p["id"]),
        number("users"),
        number("mrr"),
        number("revenue"),
        word(&p["license"]["value"], "none"),
        word(&p["tasks"]["value"], "-"),
        shown(&p["bet"]["value"]),
    )
}

type Fields = Vec<(String, J)>;

fn member<'a>(fields: &'a mut Fields, key: &str) -> Option<&'a mut J> {
    fields
        .iter_mut()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

fn take(fields: &[(String, J)], key: &str) -> J {
    fields
        .iter()
        .find(|(name, _)| name == key)
        .map_or(J::Null, |(_, value)| value.clone())
}

/// `indie_dashboard.redact`: no user count, no money and none of the owner's
/// words. Presence, source and % change stay.
fn redact(body: &mut J) {
    let J::Obj(body) = body else { return };
    if let Some(J::List(projects)) = member(body, "projects") {
        for project in projects {
            let J::Obj(project) = project else { continue };
            for field in MONEY {
                let Some(J::Obj(cell)) = member(project, field) else {
                    continue;
                };
                let hidden = careerbrew_web::json::obj(vec![
                    ("known", J::Bool(take(cell, "value") != J::Null)),
                    ("source", take(cell, "source")),
                    ("why", take(cell, "why")),
                    ("change_pct", take(cell, "change_pct")),
                ]);
                if let Some(slot) = member(project, field) {
                    *slot = hidden;
                }
            }
            if let Some(J::Obj(bet)) = member(project, "bet") {
                bet.retain(|(name, _)| {
                    !["hypothesis", "metric", "success", "pivot"].contains(&name.as_str())
                });
            }
            if let Some(goal) = member(project, "goal") {
                let own = matches!(goal, J::Obj(cell) if take(cell, "source") == careerbrew_web::json::s("indie bet"));
                if own {
                    *goal = careerbrew_web::json::obj(vec![
                        ("known", J::Bool(true)),
                        ("source", careerbrew_web::json::s("indie bet")),
                        ("why", careerbrew_web::json::s("")),
                    ]);
                }
            }
        }
    }
    if let Some(J::Obj(totals)) = member(body, "totals") {
        for field in MONEY {
            if let Some(slot) = member(totals, field) {
                *slot = J::Bool(*slot != J::Null);
            }
        }
    }
}

// ---------- events ----------

/// `events.emit(event, **fields)` with fields already written as JSON, keys
/// sorted.
pub(super) fn emit(ctx: &Ctx, event: &str, fields: &[(&str, String)]) {
    use std::io::Write;
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut pairs: Vec<(&str, String)> = vec![
        ("event", quote(event)),
        ("ts", quote(&crate::events::stamp(secs))),
        ("v", quote(crate::events::version())),
    ];
    pairs.extend(fields.iter().cloned());
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let body: Vec<String> = pairs
        .iter()
        .map(|(k, v)| format!("{}: {v}", quote(k)))
        .collect();
    let line = format!("{{{}}}\n", body.join(", "));
    let logs = ctx.root.join("logs");
    if std::fs::create_dir_all(&logs).is_err() {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("events.jsonl"))
    {
        let _ = file.write_all(line.as_bytes());
    }
}

// ---------- career gains ----------

/// One ledger row as `career_gains.public` returns it.
pub(super) struct Gain {
    id: String,
    stage: String,
    tool: String,
    day: String,
    kind: String,
    state: String,
    rounds: usize,
    votes: Vec<(String, i64)>,
    task: String,
}

pub(super) fn get<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

fn plain_str(value: Option<&Canon>) -> Option<String> {
    match value {
        Some(Canon::Str(text)) if printable(text) => Some(text.clone()),
        _ => None,
    }
}

fn small_int(value: &Canon) -> Option<i64> {
    let Canon::Int(n) = value else {
        return None;
    };
    let n: i64 = n.to_string().parse().ok()?;
    (n.abs() < (1_i64 << 53)).then_some(n)
}

fn unique_str_keys(pairs: &[(Canon, Canon)]) -> bool {
    pairs.iter().enumerate().all(|(i, (key, _))| {
        matches!(key, Canon::Str(_)) && pairs[..i].iter().all(|(other, _)| other != key)
    })
}

pub(super) fn gain_of(row: &Canon) -> Option<Gain> {
    let Canon::Map(pairs) = row else {
        return None;
    };
    if !unique_str_keys(pairs) {
        return None;
    }
    let rounds = match get(pairs, "rounds") {
        None => Vec::new(),
        Some(Canon::List(items)) => items.clone(),
        Some(_) => return None,
    };
    let mut votes = Vec::new();
    if let Some(last) = rounds.last() {
        let Canon::Map(round) = last else {
            return None;
        };
        if !unique_str_keys(round) {
            return None;
        }
        match get(round, "votes") {
            None => {}
            Some(Canon::Map(found)) => {
                if !unique_str_keys(found) {
                    return None;
                }
                for (k, v) in found {
                    let Canon::Str(k) = k else { return None };
                    if !printable(k) {
                        return None;
                    }
                    votes.push((k.clone(), small_int(v)?));
                }
                votes.sort();
            }
            Some(_) => return None,
        }
    }
    let task = match get(pairs, "task") {
        None => String::new(),
        found => plain_str(found)?,
    };
    Some(Gain {
        id: plain_str(get(pairs, "id"))?,
        stage: plain_str(get(pairs, "stage"))?,
        tool: plain_str(get(pairs, "tool"))?,
        day: plain_str(get(pairs, "day"))?,
        kind: plain_str(get(pairs, "evidence_kind"))?,
        state: plain_str(get(pairs, "state"))?,
        rounds: rounds.len(),
        votes,
        task,
    })
}

/// The sentence to stop with when two ledger rows share an id. The owner
/// repairs the file.
pub(super) fn repeated_id(ids: &[Option<&str>]) -> Option<String> {
    let mut seen = std::collections::BTreeSet::new();
    let id = ids.iter().flatten().copied().find(|id| !seen.insert(*id))?;
    let rows: Vec<_> = ids
        .iter()
        .enumerate()
        .filter(|(_, value)| **value == Some(id))
        .map(|(at, _)| (at + 1).to_string())
        .collect();
    let (last, earlier) = rows.split_last()?;
    let first = earlier.join(", ");
    Some(format!(
        "career/gains.jsonl uses one gain id more than once, in rows {first} and {last}, so give each gain a unique id with `careerbrew data edit career/gains.jsonl`."
    ))
}

/// The ledger, read as `gains()` reads it (`paths.sub` makes `career/`).
fn ledger(ctx: &Ctx) -> Option<Vec<Gain>> {
    let store_ctx = careerbrew_vault::transfer::Context::from_env().ok()?;
    let dir = ctx.root.join("career");
    std::fs::create_dir_all(&dir).ok()?;
    let rows = store_ctx
        .store()
        .read_jsonl(&dir.join("gains.jsonl"), true)
        .ok()?;
    rows.iter().map(gain_of).collect()
}

fn gains(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let tool = args.text("tool").filter(|t| !t.is_empty());
    let confirmed = args.flag("confirmed");
    let since = match args.get("since") {
        Value::Text(text) if !text.is_empty() => Some(text.as_str()),
        _ => None,
    };
    let Some(all) = ledger(ctx) else {
        return stopped(BAD_GAINS);
    };
    let ids: Vec<_> = all.iter().map(|g| Some(g.id.as_str())).collect();
    if let Some(why) = repeated_id(&ids) {
        return stopped(&why);
    }
    // Python filters the list by the text of the day and counts by the day.
    let from = match since.map(super::rust28g_gains::day) {
        None => None,
        Some(Some(day)) => Some(day),
        Some(None) => {
            let text = careerbrew_voice::py_repr_str(since?);
            return super::said(
                gain_error(&format!("a day looks like 2026-12-01, not {text}"))?,
                terms,
                super::Said::One,
            );
        }
    };
    // With damaged bets the parser takes any name, so say why one with no row
    // cannot be checked.
    if tool.is_some_and(|t| all.iter().all(|g| g.tool != t)) {
        if let Err(why) = careerbrew_career::gain_tools::names(&ctx.root) {
            return stopped(why);
        }
    }
    let kept =
        |g: &&Gain| tool.is_none_or(|t| g.tool == t) && (!confirmed || g.state == "confirmed");
    let rows: Vec<&Gain> = all
        .iter()
        .filter(kept)
        .filter(|g| since.is_none_or(|s| g.day.as_str() >= s))
        .collect();
    // A saved day is parsed only for `--since`, as in Python.
    let mut n = 0;
    for g in all.iter().filter(kept) {
        let Some(from) = from else {
            n += 1;
            continue;
        };
        let Some(day) = super::rust28g_gains::day(&g.day) else {
            return stopped(BAD_GAINS);
        };
        n += usize::from(day >= from);
    }
    if args.flag("json") {
        let items: Vec<String> = rows.iter().map(|g| public_json(g)).collect();
        return out(
            format!("{{\"count\": {n}, \"gains\": [{}]}}\n", items.join(", ")),
            String::new(),
            0,
        );
    }
    let mut text = String::new();
    for g in &rows {
        let row = format!(
            "  {}  {}  {:<10} {:<14} {:<11} rounds {}",
            g.id, g.day, g.tool, g.stage, g.state, g.rounds
        );
        text.push_str(&super::say_text(&row, terms));
    }
    let mut summary = format!("career gains: {n}");
    if confirmed {
        summary.push_str(" confirmed");
    }
    if let Some(t) = tool {
        summary.push_str(&format!(" for {t}"));
    }
    if let Some(s) = since {
        summary.push_str(&format!(" since {s}"));
    }
    text.push_str(&super::say_text(&summary, terms));
    text.push_str(&format!("{n}\n"));
    out(text, String::new(), 0)
}

/// `json.dumps(public(g), sort_keys=True)`.
pub(super) fn public_json(g: &Gain) -> String {
    let votes: Vec<String> = g
        .votes
        .iter()
        .map(|(k, v)| format!("{}: {v}", quote(k)))
        .collect();
    format!(
        "{{\"day\": {}, \"evidence_kind\": {}, \"id\": {}, \"rounds\": {}, \"stage\": {}, \"state\": {}, \"task\": {}, \"tool\": {}, \"votes\": {{{}}}}}",
        quote(&g.day),
        quote(&g.kind),
        quote(&g.id),
        g.rounds,
        quote(&g.stage),
        quote(&g.state),
        quote(&g.task),
        quote(&g.tool),
        votes.join(", ")
    )
}
