//! Live source configuration, one-lock cycles, verdicts and acquisition receipts.

use crate::{
    compact, emit, field, health, json_digest, listen, live_error, live_stamp, now_utc, read_json,
    read_jsonl, setting_i64, text, truthy, typed, write_json, write_jsonl, write_yaml, Result,
};
use careerbrew_feed::{feed, transcript, ComponentProvider, Declaration};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::json_yaml::json_packed_python;
use chrono::{DateTime, SecondsFormat, Utc};
use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::Digest;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const KINDS: &[&str] = &["chat", "tickets", "code", "mail", "calendar", "paging"];
pub const ADAPTERS: &[&str] = &["file", "connector"];
pub const VERDICTS: &[&str] = &[
    "answer", "done", "read", "skip", "evidence", "log", "personal",
];
pub const KEEP_CYCLES: usize = 200;
const SOURCE_KEYS: &[&str] = &[
    "name",
    "kind",
    "required",
    "adapter",
    "inbox",
    "connector",
    "pull",
    "max_age_minutes",
];

pub fn state_path(root: &Path) -> PathBuf {
    root.join("work/live/state.json")
}

pub fn cycles_path(root: &Path) -> PathBuf {
    root.join("work/live/cycles.jsonl")
}

pub fn config_path(root: &Path) -> PathBuf {
    root.join("work/live-sources.yaml")
}

pub fn check_source(value: &Value, where_: &str) -> Result<Value> {
    let Some(source) = value.as_object() else {
        return Err(live_error(format!(
            "{where_}: a source is a mapping with name, kind, and adapter"
        )));
    };
    if let Some(unknown) = source
        .keys()
        .find(|key| !SOURCE_KEYS.contains(&key.as_str()))
    {
        return Err(live_error(format!(
            "{where_}: unknown key {unknown} (allowed: {})",
            SOURCE_KEYS.join(", ")
        )));
    }
    let name = text(field(value, "name")).trim().to_owned();
    if !Regex::new(r"^[a-z0-9][a-z0-9._-]{0,39}$")
        .expect("source name")
        .is_match(&name)
    {
        return Err(live_error(format!(
            "{where_}: name {} must be a short lowercase name such as chat or tickets",
            careerbrew_policy::approvals::py_repr(&careerbrew_policy::outputs::cut(
                &name,
                40,
                &careerbrew_setup::redaction::terms_from_env().map_err(live_error)?
            ))
        )));
    }
    let kind = text(field(value, "kind"));
    if !KINDS.contains(&kind.as_str()) {
        return Err(live_error(format!(
            "{where_} ({name}): kind must be one of {}",
            KINDS.join(", ")
        )));
    }
    let adapter = field(value, "adapter");
    let adapter = if truthy(adapter) {
        text(adapter)
    } else {
        "file".into()
    };
    if !ADAPTERS.contains(&adapter.as_str()) {
        return Err(live_error(format!(
            "{where_} ({name}): adapter must be one of {}",
            ADAPTERS.join(", ")
        )));
    }
    if adapter == "file" && text(field(value, "inbox")).trim().is_empty() {
        return Err(live_error(format!("{where_} ({name}): a file adapter needs inbox: the file the agent saves the tool's reply to")));
    }
    if adapter == "connector" && text(field(value, "connector")).trim().is_empty() {
        return Err(live_error(format!("{where_} ({name}): a connector adapter needs connector: a kind such as slack (careerbrew connect <kind>)")));
    }
    // Python's `s.get("pull") or {}`: an empty value of any type is no pull.
    let pull = field(value, "pull")
        .filter(|pull| truthy(Some(pull)))
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !pull.is_object() {
        return Err(live_error(format!(
            "{where_} ({name}): pull is a mapping such as {{hosts: [...], channels: [...]}}"
        )));
    }
    let age = field(value, "max_age_minutes");
    if age.is_some()
        && age
            .and_then(Value::as_i64)
            .is_none_or(|age| !(1..=10080).contains(&age))
    {
        return Err(live_error(format!(
            "{where_} ({name}): max_age_minutes must be an integer from 1 to 10080"
        )));
    }
    let mut out = Map::new();
    if let Some(age) = age.and_then(Value::as_i64) {
        out.insert("max_age_minutes".into(), json!(age));
    }
    out.extend([
        ("name".into(), json!(name)),
        ("kind".into(), json!(kind)),
        ("required".into(), json!(truthy(field(value, "required")))),
        ("adapter".into(), json!(adapter)),
        ("inbox".into(), json!(text(field(value, "inbox")))),
        ("connector".into(), json!(text(field(value, "connector")))),
        ("pull".into(), pull),
    ]);
    Ok(Value::Object(out))
}

pub fn read_sources(data: &Value, where_: &str) -> Result<Vec<Value>> {
    let Some(rows) = field(data, "sources") else {
        return Ok(Vec::new());
    };
    let Some(rows) = rows.as_array() else {
        return Err(live_error(format!("{where_}: sources is a list")));
    };
    let mut out = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        out.push(check_source(
            row,
            &format!("{where_} source {}", index + 1),
        )?);
    }
    let names = out
        .iter()
        .map(|row| text(field(row, "name")))
        .collect::<BTreeSet<_>>();
    if names.len() != out.len() {
        let duplicate = out
            .iter()
            .map(|row| text(field(row, "name")))
            .find(|name| {
                out.iter()
                    .filter(|row| text(field(row, "name")) == *name)
                    .count()
                    > 1
            })
            .unwrap_or_default();
        return Err(live_error(format!(
            "{where_}: source {duplicate} is listed twice"
        )));
    }
    Ok(out)
}

fn yaml(path: &Path, where_: &str) -> Result<Value> {
    if !path.exists() {
        return Ok(json!({}));
    }
    let broken = || {
        live_error(format!(
            "{where_} is not YAML (fix: sources: [{{name, kind, adapter, ...}}])"
        ))
    };
    let mut config = crate::context()?
        .store()
        .read_yaml(path, Canon::Map(Vec::new()), true)
        .map_err(|_| broken())?;
    keep_non_finite_pulls(&mut config);
    Ok(careerbrew_setup::value::from_canon(&config))
}

/// `from_canon` turns `.nan` and `.inf` into null, which reads as no pull.
/// Python keeps the number, and a number is no mapping: keep it as one.
pub fn keep_non_finite_pulls(config: &mut Canon) {
    let named = |key: &Canon, name: &str| matches!(key, Canon::Str(text) if text == name);
    let Canon::Map(pairs) = config else { return };
    for (_, sources) in pairs.iter_mut().filter(|(key, _)| named(key, "sources")) {
        let Canon::List(sources) = sources else {
            continue;
        };
        for source in sources {
            let Canon::Map(fields) = source else { continue };
            for (_, pull) in fields.iter_mut().filter(|(key, _)| named(key, "pull")) {
                if matches!(pull, Canon::Float(number) if !number.is_finite()) {
                    *pull = Canon::Bool(true);
                }
            }
        }
    }
}

