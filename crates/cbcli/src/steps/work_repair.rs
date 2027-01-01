//! Recheck ended workers under the board lock. Never turn silence into evidence.
use super::{work_board, work_brief, work_chat, Ctx};
use careerbrew_vault::{canon::Canon, clock, store::Store, transfer::Context};
use careerbrew_workday::{
    repair::Return,
    task_board::{Board, Kind, Record},
};
use chrono::{NaiveDate, Utc};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};

// Real chat IDs must start with an ASCII letter or digit.
const WATCHER: &str = "@watcher";

pub(super) fn watcher_row(row: &Record) -> bool {
    row.host == "watcher"
        && row.chat == WATCHER
        && row.kind == Kind::Handover
        && row.process.is_none()
}

fn hand_back(
    board: &Board,
    original: &Record,
    candidate: &Return<'_>,
) -> Result<Option<Record>, String> {
    let (kind, task, number, text) = candidate.handover();
    let Some(held) = board.holder(task) else {
        return Ok(None);
    };
    if held.id != original.id
        || held.number != number
        || held.chat != candidate.chat
        || held.process != original.process
        || work_board::status(held) != "gone"
    {
        return Ok(None);
    }
    let Ok(now) = inactive(board, held, false) else {
        return Ok(None);
    };
    let answers = board
        .records()
        .iter()
        .rev()
        .find(|row| {
            row.chat == held.chat
                && row.task == task
                && row.kind.message()
                && !matches!(row.kind, Kind::Question | Kind::ReviewRequest)
        })
        .map(|row| row.id.clone());
    if board.authorize(task, WATCHER, None, kind, answers.as_deref(), true)? != number {
        return Ok(None);
    }
    Ok(Some(Record {
        id: board.next_id(),
        kind,
        task: task.into(),
        number,
        chat: WATCHER.into(),
        host: "watcher".into(),
        process: None,
        at: now.to_rfc3339(),
        text: text.into(),
        answers,
    }))
}

pub(super) fn inactive(
    board: &Board,
    held: &Record,
    restarting: bool,
) -> Result<chrono::DateTime<Utc>, &'static str> {
    let now = clock::aware().map(|t| t.to_utc()).unwrap_or_else(Utc::now);
    let changed =
        work_chat::log(&held.chat, &held.host).and_then(|p| p.metadata().ok()?.modified().ok());
    if restarting && changed.is_none() {
        return Err(careerbrew_workday::restart::FOLDER);
    }
    if changed.is_some_and(|mtime| {
        now - chrono::DateTime::<Utc>::from(mtime) < chrono::Duration::minutes(10)
    }) {
        return Err("The old chat log changed recently.");
    }
    for row in board
        .records()
        .iter()
        .rev()
        .take_while(|r| r.id != held.id)
        .filter(|r| r.chat == held.chat)
    {
        match work_board::status(row) {
            "alive" => return Err("The chat has a newer live process."),
            "gone" => (),
            _ if restarting => return Err("A newer process for this chat is not proven gone."),
            _ => (),
        }
    }
    Ok(now)
}

fn repair(ctx: &Ctx, store: &Store<'_>, returned: &mut usize, log: fn(&str)) -> Result<(), ()> {
    let path = ctx.root.join(work_board::FILE);
    if work_brief::legacy() {
        return Ok(());
    }
    if let Err(reason) = super::work_restart::work_folder(ctx) {
        log(reason);
        return Ok(());
    }
    if !path.try_exists().map_err(|_| ())? {
        return Ok(());
    }
    let settings = store
        .read_yaml(
            &ctx.root.join("settings.yaml"),
            Canon::Map(Vec::new()),
            false,
        )
        .map_err(|_| ())?;
    let settings = careerbrew_setup::value::from_canon(&settings);
    if !settings.is_object() {
        return Err(());
    }
    if let Some(enabled) = settings.get("work_repair") {
        if !enabled.as_bool().ok_or(())? {
            return Ok(());
        }
    }
    let board = work_board::history(ctx, store).map_err(|_| ())?;
    let plan = work_board::listing_plan(&board);
    for candidate in plan.returns {
        let original = board.holder(candidate.task).ok_or(())?;
        if !store.encryption_enabled() || !store.sealable(&path) {
            return Err(());
        }
        let mut changed = false;
        let result = careerbrew_vault::lock::try_with_lock(&ctx.root, &path, || {
            work_board::change(ctx, |locked| {
                let row = hand_back(locked, original, &candidate)?;
                changed = row.is_some();
                Ok((row, String::new(), 0))
            })
        })
        .map_err(|_| ())?;
        let Some(write) = result else { break };
        write.map_err(|_| ())?;
        *returned += usize::from(changed);
    }
    if settings.get("work_restart").and_then(Value::as_bool) == Some(true) {
        if let Err(reason) = super::work_restart::turn(ctx, store) {
            log(reason);
        }
    }
    Ok(())
}

