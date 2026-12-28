//! Claude/Codex transcript normalization into the feed component.

use crate::{emit, feed, field, now_utc, text, truthy, ComponentProvider, FeedError, Result};
use careerbrew_vault::canon::Canon;
use chrono::{DateTime, TimeDelta};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const COPY: &[&str] = &[
    "kind",
    "actor",
    "actor_id",
    "to_me",
    "url",
    "thread",
    "tags",
    "personal",
    "channel",
    "from",
    "status",
    "importance",
    "project",
];

pub fn tool_map(root: &Path) -> Result<Vec<(String, String)>> {
    let context = crate::context()?;
    let settings =
        context
            .store()
            .read_yaml(&root.join("settings.yaml"), Canon::Map(Vec::new()), true)?;
    let Canon::Map(settings) = settings else {
        return Ok(Vec::new());
    };
    let values = settings
        .iter()
        .find(|(key, _)| matches!(key, Canon::Str(key) if key == "feed_tool_sources"))
        .map(|(_, value)| value);
    // Python iterates a mapping as its keys.
    let values: Vec<&Canon> = match values {
        Some(Canon::List(values)) => values.iter().collect(),
        Some(Canon::Map(values)) => values.iter().map(|(key, _)| key).collect(),
        _ => Vec::new(),
    };
    values
        .into_iter()
        .map(|value| {
            let value = text(Some(&careerbrew_setup::value::from_canon(value)));
            value
                .split_once('=')
                .map(|(glob, source)| (glob.to_owned(), source.to_owned()))
                .ok_or_else(|| FeedError::value("feed_tool_sources entries use glob=source"))
        })
        .collect()
}

pub fn mapped_sources(pairs: &[(String, String)]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    pairs
        .iter()
        .map(|(_, source)| source.clone())
        .filter(|source| seen.insert(source.clone()))
        .collect()
}

fn source(tool: &str, pairs: &[(String, String)]) -> String {
    pairs
        .iter()
        .find(|(glob, _)| {
            glob::Pattern::new(glob)
                .map(|glob| glob.matches(tool))
                .unwrap_or(false)
        })
        .map(|(_, source)| source.clone())
        .unwrap_or_default()
}

/// The time `--since` cuts at, as Python's `store` reads it: empty for none.
pub fn since_cut(value: &str) -> Result<String> {
    if value.is_empty() {
        return Ok(String::new());
    }
    let terms = careerbrew_setup::redaction::terms_from_env().map_err(FeedError::value)?;
    since(value, &terms)
}

fn since(given: &str, terms: &[String]) -> Result<String> {
    let value = careerbrew_policy::text::strip(given);
    if let Some(capture) = Regex::new(r"^(\d+)([mhd])$")
        .expect("since regex")
        .captures(value)
    {
        let count = capture
            .get(1)
            .and_then(|value| value.as_str().parse::<i64>().ok())
            .unwrap_or_default();
        let delta = match capture.get(2).map(|value| value.as_str()) {
            Some("m") => TimeDelta::minutes(count),
            Some("h") => TimeDelta::hours(count),
            _ => TimeDelta::days(count),
        };
        return Ok((now_utc() - delta).format("%Y-%m-%dT%H:%M:%SZ").to_string());
    }
    feed::utc_with_terms(&json!(value), Some(terms)).map_err(|_| {
        // `{value!r}` of the first 40 characters, as given.
        let shown = careerbrew_policy::outputs::cut(given, 40, terms);
        FeedError::feed(format!(
            "--since {}: use an ISO time or a duration such as 30m, 2h, 1d",
            careerbrew_policy::approvals::py_repr(&shown)
        ))
    })
}

fn content_text(content: &Value) -> String {
    match content {
        Value::String(value) => value.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|block| matches!(text(field(block, "type")).as_str(), "text" | "input_text"))
            .map(|block| text(field(block, "text")))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The lines of `str.splitlines`; a `\r\n` only adds an empty one.
pub fn python_lines(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c| {
        matches!(
            c,
            '\n' | '\r' | '\u{0b}' | '\u{0c}' | '\u{1c}'
                ..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
        )
    })
}

