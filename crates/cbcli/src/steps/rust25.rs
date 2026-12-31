//! Native CLI handlers owned by `rust-25` (see `steps/mod.rs`): the read
//! views of independent mode (US-112), the trial list of peer improvement
//! (US-113), and the error and confirm lines these commands print before
//! any write.
//!
//! What is served, per command:
//! - `indie.goal`, `indie.income`: the progress line or JSON, the argument
//!   errors, and the confirmed save of `goal.yaml` or an `income.jsonl` row.
//! - `indie.bets`: the whole view (read only).
//! - `indie.bet`, `indie.decide`, `indie.measure`, `indie.end`: every usual
//!   form, the writes included. A decision that activates a bet runs its
//!   measure command and adds its project record.
//! - `indie.scan`: the repos under `indie_roots`, each new one saved as a
//!   `proposed` bet, a moved one with its new path.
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
//!   With `--fetch` it reads the source pages of the pipeline companies and
//!   pivots on a changed one. A change with a plugin, a fetch in a plugin
//!   home or through a proxy, and other promotion replans stay on Python.
//!
//! Every handler checks the files it reads first, in the vault's typed form
//! (`Canon`), and refuses on any shape Python would read differently or
//! crash on. A corporate role gets the role refusal of `indie` from `run`
//! itself. The watcher and refresh
//! check (`snapshot_check`) serves an unchanged plugin baseline and the
//! company changes, which mark their prep stale.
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
use super::rust28b2_indie::{bets_yaml, found_repos, merge_scan, scan_scope};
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
/// `indie.MAX_SESSION_HOURS`.
const MAX_SESSION_HOURS: f64 = 12.0;

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Python's `machine.guard("indie")` answers before it reads anything else.
    if name.starts_with("indie.")
        && ctx.root.is_absolute()
        && super::rust19::corporate(ctx) == Some(true)
    {
        return super::rust19::role_error(ctx, name);
    }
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
        // Each line is redacted inside.
        "indie.bets" => return Some(out),
        "changes" => return Some(out),
        "peer.experiment" if !json => Said::Unknown,
        // One `say` text: one line, or the JSON text of `peer experiment`.
        _ => Said::One,
    };
    super::said(out, &terms, how)
}

const UNREADABLE: &str = "error: a saved indie or peer record or setting holds a value careerbrew cannot read; check a file with `careerbrew data show <file> --keys`, then fix it with `careerbrew data edit <file>`\n";

