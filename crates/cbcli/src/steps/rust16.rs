//! Native CLI handlers owned by `rust-16` (see `steps/mod.rs`): the work
//! day's wrap-up control (`day wrap`), its question records (`day
//! question list`, `day question close`), the watch loop's records (`day
//! loop status`, `add`, `stop`, `end`, and dispatch of supported passes) and
//! the step history (`day history`, only in a home that holds nothing else
//! its plan could read), and closing a promise or recording one of its
//! steps (`work promise done`, `dropped` and `step`, only in a
//! data folder whose `work/projects.yaml` is exactly what PyYAML's
//! `safe_dump` writes for the value read back), a promise scan that tracks
//! nothing new (`work promise scan`), and `work promise add`: its errors,
//! and (#291) a new record in such a folder when any due day is a plain
//! `YYYY-MM-DD` (the record gets a fresh random `incarnation_id`, as
//! Python's does), and (wave 8) the next-day
//! handoff (`day handoff show`, with text hidden and the live promise
//! items; `add` and `done` in a plaintext data folder, and their errors;
//! `done promise-<name>` closes the promise as `work promise done` does),
//! and (wave 9) `day next` and `day plan` in a home that holds
//! only settings, logs and that day's plan: no calendar, task, project,
//! goal, evidence, feed or result file (see `planner_home`).
//!
//! Each handler calls the `careerbrew_workexec` / `careerbrew_workday`
//! component and follows the recorded CLI output, with each `say` text redacted
//! as Python does it (`Said`). `day history` and `day question list` print
//! the full form where business data shows (a terminal with no plugin,
//! #1420). The others refuse with exit 64 before any write when:
//! - Python's `may_show_business()` could be true where the output depends
//!   on it (stdout is a terminal, or a plugin grants it), or the command
//!   needs a team setting or plugin operation outside the native path,
//! - the redaction terms cannot be read, or a reader's `say` texts are not
//!   known and redact differently as one piece,
//! - the clock or time zone is a form the components would read
//!   differently from `calendar.now()` (see `pin_clock`),
//! - a stored value has a type Python would treat differently, or
//! - a component returns an error Python does not print as `error: ...`.
//!
//! The helpers marked `pub(crate)` are shared with `rust17`.
#[path = "rust16_suggest.rs"]
mod suggest;
#[path = "rust16_watch.rs"]
mod watch_dispatch;
use super::{Ctx, Said};
use super::{DayRead, DayStage as Stage};
use crate::args::Parsed;
use crate::handover::blame;
use crate::Outcome;
use careerbrew_day::inbox;
use std::io::ErrorKind;
use std::path::Path;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust16.rs`.
pub const COMMANDS: &[&str] = &[
    "day.wrap",
    "day.question.list",
    "day.question.close",
    "day.loop",
    "day.history",
    "work.promise.done",
    "work.promise.dropped",
    "work.promise.step",
    "work.promise.scan",
    "work.promise.add",
    "day.accept",
    "day.dismiss",
    "day.answer",
    "day.reopen",
    "day.suggest",
    "day.suggestions",
    "day.accept-all",
    "day.dismiss-all",
    "day.handoff",
    "day.next",
    "day.plan",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-16",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
///
/// Each `say` text is redacted as Python does it. The terms are read first,
/// so that this refusal comes before any write.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name == "day.question.close" {
        ctx.terminal_write()?;
    }
    let started = std::time::Instant::now();
    let promise_write = name.starts_with("work.promise.");
    let checked_loop = name == "day.loop"
        && matches!(
            args.text("action"),
            Some("status" | "add" | "stop" | "pass")
        );
    let checked_plugin = checked_loop
        || promise_write
        || matches!(
            name,
            "day.wrap" | "day.suggest" | "day.suggestions" | "day.accept-all" | "day.dismiss-all"
        );
    if checked_plugin && ctx.plugins_present() {
        // A lock with no plugin folder: a promise write stays with Python.
        if ctx.incomplete_feed_plugins() || (promise_write && !ctx.root.join("plugins").is_dir()) {
            return None;
        }
        careerbrew_setup::plugins::effective_policy()
            .ok()?
            .get("agent_may_read_business")?
            .as_bool()?;
    }
    // These three actions return a redacted confirmation before Python's
    // business-visible promise list. Check the terminal before any lock.
    if matches!(
        name,
        "work.promise.done" | "work.promise.dropped" | "work.promise.step"
    ) {
        ctx.terminal_write()?;
    }
    if matches!(name, "day.history" | "day.wrap" | "day.next" | "day.plan")
        && super::rust28c::plugin_folder_missing(ctx)
    {
        return None;
    }
    let uses_visibility = matches!(
        name,
        "day.question.list"
            | "day.question.close"
            | "day.history"
            | "day.handoff"
            | "day.plan"
            | "day.next"
    );
    if !checked_plugin && !uses_visibility {
        ctx.business_visibility()?;
    }
    if matches!(name, "day.next" | "day.plan") {
        team_work_hours(ctx)?;
    }
    // Validate the team file before the inbox lock. Competency answers
    // apply its defaults under the saved settings.
    if name == "day.answer" && ctx.plugins_present() {
        ctx.team_layers()?;
    }
    let terms = ctx.say_terms()?;
    let json = args.flag("json");
    // One `say` text: a note after a write, or an `error:` line.
    let one = |outcome: Outcome| super::said(outcome, &terms, Said::One);
    match name {
        "day.wrap" => printed(wrap(args, ctx)?, &terms, json, Said::One),
        "day.question.list" => logged(
            "day.question",
            printed(question_list(args, ctx)?, &terms, json, Said::Unknown)?,
            ctx,
            started,
        ),
        "day.question.close" => logged(
            "day.question",
            one(question_close(args, ctx)?)?,
            ctx,
            started,
        ),
        "day.loop" => day_loop(args, ctx, &terms),
        // Its two empty lock files are the ones Python makes, so a refusal
        // after them changes nothing.
        "day.history" => printed(history(args, ctx)?, &terms, json, Said::Unknown),
        "work.promise.done" => logged(
            "work.promise",
            one(promise_close(args, ctx, "done")?)?,
            ctx,
            started,
        ),
        "work.promise.dropped" => logged(
            "work.promise",
            one(promise_close(args, ctx, "dropped")?)?,
            ctx,
            started,
        ),
        "work.promise.step" => logged("work.promise", one(promise_step(args, ctx)?)?, ctx, started),
        "work.promise.scan" => logged("work.promise", one(promise_scan(ctx)?)?, ctx, started),
        "work.promise.add" => logged("work.promise", one(promise_add(args, ctx)?)?, ctx, started),
        "day.accept" | "day.dismiss" | "day.answer" | "day.reopen" => {
            day_decide(name, args, ctx, &terms, started)
        }
        "day.suggest" => suggest::run(args, ctx, &terms),
        "day.suggestions" => super::said(inbox_suggestions(args, ctx)?, &terms, Said::Unknown),
        "day.accept-all" | "day.dismiss-all" => day_group(name, args, ctx, &terms),
        "day.handoff" => handoff(args, ctx, &terms),
        // Each step line is one `say` text.
        "day.next" | "day.plan" => {
            // The planner reads no naive time that the clock skips.
            if skipped_pin(&ctx.root) {
                pin_clock(&ctx.root)?;
            }
            let outcome = if name == "day.next" {
                day_next(ctx)
            } else {
                day_plan(args, ctx, started)
                    .map(|out| super::project_levels::under_plan(ctx, args.text("date"), out))
            };
            super::said(
                outcome.or_else(|| {
                    careerbrew_vault::write_mark::started().then(|| {
                        fail(
                            "could not complete the plan after reading the calendar",
                            "US-24",
                        )
                    })
                })?,
                &terms,
                Said::One,
            )
        }
        _ => None,
    }
}

/// An outcome as Python prints it: an `error:` line (exit 2) is one `say`
/// text, a `--json` text is a plain `print`, and any other text has the
/// form `how`.
pub(crate) fn printed(
    outcome: Outcome,
    terms: &[String],
    json: bool,
    how: Said,
) -> Option<Outcome> {
    if outcome.code == 2 {
        return super::said(outcome, terms, Said::One);
    }
    if json {
        return Some(outcome);
    }
    super::said(outcome, terms, how)
}

/// Appends the `cli.run` row under Python's command name and turns off the
/// one `main` would append. `cli.main` names a nested command by its first
/// two words (`day.question`, `work.promise`), not by the route key.
pub(crate) fn logged(
    command: &str,
    outcome: Outcome,
    ctx: &Ctx,
    started: std::time::Instant,
) -> Option<Outcome> {
    let ms = started.elapsed().as_millis() as u64;
    crate::events::emit_command(&ctx.env.caps, command, outcome.code == 0, ms);
    Some(Outcome {
        emit_event: false,
        ..outcome
    })
}

// ---------- shared helpers (also used by rust17) ----------

/// `serde_json::Value`, named through a public alias of a domain crate:
/// this crate does not depend on `serde_json` directly.
pub(crate) type Value =
    <<careerbrew_sources::connectors::Fetch<'static> as ReturnOf>::R as OkOf>::T;

pub(crate) trait ReturnOf {
    type R;
}

impl<R> ReturnOf for &'static mut dyn FnMut(&str) -> R {
    type R = R;
}

pub(crate) trait OkOf {
    type T;
}

impl<T, E> OkOf for Result<T, E> {
    type T = T;
}

pub(crate) fn out(stdout: String, code: i32) -> Outcome {
    Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    }
}

fn team_work_hours(ctx: &Ctx) -> Option<bool> {
    if !ctx.plugins_present() {
        return Some(false);
    }
    let layers = ctx.team_layers()?;
    Some(
        ["work_start", "work_end", "work_days", "work_wrap_minutes"]
            .iter()
            .any(|key| layers.contains_key(*key)),
    )
}

/// The selected team's work hours, under the owner's own settings.
fn add_team_hours(ctx: &Ctx, settings: &mut Value) -> Option<()> {
    if !ctx.plugins_present() {
        return Some(());
    }
    let layers = ctx.team_layers()?;
    if settings.is_null() {
        *settings = serde_json::json!({});
    }
    let map = settings.as_object_mut()?;
    for key in ["work_start", "work_end", "work_days", "work_wrap_minutes"] {
        if let Some((value, _)) = layers.get(key) {
            map.entry(key.to_owned())
                .or_insert_with(|| careerbrew_setup::value::from_canon(value));
        }
    }
    Some(())
}

/// True when Python's `may_show_business()` is false for sure: no terminal
/// stdout and no business grant. The caller still redacts what it prints.
pub(crate) fn business_hidden(ctx: &Ctx) -> bool {
    ctx.business_visibility() != Some(true)
}

fn digits(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.iter().all(u8::is_ascii_digit)
}

/// `YYYY-MM-DD` with digits only (a valid date is checked separately).
pub(crate) fn day_form(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 10
        && digits(&b[0..4])
        && b[4] == b'-'
        && digits(&b[5..7])
        && b[7] == b'-'
        && digits(&b[8..10])
}

/// `HH:MM` from 00:00 to 23:59.
fn clock_form(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 5
        && digits(&b[0..2])
        && b[2] == b':'
        && digits(&b[3..5])
        && (b[0] < b'2' || (b[0] == b'2' && b[1] <= b'3'))
        && b[3] <= b'5'
}

/// The stamp forms both `datetime.fromisoformat` and the components read
/// the same way: `YYYY-MM-DDTHH:MM`, optional `:SS` and `.ffffff`, then
/// nothing (naive) or, after seconds, `Z` or `+HH:MM`. Some(true) when it
/// has an offset.
pub(super) fn stamp_form(text: &str) -> Option<bool> {
    let b = text.as_bytes();
    if b.len() < 16 || !day_form(text.get(..10)?) || b[10] != b'T' {
        return None;
    }
    if !(digits(&b[11..13]) && b[13] == b':' && digits(&b[14..16])) {
        return None;
    }
    // Python refuses an impossible date or time, and overflows when a time
    // on the first or last day moves to another offset.
    let day = chrono::NaiveDate::parse_from_str(text.get(..10)?, "%Y-%m-%d").ok()?;
    let first = chrono::NaiveDate::from_ymd_opt(1, 1, 1)?;
    let last = chrono::NaiveDate::from_ymd_opt(9999, 12, 31)?;
    let at_most = |from: usize, max: &[u8]| &b[from..from + 2] <= max;
    if day <= first || day >= last || !at_most(11, b"23") || !at_most(14, b"59") {
        return None;
    }
    let mut rest = &b[16..];
    let mut seconds = false;
    if rest.first() == Some(&b':') {
        if rest.len() < 3 || !digits(&rest[1..3]) || &rest[1..3] > b"59".as_slice() {
            return None;
        }
        rest = &rest[3..];
        seconds = true;
        if rest.first() == Some(&b'.') {
            if rest.len() < 7 || !digits(&rest[1..7]) {
                return None;
            }
            rest = &rest[7..];
        }
    }
    match rest {
        [] => Some(false),
        b"Z" if seconds => Some(true),
        [sign, h1, h2, b':', m1, m2]
            if seconds
                && (*sign == b'+' || *sign == b'-')
                && digits(&[*h1, *h2, *m1, *m2])
                && [*h1, *h2] <= *b"23"
                && [*m1, *m2] <= *b"59" =>
        {
            Some(true)
        }
        _ => None,
    }
}

/// `calendar.now()` for the current `CAREERBREW_NOW`, as (RFC 3339 text,
/// the local day, the UTC offset in seconds), or None when it panics (a
/// date or local time that does not exist).
pub(super) fn local_now(root: &Path) -> Option<(String, String, i32)> {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let got = std::panic::catch_unwind(|| {
        let at = careerbrew_teacher::now_local(root);
        // Microseconds at most, as `stamp_form` reads a pin back.
        let parts = if at.timestamp_subsec_nanos() == 0 {
            chrono::SecondsFormat::Secs
        } else {
            chrono::SecondsFormat::Micros
        };
        (
            at.to_rfc3339_opts(parts, false),
            at.date_naive().to_string(),
            at.offset().local_minus_utc(),
        )
    })
    .ok();
    std::panic::set_hook(hook);
    got
}

/// A pinned time without a zone becomes local time. None for a pin that
/// is not a time: Python answers that with its own error.
pub(crate) fn pin_naive_clock(root: &Path) -> Option<()> {
    let pin = match careerbrew_vault::clock::read() {
        Ok(pin) if !pin.is_empty() => pin,
        Ok(_) | Err(std::env::VarError::NotPresent) => return Some(()),
        Err(_) => return None,
    };
    if stamp_form(&pin)? {
        careerbrew_vault::clock::aware_at(&pin)?;
    } else {
        pin_clock(root)?;
    }
    Some(())
}

/// `settings.yaml` as Python `local_tz()` can read it: empty or a map, whose
/// `timezone`, if set, names the zone the components use.
pub(super) fn zone_settings(root: &Path) -> Option<Value> {
    let settings: Value =
        careerbrew_projects::read_yaml(root, "settings.yaml", Default::default()).ok()?;
    if !(settings.is_null() || settings.is_object()) {
        return None;
    }
    if let Some(zone) = settings.get("timezone").filter(|zone| !zone.is_null()) {
        let name = zone.as_str()?;
        if !name.is_empty() && careerbrew_tutor::local_zone(root).name() != name {
            return None;
        }
    }
    Some(settings)
}

/// Pins the components' clock to `calendar.now()` for a command that reads
/// one instant: the local time and its offset, a clock-change day included.
/// A pin with an offset stays. None for a pin that is not a time, or a
/// `timezone` setting that names no zone.
pub(crate) fn pin_local_clock(root: &Path) -> Option<()> {
    zone_settings(root)?;
    match careerbrew_vault::clock::read() {
        Ok(pin) if !pin.is_empty() => {
            if stamp_form(&pin)? {
                careerbrew_vault::clock::aware_at(&pin)?;
                std::env::set_var("CAREERBREW_VERSION", crate::events::version());
                return Some(());
            }
        }
        Ok(_) | Err(std::env::VarError::NotPresent) => {}
        Err(_) => return None,
    }
    let (now, _, _) = local_now(root)?;
    export_now(now);
    std::env::set_var("CAREERBREW_VERSION", crate::events::version());
    Some(())
}

/// The `CAREERBREW_NOW` that this process exported while the caller had given
/// no time. Scope: one process. A command exports its own start time for the
/// components, and a later step must not take that for the caller's time.
static OWN_CLOCK: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn own_clock() -> std::sync::MutexGuard<'static, Option<String>> {
    OWN_CLOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Exports the command's clock, and records whether the time is ours.
pub(super) fn export_now(now: String) {
    let caller = caller_gave_clock();
    *own_clock() = (!caller).then(|| now.clone());
    std::env::set_var("CAREERBREW_NOW", now);
}

/// True when `CAREERBREW_NOW` holds a time that the caller gave.
pub(crate) fn caller_gave_clock() -> bool {
    careerbrew_vault::clock::text().is_some()
        && own_clock().as_deref().map(std::ffi::OsStr::new)
            != careerbrew_vault::clock::raw().as_deref()
}

fn restore_now(pinned: Option<&str>) {
    match pinned {
        Some(text) => std::env::set_var("CAREERBREW_NOW", text),
        None => std::env::remove_var("CAREERBREW_NOW"),
    }
}

/// `pin_clock`'s refusals, with `CAREERBREW_NOW` left as it was.
pub(super) fn keeping_clock<T>(check: impl FnOnce() -> T) -> T {
    let pinned = careerbrew_vault::clock::raw();
    let found = check();
    match pinned {
        Some(text) => std::env::set_var("CAREERBREW_NOW", text),
        None => std::env::remove_var("CAREERBREW_NOW"),
    }
    found
}

/// Pins the components' clock to `calendar.now()`, and returns the
/// settings (`settings.yaml`, Null when missing).
///
/// The components read `CAREERBREW_NOW` only as RFC 3339 (else the UTC wall
/// clock), while Python reads a naive pin, and the wall clock, in the
/// `timezone` setting or the machine's zone. This resolves the local time
/// as Python does (`careerbrew_teacher::now_local`) and exports it as RFC
/// 3339, so every component call in this run sees that instant and offset,
/// on a clock-change day too. It refuses (None) on a pin form or a zone
/// that the two sides could read differently. It also exports the
/// package version the components stamp on their event rows.
pub(crate) fn pin_clock(root: &Path) -> Option<Value> {
    let settings = zone_settings(root)?;
    if let Ok(pin) = careerbrew_vault::clock::read() {
        stamp_form(&pin)?;
    }
    let (now, _, _) = local_now(root)?;
    export_now(now);
    std::env::set_var("CAREERBREW_VERSION", crate::events::version());
    Some(settings)
}

/// Python's `json.dumps` (default separators, `ensure_ascii`) of a value
/// read from a JSON file. None for a value whose spelling could differ (a
/// float, or an object with more than one key).
pub(crate) fn py_json(value: &Value, out: &mut String) -> Option<()> {
    if value.is_null() {
        out.push_str("null");
    } else if let Some(b) = value.as_bool() {
        out.push_str(if b { "true" } else { "false" });
    } else if let Some(s) = value.as_str() {
        crate::render::py_string(s, out);
    } else if value.is_i64() || value.is_u64() {
        out.push_str(&value.to_string());
    } else if let Some(items) = value.as_array() {
        out.push('[');
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            py_json(item, out)?;
        }
        out.push(']');
    } else {
        // Anything else but an object is a float.
        let map = value.as_object()?;
        // This map's keys come back sorted; `json.loads` keeps the file's
        // order, so only an object with one key is spelled the same.
        if map.len() > 1 {
            return None;
        }
        out.push('{');
        for (i, (key, item)) in map.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            crate::render::py_string(key, out);
            out.push_str(": ");
            py_json(item, out)?;
        }
        out.push('}');
    }
    Some(())
}

/// The `error: <msg> (breaks <story>)` line and exit 2 of `_workday_fail`
/// (and `cmd_work_promise`).
pub(crate) fn fail(message: &str, story: &str) -> Outcome {
    out(format!("error: {message} (breaks {story})\n"), 2)
}

// ---------- day wrap ----------

pub(super) fn wrap_clock_form(text: &str) -> bool {
    matches!(
        careerbrew_workexec::parse_iso(&format!("2000-01-01T{text}")),
        Some(careerbrew_workexec::Stamp::Naive(_))
    )
}

fn check_wrap_clock(root: &Path, settings: &Value, writing: bool) -> Option<()> {
    // `int(config.get("work_wrap_minutes"))` and
    // `time.fromisoformat(str(config.get("work_end")))`: only the forms the
    // component reads the same way.
    // A value far from a day's length overflows Python's `timedelta` or
    // `datetime` (a traceback) where chrono still computes a stamp.
    if let Some(minutes) = settings.get("work_wrap_minutes") {
        if minutes.as_i64()?.unsigned_abs() > 1_000_000 {
            return None;
        }
    }
    if let Some(end) = settings.get("work_end") {
        if !wrap_clock_form(end.as_str()?) {
            return None;
        }
    }
    let day = careerbrew_workday::today();
    let data = careerbrew_workexec::day_data(root, day).ok()?;
    // The day file is written back whole: a float could be spelled differently.
    if writing && has_float(&careerbrew_setup::value::to_canon(&data)) {
        return None;
    }
    if let Some(control) = data.get("wrap_control") {
        if careerbrew_projects::truthy(Some(control)) {
            if !control.is_object() {
                return None;
            }
            if let Some(chosen) = control.get("at") {
                let chosen = chosen.as_str()?;
                if !chosen.is_empty() && !wrap_clock_form(chosen) {
                    return None;
                }
            }
        }
    }
    Some(())
}

fn wrap(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let at = args.text("at");
    let hold = args.flag("hold");
    // argparse's mutually exclusive group prints usage and exits 2.
    if at.is_some() && hold {
        return None;
    }
    let root = ctx.root.as_path();
    let settings = pin_clock(root)?;
    // Before the clock check, which reads the same record.
    let today = careerbrew_workday::now().date_naive();
    if super::rust15::end_first::records_readable(root, today, false) == Some(false) {
        return Some(fail(watch_dispatch::DAMAGED_DAY, "US-106"));
    }
    check_wrap_clock(root, &settings, at.is_some() || hold)?;
    // Read-only first, so a refusal never follows the write.
    careerbrew_workexec::end::view(root, careerbrew_workday::now()).ok()?;
    let got = match careerbrew_workexec::end::control(root, at.unwrap_or(""), hold) {
        Ok(got) => got,
        Err(error) if error.class == "ValueError" => return Some(fail(&error.message, "US-106")),
        Err(_) => return None,
    };
    let text = |key: &str| got.get(key).and_then(Value::as_str).map(str::to_owned);
    let (wrap_at, phase, end_at) = (text("at")?, text("phase")?, text("end_at")?);
    let held = got.get("hold").and_then(Value::as_bool)?;
    // An unreadable session store never stops the wrap-up clock.
    let unsaved = careerbrew_sessions::sessions::unsaved(root).unwrap_or_default();
    let mut stdout = String::new();
    if args.flag("json") {
        stdout.push_str("{\"at\": ");
        crate::render::py_string(&wrap_at, &mut stdout);
        stdout.push_str(", \"phase\": ");
        crate::render::py_string(&phase, &mut stdout);
        stdout.push_str(", \"command\": ");
        crate::render::py_string(careerbrew_workexec::end::COMMAND, &mut stdout);
        stdout.push_str(if held {
            ", \"hold\": true, \"end_at\": "
        } else {
            ", \"hold\": false, \"end_at\": "
        });
        crate::render::py_string(&end_at, &mut stdout);
        if !unsaved.is_empty() {
            stdout.push_str(", \"handoff_missing\": [");
            for (n, id) in unsaved.iter().enumerate() {
                if n > 0 {
                    stdout.push_str(", ");
                }
                crate::render::py_string(id, &mut stdout);
            }
            stdout.push(']');
        }
        stdout.push_str("}\n");
    } else if held {
        stdout.push_str("wrap-up: held; automatic wrap-up and clock ending are paused. Resume with careerbrew day wrap --at HH:MM, or explicitly end now with careerbrew day end.\n");
    } else {
        stdout.push_str(&format!(
            "wrap-up: {}; end {}. Explicit careerbrew day end ends now, including while held.\n",
            wrap_at.get(11..16)?,
            end_at.get(11..16)?
        ));
    }
    if !args.flag("json") {
        for id in &unsaved {
            stdout.push_str(&careerbrew_sessions::sessions::rebuild_line(id));
            stdout.push('\n');
        }
    }
    Some(out(stdout, 0))
}

pub(crate) use careerbrew_vault::canon::Canon;

/// True when a value holds a float anywhere: Python and the components may
/// spell one differently when a file is written back.
pub(crate) fn has_float(value: &Canon) -> bool {
    match value {
        Canon::Float(_) => true,
        Canon::List(items) => items.iter().any(has_float),
        Canon::Map(pairs) => pairs.iter().any(|(k, v)| has_float(k) || has_float(v)),
        _ => false,
    }
}

// ---------- day question ----------

/// None unless Python and the component read the carried days' records the
/// same way.
///
/// Each record Python counts (a dict with a truthy `id`) must have a string
/// `id` and `step`; a string or null `closed`, `recheck` and `source`; a
/// list `options` when present; a `createdAt` that is empty or an aware
/// stamp; and no `state` or `why` key (only a recheck sets those). No day
/// file may hold a float, since `close` writes one back.
fn checked_days(root: &Path) -> Option<()> {
    let mut day = careerbrew_workday::today();
    for n in 0..=careerbrew_workday::questions::CARRY_DAYS {
        let rel = format!("day/work-{day}.json");
        let data = careerbrew_workday::read_json(root, &rel, Default::default()).ok()?;
        if has_float(&careerbrew_setup::value::to_canon(&data)) {
            return None;
        }
        for q in data
            .get("questions")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if !q.is_object() || !careerbrew_projects::truthy(q.get("id")) {
                continue;
            }
            q.get("id")?.as_str()?;
            q.get("step")?.as_str()?;
            for key in ["closed", "recheck", "source"] {
                if q.get(key).is_some_and(|v| !v.is_null() && !v.is_string()) {
                    return None;
                }
            }
            if let Some(options) = q.get("options") {
                options.as_array()?;
            }
            if let Some(created) = q.get("createdAt") {
                let created = created.as_str()?;
                if !created.is_empty() && stamp_form(created) != Some(true) {
                    return None;
                }
            }
            if q.get("state").is_some() || q.get("why").is_some() {
                return None;
            }
        }
        if n < careerbrew_workday::questions::CARRY_DAYS {
            day = day.pred_opt()?;
        }
    }
    Some(())
}

/// `json.dumps(workday_questions.public(q))`, keys in Python's order.
fn public_json(q: &Value, out: &mut String) -> Option<()> {
    fn key(name: &str, first: &mut bool, out: &mut String) {
        if !*first {
            out.push_str(", ");
        }
        *first = false;
        crate::render::py_string(name, out);
        out.push_str(": ");
    }
    let public = careerbrew_workday::questions::public(q);
    out.push('{');
    let mut first = true;
    for name in [
        "id",
        "step",
        "steps",
        "source",
        "createdAt",
        "day",
        "closed",
        "closedAt",
        "age",
        "recheck",
        "options",
    ] {
        if let Some(value) = public.get(name) {
            key(name, &mut first, out);
            py_json(value, out)?;
        }
    }
    out.push('}');
    Some(())
}

fn question_list(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let show = ctx.business_visibility()?;
    // Python cannot print stored text where stdout is not UTF-8.
    if show && !super::unowned::utf8_stdout() {
        return None;
    }
    let include_closed = args.flag("all");
    let root = ctx.root.as_path();
    pin_clock(root)?;
    checked_days(root)?;
    let rows =
        careerbrew_workday::questions::listed(root, careerbrew_workday::today(), include_closed)
            .ok()?;
    let mut stdout = String::new();
    if args.flag("json") && show && !rows.is_empty() {
        return question_history_json(root, &rows);
    }
    if args.flag("json") {
        stdout.push_str("{\"questions\": [");
        for (i, q) in rows.iter().enumerate() {
            if i > 0 {
                stdout.push_str(", ");
            }
            public_json(q, &mut stdout)?;
        }
        stdout.push_str("]}\n");
        return Some(out(stdout, 0));
    }
    for q in &rows {
        let text = |key: &str| q.get(key).and_then(Value::as_str).map(str::to_owned);
        stdout.push_str(&format!(
            "  {}  {}  {} old",
            text("id")?,
            text("step")?,
            text("age")?
        ));
        // A state other than `open` comes from a recheck: Python prints it.
        if !matches!(q.get("state"), None | Some(Value::Null)) && text("state")? != "open" {
            return None;
        }
        if show {
            stdout.push_str(&question_text(q)?);
        } else {
            stdout.push_str("  (text hidden)");
        }
        if careerbrew_projects::truthy(q.get("closed")) {
            stdout.push_str(" [closed]");
        }
        stdout.push('\n');
    }
    let count = if include_closed { "total" } else { "open" };
    stdout.push_str(&format!("questions: {} {count}", rows.len()));
    if !include_closed && !rows.is_empty() {
        stdout.push_str("; asked at 09:00 and 16:00: careerbrew day question due");
    }
    stdout.push('\n');
    Some(out(stdout, 0))
}

/// The owner's JSON keeps the persisted field order, then adds the day and age.
pub(super) fn question_view_records(root: &Path, rows: &[Value]) -> Option<Vec<Canon>> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let mut days = std::collections::BTreeMap::new();
    let mut records = Vec::with_capacity(rows.len());
    for row in rows {
        let day = row.get("day")?.as_str()?;
        let saved = match days.entry(day) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => entry.insert(
                store
                    .read_json(
                        &root.join(format!("day/work-{day}.json")),
                        Canon::Null,
                        true,
                    )
                    .ok()?,
            ),
        };
        let Canon::List(questions) = get(saved, "questions")? else {
            return None;
        };
        let id = Canon::Str(row.get("id")?.as_str()?.to_owned());
        let Canon::Map(mut record) = questions
            .iter()
            .rev()
            .find(|q| get(q, "id") == Some(&id))?
            .clone()
        else {
            return None;
        };
        for field in ["day", "age"] {
            let key = ckey(field);
            let value = ckey(row.get(field)?.as_str()?);
            if let Some((_, prior)) = record.iter_mut().find(|(prior, _)| *prior == key) {
                *prior = value;
            } else {
                record.push((key, value));
            }
        }
        let record = Canon::Map(record);
        if !plain_canon(&record) || careerbrew_setup::value::from_canon(&record) != *row {
            return None;
        }
        records.push(record);
    }
    Some(records)
}

fn question_history_json(root: &Path, rows: &[Value]) -> Option<Outcome> {
    let mut stdout = String::from("{\"questions\": [");
    for (index, record) in question_view_records(root, rows)?.iter().enumerate() {
        if index != 0 {
            stdout.push_str(", ");
        }
        canon_json(record, &mut stdout)?;
    }
    stdout.push_str("]}\n");
    Some(out(stdout, 0))
}

/// The business half of `cli._question_line`: the text, the options and the
/// pick. None for a value that is not plain one-line text.
pub(super) fn question_text(q: &Value) -> Option<String> {
    let line = |value: &Value| {
        value
            .as_str()
            .filter(|text| !text.chars().any(char::is_control))
            .map(str::to_owned)
    };
    let pick = match q.get("pick") {
        None => None,
        Some(value) => Some(line(value)?),
    };
    let mut options = Vec::new();
    if let Some(value) = q.get("options") {
        for option in value.as_array()? {
            let option = line(option)?;
            options.push(if pick.as_ref() == Some(&option) {
                format!("{option} (pick)")
            } else {
                option
            });
        }
    }
    let mut out = format!("  {}", line(q.get("text")?)?);
    let options = options.join(", ");
    if !options.is_empty() {
        out += &format!("  [{options}]");
    } else if let Some(pick) = pick.filter(|s| !s.is_empty()) {
        out += &format!("; pick: {pick}");
    }
    Some(out)
}

fn question_close(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let reason = if args.flag("already_done") {
        "already done"
    } else {
        "answered"
    };
    let ident = args.text("id")?;
    let root = ctx.root.as_path();
    pin_clock(root)?;
    checked_days(root)?;
    let day = careerbrew_workday::today();
    match careerbrew_workday::questions::close(root, ident, reason, day, None) {
        Ok(true) => Some(out(format!("question {ident} closed\n"), 0)),
        Ok(false) => Some(fail(
            &format!("no open question {ident} (see: careerbrew day question list)"),
            "US-104",
        )),
        Err(error) if error.class == careerbrew_workday::questions::CLOSE_EVENT_ERROR => {
            Some(fail(
                "question closed, but the event log could not be written",
                "US-104",
            ))
        }
        Err(_) => None,
    }
}

// ---------- day loop: Canon checks and Python spellings ----------

use super::rust14::{get, list};

/// True when `value` reads the same through `json.loads` and through the
/// components' serde round trip, and `canon_json` spells it as Python
/// does: text keys that never repeat, integers within i64, finite floats,
/// and no YAML dates.
pub(super) fn plain_canon(value: &Canon) -> bool {
    match value {
        Canon::Null | Canon::Bool(_) | Canon::Str(_) => true,
        Canon::Int(n) => n.to_string().parse::<i64>().is_ok(),
        Canon::Float(f) => f.is_finite(),
        Canon::Date(_) | Canon::DateTime(_) => false,
        Canon::List(items) => items.iter().all(plain_canon),
        Canon::Map(pairs) => {
            let mut seen: Vec<&str> = Vec::new();
            pairs.iter().all(|(k, v)| match k {
                Canon::Str(key) if !seen.contains(&key.as_str()) => {
                    seen.push(key);
                    plain_canon(v)
                }
                _ => false,
            })
        }
    }
}

/// `json.dumps(value)` (default separators, `ensure_ascii`) of a value
/// `plain_canon` accepts, with each map's keys in stored order, as
/// `json.loads` keeps them.
pub(super) fn canon_json(value: &Canon, out: &mut String) -> Option<()> {
    match value {
        Canon::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                canon_json(item, out)?;
            }
            out.push(']');
        }
        Canon::Map(pairs) => {
            out.push('{');
            for (i, (key, item)) in pairs.iter().enumerate() {
                let Canon::Str(key) = key else {
                    return None;
                };
                if i > 0 {
                    out.push_str(", ");
                }
                crate::render::py_string(key, out);
                out.push_str(": ");
                canon_json(item, out)?;
            }
            out.push('}');
        }
        Canon::Str(text) => crate::render::py_string(text, out),
        Canon::Date(_) | Canon::DateTime(_) => return None,
        scalar => out.push_str(&careerbrew_vault::json_yaml::json_compact_python(scalar).ok()?),
    }
    Some(())
}

/// Python's `repr` of a text of printable ASCII with no quote or backslash
/// (`'text'`); None for any other text.
fn simple_repr(text: &str) -> Option<String> {
    text.bytes()
        .all(|b| (0x20..0x7f).contains(&b) && b != b'\'' && b != b'\\')
        .then(|| format!("'{text}'"))
}

use careerbrew_policy::outputs::cut;

/// A `YYYY-MM-DD` day that `date.fromisoformat` and the components accept.
fn real_day(text: &str) -> bool {
    day_form(text)
        && text.get(..4) != Some("0000")
        && careerbrew_workexec::parse_date(text).is_some()
}

/// A loop stamp that `datetime.fromisoformat` and the components' parser
/// read the same way: `YYYY-MM-DDTHH:MM`, optional `:SS` then optional
/// `.ffffff`, then nothing, `Z`, or an explicit UTC offset.
fn loop_stamp(text: &str) -> bool {
    let b = text.as_bytes();
    if !text.is_ascii() || b.len() < 16 || b[10] != b'T' || !real_day(&text[..10]) {
        return false;
    }
    let two = |i: usize, max: u8| {
        b.len() >= i + 2
            && b[i].is_ascii_digit()
            && b[i + 1].is_ascii_digit()
            && (b[i] - b'0') * 10 + (b[i + 1] - b'0') <= max
    };
    if !(two(11, 23) && b[13] == b':' && two(14, 59)) {
        return false;
    }
    let mut at = 16;
    if b.get(at) == Some(&b':') {
        if !two(at + 1, 59) {
            return false;
        }
        at += 3;
        if b.get(at) == Some(&b'.') {
            if b.len() < at + 7 || !b[at + 1..at + 7].iter().all(u8::is_ascii_digit) {
                return false;
            }
            at += 7;
        }
    }
    match &b[at..] {
        [] | [b'Z'] => true,
        [sign, ..] => {
            (*sign == b'+' || *sign == b'-')
                && b.len() == at + 6
                && two(at + 1, 23)
                && b[at + 3] == b':'
                && two(at + 4, 59)
        }
    }
}

/// The loop store (`day/loops.json`, an empty map when missing) when
/// Python's `watch._load` accepts it and the component reads it the same
/// way; None for anything else (Python then prints its own error).
fn loop_store(root: &Path) -> Option<Canon> {
    // `paths.sub` makes the folder before Python reads the file.
    std::fs::create_dir_all(root.join("day")).ok()?;
    read_loop_store(root)
}

fn read_loop_store(root: &Path) -> Option<Canon> {
    let state = super::rust14::read_json(root, "day/loops.json")?;
    if !plain_canon(&state) || !matches!(state, Canon::Map(_)) {
        return None;
    }
    if !matches!(get(&state, "passes"), None | Some(Canon::List(_)))
        || !matches!(get(&state, "inputs"), None | Some(Canon::Map(_)))
        || !matches!(get(&state, "loops"), None | Some(Canon::List(_)))
    {
        return None;
    }
    for lp in list(get(&state, "loops")).unwrap_or(&[]) {
        let text = |key: &str| match get(lp, key) {
            Some(Canon::Str(text)) => Some(text.as_str()),
            _ => None,
        };
        let kind = text("kind")?;
        let stopped = text("stopped")?;
        if !careerbrew_workexec::watch::KINDS.contains(&kind)
            || text("id")?.is_empty()
            || text("step").is_none()
            || !loop_stamp(text("started")?)
            || !real_day(text("day")?)
            || !(stopped.is_empty() || loop_stamp(stopped))
        {
            return None;
        }
    }
    Some(state)
}

fn loop_text<'a>(lp: &'a Canon, key: &str) -> &'a str {
    match get(lp, key) {
        Some(Canon::Str(text)) => text,
        _ => "",
    }
}

/// `cli._loop_line`.
fn loop_line(lp: &Canon) -> String {
    let step = loop_text(lp, "step");
    let step = if step.is_empty() {
        String::new()
    } else {
        format!(" for {step}")
    };
    format!(
        "{} {}{step} (since {} on {})",
        loop_text(lp, "kind"),
        loop_text(lp, "id"),
        loop_text(lp, "started").get(11..16).unwrap_or(""),
        loop_text(lp, "day")
    )
}

fn day_loop(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let root = ctx.root.as_path();
    let original_pin = careerbrew_vault::clock::read().ok();
    let action = args.text("action")?;
    if matches!(
        action,
        "status" | "add" | "stop" | "end" | "catch-up" | "pass" | "run"
    ) {
        let store_ctx = careerbrew_vault::transfer::Context::from_env().ok()?;
        let store = store_ctx.store();
        let mut invalid_shape = false;
        let read = existing_record(&store, &root.join("day/loops.json"), |text| {
            let Ok(state) = serde_json::from_str::<Value>(text) else {
                return false;
            };
            invalid_shape = !state.as_object().is_some_and(|obj| {
                obj.get("loops").is_none_or(Value::is_array)
                    && obj.get("passes").is_none_or(Value::is_array)
                    && obj.get("inputs").is_none_or(Value::is_object)
            });
            !invalid_shape
        });
        // Python's `end` reads the session store first, each under its lock:
        // `loop_end` gives that answer for a store of another shape.
        if read.is_err()
            && !(action == "end" && (invalid_shape || !super::rust15::sessions_ok(root)))
        {
            let message = if invalid_shape {
                "saved loop records are invalid; repair the loop store before continuing"
            } else {
                "cannot read saved loop records; restore day/loops.json from a good backup and retry"
            };
            restore_now(original_pin.as_deref());
            return super::said(fail(message, "US-103"), terms, Said::One);
        }
    }
    if action == "pass" {
        let path = careerbrew_workexec::watch::lock_path(root);
        if std::fs::symlink_metadata(&path).is_ok_and(|meta| !meta.is_file()) {
            return super::said(
                fail(
                    "the pass lock is blocked; check day/.loop.lock and retry",
                    "US-103",
                ),
                terms,
                Said::One,
            );
        }
        if let Some(skipped) = busy_pass(args, root) {
            return printed(skipped, terms, args.flag("json"), Said::One);
        }
    }
    let control = matches!(action, "status" | "add" | "stop");
    let watch = matches!(action, "pass" | "run" | "catch-up");
    let mut settings = if control {
        pin_local_clock(root)?;
        Value::Null
    } else if watch {
        pin_local_clock(root)?;
        zone_settings(root)?
    } else {
        pin_clock(root)?
    };
    if !control {
        add_team_hours(ctx, &mut settings)?;
    }
    if watch {
        let outcome = match action {
            "pass" => watch_dispatch::run(args, ctx, terms, &settings, original_pin.as_deref())
                .or_else(|| printed(busy_pass(args, root)?, terms, args.flag("json"), Said::One)),
            "catch-up" => current_catchup(args, root, &settings, original_pin.as_deref())
                .and_then(|outcome| printed(outcome, terms, args.flag("json"), Said::One))
                .or_else(|| {
                    watch_dispatch::run(args, ctx, terms, &settings, original_pin.as_deref())
                }),
            _ => watch_dispatch::run(args, ctx, terms, &settings, original_pin.as_deref()),
        };
        restore_now(original_pin.as_deref());
        return outcome;
    }
    let (outcome, how) = match action {
        "status" => return loop_status(args, root, terms),
        "add" => (loop_add(args, root, terms)?, Said::One),
        "stop" => (loop_stop(args, root, terms)?, Said::One),
        // Redacted inside: it prints more than one text after its write.
        "end" => return loop_end(args, root, &settings, terms),
        _ => return None,
    };
    printed(outcome, terms, args.flag("json"), how)
}

/// An existing record must be readable before its caller replaces it. A
/// missing record is normal on a new day. Never create a key during this check.
pub(super) fn existing_record(
    store: &careerbrew_vault::store::Store<'_>,
    path: &Path,
    valid: impl FnOnce(&str) -> bool,
) -> Result<(), careerbrew_vault::atomic::StoreError> {
    use careerbrew_vault::atomic::StoreError;
    match store.read_text_nofollow(path, false) {
        Ok(text) if valid(&text) => Ok(()),
        Ok(_) => Err(StoreError::Codec("saved record")),
        Err(StoreError::Io(error)) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn busy_pass(args: &Parsed, root: &Path) -> Option<Outcome> {
    use careerbrew_workexec::watch;
    // Probe only an existing lock. An uncontended pass belongs to the full runner.
    if !watch::lock_path(root).exists() || watch::try_pass_lock(root).ok()?.is_some() {
        return None;
    }
    std::env::set_var("CAREERBREW_VERSION", crate::events::version());
    watch::skipped_pass(root).ok()?;
    let line = if args.flag("json") {
        r#"{"status": "skipped", "reason": "previous cycle running", "live": {"status": ""}}"#
    } else {
        "skipped: previous cycle running (it re-arms itself; nothing to do)"
    };
    Some(out(format!("{line}\n"), 0))
}

fn current_catchup(
    args: &Parsed,
    root: &Path,
    settings: &Value,
    pin: Option<&str>,
) -> Option<Outcome> {
    use careerbrew_workexec::watch;
    let state = read_loop_store(root)?;
    if let Some(next) = get(&state, "next_at") {
        if !matches!(next, Canon::Str(s) if s.is_empty() || loop_stamp(s)) {
            return None;
        }
    }
    check_wrap_clock(root, settings, false)?;
    let schedule = watch_dispatch::schedule(root, pin);
    let due =
        watch::catchup_due(root, &careerbrew_setup::value::from_canon(&state), schedule).ok()?;
    if !due.is_empty() {
        let claim = get(&state, "catchup")?;
        if !matches!(get(claim, "status"), Some(Canon::Str(status)) if status == "done" || status == "running")
        {
            return None;
        }
        if has_float(&state) || !watch::keep_current_claim(root, schedule).ok()? {
            return None;
        }
    }
    std::fs::create_dir_all(root.join("day")).ok()?;
    let line = if args.flag("json") {
        r#"{"status": "current"}"#
    } else {
        "turn-start catch-up: current (late by more than 5 min)"
    };
    Some(out(format!("{line}\n"), 0))
}

fn loop_end(args: &Parsed, root: &Path, settings: &Value, terms: &[String]) -> Option<Outcome> {
    use careerbrew_sessions::sessions;
    use careerbrew_workexec::watch;
    if let Some(days) = settings.get("agent_keep_days") {
        if !(1..=90).contains(&days.as_i64()?) {
            return None;
        }
    }
    if let Some((message, read)) = damaged_end_store(root) {
        // Python reads each store under its lock, so its refusal leaves them.
        for store in read {
            let path = root.join(store);
            std::fs::create_dir_all(path.parent()?).ok()?;
            careerbrew_vault::lock::with_lock(&path, || ()).ok()?;
        }
        return super::said(fail(message, "US-103"), terms, Said::One);
    }
    loop_store(root)?;
    let mut snapshot = Value::Null;
    let validate = |sessions: &Value| {
        let store = careerbrew_setup::value::to_canon(sessions);
        if !list(get(&store, "sessions"))
            .is_some_and(|rows| rows.iter().all(super::rust15::session_ok))
            || !list(get(&store, "claims"))
                .is_some_and(|rows| rows.iter().all(super::rust15::claim_ok))
        {
            return false;
        }
        snapshot = sessions.clone();
        true
    };
    // Only a pre-write refusal can replay shutdown on Python.
    let result = match watch::end_loops_checked(root, validate) {
        Ok(value) => value,
        Err(e) if matches!(e.class, "NotPorted" | "SessionError") => return None,
        Err(_) => {
            let failed = fail("could not finish loop shutdown", "US-103");
            return super::said(failed, terms, Said::One);
        }
    };
    let stopped = result["stopped"].as_array().expect("stopped loops");
    let running = result["running"].as_array().expect("running loops");
    let mut stdout = String::new();
    if args.flag("json") {
        stdout.push_str("{\"stopped\": [");
        for (i, lp) in stopped.iter().enumerate() {
            if i > 0 {
                stdout.push_str(", ");
            }
            crate::render::py_string(lp["id"].as_str().expect("loop id"), &mut stdout);
        }
        stdout.push_str("], \"running\": [");
        for (i, lp) in running.iter().enumerate() {
            if i > 0 {
                stdout.push_str(", ");
            }
            loop_fields(
                &careerbrew_setup::value::to_canon(lp),
                &["kind", "id", "step"],
                &mut stdout,
            );
        }
        stdout.push_str("]}\n");
    } else {
        for lp in stopped {
            let line = loop_line(&careerbrew_setup::value::to_canon(lp));
            stdout.push_str(&super::say_text(&format!("  stopped {line}"), terms));
        }
        for lp in running {
            let line = loop_line(&careerbrew_setup::value::to_canon(lp));
            let id = lp["id"].as_str().expect("loop id");
            let fix = if lp["kind"] == "session" && sessions::find(&snapshot, id, true).is_some() {
                format!("careerbrew work session handoff {id} \"<text>\", then careerbrew work session end {id}")
            } else {
                format!("stop it with its own tool, then careerbrew day loop stop --id {id}")
            };
            let text = format!("  still running {line}: {fix}");
            stdout.push_str(&super::say_text(&text, terms));
        }
        let text = format!(
            "end of day: {} stopped, {} loop(s) running",
            stopped.len(),
            running.len()
        );
        stdout.push_str(&super::say_text(&text, terms));
    }
    Some(out(stdout, i32::from(!running.is_empty())))
}

/// The message of Python's `_load` where `day loop end` surely stops before
/// its first write: the session store first, then the loop store. A form that
/// only one of the two readers may take goes on to the checks after this one.
fn damaged_end_store(root: &Path) -> Option<(&'static str, &'static [&'static str])> {
    const SESSIONS: &str = "work/sessions.json";
    const LOOPS: &str = "day/loops.json";
    let sessions = super::rust14::read_json(root, SESSIONS)?;
    if damaged_sessions(&sessions) {
        return Some((
            "saved session records are invalid; repair the session store before continuing",
            &[SESSIONS],
        ));
    }
    let loops = super::rust14::read_json(root, LOOPS)?;
    // Python reads the loop store only after a session store it accepts.
    (damaged_loops(&loops) && super::rust15::sessions_ok(root)).then_some((
        "saved loop records are invalid; repair the loop store before continuing",
        &[SESSIONS, LOOPS],
    ))
}

/// True for a time that `fromisoformat` cannot read: it has no 4-digit year.
fn never_a_time(text: &str) -> bool {
    !text
        .as_bytes()
        .get(..4)
        .is_some_and(|year| year.iter().all(u8::is_ascii_digit))
}

fn saved_text<'a>(row: &'a Canon, key: &str) -> Option<&'a str> {
    match get(row, key) {
        Some(Canon::Str(text)) => Some(text),
        _ => None,
    }
}

/// True when a key that is there holds something other than a list.
fn not_a_list(store: &Canon, key: &str) -> bool {
    !matches!(get(store, key), None | Some(Canon::List(_)))
}

fn damaged_sessions(store: &Canon) -> bool {
    if !matches!(store, Canon::Map(_))
        || not_a_list(store, "sessions")
        || not_a_list(store, "claims")
    {
        return true;
    }
    let rows = list(get(store, "sessions")).unwrap_or(&[]);
    rows.iter().any(|row| {
        let text = |key| saved_text(row, key);
        let (Some(id), Some(project), Some(day), Some(started), Some(ended)) = (
            text("id"),
            text("project"),
            text("day"),
            text("started"),
            text("ended"),
        ) else {
            return true;
        };
        id.is_empty()
            || project.is_empty()
            || never_a_time(day)
            || never_a_time(started)
            || (!ended.is_empty() && never_a_time(ended))
    })
}

fn damaged_loops(store: &Canon) -> bool {
    if !matches!(store, Canon::Map(_))
        || not_a_list(store, "passes")
        || not_a_list(store, "loops")
        || !matches!(get(store, "inputs"), None | Some(Canon::Map(_)))
    {
        return true;
    }
    let rows = list(get(store, "loops")).unwrap_or(&[]);
    rows.iter().any(|row| {
        let text = |key| saved_text(row, key);
        let (Some(id), Some(kind), Some(_), Some(started), Some(day), Some(stopped)) = (
            text("id"),
            text("kind"),
            text("step"),
            text("started"),
            text("day"),
            text("stopped"),
        ) else {
            return true;
        };
        id.is_empty()
            || !careerbrew_workexec::watch::KINDS.contains(&kind)
            || never_a_time(started)
            || never_a_time(day)
            || (!stopped.is_empty() && never_a_time(stopped))
    })
}

fn loop_fields(lp: &Canon, keys: &[&str], stdout: &mut String) {
    for (j, key) in keys.iter().enumerate() {
        stdout.push_str(if j == 0 { "{" } else { ", " });
        crate::render::py_string(key, stdout);
        stdout.push_str(": ");
        crate::render::py_string(loop_text(lp, key), stdout);
    }
    stdout.push('}');
}

/// Python's truth value of a stored value.
fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null | Canon::Bool(false) => false,
        Canon::Str(text) => !text.is_empty(),
        Canon::List(items) => !items.is_empty(),
        Canon::Map(pairs) => !pairs.is_empty(),
        Canon::Int(n) => n.to_string() != "0",
        Canon::Float(f) => *f != 0.0,
        _ => true,
    }
}

fn loop_status(args: &Parsed, root: &Path, terms: &[String]) -> Option<Outcome> {
    let state = loop_store(root)?;
    let passes = list(get(&state, "passes")).unwrap_or(&[]);
    let mut seconds = Vec::new();
    for pass in passes {
        match pass {
            Canon::Int(n) => {
                let value: i64 = n.to_string().parse().ok()?;
                if value.abs() > 1 << 40 {
                    return None;
                }
                seconds.push(value as f64);
            }
            Canon::Float(f) if f.abs() < 1e12 => seconds.push(*f),
            _ => return None,
        }
    }
    // The last pass may have armed a longer wait than the measured one (#57).
    let armed = match get(&state, "interval") {
        Some(Canon::Int(n)) => n.to_string().parse::<i64>().unwrap_or_default(),
        _ => 0,
    };
    let interval = careerbrew_workexec::watch::interval(&seconds)
        .max(armed.min(careerbrew_workexec::watch::MAX_SECONDS));
    let next_at = match get(&state, "next_at") {
        None => "",
        Some(Canon::Str(text)) => text.as_str(),
        Some(_) => return None,
    };
    let today = careerbrew_workday::today().to_string();
    let running: Vec<&Canon> = list(get(&state, "loops"))
        .unwrap_or(&[])
        .iter()
        .filter(|lp| loop_text(lp, "stopped").is_empty())
        .collect();
    let stale = |lp: &Canon| loop_text(lp, "day") < today.as_str();
    let mut stdout = String::new();
    if args.flag("json") {
        let empty = Canon::Map(Vec::new());
        let last = match get(&state, "last") {
            Some(value) if truthy(value) => value,
            _ => &empty,
        };
        let no_end = Canon::Str(String::new());
        stdout.push_str("{\"passes\": ");
        canon_json(&Canon::List(passes.to_vec()), &mut stdout)?;
        stdout.push_str(&format!(", \"interval\": {interval}, \"next_at\": "));
        crate::render::py_string(next_at, &mut stdout);
        stdout.push_str(", \"last\": ");
        canon_json(last, &mut stdout)?;
        stdout.push_str(", \"ended\": ");
        canon_json(get(&state, "ended").unwrap_or(&no_end), &mut stdout)?;
        stdout.push_str(", \"running\": [");
        for (i, lp) in running.iter().enumerate() {
            if i > 0 {
                stdout.push_str(", ");
            }
            loop_fields(lp, &["kind", "id", "step", "day"], &mut stdout);
        }
        stdout.push_str("], \"stale\": [");
        for (i, lp) in running.iter().filter(|lp| stale(lp)).enumerate() {
            if i > 0 {
                stdout.push_str(", ");
            }
            crate::render::py_string(loop_text(lp, "id"), &mut stdout);
        }
        stdout.push_str("]}\n");
        return Some(out(stdout, 0));
    }
    let next: String = next_at.chars().skip(11).take(5).collect();
    let summary = format!(
        "watch loop: {} measured pass(es), every {interval} s; next pass at {}; re-arm: careerbrew day loop pass",
        passes.len(),
        if next.is_empty() { "not armed" } else { &next }
    );
    stdout.push_str(&super::say_text(&summary, terms));
    for lp in &running {
        let mark = if stale(lp) {
            "  [survived an earlier day]"
        } else {
            ""
        };
        stdout.push_str(&super::say_text(
            &format!("  running {}{mark}", loop_line(lp)),
            terms,
        ));
    }
    let summary = format!(
        "{} loop(s) running; end of day: careerbrew day loop end",
        running.len()
    );
    stdout.push_str(&super::say_text(&summary, terms));
    Some(out(stdout, 0))
}

fn loop_lock_blocked(root: &Path) -> bool {
    std::fs::symlink_metadata(root.join("day/.loops.json.lock")).is_ok_and(|meta| !meta.is_file())
}

fn loop_add(args: &Parsed, root: &Path, terms: &[String]) -> Option<Outcome> {
    let kind = args.text("kind").unwrap_or("");
    let id = args.text("id").unwrap_or("");
    if kind.is_empty() || id.is_empty() {
        return Some(fail(
            "add needs --kind and --id: the loop's kind (cron, monitor, agent, session) and its tool's id",
            "US-103",
        ));
    }
    if !careerbrew_workexec::watch::loop_id_ok(id) {
        let shown = careerbrew_policy::approvals::py_repr(&cut(id, 40, terms));
        return Some(fail(
            &format!(
                "loop id {shown}: use the tool's own id, 1 to 64 letters, digits, . _ : - (no spaces)"
            ),
            "US-103",
        ));
    }
    let step = args.text("step").unwrap_or("");
    let name = step.trim_matches(py_space);
    if !step.is_empty() && careerbrew_workday::steps::normalize(name).is_err() {
        let shown = careerbrew_policy::approvals::py_repr(&cut(name, 40, terms));
        return Some(fail(
            &format!(
                "step {shown}: use a command or skill name such as /standup (letters, digits, . _ : -)"
            ),
            "US-103",
        ));
    }
    if loop_lock_blocked(root) {
        return Some(fail(
            "the loop lock is blocked; check day/.loops.json.lock and retry",
            "US-103",
        ));
    }
    loop_store(root)?;
    let added = careerbrew_workexec::watch::add(root, kind, id, name, "")
        .and_then(|_| careerbrew_workexec::watch::renew(root, id));
    if added.is_err() {
        return careerbrew_vault::write_mark::started()
            .then(|| fail("could not save the loop update", "US-103"));
    }
    Some(out(
        format!("recorded {kind} {id}: end of day checks it stopped (careerbrew day loop end)\n"),
        0,
    ))
}

fn loop_stop(args: &Parsed, root: &Path, terms: &[String]) -> Option<Outcome> {
    let id = args.text("id").unwrap_or("");
    if id.is_empty() {
        return Some(fail(
            "stop needs --id: the loop's id from careerbrew day loop status",
            "US-103",
        ));
    }
    if loop_lock_blocked(root) {
        return Some(fail(
            "the loop lock is blocked; check day/.loops.json.lock and retry",
            "US-103",
        ));
    }
    let shown = careerbrew_policy::approvals::py_repr(&cut(id, 40, terms));
    loop_store(root)?;
    match careerbrew_workexec::watch::stop(root, id, "", true) {
        Ok(stopped) if stopped["stopped"] != 0 => Some(out(format!("stopped {id}\n"), 0)),
        Ok(_) => Some(fail(
            &format!("no running loop has id {shown} (careerbrew day loop status lists them)"),
            "US-103",
        )),
        Err(_) if careerbrew_vault::write_mark::started() => {
            Some(fail("could not save the loop update", "US-103"))
        }
        Err(_) => None,
    }
}

// ---------- plugin homes ----------

/// What `careerbrew plugin add` writes. These are not the user's records.
/// A caller first checks what its command reads from the installed plugins.
pub(super) fn plugin_file(rel: &str) -> bool {
    rel == super::PLUGIN_LOCK || rel.starts_with("plugins/")
}

/// Whether `day history` may meet plugin files. Python names a plugin's
/// declared step by its plugin and number, and Rust reads no plugin steps,
/// so a plugin with `work_steps` is Python's.
fn history_plugins(ctx: &Ctx, steps: bool) -> Option<bool> {
    if !ctx.plugins_present() {
        return Some(false);
    }
    // Python raises on team settings it cannot read.
    if ctx.team_layers()?.contains_key("work_days") && !steps {
        // Only the full plan computes the team's previous workday.
        return None;
    }
    careerbrew_setup::redaction::installed()?
        .iter()
        .all(|plugin| {
            // Python reads `origin` to name the plugin's steps.
            plugin
                .entry
                .get("origin")
                .is_some_and(serde_json::Value::is_string)
                && (steps
                    || plugin
                        .manifest
                        .get("work_steps")
                        .is_none_or(serde_json::Value::is_null))
        })
        .then_some(true)
}

/// Whether `day next` and `day plan` may meet plugin files. Python's
/// planner reads two plugin resources: evidence sources, where an Outlook
/// connector adds a calendar, and ladders.
fn planner_plugins(ctx: &Ctx) -> Option<bool> {
    if !ctx.plugins_present() {
        return Some(false);
    }
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    careerbrew_day::loader::no_plugin_outlook(&context.store())?;
    careerbrew_career::promo::ladders().ok()?;
    Some(true)
}

// ---------- day history ----------

/// True when every data-root file is one `day history` may meet here.
/// With nothing else, Python's `plan.build()` declares only careerbrew's
/// own step, raises nothing, and writes only two empty lock files. Python
/// reads the profile and the terms file only to redact (`say`).
fn history_home_ok(root: &Path, dir: &Path, plugins: bool) -> Option<()> {
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        let kind = std::fs::symlink_metadata(&path).ok()?.file_type();
        let rel = path.strip_prefix(root).ok()?.to_str()?.to_owned();
        if kind.is_symlink() {
            return None;
        }
        if kind.is_dir() {
            history_home_ok(root, &path, plugins)?;
            continue;
        }
        let known = rel.starts_with("logs/")
            || careerbrew_vault::lock::is_root_lock(&rel)
            || matches!(
                rel.as_str(),
                ".plaintext"
                    | "machine.yaml"
                    | "settings.yaml"
                    | "profile.yaml"
                    | "sensitive-terms.txt"
                    | "day/work-history.json"
                    | "day/.work-history.json.lock"
            )
            // A damaged history that the writer moved aside; nothing reads it.
            || rel.starts_with("day/work-history.json.unreadable-")
            || super::rust15::initial_list_ok(root, &rel)
            || (plugins && plugin_file(&rel));
        if !known && super::rust15::day_input(&rel) {
            return None;
        }
    }
    Some(())
}

/// `timing.shown` for a duration that is present.
fn shown(seconds: i64) -> String {
    if seconds < 60 {
        return format!("{seconds} s");
    }
    let minutes = careerbrew_workexec::round_half_even(seconds, 60);
    if minutes < 60 {
        format!("{minutes} min")
    } else {
        format!("{} h {} min", minutes / 60, minutes % 60)
    }
}

#[derive(Default)]
struct StepRuns {
    name: String,
    runs: i64,
    ends: [i64; 3],
    seconds: i64,
    times: Vec<i64>,
}

const ENDS: [&str; 3] = ["done", "blocked", "failed"];

/// An entry's `seconds` as `isinstance(seconds, int)` reads it, or Err for
/// a value this handler does not serve (a bool, or a huge number).
fn entry_seconds(entry: &Canon) -> Result<Option<i64>, ()> {
    match get(entry, "seconds") {
        Some(Canon::Bool(_)) => Err(()),
        Some(Canon::Int(n)) => match n.to_string().parse::<i64>() {
            Ok(v) if v.abs() < 1 << 40 => Ok(Some(v)),
            _ => Err(()),
        },
        _ => Ok(None),
    }
}

type DayRow<'a> = (&'a str, usize, [i64; 3], i64);

/// Only plugin folders and records can indicate an interrupted install.
fn plugin_entries(root: &Path) -> Option<bool> {
    let dir = root.join("plugins");
    if dir.exists() {
        for entry in std::fs::read_dir(dir).ok()? {
            let path = entry.ok()?.path();
            let rel = path.strip_prefix(root).ok()?.to_str()?;
            if super::rust15::day_input(rel) || super::rust15::day_folder(rel, &path) {
                return Some(true);
            }
        }
    }
    Some(false)
}

/// Only measured days get counters. Old logs have no manual-ask baseline.
fn ask_counts(
    root: &Path,
    since: &str,
    until: &str,
    incomplete: &mut bool,
) -> std::collections::BTreeMap<String, (u64, u64)> {
    use std::io::{BufRead, BufReader};
    let mut totals = std::collections::BTreeMap::new();
    let path = careerbrew_vault::events::log_path(root);
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return totals;
    }
    let Ok(file) = std::fs::File::open(path) else {
        *incomplete = true;
        return totals;
    };
    let zone = careerbrew_tutor::local_zone(root);
    // Split bytes first so one invalid UTF-8 record cannot hide later counts.
    for bytes in BufReader::new(file).split(b'\n') {
        let Ok(bytes) = bytes else {
            *incomplete = true;
            break;
        };
        let Ok(line) = std::str::from_utf8(&bytes) else {
            *incomplete = true;
            continue;
        };
        if !line.contains("operator_pointed_asks") {
            continue;
        }
        let Ok(row) = serde_json::from_str::<Value>(line) else {
            *incomplete = true;
            continue;
        };
        if row["event"] != "work.live.listen" {
            continue;
        }
        let (Some(at), Some(count), Some(tracked)) = (
            row["ts"]
                .as_str()
                .and_then(careerbrew_vault::clock::aware_at),
            row["operator_pointed_asks"].as_u64(),
            row["already_tracked_asks"].as_u64(),
        ) else {
            continue;
        };
        let day = at.with_timezone(&zone).date_naive().to_string();
        if since <= day.as_str() && day.as_str() <= until && tracked <= count {
            let entry = totals.entry(day).or_insert((0u64, 0u64));
            entry.0 = entry.0.saturating_add(count);
            entry.1 = entry.1.saturating_add(tracked);
        }
    }
    totals
}

/// Resolve the history index against committed results for the requested days.
pub(super) fn work_results(
    root: &Path,
    data: &Canon,
    first: chrono::NaiveDate,
    today: chrono::NaiveDate,
) -> std::collections::BTreeMap<String, Vec<(Canon, Canon)>> {
    let (since, until) = (first.to_string(), today.to_string());
    let stored: &[(Canon, Canon)] = match get(data, "days") {
        Some(Canon::Map(pairs)) => pairs,
        _ => &[],
    };
    let mut by_day = std::collections::BTreeMap::new();
    for (day, entries) in stored {
        if let (Canon::Str(day), Canon::Map(entries)) = (day, entries) {
            if since.as_str() <= day.as_str() && day.as_str() <= until.as_str() {
                by_day.insert(day.clone(), entries.clone());
            }
        }
    }
    // History is an index. A stop can leave either side of a day save
    // missing. Prefer committed rows and keep days archived without them.
    for date in first.iter_days().take_while(|date| *date <= today) {
        let Some(results) = careerbrew_workday::status::finished(root, date) else {
            continue;
        };
        let key = date.to_string();
        if results.is_empty() {
            by_day.remove(&key);
        } else {
            by_day.insert(
                key,
                results
                    .into_iter()
                    .map(|(name, entry)| {
                        (Canon::Str(name), careerbrew_setup::value::to_canon(&entry))
                    })
                    .collect(),
            );
        }
    }
    by_day
}

fn history(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Where business data shows, each step keeps its own name.
    let show = ctx.business_visibility()?;
    // Python cannot print stored text where stdout is not UTF-8.
    if show && !super::unowned::utf8_stdout() {
        return None;
    }
    let n_days = match args.get("days") {
        crate::args::Value::Number(t) | crate::args::Value::Text(t)
            if (1..=3).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_digit()) =>
        {
            t.parse::<i64>().ok()?
        }
        _ => return None,
    };
    if !(1..=120).contains(&n_days) {
        return None;
    }
    let root = ctx.root.as_path();
    let settings = pin_clock(root)?;
    // A small home holds careerbrew's own step only. Any other home is read
    // as `plan.build` reads it, which names the steps it declares.
    let init = |key: &str| matches!(key, "ladder" | "target_level" | "backup_targets");
    let small = !settings
        .as_object()
        .is_some_and(|map| map.keys().any(|key| key != "timezone" && !init(key)))
        && super::rust15::init_settings_ok(&settings)
        && history_plugins(ctx, false)
            .is_some_and(|plugins| history_home_ok(root, root, plugins).is_some());
    let (declared, prior) = if small {
        use chrono::Datelike;
        let prior = careerbrew_day::promises::view::previous_workday(
            careerbrew_workday::today(),
            &|date| date.weekday().num_days_from_monday() < 5,
        );
        (
            vec![("/careerbrew".to_owned(), "careerbrew".to_owned())],
            prior.to_string(),
        )
    } else if !ctx.plugins_present() && plugin_entries(root)? {
        // Plugin files with no lock are an interrupted install.
        return None;
    } else {
        // A plugin's work steps are named as `plan.build` declares them.
        if ctx.plugins_present() {
            history_plugins(ctx, true)?;
        }
        let plan = super::rust15::history_plan(ctx)?;
        let steps = plan
            .steps
            .iter()
            .map(|step| {
                Some((
                    step["step"].as_str()?.to_owned(),
                    step["from"].as_str()?.to_owned(),
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        (steps, plan.prior)
    };
    if root.join("machine.yaml").exists() {
        super::rust14::read_yaml(root, "machine.yaml")?;
    }
    // `plan.build()` reads the previous workday's sent update and holds its
    // lock and the feed lock; Python stops on a folder there (#2217).
    let sent = careerbrew_day::pm_learn::sent_relative(&prior);
    if root.join(&sent).is_dir() {
        return Some(out(
            format!("error: cannot read {sent}; remove the folder or restore the file from a good backup (breaks US-105)\n"),
            1,
        ));
    }
    if let Some(stop) = super::rust15::pm_input_stop(root, &prior) {
        return Some(stop);
    }
    let history = root.join("day/work-history.json");
    if history.is_symlink() {
        return super::rust15::linked_input();
    }
    let data = super::rust14::read_json(root, "day/work-history.json")
        .or_else(|| std::fs::read(history).ok().map(|_| Canon::Map(Vec::new())))?;
    if !plain_canon(&data) {
        return None;
    }
    let today = careerbrew_workday::today();
    let mut since = today;
    for _ in 1..n_days {
        since = since.pred_opt()?;
    }
    let first = since;
    let (since, until) = (since.to_string(), today.to_string());
    let by_day = work_results(root, &data, first, today);
    let mut days: Vec<(&str, &[(Canon, Canon)])> = by_day
        .iter()
        .map(|(day, entries)| (day.as_str(), entries.as_slice()))
        .collect();
    let mut incomplete = false;
    let asks = ask_counts(root, &since, &until, &mut incomplete);
    for (day, (total, _)) in &asks {
        if *total > 0 && !days.iter().any(|(stored, _)| *stored == day.as_str()) {
            days.push((day, &[]));
        }
    }
    days.sort_by(|a, b| b.0.cmp(a.0));
    let mut per: Vec<StepRuns> = Vec::new();
    let mut day_rows: Vec<DayRow> = Vec::new();
    for (day, pairs) in &days {
        let entries: Vec<(&str, &Canon)> = pairs
            .iter()
            .filter_map(|(k, v)| match (k, v) {
                (Canon::Str(k), Canon::Map(_)) => Some((k.as_str(), v)),
                _ => None,
            })
            .collect();
        let mut counts = [0; 3];
        let mut took = 0;
        for (step, entry) in &entries {
            let status = match get(entry, "status") {
                Some(Canon::Str(s)) => ENDS.iter().position(|end| end == s),
                _ => None,
            };
            let secs = entry_seconds(entry).ok()?;
            if let Some(i) = status {
                counts[i] += 1;
            }
            took += secs.unwrap_or(0);
            let at = match per.iter().position(|p| p.name == *step) {
                Some(at) => at,
                None => {
                    per.push(StepRuns {
                        name: (*step).to_owned(),
                        ..StepRuns::default()
                    });
                    per.len() - 1
                }
            };
            let p = &mut per[at];
            p.runs += 1;
            if let Some(i) = status {
                p.ends[i] += 1;
            }
            if let Some(s) = secs {
                p.seconds += s;
                if status == Some(0) {
                    p.times.push(s);
                }
            }
        }
        day_rows.push((day, entries.len(), counts, took));
    }
    // `timing.labels`: careerbrew's and the setting's steps by name, a
    // plugin's as `plugin:<name> step <n>`, and every name no longer declared
    // as `other step <n>`, numbered in name order.
    let mut names: Vec<&str> = per.iter().map(|p| p.name.as_str()).collect();
    names.sort_unstable();
    let mut seen: Vec<&str> = Vec::new();
    let mut known: Vec<(&str, String)> = Vec::new();
    for (name, from) in &declared {
        let label = if from.starts_with("plugin:") {
            seen.push(from);
            let n = seen.iter().filter(|seen| **seen == from).count();
            format!("{from} step {n}")
        } else {
            name.clone()
        };
        known.push((name, label));
    }
    let mut n = 0;
    let labels: Vec<(&str, String)> = names
        .iter()
        .map(|name| {
            let label = if show {
                (*name).to_owned()
            } else if let Some((_, label)) = known.iter().find(|(step, _)| step == name) {
                label.clone()
            } else {
                n += 1;
                format!("other step {n}")
            };
            (*name, label)
        })
        .collect();
    let mut steps: Vec<(String, &StepRuns, Option<i64>)> = per
        .iter()
        .map(|p| {
            let label = labels
                .iter()
                .find(|(name, _)| *name == p.name)
                .map_or_else(String::new, |(_, label)| label.clone());
            let mut times = p.times.clone();
            times.sort_unstable();
            let k = times.len();
            let median = match k {
                0 => None,
                _ if k % 2 == 1 => Some(times[k / 2]),
                _ => Some(((times[k / 2 - 1] + times[k / 2]) as f64 / 2.0).trunc() as i64),
            };
            (label, p, median)
        })
        .collect();
    steps.sort_by(|a, b| b.1.ends[2].cmp(&a.1.ends[2]).then_with(|| a.0.cmp(&b.0)));
    let mut stdout = String::new();
    if args.flag("json") {
        stdout.push_str("{\"since\": ");
        crate::render::py_string(&since, &mut stdout);
        stdout.push_str(", \"until\": ");
        crate::render::py_string(&until, &mut stdout);
        stdout.push_str(", \"days\": [");
        for (i, (day, count, ends, took)) in day_rows.iter().enumerate() {
            if i > 0 {
                stdout.push_str(", ");
            }
            stdout.push_str("{\"day\": ");
            crate::render::py_string(day, &mut stdout);
            stdout.push_str(&format!(
                ", \"steps\": {count}, \"done\": {}, \"blocked\": {}, \"failed\": {}, \"seconds\": {took}",
                ends[0], ends[1], ends[2]
            ));
            if let Some((total, tracked)) = asks.get(*day) {
                if *count == 0 && *total > 0 {
                    stdout.push_str(", \"asks_only\": true");
                }
                stdout.push_str(&format!(
                    ", \"operator_pointed_asks\": {total}, \"already_tracked_asks\": {tracked}"
                ));
            }
            stdout.push('}');
        }
        stdout.push_str("], \"steps\": [");
        for (i, (label, p, median)) in steps.iter().enumerate() {
            if i > 0 {
                stdout.push_str(", ");
            }
            stdout.push_str("{\"step\": ");
            crate::render::py_string(label, &mut stdout);
            let median = median.map_or_else(|| "null".to_owned(), |m| m.to_string());
            stdout.push_str(&format!(
                ", \"runs\": {}, \"done\": {}, \"blocked\": {}, \"failed\": {}, \"seconds\": {}, \"median\": {median}}}",
                p.runs, p.ends[0], p.ends[1], p.ends[2], p.seconds
            ));
        }
        stdout.push_str("]}\n");
    } else {
        for (label, p, median) in &steps {
            let mid = median.map_or_else(String::new, |m| format!(", median {}", shown(m)));
            stdout.push_str(&format!(
                "  {label:<24} {} run(s): {} done, {} blocked, {} failed{mid}\n",
                p.runs, p.ends[0], p.ends[1], p.ends[2]
            ));
        }
        for (day, count, ends, took) in &day_rows {
            if *count == 0 && asks.get(*day).is_some_and(|(total, _)| *total > 0) {
                stdout.push_str(&format!("  {day}  asks only\n"));
            } else {
                stdout.push_str(&format!(
                    "  {day}  {count} step(s): {} done, {} blocked, {} failed, {} of steps\n",
                    ends[0],
                    ends[1],
                    ends[2],
                    shown(*took)
                ));
            }
            if let Some((total, tracked)) = asks.get(*day) {
                stdout.push_str(&format!(
                    "    {total} operator-pointed asks, {tracked} already tracked\n"
                ));
            }
        }
        let most = steps
            .iter()
            .find(|(_, p, _)| p.ends[2] != 0)
            .map_or_else(String::new, |(label, p, _)| {
                format!("; fails most: {label} ({})", p.ends[2])
            });
        stdout.push_str(&format!(
            "work day history {since} to {until}: {} day(s), {} step(s){most}\n",
            day_rows
                .iter()
                .filter(|(_, count, _, _)| *count > 0)
                .count(),
            steps.len()
        ));
    }
    // Both lock files stay behind, empty.
    for rel in [
        format!("day/.pm-sent-{prior}.lock"),
        "work/feed/.lock".to_owned(),
    ] {
        let path = root.join(rel);
        std::fs::create_dir_all(path.parent()?).ok()?;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok()?;
    }
    let mut result = out(stdout, 0);
    if incomplete {
        result.stderr =
            "warning: incomplete ask counts because part of the event log was unreadable\n".into();
    }
    Some(result)
}

// ---------- work promise done, dropped and step (wave 4) ----------

const PROMISE_STEPS: [&str; 3] = ["research", "draft", "status"];

/// `projects.UPDATES_KEPT` and `projects.UPDATE_MAX`.
const UPDATES_KEPT: usize = 20;
const UPDATE_MAX: usize = 200;
/// `projects.TITLE_MAX` and `projects.DEFAULT_STALE_DAYS`.
const TITLE_MAX: usize = 200;
const DEFAULT_STALE_DAYS: u32 = 7;

pub(super) fn ckey(name: &str) -> Canon {
    Canon::Str(name.to_owned())
}

/// The value under a text key; Err for a map whose keys are not distinct
/// text (Python and this module could then pick another entry).
fn pget<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Result<Option<&'a Canon>, ()> {
    let mut found = None;
    for (k, v) in pairs {
        let Canon::Str(name) = k else {
            return Err(());
        };
        if name == key {
            if found.is_some() {
                return Err(());
            }
            found = Some(v);
        }
    }
    Ok(found)
}

/// `d[key] = value`: an existing key keeps its place, a new one goes last.
pub(super) fn pset(pairs: &mut Vec<(Canon, Canon)>, key: &str, value: Canon) {
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
    {
        Some((_, slot)) => *slot = value,
        None => pairs.push((ckey(key), value)),
    }
}

/// Python's truth value, or None for a float (not modelled here).
fn ptruthy(value: Option<&Canon>) -> Option<bool> {
    Some(match value {
        None | Some(Canon::Null) => false,
        Some(Canon::Bool(b)) => *b,
        Some(Canon::Int(n)) => n.to_string() != "0",
        Some(Canon::Float(_)) => return None,
        Some(Canon::Str(s) | Canon::Date(s) | Canon::DateTime(s)) => !s.is_empty(),
        Some(Canon::List(items)) => !items.is_empty(),
        Some(Canon::Map(pairs)) => !pairs.is_empty(),
    })
}

/// `value or {}` for a value Python then reads as a dict: the pairs, or
/// None when a truthy value is not a map (Python would raise), or when a
/// key is not text.
fn map_or_empty(value: Option<&Canon>) -> Option<Vec<(Canon, Canon)>> {
    match value {
        Some(Canon::Map(pairs)) => {
            if pairs.iter().any(|(k, _)| !matches!(k, Canon::Str(_))) {
                return None;
            }
            Some(pairs.clone())
        }
        other if !ptruthy(other)? => Some(Vec::new()),
        _ => None,
    }
}

/// A saved project with the dates of its promise as text. A date with no
/// quotes reads as a date, and Python prints it as that text (#2109).
/// In memory only: a read command does not write the ledger.
pub(super) fn promise_dates_as_text(project: &Canon) -> Canon {
    let Canon::Map(pairs) = project else {
        return project.clone();
    };
    Canon::Map(
        pairs
            .iter()
            .map(|(key, value)| {
                let value = match key {
                    Canon::Str(key) if key == "promise" => dates_as_text(value),
                    _ => value.clone(),
                };
                (key.clone(), value)
            })
            .collect(),
    )
}

fn dates_as_text(value: &Canon) -> Canon {
    match value {
        Canon::Date(day) => Canon::Str(day.clone()),
        Canon::List(items) => Canon::List(items.iter().map(dates_as_text).collect()),
        Canon::Map(pairs) => Canon::Map(
            pairs
                .iter()
                .map(|(k, v)| (k.clone(), dates_as_text(v)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// What `projects._load()` returns, as pairs. Refuse a file that is not
/// exactly `safe_dump` of what it parses to, or any shape Python would read
/// differently or fail on.
pub(super) fn projects_load(
    store: &careerbrew_vault::store::Store,
    path: &Path,
) -> Option<Vec<(Canon, Canon)>> {
    read_projects(store, path, false)
}

fn read_projects(
    store: &careerbrew_vault::store::Store,
    path: &Path,
    allow_flow: bool,
) -> Option<Vec<(Canon, Canon)>> {
    if std::fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    let Some(text) = store.read_text(path, None, false).ok()? else {
        return Some(Vec::new());
    };
    let data = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
    let data = if crate::pyyaml::safe_dump(&data)? == text {
        data
    } else if allow_flow {
        // The edit parser accepts flow maps and rejects duplicate keys, anchors and tags.
        careerbrew_vault::json_yaml::settings_for_edit_with_decimals(&text).ok()?
    } else {
        return None;
    };
    let top = map_or_empty(Some(&data))?;
    let projects = map_or_empty(pget(&top, "projects").ok()?)?;
    // Distinct text names: `records().get(name)` then finds the one entry.
    pget(&projects, "").ok()?;
    let mut seen: Vec<&Canon> = Vec::new();
    for (name, _) in &projects {
        if seen.contains(&name) {
            return None;
        }
        seen.push(name);
    }
    Some(projects)
}

/// `promises._get(name)`: Ok(the record's pairs), Err(Some(outcome)) for
/// Python's "no promise" error, Err(None) to refuse.
fn promise_record(
    projects: &[(Canon, Canon)],
    name: &str,
) -> Result<Vec<(Canon, Canon)>, Option<Outcome>> {
    let missing = || {
        Err(Some(fail(
            &format!("no promise {name} (see: careerbrew work promise list)"),
            "US-99",
        )))
    };
    match pget(projects, name).map_err(|_| None)? {
        None => missing(),
        Some(Canon::Map(pairs)) => {
            if pairs.is_empty() {
                return missing();
            }
            if pairs.iter().any(|(k, _)| !matches!(k, Canon::Str(_))) {
                return Err(None);
            }
            match pget(pairs, "kind").map_err(|_| None)? {
                Some(Canon::Str(kind)) if kind == "promise" => Ok(pairs.clone()),
                // Only plain values are sure to compare unequal to "promise".
                Some(Canon::Str(_) | Canon::Null | Canon::Bool(_) | Canon::Int(_)) | None => {
                    missing()
                }
                Some(_) => Err(None),
            }
        }
        Some(other) => match ptruthy(Some(other)) {
            Some(false) => missing(),
            _ => Err(None),
        },
    }
}

/// `projects._now().isoformat(timespec="seconds")`: the instant in UTC.
pub(super) fn utc_stamp() -> String {
    let now = careerbrew_workday::now();
    format!("{}+00:00", now.naive_utc().format("%Y-%m-%dT%H:%M:%S"))
}

/// Holds `.projects.yaml.lock` as `projects.locked()` does (created in
/// append mode, then an exclusive lock), so a Python writer waits for us.
fn projects_lock(path: &Path) -> Option<std::fs::File> {
    let dir = path.parent()?;
    std::fs::create_dir_all(dir).ok()?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(".projects.yaml.lock"))
        .ok()?;
    file.lock().ok()?;
    Some(file)
}

/// Appends one row as `events.emit("work.promise", status="ok",
/// action=<action>, count=1)` writes it (keys sorted).
fn promise_event(ctx: &Ctx, action: &str) {
    use std::io::Write;
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut line = String::from("{\"action\": ");
    crate::render::py_string(action, &mut line);
    line.push_str(", \"count\": 1, \"event\": \"work.promise\", \"status\": \"ok\", \"ts\": ");
    crate::render::py_string(&crate::events::stamp(secs), &mut line);
    line.push_str(", \"v\": ");
    crate::render::py_string(crate::events::version(), &mut line);
    line.push_str("}\n");
    let logs = ctx.root.join("logs");
    if std::fs::create_dir_all(&logs).is_err() {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("events.jsonl"))
    {
        let _ = file.write_all(line.as_bytes());
    }
}

/// What a promise writer reads before it may write: the store, the file's
/// path and its projects.
struct PromiseFiles {
    context: careerbrew_vault::transfer::Context,
    path: std::path::PathBuf,
    projects: Vec<(Canon, Canon)>,
}

fn promise_files(ctx: &Ctx) -> Option<PromiseFiles> {
    let root = ctx.root.as_path();
    pin_local_clock(root)?;
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let path = root.join("work/projects.yaml");
    let projects = read_projects(&context.store(), &path, true)?;
    Some(PromiseFiles {
        context,
        path,
        projects,
    })
}

/// Save the ledger while the caller holds its lock.
fn promise_save(
    files: &PromiseFiles,
    projects: Vec<(Canon, Canon)>,
) -> Option<Result<(), careerbrew_vault::atomic::StoreError>> {
    let text =
        crate::pyyaml::safe_dump(&Canon::Map(vec![(ckey("projects"), Canon::Map(projects))]))?;
    Some(files.context.store().write_text(&files.path, &text))
}

fn with_project(
    projects: &[(Canon, Canon)],
    name: &str,
    record: Vec<(Canon, Canon)>,
) -> Vec<(Canon, Canon)> {
    let mut projects = projects.to_vec();
    if let Some((_, slot)) = projects
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
    {
        *slot = Canon::Map(record);
    }
    projects
}

fn promise_close(args: &Parsed, ctx: &Ctx, how: &str) -> Option<Outcome> {
    let name = args.text("name")?;
    let files = promise_files(ctx)?;
    let reviewed = match promise_record(&files.projects, name) {
        Ok(record) => record,
        Err(outcome) => return outcome,
    };
    let _lock = projects_lock(&files.path)?;
    let projects = read_projects(&files.context.store(), &files.path, true)?;
    let p = match promise_record(&projects, name) {
        Ok(p) => p,
        Err(outcome) => return outcome,
    };
    if !careerbrew_vault::lock::unchanged(Some(&reviewed), &p) {
        return Some(fail(
            "the promise changed while waiting. Review it with careerbrew work promise list",
            "US-99",
        ));
    }
    if promise_save(
        &files,
        with_project(&projects, name, closed_promise(p, how)?),
    )?
    .is_err()
    {
        return Some(fail("could not close the promise", "US-99"));
    }
    promise_event(ctx, how);
    Some(out(
        format!("promise {name} {how}: it left Commitments and the handoff\n"),
        0,
    ))
}

fn closed_promise(mut p: Vec<(Canon, Canon)>, how: &str) -> Option<Vec<(Canon, Canon)>> {
    // `{**{k: v for k, v in promise.items() if k not in (...)}, "closed": how}`.
    let mut promise = map_or_empty(pget(&p, "promise").ok()?)?;
    promise.retain(
        |(k, _)| !matches!(k, Canon::Str(k) if k == "pm_removed" || k == "manual_kept_day"),
    );
    pset(&mut promise, "closed", ckey(how));
    pset(&mut p, "promise", Canon::Map(promise));
    pset(&mut p, "archived_at", Canon::Str(utc_stamp()));
    Some(p)
}

/// The characters `str.split()` and `str.strip()` treat as whitespace.
fn py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn promise_step(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let name = args.text("name")?;
    let which = args.text("step")?;
    let text = args.text("text")?;
    // argparse's choices print usage and exit 2.
    if !PROMISE_STEPS.contains(&which) {
        return None;
    }
    let files = promise_files(ctx)?;
    let before = match promise_record(&files.projects, name) {
        Ok(p) => p,
        Err(outcome) => return outcome,
    };
    let closed = || {
        fail(
            &format!("{name} is closed (open it again: careerbrew work project unarchive {name})"),
            "US-99",
        )
    };
    if ptruthy(pget(&before, "archived_at").ok()?)? {
        return Some(closed());
    }
    let _lock = projects_lock(&files.path)?;
    let projects = read_projects(&files.context.store(), &files.path, true)?;
    let mut p = match promise_record(&projects, name) {
        Ok(p) => p,
        Err(outcome) => return outcome,
    };
    if ptruthy(pget(&p, "archived_at").ok()?)? {
        return Some(closed());
    }
    // `projects.label(text, "a step note", UPDATE_MAX)`, then the empty
    // check: both raise inside `locked()`, which has made the lock file.
    let note = text.trim_matches(py_space);
    let problem = if note.contains('\n') || note.chars().count() > UPDATE_MAX {
        Some(format!(
            "a step note is one line of at most {UPDATE_MAX} characters"
        ))
    } else if note.is_empty() {
        Some("a step needs one line of text: what was done".to_owned())
    } else {
        None
    };
    let at = utc_stamp();
    let mut promise = map_or_empty(pget(&p, "promise").ok()?)?;
    let mut steps = map_or_empty(pget(&promise, "steps").ok()?)?;
    let mut updates = match pget(&p, "updates").ok()? {
        Some(Canon::List(items)) => items.clone(),
        other if !ptruthy(other)? => Vec::new(),
        _ => return None,
    };
    if let Some(problem) = problem {
        return Some(fail(&problem, "US-99"));
    }
    pset(&mut steps, which, Canon::Str(at.clone()));
    let next = PROMISE_STEPS
        .into_iter()
        .find(|s| {
            !steps
                .iter()
                .any(|(k, _)| matches!(k, Canon::Str(k) if k == s))
        })
        .unwrap_or("status");
    pset(&mut promise, "steps", Canon::Map(steps));
    pset(&mut p, "promise", Canon::Map(promise));
    updates.push(Canon::Map(vec![
        (ckey("at"), Canon::Str(at)),
        (ckey("kind"), ckey("project")),
        (ckey("text"), Canon::Str(format!("{which}: {note}"))),
    ]));
    let keep = updates.len().saturating_sub(UPDATES_KEPT);
    updates.drain(..keep);
    pset(&mut p, "updates", Canon::List(updates));
    if promise_save(&files, with_project(&projects, name, p))?.is_err() {
        return Some(fail("could not save the promise step", "US-99"));
    }
    promise_event(ctx, which);
    Some(out(
        format!("promise {name}: {which} recorded; next: {next}\n"),
        0,
    ))
}

// ---------- work promise scan and add (wave 6) ----------

/// `promises.KINDS`: the own event kinds a promise can come from.
const PROMISE_KINDS: [&str; 7] = [
    "dm", "message", "mention", "reply", "mail", "comment", "event",
];

/// Python's truth value of a value read from JSON.
fn json_truthy(value: Option<&Value>) -> bool {
    match value {
        None => false,
        Some(v) if v.is_null() => false,
        Some(v) => {
            if let Some(b) = v.as_bool() {
                b
            } else if let Some(s) = v.as_str() {
                !s.is_empty()
            } else if let Some(items) = v.as_array() {
                !items.is_empty()
            } else if let Some(map) = v.as_object() {
                !map.is_empty()
            } else {
                v.as_f64().is_some_and(|n| n != 0.0)
            }
        }
    }
}

/// Read feed objects with Python's line boundaries. Refuse a row if its
/// value could parse differently or is not an object.
fn feed_rows(store: &careerbrew_vault::store::Store, path: &Path) -> Option<Vec<Value>> {
    if std::fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    let text = store
        .read_text(path, Some(""), false)
        .ok()?
        .unwrap_or_default();
    let mut rows = Vec::new();
    for line in careerbrew_policy::text::splitlines(&text) {
        if line.trim_matches(py_space).is_empty() {
            continue;
        }
        let row = careerbrew_vault::json_yaml::json_read(line).ok()?;
        if !matches!(row, Canon::Map(_)) || !plain_canon(&row) {
            return None;
        }
        rows.push(careerbrew_setup::value::from_canon(&row));
    }
    Some(rows)
}

/// `promises.candidate(row)`: an own, sent, non-personal event.
fn promise_candidate(row: &Value) -> bool {
    row.get("actor").and_then(Value::as_str) == Some("me")
        && row
            .get("kind")
            .and_then(Value::as_str)
            .is_some_and(|kind| PROMISE_KINDS.contains(&kind))
        && !json_truthy(row.get("personal"))
        && row.get("source").and_then(Value::as_str) != Some("pagerduty")
}

/// Scan the saved originals of the owner's own, non-personal events.
fn promise_scan(ctx: &Ctx) -> Option<Outcome> {
    let terms = ctx.say_terms()?;
    use careerbrew_projects::{project_priority, promises};
    let root = ctx.root.as_path();
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let mut originals = std::collections::BTreeMap::new();
    for row in feed_rows(&store, &root.join("work/feed/originals.jsonl"))? {
        originals.insert(row.get("id")?.as_str()?.to_owned(), row);
    }
    let rows = feed_rows(&store, &root.join("work/feed/events.jsonl"))?;
    let mut kept = 0usize;
    let mut pairs = Vec::new();
    for row in &rows {
        if !promise_candidate(row) {
            continue;
        }
        let id = row.get("id")?.as_str()?;
        let Some(original) = originals.get(id) else {
            continue;
        };
        kept += 1;
        if json_truthy(original.get("text")) {
            pairs.push((id, row, original["text"].as_str()?));
        }
    }
    let mut made = 0usize;
    if !pairs.is_empty() {
        let path = root.join("work/projects.yaml");
        let projects = read_projects(&store, &path, true)?;
        let mut pending = Vec::new();
        let mut details = Vec::new();
        for &(id, row, source) in &pairs {
            let name = promises::name_for(id);
            if pget(&projects, &name).ok()?.is_some() {
                continue;
            }
            let at = careerbrew_vault::clock::aware_at(row["at"].as_str()?)?;
            let local = at
                .with_timezone(&careerbrew_tutor::local_zone(root))
                .date_naive();
            if let Some(found) = promises::detect_hidden(source, local, &terms) {
                pending.push((name, row, found));
            }
        }
        for (_, row, source) in pairs {
            if let Some(prior) = promises::clarification(&rows, row, source, |id| {
                pget(&projects, id).ok().flatten().is_some()
                    || pending.iter().any(|(name, _, _)| name == id)
            }) {
                details.push((prior, source));
            }
        }
        if !pending.is_empty() || !details.is_empty() {
            pin_local_clock(root)?;
            let settings =
                careerbrew_projects::read_yaml(root, "settings.yaml", Value::Null).ok()?;
            let layers = ctx.team_layers()?;
            let effective = settings.get("project_priority").cloned().or_else(|| {
                layers
                    .get("project_priority")
                    .map(|(value, _)| careerbrew_setup::value::from_canon(value))
            });
            let entries = effective
                .as_ref()
                .map(project_priority::entries_from)
                .unwrap_or_default();
            let _lock = projects_lock(&path)?;
            let mut projects = read_projects(&store, &path, true)?;
            for (name, row, found) in pending {
                if pget(&projects, &name).ok()?.is_some() {
                    continue;
                }
                let record = scanned_promise(row, &found, &rows, &entries, &projects, &terms)?;
                projects.push((ckey(&name), record));
                made += 1;
            }
            let mut changed = false;
            for (prior, detail) in details {
                let Some((_, record)) = projects.iter_mut().find(|(key, _)| *key == ckey(&prior))
                else {
                    continue;
                };
                let project = careerbrew_setup::value::from_canon(record);
                if let Some(title) = promises::clarified_title(&project, detail, &terms) {
                    let Canon::Map(fields) = record else {
                        return None;
                    };
                    pset(fields, "title", ckey(&title));
                    changed = true;
                }
            }
            if made > 0 || changed {
                let text = crate::pyyaml::safe_dump(&Canon::Map(vec![(
                    ckey("projects"),
                    Canon::Map(projects),
                )]))?;
                if store.write_text(&path, &text).is_err() {
                    return Some(fail(
                        "could not save the promise ledger; check work/projects.yaml and retry",
                        "US-99",
                    ));
                }
                let _ = careerbrew_feed::emit(
                    root,
                    "work.promise",
                    vec![
                        ("action", ckey("track")),
                        ("count", Canon::Int(made.into())),
                        ("status", ckey("ok")),
                    ],
                );
            }
        }
    }
    // After the last step that can hand the scan to Python. A failed close
    // leaves the ask open.
    let _ = careerbrew_projects::asks::close_answered(root, &rows);
    Some(out(
        format!("promises: {made} new from {kept} sent message(s) still kept\n"),
        0,
    ))
}

/// A saved message becomes a promise with the same link and recipient as its feed record.
fn scanned_promise(
    row: &Value,
    found: &Value,
    rows: &[Value],
    ranked: &[Value],
    projects: &[(Canon, Canon)],
    terms: &[String],
) -> Option<Canon> {
    let optional = |value: &Value| {
        if value.is_null() {
            Some(String::new())
        } else {
            value.as_str().map(str::to_owned)
        }
    };
    let id = row["id"].as_str()?;
    let at = row["at"].as_str()?;
    let thread = careerbrew_feed::feed::thread_key(row, ranked);
    let mut recipient = None;
    if !thread.is_empty() {
        for other in rows {
            if other["actor"] != "other"
                || careerbrew_feed::feed::thread_key(other, ranked) != thread
            {
                continue;
            }
            let other_at = other["at"].as_str()?;
            let other_id = other["id"].as_str()?;
            let from = optional(&other["from"])?;
            if other_at <= at
                && other_id != id
                && !from.is_empty()
                && recipient
                    .as_ref()
                    .is_none_or(|(key, _)| (other_at, other_id) > *key)
            {
                recipient = Some(((other_at, other_id), from));
            }
        }
    }
    let channel = optional(&row["channel"])?;
    let to = match recipient {
        Some((_, from)) => cut(&from, 80, terms),
        None if !channel.is_empty() => cut(&format!("#{channel}"), 80, terms),
        None => String::new(),
    };
    let project = optional(&row["project"])?;
    let want = project.trim_matches(py_space).to_lowercase();
    let mut parent = None;
    if !want.is_empty() {
        for (name, value) in projects {
            let Canon::Str(name) = name else { return None };
            if item_text(value, "kind") != "promise"
                && (want == name.to_lowercase()
                    || want
                        == item_text(value, "title")
                            .trim_matches(py_space)
                            .to_lowercase())
                && parent.is_none_or(|old| name.as_str() < old)
            {
                parent = Some(name.as_str());
            }
        }
    }
    let title = cut(&py_words(found["what"].as_str()?), TITLE_MAX, terms);
    let url = optional(&row["url"])?;
    let kind = if row["source"] == "slack" {
        "chat"
    } else {
        "url"
    };
    let source =
        (url.starts_with("https://") || url.starts_with("http://")).then_some((kind, url.as_str()));
    new_promise_record(
        &title,
        &to,
        found["due"].as_str()?,
        id,
        at,
        parent.unwrap_or(""),
        source,
    )
}

/// Normalize the calendar, compact, and week-date forms accepted by Python.
pub(super) fn iso_date(text: &str) -> Option<String> {
    use chrono::Datelike;

    let (date, format) = match text.as_bytes() {
        [_, _, _, _, b'-', b'W', _, _] => (format!("{text}-1"), "%G-W%V-%u"),
        [_, _, _, _, b'W', _, _] => (format!("{text}1"), "%GW%V%u"),
        [_, _, _, _, b'-', b'W', _, _, b'-', _] => (text.to_owned(), "%G-W%V-%u"),
        [_, _, _, _, b'W', _, _, _] => (text.to_owned(), "%GW%V%u"),
        [_, _, _, _, b'-', _, _, b'-', _, _] => (text.to_owned(), "%Y-%m-%d"),
        [_, _, _, _, _, _, _, _] => (text.to_owned(), "%Y%m%d"),
        _ => return None,
    };
    let day = chrono::NaiveDate::parse_from_str(&date, format).ok()?;
    ((1..=9999).contains(&day.year()) && day.format(format).to_string() == date)
        .then(|| day.to_string())
}

/// `promises.add` writes a fresh random incarnation ID.
fn promise_add(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let title = args.text("text")?;
    let due = args.text("due").unwrap_or("");
    let link = args.text("link").unwrap_or("");
    let due_day = if due.is_empty() {
        String::new()
    } else if let Some(day) = iso_date(due.trim_matches(py_space)) {
        day
    } else {
        let shown = careerbrew_policy::approvals::py_repr(due);
        return Some(fail(
            &format!("the due day looks like 2026-11-03, not {shown}"),
            "US-99",
        ));
    };
    if !link.is_empty() && !(link.starts_with("https://") || link.starts_with("http://")) {
        return Some(fail("a promise's link is an http(s) link", "US-99"));
    }
    let root = ctx.root.as_path();
    pin_local_clock(root)?;
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let path = root.join("work/projects.yaml");
    promise_add_record(args, ctx, title, &due_day, &context, &path)
}

/// `" ".join(text.split())`.
fn py_words(text: &str) -> String {
    text.split(py_space)
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The send time a permalink names, in this home's zone. A time ahead of
/// the clock is not believed.
fn sent_stamp(root: &Path, seconds: i64) -> Option<String> {
    let at = chrono::DateTime::from_timestamp(seconds, 0)?;
    (at <= careerbrew_projects::now()).then(|| {
        at.with_timezone(&careerbrew_tutor::local_zone(root))
            .format("%Y-%m-%dT%H:%M:%S%:z")
            .to_string()
    })
}

/// A sent ask is a promise record that also names what it waits for.
fn mark_ask(record: &mut Canon, thread: &str) {
    let Canon::Map(pairs) = record else {
        return;
    };
    for (key, value) in pairs {
        if *key == ckey("promise") {
            if let Canon::Map(promise) = value {
                promise.push((ckey("ask"), Canon::Bool(true)));
                if !thread.is_empty() {
                    promise.push((ckey("thread"), ckey(thread)));
                }
            }
        }
    }
}

/// `promises.add` once its checks pass: picks the name, then
/// `projects.add_promise` under the project-file lock. The file is read
/// again under the lock, so a writer that saved in between is kept, and
/// every refusal comes before the write. `due` is the checked day or "".
/// The caller has pinned the clock (`pin_clock`).
fn promise_add_record(
    args: &Parsed,
    ctx: &Ctx,
    title: &str,
    due: &str,
    context: &careerbrew_vault::transfer::Context,
    path: &Path,
) -> Option<Outcome> {
    let link = args.text("link").unwrap_or("");
    let parent = args.text("parent").unwrap_or("");
    let to = args.text("to").unwrap_or("");
    // `made_at` (local, with its offset) and `created_at` (UTC) read the
    // same pinned instant.
    let ask = args.flag("ask");
    let place = ask.then(|| careerbrew_projects::asks::place(link));
    let made_at = place
        .as_ref()
        .and_then(|place| sent_stamp(ctx.root.as_path(), place.sent?))
        .unwrap_or_else(local_stamp);
    let store = context.store();
    read_projects(&store, path, true)?;
    let _lock = projects_lock(path)?;
    let projects = read_projects(&store, path, true)?;
    // `name_for(f"manual:{made_at}:{title}:{n}")`, the first name not taken.
    let mut n = 0u32;
    let name = loop {
        let digest = careerbrew_day::sha256_hex(&format!("manual:{made_at}:{title}:{n}"));
        let name = format!("promise-{}", &digest[..8]);
        if pget(&projects, &name).ok()?.is_none() {
            break name;
        }
        n += 1;
    };
    let words = py_words(title);
    if words.is_empty() {
        return Some(fail(
            "a promise needs one line of text: what you promised",
            "US-99",
        ));
    }
    if !parent.is_empty() && pget(&projects, parent).ok()?.is_none() {
        let mut names: Vec<&str> = projects
            .iter()
            .filter_map(|(key, _)| match key {
                Canon::Str(name) => Some(name.as_str()),
                _ => None,
            })
            .collect();
        names.sort_unstable();
        let have = if names.is_empty() {
            "none yet".to_owned()
        } else {
            names.join(", ")
        };
        return Some(fail(
            &format!("unknown project {parent} (fix: `careerbrew work project add {parent}`; have: {have})"),
            "US-99",
        ));
    }
    let terms = ctx.say_terms().unwrap_or_default();
    let title = careerbrew_policy::outputs::cut(&words, TITLE_MAX, &terms);
    // Python stores the cut recipient in the promise payload as given.
    let to = careerbrew_policy::outputs::cut(&py_words(to), 80, &terms);
    let source = (!link.is_empty()).then_some(("url", link));
    let mut record = new_promise_record(&title, &to, due, "", &made_at, parent, source)?;
    let thread = place.map(|place| place.thread).unwrap_or_default();
    if ask {
        mark_ask(&mut record, &thread);
    }
    let mut every = projects;
    every.push((ckey(&name), record));
    let text = crate::pyyaml::safe_dump(&Canon::Map(vec![(ckey("projects"), Canon::Map(every))]))?;
    if context.store().write_text(path, &text).is_err() {
        return Some(fail("could not save the promise", "US-99"));
    }
    promise_event(ctx, "add");
    let closing = format!("close it with: careerbrew work promise done {name}");
    let message = match (ask, thread.is_empty()) {
        (false, _) => format!("promise {name} tracked; {closing}\n"),
        (true, true) => format!("ask {name} tracked; {closing}\n"),
        (true, false) => {
            format!("ask {name} tracked; a reply in its thread closes it, or {closing}\n")
        }
    };
    Some(out(message, 0))
}

/// Both promise entry points keep the ledger's field order.
fn new_promise_record(
    title: &str,
    to: &str,
    due: &str,
    event: &str,
    made_at: &str,
    parent: &str,
    source: Option<(&str, &str)>,
) -> Option<Canon> {
    let id = careerbrew_projects::projects::new_record()["incarnation_id"]
        .as_str()?
        .to_owned();
    if id.len() != 32
        || !id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return None;
    }
    // The tagged form `Canon::from_json` reads (`{"t": "int", "v": "7"}`).
    let stale = Canon::from_json(&serde_json::json!({
        "t": "int",
        "v": DEFAULT_STALE_DAYS.to_string(),
    }))
    .ok()?;
    let mut sources = Vec::new();
    if let Some((kind, link)) = source {
        sources.push(Canon::Map(vec![
            (ckey("kind"), ckey(kind)),
            (ckey("ref"), ckey(link)),
            (ckey("checked_at"), Canon::Null),
            (ckey("status"), ckey("")),
            (ckey("reference"), Canon::Bool(true)),
        ]));
    }
    let mut record = vec![
        (ckey("incarnation_id"), Canon::Str(id)),
        (ckey("created_at"), Canon::Str(utc_stamp())),
        (ckey("memory"), ckey("")),
        (ckey("stale_after_days"), stale),
        (ckey("sources"), Canon::List(sources)),
        (ckey("tasks"), Canon::List(Vec::new())),
        (ckey("kind"), ckey("promise")),
        (ckey("title"), ckey(title.trim_matches(py_space))),
        (
            ckey("promise"),
            Canon::Map(vec![
                (ckey("event"), ckey(event)),
                (ckey("to"), ckey(to)),
                (ckey("due"), ckey(due)),
                (ckey("made_at"), ckey(made_at)),
                (ckey("steps"), Canon::Map(Vec::new())),
            ]),
        ),
    ];
    if !parent.is_empty() {
        pset(&mut record, "parent", Canon::Str(parent.to_owned()));
    }
    Some(Canon::Map(record))
}

// ---------- the day inbox (wave 7, #1255) ----------
//
// The inbox itself is `careerbrew_day::inbox`, shared with the web app.
// `day suggest` serves the error for an unknown plugin. `day suggestions`
// serves only when no decision could lower a weight.

fn cstr<'a>(value: &'a Canon, key: &str) -> Option<&'a str> {
    match get(value, key) {
        Some(Canon::Str(text)) => Some(text),
        _ => None,
    }
}

