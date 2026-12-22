//! The readiness facts of a corporate machine (`machine.readiness`) and the
//! redaction terms Python's `privacy.sensitive_terms` reads, with company
//! plugins installed (issue #452). `rust28c_ready.rs` (`machine ready`)
//! prints them; `machine new-user` ends with them too.
//!
//! Every reader here returns None (the caller refuses, exit 64, and Python
//! runs the command) when an input could read differently from Python:
//! - a manifest `provides` pattern other than a plain path or one `*` in its
//!   last part, a match that is a folder, a symlink or a hidden name in a
//!   globbed folder;
//! - a ladder that fails validation, holds a float (Python compares `1` and
//!   `1.0` as equal), or a user ladder that is not a plain file;
//! - a profile that is not a map, or a name or employer that is not text;
//! - a terms file with a line break `str.splitlines` reads and `lines` does
//!   not;
//! - a plugin lock or manifest the setup crate refuses.
use super::unowned::repo_root;
use super::Ctx;
use careerbrew_setup::plugins::Installed;
use careerbrew_setup::serde_json::{json, Value};
use careerbrew_setup::value;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use std::path::{Path, PathBuf};

/// A data file as `machine._data_files` sees it; None for a symlink.
fn has_data(dir: &Path) -> Option<bool> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Some(false);
    };
    for entry in entries {
        let path = entry.ok()?.path();
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if meta.file_type().is_symlink() {
            return None;
        }
        if meta.is_dir() {
            if has_data(&path)? {
                return Some(true);
            }
        } else if meta.is_file() {
            let name = path.file_name()?.to_string_lossy().into_owned();
            if name != ".DS_Store" && !(name.starts_with('.') && name.ends_with(".lock")) {
                return Some(true);
            }
        }
    }
    Some(false)
}

/// `settings.get(key, default)` as text; None for a non-text value.
fn setting_text(settings: &Value, key: &str, default: &str) -> Option<String> {
    match settings.get(key) {
        None => Some(default.into()),
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => None,
    }
}

/// True when `str.splitlines` would split where `str::lines` does not.
fn odd_breaks(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(
            ch,
            '\r' | '\u{b}'
                | '\u{c}'
                | '\u{1c}'
                | '\u{1d}'
                | '\u{1e}'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        )
    })
}

/// The stripped, non-blank, non-comment lines of a terms file; `min` is the
/// shortest length kept (`privacy._read_terms` keeps 3 and up,
/// `machine.plugin_terms` keeps every length).
pub(super) fn term_lines(text: &str, min: usize) -> Option<Vec<String>> {
    if odd_breaks(text) {
        return None;
    }
    Some(
        text.split_terminator('\n')
            .map(|line| line.trim_matches(careerbrew_policy::text::is_space))
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .filter(|line| line.chars().count() >= min)
            .map(str::to_owned)
            .collect(),
    )
}

/// The installed plugins (`plugins.installed()`); None when the setup crate
/// refuses the lock or a manifest.
pub(super) fn plugins() -> Option<Vec<Installed>> {
    careerbrew_setup::plugins::installed().ok()
}

/// A plugin's terms file (`sensitive_terms_path`), None when it has none.
fn terms_path(plugin: &Installed) -> Option<Option<PathBuf>> {
    match plugin.manifest.get("sensitive_terms") {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(rel)) if rel.is_empty() => Some(None),
        Some(Value::String(rel)) => Some(Some(plugin.root.join(rel))),
        Some(_) => None,
    }
}

/// `machine.plugin_terms()`: every plugin's terms, in lock order.
pub(super) fn plugin_terms(plugins: &[Installed]) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for plugin in plugins {
        if let Some(path) = terms_path(plugin)? {
            out.extend(term_lines(&std::fs::read_to_string(path).ok()?, 1)?);
        }
    }
    Some(out)
}

