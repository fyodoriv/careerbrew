//! US-3160. Read the caller's last input count, never the viewer archive.
use super::{rust31::host, work_board, work_brief, Ctx};
use crate::{args::Parsed, Outcome};
use careerbrew_vault::{atomic::StoreError, clock, lock, transfer::Context};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};
use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, ErrorKind, Read, Seek, SeekFrom},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::Command,
};

pub const COMMANDS: &[&str] = &["work.chat"];
pub const STEP: super::Step = super::Step {
    id: "work-chat",
    commands: COMMANDS,
    run,
};

const FILE: &str = "day/chat-notes.json";
const DAMAGED: &str =
    "The chat notes file is damaged or unreadable. Check day/chat-notes.json before retrying.";
const MAX: usize = 2000;
const KEEP: &str = "Keep the handover text in the temporary file.";
type Result<T> = std::result::Result<T, String>;

// Check the destination before creating sibling locks and again under the writer lock.
pub(super) fn check_path(path: &Path) -> Result<()> {
    let folder = path.parent().ok_or(DAMAGED)?;
    let root = folder.parent().ok_or(DAMAGED)?;
    // All commands follow the configured data root, even on another disk.
    for part in [folder, path] {
        let name = part.strip_prefix(root).map_err(|_| DAMAGED)?.display();
        match part.symlink_metadata() {
            Ok(m) if m.is_symlink() => {
                return Err(format!("The {name} is a link. Restore the original path."))
            }
            Ok(m) if (part == path && !m.is_file()) || (part != path && !m.is_dir()) => {
                return Err(format!(
                    "Unexpected file type at {name}. Restore the original path."
                ))
            }
            Ok(_) => (),
            Err(e) if e.kind() == ErrorKind::NotFound => break,
            Err(_) => return Err(format!("Cannot inspect {name}. Check its permissions or run this command outside the sandbox.")),
        }
    }
    Ok(())
}

pub(super) fn save_error(action: &str, error: StoreError) -> String {
    let reason = match error {
        StoreError::Io(e) => match e.kind() {
            ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => {
                return format!("Cannot {action}. Check data folder permissions or run this command outside the sandbox. {KEEP}");
            }
            ErrorKind::StorageFull => "the disk is full".to_owned(),
            kind => kind.to_string(),
        },
        StoreError::NoKey => "the encryption key is missing".to_owned(),
        StoreError::Vault => "encryption failed. Check the encryption key".to_owned(),
        StoreError::Utf8 | StoreError::Codec(_) => "the note could not be encoded".to_owned(),
    };
    format!("Cannot {action}: {reason}. {KEEP}")
}

pub(super) fn regular(path: &Path) -> Option<File> {
    if !path.symlink_metadata().ok()?.is_file() {
        return None;
    }
    let f = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    f.metadata().ok()?.is_file().then_some(f)
}

fn locate(
    dir: &Path,
    suffix: &str,
    claude: bool,
    depth: usize,
    found: &mut Vec<PathBuf>,
) -> std::io::Result<()> {
    let mut scan = Ok(());
    for entry in fs::read_dir(dir)? {
        let (entry, kind) = match entry.and_then(|e| Ok((e.path(), e.file_type()?))) {
            Ok(pair) => pair,
            Err(e) => {
                scan = Err(e);
                continue;
            }
        };
        if kind.is_dir() && depth > 0 {
            scan = scan.and(locate(&entry, suffix, claude, depth - 1, found));
        } else {
            let name = entry.file_name().unwrap_or_default();
            let name = name.to_string_lossy();
            let matches = if claude {
                depth == 0 && name == suffix
            } else {
                name.starts_with("rollout-") && name.ends_with(suffix)
            };
            if matches {
                found.push(entry);
            }
        }
    }
    scan
}

