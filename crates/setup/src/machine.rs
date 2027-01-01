//! Component port of machine roles, corporate readiness and evidence ownership.

use crate::value;
use crate::{context, Result, SetupError};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub use careerbrew_vault::backup::personal_dirs;
pub const JOB_HUNT_FIELDS: &[&str] = &["target_salary", "remote_preference", "want_to_learn"];
pub const PER_USER_CHECK: &str =
    "the company plugin evidence file holds no per-person values (emails, logins, home paths)";
const PERSONAL_ONLY: &[&str] = &[
    "jobs",
    "drill",
    "interview",
    "interview-patterns",
    "prep",
    "cards",
    "study",
    "library",
    "import",
    "indie",
];

pub fn work_profile(text: &str) -> String {
    text.split_inclusive('\n')
        .filter(|line| {
            let key = line.split(':').next().unwrap_or("").trim();
            !JOB_HUNT_FIELDS.contains(&key)
        })
        .collect()
}

pub fn has_job_hunt_fields(text: &str) -> bool {
    let Ok(data) = value::yaml_read(text) else {
        return true;
    };
    if data.is_null() {
        return text
            .lines()
            .any(|line| !line.trim().is_empty() && !line.trim().starts_with('#'));
    }
    data.as_object()
        .is_none_or(|map| map.keys().any(|key| JOB_HUNT_FIELDS.contains(&key.trim())))
}

pub fn info() -> Result<Value> {
    let ctx = context()?;
    let value = ctx.store().read_yaml(
        &ctx.root.join("machine.yaml"),
        careerbrew_vault::canon::Canon::Map(Vec::new()),
        true,
    )?;
    Ok(value::from_canon(&value))
}

pub fn role() -> Result<String> {
    let info = info()?;
    Ok(value::get(&info, "role")
        .and_then(Value::as_str)
        .unwrap_or("personal")
        .to_owned())
}

fn linked_path(root: &Path, path: &Path) -> SetupError {
    let relative = path.strip_prefix(root).expect("path under the data root");
    SetupError::role(format!(
        "{}: this is a link. Move it out of the data folder before switching roles",
        relative.display()
    ))
}

fn checked_folder(root: &Path, folder: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(folder) {
        Ok(meta) if meta.is_dir() => Ok(true),
        Ok(meta) if meta.is_symlink() => Err(linked_path(root, folder)),
        Ok(_) => Err(SetupError::role(format!(
            "{} is not a folder. Move the file before switching roles",
            folder
                .strip_prefix(root)
                .expect("path under the data root")
                .display()
        ))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn data_files(folder: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            data_files(&path, out)?;
        } else if kind.is_file() {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name != ".DS_Store" && !(name.starts_with('.') && name.ends_with(".lock")) {
                out.push(path);
            }
        } else {
            return Err(SetupError::role(
                "move links and special files out of personal folders before switching roles",
            ));
        }
    }
    Ok(())
}

fn profile_state() -> Result<(PathBuf, String, bool)> {
    let ctx = context()?;
    let path = ctx.root.join("profile.yaml");
    let text = ctx
        .store()
        .read_text(&path, Some(""), true)?
        .unwrap_or_default();
    let example =
        std::fs::read_to_string(std::env::current_dir()?.join("profile/examples/profile.yaml"))?;
    Ok((path, text.clone(), text.trim() == example.trim()))
}

fn clear_personal_dirs() -> Result<()> {
    let ctx = context()?;
    let examples = std::env::current_dir()?.join("profile/examples");
    let mut folders = Vec::new();
    for name in personal_dirs() {
        let folder = ctx.root.join(name);
        if !checked_folder(&ctx.root, &folder)? {
            continue;
        }
        let mut files = Vec::new();
        data_files(&folder, &mut files)?;
        for file in files {
            let example = examples.join(file.strip_prefix(&ctx.root).unwrap());
            if !example.exists()
                || std::fs::read_to_string(example)?
                    != ctx.store().read_text_nofollow(&file, true)?
            {
                return Err(SetupError::role(format!(
                    "job-hunt data found in {name}/; move it to your personal machine, then retry (a backup holds the whole data folder: move one only when this install holds no employer data)"
                )));
            }
        }
        folders.push(folder);
    }
    let outputs = personal_outputs(&ctx.root)?;
    for folder in folders {
        std::fs::remove_dir_all(folder)?;
    }
    for file in outputs {
        std::fs::remove_file(file)?;
    }
    Ok(())
}

/// Validate all output paths before either corporate switch removes anything.
pub fn personal_outputs(root: &Path) -> Result<Vec<PathBuf>> {
    use careerbrew_vault::backup::{personal_output, REPORTS_DIR};
    let out = root.join("out");
    let mut files = Vec::new();
    if !checked_folder(root, &out)? {
        return Ok(files);
    }
    let mut collect = |entry: std::fs::DirEntry| -> Result<()> {
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            return Err(linked_path(root, &entry.path()));
        }
        if !kind.is_file() {
            return Err(SetupError::role(format!(
                "{}: a job-hunt report path is not a regular file; move it and retry",
                entry
                    .path()
                    .strip_prefix(root)
                    .expect("path under the data root")
                    .display()
            )));
        }
        files.push(entry.path());
        Ok(())
    };
    for entry in std::fs::read_dir(&out)? {
        let entry = entry?;
        let name = entry.file_name();
        if name == REPORTS_DIR {
            if checked_folder(root, &entry.path())? {
                for report in std::fs::read_dir(entry.path())? {
                    collect(report?)?;
                }
            }
        } else if personal_output(&name.to_string_lossy()) {
            collect(entry)?;
        }
    }
    Ok(files)
}

