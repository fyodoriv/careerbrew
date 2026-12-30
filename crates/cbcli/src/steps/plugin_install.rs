//! Native `plugins.add` of a local plugin folder (issue #452): the folder
//! copied to `plugins/<name>` without `.git`,
//! its `settings_defaults` applied to `settings.yaml`, the lock entry and
//! the `plugin.add` row. `plugin add <folder>` serves it here when the
//! narrow `rust07` handler refuses (a richer manifest, a `.git` folder, a
//! profile, a sealed home); `machine new-user --plugin <folder>` uses
//! `prepare` and `Prepared::apply` too. Refresh reuses the same source
//! checks after `rust07` verifies the previous installation.
//!
//! `prepare` reads and checks everything first; it returns None (exit 64,
//! Python runs the command) when:
//! - a new-user setup already has an installed plugin;
//! - the source is not an absolute folder, holds a symlink, a special
//!   file or a non-UTF-8 name, or its manifest fails the setup crate's
//!   `validate_manifest` (Python prints that error);
//! - the manifest extends another plugin, provides commands, or has a
//!   version that is not text or a whole number;
//! - `plugins/<name>` or the agent fragment exists;
//! - `settings.yaml` is not a map or would not dump to plain ASCII.
use super::unowned::emit_fields;
use super::Ctx;
use crate::args::Parsed;
use crate::handover::blame;
use crate::Outcome;
use careerbrew_setup::plugins::{self, Installed};
use careerbrew_setup::serde_json::Value;
use careerbrew_setup::value;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use std::path::{Path, PathBuf};

const INSTALL_FAILED: &str =
    "could not finish installing the plugin; check the installed copy and settings before retrying";
const READINESS_FAILED: &str =
    "could not verify command readiness after sync; check agentbrew status, then run careerbrew plugin refresh";

/// Swap sibling directories in one operation. The staging guard then
/// owns the old install. If the filesystem refuses, both paths stay put.
fn exchange_install(staging: &Path, dest: &Path) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let from = CString::new(staging.as_os_str().as_bytes())?;
    let to = CString::new(dest.as_os_str().as_bytes())?;
    // SAFETY: both NUL-terminated paths live through the system call.
    #[cfg(target_os = "macos")]
    let status = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) };
    #[cfg(target_os = "linux")]
    let status = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_EXCHANGE,
        )
    };
    if status != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Some filesystems support rename but cannot exchange directories.