/// The vault context when the key path resolves as Python's
/// `keyfile.key_path` does (copied from `rust24`).
pub(crate) fn inbox_vault() -> Option<careerbrew_vault::transfer::Context> {
    if std::env::var("HOME").map_or(true, |home| home.is_empty()) {
        return None;
    }
    if let Ok(key) = std::env::var("CAREERBREW_KEY_FILE") {
        if key.starts_with('~') && key != "~" && !key.starts_with("~/") {
            return None;
        }
    }
    careerbrew_vault::transfer::Context::from_env().ok()
}

/// `calendar.now().isoformat(timespec="seconds")` after `pin_clock`.
fn local_stamp() -> String {
    careerbrew_workday::now()
        .format("%Y-%m-%dT%H:%M:%S%:z")
        .to_string()
}

/// One event of a written inbox decision.
pub(crate) fn inbox_event(ctx: &Ctx, event: &inbox::Event) {
    let fields = event
        .fields
        .iter()
        .map(|(key, value)| {
            let value = match value {
                inbox::Field::Text(text) => Canon::Str(text.clone()),
                inbox::Field::Int(n) => Canon::Int((*n as u64).into()),
            };
            (*key, value)
        })
        .collect();
    let _ = careerbrew_feed::emit(&ctx.root, event.name, fields);
}

