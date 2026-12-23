//! Native `plugins.add` of a local plugin folder when no plugin is installed
//! yet (issue #452): the folder copied to `plugins/<name>` without `.git`,
//! its `settings_defaults` applied to `settings.yaml`, the lock entry and
//! the `plugin.add` row. `plugin add <folder>` serves it here when the
//! narrow `rust07` handler refuses (a richer manifest, a `.git` folder, a
//! profile, a sealed home); `machine new-user --plugin <folder>` uses
//! `prepare` and `Prepared::apply` too. Refresh reuses the same source
//! checks after `rust07` verifies the previous installation.
//!
//! `prepare` reads and checks everything first; it returns None (exit 64,
//! Python runs the command) when:
//! - a plugin is already installed, or the lock holds anything but an
//!   empty `plugins` map;
//! - the source is not an absolute folder, holds a symlink, a special
//!   file or a non-UTF-8 name, or its manifest fails the setup crate's
//!   `validate_manifest` (Python prints that error);
//! - the manifest extends another plugin, provides commands, or has a
//!   version that is not text or a whole number;
//! - `plugins/<name>` or the agent fragment exists;
//! - `settings.yaml` is not a map or would not dump to plain ASCII.
use super::Ctx;
use super::unowned::emit_fields;
use crate::Outcome;
use crate::args::Parsed;
use careerbrew_setup::serde_json::Value;
use careerbrew_setup::value;
use careerbrew_vault::canon::Canon;
use std::path::{Path, PathBuf};

fn s(text: &str) -> Canon {
    Canon::Str(text.to_owned())
}

/// Match the UTC timestamp written by Python's local plugin installer.
pub(super) fn install_stamp() -> String {
    careerbrew_feed::now()
        .with_timezone(&chrono::Utc)
        .format("%Y-%m-%dT%H:%M:%S+00:00")
        .to_string()
}

/// True when nothing is at `path` (a dangling link counts as something).
fn absent(path: &Path) -> bool {
    matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

/// Every entry under `dir` (relative to `base`), each folder before its
/// contents, leaving out `.git` as `ignore_patterns(".git")` does. None on a
/// link, a special file or a non-UTF-8 name.
fn tree(base: &Path, dir: &Path, include_git: bool, out: &mut Vec<(PathBuf, bool)>) -> Option<()> {
    let mut entries: Vec<PathBuf> = Vec::new();
    for entry in std::fs::read_dir(dir).ok()? {
        entries.push(entry.ok()?.path());
    }
    entries.sort();
    for path in entries {
        let name = path.file_name()?.to_str()?;
        if name == ".git" && !include_git {
            continue;
        }
        let relative = path.strip_prefix(base).ok()?.to_path_buf();
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if meta.is_dir() {
            out.push((relative, true));
            tree(base, &path, include_git, out)?;
        } else if meta.is_file() {
            out.push((relative, false));
        } else {
            return None;
        }
    }
    Some(())
}

/// True when the lock is absent or exactly `{"plugins": {}}`.
fn empty_lock(ctx: &Ctx, store: &careerbrew_vault::store::Store) -> Option<bool> {
    let path = ctx.root.join("plugins.lock.json");
    if absent(&path) {
        return Some(true);
    }
    let text = store.read_text(&path, None, false).ok()??;
    let Canon::Map(top) = careerbrew_vault::json_yaml::json_read(&text).ok()? else {
        return Some(false);
    };
    Some(
        matches!(top.as_slice(), [(Canon::Str(key), Canon::Map(items))] if key == "plugins" && items.is_empty()),
    )
}

/// A plugin folder checked and ready to install; nothing written yet.
pub(super) struct Prepared {
    pub(super) source: PathBuf,
    entries: Vec<(PathBuf, bool)>,
    local_text: String,
    pub(super) name: String,
    pub(super) version: String,
    pub(super) manifest: Value,
    settings_text: Option<String>,
    allow_exec: bool,
    refresh_first_install: Option<String>,
}

/// `plugins.add(source, allow_exec)`'s checks and texts.
pub(super) fn prepare(ctx: &Ctx, source: &str, allow_exec: bool) -> Option<Prepared> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    if !empty_lock(ctx, &store)? {
        return None;
    }
    prepare_source(ctx, &store, source, allow_exec, None, false, false)
}