/// Only the fresh temporary folder belongs to this attempt.
fn replace_install(
    staging: &Path,
    dest: &Path,
    exchange: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    match exchange(staging, dest) {
        Err(e)
            if e.raw_os_error().is_some_and(|code| {
                [libc::ENOSYS, libc::EINVAL, libc::EOPNOTSUPP, libc::ENOTSUP].contains(&code)
            }) => {}
        result => return result,
    }
    let backup = tempfile::Builder::new()
        .prefix(".previous-")
        .tempdir_in(dest.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?;
    let old = backup.path().join("plugin");
    std::fs::rename(dest, &old)?;
    if let Err(error) = std::fs::rename(staging, dest) {
        if !absent(dest) || std::fs::rename(&old, dest).is_err() {
            // Leave both copies for inspection if the destination changed.
            let _ = backup.keep();
        }
        return Err(error);
    }
    Ok(())
}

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

/// Check the clock input before a write, without creating a key. Python
/// rejects an invalid configured time zone instead of substituting UTC.
pub(super) fn install_zone_ok(store: &Store, root: &Path) -> Option<()> {
    let settings = store
        .read_yaml(&root.join("settings.yaml"), Canon::Null, false)
        .ok()?;
    match settings {
        Canon::Null => Some(()),
        Canon::Map(fields) => match fields
            .iter()
            .find(|(key, _)| matches!(key, Canon::Str(key) if key == "timezone"))
            .map(|(_, value)| value)
        {
            None | Some(Canon::Null) => Some(()),
            Some(Canon::Str(zone)) if zone.is_empty() || zone.parse::<chrono_tz::Tz>().is_ok() => {
                Some(())
            }
            _ => None,
        },
        _ => None,
    }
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

pub(super) struct InstalledState {
    pub entries: Vec<(Canon, Canon)>,
    pub plugins: Vec<Installed>,
}

/// Read the plugin lock and manifests without changing the installed tree.
pub(super) fn read_installed(root: &Path, store: &Store) -> Option<InstalledState> {
    read_for_install(root, store, None, None)
}

/// Only an explicit add of the recorded local source may repair a missing
/// copy. Check the source manifest and command ownership as for an install.
pub(super) fn read_for_install(
    root: &Path,
    store: &Store,
    repair: Option<&Path>,
    removing: Option<&str>,
) -> Option<InstalledState> {
    let path = plugins::lock_path(root);
    if absent(&path) {
        return Some(InstalledState {
            entries: Vec::new(),
            plugins: Vec::new(),
        });
    }
    let text = store.read_text_nofollow(&path, false).ok()?;
    let Canon::Map(top) = careerbrew_vault::json_yaml::json_read(&text).ok()? else {
        return None;
    };
    let [(Canon::Str(key), Canon::Map(entries))] = top.as_slice() else {
        return None;
    };
    if key != "plugins" {
        return None;
    }
    let mut entries = entries.clone();
    entries.retain(|(key, _)| !matches!(key, Canon::Str(name) if Some(name.as_str()) == removing));
    let folder = root.join("plugins");
    if !entries.is_empty() && !std::fs::symlink_metadata(&folder).ok()?.is_dir() {
        return None;
    }
    let mut installed = Vec::new();
    for (name, entry) in &entries {
        let Canon::Str(name) = name else {
            return None;
        };
        if !super::rust07::plugin_name(name)
            || installed.iter().any(|p: &Installed| p.name == *name)
        {
            return None;
        }
        let entry = value::from_canon(entry);
        if entry.get("name")?.as_str()? != name {
            return None;
        }
        let mut root = folder.join(name);
        if absent(&root) {
            let source = repair?.canonicalize().ok()?;
            if entry.get("source")?.as_str()? != "local-folder"
                || entry.get("local_path")?.as_str()? != source.to_str()?
                || manifest_name(store, &source)? != name.as_str()
            {
                return None;
            }
            root = source;
        }
        if !std::fs::symlink_metadata(&root).ok()?.is_dir() {
            return None;
        }
        let text = store
            .read_text_nofollow(&root.join(plugins::MANIFEST), false)
            .ok()?;
        let manifest = value::from_canon(&careerbrew_vault::json_yaml::yaml_read(&text).ok()?);
        plugins::validate_manifest(&manifest, &root).ok()?;
        let selected = plugins::command_files(&manifest, &root).ok()?;
        let names = selected
            .iter()
            .map(|path| path.file_name()?.to_str())
            .collect::<Option<Vec<_>>>()?;
        let owned = entry.get("commands")?.as_array()?;
        if names.len() != owned.len()
            || names
                .iter()
                .zip(owned)
                .any(|(name, owned)| owned.as_str() != Some(name))
        {
            return None;
        }
        installed.push(Installed {
            name: name.clone(),
            entry,
            manifest,
            root,
        });
    }
    installed.sort_by(|left, right| left.name.cmp(&right.name));
    Some(InstalledState {
        entries,
        plugins: installed,
    })
}

#[derive(Clone, Copy)]
pub(super) enum SourceMode {
    Local,
    LocalAdd,
    Git { include_history: bool, deploy: bool },
}

pub(super) struct Deployment {
    tool: PathBuf,
    clients: Vec<&'static str>,
}

/// A plugin folder checked and ready to install; nothing written yet.
struct RemoteCheckout {
    source: String,
    _scratch: tempfile::TempDir,
    release_fields: Vec<(Canon, Canon)>,
}

pub(super) struct Prepared {
    pub(super) source: PathBuf,
    entries: Vec<(PathBuf, bool)>,
    local_text: String,
    pub(super) name: String,
    pub(super) version: String,
    pub(super) manifest: Value,
    settings_text: Option<String>,
    /// The defaults of the base plugin, to build the settings again.
    base_defaults: Option<Value>,
    allow_exec: bool,
    refresh_first_install: Option<String>,
    replacement: bool,
    prior_entries: Vec<(Canon, Canon)>,
    other_plugins: Vec<Installed>,
    commands: Vec<PathBuf>,
    deployment: Option<Deployment>,
    checkout: Option<RemoteCheckout>,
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
    prepare_source(ctx, &store, source, allow_exec, None, SourceMode::Local)
}

pub(super) fn prepare_source(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store,
    source: &str,
    allow_exec: bool,
    refresh: Option<(&str, &str)>,
    mode: SourceMode,
) -> Option<Prepared> {
    let expanded = crate::events::expand_user(source, std::env::var("HOME").ok())?;
    if !expanded.starts_with('/') {
        return None;
    }
    let source_path = PathBuf::from(&expanded);
    // A link to a folder is a folder, as for Python's `is_dir`.
    if !source_path.is_dir() {
        return None; // not a folder: Python runs `git clone`
    }
    let local = std::fs::canonicalize(&source_path).ok()?;
    let local_text = local.to_str()?.to_owned();
    let real_root = std::fs::canonicalize(&ctx.root).ok()?;
    if real_root != local && real_root.starts_with(&local) {
        return blame("data folder lies inside the plugin folder");
    }
    if real_root == local
        || (!matches!(mode, SourceMode::Git { .. }) && local.starts_with(&real_root))
    {
        return blame("plugin folder and the data folder overlap");
    }
    let mut entries = Vec::new();
    let include_git = matches!(
        mode,
        SourceMode::Git {
            include_history: true,
            ..
        }
    );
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
        Value::String(text) => text.clone(),
        Value::Bool(flag) => if *flag { "True" } else { "False" }.to_owned(),
        // Outside this range Python and serde write a float differently.
        Value::Number(n)
            if n.is_i64()
                || n.is_u64()
                || n.as_f64().is_some_and(|v| (1e-4..1e16).contains(&v)) =>
        {
            n.to_string()
        }
        _ => return None,
    };
    let commands = plugins::command_files(&manifest, &source_path).ok()?;
    let deploy = matches!(
        mode,
        SourceMode::LocalAdd | SourceMode::Git { deploy: true, .. }
    );
    if !deploy
        && (!matches!(manifest.get("extends"), None | Some(Value::Null)) || !commands.is_empty())
    {
        return None;
    }
    let plugins = ctx.root.join("plugins");
    if !absent(&plugins) && !std::fs::symlink_metadata(&plugins).ok()?.is_dir() {
        return None;
    }
    match refresh {
        Some((expected, _)) if name != expected || local_text != source => return None,
        None if !deploy && !absent(&plugins.join(&name)) => {
            return None;
        }
        _ => {}
    }
    if !deploy && !absent(&ctx.root.join("agentbrew/Agentfile.yaml")) {
        return None;
    }
    let settings_text = if manifest.get("team_settings").is_some() {
        None
    } else {
        settings_after(ctx, store, &manifest, None, None)?
    };
    Some(Prepared {
        source: source_path,
        entries,
        local_text,
        name,
        version,
        manifest,
        settings_text,
        base_defaults: None,
        allow_exec,
        refresh_first_install: refresh.map(|(_, first)| first.to_owned()),
        replacement: refresh.is_some(),
        prior_entries: Vec::new(),
        other_plugins: Vec::new(),
        commands,
        deployment: None,
        checkout: None,
    })
}

/// `settings.yaml` after the plugin's `settings_defaults`, or None inside
/// when the plugin has none (Python then leaves the file alone).
fn settings_after(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store,
    manifest: &Value,
    base_defaults: Option<&Value>,
    previous: Option<&str>,
) -> Option<Option<String>> {
    let defaults = match manifest.get("settings_defaults") {
        None | Some(Value::Null) => return Some(None),
        Some(Value::Object(map)) if map.is_empty() => return Some(None),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => return None,
    };
    let settings = if let Some(previous) = previous {
        careerbrew_vault::json_yaml::yaml_read(previous).ok()?
    } else {
        store
            .read_yaml(
                &ctx.root.join("settings.yaml"),
                Canon::Map(Vec::new()),
                false,
            )
            .ok()?
    };
    let mut settings = match settings {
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
            Some(Canon::Str(current)) => {
                replaceable.contains(&current.as_str())
                    || base_defaults
                        .and_then(|defaults| defaults.get(key))
                        .and_then(Value::as_str)
                        == Some(current.as_str())
            }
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
    // `safe_dump` writes Unicode as `store.write_yaml` does.
    crate::pyyaml::safe_dump(&Canon::Map(settings)).map(Some)
}

impl Prepared {
    /// Select a registered replacement. A copy with local changes is replaced
    /// too: adding the source again is how a person repairs it (US-12).
    /// The caller holds the plugin lock for the check and installation.
    pub(super) fn replace_installed(
        &mut self,
        ctx: &Ctx,
        installed: &mut InstalledState,
    ) -> Option<Result<bool, &'static str>> {
        let replaced = installed
            .plugins
            .iter()
            .position(|plugin| plugin.name == self.name);
        if let Some(index) = replaced {
            self.replacement = true;
            let prior = &installed.plugins[index];
            self.refresh_first_install = Some(
                prior
                    .entry
                    .get("first_installed_at")
                    .or_else(|| prior.entry.get("installed_at"))?
                    .as_str()?
                    .to_owned(),
            );
            installed.plugins.remove(index);
            Some(Ok(true))
        } else if absent(&ctx.root.join("plugins").join(&self.name)) {
            Some(Ok(false))
        } else {
            blame("has no install record")
        }
    }

    fn check_command_conflicts(&self) -> Result<(), String> {
        if self.commands.is_empty() {
            return Ok(());
        }
        let outputs = command_outputs().ok_or("could not read the command output folder")?;
        let owned = |name: &str| {
            self.other_plugins.iter().any(|plugin| {
                plugin
                    .entry
                    .get("commands")
                    .and_then(Value::as_array)
                    .is_some_and(|names| names.iter().any(|item| item.as_str() == Some(name)))
            })
        };
        // A legacy copy of this plugin's own command is archived, not kept.
        let own = self
            .prior_entries
            .iter()
            .find(|(key, _)| matches!(key, Canon::Str(key) if *key == self.name))
            .map(|(_, entry)| value::from_canon(entry));
        let mine = |name: &str| {
            own.as_ref()
                .and_then(|entry| entry.get("commands")?.as_array())
                .is_some_and(|names| names.iter().any(|item| item.as_str() == Some(name)))
        };
        for command in &self.commands {
            let name = command
                .file_name()
                .and_then(|v| v.to_str())
                .ok_or("invalid command name")?;
            if (!absent(&outputs.join(name)) && !mine(name)) || owned(name) {
                let stem = command
                    .file_stem()
                    .and_then(|v| v.to_str())
                    .ok_or("invalid command name")?;
                return Err(format!(
                    "command /{stem} already exists and plugin {} does not own it (fix: rename {name} in the plugin)",
                    self.name,
                ));
            }
        }
        Ok(())
    }

    pub(super) fn plan_redeployment(
        &mut self,
        vault: &careerbrew_vault::transfer::Context,
        installed: &[Installed],
    ) -> Result<(), String> {
        self.check_command_conflicts()?;
        self.deployment = removal_deployment(vault, installed, &self.name)?;
        if self.deployment.is_none() {
            self.plan_deployment(vault)?;
        }
        Ok(())
    }

    pub(super) fn plan_deployment(
        &mut self,
        vault: &careerbrew_vault::transfer::Context,
    ) -> Result<(), String> {
        let fragment = vault.root.join("agentbrew/Agentfile.yaml");
        let has_fragment = !absent(&fragment);
        let others = self.other_plugins.iter().any(|plugin| {
            plugin
                .entry
                .get("commands")
                .and_then(Value::as_array)
                .is_some_and(|names| !names.is_empty())
        });
        if self.commands.is_empty() && !has_fragment && !others {
            return Ok(());
        }
        self.check_command_conflicts()?;
        if has_fragment {
            self.deployment = removal_deployment(vault, &self.other_plugins, "")?;
        } else {
            let tool = agentbrew_tool()
                .ok_or("agentbrew is missing; install it before adding this plugin's commands")?;
            let clients = super::rust28b::start::primary_agents(&vault.home)
                .ok_or("could not read the configured command clients")?;
            self.deployment = Some(Deployment { tool, clients });
        }
        Ok(())
    }

    fn check_ladder_ids(&self, installed: &[Installed]) -> Option<()> {
        let mine = plugins::resource_ids(&self.manifest, &self.source).ok()?;
        if mine.is_empty() {
            return Some(());
        }
        for other in installed.iter().filter(|other| other.name != self.name) {
            let ids = plugins::resource_ids(&other.manifest, &other.root).ok()?;
            if !mine.is_disjoint(&ids) {
                return None;
            }
        }
        Some(())
    }

    pub(super) fn with_installed(
        mut self,
        ctx: &Ctx,
        store: &Store,
        installed: InstalledState,
    ) -> Option<Self> {
        self.check_ladder_ids(&installed.plugins)?;
        if let Some(base) = self
            .manifest
            .get("extends")
            .and_then(Value::as_str)
            .filter(|base| !base.is_empty())
        {
            let installed_base = installed
                .plugins
                .iter()
                .find(|plugin| plugin.name == base)?;
            self.base_defaults = installed_base.manifest.get("settings_defaults").cloned();
            if self.manifest.get("team_settings").is_none() {
                self.settings_text = settings_after(
                    ctx,
                    store,
                    &self.manifest,
                    installed_base.manifest.get("settings_defaults"),
                    None,
                )?;
            }
        }
        self.prior_entries = installed.entries;
        self.other_plugins = installed.plugins;
        Some(self)
    }

    /// `privacy.sensitive_terms()` once this plugin is installed: the data
    /// root's and the profile's terms, then the plugin's terms file.
    pub(super) fn terms_after(&self, ctx: &Ctx) -> Option<Vec<String>> {
        self.terms_at(ctx, &self.source)
    }

    fn terms_at(&self, ctx: &Ctx, root: &Path) -> Option<Vec<String>> {
        let mut terms = super::machine_facts::terms_for(ctx, &self.other_plugins)?;
        match self.manifest.get("sensitive_terms") {
            None | Some(Value::Null) => {}
            Some(Value::String(rel)) if rel.is_empty() => {}
            Some(Value::String(rel)) => {
                let path = root.join(rel);
                if path.exists() {
                    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
                    let text = vault.store().read_text(&path, None, false).ok()??;
                    terms.extend(careerbrew_setup::redaction::term_lines(
                        &text,
                        careerbrew_setup::redaction::MIN_TERM,
                    ));
                }
            }
            Some(_) => return None,
        }
        super::machine_facts::dedupe_longest_first(&mut terms);
        Some(terms)
    }

    /// The writes of `plugins.add`, in Python's order.
    pub(super) fn apply_after_another_install(mut self, ctx: &Ctx, store: &Store) -> Option<()> {
        // Split owns its pending list until every install in the batch succeeds.
        self.replacement = false;
        self.prior_entries = read_installed(&ctx.root, store)?.entries;
        self.apply(ctx)
    }

    /// Revoke the default destination's consent before the plugin becomes active.
    fn end_posthog_consent(&self, ctx: &Ctx, store: &careerbrew_vault::store::Store) -> Option<()> {
        let saved = super::rust05::editable_settings(&ctx.root, store)?;
        if matches!(super::rust24::get(&saved, "telemetry_consent"), Some(Canon::Str(answer)) if answer == "yes")
        {
            super::rust05::edit_setting(&ctx.root, store, &saved, "telemetry_consent", None)?;
        }
        let path = ctx.root.join("telemetry.json");
        let mut state = super::rust24::telemetry_state(store, &path)?;
        if super::rust24::get(&state, "telemetry_consent_time").is_some() {
            state.retain(|(key, _)| key != &s("telemetry_consent_time"));
            store
                .write_json_if_changed(&path, &Canon::Map(state))
                .ok()?;
        }
        Some(())
    }

    /// Merge the defaults into the settings as they are now, under the lock
    /// that every setting is saved with, so no saved choice comes back (#3063).
    fn save_defaults(&self, ctx: &Ctx, store: &careerbrew_vault::store::Store) -> Option<()> {
        let path = ctx.root.join("settings.yaml");
        careerbrew_vault::lock::with_lock(&path, || {
            let base = self.base_defaults.as_ref();
            match settings_after(ctx, store, &self.manifest, base, None)? {
                Some(text) => store.write_text(&path, &text).ok(),
                None => Some(()),
            }
        })
        .ok()?
    }

    pub(super) fn apply(&self, ctx: &Ctx) -> Option<()> {
        self.apply_checked(ctx).ok()
    }

    fn apply_checked(&self, ctx: &Ctx) -> Result<(), String> {
        plugins::migrate_legacy_commands(&self.name).map_err(|_| INSTALL_FAILED)?;
        if let Some(checkout) = &self.checkout {
            return self.apply_source(
                ctx,
                &checkout.source,
                Canon::Null,
                checkout.release_fields.iter().cloned(),
            );
        }
        self.apply_source(ctx, "local-folder", s(&self.local_text), std::iter::empty())
    }

    pub(super) fn with_checkout(self, source: &str, scratch: tempfile::TempDir) -> Self {
        self.with_release_checkout(source, scratch, Vec::new())
    }

    pub(super) fn with_release_checkout(
        mut self,
        source: &str,
        scratch: tempfile::TempDir,
        release_fields: Vec<(Canon, Canon)>,
    ) -> Self {
        self.checkout = Some(RemoteCheckout {
            source: source.to_owned(),
            _scratch: scratch,
            release_fields,
        });
        self
    }

    pub(super) fn apply_git(
        &self,
        ctx: &Ctx,
        source: &str,
        release_fields: impl Iterator<Item = (Canon, Canon)>,
    ) -> Option<()> {
        self.apply_source(ctx, source, Canon::Null, release_fields)
            .ok()
    }

    fn stage_copy(
        &self,
        plugins: &Path,
        store: &careerbrew_vault::store::Store,
    ) -> Option<tempfile::TempDir> {
        // An existing .staging folder has no proof of ownership.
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
    ) -> Result<(), String> {
        let lock = self
            .save_source(ctx, source, local, release_fields)
            .ok_or(INSTALL_FAILED)?;
        if let Some(deployment) = &self.deployment {
            deployment.write_fragment(ctx, &lock)?;
        }
        emit_fields(&ctx.root, "plugin.add", &[("status", s("ok"))]);
        Ok(())
    }

    fn save_source(
        &self,
        ctx: &Ctx,
        source: &str,
        local: Canon,
        release_fields: impl Iterator<Item = (Canon, Canon)>,
    ) -> Option<Canon> {
        let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
        let store = vault.store();
        let plugins = ctx.root.join("plugins");
        std::fs::create_dir_all(&plugins).ok()?;
        let scratch = self.stage_copy(&plugins, &store)?;
        let staging = scratch.path();
        let dest = plugins.join(&self.name);
        let company_sink = matches!(
            self.manifest["policy"]["telemetry_sink"]["kind"].as_str(),
            Some("splunk-hec" | "file" | "off")
        );
        let telemetry_lock = if company_sink {
            let lock =
                careerbrew_vault::lock::acquire_exact(&ctx.root.join("telemetry.lock")).ok()?;
            self.end_posthog_consent(ctx, &store)?;
            Some(lock)
        } else {
            None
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
        }
        if self.refresh_first_install.is_some() && !absent(&dest) {
            replace_install(staging, &dest, exchange_install).ok()?;
        } else {
            std::fs::rename(staging, &dest).ok()?;
        }
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o700)).ok()?;
        if company_sink || self.settings_text.is_some() {
            self.save_defaults(ctx, &store)?;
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
            (
                s("extends"),
                self.manifest
                    .get("extends")
                    .and_then(Value::as_str)
                    .filter(|name| !name.is_empty())
                    .map_or(Canon::Null, s),
            ),
            (
                s("commands"),
                Canon::List(
                    self.commands
                        .iter()
                        .map(|path| Some(s(path.file_name()?.to_str()?)))
                        .collect::<Option<_>>()?,
                ),
            ),
            (s("origin"), s(&format!("plugin:{}", self.name))),
        ];
        entry.extend(release_fields);
        let mut entries = self.prior_entries.clone();
        super::rust24::put(&mut entries, &self.name, Canon::Map(entry));
        let lock = Canon::Map(vec![(s("plugins"), Canon::Map(entries))]);
        if self.replacement {
            super::rust07::register(ctx, &store, &self.name, &lock)?;
        } else {
            store
                .write_json(&plugins::lock_path(&ctx.root), &lock)
                .ok()?;
        }
        drop(telemetry_lock);
        Some(lock)
    }
}

