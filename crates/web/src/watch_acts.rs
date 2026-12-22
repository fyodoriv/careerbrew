//! `POST /api/watch/*` (#1280, `server.post`): pause, resume, stop and
//! reload the day watcher through `watch.json` and a signal, as `day/watch.py`
//! does. Every read and refusal comes before the first write. `on` with no
//! running watcher goes to Python, which owns the process it starts.

use crate::acts::canon_j;
use crate::json::{obj, J};
use crate::views::Answer;
use crate::work_views::{read_stored, truthy};
use careerbrew_reports::review::{get, Clock, Pairs};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use careerbrew_workexec::watch::day_watcher_running;
use std::time::{Duration, Instant};

const STATE: &str = "day/watch.json";
const STOP_WAIT: Duration = Duration::from_secs(10);

fn text(value: &str) -> Canon {
    Canon::Str(value.into())
}

fn set(state: &mut Pairs, key: &str, value: Canon) {
    let key = text(key);
    match state.iter_mut().find(|(held, _)| *held == key) {
        Some(slot) => slot.1 = value,
        None => state.push((key, value)),
    }
}

/// `watch.read_state()`: the stored map, with the keys an old version lacks.
fn read_state(ctx: &Context) -> Option<Pairs> {
    let stored = read_stored(ctx, STATE, false)?;
    let mut state = match stored {
        value if !truthy(&value) => vec![(text("state"), text("off"))],
        Canon::Map(pairs) => pairs,
        _ => return None,
    };
    let version = match get(&state, "version") {
        None => 1,
        Some(Canon::Int(n)) => n.to_string().parse::<i64>().ok()?,
        Some(_) => return None,
    };
    if version < 2 {
        let mut full = vec![
            (text("reloads"), Canon::Int(0.into())),
            (text("cpu_history"), Canon::List(Vec::new())),
        ];
        for (key, value) in state {
            match full.iter_mut().find(|(held, _)| *held == key) {
                Some(slot) => slot.1 = value,
                None => full.push((key, value)),
            }
        }
        state = full;
        set(&mut state, "version", Canon::Int(2.into()));
    }
    // `status()` puts its own `running` over a stored one: Python's to order.
    get(&state, "running").is_none().then_some(state)
}

/// The watcher's process id, None where `_signal` has none to signal.
fn pid(state: &Pairs) -> Option<Option<i32>> {
    match get(state, "pid") {
        None | Some(Canon::Null) => Some(None),
        Some(Canon::Int(n)) => {
            let pid = n.to_string().parse::<i32>().ok().filter(|pid| *pid >= 0)?;
            Some((pid > 0).then_some(pid))
        }
        Some(_) => None,
    }
}

/// The watcher holds its lock. A home with no lock file has no watcher, and
/// this probe leaves it that way.
fn running(ctx: &Context) -> Option<bool> {
    if !ctx.root.join("day/watch.lock").try_exists().ok()? {
        return Some(false);
    }
    day_watcher_running(&ctx.root).ok()
}

/// `_signal`: only the watcher that holds the lock gets it, so a pid left in
/// the file after a hard kill never reaches another process.
fn signal(ctx: &Context, pid: Option<i32>, number: libc::c_int) {
    let Some(pid) = pid else { return };
    if day_watcher_running(&ctx.root).ok() != Some(true) {
        return;
    }
    // SAFETY: `kill` takes two integers; `pid` is positive, so no group.
    unsafe {
        if libc::kill(pid, 0) == 0 {
            libc::kill(pid, number);
        }
    }
}

/// `watch.update_state(lambda _: fields)`, under the watcher's state lock.
fn write_state(ctx: &Context, fields: &[(&str, Canon)]) -> Option<Option<()>> {
    let lock = ctx.root.join("day/watch.state.lock");
    careerbrew_vault::lock::with_exact_lock(&lock, || {
        let mut state = read_state(ctx)?;
        for (key, value) in fields {
            set(&mut state, key, value.clone());
        }
        careerbrew_vault::write_mark::mark();
        Some(
            ctx.store()
                .write_json(&ctx.root.join(STATE), &Canon::Map(state))
                .ok(),
        )
    })
    .ok()?
}

/// The three keys of `watch.status()` that the route answers with.
fn answer(ctx: &Context) -> Option<J> {
    let state = read_state(ctx)?;
    let running = running(ctx)?;
    let mut rows = Vec::new();
    for (key, value) in &state {
        match key {
            Canon::Str(key) if key == "state" || key == "reloads" => {
                rows.push((key.as_str(), canon_j(value)?));
            }
            _ => {}
        }
    }
    rows.push(("running", J::Bool(running)));
    Some(obj(vec![("watcher", obj(rows))]))
}

pub fn post(ctx: &Context, path: &str) -> Option<Answer> {
    let action = path.rsplit('/').next()?;
    // The action first: an unknown one leaves the home as it was.
    if !matches!(action, "on" | "off" | "pause" | "resume" | "reload") {
        return None;
    }
    let running = running(ctx)?;
    let now = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
    let (fields, number) = match action {
        "on" if running => (vec![("state", text("on"))], Some(libc::SIGUSR1)),
        "off" => (vec![("state", text("off"))], Some(libc::SIGTERM)),
        "pause" => (
            vec![("state", text("paused")), ("paused_at", text(&now))],
            Some(libc::SIGUSR1),
        ),
        "resume" => (vec![("state", text("on"))], Some(libc::SIGUSR1)),
        "reload" => (Vec::new(), running.then_some(libc::SIGUSR2)),
        _ => return None,
    };
    // What `status()` reads, checked before anything changes.
    let pid = pid(&read_state(ctx)?)?;
    answer(ctx)?;
    read_stored(ctx, "day/cursors.json", false)?;
    let today = Clock::now(&ctx.root)?.at.date_naive();
    careerbrew_day::results::summary(&ctx.root, today).ok()?;
    let before = std::fs::read(ctx.root.join(STATE)).ok();
    if !fields.is_empty() && write_state(ctx, &fields)?.is_none() {
        // The write is atomic. With the file as it was, nothing changed, so
        // Python does the request and words its own error.
        if std::fs::read(ctx.root.join(STATE)).ok() == before {
            careerbrew_vault::write_mark::reset();
            return None;
        }
        return Some(Err((500, "the watcher state could not be saved".into())));
    }
    if let Some(number) = number {
        careerbrew_vault::write_mark::mark();
        signal(ctx, pid, number);
    }
    if action == "off" {
        let deadline = Instant::now() + STOP_WAIT;
        while day_watcher_running(&ctx.root).ok()? && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    day_watcher_running(&ctx.root).ok()?;
    answer(ctx).map(Ok)
}
