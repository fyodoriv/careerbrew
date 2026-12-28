//! rust-29a (issue #452): what Python's `privacy.redact` and the installed
//! company plugins read, shared by the native CLI steps.
//!
//! - `sensitive_terms`: `privacy.sensitive_terms()`: the data root's
//!   `sensitive-terms.txt`, the profile's name, employer, email and
//!   `sensitive` list, then each plugin's terms file, longest first.
//! - `plugin_terms`: `machine.plugin_terms()`, the terms the repo privacy
//!   scan uses.
//! - `terms_or_reason`: the same list, or why there is none.
//! - `plugin_resources`: the plugin part of `plugins.resources(kind)`.
//! - `verify`: `plugins.verify()`, each plugin's files against the hash
//!   the lock keeps.
//! - `exec_allowed`, `origin`: lock entry fields.
//! - `agent_may_read_business`: the merged plugin policy field
//!   (`plugins.effective_policy`).
//!
//! The redaction itself is `careerbrew_policy::outputs::redact`; the lock
//! and manifest reader is `plugins::installed`.
//!
//! Every reader returns None when an input could read differently from
//! Python; the caller then refuses (exit 64) and Python runs the command:
//! - a plugin terms file that looks sealed (`plugin_terms` only);
//! - a profile that is not a map, or a `sensitive` value Python cannot
//!   iterate;
//! - a plugin whose manifest names a terms file that is gone (`gone_terms`
//!   names the plugin: Python reads that as no terms, so no caller may hand
//!   the command over);
//! - a `provides` pattern other than a plain path or one `*` in its last
//!   part, a match that is a folder, a symlink or a hidden name;
//! - a plugin tree with a symlink or a name that is not UTF-8 (Python's
//!   `rglob` and `is_file` see those another way).
use crate::plugins::Installed;
use careerbrew_vault::canon::Canon;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// `privacy.TEMPLATE_PLACEHOLDERS`.
const PLACEHOLDERS: &[&str] = &["Your Name", "Your Employer"];

/// The installed plugins (`plugins.installed()`); None when the lock or a
/// manifest is one the setup crate refuses.
pub fn installed() -> Option<Vec<Installed>> {
    crate::plugins::installed().ok()
}

/// `str.isspace` for one char (what `str.strip()` drops).
pub fn py_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n'
            | '\u{b}'
            | '\u{c}'
            | '\r'
            | '\u{1c}'..='\u{1f}'
            | ' '
            | '\u{85}'
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
    )
}

/// Read an existing term source without creating a key on refusal.
fn read_text(path: &Path) -> Option<String> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    Some(
        context
            .store()
            .read_text(path, None, false)
            .ok()?
            .unwrap_or_default(),
    )
}

/// Where `str.splitlines` splits. A `\r\n` pair gives one empty part more,
/// which the blank filter drops.
fn line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r'
            | '\u{b}'
            | '\u{c}'
            | '\u{1c}'
            | '\u{1d}'
            | '\u{1e}'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// The stripped lines of a terms file that are not blank or comments, with
/// at least `min` characters (`privacy._read_terms` keeps 3 and up,
/// `machine.plugin_terms` keeps every length).
pub fn term_lines(text: &str, min: usize) -> Vec<String> {
    text.split(line_break)
        .map(|line| line.trim_matches(py_space))
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter(|line| line.chars().count() >= min)
        .map(str::to_owned)
        .collect()
}

/// Whether a plugin adds only redaction terms and no workflow inputs.
pub fn terms_only(plugin: &Installed) -> bool {
    plugin.manifest.as_object().is_some_and(|manifest| {
        manifest
            .keys()
            .all(|key| matches!(key.as_str(), "name" | "version" | "sensitive_terms"))
    })
}

