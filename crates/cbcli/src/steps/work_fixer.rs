//! The restart lock owns the turn. The fixer lock guards this data root's journal.
use super::{work_board, work_restart as restart, Ctx};
use careerbrew_vault::{atomic::StoreError, clock, lock, store::Store, transfer::Context};
use careerbrew_workday::{
    fixer::*,
    restart::{self as rules, Check, History},
    task_board::{Board, Kind},
};
use chrono::{NaiveDate, Utc};
use serde_json::{json, Value};
use std::{io::ErrorKind, time::Instant};

const WRITE: &str = "Cannot read or write work/fixers.jsonl.";
pub(super) const FILE: &str = "work/fixers.jsonl";
pub(super) fn history(ctx: &Ctx, store: &Store<'_>, board: &Board) -> Check<Journal> {
    restart::journal_path(ctx, FILE, false, BAD)?;
    match store.read_text_nofollow(&ctx.root.join(FILE), false) {
        Ok(text) => parse(&text, board),
        Err(StoreError::Io(e)) if e.kind() == ErrorKind::NotFound => Ok(Journal::new()),
        _ => Err(BAD),
    }
}

fn save(ctx: &Ctx, store: &Store<'_>, row: &Row) -> Check<()> {
    restart::journal_path(ctx, FILE, true, WRITE)?;
    let line = careerbrew_setup::value::to_canon(&json!(row));
    store
        .append_checked_jsonl(&ctx.root.join(FILE), &[line])
        .map_err(|e| restart::write_error(e, WRITE))?;
    Ok(())
}

fn now() -> i64 {
    clock::aware()
        .map(|t| t.timestamp_millis())
        .unwrap_or_else(|| Utc::now().timestamp_millis())
}

