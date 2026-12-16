//! Resolve workflow declarations inside the owning checkout for each invocation.
use serde_json::Value;
use std::{
    collections::{HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
};

const OUTSIDE: &str = "declared workflow source is outside its owning checkout";
const UNREADABLE: &str = "declared workflow source is missing or unreadable";
const MISSING: &str = "declared workflow source is missing or has the wrong kind";

pub fn owned(root: &Path, path: &Path) -> Result<PathBuf, &'static str> {
    if !path.starts_with(root) {
        return Err(OUTSIDE);
    }
    let real = path.canonicalize().map_err(|_| MISSING)?;
    if !real.starts_with(root) {
        return Err(OUTSIDE);
    }
    Ok(real)
}

fn children(root: &Path, path: &Path) -> Result<Vec<PathBuf>, &'static str> {
    let mut files = Vec::new();
    for entry in fs::read_dir(owned(root, path)?).map_err(|_| UNREADABLE)? {
        files.push(path.join(entry.map_err(|_| UNREADABLE)?.file_name()));
    }
    files.sort();
    Ok(files)
}

fn skills(root: &Path, dir: &Path) -> Result<Vec<PathBuf>, &'static str> {
    let mut seen = HashSet::new();
    let mut files = Vec::new();
    let mut queue = VecDeque::from([(dir.to_owned(), 0)]);
    let mut standard = true;
    while let Some((base, depth)) = queue.pop_front() {
        if depth > 6 {
            continue;
        }
        for child in children(root, &base)? {
            let name = child.file_name().unwrap().to_string_lossy().to_string();
            if !standard
                && (name.starts_with('.')
                    || matches!(name.as_str(), "node_modules" | "__pycache__")
                    || child.is_symlink())
            {
                continue;
            }
            if !owned(root, &child)?.is_dir() {
                continue;
            }
            let skill = child.join("SKILL.md");
            if skill.is_file() && seen.insert(name) {
                files.push(skill);
            }
            if !standard {
                queue.push_back((child, depth + 1));
            }
        }
        if standard && depth == 0 && dir.join("skills").is_dir() {
            queue.push_back((dir.join("skills"), 1));
        } else if standard && files.is_empty() {
            standard = false;
            queue.push_back((dir.to_owned(), 0));
        }
    }
    Ok(files)
}

fn select(root: &Path, path: &Path, skill: bool) -> Result<Vec<PathBuf>, &'static str> {
    let real = owned(root, path)?;
    if skill && real.is_dir() {
        return skills(root, path);
    }
    let markdown = |p: &Path| p.extension().is_some_and(|ext| ext == "md") && p.is_file();
    if !skill {
        if markdown(path) {
            return Ok(vec![path.to_owned()]);
        }
        if real.is_dir() {
            return Ok(children(root, path)?
                .into_iter()
                .filter(|p| markdown(p))
                .collect());
        }
    }
    Err(MISSING)
}

pub fn inventory(root: &Path, errors: &mut Vec<String>) -> Vec<(bool, PathBuf)> {
    let mut entries = Vec::new();
    let agentfile = root.join("Agentfile.yaml");
    let data = if agentfile.is_file() {
        let parsed = owned(root, &agentfile)
            .ok()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| careerbrew_setup::value::yaml_read(&s).ok());
        let Some(data) = parsed.filter(|v| v.is_null() || v.is_object()) else {
            errors.push("owning Agentfile workflow declarations are unreadable".into());
            return entries;
        };
        data
    } else {
        Value::Null
    };
    for (skill, key, default) in [
        (false, "commands", "commands"),
        (true, "skillDirectories", "skills"),
    ] {
        let paths = match data.get(key) {
            None if !root.join(default).exists() => continue,
            None => vec![default],
            Some(Value::Array(items)) if items.iter().all(Value::is_string) => {
                items.iter().filter_map(Value::as_str).collect()
            }
            _ => {
                errors.push(format!("Agentfile {key} must be a list of source paths"));
                continue;
            }
        };
        for path in paths {
            if path.starts_with("~/") {
                errors.push(OUTSIDE.into());
                continue;
            }
            match select(root, &root.join(path), skill) {
                Err(e) => errors.push(e.into()),
                Ok(files) => {
                    for file in files {
                        if let Err(e) = owned(root, &file) {
                            errors.push(e.into());
                            break;
                        }
                        let item = (skill, file);
                        if !entries.contains(&item) {
                            entries.push(item)
                        }
                    }
                }
            }
        }
    }
    entries
}