pub(super) fn prepare_source(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store,
    source: &str,
    allow_exec: bool,
    refresh: Option<(&str, &str)>,
    include_git: bool,
    private_checkout: bool,
) -> Option<Prepared> {
    let expanded = crate::events::expand_user(source, std::env::var("HOME").ok())?;
    if !expanded.starts_with('/') || !expanded.is_ascii() {
        return None;
    }
    let source_path = PathBuf::from(&expanded);
    if !std::fs::symlink_metadata(&source_path).ok()?.is_dir() {
        return None; // not a folder: Python runs `git clone`
    }
    let local = std::fs::canonicalize(&source_path).ok()?;
    let local_text = local.to_str()?.to_owned();
    let real_root = std::fs::canonicalize(&ctx.root).ok()?;
    if real_root.starts_with(&local) || (!private_checkout && local.starts_with(&real_root)) {
        return None;
    }
    let mut entries = Vec::new();
    tree(&source_path, &source_path, include_git, &mut entries)?;
    let manifest_path = source_path.join(careerbrew_setup::plugins::MANIFEST);
    if !std::fs::symlink_metadata(&manifest_path).ok()?.is_file() {
        return None;
    }
    let manifest = match store.read_yaml(&manifest_path, Canon::Null, false).ok()? {
        value @ Canon::Map(_) => value::from_canon(&value),
        _ => return None,
    };
    careerbrew_setup::plugins::validate_manifest(&manifest, &source_path).ok()?;
    let name = manifest.get("name")?.as_str()?.to_owned();
    let version = match manifest.get("version")? {
        Value::String(text) if text.is_ascii() => text.clone(),
        Value::Number(n) if n.is_i64() || n.is_u64() => n.to_string(),
        _ => return None,
    };
    if !matches!(manifest.get("extends"), None | Some(Value::Null)) {
        return None;
    }
    if let Some(Value::Object(provides)) = manifest.get("provides") {
        if value::bool_value(provides.get("commands")) {
            return None;
        }
    }
    let plugins = ctx.root.join("plugins");
    if !absent(&plugins) && !std::fs::symlink_metadata(&plugins).ok()?.is_dir() {
        return None;
    }
    match refresh {
        Some((expected, _)) if name != expected || local_text != source => return None,
        None if !absent(&plugins.join(&name)) => return None,
        _ => {}
    }
    if !absent(&ctx.root.join("agentbrew/Agentfile.yaml")) {
        return None;
    }
    let settings_text = if manifest.get("team_settings").is_some() {
        None
    } else {
        settings_after(ctx, store, &manifest)?
    };
    Some(Prepared {
        source: source_path,
        entries,
        local_text,
        name,
        version,
        manifest,
        settings_text,
        allow_exec,
        refresh_first_install: refresh.map(|(_, first)| first.to_owned()),
    })
}

/// `settings.yaml` after the plugin's `settings_defaults`, or None inside
/// when the plugin has none (Python then leaves the file alone).
fn settings_after(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store,
    manifest: &Value,
) -> Option<Option<String>> {
    let defaults = match manifest.get("settings_defaults") {
        None | Some(Value::Null) => return Some(None),
        Some(Value::Object(map)) if map.is_empty() => return Some(None),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => return None,
    };
    let mut settings = match store
        .read_yaml(
            &ctx.root.join("settings.yaml"),
            Canon::Map(Vec::new()),
            false,
        )
        .ok()?
    {
        Canon::Null => Vec::new(),
        Canon::Map(pairs) => pairs,
        _ => return None,
    };
    for (key, new) in &defaults {
        let replaceable: &[&str] = match key.as_str() {
            "ladder" => &["generic-swe"],
            "target_level" => &["senior"],
            _ => continue,
        };
        let Value::String(new) = new else {
            continue;
        };
        let at = settings
            .iter()
            .position(|(k, _)| matches!(k, Canon::Str(k) if k == key));
        let replace = match at.map(|i| &settings[i].1) {
            None | Some(Canon::Null) => true,
            Some(Canon::Str(current)) => replaceable.contains(&current.as_str()),
            Some(_) => false,
        };
        if !replace {
            continue;
        }
        match at {
            Some(i) => settings[i].1 = s(new),
            None => settings.push((s(key), s(new))),
        }
    }
    let text = crate::pyyaml::safe_dump(&Canon::Map(settings))?;
    text.is_ascii().then_some(Some(text))
}

