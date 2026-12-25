//! US-129. Plan the proof merge and its snapshots before writing either store.
use super::rust16::{out, pin_clock};
use super::rust24::{emit_json, quoted};
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_setup::value::{from_canon, to_canon};
use careerbrew_vault::{json_yaml::json_line, store::Store, transfer::Context};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const STEP: super::Step = super::Step {
    id: "rust-19intake",
    commands: &["work.proofs.save", "work.proofs.import"],
    run,
};

fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let argument = if name == "work.proofs.save" {
        args.text("file")?
    } else {
        args.text("folder")?
    };
    let stdin = name == "work.proofs.save" && argument == "-";
    let path_arg = crate::events::expand_user(argument, std::env::var("HOME").ok())?;
    let terms = ctx.say_terms()?;
    let vault = Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    pin_clock(&ctx.root)?;
    let now = careerbrew_teacher::now_local(&ctx.root)
        .to_utc()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    let unsupported = |message: &str| out(format!("error: {message} (breaks US-129)\n"), 2);
    // Once stdin has been read, this invocation owns the input. The launcher
    // cannot give the same pipe data to Python a second time.
    let plan_and_write = || -> Option<Outcome> {
        let mut input = String::new();
        if stdin && std::io::stdin().read_to_string(&mut input).is_err() {
            return Some(unsupported("cannot read the proofs file"));
        }
        if !stdin {
            if let Some(message) = bad_input(name, &path_arg)? {
                return Some(unsupported(message));
            }
        }
        let (action, verb, items) = match name {
            "work.proofs.save" if stdin => {
                let data = match careerbrew_vault::json_yaml::yaml_read(&input) {
                    Ok(data) => data,
                    Err(_) => return Some(unsupported("the file is not JSON or YAML")),
                };
                let Some(items) = list_entries(from_canon(&data)) else {
                    return Some(unsupported(NO_PROOF_LIST));
                };
                ("save", "saved", items)
            }
            "work.proofs.save" => match save_file(&path_arg)? {
                Some(items) => ("save", "saved", items),
                None => return Some(unsupported(NO_PROOF_LIST)),
            },
            "work.proofs.import" => match cache(&store, &path_arg)? {
                Ok(items) => ("import", "imported", items),
                Err(message) => return Some(unsupported(message)),
            },
            _ => return None,
        };
        let mut records = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let Some(record) = record(item, args, &now) else {
                return stdin.then(|| {
                    let message = if !item.is_object() {
                        "a proof is a mapping with a claim"
                    } else if item
                        .get("claim")
                        .and_then(Value::as_str)
                        .is_none_or(|claim| claim.trim().is_empty())
                    {
                        "a proof needs a claim"
                    } else {
                        "check the proof fields and save it again"
                    };
                    unsupported(&format!("proof {}: {message}", index + 1))
                });
            };
            records.push(record);
        }
        let snapshots = plan_snapshots(ctx, &mut records)?;
        store_records(
            ctx,
            &store,
            (action, verb),
            args.flag("json"),
            records,
            snapshots,
            &now,
        )
    };
    let result = plan_and_write()
        .or_else(|| stdin.then(|| unsupported("could not save the proofs from standard input")))?;
    if args.flag("json") && result.code == 0 {
        Some(result)
    } else {
        super::said(result, &terms, super::Said::One)
    }
}