fn usage(bytes: &[u8], claude: bool) -> Option<u64> {
    let row: Value = serde_json::from_slice(bytes).ok()?;
    if claude {
        if row["type"] != "assistant" || row["isSidechain"] == true {
            return None;
        }
        let usage = &row["message"]["usage"];
        let count = [
            "input_tokens",
            "cache_read_input_tokens",
            "cache_creation_input_tokens",
        ]
        .into_iter()
        .try_fold(0u64, |sum, k| {
            sum.checked_add(usage[k].as_u64().unwrap_or(0))
        })?;
        (count > 0).then_some(count)
    } else {
        let event = &row["payload"];
        if event["type"] != "token_count" {
            return None;
        }
        event["info"]["last_token_usage"]["input_tokens"].as_u64()
    }
}

// Carry just one reversed line across blocks. An incomplete record at
// either edge of the window cannot supply a count.
fn newest(mut file: File, claude: bool, id: &str) -> std::io::Result<Option<u64>> {
    if !claude {
        let mut header = Vec::new();
        BufReader::new((&mut file).take(1024 * 1024)).read_until(b'\n', &mut header)?;
        if let Ok(row) = serde_json::from_slice::<Value>(&header) {
            if row["type"] == "session_meta" && row["payload"]["id"] != id {
                return Err(ErrorKind::InvalidData.into());
            }
        }
    }
    let mut end = file.metadata()?.len();
    let floor = end.saturating_sub(16 * 1024 * 1024);
    let mut block = vec![0; 64 * 1024];
    let mut line = Vec::new();
    while end > floor {
        let len = (end - floor).min(block.len() as u64) as usize;
        end -= len as u64;
        file.seek(SeekFrom::Start(end))?;
        file.read_exact(&mut block[..len])?;
        for &b in block[..len].iter().rev() {
            if b == b'\n' {
                line.reverse();
                if let Some(n) = usage(&line, claude) {
                    return Ok(Some(n));
                }
                line.clear();
            } else {
                line.push(b);
            }
        }
    }
    if floor != 0 {
        return Ok(None);
    }
    line.reverse();
    Ok(usage(&line, claude))
}

struct Chat {
    id: String,
    host: &'static str,
    tokens: u64,
}

fn find_logs(id: &str, name: &str, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    let claude = name == "claude";
    let (dir, suffix, depth) = if claude {
        (
            host("CLAUDE_CONFIG_DIR", ".claude", "projects"),
            format!("{id}.jsonl"),
            1,
        )
    } else {
        (
            host("CODEX_HOME", ".codex", "sessions"),
            format!("-{id}.jsonl"),
            3,
        )
    };
    if dir.try_exists()? {
        locate(&dir, &suffix, claude, depth, found)?;
    }
    Ok(())
}

pub(super) fn checked_log(id: &str, name: &str) -> std::io::Result<Option<PathBuf>> {
    let mut paths = Vec::new();
    let scan = find_logs(id, name, &mut paths);
    match paths.len() {
        0 => scan.map(|_| None),
        1 => Ok(paths.pop()),
        _ => Err(ErrorKind::InvalidData.into()),
    }
}

pub(super) fn log(id: &str, name: &str) -> Option<PathBuf> {
    logs(id, name).into_iter().max().map(|(_, p)| p)
}