impl Prepared {
    /// `privacy.sensitive_terms()` once this plugin is installed: the data
    /// root's and the profile's terms, then the plugin's terms file.
    pub(super) fn terms_after(&self, ctx: &Ctx) -> Option<Vec<String>> {
        self.terms_at(ctx, &self.source)
    }

    /// No other plugin can be installed here, so no terms of one are missing:
    /// `prepare` wants an empty lock, and refresh wants a lock that holds only
    /// this plugin (`rust07::refresh_installed`).
    fn terms_at(&self, ctx: &Ctx, root: &Path) -> Option<Vec<String>> {
        let mut terms = super::machine_facts::terms_for(ctx, &[])?;
        match self.manifest.get("sensitive_terms") {
            None | Some(Value::Null) => {}
            Some(Value::String(rel)) if rel.is_empty() => {}
            Some(Value::String(rel)) => {
                let path = root.join(rel);
                if path.exists() {
                    let text = std::fs::read_to_string(path).ok()?;
                    terms.extend(careerbrew_setup::redaction::term_lines(&text, 3));
                }
            }
            Some(_) => return None,
        }
        super::machine_facts::dedupe_longest_first(&mut terms);
        Some(terms)
    }

    /// Revoke the default destination's consent before the plugin becomes active.
    fn end_posthog_consent(
        &self,
        ctx: &Ctx,
        store: &careerbrew_vault::store::Store,
    ) -> Option<Option<String>> {
        let saved = super::rust05::editable_settings(&ctx.root, store)?;
        if matches!(super::rust24::get(&saved, "telemetry_consent"), Some(Canon::Str(answer)) if answer == "yes")
        {
            super::rust05::edit_setting(&ctx.root, store, &saved, "telemetry_consent", None)?;
        }
        let path = ctx.root.join("telemetry.json");
        let mut state = super::rust24::json_map(store, &path)?;
        if super::rust24::get(&state, "telemetry_consent_time").is_some() {
            state.retain(|(key, _)| key != &s("telemetry_consent_time"));
            store
                .write_json_if_changed(&path, &Canon::Map(state))
                .ok()?;
        }
        settings_after(ctx, store, &self.manifest)
    }

    pub(super) fn apply(&self, ctx: &Ctx) -> Option<()> {
        self.apply_source(ctx, "local-folder", s(&self.local_text), std::iter::empty())
    }

    pub(super) fn apply_git(
        &self,
        ctx: &Ctx,
        source: &str,
        release_fields: impl Iterator<Item = (Canon, Canon)>,
    ) -> Option<()> {
        self.apply_source(ctx, source, Canon::Null, release_fields)
    }

    fn stage_copy(
        &self,
        plugins: &Path,
        store: &careerbrew_vault::store::Store,
    ) -> Option<tempfile::TempDir> {
        // Older installers left a fixed staging tree after a copy failure.
        let old = plugins.join(".staging");
        match std::fs::symlink_metadata(&old) {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&old).ok()?,
            Ok(_) => std::fs::remove_file(&old).ok()?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
        let scratch = tempfile::Builder::new()
            .prefix(".staging-")
            .tempdir_in(plugins)
            .ok()?;
        let staging = scratch.path();
        for (relative, is_dir) in &self.entries {
            let target = staging.join(relative);
            if *is_dir {
                std::fs::create_dir(&target).ok()?;
            } else {
                std::fs::copy(self.source.join(relative), &target).ok()?;
            }
        }
        // Validate the copy before consent or the installed tree changes.
        // Dropping the temporary directory also cleans up on refusal.
        let staged = store
            .read_yaml(
                &staging.join(careerbrew_setup::plugins::MANIFEST),
                Canon::Null,
                false,
            )
            .ok()?;
        if value::from_canon(&staged) != self.manifest
            || careerbrew_setup::plugins::validate_manifest(&self.manifest, staging).is_err()
        {
            return None;
        }
        Some(scratch)
    }