pub fn plugin_files(key: &str) -> Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    for plugin in careerbrew_setup::plugins::installed()? {
        if let Some(relative) = field(&plugin.manifest, "live")
            .and_then(|live| field(live, key))
            .and_then(Value::as_str)
        {
            out.push((
                text(field(&plugin.entry, "origin")),
                plugin.root.join(relative),
            ));
        }
    }
    Ok(out)
}

pub fn sources(root: &Path) -> Result<Vec<Value>> {
    let mut out = read_sources(
        &yaml(&config_path(root), "work/live-sources.yaml")?,
        "work/live-sources.yaml",
    )?
    .into_iter()
    .map(|mut row| {
        row["origin"] = json!("user");
        row
    })
    .collect::<Vec<_>>();
    let mut seen = out
        .iter()
        .map(|row| text(field(row, "name")))
        .collect::<BTreeSet<_>>();
    for (origin, path) in plugin_files("sources")? {
        for mut row in read_sources(
            &yaml(&path, &format!("{origin} live sources"))?,
            &format!("{origin} live sources"),
        )? {
            let name = text(field(&row, "name"));
            if seen.insert(name) {
                row["origin"] = json!(origin);
                out.push(row);
            }
        }
    }
    Ok(out)
}

pub fn roster(root: &Path) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for (_origin, path) in plugin_files("team")? {
        let data = yaml(&path, "plugin roster").unwrap_or_else(|_| json!({}));
        out.extend(
            field(&data, "team")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
                .into_iter()
                .map(|row| {
                    json!({
                        "name": text(field(&row, "name")),
                        "chat": text(field(&row, "chat")),
                        "email": text(field(&row, "email")),
                        "login": text(field(&row, "login")),
                    })
                }),
        );
    }
    let own = careerbrew_projects::team::load(root)?;
    out.extend(own);
    Ok(out)
}

pub fn save_sources(root: &Path, text_: &str) -> Result<Vec<Value>> {
    let data = careerbrew_vault::json_yaml::yaml_read(text_)
        .map(|value| careerbrew_setup::value::from_canon(&value))
        .map_err(|_| live_error("the source config is not YAML or JSON (fix: sources: [{name, kind, adapter, ...}])"))?;
    let rows = read_sources(&data, "the source config")?;
    if rows.is_empty() {
        return Err(live_error("the source config has no sources (fix: sources: [{name: chat, kind: chat, adapter: file, inbox: ...}])"));
    }
    write_yaml(
        root,
        "work/live-sources.yaml",
        &json!({"sources": rows.clone()}),
    )?;
    Ok(rows)
}

pub fn state(root: &Path) -> Result<Value> {
    state_with_record(root).map(|(state, _)| state)
}

fn state_with_record(root: &Path) -> Result<(Value, Canon)> {
    let record =
        crate::context()?
            .store()
            .read_json(&state_path(root), Canon::Map(Vec::new()), true)?;
    let mut state = careerbrew_setup::value::from_canon(&record);
    // Python's `or {}`: a stored `[]`, `null` or `0` is an empty state.
    if !truthy(Some(&state)) {
        state = json!({});
    }
    for (key, value) in [
        ("running", json!(false)),
        ("cursors", json!({})),
        ("seen", json!({})),
        ("cycles", json!(0)),
        ("followed", json!([])),
        ("attached", json!({})),
        ("validated", json!({})),
    ] {
        if state.get(key).is_none() {
            state[key] = value;
        }
    }
    Ok((state, record))
}

pub fn save_state(root: &Path, state: &Value) -> Result<()> {
    write_json(root, "work/live/state.json", state)
}

/// The lock of the on/off switch of the feed. Take it after [`CycleLock`].
fn switch_lock(root: &Path) -> Result<std::fs::File> {
    careerbrew_vault::lock::acquire_parent(&state_path(root))
        .map_err(|error| live_error(error.to_string()))
}

/// Saves the state a long run worked on. `start` and `stop` can run meanwhile,
/// so their keys are read again under their lock (#3142).
pub(crate) fn save_run_state(root: &Path, state: &mut Value) -> Result<()> {
    let _switch = switch_lock(root)?;
    let fresh = self::state(root)?;
    for key in ["running", "started_at", "stopped_at"] {
        if let Some(value) = fresh.get(key) {
            state[key] = value.clone();
        }
    }
    save_state(root, state)
}

pub use careerbrew_feed::feed::CycleLock;

pub fn start(root: &Path, text_: &str) -> Result<Value> {
    if !text_.is_empty() {
        save_sources(root, text_)?;
    }
    let sources = sources(root)?;
    if sources.is_empty() {
        return Err(live_error("no live sources (fix: careerbrew work live start --sources <file.yaml>, or install a plugin with live sources)"));
    }
    let switch = switch_lock(root)?;
    let mut state = state(root)?;
    state["running"] = json!(true);
    state["started_at"] = json!(live_stamp());
    save_state(root, &state)?;
    drop(switch);
    emit(
        root,
        "work.live.start",
        vec![
            ("status", Canon::Str("ok".into())),
            ("sources", Canon::Int(sources.len().into())),
            (
                "required",
                Canon::Int(
                    sources
                        .iter()
                        .filter(|row| truthy(field(row, "required")))
                        .count()
                        .into(),
                ),
            ),
        ],
    )?;
    let cursors = field(&state, "cursors")
        .cloned()
        .unwrap_or_else(|| json!({}));
    Ok(json!({"sources": sources.into_iter().map(|mut row| {
        let name = text(field(&row, "name"));
        row["since"] = json!(text(cursors.get(&name)));
        row
    }).collect::<Vec<_>>()}))
}

pub fn stop(root: &Path) -> Result<Value> {
    let switch = switch_lock(root)?;
    let mut state = state(root)?;
    let was = truthy(field(&state, "running"));
    state["running"] = json!(false);
    state["stopped_at"] = json!(live_stamp());
    save_state(root, &state)?;
    drop(switch);
    emit(
        root,
        "work.live.stop",
        vec![
            ("status", Canon::Str("ok".into())),
            ("was_running", Canon::Bool(was)),
        ],
    )?;
    Ok(json!({"was_running": was, "cycles": state["cycles"].clone()}))
}

