//! `jobs levels <company>`: level pay from levels.fyi's official MCP server
//! (`jobs/levels.py`). What leaves the machine: a location slug, a job family
//! slug, company slugs, and the user's own sign-in token.

use std::collections::BTreeSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::rust16::out;
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_setup::value::to_canon;
use careerbrew_sources::{
    http,
    transport::{secret, Transport},
    SourceError,
};
use careerbrew_vault::{atomic::StoreError, canon::Canon, helpers, transfer::Context};
use serde_json::{json, Value};

const ENDPOINT: &str = "https://mcp.levels.fyi/";
const TOOL: &str = "get-salaries-by-company-level";
/// levels.fyi allows 20 calls a minute; this keeps under it.
const MIN_GAP: Duration = Duration::from_millis(60_000 / 18);
const TIMEOUT: Duration = Duration::from_secs(30);
const BANDS_TTL: f64 = 7.0 * 24.0 * 3600.0;
/// `get-salaries-by-company-level` takes at most 5 companies.
const BATCH: usize = 5;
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
    std::env::var("CAREERBREW_LEVELS_URL")
        .ok()
        .filter(|url| http::parse_url(url).is_ok_and(|parsed| parsed.host == "127.0.0.1"))
        .unwrap_or_else(|| ENDPOINT.to_owned())
}

/// Fetch and save the bands of the named companies. `Some(Err)` is the answer
/// to print; `None` leaves the command to Python.
pub(super) fn fetch(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Result<(), Outcome>> {
    let stop = |message: &str| Some(Err(out(super::say_text(message, terms), 1)));
    let Ok(token) = secret(args.text("token")?) else {
        return stop(NEEDS_TOKEN);
    };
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
            let key = [
                Canon::Str("levels".into()),
                Canon::Str(TOOL.into()),
                Canon::Str(key_text(batch, family, location)),
            ];
            let now = || {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0.0, |since| since.as_secs_f64())
            };
            helpers::cached(&vault.store(), &key, Some(BANDS_TTL), now, &mut ask)
                .map(|(value, _)| value)
        };
        match reply {
            Ok(reply) => save(&vault, ctx, &reply, location, family, &names)?,
            // A damaged cache has no message of ours: Python reads it.
            Err(_) => return stop(&why?),
        }
    }
    Some(Ok(()))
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
            .post_stream(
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
    let result = match &reply["result"] {
        Value::Null => return Ok(json!({})),
        Value::Object(result) => result,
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
    if result.get("isError") == Some(&Value::Bool(true)) {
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

fn plain(value: Option<&Canon>) -> String {
    match value {
        Some(Canon::Str(text)) => text.clone(),
        Some(Canon::Int(number)) => number.to_string(),
        _ => String::new(),
    }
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
) -> Option<()> {
    let Some(Canon::List(companies)) = field(reply, "companies") else {
        return Some(());
    };
    let dir = ctx.root.join("jobs");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join("pay-bands.json");
    let saved = vault
        .store()
        .read_json(&path, Canon::Map(vec![]), false)
        .ok()?;
    let Canon::Map(mut bands) = saved else {
        return None;
    };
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
                    text("name", &plain(field(row, "secondaryLevelName"))),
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
        for key in BTreeSet::from([slug.clone(), slug_of(name)]) {
            let key = Canon::Str(key);
            match bands.iter_mut().find(|(have, _)| *have == key) {
                Some(row) => row.1 = band.clone(),
                None => bands.push((key, band.clone())),
            }
        }
    }
    vault
        .store()
        .write_json_if_changed(&path, &Canon::Map(bands))
        .ok()?;
    Some(())
}