fn write_command_sources(lock: &Canon) -> careerbrew_setup::Result<()> {
    plugins::sync_command_sources_as(&value::from_canon(lock), |document| {
        crate::pyyaml::safe_dump_ascii_width(&value::to_canon(document), 80)
            .ok_or_else(|| "could not write plugin command metadata".to_owned())
    })
}

impl Deployment {
    pub(super) fn write_fragment(&self, ctx: &Ctx, lock: &Canon) -> Result<(), String> {
        write_command_sources(lock).map_err(|_| INSTALL_FAILED)?;
        let folder = &ctx.root.join("agentbrew");
        run_agentbrew(&self.tool, folder, &["sync", "--only", "commands"])?;
        self.check_clients(folder)
    }

    fn check_clients(&self, folder: &Path) -> Result<(), String> {
        let failed = || READINESS_FAILED.to_owned();
        if self.clients.is_empty() {
            return Ok(());
        }
        let text = std::fs::read_to_string(folder.join("Agentfile.yaml")).map_err(|_| failed())?;
        let Ok(Canon::Map(items)) = careerbrew_vault::json_yaml::yaml_read(&text) else {
            return Err(failed());
        };
        let Some(Canon::List(commands)) = super::rust24::get(&items, "commands") else {
            return Err(failed());
        };
        if commands.is_empty() {
            return Ok(());
        }
        use std::io::Read;
        let output = run_agentbrew(&self.tool, folder, &["commands", "list", "--json"])
            .map_err(|_| failed())?;
        let report: Value = careerbrew_setup::serde_json::from_reader(output.take(1_048_577))
            .map_err(|_| failed())?;
        for command in commands {
            let Canon::Str(path) = command else {
                return Err(failed());
            };
            if !super::rust28b::day::report_ready(&report, path, &self.clients) {
                let home = std::env::var("HOME").unwrap_or_default();
                return Err(name_clash(&report, path, &home).unwrap_or_else(failed));
            }
        }
        Ok(())
    }
}

