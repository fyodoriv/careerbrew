//! `jobs levels <company>`: level pay from levels.fyi's official MCP server
//! (`jobs/levels.py`). What leaves the machine: a location slug, a job family
//! slug, company slugs, and the user's own sign-in token. After
//! `jobs levels-sign-in` (#414) each request gets a new one first.

use std::collections::BTreeSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::rust16::out;
use super::rust19held as held;
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_career::py;
use careerbrew_setup::value::to_canon;
use careerbrew_sources::{
    http,
    transport::{secret, Transport},
    SourceError,
};
use careerbrew_vault::{
    atomic::StoreError,
    canon::Canon,
    helpers,
    json_yaml::{is_python_json, json_read, json_write},
    transfer::Context,
};
use serde_json::{json, Value};

pub(super) const ENDPOINT: &str = "https://mcp.levels.fyi/";
const TOOL: &str = "get-salaries-by-company-level";
/// levels.fyi allows 20 calls a minute; this keeps under it.
const MIN_GAP: Duration = Duration::from_millis(60_000 / 18);
const TIMEOUT: Duration = Duration::from_secs(30);
const BANDS_TTL: f64 = 7.0 * 24.0 * 3600.0;
/// `get-salaries-by-company-level` takes at most 5 companies.
const BATCH: usize = 5;
const NOT_SAVED: &str = "the levels.fyi reply could not be saved";
const NEEDS_TOKEN: &str = "levels.fyi pay bands need your own free levels.fyi sign-in token: careerbrew secret set levels-fyi";

/// levels.fyi's slug for a company name: `Example Co` is `example-co`.
pub(super) fn slug_of(company: &str) -> String {
    let words: String = company
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    words.split_whitespace().collect::<Vec<_>>().join("-")
}

/// The server to call. A test names its own with `CAREERBREW_LEVELS_URL`, and
/// only an address on this machine is taken: the token goes there.
pub(super) fn server_from(named: Option<String>) -> (String, Duration) {
    let url = named
        .filter(|url| http::parse_url(url).is_ok_and(|parsed| parsed.host == "127.0.0.1"))
        .unwrap_or_else(|| ENDPOINT.to_owned());
    (url, TIMEOUT)
}

/// The sentences of the refusals, as `config/handover-ledger.csv` has them.
const BANDS_BROKEN: &str = "jobs/pay-bands.json is not valid JSON, so correct it with careerbrew data edit jobs/pay-bands.json; nothing was sent.";
const CACHE_BROKEN: &str = "A saved levels.fyi reply is not valid JSON, so delete the file named below or add --no-cache; nothing was sent.";
const UNREADABLE: &str = "careerbrew cannot read a saved pay band or levels.fyi reply file, so check that the file named below can be read; nothing was sent.";
const NOT_A_FOLDER: &str = "jobs or cache is not a folder, because a file or a broken link stands there, so move aside what is named below; nothing was sent.";
pub(super) const NO_FOLDER: &str = "careerbrew cannot make the jobs folder, so move aside what stands in its place or make the data folder writable.";
const CACHE_ODD: &str = "A saved levels.fyi reply has no usable time or value, so delete the file named below or add --no-cache; nothing was sent.";
pub(super) const BAND_ODD: &str = "A saved pay band holds a value that cannot be printed, so correct it with careerbrew data edit jobs/pay-bands.json.";
const BANDS_NOT_A_MAP: &str = "jobs/pay-bands.json does not hold a map of companies, so the reply was not saved; correct it with careerbrew data edit jobs/pay-bands.json.";

/// A run that stops before anything is read or sent further.
pub(super) fn refusal(message: &str, terms: &[String]) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: super::say_text(&format!("error: {message}"), terms),
        code: 2,
        emit_event: false,
    }
}

fn refused_run(message: &str, terms: &[String]) -> Option<Result<(), Outcome>> {
    Some(Err(refusal(message, terms)))
}

/// Why a saved JSON file cannot be used.
enum Saved {
    /// Python cannot read it either.
    Unreadable,
    /// It is not JSON, for Python too.
    Broken,
    /// Python reads it and this client cannot hold its value.
    NotHeld,
}

fn nested(file: &str) -> Outcome {
    super::rust28c::damaged_stop(careerbrew_vault::damaged::message(
        file,
        "item 1, key root",
        "JSON nesting is too deep",
        "restore it from a backup",
    ))
}

