//! `POST /api/watch/*` (#1280, `server.post`): pause, resume, stop and
//! reload the day watcher through `watch.json` and a signal, as `day/watch.py`
//! does. Cold startup uses the same native launcher as the CLI.

use crate::acts::canon_j;
use crate::json::{obj, J};
use crate::views::Answer;
use crate::work_views::{read_stored, truthy};
use careerbrew_reports::review::{get, Clock, Pairs};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use careerbrew_workexec::watch::{day_watcher_running, signal_loop, LOOP_LOCK};
use std::time::{Duration, Instant};

const STATE: &str = "day/watch.json";

/// An unreadable result cannot confirm recovery. Keep the message private.
pub(crate) fn reload_failed(ctx: &Context) -> Option<bool> {
    let text = ctx
        .store()
        .read_text_nofollow(&ctx.root.join(STATE), false)
        .ok()?;
    let Canon::Map(state) = careerbrew_vault::json_yaml::json_read(&text).ok()? else {
        return None;
    };
    if let Some(version) = get(&state, "version") {
        crate::token::to_i64(version)?;
    }
    match get(&state, "reload_error") {
        Some(Canon::Str(reason)) => Some(!reason.trim().is_empty()),
        None | Some(Canon::Null) => Some(false),
        _ => None,
    }
}

/// Read without creating the probe lock or a key.
pub fn state_problem(ctx: &Context) -> Option<String> {
    let path = ctx.root.join(STATE);
    if std::fs::symlink_metadata(&path).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound) {
        return None;
    }
    let stored = ctx.store().read_json(&path, Canon::Null, false);
    let (key, wrong) = match stored {
        Ok(Canon::Map(ref state)) => match get(state, "version") {
            Some(v) if crate::token::to_i64(v).is_none() => {
                ("version", "version must be an integer")
            }
            _ => return None,
        },
        _ => ("state", "cannot read the watcher state"),
    };
    let place = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| careerbrew_vault::damaged::line_of(&raw, "json", &[key]))
        .map_or_else(
            || format!("item 1, key {key}"),
            |line| format!("line {line}"),
        );
    Some(careerbrew_vault::damaged::message(
        STATE,
        &place,
        wrong,
        "restore it from a backup",
    ))
}
const STOP_WAIT: Duration = Duration::from_secs(10);
/// The reply once something changed: Python must not run the request again.
const UNFINISHED: &str =
    "server error: the change started but did not finish; check it before you repeat it";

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

/// `watch.read_state()` for the web reply.
fn read_state(ctx: &Context) -> Option<Pairs> {
    // `status()` puts its own `running` over a stored one: Python's to order.
    stored_state(ctx).filter(|state| get(state, "running").is_none())
}