pub fn job_hunt_goals(data: &Value) -> usize {
    if data.is_null() || data.as_object().is_some_and(Map::is_empty) {
        return 0;
    }
    let Some(map) = data.as_object() else {
        return 1;
    };
    let mut count = 0;
    for field in ["queue", "history"] {
        match map.get(field).filter(|value| !value.is_null()) {
            Some(Value::Array(rows)) => {
                count += rows
                    .iter()
                    .filter(|goal| {
                        !goal.is_object()
                            || matches!(
                                value::get(goal, "kind").and_then(Value::as_str),
                                Some("interview" | "job-search")
                            )
                    })
                    .count();
            }
            Some(Value::Object(rows)) => {
                count += rows.len();
            }
            Some(Value::String(text)) => {
                count += text.chars().count();
            }
            Some(value) if !value::bool_value(Some(value)) => {}
            Some(_) => {
                count += 1;
            }
            None => {}
        }
    }
    if let Some(goal) = map
        .get("upcoming")
        .filter(|goal| value::bool_value(Some(goal)))
    {
        if !goal.is_object()
            || matches!(
                value::get(goal, "kind").and_then(Value::as_str),
                Some("interview" | "job-search")
            )
        {
            count += 1;
        }
    }
    count
}

fn check_goals() -> Result<()> {
    let ctx = context()?;
    let path = ctx.root.join("goals.yaml");
    if !path.exists() {
        return Ok(());
    }
    let found =
        match ctx
            .store()
            .read_yaml(&path, careerbrew_vault::canon::Canon::Map(Vec::new()), true)
        {
            Ok(goals) => job_hunt_goals(&value::from_canon(&goals)),
            Err(_) => 1,
        };
    if found > 0 {
        return Err(SetupError::role(
            "job-hunt goals found in goals.yaml; move the file to your personal machine, then retry",
        ));
    }
    Ok(())
}

pub fn set_role(new: &str, label: &str) -> Result<Value> {
    if !matches!(new, "personal" | "corporate") {
        return Err(SetupError::value("role must be personal or corporate"));
    }
    let ctx = context()?;
    if new == "corporate" {
        let (_path, text, untouched) = profile_state()?;
        if !untouched && has_job_hunt_fields(&text) {
            return Err(SetupError::role(
                "profile.yaml has job-hunt fields or is not a YAML mapping; move them to your personal machine and delete them here, then retry",
            ));
        }
        check_goals()?;
        clear_personal_dirs()?;
        let (path, text, untouched) = profile_state()?;
        if untouched {
            ctx.store().write_text(&path, &work_profile(&text))?;
        }
    }
    let mut data = info()?;
    if !data.is_object() {
        data = json!({});
    }
    value::set(&mut data, "role", json!(new));
    let old_label = value::get(&data, "label")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    value::set(
        &mut data,
        "label",
        json!(if label.is_empty() {
            if old_label.is_empty() {
                new
            } else {
                old_label.as_str()
            }
        } else {
            label
        }),
    );
    ctx.store()
        .write_yaml(&ctx.root.join("machine.yaml"), &value::to_canon(&data))?;
    Ok(data)
}

