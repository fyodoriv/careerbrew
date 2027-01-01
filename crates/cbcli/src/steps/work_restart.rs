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
    time::{Duration, Instant},
};

const FILE: &str = "work/restarts.jsonl";
const WRITE: &str = "Cannot write work/restarts.jsonl.";
const FULL: &str = "The disk is full. Cannot save the chat attempt.";
const LINK: &str = "The journal path contains a link.";

pub(super) fn work_folder(ctx: &Ctx) -> Check<()> {
    // All readers follow the same data root. Reject links below it.
    match ctx.root.join("work").symlink_metadata() {
        Ok(m) if m.is_symlink() => Err(LINK),
        Ok(m) if m.is_dir() => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        _ => Err("Cannot check the work folder."),
    }
}

pub(super) fn journal_path(ctx: &Ctx, name: &str, bad: &'static str) -> Check<()> {
    work_folder(ctx)?;
    let path = ctx.root.join(name);
    match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Ok(m) if m.is_symlink() => Err(LINK),
        Ok(m) if m.is_file() => {
            // The compatibility reader accepts a suffix after base64 padding.
            // Replacing that record would silently discard the suffix.
            use base64::{engine::general_purpose::URL_SAFE, Engine};
            let mut raw = Vec::new();
            work_chat::regular(&path)
                .ok_or(bad)?
                .read_to_end(&mut raw)
                .map_err(|_| bad)?;
            if let Some(token) = raw.strip_prefix(careerbrew_vault::MAGIC) {
                URL_SAFE.decode(token).map_err(|_| bad)?;
            }
            Ok(())
        }
        _ => Err(bad),
    }
}

pub(super) fn write_error(error: StoreError, fallback: &'static str) -> &'static str {
    match error {
        StoreError::Io(e) if e.kind() == ErrorKind::StorageFull => FULL,
        _ => fallback,
    }
}

#[test]
fn transient_save_error_ends_the_turn_instead_of_recording_skip() {
    let reason = "Cannot check the work folder.";
    assert_eq!(StartError::Journal(reason).skip_reason(), Err(reason));
    assert_eq!(StartError::Wait(reason).skip_reason(), Ok(reason));
}

#[test]
fn full_disk_is_a_write_failure_in_either_journal() {
    for fallback in [WRITE, "Cannot read or write work/fixers.jsonl."] {
        let error = StoreError::Io(std::io::Error::from_raw_os_error(libc::ENOSPC));
        assert_eq!(write_error(error, fallback), FULL);
    }
}

fn obstacle(ctx: &Ctx, name: &str) -> Option<&'static str> {
    let path = ctx.root.join(name);
    // A failed append leaves no record. Free space shows only a shortage at this moment.
    use std::os::fd::AsRawFd;
    let folder = std::fs::File::open(path.parent()?).ok()?;
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: the directory stays open and we read the output only on success.
    unsafe {
        (libc::fstatvfs(folder.as_raw_fd(), stats.as_mut_ptr()) == 0
            && stats.assume_init().f_bavail == 0)
            .then_some(FULL)
    }
}

fn history(ctx: &Ctx, store: &Store<'_>, board: &Board) -> Check<History> {
    journal_path(ctx, FILE, BAD)?;
    match store.read_text_nofollow(&ctx.root.join(FILE), false) {
        Ok(text) => parse(&text, board),
        Err(StoreError::Io(e)) if e.kind() == ErrorKind::NotFound => Ok(History::new()),
        _ => Err(BAD),
    }
}

fn save(ctx: &Ctx, store: &Store<'_>, entry: &Entry) -> Check<()> {
    journal_path(ctx, FILE, WRITE)?;
    let row = careerbrew_setup::value::to_canon(&json!(entry));
    store
        .append_checked_jsonl(&ctx.root.join(FILE), &[row])
        .map_err(|e| write_error(e, WRITE))?;
    Ok(())
}

fn folder(r: &Record) -> Option<String> {
    let mut logs = work_chat::logs(&r.chat, &r.host);
    logs.sort_unstable();
    let path = logs
        .into_iter()
        .rev()
        .find_map(|(_, path)| logged_folder(r, work_chat::regular(&path)?))?;
    let p = std::path::Path::new(&path);
    p.is_absolute()
        .then(|| p.canonicalize().ok()?.into_os_string().into_string().ok())
        .flatten()
        .filter(|p| std::path::Path::new(p).is_dir())
}

fn logged_folder(r: &Record, file: std::fs::File) -> Option<String> {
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
            return Some(s.to_owned());
        }
    }
    None
}

