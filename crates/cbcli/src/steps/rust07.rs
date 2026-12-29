//! Native CLI handlers owned by `rust-07` (see `steps/mod.rs`).
//!
//! `init` copies the example files into the data root, as Python's
//! `cli.cmd_init` does. Every check that could make Python fail, and every
//! input that could make its `privacy.redact` change the output, is read
//! before the first write; any doubt refuses (exit 64) and Python runs it.
//!
//! `machine set personal [--label <label>]` writes `machine.yaml`, as
//! Python's `machine.set_role` does for the personal role. It keeps extra
//! settings and writes them with the shared PyYAML-compatible emitter. A
//! corporate transition also runs here when it needs no job-hunt cleanup.
//!
//! `plugin refresh` also handles one local plugin through `plugin_install`.
//! An empty refresh needs no installed plugin or agent command fragment.
//! Evidence splitting counts local sources and connectors when no plugin
//! supplies evidence. Python handles shared files and any reinstall.
//!
//! `plugin add <folder> [--allow-exec]` takes the narrow path below for a
//! simple local plugin, else `plugin_install`. A missing
//! local path prints git's clone error. `plugin remove <name>` serves the
//! "not installed" error and removes plugins without a command fragment.
//! It can also purge that plugin's inbox items and JSONL records.
//! `plugin update` serves the "no signed release" error
//! (Python verifies signatures) and `settings team <name>` is served whole.
//! Their lines are redacted as `cli.say` does. Git URLs, `--signer` and
//! other plugins go to Python.
use super::{say_text, Ctx};
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_setup::redaction::MIN_TERM;
use careerbrew_vault::canon::Canon;
use std::path::{Path, PathBuf};

const INIT_RECOVERY: &str =
    "could not initialize the data files; check the data directory and local data key, then rerun init";
const MACHINE_RECOVERY: &str =
    "could not update machine.yaml; check its YAML mapping and the local data key, then retry";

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
    if !matches!(
        name,
        "plugin.remove" | "plugin.add" | "machine.split-plugin-evidence"
    ) {
        return run_command(name, args, ctx);
    }
    careerbrew_vault::write_mark::reset();
    run_command(name, args, ctx).or_else(|| {
        // The file covers previous processes. The thread mark survives
        // deleting that file when add or split continues with another plugin.
        let pending = absent(&ctx.root.join(REMOVAL)) != Some(true);
        if !pending && !careerbrew_vault::write_mark::started() {
            return None;
        }
        Some(match name {
            "plugin.add" if !pending => super::recovery(
                "check the plugin source and retry `careerbrew plugin add` with the same arguments",
            ),
            "machine.split-plugin-evidence" if !pending => super::recovery(
                "check the local evidence files and retry `careerbrew machine split-plugin-evidence`",
            ),
            _ => removal_recovery(ctx, args.text("name"), name == "plugin.remove" && args.flag("purge_data")),
        })
    })
}

