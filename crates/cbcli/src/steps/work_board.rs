//! US-107. The board belongs to one encrypted data root.
use super::{rust10::work::numbered_resource, rust28a::started_at, work_chat, Ctx};
use crate::{args::Parsed, Outcome};
use careerbrew_vault::{
    atomic::StoreError, canon::Canon, clock, lock, store::Store, transfer::Context,
};
use careerbrew_workday::task_board::{Board, Kind, Process, Record, Take};
use chrono::Utc;
use serde_json::{json, Value};
use std::{fs, io::ErrorKind, path::Path, process::Command};

const FILE: &str = "work/board.jsonl";
const DAMAGED: &str = "Check the damaged or unreadable work/board.jsonl before retrying.";
type Result<T> = std::result::Result<T, String>;
type Reply = Result<(String, i32)>;

fn error(err: StoreError) -> String {
    if matches!(&err,StoreError::Io(e) if matches!(e.kind(),ErrorKind::PermissionDenied|ErrorKind::ReadOnlyFilesystem))
    {
        return work_chat::save_error("save the board", err);
    }
    DAMAGED.into()
}
fn caller() -> Result<String> {
    careerbrew_sessions::app::calling()
        .pop()
        .ok_or_else(|| "Run this command in a known worker chat.".into())
}
fn parent(pid: i32) -> Option<(i32, String)> {
    let output = Command::new("/bin/ps")
        .args(["-p", &pid.to_string(), "-o", "ppid=", "-o", "comm="])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = std::str::from_utf8(&output.stdout).ok()?.trim();
    let (ppid, name) = text.split_once(char::is_whitespace)?;
    Some((
        ppid.parse().ok()?,
        Path::new(name.trim()).file_name()?.to_str()?.into(),
    ))
}
fn process() -> Option<Process> {
    // SAFETY: getppid has no preconditions.
    let mut pid = unsafe { libc::getppid() };
    for _ in 0..64 {
        if pid <= 1 {
            return None;
        }
        let (ppid, name) = parent(pid)?;
        if matches!(name.as_str(), "codex" | "claude") {
            return Some(Process {
                pid,
                started_at: started_at(pid.into())?,
            });
        }
        pid = ppid;
    }
    None
}
fn status(r: &Record) -> &'static str {
    let Some(p) = &r.process else {
        return "unknown";
    };
    if let Some(start) = started_at(p.pid.into()) {
        return if start == p.started_at {
            "alive"
        } else {
            "gone"
        };
    }
    // SAFETY: signal zero only checks for a positive, validated pid.
    if unsafe { libc::kill(p.pid, 0) } != 0
        && std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
    {
        "gone"
    } else {
        "unknown"
    }
}
fn task(name: &str) -> Result<String> {
    name.strip_prefix("issue:")
        .filter(|_| name.len() <= 200)
        .and_then(|s| numbered_resource("issue", s))
        .ok_or_else(|| "Use issue:owner/repo#N.".into())
}
fn read(store: &Store<'_>, path: &Path) -> Result<Board> {
    let mut b = Board::default();
    let text = match store.read_text_nofollow(path, false) {
        Ok(s) => s,
        Err(StoreError::Io(e)) if e.kind() == ErrorKind::NotFound => return Ok(b),
        Err(e) => return Err(error(e)),
    };
    if !text.ends_with('\n') {
        return Err(DAMAGED.into());
    }
    for line in text.lines() {
        let r: Record = serde_json::from_str(line).map_err(|_| DAMAGED)?;
        if task(&r.task).as_ref() != Ok(&r.task)
            || !matches!(r.host.as_str(), "claude" | "codex")
            || !careerbrew_sessions::sessions::check_id(&r.chat).is_ok_and(|id| id == r.chat)
            || chrono::DateTime::parse_from_rfc3339(&r.at).is_err()
            || r.process
                .as_ref()
                .is_some_and(|p| p.pid <= 0 || p.started_at.is_empty())
        {
            return Err(DAMAGED.into());
        }
        b.push(r).map_err(|_| DAMAGED)?;
    }
    Ok(b)
}
fn record(b: &Board, chat: &str, task: &str, kind: Kind, number: u64) -> Record {
    Record {
        id: b.next_id(),
        kind,
        task: task.into(),
        number,
        chat: chat.into(),
        host: work_chat::identity(chat).0.into(),
        process: process(),
        at: clock::aware()
            .map(|t| t.to_utc())
            .unwrap_or_else(Utc::now)
            .to_rfc3339(),
        text: String::new(),
        answers: None,
    }
}
fn change(
    ctx: &Ctx,
    decide: impl FnOnce(&Board) -> Result<(Option<Record>, String, i32)>,
) -> Reply {
    let path = ctx.root.join(FILE);
    fs::create_dir_all(ctx.root.join("work")).map_err(|e| error(e.into()))?;
    lock::with_lock(&path, || {
        let vault = Context::from_env().map_err(|_| DAMAGED)?;
        let store = vault.store();
        let b = read(&store, &path)?;
        let (row, line, code) = decide(&b)?;
        if let Some(r) = row {
            if !store.encryption_enabled() || !store.sealable(&path) {
                return Err("Enable encryption to save the board.".into());
            }
            let row = Canon::from_json(&json!(r)).map_err(|_| DAMAGED)?;
            store.append_checked_jsonl(&path, &[row]).map_err(error)?;
        }
        Ok((line, code))
    })
    .map_err(|e| error(e.into()))?
}
pub(super) fn outcome(result: Reply) -> Outcome {
    let (stdout, stderr, code) = match result {
        Ok((line, code)) => (format!("{line}\n"), String::new(), code),
        Err(msg) => (String::new(), format!("{msg}\n"), 2),
    };
    Outcome {
        stdout,
        stderr,
        code,
        emit_event: true,
    }
}
fn parse(raw: &str) -> Result<(String, Option<u64>)> {
    if let Some((name, number)) = raw.split_once('@') {
        let n = number
            .parse::<u64>()
            .ok()
            .filter(|n| *n > 0 && n.to_string() == number)
            .ok_or("Use issue:owner/repo#N@number.")?;
        Ok((task(name)?, Some(n)))
    } else {
        Ok((task(raw)?, None))
    }
}
pub(super) fn claim(args: &Parsed, ctx: &Ctx, release: bool) -> Reply {
    let chat = caller()?;
    if !args
        .text("session")
        .is_some_and(|s| s == "chat" || s == chat)
    {
        return Err("Use --session chat or this chat's ID.".into());
    }
    if args.int("minutes").is_some() {
        return Err("Issue claims have no time limit. Omit --minutes.".into());
    }
    let (task, n) = parse(args.text("resource").unwrap_or_default())?;
    if release != n.is_some() {
        return Err(if release {
            "Use issue:owner/repo#N@number to release."
        } else {
            "Use issue:owner/repo#N to take."
        }
        .into());
    }
    change(ctx, |b| {
        if release {
            let number = b.authorize(&task, &chat, n, Kind::Finished, None, false)?;
            return Ok((
                Some(record(b, &chat, &task, Kind::Finished, number)),
                format!("Finished {task}@{number}."),
                0,
            ));
        }
        let holder = b.holder(&task);
        let state = holder.map(status).unwrap_or("unknown");
        let (row, number) = match b.take(&task, &chat, state == "gone") {
            Take::Busy => {
                let h = holder.ok_or(DAMAGED)?;
                let short = h.chat.get(..8).unwrap_or(&h.chat);
                return Ok((
                    None,
                    format!(
                        "{task} held by {} {short} since {} (process {state}).",
                        h.host, h.at
                    ),
                    1,
                ));
            }
            Take::Mine(n) => (None, n),
            Take::New(n) => (Some(record(b, &chat, &task, Kind::Claim, n)), n),
        };
        Ok((
            row,
            format!(
                "{task}@{number}\ncareerbrew work claim release --session chat {task}@{number}"
            ),
            0,
        ))
    })
}

pub(super) fn list(ctx: &Ctx, show: bool, json: bool) -> Result<Vec<String>> {
    let path = ctx.root.join(FILE);
    if !path.try_exists().map_err(|e| error(e.into()))? {
        return Ok(vec![]);
    }
    caller()?;
    let vault = Context::from_env().map_err(|_| DAMAGED)?;
    let board = read(&vault.store(), &path)?;
    Ok(board.open().map(|r|{
 let resource=if show{format!("{}@{}",r.task,r.number)}else{"issue:(hidden)".into()};
 if json{
 let mut v=json!({"session":r.chat,"kind":"issue","at":r.at,"number":r.number,"host":r.host,"until":null});
 if show{v["resource"]=Value::String(resource)}
 v.to_string()
 }else{format!("  {resource}  session {}  since {}\n",r.chat,r.at)}
 }).collect())
}