/// `privacy.sensitive_terms()`: the data root's terms file, the profile's
/// name, employer, email and `sensitive` list, then each plugin's terms,
/// deduplicated and longest first.
pub(super) fn sensitive_terms(ctx: &Ctx, plugins: &[Installed]) -> Option<Vec<String>> {
    let context = Context::from_env().ok()?;
    let store = context.store();
    let mut terms = Vec::new();
    let path = ctx.root.join("sensitive-terms.txt");
    if path.exists() {
        let raw = store.read_text(&path, None, false).ok()??;
        terms.extend(term_lines(&raw, 3)?);
    }
    let profile = profile_map(ctx)?;
    for key in ["name", "employer", "email"] {
        if let Some(Value::String(text)) = profile.get(key) {
            if text.chars().count() >= 3 && text != "Your Name" && text != "Your Employer" {
                terms.push(text.clone());
            }
        }
    }
    match profile.get("sensitive") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            for item in items {
                if let Value::String(text) = item {
                    if text.chars().count() >= 3 {
                        terms.push(text.clone());
                    }
                }
            }
        }
        Some(Value::Bool(false)) => {}
        Some(Value::String(text)) if text.is_empty() => {}
        Some(_) => return None,
    }
    for plugin in plugins {
        if let Some(path) = terms_path(plugin)? {
            if path.exists() {
                let raw = store.read_text(&path, None, false).ok()??;
                terms.extend(term_lines(&raw, 3)?);
            }
        }
    }
    dedupe_longest_first(&mut terms);
    Some(terms)
}

/// `sorted(set(terms), key=len, reverse=True)`: drop repeats, then put the
/// longest term first so redaction removes a whole phrase before its parts.
/// Python's `len` counts code points, as `chars().count()` does. Equal
/// lengths keep set order in Python, which no overlap of two distinct terms
/// can show.
pub(super) fn dedupe_longest_first(terms: &mut Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    terms.retain(|term| seen.insert(term.clone()));
    terms.sort_by_key(|term| std::cmp::Reverse(term.chars().count()));
}

/// `store.read_yaml(profile.yaml, {}) or {}` as a map; None when it is not
/// one.
fn profile_map(ctx: &Ctx) -> Option<Value> {
    let context = Context::from_env().ok()?;
    match context
        .store()
        .read_yaml(
            &ctx.root.join("profile.yaml"),
            Canon::Map(Vec::new()),
            false,
        )
        .ok()?
    {
        Canon::Null => Some(json!({})),
        value @ Canon::Map(_) => Some(value::from_canon(&value)),
        _ => None,
    }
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
        if name.starts_with('.') {
            return None; // `pathlib` and `glob` differ on hidden names
        }
        if name.len() >= prefix.len() + suffix.len()
            && name.starts_with(prefix)
            && name.ends_with(suffix)
        {
            out.push(at.join(&name));
        }
    }
    out.sort();
    Some(out)
}

/// `plugins.resources(kind)`'s plugin part: (origin, file) for each file a
/// plugin provides, in lock order.
pub(super) fn plugin_resources(
    plugins: &[Installed],
    kind: &str,
) -> Option<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    for plugin in plugins {
        let rel = match plugin.manifest.get("provides") {
            None | Some(Value::Null) => continue,
            Some(Value::Object(map)) => map.get(kind),
            Some(_) => return None,
        };
        let items: Vec<String> = match rel {
            None | Some(Value::Null) => continue,
            Some(Value::String(text)) if text.is_empty() => continue,
            Some(Value::String(text)) => vec![text.clone()],
            Some(Value::Array(items)) if items.is_empty() => continue,
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect::<Option<_>>()?,
            Some(_) => return None,
        };
        let origin = plugin.entry.get("origin")?.as_str()?.to_owned();
        for item in items {
            for found in glob(&plugin.root, &item)? {
                let meta = std::fs::symlink_metadata(&found).ok()?;
                if meta.is_dir() {
                    return None; // Python reads the folder with `rglob`
                }
                if meta.is_file() {
                    out.push((origin.clone(), found));
                }
            }
        }
    }
    Some(out)
}