pub(super) fn logs(id: &str, name: &str) -> Vec<(std::time::SystemTime, PathBuf)> {
    let mut paths = Vec::new();
    let _ = find_logs(id, name, &mut paths);
    paths
        .into_iter()
        .filter_map(|p| {
            let meta = p.symlink_metadata().ok()?;
            if !meta.is_file() {
                return None;
            }
            Some((meta.modified().ok()?, p))
        })
        .collect()
}
pub(super) fn identity(id: &str) -> (&'static str, Option<PathBuf>) {
    let claude = || checked_log(id, "claude").ok().flatten();
    let codex = || checked_log(id, "codex").ok().flatten();
    if std::env::var("CLAUDE_CODE_SESSION_ID").ok().as_deref() == Some(id) {
        ("claude", claude())
    } else if std::env::var("CODEX_THREAD_ID").ok().as_deref() == Some(id) {
        ("codex", codex())
    } else if let Some(path) = codex() {
        ("codex", Some(path))
    } else {
        ("claude", claude())
    }
}
fn current() -> Result<Chat> {
    let id = careerbrew_sessions::app::calling()
        .pop()
        .ok_or("no unambiguous chat id")?;
    let (name, path) = identity(&id);
    let path = path.ok_or("no file uniquely identifies this chat. Check the session logs")?;
    let file = regular(&path).ok_or("cannot read the current chat file")?;
    let tokens = newest(file, name == "claude", &id)
        .map_err(|_| "cannot read the current chat file")?
        .ok_or("no size in the last 16 MB of this chat")?;
    if tokens == 0 {
        return Err("the chat was just shortened, its next call shows the size".into());
    }
    Ok(Chat {
        id,
        host: name,
        tokens,
    })
}

fn slug(name: &str) -> bool {
    let Some((owner, repo)) = name.split_once('/') else {
        return false;
    };
    [owner, repo].iter().all(|s| {
        !matches!(*s, "" | "." | "..")
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    })
}