pub(super) fn turn(ctx: &Ctx, store: &Store<'_>, log: fn(&str)) {
    // One warning per watcher process, including consecutive damaged turns.
    static WARNED: AtomicBool = AtomicBool::new(false);
    let mut returned = 0;
    if repair(ctx, store, &mut returned, log).is_err() && !WARNED.swap(true, Ordering::Relaxed) {
        log("watcher: cannot return tasks. Check encryption and settings, then run careerbrew work claim list.");
    }
    if returned > 0 {
        log(&format!("watcher: tasks returned {returned}"));
    }
}

fn finished(ctx: &Ctx, since: Option<NaiveDate>, today: NaiveDate) -> Result<usize, String> {
    let since = since.ok_or("no step 6 deployment date")?;
    let vault = Context::from_env().map_err(|_| "cannot read the encrypted board")?;
    let board = work_board::history(ctx, &vault.store())?;
    if board.records().is_empty() {
        return Err("no board history".into());
    }
    let zone = careerbrew_tutor::local_zone(&ctx.root);
    let mut done = std::collections::HashSet::new();
    let mut count = 0;
    // Board order survives clock corrections and ties.
    for row in board.records().iter().rev() {
        if row.kind == Kind::Finished {
            done.insert(row.task.as_str());
        } else if watcher_row(row) && done.contains(row.task.as_str()) {
            let day = clock::aware_at(&row.at)
                .ok_or("damaged board time")?
                .with_timezone(&zone)
                .date_naive();
            count += usize::from((since..=today).contains(&day));
        }
    }
    Ok(count)
}

pub(super) fn measure(ctx: &Ctx, since: Option<NaiveDate>, today: NaiveDate, report: &mut Value) {
    super::work_fixer::measure(ctx, since, today, report);
    let counts = super::work_restart::counts(ctx, since, today);
    report["restarts"] = json!(counts.map(|n| n.0));
    report["restarts_ok"] = json!(counts.map(|n| n.1));
    match finished(ctx, since, today) {
        Ok(n) => report["repairs_ok"] = json!(n),
        Err(reason) => report["repairs_ok_reason"] = json!(reason),
    }
}

#[test]
fn changed_holder_before_lock_cancels_the_return() {
    let claim = json!({"id":"b1","task":"issue:sample/one#42","number":1,
        "kind":"claim","host":"codex","chat":"a","process":{"pid":42,"started_at":"earlier"},
        "at":"2026-12-01T12:00:00Z","text":"","answers":null});
    let original: Record = serde_json::from_value(claim.clone()).unwrap();
    let candidate = Return {
        task: &original.task,
        number: 1,
        chat: "a",
        host: "codex",
        latest: None,
    };
    for kind in ["claim", "handover", "finished"] {
        let mut locked = Board::default();
        locked
            .push(serde_json::from_value(claim.clone()).unwrap())
            .unwrap();
        let mut changed = claim.clone();
        changed["id"] = "b2".into();
        changed["kind"] = kind.into();
        changed["process"]["started_at"] = "later".into();
        if kind == "handover" {
            changed["text"] = "checkpoint".into();
        }
        locked
            .push(serde_json::from_value(changed).unwrap())
            .unwrap();
        assert!(hand_back(&locked, &original, &candidate).unwrap().is_none());
    }
}

#[test]
fn quiet_repair_keeps_every_file_and_the_live_version() {
    use careerbrew_web::version::{files_version, CHANGE_DIRS};
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("records");
    fs::create_dir_all(root.join("work")).unwrap();
    let env = crate::Env {
        columns: None,
        stdout_is_terminal: false,
        caps: crate::events::Caps::from_env(|_| None),
    };
    let reg = crate::registry::Registry::load().unwrap();
    let ctx = Ctx {
        env: &env,
        root,
        reg: &reg,
        reason: Default::default(),
    };
    let key =
        careerbrew_vault::synthetic::key_for_data(&ctx.root, &dir.path().join("test.key"), true)
            .unwrap();
    let keys = |_: bool| Ok(key.trim().to_owned());
    let store = Store::new(&ctx.root, true, &keys);
    let pid = std::process::id();
    let start = super::rust28a::started_at(pid.into()).unwrap();
    let mut rows = String::new();
    for i in 1..=3 {
        let row = json!({"id":format!("b{i}"),"task":format!("issue:sample/one#{i}"),"number":1,
            "kind":"claim","host":"codex","chat":"a","process":{"pid":pid,"started_at":start},
            "at":"2026-12-01T12:00:00Z","text":"","answers":null});
        rows.push_str(&format!("{row}\n"));
    }
    fs::write(
        ctx.root.join("work/board.jsonl"),
        careerbrew_vault::seal(key.trim(), rows.as_bytes()).unwrap(),
    )
    .unwrap();
    let snapshot = || {
        (
            files_version(&ctx.root, CHANGE_DIRS),
            fs::read_dir(&ctx.root).unwrap().count(),
            fs::read_dir(ctx.root.join("work")).unwrap().count(),
        )
    };
    let before = snapshot();
    turn(&ctx, &store, |line| panic!("unexpected log: {line}"));
    assert_eq!(snapshot(), before);
}