fn parse(value: &str) -> Value {
    if let Ok(data) = serde_json::from_str(value) {
        return data;
    }
    Value::Array(
        python_lines(value)
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .collect(),
    )
}

fn unwrap(data: &Value) -> Value {
    if let Value::Array(blocks) = data {
        if !blocks.is_empty()
            && blocks.iter().all(|block| {
                block.is_object()
                    && matches!(text(field(block, "type")).as_str(), "text" | "input_text")
            })
        {
            return parse(&content_text(data));
        }
    }
    data.clone()
}

fn candidates(data: &Value) -> Vec<Value> {
    match unwrap(data) {
        Value::Array(items) => items.into_iter().filter(|item| item.is_object()).collect(),
        Value::Object(object) => {
            let lists = object
                .values()
                .filter_map(Value::as_array)
                .filter(|items| items.iter().any(|item| item.is_object()))
                .cloned()
                .collect::<Vec<_>>();
            if lists.is_empty() {
                vec![Value::Object(object)]
            } else {
                lists
                    .into_iter()
                    .flatten()
                    .filter(|item| item.is_object())
                    .collect()
            }
        }
        _ => Vec::new(),
    }
}

fn pick(object: &Value, key: &str) -> Value {
    let aliases: &[&str] = match key {
        "id" => &["id", "key", "uuid", "ts"],
        "at" => &[
            "at",
            "timestamp",
            "created_at",
            "createdAt",
            "created",
            "time",
            "date",
            "ts",
        ],
        _ => &["title", "subject", "summary", "name", "text"],
    };
    aliases
        .iter()
        .map(|alias| field(object, alias).cloned().unwrap_or(Value::Null))
        .find(|value| !value.is_null() && !text(Some(value)).is_empty())
        .unwrap_or(Value::Null)
}

fn at(value: &Value) -> Result<Value> {
    let seconds = match value {
        Value::Number(value) => value.as_f64(),
        Value::String(value) => value.parse::<f64>().ok(),
        _ => None,
    };
    if seconds.is_some_and(|seconds| seconds.is_infinite()) {
        return Err(FeedError::new("OverflowError", "timestamp out of range"));
    }
    Ok(
        match seconds
            .filter(|seconds| seconds.is_finite())
            .and_then(|seconds| DateTime::from_timestamp(seconds as i64, 0))
        {
            Some(value) => json!(value.format("%Y-%m-%dT%H:%M:%SZ").to_string()),
            None => value.clone(),
        },
    )
}

pub fn event(object: &Value, source: &str, terms: &[String]) -> Result<Option<Value>> {
    let ident = pick(object, "id");
    let timestamp = pick(object, "at");
    let title = pick(object, "title");
    if ident.is_null() || timestamp.is_null() || title.is_null() {
        return Ok(None);
    }
    let mut item = Map::new();
    for key in COPY {
        if let Some(value) = object.get(*key) {
            item.insert((*key).into(), value.clone());
        }
    }
    if item.get("actor").is_some() && !feed::ACTORS.contains(&text(item.get("actor")).as_str()) {
        item.remove("actor");
    }
    let body = field(object, "text")
        .filter(|value| value.is_string())
        .or_else(|| field(object, "body").filter(|value| value.is_string()))
        .cloned()
        .unwrap_or_else(|| json!(""));
    item.insert(
        "id".into(),
        json!(format!("{source}:{}", text(Some(&ident)))),
    );
    item.insert("source".into(), json!(source));
    item.insert("at".into(), at(&timestamp)?);
    // Ingest applies the title limit. Matching needs the original first line.
    let title = text(Some(&title));
    item.insert(
        "title".into(),
        json!(python_lines(&title).next().unwrap_or_default()),
    );
    item.insert("text".into(), body);
    item.insert("original".into(), object.clone());
    let item = Value::Object(item);
    Ok(feed::clean_with_terms(&item, "event", terms)
        .ok()
        .map(|_| item))
}