pub fn identity(root: &Path, source: &Value) -> Result<String> {
    let mut bound = [source.clone()];
    let pulls = mark_odd_pulls(root, &mut bound)?;
    let [mut bound] = bound;
    bound["max_age_minutes"] = json!(source
        .get("max_age_minutes")
        .and_then(Value::as_i64)
        .unwrap_or_else(|| setting_i64(root, "live_source_max_age_minutes", 15).unwrap_or(15)));
    if text(field(&bound, "adapter")) == "file" {
        let inbox = text(field(&bound, "inbox"));
        let path = PathBuf::from(shellexpand(&inbox));
        bound["inbox"] = json!(crate::resolve(&path).unwrap_or(path).to_string_lossy());
    }
    spliced_digest(&bound, &pulls)
}

/// `json_digest` with each marked text put back as the JSON it stands for.
pub(crate) fn spliced_digest(value: &Value, pulls: &[(String, String)]) -> Result<String> {
    if pulls.is_empty() {
        return json_digest(value);
    }
    let fail = |_| crate::error("ValueError", "cannot bind synthetic identity");
    let mut text = json_packed_python(&careerbrew_setup::value::to_canon(value)).map_err(fail)?;
    for (mark, json) in pulls {
        let mark = json_packed_python(&Canon::Str(mark.clone())).map_err(fail)?;
        text = text.replace(&mark, json);
    }
    Ok(crate::digest(&text))
}

/// A serde value loses `.nan`, `.inf` and the kind of a key that is no text,
/// and Python's source identity holds them. Marks each such `pull` in `rows`
/// and gives the JSON of its YAML value for `spliced_digest`.
pub(crate) fn mark_odd_pulls(root: &Path, rows: &mut [Value]) -> Result<Vec<(String, String)>> {
    let mut files = vec![("user".to_owned(), config_path(root))];
    files.extend(plugin_files("sources")?);
    let mut pulls = Vec::new();
    for (origin, path) in files {
        if !path.exists() {
            continue;
        }
        let config = crate::context()?
            .store()
            .read_yaml(&path, Canon::Map(Vec::new()), true)
            .map_err(|_| live_error(format!("{origin} live sources are not YAML")))?;
        let Some(Canon::List(sources)) = canon_field(&config, "sources") else {
            continue;
        };
        for source in sources {
            let Some(pull) = canon_field(source, "pull").filter(|pull| odd(pull)) else {
                continue;
            };
            let name = canon_field(source, "name").map(careerbrew_setup::value::from_canon);
            let name = text(name.as_ref());
            let Some(json) = python_json(pull) else {
                continue;
            };
            for row in rows.iter_mut() {
                if text(field(row, "origin")) == origin && text(field(row, "name")) == name {
                    let mark = format!("\u{1}pull {}", pulls.len());
                    row["pull"] = json!(mark);
                    pulls.push((mark, json.clone()));
                }
            }
        }
    }
    Ok(pulls)
}

pub(crate) fn canon_field<'a>(value: &'a Canon, name: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = value else {
        return None;
    };
    pairs
        .iter()
        .find(|(key, _)| matches!(key, Canon::Str(text) if text == name))
        .map(|(_, value)| value)
}

fn odd(value: &Canon) -> bool {
    match value {
        Canon::Float(number) => !number.is_finite(),
        Canon::List(items) => items.iter().any(odd),
        Canon::Map(pairs) => pairs
            .iter()
            .any(|(key, value)| !matches!(key, Canon::Str(_)) || odd(value)),
        _ => false,
    }
}

/// `json.dumps(value, sort_keys=True, separators=(",", ":"))` of a YAML value.
/// None where Python stops: a date, or keys that it cannot compare or write.
pub fn python_json(value: &Canon) -> Option<String> {
    let scalar = |value: &Canon| json_packed_python(value).ok();
    Some(match value {
        Canon::Date(_) | Canon::DateTime(_) => return None,
        Canon::List(items) => {
            let items = items.iter().map(python_json).collect::<Option<Vec<_>>>()?;
            format!("[{}]", items.join(","))
        }
        Canon::Map(pairs) => {
            let number = |key: &Canon| match key {
                Canon::Bool(flag) => Some(f64::from(u8::from(*flag))),
                Canon::Int(n) => n.to_string().parse().ok(),
                Canon::Float(n) => Some(*n),
                _ => None,
            };
            let numbers = pairs.iter().all(|(key, _)| number(key).is_some());
            let texts = pairs.iter().all(|(key, _)| matches!(key, Canon::Str(_)));
            if !numbers && !texts && !matches!(&pairs[..], [(Canon::Null, _)]) {
                return None;
            }
            // A dict keeps the first of two equal keys and the last value.
            let mut items: Vec<(&Canon, &Canon)> = Vec::new();
            for (key, value) in pairs {
                let same = |old: &Canon| old == key || numbers && number(old) == number(key);
                match items.iter_mut().find(|(old, _)| same(old)) {
                    Some(item) => item.1 = value,
                    None => items.push((key, value)),
                }
            }
            python_sort(&mut items, |a, b| match (a.0, b.0) {
                (Canon::Str(a), Canon::Str(b)) => a < b,
                (Canon::Int(a), Canon::Int(b)) => a < b,
                (a, b) => number(a) < number(b),
            });
            let items = items
                .into_iter()
                .map(|(key, value)| {
                    let key = match key {
                        Canon::Str(_) => scalar(key)?,
                        _ => format!("\"{}\"", scalar(key)?),
                    };
                    Some(format!("{key}:{}", python_json(value)?))
                })
                .collect::<Option<Vec<_>>>()?;
            format!("{{{}}}", items.join(","))
        }
        other => scalar(other)?,
    })
}

/// CPython's `list.sort` for fewer than 64 items: the first run, then binary
/// insertion. A `.nan` key orders as it does there.
fn python_sort<T: Copy>(items: &mut [T], less: impl Fn(T, T) -> bool) {
    if items.len() < 2 {
        return;
    }
    let falling = less(items[1], items[0]);
    let mut run = 2;
    while run < items.len() && less(items[run], items[run - 1]) == falling {
        run += 1;
    }
    if falling {
        items[..run].reverse();
    }
    for i in run..items.len() {
        let pivot = items[i];
        let (mut low, mut high) = (0, i);
        while low < high {
            let middle = (low + high) / 2;
            if less(pivot, items[middle]) {
                high = middle;
            } else {
                low = middle + 1;
            }
        }
        items[low..=i].rotate_right(1);
    }
}

/// `Path.expanduser()` for `~` and `~name`. An unknown account stays as
/// written.
fn shellexpand(value: &str) -> String {
    std::env::var_os("HOME")
        .and_then(|home| careerbrew_vault::keyfile::expand_user(value, Path::new(&home)).ok())
        .map_or_else(
            || value.to_owned(),
            |path| path.to_string_lossy().into_owned(),
        )
}