pub fn guard_decision(command_group: &str, machine_role: &str) -> Option<String> {
    if PERSONAL_ONLY.contains(&command_group) && machine_role == "corporate" {
        Some(format!(
            "`{command_group}` is personal-only and this machine's role is corporate. Run it on your personal machine (job-hunt data never goes on employer hardware)."
        ))
    } else {
        None
    }
}

pub fn cloud_service(parts: &[String], icloud_dirs: &BTreeSet<String>) -> String {
    if parts.starts_with(&["Library".into(), "Mobile Documents".into()]) {
        return "iCloud Drive".into();
    }
    if parts.starts_with(&["Library".into(), "CloudStorage".into()]) && parts.len() > 2 {
        return parts[2].split('-').next().unwrap_or_default().into();
    }
    if let Some(first) = parts.first() {
        if matches!(
            first.as_str(),
            "Dropbox" | "Google Drive" | "OneDrive" | "Box" | "pCloud Drive" | "Sync"
        ) || first.starts_with("OneDrive")
        {
            return first.clone();
        }
        if matches!(first.as_str(), "Desktop" | "Documents") && icloud_dirs.contains(first) {
            return "iCloud Desktop & Documents".into();
        }
    }
    String::new()
}

pub fn per_user(item: &Value) -> bool {
    item.as_object().is_some_and(|map| {
        ["email", "user", "authors"]
            .iter()
            .any(|key| map.contains_key(*key))
            || map.get("path").and_then(Value::as_str).is_some_and(|path| {
                path.starts_with('~')
                    || Path::new(path).components().nth(1).is_some_and(|part| {
                        matches!(part.as_os_str().to_str(), Some("Users" | "home"))
                    })
            })
    })
}

fn evidence_documents() -> Result<Vec<(String, String, PathBuf, Value)>> {
    let ctx = context()?;
    let mut out = Vec::new();
    for plugin in crate::plugins::installed()? {
        let Some(paths) = value::get(&plugin.manifest, "provides")
            .and_then(Value::as_object)
            .and_then(|items| items.get("evidence_sources"))
        else {
            continue;
        };
        for item in value::strings(Some(paths)) {
            let path = plugin.root.join(item);
            let document = value::from_canon(&ctx.store().read_yaml(
                &path,
                careerbrew_vault::canon::Canon::Map(Vec::new()),
                true,
            )?);
            out.push((
                plugin.name.clone(),
                format!("plugin:{}", plugin.name),
                path,
                document,
            ));
        }
    }
    Ok(out)
}

pub fn per_user_values_in_plugins() -> Result<Vec<String>> {
    let mut found = Vec::new();
    for (_name, origin, path, document) in evidence_documents()? {
        let flagged = ["sources", "connectors"].into_iter().any(|key| {
            value::get(&document, key)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .any(per_user)
        });
        if flagged {
            found.push(format!(
                "{origin}:{}",
                path.file_name().unwrap().to_string_lossy()
            ));
        }
    }
    Ok(found)
}

fn current_evidence_total() -> Result<usize> {
    let ctx = context()?;
    let plugin_total = evidence_documents()?
        .iter()
        .map(|(_, _, _, document)| {
            ["sources", "connectors"]
                .into_iter()
                .map(|key| {
                    value::get(document, key)
                        .and_then(Value::as_array)
                        .map_or(0, Vec::len)
                })
                .sum::<usize>()
        })
        .sum::<usize>();
    let private_total = ["sources", "connectors"]
        .into_iter()
        .map(|key| {
            let path = ctx.root.join("work").join(format!("{key}.yaml"));
            let document = ctx.store().read_yaml(
                &path,
                careerbrew_vault::canon::Canon::Map(Vec::new()),
                true,
            )?;
            let document = value::from_canon(&document);
            Ok(value::get(&document, key)
                .and_then(Value::as_array)
                .map_or(0, Vec::len))
        })
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .sum::<usize>();
    Ok(plugin_total + private_total)
}