enum StartError {
    Wait(&'static str),
    Journal(&'static str),
}

impl From<&'static str> for StartError {
    fn from(reason: &'static str) -> Self {
        Self::Wait(reason)
    }
}

fn start(
    ctx: &Ctx,
    store: &Store<'_>,
    board: &Board,
    row: &mut Row,
    end: Instant,
) -> Result<(), StartError> {
    let old = rules::worker(board, row.index)?;
    if work_board::status(old) != "gone" {
        return Err(StartError::Wait(rules::PROCESS));
    }
    let path = restart::check(end, old)?;
    lock::try_with_lock(&ctx.root, &ctx.root.join(work_board::FILE), || {
        let current =
            work_board::history(ctx, store).map_err(|_| "Cannot read work/board.jsonl.")?;
        restart::recheck(ctx, store, &current, row.index, old)?;
        if row.day != careerbrew_teacher::today(&ctx.root).to_string()
            || end.saturating_duration_since(Instant::now()).as_secs() < 10
        {
            return Err(StartError::Wait(rules::TIME));
        }
        let at = now();
        if !row.due(at) {
            return Err(StartError::Wait(WAIT));
        }
        row.phase = Phase::Pending;
        row.since = at;
        save(ctx, store, row).map_err(StartError::Journal)
    })
    .map_err(|_| "Cannot lock work/board.jsonl.")?
    .ok_or("The board is busy.")??;
    let text = prompt(old.task.trim_start_matches("issue:"), &row.reason);
    let remaining = end.saturating_duration_since(Instant::now());
    row.phase = match restart::launch(remaining, old, &path, &text) {
        // A lost reply consumes the turn. Leave Pending on disk.
        None => return Ok(()),
        Some(Ok(id)) => Phase::Started(id),
        Some(Err(())) => Phase::Refused,
    };
    save(ctx, store, row).map_err(StartError::Journal)
}

pub(super) fn turn(
    ctx: &Ctx,
    store: &Store<'_>,
    board: &Board,
    history_rows: &History,
    mut used: bool,
    end: Instant,
) -> Check<()> {
    let file = ctx.root.join(FILE);
    if !store.sealable(&file) {
        return Err(WRITE);
    }
    lock::try_with_lock(&ctx.root, &file, || {
        let journal = history(ctx, store, board)?;
        if file
            .symlink_metadata()
            .is_ok_and(|m| m.permissions().readonly())
        {
            return Err("The journal is read-only.");
        }
        let day = careerbrew_teacher::today(&ctx.root).to_string();
        let full = journal
            .values()
            .filter(|r| r.day == day && r.attempted())
            .count()
            >= 4;
        for (index, record) in restart::returns(board) {
            let old = journal.get(&record.task);
            if old.is_some_and(Row::attempted) {
                continue;
            }
            let reason = history_rows
                .get(&index)
                .and_then(|e| outcome(&e.state))
                .unwrap_or_default();
            let same = old.filter(|o| o.index == index && o.reason == reason);
            if reason.is_empty() && (old.is_none() || same.is_some()) {
                continue;
            }
            let time = now();
            let mut row = Row {
                index,
                day: day.clone(),
                since: same.map_or(time, |o| o.since),
                reason: reason.into(),
                phase: Phase::Wait(WAIT.into()),
            };
            let why = if reason.is_empty() || !row.due(time) {
                WAIT
            } else if used {
                "Another chat used this turn."
            } else if full {
                DAILY
            } else if Instant::now() >= end {
                rules::TIME
            } else {
                match start(ctx, store, board, &mut row, end) {
                    Ok(()) => {
                        used = true;
                        continue;
                    }
                    Err(StartError::Journal(reason)) => return Err(reason),
                    Err(StartError::Wait(reason)) => reason,
                }
            };
            row.phase = Phase::Wait(why.into());
            if same.is_none_or(|o| o.phase != row.phase) {
                save(ctx, store, &row)?;
            }
        }
        Ok(())
    })
    .map_err(|_| WRITE)?
    .unwrap_or(Ok(()))
}

pub(super) fn measure(ctx: &Ctx, since: Option<NaiveDate>, today: NaiveDate, report: &mut Value) {
    for key in ["fixers", "fixers_ok", "fixers_over"] {
        report[key] = Value::Null;
    }
    report["fixers_over_reason"] = json!(BAD);
    let Some(first) = since else {
        report["fixers_over_reason"] = json!("No readable step 6 deployment date.");
        return;
    };
    let Ok(vault) = Context::from_env() else {
        report["fixers_over_reason"] = json!("Cannot open the work data store.");
        return;
    };
    let store = vault.store();
    let Ok(board) = work_board::history(ctx, &store) else {
        report["fixers_over_reason"] = json!("Cannot read work/board.jsonl.");
        return;
    };
    let Ok(rows) = history(ctx, &store, &board) else {
        return;
    };
    report_usage(
        &board,
        &rows,
        first,
        today,
        report,
        &super::work_measure::chat_reader(&ctx.root),
    );
}

pub(super) fn report_usage(
    board: &Board,
    rows: &Journal,
    first: NaiveDate,
    today: NaiveDate,
    report: &mut Value,
    read: &impl Fn(&[&str]) -> super::work_measure_chats::Reading<Value>,
) {
    let mut ids = vec![];
    let mut started = 0;
    let mut ok = 0;
    for (task, row) in rows {
        let Phase::Started(_) = &row.phase else {
            continue;
        };
        if !(first..=today).contains(&row.day.parse().expect("validated day")) {
            continue;
        }
        started += 1;
        let mut after = board.records()[row.index + 1..].iter();
        if let Some(claim) = after.find(|r| {
            r.task == *task
                && r.host != "watcher"
                && r.kind == Kind::Claim
                && clock::aware_at(&r.at).is_some_and(|t| {
                    (row.since..=row.since.saturating_add(30 * 60 * 1000))
                        .contains(&t.timestamp_millis())
                })
        }) {
            ids.push(&claim.chat);
            ok += usize::from(after.any(|r| {
                r.task == *task
                    && r.chat == claim.chat
                    && r.host != "watcher"
                    && matches!(r.kind, Kind::Finished | Kind::Handover)
            }));
        }
    }
    report["fixers"] = json!(started);
    report["fixers_ok"] = json!(ok);
    if ids.len() != started {
        report["fixers_over_reason"] =
            json!("No repair claim within 30 minutes of the saved attempt.");
        return;
    }
    match super::work_measure_chats::fixers_over(&ids, read) {
        Ok(n) => {
            report["fixers_over"] = json!(n);
            report.as_object_mut().unwrap().remove("fixers_over_reason");
        }
        Err(e) => report["fixers_over_reason"] = json!(e),
    }
}