/// Python's datetime.isoformat omits zero microseconds and prints six otherwise.
fn utc_iso(at: DateTime<Utc>) -> String {
    let precision = if at.timestamp_subsec_micros() == 0 {
        SecondsFormat::Secs
    } else {
        SecondsFormat::Micros
    };
    at.to_rfc3339_opts(precision, false)
}

fn observe_clock(state: &mut Value, at: DateTime<Utc>) -> bool {
    let previous = state
        .get("checked_at")
        .and_then(Value::as_str)
        .and_then(crate::parse_utc);
    if state.get("checked_at").is_some() && previous.is_none_or(|previous| at < previous) {
        return false;
    }
    state["checked_at"] = json!(utc_iso(at));
    true
}

#[allow(clippy::too_many_arguments)]
fn source_health(
    root: &Path,
    state: &mut Value,
    source: &Value,
    row: &mut Value,
    acquired: Option<f64>,
    at: DateTime<Utc>,
    accept: bool,
    clock_valid: bool,
) -> Result<()> {
    let limit = source
        .get("max_age_minutes")
        .and_then(Value::as_i64)
        .unwrap_or(setting_i64(root, "live_source_max_age_minutes", 15)?);
    if !(1..=10080).contains(&limit) {
        return Err(live_error(
            "live_source_max_age_minutes must be an integer from 1 to 10080",
        ));
    }
    row["health"] = json!("unknown");
    row["max_age_minutes"] = json!(limit);
    row["checked_at"] = json!(utc_iso(at));
    row["acquired_at"] = json!("");
    row["age_seconds"] = Value::Null;
    if !text(field(row, "error")).is_empty() {
        row["health"] = json!("error");
        return Ok(());
    }
    if text(field(source, "adapter")) == "file" && acquired.is_none() {
        row["health"] = json!("missing");
        return Ok(());
    }
    let acquisition = acquired
        .and_then(|seconds| {
            DateTime::from_timestamp_micros((seconds * 1_000_000.0).round_ties_even() as i64)
        })
        .unwrap_or(at);
    let age = (at - acquisition).as_seconds_f64();
    row["acquired_at"] = json!(utc_iso(acquisition));
    row["age_seconds"] = json!(age);
    if age < 0.0 || !clock_valid {
        return Ok(());
    }
    let name = text(field(source, "name"));
    let identity = identity(root, source)?;
    if accept && truthy(field(row, "stored")) {
        state["validated"][&name] = json!({"identity": identity, "fingerprint": field(row, "fingerprint").cloned().unwrap_or(Value::Null), "acquired_at": utc_iso(acquisition), "accepted_at": utc_iso(at)});
    }
    let receipt = field(&state["validated"], &name)
        .cloned()
        .unwrap_or_else(|| json!({}));
    if text(field(&receipt, "identity")) != identity
        // A connector row has no fingerprint: its saved `null` matches that.
        || field(&receipt, "fingerprint").unwrap_or(&Value::Null)
            != field(row, "fingerprint").unwrap_or(&Value::Null)
        || text(field(&receipt, "acquired_at")) != utc_iso(acquisition)
    {
        return Ok(());
    }
    row["health"] = json!(if age <= (limit * 60) as f64 {
        "healthy"
    } else {
        "stale"
    });
    Ok(())
}

fn reply_data(text_: &str) -> Result<Value> {
    let mut text_ = text_.to_owned();
    for _ in 0..8 {
        let data = match serde_json::from_str::<Value>(&text_) {
            Ok(data) => data,
            Err(_) => {
                let rows = text_.lines().filter(|line| !line.trim().is_empty()).map(serde_json::from_str::<Value>).collect::<std::result::Result<Vec<_>, _>>().map_err(|_| live_error("the inbox is not JSON (fix: save the tool's reply exactly as returned)"))?;
                if rows.is_empty() {
                    return Err(live_error(
                        "the inbox is empty (fix: save a supported quiet reply)",
                    ));
                }
                Value::Array(rows)
            }
        };
        if data.is_object()
            && (field(&data, "ok") == Some(&json!(false))
                || field(&data, "isError") == Some(&json!(true))
                || truthy(field(&data, "error")))
        {
            return Err(live_error(
                "the inbox reports a tool error (fix: pull the source successfully again)",
            ));
        }
        if let Some(blocks) = data.as_array().filter(|rows| {
            !rows.is_empty()
                && rows
                    .iter()
                    .all(|row| matches!(text(field(row, "type")).as_str(), "text" | "input_text"))
        }) {
            text_ = blocks
                .iter()
                .map(|row| text(field(row, "text")))
                .collect::<Vec<_>>()
                .join("\n");
            continue;
        }
        return Ok(data);
    }
    Err(live_error(
        "the inbox has too many nested text wrappers (fix: save the tool reply directly)",
    ))
}

fn candidates(data: &Value) -> Vec<Value> {
    match data {
        Value::Array(rows) => rows.iter().filter(|row| row.is_object()).cloned().collect(),
        Value::Object(object) => {
            let lists = object
                .values()
                .filter_map(Value::as_array)
                .filter(|rows| rows.iter().any(Value::is_object))
                .collect::<Vec<_>>();
            if lists.is_empty() {
                vec![data.clone()]
            } else {
                lists
                    .into_iter()
                    .flatten()
                    .filter(|value| value.is_object())
                    .cloned()
                    .collect()
            }
        }
        _ => Vec::new(),
    }
}

fn file_stamp(path: &Path) -> Result<Vec<u64>> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::metadata(path)?;
    Ok(vec![
        metadata.dev(),
        metadata.ino(),
        metadata.size(),
        (metadata.mtime() as u64) * 1_000_000_000 + metadata.mtime_nsec() as u64,
        (metadata.ctime() as u64) * 1_000_000_000 + metadata.ctime_nsec() as u64,
    ])
}