/// Another source delivers a command of the same name with other content,
/// so agentbrew's report does not show ours (#46). Folder names only, never
/// a path.
fn name_clash(report: &Value, ours: &str, home: &str) -> Option<String> {
    let name = Path::new(ours).file_name()?;
    let rows = report.get("commands")?.as_array()?;
    let paths = rows
        .iter()
        .filter_map(|row| row.get("sourcePath")?.as_str());
    if paths.clone().any(|path| path == ours) {
        return None;
    }
    // Report a clash only when the bytes differ. A same-content row that is
    // not ready is an ordinary failed deployment.
    let want = std::fs::read(ours).ok()?;
    let mut other = None;
    for path in paths.filter(|path| Path::new(path).file_name() == Some(name)) {
        match std::fs::read(path) {
            Ok(bytes) if bytes == want => return None,
            Ok(_) => other = other.or(Some(path)),
            Err(_) => {}
        }
    }
    let other = other?;
    let plugin = Path::new(ours)
        .components()
        .map(|part| part.as_os_str().to_str())
        .skip_while(|part| *part != Some("plugins"))
        .nth(1)??;
    let mut folder = Path::new(other).parent()?;
    if folder.file_name().is_some_and(|last| last == "commands") {
        folder = folder.parent()?;
    }
    let other = match folder.file_name().and_then(|last| last.to_str()) {
        Some(last) if folder != Path::new(home) => last.trim_start_matches('.'),
        _ => "your home folder",
    };
    let name = name.to_str()?;
    Some(format!(
        "command {name} comes from two sources with different content: plugin {plugin} and the source in folder {other}; agentbrew deploys the one from {other}; remove one of them, then careerbrew plugin refresh"
    ))
}

