//! `jobs levels <company>`: level pay from levels.fyi's official MCP server
//! (`jobs/levels.py`). What leaves the machine: a location slug, a job family
//! slug, company slugs, and the user's own sign-in token.

use std::collections::BTreeSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::rust16::out;
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_career::py;
use careerbrew_setup::value::to_canon;
use careerbrew_sources::{
    http,
    transport::{secret, ProxyProblem, Transport},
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

const ENDPOINT: &str = "https://mcp.levels.fyi/";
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
fn server() -> String {
    server_from(std::env::var("CAREERBREW_LEVELS_URL").ok())
}

fn server_from(named: Option<String>) -> String {
    named
        .filter(|url| http::parse_url(url).is_ok_and(|parsed| parsed.host == "127.0.0.1"))
        .unwrap_or_else(|| ENDPOINT.to_owned())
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

/// `store.read_json(bands_path(), {}) or {}`, or the refusal to print. None
/// for a file that Python reads and this client cannot hold.
pub(super) fn read_bands(
    vault: &Context,
    ctx: &Ctx,
    terms: &[String],
) -> Option<Result<Canon, Outcome>> {
    Some(match read_saved(vault, &bands_path(ctx)) {
        Ok(Some(value)) if truthy(&value) => Ok(value),
        Ok(_) => Ok(Canon::Map(vec![])),
        Err(Saved::NotHeld) => Ok(match python_bands(vault, ctx)? {
            value if truthy(&value) => value,
            _ => Canon::Map(vec![]),
        }),
        Err(Saved::Broken) => Err(refusal(BANDS_BROKEN, terms)),
        Err(Saved::Unreadable) => Err(refusal(&named(true, "jobs/pay-bands.json"), terms)),
    })
}

/// A lone surrogate of a saved band file stands here as one private-use
/// character, from `STAND_IN` for U+D800.
const STAND_IN: u32 = 0x10F000;

/// A pay-band file with a lone surrogate, which Python reads and `json_read`
/// refuses, with each one as its stand-in. None for every other file, for one
/// that also has a character from U+E000 up (a real stand-in character, or one
/// that would sort differently), and for a surrogate inside a list or a map,
/// which Python prints with `repr`.
pub(super) fn python_bands(vault: &Context, ctx: &Ctx) -> Option<Canon> {
    let text = vault
        .store()
        .read_text(&bands_path(ctx), None, false)
        .ok()??;
    let bands = json_read(&held_text(&text)?).ok()?;
    (!in_a_list_or_map(&bands)).then_some(bands)
}

/// True when the JSON of `value` holds a stand-in.
fn holds_stand_in(value: &Canon) -> bool {
    json_write(value).is_ok_and(|json| json.contains("\\udbfc") || json.contains("\\udbfd"))
}

/// True when a field that the text answer prints is a list or a map that
/// holds a stand-in.
fn in_a_list_or_map(bands: &Canon) -> bool {
    let fields = |value: &Canon| match value {
        Canon::Map(fields) => fields.clone(),
        _ => vec![],
    };
    let nested =
        |value: &Canon| matches!(value, Canon::List(_) | Canon::Map(_)) && holds_stand_in(value);
    fields(bands).iter().any(|(_, row)| {
        fields(row).iter().any(|(name, value)| match value {
            Canon::List(levels) if matches!(name, Canon::Str(name) if name == "levels") => levels
                .iter()
                .any(|level| fields(level).iter().any(|(_, value)| nested(value))),
            _ => nested(value),
        })
    })
}

/// `text` with each lone surrogate escape as its stand-in. None when there is
/// none, or when the text also has a character from U+E000 up.
fn held_text(text: &str) -> Option<String> {
    let unit = |rest: &str| {
        let hex = rest.strip_prefix("\\u")?.get(..4)?;
        u32::from_str_radix(hex, 16).ok()
    };
    let mut held = String::with_capacity(text.len());
    let (mut quoted, mut stood_in, mut high) = (false, false, false);
    let mut rest = text;
    while let Some(next) = rest.chars().next() {
        let mut taken = next.len_utf8();
        high |= next >= '\u{e000}';
        if quoted && next == '\\' {
            let pair = matches!(unit(rest), Some(0xd800..=0xdbff))
                && matches!(rest.get(6..).and_then(unit), Some(0xdc00..=0xdfff));
            match unit(rest) {
                _ if pair => {
                    high = true;
                    taken = 12;
                    held.push_str(rest.get(..taken)?);
                }
                Some(lone @ 0xd800..=0xdfff) => {
                    stood_in = true;
                    taken = 6;
                    held.push(char::from_u32(STAND_IN + lone - 0xd800)?);
                }
                other => {
                    high |= other.is_some_and(|code| code >= 0xe000);
                    taken += rest.get(1..)?.chars().next()?.len_utf8();
                    held.push_str(rest.get(..taken)?);
                }
            }
        } else {
            quoted ^= next == '"';
            held.push(next);
        }
        rest = rest.get(taken..)?;
    }
    (stood_in && !high).then_some(held)
}

/// JSON written from held bands, with each stand-in back as Python's escape.
pub(super) fn with_surrogates(mut json: String) -> String {
    for lone in 0xd800..=0xdfff_u32 {
        let code = STAND_IN + lone - 0xd800 - 0x10000;
        let stand_in = format!(
            "\\u{:04x}\\u{:04x}",
            0xd800 + (code >> 10),
            0xdc00 + (code & 0x3ff)
        );
        if json.contains(&stand_in) {
            json = json.replace(&stand_in, &format!("\\u{lone:04x}"));
        }
    }
    json
}

/// The error Python's `print` raises for a line that holds a lone surrogate.
pub(super) fn print_error(line: &str) -> Option<String> {
    let lone = |c: char| {
        let code = u32::from(c).checked_sub(STAND_IN)?;
        (code < 0x800).then_some(code + 0xd800)
    };
    let (at, first) = line.chars().enumerate().find(|(_, c)| lone(*c).is_some())?;
    let run = line
        .chars()
        .skip(at)
        .take_while(|c| lone(*c).is_some())
        .count();
    let what = if run == 1 {
        format!("character '\\u{:04x}' in position {at}", lone(first)?)
    } else {
        format!("characters in position {at}-{}", at + run - 1)
    };
    Some(format!(
        "'utf-8' codec can't encode {what}: surrogates not allowed"
    ))
}

fn bands_path(ctx: &Ctx) -> std::path::PathBuf {
    ctx.root.join("jobs").join("pay-bands.json")
}

fn named(unreadable: bool, file: &str) -> String {
    let message = if unreadable { UNREADABLE } else { CACHE_BROKEN };
    format!("{message}\nfile: {file}")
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
    let entry = match read_saved(vault, path) {
        Ok(Some(entry)) => entry,
        Ok(None) => return Ok(true),
        Err(why) => return Err(named(!matches!(why, Saved::Broken), &file)),
    };
    let odd = || format!("{CACHE_ODD}\nfile: {file}");
    let at = match field(&entry, "at") {
        Some(Canon::Float(at)) => *at,
        Some(Canon::Int(at)) => at.to_string().parse().map_err(|_| odd())?,
        Some(Canon::Bool(at)) => f64::from(u8::from(*at)),
        _ => return Err(odd()),
    };
    // `time.time() - entry["at"] < ttl`: not-a-number is never fresh.
    if now - at < BANDS_TTL {
        return field(&entry, "value").map(|_| false).ok_or_else(odd);
    }
    Ok(true)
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
    let held = |path: &std::path::Path| !matches!(read_saved(&vault, path), Err(Saved::NotHeld));
    if !held(&bands_path(ctx)) && python_bands(&vault, ctx).is_none() {
        return None;
    }
    if cached {
        for batch in slugs.chunks(BATCH) {
            if !held(&helpers::cache_path(&ctx.root, &cache_key(batch)).ok()?) {
                return None;
            }
        }
    }
    // `secrets.resolve` comes first in `cmd_jobs_levels`.
    let token = match secret(reference) {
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
        match Transport::from_env().page_proxy_problem("mcp.levels.fyi:443") {
            None => {}
            Some(problem) => {
                let setting = match problem {
                    ProxyProblem::Stops(setting) => setting,
                    _ => "your proxy settings".to_owned(),
                };
                return refused_run(&super::unusable_proxy(&setting, "jobs levels"), terms);
            }
        }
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
            call(&arguments, &token, allowed.as_deref()).map_err(|message| {
                why = Some(message);
                StoreError::Codec("levels")
            })
        };
        let reply = if no_cache {
            ask()
        } else {
            let key = cache_key(batch);
            helpers::cached(&vault.store(), &key, Some(BANDS_TTL), now, &mut ask)
                .map(|(value, _)| value)
        };
        let saved = match reply {
            Ok(reply) => save(&vault, ctx, &reply, location, family, &names),
            Err(_) => Err(NOT_SAVED),
        };
        if let Err(message) = saved {
            return stop(why.as_deref().unwrap_or(message));
        }
    }
    Some(Ok(()))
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
    match value {
        Canon::Str(text) => text.clone(),
        other => py_repr(other),
    }
}

fn py_repr(value: &Canon) -> String {
    match value {
        Canon::Null => "None".to_owned(),
        Canon::Bool(true) => "True".to_owned(),
        Canon::Bool(false) => "False".to_owned(),
        Canon::Int(number) => number.to_string(),
        Canon::Float(number) => py::float_repr(*number),
        Canon::Str(text) => py::repr(text),
        Canon::List(list) => {
            let items: Vec<_> = list.iter().map(py_repr).collect();
            format!("[{}]", items.join(", "))
        }
        Canon::Map(map) => {
            let items: Vec<_> = map
                .iter()
                .map(|(key, item)| format!("{}: {}", py_repr(key), py_repr(item)))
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
fn call(arguments: &Value, token: &str, allowed: Option<&[String]>) -> Result<Canon, String> {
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
        let server = server();
        let local = (server != ENDPOINT).then(|| vec!["127.0.0.1".to_owned()]);
        let bytes = transport
            .within(TIMEOUT)
            .post_stream_as_urllib(
                &server,
                &headers,
                &body.to_string(),
                local.as_deref().or(allowed),
            )
            .map_err(refused)?;
        String::from_utf8_lossy(&bytes).into_owned()
    };
    parse(&text).map(|value| to_canon(&value))
}

fn refused(error: SourceError) -> String {
    match (error.status, error.class) {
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
fn parse(text: &str) -> Result<Value, String> {
    let cut = |_| "levels.fyi sent a reply that was cut short or is not JSON".to_owned();
    let messages: Vec<Value> = if text.trim().starts_with('{') {
        vec![serde_json::from_str(text.trim()).map_err(cut)?]
    } else {
        text.lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(|data| serde_json::from_str(data.trim()).map_err(cut))
            .collect::<Result<_, _>>()?
    };
    let reply = messages
        .iter()
        .find(|m| m.get("result").is_some() || m.get("error").is_some())
        .ok_or("levels.fyi sent no JSON-RPC reply")?;
    let clip = |text: &str| text.chars().take(200).collect::<String>();
    if let Some(error) = reply.get("error") {
        let why = error
            .get("message")
            .unwrap_or(error)
            .as_str()
            .unwrap_or("unknown error");
        return Err(format!("levels.fyi refused the call: {}", clip(why)));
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
    if result
        .get("isError")
        .is_some_and(|flag| truthy(&to_canon(flag)))
    {
        return Err(format!("levels.fyi tool error: {}", clip(body)));
    }
    match result.get("structuredContent") {
        Some(structured) if body.is_empty() => Ok(structured.clone()),
        _ => serde_json::from_str(body)
            .map_err(|_| "levels.fyi sent a reply that is not JSON".into()),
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
fn plain(value: Option<&Canon>) -> String {
    value.map_or_else(String::new, py_str)
}

/// `str(value or "")`.
fn plain_or_empty(value: Option<&Canon>) -> String {
    plain(value.filter(|value| truthy(value)))
}

/// Merge one reply into `jobs/pay-bands.json` (`levels.save_bands`): each band
/// under its slug and under the slug of the company's plain name.
fn save(
    vault: &Context,
    ctx: &Ctx,
    reply: &Canon,
    location: &str,
    family: &str,
    names: &[(String, &str)],
) -> Result<(), &'static str> {
    let Some(Canon::List(companies)) = field(reply, "companies") else {
        return Ok(());
    };
    let dir = ctx.root.join("jobs");
    std::fs::create_dir_all(&dir).map_err(|_| NOT_SAVED)?;
    let path = dir.join("pay-bands.json");
    let stood_in = python_bands(vault, ctx).is_some();
    let mut saved = read_bands(vault, ctx, &[])
        .and_then(Result::ok)
        .ok_or(NOT_SAVED)?;
    let text = |name: &str, value: &str| (Canon::Str(name.into()), Canon::Str(value.into()));
    for company in companies {
        let Some(Canon::List(rows)) = field(company, "levels") else {
            continue;
        };
        let levels: Vec<Canon> = rows
            .iter()
            .filter_map(|row| {
                let median = field(row, "medianTotalCompensation")
                    .filter(|v| matches!(v, Canon::Int(_) | Canon::Float(_)))?;
                Some(Canon::Map(vec![
                    text("level", &plain(field(row, "level"))),
                    text("name", &plain_or_empty(field(row, "secondaryLevelName"))),
                    (Canon::Str("median".into()), median.clone()),
                ]))
            })
            .collect();
        if levels.is_empty() {
            continue;
        }
        let slug = plain(field(company, "companySlug"));
        let name = names
            .iter()
            .find(|(have, _)| *have == slug)
            .map_or(slug.as_str(), |(_, name)| name);
        let band = Canon::Map(vec![
            text("location", location),
            text("family", family),
            (Canon::Str("levels".into()), Canon::List(levels)),
        ]);
        // Python cannot set a key on a list or a text.
        let Canon::Map(bands) = &mut saved else {
            return Err(BANDS_NOT_A_MAP);
        };
        for key in BTreeSet::from([slug.clone(), slug_of(name)]) {
            let key = Canon::Str(key);
            match bands.iter_mut().find(|(have, _)| *have == key) {
                Some(row) => row.1 = band.clone(),
                None => bands.push((key, band.clone())),
            }
        }
    }
    let mut json = json_write(&saved).map_err(|_| NOT_SAVED)?;
    // Only a file with lone surrogates holds stand-ins. A real character of
    // their range in the reply would be taken for one, so nothing is saved.
    if stood_in {
        if holds_stand_in(reply) {
            return Err(NOT_SAVED);
        }
        json = with_surrogates(json);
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
        let named = |url: &str| server_from(Some(url.to_owned()));
        assert_eq!(named("http://127.0.0.1:9/"), "http://127.0.0.1:9/");
        for url in [
            "http://localhost:9/",
            "https://example.com/",
            "http://127.0.0.1@example.com/",
            "http://127.0.0.1.example.com/",
        ] {
            assert_eq!(named(url), ENDPOINT, "{url}");
        }
        assert_eq!(server_from(None), ENDPOINT);
    }
}
