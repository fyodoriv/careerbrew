//! Read-only checks shared by text startup, watcher turns and status.
use crate::steps::rust14::get;
use careerbrew_vault::{canon::Canon, damaged::message, json_yaml, store::Store};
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
    let file = Record::read(store, root, "day/web.json")?;
    if file
        .json()
        .and_then(crate::steps::rust28a::server_pairs)
        .is_none()
    {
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

/// After a manual turn refuses, look here only if the failed read did
/// not name a record. A successful turn may skip these files entirely.
/// The flag is true when the reader treats false values as an empty mapping.
const TURN_FILES: &[(&str, bool)] = &[
    ("settings.yaml", false),
    ("profile.yaml", true),
    ("sensitive-terms.txt", false),
    ("machine.yaml", true),
    ("work/team.yaml", true),
    ("metrics.jsonl", false),
    ("day/watch.json", true),
    ("day/cursors.json", true),
    ("day/inbox.json", true),
    ("day/signal-resets.json", true),
];

pub(in crate::steps) fn manual_files(store: &Store, ctx: &super::Ctx) -> Option<String> {
    let root = &ctx.root;
    let today = crate::steps::rust28c::wall_day(crate::steps::rust28c::wall_now(ctx)?);
    // These paths must be files even when the turn only lists them.
    for file in [
        "work/checks.yaml",
        &format!("day/work-{today}.json"),
        careerbrew_day::pm_learn::HISTORY,
        careerbrew_day::pm_learn::RESETS,
    ] {
        if root.join(file).is_dir() {
            return Some(message(
                file,
                "item 1, key record",
                "cannot read the file",
                RESTORE,
            ));
        }
    }
    TURN_FILES
        .iter()
        .find_map(|&(file, empty_ok)| file_problem(store, root, file, empty_ok))
}

/// The stop for a file that is not what its name says. A missing file and an
/// empty document are not damage.
pub(in crate::steps) fn unreadable(store: &Store, root: &Path, file: &str) -> Option<String> {
    file_problem(store, root, file, false)
}

fn file_problem(store: &Store, root: &Path, file: &str, empty_ok: bool) -> Option<String> {
    let path = root.join(file);
    let kind = std::fs::metadata(&path).ok()?;
    // A read of a pipe would not end.
    let wrong = if !kind.is_file() {
        "cannot read the file"
    } else {
        match store.read_text(&path, None, false) {
            Ok(text) => wrong_form(file, &text?, empty_ok)?,
            Err(_) => "cannot read the file",
        }
    };
    Some(message(file, "item 1, key record", wrong, RESTORE))
}

fn wrong_form(file: &str, text: &str, empty_ok: bool) -> Option<&'static str> {
    fn map<E>(value: Result<Canon, E>, empty_ok: bool) -> Option<&'static str> {
        match value {
            Ok(Canon::Null | Canon::Map(_)) => None,
            Ok(value) if empty_ok && !careerbrew_day::inbox::truthy(&value) => None,
            Ok(_) => Some("expected a mapping"),
            Err(_) => Some("cannot parse the file"),
        }
    }
    match file.rsplit('.').next()? {
        "json" => map(json_yaml::json_read(text), empty_ok),
        "yaml" => map(json_yaml::yaml_read(text), empty_ok),
        "jsonl" => text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .find_map(|line| map(json_yaml::json_read(line), false)),
        _ => None,
    }
}

/// Only the line and schema diagnostic are safe to repeat. The original
/// label may contain a private path and its advice assumes the turn stopped.
fn calendar_warning(store: &Store, root: &Path, file: &str) -> Option<String> {
    if unreadable(store, root, file).is_some() {
        return None;
    }
    let problem = std::env::var_os("HOME").and_then(|home| {
        careerbrew_day::meetings::damage::local_problem(store, root, Path::new(&home))
    });
    if let Some((place, reason)) = problem
        .as_deref()
        .and_then(|message| message.rsplit_once(" (fix: "))
        .and_then(|(diagnosis, _)| diagnosis.rsplit_once(": "))
    {
        let line = place
            .rsplit_once(", line ")
            .and_then(|(_, n)| n.parse::<usize>().ok())
            .map(|n| format!(", line {n}"))
            .unwrap_or_default();
        return Some(format!(
            "warning: {file}{line}: {reason} (fix: check the local ICS entry).\n"
        ));
    }
    Some(format!(
        "warning: {file} has an invalid calendar entry (fix: check the kind and fields).\n"
    ))
}