/// Move or preview per-person evidence without printing its values.
pub fn split_plugin_evidence(dry_run: bool) -> Result<Value> {
    let ctx = context()?;
    let mut rows = Vec::new();
    let mut mine = Map::new();
    let mut had = Map::new();
    let mut private_documents = Map::new();
    for key in ["sources", "connectors"] {
        let path = ctx.root.join("work").join(format!("{key}.yaml"));
        let document = value::from_canon(&ctx.store().read_yaml(
            &path,
            careerbrew_vault::canon::Canon::Map(Vec::new()),
            true,
        )?);
        let items = value::get(&document, key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        had.insert(key.into(), json!(items.len()));
        mine.insert(key.into(), Value::Array(items));
        private_documents.insert(key.into(), document);
    }
    let documents = evidence_documents()?;
    let total = current_evidence_total()?;
    let mut moved_total = 0;
    let mut edits = Vec::new();
    let mut reinstall = BTreeSet::new();
    for (name, origin, installed_path, _document) in documents {
        let plugin = crate::plugins::installed()?
            .into_iter()
            .find(|plugin| plugin.name == name)
            .ok_or_else(|| SetupError::plugin("plugin disappeared"))?;
        let local = value::get(&plugin.entry, "local_path")
            .and_then(Value::as_str)
            .map(PathBuf::from);
        let relative = installed_path.strip_prefix(&plugin.root).unwrap();
        let Some(folder) = local.filter(|folder| folder.is_dir()) else {
            if per_user_values_in_plugins()?.contains(&format!(
                "{origin}:{}",
                installed_path.file_name().unwrap().to_string_lossy()
            )) {
                rows.push(json!({"plugin": name, "file": relative.to_string_lossy(), "skipped": "no plugin folder on this machine to edit"}));
            }
            continue;
        };
        let target = folder.join(relative);
        let source_document = value::from_canon(&ctx.store().read_yaml(
            &target,
            careerbrew_vault::canon::Canon::Map(Vec::new()),
            true,
        )?);
        let mut moved = Map::new();
        for key in ["sources", "connectors"] {
            moved.insert(
                key.into(),
                Value::Array(
                    value::get(&source_document, key)
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter(|item| {
                            per_user(item)
                                && value::get(item, "kind").and_then(Value::as_str)
                                    != Some("command")
                        })
                        .cloned()
                        .collect(),
                ),
            );
        }
        let count = moved
            .values()
            .map(|v| v.as_array().map_or(0, Vec::len))
            .sum::<usize>();
        if count == 0 {
            continue;
        }
        let before = ["sources", "connectors"]
            .into_iter()
            .map(|key| {
                value::get(&source_document, key)
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len)
            })
            .sum::<usize>();
        moved_total += count;
        rows.push(json!({
            "plugin": name,
            "file": relative.to_string_lossy(),
            "before": before,
            "after": before - count,
            "sources": moved["sources"].as_array().unwrap().len(),
            "connectors": moved["connectors"].as_array().unwrap().len(),
        }));
        let mut updated = source_document.clone();
        for key in ["sources", "connectors"] {
            let existing = mine[key].as_array_mut().unwrap();
            for item in moved[key].as_array().unwrap() {
                if !existing.contains(item) {
                    existing.push(item.clone());
                }
            }
            if let Some(items) = value::get(&source_document, key).and_then(Value::as_array) {
                value::set(
                    &mut updated,
                    key,
                    Value::Array(
                        items
                            .iter()
                            .filter(|item| !moved[key].as_array().unwrap().contains(item))
                            .cloned()
                            .collect(),
                    ),
                );
            }
        }
        if !dry_run && !reinstall.contains(&name) {
            crate::plugins::check_reinstall_settings(&ctx, &folder)?;
        }
        edits.push((target, updated));
        reinstall.insert(name.clone());
    }
    let had_edits = !edits.is_empty();
    if !dry_run && had_edits {
        for key in ["sources", "connectors"] {
            if mine[key].as_array().unwrap().len() != had[key].as_u64().unwrap_or(0) as usize {
                let path = ctx.root.join("work").join(format!("{key}.yaml"));
                let mut document = private_documents[key].clone();
                value::set(&mut document, key, mine[key].clone());
                ctx.store().write_yaml(&path, &value::to_canon(&document))?;
            }
        }
        for (target, document) in edits {
            let header = "# Shared evidence sources only. Per-person sources and connectors live in each person's private\n# work/sources.yaml and work/connectors.yaml (`careerbrew machine split-plugin-evidence`).\n";
            std::fs::write(
                target,
                header.to_owned() + &value::yaml_write(&document).map_err(SetupError::plugin)?,
            )?;
        }
        for name in reinstall {
            let plugin = crate::plugins::installed()?
                .into_iter()
                .find(|plugin| plugin.name == name)
                .unwrap();
            crate::plugins::add(
                Path::new(
                    value::get(&plugin.entry, "local_path")
                        .and_then(Value::as_str)
                        .unwrap(),
                ),
                value::bool_value(value::get(&plugin.entry, "exec_allowed")),
            )?;
        }
    }
    let added = ["sources", "connectors"]
        .into_iter()
        .map(|key| mine[key].as_array().unwrap().len() - had[key].as_u64().unwrap_or(0) as usize)
        .sum::<usize>();
    let after = if dry_run || !had_edits {
        total - moved_total + added
    } else {
        current_evidence_total()?
    };
    let left = per_user_values_in_plugins()?;
    Ok(json!({
        "plugins": rows,
        "mine": {
            "sources": [had["sources"], mine["sources"].as_array().unwrap().len()],
            "connectors": [had["connectors"], mine["connectors"].as_array().unwrap().len()],
        },
        "total": [total, after],
        "left": left,
        "dry_run": dry_run,
    }))
}

