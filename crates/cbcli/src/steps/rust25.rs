//! Native CLI handlers owned by `rust-25` (see `steps/mod.rs`): the read
//! views of independent mode (US-112), the trial list of peer improvement
//! (US-113), and the error and confirm lines these commands print before
//! any write.
//!
//! What is served, per command:
//! - `indie.goal`, `indie.income`: the progress line or JSON, the argument
//!   errors, and the confirmed save of `goal.yaml` or an `income.jsonl` row.
//! - `indie.bets`: the whole view (read only).
//! - `indie.bet`, `indie.decide`, `indie.measure`: the error lines raised
//!   before a write (an unknown bet, no `--yes`, a bet that cannot be
//!   active yet, no measure command). `indie.measure --remove-last` also
//!   runs natively. Other forms still need Python to show business data,
//!   write a record, or run a measure command.
//! - `indie.scan`: the run that finds no repo to read (no folder with a
//!   `.git` folder under `indie_roots`, two levels deep): it counts the
//!   bets and their missing folders, writes nothing and logs `indie.scan`.
//!   A run that finds a repo asks `git` for its origin and may write
//!   `bets.yaml`: Python runs it.
//! - `indie.end`: the `--hours` error, when a value is certainly not a
//!   float. Every other form writes and refuses.
//! - `peer.experiment`: the trial list, and the errors `--start` and
//!   `--close` raise before they measure or write.
//! - `web.rotate-token`: confirmation and token rotation under the web lock.
//! - `changes`: the offline check (`changes.check`) hashes
//!   the ladders and company files as Python does, writes the baseline
//!   snapshot on a first run (sealed with the key, which it creates on
//!   first use as Python does) and prints the no-change line. Company
//!   changes are noted. Removed source pages mark stale prep and rebuild
//!   strategy when reports exist. A ladder change is served when the
//!   promotion case cannot be assessed (an unknown saved ladder, or a
//!   target level the ladder lacks): it is logged as needing attention.
//!   It also re-assesses and re-plans a ladder change when the model is off
//!   and the day's plan has no scheduling inputs, in a plaintext or a sealed
//!   home. With an installed plugin it hashes the plugin trees, ladders and
//!   company files, and serves a first run or an unchanged snapshot.
//!   Fetching pages, a change with a plugin, and other promotion replans
//!   stay on Python.
//!
//! Every handler checks the files it reads first, in the vault's typed form
//! (`Canon`), and refuses on any shape Python would read differently or
//! crash on, or on a corporate role for `indie`. The watcher and refresh
//! check (`snapshot_check`) serves an unchanged plugin baseline.
//!
//! Every text line goes through Python's `say`, which redacts it. The
//! module reads the terms first (`Ctx::say_terms`) and redacts each `say`
//! text as Python does. The `--json` text of an `indie` command is printed
//! with `print` and stays as it is; the JSON of `peer experiment` is a
//! `say` text. The two lists (`indie bets`, `peer experiment`) do not show
//! where one `say` text ends, so they use the guarded form.
//!
//! Left in Python, with the reason:
//! - `start`: the whole start-up (watcher, web server, refresh, run page).
//! - `indie.run`, `indie.review`, `peer.status`: git subprocesses (every
//!   form) and run pages.
use super::{Ctx, Said};
use crate::args::{Parsed, Value};
use crate::Outcome;
use careerbrew_setup::plugins::Installed;
use careerbrew_setup::redaction::plugin_resources;
use careerbrew_vault::canon::Canon;
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust25.rs`.
pub const COMMANDS: &[&str] = &[
    "web.rotate-token",
    "indie.goal",
    "indie.income",
    "indie.bets",
    "indie.bet",
    "indie.decide",
    "indie.measure",
    "indie.end",
    "indie.scan",
    "peer.experiment",
    "changes",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-25",
    commands: COMMANDS,
    run,
};

const INDIE_STORY: &str = "US-112";
const PEER_STORY: &str = "US-113";

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // The domain crates panic on a pinned clock they cannot parse; that is a
    // refusal here, and every handler reads its clock before any write.
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| serve(name, args, ctx)))
        .ok()
        .flatten()
}

fn serve(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Read before any write: this refusal must come first.
    let terms = ctx.say_terms()?;
    let out = handle(name, args, ctx, &terms)?;
    let json = args.flag("json");
    let how = match name {
        // The `error:` line of `cmd_indie` and `cmd_peer`.
        _ if out.code == 2 => Said::One,
        // `_indie` prints its JSON with `print`: nothing is redacted.
        _ if json && name.starts_with("indie.") => return Some(out),
        // One `say` per row over stored text, and no write: the guarded form.
        "indie.bets" => Said::Unknown,
        "changes" => return Some(out),
        "peer.experiment" if !json => Said::Unknown,
        // One `say` text: one line, or the JSON text of `peer experiment`.
        _ => Said::One,
    };
    super::said(out, &terms, how)
}

fn handle(name: &str, args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    if name == "web.rotate-token" {
        return rotate_token(args, ctx);
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let files = Files {
        root: ctx.root.clone(),
        vault: &vault,
    };
    match name {
        "peer.experiment" => peer_experiment(args, &files),
        "changes" => changes(args, ctx, &files, terms),
        _ => {
            files.personal()?;
            match name {
                "indie.goal" => indie_goal(args, &files),
                "indie.income" => indie_income(args, &files),
                "indie.bets" => indie_bets(args, &files),
                "indie.bet" => indie_bet(args, &files),
                "indie.decide" => indie_decide(args, &files),
                "indie.measure" => indie_measure(args, &files),
                "indie.end" => indie_end(args),
                "indie.scan" => indie_scan(args, ctx, &files),
                _ => None,
            }
        }
    }
}

fn ok(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

/// `say(f"error: {e} (breaks {STORY})")`, exit 2.
fn indie_error(message: &str) -> Option<Outcome> {
    ok(format!("error: {message} (breaks {INDIE_STORY})\n"), 2)
}

fn peer_error(message: &str) -> Option<Outcome> {
    ok(format!("error: {message} (breaks {PEER_STORY})\n"), 2)
}

// ---------- web ----------

fn rotate_token(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    use careerbrew_web::{server, token};
    use std::fs::OpenOptions;

    if !args.flag("yes") {
        return ok(
            "this signs out every open web app tab and bookmark (they need a new link from `careerbrew open`); rerun with --yes to confirm\n".to_owned(),
            1,
        );
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    if std::env::var("CAREERBREW_NOW")
        .is_ok_and(|now| !now.is_empty() && token::parse_iso(&now).is_none())
    {
        return None;
    }

    let day = vault.root.join("day");
    std::fs::create_dir_all(&day).ok()?;
    let lock = OpenOptions::new()
        .create(true)
        .append(true)
        .open(day.join("web.lock"))
        .ok()?;
    // Let Python wait if another process holds the lock. No token has changed.
    lock.try_lock().ok()?;
    let settings = token::settings(&vault)?;
    let days = match get(&settings, "web_token_max_days") {
        None => token::DEFAULT_TOKEN_DAYS,
        Some(Canon::Int(days)) => i64::try_from(days).ok()?.max(1),
        Some(_) => return None,
    };
    let created = token::local_now(&vault)
        .format("%Y-%m-%dT%H:%M:%S%:z")
        .to_string();
    let record = Canon::Map(vec![
        (
            Canon::Str("token".into()),
            Canon::Str(server::token_urlsafe()),
        ),
        (Canon::Str("created".into()), Canon::Str(created)),
    ]);
    vault
        .store()
        .write_json(&token::web_token_path(&vault.root), &record)
        .ok()?;
    server::emit(
        &vault.root,
        "web.token",
        vec![("status", Canon::Str("request".into()))],
    );
    ok(
        format!("web token rotated: open tabs and bookmarks are signed out; run `careerbrew open` for a signed-in tab (the new token lasts {days} days)\n"),
        0,
    )
}

// ---------- typed value helpers ----------

/// The value of `key` in a map, as Python's dict keeps it (the last one).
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

fn text<'a>(value: &'a Canon, key: &str) -> Option<&'a str> {
    match get(value, key) {
        Some(Canon::Str(text)) => Some(text),
        _ => None,
    }
}

/// A map with text keys and no key twice: the only maps read here.
fn plain_map(value: &Canon) -> bool {
    let Canon::Map(pairs) = value else {
        return false;
    };
    let mut seen = std::collections::BTreeSet::new();
    pairs
        .iter()
        .all(|(k, _)| matches!(k, Canon::Str(k) if seen.insert(k.clone())))
}

/// Python truthiness.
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

/// A Python `float()` of a stored number, for ints and finite floats that
/// convert exactly the same way; None for anything else.
fn number(value: &Canon) -> Option<f64> {
    match value {
        Canon::Float(value) if value.is_finite() => Some(*value),
        Canon::Int(value) => {
            let n: i64 = value.to_string().parse().ok()?;
            (n.unsigned_abs() <= 1 << 53).then_some(n as f64)
        }
        _ => None,
    }
}

/// The parsed `type=float` argument, or None when it was not given.
fn float_arg(args: &Parsed, name: &str) -> Option<Option<f64>> {
    match args.get(name) {
        Value::Missing => Some(None),
        Value::Number(text) => text.parse::<f64>().ok().map(Some),
        _ => None,
    }
}

/// Python `json.dumps` (default separators, `ensure_ascii`, insertion
/// order) for a value read from JSON; None for a form it would write
/// differently (a non-finite float, a map key that is not text).
fn dump(value: &Canon, out: &mut String) -> Option<()> {
    match value {
        Canon::Null => out.push_str("null"),
        Canon::Bool(true) => out.push_str("true"),
        Canon::Bool(false) => out.push_str("false"),
        Canon::Int(value) => out.push_str(&value.to_string()),
        Canon::Float(value) if value.is_finite() => {
            out.push_str(&careerbrew_reports::py_repr(*value));
        }
        Canon::Str(text) => crate::render::py_string(text, out),
        Canon::List(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                dump(item, out)?;
            }
            out.push(']');
        }
        Canon::Map(pairs) if plain_map(value) => {
            out.push('{');
            for (i, (key, item)) in pairs.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                dump(key, out)?;
                out.push_str(": ");
                dump(item, out)?;
            }
            out.push('}');
        }
        _ => return None,
    }
    Some(())
}

fn json_str(text: &str) -> String {
    let mut out = String::new();
    crate::render::py_string(text, &mut out);
    out
}

fn json_list(items: &[String]) -> String {
    let inner: Vec<String> = items.iter().map(|item| json_str(item)).collect();
    format!("[{}]", inner.join(", "))
}

// ---------- the clock ----------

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

/// A zone name the system's database holds, in a form Python's `ZoneInfo`
/// and the domain crate both resolve to the same zone.
fn zone_ok(name: &str, resolved: &str) -> bool {
    let plain = !name.is_empty()
        && !name.starts_with('/')
        && name.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || "_-+".contains(ch))
        });
    plain && resolved == name && Path::new("/usr/share/zoneinfo").join(name).is_file()
}

/// `calendar.now()` reads without an error: a pinned clock in a form both
/// sides read, and a zone setting Python's `ZoneInfo` loads. None refuses.
fn clock_ok(files: &Files) -> Option<()> {
    let zone_read = match std::env::var("CAREERBREW_NOW") {
        Err(std::env::VarError::NotPresent) => true,
        Ok(pin) => !pin_shape(&pin)?,
        Err(_) => return None,
    };
    if zone_read {
        let settings = files.yaml("settings.yaml")?;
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
        match configured {
            Some(name) => {
                if !zone_ok(&name, careerbrew_tutor::local_zone(&files.root).name()) {
                    return None;
                }
            }
            None => {
                let tz = std::env::var("TZ").unwrap_or_default();
                let name = tz.trim_start_matches(':');
                // An empty `TZ` reads `/etc/localtime` on both sides.
                if !name.is_empty() && !zone_ok(name, careerbrew_tutor::system_zone().name()) {
                    return None;
                }
            }
        }
    }
    // A pin the domain crate cannot read panics: `run` makes it a refusal.
    let _ = careerbrew_teacher::now_local(&files.root);
    Some(())
}

/// `calendar.now().date()` as `(year, month)`.
fn this_month(files: &Files) -> Option<(i64, i64)> {
    clock_ok(files)?;
    let day = careerbrew_teacher::today(&files.root).to_string();
    let b = day.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    Some((day[..4].parse().ok()?, day[5..7].parse().ok()?))
}

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Microseconds since the epoch for `YYYY-MM-DDTHH:MM:SS+HH:MM` (the stamp
/// `isoformat(timespec="seconds")` writes for an aware time), else None.
fn stamp_micros(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    let digits = |range: std::ops::Range<usize>| b[range].iter().all(u8::is_ascii_digit);
    let shape = b.len() == 25
        && digits(0..4)
        && b[4] == b'-'
        && digits(5..7)
        && b[7] == b'-'
        && digits(8..10)
        && b[10] == b'T'
        && digits(11..13)
        && b[13] == b':'
        && digits(14..16)
        && b[16] == b':'
        && digits(17..19)
        && matches!(b[19], b'+' | b'-')
        && digits(20..22)
        && b[22] == b':'
        && digits(23..25);
    if !shape {
        return None;
    }
    let n = |range: std::ops::Range<usize>| text[range].parse::<i64>().ok();
    let (year, month, day) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let (hour, minute, second) = (n(11..13)?, n(14..16)?, n(17..19)?);
    let (oh, om) = (n(20..22)?, n(23..25)?);
    let month_days = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let max_day = if month == 2 && leap {
        29
    } else {
        *month_days.get(usize::try_from(month - 1).ok()?)?
    };
    if year < 1
        || !(1..=max_day).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
        || oh > 23
        || om > 59
    {
        return None;
    }
    let offset = (oh * 3600 + om * 60) * if b[19] == b'-' { -1 } else { 1 };
    let secs =
        days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset;
    Some(secs * 1_000_000)
}

// ---------- files ----------

struct Files<'a> {
    root: PathBuf,
    vault: &'a careerbrew_vault::transfer::Context,
}

impl Files<'_> {
    /// A data-root file through the vault; `Null` when it is missing.
    fn yaml(&self, relative: &str) -> Option<Canon> {
        self.vault
            .store()
            .read_yaml(&self.root.join(relative), Canon::Null, false)
            .ok()
    }

    /// `store.read_jsonl`, refused on a line break or space Python's
    /// `splitlines`/`strip` read differently from this reader.
    fn jsonl(&self, relative: &str) -> Option<Vec<Canon>> {
        let text = self
            .vault
            .store()
            .read_text(&self.root.join(relative), None, false)
            .ok()?
            .unwrap_or_default();
        if text.chars().any(|ch| {
            matches!(
                ch,
                '\r' | '\u{b}' | '\u{c}' | '\u{1c}'..='\u{1f}' | '\u{85}' | '\u{2028}' | '\u{2029}'
            )
        }) {
            return None;
        }
        text.split('\n')
            .filter(|line| !line.trim().is_empty())
            .map(|line| careerbrew_vault::json_yaml::json_read(line).ok())
            .collect()
    }

    /// `paths.sub(folder, ...)` makes the folder when Python reads a file
    /// in it; made only once a run is served.
    fn touch(&self, folder: &str) -> Option<()> {
        std::fs::create_dir_all(self.root.join(folder)).ok()
    }

    /// `machine.guard("indie")`: a corporate role (or a machine file Python
    /// could not read the same way) refuses natively.
    fn personal(&self) -> Option<()> {
        let info = self.yaml("machine.yaml")?;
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

    /// `indie.bets()`: the bets by id, in file order, each a text-keyed map.
    fn bets(&self) -> Option<Vec<(String, Canon)>> {
        let data = self.yaml("indie/bets.yaml")?;
        if falsy(&data) {
            return Some(Vec::new());
        }
        if !plain_map(&data) {
            return None;
        }
        let Some(all) = get(&data, "bets") else {
            return Some(Vec::new());
        };
        if !plain_map(all) {
            return None;
        }
        let Canon::Map(pairs) = all else {
            return None;
        };
        pairs
            .iter()
            .map(|(k, v)| match k {
                Canon::Str(k) => Some((k.clone(), v.clone())),
                _ => None,
            })
            .collect()
    }

    fn bet(&self, ident: &str) -> Option<Option<Canon>> {
        Some(
            self.bets()?
                .into_iter()
                .find(|(k, _)| k == ident)
                .map(|(_, v)| v),
        )
    }

    /// `indie.readings()`: every row a text-keyed map with a `bet` key.
    fn readings(&self) -> Option<Vec<Canon>> {
        let rows = self.jsonl("indie/measures.jsonl")?;
        rows.iter()
            .all(|row| plain_map(row) && get(row, "bet").is_some())
            .then_some(rows)
    }
}

// ---------- indie: scan ----------

/// Python's `Path.is_dir` (or `Path.exists`) on this path: Some(false) for
/// the errors Python reads as "no", None for one it may raise on.
fn py_stat(path: &Path, want_dir: bool) -> Option<bool> {
    match std::fs::metadata(path) {
        Ok(meta) => Some(!want_dir || meta.is_dir()),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Some(false)
        }
        Err(_) => None,
    }
}

/// The folders of `dir` whose names do not start with a dot, as
/// `d.iterdir()` filtered on `is_dir()`; None on any read error.
fn sub_dirs(dir: &Path) -> Option<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).ok()? {
        let path = entry.ok()?.path();
        let hidden = path
            .file_name()
            .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."));
        if !hidden && py_stat(&path, true)? {
            out.push(path);
        }
    }
    Some(out)
}

/// `config.get("indie_roots")` split as `indie._roots` does, in printable
/// ASCII only (so `str.strip` and this trim agree); None refuses.
fn indie_roots(files: &Files, home: Option<String>) -> Option<Vec<PathBuf>> {
    let settings = files.yaml("settings.yaml")?;
    let value = if falsy(&settings) {
        None
    } else if plain_map(&settings) {
        get(&settings, "indie_roots")
    } else {
        return None;
    };
    let raw = match value {
        None => "~/apps".to_owned(),
        Some(Canon::Str(text)) => text.clone(),
        Some(_) => return None,
    };
    if !raw.chars().all(|c| (' '..='~').contains(&c)) {
        return None;
    }
    raw.split(',')
        .map(|part| part.trim_matches(' '))
        .filter(|part| !part.is_empty())
        .map(|part| crate::events::expand_user(part, home.clone()).map(PathBuf::from))
        .collect()
}

/// Some(true) when `indie.found_repos` finds no repo, so it runs no `git`;
/// Some(false) when it finds one; None on a read Python might fail on.
fn no_repo_found(roots: &[PathBuf]) -> Option<bool> {
    for root in roots {
        if !py_stat(root, true)? {
            continue;
        }
        let level1 = sub_dirs(root)?;
        let mut all = level1.clone();
        for d in &level1 {
            let noindex = d
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().ends_with(b".noindex"));
            if !py_stat(&d.join(".git"), false)? && !noindex {
                all.extend(sub_dirs(d)?);
            }
        }
        for d in &all {
            if py_stat(&d.join(".git"), true)? {
                // A repo: Python asks `git` for its origin.
                return Some(false);
            }
        }
    }
    Some(true)
}

/// Appends one `events.emit` row whose fields are all ints, keys sorted.
fn emit_counts(ctx: &Ctx, event: &str, fields: &[(&str, usize)]) {
    use std::io::Write;
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let stamp = crate::events::stamp(secs);
    let mut pairs: Vec<(&str, String)> = vec![
        ("event", json_str(event)),
        ("ts", json_str(&stamp)),
        ("v", json_str(crate::events::version())),
    ];
    pairs.extend(fields.iter().map(|(k, n)| (*k, n.to_string())));
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let body: Vec<String> = pairs
        .iter()
        .map(|(k, v)| format!("{}: {v}", json_str(k)))
        .collect();
    let line = format!("{{{}}}\n", body.join(", "));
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

/// `indie scan` when it finds no repo: every bet stays as it is, so it
/// writes nothing but the `indie` folder `paths.sub` makes.
fn indie_scan(args: &Parsed, ctx: &Ctx, files: &Files) -> Option<Outcome> {
    let mut bets = files.bets()?;
    let home = match std::env::var("HOME") {
        Ok(home) => Some(home),
        Err(std::env::VarError::NotPresent) => None,
        Err(_) => return None,
    };
    let roots = indie_roots(files, home)?;
    if !no_repo_found(&roots)? {
        return None;
    }
    let mut missing = Vec::new();
    for (ident, b) in &bets {
        if !plain_map(b) {
            return None;
        }
        let path = text(b, "path")?;
        if path.contains('\0') {
            return None;
        }
        // `Path("")` is the current folder.
        let path = if path.is_empty() { "." } else { path };
        if !py_stat(Path::new(path), true)? {
            missing.push(ident.clone());
        }
    }
    missing.sort();
    bets.sort_by(|a, b| a.0.cmp(&b.0));
    let ids: Vec<String> = bets.into_iter().map(|(k, _)| k).collect();
    files.touch("indie")?;
    emit_counts(
        ctx,
        "indie.scan",
        &[("found", 0), ("added", 0), ("missing", missing.len())],
    );
    if args.flag("json") {
        return ok(
            format!(
                "{{\"added\": [], \"missing\": {}, \"bets\": {}}}\n",
                json_list(&missing),
                json_list(&ids)
            ),
            0,
        );
    }
    ok(
        format!(
            "bets: {} (0 new, {} with no folder)\n",
            ids.len(),
            missing.len()
        ),
        0,
    )
}

// ---------- indie: bets ----------

fn no_bet(ident: &str) -> String {
    format!("no bet {ident} (careerbrew indie bets; careerbrew indie scan finds new repos)")
}

/// `indie.ready(b)`: what a bet lacks before it may be activated. The
/// measure command comes first: no bet without a stable way to read it.
fn ready(b: &Canon) -> Vec<String> {
    let mut out = Vec::new();
    for key in ["kind", "hypothesis", "metric"] {
        if get(b, key).is_none_or(falsy) {
            out.push(key.to_owned());
        }
    }
    for key in ["success", "pivot"] {
        if matches!(get(b, key), None | Some(Canon::Null)) {
            out.push(key.to_owned());
        }
    }
    if get(b, "measure").is_none_or(falsy) {
        out.push("measure".to_owned());
    }
    out
}

fn bet_is(row: &Canon, ident: &str) -> bool {
    matches!(get(row, "bet"), Some(Canon::Str(bet)) if bet == ident)
}

/// `indie.readings(ident)`: the bet's rows with their position among all
/// of them. A removed reading keeps its place and is not returned.
fn live<'a>(ident: &'a str, rows: &'a [Canon]) -> impl Iterator<Item = (usize, &'a Canon)> {
    rows.iter()
        .filter(move |r| bet_is(r, ident))
        .enumerate()
        .filter(|(_, r)| get(r, "removed").is_none_or(falsy))
        .map(|(index, r)| (index + 1, r))
}

/// `indie.held`: two PIVOT readings in a row since the last decision.
fn held(ident: &str, b: &Canon, rows: &[Canon]) -> Option<bool> {
    let skip = match get(b, "decided_readings") {
        None => 0,
        Some(value) if falsy(value) && !matches!(value, Canon::Str(_)) => 0,
        Some(Canon::Int(n)) => usize::try_from(i64::try_from(n.clone()).ok()?).ok()?,
        Some(_) => return None,
    };
    let mine: Vec<&Canon> = live(ident, rows)
        .filter(|(position, _)| *position > skip)
        .map(|(_, row)| row)
        .collect();
    Some(
        mine.len() >= 2
            && mine[mine.len() - 2..]
                .iter()
                .all(|r| text(r, "status") == Some("PIVOT")),
    )
}

/// The non-baseline readings of a bet dated before its first reading date (issue #353).
fn early_readings(ident: &str, b: &Canon, rows: &[Canon]) -> Option<usize> {
    let first = match get(b, "first_reading") {
        None => "",
        Some(Canon::Str(day)) => day.as_str(),
        Some(_) => return None,
    };
    let mut count = 0;
    for (_, row) in live(ident, rows) {
        if get(row, "baseline").is_some_and(|value| !falsy(value)) {
            continue;
        }
        let day: String = text(row, "at")?.chars().take(10).collect();
        if day.as_str() < first {
            count += 1;
        }
    }
    Some(count)
}

struct BetRow {
    bet: String,
    state: String,
    kind: String,
    lacks: Vec<String>,
    held: bool,
    early: usize,
    status: String,
    last_read_day: Option<String>,
}

fn indie_bets(args: &Parsed, files: &Files) -> Option<Outcome> {
    let rows = files.readings()?;
    let mut bets = files.bets()?;
    bets.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = Vec::new();
    for (ident, b) in &bets {
        if !plain_map(b) {
            return None;
        }
        let state = text(b, "state")?.to_owned();
        let kind = match get(b, "kind") {
            None => String::new(),
            Some(Canon::Str(kind)) => kind.clone(),
            Some(_) => return None,
        };
        let mut status = "no-data".to_owned();
        let mut last_read_day = None;
        for (_, row) in live(ident, &rows) {
            last_read_day = text(row, "at")
                .and_then(|at| at.get(..10))
                .filter(|day| {
                    day.bytes().enumerate().all(|(i, b)| match i {
                        4 | 7 => b == b'-',
                        _ => b.is_ascii_digit(),
                    })
                })
                .map(str::to_owned);
            status = text(row, "status")?.to_owned();
        }
        out.push(BetRow {
            bet: ident.clone(),
            state,
            kind,
            lacks: ready(b),
            held: held(ident, b, &rows)?,
            early: early_readings(ident, b, &rows)?,
            status,
            last_read_day,
        });
    }
    files.touch("indie")?;
    if args.flag("json") {
        let items: Vec<String> = out
            .iter()
            .map(|r| {
                format!(
                    "{{\"bet\": {}, \"state\": {}, \"kind\": {}, \"lacks\": {}, \"held\": {}, \"early_readings\": {}, \"metric_status\": {}, \"last_read_day\": {}}}",
                    json_str(&r.bet),
                    json_str(&r.state),
                    json_str(&r.kind),
                    json_list(&r.lacks),
                    r.held,
                    r.early,
                    json_str(&r.status),
                    r.last_read_day
                        .as_deref()
                        .map(json_str)
                        .unwrap_or_else(|| "null".into())
                )
            })
            .collect();
        return ok(format!("{{\"bets\": [{}]}}\n", items.join(", ")), 0);
    }
    let mut stdout = String::new();
    for r in &out {
        let kind = if r.kind.is_empty() { "-" } else { &r.kind };
        stdout.push_str(&format!(
            "  {:<24} {:<9} {:<10} {:<8}",
            r.bet, r.state, kind, r.status
        ));
        if r.held {
            stdout.push_str(" HELD");
        }
        if !r.lacks.is_empty() {
            stdout.push_str(&format!("  lacks: {}", r.lacks.join(", ")));
        }
        stdout.push('\n');
    }
    stdout.push_str(&format!(
        "bets: {}, {} active, {} waiting for a hypothesis\n",
        out.len(),
        out.iter().filter(|r| r.state == "active").count(),
        out.iter().filter(|r| r.state == "proposed").count()
    ));
    ok(stdout, 0)
}

/// `indie bet <id>`: served only for an unknown id (with or without
/// fields, `set_bet` looks the bet up first) and for a change of a stored
/// measure command or line with no `--yes` (issue #1230).
fn indie_bet(args: &Parsed, files: &Files) -> Option<Outcome> {
    let ident = args.text("id")?;
    let Some(b) = files.bet(ident)? else {
        files.touch("indie")?;
        return indie_error(&no_bet(ident));
    };
    if args.flag("yes") || !plain_map(&b) {
        return None;
    }
    let changed = owner_changes(args, &b)?;
    if changed.is_empty() {
        return None;
    }
    files.touch("indie")?;
    indie_error(&format!(
        "changing {} of bet {ident} is the owner's call: add --yes after the owner says so",
        changed.join(", ")
    ))
}

/// `indie.owner_changes`; None for a stored value or an argument that
/// Python could compare differently.
fn owner_changes(args: &Parsed, bet: &Canon) -> Option<Vec<&'static str>> {
    let mut changed = Vec::new();
    let stored = get(bet, "measure").filter(|value| !falsy(value));
    if let (Some(stored), Some(new)) = (stored, args.text("measure")) {
        let Canon::Str(stored) = stored else {
            return None;
        };
        // Python also splits at these four control characters.
        if new.contains(|c| ('\u{1c}'..='\u{1f}').contains(&c)) {
            return None;
        }
        if new.split_whitespace().collect::<Vec<_>>().join(" ") != *stored {
            changed.push("--measure");
        }
    }
    for (key, flag) in [("success", "--success"), ("pivot", "--pivot")] {
        let stored = get(bet, key).filter(|value| !matches!(value, Canon::Null));
        if let (Some(stored), Some(new)) = (stored, float_arg(args, key)?) {
            if number(stored)? != new {
                changed.push(flag);
            }
        }
    }
    Some(changed)
}

fn indie_decide(args: &Parsed, files: &Files) -> Option<Outcome> {
    let ident = args.text("id")?;
    let decision = args.text("decision")?;
    if !args.flag("yes") {
        return indie_error(&format!("a decision on a bet is the owner's: add --yes after the owner says so (careerbrew indie decide {ident} {decision} --yes)"));
    }
    let active = matches!(decision, "activate" | "persevere");
    if !active && !matches!(decision, "pause" | "pivot" | "kill") {
        return None;
    }
    let Some(b) = files.bet(ident)? else {
        files.touch("indie")?;
        return indie_error(&no_bet(ident));
    };
    if !plain_map(&b) {
        return None;
    }
    let lack = ready(&b);
    if active && !lack.is_empty() {
        files.touch("indie")?;
        return indie_error(&format!("bet {ident} cannot be active yet: it lacks {} (careerbrew indie bet {ident} --kind ... --hypothesis ... --metric ... --success N --pivot N --measure '<command>')", lack.join(", ")));
    }
    None
}

fn indie_measure(args: &Parsed, files: &Files) -> Option<Outcome> {
    let ident = args.text("id")?;
    if args.flag("remove_last") {
        return indie_remove_last(args, files, ident);
    }
    let value = float_arg(args, "value")?;
    if value.is_some() && !args.flag("yes") {
        return indie_error("pass --yes with --value after the owner confirms");
    }
    let Some(b) = files.bet(ident)? else {
        files.touch("indie")?;
        return indie_error(&no_bet(ident));
    };
    if value.is_none() && plain_map(&b) && get(&b, "measure").is_none_or(falsy) {
        files.touch("indie")?;
        return indie_error(&format!("bet {ident} has no measure command: pass --value with --yes, or set one with careerbrew indie bet {ident} --measure '<command>'"));
    }
    None
}

fn indie_remove_last(args: &Parsed, files: &Files, ident: &str) -> Option<Outcome> {
    if !args.flag("yes") {
        return indie_error("add --yes to remove the latest reading");
    }
    if files
        .bet(ident)?
        .is_none_or(|bet| matches!(bet, Canon::Null))
    {
        files.touch("indie")?;
        return indie_error(&no_bet(ident));
    }
    let path = files.root.join("indie/measures.jsonl");
    let store = files.vault.store();
    careerbrew_vault::lock::with_lock(&path, || {
        let mut rows = store.read_jsonl(&path, false).ok()?;
        for row in rows.iter_mut().rev() {
            if !matches!(row, Canon::Map(_)) {
                return None;
            }
            if text(row, "bet") == Some(ident) && get(row, "removed").is_none_or(falsy) {
                // Keep the position used by past decisions. Erase the reading.
                *row = Canon::Map(vec![
                    (Canon::Str("bet".into()), Canon::Str(ident.into())),
                    (Canon::Str("removed".into()), Canon::Bool(true)),
                ]);
                store.write_jsonl(&path, &rows).ok()?;
                return if args.flag("json") {
                    ok(
                        format!("{{\"bet\": {}, \"removed\": true}}\n", json_str(ident)),
                        0,
                    )
                } else {
                    ok(format!("bet {ident}: removed latest reading\n"), 0)
                };
            }
        }
        indie_error(&format!("bet {ident} has no reading to remove"))
    })
    .ok()?
}

/// True when Python's `float(text)` certainly raises: an empty value, or
/// letters and digits only with no digit, that do not spell nan or inf.
fn not_a_float(text: &str) -> bool {
    if text.is_empty() {
        return true;
    }
    if !text.chars().all(|ch| ch.is_ascii_alphanumeric())
        || text.chars().any(|ch| ch.is_ascii_digit())
    {
        return false;
    }
    !matches!(
        text.to_ascii_lowercase().as_str(),
        "nan" | "inf" | "infinity"
    )
}

fn indie_end(args: &Parsed) -> Option<Outcome> {
    let bad = args.list("hours").iter().any(|item| {
        let value = item.split_once('=').map_or("", |(_, value)| value);
        not_a_float(value)
    });
    if bad {
        return indie_error("--hours looks like <bet>=<hours>, for example sidequest=1.5");
    }
    None
}

// ---------- indie: goal and income ----------

struct Progress {
    set: bool,
    by: Canon,
    month: String,
    percent: Option<f64>,
    previous: Option<f64>,
    months: usize,
}

/// `round(value, 1)`, or None at an exact tie (`n.25`, `n.75`), where a
/// half-even rule could round differently.
fn round1(value: f64) -> Option<f64> {
    let out = careerbrew_reports::py_round(value, 1);
    out.is_finite().then_some(out)
}

/// `indie.progress()`, or as it reads after a save: with the new goal, or
/// with one more income row. It runs before the write, so a refusal writes
/// nothing.
fn progress_with(files: &Files, saved: Option<&Canon>, added: Option<&Canon>) -> Option<Progress> {
    let goal = match saved {
        Some(goal) => goal.clone(),
        None => files.yaml("indie/goal.yaml")?,
    };
    let goal = if falsy(&goal) {
        Canon::Map(Vec::new())
    } else if plain_map(&goal) {
        goal
    } else {
        return None;
    };
    let target = match get(&goal, "monthly") {
        None => 0.0,
        Some(Canon::Bool(_)) => return None,
        Some(value) if falsy(value) => 0.0,
        Some(value) => number(value)?,
    };
    let by = match get(&goal, "by") {
        None => Canon::Str(String::new()),
        Some(value @ (Canon::Str(_) | Canon::Null)) => value.clone(),
        Some(_) => return None,
    };
    let (year, month) = this_month(files)?;
    let back = |(y, m): (i64, i64)| if m == 1 { (y - 1, 12) } else { (y, m - 1) };
    let last = back((year, month));
    let prev = back(last);
    let label = |(y, m): (i64, i64)| format!("{y:04}-{m:02}");
    if !(1..=9999).contains(&prev.0) {
        return None;
    }
    let mut by_month: Vec<(String, f64)> = Vec::new();
    let mut rows = files.jsonl("indie/income.jsonl")?;
    rows.extend(added.cloned());
    for row in rows {
        if !plain_map(&row) {
            return None;
        }
        let month = text(&row, "month")?.to_owned();
        let amount = number(get(&row, "amount")?)?;
        match by_month.iter_mut().find(|(m, _)| *m == month) {
            Some((_, sum)) => *sum += amount,
            None => by_month.push((month, 0.0 + amount)),
        }
    }
    let pct = |month: &str| -> Option<Option<f64>> {
        if target == 0.0 {
            return Some(None);
        }
        match by_month.iter().find(|(m, _)| m == month) {
            None => Some(None),
            Some((_, sum)) => round1(100.0 * sum / target).map(Some),
        }
    };
    Some(Progress {
        set: target != 0.0,
        by,
        percent: pct(&label(last))?,
        previous: pct(&label(prev))?,
        month: label(last),
        months: by_month.len(),
    })
}

fn opt_float(value: Option<f64>) -> String {
    value.map_or("null".to_owned(), careerbrew_reports::py_repr)
}

fn progress_json(p: &Progress) -> Option<String> {
    let mut by = String::new();
    dump(&p.by, &mut by)?;
    Some(format!(
        "{{\"set\": {}, \"by\": {by}, \"month\": {}, \"percent\": {}, \"previous_percent\": {}, \"months_recorded\": {}}}\n",
        p.set,
        json_str(&p.month),
        opt_float(p.percent),
        opt_float(p.previous),
        p.months
    ))
}

fn indie_goal(args: &Parsed, files: &Files) -> Option<Outcome> {
    let mut saved = None;
    if let Some(monthly) = float_arg(args, "monthly")? {
        if !args.flag("yes") {
            return indie_error("pass --yes with --monthly after the owner confirms");
        }
        if !monthly.is_finite() || monthly <= 0.0 {
            return indie_error("the monthly income target is a number above 0");
        }
        let by = args.text("by").unwrap_or("");
        if !by.is_empty() && !py_date(by) {
            files.touch("indie")?;
            return indie_error("--by is a date like 2027-12-31");
        }
        clock_ok(files)?;
        saved = Some(record(vec![
            ("monthly", Canon::Float(monthly)),
            ("by", Canon::Str(by.into())),
            ("set_at", Canon::Str(stamp_now(files))),
        ]));
    }
    let p = progress_with(files, saved.as_ref(), None)?;
    let json = if args.flag("json") {
        Some(progress_json(&p)?)
    } else {
        None
    };
    files.touch("indie")?;
    if let Some(goal) = saved {
        let store = files.vault.store();
        store.prepare_write_key().ok()?;
        store
            .write_yaml(&files.root.join("indie/goal.yaml"), &goal)
            .ok()?;
    }
    if let Some(json) = json {
        return ok(json, 0);
    }
    if !p.set {
        return ok("goal: not set. You type it (it stays encrypted, and is never printed): careerbrew indie goal --yes --monthly <amount> --by YYYY-MM-DD\n".to_owned(), 0);
    }
    let got = match p.percent {
        None => "no income recorded".to_owned(),
        Some(value) => format!("{}% of the target", careerbrew_reports::py_repr(value)),
    };
    let by = match &p.by {
        Canon::Str(by) if !by.is_empty() => format!(" for {by}"),
        _ => String::new(),
    };
    ok(
        format!(
            "goal: set{by}; {}: {got} ({} month(s) recorded)\n",
            p.month, p.months
        ),
        0,
    )
}

/// A stored record with its keys in the order Python writes them.
fn record(fields: Vec<(&str, Canon)>) -> Canon {
    Canon::Map(
        fields
            .into_iter()
            .map(|(key, value)| (Canon::Str(key.into()), value))
            .collect(),
    )
}

/// `calendar.now().isoformat(timespec="seconds")`; call `clock_ok` first.
fn stamp_now(files: &Files) -> String {
    careerbrew_teacher::now_local(&files.root).to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

/// Whether `date.fromisoformat(text)` reads the text: `2027-12-31`,
/// `20271231`, and the week forms `2027-W52` and `2027-W52-5`.
fn py_date(text: &str) -> bool {
    let shape: String = text
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    let number = |from: usize, to: usize| text[from..to].parse::<u32>().unwrap_or(0);
    let week = |w: usize, day: Option<usize>| {
        let day = day.map_or(1, |at| number(at, at + 1));
        let day = match day {
            1 => chrono::Weekday::Mon,
            2 => chrono::Weekday::Tue,
            3 => chrono::Weekday::Wed,
            4 => chrono::Weekday::Thu,
            5 => chrono::Weekday::Fri,
            6 => chrono::Weekday::Sat,
            7 => chrono::Weekday::Sun,
            _ => return false,
        };
        number(0, 4) > 0
            && chrono::NaiveDate::from_isoywd_opt(number(0, 4) as i32, number(w, w + 2), day)
                .is_some()
    };
    let calendar = |month: usize, day: usize| {
        number(0, 4) > 0
            && chrono::NaiveDate::from_ymd_opt(
                number(0, 4) as i32,
                number(month, month + 2),
                number(day, day + 2),
            )
            .is_some()
    };
    match shape.as_str() {
        "0000-00-00" => calendar(5, 8),
        "00000000" => calendar(4, 6),
        "0000-W00" => week(6, None),
        "0000-W00-0" => week(6, Some(9)),
        "0000W00" => week(5, None),
        "0000W000" => week(5, Some(7)),
        _ => false,
    }
}

/// `re.fullmatch(r"\d{4}-(0[1-9]|1[0-2])", month)` for ASCII text; None
/// for text with other digits, which `\d` could also read.
fn month_ok(month: &str) -> Option<bool> {
    if month
        .chars()
        .any(|ch| ch.is_numeric() && !ch.is_ascii_digit())
    {
        return None;
    }
    let b = month.as_bytes();
    Some(
        b.len() == 7
            && b[..4].iter().all(u8::is_ascii_digit)
            && b[4] == b'-'
            && matches!((b[5], b[6]), (b'0', b'1'..=b'9') | (b'1', b'0'..=b'2')),
    )
}

fn indie_income(args: &Parsed, files: &Files) -> Option<Outcome> {
    let mut added = None;
    if let Some(amount) = float_arg(args, "amount")? {
        if !args.flag("yes") {
            return indie_error("pass --yes with --amount after the owner confirms");
        }
        let month = args.text("month").unwrap_or("");
        if month.is_empty() {
            return indie_error("pass --month YYYY-MM with --amount");
        }
        if !month_ok(month)? {
            return indie_error("the month looks like 2026-11");
        }
        if !amount.is_finite() || amount < 0.0 {
            return indie_error("the amount is a number, 0 or more");
        }
        let bet = args.text("bet").unwrap_or("");
        if !bet.is_empty() && files.bet(bet)?.is_none() {
            files.touch("indie")?;
            return indie_error(&format!("no bet {bet} (careerbrew indie bets)"));
        }
        clock_ok(files)?;
        added = Some(record(vec![
            ("month", Canon::Str(month.into())),
            ("amount", Canon::Float(amount)),
            ("bet", Canon::Str(bet.into())),
            ("at", Canon::Str(stamp_now(files))),
        ]));
    }
    let p = progress_with(files, None, added.as_ref())?;
    let json = if args.flag("json") {
        Some(progress_json(&p)?)
    } else {
        None
    };
    files.touch("indie")?;
    if let Some(row) = added {
        let store = files.vault.store();
        store.prepare_write_key().ok()?;
        store
            .append_jsonl(&files.root.join("indie/income.jsonl"), &[row])
            .ok()?;
    }
    if let Some(json) = json {
        return ok(json, 0);
    }
    let got = match p.percent {
        None => "no record".to_owned(),
        Some(value) => format!("{}% of the target", careerbrew_reports::py_repr(value)),
    };
    ok(
        format!(
            "income: {} month(s) recorded; {}: {got}\n",
            p.months, p.month
        ),
        0,
    )
}

// ---------- peer ----------

const SIDES: &[(&str, &[&str])] = &[
    (
        "indie",
        &["hours_per_outcome", "asks_per_outcome", "outcomes_per_week"],
    ),
    (
        "work",
        &["step_fail_rate", "step_blocked_rate", "step_minutes"],
    ),
];

fn peer_of(side: &str) -> &'static str {
    if side == "indie" {
        "work"
    } else {
        "indie"
    }
}

/// `peers.experiments()`: every row a text-keyed map with text `id`,
/// `side`, `metric`, `verdict` and `change`, and a `closed` key.
fn experiments(files: &Files) -> Option<Vec<Canon>> {
    let rows = files.jsonl("peer/experiments.jsonl")?;
    rows.iter()
        .all(|row| {
            plain_map(row)
                && ["id", "side", "metric", "verdict", "change"]
                    .iter()
                    .all(|key| text(row, key).is_some())
                && get(row, "closed").is_some()
        })
        .then_some(rows)
}

fn open_experiment<'a>(rows: &'a [Canon], side: &str) -> Option<&'a Canon> {
    rows.iter()
        .find(|row| text(row, "side") == Some(side) && get(row, "closed").is_none_or(falsy))
}

/// `--lesson`: Some(true) when it names a lesson of `peer`, Some(false)
/// when it certainly does not, None when the regex could read it either
/// way (any character but ASCII letters, digits and `-`).
fn lesson_ok(lesson: &str, peer: &str) -> Option<bool> {
    if !lesson
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
    {
        return None;
    }
    let Some(rest) = lesson.strip_prefix("L-") else {
        return Some(false);
    };
    let Some((side, number)) = rest.split_once('-') else {
        return Some(false);
    };
    let digits = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    Some(digits && matches!(side, "indie" | "work") && side == peer)
}

fn peer_experiment(args: &Parsed, files: &Files) -> Option<Outcome> {
    let side = args.text("side");
    if let Some(change) = args.text("start").filter(|start| !start.is_empty()) {
        let (Some(side), Some(metric)) = (side, args.text("metric").filter(|m| !m.is_empty()))
        else {
            return peer_error("--start needs --side and --metric");
        };
        let metrics = SIDES.iter().find(|(name, _)| *name == side)?.1;
        if change.chars().any(|ch| ('\u{1c}'..='\u{1f}').contains(&ch)) {
            return None;
        }
        let change = change.split_whitespace().collect::<Vec<_>>().join(" ");
        if !(8..=300).contains(&change.chars().count()) {
            return peer_error("describe the change in one line of 8 to 300 characters");
        }
        let peer = peer_of(side);
        let lesson = args.text("lesson").unwrap_or("");
        if !lesson.is_empty() && !lesson_ok(lesson, peer)? {
            return peer_error(&format!("--lesson names a lesson of {peer}, like L-{peer}-1 (careerbrew peer status --for {side})"));
        }
        let rows = experiments(files)?;
        if let Some(cur) = open_experiment(&rows, side) {
            files.touch("peer")?;
            return peer_error(&format!("{side} already trials {}: one change at a time, or the number cannot say which change moved it (careerbrew peer experiment --side {side} --close)", text(cur, "id")?));
        }
        if !metrics.contains(&metric) {
            files.touch("peer")?;
            return peer_error(&format!("{side} metrics: {}", metrics.join(", ")));
        }
        // A known metric measures and appends the trial: Python does it.
        return None;
    }
    if args.flag("close") {
        let Some(side) = side else {
            return peer_error("--close needs --side");
        };
        let rows = experiments(files)?;
        let Some(cur) = open_experiment(&rows, side) else {
            files.touch("peer")?;
            return peer_error(&format!(
                "{side} has no open trial (careerbrew peer experiment --side {side} --start ...)"
            ));
        };
        let started = stamp_micros(text(cur, "started")?)?;
        clock_ok(files)?;
        let now = careerbrew_teacher::now_local(&files.root);
        let now_us = now.timestamp() * 1_000_000 + i64::from(now.timestamp_subsec_micros());
        let ran = (now_us - started).div_euclid(86_400_000_000);
        if ran < 3 {
            files.touch("peer")?;
            return peer_error(&format!(
                "{} ran {ran} day(s): a trial needs at least 3 before its number means anything",
                text(cur, "id")?
            ));
        }
        // A trial that ran long enough is measured and closed: Python does it.
        return None;
    }
    let rows: Vec<Canon> = experiments(files)?
        .into_iter()
        .filter(|row| side.is_none_or(|side| text(row, "side") == Some(side)))
        .collect();
    files.touch("peer")?;
    if args.flag("json") {
        let mut out = String::from("{\"experiments\": ");
        dump(&Canon::List(rows), &mut out)?;
        out.push_str("}\n");
        return ok(out, 0);
    }
    let mut stdout = String::new();
    for row in &rows {
        let verdict = text(row, "verdict")?;
        stdout.push_str(&format!(
            "  {:<12} {:<20} {:<8} {}\n",
            text(row, "id")?,
            text(row, "metric")?,
            if verdict.is_empty() { "open" } else { verdict },
            text(row, "change")?
        ));
    }
    stdout.push_str(&format!(
        "trials: {}, {} open, {} kept\n",
        rows.len(),
        rows.iter()
            .filter(|row| get(row, "closed").is_none_or(falsy))
            .count(),
        rows.iter()
            .filter(|row| text(row, "verdict") == Some("KEEP"))
            .count()
    ));
    ok(stdout, 0)
}

// ---------- changes (changes.py) ----------

/// `paths.REPO_ROOT / "knowledge"` of the checkout this binary was built from.
fn knowledge() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../knowledge")
}

/// `paths.extra_knowledge()`.
fn extra_knowledge() -> bool {
    std::env::var("CAREERBREW_EXTRA_KNOWLEDGE").map_or(true, |value| value != "0")
}

/// The regular files of `dir` (`*` or `*.yaml`), in `Path` order; None on
/// a name Python's `glob` or `Path.stem` could read differently.
fn listed(dir: &Path, yaml_only: bool) -> Option<Vec<PathBuf>> {
    match std::fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        _ => return None,
    }
    let mut names: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(dir).ok()? {
        let name = entry.ok()?.file_name().into_string().ok()?;
        if yaml_only && !name.ends_with(".yaml") {
            continue;
        }
        if name.starts_with('.') {
            return None;
        }
        match std::fs::metadata(dir.join(&name)) {
            Ok(meta) if meta.is_file() => names.push(name),
            // `glob("*")` then `is_file()` skips a folder; a `*.yaml` folder
            // or a broken link is read by Python and fails.
            Ok(meta) if meta.is_dir() && !yaml_only => {}
            _ => return None,
        }
    }
    names.sort();
    Some(names.into_iter().map(|name| dir.join(name)).collect())
}

/// `store.read_yaml(path, {})` as Canon (a missing or empty file is `{}`).
fn read_yaml_or_empty(files: &Files, path: &Path) -> Option<Canon> {
    files
        .vault
        .store()
        .read_yaml(path, Canon::Map(Vec::new()), false)
        .ok()
}

/// The keys of a text-keyed map hold `key` (Python's `key in d`).
fn has(value: &Canon, key: &str) -> bool {
    get(value, key).is_some()
}

/// `promo.validate_ladder(data)` passes; None for a ladder Python refuses
/// or reads in a way not checked here.
fn ladder_ok(data: &Canon) -> Option<()> {
    if !plain_map(data) {
        return None;
    }
    for key in ["id", "levels", "competencies"] {
        if falsy(get(data, key)?) {
            return None;
        }
    }
    let Some(Canon::List(levels)) = get(data, "levels") else {
        return None;
    };
    let Some(Canon::List(comps)) = get(data, "competencies") else {
        return None;
    };
    for c in comps {
        if !plain_map(c) {
            return None;
        }
        for key in ["id", "name", "weight", "signals", "expect"] {
            if !has(c, key) {
                return None;
            }
        }
        let expect = get(c, "expect")?;
        if !plain_map(expect) {
            return None;
        }
        for level in levels {
            let Canon::Str(level) = level else {
                return None;
            };
            if !has(expect, level) {
                return None;
            }
        }
        for key in ["descriptions", "examples"] {
            if let Some(value) = get(c, key) {
                if !matches!(value, Canon::Map(_)) {
                    return None;
                }
            }
        }
    }
    Some(())
}

/// `changes._h(obj)`.
fn input_hash(value: &Canon) -> Option<String> {
    let typed = careerbrew_purevec::hash::typed(&value.to_json()).ok()?;
    careerbrew_purevec::hash::input_hash(&typed).ok()
}

/// Sets `key` in an ordered id map as a dict assignment does.
fn assign(out: &mut Vec<(String, String)>, key: String, value: String) {
    match out.iter_mut().find(|(have, _)| *have == key) {
        Some(slot) => slot.1 = value,
        None => out.push((key, value)),
    }
}

/// `promo.ladders()` with no plugin, as `changes` reads it: the hash of
/// each ladder and the record `promo.assess` reads.
#[derive(Default)]
struct Ladders {
    hashes: Vec<(String, String)>,
    records: std::collections::BTreeMap<String, Ladder>,
}

struct Ladder {
    levels: Vec<String>,
    data: Canon,
    origin: String,
}

/// `{lid: _h(lad without origin)}` over `promo.ladders()` with no plugin:
/// the base ladders, then the user's.
fn ladder_hashes(files: &Files, plugins: &[Installed]) -> Option<Ladders> {
    let base = listed(&knowledge().join("ladders"), false)?;
    let user = listed(&files.root.join("ladders"), true)?;
    let plugged = plugin_resources(plugins, "ladders")?;
    let found = base
        .into_iter()
        .map(|path| ("base".to_owned(), path))
        .chain(plugged)
        .chain(user.into_iter().map(|path| ("user".to_owned(), path)));
    let mut out = Ladders::default();
    for (origin, path) in found {
        let data = read_yaml_or_empty(files, &path)?;
        ladder_ok(&data)?;
        let Some(Canon::Str(id)) = get(&data, "id") else {
            return None;
        };
        let Canon::Map(pairs) = &data else {
            return None;
        };
        let kept: Vec<(Canon, Canon)> = pairs
            .iter()
            .filter(|(k, _)| !matches!(k, Canon::Str(k) if k == "origin"))
            .cloned()
            .collect();
        assign(&mut out.hashes, id.clone(), input_hash(&Canon::Map(kept))?);
        let Some(Canon::List(levels)) = get(&data, "levels") else {
            return None;
        };
        let levels = levels
            .iter()
            .map(|level| match level {
                Canon::Str(level) => Some(level.clone()),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        out.records.insert(
            id.clone(),
            Ladder {
                levels,
                data,
                origin,
            },
        );
    }
    Some(out)
}

struct PromotionReplan {
    assessment: careerbrew_career::promo::Assessment,
    path: PathBuf,
    plan: String,
}

struct LadderPivot {
    action: String,
    replan: Option<PromotionReplan>,
}

/// Resolve the ladder error or prepare both promotion writes before saving
/// the new snapshot. None hands the whole invocation to Python.
fn ladder_pivot(ctx: &Ctx, files: &Files, ladders: &Ladders) -> Option<LadderPivot> {
    // `config.workflow_settings()`: `read_yaml(settings, {}) or {}`. No
    // plugin is installed here, so no team layer adds a value.
    let settings = files.yaml("settings.yaml")?;
    let settings = if falsy(&settings) {
        Canon::Map(Vec::new())
    } else {
        settings
    };
    if !plain_map(&settings) {
        return None;
    }
    // `team_settings.layers` raises on a saved team that is not text.
    if !matches!(
        get(&settings, "selected_team"),
        None | Some(Canon::Null | Canon::Str(_))
    ) {
        return None;
    }
    let pick = |key: &str, default: &'static str| match get(&settings, key) {
        None => Some(default),
        Some(Canon::Str(text)) => Some(text.as_str()),
        Some(_) => None,
    };
    let ladder = pick("ladder", "generic-swe")?;
    let level = pick("target_level", "senior")?;
    // Python prints these with `str` and `repr`: keep to text both write
    // the same way.
    let printable = |text: &str| text.chars().all(|c| (' '..='~').contains(&c));
    let ids: Vec<String> = ladders.records.keys().cloned().collect();
    if !printable(ladder) || !printable(level) || !ids.iter().all(|id| printable(id)) {
        return None;
    }
    let error = match ladders.records.get(ladder) {
        None => format!(
            "unknown ladder {ladder}; have {}",
            careerbrew_career::py::list_repr(&ids)
        ),
        Some(record) if record.levels.iter().any(|have| have == level) => {
            return prepare_replan(ctx, files, ladder, level, record);
        }
        Some(record) if record.levels.iter().all(|have| printable(have)) => {
            format!(
                "level {level} not in {}",
                careerbrew_career::py::list_repr(&record.levels)
            )
        }
        Some(_) => return None,
    };
    Some(LadderPivot {
        action: format!("ladder needs attention: {error}"),
        replan: None,
    })
}

fn strings_only(value: &Canon) -> bool {
    matches!(value, Canon::List(items) if items.iter().all(|item| matches!(item, Canon::Str(_))))
}

/// The document and assessor accept these ladder fields with Python's types.
fn document_ladder(record: &Ladder, level: &str) -> Option<serde_json::Value> {
    use careerbrew_setup::value::from_canon;
    if let Some(months) = get(&record.data, "window_months") {
        if !matches!(months, Canon::Int(n) if (0..=1200).contains(&n.to_string().parse::<i32>().ok()?))
        {
            return None;
        }
    }
    let Canon::List(comps) = get(&record.data, "competencies")? else {
        return None;
    };
    let number = |value: &Canon| from_canon(value).as_f64().filter(|n| n.is_finite());
    for comp in comps {
        text(comp, "id")?;
        text(comp, "name")?;
        number(get(comp, "weight")?)?;
        number(get(get(comp, "expect")?, level)?)?;
        if let Some(effort) = get(comp, "effort") {
            if number(effort)? <= 0.0 {
                return None;
            }
        }
        if has(comp, "how_to_close") {
            text(comp, "how_to_close")?;
        }
        let signals = get(comp, "signals")?;
        if !plain_map(signals)
            || ["tags", "keywords"]
                .iter()
                .filter_map(|key| get(signals, key))
                .any(|v| !strings_only(v))
        {
            return None;
        }
        if let Some(descriptions) = get(comp, "descriptions") {
            if !plain_map(descriptions)
                || get(descriptions, level).is_some_and(|desc| !matches!(desc, Canon::Str(_)))
            {
                return None;
            }
        }
        if let Some(examples) = get(comp, "examples") {
            if !plain_map(examples) {
                return None;
            }
            if let Some(examples) = get(examples, level) {
                if !plain_map(examples)
                    || ["looks_like", "doesnt_look_like"]
                        .iter()
                        .filter_map(|key| get(examples, key))
                        .any(|v| !matches!(v, Canon::Str(_)) && !strings_only(v))
                {
                    return None;
                }
            }
        }
    }
    let mut data = from_canon(&record.data);
    data["origin"] = record.origin.as_str().into();
    Some(data)
}

fn prepare_replan(
    ctx: &Ctx,
    files: &Files,
    ladder: &str,
    level: &str,
    record: &Ladder,
) -> Option<LadderPivot> {
    use careerbrew_career::promo;

    if std::env::var("CAREERBREW_LLM").as_deref() != Ok("off")
        || ![ladder, level].iter().all(|id| {
            !id.is_empty()
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        })
    {
        return None;
    }
    let document = format!("out/promo-{ladder}-{level}.md");
    let related = |rel: &str| {
        rel == document
            || (rel.starts_with("ladders/") && rel.ends_with(".yaml"))
            || matches!(
                rel,
                "changes/snapshot.json"
                    | "changes/events.jsonl"
                    | "changes/.events.jsonl.lock"
                    | "work/evidence.jsonl"
                    | "work/.evidence.jsonl.lock"
                    | "metrics.jsonl"
                    | ".metrics.jsonl.lock"
            )
    };
    let (path, plan) = super::rust16::prepare_promotion_plan(ctx, &related)?;
    if ![
        ("out", true),
        (&document, false),
        ("metrics.jsonl", false),
        (".metrics.jsonl.lock", false),
        ("work/evidence.jsonl", false),
        ("goals.yaml", false),
        ("logs/events.jsonl", false),
    ]
    .iter()
    .all(|(path, directory)| ordinary_output(&files.root.join(path), *directory))
        || files.root.join("goals.yaml").exists()
    {
        return None;
    }
    // The rows this pivot appends measure coverage, so they do not affect
    // the planner's estimate calibration.
    if files
        .jsonl("metrics.jsonl")?
        .iter()
        .any(|row| !plain_map(row) || text(row, "metric") == Some("estimate_ratio"))
    {
        return None;
    }
    let assessment = assessed(ctx, files, ladder, level, record, &Default::default())?;
    let gaps = promo::gaps(&assessment);
    let top = gaps.first().map_or("none", |gap| &gap.id);
    Some(LadderPivot {
        action: format!("promotion case re-assessed; top gap now {top}; today's plan rebuilt"),
        replan: Some(PromotionReplan {
            assessment,
            path,
            plan,
        }),
    })
}

/// `promo.assess` over evidence and a ladder whose shapes Python reads the
/// same way; `words` are the long-term goal words. None refuses.
fn assessed(
    ctx: &Ctx,
    files: &Files,
    ladder: &str,
    level: &str,
    record: &Ladder,
    words: &std::collections::BTreeSet<String>,
) -> Option<careerbrew_career::promo::Assessment> {
    use careerbrew_career::{promo, when};
    use careerbrew_setup::value::from_canon;

    let mut evidence = Vec::new();
    for item in files.jsonl("work/evidence.jsonl")? {
        if !plain_map(&item)
            || ["title", "at", "url", "impact"]
                .iter()
                .any(|key| has(&item, key) && text(&item, key).is_none())
            || get(&item, "tags").is_some_and(|value| !strings_only(value))
        {
            return None;
        }
        if let Some(at) = text(&item, "at") {
            if !matches!(when::parse(&at.replace('Z', "+00:00")), Ok((_, Some(_)))) {
                return None;
            }
        }
        evidence.push(from_canon(&item));
    }
    let data = document_ladder(record, level)?;
    let at = super::rust18::py_now(ctx)?;
    let assessment = promo::assess_inputs(ladder, level, &at, &data, &evidence, words);
    if !assessment.overall.is_finite()
        || assessment.rows.iter().any(|row| {
            !row.priority.is_finite()
                || !row.coverage.is_finite()
                || row.evidence.iter().any(|item| item.get("title").is_none())
        })
    {
        return None;
    }
    Some(assessment)
}

/// The goal words of `goals.load()["long_term"]`. None for a goals file
/// that Python could fail on or read another way.
fn goal_words(files: &Files) -> Option<std::collections::BTreeSet<String>> {
    let data = files.yaml("goals.yaml")?;
    if !falsy(&data) {
        let maps = |value: Option<&Canon>, ok: &dyn Fn(&Canon) -> bool| match value {
            None => true,
            Some(Canon::List(items)) => items.iter().all(|item| plain_map(item) && ok(item)),
            Some(_) => false,
        };
        let texts = |goal: &Canon| matches!(get(goal, "text"), None | Some(Canon::Str(_)));
        let dated =
            |goal: &Canon| matches!(get(goal, "date"), None | Some(Canon::Null | Canon::Str(_)));
        if !plain_map(&data)
            || !maps(get(&data, "long_term"), &texts)
            || !maps(
                get(&data, "queue").filter(|q| !matches!(q, Canon::Null)),
                &dated,
            )
            || get(&data, "upcoming").is_some_and(|goal| !falsy(goal))
        {
            return None;
        }
    }
    careerbrew_career::promo::long_term_words().ok()
}

/// `work promo` for a known local ladder and level
/// (`cli.cmd_work_promo`): the document, its metrics row, the chart page
/// and the printed lines. Every input and output is checked before the
/// model is asked for the summary. None leaves the run to the caller.
pub(super) fn serve_promo(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    use careerbrew_career::{promo, py};
    use careerbrew_reports::charts::{Fmt, Report};

    let started = std::time::Instant::now();
    if !ctx.root.is_absolute() || !same_knowledge() {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let files = Files {
        root: ctx.root.clone(),
        vault: &vault,
    };
    let settings = files.yaml("settings.yaml")?;
    let settings = if falsy(&settings) {
        Canon::Map(Vec::new())
    } else {
        settings
    };
    if !plain_map(&settings) {
        return None;
    }
    let team = ctx.team_layers()?;
    let pick = |flag: &str, key: &str, default: &str| -> Option<String> {
        if let Some(text) = args.text(flag).filter(|t| !t.is_empty()) {
            return Some(text.to_owned());
        }
        match get(&settings, key) {
            None => match team.get(key) {
                Some((Canon::Str(value), _)) => Some(value.clone()),
                Some(_) => None,
                None => Some(default.to_owned()),
            },
            Some(Canon::Str(text)) => Some(text.clone()),
            Some(_) => None,
        }
    };
    let ladder = pick("ladder", "ladder", "generic-swe")?;
    let level = pick("level", "target_level", "senior")?;
    let link = match get(&settings, "pro_data_url") {
        None => "",
        Some(Canon::Str(url)) => url,
        Some(_) => return None,
    };
    let plain_id = |id: &str| {
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    };
    if !plain_id(&ladder) || !plain_id(&level) {
        return None;
    }
    let plugins = careerbrew_setup::redaction::installed()?;
    let ladders = ladder_hashes(&files, &plugins)?;
    let record = ladders
        .records
        .get(&ladder)
        .filter(|record| record.levels.contains(&level))?;
    let document = ctx.root.join(format!("out/promo-{ladder}-{level}.md"));
    let chart = ctx.root.join(format!("out/promo-{ladder}-{level}.html"));
    if !ordinary_output(&ctx.root.join("out"), true)
        || !["metrics.jsonl", ".metrics.jsonl.lock", "logs/events.jsonl"]
            .iter()
            .all(|path| ordinary_output(&ctx.root.join(path), false))
        || !ordinary_output(&document, false)
        || !ordinary_output(&chart, false)
    {
        return None;
    }
    files.jsonl("metrics.jsonl")?;
    let words = goal_words(&files)?;
    let assessment = assessed(ctx, &files, &ladder, &level, record, &words)?;
    // Every refusal comes before this line: once the model is asked, a
    // refusal would make Python ask it again.
    let (summary, route) = match promo_summary(&assessment, ctx.plugins_present())? {
        Ok(summary) => summary,
        // Python crashes here: a traceback, exit 1 and a `cli.error` row.
        Err(class) => {
            promo_error_event(ctx, &class);
            return Some(Outcome {
                stdout: String::new(),
                stderr: format!("error: the model gave no usable summary ({class})\n"),
                code: 1,
                emit_event: false,
            });
        }
    };

    let text = promo::render_doc_with(&assessment, &summary, &route);
    let mut rep = Report::new(
        &format!("Promotion case: {level}"),
        &format!("Ladder {ladder} · coverage of the bar per competency"),
    );
    rep.kpis(&[
        ("overall coverage".into(), py::percent(assessment.overall)),
        ("gaps".into(), promo::gaps(&assessment).len().to_string()),
    ]);
    let rows: Vec<(String, f64)> = assessment
        .rows
        .iter()
        .map(|row| (row.name.clone(), row.coverage))
        .collect();
    rep.bars("Coverage by competency", &rows, 1.0, Fmt::Percent0);
    if !link.is_empty() {
        rep.link(
            "Maintained ladders and interview loops: join the Pro data waitlist",
            link,
        );
    }
    let said = |line: String| {
        careerbrew_policy::outputs::redact(&line, terms)
            + "
"
    };
    let mut stdout = said(format!(
        "overall coverage {} for {level} on {ladder}",
        py::percent(assessment.overall)
    ));
    for warning in &assessment.warnings {
        stdout.push_str(&said(format!("warning: {warning}")));
    }
    stdout.push_str(&said(format!(
        "doc: {}
chart: {}",
        document.display(),
        chart.display()
    )));
    let mut code = 0;
    if args.flag("show") {
        if ctx.terminal() || ctx.plugins_grant_business() {
            stdout.push_str(&said(text.clone()));
        } else {
            code = 3;
            stdout.push_str(&said(
                "refusing --show: stdout is not a terminal and no plugin policy allows agents to read business data".into(),
            ));
        }
    }

    let store = vault.store();
    let write = || -> std::result::Result<(), (std::io::Error, PathBuf)> {
        use careerbrew_vault::atomic::StoreError;
        let out = ctx.root.join("out");
        std::fs::create_dir_all(&out).map_err(|e| (e, out.clone()))?;
        std::fs::write(&document, &text).map_err(|e| (e, document.clone()))?;
        promo::record_coverage(&store, &ctx.root, &assessment).map_err(|error| {
            let error = match error {
                StoreError::Io(error) => error,
                _ => std::io::Error::other("metrics row refused"),
            };
            (error, ctx.root.join("metrics.jsonl"))
        })?;
        super::rust28c::emit(
            ctx,
            "work.promo",
            &[
                ("coverage", super::rust28c::F::Float(assessment.overall)),
                ("status", super::rust28c::F::S("ok")),
            ],
        );
        std::fs::write(&chart, rep.html()).map_err(|e| (e, chart.clone()))
    };
    // The model was asked: a failure here must not send the run to Python.
    // `cli.main` logs it as `cli.error`, with no `cli.run` row.
    let mut stderr = String::new();
    match write() {
        Ok(()) => promo_run_event(ctx, started, code),
        Err((error, path)) => {
            let (class, exit) = write_failure(error.kind());
            promo_error_event(ctx, class);
            code = exit;
            if exit == 2 {
                stdout = said(format!("error: {}", python_os_error(&error, &path)));
            } else {
                // Python prints a traceback here.
                stdout.clear();
                stderr = format!("error: could not write the promotion case ({class})\n");
            }
        }
    }
    Some(Outcome {
        stdout,
        stderr,
        code,
        emit_event: false,
    })
}

/// `cli.main`'s run row, with `saves` (time_saved.COMMAND_ACTION).
fn promo_run_event(ctx: &Ctx, started: std::time::Instant, code: i32) {
    use super::rust28c::F;
    super::rust28c::emit(
        ctx,
        "cli.run",
        &[
            ("command", F::S("work.promo")),
            (
                "ms",
                F::I(i64::try_from(started.elapsed().as_millis()).unwrap_or(0)),
            ),
            ("saves", F::S("promo_doc")),
            ("status", F::S(if code == 0 { "ok" } else { "fail" })),
            ("via", F::S(ctx.env.caps.via)),
        ],
    );
}

/// The base ladders are read from the checkout this binary was built from.
/// A checkout named in `CAREERBREW_NATIVE_REPO` is served when its
/// `knowledge` folder is that same folder.
fn same_knowledge() -> bool {
    let Some(repo) = std::env::var_os("CAREERBREW_NATIVE_REPO") else {
        return true;
    };
    let named = Path::new(&repo).join("knowledge").canonicalize();
    matches!((named, knowledge().canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// The class and exit code of a failed write: `cli.main` catches the first
/// two and exits 2; any other `OSError` is a crash, exit 1.
fn write_failure(kind: std::io::ErrorKind) -> (&'static str, i32) {
    use std::io::ErrorKind as Kind;
    match kind {
        Kind::PermissionDenied => ("permissionerror", 2),
        Kind::NotFound => ("filenotfounderror", 2),
        Kind::IsADirectory => ("isadirectoryerror", 1),
        Kind::NotADirectory => ("notadirectoryerror", 1),
        _ => ("oserror", 1),
    }
}

/// `str(exc)` of an `OSError` with a file name.
fn python_os_error(error: &std::io::Error, path: &Path) -> String {
    let code = error.raw_os_error().unwrap_or_default();
    let shown = error.to_string();
    let reason = shown.split(" (os error ").next().unwrap_or(&shown);
    let path = careerbrew_voice::py_repr_str(&path.display().to_string());
    format!("[Errno {code}] {reason}: {path}")
}

/// `cli.main`'s row for a run that ended in an exception.
fn promo_error_event(ctx: &Ctx, class: &str) {
    use super::rust28c::F;
    super::rust28c::emit(
        ctx,
        "cli.error",
        &[
            ("command", F::S("work.promo")),
            ("error", F::S(class)),
            ("via", F::S(ctx.env.caps.via)),
        ],
    );
}

/// The HTTP transport, noting whether a model was asked and how it failed.
#[derive(Default)]
struct Asked {
    asked: bool,
    failed: Option<&'static str>,
}

impl careerbrew_voice::models::Transport for Asked {
    fn call(
        &mut self,
        payload: &serde_json::Value,
        url: &str,
    ) -> std::result::Result<serde_json::Value, careerbrew_voice::models::TransportError> {
        self.asked = true;
        let reply = careerbrew_voice::models::HttpTransport.call(payload, url);
        self.failed = reply.as_ref().err().map(|error| error.class());
        reply
    }
}

/// The `write_doc` summary: the business model route, else the fixed text.
/// None refuses, and only before a model is asked. Err holds the class of
/// the exception Python raises on the reply.
fn promo_summary(
    a: &careerbrew_career::promo::Assessment,
    local_only: bool,
) -> Option<std::result::Result<(String, String), String>> {
    let fixed = careerbrew_career::promo::fallback_summary(a);
    let prompt = careerbrew_career::promo::summary_prompt(a)?;
    careerbrew_voice::models::set_config_dir(Some(super::unowned::repo_root()?.join("config")));
    let routes = careerbrew_voice::models::allowed_routes("business").ok()?;
    if local_only && !routes.iter().all(careerbrew_voice::models::on_this_machine) {
        return None;
    }
    let mut transport = Asked::default();
    let reply =
        careerbrew_voice::models::complete(&prompt, "business", &|| fixed.clone(), &mut transport);
    match reply {
        Ok((serde_json::Value::String(text), route)) => Some(Ok((text, route))),
        // `summary.strip()` on a reply that is not text.
        // No privacy refusal can follow a failed route here: business uses
        // private routes only, and `assert_clean` runs on the others.
        Ok(_) => Some(Err("attributeerror".into())),
        Err(_) if !transport.asked => None,
        Err(_) => Some(Err(transport
            .failed
            .unwrap_or("OSError")
            .to_ascii_lowercase())),
    }
}

/// `{cid: _h(...)}` over `interview.companies()` with no plugin.
fn company_hashes(plugins: &[Installed]) -> Option<Companies> {
    let base = knowledge();
    // `plugins.resources("knowledge")` also lists this base folder.
    if base.join("knowledge").symlink_metadata().is_ok() {
        return None;
    }
    let dirs: &[&str] = if extra_knowledge() {
        &["companies-extra", "companies"]
    } else {
        &["companies"]
    };
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    for dir in dirs {
        for path in listed(&base.join(dir), true)? {
            found.push(((*dir).to_owned(), path));
        }
    }
    // `sorted(...)` over the paths of both folders: by folder, then name.
    found.sort();
    // Then the plugins' company files, in lock order.
    for (_, path) in plugin_resources(plugins, "knowledge")? {
        let name = path.file_name()?.to_str()?;
        let folder = path.parent()?.file_name()?.to_str()?;
        if folder == "companies" || name.starts_with("company-") {
            // A file without `.yaml` and without an `id` refuses below.
            found.push((String::new(), path));
        }
    }
    let mut out = Companies::default();
    for (_, path) in found {
        let raw = std::fs::read(&path).ok()?;
        if raw.starts_with(b"CBV1\n") || raw.starts_with(b"gAAAAA") {
            return None;
        }
        let text = String::from_utf8(raw).ok()?;
        let data = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
        let data = if falsy(&data) {
            Canon::Map(Vec::new())
        } else {
            data
        };
        if !plain_map(&data) {
            return None;
        }
        if get(&data, "loop").is_none_or(falsy) {
            continue;
        }
        let id = match get(&data, "id") {
            None => path
                .file_name()?
                .to_str()?
                .strip_suffix(".yaml")?
                .to_owned(),
            Some(Canon::Str(id)) => id.clone(),
            Some(Canon::Int(id)) => id.to_string(),
            _ => return None,
        };
        if !id.is_ascii() {
            return None;
        }
        let picked: Vec<(Canon, Canon)> = ["loop", "remote_policy", "ai_policy", "company_tips"]
            .iter()
            .map(|key| {
                (
                    Canon::Str((*key).to_owned()),
                    get(&data, key).cloned().unwrap_or(Canon::Null),
                )
            })
            .collect();
        let id = id.to_ascii_lowercase();
        assign(
            &mut out.hashes,
            id.clone(),
            input_hash(&Canon::Map(picked))?,
        );
        out.records.insert(id, data);
    }
    Some(out)
}

/// Retain the same company records used to hash the snapshot for prep pivots.
#[derive(Default)]
struct Companies {
    hashes: Vec<(String, String)>,
    records: std::collections::BTreeMap<String, Canon>,
}

fn company_name<'a>(id: &'a str, data: &'a Canon) -> Option<&'a str> {
    match get(data, "name") {
        None => Some(id),
        Some(Canon::Str(name)) if !name.chars().any(char::is_control) => Some(name),
        _ => None,
    }
}

/// `changes.companies_for_source` includes policy, interview and tip citations.
fn cites(data: &Canon, source: &str) -> Option<bool> {
    let mut parts = vec![data];
    for field in ["ai_policy", "remote_policy", "local_presence"] {
        if let Some(value) = get(data, field).filter(|v| !falsy(v)) {
            parts.push(value);
        }
    }
    for field in ["loop", "company_tips"] {
        if let Some(value) = get(data, field) {
            let Canon::List(entries) = value else {
                return None;
            };
            parts.extend(entries);
        }
    }
    let mut found = false;
    for part in parts {
        if !matches!(part, Canon::Map(_)) {
            return None;
        }
        if let Some(value) = get(part, "sources") {
            let Canon::List(ids) = value else { return None };
            found |= ids
                .iter()
                .any(|id| matches!(id, Canon::Str(s) if s == source));
        }
    }
    Some(found)
}

struct Pivot<'a> {
    kind: &'static str,
    id: &'a str,
    change: &'static str,
    names: Vec<&'a str>,
}

/// One snapshot section: its key, its row kind and the ids hashed now.
type Section<'a> = (&'static str, &'static str, &'a [(String, String)]);

/// Sections follow `changes.check`: ladders, companies, then pages. In each,
/// new and changed entries follow knowledge order, then removals follow
/// snapshot order.
fn pivots<'a>(
    prev: &'a Canon,
    ladders: &'a Ladders,
    companies: &'a Companies,
) -> Option<Vec<Pivot<'a>>> {
    let mut out = Vec::new();
    // changes.check uses kind[:-1]. "companie" falls through to "noted".
    const COMPANY: &str = "companie";
    let sections: [Section<'a>; 3] = [
        ("ladders", "ladder", &ladders.hashes),
        ("companies", COMPANY, &companies.hashes),
        // Without `--fetch` no page is read now.
        ("pages", "page", &[]),
    ];
    for (key, kind, now) in sections {
        let section = get(prev, key);
        if section.is_some_and(|old| !plain_map(old)) {
            return None;
        }
        for (id, hash) in now {
            let change = match section.and_then(|old| get(old, id)) {
                Some(Canon::Str(have)) if have == hash => continue,
                Some(_) => "changed",
                None => "added",
            };
            out.push(Pivot {
                kind,
                id,
                change,
                names: Vec::new(),
            });
        }
        let Some(Canon::Map(pairs)) = section else {
            continue;
        };
        for (id, _) in pairs {
            let Canon::Str(id) = id else { return None };
            if id.chars().any(char::is_control) {
                return None;
            }
            let mut names = Vec::new();
            match kind {
                "ladder" => {
                    if ladders.records.contains_key(id) {
                        continue;
                    }
                }
                COMPANY => {
                    if companies.records.contains_key(id) {
                        continue;
                    }
                }
                _ => {
                    for (cid, data) in &companies.records {
                        if cites(data, id)? {
                            names.push(company_name(cid, data)?);
                        }
                    }
                    names.sort();
                }
            }
            out.push(Pivot {
                kind,
                id,
                change: "removed",
                names,
            });
        }
    }
    Some(out)
}

/// Reject redirected output paths and paths with the wrong file type.
fn ordinary_output(path: &Path, directory: bool) -> bool {
    match path.symlink_metadata() {
        Ok(meta) if directory => meta.is_dir(),
        Ok(meta) => meta.is_file(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

/// No handover after a write. Resolve all dependencies before updating the
/// snapshot, then follow Python's mark order and append one batch of rows.
fn apply_pivots(
    ctx: &Ctx,
    files: &Files,
    snapshot: &str,
    changes: Vec<Pivot<'_>>,
    ladders: &Ladders,
    terms: &[String],
) -> Option<Outcome> {
    use careerbrew_setup::value::to_canon;
    use serde_json::json;

    let strategy = if changes.iter().any(|c| c.kind == "page") {
        super::rust19::prepare_page_strategy(ctx, files.vault)?
    } else {
        None
    };
    clock_ok(files)?;
    let ladder = if changes.iter().any(|c| c.kind == "ladder") {
        // A sealed replan reads settings with the key: a lost key refuses
        // here, before any read can create one.
        if files.vault.store().encryption_enabled() {
            careerbrew_vault::synthetic::key_for_data(&files.root, &files.vault.key_file, false)
                .ok()?;
        }
        Some(ladder_pivot(ctx, files, ladders)?)
    } else {
        None
    };
    let at = careerbrew_tutor::stamp_at(careerbrew_tutor::now());
    let store = files.vault.store();
    let stale = files.root.join("prep/stale.json");
    let log = files.root.join("changes/events.jsonl");
    // Do not follow redirected output paths or replace a non-file.
    for (path, directory) in [
        ("changes", true),
        ("prep", true),
        ("changes/snapshot.json", false),
        ("changes/.events.jsonl.lock", false),
        ("changes/events.jsonl", false),
        ("prep/stale.json", false),
    ] {
        if !ordinary_output(&files.root.join(path), directory) {
            return None;
        }
    }
    if store.encryption_enabled() {
        // An encrypted append reads the previous log before rewriting it.
        careerbrew_vault::synthetic::key_for_data(&files.root, &files.vault.key_file, false)
            .ok()?;
        store.read_text(&log, None, false).ok()?;
    }
    let mut marks = Canon::Map(Vec::new());
    if changes.iter().any(|c| !c.names.is_empty()) {
        let old = store.read_json(&stale, Canon::Null, false).ok()?;
        if !falsy(&old) {
            if !plain_map(&old) {
                return None;
            }
            marks = old;
        }
    }
    let mut stdout = String::new();
    let mut rows = Vec::new();
    for Pivot {
        kind,
        id,
        change,
        names,
    } in &changes
    {
        let action = match *kind {
            "page" => {
                let affected = if names.is_empty() {
                    "no company".to_owned()
                } else {
                    names.join(", ")
                };
                format!("job strategy rebuilt; prep marked stale for {affected}; re-check sources")
            }
            "ladder" => ladder.as_ref()?.action.clone(),
            _ => "noted".to_owned(),
        };
        stdout.push_str(&super::say_text(
            &format!("{change}: {kind} {id} -> {action}"),
            terms,
        ));
        rows.push(to_canon(
            &json!({"kind":kind, "id":id, "change":change, "action":action, "at":at}),
        ));
    }
    let write = || -> Result<(), careerbrew_vault::atomic::StoreError> {
        store.write_text(&files.root.join("changes/snapshot.json"), snapshot)?;
        for Pivot {
            kind,
            change,
            names,
            ..
        } in changes
        {
            if kind == "ladder" {
                if let Some(replan) = ladder.as_ref().and_then(|pivot| pivot.replan.as_ref()) {
                    careerbrew_career::promo::write_doc(&replan.assessment).map_err(|_| {
                        careerbrew_vault::atomic::StoreError::Codec("promotion document")
                    })?;
                    use super::rust28c::{emit, plan_event, F};
                    emit(
                        ctx,
                        "work.promo",
                        &[
                            ("coverage", F::Float(replan.assessment.overall)),
                            ("status", F::S("ok")),
                        ],
                    );
                    store.write_text_if_changed(&replan.path, &replan.plan)?;
                    plan_event(ctx, 0, 0);
                }
            }
            // Python saves once per page, even when no company cites it.
            if let ("page", Some(plan)) = (kind, &strategy) {
                plan.save(ctx, files.vault)?;
            }
            for name in names {
                let mark = to_canon(
                    &json!({"company":name, "reason":format!("{kind} {change}"), "at":&at[..10]}),
                );
                if let Canon::Map(pairs) = &mut marks {
                    careerbrew_vault::canon::insert(
                        pairs,
                        Canon::Str(careerbrew_learn::casefold(name)),
                        mark,
                    );
                }
                store.write_json(&stale, &marks)?;
            }
        }
        store.append_jsonl(&log, &rows)?;
        Ok(())
    };
    if write().is_err() {
        return ok("error: could not save changes and prep marks\n".into(), 2);
    }
    emit_counts(ctx, "changes.pivot", &[("items", rows.len())]);
    ok(stdout, 0)
}

/// True when the stored snapshot section `old` equals `items` (no change).
fn same_section(old: Option<&Canon>, items: &[(String, String)]) -> Option<bool> {
    let old = match old {
        None => return Some(items.is_empty()),
        Some(old) if plain_map(old) => old,
        Some(_) => return None,
    };
    let Canon::Map(pairs) = old else {
        return None;
    };
    if pairs.len() != items.len() {
        return Some(false);
    }
    Some(
        items
            .iter()
            .all(|(key, value)| matches!(get(old, key), Some(Canon::Str(have)) if have == value)),
    )
}

fn section(items: &[(String, String)]) -> Canon {
    Canon::Map(
        items
            .iter()
            .map(|(k, v)| (Canon::Str(k.clone()), Canon::Str(v.clone())))
            .collect(),
    )
}

/// The `plugins` section of the snapshot: each plugin's short tree hash.
/// None for a symlink or a name that is not UTF-8: Python's `tree_hash`
/// follows a link that `careerbrew_setup`'s skips.
fn plugin_hashes(plugins: &[Installed]) -> Option<Vec<(String, String)>> {
    plugins
        .iter()
        .map(|plugin| {
            if !careerbrew_setup::redaction::plain_tree(&plugin.root) {
                return None;
            }
            let hash = careerbrew_setup::plugins::tree_hash(&plugin.root).ok()?;
            Some((plugin.name.clone(), hash.get(..16)?.to_owned()))
        })
        .collect()
}

/// `changes.check(fetch=False)` for the supported offline inputs. With a
/// plugin it serves a first run and an unchanged snapshot; Python runs the
/// pivot of a change.
fn changes(args: &Parsed, ctx: &Ctx, files: &Files, terms: &[String]) -> Option<Outcome> {
    if args.flag("fetch") {
        return None;
    }
    let plugins = careerbrew_setup::redaction::installed()?;
    let ladders = ladder_hashes(files, &plugins)?;
    let companies = company_hashes(&plugins)?;
    let trees = plugin_hashes(&plugins)?;
    let none: Vec<(String, String)> = Vec::new();
    let now: [(&str, &[(String, String)]); 4] = [
        ("ladders", &ladders.hashes),
        ("plugins", &trees),
        ("companies", &companies.hashes),
        ("pages", &none),
    ];
    let folder = files.root.join("changes");
    let path = folder.join("snapshot.json");
    let store = files.vault.store();
    let old_text = store.read_text(&path, None, false).ok()?;
    let prev = match &old_text {
        None => Canon::Null,
        Some(text) => careerbrew_vault::json_yaml::json_read(text).ok()?,
    };
    let changes = if prev == Canon::Null {
        Vec::new()
    } else {
        if !plain_map(&prev) || !same_section(get(&prev, "plugins"), &trees)? {
            return None;
        }
        pivots(&prev, &ladders, &companies)?
    };
    // A pivot with a plugin re-plans from plugin files: Python runs it.
    if !plugins.is_empty() && !changes.is_empty() {
        return None;
    }
    let snapshot = Canon::Map(
        now.iter()
            .map(|(kind, items)| (Canon::Str((*kind).to_owned()), section(items)))
            .collect(),
    );
    let text = careerbrew_vault::json_yaml::json_write(&snapshot).ok()?;
    if old_text.as_deref() != Some(text.as_str()) {
        if !changes.is_empty() {
            return apply_pivots(ctx, files, &text, changes, &ladders, terms);
        }
        // The first sealed write creates the key in Python; load (or create)
        // it first so a key error refuses before the snapshot is written.
        if store.encryption_enabled() {
            careerbrew_vault::synthetic::key_for_data(&files.root, &files.vault.key_file, true)
                .ok()?;
        }
        std::fs::create_dir_all(&folder).ok()?;
        store.write_text(&path, &text).ok()?;
    }
    ok(
        super::say_text(
            "no changes since the last check (the first run only records a baseline)",
            terms,
        ),
        0,
    )
}

/// The check `changes.check(fetch=False)` makes when nothing changed:
/// Some((the stored snapshot text, the text to store)), written by the
/// caller only when they differ. None for a change (Python pivots), a
/// snapshot Python would read another way.
pub(crate) fn snapshot_check(
    root: &std::path::Path,
    vault: &careerbrew_vault::transfer::Context,
) -> Option<(Option<String>, String)> {
    let files = &Files {
        root: root.to_path_buf(),
        vault,
    };
    let plugins = careerbrew_setup::redaction::installed()?;
    let ladders = ladder_hashes(files, &plugins)?;
    let companies = company_hashes(&plugins)?;
    let trees = plugin_hashes(&plugins)?;
    let none: Vec<(String, String)> = Vec::new();
    let now: [(&str, &[(String, String)]); 4] = [
        ("ladders", &ladders.hashes),
        ("plugins", &trees),
        ("companies", &companies.hashes),
        ("pages", &none),
    ];
    let path = files.root.join("changes/snapshot.json");
    let store = files.vault.store();
    let old_text = store.read_text(&path, None, false).ok()?;
    let prev = match &old_text {
        None => Canon::Null,
        Some(text) => careerbrew_vault::json_yaml::json_read(text).ok()?,
    };
    if prev != Canon::Null {
        if !plain_map(&prev) {
            return None;
        }
        for (kind, items) in &now {
            if !same_section(get(&prev, kind), items)? {
                // A change: Python pivots (re-assesses, re-plans).
                return None;
            }
        }
    }
    let snapshot = Canon::Map(
        now.iter()
            .map(|(kind, items)| (Canon::Str((*kind).to_owned()), section(items)))
            .collect(),
    );
    let text = careerbrew_vault::json_yaml::json_write(&snapshot).ok()?;
    Some((old_text, text))
}