fn store_records(
    ctx: &Ctx,
    store: &Store,
    (action, verb): (&str, &str),
    json: bool,
    records: Vec<Value>,
    snapshots: BTreeMap<PathBuf, String>,
    now: &str,
) -> Option<Outcome> {
    let path = ctx.root.join("work/proofs/records.jsonl");
    let lock = careerbrew_vault::lock::lock_path(&path);
    if !super::record_state::usable(&ctx.root, &lock) {
        return None;
    }
    let io_failure =
        || super::rust14::cli_error(ctx, "work.proofs", "oserror", "could not save proofs");
    let existed = lock.is_file();
    let result = careerbrew_vault::lock::with_exact_lock(&lock, || {
        let before = store.read_jsonl(&path, false).ok()?;
        let mut rows = before.iter().map(from_canon).collect::<Vec<_>>();
        // Refuse a representation we could not write back without changing it.
        for (original, row) in before.iter().zip(&rows) {
            if json_line(original).ok()? != json_line(&to_canon(row)).ok()? {
                return None;
            }
        }
        let counts = fold_records(&mut rows, records, now)?;
        let new_snapshots = snapshots
            .into_iter()
            .filter(|(path, _)| super::rust24::absent(path))
            .collect::<Vec<_>>();
        let snapshot_count = new_snapshots.len();
        let Intake {
            added,
            merged,
            unchanged,
            retired,
            ids,
        } = counts;
        let text = if json {
            json_line(&to_canon(&json!({"added":added,"merged":merged,"unchanged":unchanged,"skipped":0,"snapshots":snapshot_count,"retired":retired,"ids":ids}))).ok()?
        } else {
            let mut text = format!(
                "proofs {verb}: {added} added, {merged} merged, {unchanged} unchanged, 0 skipped; {snapshot_count} new snapshot(s)\n"
            );
            if retired != 0 {
                text.push_str(&format!(
                    "  {retired} of them stay retired: readers skip a retired proof\n"
                ));
            }
            text
        };
        for (path, text) in new_snapshots {
            if store.write_text(&path, &text).is_err() {
                return Some(io_failure());
            }
        }
        if added + merged != 0 {
            let rows = rows.iter().map(to_canon).collect::<Vec<_>>();
            if store.write_jsonl(&path, &rows).is_err() {
                return Some(io_failure());
            }
        }
        emit_json(
            ctx,
            "work.proofs",
            &[
                ("action", quoted(action)),
                ("status", quoted("ok")),
                ("added", added.to_string()),
                ("merged", merged.to_string()),
                ("unchanged", unchanged.to_string()),
                ("skipped", "0".into()),
                ("snapshots", snapshot_count.to_string()),
            ],
        );
        Some(out(text, 0))
    });
    match result {
        Ok(outcome) if existed => outcome,
        Ok(outcome) => Some(outcome.unwrap_or_else(io_failure)),
        Err(_) => Some(io_failure()),
    }
}

/// `Some(message)` when Python refuses the input before it reads any proof.
/// `Some(None)` means the input goes on to the save.
fn bad_input(name: &str, path: &str) -> Option<Option<&'static str>> {
    if name == "work.proofs.import" {
        let folder = path;
        if folder.is_empty() || folder.starts_with('~') {
            return Some(None);
        }
        let missing = match std::fs::metadata(folder) {
            Ok(meta) => !meta.is_dir(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
            // Python raises on any other failure, such as no permission.
            Err(_) => return None,
        };
        return Some(missing.then_some("the evidence cache folder does not exist"));
    }
    let file = path;
    if file == "-" || file.is_empty() || file.starts_with('~') {
        return Some(None);
    }
    Some(match std::fs::read_to_string(file) {
        // One line of words is a YAML scalar, never a list or a mapping.
        Ok(text) => {
            let line = text.strip_suffix('\n').unwrap_or(&text);
            (!line.is_empty() && line.chars().all(|c| c == ' ' || c.is_ascii_alphabetic()))
                .then_some(NO_PROOF_LIST)
        }
        Err(error) => {
            (error.kind() == std::io::ErrorKind::NotFound).then_some("cannot read the proofs file")
        }
    })
}

/// The entries of a proofs file; `Some(None)` when it holds no list of them.
fn save_file(file: &str) -> Option<Option<Vec<Value>>> {
    if file == "-" || file.starts_with('~') || !Path::new(file).is_file() {
        return None;
    }
    let text = std::fs::read_to_string(file).ok()?;
    let data = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
    Some(list_entries(from_canon(&data)))
}

const NO_PROOF_LIST: &str = "the file holds a list of proofs, or {proofs: [...]}";
const LIST_KEYS: &[&str] = &["proofs", "claims", "entries", "items"];
const INDEX_NAMES: &[&str] = &["index.json", "index.yaml", "index.yml", "index.jsonl"];

fn list_entries(mut data: Value) -> Option<Vec<Value>> {
    if let Some(fields) = data.as_object_mut() {
        let key = LIST_KEYS
            .iter()
            .find(|&&name| fields.get(name).is_some_and(Value::is_array))?;
        data = fields.remove(*key)?;
    }
    match data {
        Value::Array(items) => Some(items),
        _ => None,
    }
}

