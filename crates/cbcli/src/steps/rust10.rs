//! Native CLI handlers owned by `rust-10` (see `steps/mod.rs`): `draft fit`
//! and `draft check`, the two reply-draft commands that only read files and
//! append event rows, and (in `work`, below) `work agent event` and `work
//! claim take` / `release`, which write the agent log and the session store.
//!
//! Both serve only inputs whose meaning is certain in both languages:
//! - every text they judge is printable ASCII plus newline and tab (no
//!   carriage return, which Python's universal newlines would rewrite on
//!   read, and none of the separators `str.isspace` and Rust disagree on);
//! - no path starts with `~` (Python's `expanduser`);
//! - every read succeeds, except a missing `draft check` file, whose error
//!   line is fixed text plus the file name.
//!
//! Anything else returns None before any write, and Python runs it.
//!
//! Python prints every text line through `say`, which redacts the terms of
//! `sensitive-terms.txt` and `profile.yaml`. `run` reads those terms before
//! any write and redacts the same way (`steps::said`). `draft fit` appends
//! its event row itself, so it redacts each text inside the handler. A
//! `--json` text is a plain `print` and stays as it is, except the one of
//! `work agent show`, which Python prints with `say`. A plugin that grants
//! business reading changes the display of work records. Research only
//! handles invalid URLs here. Mail checks connector policy before sources.
//! The work itself is the rust-10 component (`careerbrew_sessions`).
use super::{say_text, Ctx, Said};
use crate::args::Parsed;
use crate::registry::{self, Json};
use crate::{events, Outcome};
use std::io::Write;
use std::path::Path;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust10.rs`.
pub const COMMANDS: &[&str] = &[
    "draft.fit",
    "draft.check",
    "work.agent.event",
    "work.claim.take",
    "work.claim.release",
    "work.claim.list",
    "work.agent.show",
    "draft.show",
    "draft.replace",
    "research.page",
    "mail.scan",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-10",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // Read before any write: a refusal here leaves the home as it was.
    let terms = match ctx.say_terms() {
        Some(terms) => terms,
        None if matches!(name, "work.claim.take" | "work.claim.release")
            && args
                .text("resource")
                .is_some_and(|r| r.starts_with("issue:")) =>
        {
            return Some(super::work_board::outcome(Err(
                "Cannot check private terms.".into(),
            )));
        }
        None => return None,
    };
    let json = args.flag("json");
    let (out, how) = match name {
        "draft.fit" => return draft_fit(args, ctx, &terms),
        "draft.check" => (draft_check(args, ctx)?, Said::One),
        "work.agent.event" => (work::agent_event(args, ctx)?, Said::One),
        "work.claim.take" => (work::claim_take(args, ctx)?, Said::One),
        "work.claim.release" => (work::claim_release(args, ctx)?, Said::One),
        // A plain `print`: not redacted.
        "work.claim.list" if json => return work::claim_list(args, ctx),
        "work.claim.list" => (work::claim_list(args, ctx)?, Said::Unknown),
        // This JSON is one `say` text.
        "work.agent.show" if json => (work::agent_show(args, ctx)?, Said::One),
        "work.agent.show" => (work::agent_show(args, ctx)?, Said::Unknown),
        "draft.show" => {
            let show = ctx.business_visibility()?;
            let out = work::draft_show(args, ctx, show)?;
            // The draft's text is a plain `print`; an error line is `say`.
            if show && out.code == 0 {
                return Some(out);
            }
            (out, Said::One)
        }
        "draft.replace" => {
            let out = work::draft_replace(args, ctx)?;
            // The JSON of a saved draft is a plain `print`; an error line
            // is a `say` text with or without `--json`.
            if json && out.code == 0 {
                return Some(out);
            }
            (out, Said::One)
        }
        "research.page" => (hunt::research_page(args, ctx)?, Said::One),
        // Fixed words and counts, one `say` per line, after the event row.
        "mail.scan" => (hunt::mail_scan(args, ctx)?, Said::Lines),
        _ => return None,
    };
    super::said(out, &terms, how)
}

fn served(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

fn draft_text(text: &str) -> bool {
    comparable(text)
        && text
            .chars()
            .all(|ch| matches!(ch, '\n' | '\r' | '\t') || !ch.is_control())
}

fn universal_lines(text: String) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// A text `draft check` may compare: apart from U+001C to U+001F, Python's
/// `str.rstrip` and Rust's `trim_end` strip the same characters.
fn comparable(text: &str) -> bool {
    !text.chars().any(|ch| ('\u{1c}'..='\u{1f}').contains(&ch))
}

/// A path whose reading Python does not change (`expanduser`).
fn plain_path(path: &str) -> bool {
    !path.is_empty() && !path.starts_with('~')
}

/// `Path(path).name` for a path whose last part is a plain name, else None.
fn file_name(path: &str) -> Option<&str> {
    let last = path.rsplit('/').next()?;
    (!matches!(last, "" | "." | "..") && last.bytes().all(|b| (b' '..=b'~').contains(&b)))
        .then_some(last)
}

enum Read {
    Text(String),
    Missing,
}

/// The file as UTF-8 text, `Missing` for ENOENT, None for anything else.
fn read(path: &str) -> Option<Read> {
    match std::fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes).ok().map(Read::Text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(Read::Missing),
        Err(_) => None,
    }
}

fn read_text(path: &str) -> Option<String> {
    match read(path)? {
        Read::Text(text) => Some(text),
        Read::Missing => None,
    }
}

// ---------- draft check ----------

fn draft_check(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let sent = args.text("sent")?;
    let back = args.text("read_back")?;
    if !plain_path(sent) || !plain_path(back) {
        return None;
    }
    // Only a judged text may be kept in a chat tool as a ready draft.
    if let Some(Read::Text(text)) = read(sent) {
        if let Some(outcome) = super::draft_gate::refusal(ctx, args, &text) {
            return Some(outcome);
        }
    }
    let mut texts = Vec::new();
    for path in [sent, back] {
        match read(path)? {
            Read::Text(text) if comparable(&text) => texts.push(text),
            Read::Text(_) => return None,
            Read::Missing => {
                let name = file_name(path)?;
                return served(
                    format!("error: could not read {name}: FileNotFoundError (breaks US-98)\n"),
                    2,
                );
            }
        }
    }
    let row = careerbrew_sessions::drafts::compare(&texts[0], Some(&texts[1]));
    let sent_chars = row["sent_chars"].as_u64()?;
    let read_chars = row["read_chars"].as_u64()?;
    if row["same"].as_bool()? {
        return served(
            format!("draft check: the read-back matches ({sent_chars} characters)\n"),
            0,
        );
    }
    let line = row["line"].as_u64()?;
    served(
        format!("error: the read-back differs at line {line} ({read_chars} vs {sent_chars} characters): the chat tool kept other text (breaks US-98)\n"),
        1,
    )
}

// ---------- draft fit ----------

/// True for a JSON object with no key given twice (Python keeps the last).
fn unique_keys(pairs: &[(String, Json)]) -> bool {
    pairs
        .iter()
        .enumerate()
        .all(|(i, (key, _))| pairs[..i].iter().all(|(other, _)| other != key))
}

/// A decimal ts both sides read as the same float: digits, an optional
/// fraction, few enough digits to stay exact.
fn plain_ts_text(text: &str) -> bool {
    let mut parts = text.splitn(2, '.');
    let whole = parts.next().unwrap_or("");
    let frac = parts.next();
    (1..=15).contains(&whole.len())
        && whole.bytes().all(|b| b.is_ascii_digit())
        && frac.is_none_or(|f| (1..=6).contains(&f.len()) && f.bytes().all(|b| b.is_ascii_digit()))
}

/// A JSON integer `json.dumps` and serde print with the same digits.
fn plain_ts_number(text: &str) -> bool {
    (1..=15).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'))
}

/// The number's shortest JSON spelling must match Python's float spelling.
fn plain_fractional_ts(text: &str) -> bool {
    text.contains('.')
        && plain_ts_text(text)
        && text.parse::<f64>().ok().is_some_and(|value| {
            serde_json::to_string(&value)
                .is_ok_and(|shown| shown == careerbrew_vault::json_yaml::python_json_float(value))
        })
}

/// One thread message whose reading is certain on both sides.
fn plain_message(message: &Json) -> bool {
    let Json::Object(pairs) = message else {
        return false;
    };
    if !unique_keys(pairs) {
        return false;
    }
    let text_ok = match message.get("text") {
        None => true,
        Some(Json::Str(text)) => draft_text(text),
        Some(_) => false,
    };
    let ts_ok = match message.get("ts") {
        None => true,
        Some(Json::Str(text)) => plain_ts_text(text),
        Some(Json::Number(text)) => plain_ts_number(text) || plain_fractional_ts(text),
        Some(_) => false,
    };
    let mine_ok = matches!(message.get("mine"), None | Some(Json::Bool(_)));
    // `author` only counts when it is the string "me" on both sides.
    let author_ok = matches!(message.get("author"), None | Some(Json::Str(_)));
    text_ok && ts_ok && mine_ok && author_ok
}

const NO_MESSAGES: &str = "the thread has no messages: pass {\"messages\": [{\"ts\": ..., \"text\": ..., \"mine\": false}, ...]}";

/// A JSON file that `drafts.messages` refuses for holding no list of
/// messages (#1995).
fn no_messages(raw: &str) -> bool {
    let Ok(thread) = registry::parse(raw) else {
        return false;
    };
    let messages = match &thread {
        Json::Object(pairs) if !unique_keys(pairs) => return false,
        Json::Object(_) => thread.get("messages"),
        _ => Some(&thread),
    };
    messages
        .and_then(Json::as_array)
        .is_none_or(|items| items.is_empty())
}

/// The thread file's JSON, when every message is plain.
fn plain_thread(raw: &str) -> bool {
    let Ok(thread) = registry::parse(raw) else {
        return false;
    };
    let messages = match &thread {
        Json::Object(pairs) => {
            if !unique_keys(pairs) {
                return false;
            }
            thread.get("messages")
        }
        Json::Array(_) => Some(&thread),
        _ => None,
    };
    match messages.and_then(Json::as_array) {
        Some(items) if !items.is_empty() => items.iter().all(plain_message),
        _ => false,
    }
}

fn bool_of(row: &Json, key: &str) -> Option<bool> {
    match row.get(key)? {
        Json::Bool(value) => Some(*value),
        _ => None,
    }
}

/// The `draft.fit` row `events.emit` writes, keys sorted, no `via`.
fn fit_row(kind: &str, stale: bool, started: bool) -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut out = format!(
        "{{\"deploy_started\": {started}, \"event\": \"draft.fit\", \"stale\": {stale}, \"status\": "
    );
    crate::render::py_string(kind, &mut out);
    out.push_str(", \"ts\": ");
    crate::render::py_string(&events::stamp(secs), &mut out);
    out.push_str(", \"v\": ");
    crate::render::py_string(events::version(), &mut out);
    out.push_str("}\n");
    out
}

fn append_event(ctx: &Ctx, line: &str) {
    if !ctx.env.caps.events_on {
        return;
    }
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

/// The exception `drafts.load_thread` names, when it is certain.
fn thread_error(path: &str) -> Option<&'static str> {
    match std::fs::read_to_string(path) {
        Ok(text) => super::no_json_at_start(&text).then_some("JSONDecodeError"),
        Err(error) => (error.kind() == std::io::ErrorKind::NotFound).then_some("FileNotFoundError"),
    }
}

fn draft_fit(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let thread = args.text("thread")?;
    if thread.is_empty() {
        return None;
    }
    let home = || std::env::var("HOME").ok();
    let thread = crate::events::expand_user(thread, home())?;
    if let Some(class) = thread_error(&thread) {
        let failed = Outcome {
            stdout: format!("error: could not read the thread file: {class} (breaks US-98)\n"),
            stderr: String::new(),
            code: 2,
            emit_event: true,
        };
        return super::said(failed, terms, super::Said::One);
    }
    let raw = read_text(&thread)?;
    // The reader below takes text that `json.loads` refuses, such as a raw
    // line break in a string or the number 01. Python reports those.
    serde_json::from_str::<serde_json::Value>(&raw).ok()?;
    if no_messages(&raw) {
        let failed = Outcome {
            stdout: format!("error: {NO_MESSAGES} (breaks US-98)\n"),
            stderr: String::new(),
            code: 2,
            emit_event: true,
        };
        return super::said(failed, terms, super::Said::One);
    }
    if !plain_thread(&raw) {
        return None;
    }
    // Python reads `--draft ""` as no draft.
    let draft = match args.text("draft").filter(|path| !path.is_empty()) {
        Some(path) => {
            let path = crate::events::expand_user(path, home())?;
            if !draft_text(&read_text(&path)?) {
                return None;
            }
            Some(path)
        }
        None => None,
    };
    let seen = args.text("seen");
    if seen.is_some_and(|value| !plain_ts_text(value)) {
        return None;
    }
    let major = args.text("major");
    if major.is_some_and(|value| !draft_text(value)) {
        return None;
    }
    let (code, json) = careerbrew_sessions::cli::draft_fit(
        &ctx.root,
        Path::new(&thread),
        draft.as_deref().map(Path::new),
        seen,
        major,
        true,
    );
    if code != 0 {
        return None;
    }
    let row = registry::parse(&json).ok()?;
    let kind = row.get("kind")?.as_str()?;
    let reason = row.get("reason")?.as_str()?;
    let stale = bool_of(&row, "stale")?;
    let started = bool_of(&row, "deploy_started")?;
    let keep = bool_of(&row, "keep_draft")?;
    let emoji = row.get("emoji")?.as_str().filter(|e| !e.is_empty());
    let text = row.get("text")?.as_str().filter(|t| !t.is_empty());
    let Json::Number(newer) = row.get("newer")? else {
        return None;
    };
    if !matches!(kind, "none" | "emoji" | "ack" | "stop" | "reply") {
        return None;
    }
    let stdout = if args.flag("json") {
        // Serde emits raw Unicode inside strings. Python writes ASCII JSON.
        let mut escaped = String::with_capacity(json.len());
        for ch in json.chars() {
            if ch.is_ascii() {
                escaped.push(ch);
            } else {
                for unit in ch.encode_utf16(&mut [0; 2]) {
                    use std::fmt::Write as _;
                    write!(escaped, "\\u{unit:04x}").ok()?;
                }
            }
        }
        escaped
    } else {
        // One `say` per text, redacted here: no refusal may follow the
        // event row below.
        let say = |text: &str| say_text(text, terms);
        let mut out = say(&format!("draft: {kind} ({reason})"));
        if let Some(emoji) = emoji {
            out.push_str(&say(&format!("emoji: :{emoji}:")));
        }
        if let Some(text) = text {
            out.push_str(&say(&format!("text: {text}")));
        }
        if stale {
            out.push_str(&say(&format!(
                "stale: {newer} newer message(s) since the one your draft answers"
            )));
        }
        if matches!(kind, "ack" | "stop" | "reply") && (text.is_some() || keep) {
            out.push_str(&say(
                "save it: careerbrew draft replace <target> --file <draft file>",
            ));
        }
        out
    };
    append_event(ctx, &fit_row(kind, stale, started));
    served(stdout, 0)
}

// ---------- work agent event, work claim take / release ----------

/// `work agent event`, `work claim take` and `work claim release`.
///
/// They serve only inputs whose reading is certain on both sides:
/// - every argument and every stored text they print or compare is printable
///   ASCII (Python's `strip`, `split`, `len` and regexes then read it as Rust
///   does);
/// - every stored stamp is `YYYY-MM-DDTHH:MM:SS` with an optional `+HH:MM`
///   offset (a claim's `until` must have one), and every date `YYYY-MM-DD`;
/// - the settings they read are plain integers or absent;
/// - an error is served only when its text is fixed or built from such
///   input; an error Python prints with `repr`, one that names a claim
///   holder (its text depends on `may_show_business`), and one Python does
///   not catch all refuse.
///
/// Every handover comes before any record write. If records change before
/// the writer takes its lock, ask the caller to retry the native command.
pub(crate) mod work {
    use super::super::{record_state, Ctx};
    use crate::args::Parsed;
    use crate::Outcome;
    use careerbrew_career::when;
    use careerbrew_vault::canon::Canon;
    use careerbrew_vault::store::Store;
    use std::io::Write;
    use std::path::Path;

    pub(crate) type Pairs = Vec<(Canon, Canon)>;

    const SESSIONS: &str = "work/sessions.json";
    const AGENT_LOG: &str = "work/agents/events.jsonl";
    const USE_KINDS: &[&str] = &["browser", "slack-draft", "file", "checkout"];

    pub(crate) fn served(stdout: String, code: i32) -> Option<Outcome> {
        Some(Outcome {
            stdout,
            stderr: String::new(),
            code,
            emit_event: true,
        })
    }

    /// Printable ASCII: no character Python and Rust classify differently.
    pub(crate) fn plain(text: &str) -> bool {
        text.bytes().all(|b| (b' '..=b'~').contains(&b))
    }

    /// `str.strip()` for printable ASCII.
    fn strip(text: &str) -> &str {
        text.trim_matches(' ')
    }

    // ---- stored values ----

    /// Every key is text and none is given twice (Python keeps the last).
    pub(crate) fn keys_unique(pairs: &Pairs) -> bool {
        pairs.iter().enumerate().all(|(i, (key, _))| {
            matches!(key, Canon::Str(_)) && pairs[..i].iter().all(|(other, _)| other != key)
        })
    }

    fn map(value: &Canon) -> Option<&Pairs> {
        match value {
            Canon::Map(pairs) if keys_unique(pairs) => Some(pairs),
            _ => None,
        }
    }

    pub(crate) fn get<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
        pairs
            .iter()
            .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
            .map(|(_, v)| v)
    }

    fn text<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Option<&'a str> {
        match get(pairs, key)? {
            Canon::Str(value) => Some(value),
            _ => None,
        }
    }

    fn list_mut<'a>(pairs: &'a mut Pairs, key: &str) -> Option<&'a mut Vec<Canon>> {
        pairs.iter_mut().find_map(|(k, v)| match (k, v) {
            (Canon::Str(k), Canon::List(items)) if k == key => Some(items),
            _ => None,
        })
    }

    fn list<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> &'a [Canon] {
        match get(pairs, key) {
            Some(Canon::List(items)) => items,
            _ => &[],
        }
    }

    /// Python truthiness of a stored value.
    fn truthy(value: &Canon) -> bool {
        match value {
            Canon::Null => false,
            Canon::Bool(b) => *b,
            Canon::Int(n) => n.to_string() != "0",
            Canon::Float(f) => *f != 0.0,
            Canon::Str(s) | Canon::Date(s) | Canon::DateTime(s) => !s.is_empty(),
            Canon::List(items) => !items.is_empty(),
            Canon::Map(items) => !items.is_empty(),
        }
    }

    /// A float anywhere in the value: its printed form and its equality may
    /// differ from Python's (`repr`, NaN), so a store holding one refuses.
    fn has_float(value: &Canon) -> bool {
        match value {
            Canon::Float(_) => true,
            Canon::List(items) => items.iter().any(has_float),
            Canon::Map(pairs) => pairs.iter().any(|(k, v)| has_float(k) || has_float(v)),
            _ => false,
        }
    }

    /// The file's text, `Some(None)` when it does not exist, None on any read
    /// error (a sealed file is read without making a key).
    pub(crate) fn read_text(store: &Store, path: &Path) -> Option<Option<String>> {
        if !path.exists() {
            return Some(None);
        }
        store.read_text(path, None, false).ok()
    }

    /// `store.read_yaml(path, {}) or {}` as a mapping with text keys.
    pub(crate) fn read_map_yaml(store: &Store, path: &Path) -> Option<Pairs> {
        match store.read_yaml(path, Canon::Map(Vec::new()), false).ok()? {
            Canon::Map(pairs) if keys_unique(&pairs) => Some(pairs),
            other if !truthy(&other) => Some(Vec::new()),
            _ => None,
        }
    }

    /// `int(config.get(key))` for a setting that is absent or an integer.
    fn setting_int(settings: &Pairs, key: &str, default: i64) -> Option<i64> {
        match get(settings, key) {
            None => Some(default),
            Some(Canon::Int(n)) => n.to_string().parse().ok(),
            Some(_) => None,
        }
    }

    /// `int(config.get(key))`: a quoted number is a number too.
    fn whole_setting(settings: &Pairs, key: &str, default: i64) -> Option<i64> {
        match get(settings, key) {
            Some(Canon::Str(text))
                if !text.trim().is_empty() && text.trim().bytes().all(|b| b.is_ascii_digit()) =>
            {
                text.trim().parse().ok()
            }
            _ => setting_int(settings, key, default),
        }
    }

    // ---- the clock ----

    /// The zone name `calendar.local_tz()` uses (copied from `rust18`, which
    /// keeps it private): the `timezone` setting, else `TZ`, else the
    /// `/etc/localtime` link; None when the Rust zone table lacks it.
    fn zone_name(settings: &Pairs) -> Option<String> {
        let setting = get(settings, "timezone");
        let name = if setting.is_some_and(truthy) {
            match setting? {
                Canon::Str(name) => name.clone(),
                _ => return None,
            }
        } else {
            let env = std::env::var("TZ").unwrap_or_default();
            let env = env.trim_start_matches(':').to_owned();
            if env.is_empty() {
                let link = std::fs::canonicalize("/etc/localtime").ok()?;
                let link = link.to_str()?.to_owned();
                link.split_once("/zoneinfo/")?.1.to_owned()
            } else {
                env
            }
        };
        if name.is_empty() || when::zone(&name).is_err() {
            return None;
        }
        Some(name)
    }

    /// `calendar.now()`, and the zone it carries (None for a pinned clock
    /// with its own offset, which Python keeps as a fixed zone).
    pub(crate) struct Clock {
        pub(crate) at: when::At,
        zone: Option<String>,
    }

    pub(crate) fn clock(settings: &Pairs) -> Option<Clock> {
        let pinned = careerbrew_vault::clock::read()
            .ok()
            .filter(|value| !value.is_empty());
        if let Some(pinned) = pinned {
            let (naive, offset) = when::parse(&pinned).ok()?;
            return Some(match offset {
                Some(offset) => Clock {
                    at: when::fixed(naive, offset),
                    zone: None,
                },
                None => {
                    let zone = zone_name(settings)?;
                    Clock {
                        at: when::attach(naive, when::zone(&zone).ok()?),
                        zone: Some(zone),
                    }
                }
            });
        }
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()?
            .as_secs();
        let (naive, offset) = when::parse(&crate::events::stamp(secs)).ok()?;
        let zone = zone_name(settings)?;
        Some(Clock {
            at: when::into(&when::fixed(naive, offset?), when::zone(&zone).ok()?),
            zone: Some(zone),
        })
    }

    fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = (m + 9) % 12;
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    fn civil_from_days(days: i64) -> (i64, i64, i64) {
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        (yoe + era * 400 + i64::from(month <= 2), month, day)
    }

    fn date_text(days: i64) -> String {
        let (y, m, d) = civil_from_days(days);
        format!("{y:04}-{m:02}-{d:02}")
    }

    /// `YYYY-MM-DDTHH:MM:SS` for seconds since the epoch (no offset).
    fn naive_text(secs: i64) -> String {
        let rest = secs.rem_euclid(86_400);
        format!(
            "{}T{:02}:{:02}:{:02}",
            date_text(secs.div_euclid(86_400)),
            rest / 3600,
            rest % 3600 / 60,
            rest % 60
        )
    }

    fn digits(text: &str, from: usize, to: usize) -> Option<i64> {
        let part = text.get(from..to)?;
        if !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        part.parse().ok()
    }

    /// A `YYYY-MM-DD` that `date.fromisoformat` reads and prints back
    /// unchanged, as days since the epoch.
    fn day_of(text: &str) -> Option<i64> {
        let b = text.as_bytes();
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
            return None;
        }
        let (y, m, d) = (
            digits(text, 0, 4)?,
            digits(text, 5, 7)?,
            digits(text, 8, 10)?,
        );
        let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
        let len = match m {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1..=12 => 31,
            _ => return None,
        };
        (y >= 1 && (1..=len).contains(&d)).then(|| days_from_civil(y, m, d))
    }

    /// `YYYY-MM-DDTHH:MM:SS`, then nothing or `+HH:MM` / `-HH:MM`: the wall
    /// clock in seconds since the epoch, and the offset in seconds.
    fn stamp_of(text: &str) -> Option<(i64, Option<i64>)> {
        let b = text.as_bytes();
        if (b.len() != 19 && b.len() != 25) || b[10] != b'T' || b[13] != b':' || b[16] != b':' {
            return None;
        }
        let day = day_of(text.get(..10)?)?;
        let (h, m, s) = (
            digits(text, 11, 13)?,
            digits(text, 14, 16)?,
            digits(text, 17, 19)?,
        );
        if h > 23 || m > 59 || s > 59 {
            return None;
        }
        let wall = day * 86_400 + h * 3600 + m * 60 + s;
        if b.len() == 19 {
            return Some((wall, None));
        }
        let sign = match b[19] {
            b'+' => 1,
            b'-' => -1,
            _ => return None,
        };
        let (oh, om) = (digits(text, 20, 22)?, digits(text, 23, 25)?);
        if b[22] != b':' || oh > 23 || om > 59 {
            return None;
        }
        Some((wall, Some(sign * (oh * 3600 + om * 60))))
    }

    /// A stamp with an offset as seconds since the epoch.
    fn instant(text: &str) -> Option<i64> {
        let (wall, offset) = stamp_of(text)?;
        Some(wall - offset?)
    }

    /// `now + timedelta(minutes=n)`, in `now`'s zone (fold 0).
    fn plus_minutes(clock: &Clock, minutes: i64) -> Option<when::At> {
        let (wall, _) = stamp_of(&when::strftime(&clock.at, "%Y-%m-%dT%H:%M:%S"))?;
        let (naive, _) = when::parse(&naive_text(wall + minutes * 60)).ok()?;
        Some(match &clock.zone {
            Some(zone) => when::attach(naive, when::zone(zone).ok()?),
            None => when::fixed(naive, *clock.at.offset()),
        })
    }

    // ---- events and locks ----

    pub(crate) fn quote(text: &str) -> String {
        let mut out = String::new();
        crate::render::py_string(text, &mut out);
        out
    }

    /// One `events.emit(event, **fields)` row; each value is already a JSON
    /// token (a quoted lowercase id, or a number).
    pub(crate) fn emit(ctx: &Ctx, event: &str, fields: &[(&str, String)]) {
        if !ctx.env.caps.events_on {
            return;
        }
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let mut pairs: Vec<(&str, String)> = vec![
            ("event", quote(event)),
            ("ts", quote(&crate::events::stamp(secs))),
            ("v", quote(crate::events::version())),
        ];
        pairs.extend(fields.iter().cloned());
        pairs.sort_by(|a, b| a.0.cmp(b.0));
        let mut line = String::from("{");
        for (i, (key, value)) in pairs.iter().enumerate() {
            if i > 0 {
                line.push_str(", ");
            }
            line.push_str(&quote(key));
            line.push_str(": ");
            line.push_str(value);
        }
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

    fn session_refusal() -> Option<Outcome> {
        Some(record_state::refused(
            "session records",
            "check or restore work/sessions.json and check its lock, then retry (breaks US-107)",
        ))
    }

    fn agent_log_refusal() -> Option<Outcome> {
        Some(record_state::refused(
            "the agent event log",
            "check or restore work/agents/events.jsonl and check its lock, then retry (breaks US-91)",
        ))
    }

    fn damaged_sessions(store: &Store, path: &Path) -> Option<Outcome> {
        match store.read_text(path, None, false) {
            Ok(Some(text)) if careerbrew_vault::json_yaml::json_read(&text).is_err() => {
                session_refusal()
            }
            Err(_) => session_refusal(),
            _ => None,
        }
    }

    fn damaged_agent_log(store: &Store, path: &Path) -> Option<Outcome> {
        match store.read_jsonl(path, false) {
            Err(_) => agent_log_refusal(),
            Ok(_) => None,
        }
    }

    // ---- the session store ----

    /// `sessions._load()` (with its `setdefault`s), or None when Python
    /// would raise or read a stamp in a form this module does not.
    fn load_sessions(store: &Store, path: &Path) -> Option<(Option<String>, Pairs)> {
        let raw = read_text(store, path)?;
        let mut st = match &raw {
            None => Vec::new(),
            Some(text) => match careerbrew_vault::json_yaml::json_read(text).ok()? {
                value @ Canon::Map(_) if has_float(&value) => return None,
                Canon::Map(pairs) if keys_unique(&pairs) => pairs,
                _ => return None,
            },
        };
        for key in ["sessions", "claims"] {
            match get(&st, key) {
                None => st.push((Canon::Str(key.into()), Canon::List(Vec::new()))),
                Some(Canon::List(_)) => {}
                Some(_) => return None,
            }
        }
        let mut records: Vec<&str> = Vec::new();
        for session in list(&st, "sessions") {
            let s = map(session)?;
            let field = |key| text(s, key);
            let (id, project, day, started, ended) = (
                field("id")?,
                field("project")?,
                field("day")?,
                field("started")?,
                field("ended")?,
            );
            if id.is_empty() || project.is_empty() || day_of(day).is_none() {
                return None;
            }
            stamp_of(started)?;
            if !ended.is_empty() {
                stamp_of(ended)?;
            }
            match (get(s, "record_id"), get(s, "project_incarnation")) {
                (None, None) => {}
                (Some(Canon::Str(record)), Some(_)) => {
                    let hex = record
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
                    if record.len() != 32 || !hex || records.contains(&record.as_str()) {
                        return None;
                    }
                    records.push(record);
                }
                _ => return None,
            }
        }
        for claim in list(&st, "claims") {
            let c = map(claim)?;
            for key in ["resource", "session", "until"] {
                if text(c, key)?.is_empty() {
                    return None;
                }
            }
            instant(text(c, "until")?)?;
        }
        Some((raw, st))
    }

    /// The ids of the sessions not ended.
    fn open_ids(st: &Pairs) -> Vec<String> {
        list(st, "sessions")
            .iter()
            .filter_map(|s| match s {
                Canon::Map(s) if text(s, "ended") == Some("") => text(s, "id").map(str::to_owned),
                _ => None,
            })
            .collect()
    }

    /// `_valid(c, now) and c["session"] in open_ids`.
    fn holds(claim: &Canon, now: i64, open: &[String]) -> bool {
        let Canon::Map(c) = claim else { return false };
        let until = text(c, "until").and_then(instant);
        until.is_some_and(|until| until > now)
            && text(c, "session").is_some_and(|s| open.iter().any(|id| id == s))
    }

    /// `sessions._prune`: expired or orphaned claims, and ended sessions
    /// older than `keep` (a date), are dropped.
    fn prune(st: &mut Pairs, now: i64, keep: &str) -> Option<()> {
        let open = open_ids(st);
        list_mut(st, "claims")?.retain(|c| holds(c, now, &open));
        list_mut(st, "sessions")?.retain(|s| match s {
            Canon::Map(s) => text(s, "ended") == Some("") || text(s, "day").unwrap_or("") >= keep,
            _ => true,
        });
        Some(())
    }

    /// The date `agent_keep_days` before today.
    fn keep_date(today: &str, days: i64) -> Option<String> {
        Some(date_text(day_of(today)? - days))
    }

    enum Live {
        Session(Pairs),
        MissingProject(String),
        /// A `SessionError` whose text is fixed or built from plain store text.
        Refused(String),
    }

    /// `sessions.live(target)`, or None when Python would raise an error this
    /// module does not print (an unknown session, an unknown project, a bad
    /// project record).
    fn live(target: &str, st: &Pairs, today: &str, store: &Store, root: &Path) -> Option<Live> {
        let open: Vec<&Pairs> = list(st, "sessions")
            .iter()
            .rev()
            .filter_map(|s| match s {
                Canon::Map(s) if text(s, "ended") == Some("") => Some(s),
                _ => None,
            })
            .collect();
        let s = open
            .iter()
            .find(|s| text(s, "id") == Some(target))
            .or_else(|| open.iter().find(|s| text(s, "project") == Some(target)))?;
        let (id, project, day) = (text(s, "id")?, text(s, "project")?, text(s, "day")?);
        if day != today {
            return Some(Live::Refused(format!(
                "session {id} was opened on {day}: end it (careerbrew work session end {id}) and open today's"
            )));
        }
        // `projects.quiet(project)`: the project's record and its quiet date.
        let top = super::super::rust24::project_map(store, root)?;
        let projects = match get(&top, "projects") {
            None => Vec::new(),
            Some(value) if !truthy(value) => Vec::new(),
            Some(value) => map(value)?.clone(),
        };
        let Some(record) = get(&projects, project) else {
            let every = super::super::rust24::project_pairs(&top)?;
            return Some(Live::MissingProject(super::super::rust24::unknown_text(
                &every, project,
            )??));
        };
        let record = map(record)?;
        let quiet = match get(record, "quiet_until") {
            None => false,
            Some(value) if !truthy(value) => false,
            Some(Canon::Str(until)) if day_of(until).is_some() => today < until.as_str(),
            Some(_) => return None,
        };
        if quiet {
            return Some(Live::Refused(
                "this project is quiet until its saved date; clear --quiet-until to resume it"
                    .into(),
            ));
        }
        Some(Live::Session((*s).clone()))
    }

    /// `sessions.resource(value)`: the resource, or the `SessionError` text.
    pub(in crate::steps) fn resource(raw: &str, terms: &[String]) -> Result<String, String> {
        use careerbrew_policy::text::is_space;
        let value = raw.trim_matches(is_space);
        let short = value.chars().count() <= 200;
        if let Some(rest) = value.strip_prefix("pr:") {
            return numbered_resource("pr", rest)
                .filter(|_| raw == value && short)
                .ok_or_else(|| {
                    "a PR claim is pr:owner/repo#number, with no whitespace or leading zeroes"
                        .into()
                });
        }
        let named = value.split_once(':').is_some_and(|(kind, name)| {
            USE_KINDS.contains(&kind) && !name.is_empty() && !name.contains(is_space)
        });
        if named && short {
            return Ok(value.to_owned());
        }
        let shown = careerbrew_policy::outputs::cut(value, 40, terms);
        Err(format!(
            "claim {}: name it like a step's `uses:` entry, <kind>:<name> with kind {} (a thread's reply draft is slack-draft:<channel>/<ts>)",
            careerbrew_policy::approvals::py_repr(&shown),
            USE_KINDS.join(", ")
        ))
    }

    /// `owner/repo#number` after `pr:` or `issue:`, with owner and repo in lower case.
    pub(in crate::steps) fn numbered_resource(kind: &str, rest: &str) -> Option<String> {
        let (owner, rest) = rest.split_once('/')?;
        let (repo, number) = rest.split_once('#')?;
        let part = |s: &str| {
            !s.is_empty()
                && !matches!(s, "." | "..")
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        };
        let number_ok = number.bytes().all(|b| b.is_ascii_digit())
            && number.bytes().next().is_some_and(|b| b != b'0');
        (part(owner) && part(repo) && number_ok).then(|| {
            format!(
                "{kind}:{}/{}#{number}",
                owner.to_ascii_lowercase(),
                repo.to_ascii_lowercase()
            )
        })
    }

    /// `sessions.check_id(ident)` for an id it accepts.
    fn check_id(raw: &str) -> Option<String> {
        if !plain(raw) {
            return None;
        }
        let id = strip(raw);
        let b = id.as_bytes();
        let ok = !b.is_empty()
            && b.len() <= 64
            && b[0].is_ascii_alphanumeric()
            && b.iter()
                .all(|c| c.is_ascii_alphanumeric() || b"._:-".contains(c));
        ok.then(|| id.to_owned())
    }

    /// Inputs for commands that prune sessions or agent activity.
    struct Base {
        settings: Pairs,
        clock: Clock,
        today: String,
        keep_days: i64,
    }

    fn base(store: &Store, ctx: &Ctx) -> Option<Base> {
        let settings = read_map_yaml(store, &ctx.root.join("settings.yaml"))?;
        let clock = clock(&settings)?;
        let today = when::strftime(&clock.at, "%Y-%m-%d");
        let keep_days = whole_setting(&settings, "agent_keep_days", 7)?;
        if !(0..=36_500).contains(&keep_days) {
            return None;
        }
        Some(Base {
            settings,
            clock,
            today,
            keep_days,
        })
    }

    pub(crate) fn vault() -> Option<careerbrew_vault::transfer::Context> {
        careerbrew_vault::transfer::Context::from_env().ok()
    }

    // ---------- work claim take ----------

    pub(super) fn claim_take(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
        if args.text("resource")?.starts_with("issue:") {
            use super::super::work_board;
            return Some(work_board::outcome(work_board::claim(args, ctx, false)));
        }
        take_claim(
            args.text("resource")?,
            args.text("session")?,
            args.int("minutes"),
            ctx,
            false,
        )
    }

    fn take_claim(
        resource_arg: &str,
        session: &str,
        requested_minutes: Option<i64>,
        ctx: &Ctx,
        for_draft: bool,
    ) -> Option<Outcome> {
        let session_error = |message: &str| {
            if for_draft {
                draft_fail(message, 2)
            } else {
                served(format!("error: {message} (breaks US-107)\n"), 2)
            }
        };
        // `sessions.take` reads the resource first and writes nothing on a
        // bad one. `draft replace` builds its own, so it keeps to Python.
        let res = match resource(resource_arg, &ctx.say_terms()?) {
            Ok(res) => res,
            Err(_) if for_draft => return None,
            Err(message) => return session_error(&message),
        };
        if session.is_ascii() && !plain(session) {
            return None;
        }
        let vault = vault()?;
        let store = vault.store();
        let b = base(&store, ctx)?;
        let minutes = match requested_minutes {
            Some(minutes) => minutes,
            None => setting_int(&b.settings, "work_claim_minutes", 30)?,
        };
        if !(1..=480).contains(&minutes) {
            return session_error("--minutes: a claim lasts 1 to 480 minutes");
        }
        let path = ctx.root.join(SESSIONS);
        let lock = careerbrew_vault::lock::lock_path(&path);
        if !record_state::usable(&ctx.root, &path) || !record_state::usable(&ctx.root, &lock) {
            return session_refusal();
        }
        let Some((_, st)) = load_sessions(&store, &path) else {
            return damaged_sessions(&store, &path);
        };
        if !names_open_session(&st, session) {
            let mut message = if session.is_ascii() {
                let terms = ctx.say_terms()?;
                super::super::rust15::no_session(&careerbrew_policy::outputs::cut(
                    session, 64, &terms,
                ))?
            } else {
                super::super::rust15::no_session_text(&cut_repr(session, 64, ctx)?)
            };
            if for_draft {
                return session_error(&message);
            }
            let terms = ctx.say_terms()?;
            super::super::rust16::pin_local_clock(&ctx.root)?;
            message.push_str(&super::super::rust15::live_names(session, ctx, &terms)?);
            let line = format!("error: {message} (breaks US-107)");
            let line = careerbrew_policy::outputs::redact(&line, &terms);
            return served(format!("{line}\n"), 2);
        }
        let s = match live(session, &st, &b.today, &store, &ctx.root)? {
            Live::Session(s) => s,
            Live::Refused(message) => return session_error(&message),
            Live::MissingProject(message) if for_draft => return draft_fail(&message, 2),
            Live::MissingProject(_) => return None,
        };
        let sid = text(&s, "id")?.to_owned();
        let Ok(write_lock) = careerbrew_vault::lock::acquire_exact(&lock) else {
            return session_refusal();
        };
        let Some((_, mut st)) = load_sessions(&store, &path) else {
            return damaged_sessions(&store, &path);
        };
        let clock = clock(&b.settings)?;
        let now = clock.at.timestamp();
        let at = when::iso_seconds(&clock.at);
        let until = when::iso_seconds(&plus_minutes(&clock, minutes)?);
        let today = when::strftime(&clock.at, "%Y-%m-%d");
        let keep = keep_date(&today, b.keep_days)?;
        let before = st.clone();
        let open = open_ids(&st);
        if !open.contains(&sid) {
            return session_refusal();
        }
        let held = list(&st, "claims")
            .iter()
            .find(|c| {
                matches!(c, Canon::Map(c) if text(c, "resource") == Some(res.as_str()))
                    && holds(c, now, &open)
            })
            .cloned();
        if let Some(Canon::Map(c)) = &held {
            // Another session holds it: Python's message shows the
            // resource only where business data may show.
            if text(c, "session") != Some(sid.as_str()) {
                let owner = text(c, "session")?;
                let hhmm = text(c, "until")?.get(11..16)?;
                let resource = if show_work_records(ctx, false)? {
                    res.clone()
                } else {
                    format!("{}:(hidden)", res.split(':').next()?)
                };
                emit(ctx, "work.claim", &[("status", quote("held"))]);
                let message = format!(
                    "{resource} is claimed by session {owner} until {hhmm}: skip it (the claim ends when that session releases it, ends, or at that time)"
                );
                if for_draft {
                    emit(ctx, "draft.replace", &[("status", quote("claimed"))]);
                    return draft_fail(&message, 1);
                }
                return served(format!("error: {message} (breaks US-107)\n"), 1);
            }
        }
        let Some(claims) = list_mut(&mut st, "claims") else {
            return session_refusal();
        };
        claims.retain(|c| !matches!(c, Canon::Map(c) if text(c, "resource") == Some(res.as_str())));
        let s = |value: &str| Canon::Str(value.to_owned());
        claims.push(Canon::Map(vec![
            (s("resource"), s(&res)),
            (s("session"), s(&sid)),
            (s("at"), s(&at)),
            (s("until"), s(&until)),
        ]));
        if prune(&mut st, now, &keep).is_none()
            || (st != before && store.write_json(&path, &Canon::Map(st)).is_err())
        {
            return session_refusal();
        }
        let renewed = held.is_some();
        drop(write_lock);
        let status = if renewed { "renewed" } else { "taken" };
        emit(
            ctx,
            "work.claim",
            &[("status", quote(status)), ("minutes", minutes.to_string())],
        );
        if for_draft {
            return served(String::new(), 0);
        }
        let verb = if renewed { "renewed" } else { "claimed" };
        let hhmm = until.get(11..16)?;
        served(
            format!("{verb} {res} for session {sid} until {hhmm}; release it when done: careerbrew work claim release {res} --session {sid}\n"),
            0,
        )
    }

    // ---------- work claim release ----------

    pub(super) fn claim_release(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
        if args.text("resource")?.starts_with("issue:") {
            use super::super::work_board;
            return Some(work_board::outcome(work_board::claim(args, ctx, true)));
        }
        let (raw_res, raw_session) = (args.text("resource")?, args.text("session")?);
        let res = match resource(raw_res, &ctx.say_terms()?) {
            Ok(res) => res,
            Err(message) => {
                return served(format!("error: {message} (breaks US-107)\n"), 2);
            }
        };
        let ident = check_id(raw_session)?;
        let vault = vault()?;
        let store = vault.store();
        let b = base(&store, ctx)?;
        let path = ctx.root.join(SESSIONS);
        let lock = careerbrew_vault::lock::lock_path(&path);
        if !record_state::usable(&ctx.root, &path) || !record_state::usable(&ctx.root, &lock) {
            return session_refusal();
        }
        let now = b.clock.at.timestamp();
        let keep = keep_date(&b.today, b.keep_days)?;
        let Ok(write_lock) = careerbrew_vault::lock::acquire_exact(&lock) else {
            return session_refusal();
        };
        let Some((_, mut st)) = load_sessions(&store, &path) else {
            return damaged_sessions(&store, &path);
        };
        let before = st.clone();
        let Some(claims) = list_mut(&mut st, "claims") else {
            return session_refusal();
        };
        let n = claims.len();
        claims.retain(|c| {
            !matches!(c, Canon::Map(c)
                if text(c, "resource") == Some(res.as_str())
                    && text(c, "session") == Some(ident.as_str()))
        });
        let gone = claims.len() < n;
        if prune(&mut st, now, &keep).is_none()
            || (st != before && store.write_json(&path, &Canon::Map(st)).is_err())
        {
            return session_refusal();
        }
        drop(write_lock);
        let status = if gone { "released" } else { "none" };
        emit(ctx, "work.claim", &[("status", quote(status))]);
        if !gone {
            return served(
                format!("error: session {raw_session} holds no claim on {raw_res} (careerbrew work claim list) (breaks US-107)\n"),
                2,
            );
        }
        served(format!("released {raw_res}\n"), 0)
    }

    // ---------- work agent event ----------

    /// `agents.NAME`: `^[A-Za-z0-9][A-Za-z0-9_.:/-]{0,59}$`.
    fn name_ok(value: &str) -> bool {
        let b = value.as_bytes();
        !b.is_empty()
            && b.len() <= 60
            && b[0].is_ascii_alphanumeric()
            && b.iter()
                .all(|c| c.is_ascii_alphanumeric() || b"_.:/-".contains(c))
    }

    /// `urlsplit(url)` has an http(s) scheme and a host; None when Python's
    /// `urlsplit` could raise (brackets: an IPv6 host).
    fn url_ok(url: &str) -> Option<bool> {
        let ipv6_host = url.split_once("://").is_some_and(|(before, after)| {
            after.starts_with('[') && !before.contains(['/', '?', '#'])
        });
        if ipv6_host {
            return crate::handover::blame("uses a bracketed IPv6 address");
        }
        if url.contains('[') || url.contains(']') {
            return None;
        }
        let Some(colon) = url.find(':') else {
            return Some(false);
        };
        let scheme = &url[..colon];
        let is_scheme = scheme
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b));
        if !is_scheme || !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https") {
            return Some(false);
        }
        let Some(after) = url[colon + 1..].strip_prefix("//") else {
            return Some(false);
        };
        let host = &after[..after.find(['/', '?', '#']).unwrap_or(after.len())];
        // `urlsplit` normalizes a host: a sign outside ASCII may become a
        // delimiter there, a letter or a digit cannot.
        if !host.chars().all(|c| c.is_ascii() || c.is_alphanumeric()) {
            return None;
        }
        Some(!host.is_empty())
    }

    /// The agent log's raw text and its rows with their `at` text.
    type Rows = (Option<String>, Vec<(String, Canon)>);

    /// The agent log, when every line is a JSON object Python splits and
    /// reads the same way.
    fn agent_rows(store: &Store, path: &Path) -> Option<Rows> {
        let raw = read_text(store, path)?;
        let mut rows = Vec::new();
        if let Some(text) = &raw {
            // `str.splitlines` and `str.strip` know more separators than Rust.
            // A nonbreaking space splits no line: in a string it is text,
            // outside one the line is not JSON for either reader.
            let odd = |c: char| {
                matches!(
                    c,
                    '\r' | '\u{b}' | '\u{c}' | '\u{1c}'
                        ..='\u{1f}' | '\u{85}' | '\u{2028}' | '\u{2029}'
                )
            };
            if text.chars().any(odd) {
                return None;
            }
            for line in text.split('\n') {
                if line.trim().is_empty() {
                    continue;
                }
                let row = careerbrew_vault::json_yaml::json_read(line).ok()?;
                if has_float(&row) {
                    return None;
                }
                let at = match get(map(&row)?, "at") {
                    None => String::new(),
                    Some(Canon::Str(at)) => at.clone(),
                    Some(_) => return None,
                };
                rows.push((at, row));
            }
        }
        Some((raw, rows))
    }

    /// Seconds since the epoch as `isoformat(timespec="seconds")` in UTC.
    fn utc_iso(secs: i64) -> Option<String> {
        let secs = u64::try_from(secs).ok()?;
        Some(crate::events::stamp(secs).replace('Z', "+00:00"))
    }

    fn agent_fail(message: &str) -> Option<Outcome> {
        served(format!("error: {message} (breaks US-91)\n"), 2)
    }

    /// `sessions._must` for `agent event --session`, which Python runs before
    /// it reads any other argument: the refusal for a name that no open
    /// session holds. None: a session holds it, or the store needs the checks
    /// below.
    fn no_such_session(target: &str, ctx: &Ctx) -> Option<Outcome> {
        let path = ctx.root.join(SESSIONS);
        if !record_state::usable(&ctx.root, &path) {
            return None;
        }
        let vault = vault()?;
        let (_, st) = load_sessions(&vault.store(), &path)?;
        if names_open_session(&st, target) {
            return None;
        }
        let message = super::super::rust15::no_session_text(&cut_repr(target, 64, ctx)?);
        served(format!("error: {message} (breaks US-107)\n"), 2)
    }

    /// An open session has this id or this project (`sessions.find`).
    fn names_open_session(st: &Pairs, target: &str) -> bool {
        list(st, "sessions").iter().any(|s| {
            matches!(s, Canon::Map(s) if text(s, "ended") == Some("")
                && [text(s, "id"), text(s, "project")].contains(&Some(target)))
        })
    }

    /// The `repr` of a value cut to `limit` characters. A private term is
    /// hidden in the whole value before a cut can split it.
    fn cut_repr(value: &str, limit: usize, ctx: &Ctx) -> Option<String> {
        let whole = if value.chars().count() > limit {
            careerbrew_policy::outputs::redact(value, &ctx.say_terms()?)
        } else {
            value.to_owned()
        };
        let shown: String = whole.chars().take(limit).collect();
        Some(careerbrew_policy::approvals::py_repr(&shown))
    }

    /// An agent, run or session outside ASCII: Python's refusal, in its order
    /// (`cmd_work_agent`, then `agents._check`), with no write. `Ok` holds the
    /// agent, run and session to go on with: the names without the space around
    /// them, and the session id that a project name stands for.
    fn foreign_names(
        agent: &str,
        run: &str,
        session: &str,
        project: &str,
        status: &str,
        ctx: &Ctx,
    ) -> Option<Result<(String, String, String), Outcome>> {
        if [agent, run, session].iter().all(|text| text.is_ascii())
            || !["running", "done", "failed"].contains(&status)
        {
            return Some(Ok((agent.to_owned(), run.to_owned(), session.to_owned())));
        }
        let (mut run, mut session) = (run.to_owned(), session.to_owned());
        if !session.is_empty() {
            if let Some(refused) = no_such_session(&session, ctx) {
                return Some(Err(refused));
            }
            let vault = vault()?;
            let store = vault.store();
            let b = base(&store, ctx)?;
            let path = ctx.root.join(SESSIONS);
            if !record_state::usable(&ctx.root, &path) {
                return None;
            }
            let (_, st) = load_sessions(&store, &path)?;
            match live(&session, &st, &b.today, &store, &ctx.root)? {
                Live::Refused(message) => {
                    let text = format!("error: {message} (breaks US-107)\n");
                    return Some(Err(served(text, 2)?));
                }
                Live::MissingProject(_) => return None,
                Live::Session(s) => {
                    let (id, own) = (text(&s, "id")?, text(&s, "project")?);
                    if (!run.is_empty() && run != id) || (!project.is_empty() && project != own) {
                        let message =
                            "--session sets the run and the project: leave out --run and --project";
                        return Some(Err(agent_fail(message)?));
                    }
                    (run, session) = (id.to_owned(), id.to_owned());
                }
            }
        }
        // Python's `str.strip` takes every Unicode space.
        let agent = careerbrew_policy::text::strip(agent);
        // An empty run stays empty: the agent stands in for it later.
        let named = !run.is_empty();
        let run = careerbrew_policy::text::strip(if named { &run } else { agent });
        for (label, value) in [("agent", agent), ("run", run)] {
            if !name_ok(value) {
                let shown = cut_repr(value, 60, ctx)?;
                let message = format!("bad {label} name {shown}: use 1 to 60 letters, digits, and _ . : / - (for example review-bot)");
                return Some(Err(agent_fail(&message)?));
            }
        }
        let run = if named { run } else { "" };
        Some(Ok((agent.to_owned(), run.to_owned(), session)))
    }

    pub(super) fn agent_event(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
        let (agent, title, status) = (
            args.text("agent")?,
            args.text("title")?,
            args.text("status")?,
        );
        let given = |name| args.text(name).unwrap_or("");
        let (project, url, run, session) = (
            given("project"),
            given("url"),
            given("run"),
            given("session"),
        );
        let checked = match foreign_names(agent, run, session, project, status, ctx)? {
            Ok(names) => names,
            Err(refused) => return Some(refused),
        };
        let (agent, run, session) = (checked.0.as_str(), checked.1.as_str(), checked.2.as_str());
        if !session.is_empty() && ["running", "done", "failed"].contains(&status) {
            if let Some(refused) = no_such_session(session, ctx) {
                return Some(refused);
            }
        }
        // A project name and a link may hold any letter or space.
        if ![agent, status, run, session].iter().all(|text| plain(text))
            || ![project, url].iter().all(|text| {
                !text
                    .chars()
                    .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
            })
            || !title
                .chars()
                .all(|c| !c.is_control() || careerbrew_policy::text::is_space(c))
            || !["running", "done", "failed"].contains(&status)
        {
            return None;
        }
        let vault = vault()?;
        let store = vault.store();
        let b = base(&store, ctx)?;
        let (mut run, mut project) = (run.to_owned(), project.to_owned());
        if !session.is_empty() {
            let path = ctx.root.join(SESSIONS);
            if !record_state::usable(&ctx.root, &path) {
                return session_refusal();
            }
            let Some((_, st)) = load_sessions(&store, &path) else {
                return damaged_sessions(&store, &path);
            };
            match live(session, &st, &b.today, &store, &ctx.root)? {
                Live::Refused(message) => {
                    return served(format!("error: {message} (breaks US-107)\n"), 2)
                }
                Live::MissingProject(_) => return None,
                Live::Session(s) => {
                    let (id, own) = (text(&s, "id")?, text(&s, "project")?);
                    if (!run.is_empty() && run != id) || (!project.is_empty() && project != own) {
                        return agent_fail(
                            "--session sets the run and the project: leave out --run and --project",
                        );
                    }
                    (run, project) = (id.to_owned(), own.to_owned());
                }
            }
        }
        // `agents._check`, in its order.
        let agent = strip(agent);
        let run = strip(if run.is_empty() { agent } else { &run }).to_owned();
        let title = title
            .split(careerbrew_policy::text::is_space)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        // `" ".join(project.split())` and `url.strip()`.
        let project = project.split_whitespace().collect::<Vec<_>>().join(" ");
        let url = url.trim();
        for (label, value) in [("agent", agent), ("run", &run)] {
            if !name_ok(value) {
                let shown = cut_repr(value, 60, ctx)?;
                return agent_fail(&format!("bad {label} name {shown}: use 1 to 60 letters, digits, and _ . : / - (for example review-bot)"));
            }
        }
        if title.is_empty() {
            return agent_fail(
                "the title is empty: say in one line what the agent did or does now",
            );
        }
        let title_len = title.chars().count();
        if title_len > 200 {
            return agent_fail(&format!(
                "the title has {title_len} characters; the limit is 200: keep it to one short line"
            ));
        }
        let project_len = project.chars().count();
        if project_len > 80 {
            return agent_fail(&format!(
                "the project name has {project_len} characters; the limit is 80"
            ));
        }
        if !url.is_empty() && !url_ok(url)? {
            return agent_fail("the link must be a full http(s) URL, for example https://github.example.com/org/repo/pull/7");
        }
        // `agents.record`.
        let utc = when::into(&b.clock.at, when::zone("UTC").ok()?);
        let at = when::iso_seconds(&utc);
        let cutoff = utc_iso(utc.timestamp() - b.keep_days * 86_400)?;
        let path = ctx.root.join(AGENT_LOG);
        let lock = ctx.root.join("work/agents/.lock");
        if !record_state::usable(&ctx.root, &path) || !record_state::usable(&ctx.root, &lock) {
            return agent_log_refusal();
        }
        let s = |value: &str| Canon::Str(value.to_owned());
        let row = Canon::Map(vec![
            (s("at"), s(&at)),
            (s("agent"), s(agent)),
            (s("run"), s(&run)),
            (s("status"), s(status)),
            (s("title"), s(&title)),
            (s("url"), s(url)),
            (s("project"), s(&project)),
        ]);
        // A log only Python reads hands over before the lock file is made.
        if agent_rows(&store, &path).is_none() {
            return damaged_agent_log(&store, &path);
        }
        let Ok(write_lock) = careerbrew_vault::lock::hold_rows(&path) else {
            return agent_log_refusal();
        };
        let Some((_, rows)) = agent_rows(&store, &path) else {
            return damaged_agent_log(&store, &path);
        };
        let mut kept: Vec<Canon> = rows
            .into_iter()
            .filter(|(at, _)| at.as_str() >= cutoff.as_str())
            .map(|(_, row)| row)
            .collect();
        kept.push(row);
        if store.write_jsonl(&path, &kept).is_err() {
            return agent_log_refusal();
        }
        drop(write_lock);
        emit(
            ctx,
            "work.agent.event",
            &[("status", quote(status)), ("story", quote("us-91"))],
        );
        let shown_run = if run != agent {
            format!(" (run {run})")
        } else {
            String::new()
        };
        served(
            format!("event stored: {agent} {status}{shown_run}; Agent activity on Work shows it within seconds\n"),
            0,
        )
    }
    // ---------- work claim list ----------

    pub(super) fn show_work_records(ctx: &Ctx, json: bool) -> Option<bool> {
        let business = ctx.terminal()
            || (ctx.plugins_present()
                && careerbrew_setup::plugins::effective_policy()
                    .ok()?
                    .get("agent_may_read_business")?
                    .as_bool()?);
        if !json && !super::super::unowned::utf8_stdout() {
            return None;
        }
        Some(business)
    }

    /// The open ask a new draft to this target would repeat. The person and
    /// the topic show only where work records may show.
    fn open_ask(ctx: &Ctx, target: &str) -> Option<String> {
        use careerbrew_projects::{asks, field, text};
        let every = careerbrew_projects::projects::load(ctx.root.as_path()).ok()?;
        let (name, project) = asks::in_thread(&every, target)?;
        let made_at = text(field(&project["promise"], "made_at"));
        let today = careerbrew_projects::today();
        let shown = match (show_work_records(ctx, false), ctx.say_terms()) {
            // Hide private terms in the complete line, then cut it.
            (Some(true), Some(terms)) => careerbrew_policy::outputs::redact(
                &asks::brief_text(
                    &text(field(project, "title")),
                    &text(field(&project["promise"], "to")),
                    &made_at,
                    today,
                ),
                &terms,
            )
            .chars()
            .take(200)
            .collect(),
            _ => asks::age(&made_at, today),
        };
        Some(format!(
            "open ask in this thread: {name}, {shown}; reply there instead of asking again"
        ))
    }

    fn output_line(value: &str) -> bool {
        !value
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
    }

    /// `cmd_work_claim` with no action: the claims that hold now, their
    /// resources in full where business data shows and hidden elsewhere.
    pub(super) fn claim_list(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
        let show = show_work_records(ctx, args.flag("json"))?;
        let mut returned = Vec::new();
        let (issues, stderr, code) =
            match super::super::work_board::list(ctx, show, args.flag("json"), &mut returned) {
                Ok(rows) => (rows, String::new(), 0),
                Err(msg) => (Vec::new(), format!("{msg}\n"), 1),
            };
        let finish = |stdout| {
            Some(Outcome {
                stdout,
                stderr,
                code,
                emit_event: true,
            })
        };
        let vault = vault()?;
        let store = vault.store();
        let b = base(&store, ctx)?;
        let (_, mut st) = load_sessions(&store, &ctx.root.join(SESSIONS))?;
        let keep = keep_date(&b.today, b.keep_days)?;
        prune(&mut st, b.clock.at.timestamp(), &keep)?;
        // (session, at, until, kind) per claim, all printable ASCII.
        let mut rows: Vec<[&str; 4]> = Vec::new();
        // The whole stored rows and their resources, where business data shows.
        let mut full: Vec<String> = Vec::new();
        let mut resources: Vec<&str> = Vec::new();
        for claim in list(&st, "claims") {
            let c = map(claim)?;
            let (res, session, at, until) = (
                text(c, "resource")?,
                text(c, "session")?,
                text(c, "at")?,
                text(c, "until")?,
            );
            if !args.flag("json") && ![res, session, at, until].iter().all(|t| output_line(t)) {
                return None;
            }
            let kind = res.split(':').next().unwrap_or(res);
            rows.push([session, at, until, kind]);
            if show {
                full.push(stored_row(c)?);
                resources.push(res);
            }
        }
        let mut out = String::new();
        let extra = if args.flag("json") && !returned.is_empty() {
            format!(", \"returned\": [{}]", returned.join(", "))
        } else {
            String::new()
        };
        if args.flag("json") && show {
            full.extend(issues);
            return finish(format!("{{\"claims\": [{}]{extra}}}\n", full.join(", ")));
        }
        if args.flag("json") {
            out.push_str("{\"claims\": [");
            for (i, [session, at, until, kind]) in rows.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&format!(
                    "{{\"session\": {}, \"at\": {}, \"until\": {}, \"kind\": {}}}",
                    quote(session),
                    quote(at),
                    quote(until),
                    quote(kind)
                ));
            }
            for (i, issue) in issues.iter().enumerate() {
                if i > 0 || !rows.is_empty() {
                    out.push_str(", ");
                }
                out.push_str(issue);
            }
            out.push_str(&format!("]{extra}}}\n"));
            return finish(out);
        }
        for (i, [session, _, until, kind]) in rows.iter().enumerate() {
            let hhmm = until.chars().skip(11).take(5).collect::<String>();
            let resource = match resources.get(i) {
                Some(resource) => (*resource).to_owned(),
                None => format!("{kind}:(hidden)"),
            };
            out.push_str(&format!("  {resource}  session {session}  until {hhmm}\n"));
        }
        for issue in &issues {
            out.push_str(issue);
        }
        out.push_str(&format!("claims: {} held\n", rows.len() + issues.len()));
        if !returned.is_empty() {
            out.push_str("returned issues:\n");
            out.extend(returned);
        }
        finish(out)
    }

    /// Owner JSON keeps all fields of a stored claim in their saved order.
    fn stored_row(row: &Pairs) -> Option<String> {
        let mut out = String::new();
        super::super::rust30::dumps(&Canon::Map(row.clone()), &mut out)?;
        Some(out)
    }

    // ---------- work agent show ----------

    /// One run as `agents.runs` builds it.
    struct Run {
        agent: String,
        run: String,
        project: String,
        status: String,
        at: String,
        started_at: String,
        events: u64,
        title: String,
        url: String,
    }

    /// A stored text field: absent reads as `default`, a non-text value
    /// (whose `str()` this module does not port) refuses.
    fn field_text(row: &Pairs, key: &str, default: &str) -> Option<String> {
        match get(row, key) {
            None => Some(default.to_owned()),
            Some(Canon::Str(value)) => Some(value.clone()),
            Some(Canon::Null) => Some("None".into()),
            Some(Canon::Bool(value)) => Some(if *value { "True" } else { "False" }.into()),
            Some(Canon::Int(value)) => Some(value.to_string()),
            Some(_) => None,
        }
    }

    /// `agents.runs(now)` for rows read by `agent_rows`.
    fn agent_runs(
        mut rows: Vec<(String, Canon)>,
        now: i64,
        keep_days: i64,
        quiet_minutes: i64,
    ) -> Option<Vec<Run>> {
        let cutoff = utc_iso(now - keep_days * 86_400)?;
        let quiet = utc_iso(now - quiet_minutes * 60)?;
        // `sorted(load(), key=at)`: stable, by code point.
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        let mut out: Vec<Run> = Vec::new();
        for (at, row) in rows {
            let r = map(&row)?;
            let agent = field_text(r, "agent", "")?;
            let run = field_text(r, "run", "")?;
            let status = field_text(r, "status", "running")?;
            let project = match get(r, "project") {
                None | Some(Canon::Null) => String::new(),
                Some(Canon::Str(value)) => value.clone(),
                Some(_) => return None,
            };
            if at.as_str() < cutoff.as_str() {
                continue;
            }
            let index = out.iter().position(|p| p.agent == agent && p.run == run);
            let prev = index.map(|i| &out[i]);
            let restart = prev.is_none_or(|p| {
                matches!(p.status.as_str(), "done" | "failed") && status == "running"
            });
            let kept = match (prev, restart) {
                (Some(p), false) => Some(p),
                _ => None,
            };
            let project = if !project.is_empty() {
                project
            } else {
                kept.map(|p| p.project.clone()).unwrap_or_default()
            };
            let (started_at, events) = match kept {
                Some(p) => (p.started_at.clone(), p.events + 1),
                None => (at.clone(), 1),
            };
            // `str(r.get("title", ""))` and `str(r.get("url") or "")`.
            let title = field_text(r, "title", "")?;
            let url = match get(r, "url") {
                None | Some(Canon::Null) => String::new(),
                Some(Canon::Str(value)) => value.clone(),
                Some(_) => return None,
            };
            let next = Run {
                agent,
                run,
                project,
                status,
                at,
                started_at,
                events,
                title,
                url,
            };
            match index {
                Some(i) => out[i] = next,
                None => out.push(next),
            }
        }
        out.sort_by(|a, b| {
            (b.at.as_str(), b.agent.as_str(), b.run.as_str()).cmp(&(
                a.at.as_str(),
                a.agent.as_str(),
                a.run.as_str(),
            ))
        });
        for r in &mut out {
            if r.status == "running" && r.at.as_str() < quiet.as_str() {
                r.status = "quiet".into();
            }
        }
        Some(out)
    }

    /// `cmd_work_agent` show, with titles and links where business data
    /// shows and hidden elsewhere.
    pub(super) fn agent_show(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
        let show = show_work_records(ctx, args.flag("json"))?;
        let vault = vault()?;
        let store = vault.store();
        let b = base(&store, ctx)?;
        let quiet = whole_setting(&b.settings, "agent_quiet_minutes", 60)?;
        if !(0..=1_000_000).contains(&quiet) {
            return None;
        }
        let (_, rows) = agent_rows(&store, &ctx.root.join(AGENT_LOG))?;
        let runs = agent_runs(rows, b.clock.at.timestamp(), b.keep_days, quiet)?;
        let count = |s: &str| runs.iter().filter(|r| r.status == s).count();
        let (running, quiet_n, done, failed) = (
            count("running"),
            count("quiet"),
            count("done"),
            count("failed"),
        );
        if args.flag("json") {
            let mut out = format!("{{\"counts\": {{\"running\": {running}, \"quiet\": {quiet_n}, \"done\": {done}, \"failed\": {failed}}}, \"runs\": [");
            for (i, r) in runs.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&format!(
                    "{{\"agent\": {}, \"run\": {}, \"project\": {}, \"status\": {}, \"at\": {}, \"started_at\": {}, \"events\": {}{}}}",
                    quote(&r.agent),
                    quote(&r.run),
                    quote(&r.project),
                    quote(&r.status),
                    quote(&r.at),
                    quote(&r.started_at),
                    r.events,
                    if show {
                        format!(", \"title\": {}, \"url\": {}", quote(&r.title), quote(&r.url))
                    } else {
                        String::new()
                    }
                ));
            }
            out.push_str("]}\n");
            return served(out, 0);
        }
        if runs.is_empty() {
            return served("no agent activity yet: an agent reports each step with careerbrew work agent event <agent> \"<what it did>\" [--project <name>] [--url <link>]; --status done ends the run\n".into(), 0);
        }
        let mut out = format!(
            "{} run(s): {running} running, {quiet_n} quiet, {done} done, {failed} failed\n",
            runs.len()
        );
        for r in &runs {
            if ![&r.agent, &r.run, &r.status, &r.project, &r.at]
                .iter()
                .all(|text| output_line(text))
            {
                return None;
            }
            let run = if r.run != r.agent {
                format!(" ({})", r.run)
            } else {
                String::new()
            };
            let project = if r.project.is_empty() {
                "(no project)"
            } else {
                &r.project
            };
            out.push_str(&format!(
                "  {:<8} {}{run}  {project}  {} event(s), last {}",
                r.status, r.agent, r.events, r.at
            ));
            if show {
                // A title or link that breaks a line would split Python's row.
                if !output_line(&r.title) || !output_line(&r.url) {
                    return None;
                }
                out.push_str(&format!("  {}", r.title));
                if !r.url.is_empty() {
                    out.push_str(&format!("  {}", r.url));
                }
            }
            out.push('\n');
        }
        if !show {
            out.push_str("titles and links hidden: stdout is not a terminal and no plugin policy allows agents to read business data\n");
        }
        served(out, 0)
    }

    // ---------- draft show, draft replace ----------

    fn draft_fail(message: &str, code: i32) -> Option<Outcome> {
        served(format!("error: {message} (breaks US-98)\n"), code)
    }

    /// `drafts.TARGET` and its `..` rule, for printable ASCII.
    fn target_ok(target: &str) -> bool {
        careerbrew_sessions::drafts::check_target(target).is_ok()
    }

    enum Target {
        Ok(String),
        /// The error Python prints for a bad target.
        Bad(Option<Outcome>),
    }

    /// `drafts.check_target(raw)`: the stripped target, or its error. None
    /// when an ASCII error's `repr` could differ (a quote or a backslash).
    fn check_target(raw: &str, ctx: &Ctx) -> Option<Target> {
        if !raw.is_ascii() {
            let target = raw.trim_matches(careerbrew_policy::text::is_space);
            if target_ok(target) {
                return Some(Target::Ok(target.to_owned()));
            }
            let shown = cut_repr(target, 40, ctx)?;
            return Some(Target::Bad(draft_fail(
                &format!("draft target {shown}: use a short id such as C123/1700000000.000100 (letters, digits, . _ : / # @ -)"),
                2,
            )));
        }
        if !plain(raw) {
            return None;
        }
        let target = strip(raw);
        if target_ok(target) {
            return Some(Target::Ok(target.to_owned()));
        }
        if target.contains('\'') || target.contains('\\') {
            return None;
        }
        let shown = target.get(..target.len().min(40))?;
        Some(Target::Bad(draft_fail(
            &format!("draft target '{shown}': use a short id such as C123/1700000000.000100 (letters, digits, . _ : / # @ -)"),
            2,
        )))
    }

    /// `LocalBackend().path(target)`: the file name is a digest.
    fn draft_path(root: &Path, target: &str) -> std::path::PathBuf {
        let digest = careerbrew_sessions::digest(target);
        root.join("drafts").join(format!("{}.txt", &digest[..24]))
    }

    /// `cmd_draft_show`: the saved text where business data shows, else its
    /// length.
    pub(super) fn draft_show(args: &Parsed, ctx: &Ctx, show: bool) -> Option<Outcome> {
        // Python cannot print the stored text where stdout is not UTF-8.
        if show && !super::super::unowned::utf8_stdout() {
            return None;
        }
        let raw = args.text("target")?;
        let target = match check_target(raw, ctx)? {
            Target::Ok(target) => target,
            Target::Bad(outcome) => return outcome,
        };
        let vault = vault()?;
        let store = vault.store();
        let text = read_text(&store, &draft_path(&ctx.root, &target))?;
        if text.as_deref().is_some_and(|t| !super::comparable(t)) {
            return None;
        }
        let shown = careerbrew_sessions::drafts::normalize(text.as_deref());
        if shown.is_empty() {
            return draft_fail(&format!("no draft saved for {raw} (the live cycle lists each target it saved: careerbrew work live cycle)"), 1);
        }
        if show {
            return served(format!("{}\n", text?), 0);
        }
        served(
            format!("draft {raw}: {} characters, never sent (text hidden: stdout is not a terminal and no plugin policy allows agents to read business data)\n", shown.chars().count()),
            0,
        )
    }

    /// The sentence that refuses a draft another session holds, or `Some(None)`.
    fn claimed_by_another(
        store: &careerbrew_vault::store::Store,
        uses: &str,
        session: &str,
        ctx: &Ctx,
    ) -> Option<Option<String>> {
        let res = resource(uses, &[]).ok()?;
        // sessions.holder checks expiry without pruning old sessions.
        let settings = read_map_yaml(store, &ctx.root.join("settings.yaml"))?;
        let (_, st) = load_sessions(store, &ctx.root.join(SESSIONS))?;
        let now = clock(&settings)?.at.timestamp();
        let open = open_ids(&st);
        let held = list(&st, "claims").iter().find(|c| {
            matches!(c, Canon::Map(c) if text(c, "resource") == Some(res.as_str()))
                && holds(c, now, &open)
        });
        let Some(Canon::Map(c)) = held else {
            return Some(None);
        };
        let holder = text(c, "session")?;
        if holder == session {
            return Some(None);
        }
        let hhmm = text(c, "until")?.get(11..16)?;
        let resource = if show_work_records(ctx, false)? {
            res.as_str()
        } else {
            "slack-draft:(hidden)"
        };
        Some(Some(format!("{resource} is claimed by session {holder} until {hhmm}: skip it, or pass that session's --session")))
    }

    /// Replace one draft after checking or taking the session's claim.
    pub(super) fn draft_replace(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
        let raw_file = args.text("file")?;
        let session = args.text("session").unwrap_or("");
        if raw_file.is_empty() {
            return None;
        }
        // `_draft_text(a.file)` runs before `drafts.replace` checks the target.
        let file = crate::events::expand_user(raw_file, std::env::var("HOME").ok())?;
        let read = super::read(&file)?;
        // Before any handover: an unjudged text is never saved by an agent.
        if let super::Read::Text(body) = &read {
            if let Some(outcome) = crate::steps::draft_gate::refusal(ctx, args, body) {
                emit(ctx, "draft.replace", &[("status", quote("unjudged"))]);
                return Some(outcome);
            }
        }
        let body = match read {
            super::Read::Text(body) if super::draft_text(&body) => super::universal_lines(body),
            super::Read::Text(_) => return None,
            super::Read::Missing => {
                let name = super::file_name(raw_file)?;
                return draft_fail(&format!("could not read {name}: FileNotFoundError"), 2);
            }
        };
        let target = match check_target(args.text("target")?, ctx)? {
            Target::Ok(target) => target,
            Target::Bad(outcome) => return outcome,
        };
        if careerbrew_sessions::drafts::normalize(Some(&body)).is_empty() {
            return draft_fail(
                "the draft is empty: write the reply first (an emoji suggestion is not saved as a draft)",
                2,
            );
        }
        let vault = vault()?;
        let store = vault.store();
        let path = draft_path(&ctx.root, &target);
        let uses = format!("slack-draft:{target}");
        let saved_at = clock(&read_map_yaml(&store, &ctx.root.join("settings.yaml"))?)?.at;
        // Validate the draft store before taking a claim that may be saved.
        if store.encryption_enabled() {
            store.read_bytes(&path, false).ok()?;
        }
        if session.is_empty() {
            if let Some(message) = claimed_by_another(&store, &uses, session, ctx)? {
                emit(ctx, "draft.replace", &[("status", quote("claimed"))]);
                return draft_fail(&message, 1);
            }
        } else {
            let claim = take_claim(&uses, session, None, ctx, true)?;
            if claim.code != 0 {
                return Some(claim);
            }
        }
        let lock = match careerbrew_sessions::drafts::locked(
            &target,
            std::time::Duration::from_secs(10),
            &ctx.root.join("drafts"),
        ) {
            Ok(lock) => lock,
            Err(error) => {
                if error.class == "DraftBusy" {
                    emit(ctx, "draft.replace", &[("status", quote("busy"))]);
                }
                return draft_fail(&error.message, 2);
            }
        };
        // Another session can claim the draft while this one waited for the
        // lock, so the claim is read again before the text is replaced (#3142).
        match claimed_by_another(&store, &uses, session, ctx) {
            Some(None) => {}
            Some(Some(message)) => {
                emit(ctx, "draft.replace", &[("status", quote("claimed"))]);
                return draft_fail(&message, 1);
            }
            None => return draft_fail("could not read the draft claims, so nothing was saved", 1),
        }
        // Recheck under the draft lock and never hand over after a claim.
        if store.encryption_enabled() && store.read_bytes(&path, false).is_err() {
            return draft_fail("could not read the saved draft", 1);
        }
        if store.write_text(&path, &body).is_err() {
            return draft_fail(
                "could not confirm the draft write; check the saved draft before retrying",
                1,
            );
        }
        let Ok(back) = store.read_text(&path, None, false) else {
            return draft_fail("could not read the saved draft", 1);
        };
        let row = careerbrew_sessions::drafts::compare(&body, back.as_deref());
        let sent = row["sent_chars"].as_u64()?;
        if !row["same"].as_bool()? {
            let line = row["line"].as_u64()?;
            let read = row["read_chars"].as_u64()?;
            emit(
                ctx,
                "draft.replace",
                &[("line", line.to_string()), ("status", quote("mismatch"))],
            );
            return draft_fail(&format!("the saved draft differs from the text you wrote at line {line} ({read} vs {sent} characters); check the local draft store before anyone sends it"), 1);
        }
        if careerbrew_sessions::drafts::remember(&store, &ctx.root, &target, saved_at).is_err() {
            return draft_fail(
                "draft saved locally but could not add it to Drafts waiting for you",
                1,
            );
        }
        drop(lock);
        emit(
            ctx,
            "draft.replace",
            &[("chars", sent.to_string()), ("status", quote("ok"))],
        );
        let open_ask = open_ask(ctx, &target);
        if args.flag("json") {
            return served(
                format!("{{\"same\": true, \"sent_chars\": {sent}, \"uses\": {}, \"storage\": \"local\", \"chat_tool_saved\": false{}}}\n", quote(&uses), open_ask.map_or_else(String::new, |line| format!(", \"open_ask\": {}", quote(&line)))),
                0,
            );
        }
        let first = open_ask.map_or_else(String::new, |line| format!("{line}\n"));
        served(
            format!("{first}draft saved and read back: {sent} characters match; stored locally, not saved in the chat tool; save it there separately when needed; a step that writes it declares `uses: {uses}`\n"),
            0,
        )
    }
}