/// A source warning identifies the skipped input and one repair.
pub(in crate::steps) fn skipped_sources(store: &Store, root: &Path, unread: &[&str]) -> String {
    unread.iter().map(|&file| {
        let label = match file {
            "outlook" => {
                let name = careerbrew_web::watch_input::invalid_outlook(store, root).unwrap_or("calendar");
                return format!("warning: {name} has an invalid Outlook connector (fix: check the token and api fields).\n");
            }
            "day/calendars.yaml" => {
                if let Some(note) = calendar_warning(store, root, file) {
                    return note;
                }
                ""
            }
            "work/sources.yaml" | "work/connectors.yaml" => "Git work: ",
            "settings.yaml" => "notifications: ",
            "work/feed-rules.yaml" => "feed rules: ",
            _ => "",
        };
        format!("warning: {label}{file} cannot be read, so this turn skipped it (fix: {RESTORE}).\n")
    }).collect()
}

/// Whether a file that a turn warned about is still damaged.
pub(in crate::steps) fn still_damaged(store: &Store, root: &Path, file: &str) -> bool {
    let source = match file {
        "outlook" => return careerbrew_web::watch_input::invalid_outlook(store, root).is_some(),
        "work/sources.yaml" | "work/connectors.yaml" => {
            return careerbrew_web::watch_input::invalid_sources(store, root)
                .is_some_and(|(name, _)| name == file)
        }
        "settings.yaml" => return crate::steps::rust14::watch_backend(root).is_none(),
        "work/feed-rules.yaml" => return careerbrew_web::watch_input::invalid_rules(store, root),
        careerbrew_web::watch_input::LIVE_SOURCES => {
            // Keep the warning until a feed succeeds. Quiet turns must not open the file.
            let cursors = Record::read(store, root, "day/cursors.json").and_then(|r| r.json());
            return cursors
                .as_ref()
                .and_then(|v| get(v, "feed"))
                .and_then(|v| get(v, "ok"))
                != Some(&Canon::Bool(true));
        }
        "mail.yaml" => "mail",
        "day/calendars.yaml" => "calendar",
        _ => return unreadable(store, root, file).is_some(),
    };
    crate::steps::rust28c::watch_source(store, root, source)
        .is_some_and(|held| held.failure().is_some())
}

/// A turn finishes beside a damaged loop record, and says so. The file stays.
pub(in crate::steps) fn loops_warning(store: &Store, root: &Path) -> String {
    match unreadable(store, root, "day/loops.json") {
        Some(_) => format!(
            "warning: day/loops.json cannot be read, so this turn did not check the loop record (fix: {RESTORE}).\n"
        ),
        None => String::new(),
    }
}

pub(in crate::steps) fn background(
    ctx: &super::Ctx,
    vault: &careerbrew_vault::transfer::Context,
) -> Option<String> {
    let today = crate::steps::rust16::keeping_clock(|| crate::steps::rust18::py_now(ctx))?
        .date_naive()
        .to_string();
    careerbrew_web::watch_input::background_turn(vault, &today)
}

pub(in crate::steps) fn manual_turn(
    ctx: &super::Ctx,
    vault: &careerbrew_vault::transfer::Context,
) -> Option<String> {
    let today = crate::steps::rust16::keeping_clock(|| crate::steps::rust18::py_now(ctx))?
        .date_naive()
        .to_string();
    careerbrew_web::watch_input::manual_turn(vault, &today)
}

pub(in crate::steps) fn turn(
    ctx: &super::Ctx,
    vault: &careerbrew_vault::transfer::Context,
) -> Option<String> {
    let today = crate::steps::rust16::keeping_clock(|| crate::steps::rust18::py_now(ctx))?
        .date_naive()
        .to_string();
    careerbrew_web::watch_input::turn(vault, &today)
}
