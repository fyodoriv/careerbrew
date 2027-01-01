//! Staged sources, cited concepts, mastery and the next learning step.

use crate::{
    append_jsonl, cards, error, field, now, read_json, read_jsonl, read_text, read_yaml, stamp,
    stamp_at, strings, text, write_json, write_text, write_yaml, Result,
};
use chrono::{DateTime, Duration, FixedOffset};
use regex::Regex;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};
use std::process::Command;

pub const KINDS: &[&str] = &["repo", "doc", "web", "context", "file"];
pub const BLOOM: &[&str] = &[
    "remember",
    "understand",
    "apply",
    "analyze",
    "evaluate",
    "create",
];
pub const RESULTS: &[&str] = &["correct", "partial", "wrong", "dontknow"];
pub const MODES: &[&str] = &[
    "pretest", "teach", "quiz", "recall", "review", "retest", "task",
];
pub const RECALL_CAP: f64 = 0.3;
pub const REPO_DOCS: &[&str] = &[
    "README*",
    "AGENTS.md",
    "ARCHITECTURE*",
    "CONTRIBUTING*",
    "docs/**/*.md",
];

pub fn slug(value: &str) -> String {
    let found = Regex::new(r"[^a-z0-9]+")
        .expect("slug regex")
        .replace_all(&crate::casefold(value), "-")
        .trim_matches('-')
        .to_owned();
    if found.is_empty() {
        "project".into()
    } else {
        found
    }
}

pub fn folder(root: &Path, project: &str) -> PathBuf {
    root.join("learn").join(slug(project))
}

fn ensure_folder(root: &Path, project: &str) -> Result<()> {
    std::fs::create_dir_all(folder(root, project))?;
    Ok(())
}

pub fn manifest(root: &Path, project: &str) -> Result<Value> {
    ensure_folder(root, project)?;
    read_json(
        root,
        &format!("learn/{}/manifest.json", slug(project)),
        json!({}),
    )
}

pub fn projects(root: &Path) -> Result<Vec<String>> {
    let base = root.join("learn");
    let mut out = Vec::new();
    if base.is_dir() {
        for entry in std::fs::read_dir(base)? {
            let path = entry?.path();
            if path.join("manifest.json").exists() {
                out.push(
                    path.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                );
            }
        }
    }
    out.sort();
    Ok(out)
}

fn git(repo: &Path, args: &[&str]) -> String {
    Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_default()
}

/// `Path.resolve()`: links are followed in the part that exists, and the
/// rest of the path is kept.
pub(crate) fn resolve(path: &Path) -> Result<PathBuf> {
    let mut out = PathBuf::new();
    for part in std::path::absolute(path)?.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            part => {
                out.push(part);
                if let Ok(real) = out.canonicalize() {
                    out = real;
                }
            }
        }
    }
    Ok(out)
}

fn repo_docs(repo: &Path) -> Result<Vec<PathBuf>> {
    let mut found = BTreeSet::new();
    // Only the pattern is a glob: `[` in the folder's own path is literal.
    let base = glob::Pattern::escape(&repo.to_string_lossy());
    for pattern in REPO_DOCS {
        let full = format!("{base}/{pattern}");
        for path in glob::glob(&full)
            .map_err(|_| error("ValueError", "invalid repository document pattern"))?
        {
            let path = path.map_err(|_| error("OSError", "cannot read repository document"))?;
            if path.is_file() && !path.components().any(|part| part.as_os_str() == ".git") {
                found.insert(path);
            }
        }
    }
    Ok(found.into_iter().collect())
}

struct Source {
    record: Value,
    origin: Option<PathBuf>,
    data: Option<String>,
}

fn cited_leaf(path: &str) -> &str {
    path.split(['#', ':']).next().unwrap_or_default()
}

fn document_hash(repo: &Path) -> Result<(String, u64)> {
    let docs = repo_docs(repo)?;
    let mut hash = Sha256::new();
    for path in &docs {
        hash.update(
            path.strip_prefix(repo)
                .map_err(|_| error("ValueError", "repository document escaped"))?
                .to_string_lossy()
                .as_bytes(),
        );
        hash.update([0]);
        hash.update(std::fs::read(path)?);
    }
    Ok((format!("{:x}", hash.finalize()), docs.len() as u64))
}

fn tracked_in(repo: &Path, folder: &str) -> Option<Vec<String>> {
    let out = Command::new("git")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .arg("-C")
        .arg(repo)
        .args(["--literal-pathspecs", "ls-files", "-z", "--", folder])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    let paths = String::from_utf8(out.stdout).ok()?;
    Some(paths.split_terminator('\0').map(str::to_owned).collect())
}

// One baseline per staged repository. A missing file or a symlink that now
// leaves the checkout must change the digest without reading outside it.
fn cited_hash(repo: &Path, key: &str, rows: &[Value]) -> Result<Option<String>> {
    let prefix = format!("{key}/");
    let mut leaves = BTreeSet::new();
    let mut whole = false;
    for row in rows {
        for cite in strings(field(row, "cites")) {
            if cite == key {
                whole = true;
            } else if let Some(path) = cite.strip_prefix(&prefix) {
                let leaf = cited_leaf(path);
                if leaf.is_empty() {
                    whole = true;
                } else {
                    leaves.insert(leaf.to_owned());
                }
            }
        }
    }
    if leaves.is_empty() {
        return Ok(None);
    }
    let mut files = BTreeSet::new();
    for leaf in leaves {
        if repo
            .join(&leaf)
            .canonicalize()
            .is_ok_and(|path| path.starts_with(repo) && path.is_dir())
        {
            // Keep checking documents if Git cannot supply any paths.
            // Other explicit file citations still count in a mixed lesson.
            match tracked_in(repo, &leaf) {
                Some(paths) => files.extend(paths),
                None => whole = true,
            }
        } else {
            files.insert(leaf);
        }
    }
    if files.is_empty() {
        return Ok(None);
    }
    let mut hash = Sha256::new();
    if whole {
        hash.update(document_hash(repo)?.0);
    }
    let mut paths = Vec::new();
    for file in files {
        hash.update(file.as_bytes());
        hash.update([0]);
        let target = repo
            .join(file)
            .canonicalize()
            .ok()
            .filter(|path| path.starts_with(repo) && path.is_file());
        if let Some(path) = target {
            hash.update([1]);
            paths.push(path);
        } else {
            hash.update([0]);
        }
    }
    // Batch Git blob IDs. Use the checkout so a local edit also counts.
    // No filters, index updates or writes to the object store.
    if !paths.is_empty() {
        let ids = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["hash-object", "--no-filters", "--"])
            .args(&paths)
            .output();
        if let Some(out) = ids.ok().filter(|out| out.status.success()) {
            hash.update(out.stdout);
        } else {
            // Staged folders also work without a Git installation.
            for path in paths {
                let mut contents = Sha256::new();
                std::io::copy(&mut std::fs::File::open(path)?, &mut contents)?;
                hash.update(contents.finalize());
            }
        }
    }
    Ok(Some(format!("cited:{:x}", hash.finalize())))
}

