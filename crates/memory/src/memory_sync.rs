//! Digest-based two-way project memory sync with owner-append preservation.

use crate::{
    digest, error, field, read_json, read_jsonl, read_text, research, strings, text, write_json,
    write_json_if_changed, Result,
};
use careerbrew_policy::text::{splitlines, strip};
use careerbrew_projects::{project_priority, projects};
use careerbrew_vault::canon::Canon;
use chrono::{DateTime, Duration, FixedOffset, SecondsFormat, TimeZone};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const NOTE_DAYS: i64 = 7;
const KEEP_DAYS: i64 = 60;
const MAX_NEW_SOURCES: usize = 20;
const OFF_BUSINESS: &str = "business reading is off here: no notes written (run it in your terminal, or a plugin sets agent_may_read_business)";
const OFF_SYNC: &str =
    "project_memory_sync is off (turn it on: careerbrew config set project_memory_sync true)";

pub fn enabled(root: &Path) -> Result<bool> {
    let settings = careerbrew_projects::read_yaml(root, "settings.yaml", json!({}))?;
    // Python's `bool()`: a missing key is on; 0, null and "" are off.
    Ok(field(&settings, "project_memory_sync")
        .is_none_or(|value| careerbrew_projects::truthy(Some(value))))
}

pub fn with_lock<T>(root: &Path, f: impl FnOnce() -> Result<T>) -> Result<T> {
    let path = root.join("work/memory-sync");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    careerbrew_vault::lock::with_lock(&path, f)?
}

fn path(root: &Path, memory: &str) -> PathBuf {
    let expanded = if memory == "~" || memory.starts_with("~/") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|home| home.join(memory.trim_start_matches("~/")))
            .unwrap_or_else(|| PathBuf::from(memory))
    } else {
        PathBuf::from(memory)
    };
    if expanded.is_absolute() {
        expanded
    } else {
        root.join(expanded)
    }
}

fn key(root: &Path, memory: &str) -> String {
    resolved(&path(root, memory)).to_string_lossy().into_owned()
}

/// `Path.resolve()` (not strict): the deepest part of the path that exists
/// resolved, and the rest joined on unchanged.
fn resolved(path: &Path) -> PathBuf {
    // A link to a missing file is followed too, as `Path.resolve()` does.
    careerbrew_vault::store::resolve(path).unwrap_or_else(|| path.to_path_buf())
}

/// `str.splitlines(keepends=True)`: the lines of [`splitlines`], each with its end.
fn keep_ends(text: &str) -> Vec<&str> {
    let mut starts = splitlines(text)
        .iter()
        .map(|line| line.as_ptr() as usize - text.as_ptr() as usize)
        .collect::<Vec<_>>();
    starts.push(text.len());
    starts.windows(2).map(|at| &text[at[0]..at[1]]).collect()
}

/// The store's own test of "inside the data folder", so a file is never
/// written around it in plain text (#2431).
fn inside(root: &Path, path: &Path) -> bool {
    use careerbrew_vault::store::on_disk;
    match (on_disk(root), on_disk(path)) {
        (Some(root), Some(path)) => path.starts_with(root),
        _ => true,
    }
}

fn read(root: &Path, path: &Path) -> Result<Option<String>> {
    if !path.is_file() {
        return Ok(None);
    }
    if inside(root, path) {
        return read_text(path);
    }
    // Python's `read_text` turns CRLF and a lone CR into LF.
    let text = String::from_utf8_lossy(&std::fs::read(path)?).replace("\r\n", "\n");
    Ok(Some(text.replace('\r', "\n")))
}

fn append_file(root: &Path, path: &Path, before: &str, section: &str) -> Result<()> {
    append_file_with(root, path, before, section, || Ok(()))
}

/// `before_replace` runs before a file in the data folder is replaced.
pub fn append_file_with(
    root: &Path,
    path: &Path,
    before: &str,
    section: &str,
    mut before_replace: impl FnMut() -> Result<()>,
) -> Result<()> {
    if inside(root, path) {
        // The person can save the file after `before` was read (#3023): add
        // to the text that is there now. `record` then keeps the old hash,
        // so the next run imports their edit.
        for _ in 0..3 {
            let latest = read(root, path)?;
            let text = format!("{}{section}", latest.as_deref().unwrap_or(before));
            if replace_inside(path, latest.as_deref(), &text, &mut before_replace)? {
                return Ok(());
            }
        }
        return Err(error("OSError", "the notes file keeps changing"));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)?;
    file.write_all(section.as_bytes())?;
    Ok(())
}

/// Replace a file in the data folder only while it still holds `seen`
/// (#3035). `false` leaves it. A save between this last read and the rename
/// is still lost (docs/rust-migration.md).
fn replace_inside(
    path: &Path,
    seen: Option<&str>,
    text: &str,
    before_replace: impl FnOnce() -> Result<()>,
) -> Result<bool> {
    let mut hook = Ok(());
    let wrote = crate::context()?
        .store()
        .write_text_checked(path, text, |reader| {
            hook = before_replace();
            hook.is_ok()
                && matches!(reader.read_text(path, None, false), Ok(now) if now.as_deref() == seen)
        })?;
    hook?;
    Ok(wrote)
}

fn rewrite(root: &Path, path: &Path, old: &str, new: &str) -> Result<bool> {
    rewrite_with_storage(root, path, old, new, || Ok(()))
}

/// A memory file outside the data root that is not UTF-8. `read` shows it
/// with replacement characters, so writing that text back would damage it.
fn not_utf8(root: &Path, path: &Path) -> bool {
    !inside(root, path)
        && std::fs::read(path).is_ok_and(|bytes| std::str::from_utf8(&bytes).is_err())
}

fn rewrite_with_storage(
    root: &Path,
    path: &Path,
    old: &str,
    new: &str,
    before_replace: impl FnOnce() -> Result<()>,
) -> Result<bool> {
    if not_utf8(root, path) {
        return Ok(false);
    }
    let Some(now) = read(root, path)? else {
        return Ok(false);
    };
    if !now.starts_with(old) {
        return Ok(false);
    }
    let text = format!("{new}{}", &now[old.len()..]);
    if inside(root, path) {
        return replace_inside(path, Some(&now), &text, before_replace);
    }
    let mut file = tempfile::NamedTempFile::new_in(
        path.parent()
            .ok_or_else(|| error("OSError", "memory file has no parent"))?,
    )?;
    let mode = std::fs::metadata(path)?.permissions().mode() & 0o777;
    file.as_file()
        .set_permissions(std::fs::Permissions::from_mode(mode))?;
    file.write_all(text.as_bytes())?;
    before_replace()?;
    let latest = read(root, path)?
        .ok_or_else(|| error("OSError", "memory file disappeared before replacement"))?;
    if latest == now {
        // No intervening write.
    } else if latest.starts_with(&now) {
        file.write_all(&latest.as_bytes()[now.len()..])?;
    } else {
        return Ok(false);
    }
    file.persist(path).map_err(|error| error.error)?;
    Ok(true)
}

pub fn rewrite_external(root: &Path, path: &Path, old: &str, new: &str) -> Result<bool> {
    rewrite(root, path, old, new)
}

fn record(root: &Path, path: &Path, expected: &str, rec: &mut Value) -> Result<()> {
    if read(root, path)?.as_deref() == Some(expected) {
        rec["hash"] = json!(digest(expected));
    }
    Ok(())
}

type MemoryFiles = BTreeMap<String, (PathBuf, Vec<(String, String)>)>;

fn files(root: &Path) -> Result<MemoryFiles> {
    let mut out = MemoryFiles::new();
    for (name, project) in projects::load(root)?
        .as_object()
        .into_iter()
        .flat_map(|rows| rows.iter())
    {
        let memory = text(field(project, "memory"));
        if !memory.is_empty() && text(field(project, "archived_at")).is_empty() {
            out.entry(key(root, &memory))
                .or_insert_with(|| (path(root, &memory), Vec::new()))
                .1
                .push((name.clone(), memory));
        }
    }
    Ok(out)
}

fn line_id(line: &str) -> String {
    digest(strip(line))
}

fn key_line(note: &str) -> bool {
    Regex::new(r"(?i)\b(decid\w*|agreed|scope|deadline|due|launch|ship|blocked|risk|owner|action|todo|open question|\d{4}-\d{2}-\d{2})\b|\?\s*$").unwrap().is_match(note)
}

fn writer_line(kind: &str, note: &str) -> bool {
    let pattern = match kind {
        "work tools" => r"^\d{4}-\d{2}-\d{2} \S+: .*(?:<https?://\S+>|\([^()]*\))$",
        "tracker" => r"^(?:status: .*; updated [\d-]*(?:; due .*)?|child [A-Z][A-Z0-9]+-\d+: .*)$",
        "repo" => r"^(?:\d+ PR\(s\) updated, \d+ merged|PR #\d+ .*)$",
        "gdoc" => r"^(?:modified [\d-]*; \d+ new comment\(s\), \d+ open|comment: .*)$",
        "chat" => r"^(?:\d+ message\(s\) since the last check|https?://\S+)$",
        _ => {
            return note.chars().count() <= 200
                && note == note.trim_matches([' ', '-', '*', '#', '\t'])
                && key_line(note)
        }
    };
    Regex::new(pattern).unwrap().is_match(note)
}

