//! Read-only checks shared by text startup, watcher turns and status.
use super::rust14::get;
use careerbrew_vault::{
    canon::Canon,
    damaged::{line_of, message},
    json_yaml,
    store::Store,
};
use std::{io::Read, path::Path};

pub(super) fn stop(problem: String) -> crate::Outcome {
    crate::Outcome {
        stdout: String::new(),
        stderr: problem + "\n",
        code: 1,
        emit_event: false,
    }
}

const RESTORE: &str = "restore it from a backup";

struct Record<'a> {
    file: &'a str,
    raw: String,
    sealed: bool,
}

impl<'a> Record<'a> {
    fn read(store: &Store, root: &Path, file: &'a str) -> Option<Self> {
        let path = root.join(file);
        std::fs::symlink_metadata(&path).ok()?;
        let mut header = [0; careerbrew_vault::MAGIC.len()];
        let sealed = std::fs::File::open(&path)
            .and_then(|mut f| f.read_exact(&mut header))
            .is_ok()
            && header == careerbrew_vault::MAGIC;
        let raw = store
            .read_text(&path, None, false)
            .ok()
            .flatten()
            .unwrap_or_default();
        Some(Self { file, raw, sealed })
    }

    fn invalid(&self, path: &[&str], index: usize, key: &str, wrong: &str, fix: &str) -> String {
        let format = self.file.rsplit('.').next().unwrap_or_default();
        let line = if self.sealed {
            None
        } else {
            line_of(&self.raw, format, path)
        };
        let place = line.map_or_else(
            || format!("item {}, key {key}", index + 1),
            |n| format!("line {n}"),
        );
        message(self.file, &place, wrong, fix)
    }
}

pub(super) fn lists(store: &Store, root: &Path) -> Option<String> {
    if let Some(file) = Record::read(store, root, "day/inbox.json") {
        let data = json_yaml::json_read(&file.raw).ok();
        match data.as_ref().and_then(|value| get(value, "items")) {
            Some(Canon::List(rows)) => {
                for (i, row) in rows.iter().enumerate() {
                    for key in ["id", "status", "kind"] {
                        if key == "kind"
                            && !matches!(get(row,"status"),Some(Canon::Str(s)) if s=="open")
                        {
                            continue;
                        }
                        if !matches!(get(row, key), Some(Canon::Str(_))) {
                            return Some(file.invalid(
                                &["items", &i.to_string(), key],
                                i,
                                key,
                                &format!("{key} must be text"),
                                RESTORE,
                            ));
                        }
                    }
                }
            }
            None if matches!(data, Some(Canon::Map(_))) => {}
            _ => {
                return Some(file.invalid(&["items"], 0, "items", "items must be a list", RESTORE))
            }
        }
    }
    let file = Record::read(store, root, "work/projects.yaml")?;
    let data = json_yaml::yaml_read(&file.raw).ok();
    let projects = match data.as_ref().and_then(|data| get(data, "projects")) {
        Some(Canon::Map(rows)) => rows,
        None if matches!(data, Some(Canon::Null)) => return None,
        _ => {
            return Some(file.invalid(
                &["projects"],
                0,
                "projects",
                "projects must be a mapping",
                RESTORE,
            ))
        }
    };
    for (i, (name, project)) in projects.iter().enumerate() {
        let Canon::Str(name) = name else { continue };
        if get(project, "archived_at").is_some_and(careerbrew_day::inbox::truthy) {
            continue;
        }
        let Some(sources) = get(project, "sources") else {
            continue;
        };
        let Canon::List(rows) = sources else {
            return Some(file.invalid(
                &["projects", name, "sources"],
                i,
                "sources",
                "sources must be a list",
                RESTORE,
            ));
        };
        for (j, row) in rows.iter().enumerate() {
            if matches!(get(row, "reference"), Some(Canon::Bool(true))) {
                continue;
            }
            for key in ["ref", "kind"] {
                if !matches!(get(row,key),Some(Canon::Str(s)) if !s.is_empty()) {
                    return Some(file.invalid(
                        &["projects", name, "sources", &j.to_string(), key],
                        j,
                        key,
                        &format!("{key} must be nonempty text"),
                        RESTORE,
                    ));
                }
            }
        }
    }
    None
}

pub(super) fn web(store: &Store, root: &Path) -> Option<String> {
    if let Some(file) = Record::read(store, root, "day/web-token.json") {
        if json_yaml::json_read(&file.raw).is_err() {
            return Some(file.invalid(
                &["token"],
                0,
                "token",
                "cannot read the web token",
                "run careerbrew web rotate-token --yes",
            ));
        }
    }
    let file = Record::read(store, root, "day/web.json")?;
    if !matches!(json_yaml::json_read(&file.raw), Ok(Canon::Map(_))) {
        return Some(file.invalid(
            &[],
            0,
            "server",
            "expected a JSON object for the web server",
            RESTORE,
        ));
    }
    None
}
