//! Native CLI handlers owned by `rust-21` (see `steps/mod.rs`): the
//! teacher's feedback, proposals, lesson selection and the goal guard.
//!
//! Each handler redacts what it prints as Python's `say` does. It refuses
//! (Python then runs the command) on a plugin lock, a redaction source that
//! could read differently from Python (`Ctx::say_terms`),
//! a corporate machine role (not for `teach` and `goals`), a pinned clock it cannot read, or any input
//! where Python's text handling differs from Rust's. A refusal always comes
//! before a write.
//!
//! `goals.show` is served except for an interview company that is blank or
//! ambiguous, a clock or zone Python could read differently, and any goal
//! value Python would format, compare or parse differently. Python reads no machine role for `goals`.
//!
//! Served only in part, with the reason:
//! - `teach.next`: the whole teacher
//!   (`careerbrew_web::teach_view::current`), as `teach.complete` does, on a
//!   corporate machine too.
//! - `teach.complete`: every step, on a corporate machine too. It refuses
//!   where the web view refuses, and for an exercise without the checkout's
//!   Python. Standard input is read last, after every other refusal.
//! - The goal writers refuse agents. Owner `goals.set` and `goals.remove` use
//!   the same queue and planner as the Goals page. Long-term edits leave the plan alone.
//! - `drill.answer`: unknown items, unknown criteria and a first grade
//!   for a base drill. Repeated items keep Python's review scheduling.
//! - `drill.speak`: local audio and typed proposals use rust-23; a worked
//!   lesson asked with no answer prints here and records nothing (#399).
//!   `--aloud` runs `say` here (#299). Never retry a started speech
//!   process in Python.
//! - `drill.session`: only a count of 0 or less, and a closed input (stdin
//!   is `/dev/null`) while no item has a card or an attempt: the first
//!   question prints, input ends, and nothing is recorded. Any answer read
//!   from stdin stays in Python.
//! - `teach.improvements`: recorded steps, attempts, mistakes, feedback and
//!   the suspended cards of every deck.
//!
//! The small value helpers here are private copies of the ones in
//! `rust20.rs`: step modules may not share code outside their own file.
use super::{say_text, Ctx, Said};
use crate::args::Parsed;
use crate::interrupt::{Prompts, Reply};
use crate::Outcome;
use careerbrew_teacher::teacher;
use careerbrew_vault::canon::Canon;
use careerbrew_voice::voice;
use careerbrew_web::json::J;
use serde_json::Value;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust21.rs`.
pub const COMMANDS: &[&str] = &[
    "teach.next",
    "teach.complete",
    "teach.feedback",
    "teach.improvements",
    "goals.add-long-term",
    "goals.remove",
    "goals.show",
    "goals.set",
    "drill.answer",
    "drill.speak",
    "drill.session",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-21",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| serve(name, args, ctx))) {
        Ok(result) => result,
        // A child may already have processed the audio. Do not replay it.
        Err(_) if name == "drill.speak" => ok("error: voice practice failed\n".into(), 1),
        Err(_) => None,
    }
}

fn serve(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Every line prints through `say`. The terms are read before any write.
    let terms = ctx.say_terms()?;
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    // `goals` is not a personal-only group: Python reads no machine role.
    if name == "goals.show" {
        if let Some(out) = unknown_zone(name, ctx, &vault) {
            return Some(out);
        }
        // One `say` per goal; a title may hold a line break.
        return super::said(goals_show(&vault)?, &terms, Said::Unknown);
    }
    // `teach` runs on a corporate machine too; the teacher words it there.
    if name == "teach.complete" {
        return teach_complete(args, ctx, &vault, &terms);
    }
    if name == "teach.next" {
        // Python stops on a time zone it does not know.
        zone_valid(&vault)?;
        if args.flag("daily") {
            let out = teach_daily(&vault, args.flag("json"))?;
            return super::said(out, &terms, Said::One);
        }
        if args.flag("json") {
            return teach_next_json(&vault);
        }
        // `next: ...` and `why: ...` are one `say` text.
        return super::said(teach_next(&vault)?, &terms, Said::One);
    }
    // Python reads no machine role for `goals`. The planner keeps job-hunt
    // kinds off a work machine.
    if matches!(name, "goals.set" | "goals.remove" | "goals.add-long-term") {
        let out = match not_owner(ctx) {
            Some(refusal) => refusal,
            None => match (name == "goals.set")
                .then(|| unknown_zone(name, ctx, &vault))
                .flatten()
            {
                Some(out) => return Some(out),
                None => owner_goal(name, args, ctx, &vault)?,
            },
        };
        return super::said(out, &terms, Said::One);
    }
    // Python's role guard names `drill`, not `teach`.
    if name.starts_with("drill.") {
        personal(&vault)?;
    }
    let (out, how) = match name {
        "teach.feedback" => (feedback(args, &vault, &terms)?, Said::One),
        // One `say` per proposal, and no write.
        "teach.improvements" => (improvements(&vault)?, Said::Unknown),
        "drill.answer" => return drill_answer(args, ctx, &vault, &terms),
        // These two redact each `say` text inside.
        "drill.speak" => return drill_speak(args, &vault, &terms),
        "drill.session" => return drill_session(args, &vault, &terms),
        _ => return None,
    };
    super::said(out, &terms, how)
}

fn ok(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

fn get<'a>(value: &'a Canon, key: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = value else {
        return None;
    };
    pairs
        .iter()
        .rev()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

fn plain_map(value: &Canon) -> bool {
    let Canon::Map(pairs) = value else {
        return false;
    };
    let mut seen = std::collections::BTreeSet::new();
    pairs
        .iter()
        .all(|(k, _)| matches!(k, Canon::Str(k) if seen.insert(k.clone())))
}

/// `machine.guard`: a corporate role (or a machine file this cannot read
/// the way Python does) refuses, and Python prints its own answer.
fn personal(vault: &careerbrew_vault::transfer::Context) -> Option<()> {
    let info = vault
        .store()
        .read_yaml(&vault.root.join("machine.yaml"), Canon::Null, false)
        .ok()?;
    let role = match &info {
        Canon::Null => None,
        Canon::List(items) if items.is_empty() => None,
        data if plain_map(data) => get(data, "role"),
        _ => return None,
    };
    match role {
        Some(Canon::Str(role)) if role == "corporate" => None,
        Some(Canon::Str(_)) | None => Some(()),
        Some(_) => None,
    }
}

/// Characters Python's `str.split` treats as space and Rust's
/// `split_whitespace` does not (the four information separators).
fn odd_space(text: &str) -> bool {
    text.chars().any(|ch| ('\u{1c}'..='\u{1f}').contains(&ch))
}

struct NowClock;

impl careerbrew_vault::events::Clock for NowClock {
    fn stamp(&self) -> String {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        crate::events::stamp(secs)
    }

    fn version(&self) -> String {
        crate::events::version().to_owned()
    }
}

/// `teacher.feedback(text, step)`: one row in `teach/feedback.jsonl`.
fn feedback(
    args: &Parsed,
    vault: &careerbrew_vault::transfer::Context,
    terms: &[String],
) -> Option<Outcome> {
    let text = args.text("text")?;
    let step = args.text("step").unwrap_or("");
    if odd_space(text) || odd_space(step) {
        return None;
    }
    let at = careerbrew_teacher::stamp(&vault.root);
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let words = careerbrew_policy::outputs::uncut(&words, 2000, terms);
    let row = Canon::Map(vec![
        (Canon::Str("at".into()), Canon::Str(at)),
        (Canon::Str("text".into()), Canon::Str(words)),
        (
            Canon::Str("step".into()),
            Canon::Str(careerbrew_policy::outputs::cut(step, 30, terms)),
        ),
        (Canon::Str("rating".into()), Canon::Null),
    ]);
    let path = vault.root.join("teach/feedback.jsonl");
    // The append makes the folder and the lock first and can write a part of
    // the row, so a failure ends here: a hand-over would write it again.
    if vault.store().append_jsonl(&path, &[row]).is_err() {
        return ok(
            "error: could not save the feedback; check teach/feedback.jsonl, then retry\n".into(),
            1,
        );
    }
    let fields = Canon::Map(vec![(
        Canon::Str("status".into()),
        Canon::Str("written".into()),
    )]);
    let _ = careerbrew_vault::events::emit(
        &vault.root,
        std::env::var("CAREERBREW_EVENTS").ok().as_deref(),
        "teach.feedback",
        &fields,
        &NowClock,
    );
    ok(
        "thanks: it becomes a proposal in `careerbrew teach improvements`\n".into(),
        0,
    )
}

/// The checkout whose `knowledge/teaching.yaml` Python reads.
pub(super) fn repo() -> Option<PathBuf> {
    match std::env::var("CAREERBREW_NATIVE_REPO") {
        Ok(repo) if repo.starts_with('/') => Some(PathBuf::from(repo)),
        Ok(_) => None,
        Err(_) => careerbrew_vault::checkout::program().canonicalize().ok(),
    }
}

/// Read through the vault without creating a key on a refusal.
fn history(vault: &careerbrew_vault::transfer::Context, path: &str) -> Option<Vec<Value>> {
    vault
        .store()
        .read_jsonl(&vault.root.join(path), false)
        .ok()?
        .iter()
        .map(|row| plain_map(row).then(|| careerbrew_setup::value::from_canon(row)))
        .collect()
}

fn mistakes(vault: &careerbrew_vault::transfer::Context) -> Option<Vec<Value>> {
    let rows = history(vault, "tutor/mistakes.jsonl")?;
    for row in &rows {
        if row["repeat"].as_bool()? {
            row["kind"].as_str()?;
            row["pattern"].as_str()?;
        }
    }
    Some(rows)
}

fn improvements(vault: &careerbrew_vault::transfer::Context) -> Option<Outcome> {
    let repo = repo()?;
    zone_valid(vault)?;
    let _ = careerbrew_tutor::now();
    let steps = history(vault, "teach/steps.jsonl")?;
    for row in &steps {
        row["kind"].as_str()?;
        row["outcome"].as_str()?;
        row["ref"].as_str()?;
        u32::try_from(row["seconds"].as_i64()?).ok()?;
    }
    let attempts = history(vault, "tutor/exercise-attempts.jsonl")?;
    for row in &attempts {
        row["exercise"].as_str()?;
        row["correct"].as_bool()?;
    }
    let mistakes = mistakes(vault)?;
    let written = history(vault, "teach/feedback.jsonl")?;
    for row in &written {
        row["text"].as_str()?;
    }
    let meta = vault
        .store()
        .read_json(&vault.root.join("tutor/card-meta.json"), Canon::Null, false)
        .ok()?;
    let mut suspended = std::collections::BTreeSet::new();
    if meta != Canon::Null {
        if !plain_map(&meta) {
            return None;
        }
        if let Some(value) = get(&meta, "suspended") {
            let Canon::List(ids) = value else {
                return None;
            };
            for id in ids {
                let Canon::Str(id) = id else {
                    return None;
                };
                suspended.insert(id.clone());
            }
        }
    }
    if !suspended.is_empty() {
        let public = public_cards(&repo)?;
        let cards = careerbrew_tutor::cards::all_cards(&vault.root, &public).ok()?;
        suspended.retain(|id| cards.contains_key(id));
    }
    let suspended = suspended.into_iter().collect::<Vec<_>>();
    let items = teacher::proposals(&steps, &attempts, &mistakes, &suspended, &written);
    let mut output = String::new();
    for item in &items {
        output.push_str(&format!(
            "[{}] {}\n",
            item["signal"].as_str()?,
            item["proposal"].as_str()?
        ));
    }
    if !printable(&output) {
        return None;
    }
    let rules = std::fs::read_to_string(repo.join("knowledge/teaching.yaml")).ok()?;
    let version = &careerbrew_tutor::digest(&rules)[..8];
    output.push_str(&format!(
        "{} improvement(s) proposed · teaching rules {version}\n",
        items.len()
    ));
    ok(output, 0)
}

/// `_owner_terminal()` for a caller with no terminal: the fixed refusal.
fn not_owner(ctx: &Ctx) -> Option<Outcome> {
    if ctx.owner_input() {
        return None;
    }
    ok(
        "only you set goals: run this in your own terminal, or use Goals in the web app\n".into(),
        1,
    )
}

/// Keep the two writes inside an ordinary home. Do not create a key on
/// a path that may still need the Python planner.
fn owner_goal(
    command: &str,
    args: &Parsed,
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
) -> Option<Outcome> {
    if !ctx.root.is_absolute() {
        return None;
    }
    let local_day = today(vault)?;
    zone_valid(vault)?;
    for rel in [
        ".plaintext",
        "goals.yaml",
        "day",
        &format!("day/plan-{local_day}.json"),
    ] {
        match ctx.root.join(rel).symlink_metadata() {
            Ok(meta) if (rel == "day" && meta.is_dir()) || (rel != "day" && meta.is_file()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return None,
        }
    }
    if vault.store().encryption_enabled() {
        careerbrew_vault::synthetic::key_for_data(&ctx.root, &vault.key_file, false).ok()?;
    }
    if command == "goals.add-long-term" {
        let text = args.text("text")?;
        let by = args.text("by").filter(|by| !by.is_empty());
        let day = by.map(super::rust16::iso_date);
        // `set_long_term` reads no date of a goal without text.
        if day == Some(None) && text.split_whitespace().next().is_some() {
            if !careerbrew_web::goals_act::long_term_list(vault) {
                return None;
            }
            return ctx.python_error(command, "goalerror", "by must be a date like 2026-11-05");
        }
        return match careerbrew_web::goals_act::append_owner_goal(
            vault,
            text,
            day.flatten().as_deref().or(by),
            || {},
            || {
                #[cfg(test)]
                competing_goal::before_save(&ctx.root);
            },
        )? {
            Ok(count) => ok(format!("long-term goals: {count}\n"), 0),
            // A saved value that Python refuses too. Nothing was written.
            Err((400, message)) => return ctx.python_error(command, "goalerror", &message),
            Err(_) => ok("error: could not save long-term goals\n".to_owned(), 1),
        };
    }
    let plan_error = || {
        ok(format!("error: check goals.yaml and day/plan-{local_day}.json, then retry the goal change.\n"), 1)
    };
    if command == "goals.remove" {
        return match careerbrew_web::goals_act::remove_owner_goal(
            vault,
            &repo()?,
            args.text("goal")?,
        )? {
            Ok(Ok(line)) => ok(format!("{line}\n"), 0),
            Ok(Err(line)) => ok(format!("{line}\n"), 1),
            // The queue may already be saved. Do not repeat this edit.
            Err(_) => plan_error(),
        };
    }
    let raw = args.text("topics").unwrap_or_default();
    if raw.chars().any(|c| ('\u{1c}'..='\u{1f}').contains(&c)) {
        return None;
    }
    let title = args.text("title")?;
    let minutes = args.int("minutes")?;
    let date = args.text("date").filter(|date| !date.is_empty());
    // Python saves every form that `date.fromisoformat` takes as one form.
    let day = date.map(super::rust16::iso_date);
    let goal = serde_json::json!({
        "title":title,
        "kind":args.text("kind")?,
        "date":day.clone().flatten(),
        "company":args.text("company"),
        "topics":raw.split(',').map(str::trim).filter(|s|!s.is_empty()).collect::<Vec<_>>(),
        "minutes_per_day":minutes,
    });
    // GoalError is printed by the owner command before a queue edit, in the
    // order `goals._clean` reads the fields.
    let problem = if title.split_whitespace().next().is_none() {
        Some("give the goal a title")
    } else if !(10..=600).contains(&minutes) {
        Some("minutes_per_day must be between 10 and 600")
    } else if day == Some(None) {
        Some("date must be a date like 2026-11-05")
    } else {
        None
    };
    if let Some(problem) = problem {
        return ok(format!("{problem}\n"), 1);
    }
    if let Some(date) = goal["date"].as_str() {
        if date < local_day.as_str() {
            if let Some(result) = repo()
                .and_then(|path| careerbrew_web::goals_act::resume_dated_goal(vault, &path, &goal))
            {
                return match result {
                    Ok(line) => ok(format!("{line}\n"), 0),
                    Err(_) => plan_error(),
                };
            }
            return ok(
                format!("{date} is in the past. Your goals are unchanged. Use --date with today ({local_day}) or a later date.\n"),
                1,
            );
        }
    }
    if matches!(goal["kind"].as_str(), Some("interview" | "job-search"))
        && matches!(vault.role(), Ok(careerbrew_vault::sync::Role::Corporate))
    {
        return ok("interview and job-search goals are personal-only and this machine's role is corporate. Set them on your personal machine (job-hunt data never goes on employer hardware).\n".to_owned(),1);
    }
    match careerbrew_web::goals_act::set_owner_goal(
        vault,
        &repo()?,
        &goal,
        |_| {
            #[cfg(test)]
            competing_goal::before_save(&ctx.root);
        },
        || {},
    )? {
        Ok(line) => ok(format!("{line}\n"), 0),
        // The queue may already be saved. Do not repeat this edit.
        Err(_) => plan_error(),
    }
}

// ---------- goals show ----------

/// Python's truth value for a plain value.
fn falsy(value: &Canon) -> bool {
    match value {
        Canon::Null => true,
        Canon::Bool(value) => !value,
        Canon::Int(value) => value.to_string() == "0",
        Canon::Float(value) => *value == 0.0,
        Canon::Str(text) => text.is_empty(),
        Canon::List(items) => items.is_empty(),
        Canon::Map(pairs) => pairs.is_empty(),
        Canon::Date(_) | Canon::DateTime(_) => false,
    }
}

fn text<'a>(value: &'a Canon, key: &str) -> Option<&'a str> {
    match get(value, key) {
        Some(Canon::Str(text)) => Some(text),
        _ => None,
    }
}

/// Absent, null or text: the text when it is not empty (Python's truth).
fn optional_text(value: &Canon, key: &str) -> Option<Option<String>> {
    match get(value, key) {
        None | Some(Canon::Null) => Some(None),
        Some(Canon::Str(text)) if text.is_empty() => Some(None),
        Some(Canon::Str(text)) => Some(Some(text.clone())),
        Some(_) => None,
    }
}

/// `YYYY-MM-DDTHH:MM[:SS]`, with `Z` or `+HH:MM` only after seconds: the
/// pinned clock forms Python and the domain crate read the same way.
/// Returns whether it carries an offset (then Python reads no zone).
fn pin_shape(pin: &str) -> Option<bool> {
    let b = pin.as_bytes();
    let digits = |range: std::ops::Range<usize>| b[range].iter().all(u8::is_ascii_digit);
    if b.len() < 16
        || !(digits(0..4)
            && b[4] == b'-'
            && digits(5..7)
            && b[7] == b'-'
            && digits(8..10)
            && b[10] == b'T'
            && digits(11..13)
            && b[13] == b':'
            && digits(14..16))
    {
        return None;
    }
    let seconds = b.len() >= 19 && b[16] == b':' && digits(17..19);
    let tail = &b[if seconds { 19 } else { 16 }..];
    match tail {
        [] => Some(false),
        _ if !seconds => None,
        [b'Z'] => Some(true),
        [sign, h1, h2, b':', m1, m2]
            if matches!(sign, b'+' | b'-')
                && [h1, h2, m1, m2].iter().all(|d| d.is_ascii_digit()) =>
        {
            Some(true)
        }
        _ => None,
    }
}

/// A relative zone path with plain parts: `ZoneInfo` looks it up as it is.
fn plain_zone(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && name.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || "_-+".contains(ch))
        })
}

/// A zone name that Python's `ZoneInfo` (the system zone files) and the
/// domain crate both resolve to the same zone.
fn zone_ok(name: &str, resolved: &str) -> bool {
    // A disk that ignores case finds the file under any case, as `ZoneInfo`
    // does; the clock then resolves the same zone.
    plain_zone(name)
        && resolved.eq_ignore_ascii_case(name)
        && Path::new("/usr/share/zoneinfo").join(name).is_file()
}

/// Python's answer for an unknown zone, or a known one in the wrong case,
/// where no zone file has that name (`ZoneInfo` then raises
/// `ZoneInfoNotFoundError`).
fn unknown_zone(
    command: &str,
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
) -> Option<Outcome> {
    match careerbrew_vault::clock::read() {
        Err(std::env::VarError::NotPresent) => {}
        Ok(pin) if !pin_shape(&pin)? => {}
        _ => return None,
    }
    let read = |file: &str| {
        vault
            .store()
            .read_yaml(&vault.root.join(file), Canon::Null, false)
            .ok()
    };
    // Python reads the goals before the clock.
    let goals = read("goals.yaml")?;
    if !falsy(&goals) && !matches!(goals, Canon::Map(_)) {
        return None;
    }
    let settings = read("settings.yaml")?;
    let Canon::Str(name) = get(&settings, "timezone")? else {
        return None;
    };
    let known = chrono_tz::TZ_VARIANTS
        .iter()
        .any(|zone| zone.name() == name);
    // `zoneinfo.TZPATH`.
    let found = [
        "/usr/share/zoneinfo",
        "/usr/lib/zoneinfo",
        "/usr/share/lib/zoneinfo",
        "/etc/zoneinfo",
    ]
    .iter()
    .any(|dir| Path::new(dir).join(name).exists());
    if known || !plain_zone(name) || found {
        return None;
    }
    ctx.python_error(
        command,
        "zoneinfonotfounderror",
        &format!("'No time zone found with key {name}'"),
    )
}

/// `calendar.now().date()` as `YYYY-MM-DD`, or None for any clock or zone
/// Python could fail on or read as another date.
fn today(vault: &careerbrew_vault::transfer::Context) -> Option<String> {
    let zone_read = match careerbrew_vault::clock::read() {
        Err(std::env::VarError::NotPresent) => true,
        Ok(pin) => !pin_shape(&pin)?,
        Err(_) => return None,
    };
    if zone_read {
        zone_valid(vault)?;
    }
    // A pin the domain crate cannot read panics: `run` makes it a refusal.
    Some(careerbrew_teacher::today(&vault.root).to_string())
}

/// Check explicit settings. The shared machine clock handles aliases and UTC fallback.
fn zone_valid(vault: &careerbrew_vault::transfer::Context) -> Option<()> {
    let settings = vault
        .store()
        .read_yaml(&vault.root.join("settings.yaml"), Canon::Null, false)
        .ok()?;
    let configured = if falsy(&settings) {
        None
    } else if plain_map(&settings) {
        match get(&settings, "timezone") {
            None | Some(Canon::Null) => None,
            Some(Canon::Str(name)) if name.is_empty() => None,
            Some(Canon::Str(name)) => Some(name.clone()),
            Some(_) => return None,
        }
    } else {
        return None;
    };
    if let Some(name) = configured {
        if !zone_ok(&name, careerbrew_tutor::local_zone(&vault.root).name()) {
            return None;
        }
    }
    Some(())
}

/// Days since 1970-01-01 for a strict `YYYY-MM-DD` calendar date.
fn day_number(date: &str) -> Option<i64> {
    let b = date.as_bytes();
    let shape = b.len() == 10
        && b.iter().enumerate().all(|(at, ch)| {
            if at == 4 || at == 7 {
                *ch == b'-'
            } else {
                ch.is_ascii_digit()
            }
        });
    if !shape {
        return None;
    }
    let year: i64 = date[0..4].parse().ok()?;
    let month: i64 = date[5..7].parse().ok()?;
    let day: i64 = date[8..10].parse().ok()?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days_in = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if year < 1 || !(1..=12).contains(&month) || day < 1 || day > days_in[month as usize - 1] {
        return None;
    }
    // Howard Hinnant's days_from_civil.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// One queue goal, in the shapes `goals show` prints.
struct Goal {
    id: String,
    title: String,
    kind: String,
    date: Option<String>,
    raw: Canon,
}

fn goal_of(value: &Canon) -> Option<Goal> {
    if !plain_map(value) {
        return None;
    }
    Some(Goal {
        id: text(value, "id")?.to_owned(),
        title: text(value, "title")?.to_owned(),
        kind: text(value, "kind")?.to_owned(),
        date: optional_text(value, "date")?,
        raw: value.clone(),
    })
}

/// `goals.focus(goal)["why"]`, or None where Python reads more than this
/// (an interview loop) or could crash (topics that are not a list of text).
fn focus_why(goal: &Goal) -> Option<&'static str> {
    match get(&goal.raw, "topics") {
        None | Some(Canon::Null) => {}
        Some(Canon::List(items)) if items.iter().all(|t| matches!(t, Canon::Str(_))) => {}
        Some(_) => return None,
    }
    Some(match goal.kind.as_str() {
        "interview" => {
            if optional_text(&goal.raw, "company")?.is_some() {
                return None;
            }
            "the interview loop"
        }
        "learn" => "your learning topics",
        "job-search" => "the jobs you chose",
        "promotion" => "your promotion case",
        "grow" => "growing at your current job",
        _ => "your goal",
    })
}

/// `str()` of a long-term goal's `by`, typed by hand: YAML reads an unquoted
/// day, time or number as such. None inside for a value Python calls false.
fn long_term_by(item: &Canon) -> Option<Option<String>> {
    let by = match get(item, "by") {
        Some(Canon::Date(day)) => day.clone(),
        Some(Canon::DateTime(at)) => at.replacen('T', " ", 1),
        Some(Canon::Int(n)) if n.to_string() != "0" => n.to_string(),
        // Python and Rust write a float in this range the same way.
        Some(Canon::Float(n)) if (1e-4..1e16).contains(&n.abs()) => format!("{n:?}"),
        Some(Canon::Int(_)) => return Some(None),
        Some(Canon::Float(n)) if *n == 0.0 => return Some(None),
        _ => return optional_text(item, "by"),
    };
    Some(Some(by))
}

/// `goals show` prints `minutes_per_day` as the file holds it.
fn shown_minutes(goal: &Canon) -> Option<String> {
    match get(goal, "minutes_per_day")? {
        Canon::Int(minutes) => Some(minutes.to_string()),
        Canon::Str(minutes) => Some(minutes.clone()),
        _ => None,
    }
}

/// `careerbrew goals show`.
fn goals_show(vault: &careerbrew_vault::transfer::Context) -> Option<Outcome> {
    let today = today(vault)?;
    let data = vault
        .store()
        .read_yaml(&vault.root.join("goals.yaml"), Canon::Null, false)
        .ok()?;
    let data = if falsy(&data) {
        Canon::Map(Vec::new())
    } else if plain_map(&data) {
        data
    } else {
        return None;
    };
    let queue = match get(&data, "queue") {
        None | Some(Canon::Null) => match get(&data, "upcoming") {
            Some(goal) if !falsy(goal) => vec![goal_of(goal)?],
            _ => Vec::new(),
        },
        Some(Canon::List(items)) => items.iter().map(goal_of).collect::<Option<Vec<_>>>()?,
        Some(_) => return None,
    };
    let long_term = match get(&data, "long_term") {
        None => Vec::new(),
        Some(Canon::List(items)) => items.clone(),
        Some(_) => return None,
    };
    let mut out = String::new();
    for item in &long_term {
        if !plain_map(item) {
            return None;
        }
        let words = text(item, "text")?;
        out.push_str(&format!("long-term: {words}"));
        if let Some(by) = long_term_by(item)? {
            out.push_str(&format!(" (by {by})"));
        }
        out.push('\n');
    }
    // `_current`: the nearest dated goal still ahead (the first of a tie),
    // else the first undated one.
    let mut upcoming: Option<&Goal> = None;
    for goal in &queue {
        let Some(date) = goal.date.as_deref() else {
            continue;
        };
        if date < today.as_str() {
            continue;
        }
        if upcoming.is_none_or(|best| date < best.date.as_deref().unwrap_or_default()) {
            upcoming = Some(goal);
        }
    }
    let upcoming = upcoming.or_else(|| queue.iter().find(|goal| goal.date.is_none()));
    for goal in &queue {
        let mark = if upcoming.is_some_and(|up| up.id == goal.id) {
            "\u{2192}"
        } else {
            " "
        };
        out.push_str(&format!("{mark} {} [{}]", goal.title, goal.kind));
        if let Some(date) = &goal.date {
            out.push_str(&format!(" \u{b7} {date}"));
        }
        out.push('\n');
    }
    match upcoming {
        Some(up) => {
            let minutes = shown_minutes(&up.raw)?;
            let why = shown_why(vault, up)?;
            out.push_str(&format!("upcoming: {} [{}]", up.title, up.kind));
            if let Some(date) = &up.date {
                let left = (day_number(date)? - day_number(&today)?).max(0);
                out.push_str(&format!(" \u{b7} {left} day(s) left"));
            }
            out.push_str(&format!(" \u{b7} {minutes} min/day\n"));
            out.push_str(&format!("focus: {why}\n"));
        }
        None => {
            out.push_str("no upcoming goal: `careerbrew goals set` (or Goals in the web app)\n")
        }
    }
    // At work a `grow` goal drives lessons from any place in the queue.
    let weak = upcoming.is_none_or(|g| ["promotion", "custom"].contains(&g.kind.as_str()));
    if weak && matches!(vault.role().ok()?, careerbrew_vault::sync::Role::Corporate) {
        if let Some(study) = queue.iter().find(|goal| goal.kind == "grow") {
            let minutes = shown_minutes(&study.raw)?;
            out.push_str(&format!(
                "lessons follow: {} [grow] \u{b7} {minutes} min/day \u{b7} {}\n",
                study.title,
                focus_why(study)?
            ));
        }
    }
    ok(out, 0)
}

/// `focus()["why"]` for `goals show`: an interview goal with a company says
/// whether that company's loop is researched.
fn shown_why(vault: &careerbrew_vault::transfer::Context, goal: &Goal) -> Option<String> {
    let company = match goal.kind.as_str() {
        "interview" => optional_text(&goal.raw, "company")?,
        _ => None,
    };
    let Some(company) = company else {
        return focus_why(goal).map(str::to_owned);
    };
    // Python strips the name and fails on an empty one.
    if company.trim().is_empty() {
        return None;
    }
    // The other values `focus_why` checks.
    match get(&goal.raw, "topics") {
        None | Some(Canon::Null) => {}
        Some(Canon::List(items)) if items.iter().all(|t| matches!(t, Canon::Str(_))) => {}
        Some(_) => return None,
    }
    let base = repo()?.join("knowledge");
    let (_, known, _) = careerbrew_teacher::interview::loop_for(vault, &base, company.trim(), 3)?;
    Some(if known {
        format!("{company} interview loop")
    } else {
        format!("shared default loop for {company}. Ask the careerbrew-company-research skill to research this company.")
    })
}

// ---------- teach next ----------

/// None when Python could not load the goals file, or could read it another
/// way.
pub(super) fn goals_readable(vault: &careerbrew_vault::transfer::Context) -> Option<()> {
    upcoming_goal(vault).map(|_| ())
}

/// Only the current goal selects the AI track. Let Python handle non-list
/// topics because membership in a string is a substring check.
pub(super) fn drill_ai_goal(vault: &careerbrew_vault::transfer::Context) -> Option<bool> {
    let Some(goal) = upcoming_goal(vault)? else {
        return Some(false);
    };
    match get(&goal.raw, "topics") {
        None | Some(Canon::Null) => Some(false),
        Some(Canon::List(items)) if items.iter().all(|t| matches!(t, Canon::Str(_))) => {
            Some(teaches_ai_goal(&goal.raw))
        }
        _ => None,
    }
}

/// `goals.load()["upcoming"]`: the queue (or a legacy `upcoming` goal) and
/// `_current`'s pick, or None for any file Python could read differently.
fn upcoming_goal(vault: &careerbrew_vault::transfer::Context) -> Option<Option<Goal>> {
    let today = today(vault)?;
    let data = vault
        .store()
        .read_yaml(&vault.root.join("goals.yaml"), Canon::Null, false)
        .ok()?;
    let data = if falsy(&data) {
        Canon::Map(Vec::new())
    } else if plain_map(&data) {
        data
    } else {
        return None;
    };
    let mut queue = match get(&data, "queue") {
        None | Some(Canon::Null) => match get(&data, "upcoming") {
            Some(goal) if !falsy(goal) => vec![goal_of(goal)?],
            _ => Vec::new(),
        },
        Some(Canon::List(items)) => items.iter().map(goal_of).collect::<Option<Vec<_>>>()?,
        Some(_) => return None,
    };
    // `_current`: the nearest dated goal still ahead (the first of a tie),
    // else the first undated one.
    let mut upcoming: Option<usize> = None;
    for (at, goal) in queue.iter().enumerate() {
        let Some(date) = goal.date.as_deref() else {
            continue;
        };
        if date < today.as_str() {
            continue;
        }
        if upcoming.is_none_or(|best| date < queue[best].date.as_deref().unwrap_or_default()) {
            upcoming = Some(at);
        }
    }
    let upcoming = upcoming.or_else(|| queue.iter().position(|goal| goal.date.is_none()));
    Some(upcoming.map(|at| queue.swap_remove(at)))
}

/// Text Python could print differently: a replacement character may stand
/// for a lone surrogate Python's reader kept (and its print then fails).
fn printable(text: &str) -> bool {
    !text.contains('\u{fffd}')
}

/// `careerbrew teach next` (text form), for the steps this serves.
fn teach_next(vault: &careerbrew_vault::transfer::Context) -> Option<Outcome> {
    let current = full_teacher(vault)?;
    let title = current.step["title"].as_str()?;
    let why = current.step["why"].as_str()?;
    ok(format!("next: {title}\nwhy: {why}\n"), 0)
}

/// Today's lesson record, or None inside when it is off or nothing is due.
fn daily_lesson(vault: &careerbrew_vault::transfer::Context) -> Option<Option<serde_json::Value>> {
    let repo = repo()?;
    let public = public_cards(&repo)?;
    careerbrew_web::teach_view::daily_lesson(vault, repo, public)
}

/// `teach next --daily`: the same lesson the Today page shows (#279).
fn teach_daily(vault: &careerbrew_vault::transfer::Context, json: bool) -> Option<Outcome> {
    let lesson = daily_lesson(vault)?;
    if json {
        let out = serde_json::to_string_pretty(&lesson).ok()?;
        return ok(format!("{out}\n"), 0);
    }
    let text = |key: &str| lesson.as_ref()?.get(key)?.as_str();
    match (text("title"), text("why")) {
        (Some(title), Some(why)) => ok(format!("lesson: {title}\nwhy: {why}\n"), 0),
        _ => ok(
            "no lesson today: nothing is due, or it is off (turn it on: careerbrew config set daily_lesson true)\n".into(),
            0,
        ),
    }
}

/// Once a day, remind the owner of the lesson. Quiet hours and the
/// notification settings decide; a quiet turn leaves it for a later one.
pub(super) fn remind_daily_lesson(ctx: &Ctx, vault: &careerbrew_vault::transfer::Context) {
    // Off is the default, and then nothing more is read or written.
    if !matches!(careerbrew_teacher::daily::enabled(&ctx.root), Ok(true)) {
        return;
    }
    let Some(Some(lesson)) = daily_lesson(vault) else {
        return;
    };
    if lesson["unsaved"] == true || lesson["reminded"] == serde_json::Value::Bool(true) {
        return;
    }
    let at = careerbrew_teacher::now_local(&ctx.root);
    let title = lesson["title"].as_str().unwrap_or_default();
    let sent = careerbrew_live::notify::remind(&ctx.root, at, "Today's lesson", title);
    if matches!(sent, Ok("sent"))
        && careerbrew_teacher::daily::reminded(&ctx.root, &lesson).is_err()
    {
        eprintln!("lesson: the reminder was not saved, so it may repeat");
    }
}

fn teaches_ai_goal(goal: &Canon) -> bool {
    !matches!(get(goal, "kind"), Some(Canon::Str(kind)) if kind == "promotion")
        && matches!(get(goal, "topics"), Some(Canon::List(topics)) if topics.iter().any(|t| matches!(t, Canon::Str(t) if t == "ai engineering")))
}

/// The card decks `teach` reads: the shipped ones, or the test override.
pub(super) fn public_cards(repo: &Path) -> Option<PathBuf> {
    match std::env::var_os("CAREERBREW_PUBLIC_CARDS") {
        Some(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        Some(_) => None,
        None => Some(repo.join("knowledge/cards")),
    }
}

fn full_teacher(
    vault: &careerbrew_vault::transfer::Context,
) -> Option<careerbrew_web::teach_view::Current> {
    let repo = repo()?;
    let public = public_cards(&repo)?;
    careerbrew_web::teach_view::current(vault, repo, public)
}

/// `teach next --json`: the step and its id.
fn teach_next_json(vault: &careerbrew_vault::transfer::Context) -> Option<Outcome> {
    let current = full_teacher(vault)?;
    let mut out = String::new();
    indented(&mut out, &current.json, 0);
    out.push('\n');
    ok(out, 0)
}

/// `json.dumps(value, indent=1, ensure_ascii=False)`.
fn indented(out: &mut String, value: &J, depth: usize) {
    let newline = |out: &mut String, depth: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n(' ', depth));
    };
    match value {
        J::Null => out.push_str("null"),
        J::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        J::Int(n) => out.push_str(&n.to_string()),
        J::Num(n) => out.push_str(n),
        J::Str(text) => quoted(out, text),
        J::Raw(text) => out.push_str(text),
        J::List(items) if items.is_empty() => out.push_str("[]"),
        J::Obj(items) if items.is_empty() => out.push_str("{}"),
        J::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(out, depth + 1);
                indented(out, item, depth + 1);
            }
            newline(out, depth);
            out.push(']');
        }
        J::Obj(items) => {
            out.push('{');
            for (i, (key, item)) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                newline(out, depth + 1);
                quoted(out, key);
                out.push_str(": ");
                indented(out, item, depth + 1);
            }
            newline(out, depth);
            out.push('}');
        }
    }
}

fn quoted(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// A text file as `Path.read_text` reads it (universal newlines).
fn universal(text: String) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// `teach complete`. Every refusal comes before a learner's file or standard
/// input is read and before any record is written.
fn teach_complete(
    args: &Parsed,
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    terms: &[String],
) -> Option<Outcome> {
    // `cli.main` on a `ValueError`.
    let refused = |message: &str| {
        let out = super::rust14::cli_error(ctx, "teach.complete", "valueerror", message);
        super::said(out, terms, super::Said::One)
    };
    let sid = args.text("step_id")?;
    let skip = args.flag("skip");
    let seconds = args.int("seconds")?;
    let mut given = teacher::Given {
        confirm: args.text("confirm").map(str::to_owned),
        rating: args.text("rating").map(str::to_owned),
        met: args.text("met").map(|met| {
            met.split(',')
                .map(str::trim)
                .filter(|m| !m.is_empty())
                .map(str::to_owned)
                .collect()
        }),
        ..Default::default()
    };
    let files = ["code_file", "answer_file", "explain_file"]
        .map(|key| args.text(key).filter(|path| !path.is_empty()));
    let piped = files.iter().filter(|f| **f == Some("-")).count();
    if piped > 1 {
        return refused("read only one value from standard input");
    }
    if !(0..=86_400).contains(&seconds) {
        return refused("--seconds must be from 0 to 86400");
    }
    let repo = repo()?;
    let public = public_cards(&repo)?;
    let current = match careerbrew_web::teach_view::preflight(vault, &repo, &public, sid, seconds)?
    {
        Ok(step) => step,
        Err(message) => return refused(&message),
    };
    // Wrong flag names are refused before any file is read: the paths stand in for the values.
    let named = teacher::Given {
        code: files[0].map(str::to_owned),
        answer: files[1].map(str::to_owned),
        explain: files[2].map(str::to_owned),
        ..given.clone()
    };
    let result = match teacher::result_for(&current, &named, skip) {
        Ok(result) => result,
        Err(error) => return refused(&error.message),
    };
    // Warn before waiting for code on standard input.
    if careerbrew_web::teach_view::needs_practice(&current, &result)
        && careerbrew_web::teach_view::practice_runner(&repo).is_none()
    {
        return refused(careerbrew_exercises::runner::NO_PRACTICE_PYTHON);
    }
    let mut values: [Option<String>; 3] = [None, None, None];
    for (slot, file) in values.iter_mut().zip(files) {
        match file {
            Some("-") => {
                let mut text = String::new();
                std::io::stdin().read_to_string(&mut text).ok()?;
                *slot = Some(universal(text));
            }
            Some(path) => *slot = Some(universal(std::fs::read_to_string(path).ok()?)),
            None => {}
        }
    }
    let [code, answer, explain] = values;
    given.code = code;
    given.answer = answer;
    given.explain = explain;
    // Read input before taking the lock. The shared operation checks the id again.
    let done =
        careerbrew_web::teach_view::complete(vault, repo, public, sid, seconds, &given, skip);
    let mut done = match done {
        Some(Ok(done)) => done,
        Some(Err((_, message))) => return refused(&message),
        // Standard input cannot be read twice, so this cannot go to Python.
        None if piped > 0 => return refused("this step could not run here; pass a file, not -"),
        None => return None,
    };
    if args.flag("json") {
        let mut out = String::new();
        indented(&mut out, &done, 0);
        out.push('\n');
        return ok(out, 0);
    }
    let mut out = String::new();
    if let Some(J::Str(message)) = field_of(&mut done, "message") {
        out.push_str(&say_text(message, terms));
    }
    if let Some(result) = field_of(&mut done, "result") {
        if let Some(J::Str(solution)) = field_of(result, "solution") {
            out.push_str(&say_text(&format!("solution:\n{solution}"), terms));
        }
    }
    // Use the answer saved under the lock, even if another client has advanced.
    if let Some(next) = field_of(&mut done, "next") {
        if let Some(J::Str(title)) = field_of(next, "title") {
            out.push_str(&say_text(&format!("next: {title}"), terms));
        }
        if let Some(J::Str(id)) = field_of(next, "id") {
            out.push_str(&say_text(&format!("id: {id}"), terms));
        }
    }
    ok(out, 0)
}

fn field_of<'a>(value: &'a mut J, key: &str) -> Option<&'a mut J> {
    match value {
        J::Obj(fields) => fields.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v),
        _ => None,
    }
}

// ---------- drill answer, speak, session ----------

/// A repo file Python reads with a plain YAML load (no vault).
fn repo_yaml(path: &Path) -> Option<Canon> {
    let raw = match std::fs::read(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(Canon::Null),
        Err(_) => return None,
    };
    if raw.starts_with(careerbrew_vault::MAGIC) {
        return None;
    }
    careerbrew_vault::json_yaml::yaml_read(&String::from_utf8(raw).ok()?).ok()
}

/// `(data or {}).get(key, [])` for a document that must be a map: the list
/// of maps under `key`, or None when Python would crash on it.
fn rows_of(data: &Canon, key: &str) -> Option<Vec<Canon>> {
    let empty = match data {
        Canon::Null => true,
        Canon::List(items) => items.is_empty(),
        Canon::Str(text) => text.is_empty(),
        _ => false,
    };
    if empty {
        return Some(Vec::new());
    }
    if !plain_map(data) {
        return None;
    }
    match get(data, key) {
        None => Some(Vec::new()),
        Some(Canon::List(items)) if items.iter().all(plain_map) => Some(items.clone()),
        _ => None,
    }
}

/// `mapping[key] = value`: replace in place, else append.
fn set_key(pairs: &mut Vec<(Canon, Canon)>, key: &str, value: Canon) {
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
    {
        Some((_, old)) => *old = value,
        None => pairs.push((Canon::Str(key.into()), value)),
    }
}

/// `tutor.items()` in insertion order: base topics, plugin knowledge, then
/// generated gap items. Each item has a text `id` and `topic`.
fn drill_items(
    repo: &Path,
    vault: &careerbrew_vault::transfer::Context,
) -> Option<Vec<(String, Canon)>> {
    if repo.join("knowledge/knowledge").exists() {
        return None;
    }
    let generated = vault
        .store()
        .read_yaml(&vault.root.join("tutor/gap-items.yaml"), Canon::Null, false)
        .ok()?;
    let mut sources = vec![(
        rows_of(&repo_yaml(&repo.join("knowledge/topics.yaml"))?, "items")?,
        "base".to_owned(),
    )];
    let plugins = careerbrew_setup::redaction::installed()?;
    for (origin, file) in careerbrew_setup::redaction::plugin_resources(&plugins, "knowledge")? {
        if matches!(
            file.extension().and_then(|ext| ext.to_str()),
            Some("yaml" | "yml")
        ) {
            sources.push((rows_of(&repo_yaml(&file)?, "items")?, origin));
        }
    }
    sources.push((rows_of(&generated, "items")?, "generated".to_owned()));
    let mut items: Vec<(String, Canon)> = Vec::new();
    for (rows, origin) in sources {
        for item in rows {
            let id = text(&item, "id")?.to_owned();
            text(&item, "topic")?;
            let Canon::Map(mut pairs) = item else {
                return None;
            };
            set_key(&mut pairs, "origin", Canon::Str(origin.clone()));
            let item = Canon::Map(pairs);
            match items.iter_mut().find(|(known, _)| *known == id) {
                Some((_, old)) => *old = item,
                None => items.push((id, item)),
            }
        }
    }
    Some(items)
}

/// `tutor.rubrics()`: base files followed by plugin files. The last file wins.
fn drill_rubrics(repo: &Path) -> Option<Vec<(String, Canon)>> {
    let dir = repo.join("knowledge/rubrics");
    let mut out: Vec<(String, Canon)> = Vec::new();
    let mut names = Vec::new();
    if dir.is_dir() {
        for entry in std::fs::read_dir(&dir).ok()? {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            if !(name.ends_with(".yaml") || name.ends_with(".yml")) {
                continue;
            }
            // A hidden name's suffix differs in `pathlib`: Python owns it.
            if name.starts_with('.') {
                return None;
            }
            if entry.path().is_file() {
                names.push(name);
            }
        }
    }
    names.sort();
    let mut paths: Vec<_> = names.iter().map(|name| dir.join(name)).collect();
    let plugins = careerbrew_setup::redaction::installed()?;
    paths.extend(
        careerbrew_setup::redaction::plugin_resources(&plugins, "rubrics")?
            .into_iter()
            .map(|(_, path)| path)
            .filter(|path| {
                matches!(
                    path.extension().and_then(|ext| ext.to_str()),
                    Some("yaml" | "yml")
                )
            }),
    );
    for path in paths {
        let data = repo_yaml(&path)?;
        let data = if falsy(&data) {
            Canon::Map(Vec::new())
        } else if plain_map(&data) {
            data
        } else {
            return None;
        };
        let stem = path.file_stem()?.to_str()?;
        let id = match get(&data, "id") {
            None => stem.to_owned(),
            Some(Canon::Str(id)) => id.clone(),
            Some(_) => return None,
        };
        match out.iter_mut().find(|(known, _)| *known == id) {
            Some((_, old)) => *old = data,
            None => out.push((id, data)),
        }
    }
    Some(out)
}

/// The criteria of an item's rubric as `(id, text)`, or None where Python
/// raises (no rubric, no criteria) or reads a value this does not.
fn criteria(repo: &Path, item: &Canon) -> Option<Vec<(String, String)>> {
    let rubric_id = text(item, "rubric")?;
    let rubrics = drill_rubrics(repo)?;
    let (_, rubric) = rubrics.iter().find(|(known, _)| known == rubric_id)?;
    let Some(Canon::List(list)) = get(rubric, "criteria") else {
        return None;
    };
    let mut out = Vec::new();
    for criterion in list {
        if !plain_map(criterion) {
            return None;
        }
        out.push((
            text(criterion, "id")?.to_owned(),
            text(criterion, "text")?.to_owned(),
        ));
    }
    Some(out)
}

/// Python's `repr()` of text, for printable ASCII with at most one kind of
/// quote and no backslash; None for anything else.
fn py_repr(value: &str) -> Option<String> {
    if !value.chars().all(|ch| (' '..='~').contains(&ch)) || value.contains('\\') {
        return None;
    }
    match (value.contains('\''), value.contains('"')) {
        (false, _) => Some(format!("'{value}'")),
        (true, false) => Some(format!("\"{value}\"")),
        (true, true) => None,
    }
}

/// Python's `repr()` of a list of text.
fn py_list_repr(values: &[String]) -> Option<String> {
    let parts = values
        .iter()
        .map(|value| py_repr(value))
        .collect::<Option<Vec<_>>>()?;
    Some(format!("[{}]", parts.join(", ")))
}

/// `cli.main` on a caught error: one `cli.error` row, `error: <message>`,
/// exit 2, and no `cli.run` row.
fn cli_error(
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    command: &str,
    class: &str,
    message: &str,
) -> Option<Outcome> {
    let fields = Canon::Map(vec![
        (Canon::Str("command".into()), Canon::Str(command.into())),
        (Canon::Str("error".into()), Canon::Str(class.into())),
        (
            Canon::Str("via".into()),
            Canon::Str(ctx.env.caps.via.into()),
        ),
    ]);
    let _ = careerbrew_vault::events::emit(
        &vault.root,
        std::env::var("CAREERBREW_EVENTS").ok().as_deref(),
        "cli.error",
        &fields,
        &NowClock,
    );
    Some(Outcome {
        stdout: format!("error: {message}\n"),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}

/// `paths.sub("tutor", ...)`, which `tutor.items()` calls: the folder
/// exists afterwards. Called after every check.
fn tutor_dir(vault: &careerbrew_vault::transfer::Context) -> Option<()> {
    std::fs::create_dir_all(vault.root.join("tutor")).ok()
}

/// Validate the item and every criterion before starting a grade.
fn drill_answer(
    args: &Parsed,
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    terms: &[String],
) -> Option<Outcome> {
    let item_id = args.text("item")?;
    let met_arg = match args.get("met") {
        crate::args::Value::Text(met) => met.as_str(),
        crate::args::Value::Missing => "",
        _ => return None,
    };
    let met: Vec<String> = met_arg
        .split(',')
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(str::to_owned)
        .collect();
    // `record` reads the clock first.
    today(vault)?;
    let repo = repo()?;
    let items = drill_items(&repo, vault)?;
    let Some((_, item)) = items.iter().find(|(id, _)| id == item_id) else {
        let message = py_repr(&format!(
            "unknown item {item_id} (see `careerbrew drill list`)"
        ))?;
        tutor_dir(vault)?;
        return super::said(
            cli_error(ctx, vault, "drill.answer", "keyerror", &message)?,
            terms,
            Said::One,
        );
    };
    // An item with no round fails in Python with a KeyError.
    text(item, "round")?;
    let ids: Vec<String> = criteria(&repo, item)?
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    let bad: Vec<String> = met
        .iter()
        .filter(|m| !ids.contains(m))
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    if bad.is_empty() {
        if ids.is_empty() {
            return None;
        }
        return match grade(vault, &repo, item_id, &met, args.int("seconds"))? {
            Ok(lines) => ok(grade_feedback(&lines, terms), 0),
            Err(message) => ok(super::say_text(message, terms), 1),
        };
    }
    let message = format!(
        "unknown criteria {}; this rubric has {}",
        py_list_repr(&bad)?,
        py_list_repr(&ids)?
    );
    tutor_dir(vault)?;
    super::said(
        cli_error(ctx, vault, "drill.answer", "valueerror", &message)?,
        terms,
        Said::One,
    )
}

const UNFINISHED: &str =
    "error: could not finish the grade. Check drill progress before trying again.";

/// Every record a grade reads is one the tutor can read back intact. It
/// writes nothing.
fn grade_ready(vault: &careerbrew_vault::transfer::Context) -> Option<()> {
    use careerbrew_tutor::{engine, fsrs};

    if careerbrew_voice::data_root().ok()? != vault.root {
        return None;
    }
    zone_valid(vault)?;
    let dir = vault.root.join("tutor");
    if !grade_paths(&dir) {
        return None;
    }
    let store = vault.store();
    let raw = store
        .read_json(&dir.join("cards.json"), Canon::Map(Vec::new()), false)
        .ok()?;
    if !plain_map(&raw) {
        return None;
    }
    let mut snapshot = careerbrew_setup::value::from_canon(&raw);
    for card in snapshot.as_object_mut()?.values_mut() {
        card.as_object_mut()?.remove(engine::PENDING_DRILL);
    }
    if fsrs::states_json(&engine::cards_from_json(&snapshot).ok()?) != snapshot {
        return None;
    }
    let attempts = store.read_jsonl(&dir.join("attempts.jsonl"), false).ok()?;
    if !attempts.iter().all(valid_attempt) {
        return None;
    }
    store.read_jsonl(&dir.join("readiness.jsonl"), false).ok()?;
    Some(())
}

/// Record one self-grade. None refuses before any write; `Err` is a grade
/// that stopped part way, which a second writer must never repeat.
fn grade(
    vault: &careerbrew_vault::transfer::Context,
    repo: &Path,
    item: &str,
    met: &[String],
    seconds: Option<i64>,
) -> Option<Result<Vec<String>, &'static str>> {
    use voice::{Practice, TutorPractice};

    grade_ready(vault)?;
    let practice = TutorPractice::open_at(repo.to_path_buf()).ok()?;
    if !practice.items().ok()?.contains_key(item) {
        return None;
    }
    // A different process may have graded this item while we waited.
    use std::io::IsTerminal;
    let mut schedule = careerbrew_tutor::engine::lock_schedule(&vault.root).ok()?;
    if super::owner_ui()
        || (std::io::stdin().is_terminal()
            && ![
                "CLAUDECODE",
                "CODEX_SANDBOX",
                "CLAUDE_CODE_SESSION_ID",
                "CODEX_THREAD_ID",
                "ORCA_AGENT_SESSION_ID",
                "OPENCODE",
            ]
            .iter()
            .any(|key| std::env::var_os(key).is_some_and(|v| !v.is_empty())))
    {
        schedule.mark_owner_grade();
    }
    grade_ready(vault)?;
    vault.store().prepare_write_key().ok()?;
    careerbrew_tutor::pin_event_version(crate::events::version());
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let row = practice.record_locked(schedule, item, met, seconds, "self")?;
        practice.feedback(&row)
    }));
    Some(match result {
        Ok(Ok(lines)) => Ok(lines),
        Ok(Err(e)) => Err(match e.message.as_str() {
            "check tutor/cards.json" | "check tutor/cards.json for an unfinished grade" => {
                "error: check tutor/cards.json and retry the original grade."
            }
            "check tutor/attempts.jsonl" => {
                "error: check tutor/attempts.jsonl and retry the grade."
            }
            "check tutor/readiness.jsonl" => {
                "error: check tutor/readiness.jsonl and retry the grade."
            }
            _ => UNFINISHED,
        }),
        Err(_) => Err(UNFINISHED),
    })
}

fn grade_paths(dir: &Path) -> bool {
    let safe = |path: &Path, folder: bool| match path.symlink_metadata() {
        Ok(meta) if folder => meta.is_dir(),
        Ok(meta) => meta.is_file(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    };
    safe(dir, true)
        && ["cards.json", "attempts.jsonl", "readiness.jsonl"]
            .iter()
            .all(|name| safe(&dir.join(name), false))
}

fn valid_attempt(row: &Canon) -> bool {
    const TEXT_FIELDS: &[&str] = &[
        "item",
        "topic",
        "round",
        "rating",
        "graded_by",
        "at",
        "due",
        "origin",
    ];
    let criteria = |key| match get(row, key) {
        Some(Canon::List(items)) => items.iter().all(|id| matches!(id, Canon::Str(_))),
        _ => false,
    };
    plain_map(row)
        && TEXT_FIELDS.iter().all(|key| text(row, key).is_some())
        && criteria("met")
        && criteria("missed")
        && matches!(get(row, "seconds"), Some(Canon::Null | Canon::Int(_)))
        && match get(row, "score") {
            Some(Canon::Float(n)) => (0.0..=1.0).contains(n),
            Some(Canon::Int(n)) => matches!(i64::try_from(n), Ok(0 | 1)),
            _ => false,
        }
}

// Python calls say once for each feedback message. A criterion can span lines.
fn grade_feedback(messages: &[String], terms: &[String]) -> String {
    messages
        .iter()
        .map(|message| super::say_text(message, terms))
        .collect()
}

/// Resolve settings without creating a key or running a child on refusal.
fn speech_command(
    vault: &careerbrew_vault::transfer::Context,
) -> Option<careerbrew_voice::Result<String>> {
    let settings = vault
        .store()
        .read_yaml(&vault.root.join("settings.yaml"), Canon::Null, false)
        .ok()?;
    if falsy(&settings) {
        return Some(Ok(String::new()));
    }
    if !plain_map(&settings) {
        return None;
    }
    let command = optional_text(&settings, "stt_command")?.unwrap_or_default();
    if !command.is_empty() {
        let argv = careerbrew_voice::shlex::split(&command).ok()?;
        return (!argv.is_empty() && !command.contains('\0')).then_some(Ok(command));
    }
    let model = optional_text(&settings, "stt_model")?.unwrap_or_default();
    if model.starts_with('~') && model != "~" && !model.starts_with("~/") {
        return None;
    }
    Some(voice::whisper_command(&model))
}

/// Show a worked lesson, or propose a grade. The existing teacher owns item
/// lookup. The voice adapter only proposes a grade.
fn drill_speak(
    args: &Parsed,
    vault: &careerbrew_vault::transfer::Context,
    terms: &[String],
) -> Option<Outcome> {
    let say = |text: &str| say_text(text, terms);
    let item_id = args.text("item")?;
    // `Path(a.audio) if a.audio else None`: an empty value is no audio.
    let audio = match args.get("audio") {
        crate::args::Value::Missing => None,
        crate::args::Value::Text(audio) => Some(audio.as_str()).filter(|a| !a.is_empty()),
        _ => return None,
    };
    let answer = match args.get("text") {
        crate::args::Value::Missing => None,
        crate::args::Value::Text(answer) => Some(answer.as_str()),
        _ => return None,
    };
    let repo = repo()?;
    let items = drill_items(&repo, vault)?;
    let Some((_, item)) = items.iter().find(|(id, _)| id == item_id) else {
        tutor_dir(vault)?;
        return ok(
            say(&format!(
                "unknown item {item_id} (see `careerbrew drill list`)"
            )),
            1,
        );
    };
    let prompt = text(item, "prompt")?;
    let aloud = args.flag("aloud");
    if text(item, "stage") == Some("worked")
        && matches!(args.get("audio"), crate::args::Value::Missing)
        && answer.is_none()
        && !aloud
    {
        let mut out = print_item(&repo, item_id, item, "learn", &say)?;
        out.push_str(&say(&format!(
            "Practice the question: careerbrew drill speak {item_id} --text \"<your answer>\""
        )));
        tutor_dir(vault)?;
        return ok(out, 0);
    }
    let mut stdout = say(&format!("Question: {prompt}"));
    let seconds = args.int("seconds");
    let engine = if let Some(path) = audio {
        if path.starts_with('~') || path.starts_with("//") {
            return None;
        }
        Some((careerbrew_voice::pure_path(path), speech_command(vault)?))
    } else {
        None
    };
    let rubric_id = text(item, "rubric")?;
    let rubrics = drill_rubrics(&repo)?;
    let (_, rubric) = rubrics.iter().find(|(id, _)| id == rubric_id)?;
    let rows = rows_of(rubric, "criteria")?;
    if rows.is_empty() {
        return None;
    }
    for row in &rows {
        text(row, "id")?;
        text(row, "text")?;
        if let Some(cues) = get(row, "cues") {
            if !matches!(cues, Canon::List(list) if list.iter().all(|v| matches!(v, Canon::Str(_))))
            {
                return None;
            }
        }
    }
    let all: Vec<_> = rows
        .iter()
        .map(careerbrew_setup::value::from_canon)
        .collect();
    tutor_dir(vault)?;
    // From here a failure must be terminal. Exit 64 would run the engine twice.
    // `--aloud` reads the question with the system voice, as Python does,
    // after the question line and before the answer is read.
    if aloud {
        if let Err(error) = voice::read_aloud(prompt) {
            let line = say(&format!("error: {}", error.message));
            return ok(format!("{stdout}{line}"), 1);
        }
    }
    let (said, source) = if let Some((path, cmd)) = engine {
        match cmd.and_then(|command| voice::transcribe_with(Path::new(&path), &command)) {
            Ok(said) => (said, "audio"),
            Err(error) => {
                let message = if error.class == "VoiceError" {
                    &error.message
                } else {
                    "local speech-to-text failed"
                };
                let line = say(&format!("error: {message}"));
                return ok(format!("{stdout}{line}"), 1);
            }
        }
    } else if let Some(typed) = answer.filter(|t| !careerbrew_policy::text::strip(t).is_empty()) {
        (typed.to_owned(), "typed")
    } else {
        let line = say("error: give an answer: --audio <file> or --text <answer>");
        return ok(format!("{stdout}{line}"), 1);
    };
    let (out, fields) = voice::proposal(&all, item_id, said, source, seconds);
    let fields = Canon::Map(
        fields
            .into_iter()
            .map(|(k, v)| (Canon::Str(k.into()), v))
            .collect(),
    );
    if careerbrew_vault::events::emit(
        &vault.root,
        std::env::var("CAREERBREW_EVENTS").ok().as_deref(),
        "tutor.voice",
        &fields,
        &NowClock,
    )
    .is_err()
    {
        let line = say("error: could not write voice event");
        return ok(format!("{stdout}{line}"), 1);
    }
    // Each call is one `say` text (a transcript may hold a line break).
    voice::print_proposal(&out, item_id, seconds, |line| {
        stdout.push_str(&say(line));
    });
    ok(stdout, 0)
}

/// Show the lesson only when learning a new item.
fn print_item(
    repo: &Path,
    id: &str,
    item: &Canon,
    mode: &str,
    say: &dyn Fn(&str) -> String,
) -> Option<String> {
    let topic = text(item, "topic")?;
    let round = text(item, "round")?;
    let prompt = text(item, "prompt")?;
    let teach = match get(item, "teach") {
        None | Some(Canon::Null) => None,
        Some(Canon::Str(teach)) if teach.is_empty() => None,
        Some(Canon::Str(teach)) => Some(teach.as_str()),
        Some(_) => return None,
    };
    let parts: Vec<String> = criteria(repo, item)?
        .into_iter()
        .map(|(id, words)| format!("{id}: {words}"))
        .collect();
    let mut out = say(&format!(
        "[{mode}] {id} \u{b7} topic: {topic} \u{b7} round: {round}"
    ));
    if let Some(teach) = teach.filter(|_| mode == "learn") {
        out.push_str(&say(&format!("Lesson: {teach}")));
    }
    out.push_str(&say(&format!("Question: {prompt}")));
    out.push_str(&say(&format!("Rubric (binary): {}", parts.join("; "))));
    Some(out)
}

fn stdin_is_null() -> bool {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let (Ok(stdin), Ok(null)) = (
        std::fs::metadata("/dev/fd/0"),
        std::fs::metadata("/dev/null"),
    ) else {
        return false;
    };
    stdin.file_type().is_char_device() && stdin.rdev() == null.rdev()
}

/// `careerbrew drill session`: question, your answer, then a self-grade per
/// criterion. Each grade is saved before the next question.
fn drill_session(
    args: &Parsed,
    vault: &careerbrew_vault::transfer::Context,
    terms: &[String],
) -> Option<Outcome> {
    let say = |text: &str| say_text(text, terms);
    let count = args.int("count")?;
    if count <= 0 {
        return ok(
            say("session done: 0 item(s). Progress: careerbrew drill progress"),
            0,
        );
    }
    let repo = repo()?;
    let items = drill_items(&repo, vault)?;
    let mut first = Some(super::rust20::session_drill(vault, &items)?);
    // Every record a grade reads, before the first prompt. A null input can
    // grade nothing, so it reads none.
    if matches!(first, Some(Some(_))) && !stdin_is_null() {
        grade_ready(vault)?;
    }
    tutor_dir(vault)?;
    let show = |text: &str| {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        // A closed pipe must not stop a grade from being saved.
        let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
    };
    // `input()` writes its prompt as it is.
    let prompts = Prompts::start();
    let ask = |prompt: &str| {
        show(prompt);
        match prompts.read() {
            Reply::Line(line) => Reply::Line(line.trim().to_lowercase()),
            other => other,
        }
    };
    let stopped = |line: &str, code: i32| {
        show(&say(line));
        ok(String::new(), code)
    };
    let mut done = 0;
    'session: while done < count {
        let next = match first.take() {
            Some(next) => next,
            None => match super::rust20::session_drill(vault, &items) {
                Some(next) => next,
                None => return stopped(UNFINISHED, 1),
            },
        };
        let Some((id, mode)) = next else {
            break;
        };
        let (_, item) = items.iter().find(|(key, _)| *key == id)?;
        let (Some(text), Some(rubric)) = (
            print_item(&repo, &id, item, &mode, &say),
            criteria(&repo, item),
        ) else {
            return stopped(UNFINISHED, 1);
        };
        show(&text);
        let mut met = Vec::new();
        let mut reply = ask("Answer out loud or on paper, then press Enter to grade... ");
        let mut rest = rubric.iter();
        loop {
            match &reply {
                // Input ended mid-question: record nothing half-graded.
                Reply::End => {
                    show(&say(""));
                    break 'session;
                }
                Reply::Interrupted => {
                    show(&say(""));
                    return stopped(&format!("session stopped: {done} item(s)"), 130);
                }
                Reply::Line(line) if line == "q" => {
                    show(&say(""));
                    return stopped(&format!("session stopped: {done} item(s)"), 0);
                }
                Reply::Line(_) => {}
            }
            let Some((criterion, words)) = rest.next() else {
                break;
            };
            reply = ask(&format!("  {words}? [y/N] "));
            if matches!(&reply, Reply::Line(line) if line.starts_with('y')) {
                met.push(criterion.clone());
            }
        }
        match grade(vault, &repo, &id, &met, None) {
            Some(Ok(lines)) => show(&grade_feedback(&lines, terms)),
            Some(Err(message)) => return stopped(message, 1),
            None => return stopped(UNFINISHED, 1),
        }
        done += 1;
    }
    stopped(
        &format!("session done: {done} item(s). Progress: careerbrew drill progress"),
        0,
    )
}

#[cfg(test)]
mod grade_guards {
    use super::*;

    #[test]
    fn grade_paths_reject_wrong_types_before_reading_any_records() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("tutor");
        assert!(grade_paths(&dir));
        std::fs::write(&dir, "file").unwrap();
        assert!(!grade_paths(&dir));
        std::fs::remove_file(&dir).unwrap();
        std::fs::create_dir(&dir).unwrap();
        for name in ["cards.json", "attempts.jsonl", "readiness.jsonl"] {
            let path = dir.join(name);
            std::fs::create_dir(&path).unwrap();
            assert!(!grade_paths(&dir), "{name}");
            std::fs::remove_dir(&path).unwrap();
            std::fs::write(&path, "").unwrap();
            assert!(grade_paths(&dir));
        }
    }

    #[test]
    fn redact_one_whole_message_per_missed_criterion() {
        let messages = vec!["Score 0%".into(), "Practice: sample\nmarker".into()];
        let rendered = grade_feedback(&messages, &["sample marker".into()]);
        assert!(rendered.contains("[REDACTED]"), "{rendered}");
        assert!(!rendered.contains("sample") && !rendered.contains("marker"));
        assert_eq!(rendered.lines().count(), 2);
    }

    #[test]
    fn every_attempt_field_must_have_its_recorded_type() {
        let valid = serde_json::json!({
            "item":"new","topic":"logic","round":"coding","met":["a"],"missed":[],
            "score":0.5,"rating":"hard","seconds":null,"graded_by":"self",
            "at":"2026-11-01","due":"2026-11-02","origin":"base"
        });
        let accepts =
            |row: &serde_json::Value| valid_attempt(&careerbrew_setup::value::to_canon(row));
        assert!(accepts(&valid));
        for field in valid.as_object().unwrap().keys() {
            let mut row = valid.clone();
            row.as_object_mut().unwrap().remove(field);
            assert!(!accepts(&row), "missing {field}");
            row[field] = serde_json::json!(false);
            assert!(!accepts(&row), "bad {field}");
        }
    }
}

#[cfg(test)]
mod competing_goal {
    use std::{cell::Cell, env, fs, path::Path, process::Command};

    thread_local! {
        static REPLACE: Cell<Option<&'static str>> = const { Cell::new(None) };
    }

    // A writer that does not take the directory lock can still replace the file.
    pub(super) fn before_save(root: &Path) {
        if let Some(text) = REPLACE.take() {
            fs::write(root.join("goals.yaml"), text).unwrap();
        }
    }

    fn check(args: &[&str], changed: &'static str) {
        if env::var_os("CB_GOAL_WRITER_TEST").is_none() {
            let home = tempfile::tempdir().unwrap();
            let root = home.path().join("records");
            fs::create_dir(&root).unwrap();
            fs::write(root.join(".plaintext"), "").unwrap();
            fs::write(root.join("settings.yaml"), "{}\n").unwrap();
            fs::write(root.join("goals.yaml"), "queue: []\nlong_term: []\n").unwrap();
            // The test owner marker sits beside the records folder.
            fs::write(home.path().join(".records.careerbrew-test-owner"), "").unwrap();
            let result = Command::new(env::current_exe().unwrap())
                .args([
                    "--exact",
                    std::thread::current().name().unwrap(),
                    "--nocapture",
                ])
                .env_clear()
                .env("HOME", home.path())
                .env("CB_GOAL_WRITER_TEST", "1")
                .env("CAREERBREW_HOME", &root)
                .env("CAREERBREW_TEST_OWNER", "1")
                .env("CAREERBREW_EVENTS", "on")
                .env("DO_NOT_TRACK", "1")
                .env("CAREERBREW_NOW", "2026-12-07T09:00:00+00:00")
                .env("TZ", "UTC")
                .output()
                .unwrap();
            assert!(result.status.success(), "{result:?}");
            assert_eq!(
                fs::read_to_string(root.join("goals.yaml")).unwrap(),
                changed
            );
            // The plan's inputs are read before the queue. That read can leave
            // an empty folder or a lock, as Python's planner does.
            let written = |entry: &fs::DirEntry| {
                !entry.path().is_dir()
                    || fs::read_dir(entry.path()).unwrap().any(|file| {
                        !file
                            .unwrap()
                            .path()
                            .extension()
                            .is_some_and(|e| e == "lock")
                    })
            };
            let kept = fs::read_dir(root).unwrap().map(Result::unwrap);
            assert_eq!(kept.filter(written).count(), 3, "extra write");
            return;
        }
        let args = args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        REPLACE.set(Some(changed));
        let result = crate::run(
            &args,
            &crate::Env {
                columns: None,
                stdout_is_terminal: false,
                caps: crate::events::Caps::from_env(|key| env::var(key).ok()),
            },
        );
        assert!(REPLACE.take().is_none(), "did not reach the final read");
        assert_eq!(result.code, 64, "must hand over a competing edit");
        assert!(result.stdout.is_empty() && !result.emit_event);
    }

    #[test]
    fn changed_long_term_list_refuses_before_appending() {
        // Replace the locked snapshot with the file a Python append leaves.
        check(
            &["goals", "add-long-term", "Learn graphs"],
            "long_term:\n- id: teach\n  text: Teach\n  by: null\nqueue: []\nhistory: []\n",
        );
    }

    #[test]
    fn changed_queue_refuses_before_saving_or_replanning() {
        check(
            &["goals", "set", "Learn graphs", "--kind", "learn"],
            "queue: [{id: later, title: Later review, kind: learn}]\nlong_term: []\n",
        );
    }
}