pub fn find_repos(root: &Path, depth: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut frontier = vec![root.to_path_buf()];
    for _ in 0..=depth {
        let mut next = Vec::new();
        for folder in frontier {
            if folder.join(".git").exists() {
                out.push(folder);
                continue;
            }
            if folder.is_dir() {
                let mut children = std::fs::read_dir(folder)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.is_dir()
                            && !path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .starts_with('.')
                    })
                    .collect::<Vec<_>>();
                children.sort();
                next.extend(children);
            }
        }
        frontier = next;
    }
    out
}

/// The plugins whose own `allowed_hosts` names a PostHog host. A company
/// plugin sends usage counts to the company's log sink, never to PostHog.
pub fn posthog_host_plugins(plugins: &[crate::plugins::Installed]) -> Vec<String> {
    let posthog = |host: &str| {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        host == "posthog.com" || host.ends_with(".posthog.com")
    };
    plugins
        .iter()
        .filter(|plugin| {
            let policy = plugin.manifest.get("policy");
            let hosts = policy.and_then(|policy| policy.get("allowed_hosts"));
            value::strings(hosts).iter().any(|host| posthog(host))
        })
        .map(|plugin| plugin.name.clone())
        .collect()
}

pub fn readiness_rows(facts: &Value) -> Vec<Value> {
    let mut rows = Vec::new();
    let mut row = |ok: bool, check: String, fix: String| {
        rows.push(json!({"ok": ok, "check": check, "fix": if ok { "" } else { &fix }}));
    };
    let flag = |key: &str| value::bool_value(value::get(facts, key));
    let text = |key: &str| value::text(value::get(facts, key));
    row(
        text("role") == "corporate",
        "machine role is corporate".into(),
        "careerbrew machine set corporate --label <name>".into(),
    );
    row(
        flag("profile_exists") && !flag("job_hunt_fields"),
        "profile.yaml exists and has no job-hunt fields".into(),
        "careerbrew init, then delete job-hunt fields from profile.yaml".into(),
    );
    row(
        !matches!(text("profile_name").as_str(), "" | "Your Name")
            && !matches!(text("profile_employer").as_str(), "" | "Your Employer"),
        "profile.yaml has your real name and company (both become leak terms)".into(),
        "set name and employer with `careerbrew data set profile.yaml --name '<name>' --employer '<employer>'`".into(),
    );
    row(
        !flag("personal_data"),
        "no job-hunt folders on this machine".into(),
        "careerbrew machine set corporate (it removes untouched examples and refuses real job-hunt data)".into(),
    );
    row(
        flag("installed"),
        "a company plugin is installed".into(),
        "careerbrew plugin new <company> --connect jira,github,slack (see docs/corporate-machine.md)".into(),
    );
    row(
        flag("verified"),
        "installed plugins match their lock hashes".into(),
        "careerbrew plugin refresh".into(),
    );
    row(
        flag("real_ladder"),
        "a plugin ladder holds real criteria (not the generic copy)".into(),
        "edit ladders/*.yaml in the plugin with the company's promotion criteria (promo-research skill), then careerbrew plugin refresh".into(),
    );
    row(
        text("active_origin").starts_with("plugin:"),
        "the active ladder comes from a plugin".into(),
        "set `ladder: <org>-eng` with `careerbrew data edit settings.yaml` (plugin new does this)"
            .into(),
    );
    let levels = value::strings(value::get(facts, "active_levels"));
    let level = text("target_level");
    row(
        levels.contains(&level),
        format!("target_level '{level}' is a level of the active ladder"),
        format!("set target_level with `careerbrew data edit settings.yaml` to one of {levels:?}"),
    );
    let cloud = text("cloud");
    row(
        cloud.is_empty(),
        format!(
            "the data folder is not uploaded by a cloud service{}",
            if cloud.is_empty() {
                String::new()
            } else {
                format!(" (found: {cloud})")
            }
        ),
        "move it out of synced folders: set CAREERBREW_HOME to ~/careerbrew-data and move the folder there".into(),
    );
    row(
        value::get(facts, "synced_targets")
            .and_then(Value::as_array)
            .is_none_or(Vec::is_empty),
        "no backup target is in a cloud-synced folder".into(),
        "set backup_targets with `careerbrew data edit settings.yaml` to a local or company-managed folder".into(),
    );
    let shared = value::strings(value::get(facts, "shared"));
    row(
        shared.is_empty(),
        PER_USER_CHECK.into(),
        format!(
            "move them out of {} into your private files, as they are, with `careerbrew machine split-plugin-evidence`; a coworker gets their own with `careerbrew machine new-user`",
            shared[..shared.len().min(3)].join(", ")
        ),
    );
    row(
        value::get(facts, "terms_count").and_then(Value::as_u64).unwrap_or(0) >= 2,
        "sensitive terms list the company plus its codenames".into(),
        "add project codenames, customers, and internal hosts to the plugin's sensitive-terms.txt, then careerbrew plugin refresh".into(),
    );
    let files = value::strings(value::get(facts, "scan_files"));
    row(
        flag("scan_ok"),
        format!(
            "the careerbrew repo has no company terms ({} files scanned)",
            value::get(facts, "files_scanned")
                .and_then(Value::as_u64)
                .unwrap_or(0)
        ),
        if flag("scan_incomplete") {
            "the company terms scan did not finish. Check the Git index and working tree, then run careerbrew machine ready again".into()
        } else {
            format!(
                "move company content out of: {}; it belongs in the plugin",
                files[..files.len().min(5)].join(", ")
            )
        },
    );
    // Only a finding adds this row, so a clean plugin keeps its N/N count.
    let posthog = value::strings(value::get(facts, "posthog_plugins"));
    if text("role") == "corporate" && !posthog.is_empty() {
        row(
            false,
            "no plugin policy allows a PostHog host".into(),
            format!(
                "remove the PostHog host from policy.allowed_hosts in plugin {}, then careerbrew plugin refresh; send usage counts to the company log system with policy.telemetry_sink (docs/plugins.md)",
                posthog.join(", ")
            ),
        );
    }
    rows
}

