//! Native API views: routes whose domain step has merged, answered here
//! instead of by the Python handler.
//!
//! Each view answers exactly like its Python view, or returns None. None
//! means "not this shape": the front then forwards the request to the Python
//! handler, which answers it as before. A view checks every input it reads
//! before it writes anything, so a refusal never leaves a partial write.
//!
//! Served now (rust-02, the settings rows of `crates/purevec`):
//! - `GET /api/config`: `{"settings": config.effective()}`.
//! - `POST /api/config`: `config.set_value(key, value)`, then the same
//!   answer. A validator that calls other modules (`refused: delegated`), a
//!   key or value that is not a JSON string, a stored setting that is not a
//!   plain value, and a value Python would print differently all refuse.
//! - `GET /api/agents` (rust-10): the runs in `work/agents/events.jsonl`.
//! - `GET /api/feed/health` (rust-14): feed tool sources and their direct
//!   receipt, with no live source file, plugin or live state.
//! - `GET /api/notifications` (rust-14): stored notifications while the feed
//!   holds no events (no suggestions).
//!   A shape a view does not serve keeps the Python view.
use crate::json::J;
use crate::setting_values::Checked;
use careerbrew_feed::unread::Unread;
use careerbrew_vault::atomic::StoreError;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

/// A view's answer: the body, or an API error (status and message).
pub type Answer = Result<J, (u16, String)>;

/// A stored value as response JSON: null, booleans, integers, strings, lists
/// and maps with string keys. Floats and dates return None.
pub fn canon_to_j(value: &Canon) -> Option<J> {
    Some(match value {
        Canon::Null => J::Null,
        Canon::Bool(b) => J::Bool(*b),
        Canon::Int(n) => J::Num(n.to_string()),
        Canon::Str(s) => J::Str(s.clone()),
        Canon::List(items) => J::List(items.iter().map(canon_to_j).collect::<Option<_>>()?),
        Canon::Map(pairs) => J::Obj(
            pairs
                .iter()
                .map(|(k, v)| match k {
                    Canon::Str(k) => Some((k.clone(), canon_to_j(v)?)),
                    _ => None,
                })
                .collect::<Option<_>>()?,
        ),
        _ => return None,
    })
}

/// The stored settings, when they are a map of distinct string keys.
fn stored_settings(ctx: &Context) -> Option<Canon> {
    let data = careerbrew_vault::settings::read_settings(&ctx.store()).ok()?;
    let Canon::Map(items) = &data else {
        return None;
    };
    let mut names: Vec<&str> = Vec::new();
    for (k, _) in items {
        let Canon::Str(k) = k else {
            return None;
        };
        if names.contains(&k.as_str()) {
            return None;
        }
        names.push(k);
    }
    Some(data)
}

/// One answer of the rust-02 `settings` vector set for `op`.
fn settings_op(op: &str, settings: &Canon, key: Option<(&str, &str)>) -> Option<Value> {
    let mut input = json!({"settings": settings.to_json()});
    if let Some((key, raw)) = key {
        input["key"] = json!(key);
        input["raw"] = json!(raw);
    }
    let fixture = json!({"vectors": [{"id": "native", "op": op, "input": input}]});
    let answer = careerbrew_purevec::run("settings", &fixture).ok()?;
    let output = answer["results"][0]["output"].get("ok")?.clone();
    Some(output)
}

/// The rows of `config.effective()`, with the installed plugins' team layers.
fn effective_rows(ctx: &Context, settings: &Canon) -> Option<Vec<Canon>> {
    let Value::Array(rows) = settings_op("effective", settings, None)? else {
        return None;
    };
    let rows = rows
        .iter()
        .map(|row| Canon::from_json(row).ok())
        .collect::<Option<Vec<_>>>()?;
    careerbrew_setup::team_settings::effective_rows(ctx, settings, rows)
}

/// `{"settings": config.effective()}` for a settings map.
fn effective(ctx: &Context, settings: &Canon) -> Option<J> {
    let rows = effective_rows(ctx, settings)?
        .iter()
        .map(canon_to_j)
        .collect::<Option<Vec<_>>>()?;
    Some(J::Obj(vec![("settings".into(), J::List(rows))]))
}

/// The sentence for a settings file that no view can read.
pub const BAD_SETTINGS: &str = "The settings file contains invalid values, so correct it with careerbrew data edit settings.yaml.";

/// `GET /api/config`.
pub fn config_get(ctx: &Context) -> Option<J> {
    effective(ctx, &stored_settings(ctx)?)
}

/// The answer to a key or value that is not one JSON text, number or switch.
pub const NOT_TEXT: &str = "Send the setting key and value as text.";

/// The answer to a `work_steps` JSON list that does not parse.
pub const BAD_STEPS: &str =
    "bad request: work_steps: the list is not valid JSON, so correct it and save it again.";

/// `str(body.get(name, ""))`; None for a float, a list or an object.
fn text_field(body: &Value, name: &str) -> Option<String> {
    match body.get(name) {
        None => Some(String::new()),
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Null) => Some("None".into()),
        Some(Value::Bool(true)) => Some("True".into()),
        Some(Value::Bool(false)) => Some("False".into()),
        Some(Value::Number(n)) if n.is_i64() || n.is_u64() => Some(n.to_string()),
        Some(_) => None,
    }
}