fn cache(store: &Store, folder: &str) -> Option<Result<Vec<Value>, &'static str>> {
    if folder.starts_with('~') || folder.is_empty() {
        return None;
    }
    let canonical = Path::new(folder).canonicalize().ok()?;
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(folder).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name();
        let name = name.to_str()?;
        if INDEX_NAMES.contains(&name) {
            continue;
        }
        if name.ends_with(".jsonl") {
            if !entry.file_type().ok()?.is_file() {
                return None;
            }
            paths.push(entry.path());
        }
    }
    paths.sort();
    if let Some(index) = INDEX_NAMES
        .iter()
        .map(|name| Path::new(folder).join(name))
        .find(|path| path.is_file())
    {
        paths.insert(0, index);
    }
    if paths.is_empty() {
        return Some(Err("the folder has no index file (index.json, index.yaml or index.jsonl) and no *.jsonl file"));
    }
    let mut items = Vec::new();
    for path in paths {
        let text = store.read_text_nofollow(&path, false).ok()?;
        if path.extension().is_some_and(|ext| ext == "jsonl") {
            for line in careerbrew_policy::text::splitlines(&text) {
                if !careerbrew_policy::text::strip(line).is_empty() {
                    items.push(serde_json::from_str(line).ok()?);
                }
            }
        } else {
            let data = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
            items.extend(index_entries(from_canon(&data))?);
        }
    }
    let imported = items
        .into_iter()
        .map(|mut item| {
            let fields = item.as_object_mut()?;
            let listed = fields.remove("files").or_else(|| fields.remove("file"));
            fields.remove("file");
            let mut sources = fields
                .remove("sources")
                .map(|value| value.as_array().cloned())
                .unwrap_or_else(|| Some(Vec::new()))?;
            let mut imported = Vec::new();
            for source in sources.drain(..) {
                if source.get("file").or_else(|| source.get("path")).is_some() {
                    imported.push(cache_source(store, &canonical, &source, None)?);
                } else {
                    imported.push(source);
                }
            }
            if let Some(listed) = listed {
                let files = listed.as_array().cloned().unwrap_or_else(|| vec![listed]);
                for source in files {
                    imported.push(cache_source(store, &canonical, &source, fields.get("url"))?);
                }
            }
            if imported.is_empty() {
                return Some(item);
            }
            for key in [
                "url",
                "fetched_at",
                "fetched",
                "fetch_time",
                "snapshot",
                "content",
                "raw",
                "text",
                "body",
            ] {
                fields.remove(key);
            }
            fields.insert("sources".into(), json!(imported));
            Some(item)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Ok(imported))
}

fn index_entries(data: Value) -> Option<Vec<Value>> {
    if let Some(items) = list_entries(data.clone()) {
        return Some(items);
    }
    let all = data.as_object()?;
    let claims = ["proofs", "claims", "entries", "items"]
        .into_iter()
        .find_map(|key| all.get(key).and_then(Value::as_object))
        .unwrap_or(all);
    claims
        .iter()
        .map(|(claim, data)| {
            if let Some(fields) = data.as_object() {
                let mut fields = fields.clone();
                fields.entry("claim").or_insert_with(|| json!(claim));
                Some(Value::Object(fields))
            } else if data.is_string() || data.is_array() {
                Some(json!({"claim":claim,"files":data}))
            } else {
                None
            }
        })
        .collect()
}

const TEXT_FIELDS: &[&str] = &["snapshot", "content", "raw", "text", "body"];
const FETCH_FIELDS: &[&str] = &["fetched_at", "fetched", "fetch_time"];

fn cache_source(
    store: &Store,
    folder: &Path,
    source: &Value,
    default_url: Option<&Value>,
) -> Option<Value> {
    let name = source
        .as_str()
        .or_else(|| source.get("file").or_else(|| source.get("path"))?.as_str())?;
    let actual = folder.join(name).canonicalize().ok()?;
    if !actual.starts_with(folder) || !actual.is_file() {
        return None;
    }
    let text = store.read_text_nofollow(&actual, false).ok()?;
    let mut fields = serde_json::from_str::<Value>(&text)
        .ok()
        .filter(|inner| {
            (inner.get("url").or_else(|| inner.get("source_url"))).is_some()
                && TEXT_FIELDS
                    .iter()
                    .any(|key| inner.get(key).is_some_and(|value| !value.is_null()))
        })
        .and_then(|inner| inner.as_object().cloned())
        .unwrap_or_else(|| serde_json::Map::from_iter([("snapshot".into(), json!(text))]));
    if let Some(meta) = source.as_object() {
        fields.extend(
            meta.iter()
                .filter(|(key, _)| !matches!(key.as_str(), "file" | "path"))
                .map(|(key, value)| (key.clone(), value.clone())),
        );
    }
    let url = fields
        .get("url")
        .or_else(|| fields.get("source_url"))
        .or(default_url)?;
    let stamp = if let Some(value) = first_field(&fields, FETCH_FIELDS) {
        value.as_str()?.to_owned()
    } else {
        let modified = actual.metadata().ok()?.modified().ok()?;
        chrono::DateTime::<chrono::Utc>::from(modified)
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
    };
    Some(json!({"url":url, "fetched_at":stamp, "snapshot":first_field(&fields, TEXT_FIELDS)?}))
}

