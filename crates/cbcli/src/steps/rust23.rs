//! Native CLI handlers owned by `rust-23` (see `steps/mod.rs`).
//!
//! `day watch on` starts the native loop (`rust28a::watch_on`, #1421).
//!
//! `day watch status` prints three texts through Python's `say`, which
//! redacts the terms of `sensitive-terms.txt` and `profile.yaml`. The
//! handler reads those terms, and the terms of installed plugins, before it
//! makes the probe lock and redacts each text the same way
//! (`steps::say_text`).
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
    match args.text("action")? {
        "on" => return super::rust28a::watch_on(args, ctx),
        "once" => {
            args.accept(&["interval"]); // Only `on` repeats.
            return super::rust28a::watch_once(ctx);
        }
        "status" => args.accept(&["interval"]),
        _ => return None,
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
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let state = careerbrew_day::watch::state(&ctx.root).ok()?;
    let mode = match state.get("state") {
        Some(value) => value.as_str()?,
        None => "None",
    };
    if !matches!(mode, "on" | "paused" | "off" | "None") {
        return None;
    }
    if state.get("version").is_some_and(|v| !v.is_u64()) {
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
    if careerbrew_day::truthy(state.get("reload_error")) {
        return None;
    }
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
    super::rust16::pin_clock(&ctx.root)?;
    let today = careerbrew_workday::today().to_string();
    let (_, summary) = super::rust17::summary(&ctx.root, &today)?;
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
    // One `say` per line.
    let mut out = say(&format!(
        "state: {mode}  running: {running}  pid: {pid}  code reloads: {reloads}"
    ));
    out.push_str(&say(&format!(
        "last cycle: {at}  added {added}  cpu {cpu} ms  memory {rss} MB"
    )));
    out.push_str(&say(&format!("today: {summary}")));
    Some(super::rust16::out(out, 0))
}
