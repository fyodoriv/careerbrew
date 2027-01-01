//! Native CLI handlers owned by `rust-23` (see `steps/mod.rs`).
//!
//! `day watch on` starts the native loop (`rust28a::watch_on`, #1421).
//!
//! `day watch status` prints each line through the equivalent of Python's `say`, which
//! redacts the terms of `sensitive-terms.txt` and `profile.yaml`. The
//! handler reads those terms, and the terms of installed plugins, before it
//! makes the probe lock and redacts each text the same way
//! (`steps::say_text`).
#[path = "watch_damage.rs"]
pub(super) mod watch_damage;

use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust23.rs`.
pub const COMMANDS: &[&str] = &["day.watch"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-23",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    match name {
        "day.watch" => day_watch(args, ctx),
        _ => None,
    }
}

/// Read the last cycle and today's result counts before creating the probe
/// lock. A lock conflict means a running watcher, irrespective of its pid.
fn day_watch(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    use careerbrew_vault::canon::Canon;
    use careerbrew_web::watch_acts::Control;
    let action = args.text("action")?;
    // Before any write: a folder where the loop's pid file goes (#1498).
    if matches!(action, "on" | "off" | "pause" | "resume" | "reload") {
        let path = ctx.root.join(careerbrew_workexec::watch::LOOP_LOCK);
        if path.is_dir() {
            let message = format!(
                "{} is a folder: remove it, then repeat the command",
                path.display()
            );
            return ctx.python_error("day.watch", "runtimeerror", &message);
        }
    }
    let control = |control| {
        args.accept(&["interval"]); // Only `on` repeats.
        day_control(ctx, control)
    };
    match action {
        "off" => return control(Control::Off),
        "pause" => return control(Control::Pause),
        "resume" => return control(Control::Resume),
        "reload" => return control(Control::Reload),
        "on" => return super::rust28a::watch_on(args, ctx),
        "once" => {
            args.accept(&["interval"]); // Only `on` repeats.
            return super::rust28a::watch_once(ctx);
        }
        "status" => args.accept(&["interval"]),
        _ => return None,
    }
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    if let Some(problem) = careerbrew_web::watch_input::plugin_lock(&context.store(), &ctx.root) {
        return Some(watch_damage::stop(problem));
    }
    // Read before the probe lock is made: this refusal must come first.
    let terms = ctx.say_terms()?;
    let say = |text: &str| super::say_text(text, &terms);
    let day = ctx.root.join("day");
    if day.exists() && !day.is_dir() {
        return None;
    }
    let path = day.join("watch.lock");
    if path.exists() && !path.is_file() {
        return None;
    }
    let store = context.store();
    let state = careerbrew_day::watch::state(&ctx.root).ok()?;
    let mode = match state.get("state") {
        Some(value) => value.as_str()?,
        None => "None",
    };
    if !matches!(mode, "on" | "paused" | "off" | "None") {
        return None;
    }
    let pid = match state.get("pid") {
        None | Some(serde_json::Value::Null) => "None".to_owned(),
        Some(v) => v.as_u64()?.to_string(),
    };
    let reloads = match state.get("reloads") {
        None => 0,
        Some(v) => v.as_u64()?,
    };
    // Only the watcher's own diagnostics are safe to repeat from disk.
    let reload_error = match state.get("reload_error") {
        value if !careerbrew_day::truthy(value) => None,
        Some(value) => match value.as_str()? {
            known @ ("the updated code failed its import check; still running the previous version"
            | "the updated binary cannot run the watcher; still running the previous version"
            | "the updated binary did not start; still running the previous version") => Some(known),
            _ => return None,
        },
        None => None,
    };
    let last = &state["last_cycle"];
    if !last.is_null() && !last.is_object() {
        return None;
    }
    let number = |key: &str| match last.get(key) {
        None => Some("-".to_owned()),
        Some(n) if n.is_number() => Some(n.to_string()),
        _ => None,
    };
    let at = match last.get("at") {
        Some(v) => {
            let text = v.as_str()?;
            careerbrew_day::parse_iso(text)?;
            text
        }
        None => "-",
    };
    let (added, cpu, rss) = (number("added")?, number("cpu_ms")?, number("rss_mb")?);
    store
        .read_json(&day.join("cursors.json"), Canon::Null, false)
        .ok()?;
    // The saved standup date is the one in the standup zone.
    let standup_today = careerbrew_day::standup::cfg(&ctx.root).and_then(|cfg| {
        let tz = careerbrew_career::when::zone(&cfg.tz).ok()?;
        let now = super::rust18::py_now(ctx)?;
        Some(
            careerbrew_career::when::into(&now, tz)
                .date_naive()
                .to_string(),
        )
    });
    super::rust16::pin_clock(&ctx.root)?;
    let today = careerbrew_workday::today().to_string();
    let summary = match super::rust17::summary("day.watch", ctx, &today)? {
        Ok(summary) => summary,
        Err(refused) => return Some(refused),
    };
    let summary = if summary.is_empty() {
        "nothing yet"
    } else {
        &summary
    };
    let running = match careerbrew_workexec::watch::day_watcher_running(&ctx.root) {
        Ok(true) => "True",
        Ok(false) => "False",
        Err(_) => {
            return Some(super::rust16::out(
                say("error: cannot check watcher lock (breaks US-26)"),
                1,
            ))
        }
    };
    let stopped = mode == "paused" && running == "False";
    let mode = if stopped { "stopped" } else { mode };
    // One `say` per line.
    let mut out = say(&format!(
        "state: {mode}  running: {running}  pid: {pid}  code reloads: {reloads}"
    ));
    if mode == "on" && running == "False" {
        out.push_str(&say(
            "The watcher is on, but no process runs it. Run `careerbrew day watch on` to start it.",
        ));
    }
    if stopped {
        out.push_str(&say(
            "No process holds the watcher lock. Run `careerbrew day watch on` to restart it. This also ends the pause.",
        ));
    } else if let Some(error) = reload_error {
        out.push_str(&say(&format!("last update: {error}")));
    }
    out.push_str(&say(&format!(
        "last cycle: {at}  added {added}  cpu {cpu} ms  memory {rss} MB"
    )));
    out.push_str(&say(&format!("today: {summary}")));
    if let Some(line) = standup_line(&state, standup_today.as_ref().unwrap_or(&today)) {
        out.push_str(&say(&line));
    }
    Some(super::rust16::out(out, 0))
}

/// Today's standup page, when the watcher handled one (#100). Only the
/// watcher's own reasons are repeated from disk.
fn standup_line(state: &serde_json::Value, today: &str) -> Option<String> {
    let text = |name: &str| state.get(name).and_then(serde_json::Value::as_str);
    if text("standup_day")? != today {
        return None;
    }
    let shown = match text("standup_page")? {
        "built" => "built (out/standup.html)".to_owned(),
        "failed" => "not built yet; run careerbrew work standup".to_owned(),
        "missed" => {
            let reason = text("standup_reason").filter(|r| {
                r.starts_with("the standup ended at ") || r.starts_with("the page build failed ")
            })?;
            format!("missed ({reason})")
        }
        _ => return None,
    };
    Some(format!("standup page: {shown}"))
}

/// `day watch off|pause|resume|reload` (#2345).
fn day_control(ctx: &Ctx, control: careerbrew_web::watch_acts::Control) -> Option<Outcome> {
    use careerbrew_web::watch_acts::{self, Control};
    // The lines print through `say`: read the terms before any change.
    let terms = ctx.say_terms()?;
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let (line, code) = match watch_acts::control(&context, control)? {
        Err(()) => (
            "error: the watcher control started but did not finish; check careerbrew day watch status"
                .to_owned(),
            1,
        ),
        Ok(done) if control == Control::Resume && !done.running => (
            "error: the watcher is not running. Run careerbrew day watch on".to_owned(),
            1,
        ),
        Ok(done) => {
            let line = match control {
                Control::Off => format!(
                    "day watcher off (still running: {})",
                    if done.running { "True" } else { "False" }
                ),
                Control::Pause => "day watcher paused; it finishes the source in flight, then waits. Resume: careerbrew day watch resume".to_owned(),
                Control::Resume => "day watcher resumed from its last checkpoint".to_owned(),
                Control::Reload if done.running => "watcher asked to load the current code at the next safe point (state, pause, and results are kept)".to_owned(),
                Control::Reload => "watcher is not running; `careerbrew day watch on` starts it with the current code".to_owned(),
            };
            (line, 0)
        }
    };
    Some(super::rust16::out(super::say_text(&line, &terms), code))
}