fn first_field<'a>(fields: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    keys.iter()
        .find_map(|key| fields.get(*key).filter(|value| !value.is_null()))
}

fn plan_snapshots(
    ctx: &Ctx,
    records: &mut [Value],
) -> Option<BTreeMap<std::path::PathBuf, String>> {
    let mut planned = BTreeMap::new();
    for record in records {
        for source in record["sources"].as_array_mut()? {
            let fields = source.as_object_mut()?;
            let Some(raw) = fields.remove("snapshot_text") else {
                continue;
            };
            let text = raw.as_str()?;
            let sha = careerbrew_sessions::digest(text);
            let path = ctx
                .root
                .join("work/proofs/snapshots")
                .join(format!("{sha}.txt"));
            if !super::record_state::usable(&ctx.root, &path) {
                return None;
            }
            fields.insert("snapshot".into(), json!(sha));
            planned.insert(path, text.to_owned());
        }
    }
    Some(planned)
}

fn source(item: &Value) -> Option<Value> {
    let fields = item.as_object()?;
    let url = fields
        .get("url")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .or_else(|| fields.get("source_url").and_then(Value::as_str))?;
    let url = careerbrew_policy::text::strip(url);
    let fetched = fetch_stamp(first_field(fields, FETCH_FIELDS)?)?;
    if url.is_empty()
        || url.chars().count() > 2000
        || url.chars().any(careerbrew_policy::text::is_space)
    {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https") {
        return None;
    }
    let rest = rest.split('#').next()?;
    let (location, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (host, path) = location.split_once('/').unwrap_or((location, ""));
    if host.is_empty()
        || !host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c))
    {
        return None;
    }
    let mut url = format!("{scheme}://{}/{path}", host.to_ascii_lowercase());
    url.truncate(url.trim_end_matches('/').len());
    if !query.is_empty() {
        url.push('?');
        url.push_str(query);
    }
    let mut row = json!({"url":url,"fetched_at":fetched,"snapshot":""});
    if let Some(value) = first_field(fields, TEXT_FIELDS) {
        let snapshot = match value {
            Value::String(text) => text.clone(),
            other => careerbrew_vault::json_yaml::json_compact_python(&to_canon(other)).ok()?,
        };
        if snapshot.chars().count() > 2_000_000 {
            return None;
        }
        row["snapshot_text"] = json!(snapshot);
    }
    Some(row)
}

fn fetch_stamp(value: &Value) -> Option<String> {
    use chrono::{DateTime, NaiveDate, NaiveDateTime, SecondsFormat, Utc};
    if let Some(stamp) = value.as_str() {
        let stamp = careerbrew_policy::text::strip(stamp);
        if stamp.is_empty() || stamp.starts_with("0000") {
            return None;
        }
        DateTime::parse_from_rfc3339(stamp)
            .or_else(|_| DateTime::parse_from_str(stamp, "%Y-%m-%dT%H:%M:%S%.f%z"))
            .is_ok()
            .then(|| stamp.to_owned())
            .or_else(|| {
                NaiveDateTime::parse_from_str(stamp, "%Y-%m-%dT%H:%M:%S%.f")
                    .is_ok()
                    .then(|| stamp.to_owned())
            })
            .or_else(|| {
                NaiveDate::parse_from_str(stamp, "%Y-%m-%d")
                    .is_ok()
                    .then(|| stamp.to_owned())
            })
    } else {
        let seconds = value.as_f64()?.floor();
        let utc = DateTime::<Utc>::from_timestamp(seconds as i64, 0)?;
        Some(utc.to_rfc3339_opts(SecondsFormat::Secs, false))
    }
}