enum Plan {
    Raised(&'static str, String),
    Write(Canon),
}

fn set_plan(settings: &Canon, key: &str, raw: &str) -> Option<Plan> {
    match crate::setting_values::check(key, raw) {
        Some(Checked::Value(value)) => return written(settings, key, value),
        Some(Checked::Refused(message)) => {
            return Some(Plan::Raised("ValueError", format!("{key}: {message}")))
        }
        Some(Checked::Unknown) => return None,
        None => {}
    }
    let answer = settings_op("set", settings, Some((key, raw)))?;
    if let Some(class) = answer.get("raised").and_then(Value::as_str) {
        let class = match class {
            "KeyError" => "KeyError",
            "ValueError" => "ValueError",
            _ => return None,
        };
        let message = answer.get("message")?.as_str()?.to_owned();
        return Some(Plan::Raised(class, message));
    }
    let written = Canon::from_json(answer.get("written")?).ok()?;
    Some(Plan::Write(written))
}

/// The settings map with one key replaced or added.
fn written(settings: &Canon, key: &str, value: Canon) -> Option<Plan> {
    let Canon::Map(pairs) = settings else {
        return None;
    };
    let mut pairs = pairs.clone();
    let key = Canon::Str(key.into());
    match pairs.iter_mut().find(|(name, _)| *name == key) {
        Some(pair) => pair.1 = value,
        None => pairs.push((key, value)),
    }
    Some(Plan::Write(Canon::Map(pairs)))
}

/// `POST /api/config` with a parsed JSON object body.
pub fn config_post(ctx: &Context, body: &Value) -> Option<Answer> {
    if !body.is_object() {
        return Some(Err((400, "the request body must be a JSON object".into())));
    }
    let (Some(key), Some(raw)) = (text_field(body, "key"), text_field(body, "value")) else {
        return Some(Err((400, NOT_TEXT.into())));
    };
    let (key, raw) = (key.as_str(), raw.as_str());
    let unread = match crate::setting_values::check(key, raw) {
        Some(Checked::Unknown) => true,
        Some(Checked::Refused(words)) => words == crate::setting_values::UNREAD_STEPS,
        _ => false,
    };
    if key == "work_steps" && unread {
        return Some(Err((400, BAD_STEPS.into())));
    }
    // Python validates before it takes the lock or reads the file.
    match set_plan(&Canon::Map(Vec::new()), key, raw)? {
        Plan::Raised("KeyError", message) => {
            // `str(KeyError(m)).strip("'\"")`.
            let text = careerbrew_policy::approvals::py_repr(&message);
            return Some(Err((400, text.trim_matches(['\'', '"']).into())));
        }
        Plan::Raised(_, message) => {
            // A ValueError is a bad request: `f"bad request: {exc}"[:300]`.
            let text = format!("bad request: {message}");
            let terms = match careerbrew_setup::redaction::terms_for_print(&ctx.root) {
                Ok(terms) => terms,
                Err(reason) => return Some(Err((500, reason))),
            };
            return Some(Err((
                400,
                careerbrew_policy::outputs::cut(&text, 300, &terms),
            )));
        }
        Plan::Write(_) => {}
    }
    // Plan once before the lock, so a refusal writes nothing; then again under it.
    let preflight = || careerbrew_vault::settings::rewrite_preflight(&ctx.root, &ctx.store());
    if let Err(message) = preflight()? {
        return Some(Err((400, message)));
    }
    let plan = || -> Option<(String, J)> {
        let Plan::Write(written) = set_plan(&stored_settings(ctx)?, key, raw)? else {
            return None;
        };
        let answer = effective(ctx, &written)?;
        // PyYAML's text, as `config set` writes it.
        Some((crate::acts::pyyaml::safe_dump(&written)?, answer))
    };
    plan()?;
    let lock = ctx.root.join(".settings.yaml.lock");
    careerbrew_vault::lock::with_exact_lock(&lock, || -> Option<Answer> {
        if let Err(message) = preflight()? {
            return Some(Err((400, message)));
        }
        let stored = match stored_settings(ctx)? {
            Canon::Map(pairs) => pairs,
            _ => Vec::new(),
        };
        let (text, answer) = plan()?;
        // The row comes before the consent time, so a yes does not cover it.
        let save = || {
            let path = ctx.root.join("settings.yaml");
            let written = ctx.store().write_text(&path, &text).is_ok();
            if written {
                let fields = vec![("status", Canon::Str("ok".into()))];
                crate::server::emit(&ctx.root, "config.set", fields);
            }
            written
        };
        if key != "telemetry_consent" {
            return save().then_some(Ok(answer));
        }
        let was = crate::consent::answer(&stored);
        let open = personal(ctx);
        match crate::consent::around(&ctx.store(), &ctx.root, was, raw, open, save) {
            Ok(()) => Some(Ok(answer)),
            Err(failed) => failed.text().map(|text| Err((500, text))),
        }
    })
    .ok()?
}

/// No machine record, or one plain personal role: PostHog is permitted, as
/// the command line decides. Elsewhere a yes gets its time at the first
/// read, which checks the destination.
fn personal(ctx: &Context) -> bool {
    let path = ctx.root.join("machine.yaml");
    match std::fs::symlink_metadata(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
        Ok(meta) if meta.is_file() => {}
        _ => return false,
    }
    let Ok(Some(raw)) = ctx.store().read_text(&path, None, false) else {
        return false;
    };
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    // PyYAML and yaml-rust2 disagree on these characters.
    let odd = ['\r', '\u{85}', '\u{2028}', '\u{2029}', '\u{feff}'];
    if text.contains(odd) {
        return false;
    }
    // A duplicate key is refused.
    matches!(
        careerbrew_vault::json_yaml::strict_documents(text).as_deref(),
        Ok([Canon::Map(pairs)]) if pairs.iter().any(|(name, value)| {
            matches!(name, Canon::Str(name) if name == "role")
                && matches!(value, Canon::Str(role) if role == "personal")
        })
    )
}

/// `{r["key"]: r["value"] for r in config.effective()}` for the stored settings.
pub(crate) fn effective_values(ctx: &Context) -> Option<Vec<(String, Value)>> {
    effective_rows(ctx, &stored_settings(ctx)?)?
        .iter()
        .map(|row| {
            if let Some(baseline) = fractional_baseline(row) {
                return Some(baseline);
            }
            let J::Obj(fields) = canon_to_j(row)? else {
                return None;
            };
            let field = |name: &str| fields.iter().find(|(k, _)| k == name).map(|(_, v)| v);
            let J::Str(key) = field("key")? else {
                return None;
            };
            Some((key.clone(), j_to_value(field("value")?)?))
        })
        .collect()
}

/// `time baseline` saves minutes such as 12.5. No view serves a float, so
/// only these settings are read as one here.
fn fractional_baseline(row: &Canon) -> Option<(String, Value)> {
    let Canon::Map(pairs) = row else {
        return None;
    };
    let field = |name: &str| {
        let found = pairs
            .iter()
            .find(|(k, _)| matches!(k, Canon::Str(k) if k == name));
        found.map(|(_, v)| v)
    };
    match (field("key")?, field("value")?) {
        (Canon::Str(key), Canon::Float(v))
            if key.starts_with("time_baseline_") && v.is_finite() =>
        {
            Some((key.clone(), json!(v)))
        }
        _ => None,
    }
}

/// A plain response value back as JSON: null, booleans, integers, strings,
/// and lists and maps of those (a saved `work_steps` entry is a map).
fn j_to_value(value: &J) -> Option<Value> {
    Some(match value {
        J::Null => Value::Null,
        J::Bool(b) => Value::Bool(*b),
        J::Int(n) => json!(n),
        J::Num(n) => json!(n.parse::<i64>().ok()?),
        J::Str(s) => Value::String(s.clone()),
        J::List(items) => Value::Array(items.iter().map(j_to_value).collect::<Option<_>>()?),
        J::Obj(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| Some((key.clone(), j_to_value(value)?)))
                .collect::<Option<_>>()?,
        ),
        J::Raw(_) => return None,
    })
}

fn value_of<'a>(values: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    values.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// `int(v)` for an integer setting; None for any other type.
fn int_of(values: &[(String, Value)], key: &str) -> Option<i64> {
    value_of(values, key)?.as_i64()
}

/// `int(v)` for an agent setting, also one written as a quoted number up to
/// `max`; None for any other value.
fn agent_int(values: &[(String, Value)], key: &str, max: i64) -> Option<i64> {
    match value_of(values, key)?.as_str() {
        Some(text) => {
            let digits = text.trim();
            let plain = digits.bytes().all(|b| b.is_ascii_digit());
            digits.parse().ok().filter(|n| plain && *n <= max)
        }
        None => int_of(values, key),
    }
}

/// A path the view reads must be absent for the native answer: present data
/// keeps Python's own view.
fn absent(ctx: &Context, rel: &str) -> bool {
    std::fs::symlink_metadata(ctx.root.join(rel)).is_err()
}

/// Python's `datetime.isoformat()` for an aware time in UTC.
fn py_isoformat_utc(at: chrono::DateTime<chrono::Utc>) -> String {
    let micros = at.timestamp_subsec_micros();
    let base = at.format("%Y-%m-%dT%H:%M:%S").to_string();
    if micros == 0 {
        format!("{base}+00:00")
    } else {
        format!("{base}.{micros:06}+00:00")
    }
}

fn num(n: i64) -> J {
    J::Num(n.to_string())
}