fn answered(out: Option<Outcome>) -> Option<Outcome> {
    Some(out.unwrap_or_else(|| Outcome {
        stdout: String::new(),
        stderr: UNREADABLE.into(),
        code: 2,
        emit_event: false,
    }))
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
        // Each handler reads all it needs before its first write, so what it
        // cannot read is an answer, not a handover.
        "peer.experiment" => answered(peer_experiment(args, ctx, &files)),
        "changes" => changes(args, ctx, &files, terms),
        _ => {
            files.personal()?;
            answered(match name {
                "indie.goal" => indie_goal(args, &files),
                "indie.income" => indie_income(args, &files),
                "indie.bets" => indie_bets(args, &files, terms),
                "indie.bet" => indie_bet(args, ctx, &files),
                "indie.decide" => indie_decide(args, ctx, &files),
                "indie.measure" => indie_measure(args, ctx, &files),
                "indie.end" => indie_end(args, ctx, &files),
                "indie.scan" => indie_scan(args, ctx, &files),
                _ => return None,
            })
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
    if careerbrew_vault::clock::read()
        .is_ok_and(|now| !now.is_empty() && token::parse_iso(&now).is_none())
    {
        return None;
    }

    // Settings that cannot be read hand over before the lock makes a file.
    token::settings(&vault)?;
    // Python writes the token and then raises on infinity: refuse first.
    let Some(days) = token::token_days_text(&vault) else {
        return ok(
            "error: The web_token_max_days setting is infinity, so the token did not change; set it to a number of days and run the command again.\n".to_owned(),
            2,
        );
    };
    let day = vault.root.join("day");
    std::fs::create_dir_all(&day).ok()?;
    let lock = OpenOptions::new()
        .create(true)
        .append(true)
        .open(day.join("web.lock"))
        .ok()?;
    // Wait for another holder, as Python's lock does.
    lock.lock().ok()?;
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
        [b'Z'] if seconds => Some(true),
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
    let zone_read = match careerbrew_vault::clock::read() {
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

    /// `machine.guard("indie")`: None hands over, on a machine file Python
    /// could not read the same way. `run` already refused a corporate role.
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

    /// The bets as the pairs `indie._save` writes back.
    fn bet_pairs(&self) -> Option<Vec<(Canon, Canon)>> {
        let bets = self.bets()?.into_iter();
        Some(bets.map(|(k, v)| (Canon::Str(k), v)).collect())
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

/// `config.get(key)` as text for the two scan settings.
fn setting_text(settings: &Canon, key: &str, default: &str) -> Option<String> {
    let value = if falsy(settings) {
        None
    } else if plain_map(settings) {
        get(settings, key)
    } else {
        return None;
    };
    match value {
        None => Some(default.to_owned()),
        Some(Canon::Str(text)) => Some(text.clone()),
        Some(_) => None,
    }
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

/// The lock of every save of `indie/bets.yaml` (#1793): a writer reads the
/// stored bets and saves them while it holds it.
pub(super) fn lock_bets(root: &Path) -> Option<std::fs::File> {
    careerbrew_vault::lock::acquire_parent(&root.join("indie/bets.yaml")).ok()
}

/// The bets whose measure command, success line or pivot line differ.
pub(super) fn changed_lines(old: &Canon, new: &Canon) -> Vec<String> {
    let Some(Canon::Map(bets)) = get(new, "bets") else {
        return Vec::new();
    };
    let line = |bet: Option<&Canon>, key: &str| {
        bet.and_then(|bet| get(bet, key))
            .filter(|value| !matches!(value, Canon::Null))
            .cloned()
    };
    bets.iter()
        .filter_map(|(ident, bet)| {
            let Canon::Str(ident) = ident else {
                return None;
            };
            let before = get(old, "bets").and_then(|all| get(all, ident));
            ["measure", "success", "pivot"]
                .iter()
                .any(|key| line(before, key) != line(Some(bet), key))
                .then(|| ident.clone())
        })
        .collect()
}

/// `indie scan`: the repos under the roots, saved as bets.
fn indie_scan(args: &Parsed, ctx: &Ctx, files: &Files) -> Option<Outcome> {
    let home = std::env::var("HOME").ok()?;
    let settings = files.yaml("settings.yaml")?;
    let (roots, want) = scan_scope(
        &setting_text(&settings, "indie_roots", "~/apps")?,
        &setting_text(&settings, "indie_repos", "")?,
        &home,
    )?;
    let found = found_repos(&roots, &want)?;
    let _bets = lock_bets(&files.root)?;
    let mut bets = files.bet_pairs()?;
    let (added, changed) = merge_scan(&mut bets, &found)?;
    let saved = if changed {
        Some(bets_yaml(&bets)?)
    } else {
        None
    };
    let mut ids = Vec::new();
    let mut missing = Vec::new();
    for (ident, b) in &bets {
        let Canon::Str(ident) = ident else {
            return None;
        };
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
        ids.push(ident.clone());
    }
    missing.sort();
    ids.sort();
    files.touch("indie")?;
    if let Some(saved) = saved {
        let store = files.vault.store();
        store.prepare_write_key().ok()?;
        store
            .write_text(&files.root.join("indie/bets.yaml"), &saved)
            .ok()?;
    }
    emit_counts(
        ctx,
        "indie.scan",
        &[
            ("found", found.len()),
            ("added", added.len()),
            ("missing", missing.len()),
        ],
    );
    if args.flag("json") {
        return ok(
            format!(
                "{{\"added\": {}, \"missing\": {}, \"bets\": {}}}\n",
                json_list(&added),
                json_list(&missing),
                json_list(&ids)
            ),
            0,
        );
    }
    let new = if added.is_empty() {
        String::new()
    } else {
        format!("; new: {}", added.join(", "))
    };
    ok(
        format!(
            "bets: {} ({} new, {} with no folder){new}\n",
            ids.len(),
            added.len(),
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
    Some(careerbrew_reports::review::indie_held_since(
        ident,
        skip,
        text(b, "first_reading").unwrap_or_default(),
        rows,
    ))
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

fn indie_bets(args: &Parsed, files: &Files, terms: &[String]) -> Option<Outcome> {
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
    // One `say` per line.
    let mut stdout = String::new();
    for r in &out {
        let kind = if r.kind.is_empty() { "-" } else { &r.kind };
        let mut line = format!(
            "  {:<24} {:<9} {:<10} {:<8}",
            r.bet, r.state, kind, r.status
        );
        if r.held {
            line.push_str(" HELD");
        }
        if !r.lacks.is_empty() {
            line.push_str(&format!("  lacks: {}", r.lacks.join(", ")));
        }
        stdout.push_str(&super::say_text(&line, terms));
    }
    stdout.push_str(&super::say_text(
        &format!(
            "bets: {}, {} active, {} waiting for a hypothesis",
            out.len(),
            out.iter().filter(|r| r.state == "active").count(),
            out.iter().filter(|r| r.state == "proposed").count()
        ),
        terms,
    ));
    ok(stdout, 0)
}

/// `indie bet <id>`: show one bet, or fill in its fields.
fn indie_bet(args: &Parsed, ctx: &Ctx, files: &Files) -> Option<Outcome> {
    let ident = args.text("id")?;
    // The check of the stored lines and the save see the same bet (#1793).
    let _bets = lock_bets(&files.root)?;
    let Some(b) = files.bet(ident)? else {
        files.touch("indie")?;
        return indie_error(&no_bet(ident));
    };
    if !plain_map(&b) {
        return None;
    }
    if !args.flag("yes") {
        let changed = owner_changes(args, &b)?;
        if !changed.is_empty() {
            files.touch("indie")?;
            return indie_error(&format!(
                "changing {} of bet {ident} is the owner's call: add --yes after the owner says so",
                changed.join(", ")
            ));
        }
    }
    let (after, edited) = match set_bet(args, &b)? {
        Ok(set) => set,
        Err(message) => {
            files.touch("indie")?;
            return indie_error(&message);
        }
    };
    let mut typed = Vec::new();
    for field in ["users", "mrr"] {
        if let Some(value) = float_arg(args, field)? {
            // Python fails after it saved the bet: left to it.
            if !value.is_finite() || value < 0.0 {
                return None;
            }
            typed.push((field, value));
        }
    }
    let show = ctx.business_visibility()?;
    let stdout = bet_text(args.flag("json"), show, ident, &after)?;
    let yaml = if edited {
        let mut all = files.bet_pairs()?;
        let key = Canon::Str(ident.into());
        all.iter_mut().find(|(k, _)| *k == key)?.1 = after;
        Some(bets_yaml(&all)?)
    } else {
        None
    };
    let mut facts = Vec::new();
    if !typed.is_empty() {
        clock_ok(files)?;
        let at = careerbrew_teacher::now_local(&files.root)
            .to_utc()
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
        for (field, value) in typed {
            facts.push(record(vec![
                ("bet", Canon::Str(ident.into())),
                ("field", Canon::Str(field.into())),
                ("value", Canon::Float(value)),
                ("source", Canon::Str("typed".into())),
                ("at", Canon::Str(at.clone())),
            ]));
        }
    }
    files.touch("indie")?;
    let store = files.vault.store();
    if yaml.is_some() || !facts.is_empty() {
        store.prepare_write_key().ok()?;
    }
    if let Some(yaml) = &yaml {
        store
            .write_text(&files.root.join("indie/bets.yaml"), yaml)
            .ok()?;
    }
    for row in facts {
        // After the first write an error is an answer, not a handover.
        if store
            .append_jsonl(&files.root.join("indie/facts.jsonl"), &[row])
            .is_err()
        {
            return indie_error("could not save the typed number; try again");
        }
    }
    ok(stdout, 0)
}

fn set_key(bet: &mut Canon, key: &str, value: Canon) {
    if let Canon::Map(pairs) = bet {
        let name = Canon::Str(key.into());
        match pairs.iter_mut().find(|(k, _)| *k == name) {
            Some((_, old)) => *old = value,
            None => pairs.push((name, value)),
        }
    }
}

/// `indie.set_bet` on a copy: the bet and whether any field was given, or
/// the error Python prints. None for a value Python would read otherwise.
fn set_bet(args: &Parsed, bet: &Canon) -> Option<Result<(Canon, bool), String>> {
    let mut b = bet.clone();
    let mut edited = false;
    for key in [
        "kind",
        "hypothesis",
        "metric",
        "success",
        "pivot",
        "measure",
        "first_reading",
        "deadline",
        "goal",
        "users_command",
        "mrr_command",
        "mrr_stripe",
    ] {
        if matches!(key, "success" | "pivot") {
            let Some(value) = float_arg(args, key)? else {
                continue;
            };
            if !value.is_finite() {
                return Some(Err(format!("{key} is a number")));
            }
            set_key(&mut b, key, Canon::Float(value));
            edited = true;
            continue;
        }
        let Some(value) = args.text(key) else {
            continue;
        };
        edited = true;
        let mut value = value.to_owned();
        if matches!(
            key,
            "hypothesis" | "metric" | "measure" | "goal" | "users_command" | "mrr_command"
        ) {
            // Python also splits at these four control characters.
            if value.contains(|c| ('\u{1c}'..='\u{1f}').contains(&c)) {
                return None;
            }
            value = value.split_whitespace().collect::<Vec<_>>().join(" ");
            if value.chars().count() > 400 {
                return Some(Err(format!("keep the {key} under 400 characters")));
            }
        }
        if key == "first_reading" && !value.is_empty() {
            let Some(day) = py_day(&value) else {
                return Some(Err("--first-reading is a date like 2027-03-31".into()));
            };
            value = day.format("%Y-%m-%d").to_string();
        }
        if key == "deadline" && !value.is_empty() && py_day(&value).is_none() {
            return Some(Err("--deadline is a date like 2027-03-31".into()));
        }
        if key == "mrr_stripe"
            && !value.is_empty()
            && !["keychain:", "op://", "env:"]
                .iter()
                .any(|prefix| value.starts_with(prefix))
        {
            return Some(Err("--mrr-stripe takes a secret reference (keychain:<item>, op://vault/item/field, or env:NAME), never the key itself".into()));
        }
        set_key(&mut b, key, Canon::Str(value));
    }
    if args.flag("lower_is_better") {
        set_key(&mut b, "higher_is_better", Canon::Bool(false));
        edited = true;
    }
    if !edited {
        return Some(Ok((b, false)));
    }
    for key in ["measure", "users_command", "mrr_command"] {
        let command = match get(&b, key) {
            None => continue,
            Some(value) if falsy(value) => continue,
            Some(Canon::Str(command)) => command,
            Some(_) => return None,
        };
        let Some(argv) = split_command(command) else {
            return Some(Err(format!(
                "the {} has an unbalanced quote",
                key.replace('_', " ")
            )));
        };
        if key == "measure" && args.text(key).is_some() {
            if let Some(message) = measure_syntax(command, &argv) {
                return Some(Err(message));
            }
        }
    }
    Some(Ok((b, true)))
}

/// `shlex.split(text)`; None where it raises.
fn split_command(text: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' | '\r' | '\n' => words.extend(word.take()),
            '\\' => word.get_or_insert_default().push(chars.next()?),
            '\'' => {
                let out = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => out.push(c),
                    }
                }
            }
            '"' => {
                let out = word.get_or_insert_default();
                loop {
                    match chars.next()? {
                        '"' => break,
                        '\\' => match chars.next()? {
                            c @ ('"' | '\\') => out.push(c),
                            c => out.extend(['\\', c]),
                        },
                        c => out.push(c),
                    }
                }
            }
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    Some(words)
}

/// `indie._check_measure_syntax`: the message for shell syntax.
fn measure_syntax(command: &str, argv: &[String]) -> Option<String> {
    if argv.first().is_some_and(|word| word == "cd") {
        return Some("the measure command runs with no shell: remove cd and run the executable directly in the bet's repo".into());
    }
    // Mask literal text before looking for operators.
    let chars: Vec<char> = command.chars().collect();
    let mut unquoted = String::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let end = match c {
            '\\' if at + 1 < chars.len() => Some(at + 1),
            '\'' => chars[at + 1..]
                .iter()
                .position(|&c| c == '\'')
                .map(|n| at + 1 + n),
            '"' => {
                let mut end = at + 1;
                while end < chars.len() && chars[end] != '"' {
                    end += if chars[end] == '\\' { 2 } else { 1 };
                }
                (end < chars.len()).then_some(end)
            }
            _ => None,
        };
        match end {
            Some(end) => {
                unquoted.push('x');
                at = end + 1;
            }
            None => {
                unquoted.push(c);
                at += 1;
            }
        }
    }
    // Only a shell reads `$HOME`, and only in the script that follows its
    // `-c` flag group (`-c`, `-lc`, `-ec`). Every other word is literal text.
    let script = |at: usize| {
        let flag = |word: &String| {
            word.strip_prefix('-').is_some_and(|group| {
                group.contains('c') && group.chars().all(|c| c.is_ascii_alphabetic())
            })
        };
        let shell = |word: &String| {
            let name = word.rsplit('/').next().unwrap_or(word);
            ["sh", "bash", "zsh", "dash", "ksh"].contains(&name)
        };
        at >= 2 && flag(&argv[at - 1]) && argv[..at - 1].iter().any(shell)
    };
    let home = |word: &str| {
        ["$HOME", "${HOME}"].iter().any(|name| {
            word.strip_prefix(name)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        })
    };
    // Quoted text is one `x` in `unquoted`, so its words line up with `argv`.
    let bare = unquoted
        .split([' ', '\t', '\r', '\n'])
        .filter(|word| !word.is_empty())
        .enumerate()
        .filter(|&(at, _)| !script(at))
        .any(|(_, word)| {
            word.match_indices("$HOME").any(|(at, name)| {
                let next = word[at + name.len()..].chars().next();
                !next.is_some_and(|c| c.is_alphanumeric() || c == '_')
            }) || word.contains("${HOME}")
        });
    // A quoted path, alone or as the value of `name=`.
    let quoted = argv.iter().enumerate().any(|(at, word)| {
        !script(at) && (home(word) || word.split_once('=').is_some_and(|(_, value)| home(value)))
    });
    if bare || quoted {
        return Some("the measure command runs with no shell: replace $HOME with an absolute or repo-relative path".into());
    }
    let mut before = ' ';
    for c in unquoted.chars() {
        if c == '~' && before.is_whitespace() {
            return Some("the measure command runs with no shell: replace ~ with an absolute or repo-relative path".into());
        }
        before = c;
    }
    let operator = ["&&", "|", ";"]
        .iter()
        .filter_map(|op| unquoted.find(op).map(|at| (at, *op)))
        .min()?
        .1;
    Some(format!(
        "the measure command runs with no shell: put the {operator} operation in an executable script"
    ))
}

/// `str(value)` of a stored scalar.
fn py_str(value: Option<&Canon>) -> Option<String> {
    Some(match value {
        None | Some(Canon::Null) => "None".to_owned(),
        Some(Canon::Str(text)) => text.clone(),
        Some(Canon::Int(n)) => n.to_string(),
        Some(Canon::Float(f)) => careerbrew_reports::py_repr(*f),
        Some(_) => return None,
    })
}

/// `indie.income_bet_lines`: the careerbrew bet's own two lines.
fn income_lines(ident: &str, b: &Canon) -> Option<(String, String)> {
    let Some(Canon::Str(command)) = get(b, "measure") else {
        return None;
    };
    if ident != "careerbrew" {
        return None;
    }
    let argv = split_command(command)?;
    let name = |word: &str| Path::new(word).file_name().map(|n| n.to_owned());
    let mut args = &argv[..];
    if args.len() >= 2 && name(&args[0]).is_some_and(|n| n == "uv") && args[1] == "run" {
        args = &args[2..];
    }
    if args.len() != 4
        || name(&args[0]).is_none_or(|n| n != "careerbrew")
        || args[1..] != ["jobs", "metric", "income-per-hour"]
    {
        return None;
    }
    let line = |key: &str| match get(b, key) {
        Some(Canon::Int(n)) => n.to_string(),
        Some(Canon::Float(f)) if f.is_finite() => careerbrew_reports::py_repr(*f),
        _ => "None".to_owned(),
    };
    Some((line("success"), line("pivot")))
}

use careerbrew_career::search::J;

/// What `jobs metric income-per-hour` adds from the careerbrew bet whose
/// measure is that metric: its two lines and its latest baseline reading.
pub(super) struct IncomeBet {
    pub success: J,
    pub pivot: J,
    /// The value and the day of the reading.
    pub baseline: Option<(J, String)>,
    /// Why Python raises on that reading.
    pub broken: Option<BrokenBaseline>,
}

#[derive(Clone, Copy)]
pub(super) enum BrokenBaseline {
    NonFinite(usize),
    /// No `value` key: a `KeyError`.
    NoValue,
    /// A true value that is no number: a `TypeError`.
    NotANumber,
}

/// Some(None) with no such bet; None where a saved record cannot be read.
pub(super) fn income_bet(ctx: &Ctx) -> Option<Option<IncomeBet>> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let files = Files {
        root: ctx.root.clone(),
        vault: &vault,
    };
    let Some(bet) = files.bet("careerbrew")? else {
        return Some(None);
    };
    if income_lines("careerbrew", &bet).is_none() {
        return Some(None);
    }
    let number = |value: Option<&Canon>| match value {
        Some(Canon::Int(n)) => i64::try_from(n.clone()).ok().map(J::Int),
        Some(Canon::Float(x)) if x.is_finite() => Some(J::Float(*x)),
        _ => Some(J::Null),
    };
    let rows = files.readings()?;
    let row = live("careerbrew", &rows)
        .filter(|(_, row)| get(row, "baseline").is_some_and(|value| !falsy(value)))
        .last();
    let mut broken = None;
    let baseline = match row {
        None => None,
        Some((_, row)) => {
            // A false value is printed as it is, with no change.
            let value = match get(row, "value") {
                Some(Canon::Null) => J::Null,
                Some(Canon::Bool(b)) => J::Bool(*b),
                Some(Canon::Str(s)) if s.is_empty() => J::str(""),
                Some(Canon::List(l)) if l.is_empty() => J::List(Vec::new()),
                Some(Canon::Map(m)) if m.is_empty() => J::Map(Vec::new()),
                None => {
                    broken = Some(BrokenBaseline::NoValue);
                    J::Null
                }
                Some(Canon::Str(_) | Canon::List(_) | Canon::Map(_)) => {
                    broken = Some(BrokenBaseline::NotANumber);
                    J::Null
                }
                other => {
                    let value = number(other)?;
                    if matches!(value, J::Null) {
                        let index = rows.iter().position(|entry| std::ptr::eq(entry, row))?;
                        broken = Some(BrokenBaseline::NonFinite(index));
                    }
                    value
                }
            };
            Some((value, text(row, "at")?.chars().take(10).collect()))
        }
    };
    Some(Some(IncomeBet {
        success: number(get(&bet, "success"))?,
        pivot: number(get(&bet, "pivot"))?,
        baseline,
        broken,
    }))
}

/// What `indie bet` prints.
fn bet_text(json: bool, show: bool, ident: &str, b: &Canon) -> Option<String> {
    let state = text(b, "state")?;
    let empty = Canon::Str(String::new());
    let lacks = ready(b);
    let set = |key: &str| !matches!(get(b, key), None | Some(Canon::Null));
    let has = |key: &str| get(b, key).is_some_and(|value| !falsy(value));
    if json {
        let value = |key: &str, default: &Canon| {
            let mut out = String::new();
            dump(get(b, key).unwrap_or(default), &mut out)?;
            Some(out)
        };
        let mut out = format!(
            "{{\"bet\": {}, \"state\": {}, \"kind\": {}, \"lacks\": {}, \"has_success\": {}, \"has_pivot\": {}, \"higher_is_better\": {}, \"has_measure\": {}, \"deadline\": {}, \"first_reading\": {}, \"has_goal\": {}, \"has_users_source\": {}, \"has_mrr_source\": {}",
            json_str(ident),
            json_str(state),
            value("kind", &empty)?,
            json_list(&lacks),
            set("success"),
            set("pivot"),
            value("higher_is_better", &Canon::Bool(true))?,
            has("measure"),
            value("deadline", &empty)?,
            value("first_reading", &empty)?,
            has("goal"),
            has("users_command"),
            has("mrr_command") || has("mrr_stripe"),
        );
        if show {
            for key in [
                "hypothesis",
                "metric",
                "measure",
                "path",
                "success",
                "pivot",
            ] {
                out.push_str(&format!(", \"{key}\": {}", value(key, &empty)?));
            }
        }
        out.push_str("}\n");
        return Some(out);
    }
    let kind = if has("kind") {
        py_str(get(b, "kind"))?
    } else {
        "-".to_owned()
    };
    let mut out = format!("bet {ident}: {state}, kind {kind}");
    if lacks.is_empty() {
        out.push_str(", ready");
    } else {
        out.push_str(&format!(", lacks {}", lacks.join(", ")));
    }
    if show {
        out.push_str(&format!(
            "\n  hypothesis: {}\n  metric: {} (success {}, pivot {})",
            py_str(get(b, "hypothesis").or(Some(&empty)))?,
            py_str(get(b, "metric").or(Some(&empty)))?,
            py_str(get(b, "success"))?,
            py_str(get(b, "pivot"))?,
        ));
    }
    out.push('\n');
    if !show {
        if let Some((target, pivot)) = income_lines(ident, b) {
            out.push_str(&format!("  success: {target}, pivot: {pivot}\n"));
        }
    }
    Some(out)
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

/// Python's `float(text)`, for the digits, signs and words a person types.
fn py_float(text: &str) -> Option<f64> {
    let text = text.trim();
    let bytes = text.as_bytes();
    let between_digits = bytes.iter().enumerate().all(|(i, &b)| {
        b != b'_'
            || (i > 0
                && bytes[i - 1].is_ascii_digit()
                && bytes.get(i + 1).is_some_and(u8::is_ascii_digit))
    });
    if !between_digits {
        return None;
    }
    text.replace('_', "").parse().ok()
}

/// The bet's `measure` command: run in its repo with no shell. The reading
/// is the last line it prints.
fn run_measure(ident: &str, b: &Canon, command: &str) -> Option<Result<f64, String>> {
    run_measure_within(ident, b, command, std::time::Duration::from_secs(120))
}

/// The limit covers the command and the end of its output: a process it
/// leaves behind can hold the pipes open.
fn run_measure_within(
    ident: &str,
    b: &Canon,
    command: &str,
    limit: std::time::Duration,
) -> Option<Result<f64, String>> {
    use std::io::Read;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};

    let argv = split_command(command)?;
    let program = argv.first()?;
    let dir = text(b, "path")?;
    let failed = |kind: &str| {
        Some(Err(format!(
            "the measure command of {ident} did not run ({kind})"
        )))
    };
    let mut child = match Command::new(program)
        .args(&argv[1..])
        .current_dir(if dir.is_empty() { "." } else { dir })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return failed("FileNotFoundError"),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            return failed("PermissionError")
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => {
            return failed("NotADirectoryError")
        }
        Err(_) => return failed("OSError"),
    };
    let drain = |mut pipe: Box<dyn Read + Send>| {
        let (done, output) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut out = Vec::new();
            let _ = pipe.read_to_end(&mut out);
            let _ = done.send(out);
        });
        output
    };
    let stdout = drain(Box::new(child.stdout.take()?));
    let stderr = drain(Box::new(child.stderr.take()?));
    let deadline = std::time::Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return failed("TimeoutExpired");
            }
        }
    };
    let left = || deadline.saturating_duration_since(std::time::Instant::now());
    let (Ok(printed), Ok(errors)) = (stdout.recv_timeout(left()), stderr.recv_timeout(left()))
    else {
        return failed("TimeoutExpired");
    };
    if !status.success() {
        let code = status
            .code()
            .unwrap_or_else(|| -status.signal().unwrap_or(0));
        let mut message =
            format!("the measure command of {ident} failed (exit {code}): no reading recorded");
        // Other programs can print private paths or secrets. Only pass a
        // gains error to indie_error, which serve redacts as one message.
        if matches!(
            Path::new(program).file_name().and_then(|s| s.to_str()),
            Some("careerbrew" | "careerbrew-native")
        ) && matches!(&argv[1..], [area, action, ..] if area == "career" && action == "gains")
        {
            for bytes in [&errors, &printed] {
                let text = String::from_utf8_lossy(bytes);
                if let Some(reason) = text.lines().find_map(|line| line.strip_prefix("error: ")) {
                    message.push_str(". The command said: ");
                    message.push_str(reason);
                    break;
                }
            }
        }
        return Some(Err(message));
    }
    let printed = String::from_utf8_lossy(&printed).into_owned();
    let last = printed
        .split([
            '\n', '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
        ])
        .rfind(|line| !line.trim().is_empty());
    if last.map(str::trim) == Some("no data yet") {
        return Some(Err(format!(
            "{ident}: no data yet. Try again after the first sample. No reading recorded."
        )));
    }
    Some(last.and_then(py_float).ok_or_else(|| {
        format!("the measure command of {ident} must print a number on its last line (exit 0)")
    }))
}

/// `indie.status(value, b)`; None for a line that is no number.
fn reading_status(value: f64, b: &Canon) -> Option<&'static str> {
    let line = |key: &str| match get(b, key) {
        None | Some(Canon::Null) => Some(None),
        Some(value) => number(value).map(Some),
    };
    let (Some(success), Some(pivot)) = (line("success")?, line("pivot")?) else {
        return Some("no-data");
    };
    let higher = get(b, "higher_is_better").is_none_or(|value| !falsy(value));
    let (good, bad) = if higher {
        (value >= success, value < pivot)
    } else {
        (value <= success, value > pivot)
    };
    Some(if good {
        "KEEP"
    } else if bad {
        "PIVOT"
    } else {
        "WATCH"
    })
}

/// One recorded reading.
struct Reading {
    value: f64,
    status: &'static str,
    at: String,
    baseline: bool,
}

impl Reading {
    fn row(&self, ident: &str) -> Canon {
        let mut fields = vec![
            ("bet", Canon::Str(ident.into())),
            ("at", Canon::Str(self.at.clone())),
            ("value", Canon::Float(self.value)),
            ("status", Canon::Str(self.status.into())),
        ];
        if self.baseline {
            fields.push(("baseline", Canon::Bool(true)));
        }
        record(fields)
    }
}