fn date_window(value: Option<&Value>) -> Option<(String, String)> {
    use chrono::{Months, NaiveDate};
    let day = |value: &str| {
        let value = careerbrew_policy::text::strip(value);
        let day = NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?;
        (value.len() == 10 && !value.starts_with("0000") && day.to_string() == value)
            .then(|| day.to_string())
    };
    let Some(value) = value.filter(|v| !v.is_null() && v.as_str() != Some("")) else {
        return Some((String::new(), String::new()));
    };
    let (start, end) = match value {
        Value::Object(fields) => (
            day(fields.get("start")?.as_str()?)?,
            day(fields.get("end")?.as_str()?)?,
        ),
        Value::Array(dates) if dates.is_empty() => (String::new(), String::new()),
        Value::Array(dates) if dates.len() == 2 => {
            (day(dates[0].as_str()?)?, day(dates[1].as_str()?)?)
        }
        Value::String(date) => match careerbrew_policy::text::strip(date) {
            value if value.len() == 7 => {
                let start = day(&format!("{value}-01"))?;
                let first = NaiveDate::parse_from_str(&start, "%Y-%m-%d").ok()?;
                let last = first.checked_add_months(Months::new(1))?.pred_opt()?;
                (start, last.to_string())
            }
            value => match value.split_once("..") {
                Some((start, end)) => (day(start)?, day(end)?),
                None => (day(value)?, day(value)?),
            },
        },
        _ => return None,
    };
    (start <= end).then_some((start, end))
}

fn owner_names(value: Option<&Value>) -> Option<Vec<String>> {
    let names = match value {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(names)) => names.split(',').collect(),
        Some(Value::Array(names)) => names.iter().map(Value::as_str).collect::<Option<_>>()?,
        _ => return None,
    };
    let mut seen = BTreeSet::new();
    Some(
        names
            .into_iter()
            .map(careerbrew_policy::text::strip)
            .filter(|name| !name.is_empty() && seen.insert(*name))
            .map(str::to_owned)
            .collect(),
    )
}

fn proof_token(value: &str) -> String {
    let lower = careerbrew_policy::text::lower(careerbrew_policy::text::strip(value));
    let mut token = String::new();
    let mut separator = false;
    for ch in lower.chars() {
        if ch == '_' || careerbrew_policy::text::is_space(ch) {
            if !separator {
                token.push('-');
            }
            separator = true;
        } else {
            token.push(ch);
            separator = false;
        }
    }
    token
}