/// One `say` call.
fn say_one(text: &str, terms: &[String]) -> Option<String> {
    Some(super::said(out(format!("{text}\n"), 0), terms, Said::One)?.stdout)
}

fn inbox_stopped(ctx: &Ctx, command: &str, stop: inbox::Stop, terms: &[String]) -> Option<Outcome> {
    match stop {
        inbox::Stop::Refuse(reason) => super::said(
            super::rust14::cli_error(ctx, command, "inboxerror", saved_refusal(reason)?),
            terms,
            Said::One,
        ),
        inbox::Stop::Raise { class, message } => super::said(
            super::rust14::cli_error(ctx, command, &class.to_ascii_lowercase(), &message),
            terms,
            Said::One,
        ),
    }
}

/// The sentence for a damaged, hand-made or special input. Any other reason
/// is left to Python.
pub(super) fn saved_refusal(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "a tasks file that careerbrew did not write as it is" => {
            "work/tasks.yaml was edited by hand, so restore it from a good backup before deciding this item."
        }
        "a task link that is not text" => {
            "a task in work/tasks.yaml has a link that is not text, so correct it with careerbrew data edit work/tasks.yaml."
        }
        "another account's `~` folder" => {
            "that path uses another account's home folder, so give an absolute path."
        }
        "an inbox file of another shape"
        | "a stored row that is not a map"
        | "an inbox that is not a plain file"
        | "an open inbox item with no type"
        | "an inbox item with no data"
        | "an inbox item with a missing field" => {
            "the saved inbox is damaged, so restore day/inbox.json from a good backup."
        }
        "a signal-resets file that is not JSON" | "a signal-resets file of another shape" => {
            "the saved signal resets are damaged, so restore day/signal-resets.json from a good backup."
        }
        "an installed plugin source this reader cannot read" => {
            "a source file of an installed plugin cannot be read, so run careerbrew plugin list and update or remove that plugin."
        }
        "a ladder file this reader cannot read" => {
            "a ladder file cannot be read, so correct it or remove it from the ladders folder."
        }
        "a feed this reader cannot read" | "the current feed asks cannot be read" => {
            "the work feed cannot be read, so restore work/feed/events.jsonl from a good backup."
        }
        "a feed or a rule file this reader cannot read" => {
            "the work feed or its rules cannot be read, so correct work/feed-rules.yaml with careerbrew data edit work/feed-rules.yaml."
        }
        _ => return None,
    })
}