fn call(end: Instant, tool: &str, args: &[&str], seconds: u64) -> Option<Value> {
    let limit = end
        .checked_duration_since(Instant::now())?
        .min(Duration::from_secs(seconds));
    invoke(tool, args, limit)
}

fn invoke(tool: &str, args: &[&str], limit: Duration) -> Option<Value> {
    let mut cmd = Command::new(tool);
    cmd.args(args)
        .env_remove("GH_HOST")
        .env_remove("GH_REPO")
        .env("GH_PROMPT_DISABLED", "1");
    let (status, text) = careerbrew_sources::transport::quiet_group(cmd, limit)?;
    if !status.success() && !args.starts_with(&["agent", "launch"]) {
        return None;
    }
    Some(serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn working(end: Instant, path: &str, session: Option<&str>) -> Check<bool> {
    let v = call(
        end,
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
fn enabled(ctx: &Ctx, store: &Store<'_>) -> Check<()> {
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
    if !store.encryption_enabled() {
        return Err("Data encryption is off.");
    }
    if !store.sealable(&ctx.root.join(FILE)) {
        return Err("Cannot seal the restart journal.");
    }
    Ok(())
}

pub(super) fn check(end: Instant, r: &Record) -> Check<String> {
    let (repo, n) = r
        .task
        .strip_prefix("issue:")
        .and_then(|s| s.split_once('#'))
        .ok_or(REMOTE)?;
    let v = call(
        end,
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
    .ok_or("Cannot run gh to check the issue.")?;
    issue(&v, || {
        Some(
            call(end, "gh", &["api", "user"], 5)?["login"]
                .as_str()?
                .to_owned(),
        )
    })?;
    quota(
        &call(end, "orca", &["account", "list", "--json"], 5)
            .ok_or("Cannot run orca to read weekly usage.")?,
        &r.host,
    )?;
    let path = folder(r).ok_or(FOLDER)?;
    let mut git = Command::new("git");
    for (k, _) in std::env::vars_os() {
        if k.to_string_lossy().starts_with("GIT_") {
            git.env_remove(k);
        }
    }
    if !std::path::Path::new(&path).join(".git").exists() {
        return Err(REMOTE);
    }
    git.current_dir(&path)
        .args(["config", "--local", "--get", "remote.origin.url"]);
    let (status, url) = careerbrew_sources::transport::quiet_group(
        git,
        end.saturating_duration_since(Instant::now())
            .min(Duration::from_secs(5)),
    )
    .ok_or(REMOTE)?;
    let url = url.trim().trim_end_matches('/');
    let slug = url.strip_suffix(".git").unwrap_or(url);
    if !status.success()
        || ![
            "https://github.com/",
            "git@github.com:",
            "ssh://git@github.com/",
            "ssh://git@github.com:22/",
            "ssh://git@ssh.github.com:443/",
        ]
        .iter()
        .any(|prefix| {
            slug.strip_prefix(prefix)
                .is_some_and(|s| s.eq_ignore_ascii_case(repo))
        })
    {
        return Err(REMOTE);
    }
    if working(end, &path, None)? {
        return Err(BUSY);
    }
    Ok(path)
}

fn place<T>(ctx: &Ctx, f: impl FnOnce() -> Result<T, String>) -> Check<T> {
    lock::try_with_lock(&ctx.root, &ctx.root.join(work_rank::STARTS), f)
        .ok()
        .flatten()
        .and_then(Result::ok)
        .ok_or(PLACE)
}

fn confirm(
    end: Instant,
    ctx: &Ctx,
    store: &Store<'_>,
    board: &Board,
    entry: &mut Entry,
) -> Check<()> {
    let r = &board.records()[entry.index];
    let Some(old) = board.records()[..entry.index]
        .iter()
        .rev()
        .find(|p| p.task == r.task && p.kind == Kind::Claim)
    else {
        return Err(BAD);
    };
    if claimed(board, entry)
        || matches!(&entry.state, State::Launched(id)
        if folder(old).is_some_and(|path| working(end, &path, Some(id)) == Ok(true)))
    {
        if let Some(handle) = &entry.handle {
            if place(ctx, || work_rank::confirm(ctx, key(r), handle)).is_err() {
                return Ok(());
            }
        }
        entry.state = State::Confirmed;
        save(ctx, store, entry)?;
    }
    Ok(())
}

pub(super) fn recheck(
    ctx: &Ctx,
    store: &Store<'_>,
    current: &Board,
    index: usize,
    old: &Record,
) -> Check<()> {
    let previous = current.records().get(index).ok_or(NEWER)?;
    if previous.task != old.task || !work_repair::watcher_row(previous) {
        return Err(NEWER);
    }
    let held = worker(current, index)?;
    if held.process != old.process
        || held.chat != old.chat
        || held.host != old.host
        || work_board::status(held) != "gone"
    {
        return Err(PROCESS);
    }
    enabled(ctx, store)?;
    work_repair::inactive(current, held, true).map(|_| ())
}

pub(super) enum StartError {
    Wait(&'static str),
    Journal(&'static str),
}

impl StartError {
    fn skip_reason(self) -> Check<&'static str> {
        match self {
            Self::Journal(reason) => Err(reason),
            Self::Wait(BAD) => Err(BAD),
            Self::Wait(reason) => Ok(reason),
        }
    }
}

impl From<&'static str> for StartError {
    fn from(reason: &'static str) -> Self {
        Self::Wait(reason)
    }
}

fn attempt(
    end: Instant,
    ctx: &Ctx,
    store: &Store<'_>,
    board: &Board,
    rows: &History,
    entry: &mut Entry,
) -> Result<bool, StartError> {
    let old = worker(board, entry.index)?;
    if work_board::status(old) != "gone" {
        return Err(StartError::Wait(PROCESS));
    }
    limits(board, rows, old, &entry.day)?;
    let task = key(old);
    let expected = work_rank::current_place(ctx, task);
    let path = check(end, old);
    if Instant::now() >= end {
        return Err(StartError::Wait(TIME));
    }
    let path = path?;
    let handle = expected.map_err(|_| PLACE)?;
    let ready = lock::try_with_lock(&ctx.root, &ctx.root.join(work_board::FILE), || {
        let current = work_board::history(ctx, store).map_err(|_| BAD)?;
        recheck(ctx, store, &current, entry.index, old)?;
        entry.day = careerbrew_teacher::today(&ctx.root).to_string();
        limits(&current, rows, old, &entry.day)?;
        if Instant::now() >= end {
            return Err(StartError::Wait(TIME));
        }
        entry.handle = handle
            .as_ref()
            .map(|_| uuid::Uuid::new_v4().simple().to_string());
        save(ctx, store, entry).map_err(StartError::Journal)?;
        if place(ctx, || {
            work_rank::continue_place(ctx, task, handle.as_deref(), entry.handle.as_deref())
        })
        .is_err()
        {
            entry.state = State::Unavailable;
            save(ctx, store, entry).map_err(StartError::Journal)?;
            return Ok(false);
        }
        Ok(true)
    })
    .map_err(|_| BAD)?
    .transpose()?
    .unwrap_or(false);
    if !ready {
        return Ok(false);
    }
    let prompt = prompt(old.task.trim_start_matches("issue:"));
    let Some(remaining) = end.checked_duration_since(Instant::now()) else {
        return Ok(false);
    };
    match launch(remaining, old, &path, &prompt) {
        None => return Ok(true),
        Some(Ok(id)) => entry.state = State::Launched(id),
        Some(Err(())) => {
            if let Some(h) = &entry.handle {
                if place(ctx, || work_rank::release(ctx, task, h)).is_err() {
                    return Ok(true);
                }
            }
            entry.state = State::Failed;
        }
    }
    save(ctx, store, entry).map_err(StartError::Journal)?;
    Ok(true)
}

pub(super) fn launch(
    remaining: Duration,
    old: &Record,
    path: &str,
    prompt: &str,
) -> Option<Result<String, ()>> {
    let reply = invoke(
        "orca",
        &[
            "agent",
            "launch",
            "--surface",
            "chat",
            "--agent",
            &old.host,
            "--worktree",
            &format!("path:{path}"),
            "--prompt",
            prompt,
            "--json",
        ],
        remaining.min(Duration::from_secs(20)),
    )?;
    if reply["ok"] == true {
        let id = reply["result"]["outcome"]["sessionId"]
            .as_str()
            .filter(|s| !s.is_empty())?;
        Some(Ok(id.into()))
    } else if reply["ok"] == false && !operation(&reply) {
        Some(Err(()))
    } else {
        None
    }
}

pub(super) fn returns(board: &Board) -> impl Iterator<Item = (usize, &Record)> {
    board.records().iter().enumerate().filter(|(_, r)| {
        work_repair::watcher_row(r) && board.open_handover(&r.task).is_some_and(|h| h.id == r.id)
    })
}

pub(super) fn turn(ctx: &Ctx, store: &Store<'_>) -> Check<()> {
    let file = ctx.root.join(FILE);
    let end = Instant::now() + Duration::from_secs(30);
    if enabled(ctx, store).is_err() {
        return Ok(());
    }
    lock::try_with_lock(&ctx.root, &file, || {
        let board = work_board::history(ctx, store).map_err(|_| BAD)?;
        let mut rows = history(ctx, store, &board)?;
        let today = careerbrew_teacher::today(&ctx.root);
        let day = today.to_string();
        let yesterday = today.pred_opt().ok_or(BAD)?.to_string();
        // A repair takes its own claim. It cannot prove the restart lived.
        let repairs = super::work_fixer::history(ctx, store, &board);
        let mut pending: Vec<_> = rows
            .values_mut()
            .filter(|r| (r.day == day || r.day == yesterday) && confirmable(&board, r))
            .filter(|r| {
                repairs.as_ref().is_ok_and(|journal| {
                    journal
                        .get(&board.records()[r.index].task)
                        .is_none_or(|repair| repair.index != r.index || !repair.attempted())
                })
            })
            .collect();
        if !pending.is_empty() {
            let i = chrono::Utc::now().timestamp_subsec_nanos() as usize % pending.len();
            confirm(end, ctx, store, &board, pending[i])?;
        }
        let mut queue: Vec<_> = returns(&board)
            .filter(|(i, _)| {
                rows.get(i)
                    .is_none_or(|e| matches!(e.state, State::Skip(_)))
            })
            .collect();
        queue.sort_by_key(|(index, _)| rows.get(index).map_or(0, |e| e.order));
        let mut unchanged = Vec::new();
        let mut used = false;
        for (index, _) in queue {
            if Instant::now() >= end {
                for entry in unchanged {
                    save(ctx, store, &entry)?;
                }
                break;
            }
            let prior = rows.get(&index);
            let mut entry = Entry {
                index,
                order: 0,
                day: day.clone(),
                handle: None,
                state: State::Pending,
            };
            let result = if used {
                Err(StartError::Wait(LATER))
            } else {
                attempt(end, ctx, store, &board, &rows, &mut entry)
            };
            match result {
                Ok(asked) => {
                    used = asked;
                    if !asked {
                        rows = history(ctx, store, &board)?;
                    }
                }
                Err(error) => {
                    let reason = error.skip_reason()?;
                    if used && prior.is_some() {
                        continue;
                    }
                    entry.state = State::Skip(reason.into());
                    if prior.is_none_or(|e| e.state != entry.state) {
                        save(ctx, store, &entry)?;
                    } else if !used {
                        unchanged.push(entry);
                    }
                }
            }
        }
        // A busy board can leave an attempt unsaved. Observe only durable outcomes.
        let rows = history(ctx, store, &board)?;
        let repair_end = Instant::now() + Duration::from_secs(30);
        super::work_fixer::turn(ctx, store, &board, &rows, used, repair_end)
    })
    .map_err(|_| WRITE)?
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
    let fixes = super::work_fixer::history(ctx, store, board);
    let disabled = enabled(ctx, store).err();
    let off = disabled.or_else(|| rows.as_ref().ok().and_then(|_| obstacle(ctx, FILE)));
    let repair_off = rows.as_ref().err().copied().or(disabled).or_else(|| {
        fixes
            .as_ref()
            .ok()
            .and_then(|_| obstacle(ctx, super::work_fixer::FILE))
    });
    for (i, r) in returns(board) {
        let status = match rows.as_ref().map(|rows| rows.get(&i).map(|e| &e.state)) {
            Err(reason) => format!("{UNKNOWN_LAUNCH} {reason}"),
            Ok(Some(State::Confirmed)) => "restarted".into(),
            Ok(Some(State::Unavailable)) => format!("not restarted. {PLACE}"),
            Ok(Some(State::Launched(_) | State::Pending)) => UNKNOWN_LAUNCH.into(),
            Ok(Some(State::Failed)) => "not restarted. Orca refused the launch.".into(),
            Ok(other) => {
                let reason = off.unwrap_or(match other {
                    Some(State::Skip(s)) => s.as_str(),
                    _ => "Waiting for the next watcher turn.",
                });
                format!("not restarted. {reason}")
            }
        };
        let repair = careerbrew_workday::fixer::status(
            &fixes,
            &r.task,
            i,
            repair_off,
            rows.as_ref().ok().and_then(|m| m.get(&i)).map(|e| &e.state),
        );
        let resource = if show {
            format!("{}@{}", r.task, r.number)
        } else {
            "issue:(hidden)".into()
        };
        let line = if json {
            let mut v = json!({
                "session":r.chat,"kind":"issue","at":r.at,"number":r.number,
                "host":r.host,"until":null,"restart":status,"repair":repair
            });
            if show {
                v["resource"] = json!(resource);
            }
            v.to_string()
        } else {
            format!("  {resource}  {status}  {repair}\n")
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