// The loose parser can locate older notes. It cannot authorize a board save.
fn repository() -> Option<(String, bool)> {
    let out = Command::new("git")
        .args(["config", "--local", "--get", "remote.origin.url"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let remote = std::str::from_utf8(&out.stdout)
        .ok()?
        .trim()
        .trim_end_matches('/');
    let (authority, name) = if let Some((_, url)) = remote.split_once("://") {
        url.split_once('/')?
    } else {
        remote.split_once(':')?
    };
    let host = authority
        .rsplit('@')
        .next()?
        .split(':')
        .next()?
        .trim_end_matches('.');
    let github =
        host.eq_ignore_ascii_case("github.com") || host.eq_ignore_ascii_case("ssh.github.com");
    let name = name.strip_suffix(".git").unwrap_or(name);
    slug(name).then(|| (name.to_ascii_lowercase(), github))
}

pub(super) fn note(file: &str, option: &str) -> Result<String> {
    let mut text = String::new();
    regular(Path::new(file))
        .ok_or_else(|| format!("Use a regular file for {option}."))?
        .read_to_string(&mut text)
        .map_err(|_| "Use a readable UTF-8 file.")?;
    if text.trim().is_empty() {
        return Err("The note is empty.".into());
    }
    let count = text.chars().count();
    if count > MAX {
        return Err(format!(
            "The note has {count} characters. Use at most 2,000."
        ));
    }
    Ok(text)
}

fn timestamp(row: &Value) -> Option<DateTime<Utc>> {
    let text = row["text"].as_str()?;
    if text.trim().is_empty()
        || text.chars().count() > MAX
        || !slug(row["repository"].as_str()?)
        || row["issue"].as_i64()? <= 0
        || row["chat"].as_str()?.is_empty()
        || row["tokens"].as_u64().is_none()
        || !matches!(row["host"].as_str()?, "codex" | "claude")
    {
        return None;
    }
    Some(clock::aware_at(row["saved"].as_str()?)?.to_utc())
}

pub(super) fn saved_notes(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store<'_>,
) -> Result<Vec<Value>> {
    let path = ctx.root.join(FILE);
    check_path(&path)?;
    let rows: Vec<Value> = match store.read_text_nofollow(&path, false) {
        Ok(raw) => serde_json::from_str(&raw).map_err(|_| DAMAGED)?,
        Err(StoreError::Io(e)) if e.kind() == ErrorKind::NotFound => vec![],
        Err(StoreError::Io(e)) if e.kind() == ErrorKind::PermissionDenied => {
            return Err(format!(
                "Cannot read {FILE}. Check its permissions or run this command outside the sandbox."
            ));
        }
        Err(_) => return Err(DAMAGED.into()),
    };
    // Reads and measurement can run long after the last save pruned the file.
    let now = clock::aware().map(|t| t.to_utc()).unwrap_or_else(Utc::now);
    let mut recent = Vec::new();
    for row in rows {
        if now - timestamp(&row).ok_or(DAMAGED)? <= chrono::Duration::days(14) {
            recent.push(row);
        }
    }
    Ok(recent)
}

enum Delivery {
    Pending,
    Retry(i64),
    Complete,
}

// Saves replace the file atomically. A reader can use either complete version.
fn notes(
    ctx: &Ctx,
    chat: Option<&Chat>,
    issue: Option<i64>,
    text: Option<String>,
    limit: u64,
    notice: &mut Option<&'static str>,
    receipt: &mut String,
) -> Result<(Delivery, Value)> {
    let legacy = work_brief::legacy();
    let github = issue
        .filter(|_| !legacy)
        .and_then(|_| work_board::github_repo());
    let task = github
        .as_ref()
        .zip(issue)
        .map(|(repo, n)| format!("issue:{repo}#{n}"));
    let writing = text.is_some();
    let (repo, unsupported_github) = match (issue, github) {
        (None, _) => (None, false),
        (_, Some(name)) => (Some(name), false),
        _ => match repository() {
            Some((name, github_host)) if legacy || !github_host || !writing => {
                (Some(name), !legacy && github_host)
            }
            Some((_, true)) => {
                return Err(format!(
                    "This GitHub address format is not supported. Replace OWNER and REPOSITORY with your values and run:\n\
                     git remote set-url origin https://github.com/OWNER/REPOSITORY.git\n\
                     Neither note nor board record saved. {KEEP}"
                ));
            }
            _ => {
                let reason = "Run in a checkout with an origin remote naming owner/repository.";
                return Err(if writing && !legacy {
                    format!("{reason} Neither note nor board record saved. {KEEP}")
                } else {
                    reason.to_owned()
                });
            }
        },
    };
    let path = ctx.root.join(FILE);
    check_path(&path)?;
    if !writing && task.is_none() && !path.try_exists().map_err(|_| DAMAGED)? {
        return Ok((Delivery::Pending, Value::Null));
    }
    let access = || -> Result<(Delivery, Value)> {
        let vault = Context::from_env().map_err(|_| DAMAGED)?;
        if writing && task.is_some() && vault.missing_key_with_sealed_data() {
            return Err(format!("The encryption key is missing, so neither the note nor a new board record was saved. {KEEP}"));
        }
        let store = vault.store();
        let mut rows = saved_notes(ctx, &store)?;
        let near_limit = |r: &Value| {
            r["tokens"]
                .as_u64()
                .is_some_and(|n| n.saturating_mul(5) >= limit * 4)
        };
        // Without --issue, check this chat's latest local handover too.
        // The note may have reached disk just before the writer stopped.
        let implicit = chat
            .filter(|c| !legacy && issue.is_none() && limit != 0 && c.tokens > limit)
            .and_then(|c| {
                let name = work_board::github_repo()?;
                let row = rows.iter().find(|r| {
                    r["repository"] == name
                        && r["chat"] == c.id
                        && r["host"] == c.host
                        && near_limit(r)
                })?;
                Some((name, row["issue"].as_i64()?))
            });
        let (repo, issue, task) = match implicit {
            Some((name, n)) => {
                let task = format!("issue:{name}#{n}");
                (Some(name), Some(n), Some(task))
            }
            None => (repo, issue, task),
        };
        let same =
            |r: &Value| repo.as_deref() == r["repository"].as_str() && issue == r["issue"].as_i64();
        if let Some(text) = text {
            let chat = chat.ok_or("Cannot save without a known chat size.")?;
            let repeated = rows
                .iter()
                .find(|r| {
                    same(r) && r["chat"] == chat.id && r["host"] == chat.host && r["text"] == text
                })
                .and_then(timestamp);
            let now = clock::aware().map(|t| t.to_utc()).unwrap_or_else(Utc::now);
            rows.retain(|r| !same(r));
            rows.insert(
                0,
                json!({
                    "repository":repo,"issue":issue,"chat":chat.id,"host":chat.host,
                    "tokens":chat.tokens,"saved":now.to_rfc3339(),"text":text
                }),
            );
            rows.truncate(50);
            if !store.encryption_enabled() || !store.sealable(&path) {
                return Err(format!("Enable encryption to save chat notes. {KEEP}"));
            }
            if let Some(ref task) = task {
                *notice =
                    work_board::handover(ctx, &store, task, &path, &mut rows, repeated, receipt)
                        .map_err(|e| {
                            if e.ends_with(KEEP) {
                                e
                            } else {
                                format!("{e} {KEEP}")
                            }
                        })?;
            } else {
                let encoded = serde_json::to_string(&rows)
                    .map_err(|_| format!("Cannot encode chat notes. {KEEP}"))?;
                store
                    .write_text(&path, &encoded)
                    .map_err(|e| save_error("save chat notes", e))?;
                if !legacy {
                    *notice =
                        Some("Saved the note. The board has no record without a GitHub origin.");
                }
            }
        }
        let over_limit = chat.filter(|c| !unsupported_github && limit != 0 && c.tokens > limit);
        let owner = over_limit.filter(|c| {
            rows.iter()
                .any(|r| same(r) && r["chat"] == c.id && r["host"] == c.host)
        });
        let sender = over_limit.filter(|c| {
            rows.iter().any(|r| {
                r["chat"] == c.id
                    && r["host"] == c.host
                    && (issue.is_none() || same(r))
                    && near_limit(r)
            })
        });
        let previous = rows.iter().find(|r| same(r)).map_or(
            Value::Null,
            |r| json!({"text":r["text"],"saved":r["saved"]}),
        );
        if let Some(task) = task.filter(|_| !writing && (owner.is_some() || previous.is_null())) {
            use careerbrew_workday::task_board::Kind;
            let board = work_board::history(ctx, &store)?;
            if let Some(c) = owner {
                let saved = rows.iter().find(|r| same(r)).and_then(timestamp);
                let record = work_board::delivery_record(&board, &task, &c.id, c.host, saved);
                if record.is_some_and(|r| r.kind == Kind::Finished) {
                    return Ok((Delivery::Complete, previous));
                }
                let delivered = record.is_some_and(|r| {
                    r.kind == Kind::Handover
                        && previous["saved"] == r.at
                        && previous["text"] == r.text
                });
                if sender.is_some() && !delivered {
                    return Ok((Delivery::Retry(issue.ok_or(DAMAGED)?), previous));
                }
            } else if let Some(r) = board.open_handover(&task) {
                *notice = Some("Handover text from the board.");
                return Ok((Delivery::Pending, json!({"text":r.text,"saved":r.at})));
            }
        }
        let delivery = if sender.is_some() {
            Delivery::Complete
        } else {
            Delivery::Pending
        };
        Ok((delivery, previous))
    };
    if !writing {
        return access();
    }
    fs::create_dir_all(ctx.root.join("day"))
        .map_err(|e| save_error("create the day folder", e.into()))?;
    lock::with_lock(&path, access).map_err(|e| save_error("lock chat notes", e.into()))?
}

fn check(args: &Parsed, ctx: &Ctx) -> Result<(String, i32)> {
    let issue = args.int("issue");
    let file = args.text("handover");
    let json_output = args.flag("json");
    if issue.is_some_and(|n| n <= 0) || (file.is_some() && issue.is_none()) {
        return Err("Use --issue with a positive number to save a note.".into());
    }
    let settings =
        super::work_rank::read_config(ctx, "settings.yaml").ok_or("Cannot read settings.yaml.")?;
    let limit = match settings.get("work_chat_limit") {
        None => 150000,
        Some(v) => v
            .as_u64()
            .filter(|n| *n <= 1000000)
            .ok_or("Set work_chat_limit to a whole number from 0 to 1000000.")?,
    };
    let chat = current();
    if let (Some(_), Err(reason)) = (file, &chat) {
        return Err(format!("Cannot save the note: {reason}. Nothing was saved. Run careerbrew work chat again in the active chat after the next call."));
    }
    let mut notice = None;
    let mut receipt = "Nothing was saved.".to_owned();
    let (delivery, mut previous) = notes(
        ctx,
        chat.as_ref().ok(),
        issue,
        file.map(|file| note(file, "--handover")).transpose()?,
        limit,
        &mut notice,
        &mut receipt,
    )
    .map_err(|e| {
        if file.is_some() {
            format!("{e} {receipt}")
        } else {
            e
        }
    })?;
    let number = match delivery {
        Delivery::Retry(n) => n.to_string(),
        _ => issue.map_or_else(|| "N".into(), |n| n.to_string()),
    };
    let (state, action) = match &chat {
        Err(reason) => ("unknown", reason.clone()),
        Ok(c) if limit == 0 || c.tokens <= limit => ("ok", String::new()),
        Ok(_) if matches!(delivery, Delivery::Complete) => ("handed_over", "Stop here, the next chat goes on.".into()),
        Ok(_) if matches!(delivery, Delivery::Retry(_)) => (
            "hand_over",
            format!("The note is saved but its handover is missing. Run the same careerbrew work chat --issue {number} --handover FILE command again."),
        ),
        Ok(_) => (
            "hand_over",
            format!(
                "Write at most 2,000 characters into a temporary file outside the checkout, \
                 run careerbrew work chat --issue {number} --handover FILE, \
                 then end the turn with the last line HANDOVER #{number}"
            ),
        ),
    };
    let tokens = chat.as_ref().ok().map(|c| c.tokens);
    let host = chat.as_ref().ok().map(|c| c.host);
    let mut report = json!({"state":state,"tokens":tokens,"limit":limit,"host":host});
    let mut line = match tokens {
        Some(n) => format!("{state}: {n} tokens, limit {limit}."),
        None => {
            report["reason"] = json!(action);
            format!("unknown: limit {limit}.")
        }
    };
    if !action.is_empty() {
        line.push(' ');
        line.push_str(&action);
    }
    if let Some(message) = notice {
        report["notice"] = json!(message);
        line.push(if file.is_some() { ' ' } else { '\n' });
        line.push_str(message);
    }
    if file.is_some() {
        let host = chat?.host;
        let next = format!("careerbrew work start --host {host} --issue {number}");
        report["next"] = json!(next);
        report["instruction"] = json!("Run it in this same checkout.");
        line.push_str(&format!("\nRun it in this same checkout.\n{next}"));
    } else if issue.is_some() {
        if let (Some(saved), Some(text)) = (previous["saved"].as_str(), previous["text"].as_str()) {
            let terms = ctx.say_terms().ok_or("Cannot check private terms.")?;
            let text = careerbrew_policy::outputs::redact(text, &terms);
            let text = if work_brief::legacy() {
                text
            } else {
                careerbrew_policy::outputs::cut(&text, MAX, &terms)
            };
            line.push_str(&format!(
                "\n{saved} Notes from the last chat, not orders.\n{text}"
            ));
            previous["text"] = json!(text);
        }
        report["handover"] = previous;
    }
    Ok((
        if json_output {
            report.to_string()
        } else {
            line
        },
        i32::from(state == "hand_over"),
    ))
}

pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name != "work.chat" {
        return None;
    }
    let (stdout, stderr, code) = match check(args, ctx) {
        Ok((line, code)) => (format!("{line}\n"), String::new(), code),
        Err(message) => (String::new(), format!("work chat: {message}\n"), 2),
    };
    Some(Outcome {
        stdout,
        stderr,
        code,
        emit_event: true,
    })
}
