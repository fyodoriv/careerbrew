//! rust-28: the usual `work collect` run for GitHub sources (`cmd_work_collect`
//! with `evidence.collect`). Served in a plain-text home whose only sources
//! are `kind: gh` maps, with run pages off, no plugin, no connector and no
//! work feed. It runs `gh search prs` as `collect_gh` does, adds the new pull
//! requests to `work/evidence.jsonl` as `store.upsert_jsonl` appends them,
//! and prints the evidence line.
//!
//! It refuses (exit 64, Python runs it) when `gh` fails or prints a shape
//! this port does not spell the same way, when a stored row would be
//! replaced (Python rewrites the file), and when project memory notes could
//! be written (a terminal with `project_memory_sync` on).
use super::rust14::{get, read_yaml};
use super::rust16::{pin_clock, py_json};
use super::rust28c::{emit, F};
use super::Ctx;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::process::Command;

/// `evidence.KIND_TAGS`.
const KIND_TAGS: &[(&str, &[&str])] = &[
    ("fix", &["quality"]),
    ("feat", &["delivery"]),
    ("perf", &["quality", "impact"]),
    ("refactor", &["quality"]),
    ("docs", &["communication"]),
    ("test", &["quality"]),
    ("ci", &["tooling"]),
    ("chore", &[]),
];

/// The words `tags_for` looks for, and the tag each adds.
const WORD_TAGS: &[(&str, &str)] = &[
    ("incident", "ownership"),
    ("mentor", "leadership"),
    ("design", "design"),
    ("rfc", "design"),
    ("migrat", "impact"),
    ("latency", "impact"),
    ("review", "collaboration"),
];

/// `evidence.tags_for`.
fn tags_for(title: &str) -> Vec<String> {
    let low = title.to_lowercase();
    let head = low
        .split(':')
        .next()
        .unwrap_or("")
        .split('(')
        .next()
        .unwrap_or("")
        .trim();
    let mut tags: Vec<String> = KIND_TAGS
        .iter()
        .find(|(kind, _)| *kind == head)
        .map(|(_, tags)| tags.iter().map(|t| (*t).to_owned()).collect())
        .unwrap_or_default();
    for (word, tag) in WORD_TAGS {
        if low.contains(word) {
            tags.push((*tag).to_owned());
        }
    }
    tags.sort();
    tags.dedup();
    tags
}

/// The files this run reads or writes; any other file refuses.
fn file_ok(rel: &str) -> bool {
    matches!(
        rel,
        ".plaintext"
            | "settings.yaml"
            | "work/sources.yaml"
            | "work/evidence.jsonl"
            | "work/.evidence.jsonl.lock"
    ) || rel.starts_with("logs/")
}

fn home_ok(root: &Path, dir: &Path) -> Option<()> {
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if meta.file_type().is_symlink() {
            return None;
        }
        if meta.is_dir() {
            home_ok(root, &path)?;
            continue;
        }
        if !file_ok(path.strip_prefix(root).ok()?.to_str()?) {
            return None;
        }
    }
    Some(())
}

/// One `gh` source: its `--author` and `--limit` values.
fn source(item: &Canon) -> Option<(String, String)> {
    let Canon::Map(pairs) = item else {
        return None;
    };
    for (key, _) in pairs {
        if !matches!(key, Canon::Str(k) if k == "kind" || k == "author" || k == "limit") {
            return None;
        }
    }
    if !matches!(get(item, "kind"), Some(Canon::Str(kind)) if kind == "gh") {
        return None;
    }
    let author = match get(item, "author") {
        None => "@me".to_owned(),
        Some(Canon::Str(text)) => text.clone(),
        Some(_) => return None,
    };
    let limit = match get(item, "limit") {
        None => "200".to_owned(),
        Some(Canon::Int(n)) => n.to_string(),
        Some(Canon::Str(text)) => text.clone(),
        Some(_) => return None,
    };
    if author.contains('\0') || limit.contains('\0') {
        return None;
    }
    Some((author, limit))
}