/// `store.read_json`: None for a file that is not there.
fn read_saved(vault: &Context, path: &std::path::Path) -> Result<Option<Canon>, Saved> {
    let text = match vault.store().read_text(path, None, false) {
        Ok(Some(text)) => text,
        Ok(None) => return Ok(None),
        Err(_) => return Err(Saved::Unreadable),
    };
    json_read(&text).map(Some).map_err(|_| {
        if is_python_json(&text) {
            Saved::NotHeld
        } else {
            Saved::Broken
        }
    })
}

/// `read_saved` that also reads a file with lone surrogates, held (`held`),
/// and says so.
fn read_any(vault: &Context, path: &std::path::Path) -> Result<Option<(Canon, bool)>, Saved> {
    match read_saved(vault, path) {
        Err(Saved::NotHeld) => held::file(vault, path)
            .map(|value| Some((value, true)))
            .ok_or(Saved::NotHeld),
        read => read.map(|value| value.map(|value| (value, false))),
    }
}

/// `store.read_json(bands_path(), {}) or {}` and whether its strings are held,
/// or the refusal to print. None for a file that Python reads and this client
/// cannot.
pub(super) fn read_bands(
    vault: &Context,
    ctx: &Ctx,
    terms: &[String],
) -> Option<Result<(Canon, bool), Outcome>> {
    Some(match read_any(vault, &bands_path(ctx)) {
        Ok(Some((value, is_held))) if truthy(&value) => Ok((value, is_held)),
        Ok(_) => Ok((Canon::Map(vec![]), false)),
        Err(Saved::NotHeld) => Err(nested("jobs/pay-bands.json")),
        Err(Saved::Broken) => Err(refusal(BANDS_BROKEN, terms)),
        Err(Saved::Unreadable) => Err(refusal(&named(true, "jobs/pay-bands.json"), terms)),
    })
}

fn bands_path(ctx: &Ctx) -> std::path::PathBuf {
    ctx.root.join("jobs").join("pay-bands.json")
}

fn named(unreadable: bool, file: &str) -> String {
    let message = if unreadable { UNREADABLE } else { CACHE_BROKEN };
    format!("{message}\nfile: {file}")
}

/// The time a saved batch was written.
fn saved_at(entry: &Canon) -> Option<f64> {
    match field(entry, "at") {
        Some(Canon::Float(at)) => Some(*at),
        Some(Canon::Int(at)) => at.to_string().parse().ok(),
        Some(Canon::Bool(at)) => Some(f64::from(u8::from(*at))),
        _ => None,
    }
}

/// An expired reply needs no value. A future date must not hide a damaged
/// entry during preflight, but its value cannot answer a request either.
fn cached_value(entry: &Canon, now: f64) -> Result<Option<&Canon>, &'static str> {
    let at = saved_at(entry).ok_or("cache-at")?;
    if now - at < BANDS_TTL {
        let value = field(entry, "value").ok_or("cache-value")?;
        return Ok((at <= now).then_some(value));
    }
    Ok(None)
}

/// The refusal for a saved batch that Python cannot use either, else whether
/// the batch needs a request.
fn check_cache(vault: &Context, path: &std::path::Path, now: f64) -> Result<bool, String> {
    let file = format!(
        "cache/{}",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("")
    );
    let entry = match read_any(vault, path) {
        Ok(Some((entry, _))) => entry,
        Ok(None) => return Ok(true),
        Err(why) => return Err(named(!matches!(why, Saved::Broken), &file)),
    };
    cached_value(&entry, now)
        .map(|value| value.is_none())
        .map_err(|_| format!("{CACHE_ODD}\nfile: {file}"))
}

