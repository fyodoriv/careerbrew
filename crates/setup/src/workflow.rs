//! Invocation-scoped Agentfile workflow inventory and owned source reads.
//!
//! Agentbrew owns deployment. This adapter only reads the current checkout's
//! declared sources; no inventory or source-body cache survives the call.

use crate::value;
use serde_json::Value;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Command,
    Skill,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Command => "command",
            Self::Skill => "skill",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub kind: Kind,
    pub path: PathBuf,
}

#[derive(Clone, Debug, Default)]
pub struct Inventory {
    pub entries: Vec<Entry>,
    pub command_sources: Vec<PathBuf>,
    pub skill_sources: Vec<PathBuf>,
    pub problems: Vec<String>,
}

fn owned(path: &Path, checkout: &Path) -> Result<PathBuf, String> {
    let owner = checkout
        .canonicalize()
        .map_err(|_| "declared workflow source is unreadable".to_owned())?;
    let selected = if path.is_absolute() {
        path.to_path_buf()
    } else {
        owner.join(path)
    };
    if !selected.starts_with(&owner) {
        return Err("declared workflow source is outside its owning checkout".into());
    }
    let real = crate::resolved(&selected);
    if !real.starts_with(&owner) {
        return Err("declared workflow source is outside its owning checkout".into());
    }
    Ok(real)
}

pub fn read(
    path: &Path,
    checkout: &Path,
    source_directory: Option<&Path>,
) -> Result<Vec<u8>, String> {
    let selected = owned(path, checkout)?;
    if let Some(directory) = source_directory {
        if !selected.starts_with(owned(directory, checkout)?) {
            return Err("requested resource is outside its selected source directory".into());
        }
    }
    std::fs::read(selected).map_err(|_| "declared workflow source is unreadable".into())
}

fn children(folder: &Path, checkout: &Path) -> Result<Vec<PathBuf>, String> {
    let real = owned(folder, checkout)?;
    let mut children = std::fs::read_dir(real)
        .map_err(|_| "declared workflow source is unreadable".to_owned())?
        .filter_map(|entry| entry.ok().map(|item| item.file_name()))
        .collect::<Vec<_>>();
    children.sort();
    Ok(children.into_iter().map(|name| folder.join(name)).collect())
}

fn insert_skill(found: &mut Vec<PathBuf>, path: PathBuf) {
    let name = path.parent().and_then(Path::file_name).unwrap_or_default();
    if !found
        .iter()
        .any(|old| old.parent().and_then(Path::file_name).unwrap_or_default() == name)
    {
        found.push(path);
    }
}

fn skill_files(folder: &Path, checkout: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    for base in [folder.to_path_buf(), folder.join("skills")] {
        if owned(&base, checkout)?.is_dir() {
            for child in children(&base, checkout)? {
                let real = owned(&child, checkout)?;
                if real.is_dir() && real.join("SKILL.md").is_file() {
                    insert_skill(&mut found, child.join("SKILL.md"));
                }
            }
        }
    }
    if found.is_empty() {
        let mut queue = VecDeque::from([(folder.to_path_buf(), 0usize)]);
        while let Some((base, depth)) = queue.pop_front() {
            if depth > 6 {
                continue;
            }
            for child in children(&base, checkout)? {
                let name = child.file_name().unwrap_or_default().to_string_lossy();
                if name.starts_with('.')
                    || matches!(name.as_ref(), "node_modules" | "__pycache__")
                    || child.is_symlink()
                {
                    continue;
                }
                let real = owned(&child, checkout)?;
                if !real.is_dir() {
                    continue;
                }
                if child.join("SKILL.md").is_file() {
                    insert_skill(&mut found, child.join("SKILL.md"));
                }
                queue.push_back((child, depth + 1));
            }
        }
    }
    Ok(found)
}

fn selected_paths(data: &Value, field: &str, default: &str) -> Result<Vec<String>, String> {
    let Some(raw) = value::get(data, field) else {
        return Ok(vec![default.to_owned()]);
    };
    let Some(items) = raw.as_array() else {
        return Err(format!("Agentfile {field} must be a list of source paths"));
    };
    if !items.iter().all(Value::is_string) {
        return Err(format!("Agentfile {field} must be a list of source paths"));
    }
    Ok(items
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect())
}

/// A linked home is valid. Resolve the parent before checking the file
/// against its owning folder. Only an absent path can be skipped.
pub(crate) fn agentfile(path: &Path) -> Result<Option<Value>, String> {
    const ERROR: &str = "unreadable Agentfile";
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(ERROR.into()),
        Ok(_) => {}
    }
    let parent = path.parent().ok_or(ERROR)?;
    let owner = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let selected = owned(path.file_name().ok_or(ERROR)?.as_ref(), owner)?;
    match selected.metadata() {
        Ok(meta) if meta.is_file() => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // A dangling link could not be canonicalized by owned().
            // Only skip it if its target also belongs to this folder.
            let target = selected.read_link().map_err(|_| ERROR)?;
            if !crate::inside(&owner.join(target), owner) {
                return Err(ERROR.into());
            }
            return Ok(None);
        }
        _ => return Err(ERROR.into()),
    }
    let text = std::fs::read_to_string(selected).map_err(|_| ERROR)?;
    value::yaml_read(&text).map(Some)
}