fn seed_own(text: &str) -> BTreeSet<String> {
    let heading = Regex::new(r"^#{1,6}\s").unwrap();
    let section = Regex::new(
        r"^##\s+\d{4}-\d{2}-\d{2}\s+(?:(doc|tracker|repo|chat|memory|url)\s+(\S+)|(work tools):)",
    )
    .unwrap();
    let mut own = BTreeSet::new();
    let mut kind = String::new();
    for line in splitlines(text) {
        if heading.is_match(line) {
            kind.clear();
            if let Some(found) = section.captures(line) {
                let raw = found.get(1).map(|value| value.as_str()).unwrap_or("");
                let reference = found.get(2).map(|value| value.as_str()).unwrap_or("");
                kind = if raw == "doc" && !reference.contains('/') {
                    "gdoc".into()
                } else if raw.is_empty() {
                    "work tools".into()
                } else {
                    raw.into()
                };
                own.insert(line_id(line));
            }
        } else if !line.trim().is_empty() && !line.starts_with("- ") {
            kind.clear();
        } else if !kind.is_empty()
            && !line.trim().is_empty()
            && writer_line(&kind, line[2..].trim())
        {
            own.insert(line_id(line));
        }
    }
    own
}

// Older "pending" entries carried a copy count only for removals.
fn removal_keep(note: &Value) -> Option<u64> {
    match note[2].as_str()? {
        "remove" | "pending" => note[3].as_u64(),
        _ => None,
    }
}

fn adding(note: &Value) -> bool {
    note[2] == "add" || (note[2] == "pending" && removal_keep(note).is_none())
}

// Seeing a pending line prevents another append but never authorizes deletion.
fn unconfirmed(note: &Value) -> bool {
    adding(note) || note[2] == "seen"
}

fn own(rec: &Value, text: &str) -> BTreeSet<String> {
    let mut lines = if rec.get("own").is_some() {
        strings(rec.get("own")).into_iter().collect()
    } else {
        seed_own(text)
    };
    // Older pending records can lack ownership. Both preview and import skip their links.
    if let Some(notes) = rec["notes"].as_object() {
        for note in notes
            .values()
            .filter(|note| unconfirmed(note) || removal_keep(note).is_some())
        {
            if let Some(hash) = note[0].as_str() {
                lines.insert(hash.to_owned());
            }
        }
    }
    lines
}

fn wrote(rec: &mut Value, before: &str, section: &str) {
    let mut lines = own(rec, before);
    lines.extend(
        splitlines(section)
            .into_iter()
            .filter(|line| !line.trim().is_empty())
            .map(line_id),
    );
    rec["own"] = json!(lines.into_iter().collect::<Vec<_>>());
}

#[derive(Default)]
struct Parsed {
    refs: Vec<(String, String)>,
    links: Vec<String>,
    status: String,
}

fn push_ref(out: &mut Vec<(String, String)>, kind: &str, reference: String) {
    let item = (kind.to_owned(), reference);
    if !out.contains(&item) {
        out.push(item);
    }
}

#[test]
fn status_and_note_keep_no_partial_term() {
    let terms = vec!["Zorblatt".to_owned()];
    let line = format!("Status: {} Zorblatt", "q".repeat(195));
    let parsed = parse(&line, &BTreeSet::new(), &BTreeSet::new(), &terms).unwrap();
    let item = json!({"title":format!("{} Zorblatt", "q".repeat(155))});
    let note = note_line(Path::new("."), &item, &terms);
    for value in [parsed.status, note] {
        assert!(value.contains("qqqq") && !value.contains(&terms[0][..4]));
    }
}

fn parse(
    text: &str,
    tracked: &BTreeSet<String>,
    own: &BTreeSet<String>,
    terms: &[String],
) -> Result<Parsed> {
    let link = Regex::new(r#"https?://[^\s<>()\[\]{}"'`]+"#).unwrap();
    let key = Regex::new(r"(?i)^\s*(?:[-*+]\s+)?[*_]*(status|trackers?|channels?|links|related)[*_]*\s*:[*_]*\s*(.*?)\s*$").unwrap();
    let ticket = Regex::new(r"\b[A-Z][A-Z0-9]+-\d+\b").unwrap();
    let tracker_key = Regex::new(r"^[A-Z][A-Z0-9]+-\d+$").unwrap();
    let slug = Regex::new(r"[^a-z0-9]+").unwrap();
    let words = Regex::new(r"[,;|\s]+").unwrap();
    let channel = Regex::new(r"^#?[a-z0-9][a-z0-9._-]{0,79}$").unwrap();
    let mut out = Parsed::default();
    let mut bare = Vec::new();
    for line in splitlines(text)
        .into_iter()
        .filter(|line| !own.contains(&line_id(line)))
    {
        for found in link.find_iter(line) {
            let raw = found
                .as_str()
                .trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '_']);
            let (kind, reference) = research::detect(raw)?;
            push_ref(&mut out.refs, &kind, reference);
        }
        let rest = link.replace_all(line, " ");
        if let Some(found) = key.captures(line) {
            let name = found[1].to_lowercase();
            let value = found[2].to_owned();
            let value_without_links = link.replace_all(&value, " ");
            let values = words
                .split(&value_without_links)
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>();
            if name == "status" {
                let status = value.split_whitespace().collect::<Vec<_>>().join(" ");
                if !status.is_empty() {
                    out.status = careerbrew_policy::outputs::cut(&status, 200, terms);
                }
            } else if name.starts_with("tracker") {
                for word in values {
                    let upper = word.to_uppercase();
                    if tracker_key.is_match(&upper) {
                        push_ref(&mut out.refs, "tracker", upper);
                    }
                }
            } else if name.starts_with("channel") {
                for word in values {
                    let lower = word.to_lowercase();
                    if channel.is_match(&lower) {
                        push_ref(
                            &mut out.refs,
                            "chat",
                            format!("#{}", lower.trim_start_matches('#')),
                        );
                    }
                }
            } else {
                for word in values {
                    let slug = slug
                        .replace_all(&word.to_lowercase(), "-")
                        .trim_matches('-')
                        .to_owned();
                    if !slug.is_empty() && !out.links.contains(&slug) {
                        out.links.push(slug);
                    }
                }
            }
        }
        bare.extend(
            ticket
                .find_iter(&rest)
                .map(|found| found.as_str().to_owned()),
        );
    }
    let mut tracked = tracked.clone();
    tracked.extend(
        out.refs
            .iter()
            .filter(|(kind, _)| kind == "tracker")
            .map(|(_, reference)| reference.split('-').next().unwrap_or_default().to_owned()),
    );
    for reference in bare {
        if tracked.contains(reference.split('-').next().unwrap_or_default()) {
            push_ref(&mut out.refs, "tracker", reference);
        }
    }
    Ok(out)
}

#[derive(Default)]
struct Counts {
    sources: usize,
    proposed: usize,
    links: usize,
    status: usize,
}