/// One stored agent event as its string fields. None for a row that is not a
/// map of string keys to string values (Python's `str()` of another type is
/// not followed here).
fn agent_row(row: &Canon) -> Option<Vec<(String, String)>> {
    let Canon::Map(pairs) = row else {
        return None;
    };
    ["agent", "run", "at", "status", "title", "url", "project"]
        .into_iter()
        .filter_map(|key| mget(pairs, key).map(|value| (key, value)))
        .map(|(key, value)| {
            let text = if matches!(key, "url" | "project") && !careerbrew_day::inbox::truthy(value)
            {
                String::new()
            } else {
                careerbrew_day::inbox::py_str(Some(value), "").ok()?
            };
            Some((key.to_owned(), text))
        })
        .collect()
}

/// None preserves the fallback for unsupported content. Only a failed
/// filesystem lookup or read gets an access error.
type ActivityRead<T> = Option<Result<T, ()>>;

fn read_activity<T: Default>(
    ctx: &Context,
    rel: &str,
    decode: fn(&str) -> Option<T>,
) -> ActivityRead<T> {
    let path = ctx.root.join(rel);
    match crate::work_views::record_present(&path) {
        None => return Some(Err(())),
        Some(false) => return Some(Ok(T::default())),
        Some(true) => {}
    }
    match ctx.store().read_text(&path, None, true) {
        Ok(Some(text)) => decode(&text).map(Ok),
        Ok(None) => Some(Ok(T::default())),
        Err(StoreError::Io(_)) => Some(Err(())),
        Err(_) => None,
    }
}

/// Only text that Python's `splitlines` and Rust's `lines` split the same way.
fn decode_rows(text: &str) -> Option<Vec<Canon>> {
    let odd = [
        '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
    ];
    if text.contains(&odd[..])
        || text
            .lines()
            .any(|line| line.trim_end_matches('\r').contains('\r'))
    {
        return None;
    }
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| careerbrew_vault::json_yaml::json_read(line).ok())
        .collect()
}

/// `dt.isoformat(timespec="seconds")` for an aware time in UTC.
fn iso_seconds_utc(at: chrono::DateTime<chrono::Utc>) -> String {
    at.format("%Y-%m-%dT%H:%M:%S+00:00").to_string()
}

struct Run {
    agent: String,
    run: String,
    project: String,
    status: String,
    title: String,
    url: String,
    at: String,
    started_at: String,
    events: i64,
}

impl Run {
    fn to_j(&self) -> J {
        let s = |v: &str| J::Str(v.to_owned());
        J::Obj(vec![
            ("agent".into(), s(&self.agent)),
            ("run".into(), s(&self.run)),
            ("project".into(), s(&self.project)),
            ("status".into(), s(&self.status)),
            ("title".into(), s(&self.title)),
            ("url".into(), s(&self.url)),
            ("at".into(), s(&self.at)),
            ("started_at".into(), s(&self.started_at)),
            ("events".into(), num(self.events)),
        ])
    }
}

/// The last value of a field, as Python's dict keeps the last duplicate.
fn field(row: &[(String, String)], name: &str) -> Option<String> {
    row.iter()
        .rev()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.clone())
}

/// `agents.runs(now)`: each run's state from its last event, newest first.
fn agent_runs(rows: &[Vec<(String, String)>], cutoff: &str, quiet: &str) -> Vec<Run> {
    let mut sorted: Vec<&Vec<(String, String)>> = rows.iter().collect();
    sorted.sort_by_key(|r| field(r, "at").unwrap_or_default());
    let mut out: Vec<Run> = Vec::new();
    for r in sorted {
        let at = field(r, "at").unwrap_or_default();
        if at.as_str() < cutoff {
            continue;
        }
        let agent = field(r, "agent").unwrap_or_default();
        let run = field(r, "run").unwrap_or_default();
        let status = field(r, "status").unwrap_or_else(|| "running".into());
        let pos = out.iter().position(|p| p.agent == agent && p.run == run);
        let prev = pos.map(|i| &out[i]);
        let restart = match prev {
            None => true,
            Some(p) => (p.status == "done" || p.status == "failed") && status == "running",
        };
        let project = match field(r, "project").filter(|p| !p.is_empty()) {
            Some(p) => p,
            None => match prev {
                Some(p) if !restart => p.project.clone(),
                _ => String::new(),
            },
        };
        let (started_at, events) = match prev {
            Some(p) if !restart => (p.started_at.clone(), p.events + 1),
            _ => (at.clone(), 1),
        };
        let row = Run {
            agent,
            run,
            project,
            status,
            title: field(r, "title").unwrap_or_default(),
            url: field(r, "url").unwrap_or_default(),
            at,
            started_at,
            events,
        };
        match pos {
            Some(i) => out[i] = row,
            None => out.push(row),
        }
    }
    out.sort_by(|a, b| (&b.at, &b.agent, &b.run).cmp(&(&a.at, &a.agent, &a.run)));
    for r in &mut out {
        if r.status == "running" && r.at.as_str() < quiet {
            r.status = "quiet".into();
        }
    }
    out
}

/// `GET /api/agents` (rust-10, `agents.view`): runs grouped by project, from
/// `work/agents/events.jsonl` (no file: no runs).
pub fn agents_get(ctx: &Context) -> Option<Answer> {
    let Ok(stored) = read_activity(ctx, "work/agents/events.jsonl", decode_rows)? else {
        return Some(Err((
            500,
            "Cannot read agent activity. Check file access and retry.".into(),
        )));
    };
    let rows = stored.iter().map(agent_row).collect::<Option<Vec<_>>>()?;
    let values = effective_values(ctx)?;
    let quiet = agent_int(&values, "agent_quiet_minutes", 1_000_000)?;
    let keep = agent_int(&values, "agent_keep_days", 36_500)?;
    let now = crate::token::now(ctx).with_timezone(&chrono::Utc);
    let cutoff = iso_seconds_utc(now - chrono::Duration::days(keep));
    let quiet_at = iso_seconds_utc(now - chrono::Duration::minutes(quiet));
    let runs = agent_runs(&rows, &cutoff, &quiet_at);
    let counts = ["running", "quiet", "done", "failed"]
        .iter()
        .map(|s| {
            let n = runs.iter().filter(|r| r.status == *s).count() as i64;
            ((*s).to_owned(), num(n))
        })
        .collect();
    // Groups in first-seen order, then Python's two stable sorts.
    let mut groups: Vec<(String, Vec<&Run>)> = Vec::new();
    for r in &runs {
        match groups.iter_mut().find(|(name, _)| *name == r.project) {
            Some((_, items)) => items.push(r),
            None => groups.push((r.project.clone(), vec![r])),
        }
    }
    let mut ranked: Vec<(String, i64, String, Vec<&Run>)> = groups
        .into_iter()
        .map(|(name, mut items)| {
            items.sort_by_key(|r| r.status != "running");
            let running = items.iter().filter(|r| r.status == "running").count() as i64;
            let last = items.iter().map(|r| r.at.clone()).max().unwrap_or_default();
            (name, running, last, items)
        })
        .collect();
    ranked.sort_by(|a, b| b.2.cmp(&a.2));
    ranked.sort_by_key(|g| g.1 == 0);
    let groups = ranked
        .into_iter()
        .map(|(name, running, last, items)| {
            J::Obj(vec![
                ("project".into(), J::Str(name)),
                ("running".into(), num(running)),
                ("last_at".into(), J::Str(last)),
                (
                    "runs".into(),
                    J::List(items.iter().map(|r| r.to_j()).collect()),
                ),
            ])
        })
        .collect();
    Some(Ok(J::Obj(vec![
        ("counts".into(), J::Obj(counts)),
        ("quiet_minutes".into(), num(quiet)),
        ("groups".into(), J::List(groups)),
    ])))
}