#[allow(clippy::type_complexity)]
fn read_inbox(
    terms: &[String],
    source: &Value,
    seen: Option<&str>,
) -> Result<(Option<Vec<Value>>, Option<String>, usize, Option<f64>)> {
    let path = PathBuf::from(shellexpand(&text(field(source, "inbox"))));
    if !path.is_file() {
        return Ok((None, None, 0, None));
    }
    let stamp = file_stamp(&path)?;
    let payload = std::fs::read(&path)?;
    if file_stamp(&path)? != stamp {
        return Err(live_error(
            "the inbox changed while reading (fix: finish saving the reply, then run the cycle)",
        ));
    }
    // Match json.dumps(stamp) so Python and Rust share acquisition receipts.
    let stamp_json = stamp
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let mut fingerprint_input = format!("[{stamp_json}]").into_bytes();
    fingerprint_input.extend(&payload);
    let fingerprint = format!("{:x}", sha2::Sha256::digest(&fingerprint_input));
    let data = reply_data(
        std::str::from_utf8(&payload).map_err(|_| live_error("the inbox is not UTF-8"))?,
    )?;
    let source_name = text(field(source, "name"));
    let raw = feed::raw_events(&data, &source_name)?;
    let (mut items, skipped) = if let Some((items, skipped, _)) =
        raw.filter(|(items, skipped, _)| !items.is_empty() || *skipped == 0)
    {
        (items, skipped)
    } else {
        let mut items = Vec::new();
        let mut skipped = 0;
        for object in candidates(&data) {
            if let Some(event) = transcript::event(&object, &source_name, terms)? {
                items.push(event);
            } else {
                skipped += 1;
            }
        }
        if items.is_empty() && data != json!([]) {
            return Err(live_error(
                "the inbox has no usable events (fix: save a supported quiet reply)",
            ));
        }
        (items, skipped)
    };
    let acquired = Some(stamp[3] as f64 / 1_000_000_000.0);
    if seen == Some(fingerprint.as_str()) {
        return Ok((None, Some(fingerprint), skipped, acquired));
    }
    Ok((
        Some(std::mem::take(&mut items)),
        Some(fingerprint),
        skipped,
        acquired,
    ))
}

fn read_connector(root: &Path, source: &Value, notes: &mut Vec<String>) -> Result<Vec<Value>> {
    let connector = text(field(source, "connector"));
    if !["slack", "pagerduty", "outlook"].contains(&connector.as_str()) {
        return Err(live_error(format!(
            "connector {connector} has no feed reader (feed readers: slack, pagerduty, outlook)"
        )));
    }
    let cfg = careerbrew_feed::sources::inventory(root)?
        .into_iter()
        .find(|row| text(field(row, "kind")) == connector)
        .ok_or_else(|| {
            live_error(format!(
                "connector {connector} is not connected (fix: careerbrew connect {connector})"
            ))
        })?;
    let transport = careerbrew_sources::transport::Transport::from_env()
        .within(std::time::Duration::from_secs(60));
    Ok(careerbrew_feed::sources::read(&transport, &cfg, notes)?
        .into_iter()
        .map(|mut row| {
            row["source"] = json!(text(field(source, "name")));
            row
        })
        .collect())
}

pub fn reaches_pm(row: &Value) -> bool {
    truthy(field(row, "evidence")) && !truthy(field(row, "personal"))
}

pub fn verdict(row: &Value, open_ids: &BTreeSet<String>) -> String {
    if truthy(field(row, "personal")) {
        return "personal".into();
    }
    match text(field(row, "triage")).as_str() {
        "act" => {
            if open_ids.contains(&text(field(row, "id"))) {
                "answer".into()
            } else {
                "done".into()
            }
        }
        "fyi" => "read".into(),
        "noise" => "skip".into(),
        _ => {
            if reaches_pm(row) {
                "evidence".into()
            } else {
                "log".into()
            }
        }
    }
}

const PULL_AGAIN: &str = " again, then run: careerbrew work live cycle";

