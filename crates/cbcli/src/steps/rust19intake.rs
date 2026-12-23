//! US-129. Save and merge proofs in one locked write. Source snapshots
//! and cache indexes that reference separate source files still hand over.
use super::rust16::{out, pin_clock};
use super::rust24::{emit_json, quoted};
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_setup::value::{from_canon, to_canon};
use careerbrew_vault::{json_yaml::json_line, store::Store, transfer::Context};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

pub const STEP: super::Step = super::Step {
    id: "rust-19intake",
    commands: &["work.proofs.save", "work.proofs.import"],
    run,
};

fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Intake reports counts and ids. Only the display commands show business text.
    let argument = if name == "work.proofs.save" {
        args.text("file").filter(|file| *file != "-")?
    } else {
        args.text("folder")?
    };
    let path_arg = crate::events::expand_user(argument, std::env::var("HOME").ok())?;
    let terms = ctx.say_terms()?;
    let vault = Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    if let Some(message) = bad_input(name, &path_arg)? {
        let failed = out(format!("error: {message} (breaks US-129)\n"), 2);
        return super::said(failed, &terms, super::Said::One);
    }
    let (action, verb, items) = match name {
        "work.proofs.save" => ("save", "saved", save_file(&path_arg)?),
        "work.proofs.import" => ("import", "imported", cache(&store, &path_arg)?),
        _ => return None,
    };
    if items.is_empty() {
        return None;
    }
    pin_clock(&ctx.root)?;
    let now = careerbrew_teacher::now_local(&ctx.root)
        .to_utc()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    let records = items
        .iter()
        .map(|item| record(item, args, &now))
        .collect::<Option<Vec<_>>>()?;
    let path = ctx.root.join("work/proofs/records.jsonl");
    let result = careerbrew_vault::lock::with_lock(&path, || {
        let before = store.read_jsonl(&path, false).ok()?;
        let mut rows = before.iter().map(from_canon).collect::<Vec<_>>();
        // Refuse a representation we could not write back without changing it.
        for (original, row) in before.iter().zip(&rows) {
            if json_line(original).ok()? != json_line(&to_canon(row)).ok()? {
                return None;
            }
        }
        let counts = fold_records(&mut rows, records, &now)?;
        let Intake { added, merged, unchanged, retired, ids } = counts;
        let text = if args.flag("json") {
            json_line(&to_canon(&json!({"added":added,"merged":merged,"unchanged":unchanged,"skipped":0,"snapshots":0,"retired":retired,"ids":ids}))).ok()?
        } else {
            let mut text = format!(
                "proofs {verb}: {added} added, {merged} merged, {unchanged} unchanged, 0 skipped; 0 new snapshot(s)\n"
            );
            if retired != 0 {
                text.push_str(&format!("  {retired} of them stay retired: readers skip a retired proof\n"));
            }
            text
        };
        if added + merged != 0 {
            let rows = rows.iter().map(to_canon).collect::<Vec<_>>();
            if store.write_jsonl(&path, &rows).is_err() {
                return Some(super::rust14::cli_error(
                    ctx,
                    "work.proofs",
                    "oserror",
                    "could not save proofs",
                ));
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
                ("snapshots", "0".into()),
            ],
        );
        Some(out(text, 0))
    })
    .ok()??;
    if args.flag("json") && result.code == 0 {
        Some(result)
    } else {
        super::said(result, &terms, super::Said::One)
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
                .then_some("the file holds a list of proofs, or {proofs: [...]}")
        }
        Err(error) => {
            (error.kind() == std::io::ErrorKind::NotFound).then_some("cannot read the proofs file")
        }
    })
}

fn save_file(file: &str) -> Option<Vec<Value>> {
    if file == "-" || file.starts_with('~') || !Path::new(file).is_file() {
        return None;
    }
    let text = std::fs::read_to_string(file).ok()?;
    let data = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
    list_entries(from_canon(&data))
}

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

fn cache(store: &Store, folder: &str) -> Option<Vec<Value>> {
    if folder.starts_with('~') || folder.is_empty() {
        return None;
    }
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
            items.extend(list_entries(from_canon(&data))?);
        }
    }
    Some(items)
}