type UtcTime = chrono::DateTime<chrono::Utc>;

/// One source row: name, health, acquired_at, checked_at, age, max age.
type HealthRow = (
    String,
    String,
    Option<UtcTime>,
    Option<UtcTime>,
    Option<f64>,
    i64,
);

/// `health.DIRECT_COMMANDS`.
const DIRECT_COMMANDS: [&str; 2] = [
    "careerbrew work feed transcript <session.jsonl> --since 30m",
    "careerbrew work feed cycle",
];

/// `health._time(value)`: Some(None) for a value Python reads as no time
/// (not a string, or naive); None (refuse) for a string this parser cannot
/// read the way `datetime.fromisoformat` would.
fn py_time(value: Option<&Canon>) -> Option<Option<UtcTime>> {
    use chrono::TimeZone;
    let Some(Canon::Str(text)) = value else {
        return Some(None);
    };
    if !text
        .chars()
        .all(|c| c.is_ascii_digit() || "-:T+.Z".contains(c))
    {
        return None;
    }
    let (naive, offset) = crate::token::parse_iso(&text.replace('Z', "+00:00"))?;
    let Some(offset) = offset else {
        return Some(None);
    };
    Some(Some(
        offset
            .from_local_datetime(&naive)
            .single()?
            .with_timezone(&chrono::Utc),
    ))
}

/// `health._age(value, at, highwater)` in seconds. `highwater` is the raw
/// value Python passes (None for a missing or null field).
fn py_age(value: Option<&Canon>, at: UtcTime, highwater: Option<&Canon>) -> Option<Option<f64>> {
    let stamp = py_time(value)?;
    let previous = py_time(highwater)?;
    let Some(stamp) = stamp else {
        return Some(None);
    };
    if stamp > at || (highwater.is_some() && previous.is_none_or(|p| p > at)) {
        return Some(None);
    }
    Some(Some((at - stamp).num_microseconds()? as f64 / 1e6))
}

/// Python's `repr` of a non-negative float in the range both print alike.
fn py_float(value: f64) -> Option<J> {
    (value == 0.0 || (0.001..1e15).contains(&value)).then(|| J::Num(format!("{value:?}")))
}

fn opt_float(value: Option<f64>) -> Option<J> {
    match value {
        None => Some(J::Null),
        Some(v) => py_float(v),
    }
}

/// A list of strings, or None.
fn str_list(value: &Canon) -> Option<Vec<String>> {
    let Canon::List(items) = value else {
        return None;
    };
    items
        .iter()
        .map(|v| match v {
            Canon::Str(s) => Some(s.clone()),
            _ => None,
        })
        .collect()
}