/// Whether a plugin adds only redaction terms and evidence sources, which a
/// watcher turn reads through `work collect`'s checks.
pub fn terms_and_sources_only(plugin: &Installed) -> bool {
    plugin.manifest.as_object().is_some_and(|manifest| {
        manifest.iter().all(|(key, value)| match key.as_str() {
            "name" | "version" | "sensitive_terms" => true,
            "provides" => value
                .as_object()
                .is_some_and(|provided| provided.keys().all(|key| key == "evidence_sources")),
            _ => false,
        })
    })
}

/// Whether a watcher turn serves a plugin: it adds only redaction terms,
/// evidence sources, team work hours and whether an agent may read business
/// data.
pub fn watch_served(plugin: &Installed) -> bool {
    let only = |value: &Value, keys: &[&str]| {
        value
            .as_object()
            .is_some_and(|map| map.keys().all(|key| keys.contains(&key.as_str())))
    };
    plugin.manifest.as_object().is_some_and(|manifest| {
        manifest.iter().all(|(key, value)| match key.as_str() {
            "name" | "version" | "sensitive_terms" | "team_settings" => true,
            "provides" => only(value, &["evidence_sources"]),
            "settings_defaults" => only(value, &["work_start", "work_end"]),
            "policy" => {
                only(value, &["agent_may_read_business"])
                    && value["agent_may_read_business"].is_boolean()
            }
            _ => false,
        })
    })
}

/// A plugin's terms file (`sensitive_terms_path`): `str(root / terms) if
/// terms else None`. The outer None refuses a value that is not text.
pub fn terms_path(plugin: &Installed) -> Option<Option<PathBuf>> {
    match plugin.manifest.get("sensitive_terms") {
        None | Some(Value::Null) | Some(Value::Bool(false)) => Some(None),
        Some(Value::String(rel)) if rel.is_empty() => Some(None),
        Some(Value::String(rel)) => Some(Some(plugin.root.join(rel))),
        Some(_) => None,
    }
}

/// `privacy._read_terms(path)` through the store.
fn read_terms(path: &Path) -> Option<Vec<String>> {
    if !path.try_exists().ok()? {
        return Some(Vec::new());
    }
    Some(term_lines(&read_text(path)?, 3))
}

/// The first plugin whose manifest names a terms file that is not there.
pub fn gone_terms(plugins: &[Installed]) -> Option<&str> {
    plugins
        .iter()
        .find(|plugin| {
            matches!(terms_path(plugin), Some(Some(path)) if matches!(path.try_exists(), Ok(false)))
        })
        .map(|plugin| plugin.name.as_str())
}

/// Why nothing may run while a plugin's terms file is gone, with the two
/// commands that repair it. None when every named file is there.
pub fn gone_message(plugins: &[Installed]) -> Option<String> {
    let name = gone_terms(plugins)?;
    let entry = &plugins.iter().find(|plugin| plugin.name == name)?.entry;
    let text = |key: &str| {
        entry
            .get(key)
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
    };
    let quoted = |value: &str| match value.contains(char::is_whitespace) {
        true => format!("'{value}'"),
        false => value.to_owned(),
    };
    let source =
        text("local_path").or_else(|| text("source").filter(|source| *source != "local-folder"));
    let mut add = match (source, text("tag"), text("signer")) {
        (Some(source), Some(tag), Some(signer)) => format!(
            "careerbrew plugin add {} --signer {}",
            quoted(&format!("{source}@{tag}")),
            quoted(signer)
        ),
        (Some(source), _, _) => format!("careerbrew plugin add {}", quoted(source)),
        _ => "careerbrew plugin add <its folder>".to_owned(),
    };
    if entry.get("exec_allowed") == Some(&Value::Bool(true)) {
        add.push_str(" --allow-exec");
    }
    Some(format!(
        "installed plugin {name} names a terms file that is gone, so nothing ran (fix: `{add}` to install it again, or `careerbrew plugin remove {name}`)"
    ))
}