/// `indie.measure` after its checks: the reading to record. Every read that
/// can hand over comes before the command runs.
fn take_reading(
    files: &Files,
    ident: &str,
    b: &Canon,
    value: Option<f64>,
    baseline: bool,
) -> Option<Result<Reading, String>> {
    clock_ok(files)?;
    reading_status(0.0, b)?;
    files.readings()?;
    let value = match value {
        Some(value) => value,
        None => {
            let command = match get(b, "measure") {
                Some(Canon::Str(command)) if !command.is_empty() => command,
                Some(value) if !falsy(value) => return None,
                _ => {
                    return Some(Err(format!("bet {ident} has no measure command: pass --value with --yes, or set one with careerbrew indie bet {ident} --measure '<command>'")))
                }
            };
            files.vault.store().prepare_write_key().ok()?;
            match run_measure(ident, b, command)? {
                Ok(value) => value,
                Err(message) => return Some(Err(message)),
            }
        }
    };
    if !value.is_finite() {
        return Some(Err("a reading is a finite number".into()));
    }
    Some(Ok(Reading {
        value,
        status: reading_status(value, b)?,
        at: stamp_now(files),
        baseline,
    }))
}

/// Appends the reading and logs `indie.measure`; false when the write fails.
fn save_reading(ctx: &Ctx, files: &Files, ident: &str, reading: &Reading) -> bool {
    let store = files.vault.store();
    let path = files.root.join("indie/measures.jsonl");
    if files.touch("indie").is_none()
        || store.prepare_write_key().is_err()
        || store.append_jsonl(&path, &[reading.row(ident)]).is_err()
    {
        return false;
    }
    emit_counts(
        ctx,
        "indie.measure",
        &[
            ("keep", usize::from(reading.status == "KEEP")),
            ("pivot", usize::from(reading.status == "PIVOT")),
        ],
    );
    true
}

const NOT_SAVED: &str = "could not save; check careerbrew indie bets and try again";

fn indie_decide(args: &Parsed, ctx: &Ctx, files: &Files) -> Option<Outcome> {
    let ident = args.text("id")?;
    let decision = args.text("decision")?;
    if !args.flag("yes") {
        return indie_error(&format!("a decision on a bet is the owner's: add --yes after the owner says so (careerbrew indie decide {ident} {decision} --yes)"));
    }
    let state = match decision {
        "activate" | "persevere" => "active",
        "pause" => "paused",
        "pivot" => "pivot",
        "kill" => "killed",
        _ => return None,
    };
    let Some(b) = files.bet(ident)? else {
        files.touch("indie")?;
        return indie_error(&no_bet(ident));
    };
    if !plain_map(&b) {
        return None;
    }
    let lacking = |b: &Canon| {
        let lack = ready(b);
        (state == "active" && !lack.is_empty()).then(|| {
            format!("bet {ident} cannot be active yet: it lacks {} (careerbrew indie bet {ident} --kind ... --hypothesis ... --metric ... --success N --pivot N --measure '<command>')", lack.join(", "))
        })
    };
    if let Some(message) = lacking(&b) {
        files.touch("indie")?;
        return indie_error(&message);
    }
    clock_ok(files)?;
    let rows = files.readings()?;
    if state == "active" && !super::rust24::can_add_project(ctx) {
        return None;
    }
    // Python rewrites the whole file: every other bet must be writable.
    bets_yaml(&files.bet_pairs()?)?;
    let mut position = live(ident, &rows).map(|(at, _)| at).last().unwrap_or(0);
    let mut baseline = None;
    if state == "active" && text(&b, "state")? != "active" {
        let reading = match take_reading(files, ident, &b, None, true)? {
            Ok(reading) => reading,
            Err(message) => {
                files.touch("indie")?;
                return indie_error(&format!(
                    "bet {ident} cannot be active yet: its baseline reading failed: {message}"
                ));
            }
        };
        baseline = Some(reading);
        position = rows.iter().filter(|row| bet_is(row, ident)).count() + 1;
    }
    // A measure command ran: an error is an answer, not a handover.
    let stop = || match baseline {
        Some(_) => indie_error(NOT_SAVED),
        None => None,
    };
    // The baseline took time: the bet as stored now is checked and decided.
    let Some(_bets) = lock_bets(&files.root) else {
        return stop();
    };
    let Some(mut all) = files.bet_pairs() else {
        return stop();
    };
    let key = Canon::Str(ident.into());
    let Some((_, stored)) = all.iter_mut().find(|(k, _)| *k == key) else {
        let Some(()) = files.touch("indie") else {
            return stop();
        };
        return indie_error(&no_bet(ident));
    };
    if let Some(message) = lacking(stored) {
        let Some(()) = files.touch("indie") else {
            return stop();
        };
        return indie_error(&message);
    }
    // What the baseline ran and was judged by.
    let inputs = ["measure", "path", "success", "pivot", "higher_is_better"];
    if baseline.is_some() && inputs.iter().any(|name| get(stored, name) != get(&b, name)) {
        let Some(()) = files.touch("indie") else {
            return stop();
        };
        return indie_error(&format!("bet {ident} changed while its baseline ran, so nothing was saved: run careerbrew indie decide {ident} {decision} --yes again"));
    }
    if let Some(reading) = &baseline {
        if !save_reading(ctx, files, ident, reading) {
            return indie_error(NOT_SAVED);
        }
    }
    let mut decided = stored.clone();
    set_key(&mut decided, "state", Canon::Str(state.into()));
    set_key(&mut decided, "decided_at", Canon::Str(stamp_now(files)));
    set_key(
        &mut decided,
        "decided_readings",
        Canon::Int(position.into()),
    );
    *stored = decided;
    let Some(yaml) = bets_yaml(&all) else {
        return stop();
    };
    let store = files.vault.store();
    if files.touch("indie").is_none()
        || store.prepare_write_key().is_err()
        || store
            .write_text(&files.root.join("indie/bets.yaml"), &yaml)
            .is_err()
    {
        return indie_error(NOT_SAVED);
    }
    emit_counts(
        ctx,
        "indie.decide",
        &[
            ("active", usize::from(state == "active")),
            ("bets", all.len()),
        ],
    );
    let mut out = ok(format!("bet {ident}: {state}\n"), 0)?;
    // A session needs a project record.
    if state == "active" && super::rust24::add_project(ctx, ident).is_none() {
        out.stderr = format!(
            "warning: the project record was not added; run careerbrew work project add {ident}\n"
        );
    }
    Some(out)
}