/// True when a value holds a float anywhere.
fn has_float(value: &Value) -> bool {
    match value {
        Value::Number(number) => !(number.is_i64() || number.is_u64()),
        Value::Array(items) => items.iter().any(has_float),
        Value::Object(map) => map.values().any(has_float),
        _ => false,
    }
}

/// One ladder file read and checked like `promo.validate_ladder`.
fn read_ladder(context: &Context, path: &Path) -> Option<Value> {
    let data = match context
        .store()
        .read_yaml(path, Canon::Map(Vec::new()), false)
        .ok()?
    {
        Canon::Null => json!({}),
        value => value::from_canon(&value),
    };
    let data = careerbrew_career::promo::validate_ladder(&data).ok()?;
    if has_float(&data) {
        return None;
    }
    Some(data)
}

/// `promo.ladders()`: base, plugin, then user ladders by id, each with its
/// origin.
pub(super) fn ladders(
    ctx: &Ctx,
    plugins: &[Installed],
) -> Option<std::collections::BTreeMap<String, Value>> {
    let context = Context::from_env().ok()?;
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    let base = repo_root()?.join("knowledge").join("ladders");
    if let Ok(entries) = std::fs::read_dir(&base) {
        let mut files = Vec::new();
        for entry in entries {
            let path = entry.ok()?.path();
            if path.is_file() {
                files.push(path);
            }
        }
        files.sort();
        found.extend(files.into_iter().map(|p| ("base".to_owned(), p)));
    }
    found.extend(plugin_resources(plugins, "ladders")?);
    let user = ctx.root.join("ladders");
    if user.is_dir() {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(&user).ok()? {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            if !name.ends_with(".yaml") {
                continue;
            }
            let meta = std::fs::symlink_metadata(entry.path()).ok()?;
            if name.starts_with('.') || !meta.is_file() {
                return None;
            }
            files.push(entry.path());
        }
        files.sort();
        found.extend(files.into_iter().map(|p| ("user".to_owned(), p)));
    }
    let mut out = std::collections::BTreeMap::new();
    for (origin, path) in found {
        let mut data = read_ladder(&context, &path)?;
        let id = data.get("id")?.as_str()?.to_owned();
        data["origin"] = Value::String(origin);
        out.insert(id, data);
    }
    Some(out)
}

/// `machine.per_user_values_in_plugins()`.
fn shared(plugins: &[Installed]) -> Option<Vec<String>> {
    let context = Context::from_env().ok()?;
    let mut out = Vec::new();
    for (origin, path) in plugin_resources(plugins, "evidence_sources")? {
        let data = match context
            .store()
            .read_yaml(&path, Canon::Map(Vec::new()), false)
            .ok()?
        {
            Canon::Null => json!({}),
            value @ Canon::Map(_) => value::from_canon(&value),
            _ => return None,
        };
        let mut flagged = false;
        for key in ["sources", "connectors"] {
            match data.get(key) {
                None | Some(Value::Null) => {}
                Some(Value::Array(items)) => {
                    flagged |= items.iter().any(careerbrew_setup::machine::per_user);
                }
                Some(_) => return None,
            }
        }
        if flagged {
            out.push(format!("{origin}:{}", path.file_name()?.to_str()?));
        }
    }
    Some(out)
}

/// A ladder map without some keys, as Python's dict comprehension builds it.
fn strip(ladder: &Value, keys: &[&str]) -> Value {
    let mut map = ladder.as_object().cloned().unwrap_or_default();
    for key in keys {
        map.remove(*key);
    }
    Value::Object(map)
}

