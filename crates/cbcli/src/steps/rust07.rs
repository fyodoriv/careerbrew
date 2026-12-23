//! Native CLI handlers owned by `rust-07` (see `steps/mod.rs`).
//!
//! `init` copies the example files into the data root, as Python's
//! `cli.cmd_init` does. Every check that could make Python fail, and every
//! input that could make its `privacy.redact` change the output, is read
//! before the first write; any doubt refuses (exit 64) and Python runs it.
//!
//! `machine set personal [--label <label>]` writes `machine.yaml`, as
//! Python's `machine.set_role` does for the personal role. It is served only
//! when the file is missing, empty, or holds just `role` and `label`, and
//! every value written is a plain YAML word (see `plain_word`), so the text
//! equals PyYAML's `safe_dump`. The corporate role (which deletes folders)
//! and anything else go to Python.
//!
//! `plugin refresh` also handles one local plugin through `plugin_install`.
//! An empty refresh needs no installed plugin or agent command fragment.
//! Evidence splitting counts local sources and connectors when no plugin
//! supplies evidence. Python handles shared files and any reinstall.
//!
//! `plugin add <folder> [--allow-exec]` takes the narrow path below for a
//! simple local plugin, else `plugin_install`. A missing
//! local path prints git's clone error. `plugin remove <name>` serves the
//! "not installed" error, and removes the only installed plugin when it
//! owns no command and there is no agent command fragment; it refuses
//! `--purge-data`. `plugin update` serves the "no signed release" error
//! (Python verifies signatures) and `settings team <name>` is served whole.
//! Their lines are redacted as `cli.say` does. Git URLs, `--signer` and
//! other plugins go to Python.
use super::{say_text, Ctx};
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust07.rs`.
pub const COMMANDS: &[&str] = &[
    "plugin.update",
    "settings.team",
    "init",
    "machine.set",
    "plugin.refresh",
    "machine.split-plugin-evidence",
    "plugin.add",
    "plugin.remove",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-07",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    match name {
        "plugin.update" => check_release(ctx, args.text("name")?, args.text("tag")?),
        "settings.team" => select_team(ctx, args.text("name")?),
        "init" => init(ctx),
        "machine.set" => machine_set(args.text("role")?, args, ctx),
        "plugin.refresh" => plugin_refresh(ctx),
        "machine.split-plugin-evidence" => split_plugin_evidence(args.flag("dry_run"), ctx),
        "plugin.add" if args.text("signer").is_some() => {
            let source = args.text("source")?;
            let signer = args.text("signer")?;
            let Some((url, tag)) = source.rsplit_once('@').filter(|(url, _)| !url.is_empty())
            else {
                return ctx.python_error(
                    "plugin.add",
                    "pluginerror",
                    "missing release tag (fix: use <git-url>@<tag> with --signer)",
                );
            };
            super::plugin_git::install(
                ctx,
                name,
                url,
                args.flag("allow_exec"),
                None,
                Some(super::plugin_git::Release { tag, signer }),
            )
        }
        "plugin.add" => plugin_add(args, ctx)
            .or_else(|| super::plugin_install::serve_add(args, ctx))
            .or_else(|| missing_source(args, ctx))
            .or_else(|| {
                let source = args.text("source")?;
                if !source.contains("://") && !source.contains(':') {
                    return None;
                }
                super::plugin_git::install(ctx, name, source, args.flag("allow_exec"), None, None)
            }),
        "plugin.remove" => plugin_remove(args, ctx),
        _ => None,
    }
}

/// `privacy.TEMPLATE_PLACEHOLDERS`: unedited example values, never terms.
const PLACEHOLDERS: &[&str] = &["Your Name", "Your Employer"];

/// Characters Python's `str.splitlines` splits on, besides `\n`, and the
/// universal-newline `\r` that `read_text` would translate. Example text
/// holding any of them is left to Python.
fn odd_text(text: &str) -> bool {
    text.chars().any(|ch| {
        matches!(
            ch,
            '\r' | '\u{b}'
                | '\u{c}'
                | '\u{1c}'
                | '\u{1d}'
                | '\u{1e}'
                | '\u{1f}'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        )
    })
}

/// True when `pathlib.Path` prints `path` unchanged (a private copy of the
/// `routed` rule).
fn plain_path(path: &str) -> bool {
    !(path.contains("//")
        || path.contains("/./")
        || path.starts_with("./")
        || path.ends_with("/.")
        || (path.len() > 1 && path.ends_with('/'))
        || path == ".")
}

/// The key file and home the vault context reads must be the ones Python
/// resolves: a set, non-empty `HOME`, and no `~user` key path.
fn env_is_plain() -> bool {
    if std::env::var("HOME").map_or(true, |home| home.is_empty()) {
        return false;
    }
    for key in ["CAREERBREW_KEY_FILE", "CAREERBREW_PAIR_KEY_FILE"] {
        if let Ok(value) = std::env::var(key) {
            if value.starts_with('~') && !(value == "~" || value.starts_with("~/")) {
                return false;
            }
        }
    }
    true
}

/// `machine.role() == "corporate"`, or None when Python could fail or read
/// the file differently (a top level that is neither a mapping nor empty,
/// two `role` keys, an unreadable or sealed file without its key).
fn corporate(store: &careerbrew_vault::store::Store, root: &Path) -> Option<bool> {
    let info = store
        .read_yaml(&root.join("machine.yaml"), Canon::Map(Vec::new()), true)
        .ok()?;
    let Canon::Map(items) = info else {
        return None;
    };
    let roles: Vec<&Canon> = items
        .iter()
        .filter(|(key, _)| matches!(key, Canon::Str(key) if key == "role"))
        .map(|(_, value)| value)
        .collect();
    if roles.len() > 1 {
        return None;
    }
    Some(matches!(roles.first(), Some(Canon::Str(role)) if role == "corporate"))
}

/// The repo whose `profile/examples` Python reads: the console script
/// passes it in `CAREERBREW_NATIVE_REPO`; a direct run uses the checkout
/// the binary was built from.
fn examples_dir() -> Option<PathBuf> {
    let repo = match std::env::var("CAREERBREW_NATIVE_REPO") {
        Ok(repo) if repo.starts_with('/') => PathBuf::from(repo),
        Ok(_) => return None,
        Err(_) => PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../..")),
    };
    let dir = repo.join("profile/examples");
    dir.is_dir().then_some(dir)
}

/// Every file under `dir`, relative to `base`. None on a symlink, a
/// non-UTF-8 name or a read error: `Path.rglob` may treat those otherwise.
fn example_files(base: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> Option<()> {
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        let meta = std::fs::symlink_metadata(&path).ok()?;
        path.file_name()?.to_str()?;
        if meta.file_type().is_symlink() {
            return None;
        } else if meta.is_dir() {
            example_files(base, &path, out)?;
        } else if meta.is_file() {
            out.push(path.strip_prefix(base).ok()?.to_path_buf());
        } else {
            return None;
        }
    }
    Some(())
}

/// True when `privacy.sensitive_terms` finds no term in this
/// `sensitive-terms.txt` text (lines that are empty, comments, or shorter
/// than three characters).
fn no_terms_in_list(text: &str) -> bool {
    careerbrew_setup::redaction::term_lines(text, 3).is_empty()
}

/// True when `privacy.sensitive_terms` takes no term from this
/// `profile.yaml` text: name, employer and email are absent, short, not
/// text, or placeholders, and `sensitive` holds no text of three or more.
fn no_terms_in_profile(text: &str) -> bool {
    let Ok(value) = careerbrew_vault::json_yaml::yaml_read(text) else {
        return false;
    };
    let items = match value {
        Canon::Null => return true,
        Canon::Map(items) => items,
        _ => return false,
    };
    let mut seen: Vec<&str> = Vec::new();
    for (key, value) in &items {
        let Canon::Str(key) = key else {
            continue;
        };
        if seen.contains(&key.as_str()) {
            return false;
        }
        seen.push(key);
        match key.as_str() {
            "name" | "employer" | "email" => {
                if let Canon::Str(text) = value {
                    if text.chars().count() >= 3 && !PLACEHOLDERS.contains(&text.as_str()) {
                        return false;
                    }
                }
            }
            "sensitive" => match value {
                Canon::Null | Canon::Bool(false) => {}
                Canon::List(extra) => {
                    if extra
                        .iter()
                        .any(|item| matches!(item, Canon::Str(text) if text.chars().count() >= 3))
                    {
                        return false;
                    }
                }
                _ => return false,
            },
            _ => {}
        }
    }
    true
}

/// True when every folder between `root` and `target` is a folder or is
/// missing, so `mkdir(parents=True)` cannot fail.
fn parents_ok(root: &Path, target: &Path) -> bool {
    let mut dir = target.parent();
    while let Some(path) = dir {
        if path == root {
            return true;
        }
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return false,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return false,
        }
        dir = path.parent();
    }
    false
}

fn init(ctx: &Ctx) -> Option<Outcome> {
    // Python prints through `privacy.redact`. This run keeps every file that
    // is already there and checks below that a file it writes adds no term,
    // so the terms read now are the ones Python reads after the writes.
    if !env_is_plain() {
        return None;
    }
    let terms = ctx.say_terms()?;
    let root_text = ctx.root.to_str()?;
    if !root_text.starts_with('/') || !plain_path(root_text) {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let corporate = corporate(&store, &ctx.root)?;
    let examples = examples_dir()?;
    let mut files = Vec::new();
    example_files(&examples, &examples, &mut files)?;
    files.sort();
    let mut plan: Vec<(PathBuf, String, String)> = Vec::new();
    for relative in files {
        let first = relative.components().next()?.as_os_str().to_str()?;
        if corporate && careerbrew_setup::machine::PERSONAL_DIRS.contains(&first) {
            continue;
        }
        let target = ctx.root.join(&relative);
        match std::fs::symlink_metadata(&target) {
            Ok(meta) if meta.file_type().is_symlink() => return None,
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
        if !parents_ok(&ctx.root, &target) {
            return None;
        }
        let mut text = std::fs::read_to_string(examples.join(&relative)).ok()?;
        if odd_text(&text) {
            return None;
        }
        let shown = relative.to_str()?.to_owned();
        if corporate && shown == "profile.yaml" {
            text = careerbrew_setup::machine::work_profile(&text);
        }
        if shown == "sensitive-terms.txt" && !no_terms_in_list(&text) {
            return None;
        }
        if shown == "profile.yaml" && !no_terms_in_profile(&text) {
            return None;
        }
        plan.push((target, text, shown));
    }
    // The first sealed write creates the key in Python; load (or create) it
    // first so a key error refuses before any data file is written.
    if !plan.is_empty() && store.encryption_enabled() {
        careerbrew_vault::synthetic::key_for_data(&vault.root, &vault.key_file, true).ok()?;
    }
    let mut created = Vec::new();
    for (target, text, shown) in plan {
        let parent = target.parent()?;
        if std::fs::create_dir_all(parent).is_err() || store.write_text(&target, &text).is_err() {
            // Nothing is written before the first file; a later IO failure
            // is left to Python, whose rerun skips the files already there.
            return None;
        }
        created.push(shown);
    }
    let next = if corporate {
        "next: set name and employer with `careerbrew data set profile.yaml --name '<name>' --employer '<employer>'`, then follow docs/corporate-machine.md"
    } else {
        "next: `careerbrew data edit profile.yaml`, then `careerbrew ops install` to scan and evaluate jobs with career-ops"
    };
    let list = if created.is_empty() {
        "none (all present)".to_owned()
    } else {
        created.join(", ")
    };
    Some(Outcome {
        stdout: say_text(&format!("data root: {root_text}"), &terms)
            + &say_text(
                &format!("created {} file(s): {list}", created.len()),
                &terms,
            )
            + &say_text(next, &terms),
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// True when PyYAML's `safe_dump` writes `text` as a plain scalar that
/// `safe_load` reads back as the same text: a letter, then letters,
/// digits, `_`, `.`, `/` or `-`, at most 64 characters, and not one of the
/// YAML 1.1 boolean or null words.
fn plain_word(text: &str) -> bool {
    let bytes = text.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && bytes[0].is_ascii_alphabetic()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'/' | b'-'))
        && !["yes", "no", "on", "off", "true", "false", "null"]
            .contains(&text.to_ascii_lowercase().as_str())
}

/// `machine.set_role("personal", label)`: `{**info(), "role": "personal",
/// "label": label or info().get("label") or "personal"}` written with
/// `store.write_yaml`. The output line goes through `privacy.redact`;
/// `machine.yaml` is not one of the files that give it terms.
fn machine_set(role: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if role != "personal" || !env_is_plain() {
        return None;
    }
    let terms = ctx.say_terms()?;
    let label = args.text("label").unwrap_or("");
    if !label.is_empty() && !plain_word(label) {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let path = ctx.root.join("machine.yaml");
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.file_type().is_file() => {}
        Ok(_) => return None,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    let info = store.read_yaml(&path, Canon::Map(Vec::new()), true).ok()?;
    let Canon::Map(items) = info else {
        return None;
    };
    // Only `role` and `label`, once each, as plain words: PyYAML then
    // writes each as `key: value` in the mapping's order.
    let mut pairs: Vec<(String, String)> = Vec::new();
    for (key, value) in items {
        let (Canon::Str(key), Canon::Str(value)) = (key, value) else {
            return None;
        };
        if !matches!(key.as_str(), "role" | "label")
            || pairs.iter().any(|(seen, _)| *seen == key)
            || !plain_word(&value)
        {
            return None;
        }
        pairs.push((key, value));
    }
    let old_label = pairs
        .iter()
        .find(|(key, _)| key == "label")
        .map(|(_, value)| value.clone());
    let new_label = if label.is_empty() {
        old_label.unwrap_or_else(|| "personal".to_owned())
    } else {
        label.to_owned()
    };
    for (key, value) in [("role", role.to_owned()), ("label", new_label)] {
        match pairs.iter_mut().find(|(name, _)| name == key) {
            Some(pair) => pair.1 = value,
            None => pairs.push((key.to_owned(), value)),
        }
    }
    let text: String = pairs
        .iter()
        .map(|(key, value)| format!("{key}: {value}\n"))
        .collect();
    // The first sealed write creates the key in Python; load (or create) it
    // first so a key error refuses before the file is written.
    if store.encryption_enabled() {
        careerbrew_vault::synthetic::key_for_data(&vault.root, &vault.key_file, true).ok()?;
    }
    store.write_text(&path, &text).ok()?;
    Some(Outcome {
        stdout: say_text(&format!("role set: {role}"), &terms),
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// True when `path` is absent: no file, folder or link (even a broken one).
fn absent(path: &Path) -> Option<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Some(false),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(true),
        Err(_) => None,
    }
}

/// No plugin is installed and no agent command fragment exists, so
/// Python's `plugins.installed()` is empty and `_sync_command_sources`
/// writes nothing and runs no deployer. The caller redacts what it prints.
fn no_plugins(ctx: &Ctx) -> Option<()> {
    if !absent(&ctx.root.join("plugins.lock.json"))? || !absent(&ctx.root.join("agentbrew"))? {
        return None;
    }
    let root_text = ctx.root.to_str()?;
    root_text.starts_with('/').then_some(())
}

fn plugin_refresh(ctx: &Ctx) -> Option<Outcome> {
    if no_plugins(ctx).is_none() {
        return refresh_installed(ctx);
    }
    let terms = ctx.say_terms()?;
    Some(Outcome {
        stdout: say_text("refreshed 0 plugin(s): none installed", &terms),
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// The number of entries under `key` in one private evidence file, as
/// both `split_plugin_evidence` (`.get(key) or []`) and
/// `evidence.sources_list` (`.get(key, [])`, each entry unpacked as a
/// mapping) read it; None where either could fail or read it otherwise.
fn evidence_count(store: &careerbrew_vault::store::Store, path: &Path, key: &str) -> Option<usize> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() => {}
        Ok(_) => return None,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(0),
        Err(_) => return None,
    }
    let value = store.read_yaml(path, Canon::Map(Vec::new()), false).ok()?;
    let Canon::Map(items) = value else {
        return None;
    };
    let mut found: Option<&Canon> = None;
    let mut seen: Vec<&str> = Vec::new();
    for (name, value) in &items {
        let Canon::Str(name) = name else {
            continue;
        };
        if seen.contains(&name.as_str()) {
            return None;
        }
        seen.push(name);
        if name == key {
            found = Some(value);
        }
    }
    match found {
        None => Some(0),
        Some(Canon::List(entries)) if entries.iter().all(|it| matches!(it, Canon::Map(_))) => {
            Some(entries.len())
        }
        Some(_) => None,
    }
}

/// The repo whose `knowledge/` Python reads (`paths.REPO_ROOT`).
fn repo_root() -> Option<PathBuf> {
    match std::env::var("CAREERBREW_NATIVE_REPO") {
        Ok(repo) if repo.starts_with('/') => Some(PathBuf::from(repo)),
        Ok(_) => None,
        Err(_) => Some(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))),
    }
}

/// The `machine.split_evidence` row Python's `events.emit` appends, keys
/// sorted.
fn split_row(dry_run: bool) -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let status = if dry_run { "dry_run" } else { "none" };
    let mut out = format!(
        "{{\"event\": \"machine.split_evidence\", \"left\": 0, \"moved\": 0, \"skipped\": 0, \"status\": \"{status}\", \"ts\": "
    );
    crate::render::py_string(&crate::events::stamp(secs), &mut out);
    out.push_str(", \"v\": ");
    crate::render::py_string(crate::events::version(), &mut out);
    out.push_str("}\n");
    out
}

/// `machine.split_plugin_evidence` with no plugin evidence: nothing moves
/// and nothing is written except the `work` folder `paths.sub` makes.
fn split_plugin_evidence(dry_run: bool, ctx: &Ctx) -> Option<Outcome> {
    if ctx.plugins_present() {
        use careerbrew_setup::redaction::{installed, origin, plugin_resources};
        if !ctx.root.join("plugins").is_dir() {
            return None;
        }
        // Python builds its origin index even with no evidence files.
        let plugins = installed()?;
        for plugin in &plugins {
            origin(plugin)?;
        }
        if !plugin_resources(&plugins, "evidence_sources")?.is_empty() {
            return None;
        }
    } else {
        no_plugins(ctx)?;
    }
    let terms = ctx.say_terms()?;
    // Base evidence files would add to the count and the per-person check.
    if !absent(&repo_root()?.join("knowledge/evidence_sources"))? {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let work = ctx.root.join("work");
    match std::fs::symlink_metadata(&work) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => return None,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    let sources = evidence_count(&store, &work.join("sources.yaml"), "sources")?;
    let connectors = evidence_count(&store, &work.join("connectors.yaml"), "connectors")?;
    let total = sources + connectors;
    std::fs::create_dir_all(&work).ok()?;
    let mut stdout = String::from(
        "nothing to move: no plugin folder here holds per-person sources or connectors\n",
    );
    stdout.push_str(&format!(
        "your work/sources.yaml: {sources} -> {sources} source(s); work/connectors.yaml: {connectors} -> {connectors} connector(s)\n"
    ));
    stdout.push_str(&format!(
        "evidence sources work collect reads: {total} -> {total}\n"
    ));
    if dry_run {
        stdout.push_str("dry run: nothing written; rerun without --dry-run to move them\n");
    } else {
        stdout.push_str(&format!(
            "ok    {}\n",
            careerbrew_setup::machine::PER_USER_CHECK
        ));
    }
    if std::env::var("CAREERBREW_EVENTS").as_deref() != Ok("off") {
        let logs = ctx.root.join("logs");
        if std::fs::create_dir_all(&logs).is_ok() {
            if let Ok(mut log) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(logs.join("events.jsonl"))
            {
                use std::io::Write;
                let _ = log.write_all(split_row(dry_run).as_bytes());
            }
        }
    }
    // One `say` text per line.
    Some(Outcome {
        stdout: crate::say_lines(&stdout, &terms),
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// `plugins._NAME`: `^[a-z][a-z0-9-]{1,39}$`, and not a YAML 1.1 word
/// PyYAML would read as a bool or null.
fn plugin_name(text: &str) -> bool {
    let bytes = text.as_bytes();
    (2..=40).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
        && !["yes", "no", "on", "off", "true", "false", "null"].contains(&text)
}

/// A version PyYAML reads as this same text: `<digits>.<digits>.<digits>`
/// (two dots, so neither an int nor a float).
fn plain_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            !part.is_empty() && part.len() <= 9 && part.bytes().all(|b| b.is_ascii_digit())
        })
}

/// The `name` and `version` of a manifest whose text is only
/// `name: <name>` and `version: <x.y.z>` lines (each once), blank lines and
/// `#` comment lines. PyYAML reads that as a mapping of those two strings,
/// which every check of `validate_manifest` passes. Anything else is None.
fn strict_manifest(text: &str) -> Option<(String, String)> {
    if odd_text(text) || text.starts_with("gAAAAA") || text.starts_with("CBV1") {
        return None;
    }
    let mut name = None;
    let mut version = None;
    for line in text.split('\n') {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line.split_once(": ")?;
        match key {
            "name" if name.is_none() && plugin_name(value) => name = Some(value.to_owned()),
            "version" if version.is_none() && plain_version(value) => {
                version = Some(value.to_owned())
            }
            _ => return None,
        }
    }
    Some((name?, version?))
}

/// What is at `path`, without following a final link.
enum Kind {
    Absent,
    Dir,
    File,
    Other,
}

fn kind(path: &Path) -> Option<Kind> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Some(Kind::Other),
        Ok(meta) if meta.is_dir() => Some(Kind::Dir),
        Ok(meta) if meta.is_file() => Some(Kind::File),
        Ok(_) => Some(Kind::Other),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(Kind::Absent),
        Err(_) => None,
    }
}

