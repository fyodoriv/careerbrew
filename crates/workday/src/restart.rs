//! One durable attempt per board handover, even across a watcher crash.
use crate::task_board::{Board, Kind, Record};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub type Check<T> = Result<T, &'static str>;
pub const BAD: &str = "Cannot read work/restarts.jsonl.";
pub const LIMIT: &str = "Two restarts already attempted for this issue.";
pub const DAILY: &str = "Four restarts already attempted today.";
pub const PLACE: &str = "The place is unavailable.";
pub const PROCESS: &str = "The old process is not proven gone.";
pub const FOLDER: &str = "The old chat has no verified folder.";
pub const REMOTE: &str = "The checkout does not match the project.";
pub const AGENTS: &str = "Cannot check agents in the folder.";
pub const BUSY: &str = "An agent is working in the folder.";
pub const ISSUE: &str = "Cannot check the GitHub issue.";
pub const UNKNOWN_LAUNCH: &str = "unknown. Check Orca before releasing the place.";
pub const CLOSED: &str = "The issue is not open.";
pub const BLOCKED: &str = "The issue is blocked.";
pub const ASSIGNED: &str = "Someone else holds the issue.";
pub const USAGE: &str = "Weekly usage is unreadable.";
pub const QUOTA: &str = "Weekly usage reached 90 percent.";
pub const NEWER: &str = "A newer board entry follows the handover.";
pub const LATER: &str = "Another restart used this turn.";
pub const TIME: &str = "This turn ran out of time. A later turn tries again.";

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub enum State {
    Skip(String),
    Pending,
    Failed,
    Unavailable,
    Launched(String),
    Confirmed,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    #[serde(skip)]
    pub order: usize,
    pub index: usize,
    pub day: String,
    pub handle: Option<String>,
    pub state: State,
}
pub type History = BTreeMap<usize, Entry>;

pub fn claimed(board: &Board, entry: &Entry) -> bool {
    let rows = board.records();
    rows[entry.index + 1..]
        .iter()
        .any(|r| r.kind == Kind::Claim && r.task == rows[entry.index].task)
}

pub fn confirmable(board: &Board, e: &Entry) -> bool {
    matches!(e.state, State::Launched(_))
        || (e.state == State::Pending && e.handle.is_some() && claimed(board, e))
}

pub fn parse(text: &str, board: &Board) -> Check<History> {
    let mut history = History::new();
    if !text.ends_with('\n') {
        return Err(BAD);
    }
    for (order, line) in text.lines().enumerate() {
        let mut row: Entry = serde_json::from_str(line).map_err(|_| BAD)?;
        row.order = order + 1;
        let r = board.records().get(row.index).ok_or(BAD)?;
        if r.kind != Kind::Handover
            || r.host != "watcher"
            || row.day.parse::<chrono::NaiveDate>().is_err()
            || row.handle.as_ref().is_some_and(String::is_empty)
        {
            return Err(BAD);
        }
        let old = history.get(&row.index);
        let same = old.is_some_and(|e| e.day == row.day && e.handle == row.handle);
        let free = old.is_none_or(|e| matches!(e.state, State::Skip(_)));
        let valid = match &row.state {
            State::Skip(s) => {
                free && row.handle.is_none() && !s.trim().is_empty() && s.len() <= 256
            }
            State::Pending => free,
            State::Launched(s) if s.is_empty() => false,
            State::Launched(_) | State::Unavailable | State::Failed => {
                same && old.is_some_and(|e| e.state == State::Pending)
            }
            State::Confirmed => same && old.is_some_and(|e| confirmable(board, e)),
        };
        if !valid {
            return Err(BAD);
        }
        history.insert(row.index, row);
    }
    Ok(history)
}

pub fn worker(board: &Board, index: usize) -> Check<&Record> {
    let rows = board.records();
    let r = &rows[index];
    if rows[index + 1..].iter().any(|next| next.task == r.task) {
        return Err(NEWER);
    }
    rows[..index]
        .iter()
        .rev()
        .find(|p| p.task == r.task && p.kind == Kind::Claim && p.number == r.number)
        .ok_or(PROCESS)
}
pub fn limits(board: &Board, history: &History, r: &Record, day: &str) -> Check<()> {
    let attempts = history
        .values()
        .filter(|e| !matches!(e.state, State::Skip(_)));
    if attempts
        .clone()
        .filter(|e| board.records()[e.index].task == r.task)
        .count()
        >= 2
    {
        return Err(LIMIT);
    }
    if attempts.filter(|e| e.day == day).count() >= 4 {
        return Err(DAILY);
    }
    Ok(())
}

pub fn issue(v: &Value, viewer: impl FnOnce() -> Option<String>) -> Check<()> {
    if v["state"].as_str().ok_or(ISSUE)? != "OPEN" {
        return Err(CLOSED);
    }
    for label in v["labels"].as_array().ok_or(ISSUE)? {
        let name = label["name"].as_str().ok_or(ISSUE)?.trim();
        if name.is_empty() {
            return Err(ISSUE);
        }
        if name.eq_ignore_ascii_case("blocked") {
            return Err(BLOCKED);
        }
    }
    let assigned = v["assignees"].as_array().ok_or(ISSUE)?;
    if !assigned.is_empty() {
        let login = viewer().filter(|s| !s.is_empty()).ok_or(ISSUE)?;
        for a in assigned {
            if !a["login"]
                .as_str()
                .ok_or(ISSUE)?
                .eq_ignore_ascii_case(&login)
            {
                return Err(ASSIGNED);
            }
        }
    }
    Ok(())
}

pub fn quota(v: &Value, host: &str) -> Check<()> {
    let meter = &v["result"]["rateLimits"][host];
    let used = meter["weekly"]["usedPercent"].as_f64().ok_or(USAGE)?;
    if v["ok"] != true
        || meter["status"] != "ok"
        || !meter["error"].is_null()
        || !(0.0..=100.0).contains(&used)
    {
        return Err(USAGE);
    }
    if used >= 90.0 {
        return Err(QUOTA);
    }
    Ok(())
}

pub fn operation(v: &Value) -> bool {
    match v {
        Value::Object(m) => m.iter().any(|(k, v)| {
            (matches!(
                k.as_str(),
                "operationId" | "retryOperationId" | "operation_id"
            ) && !v.is_null())
                || operation(v)
        }),
        Value::Array(a) => a.iter().any(operation),
        _ => false,
    }
}

pub fn prompt(task: &str) -> String {
    format!("Run careerbrew work claim take --session chat issue:{task} first. Stop if another chat holds it. Then read the newest handover on the issue, git status and the open pull request. Work only on this issue.")
}
