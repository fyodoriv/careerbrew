//! The console consumes the entire refusal on its captured stderr. A direct
//! invocation keeps its original diagnostic and never records a hand-over.
use crate::{Env, Outcome, UNSUPPORTED};
use careerbrew_vault::events::{log_path, HANDOVER_REASONS};
use chrono::Utc;
use std::cell::Cell;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use std::fs::File;
use std::io::{self, BufRead, BufReader};

thread_local! {
    /// Only the manual watcher preflight on this thread can name a watcher
    /// row. Start, web actions and the loop share its checks.
    static WATCH_PREFLIGHT: Cell<bool> = const { Cell::new(false) };
    /// The ledger row of the next refusal, by a part of its sentence. Owner:
    /// this module. Scope: one thread of one CLI run. `steps::run` clears it
    /// before a handler, and `refuse` takes it.
    static ROW: Cell<Option<&'static str>> = const { Cell::new(None) };
    /// Whether this command already started a program of the owner, so no
    /// other program may run it again. Owner: this module. Scope: one thread
    /// of one CLI run. `steps::run` clears it before a handler.
    static STARTED: Cell<bool> = const { Cell::new(false) };
}

/// The on-call command of a work step starts now (#35). From here a refusal
/// is final.
pub(crate) fn program_started() {
    STARTED.set(true);
}

/// Forget a program started before this run.
pub(crate) fn clear_started() {
    STARTED.set(false);
}

/// A refusal site names its own ledger row, as in `return blame(part)`. The
/// refusal then prints that sentence alone. Use it only where the `None`
/// reaches the refusal: no caller may recover from it.
pub(crate) fn blame<T>(part: &'static str) -> Option<T> {
    ROW.set(Some(part));
    None
}

/// True when the refusal site already named its row.
pub(crate) fn blamed() -> bool {
    ROW.get().is_some()
}

pub(crate) fn checking_watch_inputs() -> bool {
    WATCH_PREFLIGHT.get()
}

pub(crate) fn watch_preflight<T>(check: impl FnOnce() -> Option<T>) -> Option<T> {
    let previous = WATCH_PREFLIGHT.replace(true);
    let result = check();
    WATCH_PREFLIGHT.set(previous);
    result
}

/// Keep the first failed check when its caller also names the outer check.
pub(crate) fn watch_blame<T>(part: &'static str) -> Option<T> {
    if WATCH_PREFLIGHT.get() && !blamed() {
        if careerbrew_day::meetings::proxy_stopped_check() {
            return blame("A secret calendar subscription cannot use a proxy");
        }
        return blame(part);
    }
    None
}

pub(crate) const WATCH_SUGGESTIONS: &str = "day/suggestions.jsonl";
pub(crate) const WATCH_TASKS: &str = "work/tasks.yaml";
pub(crate) const WATCH_TODAY: &str = "day/work-today.json";
pub(crate) const WATCH_IMPACT: &str = "cannot use a measured impact";
pub(crate) const WATCH_GOAL_DATE: &str = "cannot use a goal date";

/// The failed read supplies the record name. PM and log damage stop the turn
/// with exit 1. Unsupported inbox inputs keep exit 64.
pub(crate) fn watch_record_error() -> Option<(i32, String)> {
    use careerbrew_day::pm_learn;
    use careerbrew_vault::damaged::file_message;
    let restore = "check its last change, or restore a backup";
    let (file, problem, fix) = match ROW.get()? {
        WATCH_TODAY => {
            clear_blame();
            return Some((
                1,
                careerbrew_vault::damaged::message(
                    WATCH_TODAY,
                    "item 1, key record",
                    "cannot parse the file",
                    "restore it from a backup",
                ),
            ));
        }
        file @ (pm_learn::HISTORY | pm_learn::RESETS) => {
            clear_blame();
            return Some((
                1,
                file_message(file, "cannot use the saved PM record", restore),
            ));
        }
        WATCH_SUGGESTIONS => (WATCH_SUGGESTIONS, "cannot use the suggestions", restore),
        WATCH_TASKS => (WATCH_TASKS, "cannot use the task list", restore),
        WATCH_IMPACT => (
            WATCH_TASKS,
            WATCH_IMPACT,
            "write measured_impact as a mapping with a list of evidence links",
        ),
        WATCH_GOAL_DATE => ("goals.yaml", WATCH_GOAL_DATE, "put the date in quotes"),
        _ => return None,
    };
    clear_blame();
    Some((UNSUPPORTED, file_message(file, problem, fix)))
}

/// Forget a row named before this run.
pub(crate) fn clear_blame() {
    ROW.set(None);
}

pub(crate) fn refuse(name: &str, reason: &'static str) -> Outcome {
    let row = ROW.take();
    let stderr = if std::env::var("CAREERBREW_NATIVE_REASON").as_deref() == Ok("1") {
        debug_assert!(HANDOVER_REASONS.contains(&reason));
        reason.into()
    } else {
        format!(
            "{}native: unsupported {name}\n",
            careerbrew_web::refusal::lines(name, reason, row)
        )
    };
    let (stderr, code) = if STARTED.take() {
        let lines = careerbrew_web::refusal::lines(name, reason, row);
        (
            format!(
                "{lines}error: the on-call check ran, then {name} met an input it cannot read; \
                 the command stopped here (breaks US-94)\n"
            ),
            1,
        )
    } else {
        (stderr, UNSUPPORTED)
    };
    Outcome {
        stdout: String::new(),
        stderr,
        code,
        emit_event: false,
    }
}