/// Fetch and save the bands of the named companies. `Some(Err)` is the answer
/// to print. Every file the answer needs is read and checked before the token
/// is read and before the first request. `None` leaves the command to Python,
/// also only before the first request.
pub(super) fn fetch(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Result<(), Outcome>> {
    let stop = |message: &str| Some(Err(out(super::say_text(message, terms), 1)));
    let reference = args.text("token")?;
    let location = args.text("location")?;
    let family = args.text("family")?;
    let no_cache = args.flag("no_cache");
    let mut names: Vec<(String, &str)> = Vec::new();
    for company in args.list("company") {
        let slug = slug_of(company);
        match names.iter_mut().find(|(have, _)| *have == slug) {
            Some(row) => row.1 = company,
            None => names.push((slug, company)),
        }
    }
    let slugs: Vec<&str> = names
        .iter()
        .map(|(slug, _)| slug.as_str())
        .filter(|slug| !slug.is_empty())
        .collect();
    let allowed = careerbrew_sources::allowed_hosts().ok()?;
    let vault = Context::from_env().ok()?;
    let cache_key = |batch: &[&str]| {
        [
            Canon::Str("levels".into()),
            Canon::Str(TOOL.into()),
            Canon::Str(key_text(batch, family, location)),
        ]
    };
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0.0, |since| since.as_secs_f64())
    };
    let cached = !no_cache && !slugs.is_empty();
    // A saved file that only Python can hold goes to it before any command
    // is started.
    let can_read = |path: &std::path::Path| !matches!(read_any(&vault, path), Err(Saved::NotHeld));
    if !can_read(&bands_path(ctx)) {
        return Some(Err(nested("jobs/pay-bands.json")));
    }
    if cached {
        for batch in slugs.chunks(BATCH) {
            let path = helpers::cache_path(&ctx.root, &cache_key(batch)).ok()?;
            if !can_read(&path) {
                return Some(Err(nested(path.strip_prefix(&ctx.root).ok()?.to_str()?)));
            }
        }
    }
    // `secrets.resolve` comes first in `cmd_jobs_levels`.
    let mut token = match secret(reference) {
        Ok(token) => token,
        Err(error) => {
            if error.class == "MissingSecretError" {
                let kind = reference.split(':').next().unwrap_or("");
                super::rust24::emit(ctx, "secret.missing", &[("source_kind", kind)]);
            }
            return stop(NEEDS_TOKEN);
        }
    };
    // `paths.sub` makes the folder, so a file in its place stops Python.
    for folder in ["jobs", "cache"] {
        let path = ctx.root.join(folder);
        if (folder == "jobs" || cached) && path.symlink_metadata().is_ok() && !path.is_dir() {
            return refused_run(&format!("{NOT_A_FOLDER}\nfile: {folder}"), terms);
        }
    }
    if let Err(answer) = read_bands(&vault, ctx, terms)? {
        return Some(Err(answer));
    }
    let mut requested = no_cache && !slugs.is_empty();
    // Every cache file of every batch can be used.
    if cached {
        for batch in slugs.chunks(BATCH) {
            let path = helpers::cache_path(&ctx.root, &cache_key(batch)).ok()?;
            match check_cache(&vault, &path, now()) {
                Ok(stale) => requested |= stale,
                Err(message) => return refused_run(&message, terms),
            }
        }
    }
    // Only for a run that sends a request: a
    // cached answer never looks at the proxy, which is the one `urllib` takes
    // (#2274).
    if requested {
        if let Some(problem) = Transport::from_env().page_proxy_problem("mcp.levels.fyi:443") {
            return super::page_proxy_refusal(problem, "jobs levels", terms).map(Err);
        }
    }
    // A sign-in is used for the default reference only: a token the user names
    // is sent as it is.
    let kept = (reference == "keychain:levels-fyi").then(super::levels_sign_in::session);
    let signed_in = match kept {
        // A run that sends nothing needs no sign-in.
        Some(Err(message)) if requested => return stop(&message),
        Some(found) => found.ok().flatten(),
        None => None,
    };
    // Content-free, for the share of scans that keep pay bands (#414).
    let note = |status: &str| {
        if signed_in.is_some() {
            super::rust24::emit(ctx, "jobs.levels", &[("status", status)]);
        }
    };
    if let Some(session) = signed_in.as_ref().filter(|_| requested) {
        token = match super::levels_sign_in::renew(session) {
            Ok(token) => token,
            Err(message) => {
                note("failed");
                return stop(&message);
            }
        };
    }
    // From here on every outcome is answered natively.
    let mut called = false;
    for batch in slugs.chunks(BATCH) {
        let mut why = None;
        let mut ask = || {
            if std::mem::replace(&mut called, true) {
                std::thread::sleep(MIN_GAP);
            }
            let arguments = json!({
                "jobFamilySlug": family, "locationSlug": location, "companySlugs": batch,
            });
            call(&arguments, &token, allowed.as_deref(), terms).map_err(|message| {
                why = Some(message);
                StoreError::Codec("levels")
            })
        };
        // The reply, and whether its strings are held.
        let reply = if no_cache {
            ask()
        } else {
            cached_reply(&vault, &ctx.root, &cache_key(batch), &now, &mut ask)
        };
        let saved = match reply {
            Ok(reply) => save(&vault, ctx, &reply, location, family, &names),
            Err(_) => Err(NOT_SAVED),
        };
        if let Err(message) = saved {
            note("failed");
            return stop(why.as_deref().unwrap_or(message));
        }
    }
    note(if requested { "kept" } else { "reused" });
    Some(Ok(()))
}