/// `held`: an earlier import of this text left this proposal waiting.
fn apply(
    every: &mut Value,
    name: &str,
    memory: &str,
    found: Parsed,
    stamp: &str,
    held: &dyn Fn(&str, &str) -> bool,
) -> Counts {
    let known_projects = every
        .as_object()
        .map(|rows| rows.keys().cloned().collect::<BTreeSet<_>>())
        .unwrap_or_default();
    let project = &mut every[name];
    let have = project["sources"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|source| (text(field(source, "kind")), text(field(source, "ref"))))
        .collect::<BTreeSet<_>>();
    let waits = |kind: &str, reference: &str| {
        held(kind, reference)
            && project["proposed"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|item| {
                    text(field(item, "kind")) == kind && text(field(item, "ref")) == reference
                })
    };
    let new = found
        .refs
        .into_iter()
        .filter(|reference| !have.contains(reference) && !waits(&reference.0, &reference.1))
        .collect::<Vec<_>>();
    let add = new
        .iter()
        .take(MAX_NEW_SOURCES)
        .cloned()
        .collect::<Vec<_>>();
    let extra = new
        .iter()
        .skip(MAX_NEW_SOURCES)
        .cloned()
        .collect::<Vec<_>>();
    for (kind, reference) in &add {
        project["sources"]
            .as_array_mut()
            .expect("source list")
            .push(json!({"kind": kind, "ref": reference, "checked_at": null, "status": ""}));
    }
    // As Python: a project with no proposals gets no empty `proposed` key.
    let waiting = project["proposed"].as_array().cloned().unwrap_or_default();
    if !add.is_empty() && !waiting.is_empty() {
        let mut proposed = waiting;
        proposed
            .retain(|item| !add.contains(&(text(field(item, "kind")), text(field(item, "ref")))));
        project["proposed"] = Value::Array(proposed);
    }
    let known = project["proposed"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| (text(field(item, "kind")), text(field(item, "ref"))))
        .collect::<BTreeSet<_>>();
    let proposed = extra
        .into_iter()
        .filter(|item| !known.contains(item))
        .map(|(kind, reference)| json!({"kind": kind, "ref": reference, "via": "memory"}))
        .collect::<Vec<_>>();
    if !proposed.is_empty() {
        if project["proposed"].is_null() {
            project["proposed"] = Value::Array(Vec::new());
        }
        project["proposed"]
            .as_array_mut()
            .expect("proposal list")
            .extend(proposed.iter().cloned());
    }
    let existing_links = strings(project.get("links"));
    let links = found
        .links
        .into_iter()
        .filter(|link| {
            known_projects.contains(link) && link != name && !existing_links.contains(link)
        })
        .collect::<Vec<_>>();
    if !links.is_empty() {
        project["links"] = json!(existing_links
            .into_iter()
            .chain(links.iter().cloned())
            .collect::<Vec<_>>());
    }
    let sources = project["sources"].as_array_mut().expect("source list");
    let index = sources.iter().position(|source| {
        text(field(source, "kind")) == "memory" && text(field(source, "ref")) == memory
    });
    let index = match index {
        Some(index) => index,
        None => {
            sources
                .push(json!({"kind": "memory", "ref": memory, "checked_at": null, "status": ""}));
            sources.len() - 1
        }
    };
    sources[index]["checked_at"] = json!(stamp);
    sources[index]
        .as_object_mut()
        .expect("source object")
        .remove("stale_reason");
    let changed =
        !found.status.is_empty() && text(field(&sources[index], "status")) != found.status;
    if !found.status.is_empty() {
        sources[index]["status"] = json!(found.status);
    }
    Counts {
        sources: add.len(),
        proposed: proposed.len(),
        links: links.len(),
        status: usize::from(changed),
    }
}