/// `machine.readiness()`'s facts, the input of `machine.readiness_rows`.
pub(super) fn readiness(ctx: &Ctx) -> Option<Value> {
    let context = Context::from_env().ok()?;
    let store = context.store();
    let settings = match store
        .read_yaml(
            &ctx.root.join("settings.yaml"),
            Canon::Map(Vec::new()),
            false,
        )
        .ok()?
    {
        Canon::Null => json!({}),
        value @ Canon::Map(_) => value::from_canon(&value),
        _ => return None,
    };
    let prof = ctx.root.join("profile.yaml");
    let profile_exists = prof.exists();
    let (job_hunt, name, employer) = if profile_exists {
        let text = store
            .read_text(&prof, Some(""), false)
            .ok()?
            .unwrap_or_default();
        let data = profile_map(ctx)?;
        let field = |key: &str| match data.get(key) {
            None | Some(Value::Null) => Some(Value::Null),
            Some(Value::String(text)) => Some(Value::String(text.clone())),
            Some(_) => None,
        };
        (
            careerbrew_setup::machine::has_job_hunt_fields(&text),
            field("name")?,
            field("employer")?,
        )
    } else {
        (false, Value::Null, Value::Null)
    };
    let mut personal = false;
    for dir in careerbrew_setup::machine::PERSONAL_DIRS {
        personal |= has_data(&ctx.root.join(dir))?;
    }
    let plugins = plugins()?;
    let installed = !plugins.is_empty();
    let verified = installed
        && careerbrew_setup::plugins::verify()
            .ok()?
            .iter()
            .all(|(_, good)| *good);
    let all = ladders(ctx, &plugins)?;
    let generic_path = repo_root()?.join("knowledge/ladders/generic-swe.yaml");
    let generic = match store
        .read_yaml(&generic_path, Canon::Map(Vec::new()), false)
        .ok()?
    {
        Canon::Null => json!({}),
        value @ Canon::Map(_) => value::from_canon(&value),
        _ => return None,
    };
    if has_float(&generic) {
        return None;
    }
    let generic = strip(&generic, &["id", "name"]);
    let real_ladder = all
        .values()
        .filter(|ladder| {
            ladder
                .get("origin")
                .and_then(Value::as_str)
                .is_some_and(|o| o.starts_with("plugin:"))
        })
        .any(|ladder| strip(ladder, &["id", "name", "origin"]) != generic);
    let ladder = setting_text(&settings, "ladder", "generic-swe")?;
    let target = setting_text(&settings, "target_level", "senior")?;
    if target.chars().any(|c| !(' '..='~').contains(&c)) {
        return None; // `report._clean` splits on Unicode whitespace
    }
    let active = all.get(&ladder).cloned().unwrap_or_else(|| json!({}));
    let origin = match active.get("origin") {
        None => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(_) => return None,
    };
    let levels = match active.get("levels") {
        None => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()?,
        Some(_) => return None,
    };
    let synced: Vec<String> = context
        .configured_targets()
        .ok()?
        .into_iter()
        .filter(|target| !context.cloud_synced(target).is_empty())
        .map(|target| target.to_string_lossy().into_owned())
        .collect();
    let shared = shared(&plugins)?;
    // Only the plugins' terms: a personal name or a common-word employer
    // can appear in the repo by chance.
    let terms = plugin_terms(&plugins)?;
    let report = careerbrew_setup::leak_check::scan_repo(&repo_root()?, false, &terms);
    if report
        .findings
        .iter()
        .any(|(_, why)| why == "scan-incomplete")
    {
        return None;
    }
    let mut scan_files: Vec<String> = report.findings.iter().map(|(p, _)| p.clone()).collect();
    scan_files.sort();
    scan_files.dedup();
    Some(json!({
        "role": careerbrew_setup::machine::role().ok()?,
        "profile_exists": profile_exists,
        "job_hunt_fields": job_hunt,
        "profile_name": name,
        "profile_employer": employer,
        "personal_data": personal,
        "installed": installed,
        "verified": verified,
        "real_ladder": real_ladder,
        "active_origin": origin,
        "target_level": target,
        "active_levels": levels,
        "cloud": context.cloud_synced(&ctx.root),
        "synced_targets": synced,
        "shared": shared,
        "terms_count": terms.len(),
        "scan_ok": report.findings.is_empty(),
        "files_scanned": report.files_scanned,
        "scan_files": scan_files,
    }))
}
