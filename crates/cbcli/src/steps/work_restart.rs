//! Restart journal lock serializes watcher turns. Only the final local recheck
//! and reservation need the board lock. Never wait for Orca or GitHub there.
use super::{work_board, work_chat, work_rank, work_repair, Ctx};
use careerbrew_vault::{atomic::StoreError, lock, store::Store, transfer::Context};
use careerbrew_workday::{
    restart::*,
    task_board::{Board, Kind, Record},
};
use chrono::NaiveDate;
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, ErrorKind, Read},
    process::Command,
    time::Duration,
};

const FILE: &str = "work/restarts.jsonl";
fn history(ctx: &Ctx, store: &Store<'_>, board: &Board) -> Check<History> {
    match store.read_text_nofollow(&ctx.root.join(FILE), false) {
        Ok(text) => parse(&text, board),
        Err(StoreError::Io(e)) if e.kind() == ErrorKind::NotFound => Ok(History::new()),
        _ => Err(BAD),
    }
}

fn save(ctx: &Ctx, store: &Store<'_>, entry: &Entry) -> Check<()> {
    let row = careerbrew_setup::value::to_canon(&json!(entry));
    store
        .append_checked_jsonl(&ctx.root.join(FILE), &[row])
        .map_err(|_| BAD)?;
    Ok(())
}

fn folder(r: &Record) -> Option<String> {
    let file = work_chat::regular(&work_chat::log(&r.chat, &r.host)?)?;
    for line in BufReader::new(file.take(4 * 1024 * 1024)).lines() {
        let v: Value = serde_json::from_str(&line.ok()?).ok()?;
        let path = if r.host == "claude" && v["sessionId"] == r.chat {
            &v["cwd"]
        } else if r.host == "codex" && v["type"] == "session_meta" && v["payload"]["id"] == r.chat {
            &v["payload"]["cwd"]
        } else {
            continue;
        };
        if let Some(s) = path.as_str() {
            let p = std::path::Path::new(s);
            return (p.is_absolute() && p.is_dir()).then(|| s.to_owned());
        }
    }
    None
}