/// `sensitive_terms` over the installed plugins of `root`, or why there is no
/// list: which input failed and what repairs it. A reason never holds a term.
pub fn terms_or_reason(root: &Path) -> Result<Vec<String>, String> {
    // The plugins are read from `CAREERBREW_HOME`, so it must be `root`.
    let home = std::env::var_os("CAREERBREW_HOME").map(PathBuf::from);
    if home.as_deref() != Some(root) {
        return Err(
            "the data folder is not CAREERBREW_HOME (fix: set CAREERBREW_HOME to the data folder)"
                .to_owned(),
        );
    }
    let plugins =
        crate::plugins::installed().map_err(|error| plugins_reason(root, &error.message))?;
    read_all(root, &plugins)
}

/// The terms for a text about to be printed or saved. Without a term source in
/// `root` the list is empty and `CAREERBREW_HOME` does not matter. A source that
/// cannot be read is an error, never an empty list.
pub fn terms_for_print(root: &Path) -> Result<Vec<String>, String> {
    let sources = ["sensitive-terms.txt", "profile.yaml", "plugins.lock.json"];
    if sources
        .iter()
        .all(|name| matches!(root.join(name).try_exists(), Ok(false)))
    {
        return Ok(Vec::new());
    }
    terms_or_reason(root)
}

/// The first `limit` chars of `text`, with no part of a private term left by the
/// cut. The terms of `CAREERBREW_HOME` are read only when `text` is longer than
/// the limit; a failed read is an error.
pub fn cut_hidden(text: &str, limit: usize) -> Result<String, String> {
    if text.chars().nth(limit).is_none() {
        return Ok(text.to_owned());
    }
    let root = std::env::var_os("CAREERBREW_HOME")
        .filter(|value| !value.is_empty())
        .ok_or("cannot read the private terms: CAREERBREW_HOME is not set")?;
    let terms = terms_for_print(Path::new(&root))?;
    Ok(careerbrew_policy::outputs::cut(text, limit, &terms))
}

/// [`cut_hidden`] where the caller cannot fail: an unread term list puts the
/// reason in the place of the text, never a plain cut.
pub fn cut_hidden_or_reason(text: &str, limit: usize) -> String {
    cut_hidden(text, limit).unwrap_or_else(|reason| format!("(not shown: {reason})"))
}

/// Why one input file gave no text. A sealed file needs its key.
fn unread(path: &Path, name: &str, fix: &str) -> String {
    match std::fs::read(path) {
        Ok(bytes) if bytes.starts_with(careerbrew_vault::MAGIC) => format!(
            "{name} is sealed and no key opens it (fix: restore the key from your password manager)"
        ),
        _ => format!("cannot read {name} (fix: {fix})"),
    }
}

/// Why the installed plugins cannot be read. The loader's own message can
/// quote a path from a manifest, so only the plugin's name is taken from it.
fn plugins_reason(root: &Path, message: &str) -> String {
    let lock_reads = crate::context().is_ok_and(|ctx| crate::plugins::lock(&ctx).is_ok());
    if !lock_reads {
        return unread(
            &root.join("plugins.lock.json"),
            "plugins.lock.json",
            "`careerbrew data edit plugins.lock.json`",
        );
    }
    match message
        .strip_prefix("installed plugin ")
        .and_then(|rest| rest.split_once(" has an invalid manifest"))
    {
        Some((name, _)) => format!(
            "installed plugin {name} has an invalid manifest (fix: `careerbrew plugin add <its folder>` again, or `careerbrew plugin remove {name}`)"
        ),
        None => "cannot read an installed plugin's manifest (fix: `careerbrew plugin list`, then add or remove the plugin again)".to_owned(),
    }
}

/// YAML reads an unquoted day as a date, not as text, so Python's
/// `isinstance(value, str)` skips it.
fn without_dates(value: Canon) -> Canon {
    match value {
        Canon::Date(_) | Canon::DateTime(_) => Canon::Null,
        Canon::List(items) => Canon::List(items.into_iter().map(without_dates).collect()),
        other => other,
    }
}