fn actions(
    not_stored: &[String],
    counts: &Value,
    research: usize,
    followups: &[Value],
) -> Vec<String> {
    let mut out = not_stored
        .iter()
        .map(|source| format!("pull {source}{PULL_AGAIN}"))
        .collect::<Vec<_>>();
    let acts = followups
        .iter()
        .flat_map(|row| {
            row["actions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|value| text(Some(value)))
        })
        .collect::<Vec<_>>();
    let replies = acts
        .iter()
        .filter(|action| action.starts_with("reply draft saved"))
        .count();
    let reviews = acts
        .iter()
        .filter(|action| action.starts_with("review notes drafted"))
        .count();
    if replies > 0 || reviews > 0 {
        out.push(format!("{replies} reply draft(s) and {reviews} review note(s) saved, never sent: read each in your terminal (careerbrew draft show <target>), rewrite it (careerbrew draft replace <target> --file <file>), then send it yourself"));
    }
    let opened = acts
        .iter()
        .filter(|action| action.starts_with("review session opened"))
        .count();
    let queued = acts
        .iter()
        .any(|action| action.starts_with(&format!("review session opened: {}", listen::QUEUE_KEY)));
    if queued {
        out.push("1 review session for every review that waits: start one fresh reviewer for the list of `careerbrew work review-ask waiting` (skill live-feed, Review sessions); it writes each review to a file and saves a draft, and must never post or send".into());
    } else if opened > 0 {
        out.push(format!("{opened} new review session(s): start a fresh reviewer for each (skill live-feed, Review sessions); it writes the review to a file and saves a reply draft, and must never post or send"));
    }
    if counts["answer"].as_i64().unwrap_or_default() > 0 {
        out.push(format!(
            "answer {} open ask(s): careerbrew work feed show --open --show (to your terminal)",
            counts["answer"].as_i64().unwrap_or_default()
        ));
    }
    if research > 0 {
        out.push(format!(
            "research {research} link(s): careerbrew work feed links --pending"
        ));
    }
    if counts["evidence"].as_i64().unwrap_or_default() > 0 {
        out.push(format!("{} item(s) reach the PM draft: careerbrew day send --via email (review before you send)", counts["evidence"].as_i64().unwrap_or_default()));
    }
    out
}

pub struct Provider;

impl ComponentProvider for Provider {
    fn declaration(&self, root: &Path) -> Result<Declaration> {
        let (_sources, required, identity) = health::declared(root)?;
        Ok(Declaration { required, identity })
    }

    fn complete(&self, root: &Path, required: &[String], batch: &Value) -> Result<()> {
        health::complete(root, required, batch)
    }

    fn required_gaps(&self, root: &Path) -> Result<Vec<String>> {
        let snapshot = health::snapshot(root)?;
        Ok(snapshot["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|row| truthy(field(row, "required")) && text(field(row, "health")) != "healthy")
            .map(|row| text(field(row, "name")))
            .collect())
    }

    fn track_fresh(&self, _fresh: &[(Value, String)]) -> Result<()> {
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
pub fn mark_cycle(
    root: &Path,
    state: &mut Value,
    sources: &[Value],
    results: &BTreeMap<String, Value>,
    verdicts: &BTreeMap<String, String>,
    research: usize,
    followups: &[Value],
    goal_updates: &[Value],
    clock_valid: bool,
) -> Result<Value> {
    let checked_at = now_utc();
    let clock_valid = observe_clock(state, checked_at) && clock_valid;
    let mut final_results = BTreeMap::new();
    for source in sources {
        let name = text(field(source, "name"));
        let mut row = results[&name].clone();
        let acquired = row.get("_acquired").and_then(Value::as_f64);
        source_health(
            root,
            state,
            source,
            &mut row,
            acquired,
            checked_at,
            false,
            clock_valid,
        )?;
        final_results.insert(name, row);
    }
    finish_cycle(
        root,
        state,
        sources,
        &final_results,
        verdicts,
        research,
        followups,
        goal_updates,
        checked_at,
        clock_valid,
    )
}

#[allow(clippy::too_many_arguments)]
fn finish_cycle(
    root: &Path,
    state: &mut Value,
    sources: &[Value],
    results: &BTreeMap<String, Value>,
    verdicts: &BTreeMap<String, String>,
    research: usize,
    followups: &[Value],
    goal_updates: &[Value],
    checked_at: DateTime<Utc>,
    _clock_valid: bool,
) -> Result<Value> {
    let not_stored = sources
        .iter()
        .filter(|source| {
            truthy(field(source, "required"))
                && text(field(&results[&text(field(source, "name"))], "health")) != "healthy"
        })
        .map(|source| text(field(source, "name")))
        .collect::<Vec<_>>();
    let degraded = sources
        .iter()
        .filter(|source| {
            !truthy(field(source, "required"))
                && text(field(&results[&text(field(source, "name"))], "health")) != "healthy"
        })
        .map(|source| text(field(source, "name")))
        .collect::<Vec<_>>();
    let counts = json!(VERDICTS
        .iter()
        .map(|verdict| (
            (*verdict).to_owned(),
            verdicts.values().filter(|value| *value == verdict).count()
        ))
        .collect::<BTreeMap<_, _>>());
    let by_name = sources
        .iter()
        .map(|source| (text(field(source, "name")), source))
        .collect::<BTreeMap<_, _>>();
    for (name, row) in results {
        if truthy(field(row, "stored")) {
            let cursor = text(field(row, "cursor"));
            if !cursor.is_empty() {
                let previous = text(state["cursors"].get(name));
                state["cursors"][name] = json!(previous.max(cursor));
            }
            if let Some(fingerprint) = field(row, "fingerprint").and_then(Value::as_str) {
                state["seen"][name] =
                    json!({"identity": identity(root, by_name[name])?, "fingerprint": fingerprint});
            }
        }
    }
    state["cycles"] = json!(state["cycles"].as_i64().unwrap_or_default() + 1);
    let damaged = damaged_history(root, state);
    // Keep not_stored for diagnostics. A fresh pull would overwrite the waiting intake.
    let retry_sources: &[String] = if damaged.is_empty() { &not_stored } else { &[] };
    let source_records = results
        .iter()
        .map(|(name, row)| {
            let mut out = row.as_object().cloned().unwrap_or_default();
            out.remove("fingerprint");
            out.remove("_acquired");
            out.insert(
                "source_identity".into(),
                json!(identity(root, by_name[name]).unwrap_or_default()),
            );
            (name.clone(), Value::Object(out))
        })
        .collect::<Map<_, _>>();
    let mut rec = json!({
        "n": state["cycles"].clone(),
        "at": utc_iso(checked_at),
        "status": if not_stored.is_empty() && damaged.is_empty() { "ok" } else { "failed" },
        "not_stored": not_stored,
        "degraded": degraded,
        "sources": source_records,
        "verdicts": verdicts,
        "counts": counts,
        "followups": followups,
        "goals": goal_updates,
        "actions": actions(retry_sources, &counts, research, followups),
        "review_sessions": followups.iter().flat_map(|row| row["actions"].as_array().into_iter().flatten()).filter(|action| text(Some(action)).starts_with("review session opened")).count(),
    });
    state["last"] = json!({"n": rec["n"].clone(), "at": rec["at"].clone(), "status": rec["status"].clone(), "not_stored": rec["not_stored"].clone(), "counts": rec["counts"].clone()});
    if !damaged.is_empty() {
        let repairs: Vec<_> = damaged.iter().map(|file| json!(format!(
            "check read access first. If access works, repair the damaged history file {file} with careerbrew data edit {file}. Do not pull again."
        ))).collect();
        if let Some(actions) = rec["actions"].as_array_mut() {
            actions.extend_from_slice(&repairs);
        }
        state["last"]["history_repairs"] = Value::Array(repairs);
        rec["health"] = json!({"damaged": damaged});
    }
    save_run_state(root, state)?;
    let mut rows = read_jsonl(root, "work/live/cycles.jsonl")?;
    rows.push(rec.clone());
    let start = rows.len().saturating_sub(KEEP_CYCLES);
    write_jsonl(root, "work/live/cycles.jsonl", &rows[start..])?;
    let stored = results
        .values()
        .map(|row| {
            row["new"].as_i64().unwrap_or_default() + row["updated"].as_i64().unwrap_or_default()
        })
        .sum::<i64>();
    emit(
        root,
        "work.live.cycle",
        vec![
            ("status", Canon::Str(text(field(&rec, "status")))),
            ("sources", Canon::Int(sources.len().into())),
            ("not_stored", Canon::Int(not_stored.len().into())),
            ("stored", Canon::Int(stored.into())),
            ("story", Canon::Str("us-97".into())),
        ],
    )?;
    Ok(rec)
}

/// The history files that cannot be read. A file is read again only when its
/// size, modification time or metadata differs from the last good read. Good,
/// unchanged files need no reads. An absent file leaves no record.
fn damaged_history(root: &Path, state: &mut Value) -> Vec<String> {
    let mut good = serde_json::Map::new();
    let mut damaged = Vec::new();
    for file in ["work/feed/events.jsonl", "work/feed/originals.jsonl"] {
        // Taken before the read: a write during it is checked next time.
        let stamp = match history_stamp(root, file) {
            Ok(stamp) => stamp,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                damaged.push(file.to_owned());
                continue;
            }
        };
        if state["history"].get(file) == Some(&stamp) || read_jsonl(root, file).is_ok() {
            good.insert(file.to_owned(), stamp);
        } else {
            damaged.push(file.to_owned());
        }
    }
    if let Some(state) = state.as_object_mut() {
        if good.is_empty() {
            state.remove("history");
        } else {
            state.insert("history".to_owned(), Value::Object(good));
        }
    }
    damaged
}

/// Include Unix status changes (permissions and ownership) even when bytes stay put.
fn history_stamp(root: &Path, file: &str) -> std::io::Result<Value> {
    let meta = std::fs::metadata(root.join(file))?;
    let changed = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |at| at.as_nanos() as u64);
    #[cfg(unix)]
    let access = {
        use std::os::unix::fs::MetadataExt;
        (meta.ctime(), meta.ctime_nsec(), meta.mode())
    };
    #[cfg(not(unix))]
    let access = meta.permissions().readonly();
    Ok(json!([meta.len(), changed, access]))
}

/// True when a cycle already read this history file and it has not changed.
pub fn history_unchanged(root: &Path, file: &str) -> bool {
    history_stamp(root, file).is_ok_and(|stamp| {
        state(root).is_ok_and(|state| state["history"].get(file) == Some(&stamp))
    })
}

pub fn standup(root: &Path, _state: &mut Value, _new_rows: &[Value]) -> Value {
    let saved = read_json(root, "work/standup.json", json!({})).unwrap_or_else(|_| json!({}));
    if field(&saved, "rows")
        .and_then(Value::as_array)
        .is_none_or(Vec::is_empty)
    {
        return json!({"status": "skipped", "reason": "no rows"});
    }
    // Standup due/publish belongs to rust-18. Its typed provider reports the
    // current fresh/no-op result without duplicating that pipeline here.
    json!({"status": "skipped", "reason": "fresh"})
}

pub fn standup_line(row: &Value) -> String {
    match text(field(row, "status")).as_str() {
        "published" => format!(
            "standup: {} rows published ({})",
            row["rows"].as_i64().unwrap_or_default(),
            text(field(row, "reason"))
        ),
        "failed" => format!(
            "standup: failed ({}); the cycle goes on",
            text(field(row, "error"))
        ),
        _ => format!("standup: skipped, {}", text(field(row, "reason"))),
    }
}

pub fn cycle(root: &Path, read_allowed: bool) -> Result<Value> {
    cycle_with_ingest(root, read_allowed, &Provider)
}

pub fn cycle_with_ingest(
    root: &Path,
    read_allowed: bool,
    components: &impl ComponentProvider,
) -> Result<Value> {
    cycle_with_publish(root, read_allowed, components, |state, rows| {
        standup(root, state, rows)
    })
}

/// Only incoming events need thread context. Keep queue sweeps, source
/// health, goal updates and publishing independent of the batch size.
pub(crate) fn batch_history<T: Default>(
    count: usize,
    load: impl FnOnce() -> Result<T>,
) -> Result<T> {
    if count == 0 {
        Ok(T::default())
    } else {
        load()
    }
}

pub fn cycle_with_publish(
    root: &Path,
    read_allowed: bool,
    components: &impl ComponentProvider,
    publish: impl FnOnce(&mut Value, &[Value]) -> Value,
) -> Result<Value> {
    let terms = careerbrew_setup::redaction::terms_for_print(root).map_err(live_error)?;
    let _lock = CycleLock::new(root)?;
    let mut state = state(root)?;
    if !truthy(field(&state, "running")) {
        return Err(live_error(
            "the live feed is stopped (fix: careerbrew work live start)",
        ));
    }
    let sources = sources(root)?;
    let mut results = BTreeMap::new();
    let mut stored_ids = BTreeSet::new();
    let mut clock_valid = observe_clock(&mut state, now_utc());
    for source in &sources {
        let name = text(field(source, "name"));
        let mut row = json!({"pulled": false, "stored": false, "items": 0, "new": 0, "updated": 0, "skipped": 0, "error": "", "unchanged": false, "validated_at": ""});
        let mut acquired = None;
        let mut validation_at = None;
        let attempt = (|| -> Result<()> {
            let mut notes = Vec::new();
            let mut items = if text(field(source, "adapter")) == "file" {
                let binding = state["seen"]
                    .get(&name)
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let seen = (text(field(&binding, "identity")) == identity(root, source)?)
                    .then(|| text(field(&binding, "fingerprint")));
                let (items, fingerprint, skipped, stamp) =
                    read_inbox(&terms, source, seen.as_deref())?;
                row["fingerprint"] = fingerprint.clone().map(Value::from).unwrap_or(Value::Null);
                row["unchanged"] = json!(items.is_none() && fingerprint.is_some());
                row["skipped"] = json!(skipped);
                acquired = stamp;
                items
            } else {
                let items = read_connector(root, source, &mut notes)?;
                if !notes.is_empty() {
                    let hidden = |note: &String| careerbrew_policy::redact(note, &terms);
                    row["notes"] = json!(notes.iter().map(hidden).collect::<Vec<_>>());
                }
                Some(items)
            };
            validation_at = Some(now_utc());
            clock_valid =
                observe_clock(&mut state, validation_at.expect("validation time")) && clock_valid;
            if items.is_some() || truthy(field(&row, "unchanged")) {
                row["validated_at"] = json!(utc_iso(validation_at.expect("validation time")));
            }
            if text(field(source, "adapter")) == "connector" {
                acquired = validation_at.map(|at| at.timestamp_micros() as f64 / 1_000_000.0);
            }
            if let Some(items) = items.take() {
                row["pulled"] = json!(true);
                row["items"] = json!(items.len());
                let got = if items.is_empty() {
                    json!({"new": 0, "updated": 0})
                } else {
                    feed::ingest_with_terms(
                        root,
                        &items,
                        &text(field(source, "origin")),
                        &text(field(source, "kind")),
                        &[],
                        components,
                        &terms,
                    )?
                };
                row["new"] = got["new"].clone();
                row["updated"] = got["updated"].clone();
                row["stored"] = json!(true);
                let mut cursor = String::new();
                for item in &items {
                    let cleaned = feed::clean_with_terms(item, "event", &terms)?;
                    stored_ids.insert(feed::whole_id(&item["id"]));
                    cursor = cursor.max(text(field(&cleaned, "at")));
                }
                // The feed reader emits notes only for incomplete lists,
                // including refused next links. Keep the rows and old cursor.
                if let Some(short) = notes.first() {
                    return Err(live_error(short.clone()));
                }
                row["cursor"] = json!(cursor);
            }
            Ok(())
        })();
        if let Err(error) = attempt {
            row["error"] = json!(careerbrew_policy::redact(&error.message, &terms));
            row["error_kind"] = json!(error.class);
            emit(
                root,
                "work.live.error",
                vec![
                    ("source_kind", Canon::Str(text(field(source, "kind")))),
                    ("error", Canon::Str(error.class.into())),
                    ("story", Canon::Str("us-97".into())),
                ],
            )?;
        }
        let validation_at = validation_at.unwrap_or_else(|| {
            let at = now_utc();
            clock_valid = observe_clock(&mut state, at) && clock_valid;
            at
        });
        row["_acquired"] = acquired.map(Value::from).unwrap_or(Value::Null);
        source_health(
            root,
            &mut state,
            source,
            &mut row,
            acquired,
            validation_at,
            true,
            clock_valid,
        )?;
        results.insert(name, row);
    }
    let rows = batch_history(stored_ids.len(), || feed::load(root))?
        .into_iter()
        .map(|row| (text(field(&row, "id")), row))
        .collect::<BTreeMap<_, _>>();
    // Ingest resolves shared prefixes across batches. Match the original ID,
    // then use the actual stored key for verdicts and follow-up.
    let mine = rows
        .values()
        .filter(|row| {
            let id = row.get("full_id").unwrap_or(&row["id"]);
            id.as_str().is_some_and(|id| stored_ids.contains(id))
        })
        .cloned()
        .collect::<Vec<_>>();
    let open_ids = feed::open_asks(
        root,
        Some(&rows.values().cloned().collect::<Vec<_>>()),
        true,
    )?
    .iter()
    .map(|row| text(field(row, "id")))
    .collect::<BTreeSet<_>>();
    let verdicts = mine
        .iter()
        .map(|row| (text(field(row, "id")), verdict(row, &open_ids)))
        .collect::<BTreeMap<_, _>>();
    let (followups, attached) = match listen::follow_up(
        root,
        &verdicts,
        &state["followed"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|value| text(Some(value)))
            .collect::<BTreeSet<_>>(),
        read_allowed,
    ) {
        Ok(result) => result,
        Err(error) => {
            emit(
                root,
                "work.live.error",
                vec![
                    ("source_kind", Canon::Str("listen".into())),
                    ("error", Canon::Str(error.class.into())),
                    ("story", Canon::Str("us-101".into())),
                ],
            )?;
            (Vec::new(), BTreeMap::new())
        }
    };
    state["followed"] = json!(state["followed"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(
            followups
                .iter()
                .map(|row| field(row, "id").unwrap_or(&Value::Null))
                .filter(|id| id.as_str() != Some(listen::QUEUE_RECORD))
        )
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .take(listen::KEEP_FOLLOWED)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>());
    let old_attached = state["attached"].as_object().cloned().unwrap_or_default();
    let attached = old_attached
        .into_iter()
        .chain(
            attached
                .into_iter()
                .map(|(key, value)| (key, Value::String(value))),
        )
        .collect::<Vec<_>>();
    state["attached"] = json!(attached
        .into_iter()
        .rev()
        .take(listen::KEEP_FOLLOWED)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Map<_, _>>());
    if let Err(error) = crate::reactions::cycle(root) {
        emit(
            root,
            "work.live.error",
            vec![
                ("source_kind", Canon::Str("reactions".into())),
                ("error", Canon::Str(error.class.into())),
                ("story", Canon::Str("us-101".into())),
            ],
        )?;
    }
    let goal_updates = listen::goal_updates(root, &state["attached"]).unwrap_or_default();
    let fresh = batch_history(mine.len(), || feed::load(root))?
        .into_iter()
        .map(|row| (text(field(&row, "id")), row))
        .collect::<BTreeMap<_, _>>();
    let research = mine
        .iter()
        .map(|row| {
            let current = fresh.get(&text(field(row, "id"))).unwrap_or(row);
            if text(field(row, "triage")) == "noise" || truthy(field(row, "personal")) {
                0
            } else {
                feed::needs_research(current).len()
            }
        })
        .sum::<usize>();
    let published = publish(&mut state, &mine);
    let mut rec = mark_cycle(
        root,
        &mut state,
        &sources,
        &results,
        &verdicts,
        research,
        &followups,
        &goal_updates,
        clock_valid,
    )?;
    rec["standup"] = published;
    Ok(rec)
}

pub fn status(root: &Path) -> Result<Value> {
    status_with_record(root).map(|(status, _)| status)
}

/// Keep the original key order for the text view. Value sorts object keys.
pub(crate) fn status_with_record(root: &Path) -> Result<(Value, Canon)> {
    let (state, record) = state_with_record(root)?;
    let sources = sources(root)?;
    let last = read_jsonl(root, "work/live/cycles.jsonl")?
        .last()
        .cloned()
        .unwrap_or_else(|| json!({}));
    let per = field(&last, "sources")
        .cloned()
        .unwrap_or_else(|| json!({}));
    let cursors = field(&state, "cursors")
        .cloned()
        .unwrap_or_else(|| json!({}));
    // The state is saved before the cycle log. Keep the repair visible if the log is missing or stale.
    let mut actions = match state["last"]["history_repairs"].as_array() {
        Some(repairs) if last["n"] != state["last"]["n"] => json!(repairs),
        _ => field(&last, "actions")
            .cloned()
            .unwrap_or_else(|| json!([])),
    };
    // Older cycle logs can contain both the repair and the conflicting pull action.
    if truthy(field(&last["health"], "damaged")) {
        if let Some(rows) = actions.as_array_mut() {
            rows.retain(|row| {
                !row.as_str()
                    .is_some_and(|s| s.starts_with("pull ") && s.ends_with(PULL_AGAIN))
            });
        }
    }
    let status = json!({
        "running": state["running"].clone(),
        "started_at": field(&state, "started_at").cloned().unwrap_or_else(|| json!("")),
        "cycles": state["cycles"].clone(),
        "last": field(&state, "last").filter(|last| truthy(Some(last))).cloned().unwrap_or_else(|| json!({})),
        "actions": actions,
        "health": health::snapshot(root)?,
        "sources": sources.into_iter().map(|source| {
            let name = text(field(&source, "name"));
            json!({"name": name.clone(), "kind": field(&source, "kind").cloned().unwrap_or(Value::Null), "required": field(&source, "required").cloned().unwrap_or(Value::Null), "adapter": field(&source, "adapter").cloned().unwrap_or(Value::Null), "origin": field(&source, "origin").cloned().unwrap_or(Value::Null), "since": cursors.get(&name).cloned().unwrap_or_else(|| json!("")), "last_stored": truthy(per.get(&name).and_then(|row| field(row, "stored")))})
        }).collect::<Vec<_>>(),
    });
    Ok((status, record))
}

pub fn cycle_text(rec: &Value) -> Result<String> {
    compact(&typed(rec))
}

#[test]
fn unchanged_inbox_skips_history_but_new_ids_keep_the_thread() {
    for n in [14_600, 29_200, 146_000] {
        let history = (0..n).map(Value::from).collect::<Vec<_>>();
        let mut read = 0;
        let rows = batch_history(0, || {
            read += history.len();
            Ok(history.clone())
        })
        .unwrap();
        assert_eq!(read, 0);
        assert!(rows.is_empty());
        let rows = batch_history(1, || {
            read += history.len();
            Ok(history)
        })
        .unwrap();
        assert_eq!(read, n);
        assert!(rows.into_iter().eq((0..n).map(Value::from)));
    }
}