fn record(item: &Value, args: &Parsed, now: &str) -> Option<Value> {
    let fields = item.as_object()?;
    let text = |k: &str| match item.get(k) {
        None | Some(Value::Null) => Some(""),
        Some(v) => v.as_str().map(careerbrew_policy::text::strip),
    };
    let claim = text("claim")?;
    if claim.is_empty() || item["claim"].as_str()?.chars().count() > 2000 {
        return None;
    }
    let window = fields
        .get("window")
        .filter(|value| !value.is_null() && value.as_str() != Some(""));
    let (start, end) = date_window(window.or_else(|| fields.get("date")))?;
    let status = proof_token(text("status")?);
    let status = match status.as_str() {
        "proof-of-concept" => "poc",
        "review" => "in-review",
        "in-progress" => "draft",
        other => other,
    };
    let role = proof_token(text("role")?);
    let verdict = proof_token(match text("verdict")? {
        "" => args.text("verdict").unwrap_or("unjudged"),
        value => value,
    });
    let round = match item.get("round") {
        Some(v) if !v.is_null() => v.as_i64()?,
        _ => args.int("round").unwrap_or(0),
    };
    let metric_field = fields.get("metric");
    let metric = metric_field
        .filter(|v| !v.is_object())
        .or_else(|| metric_field?.get("value"));
    let metric = metric
        .filter(|v| !v.is_null())
        .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
        .unwrap_or_default();
    let scope = metric_field
        .and_then(|v| v.get("scope"))
        .and_then(Value::as_str)
        .filter(|scope| !scope.is_empty())
        .unwrap_or(text("metric_scope")?);
    let scope = if scope.is_empty() {
        text("scope")?
    } else {
        scope
    };
    let metric = careerbrew_policy::text::strip(&metric);
    let scope = careerbrew_policy::text::strip(scope);
    let owners = owner_names(
        fields
            .get("co_owners")
            .filter(|v| !v.is_null())
            .or_else(|| fields.get("co-owners")),
    )?;
    if round < 0
        || !matches!(
            status,
            "" | "shipped"
                | "merged"
                | "in-review"
                | "draft"
                | "poc"
                | "research"
                | "closed"
                | "open"
        )
        || !matches!(role.as_str(), "" | "led" | "co-led" | "executed")
        || !matches!(verdict.as_str(), "pass" | "fail" | "unjudged")
        || (verdict == "pass" && (role.is_empty() || status.is_empty() || start.is_empty()))
        || (!metric.is_empty() && scope.is_empty())
    {
        return None;
    }
    let mut sources: Vec<Value> = Vec::new();
    if let Some(list) = item.get("sources").filter(|v| !v.is_null()) {
        for s in list.as_array()? {
            let normalized = source(s)?;
            if let Some(existing) = sources
                .iter_mut()
                .find(|existing| existing["url"] == normalized["url"])
            {
                *existing = normalized;
            } else {
                sources.push(normalized);
            }
        }
    } else if item
        .get("url")
        .and_then(Value::as_str)
        .is_some_and(|url| !url.is_empty())
    {
        sources.push(source(item)?);
    }
    let key = if sources.len() == 1 {
        format!("url:{}", sources[0]["url"].as_str()?)
    } else {
        format!("claim:{}", normalized_claim(claim)?)
    };
    let id = proof_id(&key);
    let judged = if verdict == "unjudged" {
        String::new()
    } else if let Some(value) = item
        .get("judged_at")
        .filter(|v| !v.is_null() && v.as_str() != Some(""))
    {
        fetch_stamp(value)?
    } else {
        now.to_owned()
    };
    Some(
        json!({"id":id,"key":key,"claim":claim,"project":text("project")?,"start":start,"end":end,
        "role":role,"status":status,"metric":metric,"metric_scope":scope,"co_owners":owners,"sources":sources,
        "verdict":verdict,"round":round,"judged_at":judged,"saved_at":now,"updated_at":now,"history":[]}),
    )
}

#[derive(Default)]
struct Intake {
    added: usize,
    merged: usize,
    unchanged: usize,
    retired: usize,
    ids: Vec<String>,
}