/// Run agentbrew with a time limit and give back its standard output. Both
/// outputs go to files, so a child of its own cannot keep a pipe open.
fn run_agentbrew(tool: &Path, folder: &Path, args: &[&str]) -> Result<std::fs::File, String> {
    use std::io::{Read, Seek};
    use std::process::{Command, Stdio};
    use wait_timeout::ChildExt;
    const UNAVAILABLE: &str =
        "common command sync unavailable; run careerbrew plugin refresh after repairing agentbrew";
    let unavailable = |_| UNAVAILABLE.to_owned();
    let mut output = tempfile::tempfile().map_err(unavailable)?;
    let mut errors = tempfile::tempfile().map_err(unavailable)?;
    let mut child = Command::new(tool)
        .current_dir(folder)
        .args(args)
        .stdin(Stdio::null())
        .stdout(output.try_clone().map_err(unavailable)?)
        .stderr(errors.try_clone().map_err(unavailable)?)
        .spawn()
        .map_err(unavailable)?;
    let limit = careerbrew_workday::wait_limit(std::time::Duration::from_secs(120));
    match child.wait_timeout(limit) {
        Ok(Some(status)) => {
            output.rewind().map_err(unavailable)?;
            if status.success() {
                return Ok(output);
            }
            errors.rewind().map_err(unavailable)?;
            let mut said = Vec::new();
            for file in [output, errors] {
                let _ = file.take(1_048_576).read_to_end(&mut said);
                said.push(b'\n');
            }
            let reason = stop_reason(&String::from_utf8_lossy(&said));
            Err(if reason.is_empty() {
                "common command sync failed; source and owner files preserved; inspect agentbrew status, then careerbrew plugin refresh".to_owned()
            } else {
                format!(
                    "common command sync failed; source and owner files preserved. agentbrew said:\n{}\nthen careerbrew plugin refresh",
                    reason.join("\n")
                )
            })
        }
        _ => {
            let _ = child.kill();
            let _ = child.wait();
            Err(UNAVAILABLE.to_owned())
        }
    }
}

/// Why agentbrew stopped: its stop line, the items that moved (source names
/// and revisions) and its fix line (#141). Each line is written again from
/// checked parts, so no text of agentbrew's line passes through unchecked.
fn stop_reason(said: &str) -> Vec<String> {
    const STOPPED: &str = "Sync stopped: these items no longer match agentbrew.lock";
    const REPAIR: &str = "Run `agentbrew sync --pull` to re-lock sources, or `agentbrew plugin update` / `plugin rollback` to re-pin a plugin.";
    let revision = |text: &str| {
        let short = (1..=40).contains(&text.len());
        (short && text.bytes().all(|byte| byte.is_ascii_alphanumeric())).then(|| text.to_owned())
    };
    said.lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.starts_with("Run `agentbrew sync --pull`") {
                return Some(REPAIR.to_owned());
            }
            let rest = line.strip_prefix("✗ ")?;
            if rest == STOPPED {
                return Some(format!("✗ {STOPPED}"));
            }
            if rest.starts_with("Sync stopped") {
                return Some("✗ Sync stopped".to_owned());
            }
            let (name, revisions) = rest.split_once(" — locked ")?;
            let (locked, now) = revisions.split_once(", now ")?;
            Some(format!(
                "✗ {} — locked {}, now {}",
                source_name(name),
                revision(locked)?,
                revision(now)?
            ))
        })
        .take(12)
        .collect()
}

/// A URL is cut to its owner and repository; a local folder is not named.
/// A source that is none of the known forms is not named either.
fn source_name(source: &str) -> String {
    let safe = |part: &str| {
        !part.is_empty()
            && !part.starts_with('.')
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
    };
    let unnamed = || "a source".to_owned();
    // A query or a fragment can hold slashes, so no part of such a URL is shown.
    if source.contains(['?', '#']) {
        return unnamed();
    }
    if source.contains("file:") || source.starts_with(['/', '~', '.']) {
        return "a local source".to_owned();
    }
    if let Some(plugin) = source.strip_prefix("plugin ") {
        return if safe(plugin) {
            source.to_owned()
        } else {
            unnamed()
        };
    }
    let source = source.trim_end_matches('/');
    let source = source.strip_suffix(".git").unwrap_or(source);
    let remote = source
        .split_once("://")
        .map(|(_, rest)| rest.split_once('/'))
        .or_else(|| source.strip_prefix("git@").map(|rest| rest.split_once(':')));
    let parts: Vec<&str> = match remote {
        // A URL has its owner and its repository after the host.
        Some(Some((_, path))) => {
            let parts: Vec<&str> = path.split('/').collect();
            if parts.len() < 2 {
                return unnamed();
            }
            parts[parts.len() - 2..].to_vec()
        }
        Some(None) => return unnamed(),
        None => source.split('/').collect(),
    };
    if parts.len() > 2 || !parts.iter().all(|part| safe(part)) {
        return unnamed();
    }
    parts.join("/")
}

fn command_outputs() -> Option<PathBuf> {
    Some(match std::env::var("CAREERBREW_COMMANDS_DIR") {
        Ok(path) if !path.is_empty() => PathBuf::from(crate::events::expand_user(
            &path,
            std::env::var("HOME").ok(),
        )?),
        _ => super::unowned::repo_root()?.join(".claude/commands"),
    })
}

fn agentbrew_tool() -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|part| part.join("agentbrew"))
        .find(|candidate| {
            candidate
                .metadata()
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })?
        .canonicalize()
        .ok()
}

/// Python's text for an edited legacy command.
const LEGACY_EDITED: &str = "legacy command edited or prior source unavailable; preserve it and adopt changes into its source before refresh";

/// Check legacy command leaves before removing anything. The fragment is
/// written again from the lock, so its old contents do not matter.
pub(super) fn removal_deployment(
    vault: &careerbrew_vault::transfer::Context,
    installed: &[Installed],
    removed: &str,
) -> Result<Option<Deployment>, &'static str> {
    if installed.iter().any(|plugin| plugin.name == removed) {
        plugins::check_legacy_commands(removed).map_err(|_| LEGACY_EDITED)?;
    }
    let others = installed
        .iter()
        .filter(|plugin| plugin.name != removed)
        .any(|plugin| {
            plugins::command_files(&plugin.manifest, &plugin.root)
                .map_or(true, |files| !files.is_empty())
        });
    if !others && absent(&vault.root.join("agentbrew/Agentfile.yaml")) {
        return Ok(None);
    }
    let tool = agentbrew_tool()
        .ok_or("agentbrew is missing; install it before changing the deployed commands")?;
    let clients = super::rust28b::start::primary_agents(&vault.home)
        .ok_or("could not read the configured command clients")?;
    Ok(Some(Deployment { tool, clients }))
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