/// Put what one notes file holds on the projects that use it.
fn import(
    every: &mut Value,
    users: &[(String, String)],
    content: &str,
    own: &BTreeSet<String>,
    stamp: &str,
    terms: &[String],
    held: &BTreeSet<String>,
) -> Result<Counts> {
    let mut total = Counts::default();
    let hash = digest(content);
    for (name, memory) in users {
        if every.get(name).is_none() {
            continue;
        }
        let tracked = every[name]["sources"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|source| text(field(source, "kind")) == "tracker")
            .map(|source| {
                text(field(source, "ref"))
                    .to_uppercase()
                    .split('-')
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect::<BTreeSet<_>>();
        let got = apply(
            every,
            name,
            memory,
            parse(content, &tracked, own, terms)?,
            stamp,
            &|kind, reference| held.contains(&mark(&hash, name, kind, reference)),
        );
        total.sources += got.sources;
        total.proposed += got.proposed;
        total.links += got.links;
        total.status += got.status;
    }
    Ok(total)
}

/// One proposal that an import of the text with digest `hash` leaves waiting.
fn mark(hash: &str, name: &str, kind: &str, reference: &str) -> String {
    digest(&format!("{hash} {name} {kind} {reference}"))
}

fn parse_into(
    root: &Path,
    key: &str,
    users: &[(String, String)],
    content: &str,
    state: &mut Value,
    stop: &mut dyn FnMut() -> Result<()>,
) -> Result<Counts> {
    let rec = state["files"]
        .get(key)
        .cloned()
        .unwrap_or_else(|| json!({}));
    let own = own(&rec, content);
    // Python reads a pinned time with no offset in the settings zone.
    let stamp = local_now(root)?
        .with_timezone(&chrono::Utc)
        .to_rfc3339_opts(SecondsFormat::Secs, false);
    let mut total = Counts::default();
    let terms = careerbrew_setup::redaction::terms_for_print(root)
        .map_err(careerbrew_projects::ProjectError::value)?;
    let mut rec = rec;
    let held = strings(rec.get("proposed_from")).into_iter().collect();
    projects::with_lock(root, || {
        let mut every = projects::load(root)?;
        total = import(&mut every, users, content, &own, &stamp, &terms, &held)?;
        // A stop after the save must not add, on the next run, what this one
        // only proposes (#3035): record those before the projects.
        let hash = digest(content);
        let left = users
            .iter()
            .flat_map(|(name, _)| {
                let waiting = every[name]["proposed"].as_array().into_iter().flatten();
                waiting.map(|item| {
                    let (kind, reference) = (field(item, "kind"), field(item, "ref"));
                    mark(&hash, name, &text(kind), &text(reference))
                })
            })
            .collect::<BTreeSet<_>>();
        if !left.is_empty() {
            rec["proposed_from"] = json!(left);
            let mut saved = read_state(root)?;
            saved["files"][key]["proposed_from"] = rec["proposed_from"].clone();
            write_json_if_changed(root, "work/memory-sync.json", &saved)?;
        }
        stop()?;
        projects::save(root, &every)?;
        stop()
    })?;
    rec["hash"] = json!(digest(content));
    let present = splitlines(content)
        .into_iter()
        .map(line_id)
        .collect::<BTreeSet<_>>();
    rec["own"] = json!(own.intersection(&present).cloned().collect::<Vec<_>>());
    state["files"][key] = rec;
    Ok(total)
}

fn empty_counts() -> Value {
    json!({"files": 0, "sources": 0, "proposed": 0, "links": 0, "status": 0, "errors": 0})
}

fn increment(out: &mut Value, key: &str, count: usize) {
    out[key] = json!(out[key].as_u64().unwrap_or(0) + count as u64);
}

fn catch_up(root: &Path, key: &str, text: Option<&str>, state: &mut Value) -> Result<()> {
    let Some(text) = text else { return Ok(()) };
    if !enabled(root)?
        || state["files"]
            .get(key)
            .and_then(|rec| rec.get("hash"))
            .and_then(Value::as_str)
            == Some(&digest(text))
    {
        return Ok(());
    }
    if let Some((_, users)) = files(root)?.get(key) {
        parse_into(root, key, users, text, state, &mut || Ok(()))?;
    }
    Ok(())
}

/// Python's `_state`: an empty or false record reads as none, and `files` is
/// there. Any other value that is no map fails, as Python's `setdefault` does.
fn read_state(root: &Path) -> Result<Value> {
    let mut state = read_json(root, "work/memory-sync.json", json!({"files": {}}))?;
    let empty = match &state {
        Value::Null => true,
        Value::Bool(value) => !value,
        Value::Number(value) => value.as_f64() == Some(0.0),
        Value::String(value) => value.is_empty(),
        Value::Array(value) => value.is_empty(),
        Value::Object(_) => false,
    };
    if empty {
        state = json!({});
    }
    let Some(fields) = state.as_object_mut() else {
        return Err(error("AttributeError", "the notes record is not a map"));
    };
    fields.entry("files").or_insert_with(|| json!({}));
    Ok(state)
}

/// True when `sync_out` would first parse an edit of the notes file
/// `memory` that careerbrew has not read yet (`catch_up`): the file exists
/// and its digest differs from the one recorded for it.
pub fn unread_edit(root: &Path, memory: &str) -> Result<bool> {
    if !enabled(root)? {
        return Ok(false);
    }
    let Some(text) = read(root, &path(root, memory))? else {
        return Ok(false);
    };
    let state = read_state(root)?;
    let recorded = state["files"]
        .get(key(root, memory))
        .and_then(|rec| rec.get("hash"))
        .and_then(Value::as_str);
    Ok(recorded != Some(digest(&text).as_str()))
}

/// Import one file's unread edit into `every`.
fn preview_one(
    root: &Path,
    state: &Value,
    key: &str,
    path: &Path,
    users: &[(String, String)],
    every: &mut Value,
) -> Result<()> {
    let Ok(Some(content)) = read(root, path) else {
        return Ok(());
    };
    let rec = state["files"]
        .get(key)
        .cloned()
        .unwrap_or_else(|| json!({}));
    if rec.get("hash").and_then(Value::as_str) != Some(&digest(&content)) {
        let own = own(&rec, &content);
        let terms = careerbrew_setup::redaction::terms_for_print(root)
            .map_err(careerbrew_projects::ProjectError::value)?;
        let held = strings(rec.get("proposed_from")).into_iter().collect();
        import(every, users, &content, &own, "", &terms, &held)?;
    }
    Ok(())
}

/// [`preview_in`] for the one memory file `memory`, so a damaged file of
/// another project changes nothing here.
pub fn preview_of(root: &Path, memory: &str) -> Result<Value> {
    let mut every = projects::load(root)?;
    if !enabled(root)? {
        return Ok(every);
    }
    let state = read_state(root)?;
    let wanted = key(root, memory);
    if let Some((path, users)) = files(root)?.get(&wanted) {
        preview_one(root, &state, &wanted, path, users, &mut every)?;
    }
    Ok(every)
}

/// The projects as [`sync_in`] would save them. It writes nothing. A damaged
/// record imports nothing, as there.
pub fn preview_in(root: &Path) -> Result<Value> {
    let mut every = projects::load(root)?;
    if !enabled(root)? {
        return Ok(every);
    }
    let Ok(state) = read_state(root) else {
        return Ok(every);
    };
    for (key, (path, users)) in files(root)? {
        preview_one(root, &state, &key, &path, &users, &mut every)?;
    }
    Ok(every)
}

pub fn sync_in(root: &Path) -> Result<Value> {
    sync_in_with(root, || Ok(()))
}

/// `stop` runs on each side of the save of the projects.
pub fn sync_in_with(root: &Path, mut stop: impl FnMut() -> Result<()>) -> Result<Value> {
    let mut out = empty_counts();
    if !enabled(root)? {
        return Ok(out);
    }
    with_lock(root, || {
        let mut state = read_state(root)?;
        let before = state.clone();
        for (key, (path, users)) in files(root)? {
            let text = match read(root, &path) {
                Ok(text) => text,
                Err(_) => {
                    increment(&mut out, "errors", 1);
                    continue;
                }
            };
            let Some(text) = text else { continue };
            if state["files"]
                .get(&key)
                .and_then(|rec| rec.get("hash"))
                .and_then(Value::as_str)
                == Some(&digest(&text))
            {
                continue;
            }
            increment(&mut out, "files", 1);
            let got = parse_into(root, &key, &users, &text, &mut state, &mut stop)?;
            for (name, count) in [
                ("sources", got.sources),
                ("proposed", got.proposed),
                ("links", got.links),
                ("status", got.status),
            ] {
                increment(&mut out, name, count);
            }
        }
        if state != before {
            write_json_if_changed(root, "work/memory-sync.json", &state)?;
        }
        Ok(out)
    })
}

// The zone warning is printed once per process; that rule lives in `zone`.
pub use careerbrew_projects::zone::{astimezone_zone, local_zone, system_zone};

pub fn local_naive(
    zone: chrono_tz::Tz,
    naive: chrono::NaiveDateTime,
) -> Option<DateTime<FixedOffset>> {
    match zone.from_local_datetime(&naive) {
        chrono::LocalResult::Single(local) => Some(local.fixed_offset()),
        chrono::LocalResult::Ambiguous(first, _) => Some(first.fixed_offset()),
        chrono::LocalResult::None => {
            // Python's fold=0 uses the offset before a DST gap. Probe a bounded
            // three hours back, then apply that offset to the supplied time.
            for minutes in 1..=180 {
                let earlier = naive - Duration::minutes(minutes);
                let existing = match zone.from_local_datetime(&earlier) {
                    chrono::LocalResult::Single(local) => Some(local),
                    chrono::LocalResult::Ambiguous(first, _) => Some(first),
                    chrono::LocalResult::None => None,
                };
                if let Some(existing) = existing {
                    let offset = *existing.fixed_offset().offset();
                    return offset.from_local_datetime(&naive).single();
                }
            }
            None
        }
    }
}

/// Python's `_when`: `datetime.fromisoformat` of the stripped text, a naive
/// time in the settings zone. A date alone and a time without seconds count.
fn parse_when(root: &Path, value: &str) -> Option<DateTime<FixedOffset>> {
    let value = careerbrew_policy::text::strip(value).replace('Z', "+00:00");
    let (naive, offset) = careerbrew_vault::clock::parse(&value).ok()?;
    let zone = local_zone(root);
    match offset {
        Some(offset) => offset
            .from_local_datetime(&naive)
            .single()
            .map(|aware| aware.with_timezone(&zone).fixed_offset()),
        None => local_naive(zone, naive),
    }
}

pub fn local_time(root: &Path, value: &str) -> Option<String> {
    parse_when(root, value).map(|when| when.to_rfc3339())
}

fn local_now(root: &Path) -> Result<DateTime<FixedOffset>> {
    let zone = local_zone(root);
    if let Some(pinned) = careerbrew_vault::clock::text() {
        // Python calendar.now returns an aware pinned value unchanged; only
        // a naive value receives the current local zone.
        let invalid = || error("ValueError", "invalid CAREERBREW_NOW");
        let (naive, offset) = careerbrew_vault::clock::parse(&pinned).map_err(|_| invalid())?;
        return match offset {
            Some(offset) => offset.from_local_datetime(&naive).single(),
            None => local_naive(zone, naive),
        }
        .ok_or_else(invalid);
    }
    Ok(chrono::Utc::now().with_timezone(&zone).fixed_offset())
}

pub fn aliases(id: &str) -> BTreeSet<String> {
    static SLACK_MESSAGE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^slack:[^:]+:(\d+\.\d+)$").unwrap());
    SLACK_MESSAGE
        .captures(id)
        .map(|found| BTreeSet::from([format!("slack:{}", &found[1])]))
        .unwrap_or_default()
}

/// Python's string form of a JSON value, with repr for nested strings.
fn evidence_text(value: &Canon, nested: bool) -> String {
    match value {
        Canon::Null => "None".into(),
        Canon::Bool(true) => "True".into(),
        Canon::Bool(false) => "False".into(),
        Canon::Int(value) => value.to_string(),
        Canon::Float(value) if *value == f64::INFINITY => "inf".into(),
        Canon::Float(value) if *value == f64::NEG_INFINITY => "-inf".into(),
        Canon::Float(value) => {
            careerbrew_vault::json_yaml::python_json_float(*value).to_lowercase()
        }
        Canon::Str(value) if nested => careerbrew_policy::approvals::py_repr(value),
        Canon::Str(value) | Canon::Date(value) | Canon::DateTime(value) => value.clone(),
        Canon::List(items) => format!(
            "[{}]",
            items
                .iter()
                .map(|item| evidence_text(item, true))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Canon::Map(fields) => format!(
            "{{{}}}",
            fields
                .iter()
                .map(|(key, val)| format!(
                    "{}: {}",
                    evidence_text(key, true),
                    evidence_text(val, true)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn candidates(root: &Path) -> Result<Vec<Value>> {
    let cut = local_now(root)? - Duration::days(NOTE_DAYS);
    let wall_clock = careerbrew_vault::clock::pinned().is_none_or(|(_, offset)| offset.is_none());
    let feed = read_jsonl(root, "work/feed/events.jsonl")?;
    let mut skip = feed
        .iter()
        .filter(|row| field(row, "personal") == Some(&Value::Bool(true)))
        .flat_map(|row| aliases(&text(field(row, "id"))))
        .collect::<BTreeSet<_>>();
    skip.extend(feed.iter().map(|row| text(field(row, "id"))));
    skip.extend(feed.iter().flat_map(|row| aliases(&text(field(row, "id")))));
    let mut out = Vec::new();
    for row in &feed {
        if field(row, "personal") != Some(&Value::Bool(true))
            && text(field(row, "triage")) != "noise"
        {
            out.push(json!({"id": text(field(row, "id")), "source": if text(field(row, "source")).is_empty() { "feed".into() } else { text(field(row, "source")) }, "title": text(field(row, "title")), "at": text(field(row, "at")), "url": text(field(row, "url")), "channel": text(field(row, "channel")), "team": row.get("team").cloned().unwrap_or_else(|| json!([]))}));
        }
    }
    let context = crate::context()?;
    for row in context
        .store()
        .read_jsonl(&root.join("work/evidence.jsonl"), true)?
    {
        let Canon::Map(pairs) = row else {
            continue;
        };
        let raw = |key| {
            pairs.iter().find_map(|(name, value)| match name {
                Canon::Str(name) if name == key => Some(value),
                _ => None,
            })
        };
        let truth = |value: &Canon| match value {
            Canon::Null => false,
            Canon::Bool(value) => *value,
            Canon::Int(value) => value != &0.into(),
            Canon::Float(value) => *value != 0.0,
            Canon::Str(value) | Canon::Date(value) | Canon::DateTime(value) => !value.is_empty(),
            Canon::List(items) => !items.is_empty(),
            Canon::Map(items) => !items.is_empty(),
        };
        let item_text = |key| {
            raw(key)
                .filter(|value| truth(value))
                .map_or_else(String::new, |value| evidence_text(value, false))
        };
        let id = item_text("id");
        if !skip.contains(&id) && !raw("personal").is_some_and(truth) {
            skip.insert(id.clone());
            let source = item_text("kind");
            out.push(json!({
                "id": id,
                "source": if source.is_empty() { "evidence".into() } else { source },
                "title": item_text("title"),
                "at": item_text("at"),
                "url": item_text("url"),
                "repo": item_text("repo"),
            }));
        }
    }
    for item in &mut out {
        let when = parse_when(root, &text(field(item, "at")));
        item["when"] = when
            .map(|value| json!(value.to_rfc3339()))
            .unwrap_or(Value::Null);
    }
    let marked_work = feed
        .iter()
        .filter(|row| field(row, "marked") == Some(&Value::Bool(false)))
        .map(|row| text(field(row, "id")))
        .collect::<BTreeSet<_>>();
    out.retain_mut(|item| {
        let recent = parse_when(root, &text(field(item, "when"))).is_some_and(|when| {
            if wall_clock {
                when.naive_local() >= cut.naive_local()
            } else {
                when >= cut
            }
        });
        if !recent && !item["when"].is_null() && marked_work.contains(&text(field(item, "id"))) {
            item["restore_only"] = json!(true);
            return true;
        }
        recent
    });
    out.sort_by_key(|item| {
        (
            parse_when(root, &text(field(item, "when"))),
            text(field(item, "id")),
        )
    });
    Ok(out)
}

fn tickets(value: &str) -> BTreeSet<String> {
    Regex::new(r"\b[A-Z][A-Z0-9]+-\d+\b")
        .unwrap()
        .find_iter(value)
        .map(|found| found.as_str().to_owned())
        .collect()
}

pub fn score_item(item: &Value, project: &Value, globs: &[String]) -> usize {
    score_with_entries(item, project, globs, &[json!({"match": globs})])
}

fn score_with_entries(item: &Value, project: &Value, globs: &[String], entries: &[Value]) -> usize {
    let id = text(field(item, "id"));
    let url = text(field(item, "url"));
    let raw_title = text(field(item, "title"));
    let title = raw_title.to_lowercase();
    let repo = {
        let found = project_priority::repo_of(&id, &url);
        if found.is_empty() {
            text(field(item, "repo")).to_lowercase()
        } else {
            found.to_lowercase()
        }
    };
    let channel = text(field(item, "channel")).to_lowercase();
    let tickets = tickets(&format!("{raw_title} {url}"));
    let prefixes = tickets
        .iter()
        .map(|ticket| ticket.split('-').next().unwrap_or_default().to_owned())
        .collect::<BTreeSet<_>>();
    let keys = project_priority::keys(&raw_title, &repo, &url, "", entries);
    let mut best = 0usize;
    for source in project["sources"].as_array().into_iter().flatten() {
        let kind = text(field(source, "kind"));
        let reference = text(field(source, "ref"));
        if reference.is_empty() {
            continue;
        }
        if kind == "tracker" {
            let upper = reference.to_uppercase();
            best = best.max(if tickets.contains(&upper) {
                3
            } else if prefixes.contains(upper.split('-').next().unwrap_or_default()) {
                1
            } else {
                0
            });
        } else if kind == "repo" && !repo.is_empty() {
            let lower = reference.to_lowercase();
            if repo == lower
                || (!repo.contains('/') && repo == lower.rsplit('/').next().unwrap_or_default())
            {
                best = best.max(2);
            }
        } else if kind == "chat" {
            if let Some(stripped) = reference.strip_prefix('#') {
                let name = stripped.to_lowercase();
                let pattern = Regex::new(&format!(
                    r"(?:^|[^\w-])#{}(?:$|[^\w-])",
                    regex::escape(&name)
                ))
                .unwrap();
                if channel == name || pattern.is_match(&title) {
                    best = best.max(2);
                }
            } else if Regex::new(&format!(
                r"/archives/{}(?:[/?]|$)",
                regex::escape(&reference)
            ))
            .unwrap()
            .is_match(&url)
                || id.starts_with(&format!("slack:{reference}:"))
            {
                best = best.max(2);
            }
        } else if kind == "doc" && !reference.contains('/') && url.contains(&reference) {
            best = best.max(2);
        } else if kind == "url"
            && !url.is_empty()
            && url
                .trim_end_matches('/')
                .starts_with(reference.trim_end_matches('/'))
        {
            if research::github_item(&reference).is_some() {
                let suffix = &url[reference.trim_end_matches('/').len()..];
                if !suffix.is_empty() && !suffix.starts_with(['/', '?', '#']) {
                    continue;
                }
            }
            best = best.max(2);
        }
    }
    if !globs.is_empty() {
        let entry = json!({"name": "", "rank": 0, "match": globs});
        if project_priority::matching(&keys, &[entry]).is_some() {
            best = best.max(2);
        }
    }
    best
}

pub fn targets(item: &Value, every: &Value, globs: &BTreeMap<String, Vec<String>>) -> Vec<String> {
    // All configured projects determine which prefixes identify tickets.
    let entries = globs
        .values()
        .map(|patterns| json!({"match": patterns}))
        .collect::<Vec<_>>();
    let scores = every
        .as_object()
        .into_iter()
        .flat_map(|rows| rows.iter())
        .map(|(name, project)| {
            (
                name.clone(),
                score_with_entries(
                    item,
                    project,
                    globs.get(name).map(Vec::as_slice).unwrap_or(&[]),
                    &entries,
                ),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let best = scores.values().max().copied().unwrap_or(0);
    scores
        .into_iter()
        .filter(|(_, score)| *score > 0 && *score == best)
        .map(|(name, _)| name)
        .collect()
}

fn note_line(root: &Path, item: &Value, terms: &[String]) -> String {
    let when = parse_when(root, &text(field(item, "when")))
        .or_else(|| parse_when(root, &text(field(item, "at"))));
    let day = when
        .map(|value| value.date_naive().to_string())
        .unwrap_or_default();
    let title = text(field(item, "title"))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut title = careerbrew_policy::outputs::cut(&title, 160, terms);
    let team = strings(item.get("team"));
    if !team.is_empty() {
        title = format!("{}: {title}", team.join(", "));
    }
    let url = text(field(item, "url"));
    let link = if url.is_empty() {
        format!("({})", text(field(item, "id")))
    } else {
        format!("<{url}>")
    };
    format!("{day} {}: {title} {link}", text(field(item, "source")))
}

fn section(header: &str, lines: &[String]) -> String {
    format!(
        "\n## {header}\n\n{}",
        lines
            .iter()
            .map(|line| format!("- {line}\n"))
            .collect::<String>()
    )
}

fn header_for(names: &BTreeSet<String>) -> String {
    if names.contains("") {
        return String::new();
    }
    let kids = names.iter().cloned().collect::<Vec<_>>();
    format!(
        " (project{} {})",
        if kids.len() == 1 { "" } else { "s" },
        kids.join(", ")
    )
}

#[derive(Default)]
struct Work {
    path: PathBuf,
    projects: BTreeSet<String>,
    items: Vec<(String, Value)>,
    for_: BTreeMap<String, BTreeSet<String>>,
}

fn personal_ids(root: &Path) -> Result<BTreeSet<String>> {
    std::fs::create_dir_all(root.join("work/feed"))?;
    let feed = read_jsonl(root, "work/feed/events.jsonl")?;
    Ok(personal_marks(feed.iter()))
}

fn personal_marks<'a>(feed: impl Iterator<Item = &'a Value>) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    for row in feed {
        if field(row, "personal") == Some(&Value::Bool(true)) {
            let id = text(field(row, "id"));
            ids.insert(id.clone());
            ids.extend(aliases(&id));
        }
    }
    ids
}

fn empty_out() -> Value {
    json!({"notes": 0, "projects": 0, "removed": 0, "errors": 0, "reason": ""})
}

fn prune(cut: &str, notes: &mut Value, present: Option<&BTreeSet<String>>) {
    if let Some(map) = notes.as_object_mut() {
        map.retain(|_, value| {
            let day = value.get(1).and_then(Value::as_str).unwrap_or_default();
            day.is_empty()
                || day >= cut
                || value[0]
                    .as_str()
                    .is_some_and(|hash| present.is_none_or(|lines| lines.contains(hash)))
        });
    }
}

/// True when more than one open project writes to the notes file `key`.
/// Only then does a note keep the heading of its section (#3309): equal lines
/// of two projects must not be taken for each other. The heading is saved in
/// `headings`, beside `notes`: Python reads each note row as a pair.
fn shared(root: &Path, every: &Value, wanted: &str) -> bool {
    let users = every
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, row)| {
            let memory = projects::notes_path(every, name);
            text(field(row, "archived_at")).is_empty()
                && !memory.is_empty()
                && key(root, &memory) == wanted
        });
    users.take(2).count() > 1
}

// A row stopped mid-removal carries the heading of the section it was taken
// from. Every other row has its heading beside the rows.
fn heading_of<'a>(notes: &'a Value, saved_headings: &'a Value, id: &str) -> Option<&'a str> {
    notes[id][4]
        .as_str()
        .or_else(|| saved_headings[id].as_str())
}

// The confirmed note that owns the line under `heading`: the one written in
// that section, or one with no usable heading, as before headings were saved.
fn claim(
    confirmed: &mut Vec<String>,
    notes: &Value,
    heading: Option<&str>,
    saved_headings: &Value,
    headings: &BTreeSet<String>,
    named: &BTreeSet<String>,
) -> Option<String> {
    let saved = |id: &String| heading_of(notes, saved_headings, id);
    let at = confirmed
        .iter()
        .rposition(|id| saved(id).is_some() && saved(id) == heading)
        .or_else(|| {
            confirmed.iter().rposition(|id| match (saved(id), heading) {
                (Some(saved), Some(heading)) => {
                    !headings.contains(saved) && !named.contains(heading)
                }
                _ => true,
            })
        })?;
    Some(confirmed.remove(at))
}

// Known sections distinguish generated bullets from matching owner copies.
fn generated_sections(rec: &Value, text: &str) -> Vec<std::ops::Range<usize>> {
    let header = Regex::new(r"^## \d{4}-\d{2}-\d{2} work tools: \d+ new item\(s\)").unwrap();
    let heading = Regex::new(r"^ {0,3}#{1,2}(?:\s|$)").unwrap();
    let owned = own(rec, text);
    let lines = splitlines(text);
    let mut sections = Vec::new();
    let mut end = lines.len();
    for (index, line) in lines.iter().enumerate().rev() {
        if heading.is_match(line) {
            if header.is_match(line) && owned.contains(&line_id(line)) {
                sections.push(index..end);
            }
            end = index;
        }
    }
    sections
}

// Before either file write, save all affected digests together. On retry
// the current feed decision and the generated bullets decide the outcome.
fn stage_notes<'a>(
    root: &Path,
    state: &mut Value,
    key: &str,
    rec: &Value,
    changes: impl Iterator<Item = (&'a String, Value)>,
) -> Result<()> {
    let file = &mut state["files"][key];
    for key in ["own", "headings"] {
        if let Some(value) = rec.get(key) {
            file[key] = value.clone();
        }
    }
    for (id, note) in changes {
        file["notes"][id] = note;
    }
    write_json_if_changed(root, "work/memory-sync.json", state)?;
    Ok(())
}

pub fn sync_out(root: &Path, allowed: bool) -> Result<Value> {
    sync_out_with(root, allowed, |_| Ok(()))
}

pub fn sync_out_with(
    root: &Path,
    allowed: bool,
    observer: impl FnMut(&Path) -> Result<()>,
) -> Result<Value> {
    sync_out_inner(root, allowed, false, observer)
}

fn sync_out_inner(
    root: &Path,
    allowed: bool,
    can_report: bool,
    mut observer: impl FnMut(&Path) -> Result<()>,
) -> Result<Value> {
    let mut out = empty_out();
    // Reconcile pending removals even when new notes cannot be written.
    let (removed, kept) = forget_with(root, &personal_ids(root)?, true, can_report, &mut observer)?;
    out["removed"] = json!(removed);
    let mut review = String::new();
    for note in kept {
        if let KeptNote::ReviewCopy(message) = note {
            review.push_str(&format!("note: {message}\n"));
        }
    }
    if !review.is_empty() {
        out["review"] = json!(review);
    }
    if !enabled(root)? {
        out["reason"] = json!(OFF_SYNC);
        return Ok(out);
    }
    if !allowed {
        out["reason"] = json!(OFF_BUSINESS);
        return Ok(out);
    }
    let every = projects::load(root)?;
    let globs = project_priority::entries(root)?
        .into_iter()
        .map(|entry| (text(field(&entry, "name")), strings(field(&entry, "match"))))
        .collect::<BTreeMap<_, _>>();
    let mut plan = BTreeMap::<String, Work>::new();
    let mut refused = BTreeSet::<String>::new();
    for item in candidates(root)? {
        for name in targets(&item, &every, &globs) {
            if !text(field(&every[&name], "archived_at")).is_empty() {
                continue;
            }
            let memory = projects::notes_path(&every, &name);
            if memory.is_empty()
                || Path::new(&memory)
                    .file_name()
                    .is_some_and(|name| name == "MEMORY.md")
            {
                continue;
            }
            // `~user` would read the password database. Never treat it as
            // a folder of that name inside the data folder (#3023).
            if memory.starts_with('~') && memory != "~" && !memory.starts_with("~/") {
                refused.insert(name);
                continue;
            }
            let key = key(root, &memory);
            let work = plan.entry(key).or_insert_with(|| Work {
                path: path(root, &memory),
                ..Default::default()
            });
            work.projects.insert(name.clone());
            let id = text(field(&item, "id"));
            if !work.items.iter().any(|(existing, _)| existing == &id) {
                work.items.push((id.clone(), item.clone()));
            }
            work.for_.entry(id).or_default().insert(
                if text(field(&every[&name], "memory")).is_empty() {
                    name
                } else {
                    String::new()
                },
            );
        }
    }
    if !refused.is_empty() {
        increment(&mut out, "errors", refused.len());
        out["refused"] = json!(refused);
    }
    if plan.is_empty() {
        return Ok(out);
    }
    let header = format!("{} work tools", local_now(root)?.date_naive());
    let mut written = BTreeSet::new();
    let terms = careerbrew_setup::redaction::terms_for_print(root)
        .map_err(careerbrew_projects::ProjectError::value)?;
    with_lock(root, || {
        let mut state = read_state(root)?;
        // A new personal mark can finish while this plan waits for the lock.
        let feed = read_jsonl(root, "work/feed/events.jsonl")?
            .into_iter()
            .map(|row| (text(field(&row, "id")), row))
            .collect::<BTreeMap<_, _>>();
        let oldest = (local_now(root)? - Duration::days(KEEP_DAYS)).date_naive();
        let personal = personal_marks(feed.values());
        let cutoff = oldest.to_string();
        for (key, mut work) in plan {
            let mut rec = state["files"]
                .get(&key)
                .cloned()
                .unwrap_or_else(|| json!({}));
            let mut notes = rec.get("notes").cloned().unwrap_or_else(|| json!({}));
            // A restored line must survive the same pruning as its tracking record.
            prune(&cutoff, &mut notes, None);
            work.items.retain(|(id, item)| {
                let current = feed.get(id);
                if personal.contains(id) || !aliases(id).is_disjoint(&personal) {
                    return false;
                }
                item["restore_only"] != true
                    || (current.is_some_and(|row| {
                        row["marked"] == false
                            && row["personal"] == false
                            && row["at"] == item["at"]
                    }) && parse_when(root, &text(field(item, "when")))
                        .is_some_and(|when| when.date_naive() >= oldest)
                        && notes
                            .get(digest(id))
                            .is_some_and(|note| note[0].is_null() || adding(note)))
            });
            if work.items.is_empty() {
                continue;
            }
            let result = (|| -> Result<()> {
                let before = read(root, &work.path)?;
                catch_up(root, &key, before.as_deref(), &mut state)?;
                if let Some(current) = state["files"].get(&key).cloned() {
                    rec = current;
                }
                notes = rec.get("notes").cloned().unwrap_or(notes);
                let present = splitlines(before.as_deref().unwrap_or_default())
                    .into_iter()
                    .map(|line| strip(line).to_owned())
                    .collect::<BTreeSet<_>>();
                let mut groups = BTreeMap::<String, Vec<String>>::new();
                let hashes: BTreeSet<_> = present.iter().map(|line| digest(line)).collect();
                let mut pending = Map::new();
                let mut tags = BTreeMap::new();
                for (id, item) in &work.items {
                    let id_digest = digest(id);
                    let old = notes.get(&id_digest);
                    if let Some(note) = old.filter(|note| adding(note)) {
                        if note[0].as_str().is_some_and(|h| hashes.contains(h)) {
                            notes[id_digest] = json!([note[0], note[1], "seen"]);
                            continue;
                        }
                    } else if old.is_some_and(|note| {
                        !note[0].is_null()
                            || feed.get(id).is_none_or(|row| row["personal"] != false)
                    }) {
                        continue;
                    }
                    let line = note_line(root, item, &terms);
                    if present.contains(&format!("- {line}")) {
                        continue;
                    }
                    let day = parse_when(root, &text(field(item, "when")))
                        .map(|when| when.date_naive().to_string())
                        .unwrap_or_default();
                    let hash = digest(&format!("- {line}"));
                    let tag = header_for(&work.for_[id]);
                    tags.insert(id_digest.clone(), tag.clone());
                    pending.insert(id_digest, json!([hash, day]));
                    groups.entry(tag).or_default().push(line);
                }
                if !groups.is_empty() {
                    let keeps_heading = shared(root, &every, &key);
                    for (id, tag) in &tags {
                        if keeps_heading {
                            let count = groups[tag].len();
                            let title = format!("{header}: {count} new item(s){tag}");
                            rec["headings"][id] = json!(line_id(&format!("## {title}")));
                        } else if let Some(map) =
                            rec.get_mut("headings").and_then(Value::as_object_mut)
                        {
                            map.remove(id);
                        }
                    }
                    let section_text = groups
                        .iter()
                        .map(|(tag, lines)| {
                            section(
                                &format!("{header}: {} new item(s){tag}", lines.len()),
                                lines,
                            )
                        })
                        .collect::<String>();
                    wrote(
                        &mut rec,
                        before.as_deref().unwrap_or_default(),
                        &section_text,
                    );
                    let changes = pending
                        .iter()
                        .map(|(id, note)| (id, json!([note[0], note[1], "add"])));
                    stage_notes(root, &mut state, &key, &rec, changes)?;
                    observer(&work.path)?;
                    append_file(
                        root,
                        &work.path,
                        before.as_deref().unwrap_or_default(),
                        &section_text,
                    )?;
                    observer(&work.path)?;
                    record(
                        root,
                        &work.path,
                        &format!("{}{}", before.as_deref().unwrap_or_default(), section_text),
                        &mut rec,
                    )?;
                    increment(&mut out, "notes", groups.values().map(Vec::len).sum());
                    written.extend(work.projects.iter().cloned());
                }
                // Only this successful append can settle its own additions.
                // A later match anywhere in the file may be the owner's copy.
                for (id, value) in pending {
                    notes[id] = value;
                }
                prune(&cutoff, &mut notes, Some(&hashes));
                if let Some(map) = rec.get_mut("headings").and_then(Value::as_object_mut) {
                    map.retain(|id, _| notes.get(id).is_some());
                }
                rec["notes"] = notes;
                state["files"][&key] = rec;
                Ok(())
            })();
            if result.is_err() {
                increment(&mut out, "errors", 1);
                // Python's `setdefault` calls ran before its `try`: the
                // file's record (with its notes, pruned) stays in the state.
                let mut entry = state["files"]
                    .get(&key)
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let mut notes = entry.get("notes").cloned().unwrap_or_else(|| json!({}));
                prune(&cutoff, &mut notes, None);
                entry["notes"] = notes;
                state["files"][&key] = entry;
            }
        }
        write_json_if_changed(root, "work/memory-sync.json", &state)?;
        Ok(())
    })?;
    out["projects"] = json!(written.len());
    Ok(out)
}

/// Remove the notes of every feed event marked personal, the first step of
/// `sync_out`. Returns the lines removed.
pub fn forget_personal(root: &Path) -> Result<usize> {
    forget(root, &personal_ids(root)?)
}

/// Remove the requested notes and finish pending removals in the same files.
pub fn forget(root: &Path, ids: &BTreeSet<String>) -> Result<usize> {
    Ok(forget_with(root, ids, false, false, &mut |_| Ok(()))?.0)
}

pub enum KeptNote {
    NotUtf8(String),
    MultipleMatches(String),
    ReviewCopy(String),
    Unchanged(String),
}

fn note_filename(root: &Path, path: &Path) -> String {
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    careerbrew_setup::redaction::terms_for_print(root)
        .map(|terms| careerbrew_policy::outputs::redact(&file, &terms))
        .unwrap_or_else(|_| "the notes file".into())
}

/// [`forget`] that also reports notes left for review or retry.
pub fn forget_reporting(root: &Path, ids: &BTreeSet<String>) -> Result<(usize, Vec<KeptNote>)> {
    forget_with(root, ids, false, true, &mut |_| Ok(()))
}

fn forget_with(
    root: &Path,
    ids: &BTreeSet<String>,
    resume_removals: bool,
    can_report: bool,
    observer: &mut impl FnMut(&Path) -> Result<()>,
) -> Result<(usize, Vec<KeptNote>)> {
    let mut left = Vec::new();
    if ids.is_empty() {
        // Skip the extra lock for an ordinary sync. Recheck under the lock
        // before acting on any unfinished removal.
        let pending = resume_removals
            && read_state(root)?["files"]
                .as_object()
                .into_iter()
                .flat_map(|files| files.values())
                .filter_map(|rec| rec["notes"].as_object())
                .any(|notes| notes.values().any(|note| removal_keep(note).is_some()));
        if !pending {
            return Ok((0, left));
        }
    }
    let mut removed = 0usize;
    with_lock(root, || {
        // Undo can change the mark while sync waits for the memory lock.
        let current = resume_removals.then(|| personal_ids(root)).transpose()?;
        let want = current
            .as_ref()
            .unwrap_or(ids)
            .iter()
            .map(|id| digest(id))
            .collect::<BTreeSet<_>>();
        let mut state = read_state(root)?;
        if state.get("files").is_none() {
            state["files"] = json!({});
        }
        let start = state.clone();
        let keys = state["files"]
            .as_object()
            .map(|rows| rows.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        for key in keys {
            let mut rec = state["files"][&key].clone();
            let mut notes = rec.get("notes").cloned().unwrap_or_else(|| json!({}));
            let mut hit = notes
                .as_object()
                .into_iter()
                .flat_map(|rows| rows.keys())
                .filter(|id| {
                    (want.contains(*id) && notes[*id].get(0) != Some(&Value::Null))
                        || removal_keep(&notes[*id]).is_some()
                })
                .cloned()
                .collect::<Vec<_>>();
            if hit.is_empty() || (!resume_removals && !hit.iter().any(|id| want.contains(id))) {
                continue;
            }
            // Replacing this file invalidates every staged fingerprint in it.
            // Resolve older marks (including Undo) against the same original.
            let mut also_personal = BTreeSet::new();
            if !resume_removals && hit.iter().any(|id| !want.contains(id)) {
                also_personal.extend(personal_ids(root)?.iter().map(|id| digest(id)));
            }
            // Neither a staged addition nor a later sighting proves ownership.
            let requested = hit.len();
            hit.retain(|id| !unconfirmed(&notes[id]));
            let mut review_copy = hit.len() != requested;
            let mut copies = BTreeMap::<String, Vec<String>>::new();
            for id in &hit {
                if let Some(hash) = notes[id][0].as_str() {
                    copies.entry(hash.to_owned()).or_default().push(id.clone());
                }
            }
            let path = PathBuf::from(&key);
            let mut deleted = BTreeMap::new();
            let mut cancelled = BTreeSet::new();
            let mut uncertain = BTreeSet::new();
            let reported = left.len();
            let result = (|| -> Result<bool> {
                if hit.is_empty() {
                    return Ok(true);
                }
                let Some(before) = read(root, &path)? else {
                    // No file means no line to remove. Forget the reference.
                    return Ok(true);
                };
                if not_utf8(root, &path) {
                    left.push(KeptNote::NotUtf8(note_filename(root, &path)));
                    return Ok(false);
                }
                catch_up(root, &key, Some(&before), &mut state)?;
                if let Some(current) = state["files"].get(&key).cloned() {
                    rec = current;
                }
                let mut lines = keep_ends(&before);
                // Both rewrite paths replace the file by rename. Even identical
                // text on a replacement file cannot prove we still own a line.
                let metadata = std::fs::metadata(&path)?;
                let fingerprint = |text: &str| {
                    digest(&format!(
                        "{}:{}:{}",
                        metadata.dev(),
                        metadata.ino(),
                        text.trim_end()
                    ))
                };
                // A heading edit can hide the section. Count the whole file
                // before deciding whether a digest is unique or absent.
                let sections = if rec.get("own").is_some() {
                    generated_sections(&rec, &before)
                } else {
                    Vec::new()
                };
                // Edits elsewhere need not block a retry in an intact section.
                let originals = sections
                    .iter()
                    .map(|s| (s.start, fingerprint(&lines[s.clone()].concat())))
                    .collect::<BTreeMap<_, _>>();
                let whole = std::cell::OnceCell::new();
                let mut positions = BTreeMap::<String, Vec<usize>>::new();
                for (index, line) in lines.iter().enumerate() {
                    let hash = line_id(line);
                    if copies.contains_key(&hash) {
                        positions.entry(hash).or_default().push(index);
                    }
                }
                let mut touched = BTreeSet::new();
                let headings = sections
                    .iter()
                    .map(|s| line_id(lines[s.start]))
                    .collect::<BTreeSet<_>>();
                let mut counts = BTreeMap::new();
                let mut ambiguous = false;
                for (hash, indexes) in positions {
                    // Equal bullets can belong to different events. Count all
                    // owners, even when only one of those events was marked.
                    let mut matching = sections
                        .iter()
                        .filter(|section| indexes.iter().any(|index| section.contains(index)));
                    if matching.nth(1).is_some() {
                        let generated = indexes
                            .iter()
                            .filter(|&index| sections.iter().any(|s| s.contains(index)))
                            .count();
                        let owners = notes
                            .as_object()
                            .into_iter()
                            .flat_map(|rows| rows.values())
                            .filter(|note| !unconfirmed(note) && note[0] == hash)
                            .count();
                        if generated > owners {
                            // A copied section can also match the fingerprint.
                            // Leave only these records pending, including Undo.
                            ambiguous = true;
                            hit.retain(|id| notes[id][0] != hash);
                            continue;
                        }
                    }
                    let total = indexes.len();
                    let mut remaining = total;
                    let ids = copies.remove(&hash).unwrap_or_default();
                    // A person may have removed their copy since we staged
                    // the rewrite. Resolve generated lines before counting.
                    let unique = total == 1
                        && ids
                            .iter()
                            .all(|id| removal_keep(&notes[id]).unwrap_or(0) == 0);
                    let (mut pending, mut confirmed): (Vec<_>, Vec<_>) = ids
                        .into_iter()
                        .partition(|id| removal_keep(&notes[id]).is_some());
                    let mut unmatched = false;
                    let named = notes
                        .as_object()
                        .into_iter()
                        .flatten()
                        .filter(|(_, note)| note[0] == hash)
                        .filter_map(|(id, _)| heading_of(&notes, &rec["headings"], id))
                        .map(str::to_owned)
                        .collect::<BTreeSet<_>>();
                    for index in indexes {
                        let section = sections.iter().find(|s| s.contains(&index));
                        if section.is_none() && !unique {
                            continue;
                        }
                        let original = section.map_or_else(
                            || whole.get_or_init(|| fingerprint(&before)),
                            |s| &originals[&s.start],
                        );
                        // A pending removal (including Undo) can claim only its
                        // original section. A confirmed event may own an equal
                        // line left behind after that rewrite already finished.
                        let owner = pending
                            .iter()
                            .position(|id| notes[id][5].as_str() == Some(original.as_str()))
                            .map(|at| pending.swap_remove(at))
                            .or_else(|| {
                                let heading = section.map(|s| line_id(lines[s.start]));
                                let heading = heading.as_deref();
                                claim(
                                    &mut confirmed,
                                    &notes,
                                    heading,
                                    &rec["headings"],
                                    &headings,
                                    &named,
                                )
                            });
                        let Some(id) = owner else {
                            unmatched = true;
                            continue;
                        };
                        if !want.contains(&id) && !also_personal.contains(&id) {
                            // Undo won before the rewrite. Keep the original bullet.
                            cancelled.insert(id);
                            continue;
                        }
                        deleted.insert(
                            id,
                            (section.map(|s| line_id(lines[s.start])), original.clone()),
                        );
                        lines[index] = "";
                        remaining -= 1;
                        if let Some(section) = section {
                            touched.insert(section.start);
                        }
                    }
                    if unmatched {
                        uncertain.extend(pending);
                    }
                    counts.insert(hash, remaining);
                }
                if ambiguous && can_report {
                    let file = note_filename(root, &path);
                    left.push(KeptNote::ReviewCopy(format!(
                        "Review {file}. Multiple sections match. Move your copy under a personal heading, then run `careerbrew work project sync`."
                    )));
                }
                for section in sections {
                    if touched.contains(&section.start)
                        && lines[section.start + 1..section.end]
                            .iter()
                            .all(|l| l.trim().is_empty())
                    {
                        lines[section].fill("");
                    }
                }
                // A finished rewrite may leave the person's copies behind.
                let total = hit.len();
                hit.retain(|id| {
                    if uncertain.contains(id) {
                        review_copy = true;
                        return can_report;
                    }
                    let remaining = counts
                        .get(&text(notes[id].get(0)))
                        .copied()
                        .unwrap_or_default();
                    if cancelled.contains(id) || deleted.contains_key(id) || remaining == 0 {
                        return true;
                    }
                    if remaining as u64 > removal_keep(&notes[id]).unwrap_or(0) {
                        return false;
                    }
                    // Only finish an uncertain removal when the caller can
                    // show the one-time warning. Silent sync leaves it pending.
                    let unknown_section = heading_of(&notes, &rec["headings"], id)
                        .is_none_or(|heading| !headings.contains(heading));
                    review_copy |= unknown_section;
                    !unknown_section || can_report
                });
                if can_report && hit.len() != total {
                    left.push(KeptNote::MultipleMatches(note_filename(root, &path)));
                }
                if deleted.is_empty() {
                    return Ok(true);
                }
                let new = lines.concat();
                let changes = deleted.iter().map(|(id, (heading, original))| {
                    let note = &notes[id];
                    let keep = counts[&text(note.get(0))];
                    (
                        id,
                        json!([note[0], note[1], "remove", keep, heading, original]),
                    )
                });
                stage_notes(root, &mut state, &key, &rec, changes)?;
                observer(&path)?;
                if !rewrite(root, &path, &before, &new)? {
                    return Ok(false);
                }
                observer(&path)?;
                removed += deleted.len();
                if enabled(root)? {
                    record(root, &path, &new, &mut rec)?;
                } else {
                    deleted.clear();
                }
                Ok(true)
            })();
            if result.unwrap_or(false) {
                if can_report && review_copy {
                    let file = note_filename(root, &path);
                    left.push(KeptNote::ReviewCopy(format!("Review {file}. The remaining line may be your own copy or an old generated line.")));
                }
                // Undo gives a shared file's note back with its heading.
                let keeps_heading = !cancelled.is_empty()
                    && projects::load(root).is_ok_and(|every| shared(root, &every, &key));
                for id in hit {
                    if cancelled.contains(&id) {
                        if keeps_heading && notes[&id][4].is_string() {
                            rec["headings"][&id] = notes[&id][4].clone();
                        }
                        notes[&id] = json!([notes[&id][0], notes[&id][1]]);
                        continue;
                    }
                    // Keep just the event digest and day for Undo in this file.
                    // Normal pruning expires it. Never save the removed text.
                    if removal_keep(&notes[&id]).is_some() || deleted.contains_key(&id) {
                        notes[&id] = json!([null, notes[&id][1]]);
                    } else if let Some(map) = notes.as_object_mut() {
                        map.remove(&id);
                    }
                }
                rec["notes"] = notes;
                state["files"][&key] = rec;
            } else if left.len() == reported {
                left.push(KeptNote::Unchanged(note_filename(root, &path)));
            }
        }
        // Python writes only when the state's digest changed.
        if state != start {
            write_json_if_changed(root, "work/memory-sync.json", &state)?;
        }
        Ok((removed, left))
    })
}

pub fn append(root: &Path, memory: &str, header: &str, notes: &[String]) -> Result<bool> {
    if memory.is_empty() || notes.is_empty() {
        return Ok(false);
    }
    with_lock(root, || {
        append_locked(root, memory, header, notes, || Ok(true))
    })
}

/// Append while the caller holds the memory lock. Prepare the next project
/// write after importing existing notes and before appending new ones.
pub fn append_locked<T>(
    root: &Path,
    memory: &str,
    header: &str,
    notes: &[String],
    prepare: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let path = path(root, memory);
    let key = key(root, memory);
    let section = section(header, notes);
    let mut state = read_state(root)?;
    let before = read(root, &path)?;
    if enabled(root)? {
        catch_up(root, &key, before.as_deref(), &mut state)?;
    }
    let planned = prepare()?;
    append_file(root, &path, before.as_deref().unwrap_or_default(), &section)?;
    let mut rec = state["files"]
        .get(&key)
        .cloned()
        .unwrap_or_else(|| json!({}));
    if enabled(root)? {
        record(
            root,
            &path,
            &format!("{}{}", before.as_deref().unwrap_or_default(), section),
            &mut rec,
        )?;
    }
    wrote(&mut rec, before.as_deref().unwrap_or_default(), &section);
    state["files"][&key] = rec;
    write_json(root, "work/memory-sync.json", &state)?;
    Ok(planned)
}

pub fn run(root: &Path, allowed: bool) -> Result<Value> {
    run_with_reporting(root, allowed, false)
}

/// Only the project sync command prints the review returned with the counts.
pub fn run_with_reporting(root: &Path, allowed: bool, can_report: bool) -> Result<Value> {
    research::normalize_sources(root)?;
    Ok(json!({"enabled": enabled(root)?, "in": sync_in(root)?,
        "out": sync_out_inner(root, allowed, can_report, |_| Ok(()))?}))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct RestoreEnv(Vec<(&'static str, Option<std::ffi::OsString>)>);
    impl Drop for RestoreEnv {
        fn drop(&mut self) {
            for (name, value) in &self.0 {
                if let Some(value) = value {
                    std::env::set_var(name, value);
                } else {
                    std::env::remove_var(name);
                }
            }
        }
    }

    #[test]
    fn external_rewrite_preserves_mode_and_carries_an_owner_append() {
        let scratch = tempfile::tempdir().unwrap();
        let data = scratch.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let path = scratch.path().join("external/notes.md");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let restore = RestoreEnv(
            [
                "HOME",
                "CAREERBREW_HOME",
                "CAREERBREW_KEY_FILE",
                "CAREERBREW_ENCRYPT",
            ]
            .into_iter()
            .map(|name| (name, std::env::var_os(name)))
            .collect(),
        );
        std::env::set_var("HOME", scratch.path().join("home"));
        std::env::set_var("CAREERBREW_HOME", &data);
        std::env::set_var(
            "CAREERBREW_KEY_FILE",
            scratch.path().join("keys/backup.key"),
        );
        std::env::set_var("CAREERBREW_ENCRYPT", "off");
        std::fs::write(&path, "# notes\n- old\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
        let old = std::fs::read_to_string(&path).unwrap();
        let appended = path.clone();
        rewrite_with_storage(&data, &path, &old, "# notes\n", || {
            let mut file = std::fs::OpenOptions::new().append(true).open(&appended)?;
            file.write_all(b"- owner\n")?;
            Ok(())
        })
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "# notes\n- owner\n"
        );
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        drop(restore);
    }
}