/// The items `for extra in profile.get("sensitive", []) or []` gives that are
/// text: a list's items or a map's keys. A text gives single characters, all
/// too short. None for a value Python cannot iterate.
fn extras(value: &Canon) -> Option<Vec<String>> {
    let text = |item: &Canon| match item {
        Canon::Str(text) => Some(text.clone()),
        _ => None,
    };
    match value {
        Canon::Null | Canon::Bool(false) | Canon::Str(_) => Some(Vec::new()),
        Canon::List(items) => Some(items.iter().filter_map(text).collect()),
        Canon::Map(pairs) => Some(pairs.iter().filter_map(|(key, _)| text(key)).collect()),
        _ if matches!(crate::value::from_canon(value).as_f64(), Some(n) if n == 0.0) => {
            Some(Vec::new())
        }
        _ => None,
    }
}

/// `store.read_yaml(profile.yaml, {}) or {}`: the map, and the terms of its
/// `sensitive` value. None for a value Python would not read as a map.
pub fn profile(root: &Path) -> Option<(serde_json::Map<String, Value>, Vec<String>)> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let raw = context
        .store()
        .read_yaml(&root.join("profile.yaml"), Canon::Map(Vec::new()), false)
        .ok()?;
    let sensitive = match &raw {
        Canon::Map(pairs) => match pairs
            .iter()
            .rev()
            .find(|(key, _)| matches!(key, Canon::Str(key) if key == "sensitive"))
        {
            Some((_, value)) => extras(value)?,
            None => Vec::new(),
        },
        _ => Vec::new(),
    };
    let raw = match raw {
        Canon::Map(pairs) => Canon::Map(
            pairs
                .into_iter()
                .map(|(key, value)| (key, without_dates(value)))
                .collect(),
        ),
        other => other,
    };
    let map = match crate::value::from_canon(&raw) {
        Value::Object(map) => map,
        Value::Null | Value::Bool(false) => Default::default(),
        Value::String(text) if text.is_empty() => Default::default(),
        Value::Array(items) if items.is_empty() => Default::default(),
        _ => return None,
    };
    Some((map, sensitive))
}

/// `privacy.sensitive_terms()` for the data root `root` and the installed
/// `plugins`: every term once, longest first. Python sorts a set, so terms
/// of one length keep no set order there; here they keep file order.
pub fn sensitive_terms(root: &Path, plugins: &[Installed]) -> Option<Vec<String>> {
    read_all(root, plugins).ok()
}