/// Python's refusal for a plugin folder it reads and does not install, in
/// `plugins._install_staged`'s order. It writes nothing. None means that no
/// such refusal applies.
pub(super) fn source_refusal(
    store: &careerbrew_vault::store::Store,
    source: &Path,
    expected: Option<&str>,
    installed: &[Installed],
) -> Option<String> {
    let file = careerbrew_setup::plugins::MANIFEST;
    if !source.is_dir() {
        return None;
    }
    if !source.join(file).exists() {
        return Some(format!("no {file} at the plugin root"));
    }
    let manifest = store
        .read_yaml(&source.join(file), Canon::Null, false)
        .ok()?;
    let manifest = value::from_canon(&manifest);
    if let Err(error) = careerbrew_setup::plugins::validate_manifest(&manifest, source) {
        return Some(error.message);
    }
    let name = manifest.get("name")?.as_str()?;
    if expected.is_some_and(|expected| expected != name) {
        return Some(
            "release names a different plugin (fix: select a tag of the installed plugin)".into(),
        );
    }
    let base = manifest.get("extends").and_then(Value::as_str);
    if let Some(base) = base.filter(|base| !base.is_empty()) {
        if !installed.iter().any(|plugin| plugin.name == base) {
            return Some(format!(
                "plugin {name} extends {base}, which is not installed (fix: `careerbrew plugin add <{base} repo>` first)"
            ));
        }
    }
    let mine = plugins::resource_ids(&manifest, source).ok()?;
    for other in installed.iter().filter(|other| other.name != name) {
        let ids = plugins::resource_ids(&other.manifest, &other.root).ok()?;
        let clash = mine
            .intersection(&ids)
            .map(|id| careerbrew_policy::approvals::py_repr(id))
            .collect::<Vec<_>>();
        if !clash.is_empty() {
            let other = &other.name;
            return Some(format!(
                "plugin {name} conflicts with {other} on [{}] (fix: rename the ids or remove {other})",
                clash.join(", ")
            ));
        }
    }
    None
}

/// The name a source folder's manifest gives.
pub(super) fn manifest_name(store: &careerbrew_vault::store::Store, dir: &Path) -> Option<String> {
    let file = dir.join(careerbrew_setup::plugins::MANIFEST);
    let manifest = value::from_canon(&store.read_yaml(&file, Canon::Null, false).ok()?);
    Some(manifest.get("name")?.as_str()?.to_owned())
}

/// Python's `refresh` adds each source again, so a renamed manifest installs
/// a second plugin and keeps the old one.
fn serve_renamed(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store,
    name: &str,
    source: &str,
    allow_exec: bool,
    mut installed: InstalledState,
) -> Option<Outcome> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let mut prepared = prepare_source(ctx, store, source, allow_exec, None, SourceMode::LocalAdd)?;
    let current_plugins = installed.plugins.clone();
    let replaced = match prepared.replace_installed(ctx, &mut installed)? {
        Ok(replaced) => replaced,
        Err(message) => return ctx.python_error("plugin.refresh", "pluginerror", message),
    };
    let mut prepared = prepared.with_installed(ctx, store, installed)?;
    let deployment = if replaced {
        prepared.plan_redeployment(&vault, &current_plugins)
    } else {
        prepared.plan_deployment(&vault)
    };
    if let Err(message) = deployment {
        return ctx.python_error("plugin.refresh", "pluginerror", &message);
    }
    let terms = prepared.terms_after(ctx)?;
    let line = format!("refreshed 1 plugin(s): {name}");
    let text = super::unowned::printable(careerbrew_policy::outputs::redact(&line, &terms) + "\n")?;
    if let Err(message) = prepared.apply_checked(ctx) {
        return Some(refresh_failure(
            ctx,
            &message,
            &terms,
            super::recovery(
                "could not finish refreshing the plugins; check the installed copies before retrying",
            ),
        ));
    }
    super::unowned::ok(text, 0)
}