/// Read the one work command selected by the checkout, including its
/// default commands folder when the Agentfile omits that declaration.
pub fn work_command(repo: &Path) -> crate::Result<Option<(PathBuf, String)>> {
    let inventory = repository(repo)?;
    let mut choices = inventory.entries.into_iter().filter(|entry| {
        entry.kind == Kind::Command && entry.path.file_name().is_some_and(|n| n == "work.md")
    });
    let Some(command) = choices.next() else {
        return Ok(None);
    };
    if !inventory.problems.is_empty() || choices.next().is_some() {
        return Ok(None);
    }
    let Ok(bytes) = read(&command.path, repo, None) else {
        return Ok(None);
    };
    Ok(Some((
        command.path.canonicalize()?,
        String::from_utf8_lossy(&bytes).into_owned(),
    )))
}

/// The rows of agentbrew's commands report for the command file `source`:
/// its own rows, else the rows of a same-named command from another source
/// with the same content, which installs the same text (#46).
pub fn command_rows<'a>(commands: &'a [Value], source: &str) -> Vec<&'a Value> {
    let path_of = |row: &'a Value| row.get("sourcePath").and_then(Value::as_str);
    let own: Vec<&Value> = commands
        .iter()
        .filter(|row| path_of(row) == Some(source))
        .collect();
    let name = Path::new(source).file_name();
    if !own.is_empty() {
        return own;
    }
    let Ok(want) = std::fs::read(source) else {
        return own;
    };
    commands
        .iter()
        .filter(|row| {
            path_of(row).is_some_and(|other| {
                Path::new(other).file_name() == name
                    && std::fs::read(other).is_ok_and(|bytes| bytes == want)
            })
        })
        .collect()
}

/// Read one invocation's current inventory. Configuration and source problems
/// stay in `problems`, so the caller can fail its own resolution closed.
pub fn repository(checkout: &Path) -> crate::Result<Inventory> {
    let checkout = checkout
        .canonicalize()
        .map_err(|_| crate::SetupError::value("owning checkout is unreadable"))?;
    // Repository declarations follow is_file(). Only their selected
    // command and skill sources must belong to the checkout.
    let config_path = checkout.join("Agentfile.yaml");
    let data = if config_path.is_file() {
        match std::fs::read_to_string(&config_path)
            .ok()
            .and_then(|text| value::yaml_read(&text).ok())
        {
            Some(data @ Value::Object(_)) => data,
            Some(Value::Null) => Value::Object(Default::default()),
            _ => {
                return Ok(Inventory {
                    problems: vec!["owning Agentfile workflow declarations are unreadable".into()],
                    ..Default::default()
                })
            }
        }
    } else {
        Value::Object(Default::default())
    };
    let mut inventory = Inventory::default();
    for (kind, field, default) in [
        (Kind::Command, "commands", "./commands"),
        (Kind::Skill, "skillDirectories", "./skills"),
    ] {
        let selected = match selected_paths(&data, field, default) {
            Ok(selected) => selected,
            Err(problem) => {
                inventory.problems.push(problem);
                continue;
            }
        };
        for raw in selected {
            let expanded = crate::expand_user(
                Path::new(&raw),
                &std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_default(),
            );
            let path = if expanded.is_absolute() {
                expanded
            } else {
                checkout.join(expanded)
            };
            let result = (|| -> Result<(), String> {
                let real = owned(&path, &checkout)?;
                if !real.exists() && value::get(&data, field).is_none() {
                    return Ok(());
                }
                let files = match kind {
                    Kind::Command => {
                        inventory.command_sources.push(path.clone());
                        if real.is_file() && path.extension().is_some_and(|ext| ext == "md") {
                            vec![path.clone()]
                        } else if real.is_dir() {
                            children(&path, &checkout)?
                                .into_iter()
                                .filter(|child| {
                                    child.extension().is_some_and(|ext| ext == "md")
                                        && child.is_file()
                                })
                                .collect()
                        } else {
                            return Err(
                                "declared workflow source is missing or has the wrong kind".into(),
                            );
                        }
                    }
                    Kind::Skill => {
                        if real.is_dir() {
                            inventory.skill_sources.push(path.clone());
                            skill_files(&path, &checkout)?
                        } else {
                            return Err(
                                "declared workflow source is missing or has the wrong kind".into(),
                            );
                        }
                    }
                };
                for source in files {
                    owned(&source, &checkout)?;
                    if !inventory
                        .entries
                        .iter()
                        .any(|entry| entry.kind == kind && entry.path == source)
                    {
                        inventory.entries.push(Entry { kind, path: source });
                    }
                }
                Ok(())
            })();
            if let Err(problem) = result {
                inventory.problems.push(problem);
            }
        }
    }
    Ok(inventory)
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn repository_agentfile_selects_commands_by_file_type() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(repo.join("commands")).unwrap();
        fs::write(repo.join("commands/work.md"), "default").unwrap();
        fs::write(repo.join("work.md"), "selected").unwrap();
        let path = repo.join("Agentfile.yaml");
        let check = |body: &str| {
            assert!(super::repository(&repo).unwrap().problems.is_empty());
            assert_eq!(super::work_command(&repo).unwrap().unwrap().1, body);
        };
        fs::create_dir(&path).unwrap();
        check("default");
        fs::remove_dir(&path).unwrap();
        let external = tmp.path().join("configuration.yaml");
        symlink(&external, &path).unwrap();
        check("default");
        fs::write(&external, "null").unwrap();
        check("default");
        fs::write(&external, "commands: [./work.md]").unwrap();
        check("selected");
        // The declaration can be linked. The source must still be owned.
        fs::write(tmp.path().join("work.md"), "outside").unwrap();
        fs::write(&external, "commands: [../work.md]").unwrap();
        assert!(super::work_command(&repo).unwrap().is_none());
    }
}