/// `sensitive_terms`, with the input that failed.
fn read_all(root: &Path, plugins: &[Installed]) -> Result<Vec<String>, String> {
    if let Some(reason) = gone_message(plugins) {
        return Err(reason);
    }
    let list = root.join("sensitive-terms.txt");
    let mut terms = read_terms(&list).ok_or_else(|| {
        unread(
            &list,
            "sensitive-terms.txt",
            "`careerbrew data edit sensitive-terms.txt`",
        )
    })?;
    let (profile, sensitive) = profile(root).ok_or_else(|| {
        unread(
            &root.join("profile.yaml"),
            "profile.yaml",
            "`careerbrew data edit profile.yaml`; it must be a map, and `sensitive` a list",
        )
    })?;
    for key in ["name", "employer", "email"] {
        if let Some(Value::String(text)) = profile.get(key) {
            if text.chars().count() >= 3 && !PLACEHOLDERS.contains(&text.as_str()) {
                terms.push(text.clone());
            }
        }
    }
    terms.extend(
        sensitive
            .into_iter()
            .filter(|text| text.chars().count() >= 3),
    );
    for plugin in plugins {
        let name = &plugin.name;
        let repair = format!(
            "`careerbrew plugin add <its folder>` again, or `careerbrew plugin remove {name}`"
        );
        let path = terms_path(plugin).ok_or_else(|| {
            format!("cannot read the terms file of plugin {name} (fix: {repair})")
        })?;
        if let Some(path) = path {
            let input = format!("the terms file of plugin {name}");
            terms.extend(read_terms(&path).ok_or_else(|| unread(&path, &input, &repair))?);
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    terms.retain(|term| seen.insert(term.clone()));
    terms.sort_by_key(|term| std::cmp::Reverse(term.chars().count()));
    Ok(terms)
}

/// `machine.plugin_terms()`: the terms of each plugin's file with at least
/// `min` characters (Python keeps every length), in lock order, read as
/// plain text. A missing file raises in Python, and a sealed one reads as
/// noise there: None.
pub fn plugin_terms(plugins: &[Installed], min: usize) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for plugin in plugins {
        if let Some(path) = terms_path(plugin)? {
            let text = std::fs::read_to_string(path).ok()?;
            if text.starts_with("gAAAAA") || text.starts_with("CBV1\n") {
                return None;
            }
            out.extend(term_lines(&text, min));
        }
    }
    Some(out)
}

/// The matches of one `Path.glob(pattern)` under `root`, sorted; None for a
/// pattern or a tree this port does not read like `pathlib`.
fn glob(root: &Path, pattern: &str) -> Option<Vec<PathBuf>> {
    if pattern.starts_with('/') || pattern.contains(['?', '[', ']', '\\']) {
        return None;
    }
    let parts: Vec<&str> = pattern.split('/').collect();
    let (last, dirs) = parts.split_last()?;
    let mut at = root.to_path_buf();
    for part in dirs {
        if part.is_empty() || *part == "." || *part == ".." || part.contains('*') {
            return None;
        }
        at = at.join(part);
        match std::fs::symlink_metadata(&at) {
            Err(_) => return Some(Vec::new()),
            Ok(meta) if meta.file_type().is_symlink() => return None,
            Ok(meta) if !meta.is_dir() => return Some(Vec::new()),
            Ok(_) => {}
        }
    }
    if last.is_empty() || *last == "." || *last == ".." {
        return None;
    }
    let stars = last.matches('*').count();
    if stars == 0 {
        let path = at.join(last);
        return match std::fs::symlink_metadata(&path) {
            Err(_) => Some(Vec::new()),
            Ok(meta) if meta.file_type().is_symlink() => None,
            Ok(_) => Some(vec![path]),
        };
    }
    if stars > 1 {
        return None;
    }
    let (prefix, suffix) = last.split_once('*')?;
    let Ok(entries) = std::fs::read_dir(&at) else {
        return Some(Vec::new());
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        let hit = name.len() >= prefix.len() + suffix.len()
            && name.starts_with(prefix)
            && name.ends_with(suffix);
        if !hit {
            continue; // a name the pattern cannot match (`.DS_Store`)
        }
        if name.starts_with('.') {
            return None; // `pathlib` and `glob` differ on hidden names
        }
        out.push(at.join(&name));
    }
    out.sort();
    Some(out)
}

/// A lock entry's `origin` (`plugin:<name>`).
pub fn origin(plugin: &Installed) -> Option<String> {
    plugin
        .entry
        .get("origin")
        .and_then(Value::as_str)
        .map(str::to_owned)
}

/// A lock entry's `exec_allowed`, read as Python's truth test; None for a
/// value this port does not read.
pub fn exec_allowed(plugin: &Installed) -> Option<bool> {
    match plugin.entry.get("exec_allowed") {
        None | Some(Value::Null) => Some(false),
        Some(Value::Bool(allowed)) => Some(*allowed),
        Some(_) => None,
    }
}

/// `plugins.resources(kind)`'s plugin part: (origin, file) for each file a
/// plugin provides, in lock order.
pub fn plugin_resources(plugins: &[Installed], kind: &str) -> Option<Vec<(String, PathBuf)>> {
    plugin_resource_files(plugins, kind, false)
}

/// Ladder manifests may name a directory. Load its plain files in the
/// same order as Python's sorted recursive glob.
pub fn plugin_ladders(plugins: &[Installed]) -> Option<Vec<(String, PathBuf)>> {
    plugin_resource_files(plugins, "ladders", true)
}

fn plugin_resource_files(
    plugins: &[Installed],
    kind: &str,
    recursive: bool,
) -> Option<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    for plugin in plugins {
        let rel = match plugin.manifest.get("provides") {
            None | Some(Value::Null) => continue,
            Some(Value::Object(map)) => map.get(kind),
            Some(_) => return None,
        };
        let items: Vec<String> = match rel {
            None | Some(Value::Null) | Some(Value::Bool(false)) => continue,
            Some(Value::String(text)) if text.is_empty() => continue,
            Some(Value::String(text)) => vec![text.clone()],
            Some(Value::Array(items)) if items.is_empty() => continue,
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect::<Option<_>>()?,
            Some(_) => return None,
        };
        let origin = origin(plugin)?;
        for item in items {
            for found in glob(&plugin.root, &item)? {
                let meta = std::fs::symlink_metadata(&found).ok()?;
                if meta.is_dir() {
                    if !recursive {
                        return None;
                    }
                    let mut files = Vec::new();
                    folder_files(&found, &mut files)?;
                    files.sort();
                    out.extend(files.into_iter().map(|file| (origin.clone(), file)));
                }
                if meta.is_file() {
                    out.push((origin.clone(), found));
                }
            }
        }
    }
    Some(out)
}

