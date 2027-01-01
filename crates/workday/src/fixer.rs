//! One repair attempt per issue for the lifetime of the board.
use crate::{
    restart::{Check, State, LIMIT, PLACE},
    task_board::{Board, Kind},
};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const BAD: &str = "Cannot read work/fixers.jsonl.";
pub const WAIT: &str = "Waiting for two matching looks 15 minutes apart.";
pub const DAILY: &str = "Four repair chats already attempted today.";
const FAILED: &str = "Orca refused the launch.";
const UNKNOWN: &str = "The restart is unknown.";

pub fn outcome(state: &State) -> Option<&'static str> {
    match state {
        State::Failed => Some(FAILED),
        State::Unavailable => Some(PLACE),
        State::Pending | State::Launched(_) => Some(UNKNOWN),
        State::Skip(s) if s == LIMIT => Some(LIMIT),
        _ => None,
    }
}

pub fn prompt(task: &str, reason: &str) -> String {
    format!("Run careerbrew work claim take --session chat issue:{task} first. Stop if another chat holds it. {reason} This is a short repair only. Do not work on the task, write code, push or change a pull request. Read careerbrew work claim list, the newest handover, git status and the open pull request. Find the one cause. Free a place only when Orca shows no chat for this task. Give the task back once with careerbrew board add --kind handover --task issue:{task}@NUMBER --file NOTE using your claim number. Start NOTE with this exact line: Repair of watcher return issue:{task}\nThen give the cause or say none found, what changed and the next step. Even if you find no cause, hand back before stopping. Finish the handover and stop by 100,000 tokens.")
}

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub enum Phase {
    Wait(String),
    Pending,
    Started(String),
    Refused,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub index: usize,
    pub day: String,
    pub since: i64,
    pub reason: String,
    pub phase: Phase,
}
impl Row {
    pub fn attempted(&self) -> bool {
        !matches!(self.phase, Phase::Wait(_))
    }
    pub fn due(&self, now: i64) -> bool {
        now.saturating_sub(self.since) >= 900_000
    }
}

pub type Journal = BTreeMap<String, Row>;
pub fn parse(text: &str, board: &Board) -> Check<Journal> {
    let mut rows = Journal::new();
    if !text.ends_with('\n') {
        return Err(BAD);
    }
    for line in text.lines() {
        let row: Row = serde_json::from_str(line).map_err(|_| BAD)?;
        let r = board.records().get(row.index).ok_or(BAD)?;
        if row.day.parse::<NaiveDate>().is_err()
            || r.kind != Kind::Handover
            || r.host != "watcher"
            || !matches!(row.reason.as_str(), FAILED | UNKNOWN | PLACE | LIMIT | "")
            || chrono::DateTime::from_timestamp_millis(row.since).is_none()
        {
            return Err(BAD);
        }
        let old = rows.get(&r.task);
        let same = old
            .filter(|o| o.index == row.index && o.reason == row.reason && !row.reason.is_empty());
        let valid = match &row.phase {
            Phase::Wait(s) => {
                !s.trim().is_empty() && s.len() <= 256 && old.is_none_or(|o| !o.attempted())
            }
            Phase::Pending => same.is_some_and(|o| !o.attempted() && o.due(row.since)),
            Phase::Started(id) if id.is_empty() => false,
            Phase::Started(_) | Phase::Refused => same.is_some_and(|o| {
                o.phase == Phase::Pending && o.day == row.day && o.since == row.since
            }),
        };
        if !valid {
            return Err(BAD);
        }
        rows.insert(r.task.clone(), row);
    }
    Ok(rows)
}

pub fn status(
    journal: &Check<Journal>,
    task: &str,
    index: usize,
    off: Option<&str>,
    state: Option<&State>,
) -> String {
    let no = |s: &str| format!("no repair chat. {s}");
    let rows = match journal {
        Ok(rows) => rows,
        Err(reason) => return format!("repair chat {} {reason}", crate::restart::UNKNOWN_LAUNCH),
    };
    if let Some(row) = rows.get(task) {
        match &row.phase {
            Phase::Started(_) => return "repair chat started".into(),
            Phase::Pending => return "repair chat unknown".into(),
            Phase::Refused => return no(FAILED),
            Phase::Wait(s)
                if row.index == index
                    && off.is_none()
                    && state.and_then(outcome) == Some(row.reason.as_str()) =>
            {
                return no(s)
            }
            _ => (),
        }
    }
    no(off.unwrap_or(match state {
        Some(State::Skip(s)) if s != LIMIT => "This restart reason does not qualify.",
        Some(State::Confirmed) => "The restart was confirmed.",
        _ => WAIT,
    }))
}