fn has_cited_baseline(record: &Value) -> bool {
    record["hash"]
        .as_str()
        .is_some_and(|s| s.starts_with("cited:"))
}

/// Capture the files as taught, before the first restage can miss an edit.
pub fn baseline_citations(manifest: &mut Value, rows: &[Value]) -> Result<bool> {
    let mut updated = false;
    for source in manifest
        .get_mut("sources")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if source["kind"] != "repo" {
            continue;
        }
        let repo = PathBuf::from(text(field(source, "path")));
        let key = text(field(source, "key"));
        let hash = match cited_hash(&repo, &key, rows)? {
            Some(hash) => hash,
            None if has_cited_baseline(source) => {
                let (hash, count) = document_hash(&repo)?;
                source["docs"] = json!(count);
                hash
            }
            None => continue,
        };
        if source["hash"] != hash {
            source["hash"] = json!(hash);
            updated = true;
        }
    }
    Ok(updated)
}

fn source(
    kind: &str,
    spec: &str,
    rows: Option<&[Value]>,
    old: &BTreeMap<String, Value>,
) -> Result<Option<Source>> {
    if kind == "repo" {
        let expanded = if let Some(rest) = spec.strip_prefix("~/") {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(rest)
        } else {
            PathBuf::from(spec)
        };
        let repo = resolve(&expanded)?;
        if !repo.is_dir() {
            return Err(error(
                "FileNotFoundError",
                format!(
                    "no folder {}: pass a local checkout with --repo",
                    repo.display()
                ),
            ));
        }
        let name = repo
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let key = format!("repo:{name}");
        // An unreadable deck cannot establish which files to compare.
        // Leave this record untouched and out of both freshness counts.
        if rows.is_none() && old.get(&key).is_some_and(has_cited_baseline) {
            return Ok(None);
        }
        let (digest, count) = if let Some(hash) = cited_hash(&repo, &key, rows.unwrap_or_default())?
        {
            // Preserve the initial document count without walking unrelated directories.
            let count = old
                .get(&key)
                .and_then(|row| row["docs"].as_u64())
                .unwrap_or_default();
            (hash, count)
        } else {
            document_hash(&repo)?
        };
        return Ok(Some(Source {
            record: json!({"key": key, "kind": "repo", "label": name, "path": repo, "sha": git(&repo, &["rev-parse", "HEAD"]), "hash": digest, "docs": count}),
            origin: None,
            data: None,
        }));
    }
    let pair = if kind == "web" {
        spec.rsplit_once(':')
    } else {
        spec.split_once(':')
    };
    let (label, path) = pair.ok_or_else(|| {
        error(
            "ValueError",
            format!("--{kind} takes LABEL:PATH (the file you fetched), not {spec:?}"),
        )
    })?;
    if label.is_empty() || path.is_empty() {
        return Err(error(
            "ValueError",
            format!("--{kind} takes LABEL:PATH (the file you fetched), not {spec:?}"),
        ));
    }
    let src = if let Some(rest) = path.strip_prefix("~/") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join(rest)
    } else {
        PathBuf::from(path)
    };
    if !src.is_file() {
        return Err(error(
            "FileNotFoundError",
            format!("no file {} for --{kind} {label}", src.display()),
        ));
    }
    let data = String::from_utf8(std::fs::read(&src)?)
        .map_err(|_| error("ValueError", "export the document as UTF-8 and try again"))?;
    let suffix = src
        .extension()
        .map(|value| format!(".{}", value.to_string_lossy()))
        .unwrap_or_else(|| ".md".into());
    Ok(Some(Source {
        record: json!({"key": format!("{kind}:{}", slug(label)), "kind": kind, "label": label, "file": format!("inputs/{kind}/{}{suffix}", slug(label)), "hash": format!("{:x}", Sha256::digest(&data))}),
        origin: Some(src),
        data: Some(data),
    }))
}

/// A manifest hash cannot prove that the saved file still exists.
pub fn consume_verified(
    store: &careerbrew_vault::store::Store<'_>,
    origin: &Path,
    saved: &Path,
    expected: &[u8],
) -> Result<()> {
    if !store
        .read_text_nofollow(saved, false)
        .is_ok_and(|copy| copy.as_bytes() == expected)
        || origin.canonicalize()? == saved.canonicalize()?
        || std::fs::read(origin)? != expected
    {
        return Err(error(
            "OSError",
            "could not verify a separate saved copy, kept the source",
        ));
    }
    std::fs::remove_file(origin)?;
    Ok(())
}

pub fn check_import_keys<'a>(keys: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for key in keys {
        if !seen.insert(key) {
            return Err(error("ValueError", "use distinct labels before consuming documents (punctuation and case can collapse)"));
        }
    }
    Ok(())
}

pub fn start(
    root: &Path,
    project: &str,
    specs: &[(String, String)],
    consume: bool,
) -> Result<Value> {
    Ok(start_with_notes(root, project, specs, consume)?.0)
}