/// `store.cached`, for a reply that can hold lone surrogates on either side.
fn cached_reply(
    vault: &Context,
    root: &std::path::Path,
    key: &[Canon],
    now: &dyn Fn() -> f64,
    ask: &mut dyn FnMut() -> Result<(Canon, bool), StoreError>,
) -> Result<(Canon, bool), StoreError> {
    let path = helpers::cache_path(root, key)?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if path.exists() {
        let (entry, is_held) = match held::file(vault, &path) {
            Some(entry) => (entry, true),
            None => (vault.store().read_json(&path, Canon::Null, true)?, false),
        };
        if let Some(value) = cached_value(&entry, now()).map_err(StoreError::Codec)? {
            return Ok((value.clone(), is_held));
        }
    }
    let (value, is_held) = ask()?;
    let entry = Canon::Map(vec![
        (Canon::Str("at".into()), Canon::Float(now())),
        (Canon::Str("value".into()), value.clone()),
    ]);
    let mut json = json_write(&entry).map_err(|_| StoreError::Codec("json"))?;
    if is_held {
        json = held::written(&json);
    }
    vault.store().write_text(&path, &json)?;
    Ok((value, is_held))
}

/// Python's `bool(value)`.
fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(value) => *value,
        Canon::Int(value) => value.to_string() != "0",
        Canon::Float(value) => *value != 0.0,
        Canon::Str(text) => !text.is_empty(),
        Canon::List(list) => !list.is_empty(),
        Canon::Map(map) => !map.is_empty(),
        _ => true,
    }
}

/// Python's `str(value)` of a value read from JSON.
pub(super) fn py_str(value: &Canon) -> String {
    str_in(value, false)
}

/// `py_str` of a value whose strings may be held.
pub(super) fn str_in(value: &Canon, is_held: bool) -> String {
    match value {
        Canon::Str(text) => text.clone(),
        other => py_repr(other, is_held),
    }
}