/// `health.declared()` identity with no live source: the sha256 of the
/// compact sorted-key JSON of the binding.
fn direct_identity(tools: &[String], required: &[String], max_age: i64) -> Option<String> {
    use sha2::{Digest, Sha256};
    let plain = |s: &String| {
        s.chars()
            .all(|c| (' '..='~').contains(&c) && c != '"' && c != '\\')
    };
    if !tools.iter().chain(required).all(plain) {
        return None;
    }
    let quote = |items: &[String]| {
        items
            .iter()
            .map(|s| format!("\"{s}\""))
            .collect::<Vec<_>>()
            .join(",")
    };
    let text = format!(
        "{{\"max_age_minutes\":{max_age},\"required\":[{}],\"sources\":[],\"tools\":[{}]}}",
        quote(required),
        quote(tools)
    );
    Some(
        Sha256::digest(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}

/// An existing validated source contributes status fields, never its saved
/// adapter configuration or a raw result.
fn configured_health(ctx: &Context) -> Option<J> {
    let data = careerbrew_live::health::snapshot(&ctx.root).ok()?;
    let fields = |row: &Value, keys: &[&str]| {
        keys.iter()
            .map(|key| {
                let value = careerbrew_setup::value::to_canon(row.get(key)?);
                Some(((*key).to_owned(), crate::acts::canon_j(&value)?))
            })
            .collect::<Option<Vec<_>>>()
    };
    let mut out = fields(
        &data,
        &[
            "version", "as_of", "status", "reason", "running", "mode", "required", "healthy",
        ],
    )?;
    let sources = data
        .get("sources")?
        .as_array()?
        .iter()
        .map(|row| {
            Some(J::Obj(fields(
                row,
                &[
                    "name",
                    "required",
                    "health",
                    "acquired_at",
                    "checked_at",
                    "age_seconds",
                    "max_age_minutes",
                ],
            )?))
        })
        .collect::<Option<Vec<_>>>()?;
    out.push(("sources".into(), J::List(sources)));
    out.extend(fields(&data, &["next_expiry", "commands"])?);
    out.push((
        "row_review".into(),
        J::Obj(fields(
            data.get("row_review")?,
            &["status", "checked_at", "age_seconds", "max_age_minutes"],
        )?),
    ));
    Some(J::Obj(out))
}

/// The connector sources that the last pull could not read in full.
pub(crate) fn unread_sources(ctx: &Context) -> Vec<Unread> {
    let path = ctx.root.join(careerbrew_feed::unread::FILE);
    // A missing file is an empty list; a saved `null` is a damaged one.
    let none = careerbrew_setup::value::to_canon(&serde_json::json!({}));
    let saved = ctx.store().read_json(&path, none, false).ok();
    let saved = saved.map(|saved| careerbrew_setup::value::from_canon(&saved));
    careerbrew_feed::unread::entries(saved.as_ref())
}

/// Puts each unread connector source into the health list (#3332). With none,
/// the answer is the same as without this step.
fn name_unread(
    health: J,
    unread: &[Unread],
    manual: &std::collections::BTreeSet<String>,
) -> Option<J> {
    let separate = |row: &Unread| {
        manual.contains(&row.kind)
            && row
                .repair()
                .is_some_and(|fix| fix.starts_with("careerbrew connect "))
    };
    if unread.is_empty() {
        return Some(health);
    }
    let J::Obj(mut fields) = health else {
        return None;
    };
    let text = |fields: &[(String, J)], name: &str| {
        fields.iter().find_map(|(key, value)| match value {
            J::Str(text) if key == name => Some(text.clone()),
            _ => None,
        })
    };
    let set = |fields: &mut Vec<(String, J)>, name: &str, value: J| match fields
        .iter_mut()
        .find(|(key, _)| key == name)
    {
        Some(field) => field.1 = value,
        None => fields.push((name.to_owned(), value)),
    };
    let unused = text(&fields, "reason").as_deref() == Some("no-sources");
    if unused || text(&fields, "status").as_deref() == Some("healthy") {
        set(&mut fields, "status", J::Str("error".into()));
        set(&mut fields, "reason", J::Str("connector-gap".into()));
        let mut repairs: Vec<&str> = unread
            .iter()
            .filter(|row| !separate(row))
            .filter_map(Unread::repair)
            .collect();
        if repairs.is_empty() {
            repairs.push("careerbrew work feed pull");
        }
        repairs.dedup();
        let repairs = repairs.into_iter().map(|fix| J::Str(fix.to_owned()));
        set(&mut fields, "commands", J::List(repairs.collect()));
    }
    let J::List(rows) = &mut fields.iter_mut().find(|(key, _)| key == "sources")?.1 else {
        return None;
    };
    // The page shows the first rows, so these go first. No other row changes.
    let added = unread.iter().map(|source| {
        let mut note = source.health_note();
        if let Some(fix) = source.repair().filter(|_| separate(source)) {
            note = note.trim_end_matches(&format!(" Run `{fix}`.")).to_owned();
            note.push(' ');
            note.push_str(if source.kind == "outlook" {
                crate::setup_views::FEED_SIGN_IN
            } else {
                "Check this connection in Setup."
            });
        }
        J::Obj(vec![
            ("name".into(), J::Str(source.name())),
            ("required".into(), J::Bool(false)),
            ("health".into(), J::Str("error".into())),
            ("acquired_at".into(), J::Null),
            ("checked_at".into(), J::Null),
            ("age_seconds".into(), J::Null),
            ("max_age_minutes".into(), J::Int(0)),
            ("note".into(), J::Str(note)),
        ])
    });
    rows.splice(0..0, added);
    Some(J::Obj(fields))
}

/// `GET /api/feed/health`: the work sources, and each connector source that
/// the last pull could not read.
pub fn feed_health_get(ctx: &Context) -> Option<J> {
    let mut unread = unread_sources(ctx);
    let manual = crate::setup_views::reconcile_feed(ctx, &mut unread);
    name_unread(source_health(ctx)?, &unread, &manual)
}

/// rust-14, `health.snapshot` with no live source
/// file, plugin, live state or standup record: the feed tool sources from
/// the settings and the direct receipt in `work/feed/direct-cycle.json`.
fn source_health(ctx: &Context) -> Option<J> {
    for rel in [
        "plugins.lock.json",
        "work/live-sources.yaml",
        "work/live/state.json",
        "work/live/cycles.jsonl",
    ] {
        if !absent(ctx, rel) {
            return configured_health(ctx);
        }
    }
    let values = effective_values(ctx)?;
    let tools: Vec<String> = match value_of(&values, "feed_tool_sources")? {
        Value::Array(items) => items
            .iter()
            .map(|v| v.as_str().map(str::to_owned))
            .collect::<Option<_>>()?,
        _ => return None,
    };
    let limit = int_of(&values, "live_source_max_age_minutes")?;
    let mut required: Vec<String> = tools
        .iter()
        .map(|t| t.split_once('=').map(|(_, name)| name.to_owned()))
        .collect::<Option<_>>()?;
    required.sort();
    required.dedup();
    let identity = direct_identity(&tools, &required, limit)?;
    let direct = read_map(ctx, "work/feed/direct-cycle.json")?.ok()?;
    let at = crate::token::now(ctx).with_timezone(&chrono::Utc);
    let checked_raw = mget(&direct, "checked_at").filter(|v| **v != Canon::Null);
    let direct_bound = !required.is_empty()
        && mget(&direct, "identity") == Some(&Canon::Str(identity))
        && mget(&direct, "required").and_then(str_list).as_ref() == Some(&required);
    let direct_status = match mget(&direct, "status") {
        None | Some(Canon::Null) => None,
        Some(Canon::Str(s)) => Some(s.clone()),
        _ => return None,
    };
    let list_field = |name: &str| match mget(&direct, name) {
        None | Some(Canon::Null) => Some(Vec::new()),
        Some(v) => str_list(v),
    };
    let stored = list_field("stored")?;
    let failed = list_field("failed_sources")?;
    let errors = match mget(&direct, "errors") {
        None | Some(Canon::Null) => false,
        Some(Canon::Bool(b)) => *b,
        _ => return None,
    };
    let acquired: Vec<(Canon, Canon)> = match mget(&direct, "acquired") {
        None | Some(Canon::Null) => Vec::new(),
        Some(Canon::Map(pairs)) => pairs.clone(),
        _ => return None,
    };
    let mut rows: Vec<HealthRow> = Vec::new();
    if direct_bound {
        let checked = py_time(mget(&direct, "checked_at"))?;
        for name in &required {
            let stamp = mget(&acquired, name);
            let age = py_age(stamp, at, checked_raw)?;
            let mut health = match age {
                None => "unknown",
                Some(a) if a <= (limit * 60) as f64 => "healthy",
                Some(_) => "stale",
            };
            if direct_status.as_deref() != Some("ok") {
                if direct_status.as_deref() == Some("unknown") {
                    health = "unknown";
                } else if !stored.contains(name) || failed.contains(name) || errors {
                    health = "error";
                }
            }
            rows.push((
                name.clone(),
                health.into(),
                py_time(stamp)?,
                checked,
                age,
                limit,
            ));
        }
    } else {
        for name in &required {
            rows.push((name.clone(), "unknown".into(), None, None, None, limit));
        }
    }
    let direct_ok = direct_bound
        && direct_status.as_deref() == Some("ok")
        && rows.iter().all(|r| r.1 == "healthy");
    let (status, reason, commands): (&str, &str, Vec<&str>) = if required.is_empty() {
        (
            "missing",
            "no-sources",
            vec!["careerbrew work live start --sources <file.yaml>"],
        )
    } else if direct_bound && !direct_ok {
        let status = if direct_status.as_deref() == Some("failed") {
            "error"
        } else if rows.iter().any(|r| r.1 == "stale") {
            "stale"
        } else {
            "unknown"
        };
        (
            status,
            "direct-gap",
            vec![DIRECT_COMMANDS[0], DIRECT_COMMANDS[1]],
        )
    } else if !direct_ok {
        (
            "unknown",
            "direct-gap",
            vec![DIRECT_COMMANDS[0], DIRECT_COMMANDS[1]],
        )
    } else {
        ("healthy", "current", Vec::new())
    };
    let expiry = rows
        .iter()
        .filter(|r| r.1 == "healthy")
        .filter_map(|r| {
            r.2.map(|a| a + chrono::Duration::minutes(r.5) + chrono::Duration::seconds(1))
        })
        .min();
    let (review, review_expiry) = row_review(ctx, at)?;
    let expiry = expiry.into_iter().chain(review_expiry).min();
    let healthy = rows.iter().filter(|r| r.1 == "healthy").count() as i64;
    let mut sources = Vec::new();
    for (name, health, acquisition, checked, age, max_age) in rows {
        let stamp = |t: Option<UtcTime>| t.map_or(J::Null, |t| J::Str(py_isoformat_utc(t)));
        sources.push(J::Obj(vec![
            ("name".into(), J::Str(name)),
            ("required".into(), J::Bool(true)),
            ("health".into(), J::Str(health)),
            ("acquired_at".into(), stamp(acquisition)),
            ("checked_at".into(), stamp(checked)),
            ("age_seconds".into(), opt_float(age)?),
            ("max_age_minutes".into(), num(max_age)),
        ]));
    }
    Some(J::Obj(vec![
        ("version".into(), num(1)),
        ("as_of".into(), J::Str(py_isoformat_utc(at))),
        ("status".into(), J::Str(status.into())),
        ("reason".into(), J::Str(reason.into())),
        ("running".into(), J::Bool(false)),
        (
            "mode".into(),
            J::Str(if direct_bound { "direct" } else { "none" }.into()),
        ),
        ("required".into(), num(required.len() as i64)),
        ("healthy".into(), num(healthy)),
        ("sources".into(), J::List(sources)),
        (
            "next_expiry".into(),
            expiry.map_or(J::Null, |t| J::Str(py_isoformat_utc(t))),
        ),
        (
            "commands".into(),
            J::List(commands.into_iter().map(|c| J::Str(c.into())).collect()),
        ),
        ("row_review".into(), review),
    ]))
}

/// The row review: how old the saved standup rows are, and when "current" ends.
fn row_review(
    ctx: &Context,
    at: chrono::DateTime<chrono::Utc>,
) -> Option<(J, Option<chrono::DateTime<chrono::Utc>>)> {
    let saved = if absent(ctx, "work/standup.json") {
        Vec::new()
    } else {
        read_map(ctx, "work/standup.json")?.ok()?
    };
    let stamp = mget(&saved, "saved_at");
    // No high-water mark: the age is against now alone.
    let age = py_age(stamp, at, None)?;
    let saved_at = match age {
        Some(_) => py_time(stamp)?,
        None => None,
    };
    let status = match age {
        None => "unknown",
        Some(a) if a <= 3600.0 => "current",
        Some(_) => "due",
    };
    let expiry = saved_at
        .filter(|_| status == "current")
        .map(|t| t + chrono::Duration::minutes(60) + chrono::Duration::seconds(1));
    let review = J::Obj(vec![
        ("status".into(), J::Str(status.into())),
        (
            "checked_at".into(),
            saved_at.map_or(J::Null, |t| J::Str(py_isoformat_utc(t))),
        ),
        ("age_seconds".into(), opt_float(age)?),
        ("max_age_minutes".into(), num(60)),
    ]);
    Some((review, expiry))
}

/// `shutil.which(name)` is not None, for a PATH with no empty entry; None
/// when PATH is unset or has an empty entry (Python would search the cwd).
fn on_path(name: &str) -> Option<bool> {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var("PATH").ok()?;
    let mut found = false;
    for dir in path.split(':') {
        if dir.is_empty() {
            return None;
        }
        if let Ok(meta) = std::fs::metadata(std::path::Path::new(dir).join(name)) {
            if meta.is_file() && meta.permissions().mode() & 0o111 != 0 {
                found = true;
                break;
            }
        }
    }
    Some(found)
}

/// `notify.backend()`: (kind, note).
fn notify_backend(want: &str) -> Option<(String, String)> {
    if std::env::var("CAREERBREW_NOTIFY").unwrap_or_else(|_| "on".into()) == "off" {
        return Some((
            "none".into(),
            "off (CAREERBREW_NOTIFY=off); every notification is in the web app's Notifications view".into(),
        ));
    }
    let kinds: Vec<&str> = match want {
        "auto" => vec!["alerter", "terminal-notifier"],
        "osascript" => vec![],
        other => vec![other],
    };
    for kind in kinds {
        if on_path(kind)? {
            let note = if kind == "alerter" {
                "buttons Open, Accept, Dismiss, and Snooze"
            } else {
                "a click opens the notification in the web app (buttons need alerter: brew install vjeantet/tap/alerter)"
            };
            return Some((kind.into(), format!("{kind}: {note}")));
        }
    }
    if want == "alerter" || want == "terminal-notifier" {
        let fix = if want == "alerter" {
            "brew install vjeantet/tap/alerter"
        } else {
            "brew install terminal-notifier"
        };
        return Some((
            "none".into(),
            format!("none: {want} is not installed (fix: {fix}, or careerbrew config set notify_backend auto)"),
        ));
    }
    if cfg!(target_os = "macos") && on_path("osascript")? {
        return Some((
            "osascript".into(),
            "osascript: plain pop-ups that do not open careerbrew (for clickable ones: brew install terminal-notifier, or alerter for buttons)".into(),
        ));
    }
    Some((
        "none".into(),
        "none: no notifier on this system; every notification is in the web app's Notifications view".into(),
    ))
}

/// The last value of a map field, as Python's dict keeps the last duplicate.
fn mget<'a>(pairs: &'a [(Canon, Canon)], name: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .rev()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
        .map(|(_, v)| v)
}

fn as_map(value: &Canon) -> Option<&[(Canon, Canon)]> {
    match value {
        Canon::Map(pairs) => Some(pairs),
        _ => None,
    }
}

/// `notify._dt`: attach the local zone to an older stamp with no offset.
fn notice_time(ctx: &Context, value: &Canon) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    use chrono::TimeZone;
    let Canon::Str(text) = value else {
        return None;
    };
    if !text
        .chars()
        .all(|c| c.is_ascii_digit() || "-:T+.Z".contains(c))
    {
        return None;
    }
    let (naive, offset) = crate::token::parse_iso(&text.replace('Z', "+00:00"))?;
    if let Some(offset) = offset {
        return offset.from_local_datetime(&naive).single();
    }
    let zone = careerbrew_career::when::zone(&crate::token::zone_name(ctx)).ok()?;
    Some(careerbrew_career::when::attach(naive, zone))
}