/// The line with each lone surrogate escape, such as a cut emoji, as U+FFFD.
/// Python reads one; `serde_json` refuses the whole line.
pub fn mend(line: &str) -> std::borrow::Cow<'_, str> {
    let code = |at: usize| {
        let escape = line.get(at..at + 6)?.strip_prefix("\\u")?;
        u16::from_str_radix(escape, 16).ok()
    };
    let mut lone = Vec::new();
    let mut at = 0;
    while let Some(found) = line.get(at..).and_then(|rest| rest.find('\\')) {
        at += found;
        match code(at) {
            Some(0xd800..=0xdbff) if matches!(code(at + 6), Some(0xdc00..=0xdfff)) => at += 12,
            Some(0xd800..=0xdfff) => {
                lone.push(at);
                at += 6;
            }
            _ => at += 2,
        }
    }
    if lone.is_empty() {
        return line.into();
    }
    let mut out = line.to_owned();
    for at in lone {
        out.replace_range(at..at + 6, "\\ufffd");
    }
    out.into()
}

/// The line with each bare `NaN` and `Infinity` as a number that
/// `serde_json` takes. Python reads them.
pub fn mend_numbers(line: &str) -> std::borrow::Cow<'_, str> {
    let mut out = String::new();
    let (mut at, mut kept, mut quoted) = (0, 0, false);
    let bytes = line.as_bytes();
    while at < bytes.len() {
        let rest = &bytes[at..];
        let word = [
            ("NaN", "5e-324"),
            ("-Infinity", "-1e999"),
            ("Infinity", "1e999"),
        ]
        .into_iter()
        .find(|(word, _)| !quoted && rest.starts_with(word.as_bytes()));
        if let Some((word, number)) = word {
            out.push_str(&line[kept..at]);
            out.push_str(number);
            at += word.len();
            kept = at;
            continue;
        }
        match bytes[at] {
            b'"' => quoted = !quoted,
            b'\\' if quoted => at += 1,
            _ => {}
        }
        at += 1;
    }
    if kept == 0 && out.is_empty() {
        return line.into();
    }
    out.push_str(&line[kept..]);
    out.into()
}

fn read_row(line: &str) -> Option<Value> {
    serde_json::from_str::<Value>(&mend_numbers(&mend(line)))
        .ok()
        .filter(|row| row.is_object())
}