/// Match a detector against the supplied environment and path facts.
pub fn suggest_decision(
    detect: &Value,
    variable_set: impl Fn(&str) -> bool,
    path_exists: impl Fn(&str) -> bool,
) -> Option<String> {
    let matches = value::strings(detect.get("env"))
        .iter()
        .any(|name| variable_set(name))
        || value::strings(detect.get("paths"))
            .iter()
            .any(|path| path_exists(path));
    matches.then(|| "corporate".into())
}

fn marker_path(path: &str) -> Result<PathBuf> {
    // pathlib folds separators and single dots before expanding a home.
    // Leave parent components to the filesystem so links keep their meaning.
    let folded: PathBuf = Path::new(path)
        .components()
        .filter(|part| *part != std::path::Component::CurDir)
        .collect();
    if folded.as_os_str().is_empty() {
        return Ok(PathBuf::from("."));
    }
    let unresolved = || SetupError::new("RuntimeError", "could not determine home directory");
    let path = folded.to_str().ok_or_else(unresolved)?;
    if !path.starts_with('~') {
        return Ok(folded);
    }
    // On Unix Python treats an explicit empty HOME as the filesystem root.
    // Only an absent HOME needs the current account's password database entry.
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(std::env::home_dir)
        .ok_or_else(unresolved)?;
    careerbrew_vault::keyfile::expand_user(path, &home).map_err(|_| unresolved())
}

pub fn suggest() -> Result<Option<String>> {
    let plugins = crate::plugins::installed()?;
    let mut detects = plugins
        .iter()
        .filter_map(|plugin| plugin.manifest.get("detect"));
    // Python expands all paths before it considers an environment match.
    // Propagate an unknown account so machine.show can decline the whole command.
    let mut existing = BTreeSet::new();
    for detect in detects.clone() {
        for path in value::strings(detect.get("paths")) {
            if marker_path(&path)?.exists() {
                existing.insert(path);
            }
        }
    }
    Ok(detects.find_map(|detect| {
        suggest_decision(
            detect,
            |name| std::env::var_os(name).is_some_and(|value| !value.is_empty()),
            |path| existing.contains(path),
        )
    }))
}