fn folder_files(dir: &Path, out: &mut Vec<PathBuf>) -> Option<()> {
    for entry in std::fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        entry.file_name().to_str()?;
        let path = entry.path();
        let kind = entry.file_type().ok()?;
        if kind.is_dir() {
            folder_files(&path, out)?;
        } else if kind.is_file() {
            out.push(path);
        } else {
            return None;
        }
    }
    Some(())
}

/// True when every entry under `dir` is a plain file or folder with a
/// UTF-8 name: then the setup crate's `tree_hash` reads it as Python does.
pub fn plain_tree(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return false;
        };
        if entry.file_name().to_str().is_none() {
            return false;
        }
        let Ok(meta) = std::fs::symlink_metadata(entry.path()) else {
            return false;
        };
        if meta.file_type().is_symlink() {
            return false;
        }
        if meta.is_dir() && !plain_tree(&entry.path()) {
            return false;
        }
        if !meta.is_dir() && !meta.is_file() {
            return false;
        }
    }
    true
}

/// `plugins.verify()`: (name, files unchanged) per plugin, in lock order.
pub fn verify(plugins: &[Installed]) -> Option<Vec<(String, bool)>> {
    let mut out = Vec::new();
    for plugin in plugins {
        // `".git" not in p.parts` reads the whole path in Python.
        if plugin
            .root
            .components()
            .any(|part| part.as_os_str() == ".git")
        {
            return None;
        }
        let meta = std::fs::symlink_metadata(&plugin.root).ok()?;
        if !meta.is_dir() || !plain_tree(&plugin.root) {
            return None;
        }
        let want = plugin.entry.get("tree_sha256")?.as_str()?;
        let have = crate::plugins::tree_hash(&plugin.root).ok()?;
        out.push((plugin.name.clone(), have == want));
    }
    Some(out)
}

/// `bool(plugins.effective_policy().get("agent_may_read_business"))`.
pub fn agent_may_read_business(plugins: &[Installed]) -> Option<bool> {
    if plugins.is_empty() {
        return Some(false);
    }
    let policy = crate::plugins::effective_policy().ok()?;
    match policy.get("agent_may_read_business") {
        None | Some(Value::Null) => Some(false),
        Some(Value::Bool(value)) => Some(*value),
        Some(_) => None,
    }
}