fn blocks(row: &Value, kind: &str) -> Vec<Value> {
    field(row, "message")
        .and_then(|message| field(message, "content"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|block| text(field(block, "type")) == kind)
        .cloned()
        .collect()
}

/// Normalize one Codex response/event row to the Claude block shape.
pub fn normalized(row: &Value) -> Value {
    let payload = field(row, "payload").cloned().unwrap_or(Value::Null);
    if text(field(row, "type")) == "event_msg"
        && text(field(&payload, "type")) == "mcp_tool_call_end"
    {
        let invocation = field(&payload, "invocation")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let result = field(&payload, "result")
            .cloned()
            .unwrap_or_else(|| json!({}));
        let value = field(&result, "Ok").cloned().unwrap_or_else(|| json!({}));
        let error = field(&result, "Err").is_some() || truthy(field(&value, "isError"));
        let mut content = field(&value, "content")
            .cloned()
            .unwrap_or_else(|| json!([]));
        if content_text(&content).is_empty()
            && field(&value, "structuredContent").is_some_and(Value::is_object)
        {
            content = json!(serde_json::to_string(
                field(&value, "structuredContent").unwrap_or(&Value::Null)
            )
            .unwrap_or_default());
        }
        return json!({"timestamp": field(row, "timestamp").cloned().unwrap_or(Value::Null), "message": {"content": [
            {"type": "tool_use", "id": field(&payload, "call_id").cloned().unwrap_or(Value::Null), "name": format!("mcp__{}__{}", text(field(&invocation, "server")), text(field(&invocation, "tool")))},
            {"type": "tool_result", "tool_use_id": field(&payload, "call_id").cloned().unwrap_or(Value::Null), "content": content, "is_error": error},
        ]}});
    }
    if text(field(row, "type")) != "response_item" || !payload.is_object() {
        return row.clone();
    }
    let kind = text(field(&payload, "type"));
    let block = if kind == "function_call" {
        let mut name = text(field(&payload, "name"));
        let namespace = text(field(&payload, "namespace"))
            .trim_end_matches('_')
            .to_owned();
        if namespace.starts_with("mcp__") && !name.starts_with("mcp__") {
            name = format!("{namespace}__{name}");
        }
        json!({"type": "tool_use", "id": field(&payload, "call_id").cloned().unwrap_or(Value::Null), "name": name})
    } else if kind == "function_call_output" {
        let output = field(&payload, "output")
            .cloned()
            .unwrap_or_else(|| json!(""));
        let output = if output.is_object() {
            json!(serde_json::to_string(&output).unwrap_or_default())
        } else {
            output
        };
        json!({"type": "tool_result", "tool_use_id": field(&payload, "call_id").cloned().unwrap_or(Value::Null), "content": output, "is_error": truthy(field(&payload, "is_error"))})
    } else {
        return row.clone();
    };
    json!({"timestamp": field(row, "timestamp").cloned().unwrap_or(Value::Null), "message": {"content": [block]}})
}

fn stamp(row: &Value) -> String {
    feed::utc_with_terms(field(row, "timestamp").unwrap_or(&Value::Null), Some(&[]))
        .unwrap_or_default()
}

fn expand(path: &Path) -> PathBuf {
    let value = path.to_string_lossy();
    if value == "~" || value.starts_with("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(value.trim_start_matches("~/"));
        }
    }
    path.to_path_buf()
}