/// A write failed after the first one could have happened, so Python must not
/// run the command again. The exit code and the event row are Python's.
fn inbox_not_saved(ctx: &Ctx, command: &str, kind: ErrorKind, terms: &[String]) -> Option<Outcome> {
    let class = match kind {
        ErrorKind::PermissionDenied => "permissionerror",
        ErrorKind::NotFound => "filenotfounderror",
        _ => "oserror",
    };
    let message = "could not update the inbox (breaks US-74)";
    let mut outcome = super::rust14::cli_error(ctx, command, class, message);
    // Python re-raises any other `OSError`: nothing on stdout.
    if class == "oserror" {
        outcome.stderr = std::mem::take(&mut outcome.stdout);
        outcome.code = 1;
        return Some(outcome);
    }
    super::said(outcome, terms, Said::One)
}

/// The local time and the same instant in UTC for the inbox.
pub(crate) fn inbox_now(root: &Path) -> Option<(String, chrono::DateTime<chrono::Utc>)> {
    pin_local_clock(root)?;
    let now = local_stamp();
    let utc = careerbrew_vault::clock::aware_at(&now)?.with_timezone(&chrono::Utc);
    Some((now, utc))
}

/// `cmd_day_decide`.
fn day_decide(
    command: &str,
    args: &Parsed,
    ctx: &Ctx,
    terms: &[String],
    started: std::time::Instant,
) -> Option<Outcome> {
    let id = args.text("id")?;
    let action = match command {
        "day.accept" => inbox::Action::Accept,
        "day.dismiss" => inbox::Action::Dismiss,
        "day.reopen" => inbox::Action::Reopen,
        _ => inbox::Action::Answer(args.text("text")?),
    };
    let root = ctx.root.as_path();
    let (now, _) = inbox_now(root)?;
    let context = inbox_vault()?;
    let store = context.store();
    let mut plan = match inbox::decide_with_sources(
        &store,
        root,
        || Ok(now.clone()),
        id,
        action,
        |_| Ok(()),
        Some(super::rust28absorb::accepted_source),
    ) {
        Ok(plan) => plan,
        Err(stop) => return inbox_stopped(ctx, command, stop, terms),
    };
    let status = cstr(plan.item(id)?, "status")?.to_owned();
    if let Err(kind) = plan.commit(&mut |event| inbox_event(ctx, event)).ok()? {
        return inbox_not_saved(ctx, command, kind, terms);
    }
    let outcome = out(say_one(&format!("{id} {status}"), terms)?, 0);
    if command != "day.accept" {
        return Some(outcome);
    }
    // `cli.main` logs `day.accept` with `saves=inbox`
    // (`time_saved.COMMAND_ACTION`), which the shared row has no field for.
    let ms = started.elapsed().as_millis() as u64;
    crate::events::ran();
    let _ = careerbrew_feed::emit(
        root,
        "cli.run",
        vec![
            ("command", Canon::Str(command.into())),
            ("status", ckey("ok")),
            ("ms", Canon::Int(ms.into())),
            ("saves", ckey("inbox")),
            ("via", Canon::Str(ctx.env.caps.via.into())),
        ],
    );
    Some(Outcome {
        emit_event: false,
        ..outcome
    })
}