/// A stored file the view reads as JSON (`store.read_json(path, {}) or {}`):
/// Absent or null means an empty map. Other shapes keep the fallback.
fn read_map(ctx: &Context, rel: &str) -> ActivityRead<Vec<(Canon, Canon)>> {
    read_activity(
        ctx,
        rel,
        |text| match careerbrew_vault::json_yaml::json_read(text).ok()? {
            Canon::Null => Some(Vec::new()),
            Canon::Map(pairs) => Some(pairs),
            _ => None,
        },
    )
}

/// `st.get(name, [])` as a list of maps.
fn map_list<'a>(st: &'a [(Canon, Canon)], name: &str) -> Option<Vec<&'a [(Canon, Canon)]>> {
    match mget(st, name) {
        None => Some(Vec::new()),
        Some(Canon::List(items)) => items.iter().map(as_map).collect(),
        _ => None,
    }
}

const OPEN: [&str; 3] = ["new", "snoozed", "read"];

/// `notify.POPUP_NOTE`.
fn popup_note(popup: Option<&str>) -> &'static str {
    match popup {
        Some("sent") => "shown as a pop-up",
        Some("held:quiet") => "held for quiet hours: it pops up after them",
        Some("held:batch") => "held to arrive with the next pop-up",
        Some("held:project") => "held until the project's quiet period ends",
        Some("held:snooze") => "held until the snoozed ask is due",
        Some("capped") => "no pop-up: the daily cap was reached",
        Some("off") => "no pop-up: pop-ups are off here",
        None => "waiting for the next check",
        Some(_) => "",
    }
}

/// `notify._source_name`.
fn source_name(source: &str) -> String {
    match source {
        "slack" => "Slack",
        "pagerduty" => "PagerDuty",
        "outlook" => "Outlook",
        "github" => "GitHub",
        "gitlab" => "GitLab",
        "jira" => "Jira",
        "careerbrew" => "careerbrew",
        "" => "a tool",
        other => other,
    }
    .to_owned()
}

type NoteRow = (chrono::DateTime<chrono::FixedOffset>, String, i64, J);

/// The targets and status that were current when this view read the feed.
struct NoticeTargets<'a> {
    feed: BTreeMap<&'a str, &'a Canon>,
    inbox: BTreeMap<&'a str, &'a Canon>,
    live: BTreeSet<String>,
}

