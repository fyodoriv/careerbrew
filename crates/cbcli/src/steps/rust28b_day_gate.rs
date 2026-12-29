//! `day start --gate` (#54): current tools and the last work day, before the
//! other steps. Native only. Each part has a time limit, a failed part is
//! named, and the exit code stays 0, so the day still starts.
//! It never deletes, resets or switches anything: a checkout that is clean,
//! on its default branch and not ahead is fast-forwarded, and every other one
//! is only fetched and reported.

use super::super::start::{git, shown};
use super::{Ctx, Outcome, Parsed};
use crate::steps::say_text;
use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{json, Map, Value};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

/// The time limit of one part when `work_gate_seconds` is not set.
pub(crate) const SECONDS: u64 = 120;

/// The time `careerbrew --version` may take before the launcher is a problem.
const LAUNCHER_SECONDS: u64 = 5;

/// The fixes file of the local day, as the day log names it. A pin without a
/// zone counts. Returns the day with it.
pub(super) fn fixes_file(root: &Path) -> (NaiveDate, PathBuf) {
    let today = crate::steps::rust16::local_now(root)
        .and_then(|(_, date, _)| date.parse().ok())
        .unwrap_or_else(careerbrew_workday::today);
    (today, root.join(format!("out/day-gate/fixes-{today}.md")))
}

/// The seconds left of a part, or None when the limit passed.
fn left(deadline: Instant) -> Option<u64> {
    let left = deadline.saturating_duration_since(Instant::now());
    (!left.is_zero()).then(|| left.as_secs().max(1))
}

/// One checkout: (what happened, true when the owner has to look).
fn checkout(path: &Path, deadline: Instant) -> (String, bool) {
    let ask = |args: &[&str]| left(deadline).map(|seconds| git(path, args, seconds));
    let late = || ("not finished: the time limit passed".to_owned(), true);
    let Some((rc, changes)) = ask(&["status", "--porcelain", "--untracked-files=no"]) else {
        return late();
    };
    if rc != 0 {
        return ("git status failed".to_owned(), true);
    }
    let Some((rc, branch)) = ask(&["symbolic-ref", "--quiet", "--short", "HEAD"]) else {
        return late();
    };
    let branch = if rc == 0 { branch } else { String::new() };
    let Some((rc, head)) = ask(&[
        "symbolic-ref",
        "--quiet",
        "--short",
        "refs/remotes/origin/HEAD",
    ]) else {
        return late();
    };
    let default = (rc == 0).then(|| head.strip_prefix("origin/")).flatten();
    match ask(&["fetch", "--quiet", "--no-tags"]) {
        Some((0, _)) => {}
        Some(_) if left(deadline).is_some() => return ("fetch failed".to_owned(), true),
        _ => return late(),
    }
    if !changes.is_empty() {
        return ("local changes: fetched only".to_owned(), true);
    }
    if branch.is_empty() {
        return ("detached HEAD: fetched only".to_owned(), true);
    }
    // The default branch is never guessed.
    let Some(default) = default else {
        return ("default branch unknown: fetched only".to_owned(), true);
    };
    if branch != default {
        return (format!("on branch {branch}: fetched only"), true);
    }
    let Some((rc, counts)) = ask(&["rev-list", "--left-right", "--count", "HEAD...@{u}"]) else {
        return late();
    };
    let counts: Vec<Option<u64>> = counts.split_whitespace().map(|n| n.parse().ok()).collect();
    let (rc, [Some(ahead), Some(behind)]) = (rc, counts.as_slice()) else {
        return ("no upstream: fetched only".to_owned(), true);
    };
    if rc != 0 {
        return ("no upstream: fetched only".to_owned(), true);
    }
    if *ahead != 0 {
        return (format!("{ahead} local commit(s): fetched only"), true);
    }
    if *behind == 0 {
        return ("current".to_owned(), false);
    }
    // Git overwrites an ignored file without a word unless it is told not to.
    let merge = [
        "merge",
        "--ff-only",
        "--no-overwrite-ignore",
        "--quiet",
        "@{u}",
    ];
    match ask(&merge) {
        Some((0, _)) => (format!("fast-forwarded {behind} commit(s)"), false),
        Some(_) => ("fast-forward refused".to_owned(), true),
        None => late(),
    }
}