/// `cmd_day_group`.
fn day_group(command: &str, args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let group = args.text("group")?;
    let show = ctx.business_visibility()?;
    if show && !super::unowned::utf8_stdout() {
        return None;
    }
    let accept = command == "day.accept-all";
    let action = if accept { "accept" } else { "dismiss" };
    let root = ctx.root.as_path();
    let (now, utc) = inbox_now(root)?;
    let context = inbox_vault()?;
    let store = context.store();
    std::fs::create_dir_all(root.join("day")).ok()?;
    let view = match inbox::view(&store, root, utc) {
        Ok(view) => view,
        Err(stop) => return inbox_stopped(ctx, command, stop, terms),
    };
    let Canon::List(groups) = inbox::get(&view, "groups")? else {
        return None;
    };
    let Some(row) = groups.iter().find(|g| cstr(g, "id") == Some(group)) else {
        let line = format!("no open group {group} (see: careerbrew day inbox)");
        return Some(out(say_one(&line, terms)?, 1));
    };
    let Some(Canon::List(ids)) = inbox::get(row, "ids") else {
        return None;
    };
    let mut ids: Vec<String> = ids
        .iter()
        .map(|id| match id {
            Canon::Str(id) => Some(id.clone()),
            _ => None,
        })
        .collect::<Option<_>>()?;
    let count = ids.len();
    ids.sort();
    let digest = careerbrew_day::sha256_hex(&serde_json::to_string(&(group, &ids)).ok()?);
    let review = &digest[..8];
    if !args.flag("yes") {
        let mut stdout = String::new();
        if show {
            let line = format!(
                "would {action} all {count}: {}\n{}",
                cstr(row, "label")?,
                cstr(row, action)?
            );
            stdout.push_str(&say_one(&line, terms)?);
        }
        let line = format!(
            "not done: add --yes --count {count} --review {review} to {action} all {count} (agents: only after the user says yes)"
        );
        stdout.push_str(&say_one(&line, terms)?);
        return Some(out(stdout, 2));
    }
    if args.int("count").is_some_and(|n| n != count as i64) {
        let seen = args.int("count")?;
        let line = format!(
            "not done: group {group} now holds {count} suggestions, not {seen}; look again (careerbrew day {action}-all {group})"
        );
        return Some(out(say_one(&line, terms)?, 1));
    }
    let mut emit = |event: &inbox::Event| inbox_event(ctx, event);
    if args.text("review") != Some(review) {
        let line = format!("not done: look again (careerbrew day {action}-all {group})");
        return Some(out(say_one(&line, terms)?, 1));
    }
    let done = inbox::decide_group(
        &store,
        root,
        &now,
        utc,
        group,
        accept,
        &ids,
        &mut emit,
        Some(super::rust28absorb::accepted_source),
    );
    let (result, saved) = match done {
        Ok(done) => done,
        Err(inbox::Stop::Raise {
            class: "GroupChanged",
            message,
        }) => {
            return Some(out(say_one(&message, terms)?, 1));
        }
        Err(_) if careerbrew_vault::write_mark::started() => {
            return inbox_not_saved(ctx, command, ErrorKind::Other, terms);
        }
        Err(stop) => return inbox_stopped(ctx, command, stop, terms),
    };
    if let Err(kind) = saved {
        return inbox_not_saved(ctx, command, kind, terms);
    }
    let mut line = format!("{group}: {} {action}ed", result.decided);
    if !result.failed.is_empty() {
        line += &format!(", {} failed (still open)", result.failed.len());
    }
    if result.left > 0 {
        line += &format!(", {} added since (still open)", result.left);
    }
    let mut stdout = say_one(&line, terms)?;
    for (id, error) in &result.failed {
        stdout.push_str(&say_one(&format!("  {id}: {error}"), terms)?);
    }
    Some(out(stdout, i32::from(!result.failed.is_empty())))
}