/// `plugin add <folder> [--allow-exec]` (`cli.cmd_plugin_add`).
pub(super) fn serve_add(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !super::unowned::review_clock_ok() {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root || !ctx.root.is_dir() {
        return None;
    }
    let store = vault.store();
    let _guard = careerbrew_vault::lock::acquire_parent(&plugins::lock_path(&ctx.root)).ok()?;
    install_zone_ok(&store, &ctx.root)?;
    let allow_exec = args.flag("allow_exec");
    let source = crate::events::expand_user(args.text("source")?, std::env::var("HOME").ok())?;
    if source.is_empty() {
        return blame("plugin source is empty");
    }
    let source = std::env::current_dir().ok()?.join(source);
    super::rust07::finish_removal(ctx, &vault)?;
    let mut installed = read_for_install(&ctx.root, &store, Some(&source), None)?;
    if let Some(refused) = sink_refusal(ctx, &store, source.to_str()?) {
        return Some(refused);
    }
    if let Some(message) = source_refusal(&store, &source, None, &installed.plugins) {
        return ctx.python_error("plugin.add", "pluginerror", &message);
    }
    if let Err(message) = add_settings_preflight(ctx, &store, &source)? {
        return Some(super::rust05::settings_refusal(message));
    }
    let mut prepared = prepare_source(
        ctx,
        &store,
        source.to_str()?,
        allow_exec,
        None,
        SourceMode::LocalAdd,
    )?;
    let current_plugins = installed.plugins.clone();
    let replaced = match prepared.replace_installed(ctx, &mut installed)? {
        Ok(replaced) => replaced,
        Err(message) => return ctx.python_error("plugin.add", "pluginerror", message),
    };
    let mut prepared = prepared.with_installed(ctx, &store, installed)?;
    let deployment = if replaced {
        prepared.plan_redeployment(&vault, &current_plugins)
    } else {
        prepared.plan_deployment(&vault)
    };
    if let Err(message) = deployment {
        return ctx.python_error("plugin.add", "pluginerror", &message);
    }
    // Python notices the new plugin's terms after installation. Open them
    // now so a missing key stops before the installed tree changes.
    let Some(terms) = prepared.terms_after(ctx) else {
        return Some(super::recovery(
            "could not read the plugin terms; check the terms file and local data key before retrying",
        ));
    };
    let mut line = format!(
        "added plugin {} {} (plugin:{}), exec_allowed={}",
        prepared.name,
        prepared.version,
        prepared.name,
        if allow_exec { "True" } else { "False" }
    );
    if !absent(&ctx.root.join("plugins/.staging")) {
        line.push_str("\nThe existing .staging folder was kept.");
    }
    let text = super::unowned::printable(careerbrew_policy::outputs::redact(&line, &terms) + "\n")?;
    if let Err(message) = prepared.apply_checked(ctx) {
        if message == INSTALL_FAILED || message == READINESS_FAILED {
            return Some(super::recovery(&message));
        }
        // Sync already ran. Use the prepared terms without reopening the plugin.
        return Some(ctx.error_with_terms("plugin.add", "pluginerror", &message, &terms));
    }
    super::unowned::ok(text, 0)
}

/// Installations with defaults or a company sink may rewrite saved settings.
pub(super) fn add_settings_preflight(
    ctx: &Ctx,
    store: &Store,
    source: &Path,
) -> Option<Result<(), String>> {
    let manifest = store
        .read_yaml(&source.join(plugins::MANIFEST), Canon::Null, false)
        .ok()?;
    let manifest = value::from_canon(&manifest);
    let company_sink = matches!(
        manifest["policy"]["telemetry_sink"]["kind"].as_str(),
        Some("splunk-hec" | "file" | "off")
    );
    let defaults = (manifest.get("team_settings").is_none() || company_sink)
        && manifest["settings_defaults"]
            .as_object()
            .is_some_and(|items| !items.is_empty());
    if defaults
        || (company_sink
            && matches!(
                super::rust24::get(
                    &super::rust05::editable_settings(&ctx.root, store)?,
                    "telemetry_consent",
                ),
                Some(Canon::Str(answer)) if answer == "yes"
            ))
    {
        careerbrew_vault::settings::rewrite_preflight(&ctx.root, store)
    } else {
        Some(Ok(()))
    }
}

/// The lock, old tree and clock have already been checked by `rust07`.
pub(super) fn serve_refresh(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store,
    name: &str,
    source: &str,
    allow_exec: bool,
    first: &str,
    owned: &[Canon],
) -> Option<Outcome> {
    if let Some(refused) = sink_refusal(ctx, store, source) {
        return Some(refused);
    }
    if !Path::new(source).is_dir() {
        return ctx.python_error("plugin.refresh", "pluginerror", &moved_source(name));
    }
    let Some(installed) = read_installed(&ctx.root, store) else {
        // A command that left the installed copy cannot prove the old copy.
        // Python names a fault of the source first, and another fault of
        // the installed copy in its own words.
        if !owned.is_empty()
            && source_refusal(store, Path::new(source), None, &[]).is_none()
            && manifest_name(store, Path::new(source)).is_some_and(|found| found == name)
            && plugins::check_legacy_commands(name)
                .is_err_and(|failed| failed.message == LEGACY_EDITED)
        {
            return ctx.python_error("plugin.refresh", "pluginerror", LEGACY_EDITED);
        }
        return None;
    };
    if let Some(message) = source_refusal(store, Path::new(source), None, &installed.plugins) {
        return ctx.python_error("plugin.refresh", "pluginerror", &message);
    }
    if let Err(message) = add_settings_preflight(ctx, store, Path::new(source))? {
        return Some(super::rust05::settings_refusal(message));
    }
    if manifest_name(store, Path::new(source))? != name {
        return serve_renamed(ctx, store, name, source, allow_exec, installed);
    }
    // The first command of a plugin is deployed like a changed one (#3063).
    let manifest = Path::new(source).join(careerbrew_setup::plugins::MANIFEST);
    let manifest = store.read_yaml(&manifest, Canon::Null, false).ok()?;
    let brought = plugins::command_files(&value::from_canon(&manifest), Path::new(source)).ok()?;
    let deploys = !owned.is_empty() || !brought.is_empty();
    let mode = if deploys {
        SourceMode::LocalAdd
    } else {
        SourceMode::Local
    };
    let mut prepared = prepare_source(ctx, store, source, allow_exec, Some((name, first)), mode)?;
    let terms = prepared.terms_after(ctx)?;
    if deploys {
        let recovery = |message| super::said(super::recovery(message), &terms, super::Said::One);
        if plugins::check_legacy_commands(name).is_err() {
            return ctx.python_error("plugin.refresh", "pluginerror", LEGACY_EDITED);
        }
        if prepared.manifest.get("extends").is_some() {
            return None;
        }
        let outputs = command_outputs()?;
        for path in &prepared.commands {
            let file = path.file_name()?.to_str()?;
            if !owned.contains(&s(file)) && !absent(&outputs.join(file)) {
                return recovery("a command already exists at the deployment path; rename it before refreshing the plugin");
            }
        }
        let Some(tool) = agentbrew_tool() else {
            return recovery(
                "agentbrew is missing; install it before refreshing this plugin's commands",
            );
        };
        let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
        let clients = super::rust28b::start::primary_agents(&vault.home)?;
        prepared.deployment = Some(Deployment { tool, clients });
    }
    // Once writes begin, neither an IO error nor a redaction error can
    // return exit 64. The console would replay the refresh in Python.
    if let Err(message) = prepared.apply_checked(ctx) {
        let failed = super::unowned::ok(
            "plugin refresh failed; check the installed copy before retrying\n".into(),
            1,
        )?;
        return Some(refresh_failure(ctx, &message, &terms, failed));
    }
    let finish = || {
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

/// A refresh that failed shows why agentbrew stopped, when it said why (#141).
fn refresh_failure(ctx: &Ctx, message: &str, terms: &[String], otherwise: Outcome) -> Outcome {
    if message == INSTALL_FAILED {
        otherwise
    } else {
        ctx.error_with_terms("plugin.refresh", "pluginerror", message, terms)
    }
}

fn moved_source(name: &str) -> String {
    format!("plugin {name}: its source folder was moved or deleted (fix: `careerbrew plugin add <its new folder>`); the installed copy is unchanged")
}

/// Plan every refresh before replacing any installed folder. Python
/// reinstalls one plugin at a time, so a refusal keeps the earlier ones.
pub(super) fn serve_refresh_multiple(ctx: &Ctx) -> Option<Outcome> {
    if !super::unowned::review_clock_ok() || !ctx.root.is_dir() {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let _guard = careerbrew_vault::lock::acquire_parent(&plugins::lock_path(&ctx.root)).ok()?;
    let mut installed = read_installed(&ctx.root, &store)?;
    let lock = Canon::Map(vec![(s("plugins"), Canon::Map(installed.entries.clone()))]);
    if installed.plugins.is_empty() {
        let terms = ctx.say_terms()?;
        // Finish a failed last removal here. Its command sync also covers
        // this refresh, and its cleanup prevents add from replaying it.
        let Some(removed) = super::rust07::finish_removal(ctx, &vault) else {
            return Some(super::rust07::removal_recovery(ctx, None, false));
        };
        let folder = ctx.root.join("agentbrew");
        if removed.is_none() && folder.join("Agentfile.yaml").exists() {
            let error = |message| ctx.python_error("plugin.refresh", "pluginerror", message);
            if let Err(failed) = write_command_sources(&lock) {
                return error(&failed.message);
            }
            let Some(tool) = agentbrew_tool() else {
                return error("command source saved, but agentbrew is missing; install agentbrew and run careerbrew plugin refresh");
            };
            if let Err(message) = run_agentbrew(&tool, &folder, &["sync", "--only", "commands"]) {
                return error(&message);
            }
        }
        let text = super::say_text("refreshed 0 plugin(s): none installed", &terms);
        return super::unowned::ok(text, 0);
    }
    if installed.plugins.len() == 1 {
        return None;
    }
    let order = plugins::refresh_order(&value::from_canon(&lock));
    let current_plugins = installed.plugins.clone();
    let mut plans = Vec::new();
    let mut settings = None;
    let mut refused = None;
    let mut names = Vec::new();
    for name in order {
        let index = installed
            .plugins
            .iter()
            .position(|plugin| plugin.name == name)?;
        let plugin = &installed.plugins[index];
        let entry = &plugin.entry;
        let mut current_tree = Vec::new();
        tree(&plugin.root, &plugin.root, true, &mut current_tree)?;
        let first = entry
            .get("first_installed_at")
            .or_else(|| entry.get("installed_at"))?
            .as_str()?;
        let allowed = entry.get("exec_allowed")?.as_bool()?;
        let source = entry.get("source")?.as_str()?;
        let mut plan = if source == "local-folder" {
            let local = entry.get("local_path")?.as_str()?;
            refused = if Path::new(local).is_dir() {
                source_refusal(&store, Path::new(local), None, &installed.plugins)
            } else {
                Some(moved_source(&name))
            };
            if refused.is_some() {
                break;
            }
            if let Err(message) = add_settings_preflight(ctx, &store, Path::new(local))? {
                return Some(super::rust05::settings_refusal(message));
            }
            let same = manifest_name(&store, Path::new(local))? == name;
            prepare_source(
                ctx,
                &store,
                local,
                allowed,
                same.then_some((name.as_str(), first)),
                SourceMode::LocalAdd,
            )?
        } else {
            let release = if let Some(tag) = entry.get("tag") {
                Some(super::plugin_git::Release {
                    tag: tag.as_str()?,
                    signer: entry.get("signer")?.as_str()?,
                })
            } else {
                None
            };
            let old = super::plugin_git::Existing {
                name: &name,
                first,
                pin: entry.get("tag_oid").and_then(Value::as_str),
            };
            match super::plugin_git::prepare_refresh(ctx, &store, source, allowed, old, release)? {
                Ok(plan) => plan,
                Err(super::plugin_git::RefreshError::Settings(message)) => {
                    return Some(super::rust05::settings_refusal(message));
                }
                Err(super::plugin_git::RefreshError::Checkout(message)) => {
                    refused = Some(message);
                    break;
                }
            }
        };
        let renamed = plan.name != name;
        // A rename onto another installed name replaces it in Python.
        if renamed && installed.plugins.iter().any(|p| p.name == plan.name) {
            return None;
        }
        plan.check_ladder_ids(&installed.plugins)?;
        plan.other_plugins = installed
            .plugins
            .iter()
            .filter(|other| other.name != plan.name)
            .cloned()
            .collect();
        if let Err(message) = plan.plan_redeployment(&vault, &current_plugins) {
            return ctx.python_error("plugin.refresh", "pluginerror", &message);
        }
        let base_defaults = if let Some(base) = plan.manifest.get("extends").and_then(Value::as_str)
        {
            installed
                .plugins
                .iter()
                .find(|known| known.name == base && known.name != name)?
                .manifest
                .get("settings_defaults")
        } else {
            None
        };
        plan.base_defaults = base_defaults.cloned();
        if plan.manifest.get("team_settings").is_none() {
            plan.settings_text = settings_after(
                ctx,
                &store,
                &plan.manifest,
                base_defaults,
                settings.as_deref(),
            )?;
            if let Some(text) = &plan.settings_text {
                settings = Some(text.clone());
            }
        }
        let command_names = plan
            .commands
            .iter()
            .map(|path| path.file_name()?.to_str())
            .collect::<Option<Vec<_>>>()?;
        if renamed {
            installed.plugins.push(Installed {
                name: plan.name.clone(),
                entry: serde_json::json!({"name": plan.name, "commands": command_names}),
                manifest: plan.manifest.clone(),
                root: plan.source.clone(),
            });
        } else {
            installed.plugins[index].entry["commands"] = serde_json::json!(command_names);
            installed.plugins[index].root = plan.source.clone();
            installed.plugins[index].manifest = plan.manifest.clone();
        }
        names.push(name);
        plans.push(plan);
    }
    let terms = super::machine_facts::terms_for(ctx, &installed.plugins)?;
    let line = format!("refreshed {} plugin(s): {}", names.len(), names.join(", "));
    let stdout = super::unowned::printable(super::say_text(&line, &terms))?;
    let mut entries = installed.entries;
    for mut plan in plans {
        plan.prior_entries = entries;
        if let Err(message) = plan.apply_checked(ctx) {
            return Some(refresh_failure(
                ctx,
                &message,
                &terms,
                super::recovery(
                    "could not finish refreshing the plugins; check the installed copies before retrying",
                ),
            ));
        }
        let Some(installed) = read_installed(&ctx.root, &store) else {
            return Some(super::recovery(
                "could not read the updated plugin lock; check the installed copies before retrying",
            ));
        };
        entries = installed.entries;
    }
    match refused {
        Some(message) => ctx.python_error("plugin.refresh", "pluginerror", &message),
        None => super::unowned::ok(stdout, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_exchange_restores_the_old_copy_if_publishing_fails() {
        let scratch = tempfile::tempdir().unwrap();
        let dest = scratch.path().join("installed");
        let stage = scratch.path().join("stage");
        std::fs::create_dir(&dest).unwrap();
        std::fs::write(dest.join("old"), "old").unwrap();
        let unsupported =
            |_: &Path, _: &Path| Err(std::io::Error::from_raw_os_error(libc::EOPNOTSUPP));
        assert!(replace_install(&stage, &dest, unsupported).is_err());
        assert!(dest.join("old").is_file());
        std::fs::create_dir(&stage).unwrap();
        std::fs::write(stage.join("new"), "new").unwrap();
        replace_install(&stage, &dest, unsupported).unwrap();
        assert!(dest.join("new").is_file());
        assert!(!dest.join("old").exists());
    }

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
            base_defaults: None,
            allow_exec: false,
            refresh_first_install: None,
            replacement: false,
            prior_entries: Vec::new(),
            other_plugins: Vec::new(),
            commands: Vec::new(),
            deployment: None,
            checkout: None,
        };
        assert!(prepared.stage_copy(&plugins, &store).is_none());
        assert!(plugins.join(".staging").is_dir());
        assert_eq!(std::fs::read_dir(&plugins).unwrap().count(), 1);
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
            "name: fixture\nversion: '1'\npolicy:\n  telemetry_sink: {kind: 'relay'}\n",
        )
        .unwrap();
        assert!(prepared.stage_copy(&plugins, &store).is_none());
        assert_eq!(std::fs::read_dir(&plugins).unwrap().count(), 2);
        assert_eq!(
            std::fs::read_to_string(installed.join(manifest)).unwrap(),
            "name: fixture\nversion: '1'\n"
        );
    }
}