/// True when `path` is absent or a real folder whose whole tree holds only
/// folders and regular files: `shutil.rmtree(ignore_errors=True)` and
/// `remove_dir_all` then remove the same things.
fn removable_tree(path: &Path) -> Option<bool> {
    match kind(path)? {
        Kind::Absent => Some(true),
        Kind::Dir => {
            for entry in std::fs::read_dir(path).ok()? {
                let entry = entry.ok()?;
                match kind(&entry.path())? {
                    Kind::File => {}
                    Kind::Dir => {
                        if !removable_tree(&entry.path())? {
                            return Some(false);
                        }
                    }
                    _ => return Some(false),
                }
            }
            Some(true)
        }
        _ => Some(false),
    }
}

/// Every entry under `dir` (relative to `base`), each folder before its
/// contents. None on a link, a special file, a non-UTF-8 name, a `.git`
/// entry (which `copytree`'s ignore and `tree_hash` treat apart) or a read
/// error.
fn plugin_tree(base: &Path, dir: &Path, out: &mut Vec<(PathBuf, bool)>) -> Option<()> {
    let mut entries: Vec<PathBuf> = Vec::new();
    for entry in std::fs::read_dir(dir).ok()? {
        entries.push(entry.ok()?.path());
    }
    entries.sort();
    for path in entries {
        let file_name = path.file_name()?.to_str()?;
        if file_name == ".git" {
            return None;
        }
        let relative = path.strip_prefix(base).ok()?.to_path_buf();
        match kind(&path)? {
            Kind::Dir => {
                out.push((relative, true));
                plugin_tree(base, &path, out)?;
            }
            Kind::File => out.push((relative, false)),
            _ => return None,
        }
    }
    Some(())
}