/// `f"{text:<width}"`: padded with spaces to `width` characters.
fn pad(text: &str, width: usize) -> String {
    let n = text.chars().count();
    format!("{text}{}", " ".repeat(width.saturating_sub(n)))
}

/// `_suggestion_rows()`: keep the last row at the first position for each ref.
pub(super) fn suggestion_rows(
    store: &careerbrew_vault::store::Store<'_>,
    root: &Path,
) -> Option<Vec<Canon>> {
    let path = root.join("day/suggestions.jsonl");
    if std::fs::symlink_metadata(&path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    let text = store.read_text(&path, None, true).ok()?.unwrap_or_default();
    // `_suggestion_rows()`: one row per (origin, ref); the last write wins,
    // at the first one's place.
    let mut rows: Vec<((String, String), Canon)> = Vec::new();
    for line in careerbrew_policy::text::splitlines(&text) {
        if line.chars().all(py_space) {
            continue;
        }
        let row = careerbrew_vault::json_yaml::json_read(line).ok()?;
        if !plain_canon(&row) || !matches!(row, Canon::Map(_)) {
            return None;
        }
        if get(&row, "plugin").is_none() {
            continue;
        }
        for name in ["plugin", "origin", "ref", "what", "why"] {
            cstr(&row, name)?;
        }
        if cstr(&row, "origin")? != format!("plugin:{}", cstr(&row, "plugin")?) {
            return None;
        }
        let key = (
            cstr(&row, "origin")?.to_owned(),
            cstr(&row, "ref")?.to_owned(),
        );
        match rows.iter_mut().find(|(k, _)| *k == key) {
            Some((_, slot)) => *slot = row,
            None => rows.push((key, row)),
        }
    }
    Some(rows.into_iter().map(|(_, row)| row).collect())
}

/// `day suggestions [--plugin P]`, including the owner's stored decisions.
fn inbox_suggestions(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    use careerbrew_day::signals;
    let root = ctx.root.as_path();
    let (_, utc) = inbox_now(root)?;
    let context = inbox_vault()?;
    let store = context.store();
    std::fs::create_dir_all(root.join("day")).ok()?;
    let items = inbox::load(&store, root).ok()?.1;
    let resets = super::rust14::read_json(root, "day/signal-resets.json")?;
    let counts = signals::inbox_counts(&items, get(&resets, "resets"), utc).ok()?;
    let rows = suggestion_rows(&store, root)?;
    let only = args.text("plugin").unwrap_or("");
    let mut stdout = String::new();
    let mut plugins: Vec<String> = Vec::new();
    let mut count = 0;
    for row in &rows {
        let plugin = cstr(row, "plugin")?;
        if !only.is_empty() && plugin != only {
            continue;
        }
        let reference = cstr(row, "ref")?;
        let digest = careerbrew_vault::helpers::digest(&[
            ckey("plugin"),
            Canon::Str(format!("{plugin}:{reference}")),
        ])
        .ok()?;
        let id = format!("plugin-{}", digest.get(..8)?);
        // `{i["id"]: i["status"] for i in every}`: the last item wins.
        let status = items
            .iter()
            .rev()
            .find(|i| cstr(i, "id") == Some(&id))
            .map_or(Some("open"), |i| cstr(i, "status"))?;
        stdout.push_str(&format!(
            "{} {} {} {reference}\n",
            pad(&id, 20),
            pad(plugin, 14),
            pad(status, 10)
        ));
        count += 1;
        if !plugins.iter().any(|p| p == plugin) {
            plugins.push(plugin.to_owned());
        }
    }
    if count > 0 {
        stdout.push_str(&format!("{count} plugin suggestion(s)\n"));
    } else {
        stdout.push_str("no plugin suggestions\n");
    }
    plugins.sort_unstable();
    for plugin in plugins {
        let key = ("plugin".to_owned(), format!("plugin:{plugin}"));
        let weight = careerbrew_career::py::float_repr(signals::weight_of(counts.get(&key)));
        stdout.push_str(&format!(
            "{plugin}: next suggestions rank with weight {weight} (1.0 = no dismissals; lower = you dismiss more than you accept)\n"
        ));
    }
    Some(out(stdout, 0))
}

// ---------- day handoff (wave 8) ----------

/// `handoff.SECTIONS` with `handoff.TITLES`, in Python's order.
const HANDOFF_SECTIONS: [(&str, &str); 9] = [
    ("calendar", "Tomorrow's calendar"),
    ("prs", "Open PRs"),
    ("waiting", "Waiting on others"),
    ("questions", "Open questions"),
    ("promises", "Promises you made"),
    ("unverified", "Claims not verified yet"),
    ("lessons", "Rules and lessons learned"),
    ("gotchas", "Gotchas"),
    ("projects", "Project sessions"),
];

/// `handoff.MAX_TEXT`.
const HANDOFF_MAX_TEXT: usize = 200;

/// `handoff.path_for(day)`.
fn handoff_path(root: &Path, day: &str) -> std::path::PathBuf {
    root.join(format!("day/handoff-{day}.json"))
}

/// `handoff.load(day)`: the day file's items, each a map with distinct
/// text keys, a text `id` and `section`, a text `link` (or none), and only
/// values `canon_json` spells as `json.dumps` does. None (refuse) for any
/// other shape, a read error, or a path that is not a plain file.
fn handoff_load(store: &careerbrew_vault::store::Store, path: &Path) -> Option<Vec<Canon>> {
    if std::fs::symlink_metadata(path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    let data = store.read_json(path, Canon::Null, true).ok()?;
    if !plain_canon(&data) {
        return None;
    }
    let items = match &data {
        Canon::Map(pairs) => match pget(pairs, "items").ok()? {
            None => return Some(Vec::new()),
            Some(Canon::List(items)) => items.clone(),
            Some(_) => return None,
        },
        // `read_json(...) or {}`: a falsy value reads as no items.
        other if !ptruthy(Some(other))? => return Some(Vec::new()),
        _ => return None,
    };
    for item in &items {
        let Canon::Map(pairs) = item else {
            return None;
        };
        if !matches!(pget(pairs, "id").ok()?, Some(Canon::Str(_)))
            || !matches!(pget(pairs, "section").ok()?, Some(Canon::Str(_)))
            || !matches!(pget(pairs, "link").ok()?, None | Some(Canon::Str(_)))
        {
            return None;
        }
    }
    Some(items)
}

fn item_text<'a>(item: &'a Canon, key: &str) -> &'a str {
    match get(item, key) {
        Some(Canon::Str(text)) => text,
        _ => "",
    }
}

/// `handoff.latest_before(day)`: the newest non-empty handoff of an
/// earlier day. Ignore names without a valid date. Refuse if an earlier
/// handoff cannot be read.
pub(super) fn handoff_latest_before(
    store: &careerbrew_vault::store::Store,
    root: &Path,
    today: &str,
) -> Option<(Option<String>, Vec<Canon>)> {
    handoff_matching_before(store, root, today, |items| !items.is_empty(), None)
}

/// The newest earlier handoff that `matches`. With `skipped`, a file that
/// cannot be read is passed over and named there; without it, None.
fn handoff_matching_before(
    store: &careerbrew_vault::store::Store,
    root: &Path,
    today: &str,
    matches: impl Fn(&[Canon]) -> bool,
    mut skipped: Option<&mut Vec<String>>,
) -> Option<(Option<String>, Vec<Canon>)> {
    let mut found = Vec::new();
    if let Ok(entries) = std::fs::read_dir(root.join("day")) {
        for entry in entries {
            let name = entry.ok()?.file_name().into_string().ok()?;
            let Some(stem) = name
                .strip_prefix("handoff-")
                .and_then(|rest| rest.strip_suffix(".json"))
            else {
                continue;
            };
            let rel = format!("day/{name}");
            if !super::rust15::day_input(&rel) {
                if super::rust15::handoff_copy(&rel) {
                    if let Some(files) = skipped.as_deref_mut() {
                        files.push(name.escape_debug().to_string());
                    }
                }
                continue;
            }
            found.push(stem.to_owned());
        }
    }
    found.sort_by(|a, b| b.cmp(a));
    for day in found {
        if day.as_str() < today {
            let path = handoff_path(root, &day);
            if skipped.is_none() && path.is_symlink() {
                return super::rust15::linked_input();
            }
            let Some(items) = handoff_load(store, &path) else {
                skipped.as_deref_mut()?.push(format!("handoff-{day}.json"));
                continue;
            };
            if matches(&items) {
                return Some((Some(day), items));
            }
        }
    }
    Some((None, Vec::new()))
}

/// One promise record as `promises.view` reads it, for the handoff.
struct LivePromise {
    /// The handoff item's text; None when it is hidden.
    text: Option<String>,
    name: String,
    due: String,
    made_at: String,
    url: String,
    archived: bool,
    ask: bool,
}

/// A stored text field: absent is "", anything but text refuses.
fn text_or_empty(value: Option<&Canon>) -> Option<String> {
    match value {
        None => Some(String::new()),
        Some(Canon::Str(text)) => Some(text.clone()),
        Some(_) => None,
    }
}

/// `value or {}` read as a dict of distinct text keys; None refuses.
fn falsy_or_map(value: Option<&Canon>) -> Option<&[(Canon, Canon)]> {
    match value {
        Some(Canon::Map(pairs)) => {
            pget(pairs, "").ok()?;
            let mut seen: Vec<&Canon> = Vec::new();
            for (k, _) in pairs {
                if seen.contains(&k) {
                    return None;
                }
                seen.push(k);
            }
            Some(pairs)
        }
        other if !ptruthy(other)? => Some(&[]),
        _ => None,
    }
}

/// A dict Python then calls `.get` on: a map of distinct text keys.
fn dict_of(value: &Canon) -> Option<&[(Canon, Canon)]> {
    match value {
        Canon::Map(_) => falsy_or_map(Some(value)),
        _ => None,
    }
}

