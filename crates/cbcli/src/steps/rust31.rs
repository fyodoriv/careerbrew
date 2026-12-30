//! `work tokens` (US-137): the tokens a `/work` day used, counted from local
//! agent chats by `careerbrew_day::token_use`. It reads files and sends nothing.
//!
//! The handler serves every home, so it has no Python twin.
use super::{said, Ctx, Said};
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_day::token_use as tokens;
use chrono::NaiveDate;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The route keys this module serves.
pub const COMMANDS: &[&str] = &["work.tokens"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-31",
    commands: COMMANDS,
    run,
};

fn answer(stdout: String, stderr: String, code: i32) -> Outcome {
    Outcome {
        stdout,
        stderr,
        code,
        emit_event: true,
    }
}

/// A host's folder: its own variable, else a folder of the user's home.
pub(super) fn host(variable: &str, home: &str, leaf: &str) -> PathBuf {
    let set = std::env::var_os(variable).filter(|value| !value.is_empty());
    set.map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|dir| Path::new(&dir).join(home)))
        .unwrap_or_default()
        .join(leaf)
}

/// Each work day's step names from careerbrew's own records.
pub(super) fn work_days(
    root: &Path,
    since: NaiveDate,
    today: NaiveDate,
) -> BTreeMap<NaiveDate, tokens::DayRecord> {
    since
        .iter_days()
        .take_while(|day| *day <= today)
        .filter(|day| careerbrew_workday::status::path_for(root, *day).is_file())
        .map(|day| {
            // A record that cannot be read still marks a work day.
            let rows = careerbrew_workday::status::stored(root, day).unwrap_or_default();
            let done = rows.values().filter(|row| row["status"] == "done").count();
            let record = tokens::DayRecord {
                steps: rows
                    .into_keys()
                    .filter(|step| !step.starts_with("session:"))
                    .collect(),
                done: done as u64,
            };
            (day, record)
        })
        .collect()
}

/// The registered chats, and what to say when the registry cannot be read.
pub(super) fn session_ids(
    root: &Path,
    window: Option<std::ops::RangeInclusive<NaiveDate>>,
) -> (BTreeSet<String>, Option<String>) {
    let (state, note) = match careerbrew_sessions::sessions::load(root) {
        Ok(state) => (state, None),
        Err(_) => {
            let message = careerbrew_vault::damaged::file_message(
                "work/sessions.json",
                "saved session records are invalid, so registered chats are not counted",
                "correct it with careerbrew data edit work/sessions.json",
            );
            let note = message.trim_start_matches("error: ").to_owned();
            (Value::Null, Some(note))
        }
    };
    let ids = state["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|session| {
            window.as_ref().is_none_or(|dates| {
                session["day"]
                    .as_str()
                    .and_then(|value| value.parse::<NaiveDate>().ok())
                    .is_some_and(|day| dates.contains(&day))
            })
        })
        .filter_map(|session| session["id"].as_str().map(str::to_owned))
        .collect();
    (ids, note)
}

/// Runs one of `COMMANDS`; None refuses (exit 64).
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name != "work.tokens" {
        return None;
    }
    let json = args.flag("json");
    // Step names are the owner's own words: they pass `say`'s redaction.
    let terms = ctx.say_terms()?;
    let days = args.int("days").unwrap_or(14);
    let change = match args.text("change_day") {
        Some(text) => match text.parse::<NaiveDate>() {
            Ok(day) => Some(day),
            Err(_) => {
                let message = "error: --change-day takes a date like 2026-05-04 (breaks US-137)\n";
                return Some(answer(String::new(), message.to_owned(), 2));
            }
        },
        None => None,
    };
    if !(1..=90).contains(&days) {
        let message = "error: --days takes 1 to 90 (breaks US-137)\n";
        return Some(answer(String::new(), message.to_owned(), 2));
    }
    let now = careerbrew_teacher::now_local(&ctx.root);
    let today = now.date_naive();
    let Some(since) = tokens::first_day(today, days as u64, change) else {
        let message = format!(
            "error: --change-day is outside the window: use one of the last {} days (breaks US-137)\n",
            tokens::MAX_DAYS
        );
        return Some(answer(String::new(), message, 2));
    };
    let (sessions, note) = session_ids(&ctx.root, None);
    let mut report = tokens::report(&tokens::Input {
        claude: host("CLAUDE_CONFIG_DIR", ".claude", "projects"),
        codex: host("CODEX_HOME", ".codex", "sessions"),
        days: work_days(&ctx.root, since, today),
        sessions,
        since,
        zone: careerbrew_tutor::local_zone(&ctx.root),
    });
    // Before both answers: `said` covers only the text one.
    tokens::rename_steps(&mut report, |step| {
        careerbrew_policy::outputs::redact(step, &terms)
    });
    if json {
        let mut stdout: Value = tokens::json_report(&report, change);
        stdout["since"] = Value::String(since.to_string());
        // On stderr, so that the answer stays one JSON object.
        let note = note.map(|note| format!("{note}\n")).unwrap_or_default();
        return Some(answer(format!("{stdout}\n"), note, 0));
    }
    let mut text = tokens::text_report(&report, change);
    if let Some(note) = note {
        text = format!("{note}\n{text}");
    }
    said(answer(text, String::new(), 0), &terms, Said::Unknown)
}