/// Return notices for this invocation without saving them in the manifest.
pub fn start_with_notes(
    root: &Path,
    project: &str,
    specs: &[(String, String)],
    consume: bool,
) -> Result<(Value, Vec<String>)> {
    let old_manifest = manifest(root, project)?;
    if specs.is_empty() && old_manifest.as_object().is_none_or(|rows| rows.is_empty()) {
        return Err(error("ValueError", "name at least one source: --repo PATH, --doc LABEL:FILE, --web URL:FILE, --context LABEL:FILE, or --file LABEL:FILE"));
    }
    let base = folder(root, project);
    let mut new = old_manifest
        .get("sources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|source| (text(field(source, "key")), source.clone()))
        .collect::<BTreeMap<_, _>>();
    let old = new.clone();
    let mut changed = Vec::new();
    let mut unchanged = Vec::new();
    let mut inputs = Vec::new();
    let mut notices = Vec::new();
    let rows = if specs.iter().any(|(kind, _)| kind == "repo") && !old.is_empty() {
        read_concepts(root, project).ok()
    } else {
        Some(Vec::new())
    };
    if rows.is_none() {
        notices.push(format!(
            "learn/{}/concepts.yaml cannot be read. Cited file changes were not checked in this run. Repair the file or import the deck again.",
            slug(project)
        ));
    }
    for (kind, spec) in specs {
        if !KINDS.contains(&kind.as_str()) {
            return Err(error("ValueError", format!("unknown source kind {kind:?}")));
        }
        if let Some(input) = source(kind, spec, rows.as_deref(), &old)? {
            inputs.push(input);
        }
    }
    if consume {
        check_import_keys(
            inputs
                .iter()
                .filter(|s| s.origin.is_some())
                .filter_map(|s| s.record["key"].as_str()),
        )?;
    }
    let mut pending = Vec::new();
    for mut source in inputs {
        let key = text(field(&source.record, "key"));
        if has_cited_baseline(&source.record)
            && old
                .get(&key)
                .is_some_and(|saved| !has_cited_baseline(saved))
        {
            notices.push(format!(
                "{key} has no baseline yet for cited files. Marked changed once."
            ));
        }
        let same =
            old.get(&key).and_then(|row| field(row, "hash")) == field(&source.record, "hash");
        if same {
            unchanged.push(key.clone())
        } else {
            changed.push(key.clone())
        }
        if let (Some(origin), Some(data)) = (source.origin.take(), source.data.take()) {
            let relative = text(field(&source.record, "file"));
            if !same {
                write_text(&base.join(&relative), &data)?;
            }
            if consume {
                if same && old[&key]["file"] != relative {
                    return Err(error(
                        "ValueError",
                        "saved filename differs, kept the source",
                    ));
                }
                pending.push((origin, base.join(relative), data));
            }
        }
        source.record["staged_at"] = json!(stamp());
        if same {
            let mut retained = old[&key].clone();
            retained["staged_at"] = source.record["staged_at"].clone();
            new.insert(key, retained);
        } else {
            new.insert(key, source.record);
        }
    }
    let stale = strings(field(&old_manifest, "stale"))
        .into_iter()
        .chain(changed.iter().filter(|key| old.contains_key(*key)).cloned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    let sources = new.values().cloned().collect::<Vec<_>>();
    let answer = json!({"project": project, "sources": sources, "freshness": {"changed": changed, "unchanged": unchanged}, "stale": stale});
    write_json(
        root,
        &format!("learn/{}/manifest.json", slug(project)),
        &answer,
    )?;
    for (origin, saved, data) in pending {
        consume_verified(&crate::context()?.store(), &origin, &saved, data.as_bytes())?;
    }
    Ok((answer, notices))
}

pub fn note(root: &Path, project: &str, relative: &str, value: Option<&str>) -> Result<String> {
    if manifest(root, project)?
        .as_object()
        .is_none_or(|rows| rows.is_empty())
    {
        return Err(error("KeyError", format!("no learn project {project:?}; start with `careerbrew learn start {project} --repo PATH`")));
    }
    let relative = relative.trim_matches('/');
    let path = Path::new(relative);
    if path.components().any(|part| part.as_os_str() == "..") || !relative.ends_with(".md") {
        return Err(error(
            "ValueError",
            "a note path is relative and ends in .md, e.g. 01-overview/data-flow.md",
        ));
    }
    let target = folder(root, project).join("notes").join(path);
    if let Some(value) = value {
        write_text(&target, value)?;
        return Ok(value.to_owned());
    }
    read_text(&target)?.ok_or_else(|| {
        error(
            "FileNotFoundError",
            format!("no note {relative} in {project}"),
        )
    })
}

fn notes(root: &Path, project: &str) -> Result<BTreeSet<String>> {
    let base = folder(root, project).join("notes");
    let mut out = BTreeSet::new();
    if base.is_dir() {
        for entry in glob::glob(&base.join("**/*.md").to_string_lossy())
            .map_err(|_| error("ValueError", "invalid note pattern"))?
        {
            let path = entry.map_err(|_| error("OSError", "cannot read notes"))?;
            out.insert(
                path.strip_prefix(&base)
                    .map_err(|_| error("ValueError", "note escaped"))?
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    Ok(out)
}

fn cite_ok(cite: &str, manifest: &Value, notes: &BTreeSet<String>) -> bool {
    if notes.contains(cite.strip_prefix("note:").unwrap_or(cite)) {
        return true;
    }
    for source in manifest
        .get("sources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let key = text(field(source, "key"));
        if cite == key || Some(cite) == field(source, "file").and_then(Value::as_str) {
            return true;
        }
        if text(field(source, "kind")) == "repo" && cite.starts_with(&(key.clone() + "/")) {
            let Ok(repo) = PathBuf::from(text(field(source, "path"))).canonicalize() else {
                return false;
            };
            let leaf = cited_leaf(&cite[key.len() + 1..]);
            let Ok(target) = repo.join(leaf).canonicalize() else {
                return false;
            };
            return target.starts_with(repo) && target.exists();
        }
    }
    false
}

fn order(rows: &[Value]) -> Option<Vec<String>> {
    let ids = rows
        .iter()
        .map(|row| text(field(row, "id")))
        .collect::<Vec<_>>();
    let mut done = Vec::new();
    let mut seen = BTreeSet::new();
    while done.len() < rows.len() {
        let ready = ids
            .iter()
            .find(|id| {
                !seen.contains(*id)
                    && rows
                        .iter()
                        .find(|row| text(field(row, "id")) == ***id)
                        .is_some_and(|row| {
                            strings(field(row, "prereqs"))
                                .iter()
                                .all(|parent| seen.contains(parent) || !ids.contains(parent))
                        })
            })
            .cloned();
        let ready = ready?;
        seen.insert(ready.clone());
        done.push(ready);
    }
    Some(done)
}

pub fn check_concepts(root: &Path, project: &str, concepts: &[Value]) -> Result<Vec<String>> {
    let manifest = manifest(root, project)?;
    let notes = notes(root, project)?;
    let mut problems = Vec::new();
    let ids = concepts
        .iter()
        .map(|row| text(field(row, "id")))
        .collect::<Vec<_>>();
    let mut duplicates = BTreeSet::new();
    for id in &ids {
        if id.is_empty() || ids.iter().filter(|known| *known == id).count() > 1 {
            duplicates.insert(id.clone());
        }
    }
    for id in duplicates {
        problems.push(format!(
            "concept id {} is missing or repeated",
            if id.is_empty() { "(empty)" } else { &id }
        ));
    }
    let known = ids.iter().cloned().collect::<BTreeSet<_>>();
    let mut questions = 0_u64;
    let mut recall = 0_u64;
    for concept in concepts {
        let id = text(field(concept, "id"));
        let id = if id.is_empty() { "?" } else { &id };
        for key in ["section", "title"] {
            if text(field(concept, key)).trim().is_empty() {
                problems.push(format!("{id}: needs a {key}"));
            }
        }
        for parent in strings(field(concept, "prereqs")) {
            if !known.contains(&parent) {
                problems.push(format!("{id}: prerequisite {parent} is not a concept"));
            }
        }
        let cites = strings(field(concept, "cites"));
        if cites.is_empty() {
            problems.push(format!(
                "{id}: cite a note or a staged source (cite or refuse)"
            ));
        }
        for cite in cites {
            if !cite_ok(&cite, &manifest, &notes) {
                problems.push(format!(
                    "{id}: citation {cite} is not a note or a staged source"
                ));
            }
        }
        let questions_rows = field(concept, "questions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if questions_rows.is_empty() {
            problems.push(format!("{id}: needs at least one question"));
        }
        for question in questions_rows {
            questions += 1;
            let level = text(field(&question, "bloom"));
            recall += u64::from(level == "remember");
            if !BLOOM.contains(&level.as_str()) {
                problems.push(format!(
                    "{id}: question bloom must be one of {}",
                    BLOOM.join(", ")
                ));
            }
            if text(field(&question, "prompt")).trim().is_empty()
                || text(field(&question, "answer")).trim().is_empty()
            {
                problems.push(format!("{id}: each question needs a prompt and an answer"));
            }
            let options = field(&question, "options").and_then(Value::as_array);
            if options.is_some_and(|rows| !rows.is_empty())
                && field(&question, "misconceptions")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len)
                    != options.unwrap().len() - 1
            {
                problems.push(format!(
                    "{id}: tag each wrong option with the misconception it targets"
                ));
            }
        }
    }
    if questions > 0 && recall as f64 / questions as f64 > RECALL_CAP {
        problems.push(format!(
            "{recall} of {questions} questions are pure recall (remember); keep it at most 30%"
        ));
    }
    if order(concepts).is_none() {
        problems
            .push("prerequisites form a cycle; the study order needs a line, not a loop".into());
    }
    Ok(problems)
}

pub fn concepts(root: &Path, project: &str) -> Result<Vec<Value>> {
    ensure_folder(root, project)?;
    read_concepts(root, project)
}

fn read_concepts(root: &Path, project: &str) -> Result<Vec<Value>> {
    let data = read_yaml(
        root,
        &format!("learn/{}/concepts.yaml", slug(project)),
        json!({}),
    )?;
    Ok(field(&data, "concepts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

pub fn model(root: &Path, project: &str) -> Result<Value> {
    ensure_folder(root, project)?;
    read_json(
        root,
        &format!("learn/{}/model.json", slug(project)),
        json!({}),
    )
}

pub fn log(root: &Path, project: &str) -> Result<Vec<Value>> {
    ensure_folder(root, project)?;
    read_jsonl(root, &format!("learn/{}/log.jsonl", slug(project)))
}

/// Compare with the deck being replaced, so restoring the old title does
/// not warn about answers that were already inactive.
pub fn changed_titles(root: &Path, project: &str, incoming: &[Value]) -> Result<Vec<String>> {
    let old = concepts(root, project)?
        .into_iter()
        .map(|row| (text(row.get("id")), subject(&row)))
        .collect::<BTreeMap<_, _>>();
    let mut changed = incoming
        .iter()
        .filter_map(|row| {
            let id = text(row.get("id"));
            old.get(&id)
                .is_some_and(|key| *key != subject(row))
                .then_some(id)
        })
        .collect::<Vec<_>>();
    if !changed.is_empty() {
        let answers = by_concept(&log(root, project)?);
        changed.retain(|id| {
            answers.get(id).is_some_and(|rows| {
                rows.iter()
                    .any(|row| row["subject"] == old[id] && row["mode"] != "pretest")
            })
        });
    }
    Ok(changed)
}

pub fn import_concepts(root: &Path, project: &str, rows: &[Value]) -> Result<Value> {
    let problems = check_concepts(root, project, rows)?;
    if !problems.is_empty() {
        return Err(error(
            "ValueError",
            format!("concepts not imported:\n  {}", problems.join("\n  ")),
        ));
    }
    let changed = changed_titles(root, project, rows)?;
    let mut updated = manifest(root, project)?;
    let baselined = baseline_citations(&mut updated, rows)?;
    write_yaml(
        root,
        &format!("learn/{}/concepts.yaml", slug(project)),
        &json!({"concepts": rows}),
    )?;
    if baselined || !strings(field(&updated, "stale")).is_empty() {
        updated["stale"] = json!([]);
        write_json(
            root,
            &format!("learn/{}/manifest.json", slug(project)),
            &updated,
        )?;
    }
    let mut model = model(root, project)?;
    let ids = rows
        .iter()
        .map(|row| text(field(row, "id")))
        .collect::<BTreeSet<_>>();
    let retests = model
        .get("retests")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if retests.keys().any(|id| !ids.contains(id)) {
        model["retests"] = Value::Object(
            retests
                .into_iter()
                .filter(|(id, _)| ids.contains(id))
                .collect(),
        );
        write_json(root, &format!("learn/{}/model.json", slug(project)), &model)?;
    }
    let mut deck = Vec::new();
    for concept in rows {
        let questions = field(concept, "questions")
            .and_then(Value::as_array)
            .expect("validated questions");
        let question = questions
            .iter()
            .find(|question| {
                text(field(question, "kind")) == "open" || field(question, "kind").is_none()
            })
            .unwrap_or(&questions[0]);
        deck.push(json!({"id": text(field(concept, "id")), "question": text(field(question, "prompt")), "answer": text(field(question, "answer")), "tags": [text(field(concept, "section"))], "source": strings(field(concept, "cites")).join(", ")}));
    }
    cards::write_deck(root, &folder(root, project), &deck)?;
    let mut summary = json!({"concepts": rows.len(), "sections": rows.iter().map(|row| text(field(row, "section"))).collect::<BTreeSet<_>>().len()});
    if !changed.is_empty() {
        summary["changed_titles"] = json!(changed);
    }
    Ok(summary)
}

fn counts(rows: &[Value]) -> Vec<Value> {
    let misses = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| {
            ["retest", "review"].contains(&text(field(row, "mode")).as_str())
                && ["wrong", "dontknow"].contains(&text(field(row, "result")).as_str())
        })
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let start = misses.last().map_or(0, |index| index + 1);
    rows[start..]
        .iter()
        .filter(|row| {
            text(field(row, "mode")) != "pretest"
                && text(field(row, "result")) == "correct"
                && text(field(row, "confidence")) != "low"
        })
        .cloned()
        .collect()
}

pub fn mastered(rows: &[Value]) -> bool {
    let good = counts(rows);
    good.len() >= 2
        && good
            .iter()
            .any(|row| bloom_index(&text(field(row, "level"))) >= 2)
}

fn bloom_index(level: &str) -> usize {
    BLOOM.iter().position(|known| *known == level).unwrap_or(0)
}

fn best(rows: &[Value]) -> Option<String> {
    counts(rows)
        .iter()
        .map(|row| text(field(row, "level")))
        .max_by_key(|level| bloom_index(level))
}

/// The deck author identifies a subject by id and title. Prompt edits and
/// adding questions do not change it. Old rows have no subject to compare.
pub fn subject(concept: &Value) -> String {
    let title = text(field(concept, "title")).to_lowercase();
    let normalized = title.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("{:x}", Sha256::digest(normalized.as_bytes()))
}

pub fn current_rows(concepts: &[Value], log: &[Value]) -> BTreeMap<String, Vec<Value>> {
    study_history(concepts, log).0
}

// A saved schedule can predate the log. Ignore it only when a stored
// subject actually conflicts with the current one.
fn study_history(
    concepts: &[Value],
    log: &[Value],
) -> (BTreeMap<String, Vec<Value>>, BTreeSet<String>) {
    let mut rows = by_concept(log);
    let mut replaced = BTreeSet::new();
    for concept in concepts {
        let id = text(field(concept, "id"));
        if let Some(history) = rows.get_mut(&id) {
            let key = subject(concept);
            let before = history.len();
            history.retain(|row| row.get("subject").is_none_or(|value| value == &key));
            if history.len() != before {
                replaced.insert(id);
            }
        }
    }
    (rows, replaced)
}

pub fn by_concept(log: &[Value]) -> BTreeMap<String, Vec<Value>> {
    let mut out = BTreeMap::<String, Vec<Value>>::new();
    for row in log {
        out.entry(text(field(row, "concept")))
            .or_default()
            .push(row.clone());
    }
    out
}

fn confidence(value: &str) -> f64 {
    match value {
        "low" => 0.33,
        "medium" => 0.66,
        _ => 0.9,
    }
}

fn brier(rows: &[Value]) -> Value {
    let scored = rows
        .iter()
        .filter(|row| text(field(row, "result")) != "partial")
        .collect::<Vec<_>>();
    if scored.is_empty() {
        return Value::Null;
    }
    let total = scored
        .iter()
        .map(|row| {
            let correct = if text(field(row, "result")) == "correct" {
                1.0
            } else {
                0.0
            };
            (confidence(&text(field(row, "confidence"))) - correct).powi(2)
        })
        .sum::<f64>();
    json!(careerbrew_projects::python_round(
        total / scored.len() as f64,
        3
    ))
}

/// The project lock protects this field until both logs contain the answer.
pub const PENDING_ANSWER: &str = "_careerbrew_pending_answer_v1";
pub type Review<'a> =
    dyn Fn(&str, &str, DateTime<FixedOffset>, Option<i64>, &mut Value) -> Result<Value> + 'a;

#[allow(clippy::too_many_arguments)]
pub fn answer(
    root: &Path,
    project: &str,
    concept: &str,
    result: &str,
    confidence: &str,
    level: &str,
    mode: &str,
    kind: &str,
    seconds: Option<i64>,
    at: Option<DateTime<FixedOffset>>,
) -> Result<Value> {
    let folder = folder(root, project);
    let review = |concept: &str,
                  rating: &str,
                  at: DateTime<FixedOffset>,
                  seconds: Option<i64>,
                  model: &mut Value| {
        if model[PENDING_ANSWER].get("review").is_some() {
            return Err(error(
                "ValueError",
                "retry the pending model.json answer with learn answer",
            ));
        }
        cards::review(root, &folder, concept, rating, at, seconds)
    };
    answer_with(
        root, project, concept, result, confidence, level, mode, kind, seconds, at, &review,
    )
}

/// `answer` with the card scheduler of the caller.
#[allow(clippy::too_many_arguments)]
pub fn answer_with(
    root: &Path,
    project: &str,
    concept: &str,
    result: &str,
    confidence: &str,
    level: &str,
    mode: &str,
    kind: &str,
    seconds: Option<i64>,
    at: Option<DateTime<FixedOffset>>,
    review: &Review,
) -> Result<Value> {
    let at = at.unwrap_or_else(now);
    if !RESULTS.contains(&result)
        || !["low", "medium", "high"].contains(&confidence)
        || !BLOOM.contains(&level)
        || !MODES.contains(&mode)
    {
        return Err(error(
            "ValueError",
            "invalid result, confidence, level or mode",
        ));
    }
    let unknown = || {
        error(
            "KeyError",
            format!(
                "unknown concept {concept} in {project}; see `careerbrew learn status {project}`"
            ),
        )
    };
    // Checked before the lock, so that an unknown name makes no folder.
    if !concepts(root, project)?
        .iter()
        .any(|row| text(field(row, "id")) == concept)
    {
        return Err(unknown());
    }
    // Lock order of the writers of #3142, the same everywhere: a project lock
    // `learn/<project>/`, then `srs/`; the live cycle lock, then `work/live/`;
    // `changes/`, then `prep/`. A pretest, a concept import and this answer
    // share the project lock. `import notion`, `prep story` and `jobs log` hold
    // one lock at a time.
    let _project =
        careerbrew_vault::lock::acquire_parent(&folder(root, project).join("model.json"))
            .map_err(|fault| error("OSError", fault.to_string()))?;
    let concepts = concepts(root, project)?;
    let by_id = concepts
        .iter()
        .map(|row| (text(field(row, "id")), row))
        .collect::<BTreeMap<_, _>>();
    let found = by_id.get(concept).ok_or_else(unknown)?;
    let mut model = model(root, project)?;
    let key = subject(found);
    let mut answers = log(root, project)?;
    let request = json!([concept, key, result, confidence, level, mode, kind, seconds]);
    let model_file = format!("learn/{}/model.json", slug(project));
    let finish = |model: &mut Value, row: Value, tail: &[Value]| -> Result<Value> {
        // Pretests can append while a card review is pending.
        if tail.iter().all(|entry| entry["mode"] == "pretest") {
            append_jsonl(
                root,
                &format!("learn/{}/log.jsonl", slug(project)),
                std::slice::from_ref(&row),
            )
            .map_err(|_| error("OSError", "check log.jsonl and retry the answer"))?;
        } else if !tail.contains(&row) {
            return Err(error(
                "ValueError",
                "check log.jsonl before retrying the answer",
            ));
        }
        model
            .as_object_mut()
            .expect("project model")
            .remove(PENDING_ANSWER);
        write_json(root, &model_file, model)
            .map_err(|_| error("OSError", "check model.json and retry the answer"))?;
        Ok(row)
    };
    if let Some(pending) = model.get(PENDING_ANSWER) {
        let invalid = || {
            error(
                "ValueError",
                "check model.json and retry the original answer",
            )
        };
        let retry = pending["request"] == request;
        if !pending["review"].is_object() {
            return Err(invalid());
        }
        let position = pending["position"].as_u64().ok_or_else(invalid)? as usize;
        let mut row = pending["answer"].clone();
        let original = row["concept"].as_str().ok_or_else(invalid)?.to_owned();
        if row["concept"] != pending["request"][0] || position > answers.len() {
            return Err(invalid());
        }
        let rating = pending["review"]["rating"]
            .as_str()
            .ok_or_else(invalid)?
            .to_owned();
        row["leech"] = review(&original, &rating, at, seconds, &mut model)?["leech"].clone();
        let recovered = finish(&mut model, row, &answers[position..])?;
        if retry {
            return Ok(recovered);
        }
        answers = log(root, project)?;
    }
    let history = current_rows(&concepts, &answers)
        .remove(concept)
        .unwrap_or_default();
    // Cap mastery credit at a real question. Keep the reported difficulty
    // for the card rating so the lapse schedule stays intact.
    let credited_level = field(found, "questions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|q| q["bloom"].as_str())
        .filter(|b| bloom_index(b) <= bloom_index(level))
        .max_by_key(|b| bloom_index(b))
        .unwrap_or(level);
    let mut row = json!({"concept": concept, "subject": key, "section": text(field(found, "section")), "result": result, "confidence": confidence, "level": credited_level, "mode": mode, "kind": kind, "at": stamp_at(at), "seconds": seconds});
    let mastered_now = mastered(
        &history
            .iter()
            .cloned()
            .chain([row.clone()])
            .collect::<Vec<_>>(),
    );
    if model.get("retests").is_none() {
        model["retests"] = json!({});
    }
    if mode == "retest" {
        if let Some(pending) = model["retests"][concept].as_array_mut().and_then(|rows| {
            rows.iter_mut().find(|retest| {
                field(retest, "result").is_none() && text(field(retest, "due")) <= stamp_at(at)
            })
        }) {
            pending["result"] = json!(result);
        }
    }
    if !mastered_now
        && !model["retests"][concept].is_null()
        && ["retest", "review"].contains(&mode)
        && ["wrong", "dontknow"].contains(&result)
    {
        let old = model["retests"]
            .as_object_mut()
            .expect("retests")
            .remove(concept)
            .unwrap_or_else(|| json!([]));
        let completed = old
            .as_array()
            .into_iter()
            .flatten()
            .filter(|retest| field(retest, "result").is_some())
            .cloned()
            .collect::<Vec<_>>();
        if !model["retest_log"].is_array() {
            // A new list would drop the history that another shape holds.
            if careerbrew_setup::value::bool_value(model.get("retest_log")) {
                let file = format!("learn/{}/model.json", slug(project));
                let message = careerbrew_vault::damaged::file_message(
                    &file,
                    "key retest_log is not a list",
                    &format!("correct it with careerbrew data edit {file}"),
                );
                return Err(error("ValueError", message.trim_start_matches("error: ")));
            }
            model["retest_log"] = json!([]);
        }
        model["retest_log"]
            .as_array_mut()
            .expect("retest log")
            .extend(completed);
    }
    if mastered_now && !mastered(&history) && !model["retests"][concept].is_null() {
        // Preserve an earlier subject's schedule when this subject earns its own.
        let previous = model["retests"][concept].take();
        if model.get("previous_retests").is_none() {
            model["previous_retests"] = json!([]);
        }
        model["previous_retests"]
            .as_array_mut()
            .ok_or_else(|| error("ValueError", "previous_retests is not a list"))?
            .push(json!({"concept": concept, "schedule": previous}));
    }
    if mastered_now && model["retests"][concept].is_null() {
        model["retests"][concept] = json!([
            {"kind": "+1d", "due": stamp_at(at + Duration::days(1))},
            {"kind": "+7d", "due": stamp_at(at + Duration::days(7))}
        ]);
    }
    row["mastered"] = json!(mastered_now);
    if mode != "pretest" {
        let rating = if ["wrong", "dontknow"].contains(&result) {
            "again"
        } else if result == "partial" || confidence == "low" {
            "hard"
        } else if confidence == "high" && bloom_index(level) >= 2 {
            "easy"
        } else {
            "good"
        };
        let cards_root = folder(root, project);
        cards::check_schedule(root, &cards_root)?;
        if cards::is_suspended(root, &cards_root, concept)? {
            cards::unsuspend(root, &cards_root, concept)?;
        }
        model[PENDING_ANSWER] = json!({"request":request, "position":answers.len(), "answer":row});
        row["leech"] = review(concept, rating, at, seconds, &mut model)?["leech"].clone();
        if model[PENDING_ANSWER].get("review").is_some() {
            return finish(&mut model, row, &[]);
        }
        model
            .as_object_mut()
            .expect("project model")
            .remove(PENDING_ANSWER);
    }
    write_json(root, &format!("learn/{}/model.json", slug(project)), &model)?;
    append_jsonl(
        root,
        &format!("learn/{}/log.jsonl", slug(project)),
        &[row.clone()],
    )?;
    Ok(row)
}

pub fn status(root: &Path, project: &str, at: Option<DateTime<FixedOffset>>) -> Result<Value> {
    let at = at.unwrap_or_else(now);
    let concepts = concepts(root, project)?;
    let model = model(root, project)?;
    let log = log(root, project)?;
    let manifest = manifest(root, project)?;
    if manifest.as_object().is_none_or(|rows| rows.is_empty()) {
        return Err(error("KeyError", format!("no learn project {project:?}; start with `careerbrew learn start {project} --repo PATH`")));
    }
    let (rows, replaced) = study_history(&concepts, &log);
    let mut sections = Map::new();
    for concept in &concepts {
        let section = text(field(concept, "section"));
        let mut row = sections
            .get(&section)
            .cloned()
            .unwrap_or_else(|| json!({"concepts": 0, "mastered": 0, "remaining": []}));
        row["concepts"] = json!(row["concepts"].as_u64().unwrap_or(0) + 1);
        let id = text(field(concept, "id"));
        if mastered(rows.get(&id).map_or(&[], Vec::as_slice)) {
            row["mastered"] = json!(row["mastered"].as_u64().unwrap_or(0) + 1);
        } else {
            row["remaining"]
                .as_array_mut()
                .expect("remaining")
                .push(json!(id));
        }
        sections.insert(section, row);
    }
    for (_, row) in &mut sections {
        row["known_pct"] = json!((100.0 * row["mastered"].as_f64().unwrap_or(0.0)
            / row["concepts"].as_f64().unwrap_or(1.0))
        .round_ties_even() as u64);
    }
    let cards_root = folder(root, project);
    let cards = cards::all_cards(root, &cards_root)?;
    let srs = cards::stats_for(
        root,
        &cards_root,
        at,
        cards
            .keys()
            .filter(|id| !replaced.contains(*id) || has_grade(rows.get(*id))),
    )?;
    let scheduled = cards::scheduled(root, &cards_root)?;
    let taught = rows
        .values()
        .flatten()
        .filter(|row| text(field(row, "mode")) != "pretest")
        .map(|row| text(field(row, "concept")))
        .collect::<BTreeSet<_>>();
    let ids = concepts
        .iter()
        .map(|row| text(field(row, "id")))
        .collect::<BTreeSet<_>>();
    let retests = model
        .get("retests")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(id, _)| {
            ids.contains(*id)
                && (!replaced.contains(*id)
                    || rows.get(*id).is_some_and(|history| mastered(history)))
        })
        .flat_map(|(_, rows)| rows.as_array().into_iter().flatten())
        .cloned()
        .collect::<Vec<_>>();
    let week = retests
        .iter()
        .chain(
            model
                .get("retest_log")
                .and_then(Value::as_array)
                .into_iter()
                .flatten(),
        )
        .filter(|row| text(field(row, "kind")) == "+7d" && field(row, "result").is_some())
        .collect::<Vec<_>>();
    let retained = if week.is_empty() {
        Value::Null
    } else {
        json!(careerbrew_projects::python_round(
            week.iter()
                .filter(|row| text(field(row, "result")) == "correct")
                .count() as f64
                / week.len() as f64,
            3
        ))
    };
    let scheduled_share = if taught.is_empty() {
        Value::Null
    } else {
        json!(careerbrew_projects::python_round(
            taught.iter().filter(|id| scheduled.contains(*id)).count() as f64 / taught.len() as f64,
            3
        ))
    };
    Ok(json!({
        "project": project, "concepts": concepts.len(), "mastered": concepts.iter().filter(|concept| mastered(rows.get(&text(field(concept, "id"))).map_or(&[], Vec::as_slice))).count(),
        "sections": sections, "taught": taught.len(), "scheduled_share": scheduled_share,
        "due_reviews": srs["due_now"], "due_retests": retests.iter().filter(|row| field(row, "result").is_none() && text(field(row, "due")) <= stamp_at(at)).count(),
        "retention_7d": srs["retention_7d"], "retest_retained_7d": retained,
        "brier": brier(&log.iter().filter(|row| text(field(row, "mode")) != "pretest").cloned().collect::<Vec<_>>()),
        "answers": log.len(), "sources": manifest.get("sources").and_then(Value::as_array).map_or(0, Vec::len), "stale": field(&manifest, "stale").cloned().unwrap_or_else(|| json!([])),
    }))
}

fn has_grade(history: Option<&Vec<Value>>) -> bool {
    history.is_some_and(|answers| answers.iter().any(|row| row["mode"] != "pretest"))
}

fn question_at<'a>(
    concept: &'a Value,
    mode: &str,
    history: &[Value],
) -> std::result::Result<&'a Value, &'static str> {
    let previous = best(history);
    let review = matches!(mode, "retest" | "review");
    let target = match previous.as_deref() {
        None => "understand",
        Some(level) => BLOOM[(bloom_index(level) + usize::from(!review)).min(BLOOM.len() - 1)],
    };
    let rank = bloom_index(target);
    let questions = concept["questions"].as_array().into_iter().flatten();
    let level = |q: &Value| bloom_index(q["bloom"].as_str().unwrap_or_default());
    if review || mode == "pretest" {
        return questions
            .min_by_key(|q| level(q).abs_diff(rank))
            .ok_or(target);
    }
    // One correct apply answer still needs a second counted answer.
    questions
        .filter(|q| level(q) >= rank || level(q) >= bloom_index("apply"))
        .min_by_key(|q| (level(q) < rank, level(q).abs_diff(rank)))
        .ok_or(target)
}

pub fn next_step(root: &Path, project: &str, at: Option<DateTime<FixedOffset>>) -> Result<Value> {
    let at = at.unwrap_or_else(now);
    let concepts = concepts(root, project)?;
    let model = model(root, project)?;
    let log = log(root, project)?;
    if concepts.is_empty() {
        return Ok(
            json!({"mode": "build", "why": "no concepts yet: write notes, then `careerbrew learn concepts` (skills/careerbrew-learn-project)"}),
        );
    }
    let by_id = concepts
        .iter()
        .map(|row| (text(field(row, "id")), row.clone()))
        .collect::<BTreeMap<_, _>>();
    let (rows, replaced) = study_history(&concepts, &log);
    let history = |id: &str| rows.get(id).map_or(&[][..], Vec::as_slice);
    let eligible = |concept: &Value| {
        strings(field(concept, "prereqs"))
            .iter()
            .all(|parent| mastered(history(parent)))
    };
    let mut skipped = Vec::new();
    for concept in &concepts {
        let id = text(field(concept, "id"));
        if !mastered(history(&id)) && eligible(concept) {
            if let Err(level) = question_at(concept, "quiz", history(&id)) {
                skipped.push(json!({"concept":id, "level":level}));
            }
        }
    }
    let step = |concept: &Value, mode: &str, why: &str| {
        let id = text(field(concept, "id"));
        let question = question_at(concept, mode, history(&id)).ok()?;
        let mut result = json!({"mode": mode, "why": why, "concept": id, "section": concept["section"], "title": concept["title"], "level": question["bloom"], "question": question, "cites": field(concept, "cites").cloned().unwrap_or_else(|| json!([]))});
        let missing = skipped
            .iter()
            .filter(|row| row["concept"] != id)
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            result["skipped"] = json!(missing);
        }
        Some(result)
    };
    let mut retests = model
        .get("retests")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    retests.sort_by(|left, right| left.0.cmp(right.0));
    for (id, schedule) in retests {
        let Some(concept) = by_id.get(id) else {
            continue;
        };
        if replaced.contains(id) && !rows.get(id).is_some_and(|history| mastered(history)) {
            continue;
        }
        for retest in schedule.as_array().into_iter().flatten() {
            if field(retest, "result").is_none() && text(field(retest, "due")) <= stamp_at(at) {
                if let Some(next) = step(
                    concept,
                    "retest",
                    &format!(
                        "{} retest of a mastered concept, in new words",
                        text(field(retest, "kind"))
                    ),
                ) {
                    return Ok(next);
                }
            }
        }
    }
    let due = cards::review_queue(root, &folder(root, project), at)?;
    if let Some(card) = due.iter().find(|card| {
        let id = text(field(card, "id"));
        !replaced.contains(&id) || has_grade(rows.get(&id))
    }) {
        if let Some(next) = step(
            &by_id[&text(field(card, "id"))],
            "review",
            "a spaced review is due",
        ) {
            return Ok(next);
        }
    }
    let touched = log
        .iter()
        .map(|row| text(field(row, "section")))
        .collect::<BTreeSet<_>>();
    let order = order(&concepts)
        .unwrap_or_else(|| concepts.iter().map(|row| text(field(row, "id"))).collect());
    for id in &order {
        let concept = &by_id[id];
        if !touched.contains(&text(field(concept, "section"))) {
            if let Some(next) = step(
                concept,
                "pretest",
                "a new section starts with an unscored pretest: predict before you read",
            ) {
                return Ok(next);
            }
        }
    }
    let open = order
        .iter()
        .filter(|id| !mastered(rows.get(*id).map_or(&[], Vec::as_slice)))
        .cloned()
        .collect::<Vec<_>>();
    if open.is_empty() {
        return Ok(
            json!({"mode": "done", "why": "every concept is mastered; reviews and retests come back on their own"}),
        );
    }
    let mut weak = BTreeMap::<String, Vec<f64>>::new();
    for concept in &concepts {
        weak.entry(text(field(concept, "section")))
            .or_default()
            .push(
                if mastered(
                    rows.get(&text(field(concept, "id")))
                        .map_or(&[], Vec::as_slice),
                ) {
                    1.0
                } else {
                    0.0
                },
            );
    }
    let mut sections: Vec<String> = Vec::new();
    for concept in &concepts {
        let section = text(field(concept, "section"));
        if !sections.contains(&section) {
            sections.push(section);
        }
    }
    sections.sort_by(|left, right| {
        let average = |id: &String| weak[id].iter().sum::<f64>() / weak[id].len() as f64;
        average(left)
            .partial_cmp(&average(right))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for section in sections {
        for id in &open {
            let concept = &by_id[id];
            if text(field(concept, "section")) == section && eligible(concept) {
                let mode = if has_grade(rows.get(id)) {
                    "quiz"
                } else {
                    "teach"
                };
                if let Some(next) = step(concept, mode, "weakest section first, prerequisites done")
                {
                    return Ok(next);
                }
            }
        }
    }
    let why = skipped.iter().map(|row| format!("No {} question is there. Add one before mastery. Update {} with `careerbrew learn concepts <project> <file>`.",text(row.get("level")),text(row.get("concept")))).collect::<Vec<_>>().join(" ");
    Ok(json!({"mode":"build","why":why, "skipped":skipped}))
}