/// `notify.view` projects a local title and controls from the current target.
fn note_row(
    ctx: &Context,
    r: &[(Canon, Canon)],
    unconfirmed: &[String],
    targets: &NoticeTargets<'_>,
) -> Option<Option<NoteRow>> {
    use careerbrew_day::inbox::{cstr, explain, get, truthy};
    let Canon::Str(kind) = mget(r, "kind")? else {
        return None;
    };
    let Canon::Str(stored) = mget(r, "status")? else {
        return None;
    };
    let mut status = stored.clone();
    let mut resolved = canon_to_j(mget(r, "resolved")?)?;
    let string_field = |key| match mget(r, key)? {
        Canon::Str(value) => Some(value.as_str()),
        _ => None,
    };
    let display_text = |item: Option<&&Canon>, key| {
        let value = item.and_then(|item| get(item, key)).filter(|v| truthy(v));
        careerbrew_day::inbox::py_str(value, "").ok()
    };
    let suggestion = kind == "suggestion";
    let mut resolved_page = false;
    let (live, title, url, link, accept) = if suggestion {
        let item = targets.inbox.get(string_field("item")?);
        let is_open = item.and_then(|item| cstr(item, "status")) == Some("open");
        let item_kind = item.and_then(|item| cstr(item, "kind"));
        let mut title = match item {
            Some(item) => {
                let fields = explain(item).ok()?;
                let Canon::Str(title) = mget(&fields, "what")? else {
                    return None;
                };
                title.clone()
            }
            None => String::new(),
        };
        if item_kind == Some("plugin") {
            let plugin = item
                .and_then(|item| get(item, "data"))
                .and_then(|data| cstr(data, "plugin"))
                .unwrap_or_default();
            title = format!("{title} (suggested by plugin {plugin})");
        }
        let accept = if item_kind == Some("goal") {
            "Approve goal"
        } else {
            "Accept"
        };
        (
            is_open,
            title,
            "#/today".into(),
            "See it in Today".into(),
            accept,
        )
    } else {
        let Canon::List(refs) = mget(r, "refs")? else {
            return None;
        };
        let Canon::Str(last) = refs.last()? else {
            return None;
        };
        let event = targets.feed.get(last.as_str());
        resolved_page = kind == "page"
            && event.is_some_and(|e| {
                cstr(e, "source") == Some("pagerduty") && cstr(e, "status") == Some("resolved")
            });
        if event
            .and_then(|event| get(event, "personal"))
            .is_some_and(truthy)
        {
            return Some(None);
        }
        (
            targets.live.contains(string_field("key")?),
            display_text(event, "title")?,
            display_text(event, "url")?,
            format!("Open in {}", source_name(string_field("source")?)),
            "",
        )
    };
    if OPEN.contains(&status.as_str()) && !live {
        status = "done".into();
        resolved = crate::json::s(if suggestion { "decided" } else { "closed" });
    }
    let mut actions = Vec::new();
    if OPEN.contains(&status.as_str()) {
        if suggestion {
            actions.push(crate::json::s("accept"));
        }
        actions.extend(["snooze", "dismiss"].map(crate::json::s));
    }
    let Canon::Int(priority) = mget(r, "priority")? else {
        return None;
    };
    let priority: i64 = priority.to_string().parse().ok()?;
    let at = notice_time(ctx, mget(r, "at")?)?;
    let popup = match mget(r, "popup_id") {
        Some(Canon::Str(id)) if unconfirmed.contains(id) => "delivery not confirmed",
        None | Some(Canon::Null) | Some(Canon::Str(_)) => match mget(r, "popup") {
            None | Some(Canon::Null) => popup_note(None),
            Some(Canon::Str(p)) => popup_note(Some(p)),
            _ => return None,
        },
        _ => return None,
    };
    let mut fields = Vec::new();
    for name in [
        "id",
        "kind",
        "source",
        "headline",
        "why",
        "next",
        "priority",
        "priority_why",
        "count",
        "at",
    ] {
        let replacement = careerbrew_live::notify::RESOLVED_PAGE
            .iter()
            .find(|(key, _)| resolved_page && status == "done" && name == *key);
        let value = match replacement {
            Some((_, value)) => crate::json::s(*value),
            None => canon_to_j(mget(r, name)?)?,
        };
        fields.push((name.to_owned(), value));
    }
    fields.push(("status".into(), J::Str(status.clone())));
    fields.push(("snooze_until".into(), canon_to_j(mget(r, "snooze_until")?)?));
    fields.push(("resolved".into(), resolved));
    fields.push(("title".into(), J::Str(title)));
    fields.push(("url".into(), J::Str(url)));
    fields.push(("link_label".into(), J::Str(link)));
    fields.push(("accept_label".into(), crate::json::s(accept)));
    fields.push(("actions".into(), J::List(actions)));
    fields.push(("popup".into(), J::Str(popup.into())));
    Some(Some((at, status, priority, J::Obj(fields))))
}

/// `GET /api/notifications` (rust-14, `notify.view`): the stored
/// notifications and the status block with their current feed and inbox targets.
pub fn notifications_get(ctx: &Context) -> Option<Answer> {
    let Ok(state) = read_map(ctx, "day/notifications.json")? else {
        return Some(Err((
            500,
            "Cannot read notifications. Check file access and retry.".into(),
        )));
    };
    notifications_in(ctx, &state, None, None)
}