fn py_repr(value: &Canon, is_held: bool) -> String {
    match value {
        Canon::Null => "None".to_owned(),
        Canon::Bool(true) => "True".to_owned(),
        Canon::Bool(false) => "False".to_owned(),
        Canon::Int(number) => number.to_string(),
        Canon::Float(number) => py::float_repr(*number),
        Canon::Str(text) if is_held => held::repr(text),
        Canon::Str(text) => py::repr(text),
        Canon::List(list) => {
            let items: Vec<_> = list.iter().map(|item| py_repr(item, is_held)).collect();
            format!("[{}]", items.join(", "))
        }
        Canon::Map(map) => {
            let items: Vec<_> = map
                .iter()
                .map(|(key, item)| format!("{}: {}", py_repr(key, is_held), py_repr(item, is_held)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
        _ => String::new(),
    }
}

/// `json.dumps(arguments, sort_keys=True)`, the text Python keys its cache by.
fn key_text(slugs: &[&str], family: &str, location: &str) -> String {
    let text = |value: &str| {
        let mut quoted = String::new();
        for c in Value::from(value).to_string().chars() {
            if c.is_ascii() {
                quoted.push(c);
            } else {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    quoted.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
        quoted
    };
    let list: Vec<String> = slugs.iter().map(|slug| text(slug)).collect();
    format!(
        "{{\"companySlugs\": [{}], \"jobFamilySlug\": {}, \"locationSlug\": {}}}",
        list.join(", "),
        text(family),
        text(location)
    )
}

/// One tool call. The token goes only in the `Authorization` header.
/// The reply, and true when its strings are held.
fn call(
    arguments: &Value,
    token: &str,
    allowed: Option<&[String]>,
    terms: &[String],
) -> Result<(Canon, bool), String> {
    http::check_host(ENDPOINT, allowed).map_err(|error| error.message)?;
    let transport = Transport::from_env();
    let text = if let Transport::Recorded(root) = &transport {
        let path = http::fixture_path(root, &format!("{ENDPOINT}{TOOL}"), ".sse")
            .map_err(|error| error.message)?;
        std::fs::read_to_string(path).map_err(|_| format!("no fixture for levels.fyi {TOOL}"))?
    } else {
        let body = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": TOOL, "arguments": arguments},
        });
        let headers = [
            ("Accept", "application/json, text/event-stream".to_owned()),
            (
                "User-Agent",
                "careerbrew/0.2 (personal job search)".to_owned(),
            ),
            ("Authorization", format!("Bearer {token}")),
        ];
        // The host rule was checked above; a test server is on this machine.
        let (server, timeout) = server_from(std::env::var("CAREERBREW_LEVELS_URL").ok());
        let local = (server != ENDPOINT).then(|| vec!["127.0.0.1".to_owned()]);
        let bytes = transport
            .within(timeout)
            .post_stream_as_urllib(
                &server,
                &headers,
                &body.to_string(),
                local.as_deref().or(allowed),
            )
            .map_err(refused)?;
        String::from_utf8_lossy(&bytes).into_owned()
    };
    parse(&text, terms).map(|(value, held)| (to_canon(&value), held))
}

fn refused(error: SourceError) -> String {
    match (error.http_error_status(), error.class) {
        (Some(401), _) => "levels.fyi did not accept the sign-in token (it lasts one hour); sign in again and update the token".into(),
        (Some(429), _) => "levels.fyi rate limit reached (20 calls a minute without a sign-in); try again in a minute".into(),
        (Some(code), _) => format!("levels.fyi answered HTTP {code}"),
        (None, "TimeoutError") => format!("levels.fyi did not answer in {} s", TIMEOUT.as_secs()),
        // A refused redirect says why itself.
        (None, "ConnectorError") => error.message,
        // The transport names the cause as `urllib` does.
        (None, "URLError") => format!("levels.fyi is unreachable ({})", error.message),
        (None, class) => format!("levels.fyi is unreachable ({class})"),
    }
}

/// The tool's JSON result from an event stream or a plain JSON-RPC reply.
fn parse(text: &str, terms: &[String]) -> Result<(Value, bool), String> {
    let cut = |_| "levels.fyi sent a reply that was cut short or is not JSON".to_owned();
    let messages: Vec<(Value, bool)> = if text.trim().starts_with('{') {
        vec![held::json(text.trim()).map_err(cut)?]
    } else {
        text.lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(|data| held::json(data.trim()).map_err(cut))
            .collect::<Result<_, _>>()?
    };
    let (reply, is_held) = messages
        .iter()
        .find(|(m, _)| m.get("result").is_some() || m.get("error").is_some())
        .ok_or("levels.fyi sent no JSON-RPC reply")?;
    let clip = |text: &str| careerbrew_policy::outputs::cut(text, 200, terms);
    if let Some(error) = reply.get("error") {
        let why = error
            .get("message")
            .unwrap_or(error)
            .as_str()
            .unwrap_or("unknown error");
        let why = if *is_held {
            held::raw(why)
        } else {
            why.to_owned()
        };
        return Err(format!("levels.fyi refused the call: {}", clip(&why)));
    }
    let empty = serde_json::Map::new();
    let result = match &reply["result"] {
        Value::Object(result) => result,
        other if !truthy(&to_canon(other)) => &empty,
        _ => return Err("levels.fyi sent a result that is not an object".into()),
    };
    let content = match result.get("content") {
        None | Some(Value::Null) => &[][..],
        Some(Value::Array(content)) => content,
        Some(_) => return Err("levels.fyi sent content that is not a list".into()),
    };
    let body = content
        .iter()
        .find(|part| part["type"] == "text")
        .and_then(|part| part["text"].as_str())
        .unwrap_or("");
    // The text of a held reply is read again, as JSON of its own.
    let body = if *is_held {
        held::raw(body)
    } else {
        body.to_owned()
    };
    let body = body.as_str();
    if result
        .get("isError")
        .is_some_and(|flag| truthy(&to_canon(flag)))
    {
        return Err(format!("levels.fyi tool error: {}", clip(body)));
    }
    match result.get("structuredContent") {
        Some(structured) if body.is_empty() => Ok((structured.clone(), *is_held)),
        _ => held::json(body).map_err(|_| "levels.fyi sent a reply that is not JSON".into()),
    }
}

fn field<'a>(value: &'a Canon, name: &str) -> Option<&'a Canon> {
    match value {
        Canon::Map(pairs) => pairs
            .iter()
            .find(|(key, _)| matches!(key, Canon::Str(k) if k == name))
            .map(|(_, v)| v),
        _ => None,
    }
}

/// `str(value)`, and "" for a key that is not there.
fn plain(value: Option<&Canon>, is_held: bool) -> String {
    value.map_or_else(String::new, |value| str_in(value, is_held))
}

/// `str(value or "")`.
fn plain_or_empty(value: Option<&Canon>, is_held: bool) -> String {
    plain(value.filter(|value| truthy(value)), is_held)
}

/// Merge one reply into `jobs/pay-bands.json` (`levels.save_bands`): each band
/// under its slug and under the slug of the company's plain name.
fn save(
    vault: &Context,
    ctx: &Ctx,
    (reply, held_reply): &(Canon, bool),
    location: &str,
    family: &str,
    names: &[(String, &str)],
) -> Result<(), &'static str> {
    let Some(Canon::List(companies)) = field(reply, "companies") else {
        return Ok(());
    };
    let path = bands_path(ctx);
    // Serialize the merge across processes, including the read before replacement.
    let _lock = careerbrew_vault::lock::acquire_parent(&path).map_err(|_| NOT_SAVED)?;
    let (saved, held_file) = read_bands(vault, ctx, &[])
        .and_then(Result::ok)
        .ok_or(NOT_SAVED)?;
    // With a lone surrogate on one side, both sides are held.
    let is_held = *held_reply || held_file;
    let mut saved = if is_held && !held_file {
        held::encode_value(&saved)
    } else {
        saved
    };
    let companies: Vec<Canon> = if is_held && !held_reply {
        companies.iter().map(held::encode_value).collect()
    } else {
        companies.clone()
    };
    let keep = |raw: &str| {
        if is_held {
            held::encode(raw)
        } else {
            raw.to_owned()
        }
    };
    let text = |name: &str, value: &str| (Canon::Str(name.into()), Canon::Str(value.into()));
    for company in &companies {
        let Some(Canon::List(rows)) = field(company, "levels") else {
            continue;
        };
        let levels: Vec<Canon> = rows
            .iter()
            .filter_map(|row| {
                let median = field(row, "medianTotalCompensation")
                    .filter(|v| matches!(v, Canon::Int(_) | Canon::Float(_)))?;
                Some(Canon::Map(vec![
                    text("level", &plain(field(row, "level"), is_held)),
                    text(
                        "name",
                        &plain_or_empty(field(row, "secondaryLevelName"), is_held),
                    ),
                    (Canon::Str("median".into()), median.clone()),
                ]))
            })
            .collect();
        if levels.is_empty() {
            continue;
        }
        let slug = plain(field(company, "companySlug"), is_held);
        let name = match names.iter().find(|(have, _)| keep(have) == slug) {
            Some((_, name)) => (*name).to_owned(),
            None if is_held => held::decoded(&slug),
            None => slug.clone(),
        };
        let band = Canon::Map(vec![
            text("location", &keep(location)),
            text("family", &keep(family)),
            (Canon::Str("levels".into()), Canon::List(levels)),
        ]);
        // Python cannot set a key on a list or a text.
        let Canon::Map(bands) = &mut saved else {
            return Err(BANDS_NOT_A_MAP);
        };
        for key in BTreeSet::from([slug.clone(), keep(&slug_of(&name))]) {
            let key = Canon::Str(key);
            match bands.iter_mut().find(|(have, _)| *have == key) {
                Some(row) => row.1 = band.clone(),
                None => bands.push((key, band.clone())),
            }
        }
    }
    let mut json = json_write(&saved).map_err(|_| NOT_SAVED)?;
    if is_held {
        json = held::written(&json);
    }
    vault
        .store()
        .write_text_if_changed(&path, &json)
        .map_err(|_| NOT_SAVED)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_that_is_too_slow_is_named() {
        let slow = SourceError::new("TimeoutError", "timed out");
        assert_eq!(refused(slow), "levels.fyi did not answer in 30 s");
    }

    #[test]
    fn only_this_machine_may_stand_in_for_the_server() {
        let named = |url: &str| server_from(Some(url.to_owned())).0;
        assert_eq!(named("http://127.0.0.1:9/"), "http://127.0.0.1:9/");
        for url in [
            "http://localhost:9/",
            "https://example.com/",
            "http://127.0.0.1@example.com/",
            "http://127.0.0.1.example.com/",
        ] {
            assert_eq!(named(url), ENDPOINT, "{url}");
        }
        assert_eq!(
            server_from(None),
            (
                "https://mcp.levels.fyi/".to_owned(),
                Duration::from_secs(30)
            )
        );
    }
}