/// The git checkouts directly under `folder`, by name.
fn checkouts(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.join(".git").exists() {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

/// One command of a setting, or the launcher check. None when it succeeded. It runs in its
/// own process group, so the time limit also stops what it started.
/// A failure is how it ended and, after an exit code, its last output line.
/// That line can hold a secret: only the sync step shows it.
pub(crate) fn sync(command: &str, seconds: u64) -> Option<(String, Option<String>)> {
    let could_not = || Some(("could not run".to_owned(), None));
    let mut shell = Command::new("/bin/sh");
    shell
        .args(["-c", command])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    let Ok(mut child) = shell.spawn() else {
        return could_not();
    };
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let done = careerbrew_vault::capture::read_within(&mut child, deadline);
    if !matches!(done, Ok(Some(_))) {
        if let Ok(group) = i32::try_from(child.id()) {
            // SAFETY: killpg reads two integers; the group is the child's own.
            unsafe { libc::killpg(group, libc::SIGKILL) };
        }
    }
    match done {
        Ok(Some(done)) if done.status.success() => None,
        Ok(Some(done)) => {
            let text = if done.stderr.is_empty() {
                done.stdout
            } else {
                done.stderr
            };
            let text = String::from_utf8_lossy(&text);
            let last = text.trim_end().lines().last().unwrap_or("");
            let code = done.status.code().unwrap_or(-1);
            Some((format!("exit {code}"), Some(last.to_owned())))
        }
        Ok(None) => Some((format!("stopped at the time limit of {seconds} s"), None)),
        Err(_) => could_not(),
    }
}

/// The newest day before `today` with a handoff or a day log.
fn last_day(root: &Path, today: NaiveDate) -> std::io::Result<Option<NaiveDate>> {
    let entries = match std::fs::read_dir(root.join("day")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut last = None;
    for entry in entries {
        let name = entry?.file_name();
        let name = name.to_str().unwrap_or("");
        let stem = name
            .strip_prefix("handoff-")
            .and_then(|rest| rest.strip_suffix(".json"))
            .or_else(|| name.strip_suffix(".jsonl"));
        let day = stem.and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
        if let Some(day) = day.filter(|day| *day < today) {
            last = last.max(Some(day));
        }
    }
    Ok(last)
}

/// The items of the handoff of `day`, one line each. None: it does not read.
fn handoff(root: &Path, day: NaiveDate, hidden: bool) -> Option<Vec<String>> {
    let rel = format!("day/handoff-{day}.json");
    let stored = careerbrew_workday::read_json(root, &rel, Value::Object(Map::new())).ok()?;
    let Some(items) = stored.get("items") else {
        return Some(Vec::new());
    };
    let text = |item: &Value, key: &str| item[key].as_str().unwrap_or("").to_owned();
    Some(
        items
            .as_array()?
            .iter()
            .map(|item| {
                if hidden {
                    return format!("[{}]", text(item, "id"));
                }
                let link = text(item, "link");
                let link = if link.is_empty() {
                    link
                } else {
                    format!(" {link}")
                };
                format!(
                    "[{}] {}: {}{link}",
                    text(item, "id"),
                    text(item, "section"),
                    text(item, "text")
                )
            })
            .collect(),
    )
}

/// The agent memory files changed on `day` or later.
fn memory_since(home: &Path, day: NaiveDate, zone: chrono_tz::Tz) -> Vec<String> {
    let changed = |time: SystemTime| {
        DateTime::<Utc>::from(time)
            .with_timezone(&zone)
            .date_naive()
            >= day
    };
    let mut out = Vec::new();
    let projects = std::fs::read_dir(home.join(".claude/projects"));
    for project in projects.into_iter().flatten().flatten() {
        let files = std::fs::read_dir(project.path().join("memory"));
        for file in files.into_iter().flatten().flatten() {
            let path = file.path();
            let modified = file.metadata().and_then(|m| m.modified());
            if path.extension().is_some_and(|e| e == "md") && modified.is_ok_and(changed) {
                out.push(shown(&path.to_string_lossy()));
            }
        }
    }
    out.sort();
    out
}

pub(crate) fn gate(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let terms = ctx.say_terms()?;
    let home = PathBuf::from(std::env::var("HOME").ok()?);
    let root = ctx.root.as_path();
    let (today, file) = fixes_file(root);
    let mut problems = Vec::new();
    let settings =
        careerbrew_workday::read_yaml(root, "settings.yaml", json!({})).unwrap_or_else(|_| {
            problems.push("settings: settings.yaml does not read; no update ran".to_owned());
            json!({})
        });
    let set = |key: &str| settings[key].as_str().filter(|v| !v.trim().is_empty());
    let seconds = settings["work_gate_seconds"].as_u64().unwrap_or(SECONDS);
    let mut lines = Vec::new();

    let mut repos = Vec::new();
    if let Some(folder) = set("work_gate_root") {
        let folder = careerbrew_setup::expand_user(Path::new(folder), &home);
        let deadline = Instant::now() + Duration::from_secs(seconds);
        match checkouts(&folder) {
            Err(_) => problems.push(format!(
                "checkouts: cannot read {}",
                shown(&folder.to_string_lossy())
            )),
            Ok(paths) => {
                for path in paths {
                    let (state, look) = checkout(&path, deadline);
                    let path = shown(&path.to_string_lossy());
                    if look {
                        problems.push(format!("checkout {path}: {state}"));
                    }
                    lines.push(format!("  {path}: {state}"));
                    repos.push(json!({"path": path, "state": state}));
                }
            }
        }
    }

    let mut synced = Value::Null;
    if let Some(command) = set("work_gate_sync") {
        let failed = sync(command, seconds).map(|(how, last)| match last {
            Some(last) => format!("{how}: {last}"),
            None => how,
        });
        synced = json!({"ok": failed.is_none()});
        match failed {
            None => lines.push(format!("  sync: {}", careerbrew_web::label("ok"))),
            Some(why) => {
                lines.push(format!("  sync: failed ({why})"));
                problems.push(format!("sync: {why}"));
            }
        }
    }

    let (mut day, mut items, mut memory) = (None, Vec::new(), Vec::new());
    match last_day(root, today) {
        Err(_) => problems.push("recall: the day folder does not read".to_owned()),
        Ok(None) => lines.push("  last work day: none saved yet".to_owned()),
        Ok(Some(last)) => {
            day = Some(last.to_string());
            match handoff(root, last, crate::steps::rust16::business_hidden(ctx)) {
                Some(found) => items = found,
                None => problems.push(format!("recall: the handoff of {last} does not read")),
            }
            memory = memory_since(&home, last, careerbrew_tutor::local_zone(root));
            lines.push(format!(
                "  last work day {last}: {} handoff item(s), {} memory file(s) changed since",
                items.len(),
                memory.len()
            ));
            lines.extend(items.iter().map(|item| format!("    {item}")));
            lines.extend(memory.iter().map(|file| format!("    {file}")));
        }
    }

    // The health check only names problems: a later step fixes them.
    let mut status = Value::Null;
    if let Some(command) = set("work_gate_status") {
        let failed = sync(command, seconds);
        status = json!({"ok": failed.is_none()});
        match failed {
            None => lines.push(format!("  status: {}", careerbrew_web::label("ok"))),
            Some((how, _)) => problems.push(format!(
                "status: {how}; to see more, run the command of `careerbrew config show`"
            )),
        }
    }
    if let Some((how, _)) = sync("careerbrew --version", LAUNCHER_SECONDS) {
        problems.push(format!(
            "launcher: {how}; to see more, run `careerbrew --version`"
        ));
    }

    // One file for the day. A later run of the day replaces its text.
    let mut fixes = Value::Null;
    if !problems.is_empty() || file.exists() {
        let text: String = problems.iter().map(|p| format!("- {p}\n")).collect();
        let text = say_text(&format!("# Fixes of {today}\n\n{text}"), &terms);
        let written = file
            .parent()
            .is_some_and(|dir| std::fs::create_dir_all(dir).is_ok())
            && careerbrew_vault::transfer::Context::from_env()
                .ok()
                .filter(|vault| vault.root == *root)
                .is_some_and(|vault| {
                    vault
                        .store()
                        .write_text(&file, &format!("{text}\n"))
                        .is_ok()
                });
        if written {
            fixes = json!(shown(&file.to_string_lossy()));
            lines.push(format!(
                "  {} problem(s): {}",
                problems.len(),
                shown(&file.to_string_lossy())
            ));
        } else {
            problems.push("fixes: the file could not be written".to_owned());
        }
    }
    let stdout = if args.flag("json") {
        let body = json!({
            "checkouts": repos,
            "sync": synced,
            "status": status,
            "last_day": day,
            "handoff": items,
            "memory": memory,
            "problems": problems,
            "fixes": fixes,
        });
        // Each term is hidden in the complete text.
        format!("{}\n", say_text(&body.to_string(), &terms))
    } else {
        lines.extend(problems.iter().map(|p| format!("  problem: {p}")));
        let text = format!("day gate {today}\n{}", lines.join("\n"));
        format!("{}\n", say_text(&text, &terms))
    };
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}