    fn apply_source(
        &self,
        ctx: &Ctx,
        source: &str,
        local: Canon,
        release_fields: impl Iterator<Item = (Canon, Canon)>,
    ) -> Option<()> {
        let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
        let store = vault.store();
        let plugins = ctx.root.join("plugins");
        std::fs::create_dir_all(&plugins).ok()?;
        let scratch = self.stage_copy(&plugins, &store)?;
        let staging = scratch.path();
        let dest = plugins.join(&self.name);
        let company_sink = matches!(
            self.manifest["policy"]["telemetry_sink"]["kind"].as_str(),
            Some("splunk-hec" | "off")
        );
        let (telemetry_lock, settings_text) = if company_sink {
            let lock =
                careerbrew_vault::lock::acquire_exact(&ctx.root.join("telemetry.lock")).ok()?;
            (Some(lock), self.end_posthog_consent(ctx, &store)?)
        } else {
            (None, self.settings_text.clone())
        };
        if self.refresh_first_install.is_some() {
            // Like copytree, apply directory modes after copying children.
            for (relative, is_dir) in self.entries.iter().rev() {
                if *is_dir {
                    let mode = std::fs::symlink_metadata(self.source.join(relative))
                        .ok()?
                        .permissions();
                    std::fs::set_permissions(staging.join(relative), mode).ok()?;
                }
            }
            std::fs::remove_dir_all(&dest).ok()?;
        }
        std::fs::rename(staging, &dest).ok()?;
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o700)).ok()?;
        if let Some(text) = &settings_text {
            store
                .write_text(&ctx.root.join("settings.yaml"), text)
                .ok()?;
        }
        let tree_sha = careerbrew_setup::plugins::tree_hash(&dest).ok()?;
        let now = install_stamp();
        let mut entry = vec![
            (s("name"), s(&self.name)),
            (s("version"), s(&self.version)),
            (s("source"), s(source)),
            (s("local_path"), local),
            (s("tree_sha256"), s(&tree_sha)),
            (s("installed_at"), s(&now)),
            (
                s("first_installed_at"),
                s(self.refresh_first_install.as_deref().unwrap_or(&now)),
            ),
            (s("exec_allowed"), Canon::Bool(self.allow_exec)),
            (s("extends"), Canon::Null),
            (s("commands"), Canon::List(Vec::new())),
            (s("origin"), s(&format!("plugin:{}", self.name))),
        ];
        entry.extend(release_fields);
        let lock = Canon::Map(vec![(
            s("plugins"),
            Canon::Map(vec![(s(&self.name), Canon::Map(entry))]),
        )]);
        store
            .write_json(&ctx.root.join("plugins.lock.json"), &lock)
            .ok()?;
        drop(telemetry_lock);
        emit_fields(&ctx.root, "plugin.add", &[("status", s("ok"))]);
        Some(())
    }
}