/// Build Notifications from the proposed state and any staged Inbox decision.
pub(crate) fn notifications_in(
    ctx: &Context,
    state: &[(Canon, Canon)],
    changed_inbox: Option<&[Canon]>,
    changed_feed: Option<&[Canon]>,
) -> Option<Answer> {
    let items = map_list(state, "items")?;
    let popups = map_list(state, "popups")?;
    let mut unconfirmed = Vec::new();
    for p in &popups {
        if let Some(Canon::Str(s)) = mget(p, "launch_state") {
            if s == "reserved" || s == "launching" {
                let Canon::Str(id) = mget(p, "id")? else {
                    return None;
                };
                unconfirmed.push(id.clone());
            }
        }
    }
    let mut rows: Vec<NoteRow> = Vec::new();
    let mut open_count = 0;
    let mut unread = 0;
    if !items.is_empty() {
        let saved_feed;
        let feed = if let Some(feed) = changed_feed {
            feed
        } else {
            let Ok(events) = read_activity(ctx, "work/feed/events.jsonl", decode_rows)? else {
                return Some(Err((
                    500,
                    "Cannot read the notification feed. Check file access and retry.".into(),
                )));
            };
            saved_feed = events;
            &saved_feed
        };
        let feed_values = feed
            .iter()
            .map(careerbrew_setup::value::from_canon)
            .collect::<Vec<_>>();
        let entries = careerbrew_projects::project_priority::entries(&ctx.root).ok()?;
        let live = careerbrew_feed::feed::open_asks_in(&ctx.root, &feed_values, false)
            .ok()?
            .iter()
            .map(|row| careerbrew_live::notify::ask_key(row, &entries))
            .collect();
        let saved;
        let inbox = match changed_inbox {
            Some(items) => items,
            None => {
                saved = careerbrew_day::inbox::load(&ctx.store(), &ctx.root).ok()?.1;
                &saved
            }
        };
        fn index(rows: &[Canon]) -> Option<BTreeMap<&str, &Canon>> {
            rows.iter()
                .map(|row| Some((careerbrew_day::inbox::cstr(row, "id")?, row)))
                .collect()
        }
        let targets = NoticeTargets {
            feed: index(feed)?,
            inbox: index(inbox)?,
            live,
        };
        let notices = items.iter().filter_map(|r| {
            let Canon::Str(status) = mget(r, "status")? else {
                return None;
            };
            let last = match mget(r, "refs") {
                Some(Canon::List(refs)) => match refs.last() {
                    Some(Canon::Str(id)) => Some(id.as_str()),
                    _ => None,
                },
                _ => None,
            };
            Some((status.as_str(), last))
        });
        (open_count, unread) = careerbrew_live::notify::notice_counts(notices, &feed_values);
        for r in &items {
            if let Some(row) = note_row(ctx, r, &unconfirmed, &targets)? {
                rows.push(row);
            }
        }
    }
    // Newest first, then open before closed, unread first, by priority (both stable).
    rows.sort_by_key(|a| std::cmp::Reverse(a.0));
    rows.sort_by_key(|r| (!OPEN.contains(&r.1.as_str()), r.1 != "new", -r.2));
    let today = crate::token::local_now(ctx).date_naive();
    let mut sent_today = 0;
    for p in &popups {
        let at = notice_time(ctx, mget(p, "at")?)?;
        sent_today += i64::from(crate::token::local_date_of(ctx, at) == today);
    }
    let values = effective_values(ctx)?;
    let enabled = careerbrew_vault::settings::opt_in(
        "notify_events",
        value_of(&values, "notify_events")?.as_bool(),
    );
    let quiet_hours = match value_of(&values, "notify_quiet_hours")? {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        _ => return None,
    };
    let Value::String(backend) = value_of(&values, "notify_backend")? else {
        return None;
    };
    let (kind, note) = notify_backend(backend)?;
    let clock = crate::token::local_now(ctx).format("%H:%M").to_string();
    let quiet_now = careerbrew_live::notify::quiet_at(&clock, &quiet_hours)?;
    let status = J::Obj(vec![
        ("enabled".into(), J::Bool(enabled)),
        (
            "min_priority".into(),
            num(int_of(&values, "notify_min_priority")?),
        ),
        ("quiet_hours".into(), J::Str(quiet_hours)),
        (
            "daily_cap".into(),
            num(int_of(&values, "notify_daily_cap")?),
        ),
        (
            "batch_minutes".into(),
            num(int_of(&values, "notify_batch_minutes")?),
        ),
        (
            "snooze_minutes".into(),
            num(int_of(&values, "notify_snooze_minutes")?),
        ),
        ("backend".into(), J::Str(backend.clone())),
        ("backend_kind".into(), J::Str(kind)),
        ("backend_note".into(), J::Str(note)),
        ("quiet_now".into(), J::Bool(quiet_now)),
        ("sent_today".into(), num(sent_today)),
        ("open".into(), num(open_count)),
        ("unread".into(), num(unread)),
    ]);
    Some(Ok(J::Obj(vec![
        (
            "items".into(),
            J::List(rows.into_iter().map(|r| r.3).collect()),
        ),
        ("status".into(), status),
    ])))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::json::dumps;

    #[test]
    fn stored_values_become_python_json() {
        let value = Canon::Map(vec![
            (Canon::Str("n".into()), Canon::Int(7.into())),
            (
                Canon::Str("l".into()),
                Canon::List(vec![Canon::Str("a".into()), Canon::Null]),
            ),
        ]);
        assert_eq!(
            dumps(&canon_to_j(&value).unwrap()),
            r#"{"n": 7, "l": ["a", null]}"#
        );
        assert!(canon_to_j(&Canon::Float(0.5)).is_none());
        assert!(canon_to_j(&Canon::Map(vec![(Canon::Int(1.into()), Canon::Null)])).is_none());
    }

    /// A context on `root`. `from_env` reads `CAREERBREW_HOME`, so this sets
    /// it for that one call and puts the old value back.
    pub(crate) fn context_at(root: &std::path::Path) -> Context {
        static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _held = ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let old = std::env::var_os("CAREERBREW_HOME");
        std::env::set_var("CAREERBREW_HOME", root);
        let ctx = Context::from_env();
        match old {
            Some(value) => std::env::set_var("CAREERBREW_HOME", value),
            None => std::env::remove_var("CAREERBREW_HOME"),
        }
        ctx.unwrap()
    }

    #[test]
    fn effective_rows_follow_the_settings_vectors() {
        // This data root holds no plugin lock.
        let ctx = context_at("/nonexistent-root".as_ref());
        let J::Obj(top) = effective(&ctx, &Canon::Map(Vec::new())).unwrap() else {
            panic!("not an object");
        };
        let J::List(rows) = &top[0].1 else {
            panic!("no rows");
        };
        let J::Obj(first) = &rows[0] else {
            panic!("a row is not an object");
        };
        let keys: Vec<&str> = first.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["key", "value", "source", "default", "help"]);
    }

    #[test]
    fn config_rows_layer_a_plugin_home() {
        let dir = tempfile::tempdir().unwrap();
        let write = |relative: &str, text: &str| {
            let path = dir.path().join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(".plaintext", "");
        write(
            "plugins.lock.json",
            r#"{"plugins":{"example-plugin":{"name":"example-plugin","version":"1"}}}"#,
        );
        write(
            "plugins/example-plugin/careerbrew-plugin.yaml",
            "name: example-plugin\nversion: '1'\nteam_settings: teams.yaml\nsettings_defaults: {work_start: '08:00', work_end: '16:00'}\n",
        );
        write(
            "plugins/example-plugin/teams.yaml",
            "team-a: {work_start: '07:30'}\n",
        );
        write("settings.yaml", "selected_team: team-a\n");
        let ctx = context_at(dir.path());
        let values = effective_values(&ctx).unwrap();
        let value = |key: &str| values.iter().find(|(k, _)| k == key).map(|(_, v)| v);
        assert_eq!(value("work_start"), Some(&json!("07:30")));
        assert_eq!(value("work_end"), Some(&json!("16:00")));
        assert_eq!(value("selected_team"), None);
    }

    #[test]
    fn isoformat_follows_python() {
        use chrono::TimeZone;
        let at = chrono::Utc
            .with_ymd_and_hms(2026, 11, 20, 10, 0, 0)
            .unwrap();
        assert_eq!(py_isoformat_utc(at), "2026-11-20T10:00:00+00:00");
        let at = at + chrono::Duration::microseconds(5);
        assert_eq!(py_isoformat_utc(at), "2026-11-20T10:00:00.000005+00:00");
    }

    #[test]
    fn a_field_reads_as_python_str() {
        let text = |body| text_field(&body, "key");
        assert_eq!(text(json!({})).as_deref(), Some(""));
        assert_eq!(text(json!({"key": 5})).as_deref(), Some("5"));
        assert_eq!(text(json!({"key": null})).as_deref(), Some("None"));
        assert_eq!(text(json!({"key": [5]})), None);
    }

    #[test]
    fn a_merge_key_gives_the_machine_role() {
        let root = std::env::temp_dir().join(format!("cb-views-role-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let ctx = context_at(&root);
        let asks = |text: &str| {
            std::fs::write(ctx.root.join("machine.yaml"), text).unwrap();
            personal(&ctx)
        };
        assert!(asks("base: &base {role: personal}\n<<: *base\n"));
        assert!(!asks("base: &base {role: corporate}\n<<: *base\n"));
        // Two merge keys stay closed: the strict reader takes one.
        assert!(!asks(
            "a: &a {role: personal}\nb: &b {role: corporate}\n<<: *a\n<<: *b\n"
        ));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