// ---------- wave 10: research page, mail scan ----------

/// The cases of two job-hunt commands that need no network and no mail
/// account:
/// - `research page` of a URL that is not `https://`;
/// - `mail scan` with no mail account: it prints the empty groups and
///   writes nothing.
///
/// Every other input goes to Python, before any write.
pub(super) mod hunt {
    use super::super::Ctx;
    use super::work::{emit, get, quote, read_map_yaml, vault};
    use crate::args::Parsed;
    use crate::Outcome;
    use careerbrew_vault::canon::Canon;
    use careerbrew_vault::store::Store;
    use std::path::Path;

    /// `cli.main` on a caught error: one `cli.error` row, `error: <message>`,
    /// exit 2, and no `cli.run` row.
    fn cli_error(ctx: &Ctx, command: &str, class: &str, message: &str) -> Option<Outcome> {
        emit(
            ctx,
            "cli.error",
            &[
                ("command", quote(command)),
                ("error", quote(class)),
                ("via", quote(ctx.env.caps.via)),
            ],
        );
        Some(Outcome {
            stdout: format!("error: {message}\n"),
            stderr: String::new(),
            code: 2,
            emit_event: false,
        })
    }

    /// True when nothing (a file, a folder or a link) is at `rel`; None
    /// when the check itself fails.
    fn absent(root: &Path, rel: &str) -> Option<bool> {
        match std::fs::symlink_metadata(root.join(rel)) {
            Ok(_) => Some(false),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(true),
            Err(_) => None,
        }
    }