/// Report an invalid sink before the native path copies any plugin files.
fn sink_refusal(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store,
    source: &str,
) -> Option<Outcome> {
    let source = crate::events::expand_user(source, std::env::var("HOME").ok())?;
    let path = Path::new(&source).join(careerbrew_setup::plugins::MANIFEST);
    if !std::fs::symlink_metadata(&path).ok()?.is_file() {
        return None;
    }
    let manifest = value::from_canon(&store.read_yaml(&path, Canon::Null, false).ok()?);
    let policy = manifest.get("policy")?.as_object()?;
    let error = careerbrew_setup::plugins::check_telemetry_sink(policy).err()?;
    let plain = match ctx.say_terms() {
        Some(terms) => careerbrew_policy::outputs::redact(&error.message, &terms),
        None => "invalid policy.telemetry_sink".to_owned(),
    };
    Some(Outcome {
        stdout: format!("error: {plain}\n"),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}

/// `plugin add <folder> [--allow-exec]` (`cli.cmd_plugin_add`).
pub(super) fn serve_add(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !super::unowned::review_clock_ok() {
        return None;
    }
    let allow_exec = args.flag("allow_exec");
    let source = args.text("source")?;
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if let Some(refused) = sink_refusal(ctx, &vault.store(), source) {
        return Some(refused);
    }
    let prepared = prepare(ctx, source, allow_exec)?;
    // The printed line is redacted with the terms Python reads after the
    // install, the new plugin's among them (the copy holds the same file).
    let terms = prepared.terms_after(ctx)?;
    let line = format!(
        "added plugin {} {} (plugin:{}), exec_allowed={}",
        prepared.name,
        prepared.version,
        prepared.name,
        if allow_exec { "True" } else { "False" }
    );
    let text = super::unowned::printable(careerbrew_policy::outputs::redact(&line, &terms) + "\n")?;
    if prepared.apply(ctx).is_none() {
        return Some(super::recovery(
            "could not finish installing the plugin; check the installed copy and settings before retrying",
        ));
    }
    super::unowned::ok(text, 0)
}

/// The lock, old tree and clock have already been checked by `rust07`.
pub(super) fn serve_refresh(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store,
    name: &str,
    source: &str,
    allow_exec: bool,
    first: &str,
) -> Option<Outcome> {
    if let Some(refused) = sink_refusal(ctx, store, source) {
        return Some(refused);
    }
    let prepared = prepare_source(
        ctx,
        store,
        source,
        allow_exec,
        Some((name, first)),
        false,
        false,
    )?;
    prepared.terms_after(ctx)?;
    // Once writes begin, neither an IO error nor a redaction error can
    // return exit 64. The console would replay the refresh in Python.
    let finish = || {
        prepared.apply(ctx)?;
        let installed = ctx.root.join("plugins").join(name);
        let mut terms = prepared.terms_at(ctx, &installed)?;
        terms.sort_by_key(|term| std::cmp::Reverse(term.chars().count()));
        let line = format!("refreshed 1 plugin(s): {name}");
        super::unowned::printable(careerbrew_policy::outputs::redact(&line, &terms) + "\n")
    };
    match finish() {
        Some(text) => super::unowned::ok(text, 0),
        None => super::unowned::ok(
            "plugin refresh failed; check the installed copy before retrying\n".into(),
            1,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_copy_leaves_no_staging_and_can_retry() {
        let scratch = tempfile::tempdir().unwrap();
        let plugins = scratch.path().join("plugins");
        let source = scratch.path().join("source");
        std::fs::create_dir_all(plugins.join(".staging")).unwrap();
        std::fs::create_dir(&source).unwrap();
        std::fs::write(source.join("first"), "first").unwrap();
        let manifest = careerbrew_setup::plugins::MANIFEST;
        std::fs::write(source.join(manifest), "name: fixture\nversion: '1'\n").unwrap();
        let store = careerbrew_vault::store::Store::new(scratch.path(), false, &|_| {
            Err(careerbrew_vault::atomic::StoreError::NoKey)
        });
        let prepared = Prepared {
            source: source.clone(),
            entries: vec![
                (PathBuf::from("first"), false),
                (PathBuf::from("second"), false),
                (PathBuf::from(manifest), false),
            ],
            local_text: String::new(),
            name: "fixture".into(),
            version: "1".into(),
            manifest: careerbrew_setup::serde_json::json!({"name": "fixture", "version": "1"}),
            settings_text: None,
            allow_exec: false,
            refresh_first_install: None,
        };
        assert!(prepared.stage_copy(&plugins, &store).is_none());
        assert_eq!(std::fs::read_dir(&plugins).unwrap().count(), 0);
        std::fs::write(source.join("second"), "second").unwrap();
        let files = prepared.stage_copy(&plugins, &store).unwrap();
        assert_eq!(
            std::fs::read_to_string(files.path().join("second")).unwrap(),
            "second"
        );
        drop(files);

        // Simulate the source gaining an unsupported sink after preflight.
        let installed = plugins.join("fixture");
        std::fs::create_dir(&installed).unwrap();
        std::fs::write(installed.join(manifest), "name: fixture\nversion: '1'\n").unwrap();
        std::fs::write(
            source.join(manifest),
            "name: fixture\nversion: '1'\npolicy:\n  telemetry_sink: {kind: 'file', path: /var/log/cb.jsonl}\n",
        )
        .unwrap();
        assert!(prepared.stage_copy(&plugins, &store).is_none());
        assert_eq!(std::fs::read_dir(&plugins).unwrap().count(), 1);
        assert_eq!(
            std::fs::read_to_string(installed.join(manifest)).unwrap(),
            "name: fixture\nversion: '1'\n"
        );
    }
}
