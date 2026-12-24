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
//!   and `--json`, when every row has the plain shape `public` reads.
//! - `career gain judge`: "no pending gain" and "no such gain" only; a judge
//!   round calls a model and stays Python.
//! - `career gain add`: the argument errors that come before any read (an
//!   empty or too long `--how`, an evidence pointer of no known kind); a
//!   valid gain is written by Python.
//! - `indie dashboard` without `--json`, when the `indie/` folder holds no
//!   file (no bets, no goal): the totals line and its event. Projects read
//!   gh, git and Stripe and stay Python; `--json` carries the goal block and
//!   a stamp and stays Python.
//!
//! Handed over (exit 64, Python runs them): for all but `telemetry users`, a
//! corporate machine or one with no `machine.yaml`, unreadable redaction
//! terms, any value outside printable ASCII, and every case not listed above.
//! Every hand-over comes before any write.
use super::Ctx;
use crate::args::{Parsed, Value};
use crate::Outcome;
use careerbrew_sources::transport::Transport;
use careerbrew_vault::canon::Canon;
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
const MAX_HOW: usize = 400;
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
const BAD_EVIDENCE: &str = "the evidence is a public PR or commit URL (https://github.com/<owner>/<repo>/pull/N), an event id (event:<name>@<ts>, from logs/events.jsonl), or a drill score id (drill:<item>@<at>)";

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Python prints the count with plain `print`, so no redaction applies.
    if name == "telemetry.users" {
        return users(args, ctx);
    }
    if !ctx.root.is_absolute() {
        return None;
    }
    let terms = ctx.say_terms()?;
    let out = match name {
        "indie.dashboard" if personal(ctx) && !args.flag("json") => dashboard(args, ctx),
        "career.gains" if personal(ctx) => return gains(args, ctx, &terms),
        "career.gain.judge" if personal(ctx) => judge(args, ctx),
        "career.gain.add" if personal(ctx) => add(args),
        _ => None,
    }?;
    if out.code == 0 && args.flag("json") {
        return Some(out);
    }
    super::said(out, &terms, super::Said::One)
}

/// `machine.guard("jobs")` passes (as `rust28f::personal`).
fn personal(ctx: &Ctx) -> bool {
    super::rust18::read_map_yaml(&ctx.root.join("machine.yaml")).is_some()
        && careerbrew_setup::machine::role().is_ok_and(|role| role != "corporate")
}

fn printable(text: &str) -> bool {
    text.chars().all(|c| (' '..='~').contains(&c))
}

fn out(stdout: String, stderr: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr,
        code,
        emit_event: true,
    })
}

/// `say(f"error: {e} (breaks US-120)")`, exit 2.
fn gain_error(message: &str) -> Option<Outcome> {
    out(
        format!("error: {message} (breaks {STORY})\n"),
        String::new(),
        2,
    )
}

fn quote(text: &str) -> String {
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

fn dashboard(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    super::rust18::py_now(ctx)?;
    let dir = ctx.root.join("indie");
    if dir.exists() && (!dir.is_dir() || std::fs::read_dir(&dir).ok()?.next().is_some()) {
        return None;
    }
    let store_ctx = careerbrew_vault::transfer::Context::from_env().ok()?;
    // `paths.sub("indie", ...)` makes the folder; the reads find no file.
    std::fs::create_dir_all(&dir).ok()?;
    let rows = store_ctx
        .store()
        .read_jsonl(&dir.join("measures.jsonl"), true)
        .ok()?;
    if !rows.is_empty() {
        return None;
    }
    let refresh = i64::from(args.flag("refresh"));
    emit(
        ctx,
        "indie.dashboard",
        &[
            ("cached", "0".to_owned()),
            ("projects", "0".to_owned()),
            ("refresh", refresh.to_string()),
            ("unknown", "0".to_owned()),
        ],
    );
    out(
        "indie dashboard: 0 project(s), 0 need you now, 0 with green CI, 0 open task(s); web: careerbrew open --view indie\n".to_owned(),
        String::new(),
        0,
    )
}

/// `events.emit(event, **fields)` with fields already written as JSON, keys
/// sorted.
fn emit(ctx: &Ctx, event: &str, fields: &[(&str, String)]) {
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
struct Gain {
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

fn get<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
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

fn gain_of(row: &Canon) -> Option<Gain> {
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

/// A real `YYYY-MM-DD` day (the only form both `>=` on text and
/// `date.fromisoformat` order the same way here).
fn iso_day(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    if !(digits(0..4) && digits(5..7) && digits(8..10)) {
        return false;
    }
    let year: u32 = text[0..4].parse().unwrap_or(0);
    let month: u32 = text[5..7].parse().unwrap_or(0);
    let day: u32 = text[8..10].parse().unwrap_or(0);
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let last = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year >= 1 && (1..=last).contains(&day)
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
        Value::Missing => None,
        Value::Text(text) if text.is_empty() => None,
        Value::Text(text) if iso_day(text) => Some(text.as_str()),
        _ => return None,
    };
    let all = ledger(ctx)?;
    if since.is_some() && !all.iter().all(|g| iso_day(&g.day)) {
        return None;
    }
    let rows: Vec<&Gain> = all
        .iter()
        .filter(|g| tool.is_none_or(|t| g.tool == t))
        .filter(|g| !confirmed || g.state == "confirmed")
        .filter(|g| since.is_none_or(|s| g.day.as_str() >= s))
        .collect();
    let n = rows.len();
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
fn public_json(g: &Gain) -> String {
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

fn judge(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let id = match args.get("id") {
        Value::Missing => None,
        Value::Text(text) if text.is_empty() => None,
        Value::Text(text) if printable(text) => Some(text.clone()),
        _ => return None,
    };
    let all = ledger(ctx)?;
    if let Some(id) = id {
        if all.iter().any(|g| g.id == id) {
            return None;
        }
        return gain_error(&format!("no gain {id} (careerbrew career gains)"));
    }
    if all.iter().any(|g| g.state == "pending") {
        return None;
    }
    if args.flag("json") {
        return out("{\"results\": []}\n".to_owned(), String::new(), 0);
    }
    out(
        "judged: 0 gain(s), 0 confirmed\n".to_owned(),
        String::new(),
        0,
    )
}

fn add(args: &Parsed) -> Option<Outcome> {
    let how = args.text("how")?;
    let evidence = args.text("evidence")?;
    if !printable(how) || !printable(evidence) || !matches!(args.get("spend_usd"), Value::Number(_))
    {
        return None;
    }
    let how = how
        .split(' ')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if how.is_empty() {
        return gain_error(
            "--how says how the tool led to the gain (it stays in your private data)",
        );
    }
    if how.chars().count() > MAX_HOW {
        return gain_error(&format!("keep --how under {MAX_HOW} characters"));
    }
    let evidence = evidence.trim_matches(' ');
    if ["https://", "event:", "drill:"]
        .iter()
        .any(|lead| evidence.starts_with(lead))
    {
        return None;
    }
    gain_error(BAD_EVIDENCE)
}