/// Read promise links for the handoff. Formatting differences in the
/// project file are safe here because this path never rewrites it.
fn live_promises(root: &Path, show: bool) -> Option<Vec<LivePromise>> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let path = root.join("work/projects.yaml");
    if std::fs::symlink_metadata(&path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    let Some(text) = store.read_text(&path, None, false).ok()? else {
        return Some(Vec::new());
    };
    let data = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
    let top = falsy_or_map(Some(&data))?;
    let projects = falsy_or_map(pget(top, "projects").ok()?)?;
    let mut rows = Vec::new();
    for (name, project) in projects {
        let Canon::Str(name) = name else {
            return None;
        };
        let project = promise_dates_as_text(project);
        let p = dict_of(&project)?;
        if !matches!(pget(p, "kind").ok()?, Some(Canon::Str(kind)) if kind == "promise") {
            continue;
        }
        let archived = ptruthy(pget(p, "archived_at").ok()?)?;
        let promise = falsy_or_map(pget(p, "promise").ok()?)?;
        let due = match pget(promise, "due").ok()? {
            Some(Canon::Str(text)) => text.clone(),
            other if !ptruthy(other)? => String::new(),
            _ => return None,
        };
        let mut url = String::new();
        match pget(p, "sources").ok()? {
            Some(Canon::List(sources)) => {
                for source in sources {
                    let s = dict_of(source)?;
                    let kind = pget(s, "kind").ok()?;
                    if matches!(kind, Some(Canon::Str(k)) if k == "chat" || k == "url") {
                        url = text_or_empty(Some(pget(s, "ref").ok()??))?;
                        break;
                    }
                    if !matches!(kind, None | Some(Canon::Str(_) | Canon::Null)) {
                        return None;
                    }
                }
            }
            other if !ptruthy(other)? => {}
            _ => return None,
        }
        // `next_step`: `steps` must be a dict (or falsy) for `in`.
        falsy_or_map(pget(promise, "steps").ok()?)?;
        // `r["title"] + ...` in `handoff_items` needs text.
        let title = text_or_empty(pget(p, "title").ok()?)?;
        text_or_empty(pget(p, "parent").ok()?)?;
        ptruthy(pget(promise, "to").ok()?)?;
        ptruthy(pget(promise, "closed").ok()?)?;
        // `handoff_items`: what the owner's terminal reads for this promise.
        let text = if show {
            let mut text = title;
            let to = text_or_empty(pget(promise, "to").ok()?)?;
            if !to.is_empty() {
                text.push_str(&format!(" (to {to})"));
            }
            if !due.is_empty() {
                text.push_str(&format!(", due {due}"));
            }
            Some(text)
        } else {
            None
        };
        rows.push(LivePromise {
            text,
            name: name.clone(),
            due,
            made_at: text_or_empty(pget(promise, "made_at").ok()?)?,
            url,
            archived,
            ask: ptruthy(pget(promise, "ask").ok()?)?,
        });
    }
    Some(rows)
}

/// `with_promises(items)`: the stored items without a hand-added promises
/// item whose link a tracked promise holds, then each open promise (as
/// its handoff item, text hidden) in `open_list` order.
fn with_live_promises(items: Vec<Canon>, promises: &[LivePromise]) -> Vec<Canon> {
    let tracked: Vec<&str> = promises
        .iter()
        .filter(|p| !p.url.is_empty())
        .map(|p| p.url.as_str())
        .collect();
    let mut out: Vec<Canon> = items
        .into_iter()
        .filter(|i| {
            let link = item_text(i, "link");
            !(item_text(i, "section") == "promises" && !link.is_empty() && tracked.contains(&link))
        })
        .collect();
    let mut open: Vec<&LivePromise> = promises.iter().filter(|p| !p.archived && !p.ask).collect();
    open.sort_by(|a, b| {
        let key = |p: &LivePromise| {
            (
                p.due.is_empty(),
                p.due.clone(),
                p.made_at.clone(),
                p.name.clone(),
            )
        };
        key(a).cmp(&key(b))
    });
    for p in open {
        let mut pairs = vec![
            (ckey("id"), ckey(&p.name)),
            (ckey("section"), ckey("promises")),
        ];
        if let Some(text) = &p.text {
            pairs.push((ckey("text"), ckey(text)));
        }
        pairs.push((ckey("live"), Canon::Bool(true)));
        if !p.url.is_empty() {
            pairs.push((ckey("link"), ckey(&p.url)));
        }
        out.push(Canon::Map(pairs));
    }
    out
}

/// The open asks as `waiting` items, after every other item.
fn with_live_asks(
    mut items: Vec<Canon>,
    root: &Path,
    show: bool,
    terms: &[String],
) -> Option<Vec<Canon>> {
    let every = careerbrew_projects::projects::load(root).ok()?;
    for item in careerbrew_projects::asks::handoff_items(&every, show, careerbrew_projects::today())
    {
        let mut pairs = Vec::new();
        for key in ["id", "section", "text", "live", "count", "link"] {
            match &item[key] {
                // Chat data: the JSON form hides private terms too (#119).
                Value::String(text) if key == "text" || key == "link" => {
                    let shown = careerbrew_policy::outputs::redact(text, terms);
                    pairs.push((ckey(key), ckey(&shown)));
                }
                Value::String(text) => pairs.push((ckey(key), ckey(text))),
                Value::Bool(flag) => pairs.push((ckey(key), Canon::Bool(*flag))),
                Value::Number(number) => {
                    pairs.push((ckey(key), Canon::Int(number.as_u64()?.into())));
                }
                _ => {}
            }
        }
        items.push(Canon::Map(pairs));
    }
    Some(items)
}

fn handoff(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    // Python cannot print stored text where stdout is not UTF-8.
    let show = ctx.business_visibility()?;
    if show && !super::unowned::utf8_stdout() {
        return None;
    }
    let action = args.text("action")?;
    let section = args.text("section").unwrap_or("");
    // `--skill` saves a run lesson (#1205).
    let skill = args.text("skill").unwrap_or("");
    if !skill.is_empty() {
        let (outcome, how) = match action {
            "add" => {
                let text = args.text("text").unwrap_or("");
                let link = args.text("link").unwrap_or("");
                super::lesson::add(ctx, section, text, link, skill)?
            }
            _ => (
                fail("--skill goes with: day handoff add lessons <text>", "US-85"),
                Said::One,
            ),
        };
        return super::said(outcome, terms, how);
    }
    match action {
        "add" => super::said(handoff_add(args, ctx, section)?, terms, Said::One),
        "done" => super::said(handoff_done(ctx, section)?, terms, Said::One),
        "show" => {
            // `--today` reads one dated file; the list reads every name.
            if !args.flag("today") {
                if let Some(stop) =
                    super::rust28b::day::handoff_copy_stop(&ctx.root, terms, "US-85")
                {
                    return Some(stop);
                }
            }
            let outcome = printed(
                handoff_show(args, ctx, show)?,
                terms,
                args.flag("json"),
                Said::Unknown,
            )?;
            // Python creates these folders when looking up the saved records.
            for folder in ["day", "work"] {
                if std::fs::create_dir_all(ctx.root.join(folder)).is_err() {
                    return handoff_fail("could not open the handoff folders");
                }
            }
            Some(outcome)
        }
        _ => None,
    }
}

fn handoff_fail(message: &str) -> Option<Outcome> {
    Some(fail(message, "US-85"))
}

/// `handoff.item(section, text, link)` as pairs, or Err(the ValueError
/// text). None refuses a section whose `repr` this does not spell.
fn handoff_item(section: &str, text: &str, link: &str) -> Option<Result<Canon, String>> {
    if !HANDOFF_SECTIONS.iter().any(|(s, _)| *s == section) {
        let names: Vec<&str> = HANDOFF_SECTIONS.iter().map(|(s, _)| *s).collect();
        return Some(Err(format!(
            "unknown section {}; use one of: {}",
            simple_repr(section)?,
            names.join(", ")
        )));
    }
    let text = careerbrew_day::words(text).join(" ");
    if text.is_empty() {
        return Some(Err("the item text is empty".to_owned()));
    }
    let length = text.chars().count();
    if length > HANDOFF_MAX_TEXT {
        return Some(Err(format!(
            "keep an item short: {length} characters, at most {HANDOFF_MAX_TEXT} (put the detail behind a link)"
        )));
    }
    let id = format!(
        "h-{}",
        &careerbrew_day::sha256_hex(&format!("{section}\n{text}"))[..8]
    );
    let mut pairs = vec![
        (ckey("id"), ckey(&id)),
        (ckey("section"), ckey(section)),
        (ckey("text"), ckey(&text)),
    ];
    if !link.is_empty() {
        pairs.push((ckey("link"), ckey(link)));
    }
    Some(Ok(Canon::Map(pairs)))
}

/// `handoff._save(items, day)`: `store.write_json_if_changed` of
/// `{"day": day, "items": items}`.
fn handoff_save(
    store: &careerbrew_vault::store::Store,
    path: &Path,
    day: &str,
    items: Vec<Canon>,
) -> Option<()> {
    let value = Canon::Map(vec![
        (ckey("day"), ckey(day)),
        (ckey("items"), Canon::List(items)),
    ]);
    store.write_json_if_changed(path, &value).ok()?;
    Some(())
}

fn handoff_add(args: &Parsed, ctx: &Ctx, section: &str) -> Option<Outcome> {
    let text = args.text("text").unwrap_or("");
    if section.is_empty() || text.is_empty() {
        return handoff_fail("usage: careerbrew day handoff add <section> <text> [--link URL]");
    }
    let link = args.text("link").unwrap_or("");
    let new = match handoff_item(section, text, link)? {
        Ok(new) => new,
        Err(message) => return handoff_fail(&message),
    };
    let root = ctx.root.as_path();
    pin_clock(root)?;
    let day = careerbrew_workday::today().to_string();
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let path = handoff_path(root, &day);
    let id = item_text(&new, "id").to_owned();
    // Read and check first, so a refusal never follows the lock file.
    if handoff_load(&store, &path)?.iter().any(has_float) {
        return None;
    }
    let saved = careerbrew_vault::lock::with_lock(&path, || -> Option<()> {
        let mut items: Vec<Canon> = handoff_load(&store, &path)?
            .into_iter()
            .filter(|i| item_text(i, "id") != id)
            .collect();
        items.push(new);
        handoff_save(&store, &path, &day, items)
    });
    if !matches!(saved, Ok(Some(()))) {
        return handoff_fail("could not save the handoff");
    }
    Some(out(
        format!("handoff: added {id} to {section} for tomorrow\n"),
        0,
    ))
}

fn handoff_done(ctx: &Ctx, id: &str) -> Option<Outcome> {
    if id.is_empty() {
        return handoff_fail("usage: careerbrew day handoff done <id>");
    }
    let root = ctx.root.as_path();
    pin_clock(root)?;
    let day = careerbrew_workday::today().to_string();
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let contains = |items: &[Canon]| items.iter().any(|i| item_text(i, "id") == id);
    let items = handoff_load(&store, &handoff_path(root, &day))?;
    let mut skipped = Vec::new();
    let (day, items) = if contains(&items) || id.starts_with("promise-") {
        (day, items)
    } else {
        match handoff_matching_before(&store, root, &day, contains, Some(&mut skipped))? {
            (Some(earlier), saved) => (earlier, saved),
            (None, _) => (day, items),
        }
    };
    skipped.sort();
    let notes: String = skipped
        .iter()
        .map(|name| format!("skipped unreadable handoff file day/{name}: repair or move it\n"))
        .collect();
    let noted = |outcome: Option<Outcome>| {
        outcome.map(|mut outcome| {
            outcome.stderr.insert_str(0, &notes);
            outcome
        })
    };
    let path = handoff_path(root, &day);
    let found = contains(&items);
    // Dropping an item rewrites the file: refuse what would differ.
    if found && items.iter().any(has_float) {
        return None;
    }
    if !found && id.starts_with("promise-") {
        return handoff_promise_done(ctx, &store, &path, id);
    }
    let dropped = careerbrew_vault::lock::with_lock(&path, || -> Option<bool> {
        let items = handoff_load(&store, &path)?;
        let before = items.len();
        let kept: Vec<Canon> = items
            .into_iter()
            .filter(|i| item_text(i, "id") != id)
            .collect();
        if kept.len() == before {
            return Some(false);
        }
        handoff_save(&store, &path, &day, kept)?;
        Some(true)
    });
    let Ok(Some(dropped)) = dropped else {
        return handoff_fail("could not update the handoff");
    };
    if !dropped {
        return noted(handoff_fail(&format!(
            "no handoff item {id} today (see: careerbrew day handoff show --today)"
        )));
    }
    noted(Some(out(format!("handoff: dropped {id}\n"), 0)))
}

/// `done promise-<name>` with no such handoff item: `handoff.done` takes
/// the day's lock and drops nothing, then `promises.close(name, "done")`
/// writes as `work promise done` does.
fn handoff_promise_done(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store,
    path: &Path,
    name: &str,
) -> Option<Outcome> {
    ctx.terminal_write()?;
    let files = promise_files(ctx)?;
    if matches!(promise_record(&files.projects, name), Err(None)) {
        return None;
    }
    if !matches!(
        careerbrew_vault::lock::with_lock(path, || handoff_load(store, path)),
        Ok(Some(_))
    ) {
        return handoff_fail("could not check the handoff");
    }
    let missing = || {
        handoff_fail(&format!(
            "no promise {name} (see: careerbrew work promise list)"
        ))
    };
    if promise_record(&files.projects, name).is_err() {
        return missing();
    }
    let _lock = projects_lock(&files.path)?;
    let projects = read_projects(&files.context.store(), &files.path, true)?;
    let p = match promise_record(&projects, name) {
        Ok(p) => p,
        Err(Some(_)) => return missing(),
        Err(None) => return None,
    };
    if promise_save(
        &files,
        with_project(&projects, name, closed_promise(p, "done")?),
    )?
    .is_err()
    {
        return handoff_fail("could not close the promise");
    }
    promise_event(ctx, "done");
    Some(out(format!("handoff: promise {name} done\n"), 0))
}

fn handoff_show(args: &Parsed, ctx: &Ctx, show: bool) -> Option<Outcome> {
    let root = ctx.root.as_path();
    pin_clock(root)?;
    let today = careerbrew_workday::today().to_string();
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let to_day = args.flag("today");
    let (day, items) = if to_day {
        (
            Some(today.clone()),
            handoff_load(&store, &handoff_path(root, &today))?,
        )
    } else {
        handoff_latest_before(&store, root, &today)?
    };
    let promises = live_promises(root, show)?;
    let items = with_live_promises(items, &promises);
    let items = with_live_asks(items, root, show, &ctx.say_terms()?)?;
    let day = day.or_else(|| (!items.is_empty()).then(|| today.clone()));
    checked_days(root)?;
    let open_q = careerbrew_workday::questions::open_records(root, careerbrew_workday::today())
        .ok()?
        .len();
    // `--today` opens one dated file; the other form has to list the folder.
    let unlisted = (!to_day)
        .then(|| careerbrew_vault::damaged::unlisted(root, "day"))
        .flatten();
    let mut stdout = String::new();
    if args.flag("json") {
        stdout.push_str("{\"day\": ");
        match &day {
            Some(day) => crate::render::py_string(day, &mut stdout),
            None => stdout.push_str("null"),
        }
        stdout.push_str(", \"verify_live_before_acting\": true, \"items\": [");
        for (n, item) in items.iter().enumerate() {
            if n > 0 {
                stdout.push_str(", ");
            }
            let Canon::Map(pairs) = item else {
                return None;
            };
            let shown: Vec<(Canon, Canon)> = pairs
                .iter()
                .filter(|(k, _)| show || !matches!(k, Canon::Str(k) if k == "text"))
                .cloned()
                .collect();
            canon_json(&Canon::Map(shown), &mut stdout)?;
        }
        stdout.push_str(&format!("], \"open_questions\": {open_q}}}\n"));
        // On stderr, so that the answer stays one JSON object.
        let mut answer = out(stdout, 0);
        if let Some(note) = unlisted {
            answer.stderr = format!("{note}\n");
        }
        return Some(answer);
    }
    if let Some(note) = &unlisted {
        stdout.push_str(&format!("earlier handoffs cannot be found: {note}\n"));
    }
    if open_q > 0 {
        stdout.push_str(&format!("questions: {open_q} open from the work day; asked at 09:00 and 16:00: careerbrew day question due\n"));
    }
    if items.is_empty() && unlisted.is_none() {
        stdout.push_str(if to_day {
            "handoff: none\n"
        } else {
            "handoff: none from an earlier day\n"
        });
        return Some(out(stdout, 0));
    }
    if items.is_empty() {
        return Some(out(stdout, 0));
    }
    stdout.push_str(&format!(
        "handoff from {}: {} item(s). Verify each one live before acting.\n",
        day?,
        items.len()
    ));
    for (section, title) in HANDOFF_SECTIONS {
        let mine: Vec<&Canon> = items
            .iter()
            .filter(|i| item_text(i, "section") == section)
            .collect();
        if mine.is_empty() {
            continue;
        }
        stdout.push_str(&format!("{title} ({}):\n", mine.len()));
        for i in mine {
            let Canon::Map(pairs) = i else {
                return None;
            };
            let body = if show {
                // Python stops on an item with no text.
                match pget(pairs, "text").ok()? {
                    Some(Canon::Str(text)) => text.clone(),
                    _ => return None,
                }
            } else {
                // A count of asks holds no work record, so it stays.
                match pget(pairs, "count").ok()? {
                    Some(Canon::Int(rest)) if item_text(i, "id") == "asks-more" => {
                        careerbrew_projects::asks::rest_line(rest.to_string().parse().ok()?)
                    }
                    _ => "(text hidden)".to_owned(),
                }
            };
            stdout.push_str(&format!("- [{}] {body}", item_text(i, "id")));
            let link = item_text(i, "link");
            if !link.is_empty() {
                stdout.push(' ');
                stdout.push_str(link);
            }
            stdout.push('\n');
        }
    }
    Some(out(stdout, 0))
}

// ---------- day next and day plan (wave 9) ----------

/// The data-root files `day next` and `day plan` may meet: with nothing
/// else, `planner.build` finds no calendar (`day/calendars.yaml`, an
/// outlook connector in `work/sources.yaml` or `work/connectors.yaml`, a
/// plugin), no task, project, goal, evidence or metric, and no plan of the
/// day before, so it places nothing and its calibration is 1.0; and
/// `next_step` finds no meeting, stale source, result or open ask. Python
/// reads the profile and the terms file only to redact (`say`).
/// A file or folder that a promotion replan writes. Python reads and writes
/// through a link there (#2274).
pub(super) fn linked_output(rel: &str) -> bool {
    matches!(
        rel,
        "out"
            | "logs"
            | "logs/events.jsonl"
            | "metrics.jsonl"
            | ".metrics.jsonl.lock"
            | "goals.yaml"
            | "work/evidence.jsonl"
            | "work/.evidence.jsonl.lock"
            | "changes"
            | "prep"
            | "prep/stale.json"
            | "changes/snapshot.json"
            | "changes/events.jsonl"
            | "changes/.events.jsonl.lock"
    ) || rel.starts_with("out/promo-")
        || (rel.starts_with("day/plan-") && rel.ends_with(".json"))
}

fn planner_home(
    root: &Path,
    dir: &Path,
    plan: &str,
    links: bool,
    extra: &dyn Fn(&str) -> bool,
) -> Option<()> {
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        let Some(meta) = super::day_entry(&path).ok()? else {
            continue;
        };
        let mut kind = meta.file_type();
        let rel = path.strip_prefix(root).ok()?.to_str()?.to_owned();
        if kind.is_symlink() {
            if !(links && linked_output(&rel)) {
                return None;
            }
            // Python reads a link to a file not there yet as no file.
            if super::rust25::links_to_new_file(&path) {
                continue;
            }
            kind = std::fs::metadata(&path).ok()?.file_type();
        }
        if kind.is_dir() {
            if super::rust15::day_input(&rel) && super::rust28c::folder_as_record(&path) {
                return None;
            }
            planner_home(root, &path, plan, links, extra)?;
            continue;
        }
        let known = rel.starts_with("logs/")
            || careerbrew_vault::lock::is_root_lock(&rel)
            || rel == ".plaintext"
            || rel == "settings.yaml"
            || rel == "profile.yaml"
            || rel == "sensitive-terms.txt"
            // No plan reads the saved standup.
            || rel == "work/standup.json"
            // `machine set` writes it at install. The planner takes only the role from
            // it, so a damaged file still refuses, as Python fails on it (#2251).
            || (rel == "machine.yaml" && readable_mapping(root, &rel))
            // Due checks are added to the plan after it is built.
            || rel == careerbrew_projects::checks::FILE
            || rel == plan
            // Earlier run pages are output: the planner reads none.
            || rel.starts_with("out/reports/")
            || super::rust15::initial_list_ok(root, &rel)
            || (kind.is_file() && extra(&rel));
        if !known && super::rust15::day_input(&rel) {
            return None;
        }
    }
    Some(())
}

/// An empty file, or one mapping.
fn readable_mapping(root: &Path, rel: &str) -> bool {
    careerbrew_projects::read_yaml(root, rel, Value::Null)
        .is_ok_and(|data| data.is_null() || data.is_object())
}

/// What both commands read before the day: the store, the local now and
/// the work hours.
struct PlanCtx {
    context: careerbrew_vault::transfer::Context,
    /// Local wall microseconds, in the planner's time coordinates.
    now: i64,
    today: String,
    inputs: careerbrew_day::planner::Inputs,
    run_pages_off: bool,
}

fn hhmm_minutes(text: &str) -> i64 {
    let b = text.as_bytes();
    let n = |i: usize| i64::from(b[i] - b'0');
    (n(0) * 10 + n(1)) * 60 + n(3) * 10 + n(4)
}

/// True when the offset of `pin` is the local zone's at that instant, or
/// the one `pin_clock` gives its wall time (a time that the clock skips).
fn local_offset(root: &Path, pin: &str) -> bool {
    use chrono::Offset as _;
    careerbrew_vault::clock::aware_at(pin).is_some_and(|at| {
        let zone = careerbrew_tutor::local_zone(root);
        at.with_timezone(&zone).offset().fix() == *at.offset()
            || careerbrew_memory::memory_sync::local_naive(zone, at.naive_local())
                .is_some_and(|wall| wall.offset() == at.offset())
    })
}