    /// `machine.role() == "corporate"`, or None when Python could read
    /// `machine.yaml` another way.
    fn corporate(store: &Store, root: &Path) -> Option<bool> {
        if absent(root, "machine.yaml")? {
            return Some(false);
        }
        let info = read_map_yaml(store, &root.join("machine.yaml"))?;
        match get(&info, "role") {
            None => Some(false),
            Some(Canon::Str(role)) => Some(role == "corporate"),
            Some(_) => None,
        }
    }

    // ---- research page ----

    pub(super) fn research_page(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
        let url = args.text("url")?;
        if !url.starts_with("https://") {
            return cli_error(
                ctx,
                "research.page",
                "valueerror",
                "research page needs an https URL",
            );
        }
        fetch_page(ctx, url).unwrap_or_else(|| {
            refused("a saved page or setting cannot be read; check a file with `careerbrew data show <file> --keys`, then fix it with `careerbrew data edit <file>`")
        })
    }

    /// Refused before the first write.
    fn refused(text: &str) -> Option<Outcome> {
        Some(Outcome {
            stdout: String::new(),
            stderr: format!("error: {text}\n"),
            code: 2,
            emit_event: false,
        })
    }

    /// Decode entities, strip tags and collapse whitespace as in the original reader.
    fn strip_tags(raw: &str) -> Option<String> {
        let tag = regex::Regex::new(r"<[^>]+>").ok()?;
        let plain = htmlize::unescape(raw);
        let untagged = tag.replace_all(&plain, " ");
        Some(
            htmlize::unescape(untagged.as_ref())
                // Python's `\s` also holds the four separator controls.
                .split(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
        )
    }

    /// `research.page(url)`. None: a saved record cannot be read or written.
    fn fetch_page(ctx: &Ctx, url: &str) -> Option<Option<Outcome>> {
        use careerbrew_sources::transport::Transport;
        let policy = careerbrew_setup::plugins::effective_policy().ok()?;
        let allowed: Option<Vec<String>> = match policy.get("allowed_hosts") {
            None | Some(serde_json::Value::Null) => None,
            Some(hosts) => Some(
                hosts
                    .as_array()?
                    .iter()
                    .map(|h| h.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()?,
            ),
        };
        let Ok(parsed) = careerbrew_sources::http::parse_url(url) else {
            return Some(refused("give a full https address with no spaces"));
        };
        let transport = Transport::from_env();
        if transport.proxied(&parsed.host) {
            return Some(refused(
                "this machine reaches that address through a proxy; open the page in the browser instead",
            ));
        }
        if careerbrew_sources::http::check_host(url, allowed.as_deref()).is_err() {
            return Some(refused(
                "the plugin policy allowed_hosts does not list that host; use an allowed address",
            ));
        }
        let page = match save_page(ctx, &transport, allowed.as_deref(), url)? {
            Ok(page) => page,
            Err(reason) => return Some(refused(reason)),
        };
        let said = if page.changed {
            "CHANGED since last fetch"
        } else {
            "unchanged or first fetch"
        };
        Some(Some(Outcome {
            stdout: format!(
                "fetched {} chars at {}; {said}; sha256 {}\n",
                page.chars,
                page.at,
                page.sha.get(..12)?
            ),
            stderr: String::new(),
            code: 0,
            emit_event: true,
        }))
    }

    /// What one `research.page` call saved.
    pub(in crate::steps) struct Page {
        pub(in crate::steps) sha: String,
        pub(in crate::steps) legacy_sha: Option<String>,
        changed: bool,
        chars: usize,
        at: String,
    }

    pub(in crate::steps) const UNREADABLE_PAGE: &str = "the research page returned no readable text. Open it in a browser and retry with a readable page.";

    /// A fetch error leaves the record untouched. None means the saved
    /// record cannot be read or written.
    pub(in crate::steps) fn save_page(
        ctx: &Ctx,
        transport: &careerbrew_sources::transport::Transport,
        allowed: Option<&[String]>,
        url: &str,
    ) -> Option<Result<Page, &'static str>> {
        let Ok(bytes) = transport.get_page(url, AGENT, allowed) else {
            return Some(Err(
                "the page could not be fetched; check the address and your network connection",
            ));
        };
        let raw = String::from_utf8_lossy(&bytes);
        let visible = careerbrew_sources::http::without_scripts_and_styles(&raw);
        // Keep titles in readable records and their existing hashes. A title
        // alone is not evidence that the page body loaded.
        static TITLE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"(?is)<title\b[^>]*>.*?</title\s*>").unwrap()
        });
        if TITLE.is_match(&visible) && strip_tags(&TITLE.replace_all(&visible, " "))?.is_empty() {
            return Some(Err(UNREADABLE_PAGE));
        }
        let text = strip_tags(&visible)?;
        if text.is_empty() {
            return Some(Err(UNREADABLE_PAGE));
        }
        let terms = ctx.say_terms()?;
        let cut = |value: &str| careerbrew_policy::outputs::cut(value, 20_000, &terms);
        let text = cut(&text);
        let sha = careerbrew_day::sha256_hex(&text);
        // The page record and changes snapshot can migrate on different runs.
        let legacy_sha = if visible != raw {
            Some(careerbrew_day::sha256_hex(&cut(&strip_tags(&raw)?)))
        } else {
            None
        };
        let vault = vault()?;
        let store = vault.store();
        let folder = ctx.root.join("research").join("pages");
        std::fs::create_dir_all(&folder).ok()?;
        let name = careerbrew_day::sha256_hex(url);
        let path = folder.join(format!("{}.json", name.get(..24)?));
        let changed = match store.read_json(&path, Canon::Map(Vec::new()), true).ok()? {
            Canon::Null => false,
            Canon::Map(prev) if prev.is_empty() => false,
            Canon::Map(prev) => {
                !matches!(get(&prev, "sha256"), Some(Canon::Str(old)) if *old == sha || legacy_sha.as_ref() == Some(old))
            }
            _ => return None,
        };
        let at = careerbrew_feed::now_utc()
            .format("%Y-%m-%dT%H:%M:%S+00:00")
            .to_string();
        let chars = text.chars().count();
        let field = |key: &str, value: Canon| (Canon::Str(key.to_owned()), value);
        let record = Canon::Map(vec![
            field("url", Canon::Str(url.to_owned())),
            field("fetched_at", Canon::Str(at.clone())),
            field("sha256", Canon::Str(sha.clone())),
            field("chars", Canon::Int(chars.into())),
            field("text", Canon::Str(text)),
            field("changed", Canon::Bool(changed)),
        ]);
        store.write_json(&path, &record).ok()?;
        emit(
            ctx,
            "research.page",
            &[("status", quote(if changed { "changed" } else { "ok" }))],
        );
        Some(Ok(Page {
            sha,
            legacy_sha,
            changed,
            chars,
            at,
        }))
    }

    /// `connectors.http_get`'s `User-Agent`.
    const AGENT: &str = "careerbrew/0.2 (personal job search)";

    // ---- mail scan ----

    use careerbrew_sources::{mail, transport::Transport};
    use serde_json::{json, Value};
    use std::collections::BTreeSet;
    use std::time::Duration;

    pub(crate) struct MailPlan {
        skipped_list: bool,
        invalid: Vec<bool>,
        accounts: Vec<Value>,
        corporate: bool,
        allowed_hosts: Option<Vec<String>>,
        transport: Transport,
    }
    struct MailRead {
        messages: Vec<mail::Message>,
        cuts: Vec<String>,
        errors: Vec<String>,
    }
    pub(crate) fn plan_mail(root: &Path, store: &Store, watching: bool) -> Option<MailPlan> {
        let data = super::super::rust18::peek_map_yaml(&root.join("mail.yaml"))?;
        let configured = match data.get("accounts") {
            None => &[][..],
            Some(accounts) => accounts.as_array()?.as_slice(),
        };
        let corporate = corporate(store, root)?;
        let policy = careerbrew_setup::plugins::effective_policy().ok()?;
        let mut outlook = Vec::new();
        let mut skipped_list = false;
        let allowed = policy.get("allowed_connectors")?;
        if allowed.is_null() || allowed.as_array()?.iter().any(|kind| kind == "outlook") {
            if !absent(
                &super::super::unowned::repo_root()?,
                "knowledge/evidence_sources",
            )? {
                return None;
            }
            let plugins = careerbrew_setup::redaction::installed()?;
            let mut entries = Vec::new();
            for (file, key) in [
                ("work/sources.yaml", "sources"),
                ("work/connectors.yaml", "connectors"),
            ] {
                if watching
                    && careerbrew_web::watch_input::invalid_sources(store, root)
                        .is_some_and(|(name, _)| name == file)
                {
                    skipped_list = true;
                    continue;
                }
                let data = read_map_yaml(store, &root.join(file))?;
                match get(&data, key) {
                    None => {}
                    Some(Canon::Map(pairs)) if watching && pairs.is_empty() => {}
                    Some(Canon::List(rows)) => {
                        entries.extend(rows.iter().cloned().map(|row| ("user".to_owned(), row)));
                    }
                    Some(_) => return None,
                }
            }
            entries.extend(super::super::rust28b2_collect::plugin_sources(
                store, &plugins,
            )?);
            for (origin, row) in entries {
                if watching
                    && matches!(&row,Canon::Map(fields) if careerbrew_day::loader::invalid_outlook(fields))
                {
                    skipped_list = true;
                    continue;
                }
                let cfg = careerbrew_setup::value::from_canon(&row);
                cfg.as_object()?;
                if cfg["kind"] != "outlook" || cfg["token"].as_str().is_none_or(str::is_empty) {
                    continue;
                }
                let mut account = json!({
                    "kind": "graph", "token": cfg["token"], "name": "outlook",
                    "api": cfg["api"].as_str().unwrap_or(careerbrew_sources::connectors::GRAPH_API),
                    "machine": if origin == "user" { "any" } else { "corporate" },
                });
                for key in ["auth", "client_id", "tenant"] {
                    if let Some(value) = cfg.get(key) {
                        account[key] = value.clone();
                    }
                }
                outlook.push(account);
            }
        }
        let mut seen = configured
            .iter()
            .filter(|cfg| cfg["kind"] == "graph")
            .filter_map(|cfg| cfg["token"].as_str().map(str::to_owned))
            .collect::<BTreeSet<_>>();
        let mut accounts = Vec::new();
        for cfg in configured {
            if cfg["kind"] == "graph"
                && cfg["token"] == "keychain:careerbrew.graph"
                && cfg["auth"] != "device"
            {
                let origin = cfg["api"]
                    .as_str()
                    .unwrap_or(careerbrew_sources::connectors::GRAPH_API)
                    .trim_end_matches('/');
                if let Some(device) = outlook.iter().find(|device| {
                    device["auth"] == "device"
                        && device["token"] == "keychain:careerbrew.outlook.refresh"
                        && device["api"]
                            .as_str()
                            .is_some_and(|api| api.trim_end_matches('/') == origin)
                }) {
                    if seen.insert(device["token"].as_str()?.to_owned()) {
                        let mut replacement = cfg.clone();
                        replacement
                            .as_object_mut()?
                            .extend(device.as_object()?.clone());
                        replacement["name"] = cfg["name"].as_str().unwrap_or("graph").into();
                        replacement["machine"] =
                            cfg["machine"].as_str().unwrap_or("personal").into();
                        accounts.push(replacement);
                    }
                    continue;
                }
            }
            accounts.push(cfg.clone());
        }
        accounts.extend(outlook.into_iter().filter(|cfg| {
            cfg["token"]
                .as_str()
                .is_some_and(|token| !seen.contains(token))
        }));
        if corporate {
            accounts.retain(|cfg| matches!(cfg["machine"].as_str(), Some("corporate" | "any")));
        }

        // mail.py converts the port with int() before connecting. Keep
        // invalid values for the per-account failure check below.
        for cfg in &mut accounts {
            if cfg["kind"] == "imap" {
                let port = &cfg["port"];
                let number = match port {
                    Value::String(text) => careerbrew_web::token::py_int(text),
                    Value::Bool(value) => Some(i64::from(*value)),
                    Value::Number(n) if n.is_f64() => n.as_f64().map(|n| n as i64),
                    _ => None,
                };
                if let Some(port) = number {
                    cfg["port"] = port.into();
                }
            }
        }

        // Validate every account before starting any request.
        let invalid = |cfg: &Value| {
            let valid = match cfg["kind"].as_str() {
                Some("graph" | "jmap") => cfg["token"].is_string(),
                Some("imap") => {
                    let host = cfg["host"].as_str().unwrap_or("127.0.0.1");
                    cfg["user"].is_string()
                        && cfg["password"].is_string()
                        && cfg.get("host").is_none_or(Value::is_string)
                        && cfg
                            .get("port")
                            .is_none_or(|port| matches!(port.as_u64(), Some(1..=65535)))
                        && cfg.get("mailbox").is_none_or(Value::is_string)
                        && cfg.get("starttls").is_none_or(Value::is_boolean)
                        && (cfg["starttls"] != false || matches!(host, "127.0.0.1" | "localhost"))
                }
                _ => false,
            };
            !valid
                || cfg.get("me").is_some_and(|me| {
                    !me.as_array()
                        .is_some_and(|rows| rows.iter().all(Value::is_string))
                })
        };
        let invalid: Vec<bool> = accounts.iter().map(invalid).collect();
        if !watching && invalid.contains(&true) {
            return None;
        }
        let allowed_hosts = careerbrew_sources::allowed_hosts().ok()?;
        let transport = Transport::from_env();
        if accounts
            .iter()
            .zip(&invalid)
            .any(|(account, bad)| !bad && account["kind"] != "imap")
            && transport.requires_proxy_handoff()
        {
            return None;
        }
        Some(MailPlan {
            skipped_list,
            invalid,
            accounts,
            corporate,
            allowed_hosts,
            transport,
        })
    }
    impl MailPlan {
        /// Poll only at the mail step. A partial scan still contributes healthy
        /// accounts' messages, but must not advance the last successful check.
        pub(crate) fn poll(
            &self,
            ctx: &Ctx,
            store: &Store,
            days: i64,
            day: chrono::NaiveDate,
        ) -> Result<(usize, bool), &'static str> {
            if self.accounts.is_empty() {
                return Ok((0, self.skipped_list));
            }
            let read = self.fetch(ctx, days).ok_or("ValueError")?;
            let partial = self.skipped_list || !read.errors.is_empty() || !read.cuts.is_empty();
            if self.corporate {
                return Ok((0, partial));
            }
            let rows = interview_rows(&read.messages);
            if rows.is_empty() {
                return Ok((0, partial));
            }
            let path = ctx.root.join("jobs/inbox.jsonl");
            let held = store
                .read_jsonl(&path, false)
                .map_err(|e| super::super::unowned::store_error_name(&e))?;
            let seen = held
                .iter()
                .filter_map(|row| careerbrew_day::inbox::cstr(row, "id"))
                .collect::<BTreeSet<_>>();
            let mut results = Vec::new();
            for row in &rows {
                let id = crate::steps::rust14::get(row, "id").ok_or("KeyError")?;
                if matches!(id,Canon::Str(text) if seen.contains(text.as_str())) {
                    continue;
                }
                let digest = careerbrew_vault::helpers::digest(std::slice::from_ref(id))
                    .map_err(|_| "ValueError")?;
                let row = careerbrew_setup::value::from_canon(row);
                results.push(json!({"id":format!("mail:{}", &digest[..16]), "at":row["received"],"kind":"mail-interview","title":row["subject"],"source":"mail","origin":"user"}));
            }
            store
                .upsert_jsonl(&path, &rows, &["sender_domain", "subject", "received"])
                .map_err(|e| super::super::unowned::store_error_name(&e))?;
            let added =
                careerbrew_day::results::append(&ctx.root, &results, day).map_err(|_| "OSError")?;
            Ok((added, partial))
        }

        fn fetch(&self, ctx: &Ctx, days: i64) -> Option<MailRead> {
            let Self {
                accounts,
                transport,
                allowed_hosts,
                invalid,
                ..
            } = self;
            let now = careerbrew_feed::now_utc();
            let cutoff = now.checked_sub_signed(chrono::TimeDelta::try_days(days)?)?;
            let since = cutoff.format("%Y-%m-%dT%H:%M:%SZ").to_string();
            let imap_since = cutoff.format("%d-%b-%Y").to_string();
            let mut messages = Vec::new();
            let mut cuts = Vec::new();
            let mut errors = Vec::new();
            for (account, invalid) in accounts.iter().zip(invalid) {
                let kind = account["kind"].as_str().unwrap_or_default();
                let name = account["name"].as_str().unwrap_or(kind);
                let bounded = transport.within(Duration::from_secs(60));
                let read = if *invalid {
                    Err(careerbrew_sources::SourceError::new(
                        "KeyError",
                        "invalid mail account",
                    ))
                } else {
                    match kind {
                        "graph" => {
                            mail::scan_graph(account, &since, &bounded, allowed_hosts.as_deref())
                        }
                        "jmap" => {
                            mail::scan_jmap(account, &since, &bounded, allowed_hosts.as_deref())
                        }
                        "imap" => mail::scan_imap(account, &imap_since, allowed_hosts.as_deref()),
                        _ => unreachable!("mail account kind was validated"),
                    }
                };
                match read {
                    Ok(read) => {
                        let me = account["me"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .map(str::to_lowercase)
                            .collect::<BTreeSet<_>>();
                        messages.extend(
                            read.messages
                                .into_iter()
                                .filter(|message| !me.contains(&message.sender)),
                        );
                        if let Some(cut) = read.cut_at {
                            cuts.push(format!("  {name} (cut at {cut})\n"));
                        }
                    }
                    Err(error) => {
                        emit(
                            ctx,
                            "mail.error",
                            &[
                                ("source_kind", quote(kind)),
                                ("error", quote(&error.class.to_ascii_lowercase())),
                            ],
                        );
                        let detail = if error.status == Some(401)
                            && kind == "graph"
                            && account["auth"] != "device"
                        {
                            "Graph rejected the static token (HTTP 401). Fix: run `careerbrew connect outlook`"
                        } else {
                            error.class
                        };
                        errors.push(format!("  account error {name}: {detail}\n"));
                    }
                }
            }
            let partial = self.skipped_list || !errors.is_empty() || !cuts.is_empty();
            emit(
                ctx,
                "mail.fetch",
                &[
                    ("messages", messages.len().to_string()),
                    ("status", quote(if partial { "partial" } else { "ok" })),
                ],
            );
            Some(MailRead {
                messages,
                cuts,
                errors,
            })
        }
    }
    fn interview_rows(messages: &[mail::Message]) -> Vec<Canon> {
        messages
            .iter()
            .filter(|message| mail::interview_message(message))
            .map(|message| {
                careerbrew_setup::value::to_canon(&json!({
                    "id": message.id, "sender_domain": message.sender.rsplit('@').next(),
                    "subject": message.subject, "received": message.received,
                }))
            })
            .collect::<Vec<_>>()
    }
    pub(super) fn mail_scan(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
        let days = args.int("days")?;
        let vault = vault()?;
        let store = vault.store();
        let root = &ctx.root;
        let plan = plan_mail(root, &store, false)?;
        let corporate = plan.corporate;
        let accounts = &plan.accounts;
        let MailRead {
            messages,
            cuts,
            errors,
        } = plan.fetch(ctx, days)?;
        let partial = !errors.is_empty() || !cuts.is_empty();
        let groups = mail::classify(&messages);
        let count = |key: &str| groups[key].as_array().map(Vec::len).unwrap_or_default();
        // Each account adds at most one error: the rest were read.
        let (read, all) = (accounts.len() - errors.len(), accounts.len());
        let mut out = String::new();
        if all > 0 && read == 0 {
            // Exit 0 stays: scripts run this under `set -e` (#809).
            out.push_str("mail scan FAILED: no account was read, so this is not an empty inbox\n");
        }
        let of = if all > 0 {
            format!("{read} of {all}")
        } else {
            "0".to_owned()
        };
        out.push_str(&format!(
            "mail: {} message(s) from {of} account(s) in {days} day(s){}: linkedin_alert={}, linkedin_application={}, interview={}, other={}\n",
            messages.len(), if partial { " (partial scan)" } else { "" },
            count("linkedin_alert"), count("linkedin_application"), count("interview"), count("other"),
        ));
        for cut in cuts {
            out.push_str(&cut);
        }
        if corporate {
            out.push_str("corporate machine: job-hunt mail is not processed here\n");
        } else if count("interview") > 0 {
            let rows = interview_rows(&messages);
            if store
                .upsert_jsonl(
                    &root.join("jobs/inbox.jsonl"),
                    &rows,
                    &["sender_domain", "subject", "received"],
                )
                .is_err()
            {
                return cli_error(
                    ctx,
                    "mail.scan",
                    "oserror",
                    "could not save the interview inbox",
                );
            }
            out.push_str(&format!("{} interview or recruiter email(s): update stages with careerbrew jobs log <company> <tier> <stage>\n", count("interview")));
        }
        for error in errors {
            out.push_str(&error);
        }
        Some(Outcome {
            stdout: out,
            stderr: String::new(),
            code: 0,
            emit_event: true,
        })
    }
}