/// The saved-output file a short reply points to: `Some(None)` when it is
/// outside the transcript's folder or is no file.
fn saved_output(value: &str, folder: &Path) -> Option<Option<PathBuf>> {
    // Python counts characters: `len(text) < 2000`.
    if value.chars().count() >= 2000 {
        return None;
    }
    let pointer = Regex::new(r#"(?i)saved to:?\s+([^\s<>\"'`]+)"#)
        .expect("pointer regex")
        .captures(value)?
        .get(1)?
        .as_str()
        .trim_end_matches(['.', ',', ';', ':', ')'])
        .to_owned();
    Some(
        folder
            .join(pointer)
            .canonicalize()
            .ok()
            .filter(|target| target.starts_with(folder) && target.is_file()),
    )
}

/// The texts `store` parses from the replies of mapped tools: each reply,
/// or the saved-output file it points to. A caller checks them before the
/// first write.
pub fn reply_texts(path: &Path, pairs: &[(String, String)]) -> Result<Vec<(usize, String)>> {
    let found = replies_by_source(path, pairs, "")?;
    Ok(found
        .into_iter()
        .map(|(line, _, text)| (line, text))
        .collect())
}

/// Whether every call id and copied event field has a type that Python saves
/// as this crate does (#2140). `str()` of a bool, a list, a map or a decimal
/// is other text there, and some truth tests differ.
pub fn plain_types(path: &Path, pairs: &[(String, String)]) -> Result<bool> {
    let content = String::from_utf8_lossy(&std::fs::read(expand(path))?).into_owned();
    for raw in python_lines(&content).filter_map(read_row) {
        let row = normalized(&raw);
        let ids = blocks(&row, "tool_use")
            .into_iter()
            .map(|block| field(&block, "id").cloned())
            .chain(
                blocks(&row, "tool_result")
                    .into_iter()
                    .map(|block| field(&block, "tool_use_id").cloned()),
            );
        for id in ids {
            if !matches!(&id, None | Some(Value::Null))
                && !matches!(&id, Some(Value::String(id)) if !id.is_empty())
            {
                return Ok(false);
            }
        }
    }
    for (_, source, text) in replies_by_source(path, pairs, "")? {
        let data = unwrap(&parse(&text));
        // A raw search reply goes through `feed.raw_events` instead.
        if feed::raw_events(&data, &source)?.is_none() && !candidates(&data).iter().all(plain_event)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

fn plain_event(object: &Value) -> bool {
    let (ident, at, title) = (
        pick(object, "id"),
        pick(object, "at"),
        pick(object, "title"),
    );
    // Python saves no event without all three.
    if ident.is_null() || at.is_null() || title.is_null() {
        return true;
    }
    let name = |value: &Value| value.is_string() || value.is_i64() || value.is_u64();
    let text_or_null = |value: &Value| value.is_string() || value.is_null();
    let time = match &at {
        Value::Number(number) => number.as_f64().is_some_and(|n| n >= 0.0),
        // `float()` also takes spaces and underscores. Past `time_t`,
        // `datetime.fromtimestamp` stops.
        Value::String(value) => {
            value.trim() == value
                && !value.contains('_')
                && value
                    .parse::<f64>()
                    .map_or(true, |n| (0.0..9.2e18).contains(&n))
        }
        _ => false,
    };
    name(&ident)
        && name(&title)
        && time
        && [
            "kind",
            "actor_id",
            "url",
            "thread",
            "channel",
            "from",
            "status",
            "importance",
        ]
        .iter()
        .all(|key| field(object, key).is_none_or(text_or_null))
        && ["to_me", "personal"]
            .iter()
            .all(|key| field(object, key).is_none_or(|value| value.is_boolean() || value.is_null()))
        && field(object, "tags").is_none_or(|tags| {
            tags.as_array()
                .is_some_and(|tags| tags.iter().all(Value::is_string))
        })
        && field(object, "project").is_none_or(|project| match project {
            Value::Object(map) => ["title", "name"]
                .iter()
                .all(|key| map.get(*key).is_none_or(text_or_null)),
            other => text_or_null(other),
        })
}

/// Whether `store` would keep at least one event of this transcript, so that
/// it reads the saved feed files. A reply with no items does not count.
pub fn keeps_an_item(path: &Path, pairs: &[(String, String)], cut: &str) -> Result<bool> {
    any_reply(path, pairs, cut, false)
}

/// Whether `store` calls `feed.ingest`, which reads the roster and
/// `feed_keep_days`: for an event, and for a quiet source too
/// (`items or quiet`, work/transcript.py).
pub fn calls_ingest(path: &Path, pairs: &[(String, String)], cut: &str) -> Result<bool> {
    any_reply(path, pairs, cut, true)
}

fn any_reply(path: &Path, pairs: &[(String, String)], cut: &str, quiet: bool) -> Result<bool> {
    for (_, source, text) in replies_by_source(path, pairs, cut)? {
        let data = unwrap(&parse(&text));
        let keeps = match feed::raw_events(&data, &source)? {
            Some((events, skipped, _)) => !events.is_empty() || (quiet && skipped == 0),
            None => candidates(&data)
                .iter()
                .any(|object| matches!(event(object, &source, &[]), Ok(Some(_)))),
        };
        if keeps {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Calls `each` with the line number, the source and the content of each
/// mapped reply that `store` reads: not an error, and not before `cut`.
fn mapped_replies(
    path: &Path,
    pairs: &[(String, String)],
    cut: &str,
    mut each: impl FnMut(usize, &str, &Value) -> Result<()>,
) -> Result<()> {
    let bytes = std::fs::read(expand(path))?;
    let mut tools = BTreeMap::new();
    for (number, line) in String::from_utf8_lossy(&bytes).split('\n').enumerate() {
        for piece in python_lines(line) {
            let Some(raw) = read_row(piece) else {
                continue;
            };
            let row = normalized(&raw);
            for block in blocks(&row, "tool_use") {
                let id = text(field(&block, "id"));
                let source = source(&text(field(&block, "name")), pairs);
                if !source.is_empty() && !id.is_empty() {
                    tools.insert(id, source);
                }
            }
            for block in blocks(&row, "tool_result") {
                let Some(source) = tools.get(&text(field(&block, "tool_use_id"))) else {
                    continue;
                };
                if (!cut.is_empty() && stamp(&row).as_str() < cut)
                    || truthy(field(&block, "is_error"))
                {
                    continue;
                }
                let content = field(&block, "content").unwrap_or(&Value::Null);
                each(number + 1, source, content)?;
            }
        }
    }
    Ok(())
}

/// The first line with a mapped reply that has a list or mapping as the type
/// of a block: `_text` stops there.
pub fn unhashable_reply(
    path: &Path,
    pairs: &[(String, String)],
    cut: &str,
) -> Result<Option<usize>> {
    let mut found = None;
    mapped_replies(path, pairs, cut, |line, _, content| {
        let odd = content.as_array().into_iter().flatten().any(|block| {
            field(block, "type").is_some_and(|kind| kind.is_array() || kind.is_object())
        });
        if odd && found.is_none() {
            found = Some(line);
        }
        Ok(())
    })?;
    Ok(found)
}

fn replies_by_source(
    path: &Path,
    pairs: &[(String, String)],
    cut: &str,
) -> Result<Vec<(usize, String, String)>> {
    let path = expand(path);
    let folder = path.canonicalize()?.parent().unwrap_or(&path).to_path_buf();
    let mut texts = Vec::new();
    mapped_replies(&path, pairs, cut, |line, source, content| {
        let value = content_text(content);
        let value = match saved_output(&value, &folder) {
            Some(Some(target)) => String::from_utf8_lossy(&std::fs::read(target)?).into_owned(),
            // Python skips a reply whose saved file it refuses.
            Some(None) => return Ok(()),
            None => value,
        };
        texts.push((line, source.to_owned(), value));
        Ok(())
    })?;
    Ok(texts)
}

pub fn store(
    root: &Path,
    path: &Path,
    since_value: &str,
    components: &dyn ComponentProvider,
) -> Result<Value> {
    let pairs = tool_map(root)?;
    if pairs.is_empty() {
        return Err(FeedError::feed("no tool map (fix: careerbrew config set feed_tool_sources 'mcp__chat__*=chat, mcp__tickets__*=tickets')"));
    }
    let path = expand(path);
    if !path.is_file() {
        return Err(FeedError::feed(
            "the transcript file does not exist (fix: pass the session's .jsonl file)",
        ));
    }
    let folder = path.canonicalize()?.parent().unwrap_or(&path).to_path_buf();
    let terms = careerbrew_setup::redaction::terms_for_print(root).map_err(FeedError::value)?;
    let cut = if since_value.is_empty() {
        String::new()
    } else {
        since(since_value, &terms)?
    };
    let sources = mapped_sources(&pairs);
    let mut replies = sources
        .iter()
        .map(|source| (source.clone(), 0usize))
        .collect::<BTreeMap<_, _>>();
    let mut stored = replies.clone();
    let mut followed = 0usize;
    let mut refused = 0usize;
    let mut tools = BTreeMap::<String, String>::new();
    let mut items = BTreeMap::<String, Value>::new();
    let mut quiet = BTreeSet::new();
    let mut errors = 0usize;
    let mut skipped = 0usize;
    let mut failed_sources = BTreeSet::new();
    let mut recognized = false;
    let bytes = std::fs::read(&path)?;
    for line in python_lines(&String::from_utf8_lossy(&bytes)) {
        let Some(raw) = read_row(line) else {
            continue;
        };
        recognized |= field(&raw, "message").is_some_and(Value::is_object)
            || ["response_item", "session_meta", "event_msg", "turn_context"]
                .contains(&text(field(&raw, "type")).as_str());
        let row = normalized(&raw);
        for block in blocks(&row, "tool_use") {
            let source = source(&text(field(&block, "name")), &pairs);
            let id = text(field(&block, "id"));
            if !source.is_empty() && !id.is_empty() {
                tools.insert(id, source);
            }
        }
        for block in blocks(&row, "tool_result") {
            let source = tools
                .get(&text(field(&block, "tool_use_id")))
                .cloned()
                .unwrap_or_default();
            if source.is_empty() || (!cut.is_empty() && stamp(&row) < cut) {
                continue;
            }
            *replies.entry(source.clone()).or_default() += 1;
            if truthy(field(&block, "is_error")) {
                errors += 1;
                failed_sources.insert(source);
                continue;
            }
            let mut value = content_text(field(&block, "content").unwrap_or(&Value::Null));
            if let Some(target) = saved_output(&value, &folder) {
                if let Some(target) = target {
                    followed += 1;
                    value = String::from_utf8_lossy(&std::fs::read(target)?).into_owned();
                } else {
                    refused += 1;
                    failed_sources.insert(source);
                    continue;
                }
            }
            let data = unwrap(&parse(&value));
            if let Some((events, count, _)) = feed::raw_events(&data, &source)? {
                skipped += count;
                for event in events {
                    items.insert(text(field(&event, "id")), event);
                }
                if count == 0
                    && ["messages", "tickets", "events"].iter().any(|key| {
                        field(&data, key)
                            .and_then(Value::as_array)
                            .is_some_and(Vec::is_empty)
                    })
                {
                    quiet.insert(source);
                }
                continue;
            }
            for object in candidates(&data) {
                if let Some(event) = event(&object, &source, &terms)? {
                    items.insert(text(field(&event, "id")), event);
                } else {
                    skipped += 1;
                }
            }
        }
    }
    if !recognized {
        return Err(FeedError::feed(
            "unsupported transcript format (use Claude/native JSONL, or careerbrew work feed add)",
        ));
    }
    let values = items.values().cloned().collect::<Vec<_>>();
    let result = if !values.is_empty() || !quiet.is_empty() {
        feed::ingest_with_terms(
            root,
            &values,
            "user",
            "transcript",
            &quiet.iter().cloned().collect::<Vec<_>>(),
            components,
            &terms,
        )?
    } else {
        json!({"new": 0, "updated": 0})
    };
    for event in items.values() {
        *stored.entry(text(field(event, "source"))).or_default() += 1;
    }
    let gaps = sources
        .iter()
        .filter(|source| {
            stored.get(*source).copied().unwrap_or_default() == 0 && !quiet.contains(*source)
        })
        .cloned()
        .collect::<Vec<_>>();
    for source in failed_sources.into_iter().chain(
        gaps.iter()
            .filter(|source| replies.get(*source).copied().unwrap_or_default() > 0)
            .cloned(),
    ) {
        feed::note_failure(root, &source)?;
    }
    let new = result["new"].as_i64().unwrap_or_default();
    let updated = result["updated"].as_i64().unwrap_or_default();
    emit(
        root,
        "work.feed.transcript",
        vec![
            (
                "status",
                Canon::Str(if gaps.is_empty() {
                    "ok".into()
                } else {
                    "gap".into()
                }),
            ),
            ("new", Canon::Int(new.into())),
            ("updated", Canon::Int(updated.into())),
            ("skipped", Canon::Int(skipped.into())),
            ("errors", Canon::Int(errors.into())),
            ("gaps", Canon::Int(gaps.len().into())),
            ("story", Canon::Str("us-61".into())),
        ],
    )?;
    Ok(json!({
        "new": new, "updated": updated, "already": items.len() as i64 - new - updated,
        "skipped": skipped, "errors": errors, "replies": replies, "stored": stored,
        "pointers": {"followed": followed, "refused": refused}, "gaps": gaps,
    }))
}