/// True for a naive pin in the hour that a clock change skips.
fn skipped_pin(root: &Path) -> bool {
    use chrono::TimeZone as _;
    let pin = careerbrew_vault::clock::read().unwrap_or_default();
    careerbrew_vault::clock::parse(&pin).is_ok_and(|(naive, offset)| {
        let zone = careerbrew_tutor::local_zone(root);
        offset.is_none() && zone.from_local_datetime(&naive).earliest().is_none()
    })
}

/// Both commands use Store for plans, a naive clock pin or no pin,
/// and only settings the planner reads the same way.
fn plan_ctx(ctx: &Ctx) -> Option<PlanCtx> {
    let root = ctx.root.as_path();
    // An aware pin keeps its own offset, which `_at` does not use: only the
    // local one names the same times (#2450).
    if let Ok(pin) = careerbrew_vault::clock::read() {
        if !pin.is_empty() && stamp_form(&pin)? && !local_offset(root, &pin) {
            return None;
        }
    }
    let plaintext = root.join(".plaintext").is_file();
    let settings = pin_clock(root)?;
    let mut start = "09:00".to_owned();
    let mut end = "17:30".to_owned();
    let mut run_pages_off = false;
    if let Some(map) = settings.as_object() {
        for (key, value) in map {
            match key.as_str() {
                "timezone" => {}

                "work_start" | "work_end" => {
                    let text = value.as_str()?;
                    if !clock_form(text) {
                        return None;
                    }
                    if key == "work_start" {
                        start = text.to_owned();
                    } else {
                        end = text.to_owned();
                    }
                }
                "run_pages" => run_pages_off = !value.as_bool()?,
                // No tasks to rank or messages to send in an empty plan.
                _ => {}
            }
        }
    }
    let at = careerbrew_workday::now();
    let context = inbox_vault()?;
    let sealed = context.store().encryption_enabled();
    if !sealed && !plaintext {
        return None;
    }
    Some(PlanCtx {
        context,
        now: at.naive_local().and_utc().timestamp_micros(),
        today: at.date_naive().to_string(),
        inputs: careerbrew_day::planner::Inputs {
            start_min: hhmm_minutes(&start),
            end_min: hhmm_minutes(&end),
            skips: Some(careerbrew_tutor::local_zone(root)),
            ..Default::default()
        },
        run_pages_off,
    })
}

impl PlanCtx {
    fn free_minutes(&self, day: &str) -> Option<i64> {
        use careerbrew_day::planner::{iso_date, DAY_US};
        let midnight = iso_date(day)?
            .and_hms_opt(0, 0, 0)?
            .and_utc()
            .timestamp_micros();
        Some(self.inputs.free_minutes(
            midnight.div_euclid(DAY_US),
            (day == self.today).then_some(self.now),
        ))
    }
}

/// The plan file `build` writes in a home `planner_home` allows
/// (`json.dumps(indent=2, sort_keys=True)`, no newline at the end).
fn empty_plan(day: &str, free: i64) -> String {
    format!(
        "{{\n  \"calendar_connected\": false,\n  \"calendar_errors\": [],\n  \"calibration\": 1.0,\n  \"day\": \"{day}\",\n  \"focus_minutes\": {},\n  \"free_minutes\": {free},\n  \"meetings\": [],\n  \"schedule\": [],\n  \"unplaced\": []\n}}",
        focus(free)
    )
}

/// `int(free * 0.8)`: 0.8 as a float is a little above 0.8, and 4n/5 is
/// never within 0.2 below an integer, so both floor to the same integer.
fn focus(free: i64) -> i64 {
    free * 4 / 5
}

/// Appends one event row: `head` holds the keys that sort before `ts`,
/// `tail` those after `v`, as `events.emit` writes it.
fn plan_event(ctx: &Ctx, head: &str, tail: &str) {
    use std::io::Write;
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut line = String::from(head);
    line.push_str("\"ts\": ");
    crate::render::py_string(&crate::events::stamp(secs), &mut line);
    line.push_str(", \"v\": ");
    crate::render::py_string(crate::events::version(), &mut line);
    line.push_str(tail);
    line.push_str("}\n");
    let logs = ctx.root.join("logs");
    if std::fs::create_dir_all(&logs).is_err() {
        return;
    }
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs.join("events.jsonl"))
    {
        let _ = file.write_all(line.as_bytes());
    }
}

const DAY_PLAN_EVENT: &str =
    "{\"event\": \"day.plan\", \"meetings\": 0, \"status\": \"ok\", \"tasks\": 0, ";

/// Prepare today's empty plan for a ladder pivot. The caller checks the
/// extra promotion files, which do not supply tasks or calendar inputs.
pub(super) fn prepare_promotion_plan(
    ctx: &Ctx,
    extra: &dyn Fn(&str) -> bool,
) -> Option<(std::path::PathBuf, String)> {
    let original_pin = careerbrew_vault::clock::read().ok();
    let plan = plan_ctx(ctx);
    restore_now(original_pin.as_deref());
    let plan = plan?;
    let rel = format!("day/plan-{}.json", plan.today);
    let root = &ctx.root;
    let plugins = planner_plugins(ctx)?;
    planner_home(root, root, &rel, true, &|rel| {
        extra(rel) || (plugins && plugin_file(rel))
    })?;
    let path = root.join(rel);
    if !super::rust25::output_ok(&path, false) {
        return None;
    }
    let text = empty_plan(&plan.today, plan.free_minutes(&plan.today)?);
    Some((path, with_waiting(ctx, &plan.today, text)?))
}

/// What a stored plan file means to `next_step`: Some(true) when it is
/// used as is (a dict with an empty or no schedule), Some(false) when it
/// is built again (missing, or `{}`), None for anything else.
fn stored_plan(store: &careerbrew_vault::store::Store, path: &Path) -> Option<bool> {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return Some(false);
    };
    if !meta.is_file() {
        return None;
    }
    let data = store.read_json(path, Canon::Null, true).ok()?;
    let Canon::Map(pairs) = data else {
        return None;
    };
    if pairs.is_empty() {
        return Some(false);
    }
    let mut seen: Vec<&str> = Vec::new();
    for (key, _) in &pairs {
        let Canon::Str(key) = key else {
            return None;
        };
        if seen.contains(&key.as_str()) {
            return None;
        }
        seen.push(key);
    }
    match pget(&pairs, "schedule").ok()? {
        None => Some(true),
        Some(Canon::List(items)) if items.is_empty() => Some(true),
        _ => None,
    }
}

/// An empty plan's text with the checks that wait on `day` (US-138).
fn with_waiting(ctx: &Ctx, day: &str, text: String) -> Option<String> {
    let due = due_checks(ctx, day);
    if due.is_empty() {
        return Some(text);
    }
    let record = careerbrew_vault::json_yaml::json_read(&text).ok()?;
    let record = careerbrew_projects::checks::in_plan(record, &due)?;
    careerbrew_vault::json_yaml::json_write(&record).ok()
}

/// Read source types without creating a data key or making a network call.
fn has_outlook(ctx: &Ctx) -> bool {
    [
        ("work/sources.yaml", "sources"),
        ("work/connectors.yaml", "connectors"),
    ]
    .into_iter()
    .any(|(file, key)| {
        super::rust18::peek_map_yaml(&ctx.root.join(file)).is_some_and(|config| {
            config
                .get(key)
                .and_then(Value::as_array)
                .is_some_and(|rows| rows.iter().any(|row| row["kind"] == "outlook"))
        })
    }) || careerbrew_vault::transfer::Context::from_env().is_ok_and(|vault| {
        ctx.plugins_present() && careerbrew_day::loader::no_plugin_outlook(&vault.store()).is_none()
    })
}

/// Study blocks can fill today's plan before the owner adds a first task.
pub(super) fn has_planner_inputs(ctx: &Ctx) -> bool {
    ctx.root.join("work/tasks.yaml").exists()
        // The full planner reads the connector list and checks it (#2165).
        || ctx.root.join("work/connectors.yaml").exists()
        || has_outlook(ctx)
        || ctx.root.join("work/feed/events.jsonl").exists()
        || ctx.root.join(careerbrew_day::loader::GOALS).exists()
        || ctx.root.join(careerbrew_day::loader::PROJECTS).exists()
        || (ctx.root.join(careerbrew_day::meetings::FILE).exists()
            && !super::rust15::initial_list_ok(&ctx.root, careerbrew_day::meetings::FILE))
        || team_work_hours(ctx) == Some(true)
        || ctx.team_layers().is_some_and(|layers| {
            ["ladder", "target_level"].iter().any(|&key| {
                layers.get(key).is_some_and(|(value, _)| {
                    !super::rust15::initial_setting_ok(
                        key,
                        &careerbrew_setup::value::from_canon(value),
                    )
                })
            })
        })
        || super::rust18::peek_map_yaml(&ctx.root.join("settings.yaml")).is_some_and(|settings| {
            settings.get("work_days").is_some() || ["ladder", "target_level"].iter().any(|&key| {
                settings
                    .get(key)
                    .is_some_and(|value| !super::rust15::initial_setting_ok(key, value))
            })
        })
}

/// True in a home that the short answers below know. The full planner reads
/// the others: a home with no task list, but with an earlier plan or day log.
fn short_home(ctx: &Ctx, day: &str) -> Option<bool> {
    let root = ctx.root.as_path();
    let plan = format!("day/plan-{day}.json");
    let plugins = planner_plugins(ctx)?;
    let extra = |rel: &str| plugins && plugin_file(rel);
    Some(planner_home(root, root, &plan, false, &extra).is_some())
}

/// `day next`: "Work hours are over" from a minute before work end, else
/// "<n> min free and nothing fits" (building and saving today's empty plan
/// first when there is none): the only answers `next_step` gives in a
/// home `planner_home` allows.
fn day_next(ctx: &Ctx) -> Option<Outcome> {
    let today = super::rust18::py_now(ctx)?.date_naive();
    let command = match super::rust28c::after_work_hours(ctx) {
        Some(true) => super::rust28c::DayCommand::NextAfterHours,
        _ => super::rust28c::DayCommand::Next,
    };
    if let Some(stop) = super::rust28c::day_input_stop(ctx, &today.to_string(), command)? {
        return Some(stop);
    }
    if command == super::rust28c::DayCommand::NextAfterHours
        && super::rust28c::only_the_hours_line(ctx, &today.to_string())
    {
        return Some(out(
            "next: Work hours are over. Run `careerbrew day results` to review the day.\n"
                .to_owned(),
            0,
        ));
    }
    if has_planner_inputs(ctx)
        || ctx.root.join(format!("day/{today}.jsonl")).exists()
        || !short_home(ctx, &today.to_string())?
    {
        return super::rust28c::task_next(ctx);
    }
    let plan = plan_ctx(ctx)?;
    let rel = format!("day/plan-{}.json", plan.today);
    let root = ctx.root.as_path();
    let day = plan.now.div_euclid(careerbrew_day::planner::DAY_US);
    let end = careerbrew_day::planner::at(day, 0, plan.inputs.end_min);
    let window = plan.inputs.next_minutes(day, plan.now, end);
    if window <= 0 {
        return Some(out(
            "next: Work hours are over. Run `careerbrew day results` to review the day.\n"
                .to_owned(),
            0,
        ));
    }
    let store = plan.context.store();
    let path = root.join(&rel);
    let _lock = careerbrew_vault::lock::acquire_parent(&path).ok()?;
    if !stored_plan(&store, &path)? {
        let text = empty_plan(&plan.today, plan.free_minutes(&plan.today)?);
        let text = with_waiting(ctx, &plan.today, text)?;
        if store.write_text_if_changed(&path, &text).is_err() {
            return Some(fail("could not save the plan", "US-24"));
        }
        plan_event(ctx, DAY_PLAN_EVENT, "");
    }
    Some(out(
        format!("next: {window} min free and nothing fits: review a PR or clear your inbox.\n"),
        0,
    ))
}

/// `day plan [--date D]` with run pages off: builds and saves the day's
/// empty plan and prints its one line. `cli.main` logs this command with
/// `saves=day_plan`, so the `cli.run` row is written here.
fn day_plan(args: &Parsed, ctx: &Ctx, started: std::time::Instant) -> Option<Outcome> {
    let requested = match args.text("date") {
        Some(date) if !date.is_empty() => match iso_date(date) {
            Some(day) => Some(day),
            None => return blame("requested day is not a valid date"),
        },
        _ => None,
    };
    let day = match &requested {
        Some(date) => date.clone(),
        None => super::rust18::py_now(ctx)?.date_naive().to_string(),
    };
    let command = super::rust28c::DayCommand::Plan;
    if let Some(stop) =
        super::rust28c::day_input_stop(ctx, &day, command).at(Stage::PLANNER_INPUTS)?
    {
        return Some(stop);
    }
    if has_planner_inputs(ctx) || !short_home(ctx, &day).at(Stage::PLANNER_FOLDER)? {
        let super::rust28c::TaskPlan {
            day,
            record,
            tasks,
            titles,
            pages,
        } = super::rust28c::task_plan(ctx, requested.as_deref()).at(Stage::TASK_PLAN)?;
        let due = due_checks(ctx, &day);
        let record = careerbrew_projects::checks::in_plan(record, &due)?;
        let data = careerbrew_setup::value::from_canon(&record);
        let meetings = data["meetings"].as_array()?.len();
        let errors = data["calendar_errors"].as_array()?;
        let mut line = format!(
            "plan for {day}: {meetings} meeting(s), {} free min, {} focus min, estimates x{}\n",
            data["free_minutes"], data["focus_minutes"], data["calibration"]
        );
        if careerbrew_day::page::out_all_day(&data) {
            line.push_str(&format!("  {}\n", careerbrew_day::planner::AWAY));
        }
        for item in data["schedule"].as_array()? {
            let start = item["start"].as_str()?.get(11..16)?;
            let end = item["end"].as_str()?.get(11..16)?;
            let task = item["task"].as_str()?;
            let carry = if item["carry_over"] == true {
                " [carry-over]"
            } else {
                ""
            };
            let reason = item["reason"].as_str()?;
            let title = if titles {
                // One `say` text is redacted as a whole: keep it one line.
                item["title"]
                    .as_str()
                    .filter(|t| !t.contains(['\n', '\r']))?
            } else {
                "(title hidden; run in your terminal)"
            };
            line.push_str(&format!(
                "  {start}-{end}  {task}  {title}{carry}  ({reason})\n"
            ));
        }
        let unplaced = data["unplaced"]
            .as_array()?
            .iter()
            .map(|v| v.as_str())
            .collect::<Option<Vec<_>>>()?;
        if !unplaced.is_empty() {
            line.push_str(&format!("  not today (no room): {}\n", unplaced.join(", ")));
        }
        for error in errors {
            line.push_str(&format!("  calendar error {}\n", error.as_str()?));
        }
        for row in &due {
            line.push_str(&format!(
                "  {}\n",
                careerbrew_projects::checks::due_line(row)
            ));
        }
        // The page, its terms and its time, checked before the first write.
        let root = ctx.root.as_path();
        let page = if !pages {
            None
        } else if careerbrew_day::page::writable(root) {
            // The page carries the run's time: pin it as `plan_ctx` does.
            pin_clock(root)?;
            let mut run = careerbrew_day::page::day_plan(&data)?;
            run.next.extend(check_items(&due));
            run.next.truncate(careerbrew_day::page::MAX_NEXT);
            Some((run, ctx.say_terms()?, careerbrew_workday::now()))
        } else {
            return None;
        };
        let context = careerbrew_vault::transfer::Context::from_env().ok()?;
        let path = ctx.root.join(format!("day/plan-{day}.json"));
        if replace_plan(&context.store(), &path, &record)?.is_err() {
            return Some(out(
                "error: could not save the plan (breaks US-24)\n".into(),
                1,
            ));
        }
        super::rust28c::calendar_note_events(ctx, errors.iter().filter_map(|note| note.as_str()));
        super::rust28c::plan_event(ctx, meetings, tasks);
        if let Some((run, terms, now)) = page {
            // The page holds the step lines.
            let Some(page_output) = finish_page(root, &run, &terms, now) else {
                return Some(out(
                    "error: could not write the plan page (breaks US-24)\n".into(),
                    1,
                ));
            };
            line = page_output;
        }
        return Some(plan_output(ctx, started, line));
    }
    let plan = plan_ctx(ctx).at(Stage::PLANNER_SETTINGS)?;
    let day = requested.unwrap_or_else(|| plan.today.clone());
    let rel = format!("day/plan-{day}.json");
    let root = ctx.root.as_path();
    let path = root.join(&rel);
    if std::fs::symlink_metadata(&path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    let free = plan.free_minutes(&day)?;
    let due = due_checks(ctx, &day);
    let record = careerbrew_projects::checks::in_plan(
        careerbrew_vault::json_yaml::json_read(&empty_plan(&day, free)).ok()?,
        &due,
    )?;
    // The page's terms and time, read and checked before the first write.
    let pages = if plan.run_pages_off {
        None
    } else if careerbrew_day::page::writable(root) {
        Some((ctx.say_terms()?, careerbrew_workday::now()))
    } else {
        return None;
    };
    if replace_plan(&plan.context.store(), &path, &record)?.is_err() {
        return Some(fail("could not save the plan", "US-24"));
    }
    plan_event(ctx, DAY_PLAN_EVENT, "");
    if let Some((terms, now)) = pages {
        let mut run = careerbrew_day::page::empty_day_plan(&day, free, focus(free));
        run.next.extend(check_items(&due));
        run.next.truncate(careerbrew_day::page::MAX_NEXT);
        let Some(text) = finish_page(root, &run, &terms, now) else {
            return Some(fail("could not write the plan page", "US-24"));
        };
        return Some(plan_output(ctx, started, text));
    }
    let mut line = format!(
        "plan for {day}: 0 meeting(s), {free} free min, {} focus min, estimates x1.0\n",
        focus(free)
    );
    for row in &due {
        line.push_str(&format!(
            "  {}\n",
            careerbrew_projects::checks::due_line(row)
        ));
    }
    Some(plan_output(ctx, started, line))
}

/// The checks that wait on the plan's day (US-138). A list that cannot be read
/// adds nothing here; the day log and `work check list` say so.
fn due_checks(ctx: &Ctx, day: &str) -> Vec<careerbrew_projects::checks::Row> {
    day.parse()
        .ok()
        .and_then(|day| careerbrew_projects::checks::due(&ctx.root, day).ok())
        .unwrap_or_default()
}

/// Python's `_same_plan` plus the waiting checks: a new run of a check must
/// reach the saved plan.
fn same_checks(a: &Canon, b: &Canon) -> bool {
    let of = |plan: &Canon| {
        careerbrew_setup::value::from_canon(plan)
            .get("recurring_checks")
            .cloned()
    };
    of(a) == of(b)
}

/// One next action per waiting check, for the run page.
fn check_items(due: &[careerbrew_projects::checks::Row]) -> Vec<careerbrew_day::page::Item> {
    due.iter()
        .enumerate()
        .map(|(n, row)| careerbrew_day::page::Item {
            id: format!("check-{}", n + 1),
            label: careerbrew_projects::checks::due_line(row),
            command: "careerbrew work check list --due".into(),
            ..Default::default()
        })
        .collect()
}

/// Keep the stored blocks when the only change is when they would start.
pub(super) fn replace_plan(
    store: &careerbrew_vault::store::Store,
    path: &Path,
    plan: &Canon,
) -> Option<Result<(), careerbrew_vault::atomic::StoreError>> {
    let _lock = careerbrew_vault::lock::acquire_parent(path).ok()?;
    // Python rebuilds a plan that it cannot read.
    let saved = match store.read_json(path, Canon::Null, false) {
        Err(careerbrew_vault::atomic::StoreError::Codec(_)) => Canon::Null,
        read => read.ok().at(Stage::SAVED_PLAN)?,
    };
    let same = careerbrew_day::planner::same_plan(&saved, plan)? && same_checks(&saved, plan);
    Some(if same {
        Ok(())
    } else {
        store.write_json(path, plan)
    })
}

/// `report.finish`: writes the page, logs it, and returns the two lines.
fn finish_page(
    root: &std::path::Path,
    run: &careerbrew_day::page::Run,
    terms: &[String],
    now: chrono::DateTime<chrono::FixedOffset>,
) -> Option<String> {
    let redact = |text: &str| careerbrew_policy::outputs::redact(text, terms);
    let written = careerbrew_day::page::write(root, run, now, crate::events::version(), &redact)?;
    super::unowned::emit_fields(
        root,
        "report.write",
        &[
            ("command", Canon::Str(run.run.into())),
            ("status", Canon::Str(written.status.into())),
            ("done", super::unowned::canon_int(run.done.len())),
            ("blockers", super::unowned::canon_int(run.blockers.len())),
            ("next", super::unowned::canon_int(run.next.len())),
        ],
    );
    let line = format!("{} (agents: careerbrew report latest --json)", written.line);
    Some(format!(
        "{}\n{}\n",
        redact(&format!("page: {}", written.page.display())),
        redact(&line)
    ))
}

fn plan_output(ctx: &Ctx, started: std::time::Instant, line: String) -> Outcome {
    let ms = started.elapsed().as_millis() as u64;
    let mut head = String::from("{\"command\": \"day.plan\", \"event\": \"cli.run\", \"ms\": ");
    head.push_str(&ms.to_string());
    head.push_str(", \"saves\": \"day_plan\", \"status\": \"ok\", ");
    let mut tail = String::from(", \"via\": ");
    crate::render::py_string(ctx.env.caps.via, &mut tail);
    plan_event(ctx, &head, &tail);
    // The daily telemetry step runs after this `cli.run` row, as after any other.
    crate::events::ran();
    Outcome {
        emit_event: false,
        ..out(line, 0)
    }
}