/// `watch.read_state()`: the stored map, with the keys an old version lacks.
fn stored_state(ctx: &Context) -> Option<Pairs> {
    let stored = read_stored(ctx, STATE, false)?;
    let mut state = match stored {
        value if !truthy(&value) => vec![(text("state"), text("off"))],
        Canon::Map(pairs) => pairs,
        _ => return None,
    };
    let version = match get(&state, "version") {
        None => 1,
        // `int()` also reads a bool, a float and number text.
        Some(value) => crate::token::to_i64(value)?,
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
    Some(state)
}

/// The watcher holds its lock. A home with no lock file has no watcher, and
/// this probe leaves it that way.
fn running(ctx: &Context) -> Option<bool> {
    if !ctx.root.join("day/watch.lock").try_exists().ok()? {
        return Some(false);
    }
    day_watcher_running(&ctx.root).ok()
}

/// `_signal`: only the live watcher loop gets it, so a pid left in the file
/// after a hard kill never reaches another process.
fn signal(ctx: &Context, number: libc::c_int) {
    signal_loop(&ctx.root, |pid| {
        // SAFETY: `kill` takes two integers; `pid` is positive, so no group.
        unsafe {
            libc::kill(pid, number);
        }
    })
}

/// `watch.update_state(lambda _: fields)`, under the watcher's state lock.
fn write_state(ctx: &Context, fields: &[(&str, Canon)]) -> Option<Option<()>> {
    let lock = ctx.root.join("day/watch.state.lock");
    careerbrew_vault::lock::with_exact_lock(&lock, || {
        let mut state = stored_state(ctx)?;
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

/// The controls `day watch` takes besides `on`.
#[derive(Clone, Copy, PartialEq)]
pub enum Control {
    Off,
    Pause,
    Resume,
    Reload,
}

/// Whether the watcher ran before resume or reload, or after off.
pub struct Done {
    pub running: bool,
}

/// `watch.stop`, `pause`, `resume` and `reload` for the command line (#2345):
/// the web route's state write and signal, with only the reads Python makes.
/// The caller has refused a folder in the loop file's place. None before any
/// write or signal; `Some(Err)` after a change.
pub fn control(ctx: &Context, control: Control) -> Option<Result<Done, ()>> {
    // Off and reload create the probe file even when there is no watcher.
    let probes = matches!(control, Control::Off | Control::Reload);
    let running = if probes {
        probe_path_ok(ctx)?;
        day_watcher_running(&ctx.root).ok()?
    } else if control == Control::Resume {
        running(ctx)?
    } else {
        false
    };
    stored_state(ctx)?;
    if control == Control::Resume && !running {
        return Some(Ok(Done { running }));
    }
    let now = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
    let (fields, number) = match control {
        Control::Off => (vec![("state", text("off"))], Some(libc::SIGTERM)),
        Control::Pause => (
            vec![("state", text("paused")), ("paused_at", text(&now))],
            Some(libc::SIGUSR1),
        ),
        Control::Resume => (vec![("state", text("on"))], Some(libc::SIGUSR1)),
        Control::Reload => (Vec::new(), running.then_some(libc::SIGUSR2)),
    };
    let before = std::fs::read(ctx.root.join(STATE)).ok();
    if !fields.is_empty() && write_state(ctx, &fields)?.is_none() {
        if std::fs::read(ctx.root.join(STATE)).ok() != before {
            return Some(Err(()));
        }
        careerbrew_vault::write_mark::reset();
        return None;
    }
    if let Some(number) = number {
        careerbrew_vault::write_mark::mark();
        signal(ctx, number);
    }
    if control != Control::Off {
        return Some(Ok(Done { running }));
    }
    wait_for_stop(ctx);
    Some(
        day_watcher_running(&ctx.root)
            .map(|running| Done { running })
            .map_err(|_| ()),
    )
}

/// The probe can open its lock file: `day` and `watch.lock` have their kinds.
fn probe_path_ok(ctx: &Context) -> Option<()> {
    let day = ctx.root.join("day");
    let lock = day.join("watch.lock");
    let ok = (!day.exists() || day.is_dir()) && (!lock.exists() || lock.is_file());
    ok.then_some(())
}

fn wait_for_stop(ctx: &Context) {
    let deadline = Instant::now() + STOP_WAIT;
    while day_watcher_running(&ctx.root).ok() == Some(true) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
}

pub fn post(ctx: &Context, path: &str) -> Option<Answer> {
    // The setup view offers Resume for a saved pause even after a reboot.
    let path = if path == "/api/watch/resume" && !running(ctx)? {
        "/api/watch/on"
    } else {
        path
    };
    if path == "/api/watch/on" {
        if let Some(problem) = state_problem(ctx).or_else(|| {
            let today = Clock::now(&ctx.root)?.at.date_naive().to_string();
            let store = ctx.store();
            crate::watch_input::saved_plan_start(&store, &ctx.root, &today)
                .or_else(|| crate::watch_input::turn(ctx, &today))
        }) {
            return Some(Err((400, problem)));
        }
    }
    let action = path.rsplit('/').next()?;
    // The action first: an unknown one leaves the home as it was.
    if !matches!(action, "on" | "off" | "pause" | "resume" | "reload") {
        return Some(Err((404, "unknown watcher action".into())));
    }
    let running = running(ctx)?;
    let now = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string();
    let (fields, number) = match action {
        "on" if running => (vec![("state", text("on"))], Some(libc::SIGUSR1)),
        "on" => (Vec::new(), None),
        "off" => (vec![("state", text("off"))], Some(libc::SIGTERM)),
        "pause" => (
            vec![("state", text("paused")), ("paused_at", text(&now))],
            Some(libc::SIGUSR1),
        ),
        "resume" => (vec![("state", text("on"))], Some(libc::SIGUSR1)),
        "reload" => (Vec::new(), running.then_some(libc::SIGUSR2)),
        _ => return None,
    };
    // Python words the refusal of a folder in the loop file's place (#1498).
    if ctx.root.join(LOOP_LOCK).is_dir() {
        return None;
    }
    // What `status()` reads, checked before anything changes. No action
    // reads the saved pid: only the live loop's own file names one.
    answer(ctx)?;
    read_stored(ctx, "day/cursors.json", false)?;
    let today = Clock::now(&ctx.root)?.at.date_naive();
    careerbrew_day::results::summary(&ctx.root, today).ok()?;
    if action == "on" && !running {
        if std::env::var("CAREERBREW_ROUTE_DAY_WATCH")
            .is_ok_and(|mode| mode.trim().eq_ignore_ascii_case("python"))
        {
            return None;
        }
        let repo = careerbrew_vault::checkout::root();
        let status = std::process::Command::new(crate::actions_run::native_bin()?)
            .arg("__day-watch-start")
            .env("CAREERBREW_HOME", &ctx.root)
            .env("CAREERBREW_NATIVE_REPO", repo)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .ok()?;
        return match status.code() {
            Some(64) => None,
            Some(0) => Some(answer(ctx).ok_or_else(|| (500, UNFINISHED.into()))),
            _ => Some(Err((500, UNFINISHED.into()))),
        };
    }
    let before = std::fs::read(ctx.root.join(STATE)).ok();
    if !fields.is_empty() && write_state(ctx, &fields)?.is_none() {
        // The write is atomic. With the file as it was, nothing changed, so
        // Python does the request and words its own error.
        let unchanged = std::fs::read(ctx.root.join(STATE)).ok() == before;
        if unchanged {
            careerbrew_vault::write_mark::reset();
        }
        return unsaved(unchanged);
    }
    if let Some(number) = number {
        careerbrew_vault::write_mark::mark();
        signal(ctx, number);
    }
    if action == "off" {
        wait_for_stop(ctx);
    }
    let changed = !fields.is_empty() || number.is_some();
    match day_watcher_running(&ctx.root)
        .ok()
        .and_then(|_| answer(ctx))
    {
        Some(body) => Some(Ok(body)),
        None if changed => Some(Err((500, UNFINISHED.into()))),
        None => None,
    }
}

/// A write that failed. With the file as it was, Python does the request and
/// words its own error. Another writer's change means it must not.
fn unsaved(unchanged: bool) -> Option<Answer> {
    (!unchanged).then(|| Err((500, UNFINISHED.into())))
}

#[cfg(test)]
mod tests {
    use super::unsaved;

    #[test]
    fn a_failed_save_over_a_changed_file_answers_a_server_error() {
        assert!(unsaved(true).is_none());
        let Some(Err((code, message))) = unsaved(false) else {
            panic!("a reply");
        };
        assert_eq!(code, 500);
        assert!(message.starts_with("server error: "), "{message}");
    }
}
