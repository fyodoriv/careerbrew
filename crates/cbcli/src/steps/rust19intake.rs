//! US-129. Append new proofs in one locked write. Python owns merges,
//! snapshot files, cache indexes and input formats outside this subset.
use super::rust16::{out, pin_clock};
use super::rust24::{emit_json, quoted};
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_setup::value::{from_canon, to_canon};
use careerbrew_vault::{json_yaml::json_line, store::Store, transfer::Context};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;

pub const STEP: super::Step = super::Step {
    id: "rust-19intake",
    commands: &["work.proofs.save", "work.proofs.import"],
    run,
};

fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Intake reports counts and ids. Only the display commands show business text.
    let terms = ctx.say_terms()?;
    let vault = Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    if let Some(message) = bad_input(name, args)? {
        let failed = out(format!("error: {message} (breaks US-129)\n"), 2);
        return super::said(failed, &terms, super::Said::One);
    }
    let (action, verb, items) = match name {
        "work.proofs.save" => ("save", "saved", save_file(args.text("file")?)?),
        "work.proofs.import" => ("import", "imported", cache(&store, args.text("folder")?)?),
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
    let ids: Vec<_> = records.iter().map(|r| &r["id"]).collect();
    let added = ids.len();
    let text = if args.flag("json") {
        json_line(&to_canon(&json!({"added":added,"merged":0,"unchanged":0,"skipped":0,"snapshots":0,"retired":0,"ids":ids}))).ok()?
    } else {
        format!(
            "proofs {verb}: {added} added, 0 merged, 0 unchanged, 0 skipped; 0 new snapshot(s)\n"
        )
    };
    let path = ctx.root.join("work/proofs/records.jsonl");
    let result = careerbrew_vault::lock::with_lock(&path, || {
        let mut rows = store.read_jsonl(&path, false).ok()?;
        let mut known = HashSet::new();
        let mut urls = HashSet::new();
        // A shared URL may identify a corrected or multi-source proof.
        // Resolve any possible overlap in Python before appending anything.
        for r in rows.iter().map(from_canon).chain(records.iter().cloned()) {
            if !known.insert(r["id"].as_str()?.to_owned()) {
                return None;
            }
            for source in r["sources"].as_array()? {
                if !urls.insert(source["url"].as_str()?.to_owned()) {
                    return None;
                }
            }
        }
        rows.extend(records.iter().map(to_canon));
        if store.write_jsonl(&path, &rows).is_err() {
            return Some(super::rust14::cli_error(
                ctx,
                "work.proofs",
                "oserror",
                "could not save proofs",
            ));
        }
        emit_json(
            ctx,
            "work.proofs",
            &[
                ("action", quoted(action)),
                ("status", quoted("ok")),
                ("added", added.to_string()),
                ("merged", "0".into()),
                ("unchanged", "0".into()),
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
fn bad_input(name: &str, args: &Parsed) -> Option<Option<&'static str>> {
    if name == "work.proofs.import" {
        let folder = args.text("folder")?;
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
    let file = args.text("file")?;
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
    let mut data: Value = serde_json::from_str(&text).ok()?;
    // The save command reads JSON through the YAML loader.
    if careerbrew_setup::value::yaml_read(&text).ok()? != data {
        return None;
    }
    if data.is_object() {
        data = data.get_mut("proofs")?.take();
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
        if matches!(name, "index.json" | "index.yaml" | "index.yml") {
            return None;
        }
        if name.ends_with(".jsonl") {
            if !entry.file_type().ok()?.is_file() {
                return None;
            }
            paths.push(entry.path());
        }
    }
    paths.sort();
    let mut items = Vec::new();
    for path in paths {
        for line in store.read_text_nofollow(&path, false).ok()?.lines() {
            if !line.trim().is_empty() {
                items.push(serde_json::from_str(line).ok()?);
            }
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
    let mut sources = Vec::new();
    if let Some(list) = item.get("sources") {
        if item.get("url").is_some() {
            return None;
        }
        for s in list.as_array()? {
            if s.as_object()?.len() != 2 {
                return None;
            }
            sources.push(source(s)?);
        }
    } else if item.get("url").is_some() {
        sources.push(source(item)?);
    }
    let key = if sources.len() == 1 {
        format!("url:{}", sources[0]["url"].as_str()?)
    } else {
        let words = claim
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>();
        format!("claim:{}", words.join(" ").to_ascii_lowercase())
    };
    let id = format!("p{}", &careerbrew_sessions::digest(&key)[..10]);
    let judged = if verdict == "unjudged" { "" } else { now };
    Some(
        json!({"id":id,"key":key,"claim":claim,"project":text("project")?,"start":date,"end":date,
        "role":role,"status":status,"metric":metric,"metric_scope":scope,"co_owners":[],"sources":sources,
        "verdict":verdict,"round":round,"judged_at":judged,"saved_at":now,"updated_at":now,"history":[]}),
    )
}