/// Use the installed routing tables as the only source of printable names.
/// An identifier-shaped value from a log is not necessarily a command.
fn names() -> (HashSet<&'static str>, HashSet<String>) {
    let cli = include_str!("../../../config/native-routes.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    let mut web: HashSet<_> = careerbrew_web::server::ROUTES
        .iter()
        .map(|route| route.handover_name())
        .collect();
    web.insert("web.other".into());
    (cli, web)
}

fn table(mut input: impl BufRead, now: i64) -> io::Result<String> {
    let (cli, web) = names();
    let mut counts = BTreeMap::<(&str, &str), [u64; 2]>::new();
    let mut line = Vec::new();
    loop {
        line.clear();
        if input.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        let Ok(text) = std::str::from_utf8(&line) else {
            continue;
        };
        if !text.contains("cli.native_") && !text.contains("python_handoff") {
            continue;
        }
        let Ok(row) = serde_json::from_str::<serde_json::Value>(text) else {
            continue;
        };
        let Some(name) = row["command"].as_str() else {
            continue;
        };
        let (name, fallback) = match row["event"].as_str() {
            Some("cli.native_unsupported") => (cli.get(name).copied(), "legacy"),
            Some("cli.native_fallback") => (cli.get(name).copied(), "binary"),
            Some("web.python_handoff") => (web.get(name).map(String::as_str), "legacy"),
            _ => continue,
        };
        let Some(name) = name else { continue };
        let reason = match row.get("reason") {
            None => fallback,
            Some(value) => {
                let Some(reason) = HANDOVER_REASONS
                    .iter()
                    .find(|id| Some(**id) == value.as_str())
                else {
                    continue;
                };
                *reason
            }
        };
        let Some(ts) = row["ts"]
            .as_str()
            .and_then(careerbrew_vault::clock::aware_at)
        else {
            continue;
        };
        let age = now - ts.timestamp();
        if !(0..28 * 86400).contains(&age) {
            continue;
        }
        let pair = counts.entry((name, reason)).or_default();
        pair[0] += u64::from(age < 7 * 86400);
        pair[1] += 1;
    }
    let mut output = String::new();
    for (index, days) in [7, 28].into_iter().enumerate() {
        let mut rows: Vec<_> = counts
            .iter()
            .filter(|(_, pair)| pair[index] > 0)
            .map(|(key, pair)| (std::cmp::Reverse(pair[index]), key))
            .collect();
        rows.sort_unstable();
        let total: u64 = rows.iter().map(|(count, _)| count.0).sum();
        writeln!(output, "Python hand-overs ({days} days): {total}").unwrap();
        output.push_str("command reason count\n");
        for (std::cmp::Reverse(n), (command, reason)) in rows {
            writeln!(output, "{command} {reason} {n}").unwrap();
        }
    }
    Ok(output)
}

/// A local query. Do not create a home, update the shared metrics file,
/// or report a misleading zero when an existing log cannot be read.
pub(crate) fn report(env: &Env) -> Outcome {
    let now = Utc::now().timestamp();
    let result = match env.caps.home.as_deref().map(log_path).map(File::open) {
        Some(Ok(file)) => table(BufReader::new(file), now),
        Some(Err(e)) if e.kind() == io::ErrorKind::NotFound => table(io::empty(), now),
        _ => Err(io::ErrorKind::InvalidInput.into()),
    };
    match result {
        Ok(stdout) => Outcome {
            stdout,
            stderr: String::new(),
            code: 0,
            emit_event: false,
        },
        Err(_) => Outcome {
            stdout: String::new(),
            stderr: "error: cannot read local event counts\n".into(),
            code: 1,
            emit_event: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolling_windows_are_independent_and_never_echo_unknown_ids() {
        let mut log = String::from("bad row\n");
        for (date, command, reason) in [
            ("2026-12-30", "actions", "arguments"),
            ("2026-12-30", "actions", "arguments"),
            ("2026-12-24", "actions", "home"),
            ("2026-12-23", "connect", "handler"),
            ("2026-12-22", "connect", "handler"),
            ("2026-12-03", "connect", "handler"),
            ("2026-12-02", "actions", "home"),
            ("2026-12-31", "actions", "home"),
            ("2026-12-30", "secret", "home"),
            ("2026-12-30", "connect", "secret"),
            ("2026-12-30", "actions", "a/path"),
            ("not-a-date", "actions", "arguments"),
        ] {
            writeln!(log, r#"{{"event":"cli.native_unsupported","command":"{command}","reason":"{reason}","ts":"{date}T00:00:00Z"}}"#).unwrap();
        }
        for event in ["cli.native_unsupported", "cli.native_fallback", "cli.run"] {
            writeln!(
                log,
                r#"{{"event":"{event}","command":"actions","ts":"2026-12-30T00:00:00Z"}}"#
            )
            .unwrap();
        }
        let now = careerbrew_vault::clock::aware_at("2026-12-30T00:00:00Z")
            .unwrap()
            .timestamp();
        assert_eq!(table(log.as_bytes(), now).unwrap(), concat!(
            "Python hand-overs (7 days): 5\ncommand reason count\n",
            "actions arguments 2\nactions binary 1\nactions home 1\nactions legacy 1\n",
            "Python hand-overs (28 days): 8\ncommand reason count\n",
            "connect handler 3\nactions arguments 2\nactions binary 1\nactions home 1\nactions legacy 1\n",
        ));
    }
}