fn source(item: &Value) -> Option<Value> {
    let url = item.get("url")?.as_str()?;
    let fetched = item.get("fetched_at")?.as_str()?;
    let stamp = chrono::DateTime::parse_from_rfc3339(fetched).ok()?;
    if fetched.starts_with("0000")
        || stamp.timestamp_subsec_nanos() >= 1_000_000_000
        || stamp.to_rfc3339_opts(chrono::SecondsFormat::Secs, fetched.ends_with('Z')) != fetched
    {
        return None;
    }
    if !url.is_ascii() || url.len() > 2000 || url.bytes().any(|c| c <= b' ') {
        return None;
    }
    let rest = url.strip_prefix("https://")?.split('#').next()?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    if host.is_empty()
        || !host
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c))
        || path.contains('?')
    {
        return None;
    }
    let url = format!("https://{}/{path}", host.to_ascii_lowercase());
    Some(json!({"url":url.trim_end_matches('/'),"fetched_at":fetched,"snapshot":""}))
}

fn record(item: &Value, args: &Parsed, now: &str) -> Option<Value> {
    let fields = item.as_object()?;
    if let Some(value) = item.get("verdict") {
        let v = value.as_str()?;
        if v != v.trim() {
            return None;
        }
    }
    if fields.keys().any(|k| {
        !matches!(
            k.as_str(),
            "claim"
                | "project"
                | "date"
                | "role"
                | "status"
                | "verdict"
                | "round"
                | "url"
                | "fetched_at"
                | "sources"
                | "metric"
                | "metric_scope"
        )
    }) {
        return None;
    }
    let text = |k: &str| match item.get(k) {
        None => Some(""),
        Some(v) => v.as_str().map(str::trim),
    };
    let claim = text("claim")?;
    if claim.is_empty() || !claim.is_ascii() || item["claim"].as_str()?.len() > 2000 {
        return None;
    }
    let date = text("date")?;
    if !date.is_empty() {
        let day = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
        if date.len() != 10 || date.starts_with("0000") || day.to_string() != date {
            return None;
        }
    }
    let status = text("status")?;
    let role = text("role")?;
    let verdict = match text("verdict")? {
        "" => args.text("verdict").unwrap_or("unjudged"),
        v => v,
    };
    let round = match item.get("round") {
        Some(v) => v.as_i64()?,
        None => args.int("round").unwrap_or(0),
    };
    let metric = text("metric")?;
    let scope = text("metric_scope")?;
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
        || !matches!(role, "" | "led" | "co-led" | "executed")
        || !matches!(verdict, "pass" | "fail" | "unjudged")
        || (verdict == "pass" && (role.is_empty() || status.is_empty() || date.is_empty()))
        || (!metric.is_empty() && scope.is_empty())
    {
        return None;
    }
    let mut sources: Vec<Value> = Vec::new();
    if let Some(list) = item.get("sources") {
        if item.get("url").is_some() {
            return None;
        }
        for s in list.as_array()? {
            if s.as_object()?.len() != 2 {
                return None;
            }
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
    } else if item.get("url").is_some() {
        sources.push(source(item)?);
    }
    let key = if sources.len() == 1 {
        format!("url:{}", sources[0]["url"].as_str()?)
    } else {
        format!("claim:{}", normalized_claim(claim)?)
    };
    let id = proof_id(&key);
    let judged = if verdict == "unjudged" { "" } else { now };
    Some(
        json!({"id":id,"key":key,"claim":claim,"project":text("project")?,"start":date,"end":date,
        "role":role,"status":status,"metric":metric,"metric_scope":scope,"co_owners":[],"sources":sources,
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
    if !claim.is_ascii() {
        return None;
    }
    Some(
        claim
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase(),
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
        if fetched != previous && instant(fetched)? >= instant(previous)? {
            changes.push(
                json!({"at":now, "kind":"source", "field":"refetched", "old":{
                    "fetched_at":previous,"snapshot":old.get("snapshot")?
                }}),
            );
            old["fetched_at"] = source["fetched_at"].clone();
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