fn indie_measure(args: &Parsed, ctx: &Ctx, files: &Files) -> Option<Outcome> {
    let ident = args.text("id")?;
    let value = float_arg(args, "value")?;
    if value.is_some() && !args.flag("yes") {
        return indie_error("pass --yes with --value after the owner confirms");
    }
    if args.flag("remove_last") {
        return indie_remove_last(args, files, ident);
    }
    let Some(b) = files.bet(ident)? else {
        files.touch("indie")?;
        return indie_error(&no_bet(ident));
    };
    if !plain_map(&b) {
        return None;
    }
    clock_ok(files)?;
    match get(&b, "first_reading") {
        Some(Canon::Str(first)) if !first.is_empty() => {
            if careerbrew_teacher::today(&files.root).to_string() < *first {
                files.touch("indie")?;
                return indie_error(&format!("bet {ident}: first reading is due {first}"));
            }
        }
        Some(value) if !falsy(value) => return None,
        _ => {}
    }
    let show = ctx.business_visibility()?;
    let mut rows = files.readings()?;
    held(ident, &b, &rows)?;
    let reading = match take_reading(files, ident, &b, value, false)? {
        Ok(reading) => reading,
        Err(message) => {
            files.touch("indie")?;
            return indie_error(&message);
        }
    };
    if !save_reading(ctx, files, ident, &reading) {
        return indie_error(NOT_SAVED);
    }
    rows.push(reading.row(ident));
    let number = careerbrew_reports::py_repr(reading.value);
    if args.flag("json") {
        let mut out = format!(
            "{{\"bet\": {}, \"at\": {}",
            json_str(ident),
            json_str(&reading.at)
        );
        if show {
            out.push_str(&format!(", \"value\": {number}"));
        }
        out.push_str(&format!(", \"status\": {}}}\n", json_str(reading.status)));
        return ok(out, 0);
    }
    let shown = if show {
        format!(" ({number})")
    } else {
        String::new()
    };
    let hold = if held(ident, &b, &rows) == Some(true) {
        "; held until the owner decides"
    } else {
        ""
    };
    ok(format!("bet {ident}: {}{shown}{hold}\n", reading.status), 0)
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

/// `indie end`: today's agent time and owner asks per bet.
fn indie_end(args: &Parsed, ctx: &Ctx, files: &Files) -> Option<Outcome> {
    let mut hours: Vec<(String, f64)> = Vec::new();
    for item in args.list("hours") {
        let (name, value) = item.split_once('=').unwrap_or((item.as_str(), ""));
        let Some(value) = py_float(value) else {
            return indie_error("--hours looks like <bet>=<hours>, for example sidequest=1.5");
        };
        match hours.iter_mut().find(|(n, _)| n == name) {
            Some(entry) => entry.1 = value,
            None => hours.push((name.to_owned(), value)),
        }
    }
    clock_ok(files)?;
    let now = careerbrew_teacher::now_local(&files.root);
    let day = now.date_naive();
    let today = day.to_string();
    let bets: Vec<String> = files.bets()?.into_iter().map(|(id, _)| id).collect();
    let questions = careerbrew_workday::questions::records(&files.root, day).ok()?;
    let parse = careerbrew_vault::clock::aware_at;
    let mut windows = Vec::new();
    let listed = careerbrew_workday::work_session::listing(&files.root, true).ok()?;
    // (bet, hours, asks, the id of the newest session)
    let mut seen: Vec<(String, f64, usize, String)> = Vec::new();
    for s in &listed {
        let field = |key: &str| s.get(key).and_then(|v| v.as_str()).unwrap_or("");
        let project = field("project");
        if !bets.iter().any(|id| id == project) || field("day") != today {
            continue;
        }
        let start = parse(field("started"))?;
        let stop = match field("ended") {
            "" => now,
            ended => parse(ended)?,
        };
        let took = (stop - start).num_microseconds()? as f64 / 1e6 / 3600.0;
        let at = match seen.iter().position(|row| row.0 == project) {
            Some(at) => at,
            None => {
                seen.push((project.to_owned(), 0.0, 0, field("id").to_owned()));
                seen.len() - 1
            }
        };
        let step = careerbrew_workday::work_session::step_of(field("id"));
        seen[at].1 += took.clamp(0.0, MAX_SESSION_HOURS);
        windows.push((step, start, stop, at));
    }
    // A session ID can be reused. At a shared boundary the later start wins.
    for question in questions {
        let Some(step) = question.get("step").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(created) = question
            .get("createdAt")
            .and_then(|v| v.as_str())
            .and_then(parse)
        else {
            continue;
        };
        if let Some((_, _, _, at)) = windows
            .iter()
            .filter(|(id, start, stop, _)| id == step && *start <= created && created <= *stop)
            .max_by_key(|(_, start, _, _)| *start)
        {
            seen[*at].2 += 1;
        }
    }
    let mut planned: Vec<(String, f64, usize, String)> = Vec::new();
    for (ident, took, asks, session) in &seen {
        let typed = hours.iter().find(|(n, _)| n == ident).map(|(_, h)| *h);
        let took = typed.unwrap_or_else(|| took.min(MAX_SESSION_HOURS));
        planned.push((ident.clone(), took, *asks, session.clone()));
    }
    for (ident, value) in &hours {
        if !seen.iter().any(|row| row.0 == *ident) {
            planned.push((ident.clone(), *value, 0, String::new()));
        }
    }
    // Python writes row by row and stops at the first bad one.
    let mut records = Vec::new();
    let (mut sum, mut total_asks) = (0.0, 0);
    let mut problem = None;
    for (ident, value, asks, session) in planned {
        if !bets.contains(&ident) {
            problem = Some(no_bet(&ident));
            break;
        }
        if !value.is_finite() || !(0.0..=24.0).contains(&value) {
            problem = Some("hours is a number from 0 to 24".to_owned());
            break;
        }
        let value = careerbrew_reports::py_round(value, 2);
        sum += value;
        total_asks += asks;
        records.push(record(vec![
            ("id", Canon::Str(format!("{today}:{ident}"))),
            ("day", Canon::Str(today.clone())),
            ("bet", Canon::Str(ident)),
            ("hours", Canon::Float(value)),
            ("asks", Canon::Int(asks.into())),
            ("session", Canon::Str(session)),
        ]));
    }
    let path = files.root.join("indie/days.jsonl");
    let store = files.vault.store();
    store.read_jsonl(&path, false).ok()?;
    files.touch("indie")?;
    if !records.is_empty() {
        store.prepare_write_key().ok()?;
    }
    for (at, row) in records.iter().enumerate() {
        let saved = store.upsert_jsonl(
            &path,
            std::slice::from_ref(row),
            &["hours", "asks", "session"],
        );
        if saved.is_err() {
            if at == 0 {
                return None;
            }
            return indie_error(NOT_SAVED);
        }
    }
    if let Some(problem) = problem {
        return indie_error(&problem);
    }
    let count = records.len();
    let total = careerbrew_reports::py_round(sum, 2);
    // `sum([])` is the integer 0.
    let (hours, shown) = if records.is_empty() {
        (Canon::Int(0.into()), "0".to_owned())
    } else {
        (Canon::Float(total), careerbrew_reports::py_repr(total))
    };
    let _ = careerbrew_feed::emit(
        &ctx.root,
        "indie.end",
        vec![
            ("bets", Canon::Int(count.into())),
            ("hours", hours),
            ("asks", Canon::Int(total_asks.into())),
        ],
    );
    if args.flag("json") {
        let mut items = Vec::new();
        for row in &records {
            let mut out = String::new();
            dump(row, &mut out)?;
            items.push(out);
        }
        return ok(format!("{{\"days\": [{}]}}\n", items.join(", ")), 0);
    }
    ok(
        format!(
            "indie day recorded: {count} bet(s), {shown} agent-hour(s), {total_asks} ask(s); next: careerbrew indie review\n"
        ),
        0,
    )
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

/// `indie.progress()` as JSON, for the `indie run` plan.
pub(super) fn progress(root: &std::path::Path) -> Option<String> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let files = Files {
        root: root.to_path_buf(),
        vault: &vault,
    };
    progress_with(&files, None, None).and_then(|p| progress_json(&p))
}

fn indie_goal(args: &Parsed, files: &Files) -> Option<Outcome> {
    // The web form also sends confirmation when it only asks for progress.
    let confirmed = args.flag("yes");
    let mut saved = None;
    if let Some(monthly) = float_arg(args, "monthly")? {
        if !confirmed {
            return indie_error("pass --yes with --monthly after the owner confirms");
        }
        if !monthly.is_finite() || monthly <= 0.0 {
            return indie_error("the monthly income target is a number above 0");
        }
        let by = args.text("by").unwrap_or("");
        if !by.is_empty() && py_day(by).is_none() {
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
    let saved = match saved {
        Some(goal) => Some(crate::pyyaml::safe_dump(&goal)?),
        None => None,
    };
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
            .write_text(&files.root.join("indie/goal.yaml"), &goal)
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

/// `date.fromisoformat(text)`: the calendar day, extended or basic, and the
/// week forms with or without a day of the week.
fn py_day(text: &str) -> Option<chrono::NaiveDate> {
    let shape: String = text
        .chars()
        .map(|c| if c.is_ascii_digit() { '0' } else { c })
        .collect();
    let number = |from: usize, to: usize| text[from..to].parse::<u32>().ok();
    let year = || {
        number(0, 4)
            .filter(|year| *year > 0)
            .map(|year| year as i32)
    };
    let week = |w: usize, day: Option<usize>| {
        let day = match day {
            Some(at) => number(at, at + 1)?,
            None => 1,
        };
        let day = chrono::Weekday::try_from(u8::try_from(day.checked_sub(1)?).ok()?).ok()?;
        chrono::NaiveDate::from_isoywd_opt(year()?, number(w, w + 2)?, day)
    };
    let calendar = |month: usize, day: usize| {
        chrono::NaiveDate::from_ymd_opt(year()?, number(month, month + 2)?, number(day, day + 2)?)
    };
    match shape.as_str() {
        "0000-00-00" => calendar(5, 8),
        "00000000" => calendar(4, 6),
        "0000-W00" => week(6, None),
        "0000-W00-0" => week(6, Some(9)),
        "0000W00" => week(5, None),
        "0000W000" => week(5, Some(7)),
        _ => None,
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
    let confirmed = args.flag("yes");
    let mut added = None;
    if let Some(amount) = float_arg(args, "amount")? {
        if !confirmed {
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

/// `--lesson`: whether it names a lesson of `peer`, as the pattern that
/// reads `- [<lesson>]` does. None for a digit of another script.
fn lesson_ok(lesson: &str, peer: &str) -> Option<bool> {
    let Some(rest) = lesson.strip_prefix(&format!("L-{peer}-")) else {
        return Some(false);
    };
    let after = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    if after.starts_with(|c: char| !c.is_ascii() && c.is_numeric()) {
        return None;
    }
    if after.len() == rest.len() {
        return Some(false);
    }
    if after.is_empty() {
        return Some(true);
    }
    if !after.starts_with(']') {
        return Some(false);
    }
    (!after.contains('\n')).then_some(true)
}

/// `peers.start` after its checks: measure the baseline, append the trial.
fn start_trial(
    ctx: &Ctx,
    files: &Files,
    args: &Parsed,
    rows: &[Canon],
    (side, change, metric, lesson): (&str, &str, &str, &str),
) -> Option<Outcome> {
    clock_ok(files)?;
    let baseline = super::rust28b2::measure(ctx, side, metric, 14)?;
    let number = rows
        .iter()
        .filter(|row| text(row, "side") == Some(side))
        .count()
        + 1;
    let ident = format!("x-{side}-{number}");
    let row = record(vec![
        ("id", Canon::Str(ident.clone())),
        ("side", Canon::Str(side.into())),
        ("change", Canon::Str(change.into())),
        ("metric", Canon::Str(metric.into())),
        ("lesson", Canon::Str(lesson.into())),
        ("started", Canon::Str(stamp_now(files))),
        ("baseline", baseline.map_or(Canon::Null, Canon::Float)),
        ("closed", Canon::Str(String::new())),
        ("value", Canon::Null),
        ("verdict", Canon::Str(String::new())),
    ]);
    let stdout = if args.flag("json") {
        let mut out = String::new();
        dump(&row, &mut out)?;
        out.push('\n');
        out
    } else {
        format!(
            "trial {ident} started on {metric} (baseline {}); close it after 3 day(s) or more: careerbrew peer experiment --side {side} --close\n",
            baseline.map_or("no-data".to_owned(), careerbrew_reports::py_repr)
        )
    };
    files.touch("peer")?;
    let store = files.vault.store();
    store.prepare_write_key().ok()?;
    store
        .append_jsonl(&files.root.join("peer/experiments.jsonl"), &[row])
        .ok()?;
    emit_counts(
        ctx,
        "peer.experiment",
        &[("closed", 0), ("keep", 0), ("started", 1)],
    );
    ok(stdout, 0)
}

/// `peers.verdict`: KEEP or REVERT needs a 10% move.
fn verdict(metric: &str, baseline: Option<f64>, value: Option<f64>) -> &'static str {
    let (Some(baseline), Some(value)) = (baseline, value) else {
        return "NO-DATA";
    };
    let sign = if metric == "outcomes_per_week" {
        1.0
    } else {
        -1.0
    };
    if baseline == 0.0 {
        return if value == 0.0 {
            "NEUTRAL"
        } else if value * sign > 0.0 {
            "KEEP"
        } else {
            "REVERT"
        };
    }
    let better = (value - baseline) / baseline * sign;
    if better >= 0.10 {
        "KEEP"
    } else if better <= -0.10 {
        "REVERT"
    } else {
        "NEUTRAL"
    }
}

/// `peers.close` for a trial that ran long enough.
fn close_trial(
    ctx: &Ctx,
    files: &Files,
    args: &Parsed,
    cur: &Canon,
    side: &str,
    ran: i64,
) -> Option<Outcome> {
    let metric = text(cur, "metric")?;
    let before = get(cur, "baseline")?;
    let baseline = match before {
        Canon::Null => None,
        value => Some(number(value)?),
    };
    let value = super::rust28b2::measure(ctx, side, metric, ran)?;
    let outcome = verdict(metric, baseline, value);
    let mut done = cur.clone();
    set_key(&mut done, "closed", Canon::Str(stamp_now(files)));
    set_key(&mut done, "value", value.map_or(Canon::Null, Canon::Float));
    set_key(&mut done, "verdict", Canon::Str(outcome.into()));
    let shown = value.map_or("None".to_owned(), careerbrew_reports::py_repr);
    let was = py_str(Some(before))?;
    let change = text(&done, "change")?;
    let numbers = format!("(metric {metric}: {was} -> {shown}, {outcome})");
    let tried = match get(&done, "lesson") {
        Some(Canon::Str(lesson)) => lesson.clone(),
        _ => return None,
    };
    let body = if outcome == "NO-DATA" {
        String::new()
    } else if !tried.is_empty() {
        let word = if outcome == "KEEP" {
            "adopted"
        } else {
            "declined"
        };
        format!("{word}: {change} {numbers}")
    } else if outcome == "KEEP" {
        format!("{change} {numbers}")
    } else {
        String::new()
    };
    let write = if body.is_empty() {
        String::new()
    } else if tried.is_empty() {
        let next = super::rust28b2::next_lesson(side)?;
        format!("- [L-{side}-{next}] {body}")
    } else {
        format!("- [{tried}] {body}")
    };
    let ident = text(&done, "id")?;
    let stdout = if args.flag("json") {
        let mut report = done.clone();
        set_key(&mut report, "write", Canon::Str(write));
        let mut out = String::new();
        dump(&report, &mut out)?;
        out.push('\n');
        out
    } else {
        let next = if !write.is_empty() {
            format!(
                "add to skills/careerbrew-{}/LESSONS.md by pull request: {write}",
                if side == "indie" { "indie" } else { "work-day" }
            )
        } else if outcome == "NO-DATA" {
            "no data: neither adopted nor declined".to_owned()
        } else {
            "nothing to keep: undo the change".to_owned()
        };
        format!("trial {ident}: {outcome} ({metric}: {was} -> {shown})\n  {next}\n")
    };
    files.touch("peer")?;
    let store = files.vault.store();
    store.prepare_write_key().ok()?;
    store
        .upsert_jsonl(
            &files.root.join("peer/experiments.jsonl"),
            std::slice::from_ref(&done),
            &["closed", "value", "verdict"],
        )
        .ok()?;
    emit_counts(
        ctx,
        "peer.experiment",
        &[
            ("closed", 1),
            ("keep", usize::from(outcome == "KEEP")),
            ("started", 0),
        ],
    );
    ok(stdout, 0)
}

fn peer_experiment(args: &Parsed, ctx: &Ctx, files: &Files) -> Option<Outcome> {
    let side = args.text("side");
    if let Some(change) = args.text("start").filter(|start| !start.is_empty()) {
        let (Some(side), Some(metric)) = (side, args.text("metric").filter(|m| !m.is_empty()))
        else {
            return peer_error("--start needs --side and --metric");
        };
        let metrics = SIDES.iter().find(|(name, _)| *name == side)?.1;
        // Python also splits at these four control characters.
        let change = change
            .split(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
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
        return start_trial(ctx, files, args, &rows, (side, &change, metric, lesson));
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
        return close_trial(ctx, files, args, cur, side, ran);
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
    careerbrew_vault::checkout::program().join("knowledge")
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

/// The `LadderError` of `promo.validate_ladder(data)`; None when it raises
/// none, or for a form not checked here.
pub(super) fn ladder_error(data: &Canon) -> Option<String> {
    let whole = || Some("a ladder needs id, levels, and competencies".to_owned());
    if !matches!(data, Canon::Map(_)) {
        return whole();
    }
    if ["id", "levels", "competencies"]
        .iter()
        .any(|key| get(data, key).is_none_or(falsy))
    {
        return whole();
    }
    let (Some(Canon::List(levels)), Some(Canon::List(comps))) =
        (get(data, "levels"), get(data, "competencies"))
    else {
        return None;
    };
    for c in comps {
        if !plain_map(c) {
            return None;
        }
        // `c.get('id', '?')`.
        let id = match get(c, "id") {
            None => "?".to_owned(),
            Some(Canon::Str(id)) => id.clone(),
            Some(Canon::Int(id)) => id.to_string(),
            Some(_) => return None,
        };
        for key in ["id", "name", "weight", "signals", "expect"] {
            if !has(c, key) {
                return Some(format!("competency {id} lacks `{key}`"));
            }
        }
        let expect = get(c, "expect").filter(|expect| plain_map(expect))?;
        let mut missing = Vec::new();
        for level in levels {
            let Canon::Str(level) = level else {
                return None;
            };
            if !has(expect, level) {
                missing.push(level.clone());
            }
        }
        if !missing.is_empty() {
            let missing = careerbrew_career::py::list_repr(&missing);
            return Some(format!(
                "competency {id} has no expectation for levels {missing}"
            ));
        }
        for key in ["descriptions", "examples"] {
            if get(c, key).is_some_and(|value| !matches!(value, Canon::Map(_))) {
                return Some(format!(
                    "competency {id}: `{key}` must map a level to its text"
                ));
            }
        }
    }
    None
}

/// The error of the first plugin or user ladder that Python refuses, when
/// every ladder before it is one this command reads. `promo.ladders()` reads
/// them all before any write.
fn refused_ladder(files: &Files, plugins: &[Installed]) -> Option<String> {
    let user = listed(&files.root.join("ladders"), true)?;
    let plugged = plugin_resources(plugins, "ladders")?;
    let found = plugged.into_iter().map(|(_, path)| path).chain(user);
    for path in found {
        let data = read_yaml_or_empty(files, &path)?;
        if let Some(message) = ladder_error(&data) {
            return Some(message);
        }
        ladder_ok(&data)?;
        // A mixed-key map fails during snapshot sorting, before any pivot.
        if input_hash(&data).is_none() {
            let file = path.strip_prefix(&files.root).ok()?.to_str()?;
            return ladder_damage(files, file, &data, None);
        }
    }
    None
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
    /// The file as a sentence names it.
    file: String,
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
        let file = path.strip_prefix(&files.root).unwrap_or(&path);
        let file = file.to_string_lossy().into_owned();
        out.records.insert(
            id.clone(),
            Ladder {
                levels,
                data,
                origin,
                file,
            },
        );
    }
    Some(out)
}

struct PromotionReplan {
    assessment: careerbrew_career::promo::Assessment,
    path: PathBuf,
    plan: DayRecord,
}

/// What `planner.build` saves after a replan.
enum DayRecord {
    /// A home with nothing to plan.
    Empty(String),
    /// The full plan, as `day plan` builds it.
    Full {
        record: Canon,
        meetings: usize,
        tasks: usize,
        notes: Vec<String>,
    },
}

struct LadderPivot {
    action: String,
    replan: Option<PromotionReplan>,
    /// The exit code, and a sentence that names the file or setting to fix.
    /// With it the run stops before its first write.
    stop: Option<(i32, String)>,
}

impl LadderPivot {
    fn stop(message: String) -> Self {
        Self::ended(2, message)
    }

    /// Python runs here and damages a file it reads, so careerbrew refuses.
    fn refuse(message: String) -> Self {
        Self::ended(1, message)
    }

    fn ended(code: i32, message: String) -> Self {
        Self {
            action: String::new(),
            replan: None,
            stop: Some((code, message)),
        }
    }
}

/// Resolve the ladder error or prepare both promotion writes before saving
/// the new snapshot. None hands the whole invocation to Python.
fn ladder_pivot(
    ctx: &Ctx,
    files: &Files,
    ladders: &Ladders,
    also: &dyn Fn(&str) -> bool,
) -> Option<LadderPivot> {
    // `config.workflow_settings()`: `read_yaml(settings, {}) or {}` over
    // the team layers.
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
    let team = if ctx.plugins_present() {
        ctx.team_layers()?
    } else {
        Default::default()
    };
    let pick = |key: &str, default: &'static str| match get(&settings, key)
        .or_else(|| team.get(key).map(|(value, _)| value))
    {
        None => Some(default),
        Some(Canon::Str(text)) => Some(text.as_str()),
        Some(_) => None,
    };
    let ladder = pick("ladder", "generic-swe")?;
    let level = pick("target_level", "senior")?;
    // Python prints these with `str` and `repr`: keep to text both write
    // the same way.
    let printable = |text: &str| {
        text.chars()
            .all(|c| (' '..='~').contains(&c) || c.is_alphanumeric())
    };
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
            return prepare_replan(ctx, files, ladder, level, record, also);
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
        stop: None,
    })
}

fn strings_only(value: &Canon) -> bool {
    matches!(value, Canon::List(items) if items.iter().all(|item| matches!(item, Canon::Str(_))))
}

/// Python's `float` of a ladder number, or of its text.
fn py_number(value: &serde_json::Value) -> Option<f64> {
    use serde_json::Value;
    match value {
        Value::Bool(on) => Some(f64::from(u8::from(*on))),
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
    .filter(|number| number.is_finite())
}

/// False when a number anywhere in `value` is `.nan` or `.inf`.
fn finite(value: &Canon) -> bool {
    match value {
        Canon::Float(number) => number.is_finite(),
        Canon::List(items) => items.iter().all(finite),
        Canon::Map(pairs) => pairs
            .iter()
            .all(|(key, value)| finite(key) && finite(value)),
        _ => true,
    }
}

/// True when an unquoted date or date-time is anywhere in `value`.
fn dated(value: &Canon) -> bool {
    match value {
        Canon::Date(_) | Canon::DateTime(_) => true,
        Canon::List(items) => items.iter().any(dated),
        Canon::Map(pairs) => pairs.iter().any(|(key, value)| dated(key) || dated(value)),
        _ => false,
    }
}

/// The snapshot sorts numeric keys with Python comparisons. The document
/// prints the same dict in insertion order, keeping the first key and last
/// value for equal keys such as true, 1 and 1.0.
fn printed(value: &Canon) -> Option<String> {
    use careerbrew_career::py;
    use careerbrew_purevec::hash::{typed, PyValue};
    fn repr(value: &PyValue) -> Option<String> {
        Some(match value {
            PyValue::None => "None".into(),
            PyValue::Bool(true) => "True".into(),
            PyValue::Bool(false) => "False".into(),
            PyValue::Int(n) => n.clone(),
            PyValue::Float(n) => py::float_repr(*n),
            PyValue::Str(s) => py::repr(s),
            PyValue::Text(_) => return None,
            PyValue::List(items) => {
                let values = items.iter().map(repr).collect::<Option<Vec<_>>>()?;
                format!("[{}]", values.join(", "))
            }
            PyValue::Map(pairs) => {
                let entries = pairs
                    .iter()
                    .map(|(k, v)| Some(format!("{}: {}", repr(k)?, repr(v)?)))
                    .collect::<Option<Vec<_>>>()?;
                format!("{{{}}}", entries.join(", "))
            }
        })
    }
    match typed(&value.to_json()).ok()? {
        PyValue::Str(text) | PyValue::Text(text) => Some(text),
        other => repr(&other),
    }
}

/// The ladder as the document and assessor read it: each field Python accepts
/// in another form is written as text or a number. `Err(Some(field))` is a
/// form Python stops on (work/promo.py:42, :93, :107, :109, :120, :186);
/// `Err(None)` is one Python may read, so it keeps the home. With no evidence
/// (`unused`) Python reads no signal.
fn document_ladder(
    record: &Ladder,
    level: &str,
    unused: bool,
) -> std::result::Result<serde_json::Value, Option<&'static str>> {
    use careerbrew_setup::value::from_canon;
    use serde_json::{json, Value};
    let falsy = |value: &Value| !careerbrew_career::truthy(Some(value));
    // `int` and `float` stop on these.
    let no_number =
        |value: &Value| matches!(value, Value::Null | Value::Array(_) | Value::Object(_));
    // JSON has no `.nan` or `.inf`, which Python computes with.
    if !finite(&record.data) {
        return Err(None);
    }
    let mut data = from_canon(&record.data);
    if let Some(months) = data.get_mut("window_months") {
        // `int(value)`.
        let whole = match &*months {
            Value::String(text) => text.trim().parse::<i64>().ok(),
            other => py_number(other).map(|number| number as i64),
        };
        let whole = whole.filter(|n| (-100_000..=100_000).contains(n));
        let Some(whole) = whole else {
            return Err(no_number(months).then_some("window_months"));
        };
        *months = json!(whole);
    }
    let comps = data
        .get_mut("competencies")
        .and_then(Value::as_array_mut)
        .ok_or(None)?;
    // What Python prints comes from the ladder as YAML gave it, where each key
    // keeps its kind and order.
    let Some(Canon::List(written)) = get(&record.data, "competencies") else {
        return Err(None);
    };
    for (comp, raw) in comps.iter_mut().zip(written) {
        let comp = comp.as_object_mut().ok_or(None)?;
        // Keep the original numeric spelling in the document and gap action.
        if let Some(Canon::Float(id)) = get(raw, "id") {
            comp.insert("id".into(), json!(careerbrew_career::py::float_repr(*id)));
        }
        // Dates in guidance print as text. Other fields use typed operations.
        for key in ["id", "name", "weight", "signals", "expect", "effort"] {
            if get(raw, key).is_some_and(dated) {
                return Err(None);
            }
        }
        if !comp
            .get("id")
            .is_some_and(|id| id.is_string() || id.is_i64())
            || !comp.get("name").is_some_and(Value::is_string)
        {
            return Err(None);
        }
        match comp.get("weight") {
            Some(Value::Bool(on)) => {
                let weight = u8::from(*on);
                comp.insert("weight".into(), json!(weight));
            }
            Some(value @ Value::Number(_)) if py_number(value).is_some() => {}
            Some(Value::Number(_)) | None => return Err(None),
            Some(_) => return Err(Some("weight")),
        }
        let need = comp.get("expect").and_then(|expect| expect.get(level));
        let need = need.ok_or(None)?;
        let need = py_number(need).ok_or_else(|| no_number(need).then_some("expect"))?;
        comp.insert("expect".into(), json!({ level: need }));
        if let Some(effort) = comp.get("effort") {
            let number = py_number(effort).ok_or_else(|| no_number(effort).then_some("effort"))?;
            // Python divides by it.
            if number == 0.0 {
                return Err(Some("effort"));
            }
            comp.insert("effort".into(), json!(number));
        }
        if let Some(how) = get(raw, "how_to_close") {
            let how = printed(how).ok_or(None)?;
            comp.insert("how_to_close".into(), json!(how));
        }
        if unused {
            comp.insert("signals".into(), json!({}));
        }
        let signals = comp
            .get_mut("signals")
            .and_then(Value::as_object_mut)
            .ok_or(None)?;
        for key in ["tags", "keywords"] {
            let Some(words) = signals.get_mut(key) else {
                continue;
            };
            match words {
                // `set(text)` and `for k in text` take each character.
                Value::String(text) => {
                    *words = json!(text.chars().map(String::from).collect::<Vec<_>>());
                }
                // A tag that is not text matches no tag.
                Value::Array(list) if key == "tags" => {
                    if list.iter().any(|v| v.is_array() || v.is_object()) {
                        return Err(None);
                    }
                    list.retain(Value::is_string);
                }
                Value::Array(list) if list.iter().all(Value::is_string) => {}
                _ => return Err(None),
            }
        }
        if let Some(descriptions) = comp.get_mut("descriptions") {
            let map = descriptions.as_object_mut().ok_or(Some("descriptions"))?;
            // A level written as a number is another key to Python.
            let raw = get(raw, "descriptions").and_then(|all| get(all, level));
            match map.get(level) {
                Some(value) if falsy(value) || raw.is_none() => {
                    map.remove(level);
                }
                Some(_) => {
                    let text = raw.and_then(printed).ok_or(None)?;
                    map.insert(level.to_owned(), json!(text));
                }
                None => {}
            }
        }
        if let Some(examples) = comp.get_mut("examples") {
            let map = examples.as_object_mut().ok_or(Some("examples"))?;
            let raw = get(raw, "examples").and_then(|all| get(all, level));
            if raw.is_none() || map.get(level).is_some_and(falsy) {
                map.remove(level);
            }
            if let Some(shown) = map.get_mut(level) {
                let shown = shown.as_object_mut().ok_or(Some("examples"))?;
                shown.retain(|_, value| !falsy(value));
                for key in ["looks_like", "doesnt_look_like"] {
                    if matches!(
                        raw.and_then(|entry| get(entry, key)),
                        Some(Canon::Date(_) | Canon::DateTime(_))
                    ) {
                        // A bare date cannot be iterated as a list of examples.
                        return Err(Some("examples"));
                    }
                    match shown.get_mut(key) {
                        None | Some(Value::String(_)) => {}
                        Some(Value::Array(list)) => {
                            let Some(Canon::List(written)) = raw.and_then(|raw| get(raw, key))
                            else {
                                return Err(None);
                            };
                            for (item, raw) in list.iter_mut().zip(written) {
                                *item = json!(printed(raw).ok_or(None)?);
                            }
                        }
                        // Python walks the keys of a mapping.
                        Some(Value::Object(_)) => return Err(None),
                        Some(_) => return Err(Some("examples")),
                    }
                }
            }
        }
    }
    data["origin"] = record.origin.as_str().into();
    Ok(data)
}

fn ladder_damage(
    files: &Files,
    file: &str,
    data: &Canon,
    target: Option<(&str, &str)>,
) -> Option<String> {
    use careerbrew_vault::damaged::{line_of, message};
    let bad = |path: &[&str], key: &str| {
        let text = files
            .vault
            .store()
            .read_record(&files.root.join(file), false)
            .ok()
            .flatten()
            .and_then(|(bytes, sealed)| {
                if sealed {
                    None
                } else {
                    String::from_utf8(bytes).ok()
                }
            });
        let place = text
            .and_then(|s| line_of(&s, "yaml", path))
            .map_or_else(|| format!("item 1, key {key}"), |n| format!("line {n}"));
        message(
            file,
            &place,
            &format!("invalid ladder field {key}"),
            "restore it from a backup",
        )
    };
    if let Some((ladder, level)) = target {
        if ladder.split('/').any(|part| part == "..") {
            return Some(bad(&["id"], "id"));
        }
        if level.split('/').any(|part| part == "..") {
            return Some(bad(&["levels"], "levels"));
        }
    }
    let Canon::List(comps) = get(data, "competencies")? else {
        return None;
    };
    for (index, comp) in comps.iter().enumerate() {
        for key in [
            "id",
            "name",
            "weight",
            "signals",
            "expect",
            "effort",
            "how_to_close",
            "descriptions",
            "examples",
        ] {
            let Some(value) = get(comp, key) else {
                continue;
            };
            if !finite(value) || (target.is_none() && input_hash(value).is_none()) {
                return Some(bad(&["competencies", &index.to_string(), key], key));
            }
        }
    }
    None
}

fn mixed_gap_error(
    gaps: &[careerbrew_career::promo::Row],
    record: &Ladder,
    command: &str,
) -> Option<String> {
    // Python cannot sort a number against a text.
    gaps
        .windows(2)
        .any(|w| w[0].priority == w[1].priority && w[0].number.is_some() != w[1].number.is_some()).then(|| format!(
            "{} gives a number id and a text id to competencies of equal priority, so write every id the same way and run `careerbrew {command}` again",
            record.file
        ))
}

fn prepare_replan(
    ctx: &Ctx,
    files: &Files,
    ladder: &str,
    level: &str,
    record: &Ladder,
    also: &dyn Fn(&str) -> bool,
) -> Option<LadderPivot> {
    use careerbrew_career::promo;

    // Both names become part of the document's path. Python makes the folders
    // a `/` names, and stops on a part over 255 bytes after it asked the model.
    let document = format!("out/promo-{ladder}-{level}.md");
    if let Some(message) = ladder_damage(files, &record.file, &record.data, Some((ladder, level))) {
        return Some(LadderPivot::refuse(message));
    }
    if document.split('/').any(|part| part.len() > 255) {
        return Some(LadderPivot::stop(format!(
            "the ladder or level name `{ladder}` or `{level}` is too long for a file name, so rename it in {} and settings.yaml, then run `careerbrew changes` again",
            record.file
        )));
    }
    let today = super::rust28c::wall_day(super::rust28c::wall_now(ctx)?);
    let unread = [
        "work/board.jsonl".to_owned(),
        "work/.board.jsonl.lock".to_owned(),
        "work/sessions.json".to_owned(),
        "day/inbox.json".to_owned(),
        format!("day/handoff-{today}.json"),
        format!("day/pm-shown-{today}.json"),
    ];
    let related = |rel: &str| {
        also(rel)
            // `planner.build` never opens these.
            || unread.iter().any(|name| name == rel)
            // `work promo` writes a document and a chart page for each level.
            || (rel.starts_with("out/promo-") && (rel.ends_with(".md") || rel.ends_with(".html")))
            || rel.starts_with("research/pages/")
            || matches!(rel, "jobs/strategy.json" | "prep/stale.json")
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
    // Python stops when `out` is a file or a broken link (paths.py:35). It
    // may serve another odd output, so that stays with it.
    let out = files.root.join("out");
    let folder = out.metadata().map(|meta| meta.is_dir());
    let blocked = match &folder {
        Ok(is_folder) => !is_folder,
        Err(error) => {
            error.kind() == std::io::ErrorKind::NotFound && out.symlink_metadata().is_ok()
        }
    };
    if blocked {
        return Some(LadderPivot::stop(
            "cannot write into out, so remove the file or broken link of that name in the data folder and run `careerbrew changes` again".to_owned(),
        ));
    }
    let yesterday = today.parse::<chrono::NaiveDate>().ok()?.pred_opt()?;
    let yesterday = format!("day/plan-{yesterday}.json");
    let plan_today = format!("day/plan-{today}.json");
    for (path, directory, allow_new) in [
        ("logs", true, false),
        (".metrics.jsonl.lock", false, false),
        ("logs/events.jsonl", false, false),
        (&document, false, true),
        ("metrics.jsonl", false, true),
        ("work/evidence.jsonl", false, true),
        ("goals.yaml", false, true),
        (&plan_today, false, true),
    ] {
        let target = files.root.join(path);
        if !(output_ok(&target, directory) || allow_new && links_to_new_file(&target)) {
            let name = if path == document {
                "out/promo-*.md"
            } else {
                path
            };
            return Some(LadderPivot::refuse(careerbrew_vault::damaged::message(
                name,
                "item 1, key output",
                "output link is broken or has the wrong file type",
                "remove the invalid link",
            )));
        }
    }
    let outputs = [
        document.as_str(),
        "metrics.jsonl",
        "work/evidence.jsonl",
        "goals.yaml",
        plan_today.as_str(),
        "logs/events.jsonl",
        "changes/snapshot.json",
        "changes/events.jsonl",
        "prep/stale.json",
    ];
    let inputs = [
        "work/tasks.yaml",
        careerbrew_day::loader::PROJECTS,
        careerbrew_day::loader::GOALS,
        "settings.yaml",
        careerbrew_day::meetings::FILE,
        "day/calendars.yaml",
        "work/sources.yaml",
        "work/connectors.yaml",
        plan_today.as_str(),
        yesterday.as_str(),
    ];
    if let Some((output, _)) = output_on_input(&files.root, &outputs[..4], &outputs[..4]) {
        let name = if output == document {
            "out/promo-*.md"
        } else {
            output
        };
        return Some(LadderPivot::refuse(careerbrew_vault::damaged::message(
            name,
            "item 1, key output",
            "two outputs share a file",
            "give each output a separate file",
        )));
    }
    if let Some((output, input)) = output_on_input(&files.root, &outputs, &inputs) {
        let name = if output == document {
            "out/promo-*.md"
        } else {
            output
        };
        return Some(LadderPivot::refuse(careerbrew_vault::damaged::message(
            name,
            "item 1, key output",
            &format!("output shares a file with {input}"),
            "remove the output link",
        )));
    }
    if let Some(message) = super::rust28c::replan_damage(&files.vault.store(), &files.root, &today)
    {
        return Some(LadderPivot::refuse(message));
    }
    let words = goal_words(files)?;
    let unused = files.jsonl("work/evidence.jsonl")?.is_empty();
    match document_ladder(record, level, unused) {
        Ok(_) => {}
        Err(None) => return None,
        Err(Some(field)) => {
            return Some(LadderPivot::stop(format!(
                "{} writes `{field}` in a form careerbrew cannot use, so correct it and run `careerbrew changes` again",
                record.file
            )));
        }
    }
    let assessment = assessed(ctx, files, ladder, level, record, &words)?;
    let gaps = promo::gaps(&assessment);
    if let Some(message) = mixed_gap_error(&gaps, record, "changes") {
        return Some(LadderPivot::stop(message));
    }
    // Everything the model call needs, checked while the run can still hand
    // over. In a plugin home, a business route to another machine without a
    // grant goes to Python, which refuses it.
    if std::env::var("CAREERBREW_LLM").as_deref() != Ok("off") {
        if ctx.plugins_present() && promo_route_stop()?.is_some() {
            return None;
        }
        promo::summary_prompt(&assessment)?;
        careerbrew_voice::models::set_config_dir(Some(super::unowned::repo_root()?.join("config")));
        careerbrew_voice::models::allowed_routes("business").ok()?;
    }
    // Last: the full planner reads the calendar and Outlook, which a
    // hand-over after it would make Python read again.
    let (path, plan) = if let Some(plan) = full_plan(ctx, &related) {
        plan
    } else if super::rust16::has_planner_inputs(ctx) {
        // A saved day file that Python stops on is named.
        let command = super::rust28c::DayCommand::Plan;
        // None: Python reads the home, or may; it keeps it.
        let stopped = super::rust28c::day_input_stop(ctx, &today, command)??;
        let message = stopped.stderr.trim();
        return Some(LadderPivot::stop(
            message
                .strip_prefix("error: ")
                .unwrap_or(message)
                .to_owned(),
        ));
    } else {
        // The rows this pivot appends measure coverage, so they do not
        // affect the empty plan's estimate calibration.
        if files
            .jsonl("metrics.jsonl")?
            .iter()
            .any(|row| !plain_map(row) || text(row, "metric") == Some("estimate_ratio"))
        {
            return None;
        }
        let (path, plan) = super::rust16::prepare_promotion_plan(ctx, &related)?;
        (path, DayRecord::Empty(plan))
    };
    let top = gaps.first().map_or("none", |gap| &gap.id);
    Some(LadderPivot {
        action: format!("promotion case re-assessed; top gap now {top}; today's plan rebuilt"),
        replan: Some(PromotionReplan {
            assessment,
            path,
            plan,
        }),
        stop: None,
    })
}

/// `planner.build` for a home with tasks, goals, meetings or a calendar.
fn full_plan(ctx: &Ctx, related: &dyn Fn(&str) -> bool) -> Option<(PathBuf, DayRecord)> {
    // Beside the files of the promotion case, the shared rule of the day
    // commands decides which files may be there (#1835).
    let also = |rel: &str| related(rel) || super::rust15::shared_home_file(&ctx.root, rel);
    // As `day plan`: a saved file with a shape the app does not write goes to Python.
    let today = super::rust28c::wall_day(super::rust28c::wall_now(ctx)?);
    super::rust28c::day_inputs_ok(&ctx.root, &today)?;
    let plan = super::rust28c::replan_task_plan(ctx, &also)?;
    let record = careerbrew_projects::checks::add_to_plan(plan.record, &ctx.root, &plan.day)?;
    let data = careerbrew_setup::value::from_canon(&record);
    let meetings = data["meetings"].as_array()?.len();
    let tasks = data["schedule"].as_array()?.len();
    let notes = data["calendar_errors"]
        .as_array()?
        .iter()
        .filter_map(|note| note.as_str().map(str::to_owned))
        .collect();
    let path = ctx.root.join(format!("day/plan-{}.json", plan.day));
    file_or_new(&path).then_some((
        path,
        DayRecord::Full {
            record,
            meetings,
            tasks,
            notes,
        },
    ))
}

/// `models.complete` and `promo.write_doc`, then `planner.build`'s save. Err
/// holds the class of the exception Python raises on the model's reply.
fn replan_once(
    ctx: &Ctx,
    store: &careerbrew_vault::store::Store<'_>,
    replan: &PromotionReplan,
) -> std::result::Result<(), Option<String>> {
    use super::rust28c::{calendar_note_events, emit, plan_event, F};
    use careerbrew_career::promo;
    let a = &replan.assessment;
    let (summary, route) = match promo_summary(a) {
        Some(Ok(summary)) => summary,
        Some(Err(class)) => return Err(Some(class)),
        None => return Err(None),
    };
    let out = ctx.root.join("out");
    let document = out.join(format!("promo-{}-{}.md", a.ladder, a.level));
    // A `/` in a name is a folder, as `paths.sub` makes it.
    std::fs::create_dir_all(document.parent().unwrap_or(&out)).map_err(|_| None)?;
    let proofs = careerbrew_career::claims::load(store, &ctx.root);
    let text = promo::render_doc_in_zone(
        a,
        &summary,
        &route,
        proofs.as_deref(),
        Some(careerbrew_tutor::local_zone(&ctx.root)),
    );
    let text = careerbrew_career::claim_check::with_rating(store, &ctx.root, text);
    // Replans allow a checked symbolic link, including one to a new file.
    let target = careerbrew_vault::store::resolve(&document).ok_or(None)?;
    publish_promo(&target, &text).map_err(|_| None)?;
    promo::record_coverage(store, &ctx.root, a).map_err(|_| None)?;
    emit(
        ctx,
        "work.promo",
        &[("coverage", F::Float(a.overall)), ("status", F::S("ok"))],
    );
    match &replan.plan {
        DayRecord::Empty(text) => {
            store
                .write_text_if_changed(&replan.path, text)
                .map_err(|_| None)?;
            plan_event(ctx, 0, 0);
        }
        DayRecord::Full {
            record,
            meetings,
            tasks,
            notes,
        } => {
            super::rust16::replace_plan(store, &replan.path, record)
                .and_then(std::result::Result::ok)
                .ok_or(None)?;
            calendar_note_events(ctx, notes.iter().map(String::as_str));
            plan_event(ctx, *meetings, *tasks);
        }
    }
    Ok(())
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
    let data = document_ladder(record, level, evidence.is_empty()).ok()?;
    let at = super::rust18::py_now(ctx)?;
    let mut assessment = promo::assess_inputs(ladder, level, &at, &data, &evidence, words);
    // Gaps use an integer sort key. For a ladder with decimal ids, rank
    // numeric ids together without rounding large integers to f64. This
    // assessment only feeds the report. Its displayed ids stay unchanged.
    let Canon::List(comps) = get(&record.data, "competencies")? else {
        return None;
    };
    if comps
        .iter()
        .any(|c| matches!(get(c, "id"), Some(Canon::Float(_))))
    {
        use careerbrew_purevec::hash::{compare, typed};
        let mut ids = Vec::new();
        for (i, comp) in comps.iter().enumerate() {
            if let Some(id @ (Canon::Int(_) | Canon::Float(_))) = get(comp, "id") {
                ids.push((i, typed(&id.to_json()).ok()?));
            }
        }
        ids.sort_by(|a, b| compare(&a.1, &b.1).expect("finite numeric ids"));
        for (rank, (i, _)) in ids.into_iter().enumerate() {
            assessment.rows.get_mut(i)?.number = Some(rank as i64);
        }
    }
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

fn promo_output_mode(path: &Path) -> Result<Option<u32>, &'static str> {
    use std::os::unix::fs::MetadataExt;
    match path.symlink_metadata() {
        Ok(meta) if meta.is_symlink() || (meta.is_file() && meta.nlink() > 1) => {
            Err("is linked to another file. Remove the link and try again.")
        }
        Ok(meta) if meta.is_file() && !meta.permissions().readonly() => {
            Ok(Some(meta.mode() & 0o777))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err("needs a writable file. Check its permissions and try again."),
    }
}

/// Stage beside the destination so a stopped write leaves the old file intact.
fn publish_promo(path: &Path, text: &str) -> std::io::Result<()> {
    use std::fs::Permissions;
    use std::io::{ErrorKind, Write};
    use std::os::unix::fs::PermissionsExt;
    let mode =
        || promo_output_mode(path).map_err(|_| std::io::Error::from_raw_os_error(libc::EACCES));
    let before = mode()?;
    let mut builder = tempfile::Builder::new();
    if before.is_none() {
        // New outputs follow the same umask as a normal file creation.
        builder.permissions(Permissions::from_mode(0o666));
    }
    let mut staged = builder
        .tempfile_in(path.parent().ok_or(ErrorKind::InvalidInput)?)
        .map_err(|error| {
            // tempfile adds its own path. Report the destination and OS errno instead.
            if error.kind() == ErrorKind::PermissionDenied && error.raw_os_error().is_none() {
                std::io::Error::from_raw_os_error(libc::EACCES)
            } else {
                error
            }
        })?;
    staged.write_all(text.as_bytes())?;
    if mode()? != before {
        return Err(std::io::Error::from_raw_os_error(libc::EACCES));
    }
    if let Some(bits) = before {
        staged
            .as_file()
            .set_permissions(Permissions::from_mode(bits))?;
    }
    staged.persist(path).map_err(|error| error.error)?;
    Ok(())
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
    {
        return None;
    }
    for (name, path) in [("document", &document), ("chart", &chart)] {
        if let Err(reason) = promo_output_mode(path) {
            args.accept(&["show"]);
            promo_error_event(ctx, "permissionerror");
            return Some(stopped(&format!("The promotion {name} {reason}"), terms));
        }
    }
    files.jsonl("metrics.jsonl")?;
    let words = goal_words(&files)?;
    let assessment = assessed(ctx, &files, &ladder, &level, record, &words)?;
    let gaps = promo::gaps(&assessment);
    if let Some(message) = mixed_gap_error(&gaps, record, "work promo") {
        args.accept(&["show"]);
        return Some(stopped(&message, terms));
    }
    if ctx.plugins_present() {
        if let Some(stop) = promo_route_stop()? {
            return Some(stop);
        }
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let proofs = careerbrew_career::claims::load(&vault.store(), &ctx.root);
    // Every refusal comes before this line: once the model is asked, a
    // refusal would make Python ask it again.
    let (summary, route) = match promo_summary(&assessment)? {
        Ok(summary) => summary,
        // Python crashes here: a traceback, exit 1 and a `cli.error` row.
        Err(class) => {
            let class = class.to_ascii_lowercase();
            promo_error_event(ctx, &class);
            return Some(Outcome {
                stdout: String::new(),
                stderr: format!("error: the model gave no usable summary ({class})\n"),
                code: 1,
                emit_event: false,
            });
        }
    };

    let text = promo::render_doc_in_zone(
        &assessment,
        &summary,
        &route,
        proofs.as_deref(),
        Some(careerbrew_tutor::local_zone(&ctx.root)),
    );
    let text = careerbrew_career::claim_check::with_rating(&vault.store(), &ctx.root, text);
    let mut rep = Report::new(
        &format!("Promotion case: {level}"),
        &format!("Ladder {ladder} · coverage of the bar per competency"),
    );
    rep.kpis(&[
        ("overall coverage".into(), py::percent(assessment.overall)),
        ("gaps".into(), gaps.len().to_string()),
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
        if ctx.business_visibility()? {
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
        publish_promo(&document, &text).map_err(|e| (e, document.clone()))?;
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
        publish_promo(&chart, &rep.html()).map_err(|e| (e, chart.clone()))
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
pub(super) fn python_os_error(error: &std::io::Error, path: &Path) -> String {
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
        // A synthetic server can fail before complete() chooses the fixed
        // summary. Keep the class for the comparison, never the reply text.
        if let Some(class) = self.failed {
            if std::env::var_os("CAREERBREW_MODEL_SERVERS").is_some_and(|s| !s.is_empty()) {
                eprintln!("promo transport: {class}");
            }
        }
        reply
    }
}

/// A plugin run sends business text to a remote model only with a grant for
/// its host. Stops before the first write. None hands the run to Python.
fn promo_route_stop() -> Option<Option<Outcome>> {
    if std::env::var("CAREERBREW_LLM").as_deref() == Ok("off") {
        return Some(None);
    }
    careerbrew_voice::models::set_config_dir(Some(super::unowned::repo_root()?.join("config")));
    let routes = careerbrew_voice::models::allowed_routes("business").ok()?;
    Some(super::remote_routes(&routes)?.err().map(|problem| Outcome {
        stdout: String::new(),
        stderr: format!("error: {problem}\n"),
        code: 2,
        emit_event: false,
    }))
}

/// The `write_doc` summary: the business model route, else the fixed text.
/// None refuses, and only before a model is asked. Err holds the class of
/// the exception Python raises on the reply.
fn promo_summary(
    a: &careerbrew_career::promo::Assessment,
) -> Option<std::result::Result<(String, String), String>> {
    let fixed = careerbrew_career::promo::fallback_summary(a);
    if std::env::var("CAREERBREW_LLM").as_deref() == Ok("off") {
        return Some(Ok((fixed, "fallback".into())));
    }
    let prompt = careerbrew_career::promo::summary_prompt(a)?;
    careerbrew_voice::models::set_config_dir(Some(super::unowned::repo_root()?.join("config")));
    careerbrew_voice::models::allowed_routes("business").ok()?;
    let mut transport = Asked::default();
    let reply =
        careerbrew_voice::models::complete(&prompt, "business", &|| fixed.clone(), &mut transport);
    match reply {
        Ok((serde_json::Value::String(text), route)) => Some(Ok((text, route))),
        // `summary.strip()` on a reply that is not text.
        // No privacy refusal can follow a failed route here: business uses
        // private routes only, and `assert_clean` runs on the others.
        Ok(_) => Some(Err("AttributeError".into())),
        Err(_) if !transport.asked => None,
        // Python's case: the source cursor keeps it, and events lowercase it.
        Err(_) => Some(Err(transport.failed.unwrap_or("OSError").to_owned())),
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

/// The row kind of a changed, added or removed company (#2430).
const COMPANY: &str = "company";

/// One snapshot section: its key, its row kind and the ids hashed now.
type Section<'a> = (&'static str, &'static str, &'a [(String, String)]);

/// Sections follow `changes.check`: ladders, plugins, companies, then pages. In each,
/// new and changed entries follow knowledge order, then removals follow
/// snapshot order.
fn pivots<'a>(
    prev: &'a Canon,
    ladders: &'a Ladders,
    companies: &'a Companies,
    trees: &'a [(String, String)],
    pages: Option<&'a [(String, String)]>,
) -> Option<Vec<Pivot<'a>>> {
    let mut out = Vec::new();
    let sections: [Section<'a>; 4] = [
        ("ladders", "ladder", &ladders.hashes),
        ("plugins", "plugin", trees),
        ("companies", COMPANY, &companies.hashes),
        ("pages", "page", pages.unwrap_or_default()),
    ];
    for (key, kind, now) in sections {
        let section = get(prev, key);
        if section.is_some_and(|old| !plain_map(old)) {
            return None;
        }
        if kind == "page" && pages.is_none() {
            continue;
        }
        for (id, hash) in now {
            let change = match section.and_then(|old| get(old, id)) {
                Some(Canon::Str(have)) if have == hash => continue,
                Some(_) => "changed",
                // A first read of a page only joins the snapshot.
                None if kind == "page" => continue,
                None => "added",
            };
            let names = match kind {
                "page" => citing(companies, id)?,
                COMPANY => vec![company_name(id, companies.records.get(id)?)?],
                _ => Vec::new(),
            };
            out.push(Pivot {
                kind,
                id,
                change,
                names,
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
                "plugin" => {
                    if trees.iter().any(|(name, _)| name == id) {
                        continue;
                    }
                }
                COMPANY => {
                    if companies.records.contains_key(id) {
                        continue;
                    }
                }
                // A page read now is not removed.
                _ if now.iter().any(|(read, _)| read == id) => continue,
                _ => names = citing(companies, id)?,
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

/// `changes.companies_for_source`: the sorted names that cite `source`.
fn citing<'a>(companies: &'a Companies, source: &str) -> Option<Vec<&'a str>> {
    let mut names = Vec::new();
    for (id, data) in &companies.records {
        if cites(data, source)? {
            names.push(company_name(id, data)?);
        }
    }
    names.sort();
    Some(names)
}

/// Reject redirected output paths and paths with the wrong file type.
fn ordinary_output(path: &Path, directory: bool) -> bool {
    match path.symlink_metadata() {
        Ok(meta) if directory => meta.is_dir(),
        Ok(meta) => meta.is_file(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

/// An output of a replan may be a link to a file or folder of the right kind
/// (#2274). Python and the native writer treat it alike: a rewrite renames
/// over a file link, and an append goes into its target.
pub(super) fn output_ok(path: &Path, directory: bool) -> bool {
    match path.metadata() {
        Ok(meta) if directory => meta.is_dir(),
        Ok(meta) => meta.is_file(),
        Err(error) => {
            error.kind() == std::io::ErrorKind::NotFound && path.symlink_metadata().is_err()
        }
    }
}

/// The first output that is the same file as another file the planner reads.
fn output_on_input<'a>(
    root: &Path,
    outputs: &[&'a str],
    inputs: &[&'a str],
) -> Option<(&'a str, &'a str)> {
    // Compare shared documents and appended logs by device and inode.
    // Other outputs can safely replace a hard link.
    let inode = |rel: &str| {
        use std::os::unix::fs::MetadataExt;
        let meta = root.join(rel).metadata().ok()?;
        Some((meta.dev(), meta.ino()))
    };
    outputs.iter().find_map(|&output| {
        let end = landing(root, output)?;
        let check_links = output.ends_with(".md") || output.ends_with(".jsonl");
        let file = inode(output).filter(|_| check_links);
        inputs
            .iter()
            .find(|&&input| {
                input != output
                    && (file.is_some() && inode(input) == file
                        || landing(root, input).as_ref() == Some(&end))
            })
            .map(|&input| (output, input))
    })
}

/// Where a read or write of `rel` lands: through one link, in the real folder.
fn landing(root: &Path, rel: &str) -> Option<PathBuf> {
    let path = root.join(rel);
    let end = match std::fs::read_link(&path) {
        Ok(target) => path.parent().unwrap_or(root).join(target),
        Err(_) => path,
    };
    // Parts that are not there yet keep their names below the nearest folder
    // that is.
    end.ancestors().find_map(|base| {
        let real = base.canonicalize().ok()?;
        Some(real.join(end.strip_prefix(base).ok()?))
    })
}

fn file_or_new(path: &Path) -> bool {
    output_ok(path, false) || links_to_new_file(path)
}

/// A link to a file that is not there, in a folder that is.
pub(super) fn links_to_new_file(path: &Path) -> bool {
    std::fs::read_link(path).is_ok_and(|target| {
        let target = path.parent().unwrap_or(path).join(target);
        target.symlink_metadata().is_err() && target.parent().is_some_and(Path::is_dir)
    })
}

/// Why a pivot's writes stopped.
enum Stop {
    /// A failed write, or the class of the exception a model reply raises.
    Model(Option<String>),
    /// The snapshot did not advance. The watcher can retry the source.
    Retry(&'static str),
    Save,
}

impl From<careerbrew_vault::atomic::StoreError> for Stop {
    fn from(error: careerbrew_vault::atomic::StoreError) -> Self {
        match error {
            careerbrew_vault::atomic::StoreError::Io(error) => {
                Self::Retry(super::unowned::os_error_name(&error))
            }
            _ => Self::Save,
        }
    }
}

/// `changes.pivot` rebuilds the job strategy for these two kinds.
fn rebuilds(kind: &str) -> bool {
    matches!(kind, "company" | "page")
}

/// `changes.pivot` re-assesses the promotion case for these two kinds.
fn replans(kind: &str) -> bool {
    matches!(kind, "ladder" | "plugin")
}

/// One change `changes.check` found, with the action its pivot reports.
struct Found {
    kind: &'static str,
    id: String,
    change: &'static str,
    action: String,
    /// The companies whose prep the change marks stale.
    names: Vec<String>,
}

/// The pivots of one check: every dependency is resolved and nothing is
/// written yet.
pub(crate) struct Prepared {
    found: Vec<Found>,
    at: String,
    stdout: String,
    ladder: Option<LadderPivot>,
    strategy: Option<SaveStrategy>,
    /// The answer in place of every write.
    stop: Option<(i32, String)>,
}

type SaveStrategy = Box<dyn Fn(&Ctx, &careerbrew_vault::transfer::Context) -> Result<(), Stop>>;

fn prep_marks(store: &careerbrew_vault::store::Store<'_>, stale: &Path) -> Option<Canon> {
    let marks = store.read_json(stale, Canon::Null, false).ok()?;
    if falsy(&marks) {
        return Some(Canon::Map(Vec::new()));
    }
    plain_map(&marks).then_some(marks)
}

/// `also`: the files the caller serves besides the re-plan's own.
fn prepare_pivots(
    ctx: &Ctx,
    files: &Files,
    changes: Vec<Pivot<'_>>,
    ladders: &Ladders,
    prepared: Option<LadderPivot>,
    terms: &[String],
    also: &dyn Fn(&str) -> bool,
) -> Option<Prepared> {
    let strategy = if changes.iter().any(|c| rebuilds(c.kind)) {
        super::rust19::prepare_page_strategy(ctx, files.vault)?.map(|plan| {
            Box::new(
                move |ctx: &Ctx, vault: &careerbrew_vault::transfer::Context| {
                    plan.save(ctx, vault)?;
                    Ok(())
                },
            ) as SaveStrategy
        })
    } else {
        None
    };
    clock_ok(files)?;
    let at = careerbrew_tutor::stamp_at(careerbrew_tutor::now());
    let store = files.vault.store();
    let stale = files.root.join("prep/stale.json");
    let log = files.root.join("changes/events.jsonl");
    // The run's own folders and files may be links: Python writes through
    // them (#1995). A broken link or another kind of file stays with it.
    if ![
        ("changes", true),
        ("prep", true),
        ("prep/stale.json", false),
        ("changes/snapshot.json", false),
        ("changes/.events.jsonl.lock", false),
        ("changes/events.jsonl", false),
    ]
    .iter()
    .all(|(path, directory)| output_ok(&files.root.join(path), *directory))
    {
        return None;
    }
    if store.encryption_enabled() {
        // An encrypted append reads the previous log before rewriting it.
        careerbrew_vault::synthetic::key_for_data(&files.root, &files.vault.key_file, false)
            .ok()?;
        store.read_text(&log, None, false).ok()?;
    }
    if changes.iter().any(|c| !c.names.is_empty()) {
        prep_marks(&store, &stale)?;
    }
    let ladder = if changes.iter().any(|c| replans(c.kind)) {
        // A sealed replan reads settings with the key: a lost key refuses
        // here, before any read can create one.
        if files.vault.store().encryption_enabled() {
            careerbrew_vault::synthetic::key_for_data(&files.root, &files.vault.key_file, false)
                .ok()?;
        }
        // A run with pages built the plan before its first request: Python
        // reads the calendar once.
        match prepared {
            Some(pivot) => Some(pivot),
            None => Some(ladder_pivot(ctx, files, ladders, also)?),
        }
    } else {
        None
    };
    if let Some(stop) = ladder.as_ref().and_then(|pivot| pivot.stop.clone()) {
        return Some(Prepared::stopped(stop));
    }
    let mut stdout = String::new();
    let mut found = Vec::new();
    for Pivot {
        kind,
        id,
        change,
        names,
    } in changes
    {
        let action = match kind {
            kind if rebuilds(kind) => {
                let affected = if names.is_empty() {
                    "no company".to_owned()
                } else {
                    names.join(", ")
                };
                format!("job strategy rebuilt; prep marked stale for {affected}; re-check sources")
            }
            kind if replans(kind) => ladder.as_ref()?.action.clone(),
            _ => "noted".to_owned(),
        };
        stdout.push_str(&super::say_text(
            &format!("{change}: {kind} {id} -> {action}"),
            terms,
        ));
        found.push(Found {
            kind,
            id: id.to_owned(),
            change,
            action,
            names: names.into_iter().map(str::to_owned).collect(),
        });
    }
    Some(Prepared {
        found,
        at,
        stdout,
        ladder,
        strategy,
        stop: None,
    })
}

impl Prepared {
    fn stopped(message: (i32, String)) -> Self {
        Self {
            found: Vec::new(),
            at: String::new(),
            stdout: String::new(),
            ladder: None,
            strategy: None,
            stop: Some(message),
        }
    }

    /// Save strategy and prep marks before advancing their snapshot, so a
    /// failed write leaves the company or page change available to retry.
    fn write(
        &self,
        ctx: &Ctx,
        vault: &careerbrew_vault::transfer::Context,
        snapshot: &str,
    ) -> Result<(), Stop> {
        use careerbrew_setup::value::to_canon;
        use serde_json::json;

        let store = vault.store();
        let stale = ctx.root.join("prep/stale.json");
        let snapshot_path = ctx.root.join("changes/snapshot.json");
        let at = &self.at;
        // The watcher previews these records before it takes the lock.
        // Keep any marks saved by a check that did not advance the snapshot.
        if self.found.iter().any(|pivot| !pivot.names.is_empty()) {
            prep_marks(&store, &stale).ok_or(Stop::Save)?;
        }
        let mut rows = Vec::new();
        let marks_first = self.found.iter().any(|pivot| rebuilds(pivot.kind));
        let save_snapshot = || store.write_text(&snapshot_path, snapshot);
        if !marks_first {
            save_snapshot()?;
        }
        for Found {
            kind,
            id,
            change,
            action,
            names,
        } in &self.found
        {
            if replans(kind) {
                if let Some(replan) = self.ladder.as_ref().and_then(|p| p.replan.as_ref()) {
                    replan_once(ctx, &store, replan).map_err(Stop::Model)?;
                }
            }
            // Rebuild even if this change has no company name to mark.
            if let Some(save) = self.strategy.as_ref().filter(|_| rebuilds(kind)) {
                save(ctx, vault)?;
            }
            for name in names {
                // A `prep check` can confirm a mark while this command asks
                // the model, so each mark is added to the file of now (#3142).
                let _lock =
                    careerbrew_vault::lock::acquire_parent(&stale).map_err(|_| Stop::Save)?;
                let mut marks = prep_marks(&store, &stale).ok_or(Stop::Save)?;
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
            rows.push(to_canon(
                &json!({"kind":kind, "id":id, "change":change, "action":action, "at":at}),
            ));
        }
        if marks_first {
            save_snapshot()?;
        }
        // The snapshot has advanced. A retry cannot recover a lost event.
        store
            .append_jsonl(&ctx.root.join("changes/events.jsonl"), &rows)
            .map_err(|_| Stop::Save)?;
        emit_counts(ctx, "changes.pivot", &[("items", rows.len())]);
        Ok(())
    }

    /// The writes ask a model for the re-plan's summary, which can fail.
    pub(crate) fn calls_model(&self) -> bool {
        self.ladder.is_some()
    }

    /// How many changes there are.
    pub(crate) fn len(&self) -> usize {
        self.found.len()
    }

    /// `watch._src_changes`: the day's result rows.
    pub(crate) fn results(&self, at: &str) -> Option<Vec<serde_json::Value>> {
        let text = |value: &str| Canon::Str(value.to_owned());
        self.found
            .iter()
            .map(|found| {
                let Found {
                    kind,
                    id,
                    change,
                    action,
                    ..
                } = found;
                let row = Canon::Map(
                    [
                        ("action", action.as_str()),
                        ("change", change),
                        ("id", id),
                        ("kind", kind),
                    ]
                    .map(|(k, v)| (text(k), text(v)))
                    .into(),
                );
                let digest = careerbrew_vault::helpers::digest(&[row]).ok()?;
                Some(serde_json::json!({
                    "id": format!("pivot:{kind}:{id}:{}", digest.get(..8)?),
                    "at": at,
                    "kind": "pivot",
                    "title": format!("{change} {kind} {id}: {action}"),
                    "source": "changes",
                    "origin": "user",
                }))
            })
            .collect()
    }

    /// The refresh records the error class for a failed model summary or
    /// a write that left the snapshot available for retry.
    pub(crate) fn apply(
        &self,
        ctx: &Ctx,
        vault: &careerbrew_vault::transfer::Context,
        snapshot: &str,
    ) -> Result<(), Option<String>> {
        self.write(ctx, vault, snapshot).map_err(|stop| match stop {
            Stop::Model(class) => class,
            Stop::Retry(class) => Some(class.to_owned()),
            Stop::Save => None,
        })
    }
}

/// No handover after a write.
fn apply_pivots(
    ctx: &Ctx,
    files: &Files,
    snapshot: &str,
    changes: Vec<Pivot<'_>>,
    ladders: &Ladders,
    prepared: Option<LadderPivot>,
    terms: &[String],
) -> Option<Outcome> {
    let prepared = prepare_pivots(ctx, files, changes, ladders, prepared, terms, &|_| false)?;
    if let Some((code, stop)) = &prepared.stop {
        return Some(Outcome {
            code: *code,
            ..stopped(stop, terms)
        });
    }
    match prepared.write(ctx, files.vault, snapshot) {
        Ok(()) => {}
        // Python crashes on this reply: a traceback, exit 1 and `cli.error`.
        Err(Stop::Model(Some(class))) => {
            let class = class.to_ascii_lowercase();
            super::rust28c::emit(
                ctx,
                "cli.error",
                &[
                    ("command", super::rust28c::F::S("changes")),
                    ("error", super::rust28c::F::S(&class)),
                    ("via", super::rust28c::F::S(ctx.env.caps.via)),
                ],
            );
            return Some(Outcome {
                stdout: String::new(),
                stderr: format!("error: the model gave no usable summary ({class})\n"),
                code: 1,
                emit_event: false,
            });
        }
        Err(_) => return ok("error: could not save changes and prep marks\n".into(), 2),
    }
    ok(prepared.stdout, 0)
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
/// The `(source, url)` pairs `changes.current(fetch=True)` downloads, in its
/// order: each source of each company in the saved job strategy.
fn pages_to_fetch(files: &Files, companies: &Companies) -> Option<Vec<(String, String)>> {
    let store = files.vault.store();
    let path = files.root.join("jobs/strategy.json");
    let Some(text) = store.read_text(&path, None, false).ok()? else {
        return Some(Vec::new());
    };
    let plan = careerbrew_vault::json_yaml::json_read(&text).ok()?;
    // `read_json(...) or {}`, then `.get`: Python stops on any other shape.
    let tiers = match &plan {
        value if falsy(value) => None,
        Canon::Map(_) => get(&plan, "tiers"),
        _ => return None,
    };
    let mut pipeline = Vec::new();
    match tiers {
        None => {}
        Some(value) if falsy(value) => {}
        Some(Canon::Map(tiers)) => {
            for (_, rows) in tiers {
                match rows {
                    Canon::List(rows) => {
                        for row in rows {
                            pipeline.push(text_of(row, "company")?.to_ascii_lowercase());
                        }
                    }
                    // Python loops over nothing; null, 0 and false stop it.
                    Canon::Map(rows) if rows.is_empty() => {}
                    Canon::Str(rows) if rows.is_empty() => {}
                    _ => return None,
                }
            }
        }
        Some(_) => return None,
    }
    let urls = source_urls()?;
    let mut out = Vec::new();
    for (id, _) in &companies.hashes {
        let data = companies.records.get(id)?;
        let name = match get(data, "name") {
            None => "",
            Some(Canon::Str(name)) if name.is_ascii() => name,
            Some(_) => return None,
        };
        if !pipeline.contains(&name.to_ascii_lowercase()) && !pipeline.contains(id) {
            continue;
        }
        let sources = match get(data, "sources") {
            None => continue,
            Some(value) if falsy(value) => continue,
            Some(Canon::List(ids)) => ids,
            Some(_) => return None,
        };
        for source in sources {
            let Canon::Str(source) = source else {
                return None;
            };
            if let Some(url) = urls.get(source) {
                out.push((source.clone(), url.clone()));
            }
        }
    }
    Some(out)
}

/// `interview.sources()`: the url of each shipped source; a later file wins.
fn source_urls() -> Option<std::collections::BTreeMap<String, String>> {
    let files: &[&str] = if extra_knowledge() {
        &["sources-extra.yaml", "sources.yaml"]
    } else {
        &["sources.yaml"]
    };
    let mut out = std::collections::BTreeMap::new();
    for name in files {
        let path = knowledge().join(name);
        if !path.exists() {
            continue;
        }
        let text = std::fs::read_to_string(path).ok()?;
        let data = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
        let Some(Canon::Map(sources)) = get(&data, "sources") else {
            continue;
        };
        for (id, source) in sources {
            let Canon::Str(id) = id else { return None };
            match get(source, "url") {
                Some(Canon::Str(url)) if !url.is_empty() => {
                    out.insert(id.clone(), url.clone());
                }
                Some(value) if !falsy(value) => return None,
                _ => {
                    out.remove(id);
                }
            }
        }
    }
    Some(out)
}

/// Everything a run with pages to fetch reads or writes, checked before the
/// first request. A hand-over after it would make Python fetch, save and log
/// every page a second time, and the saved `changed` flags would be wrong.
fn ready_to_fetch(
    ctx: &Ctx,
    files: &Files,
    prev: &Canon,
    ladders: &Ladders,
    companies: &Companies,
    trees: &[(String, String)],
    targets: &[(String, String)],
) -> Option<Option<LadderPivot>> {
    let mut prepared = None;
    for (path, directory) in [("research", true), ("research/pages", true)] {
        if !ordinary_output(&files.root.join(path), directory) {
            return None;
        }
    }
    for (path, directory) in [
        ("changes", true),
        ("prep", true),
        ("changes/snapshot.json", false),
        ("changes/.events.jsonl.lock", false),
        ("changes/events.jsonl", false),
        ("prep/stale.json", false),
    ] {
        if !output_ok(&files.root.join(path), directory) {
            return None;
        }
    }
    let store = files.vault.store();
    for (_, url) in targets {
        let name = careerbrew_day::sha256_hex(url);
        let record = format!("research/pages/{}.json", name.get(..24)?);
        let path = files.root.join(record);
        if !ordinary_output(&path, false) {
            return None;
        }
        let saved = store.read_json(&path, Canon::Map(Vec::new()), true).ok()?;
        if !matches!(saved, Canon::Null | Canon::Map(_)) {
            return None;
        }
    }
    if *prev != Canon::Null {
        // Every page that answers with other text, then every page that
        // does not answer: together, all the pivots the fetch can lead to.
        let other: Vec<(String, String)> = targets
            .iter()
            .map(|(id, _)| (id.clone(), String::new()))
            .collect();
        let mut may = pivots(prev, ladders, companies, trees, Some(&other))?;
        may.extend(pivots(prev, ladders, companies, trees, Some(&[]))?);
        if may.iter().any(|c| rebuilds(c.kind)) {
            super::rust19::prepare_page_strategy(ctx, files.vault)?;
        }
        if !may.is_empty() {
            clock_ok(files)?;
            store
                .read_text(&files.root.join("changes/events.jsonl"), None, false)
                .ok()?;
        }
        if may.iter().any(|c| !c.names.is_empty()) {
            let marks = store
                .read_json(&files.root.join("prep/stale.json"), Canon::Null, false)
                .ok()?;
            if !falsy(&marks) && !plain_map(&marks) {
                return None;
            }
        }
        if may.iter().any(|c| replans(c.kind)) {
            if store.encryption_enabled() {
                careerbrew_vault::synthetic::key_for_data(
                    &files.root,
                    &files.vault.key_file,
                    false,
                )
                .ok()?;
            }
            let pivot = ladder_pivot(ctx, files, ladders, &|_| false)?;
            // The answer is a stop: nothing is written or fetched.
            if pivot.stop.is_some() {
                return Some(Some(pivot));
            }
            prepared = Some(pivot);
        }
    }
    // Last: this creates the key, as Python's first sealed write does.
    if store.encryption_enabled() {
        careerbrew_vault::synthetic::key_for_data(&files.root, &files.vault.key_file, true).ok()?;
    }
    Some(prepared)
}

/// Why no page request can use the proxy, checked before the first write.
/// `Stops` only for a real target. A redirect can name a host that no
/// exception list names, so a problem with a made-up host is `Unknown`.
fn proxy_problem(
    targets: &[(String, String)],
) -> Option<careerbrew_sources::transport::ProxyProblem> {
    use careerbrew_sources::transport::{ProxyProblem, Transport};
    let hosts: Vec<&str> = targets
        .iter()
        .filter(|(_, url)| url.starts_with("https://"))
        .filter_map(|(_, url)| url.split('/').nth(2))
        .collect();
    // With no https page Python makes no request.
    if hosts.is_empty() {
        return None;
    }
    let transport = Transport::from_env();
    // Each `NoRequest` page is left out, as in Python.
    let problem = |host| {
        transport
            .page_proxy_problem(host)
            .filter(|problem| *problem != ProxyProblem::NoRequest)
    };
    hosts
        .into_iter()
        .find_map(problem)
        .or_else(|| problem("unlisted.invalid:443").map(|_| ProxyProblem::Unknown))
}

/// Compare migrated hashes on the same basis. A failed read of a tracked
/// page keeps its baseline, while a source removed from the plan drops out.
fn fetch_pages(
    ctx: &Ctx,
    targets: &[(String, String)],
    prev: &mut Canon,
    errors: &mut String,
    warnings: &mut String,
) -> Option<Vec<(String, String)>> {
    use careerbrew_sources::transport::Transport;
    let mut out = Vec::new();
    if targets.is_empty() {
        return Some(out);
    }
    let transport = Transport::from_env();
    let allowed = careerbrew_sources::allowed_hosts().ok()?;
    let mut baseline = get(prev, "pages").cloned().unwrap_or(Canon::Null);
    for (id, url) in targets {
        if !url.starts_with("https://") {
            continue;
        }
        let old = text(&baseline, id);
        match super::rust10::hunt::save_page(ctx, &transport, allowed.as_deref(), url)? {
            Ok(page) => {
                let hash = page.sha.get(..16)?.to_owned();
                if old.is_some() && old == page.legacy_sha.as_deref().and_then(|s| s.get(..16)) {
                    set_key(&mut baseline, id, Canon::Str(hash.clone()));
                }
                assign(&mut out, id.clone(), hash);
            }
            Err(reason) => {
                if let Some(hash) = old {
                    assign(&mut out, id.clone(), hash.to_owned());
                } else {
                    // No baseline can be lost. Keep the diagnosis and retry
                    // on the next fetch without failing the whole check.
                    if reason == super::rust10::hunt::UNREADABLE_PAGE {
                        warnings.push_str(&format!("warning: page {id}: {reason}\n"));
                    }
                    continue;
                }
                errors.push_str(&format!("error: page {id}: {reason}\n"));
            }
        }
    }
    if baseline != Canon::Null {
        set_key(prev, "pages", baseline);
    }
    Some(out)
}

/// A company's name; `casefold` of another alphabet is Python's.
fn text_of<'a>(value: &'a Canon, key: &str) -> Option<&'a str> {
    text(value, key).filter(|name| name.is_ascii())
}

/// A run that stops before its first write, with one sentence.
fn stopped(stop: &str, terms: &[String]) -> Outcome {
    if stop.starts_with("error: ") {
        return super::rust28c::damaged_stop(stop.to_owned());
    }
    Outcome {
        stdout: String::new(),
        stderr: super::say_text(&format!("error: {stop}"), terms),
        code: 2,
        emit_event: false,
    }
}

/// An offline check carries forward the most recent fetched page hashes.
fn change_snapshot(
    ladders: &Ladders,
    companies: &Companies,
    trees: &[(String, String)],
    prev: &Canon,
    pages: Option<&[(String, String)]>,
) -> Canon {
    let pages = pages
        .map(section)
        .or_else(|| get(prev, "pages").cloned())
        .unwrap_or_else(|| section(&[]));
    Canon::Map(vec![
        (Canon::Str("ladders".into()), section(&ladders.hashes)),
        (Canon::Str("plugins".into()), section(trees)),
        (Canon::Str("companies".into()), section(&companies.hashes)),
        (Canon::Str("pages".into()), pages),
    ])
}

/// The changes directory inode keeps the same lock across snapshot replacement.
/// Both writers hold it while they read back and save the snapshot and marks.
pub(super) fn lock_changes(root: &Path) -> std::io::Result<std::fs::File> {
    careerbrew_vault::lock::acquire_parent(&root.join("changes/snapshot.json"))
}

fn changes(args: &Parsed, ctx: &Ctx, files: &Files, terms: &[String]) -> Option<Outcome> {
    let plugins = careerbrew_setup::redaction::installed()?;
    let Some(ladders) = ladder_hashes(files, &plugins) else {
        let message = refused_ladder(files, &plugins)?;
        if message.starts_with("error: ") {
            return Some(stopped(&message, terms));
        }
        let error = super::rust13::cli_error(ctx, "changes", "laddererror", &message)?;
        return super::said(error, terms, super::Said::One);
    };
    let companies = company_hashes(&plugins)?;
    let trees = plugin_hashes(&plugins)?;
    let _lock = lock_changes(&files.root).ok()?;
    let targets = if args.flag("fetch") {
        pages_to_fetch(files, &companies)?
    } else {
        Vec::new()
    };
    let folder = files.root.join("changes");
    let path = folder.join("snapshot.json");
    let store = files.vault.store();
    let say_stop = |message: &str| Some(stopped(message, terms));
    if let Some(problem) = proxy_problem(&targets) {
        return super::page_proxy_refusal(problem, "changes --fetch", terms);
    }
    let old_text = store.read_text(&path, None, false).ok()?;
    let mut prev = match &old_text {
        None => Canon::Null,
        Some(text) => careerbrew_vault::json_yaml::json_read(text).ok()?,
    };
    if prev != Canon::Null && !plain_map(&prev) {
        return None;
    }
    // Last, so every check of the saved files comes before the fetches.
    let prepared = if targets.is_empty() {
        None
    } else {
        let trees: &[(String, String)] = &trees;
        ready_to_fetch(ctx, files, &prev, &ladders, &companies, trees, &targets)?
    };
    if let Some((code, stop)) = prepared.as_ref().and_then(|pivot| pivot.stop.as_ref()) {
        return say_stop(stop).map(|said| Outcome {
            code: *code,
            ..said
        });
    }
    let mut errors = String::new();
    let mut warnings = String::new();
    let pages = fetch_pages(ctx, &targets, &mut prev, &mut errors, &mut warnings)?;
    let finish = |mut out: Outcome| {
        if !warnings.is_empty() {
            out.stderr
                .push_str(&super::say_text(warnings.trim_end(), terms));
        }
        if !errors.is_empty() {
            out.stderr
                .push_str(&super::say_text(errors.trim_end(), terms));
            if out.code == 0 {
                out.code = 2;
            }
        }
        Some(out)
    };
    let pages = args.flag("fetch").then_some(pages.as_slice());
    let changes = if prev == Canon::Null {
        Vec::new()
    } else {
        pivots(&prev, &ladders, &companies, &trees, pages)?
    };
    let snapshot = change_snapshot(&ladders, &companies, &trees, &prev, pages);
    let text = careerbrew_vault::json_yaml::json_write(&snapshot).ok()?;
    if old_text.as_deref() != Some(text.as_str()) {
        if !changes.is_empty() {
            return apply_pivots(ctx, files, &text, changes, &ladders, prepared, terms)
                .and_then(finish);
        }
        // The first sealed write creates the key in Python; load (or create)
        // it first so a key error refuses before the snapshot is written.
        if store.encryption_enabled() {
            careerbrew_vault::synthetic::key_for_data(&files.root, &files.vault.key_file, true)
                .ok()?;
        }
        let saved =
            std::fs::create_dir_all(&folder).is_ok() && store.write_text(&path, &text).is_ok();
        if !saved {
            // With pages saved, a hand-over would fetch them a second time.
            if targets.is_empty() {
                return None;
            }
            return ok("error: could not save the changes snapshot\n".into(), 2).and_then(finish);
        }
    }
    if !errors.is_empty() {
        return ok(String::new(), 2).and_then(finish);
    }
    ok(
        super::say_text(
            "no changes since the last check (the first run only records a baseline)",
            terms,
        ),
        0,
    )
    .and_then(finish)
}

/// One `changes.check` as the refresh needs it: the stored snapshot text,
/// the text to store (written only when they differ), and the pivots of the
/// changes.
pub(crate) struct Checked {
    pub(crate) old: Option<String>,
    pub(crate) text: String,
    pub(crate) pivots: Option<Prepared>,
}

/// `changes.check(fetch=False)` planned for the refresh, with the re-plan
/// of a changed plugin or ladder. The refresh's caller checks the home's
/// files itself. None for a snapshot Python would read another way.
pub(crate) fn snapshot_check(
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
) -> Option<Checked> {
    let root = ctx.root.as_path();
    let files = &Files {
        root: root.to_path_buf(),
        vault,
    };
    let plugins = careerbrew_setup::redaction::installed()?;
    let ladders = ladder_hashes(files, &plugins)?;
    let companies = company_hashes(&plugins)?;
    let trees = plugin_hashes(&plugins)?;
    let path = files.root.join("changes/snapshot.json");
    let store = files.vault.store();
    let old_text = store.read_text(&path, None, false).ok()?;
    let prev = match &old_text {
        None => Canon::Null,
        Some(text) => careerbrew_vault::json_yaml::json_read(text).ok()?,
    };
    let changes = if prev == Canon::Null {
        Vec::new()
    } else {
        if !plain_map(&prev) {
            return None;
        }
        pivots(&prev, &ladders, &companies, &trees, None)?
    };
    let snapshot = change_snapshot(&ladders, &companies, &trees, &prev, None);
    let text = careerbrew_vault::json_yaml::json_write(&snapshot).ok()?;
    let pivots = if changes.is_empty() {
        None
    } else {
        let terms = ctx.say_terms()?;
        let pivots = prepare_pivots(ctx, files, changes, &ladders, None, &terms, &|_| true)?;
        // A refresh writes nothing over a home that `changes` would stop on.
        if pivots.stop.is_some() {
            return None;
        }
        Some(pivots)
    };
    Some(Checked {
        old: old_text,
        text,
        pivots,
    })
}

#[cfg(test)]
mod measure_tests {
    use super::*;

    #[test]
    fn a_command_that_leaves_stdout_open_times_out() {
        let bet = Canon::Map(vec![(
            Canon::Str("path".to_owned()),
            Canon::Str(".".to_owned()),
        )]);
        let got = run_measure_within(
            "demo",
            &bet,
            "sh -c 'sleep 5 & echo 1'",
            std::time::Duration::from_millis(500),
        );
        let want = "the measure command of demo did not run (TimeoutExpired)";
        assert_eq!(got, Some(Err(want.to_owned())));
    }
}
