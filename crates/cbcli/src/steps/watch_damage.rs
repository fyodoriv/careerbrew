//! Read-only checks shared by text startup, watcher turns and status.
use crate::steps::rust14::get;
use careerbrew_vault::{canon::Canon, store::Store};
use careerbrew_web::watch_input::Record;
use std::path::Path;

pub(in crate::steps) fn stop(problem: String) -> crate::Outcome {
    crate::Outcome {
        stdout: String::new(),
        stderr: problem + "\n",
        code: 1,
        emit_event: false,
    }
}

const RESTORE: &str = "restore it from a backup";

pub(in crate::steps) fn lists(store: &Store, root: &Path) -> Option<String> {
    if let Some(file) = Record::read(store, root, "day/inbox.json") {
        let data = file.json();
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
    let data = file.yaml();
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

pub(in crate::steps) fn web(store: &Store, root: &Path) -> Option<String> {
    if let Some(file) = Record::read(store, root, "day/web-token.json") {
        if !matches!(file.json(), Some(Canon::Map(_))) {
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
    if !matches!(file.json(), Some(Canon::Map(_))) {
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

pub(in crate::steps) fn turn(ctx: &super::Ctx, store: &Store) -> Option<String> {
    let today = crate::steps::rust16::keeping_clock(|| crate::steps::rust18::py_now(ctx))?
        .date_naive()
        .to_string();
    careerbrew_web::watch_input::turn(store, &ctx.root, &today)
}