/// One `events.emit(event, status="ok", **fields)` row, keys sorted;
/// `fields` are rendered JSON values keyed by names that sort between
/// `event` and `status`.
fn plugin_event(root: &Path, event: &str, fields: &[(&str, &str)]) {
    if std::env::var("CAREERBREW_EVENTS").as_deref() == Ok("off") {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut row = String::from("{\"event\": ");
    crate::render::py_string(event, &mut row);
    for (key, value) in fields {
        row.push_str(&format!(", \"{key}\": {value}"));
    }
    row.push_str(", \"status\": \"ok\", \"ts\": ");
    crate::render::py_string(&crate::events::stamp(secs), &mut row);
    row.push_str(", \"v\": ");
    crate::render::py_string(crate::events::version(), &mut row);
    row.push_str("}\n");
    let logs = root.join("logs");
    if std::fs::create_dir_all(&logs).is_ok() {
        if let Ok(mut log) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(logs.join("events.jsonl"))
        {
            use std::io::Write;
            let _ = log.write_all(row.as_bytes());
        }
    }
}

/// An absolute ASCII data root that pathlib prints unchanged, outside a
/// `.git` folder.
fn plain_root(ctx: &Ctx) -> bool {
    ctx.root.to_str().is_some_and(|text| {
        text.starts_with('/')
            && plain_path(text)
            && text.is_ascii()
            && !ctx.root.components().any(|part| part.as_os_str() == ".git")
    })
}

/// The vault for a local install with no agent command fragment.
fn plugin_home(ctx: &Ctx) -> Option<careerbrew_vault::transfer::Context> {
    if !env_is_plain() || !plain_root(ctx) {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    // Python's `plugins._sync_command_sources` rewrites an existing agent
    // fragment and runs agentbrew.
    if !absent(&ctx.root.join("agentbrew/Agentfile.yaml"))? {
        return None;
    }
    Some(vault)
}

/// The plugin lock when it is `{"plugins": {}}` or `{"plugins": {<name>:
/// entry}}` with an entry that owns no command; None for any other shape
/// (another plugin, other keys, or an unreadable file). Holds the
/// prior entry, if any.
type Entry = Vec<(Canon, Canon)>;

fn single_plugin(
    store: &careerbrew_vault::store::Store,
    root: &Path,
) -> Option<Option<(String, Entry)>> {
    let path = root.join(super::PLUGIN_LOCK);
    match kind(&path)? {
        Kind::Absent => return Some(None),
        Kind::File => {}
        _ => return None,
    }
    let text = store.read_text(&path, None, false).ok()??;
    if text.starts_with("gAAAAA") || text.starts_with("CBV1") {
        return None;
    }
    let Canon::Map(top) = careerbrew_vault::json_yaml::json_read(&text).ok()? else {
        return None;
    };
    let [(Canon::Str(key), Canon::Map(plugins))] = top.as_slice() else {
        return None;
    };
    if key != "plugins" || plugins.len() > 1 {
        return None;
    }
    let Some((Canon::Str(installed), Canon::Map(entry))) = plugins.first() else {
        return if plugins.is_empty() { Some(None) } else { None };
    };
    let mut seen: Vec<&str> = Vec::new();
    for (key, value) in entry {
        let Canon::Str(key) = key else {
            return None;
        };
        if seen.contains(&key.as_str()) {
            return None;
        }
        seen.push(key);
        if key == "commands" && !matches!(value, Canon::List(items) if items.is_empty()) {
            return None;
        }
    }
    Some(Some((installed.clone(), entry.clone())))
}

fn plugin_lock(
    store: &careerbrew_vault::store::Store,
    root: &Path,
    name: &str,
) -> Option<Option<Entry>> {
    match single_plugin(store, root)? {
        None => Some(None),
        Some((installed, entry)) if installed == name => Some(Some(entry)),
        _ => None,
    }
}

fn entry_get<'a>(entry: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
    entry
        .iter()
        .find(|(name, _)| matches!(name, Canon::Str(name) if name == key))
        .map(|(_, value)| value)
}

/// Refresh only a single local installation. Check the old copy before
/// replacing it: an edited tree or a legacy command needs Python's checks.
fn refresh_installed(ctx: &Ctx) -> Option<Outcome> {
    if !env_is_plain() || !super::unowned::review_clock_ok() || !ctx.root.join("plugins").is_dir() {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let (name, entry) = single_plugin(&store, &ctx.root)??;
    let text = |key| match entry_get(&entry, key)? {
        Canon::Str(value) => Some(value.as_str()),
        _ => None,
    };
    if !plugin_name(&name)
        || text("name")? != name
        || !matches!(entry_get(&entry, "extends")?, Canon::Null)
        || !matches!(entry_get(&entry, "commands")?, Canon::List(items) if items.is_empty())
    {
        return None;
    }
    let Canon::Bool(allow_exec) = entry_get(&entry, "exec_allowed")? else {
        return None;
    };
    if matches!(entry_get(&entry, "local_path")?, Canon::Null) {
        let release = if entry_get(&entry, "tag").is_some() {
            Some(super::plugin_git::Release {
                tag: text("tag")?,
                signer: text("signer")?,
            })
        } else {
            None
        };
        return super::plugin_git::install(
            ctx,
            "plugin.refresh",
            text("source")?,
            *allow_exec,
            Some(super::plugin_git::Existing {
                name: &name,
                first: text("first_installed_at").or_else(|| text("installed_at"))?,
                pin: text("tag_oid"),
            }),
            release,
        );
    }
    if text("source")? != "local-folder" {
        return None;
    }
    let first = text("first_installed_at")?;
    let source = text("local_path")?;
    let plugins = ctx.root.join("plugins");
    let dest = plugins.join(&name);
    if first.is_empty()
        || !first.is_ascii()
        || !source.starts_with('/')
        || !matches!(kind(&plugins)?, Kind::Dir)
        || !matches!(kind(&dest)?, Kind::Dir)
        || !removable_tree(&dest)?
        || careerbrew_setup::plugins::tree_hash(&dest).ok()? != text("tree_sha256")?
    {
        return None;
    }
    let old = store
        .read_yaml(
            &dest.join(careerbrew_setup::plugins::MANIFEST),
            Canon::Null,
            false,
        )
        .ok()?;
    let old = careerbrew_setup::value::from_canon(&old);
    if old.get("name")?.as_str()? != name
        || old
            .get("provides")
            .and_then(|v| v.get("commands"))
            .is_some()
    {
        return None;
    }
    super::plugin_install::serve_refresh(ctx, &store, &name, source, *allow_exec, first)
}

/// Confirm that the staged manifest still matches the reinstall plan.
fn staged_plugin_confirmation(
    staging: &Path,
    expected: (&str, &str),
    allow_exec: bool,
    terms: &[String],
) -> Option<String> {
    let manifest =
        std::fs::read_to_string(staging.join(careerbrew_setup::plugins::MANIFEST)).ok()?;
    let (name, version) = strict_manifest(&manifest)?;
    if (name.as_str(), version.as_str()) != expected {
        return None;
    }
    let line = format!(
        "added plugin {name} {version} (plugin:{name}), exec_allowed={}",
        if allow_exec { "True" } else { "False" }
    );
    Some(say_text(&line, terms))
}

/// `plugins.add(source, allow_exec)` for a local folder holding a plain
/// manifest (`strict_manifest`) and plain files, with no other plugin
/// installed.
fn plugin_add(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !super::unowned::review_clock_ok() {
        return None;
    }
    let vault = plugin_home(ctx)?;
    let store = vault.store();
    let allow_exec = args.flag("allow_exec");
    let source = args.text("source")?;
    let expanded = crate::events::expand_user(source, std::env::var("HOME").ok())?;
    if !expanded.starts_with('/') {
        return None;
    }
    let source_path = PathBuf::from(&expanded);
    // Not a folder: Python runs `git clone`.
    if !matches!(kind(&source_path)?, Kind::Dir) {
        return None;
    }
    let local_path = std::fs::canonicalize(&source_path).ok()?;
    let local_text = local_path.to_str()?.to_owned();
    if !local_text.is_ascii() {
        return None;
    }
    let real_root = std::fs::canonicalize(&ctx.root).ok()?;
    if real_root.starts_with(&local_path) || local_path.starts_with(&real_root) {
        return None;
    }
    let mut tree = Vec::new();
    plugin_tree(&source_path, &source_path, &mut tree)?;
    let manifest_file = source_path.join("careerbrew-plugin.yaml");
    if !matches!(kind(&manifest_file)?, Kind::File) {
        return None;
    }
    let (name, version) = strict_manifest(&std::fs::read_to_string(&manifest_file).ok()?)?;
    let lock_path = ctx.root.join(super::PLUGIN_LOCK);
    let _guard = careerbrew_vault::lock::acquire_parent(&lock_path).ok()?;
    let prior = plugin_lock(&store, &ctx.root, &name)?;
    // Check the clock input without creating a key. Python rejects an
    // invalid configured time zone instead of substituting UTC.
    let settings = store
        .read_yaml(&ctx.root.join("settings.yaml"), Canon::Null, false)
        .ok()?;
    match settings {
        Canon::Null => {}
        Canon::Map(fields) => match entry_get(&fields, "timezone") {
            None | Some(Canon::Null) => {}
            Some(Canon::Str(zone)) if zone.is_empty() || zone.parse::<chrono_tz::Tz>().is_ok() => {}
            _ => return None,
        },
        _ => return None,
    }
    let now = super::plugin_install::install_stamp();
    let first = match &prior {
        None => now.clone(),
        Some(entry) => {
            let mut first = None;
            for key in ["first_installed_at", "installed_at"] {
                match entry_get(entry, key) {
                    None | Some(Canon::Null) => {}
                    Some(Canon::Str(text)) if text.is_empty() => {}
                    Some(Canon::Str(text)) if text.is_ascii() => {
                        first = Some(text.clone());
                        break;
                    }
                    Some(_) => return None,
                }
            }
            first.unwrap_or_else(|| now.clone())
        }
    };
    let plugins = ctx.root.join("plugins");
    if !matches!(kind(&plugins)?, Kind::Absent | Kind::Dir) {
        return None;
    }
    let dest = plugins.join(&name);
    if !removable_tree(&dest)? {
        return None;
    }
    // `_migrate_legacy_commands` reads the old manifest when it is a file.
    let old_manifest = dest.join("careerbrew-plugin.yaml");
    match kind(&old_manifest)? {
        Kind::Absent => {}
        Kind::File => {
            strict_manifest(&std::fs::read_to_string(&old_manifest).ok()?)?;
        }
        _ => return None,
    }
    let terms = super::machine_facts::terms_for(ctx, &[])?;
    let error = say_text("error: could not install local plugin", &terms);
    let had_previous = matches!(kind(&dest)?, Kind::Dir);
    let install = || {
        std::fs::create_dir_all(&plugins).ok()?;
        let scratch = tempfile::tempdir_in(&plugins).ok()?;
        let staging = scratch.path().join("plugin");
        std::fs::create_dir(&staging).ok()?;
        for (relative, is_dir) in &tree {
            let target = staging.join(relative);
            if *is_dir {
                std::fs::create_dir(&target).ok()?;
            } else {
                std::fs::copy(source_path.join(relative), &target).ok()?;
            }
        }
        let stdout = staged_plugin_confirmation(&staging, (&name, &version), allow_exec, &terms)?;
        use std::os::unix::fs::PermissionsExt;
        for (relative, is_dir) in tree.iter().rev() {
            if *is_dir {
                let mode = std::fs::symlink_metadata(source_path.join(relative))
                    .ok()?
                    .permissions();
                std::fs::set_permissions(staging.join(relative), mode).ok()?;
            }
        }
        std::fs::set_permissions(&staging, std::fs::Permissions::from_mode(0o700)).ok()?;
        let tree_sha = careerbrew_setup::plugins::tree_hash(&staging).ok()?;
        let s = |text: &str| Canon::Str(text.to_owned());
        let entry = Canon::Map(vec![
            (s("name"), s(&name)),
            (s("version"), s(&version)),
            (s("source"), s("local-folder")),
            (s("local_path"), s(&local_text)),
            (s("tree_sha256"), s(&tree_sha)),
            (s("installed_at"), s(&now)),
            (s("first_installed_at"), s(&first)),
            (s("exec_allowed"), Canon::Bool(allow_exec)),
            (s("extends"), Canon::Null),
            (s("commands"), Canon::List(Vec::new())),
            (s("origin"), s(&format!("plugin:{name}"))),
        ]);
        let lock = Canon::Map(vec![(s("plugins"), Canon::Map(vec![(s(&name), entry)]))]);
        store.prepare_write_key().ok()?;
        let previous = scratch.path().join("previous");
        if had_previous {
            std::fs::rename(&dest, &previous).ok()?;
        }
        let replaced = std::fs::rename(&staging, &dest).is_ok();
        if !replaced || store.write_json(&lock_path, &lock).is_err() {
            if replaced {
                let _ = std::fs::remove_dir_all(&dest);
            }
            if had_previous && std::fs::rename(&previous, &dest).is_err() {
                // Keep the prior copy if the file system will not restore it.
                let _ = scratch.keep();
            }
            return None;
        }
        Some(stdout)
    };
    let Some(stdout) = install() else {
        super::rust04::error_row(ctx, "plugin.add", "pluginerror");
        return Some(Outcome {
            stdout: error,
            stderr: String::new(),
            code: 2,
            emit_event: false,
        });
    };
    plugin_event(&ctx.root, "plugin.add", &[]);
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// `plugins.remove(name)` without `--purge-data`: the error for a plugin
/// that is not installed, or the removal when `name` is the only plugin
/// and owns no command. Its folder goes, the lock keeps no plugin, and the
/// derived outputs (`out/`, `cache/`, `jobs/strategy.json`) are deleted.
fn plugin_remove(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if args.flag("purge_data") || !env_is_plain() {
        return None;
    }
    let name = args.text("name")?;
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let installed = checked_plugins(ctx, &vault)?;
    if !installed.iter().any(|p| p.name == name) {
        let message = format!("plugin {name} is not installed (see `careerbrew plugin list`)");
        return plugin_error(ctx, "plugin.remove", "pluginerror", &installed, &message);
    }
    // Python's `plugins._sync_command_sources` rewrites an existing agent
    // fragment and runs agentbrew.
    if !plugin_name(name)
        || !plain_root(ctx)
        || !absent(&ctx.root.join("agentbrew/Agentfile.yaml"))?
    {
        return None;
    }
    let store = vault.store();
    plugin_lock(&store, &ctx.root, name)??;
    // Printed once the plugin is gone, so without its terms.
    let line = said(
        ctx,
        &[],
        &format!("removed plugin {name}; purged 0 record(s)"),
    )?;
    let plugins = ctx.root.join("plugins");
    if !matches!(kind(&plugins)?, Kind::Absent | Kind::Dir) {
        return None;
    }
    let folder = plugins.join(name);
    if !removable_tree(&folder)? {
        return None;
    }
    // `installed(check=False)` and `_migrate_legacy_commands` read the
    // manifest; it must parse as a mapping that does not extend itself.
    let manifest = folder.join("careerbrew-plugin.yaml");
    match kind(&manifest)? {
        Kind::Absent => {}
        Kind::File => {
            let text = store.read_text(&manifest, None, false).ok()??;
            if odd_text(&text) || text.starts_with("gAAAAA") || text.starts_with("CBV1") {
                return None;
            }
            match careerbrew_vault::json_yaml::yaml_read(&text).ok()? {
                Canon::Null => {}
                Canon::Map(items) => {
                    let mut seen: Vec<&str> = Vec::new();
                    for (key, value) in &items {
                        let Canon::Str(key) = key else {
                            return None;
                        };
                        if seen.contains(&key.as_str()) {
                            return None;
                        }
                        seen.push(key);
                        if key == "extends" && matches!(value, Canon::Str(base) if base == name) {
                            return None;
                        }
                    }
                }
                _ => return None,
            }
        }
        _ => return None,
    }
    for derived in ["out", "cache"] {
        if !removable_tree(&ctx.root.join(derived))? {
            return None;
        }
    }
    let strategy = ctx.root.join("jobs/strategy.json");
    if matches!(kind(&strategy)?, Kind::Dir) {
        return None;
    }
    store.prepare_write_key().ok()?;
    std::fs::create_dir_all(&plugins).ok()?;
    let _ = std::fs::remove_dir_all(&folder);
    let lock = Canon::Map(vec![(
        Canon::Str("plugins".to_owned()),
        Canon::Map(Vec::new()),
    )]);
    store
        .write_json(&ctx.root.join("plugins.lock.json"), &lock)
        .ok()?;
    for derived in ["out", "cache"] {
        let _ = std::fs::remove_dir_all(ctx.root.join(derived));
    }
    let _ = std::fs::remove_file(&strategy);
    plugin_event(&ctx.root, "plugin.remove", &[("purged", "0")]);
    Some(Outcome {
        stdout: line,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// A line as `cli.say` prints it: redacted with the terms Python reads from
/// the data root, the profile and the installed plugins. None refuses.
fn said(
    ctx: &Ctx,
    installed: &[careerbrew_setup::plugins::Installed],
    line: &str,
) -> Option<String> {
    let terms = super::machine_facts::terms_for(ctx, installed)?;
    super::unowned::printable(careerbrew_policy::outputs::redact(line, &terms) + "\n")
}

fn plugin_error(
    ctx: &Ctx,
    command: &str,
    class: &str,
    installed: &[careerbrew_setup::plugins::Installed],
    message: &str,
) -> Option<Outcome> {
    let stdout = said(ctx, installed, &format!("error: {message}"))?;
    super::rust04::error_row(ctx, command, class);
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}

/// `plugin add <source>` for a local path that does not exist: Python hands
/// it to `git clone`, which fails, and prints git's words. A URL or an
/// `scp` address goes to Python.
fn missing_source(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if args.text("signer").is_some() || !env_is_plain() {
        return None;
    }
    let source = args.text("source")?;
    // Python reads an empty source as the current folder.
    if source.is_empty() || source.contains(':') || source.starts_with(['-', '~']) {
        return None;
    }
    // `git clone foo` also takes `foo.git` or `foo.bundle`.
    let stem = source.trim_end_matches('/');
    for path in [
        source.to_owned(),
        format!("{stem}.git"),
        format!("{stem}.bundle"),
    ] {
        if !absent(Path::new(&path))? {
            return None;
        }
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let installed = checked_plugins(ctx, &vault)?;
    let plugins = ctx.root.join("plugins");
    std::fs::create_dir_all(&plugins).ok()?;
    let scratch = plugins.join(format!(".clone-{}", std::process::id()));
    std::fs::create_dir(&scratch).ok()?;
    let cloned = std::process::Command::new("git")
        .args(["clone", "--depth", "1", source])
        .arg(scratch.join("plugin"))
        .output();
    let _ = std::fs::remove_dir_all(&scratch);
    let cloned = cloned.ok()?;
    if cloned.status.success() {
        return None;
    }
    let stderr = String::from_utf8(cloned.stderr).ok()?;
    let detail: String = stderr
        .trim_matches(careerbrew_setup::redaction::py_space)
        .chars()
        .take(200)
        .collect();
    let message =
        format!("could not clone plugin source (fix: check the URL and your git access): {detail}");
    plugin_error(ctx, "plugin.add", "pluginerror", &installed, &message)
}

/// The installed plugins, each re-checked, for the commands that print
/// through the redactor.
fn checked_plugins(
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
) -> Option<Vec<careerbrew_setup::plugins::Installed>> {
    use careerbrew_setup::plugins;
    if vault.root != ctx.root {
        return None;
    }
    let lock = plugins::lock(vault).ok()?;
    for (key, entry) in lock["plugins"].as_object()? {
        if !plugin_name(key) || !entry.is_object() {
            return None;
        }
    }
    let installed = plugins::installed().ok()?;
    for p in &installed {
        if p.entry["name"].as_str() != Some(&p.name) {
            return None;
        }
    }
    Some(installed)
}

fn check_release(ctx: &Ctx, name: &str, tag: &str) -> Option<Outcome> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let installed = checked_plugins(ctx, &vault)?;
    if let Some(plugin) = installed
        .iter()
        .find(|p| p.name == name && p.entry.get("tag").is_some())
    {
        let entry = &plugin.entry;
        let text = |key: &str| entry.get(key)?.as_str();
        let pin = if text("tag")? == tag {
            Some(text("tag_oid")?)
        } else {
            None
        };
        return super::plugin_git::install(
            ctx,
            "plugin.update",
            text("source")?,
            entry
                .get("exec_allowed")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
            Some(super::plugin_git::Existing {
                name,
                first: text("first_installed_at").or_else(|| text("installed_at"))?,
                pin,
            }),
            Some(super::plugin_git::Release {
                tag,
                signer: text("signer")?,
            }),
        );
    }
    plugin_error(
        ctx,
        "plugin.update",
        "pluginerror",
        &installed,
        "plugin has no signed release (fix: install it with --signer first)",
    )
}

fn select_team(ctx: &Ctx, name: &str) -> Option<Outcome> {
    use careerbrew_setup::team_settings::{layers, LayerError};
    let started = std::time::Instant::now();
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let settings = ctx.root.join("settings.yaml");
    let installed = checked_plugins(ctx, &vault)?;
    let team = Canon::Str(name.into());
    let store = vault.store();
    let prepare = || match layers(&vault, Some(&team), true) {
        Err(LayerError::Unsupported) => None,
        Err(LayerError::NoUniqueTeam) => Some(Err(())),
        Ok(_) => {
            let mut fields = super::rust24::read_map(&store, &settings)?;
            super::rust24::put(&mut fields, "selected_team", team.clone());
            let yaml = crate::pyyaml::safe_dump(&Canon::Map(fields))?;
            let line = said(ctx, &installed, "Team settings selected.")?;
            Some(Ok((yaml, line)))
        }
    };
    // Validate the sealed inputs before the settings lock can create a file.
    let _ = prepare()?;
    careerbrew_vault::lock::with_lock(&settings, || {
        let (yaml, line) = match prepare()? {
            Ok(update) => update,
            Err(()) => {
                let message = concat!(
                    "team name must match exactly one installed plugin ",
                    "(fix: choose a unique team from the plugin's team settings file)"
                );
                return plugin_error(ctx, "settings", "valueerror", &installed, message);
            }
        };
        if store.write_text(&settings, &yaml).is_err() {
            let message = "could not save the selected team";
            return plugin_error(ctx, "settings", "oserror", &installed, message);
        }
        Some(super::rust14::written(ctx, "settings", started, line))
    })
    .ok()?
    .or_else(|| {
        // The lock may now exist. Stop locally if an input changed.
        Some(super::rust14::cli_error(
            ctx,
            "settings",
            "oserror",
            "could not finish selecting the team; check the settings and local data key, then retry",
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::staged_plugin_confirmation;

    #[test]
    fn staged_plugin_manifest_must_match_the_install_plan() {
        let staging = tempfile::tempdir().unwrap();
        let manifest = staging.path().join(careerbrew_setup::plugins::MANIFEST);
        let expected = ("synth-plugin", "0.2.0");
        let contents = "name: synth-plugin\nversion: 0.2.0\n";
        std::fs::write(&manifest, contents).unwrap();
        assert!(staged_plugin_confirmation(staging.path(), expected, false, &[]).is_some());

        for changed in [
            format!("{contents}sensitive_terms: terms.txt\n"),
            contents.replace("0.2.0", "0.3.0"),
        ] {
            std::fs::write(&manifest, changed).unwrap();
            assert!(staged_plugin_confirmation(staging.path(), expected, false, &[]).is_none());
        }
    }
}
