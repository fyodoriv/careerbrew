//! The readiness facts of a corporate machine (`machine.readiness`) and the
//! redaction terms Python's `privacy.sensitive_terms` reads, with company
//! plugins installed (issue #452). `rust28c_ready.rs` (`machine ready`)
//! prints them; `machine new-user` ends with them too.
//!
//! Every reader here returns None (the caller refuses, exit 64, and Python
//! runs the command) when an input could read differently from Python:
//! - an unsupported evidence pattern or an unsafe linked resource;
//! - a ladder that fails validation or points outside the data root;
//! - a profile that is not a map, or a name or employer that is not text;
//! - a plugin lock or manifest the setup crate refuses.
use super::unowned::repo_root;
use super::Ctx;
use careerbrew_setup::plugins::Installed;
use careerbrew_setup::serde_json::{json, Value};
use careerbrew_setup::value;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use std::path::{Path, PathBuf};

/// The last row of `machine.readiness()`, present only when it fails: the
/// native program must be as new as the source. `scripts/build-native.sh`
/// owns the rule; here it checks the program that runs now. A debug build is
/// not the shipped program, so it has no row (developers and tests run those).
pub(super) fn native_problem() -> Option<Value> {
    let program = std::env::current_exe().ok()?;
    let script = repo_root()?.join("scripts/build-native.sh");
    if cfg!(debug_assertions) || !script.is_file() {
        return None;
    }
    let fresh = std::process::Command::new("bash")
        .arg(script)
        .arg("--check")
        .env("CAREERBREW_NATIVE_BIN", program)
        .output()
        .is_ok_and(|done| done.status.success());
    (!fresh).then(|| {
        json!({
            "ok": false,
            "check": "the native program is built and as new as the source",
            "fix": "scripts/build-native.sh",
        })
    })
}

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

/// The installed plugins (`plugins.installed()`); None when the setup crate
/// refuses the lock or a manifest.
pub(super) fn plugins() -> Option<Vec<Installed>> {
    careerbrew_setup::plugins::installed().ok()
}

/// Use the same profile types and plugin terms as the CLI and public reports.
pub(super) fn terms_for(ctx: &Ctx, plugins: &[Installed]) -> Option<Vec<String>> {
    careerbrew_setup::redaction::sensitive_terms(&ctx.root, plugins)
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

/// Files beneath a directory named in a ladder resource.
fn ladder_directory(root: &Path) -> Option<Vec<PathBuf>> {
    let mut pending = vec![root.to_path_buf()];
    let mut files = Vec::new();
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(folder).ok()? {
            let entry = entry.ok()?;
            entry.file_name().to_str()?;
            let kind = entry.file_type().ok()?;
            if kind.is_dir() {
                pending.push(entry.path());
            } else if kind.is_file() {
                files.push(entry.path());
            } else if kind.is_symlink() {
                return None;
            }
        }
    }
    files.sort();
    Some(files)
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
            let matches = if kind == "ladders" {
                careerbrew_setup::plugins::ladder_matches(&plugin.root, &item)?
            } else {
                glob(&plugin.root, &item)?
            };
            for found in matches {
                let meta = std::fs::symlink_metadata(&found).ok()?;
                if meta.is_dir() {
                    if kind != "ladders" {
                        return None;
                    }
                    out.extend(
                        ladder_directory(&found)?
                            .into_iter()
                            .map(|file| (origin.clone(), file)),
                    );
                } else if meta.is_file() {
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
    careerbrew_career::promo::validate_ladder(&data).ok()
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
            let path = entry.path();
            let target = path.canonicalize().ok()?;
            if !target.is_file() || !target.starts_with(ctx.root.canonicalize().ok()?) {
                return None;
            }
            files.push(path);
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
    let mut settings = match store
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
    let selected = settings.get("selected_team").map(value::to_canon);
    let defaults =
        careerbrew_setup::team_settings::layers(&context, selected.as_ref(), false).ok()?;
    let saved = settings.as_object_mut()?;
    for key in ["ladder", "target_level"] {
        if let Some((default, _)) = defaults.get(key) {
            saved
                .entry(key)
                .or_insert_with(|| value::from_canon(default));
        }
    }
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
    let terms = careerbrew_setup::redaction::plugin_terms(&plugins, 1)?;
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