fn run_command(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Git adds read plugin terms before checkout. Finish a stopped move
    // before that read, then check again under the installer lock.
    if name == "plugin.add" && !absent(&ctx.root.join(REMOVAL))? {
        let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
        let _guard =
            careerbrew_vault::lock::acquire_parent(&ctx.root.join(super::PLUGIN_LOCK)).ok()?;
        finish_removal(ctx, &vault)?;
    }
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
        .read_yaml(&root.join("machine.yaml"), Canon::Map(Vec::new()), false)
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
        Err(_) => careerbrew_vault::checkout::program(),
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
/// than two characters).
fn no_terms_in_list(text: &str) -> bool {
    careerbrew_setup::redaction::term_lines(text, MIN_TERM).is_empty()
}

/// True when `privacy.sensitive_terms` takes no term from this
/// `profile.yaml` text: name, employer and email are absent, short, not
/// text, or placeholders, and `sensitive` holds no text of two or more.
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
                    if text.chars().count() >= MIN_TERM && !PLACEHOLDERS.contains(&text.as_str()) {
                        return false;
                    }
                }
            }
            "sensitive" => match value {
                Canon::Null | Canon::Bool(false) => {}
                Canon::List(extra) => {
                    if extra.iter().any(
                        |item| matches!(item, Canon::Str(text) if text.chars().count() >= MIN_TERM),
                    ) {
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
    let root_text = super::pathlib_str(ctx.root.to_str()?);
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let failed = |message| super::said(super::recovery(message), &terms, super::Said::One);
    if !super::regular_or_missing(&ctx.root.join("machine.yaml")) {
        return failed(MACHINE_RECOVERY);
    }
    let corporate = corporate(&store, &ctx.root)?;
    let examples = examples_dir()?;
    let mut files = Vec::new();
    example_files(&examples, &examples, &mut files)?;
    files.sort();
    let mut plan: Vec<(PathBuf, String, String)> = Vec::new();
    for relative in files {
        let first = relative.components().next()?.as_os_str().to_str()?;
        if corporate && careerbrew_setup::machine::personal_dirs().any(|dir| dir == first) {
            continue;
        }
        let target = ctx.root.join(&relative);
        match std::fs::symlink_metadata(&target) {
            Ok(meta) if meta.is_file() || meta.is_dir() => continue,
            Ok(meta) if meta.file_type().is_symlink() => {
                let linked_inside = target
                    .canonicalize()
                    .ok()
                    .zip(ctx.root.canonicalize().ok())
                    .is_some_and(|(target, root)| target.starts_with(root));
                if linked_inside && target.exists() {
                    continue;
                }
                return failed(INIT_RECOVERY);
            }
            Ok(_) => return failed(INIT_RECOVERY),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return failed(INIT_RECOVERY),
        }
        if !parents_ok(&ctx.root, &target) {
            return failed(INIT_RECOVERY);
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
    if !plan.is_empty() && store.prepare_write_key().is_err() {
        return failed(INIT_RECOVERY);
    }
    let mut created = Vec::new();
    for (target, text, shown) in plan {
        let parent = target.parent()?;
        if std::fs::create_dir_all(parent).is_err() || store.write_text(&target, &text).is_err() {
            return failed(INIT_RECOVERY);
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

const PROFILE_FILE: &str = "profile.yaml";

/// `machine.set_role` keeps the machine settings and writes the role and
/// label with
/// `store.write_yaml`. The output line goes through `privacy.redact`;
/// `machine.yaml` is not one of the files that give it terms.
fn machine_set(role: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    const TERMS_RECOVERY: &str = "cannot check private terms before switching roles. Check the profile and sensitive terms files, then retry";
    let transition = if role == "corporate" {
        Some(corporate_transition(ctx)?)
    } else {
        None
    };
    let Some((terms, ties)) = ctx.scan_terms() else {
        return Some(super::recovery(TERMS_RECOVERY));
    };
    let say = if ties { super::say_union } else { say_text };
    let transition = match transition.transpose() {
        Ok(plan) => plan,
        Err(message) => {
            let mut out = super::rust14::cli_error(ctx, "machine.set", "roleerror", "");
            out.stdout = say(&format!("error: {message}"), &terms);
            return Some(out);
        }
    };
    if !matches!(role, "personal" | "corporate") || !env_is_plain() {
        return None;
    }
    let label = args.text("label").unwrap_or("");
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let path = ctx.root.join("machine.yaml");
    const UNREADABLE: &str =
        "cannot read machine.yaml. Check file permissions and the local data key, then retry";
    let refuse = |reason: &str| {
        let mut out = super::recovery(reason);
        out.stdout = say(out.stdout.trim_end_matches('\n'), &terms);
        Some(out)
    };
    let failed = || refuse(MACHINE_RECOVERY);
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if !meta.is_file() => {
            return refuse(
                "machine.yaml must be a regular file. Check for a link or directory, then retry",
            );
        }
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return refuse(UNREADABLE),
        _ => {}
    }
    let text = match store.read_text(&path, Some(""), false) {
        Ok(Some(text)) => text,
        _ => return refuse(UNREADABLE),
    };
    let text = super::saved_yaml(&text)?.replace("\r\n", "\n");
    let mut pairs = match careerbrew_vault::json_yaml::settings_for_edit(&text).ok()? {
        Canon::Map(items) => items,
        value if !super::rust24::truthy(&value) => Vec::new(),
        _ => return None,
    };
    let new_label = if label.is_empty() {
        super::rust24::get(&pairs, "label")
            .filter(|value| super::rust24::truthy(value))
            .cloned()
            .unwrap_or_else(|| Canon::Str(role.into()))
    } else {
        Canon::Str(label.into())
    };
    super::rust24::put(&mut pairs, "role", Canon::Str(role.into()));
    super::rust24::put(&mut pairs, "label", new_label);
    let Some(text) = crate::pyyaml::safe_dump(&Canon::Map(pairs)) else {
        return failed();
    };
    if let Some(plan) = transition {
        if plan.apply(&ctx.root, &store).is_none() {
            return failed();
        }
    }
    if store.write_text(&path, &text).is_err() {
        return failed();
    }
    Some(Outcome {
        stdout: say(&format!("role set: {role}"), &terms),
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

pub(super) struct CorporateTransition {
    profile: Option<String>,
    templates: Vec<(PathBuf, String)>,
    disposable: Vec<PathBuf>,
    folders: Vec<PathBuf>,
}

impl CorporateTransition {
    pub(super) fn apply(self, root: &Path, store: &careerbrew_vault::store::Store) -> Option<()> {
        // Check again before deleting anything. Remove only named files,
        // then empty folders, so a new file cannot vanish in a recursive delete.
        for (path, expected) in &self.templates {
            if store.read_text_nofollow(path, false).ok()? != *expected {
                return None;
            }
        }
        store.prepare_write_key().ok()?;
        for (path, _) in self.templates {
            std::fs::remove_file(path).ok()?;
        }
        for path in self.disposable {
            std::fs::remove_file(path).ok()?;
        }
        for path in self.folders {
            std::fs::remove_dir(path).ok()?;
        }
        if let Some(profile) = self.profile {
            store.write_text(&root.join(PROFILE_FILE), &profile).ok()?;
        }
        Some(())
    }
}

/// Only hand YAML to Python after checking every personal folder and output.
pub(super) fn corporate_transition(ctx: &Ctx) -> Option<Result<CorporateTransition, String>> {
    use careerbrew_setup::machine;

    let Some(vault) = careerbrew_vault::transfer::Context::from_env()
        .ok()
        .filter(|v| v.root == ctx.root)
    else {
        return Some(Err(
            "cannot check the personal data folder before switching roles".into(),
        ));
    };
    let store = vault.store();

    let Some(examples) = examples_dir() else {
        return Some(Err(
            "cannot check personal folders against profile/examples".into(),
        ));
    };
    let mut plan = CorporateTransition {
        profile: None,
        templates: Vec::new(),
        disposable: Vec::new(),
        folders: Vec::new(),
    };
    for name in machine::personal_dirs() {
        let folder = ctx.root.join(name);
        if absent(&folder) == Some(true) {
            continue;
        }
        if folder.is_symlink() {
            return Some(Err(format!(
                "{name}/: this is a link. Move it out of the data folder before switching roles"
            )));
        }
        let checked = std::fs::symlink_metadata(&folder)
            .ok()
            .filter(|meta| meta.is_dir())
            .and_then(|_| corporate_templates(ctx, &store, &examples, &folder, &mut plan));
        let Some(templates_only) = checked else {
            return Some(Err(format!("cannot read {name}/ as a folder. Check the path and permissions before switching roles")));
        };
        if !templates_only {
            return Some(Err(format!(
                "job-hunt data found in {name}/; move it to your personal machine, then retry (a backup holds the whole data folder: move one only when this install holds no employer data)"
            )));
        }
    }
    match machine::personal_outputs(&ctx.root) {
        Ok(outputs) => plan.disposable.extend(outputs),
        Err(error) => return Some(Err(error.message)),
    }
    let profile = ctx.root.join(PROFILE_FILE);
    if !super::regular_or_missing(&profile) {
        return None;
    }
    let text = store.read_text(&profile, Some(""), false).ok()??;
    // Python reads a file with a second byte-order mark, so it answers.
    if careerbrew_vault::json_yaml::stray_mark(&text) {
        return None;
    }
    let example = std::fs::read_to_string(examples.join(PROFILE_FILE)).ok()?;
    let untouched = text.trim() == example.trim();
    if !untouched && machine::has_job_hunt_fields(&text) {
        return Some(Err(format!(
            "profile.yaml has job-hunt fields or is not a YAML mapping ({}); move them to your personal machine and delete them here, then retry",
            machine::JOB_HUNT_FIELDS.join(", ")
        )));
    }
    let goals_path = ctx.root.join("goals.yaml");
    if !super::regular_or_missing(&goals_path) {
        return None;
    }
    let marked = store.read_text(&goals_path, None, false).ok().flatten();
    if marked.is_some_and(|text| careerbrew_vault::json_yaml::stray_mark(&text)) {
        return None;
    }
    let goals = match store.read_yaml(&goals_path, Canon::Null, false) {
        Ok(goals) => machine::job_hunt_goals(&careerbrew_setup::value::from_canon(&goals)),
        Err(_) => 1,
    };
    if goals > 0 {
        return Some(Err("job-hunt goals found in goals.yaml (interview or job-search, upcoming or past); move the file to your personal machine, then retry".into()));
    }
    plan.profile = untouched.then(|| machine::work_profile(&text));
    Some(Ok(plan))
}

fn corporate_templates(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store,
    examples: &Path,
    folder: &Path,
    plan: &mut CorporateTransition,
) -> Option<bool> {
    for entry in std::fs::read_dir(folder).ok()? {
        let entry = entry.ok()?;
        let path = entry.path();
        let kind = entry.file_type().ok()?;
        if kind.is_dir() {
            if !corporate_templates(ctx, store, examples, &path, plan)? {
                return Some(false);
            }
        } else if kind.is_file() {
            let basename = entry.file_name();
            let name = basename.to_str()?;
            if name == ".DS_Store" || (name.starts_with('.') && name.ends_with(".lock")) {
                plan.disposable.push(path);
                continue;
            }
            let example = examples.join(path.strip_prefix(&ctx.root).ok()?);
            let Ok(expected) = std::fs::read_to_string(example) else {
                return Some(false);
            };
            if store.read_text_nofollow(&path, false).ok()? != expected {
                return Some(false);
            }
            plan.templates.push((path, expected));
        } else {
            // A link is never a template. Refuse here without following it.
            return Some(false);
        }
    }
    plan.folders.push(folder.to_path_buf());
    Some(true)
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
        return refresh_installed(ctx)
            .or_else(|| super::plugin_install::serve_refresh_multiple(ctx));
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
        Err(_) => Some(careerbrew_vault::checkout::program()),
    }
}

fn pending_installs(store: &careerbrew_vault::store::Store, journal: &Path) -> Option<Vec<String>> {
    if !super::regular_or_missing(journal) {
        return None;
    }
    let text = store.read_text(journal, Some("[]"), false).ok()??;
    serde_json::from_str(&text).ok()
}

/// Move the records in the evidence files of one local plugin. Build the new
/// private and shared documents before changing either copy.
fn split_local_evidence(dry_run: bool, ctx: &Ctx) -> Option<Outcome> {
    use careerbrew_setup::{plugins, redaction, value};

    if !super::unowned::review_clock_ok()
        || !absent(&repo_root()?.join("knowledge/evidence_sources"))?
    {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let _guard = careerbrew_vault::lock::acquire_parent(&plugins::lock_path(&ctx.root)).ok()?;
    if !dry_run {
        finish_removal(ctx, &vault)?;
    }
    let state = super::plugin_install::read_installed(&ctx.root, &store)?;
    let resources = redaction::plugin_resources(&state.plugins, "evidence_sources")?;
    let terms = super::machine_facts::terms_for(ctx, &state.plugins)?;
    // Python reads and writes through a linked work folder.
    let work = ctx.root.join("work");
    if !work.is_dir() && !matches!(kind(&work)?, Kind::Absent) {
        return None;
    }
    let keys = ["sources", "connectors"];
    let mut private = Vec::new();
    for key in keys {
        let path = work.join(format!("{key}.yaml"));
        if !super::regular_or_missing(&path) {
            return None;
        }
        let doc = super::rust24::read_map(&store, &path)?;
        let rows = evidence_rows(&doc, key)?;
        private.push((path, doc, rows));
    }

    let before = [private[0].2.len(), private[1].2.len()];
    let mut total = before.iter().sum::<usize>();
    let mut count = 0;
    let mut left = Vec::new();
    let mut edits = Vec::new();
    // Python counts and checks the installed copies; it moves the source's.
    let mut copies = Vec::new();
    let mut reinstall = Vec::new();
    // One record per data root, protected by the plugin directory lock.
    let journal = work.join("split-install.json");
    let Some(mut pending) = pending_installs(&store, &journal) else {
        return Some(super::recovery("check work/split-install.json"));
    };
    let recorded = pending.len();
    pending.retain(|name| state.plugins.iter().any(|plugin| &plugin.name == name));
    let mut displaced = Vec::new();
    let mut resuming = false;
    let mut skipped = 0;
    let mut stdout = String::new();
    let verb = if dry_run { "would move" } else { "moved" };
    let header = "# Shared evidence sources only. Per-person sources and connectors live in each person's private\n# work/sources.yaml and work/connectors.yaml (`careerbrew machine split-plugin-evidence`).\n";
    for (origin, installed) in &resources {
        let plugin = state
            .plugins
            .iter()
            .find(|known| redaction::origin(known).as_ref() == Some(origin))?;
        let relative = installed.strip_prefix(&plugin.root).ok()?;
        let file = relative.to_str()?;
        let source = plugin
            .entry
            .get("local_path")
            .and_then(serde_json::Value::as_str);
        if pending.contains(&plugin.name)
            && !source.is_some_and(|dir| Path::new(dir).join(relative).is_file())
        {
            let message = format!(
                "plugin {0}: restore the source folder containing {file} before retrying. To uninstall it and clear the pending split, run `careerbrew plugin remove {0}`",
                plugin.name
            );
            return super::said(super::recovery(&message), &terms, super::Said::One);
        }
        let Some(source) = source.map(Path::new).filter(|path| path.is_dir()) else {
            let doc = super::rust24::read_map(&store, installed)?;
            let mut flagged = false;
            for key in keys {
                let rows = evidence_rows(&doc, key)?;
                total += rows.len();
                flagged |= rows.iter().any(plugins_per_user);
            }
            if flagged {
                left.push(format!("{origin}:{}", relative.file_name()?.to_str()?));
                skipped += 1;
                stdout.push_str(&skip_plugin_evidence(&plugin.name, file));
                stdout.push('\n');
            }
            continue;
        };
        if plugin.entry.get("tag").is_some()
            || plugin.entry.get("source")?.as_str()? != "local-folder"
            || plugin
                .manifest
                .get("sensitive_terms")
                .and_then(|v| v.as_str())
                == Some(file)
        {
            return None;
        }
        let source_root = source.canonicalize().ok()?;
        let path = source.join(relative);
        let metadata = std::fs::symlink_metadata(&path).ok()?;
        if path.canonicalize().ok()? != source_root.join(relative) || !metadata.is_file() {
            return None;
        }
        let original = std::fs::read(&path).ok()?;
        let copy = super::rust24::read_map(&store, installed)?;
        let mut copy_count = 0;
        let mut copy_flagged = false;
        let mut replaces_personal = false;
        let mut shared = super::rust24::read_map(&store, &path)?;
        let mut moved = [0; 2];
        let mut shared_count = 0;
        let mut flagged = false;
        for (index, key) in keys.into_iter().enumerate() {
            let mine = &mut private[index].2;
            let rows = evidence_rows(&shared, key)?;
            shared_count += rows.len();
            let mut kept = Vec::new();
            let mut extra = Vec::new();
            for row in rows {
                let Canon::Map(fields) = &row else {
                    return None;
                };
                let personal = plugins_per_user(&row);
                if personal
                    && !matches!(entry_get(fields, "kind"), Some(Canon::Str(kind)) if kind == "command")
                {
                    moved[index] += 1;
                    let normalized = value::from_canon(&row);
                    if !mine.iter().any(|old| value::from_canon(old) == normalized) {
                        extra.push(row);
                    }
                } else {
                    flagged |= personal;
                    kept.push(row);
                }
            }
            mine.extend(extra);
            let installed_rows = evidence_rows(&copy, key)?;
            copy_count += installed_rows.len();
            for row in installed_rows.iter().filter(|row| plugins_per_user(row)) {
                copy_flagged = true;
                let normalized = value::from_canon(row);
                if !kept
                    .iter()
                    .any(|entry| value::from_canon(entry) == normalized)
                {
                    replaces_personal = true;
                    displaced.push((&plugin.name, file, index, normalized));
                }
            }
            if super::rust24::get(&shared, key).is_some() {
                super::rust24::put(&mut shared, key, Canon::List(kept));
            }
        }
        let removed = moved.iter().sum::<usize>();
        count += removed;
        total += copy_count;
        copies.push((
            plugin.name.clone(),
            format!("{origin}:{}", relative.file_name()?.to_str()?),
            (copy_count, copy_flagged),
            (shared_count - removed, flagged),
            relative.to_path_buf(),
        ));
        if removed > 0 {
            stdout.push_str(&format!(
                "plugin {} {file}: {shared_count} evidence entries -> {} shared ({verb} {} source(s), {} connector(s))\n",
                plugin.name, shared_count - removed, moved[0], moved[1]
            ));
            if !dry_run {
                let content = header.to_owned() + &crate::pyyaml::safe_dump(&Canon::Map(shared))?;
                edits.push((path, metadata.permissions(), original, content));
            }
        }
        // A stop after persisting the source can leave only the installation pending.
        let resume = removed == 0 && (replaces_personal || pending.contains(&plugin.name));
        if resume {
            resuming = true;
            let action = if dry_run {
                "would reinstall"
            } else {
                "reinstalled"
            };
            stdout.push_str(&format!(
                "plugin {} {file}: {action} from the cleaned source\n",
                plugin.name
            ));
        }
        if (removed > 0 || resume) && !reinstall.contains(&plugin.name) {
            reinstall.push(plugin.name.clone());
        }
    }
    // A reinstall replaces every evidence file, including unedited siblings.
    if let Some(name) = pending.iter().find(|name| !reinstall.contains(name)) {
        let message = format!(
            "plugin {name}: check evidence_sources in careerbrew-plugin.yaml before retrying. To uninstall it and clear the pending split, run `careerbrew plugin remove {name}`"
        );
        return super::said(super::recovery(&message), &terms, super::Said::One);
    }
    for (name, file, index, row) in displaced {
        if reinstall.contains(name)
            && !private[index]
                .2
                .iter()
                .any(|old| value::from_canon(old) == row)
        {
            let message = format!(
                "plugin {name} {file} has unsaved personal entries; save them before retrying"
            );
            return super::said(super::recovery(&message), &terms, super::Said::One);
        }
    }
    let after = [private[0].2.len(), private[1].2.len()];
    let added = after.iter().sum::<usize>() - before.iter().sum::<usize>();
    // A reinstalled plugin's copy becomes its source; the others stay.
    let moving = !reinstall.is_empty();
    let mut after_total = total + added - if moving { 0 } else { count };
    if !moving {
        left.extend(
            copies
                .iter()
                .filter(|copy| copy.2 .1)
                .map(|copy| copy.1.clone()),
        );
    } else {
        let skipped_labels = std::mem::take(&mut left);
        for plugin in &state.plugins {
            let origin = redaction::origin(plugin)?;
            let mine = copies.iter().filter(|copy| copy.0 == plugin.name);
            if !reinstall.contains(&plugin.name) {
                left.extend(mine.filter(|copy| copy.2 .1).map(|copy| copy.1.clone()));
                let prefix = format!("{origin}:");
                left.extend(
                    skipped_labels
                        .iter()
                        .filter(|label| label.starts_with(&prefix))
                        .cloned(),
                );
                continue;
            }
            // The source may hold an evidence file the old copy lacks.
            let root = PathBuf::from(plugin.entry.get("local_path")?.as_str()?);
            let manifest = store
                .read_yaml(
                    &root.join(careerbrew_setup::plugins::MANIFEST),
                    Canon::Null,
                    false,
                )
                .ok()?;
            let source = careerbrew_setup::plugins::Installed {
                name: plugin.name.clone(),
                entry: plugin.entry.clone(),
                manifest: value::from_canon(&manifest),
                root,
            };
            after_total -= mine.clone().map(|copy| copy.2 .0).sum::<usize>();
            for (_, path) in
                redaction::plugin_resources(std::slice::from_ref(&source), "evidence_sources")?
            {
                let relative = path.strip_prefix(&source.root).ok()?;
                let (rows, flagged) = match mine.clone().find(|copy| copy.4 == relative) {
                    Some(copy) => copy.3,
                    None => {
                        let doc = super::rust24::read_map(&store, &path)?;
                        let mut found = (0, false);
                        for key in keys {
                            let rows = evidence_rows(&doc, key)?;
                            found.0 += rows.len();
                            found.1 |= rows.iter().any(plugins_per_user);
                        }
                        found
                    }
                };
                after_total += rows;
                if flagged {
                    left.push(format!("{origin}:{}", relative.file_name()?.to_str()?));
                }
            }
        }
    }
    let unsupported = || {
        Some(super::recovery(
        "could not finish moving evidence; check the private evidence files and the plugin copy before retrying",
    ))
    };
    if count == 0 && !resuming {
        stdout.push_str(
            "nothing to move: no plugin folder here holds per-person sources or connectors\n",
        );
    }
    stdout.push_str(&format!(
        "your work/sources.yaml: {} -> {} source(s); work/connectors.yaml: {} -> {} connector(s)\nevidence sources work collect reads: {total} -> {after_total}\n",
        before[0], after[0], before[1], after[1],
    ));
    if dry_run {
        stdout.push_str("dry run: nothing written; rerun without --dry-run to move them\n");
    } else {
        let result = if left.is_empty() { "ok  " } else { "FAIL" };
        stdout.push_str(&format!(
            "{result}  {}",
            careerbrew_setup::machine::PER_USER_CHECK
        ));
        if !left.is_empty() {
            let shown = &left[..left.len().min(3)];
            stdout.push_str(&format!("  -> still in {}", shown.join(", ")));
        }
        stdout.push('\n');
        if count > 0 {
            stdout.push_str("next: commit the change in the plugin's own repo, so a coworker's copy holds shared entries only\n");
        }
    }
    let stdout = crate::say_lines(&stdout, &terms);
    let mut updates = Vec::new();
    if dry_run {
        reinstall.clear();
    }
    let plan_names = serde_json::to_string(&reinstall).ok()?;
    for name in reinstall {
        let plugin = state.plugins.iter().find(|plugin| plugin.name == name)?;
        let source = plugin.entry.get("local_path")?.as_str()?;
        if let Err(message) =
            super::plugin_install::add_settings_preflight(ctx, &store, Path::new(source))?
        {
            return Some(super::rust05::settings_refusal(message));
        }
        let first = plugin.entry.get("first_installed_at")?.as_str()?;
        let allow_exec = plugin.entry.get("exec_allowed")?.as_bool()?;
        let others = super::plugin_install::InstalledState {
            entries: state.entries.clone(),
            plugins: state
                .plugins
                .iter()
                .filter(|p| p.name != name)
                .cloned()
                .collect(),
        };
        let mut plan = super::plugin_install::prepare_source(
            ctx,
            &store,
            source,
            allow_exec,
            Some((&name, first)),
            super::plugin_install::SourceMode::LocalAdd,
        )?
        .with_installed(ctx, &store, others)?;
        if let Err(message) = plan.plan_redeployment(&vault, &state.plugins) {
            return super::said(super::recovery(&message), &terms, super::Said::One);
        }
        updates.push(plan);
    }
    let mut writes = Vec::new();
    if !updates.is_empty() {
        for (index, (path, mut doc, rows)) in private.into_iter().enumerate() {
            if rows.len() != before[index] {
                super::rust24::put(&mut doc, keys[index], Canon::List(rows));
                writes.push((path, crate::pyyaml::safe_dump(&Canon::Map(doc))?));
            }
        }
    }
    for (path, _, before, _) in &edits {
        if !std::fs::read(path).is_ok_and(|current| current == *before) {
            return super::said(
                super::recovery(
                    "a plugin evidence file changed during the move; run the command again",
                ),
                &terms,
                super::Said::One,
            );
        }
    }
    if std::fs::create_dir_all(&work).is_err() {
        return unsupported();
    }
    if !updates.is_empty() {
        // Save the private records before removing them from the plugin.
        let apply = || -> Option<()> {
            use std::io::Write;
            store.prepare_write_key().ok()?;
            store.write_text(&journal, &plan_names).ok()?;
            for (file, text) in writes {
                store.write_text(&file, &text).ok()?;
            }
            for (path, mode, _, content) in edits {
                let mut temp = tempfile::NamedTempFile::new_in(path.parent()?).ok()?;
                temp.as_file().set_permissions(mode).ok()?;
                temp.write_all(content.as_bytes()).ok()?;
                temp.persist(path).ok()?;
            }
            for plan in updates {
                plan.apply_after_another_install(ctx, &store)?;
            }
            std::fs::remove_file(&journal).ok()?;
            Some(())
        };
        if apply().is_none() {
            return unsupported();
        }
    } else if !dry_run && recorded > pending.len() && std::fs::remove_file(&journal).is_err() {
        return Some(super::recovery("could not clear work/split-install.json"));
    }
    let status = if dry_run {
        "dry_run"
    } else if moving {
        "ok"
    } else {
        "none"
    };
    // The dry-run display projects the install, but the event counts files still on disk.
    let left_count = if dry_run {
        skipped + copies.iter().filter(|copy| copy.2 .1).count()
    } else {
        left.len()
    };
    super::unowned::emit_fields(
        &ctx.root,
        "machine.split_evidence",
        &[
            ("left", super::unowned::canon_int(left_count)),
            ("moved", super::unowned::canon_int(count)),
            ("skipped", super::unowned::canon_int(skipped)),
            ("status", Canon::Str(status.into())),
        ],
    );
    super::unowned::ok(stdout, i32::from(!dry_run && !left.is_empty()))
}

fn plugins_per_user(item: &Canon) -> bool {
    careerbrew_setup::machine::per_user(&careerbrew_setup::value::from_canon(item))
}

fn skip_plugin_evidence(plugin: &str, path: &str) -> String {
    format!(
        "skip  plugin {plugin} {path}: no plugin folder on this machine to edit (installed from a git URL, or the folder moved): run `careerbrew plugin add <its folder>` once, then rerun"
    )
}

fn evidence_rows(doc: &[(Canon, Canon)], key: &str) -> Option<Vec<Canon>> {
    match entry_get(doc, key) {
        None => Some(Vec::new()),
        Some(Canon::List(rows)) if rows.iter().all(|row| matches!(row, Canon::Map(_))) => {
            Some(rows.clone())
        }
        _ => None,
    }
}

/// Report evidence with no local checkout, or move from a compatible local copy.
fn split_plugin_evidence(dry_run: bool, ctx: &Ctx) -> Option<Outcome> {
    let failed = || {
        Some(super::rust14::cli_error(ctx, "machine.split-plugin-evidence",
        "oserror", "could not check evidence storage; check work/sources.yaml, work/connectors.yaml and the local data key"))
    };
    // Base evidence files would add to the count and the per-person check.
    if !absent(&repo_root()?.join("knowledge/evidence_sources"))? {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    // A removed plugin or a missing source may leave no local resource to route on.
    if !absent(&ctx.root.join(REMOVAL))? || !absent(&ctx.root.join("work/split-install.json"))? {
        return split_local_evidence(dry_run, ctx);
    }
    let terms = ctx.say_terms()?;
    let mut skipped = Vec::new();
    let mut flagged = Vec::new();
    let mut plugin_rows = 0;
    if ctx.plugins_present() {
        use careerbrew_setup::redaction::{installed, origin, plugin_resources};
        if !ctx.root.join("plugins").is_dir() {
            return None;
        }
        let plugins = installed()?;
        for plugin in &plugins {
            origin(plugin)?;
        }
        for (source, file) in plugin_resources(&plugins, "evidence_sources")? {
            let plugin = plugins
                .iter()
                .find(|plugin| origin(plugin).as_ref() == Some(&source))?;
            if plugin
                .entry
                .get("local_path")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|path| Path::new(path).is_dir())
            {
                return split_local_evidence(dry_run, ctx);
            }
            let doc = super::rust24::read_map(&store, &file)?;
            let mut per_user = false;
            for key in ["sources", "connectors"] {
                let rows = evidence_rows(&doc, key)?;
                plugin_rows += rows.len();
                per_user |= rows.iter().any(|row| {
                    careerbrew_setup::machine::per_user(&careerbrew_setup::value::from_canon(row))
                });
            }
            if per_user {
                let rel = file.strip_prefix(&plugin.root).ok()?.to_str()?;
                let name = file.file_name()?.to_str()?;
                flagged.push(format!("{source}:{name}"));
                skipped.push(skip_plugin_evidence(&plugin.name, rel));
            }
        }
    } else {
        no_plugins(ctx)?;
    }
    let work = ctx.root.join("work");
    if !work.is_dir() && !matches!(kind(&work)?, Kind::Absent) {
        return None;
    }
    let Some(sources) = evidence_count(&store, &work.join("sources.yaml"), "sources") else {
        return failed();
    };
    let Some(connectors) = evidence_count(&store, &work.join("connectors.yaml"), "connectors")
    else {
        return failed();
    };
    let total = sources + connectors + plugin_rows;
    let mut stdout = String::new();
    for row in &skipped {
        stdout.push_str(&say_text(row, &terms));
    }
    let mut summary = String::from(
        "nothing to move: no plugin folder here holds per-person sources or connectors\n",
    );
    summary.push_str(&format!(
        "your work/sources.yaml: {sources} -> {sources} source(s); work/connectors.yaml: {connectors} -> {connectors} connector(s)\n"
    ));
    summary.push_str(&format!(
        "evidence sources work collect reads: {total} -> {total}\n"
    ));
    if dry_run {
        summary.push_str("dry run: nothing written; rerun without --dry-run to move them\n");
    } else {
        let result = if flagged.is_empty() { "ok  " } else { "FAIL" };
        summary.push_str(&format!(
            "{result}  {}",
            careerbrew_setup::machine::PER_USER_CHECK
        ));
        if !flagged.is_empty() {
            let shown = &flagged[..flagged.len().min(3)];
            summary.push_str(&format!("  -> still in {}", shown.join(", ")));
        }
        summary.push('\n');
    }
    if std::fs::create_dir_all(&work).is_err() {
        return failed();
    }
    let status = if dry_run { "dry_run" } else { "none" };
    use super::unowned::{canon_int, emit_fields};
    emit_fields(
        &ctx.root,
        "machine.split_evidence",
        &[
            ("left", canon_int(flagged.len())),
            ("moved", canon_int(0)),
            ("skipped", canon_int(skipped.len())),
            ("status", Canon::Str(status.into())),
        ],
    );
    stdout.push_str(&crate::say_lines(&summary, &terms));
    super::unowned::ok(stdout, i32::from(!dry_run && !flagged.is_empty()))
}

/// `plugins._NAME`: `^[a-z][a-z0-9-]{1,39}$`, and not a YAML 1.1 word
/// PyYAML would read as a bool or null.
pub(super) fn plugin_name(text: &str) -> bool {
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

/// A removal that worked, or that had nothing to remove.
fn gone(removal: std::io::Result<()>) -> bool {
    removal.map_or_else(
        |error| error.kind() == std::io::ErrorKind::NotFound,
        |()| true,
    )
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

/// An absolute data root that pathlib prints unchanged, outside a
/// `.git` folder.
fn plain_root(ctx: &Ctx) -> bool {
    ctx.root.to_str().is_some_and(|text| {
        text.starts_with('/')
            && plain_path(text)
            && !text.chars().any(char::is_control)
            && !ctx.root.components().any(|part| part.as_os_str() == ".git")
    })
}

/// The vault for a local install with no agent command fragment.
fn plugin_home(ctx: &Ctx) -> Option<careerbrew_vault::transfer::Context> {
    if !env_is_plain() || !plain_root(ctx) || !ctx.root.to_str()?.is_ascii() {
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
    for (key, _) in entry {
        let Canon::Str(key) = key else {
            return None;
        };
        if seen.contains(&key.as_str()) {
            return None;
        }
        seen.push(key);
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
        Some((installed, entry)) if installed == name => {
            if entry_get(&entry, "commands")
                .is_some_and(|value| !matches!(value, Canon::List(items) if items.is_empty()))
            {
                return None;
            }
            Some(Some(entry))
        }
        _ => None,
    }
}

fn entry_get<'a>(entry: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
    entry
        .iter()
        .find(|(name, _)| matches!(name, Canon::Str(name) if name == key))
        .map(|(_, value)| value)
}

/// Refresh one installation. Check the old copy before replacing it and
/// route its local or remote source through the appropriate installer.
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
    {
        return None;
    }
    let Canon::List(owned) = entry_get(&entry, "commands")? else {
        return None;
    };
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
    let lock_path = careerbrew_setup::plugins::lock_path(&ctx.root);
    let _guard = careerbrew_vault::lock::acquire_parent(&lock_path).ok()?;
    let (current_name, current_entry) = single_plugin(&store, &ctx.root)??;
    if current_name != name || current_entry != entry {
        return Some(super::recovery(
            "the plugin lock changed while refreshing; check the installed plugin and retry",
        ));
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
    if old.get("name")?.as_str()? != name {
        return None;
    }
    super::plugin_install::serve_refresh(ctx, &store, &name, source, *allow_exec, first, owned)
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
    finish_removal(ctx, &vault)?;
    let prior = plugin_lock(&store, &ctx.root, &name)?;
    super::plugin_install::install_zone_ok(&store, &ctx.root)?;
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
    if prior.is_none() && !absent(&dest)? {
        return Some(super::recovery(
            "the existing plugin folder has no install record and was kept",
        ));
    }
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
        careerbrew_setup::plugins::migrate_legacy_commands(&name).ok()?;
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
        if !replaced || register(ctx, &store, &name, &lock).is_none() {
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

/// An editable source can outlive its registration. Recognize it even
/// during later removals, including a checkout with a deleted manifest.
fn source_folder(path: &Path) -> Option<bool> {
    Some(!absent(&path.join("careerbrew-plugin.yaml"))? || !absent(&path.join(".git"))?)
}

/// Plan file cleanup before changing anything. Never remove output
/// directories or descend into a checkout, even to inspect links.
fn output_files(path: &Path, cache: bool, files: &mut Vec<PathBuf>) -> Option<bool> {
    match kind(path)? {
        Kind::Absent => return Some(false),
        Kind::Dir => {}
        _ => return None,
    }
    if source_folder(path)? {
        return Some(true);
    }
    let mut kept = false;
    for entry in std::fs::read_dir(path).ok()? {
        let path = entry.ok()?.path();
        match kind(&path)? {
            Kind::Dir => kept |= output_files(&path, cache, files)?,
            Kind::File if !cache || path.extension().is_some_and(|ext| ext == "json") => {
                files.push(path);
            }
            Kind::File => kept = true,
            _ => return None,
        }
    }
    Some(kept)
}

const REMOVAL: &str = "plugin-removal.json";

pub(super) fn removal_recovery(ctx: &Ctx, known: Option<&str>, purge: bool) -> Outcome {
    let name = careerbrew_vault::transfer::Context::from_env()
        .ok()
        .and_then(|vault| pending_removal(ctx, &vault).flatten())
        .map(|(name, _)| name)
        .or_else(|| known.filter(|name| plugin_name(name)).map(str::to_owned));
    let flag = if purge { " --purge-data" } else { "" };
    let message = |name: &str| {
        format!(
            "could not finish removing the plugin. Check agentbrew status and the installed copy, \
             then retry `careerbrew plugin remove {name}{flag}`"
        )
    };
    match (name, ctx.say_terms()) {
        (Some(name), Some(terms)) => {
            super::recovery(&careerbrew_policy::outputs::redact(&message(&name), &terms))
        }
        _ => super::recovery(&message("<name>")),
    }
}

// Explicit replacements and removals retire the old install's split plan.
pub(super) fn register(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store,
    name: &str,
    lock: &Canon,
) -> Option<()> {
    let path = careerbrew_setup::plugins::lock_path(&ctx.root);
    let journal = ctx.root.join("work/split-install.json");
    let mut pending = pending_installs(store, &journal)?;
    let recorded = pending.len();
    pending.retain(|plugin| plugin != name);
    if pending.len() == recorded {
        return store.write_json(&path, lock).ok();
    }
    let empty = pending.is_empty();
    let remaining = Canon::List(pending.into_iter().map(Canon::Str).collect());
    store
        .write_json_pair((&journal, &remaining), (&path, lock))
        .ok()?;
    if empty {
        let _ = std::fs::remove_file(journal);
    }
    Some(())
}

fn pending_removal(
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
) -> Option<Option<(String, String)>> {
    let marker = ctx.root.join(REMOVAL);
    if absent(&marker)? {
        return Some(None);
    }
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let text = store.read_text_nofollow(&marker, false).ok()?;
    let (name, target): (String, String) = serde_json::from_str(&text).ok()?;
    let plugins = ctx.root.join("plugins");
    if !plugin_name(&name)
        || target != format!(".remove-{name}")
        || !matches!(kind(&plugins)?, Kind::Dir)
    {
        return None;
    }
    Some(Some((name, target)))
}

// One removal at a time under the registration lock. Replay each step even
// if a previous writer already moved the folder or removed the registration.
pub(super) fn finish_removal(
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
) -> Option<Option<String>> {
    let Some((name, target)) = pending_removal(ctx, vault)? else {
        return Some(None);
    };
    let store = vault.store();
    let plugins = ctx.root.join("plugins");
    let folder = plugins.join(&name);
    let moved = plugins.join(target);
    let kept = super::plugin_install::read_for_install(&ctx.root, &store, None, Some(&name))?;
    let deploy = super::plugin_install::removal_deployment(vault, &kept.plugins, "").ok()?;
    careerbrew_vault::write_mark::mark();
    if !absent(&folder)? {
        if !absent(&moved)? || !removable_tree(&folder)? {
            return None;
        }
        std::fs::rename(folder, &moved).ok()?;
    }
    let lock = Canon::Map(vec![(
        Canon::Str("plugins".into()),
        Canon::Map(kept.entries),
    )]);
    register(ctx, &store, &name, &lock)?;
    if let Some(deploy) = deploy {
        deploy.write_fragment(ctx, &lock).ok()?;
    }
    if !removable_tree(&moved)? || !gone(std::fs::remove_dir_all(moved)) {
        return None;
    }
    std::fs::remove_file(ctx.root.join(REMOVAL)).ok()?;
    Some(Some(name))
}

fn plugin_remove(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !env_is_plain() {
        return None;
    }
    let name = args.text("name")?;
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root || !plain_root(ctx) {
        return None;
    }
    let store = vault.store();
    let unreadable = || {
        Some(super::recovery(
            "could not read evidence to purge; repair the inbox or evidence file before removing the plugin",
        ))
    };
    let purge_data = args.flag("purge_data");
    let Ok(_guard) = careerbrew_setup::plugins::removal_locks(&ctx.root, purge_data) else {
        return unreadable();
    };
    // A retry can request a purge that the original removal did not perform.
    let retry_purge =
        purge_data && pending_removal(ctx, &vault)?.is_some_and(|(pending, _)| pending == name);
    if !retry_purge && finish_removal(ctx, &vault)?.as_deref() == Some(name) {
        return super::unowned::ok("Finished removing the plugin.\n".into(), 0);
    }
    // Python can remove an installed plugin whose manifest is damaged.
    let super::plugin_install::InstalledState {
        plugins: mut installed,
        ..
    } = super::plugin_install::read_for_install(
        &ctx.root,
        &store,
        None,
        retry_purge.then_some(name),
    )?;
    if !retry_purge && !installed.iter().any(|p| p.name == name) {
        let message = format!("plugin {name} is not installed (see `careerbrew plugin list`)");
        return plugin_error(ctx, "plugin.remove", "pluginerror", &installed, &message);
    }
    let dependents = installed
        .iter()
        .filter(|plugin| plugin.manifest["extends"].as_str() == Some(name))
        .map(|plugin| careerbrew_policy::approvals::py_repr(&plugin.name))
        .collect::<Vec<_>>();
    if !dependents.is_empty() {
        let message = format!(
            "plugin {name} is extended by [{}]; remove those first",
            dependents.join(", ")
        );
        return plugin_error(ctx, "plugin.remove", "pluginerror", &installed, &message);
    }
    if let Err(message) = super::plugin_install::removal_deployment(&vault, &installed, name) {
        return plugin_error(ctx, "plugin.remove", "pluginerror", &installed, message);
    }
    installed.retain(|plugin| plugin.name != name);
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
    let unsafe_output = || {
        super::unowned::ok(
            "Removal could not finish safely in out or cache, so the plugin was kept.\n".into(),
            1,
        )
    };
    let mut files = Vec::new();
    let mut kept_outputs = false;
    for derived in ["out", "cache"] {
        let Some(kept) = output_files(&ctx.root.join(derived), derived == "cache", &mut files)
        else {
            return unsafe_output();
        };
        kept_outputs |= kept;
    }
    let strategy = ctx.root.join("jobs/strategy.json");
    if matches!(kind(&strategy)?, Kind::Dir) {
        return None;
    }
    let failed = || Some(removal_recovery(ctx, Some(name), purge_data));
    let origin = format!("plugin:{name}");
    let inbox = ctx.root.join("day/inbox.json");
    if purge_data
        && (!matches!(kind(&ctx.root.join("day"))?, Kind::Dir | Kind::Absent)
            || !super::regular_or_missing(&inbox))
    {
        return failed();
    }
    let mut guards = Vec::new();
    let mut removed_rows = 0;
    let mut inbox_edit = None;
    let mut record_edits = Vec::new();
    if purge_data {
        let Some((new_inbox, dropped)) = purge_inbox(&store, &inbox, &origin) else {
            return unreadable();
        };
        if dropped > 0 {
            inbox_edit = Some(new_inbox);
            removed_rows += dropped;
        }
        let mut paths = Vec::new();
        if purge_paths(&ctx.root, &ctx.root, &mut paths).is_none() {
            return unreadable();
        }
        paths.sort();
        for path in paths {
            // The folder lock precedes each legacy sibling, even when
            // several records in this purge share the folder.
            let Ok(locks) = careerbrew_vault::lock::hold_rows(&path) else {
                return unreadable();
            };
            guards.extend(locks);
            let Some((kept, removed)) = purge_rows(store.read_jsonl(&path, false).ok(), &origin)
            else {
                return unreadable();
            };
            if removed > 0 {
                record_edits.push((path, kept));
                removed_rows += removed;
            }
        }
    }
    let mut summary = format!("removed plugin {name}; purged {removed_rows} record(s)");
    if kept_outputs {
        summary.push_str(
            "\nSome files or folders in out or cache were kept. Review them before sharing.",
        );
    }
    let Some(line) = said(ctx, &installed, &summary) else {
        return failed();
    };
    let target = format!(".remove-{name}");
    if (!retry_purge && !absent(&plugins.join(&target))?) || store.prepare_write_key().is_err() {
        return failed();
    }
    if !retry_purge {
        match careerbrew_setup::plugins::migrate_legacy_commands(name) {
            Ok(()) => {}
            // Python prints a failed check of the archive as it is.
            Err(error)
                if error
                    .message
                    .starts_with("legacy command archive verification failed") =>
            {
                return Some(super::recovery(&error.message));
            }
            Err(_) => return failed(),
        }
    }
    // Finish the requested purge before recording an uninstall that add
    // or split can complete without the original purge flag (#3073).
    if let Some(inbox_edit) = inbox_edit {
        if store.write_json(&inbox, &inbox_edit).is_err() {
            return failed();
        }
    }
    for (path, rows) in record_edits {
        if store.write_jsonl(&path, &rows).is_err() {
            return failed();
        }
    }
    // A file that stays stops the removal: it must not be reported as gone.
    for file in files {
        if !gone(std::fs::remove_file(file)) {
            return unsafe_output();
        }
    }
    if !gone(std::fs::remove_file(&strategy)) {
        return failed();
    }
    let record = serde_json::to_string(&(name, target)).ok()?;
    if (!retry_purge && store.write_text(&ctx.root.join(REMOVAL), &record).is_err())
        || finish_removal(ctx, &vault).is_none()
    {
        return failed();
    }
    plugin_event(
        &ctx.root,
        "plugin.remove",
        &[("purged", &removed_rows.to_string())],
    );
    Some(Outcome {
        stdout: line,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

fn purge_paths(root: &Path, dir: &Path, paths: &mut Vec<PathBuf>) -> Option<()> {
    for entry in std::fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let path = entry.path();
        // learn/<project>/inputs holds documents with their original extensions.
        if entry.file_name() == "inputs" && dir.parent() == Some(root.join("learn").as_path()) {
            continue;
        }
        // Even taking a JSONL lock would change an installed tree hash.
        if (dir == root
            && ["plugins", "out", "cache"]
                .iter()
                .any(|name| entry.file_name() == *name))
            || entry.file_name() == "logs"
        {
            continue;
        }
        let kind = entry.file_type().ok()?;
        if kind.is_dir() {
            purge_paths(root, &path, paths)?;
        }
        if path
            .extension()
            .is_some_and(|extension| extension == "jsonl")
        {
            if !kind.is_file() {
                return None;
            }
            paths.push(path);
        }
    }
    Some(())
}

fn purge_rows(rows: Option<Vec<Canon>>, origin: &str) -> Option<(Vec<Canon>, usize)> {
    let rows = rows?;
    let mut kept = Vec::new();
    let mut removed = 0;
    for row in rows {
        let Canon::Map(fields) = &row else {
            return None;
        };
        if matches!(entry_get(fields, "origin"), Some(Canon::Str(value)) if value == origin) {
            removed += 1;
        } else {
            kept.push(row);
        }
    }
    Some((kept, removed))
}

fn purge_inbox(
    store: &careerbrew_vault::store::Store,
    inbox: &Path,
    origin: &str,
) -> Option<(Canon, usize)> {
    let rows = match store.read_json(inbox, Canon::Null, false).ok()? {
        Canon::Null => Vec::new(),
        Canon::Map(fields) => match entry_get(&fields, "items") {
            None => Vec::new(),
            Some(Canon::List(items)) => items.clone(),
            _ => return None,
        },
        _ => return None,
    };
    let (kept, removed) = purge_rows(Some(rows), origin)?;
    Some((
        Canon::Map(vec![(Canon::Str("items".into()), Canon::List(kept))]),
        removed,
    ))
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
    // A file is not a folder to Python, so git reads it. `git clone foo`
    // also takes `foo.git` or `foo.bundle`: those stay with Python.
    if Path::new(source).is_dir() {
        return None;
    }
    let stem = source.trim_end_matches('/');
    for path in [format!("{stem}.git"), format!("{stem}.bundle")] {
        if !absent(Path::new(&path))? {
            return None;
        }
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let installed = checked_plugins(ctx, &vault)?;
    let terms = super::machine_facts::terms_for(ctx, &installed)?;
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
    let detail =
        careerbrew_policy::outputs::cut(careerbrew_policy::text::strip(&stderr), 200, &terms);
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
    let store = vault.store();
    if let Err(message) = careerbrew_vault::settings::rewrite_preflight(&ctx.root, &store)? {
        return Some(super::rust05::settings_refusal(message));
    }
    let settings = ctx.root.join("settings.yaml");
    if let Some(broken) = super::rust05::broken_plugin(ctx, "settings", &vault) {
        return Some(broken);
    }
    let installed = checked_plugins(ctx, &vault)?;
    let team = Canon::Str(name.into());
    let prepare = || match layers(&vault, Some(&team), true) {
        Err(LayerError::Unsupported) => None,
        Err(LayerError::NoUniqueTeam) => Some(Err(())),
        Ok(_) => {
            let mut fields = super::rust05::editable_settings(&ctx.root, &store)?;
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