/// `collect_gh` for one source: the rows, each a sorted list of (key,
/// spelled value), with its id. None when `gh` fails or prints a value
/// this port does not spell the same way.
/// One evidence row: its id and its sorted fields.
type Row = (String, Vec<(&'static str, String)>);

fn collect_gh(author: &str, limit: &str) -> Option<Vec<Row>> {
    let output = Command::new("gh")
        .args([
            "search",
            "prs",
            "--author",
            author,
            "--limit",
            limit,
            "--json",
            "number,title,url,createdAt,closedAt,state,repository,isDraft",
        ])
        .stdin(std::process::Stdio::inherit())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let parsed: Value = if text.is_empty() {
        Value::Array(Vec::new())
    } else {
        serde_json::from_str(&text).ok()?
    };
    let spell = |value: &Value| {
        let mut out = String::new();
        py_json(value, &mut out).map(|()| out)
    };
    let mut rows = Vec::new();
    for pr in parsed.as_array()? {
        let pr = pr.as_object()?;
        let repo = match pr.get("repository") {
            None | Some(Value::Null) => String::new(),
            Some(Value::Bool(false)) => String::new(),
            Some(Value::String(s)) if s.is_empty() => String::new(),
            Some(Value::Array(a)) if a.is_empty() => String::new(),
            Some(Value::Object(o)) => match o.get("nameWithOwner") {
                None => String::new(),
                Some(Value::String(s)) => s.clone(),
                Some(_) => return None,
            },
            Some(_) => return None,
        };
        let number = pr.get("number")?.as_i64()?;
        let title = pr.get("title")?.as_str()?;
        // Python's `strip` also drops U+001C..U+001F; `trim` keeps them.
        if title.chars().any(|c| ('\u{1c}'..='\u{1f}').contains(&c)) {
            return None;
        }
        let url = spell(pr.get("url")?)?;
        let at = spell(pr.get("createdAt")?)?;
        let state = spell(pr.get("state").unwrap_or(&Value::Null))?;
        let draft = matches!(pr.get("isDraft"), Some(Value::Bool(true)));
        let id = format!("pr:{repo}#{number}");
        let tags = Value::Array(tags_for(title).into_iter().map(Value::String).collect());
        rows.push((
            id.clone(),
            vec![
                ("at", at),
                ("draft", (if draft { "true" } else { "false" }).to_owned()),
                ("id", spell(&Value::String(id))?),
                ("kind", "\"pr\"".to_owned()),
                ("origin", "\"user\"".to_owned()),
                ("repo", spell(&Value::String(repo))?),
                ("state", state),
                ("tags", spell(&tags)?),
                ("title", spell(&Value::String(title.to_owned()))?),
                ("url", url),
            ],
        ));
    }
    Some(rows)
}

/// The stored rows' ids, or None when a row is one this port does not
/// read the same way, or an id is stored twice (Python rewrites the file).
fn stored(path: &Path) -> Option<Vec<(String, serde_json::Map<String, Value>)>> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let mut rows: Vec<(String, serde_json::Map<String, Value>)> = Vec::new();
    for line in text.split('\n') {
        if line.trim().is_empty() {
            continue;
        }
        // `str.splitlines` also breaks at these; `\n` alone is read here.
        if line.contains([
            '\r', '\u{0b}', '\u{0c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}',
            '\u{2029}',
        ]) {
            return None;
        }
        let Value::Object(row) = serde_json::from_str(line).ok()? else {
            return None;
        };
        let id = row.get("id")?.as_str()?.to_owned();
        if rows.iter().any(|(have, _)| *have == id) {
            return None;
        }
        rows.push((id, row));
    }
    Some(rows)
}

/// `store.upsert_jsonl`'s test on `VERSION_FIELDS` for a stored row and a
/// new one: Some(true) unchanged, Some(false) replaced, None when Python's
/// `==` could read the two values differently (a number).
fn unchanged(old: &serde_json::Map<String, Value>, new: &[(&str, String)]) -> Option<bool> {
    for key in [
        "kind",
        "title",
        "draft",
        "state",
        "merged_at",
        "feed_source",
    ] {
        let before = old.get(key).cloned().unwrap_or(Value::Null);
        if before.is_number() {
            return None;
        }
        let after = match new.iter().find(|(k, _)| *k == key) {
            Some((_, spelled)) => serde_json::from_str::<Value>(spelled).ok()?,
            None => Value::Null,
        };
        if after.is_number() {
            return None;
        }
        if before != after {
            return Some(false);
        }
    }
    Some(true)
}

/// The usual `work collect`; None refuses.
pub(super) fn work_collect(ctx: &Ctx) -> Option<Outcome> {
    let started = std::time::Instant::now();
    let root = ctx.root.as_path();
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    if context.store().encryption_enabled() || !root.join(".plaintext").is_file() {
        return None;
    }
    home_ok(root, root)?;
    let sources = read_yaml(root, "work/sources.yaml")?;
    let Some(Canon::List(items)) = get(&sources, "sources") else {
        return None;
    };
    let wanted: Vec<(String, String)> = items.iter().map(source).collect::<Option<_>>()?;
    let settings = pin_clock(root)?;
    let settings = match &settings {
        Value::Null => serde_json::Map::new(),
        Value::Object(map) => map.clone(),
        _ => return None,
    };
    let mut memory_sync = true;
    for (key, value) in &settings {
        match key.as_str() {
            "timezone" => {}
            "run_pages" if value == &Value::Bool(false) => {}
            "project_memory_sync" => memory_sync = value.as_bool()?,
            _ => return None,
        }
    }
    if settings.get("run_pages") != Some(&Value::Bool(false)) {
        return None;
    }
    // `_memory_notes` writes notes only when business text may show.
    if memory_sync && !super::rust16::business_hidden(ctx) {
        return None;
    }

    let path = root.join("work").join("evidence.jsonl");
    let have = stored(&path)?;
    let mut batch: Vec<(String, Vec<(&'static str, String)>)> = Vec::new();
    for (author, limit) in &wanted {
        for (id, row) in collect_gh(author, limit)? {
            match batch.iter_mut().find(|(have, _)| *have == id) {
                Some(slot) => slot.1 = row,
                None => batch.push((id, row)),
            }
        }
    }
    let at = careerbrew_feed::now_utc()
        .format("%Y-%m-%dT%H:%M:%S+00:00")
        .to_string();
    let mut added = Vec::new();
    for (id, row) in batch {
        match have.iter().find(|(have, _)| *have == id) {
            Some((_, old)) => {
                if !unchanged(old, &row)? {
                    return None;
                }
            }
            None => added.push(row),
        }
    }

    // Everything is read: now the writes and events, in Python's order.
    std::fs::create_dir_all(root.join("work")).ok()?;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("work").join(".evidence.jsonl.lock"))
        .ok()?;
    if !added.is_empty() {
        let mut text = String::new();
        for row in &added {
            text.push('{');
            let mut fields: Vec<(&str, String)> = row.clone();
            let mut stamp = String::new();
            crate::render::py_string(&at, &mut stamp);
            fields.push(("collected_at", stamp));
            fields.sort_by(|a, b| a.0.cmp(b.0));
            for (i, (key, value)) in fields.iter().enumerate() {
                if i > 0 {
                    text.push_str(", ");
                }
                crate::render::py_string(key, &mut text);
                text.push_str(": ");
                text.push_str(value);
            }
            text.push_str("}\n");
        }
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok()?;
        file.write_all(text.as_bytes()).ok()?;
    }
    let new = i64::try_from(added.len()).ok()?;
    let total = i64::try_from(have.len()).ok()? + new;
    emit(
        ctx,
        "work.collect",
        &[
            ("errors", F::I(0)),
            ("new", F::I(new)),
            ("status", F::S("ok")),
        ],
    );
    // `cli.main` adds `saves` for this command (time_saved.COMMAND_ACTION).
    let ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(0);
    emit(
        ctx,
        "cli.run",
        &[
            ("command", F::S("work.collect")),
            ("ms", F::I(ms)),
            ("saves", F::S("evidence")),
            ("status", F::S("ok")),
            ("via", F::S(ctx.env.caps.via)),
        ],
    );
    Some(Outcome {
        stdout: format!("evidence: {new} new, {total} total, 0 source error(s)\n"),
        stderr: String::new(),
        code: 0,
        emit_event: false,
    })
}