fn call(tool: &str, args: &[&str], seconds: u64) -> Option<Value> {
    let mut cmd = Command::new(tool);
    cmd.args(args)
        .env_remove("GH_HOST")
        .env_remove("GH_REPO")
        .env("GH_PROMPT_DISABLED", "1");
    let (status, text) =
        careerbrew_sources::transport::quiet_group(cmd, Duration::from_secs(seconds))?;
    if !status.success() && !args.starts_with(&["agent", "launch"]) {
        return None;
    }
    Some(serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn working(path: &str, session: Option<&str>) -> Check<bool> {
    let v = call(
        "orca",
        &[
            "agent",
            "list",
            "--worktree",
            &format!("path:{path}"),
            "--state",
            "working",
            "--json",
        ],
        5,
    )
    .ok_or(AGENTS)?;
    if v["ok"] != true || v["result"]["truncated"] != false {
        return Err(AGENTS);
    }
    let agents = v["result"]["agents"].as_array().ok_or(AGENTS)?;
    Ok(match session {
        None => !agents.is_empty(),
        Some(id) => agents
            .iter()
            .any(|a| a["orcaSessionId"] == id && a["state"] == "working"),
    })
}

fn key(r: &Record) -> &str {
    r.task.rsplit('/').next().unwrap_or_default()
}
fn enabled(ctx: &Ctx) -> Check<()> {
    let settings =
        work_rank::read_config(ctx, "settings.yaml").ok_or("Cannot read restart settings.")?;
    if settings["work_restart"] != true || settings.get("work_repair").is_some_and(|v| v != true) {
        return Err("Restarts are off.");
    }
    if !super::rust19::personal(ctx)
        || super::rust18::peek_map_yaml(&ctx.root.join("machine.yaml"))
            .is_none_or(|m| m.get("role").is_some_and(|role| role != "personal"))
    {
        return Err("A personal machine is required.");
    }
    Ok(())
}

fn check(r: &Record) -> Check<String> {
    let path = folder(r).ok_or(FOLDER)?;
    let (repo, n) = r
        .task
        .strip_prefix("issue:")
        .and_then(|s| s.split_once('#'))
        .ok_or(REMOTE)?;
    if super::work_measure_changes::origin(path.as_ref())
        .is_none_or(|name| !name.eq_ignore_ascii_case(repo))
    {
        return Err(REMOTE);
    }
    if working(&path, None)? {
        return Err(BUSY);
    }
    let v = call(
        "gh",
        &[
            "issue",
            "view",
            n,
            "--repo",
            repo,
            "--json",
            "state,labels,assignees",
        ],
        5,
    )
    .ok_or(ISSUE)?;
    issue(&v, || {
        Some(
            call("gh", &["api", "user"], 5)?["login"]
                .as_str()?
                .to_owned(),
        )
    })?;
    quota(
        &call("orca", &["account", "list", "--json"], 5).ok_or(USAGE)?,
        &r.host,
    )?;
    Ok(path)
}

fn confirm(ctx: &Ctx, store: &Store<'_>, board: &Board, entry: &mut Entry) -> Check<()> {
    let State::Launched(id) = &entry.state else {
        return Ok(());
    };
    let r = &board.records()[entry.index];
    let Some(old) = board.records()[..entry.index]
        .iter()
        .rev()
        .find(|p| p.task == r.task && p.kind == Kind::Claim)
    else {
        return Err(BAD);
    };
    if folder(old).is_some_and(|path| working(&path, Some(id)) == Ok(true)) {
        if let Some(handle) = &entry.handle {
            if work_rank::confirm(ctx, key(r), handle).is_err() {
                return Ok(());
            }
        }
        entry.state = State::Confirmed;
        save(ctx, store, entry)?;
    }
    Ok(())
}

fn attempt(
    ctx: &Ctx,
    store: &Store<'_>,
    board: &Board,
    rows: &History,
    entry: &mut Entry,
) -> Check<()> {
    let old = worker(board, entry.index)?;
    if work_board::status(old) != "gone" {
        return Err(PROCESS);
    }
    limits(board, rows, old, &entry.day)?;
    let task = key(old);
    let expected = work_rank::current_place(ctx, task);
    let path = check(old)?;
    let handle = expected.map_err(|_| PLACE)?;
    lock::with_lock(&ctx.root.join(work_board::FILE), || {
        let current = work_board::history(ctx, store).map_err(|_| BAD)?;
        let previous = current.records().get(entry.index).ok_or(NEWER)?;
        if previous.task != old.task || !work_repair::watcher_row(previous) || enabled(ctx).is_err()
        {
            return Err(NEWER);
        }
        let held = worker(&current, entry.index)?;
        if held.process != old.process
            || held.chat != old.chat
            || held.host != old.host
            || work_board::status(held) != "gone"
        {
            return Err(PROCESS);
        }
        entry.handle =
            work_rank::continue_place(ctx, task, handle.as_deref()).map_err(|_| PLACE)?;
        entry.state = State::Pending;
        save(ctx, store, entry)
    })
    .map_err(|_| BAD)??;
    let prompt = prompt(old.task.trim_start_matches("issue:"));
    let Some(reply) = call(
        "orca",
        &[
            "agent",
            "launch",
            "--agent",
            &old.host,
            "--worktree",
            &format!("path:{path}"),
            "--prompt",
            &prompt,
            "--json",
        ],
        20,
    ) else {
        return Ok(());
    };
    if reply["ok"] == true {
        let Some(id) = reply["result"]["outcome"]["sessionId"]
            .as_str()
            .filter(|s| !s.is_empty())
        else {
            return Ok(());
        };
        entry.state = State::Launched(id.into());
    } else {
        if let Some(h) = &entry.handle {
            work_rank::release(ctx, task, h).map_err(|_| BAD)?;
        }
        entry.state = State::Failed;
    }
    save(ctx, store, entry)
}

fn returns(board: &Board) -> impl Iterator<Item = (usize, &Record)> {
    board.records().iter().enumerate().filter(|(_, r)| {
        work_repair::watcher_row(r) && board.open_handover(&r.task).is_some_and(|h| h.id == r.id)
    })
}

pub(super) fn turn(ctx: &Ctx, store: &Store<'_>) -> Check<()> {
    let file = ctx.root.join(FILE);
    if enabled(ctx).is_err() || !store.encryption_enabled() || !store.sealable(&file) {
        return Ok(());
    }
    lock::try_with_lock(&ctx.root, &file, || {
        let board = work_board::history(ctx, store).map_err(|_| BAD)?;
        let mut rows = history(ctx, store, &board)?;
        for row in rows.values_mut() {
            confirm(ctx, store, &board, row)?
        }
        let day = careerbrew_teacher::today(&ctx.root).to_string();
        let mut used = false;
        for (index, _) in returns(&board) {
            let prior = rows.get(&index);
            if prior.is_some_and(|e| !matches!(e.state, State::Skip(_))) {
                continue;
            }
            let mut entry = Entry {
                index,
                day: day.clone(),
                handle: None,
                state: State::Pending,
            };
            let result = if used {
                Err(LATER)
            } else {
                attempt(ctx, store, &board, &rows, &mut entry)
            };
            match result {
                Ok(()) => used = true,
                Err(BAD) => return Err(BAD),
                Err(reason) => {
                    entry.state = State::Skip(reason.into());
                    if prior.is_none_or(|e| e.state != entry.state) {
                        save(ctx, store, &entry)?
                    }
                }
            }
        }
        Ok(())
    })
    .map_err(|_| BAD)?
    .unwrap_or(Ok(()))
}

pub(super) fn list(
    ctx: &Ctx,
    store: &Store<'_>,
    board: &Board,
    show: bool,
    json: bool,
    lines: &mut Vec<String>,
) {
    let rows = history(ctx, store, board);
    let off = enabled(ctx).err();
    for (i, r) in returns(board) {
        let status = match rows.as_ref().map(|rows| rows.get(&i).map(|e| &e.state)) {
            Err(_) => format!("not restarted. {BAD}"),
            Ok(Some(State::Launched(_) | State::Confirmed)) => "restarted".into(),
            Ok(Some(State::Pending)) => "unknown. Check Orca before releasing the place.".into(),
            Ok(Some(State::Failed)) => "not restarted. Orca refused the launch.".into(),
            Ok(other) => {
                let reason = off.unwrap_or(match other {
                    Some(State::Skip(s)) => s.as_str(),
                    _ => "Waiting for the next watcher turn.",
                });
                format!("not restarted. {reason}")
            }
        };
        let resource = if show {
            format!("{}@{}", r.task, r.number)
        } else {
            "issue:(hidden)".into()
        };
        let line = if json {
            let mut v = json!({
                "session":r.chat,"kind":"issue","at":r.at,"number":r.number,
                "host":r.host,"until":null,"restart":status
            });
            if show {
                v["resource"] = json!(resource);
            }
            v.to_string()
        } else {
            format!("  {resource}  {status}\n")
        };
        lines.push(line);
    }
}

pub(super) fn counts(
    ctx: &Ctx,
    since: Option<NaiveDate>,
    today: NaiveDate,
) -> Option<(usize, usize)> {
    let vault = Context::from_env().ok()?;
    let store = vault.store();
    let board = work_board::history(ctx, &store).ok()?;
    let mut total = 0;
    let mut done = 0;
    for row in history(ctx, &store, &board).ok()?.values() {
        if matches!(row.state, State::Launched(_) | State::Confirmed)
            && (since?..=today).contains(&row.day.parse::<NaiveDate>().ok()?)
        {
            total += 1;
            let records = board.records();
            done += usize::from(
                records[row.index + 1..]
                    .iter()
                    .any(|r| r.kind == Kind::Finished && r.task == records[row.index].task),
            );
        }
    }
    Some((total, done))
}