fn normalized_claim(claim: &str) -> Option<String> {
    Some(
        careerbrew_policy::text::lower(claim)
            .split(|c: char| !careerbrew_policy::text::is_alnum(c) && c != '_')
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn proof_id(key: &str) -> String {
    format!("p{}", &careerbrew_sessions::digest(key)[..10])
}

fn urls(row: &Value) -> Option<BTreeSet<String>> {
    row["sources"]
        .as_array()?
        .iter()
        .map(|source| Some(source["url"].as_str()?.to_owned()))
        .collect()
}

fn history(row: &Value) -> Option<&[Value]> {
    match row.get("history") {
        None => Some(&[]),
        Some(Value::Array(entries)) if entries.iter().all(Value::is_object) => Some(entries),
        _ => None,
    }
}

fn claim_matches(row: &Value, claim: &str) -> Option<bool> {
    if normalized_claim(row["claim"].as_str()?)? == claim {
        return Some(true);
    }
    for entry in history(row)? {
        if entry["kind"] == "correct" && entry["field"] == "claim" {
            if let Some(old) = entry["old"].as_str() {
                if normalized_claim(old)? == claim {
                    return Some(true);
                }
            }
        }
    }
    Some(false)
}

/// Find the same proof before changing the record. A reused source may
/// support multiple separately judged claims.
fn target(rows: &[Value], new: &Value) -> Option<(String, Option<usize>)> {
    let new_urls = urls(new)?;
    let claim = normalized_claim(new["claim"].as_str()?)?;
    let mut key = new["key"].as_str()?.to_owned();
    let by_key = |key: &str| {
        let id = proof_id(key);
        rows.iter().position(|row| row["id"] == id)
    };
    let mut current = Vec::new();
    let mut corrected = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        if !new_urls.is_disjoint(&urls(row)?) {
            if normalized_claim(row["claim"].as_str()?)? == claim {
                current.push(index);
            } else if claim_matches(row, &claim)? {
                corrected.push(index);
            }
        }
    }
    let matches = if current.is_empty() {
        &corrected
    } else {
        &current
    };
    let mut found = by_key(&key);
    if let Some(index) = found {
        if new["verdict"] != "unjudged"
            && rows[index]["verdict"].as_str()? != "unjudged"
            && !claim_matches(&rows[index], &claim)?
        {
            key.push_str(&format!(" claim:{claim}"));
            found = by_key(&key);
        }
    }
    if let Some(index) = found.filter(|_| !new_urls.is_empty()) {
        let saved_urls = urls(&rows[index])?;
        let foreign = !saved_urls.is_empty() && saved_urls.is_disjoint(&new_urls);
        let outranked = !current.is_empty() && !current.contains(&index);
        let unclear = key.starts_with("claim:") && matches.len() > 1 && saved_urls != new_urls;
        if foreign || outranked || unclear {
            found = None;
        }
    }
    if found.is_none() {
        if matches.len() == 1 {
            found = matches.first().copied();
        } else {
            for index in matches {
                if urls(&rows[*index])? == new_urls {
                    found = Some(*index);
                    break;
                }
            }
        }
    }
    if found.is_none() && by_key(&key).is_some() {
        for url in new_urls {
            key.push_str(&format!(" url:{url}"));
        }
        found = by_key(&key);
    }
    Some((key, found))
}

fn corrected_fields(row: &Value) -> Option<HashSet<&str>> {
    let mut fields = HashSet::new();
    for item in history(row)? {
        if item["kind"] != "correct" {
            continue;
        }
        match item["field"].as_str()? {
            "when" => fields.extend(["start", "end"]),
            "co-owners" => {
                fields.insert("co_owners");
            }
            "metric-scope" => {
                fields.insert("metric_scope");
            }
            field => {
                fields.insert(field);
            }
        }
    }
    Some(fields)
}

fn instant(text: &str) -> Option<i64> {
    if text.is_empty() {
        return Some(i64::MIN);
    }
    Some(
        chrono::DateTime::parse_from_rfc3339(text)
            .ok()?
            .timestamp_micros(),
    )
}

fn merge_record(row: &mut Value, new: &Value, now: &str) -> Option<bool> {
    const MERGED: &[&str] = &[
        "claim",
        "start",
        "end",
        "project",
        "status",
        "role",
        "co_owners",
        "metric",
        "metric_scope",
    ];
    let pinned = corrected_fields(row)?;
    let unjudged = row["verdict"].as_str()? == "unjudged";
    let judged = new["judged_at"].as_str()?;
    let newer = !judged.is_empty()
        && (unjudged
            || instant(judged)? >= instant(row.get("judged_at").map_or(Some(""), Value::as_str)?)?);
    let rewrites = newer || unjudged;
    let reclaims = rewrites
        && !pinned.contains("claim")
        && normalized_claim(row["claim"].as_str()?)? != normalized_claim(new["claim"].as_str()?)?;
    let metric_pinned = pinned.contains("metric") || pinned.contains("metric_scope");
    let mut changes = Vec::new();
    for field in MERGED {
        let clear = reclaims && !(metric_pinned && matches!(*field, "metric" | "metric_scope"));
        if rewrites
            && !pinned.contains(field)
            && new[*field] != row[*field]
            && (clear || (new[*field] != "" && new[*field] != json!([])))
        {
            changes.push(json!({"at":now, "kind":"merge", "field":field, "old":row[*field]}));
        }
    }
    for change in &changes {
        let field = change["field"].as_str()?;
        row[field] = new[field].clone();
    }
    let sources = row["sources"].as_array_mut()?;
    for source in new["sources"].as_array()? {
        let Some(old) = sources.iter_mut().rfind(|old| old["url"] == source["url"]) else {
            sources.push(source.clone());
            changes.push(json!({"at":now, "kind":"source", "field":"added"}));
            continue;
        };
        let fetched = source["fetched_at"].as_str()?;
        let previous = old["fetched_at"].as_str()?;
        let snapshot = source["snapshot"].as_str()?;
        let previous_snapshot = old["snapshot"].as_str()?;
        if (fetched != previous || (!snapshot.is_empty() && snapshot != previous_snapshot))
            && instant(fetched)? >= instant(previous)?
        {
            changes.push(
                json!({"at":now, "kind":"source", "field":"refetched", "old":{
                    "fetched_at":previous,"snapshot":old.get("snapshot")?
                }}),
            );
            old["fetched_at"] = source["fetched_at"].clone();
            if !snapshot.is_empty() {
                old["snapshot"] = json!(snapshot);
            }
        }
    }
    if newer && (new["verdict"] != row["verdict"] || new["round"] != row["round"]) {
        changes.push(json!({"at":now,"kind":"verdict","old":{
            "verdict":row["verdict"],"round":row.get("round")?,"judged_at":row.get("judged_at").cloned().unwrap_or_else(|| json!(""))
        }}));
        for field in ["verdict", "round", "judged_at"] {
            row[field] = new[field].clone();
        }
    }
    if changes.is_empty() {
        return Some(false);
    }
    if row.get("history").is_none() {
        row["history"] = json!([]);
    }
    row["history"].as_array_mut()?.extend(changes);
    row["updated_at"] = json!(now);
    Some(true)
}

fn fold_records(rows: &mut Vec<Value>, incoming: Vec<Value>, now: &str) -> Option<Intake> {
    let mut known = HashSet::new();
    for row in rows.iter() {
        if !known.insert(row["id"].as_str()?) {
            return None;
        }
    }
    let mut counts = Intake::default();
    for mut new in incoming {
        let (key, found) = target(rows, &new)?;
        let index = if let Some(index) = found {
            let row = &mut rows[index];
            if merge_record(row, &new, now)? {
                counts.merged += 1;
            } else {
                counts.unchanged += 1;
            }
            match row.get("retired") {
                Some(Value::Bool(true)) => counts.retired += 1,
                Some(Value::Object(fields)) if !fields.is_empty() => counts.retired += 1,
                None | Some(Value::Bool(false) | Value::Null | Value::Object(_)) => {}
                _ => return None,
            }
            index
        } else {
            let id = proof_id(&key);
            new["key"] = json!(key);
            new["id"] = json!(id);
            rows.push(new);
            counts.added += 1;
            rows.len() - 1
        };
        let id = rows[index]["id"].as_str()?.to_owned();
        if !counts.ids.contains(&id) {
            counts.ids.push(id);
        }
    }
    Some(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: &str = "2026-11-20T08:00:00+00:00";
    const LATER: &str = "2026-11-20T09:00:00+00:00";

    fn judged(claim: &str, fetched: &str) -> Value {
        record(
            &json!({
                "claim": claim, "verdict": "pass", "date": "2026-11-19",
                "status": "shipped", "role": "led", "url": "https://example.com/item",
                "fetched_at": fetched,
            }),
            &Parsed::default(),
            fetched,
        )
        .unwrap()
    }

    #[test]
    fn a_refetch_keeps_the_corrected_claim_snapshot_and_retirement() {
        let mut saved = judged("Original claim", FIRST);
        let id = saved["id"].clone();
        saved["claim"] = json!("Corrected claim");
        saved["sources"][0]["snapshot"] = json!("synthetic-snapshot");
        saved["history"] = json!([{"at":FIRST,"kind":"correct","field":"claim","old":"Original claim","reason":"Synthetic review"}]);
        saved["retired"] = json!({"at":FIRST,"reason":"Synthetic retirement"});
        let mut rows = vec![saved];
        let item = judged("Original claim", LATER);
        let counts = fold_records(&mut rows, vec![item.clone(), item], LATER).unwrap();
        assert_eq!(
            (
                counts.added,
                counts.merged,
                counts.unchanged,
                counts.retired
            ),
            (0, 1, 1, 2)
        );
        assert_eq!(counts.ids, [id.as_str().unwrap()]);
        assert_eq!(rows[0]["claim"], "Corrected claim");
        assert_eq!(rows[0]["sources"][0]["snapshot"], "synthetic-snapshot");
        assert_eq!(rows[0]["history"][1]["field"], "refetched");
        assert_eq!(rows[0]["retired"]["reason"], "Synthetic retirement");
    }

    #[test]
    fn two_judged_claims_about_the_same_source_keep_two_ids() {
        let first = judged("Original claim", FIRST);
        let mut rows = vec![first.clone()];
        let counts = fold_records(&mut rows, vec![judged("Separate claim", LATER)], LATER).unwrap();
        assert_eq!((counts.added, counts.merged), (1, 0));
        assert_eq!(rows[0], first);
        assert_ne!(rows[0]["id"], rows[1]["id"]);
        assert_eq!(
            rows[1]["key"],
            "url:https://example.com/item claim:separate claim"
        );
    }
}
