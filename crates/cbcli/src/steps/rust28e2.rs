//! Native CLI handlers owned by `rust-28e2` (see `steps/mod.rs`):
//! `day sessions-page` (US-115), its three forms: `--save-url`,
//! `--show-url`, and the host session list on stdin.
//!
//! Python's `cmd_day_sessions_page` (`src/careerbrew/cli.py`),
//! `work/daypage.py` and `runs.day_sessions` are the reference; the run page
//! follows `report.py` (`render`, `summary`, `write`, `_prune`).
//! `careerbrew_workday` gives the session listing and the open questions.
//!
//! Every input ends here. Python's answer is matched for piped input of any
//! line ending, escaped emoji and `messages`. A damaged or hand-typed input,
//! file or machine state gets one sentence and exit 1 or 2.
//!
//! `metrics weekly` stays on Python: its `collect` runs `review.run`, whose
//! twenty metrics read the job, tutor and interview data.
use super::rust16::{pin_clock, pin_local_clock, zone_settings, Value};
use super::unowned::{summaries, Summary};
use super::Ctx;
use crate::args::Parsed;
use crate::registry::Json;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28e2.rs`.
pub const COMMANDS: &[&str] = &["day.sessions-page"];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-28e2",
    commands: COMMANDS,
    run,
};

/// Python's refusals this module cannot word the same way.
pub const PAGE_REFUSED: &str = "The sessions page cannot be built or saved, so check settings.yaml, the day folder, out/reports and installed plugins with careerbrew data show.";
const ODD_INPUT: &str = "input: holds a control character, a repeated key or an unreadable number, so remove it and retry";

/// Runs one of `COMMANDS`.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if name != "day.sessions-page" {
        return None;
    }
    page_command(args, ctx).or_else(|| out(format!("error: {PAGE_REFUSED}\n"), 1))
}

fn page_command(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let renders_page = !args.flag("show_url") && args.text("save_url").is_none_or(str::is_empty);
    // Team layers hold no clock or report key, so only unreadable ones stop.
    if !ctx.root.is_absolute() || (renders_page && ctx.team_layers().is_none()) {
        return None;
    }
    let terms = ctx.say_terms()?;
    sessions_page(args, ctx, &terms)
}

const MAX_INPUT: usize = 1_000_000;
const MAX_ROWS: usize = 200;
const ORDER: [&str; 4] = ["now", "soon", "working", "done"];
const CI: [&str; 5] = ["", "none", "pending", "pass", "fail"];
const KINDS: [&str; 3] = ["feat", "fix", "perf"];
const SESSION: [(&str, usize); 10] = [
    ("id", 80),
    ("title", 120),
    ("cwd", 300),
    ("branch", 200),
    ("pr", 300),
    ("ci", 10),
    ("running", 0),
    ("last", 300),
    ("waits", 200),
    ("deadline", 40),
];
const MERGED: [(&str, usize); 4] = [("repo", 100), ("number", 0), ("url", 300), ("kind", 10)];
const KEEP_PER_RUN: usize = 20;
const RUN: &str = "day-sessions";

fn out(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

fn vault_context() -> Option<Context> {
    if std::env::var("HOME").map_or(true, |home| home.is_empty()) {
        return None;
    }
    if let Ok(key) = std::env::var("CAREERBREW_KEY_FILE") {
        if key.starts_with('~') && key != "~" && !key.starts_with("~/") {
            return None;
        }
    }
    Context::from_env().ok()
}

/// `daypage.URL_RE`: `^https://[^\s<>"']{1,490}$` for text with no control
/// character (`$` before a final newline never applies then).
fn url_ok(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let n = rest.chars().count();
    (1..=490).contains(&n)
        && rest
            .chars()
            .all(|c| !c.is_whitespace() && !matches!(c, '<' | '>' | '"' | '\''))
}

/// A character Python and Rust could strip, match or count differently.
fn odd_char(c: char) -> bool {
    (c < ' ' && !matches!(c, '\t' | '\n' | '\r' | '\0')) || ('\u{7f}'..='\u{9f}').contains(&c)
}

// ---------- the three forms ----------

fn sessions_page(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let root: PathBuf = ctx.root.components().collect();
    let root = root.as_path();
    // `pin_clock` stops on a clock-change day; the local pin covers that day.
    let settings = match pin_clock(root) {
        Some(settings) => settings,
        None => {
            pin_local_clock(root)?;
            zone_settings(root)?
        }
    };
    let day = careerbrew_workday::today().format("%Y-%m-%d").to_string();
    let say = |text: &str| super::say_text(text, terms);
    let save = args.text("save_url").unwrap_or("");
    if !save.is_empty() {
        if save.chars().any(char::is_control) || !url_ok(save) {
            return out(
                say("error: artifact URL: must be an https:// link without spaces (US-115)"),
                2,
            );
        }
        let context = vault_context()?;
        std::fs::create_dir_all(root.join("day")).ok()?;
        let value = Canon::Map(vec![(
            Canon::Str("artifact_url".into()),
            Canon::Str(save.into()),
        )]);
        context
            .store()
            .write_json(&url_path(root, &day), &value)
            .ok()?;
        return out(
            say(&format!("sessions page: artifact link saved for {day}")),
            0,
        );
    }
    if args.flag("show_url") {
        let url = read_url(root, &day)?;
        if url.is_empty() {
            return out(
                say(&format!("sessions page: no artifact link saved for {day}")),
                1,
            );
        }
        return out(format!("{url}\n"), 0);
    }
    let pages = match settings.get("run_pages") {
        None => true,
        Some(value) if value.is_null() => return None,
        Some(value) => value.as_bool()?,
    };
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8(bytes).ok()?;
    let host = match parse(&text, terms)? {
        Ok(host) => host,
        Err(message) => return out(say(&format!("error: {message} (US-115)")), 2),
    };
    let rows = careerbrew_workday::work_session::listing(root, false).ok()?;
    let open_q =
        careerbrew_workday::questions::open_records(root, careerbrew_workday::today()).ok()?;
    let model = build(&host, &rows, &open_q)?;
    // `report.folder()` makes the folder before it lists the summaries.
    let folder = root.join("out").join("reports");
    std::fs::create_dir_all(&folder).ok()?;
    let kept = summaries(&folder)?;
    let before = before_merged(&kept, &day)?;
    let page = day_sessions(&model, &day, before);
    if !pages {
        return out(say(&summary_line(&page)), 0);
    }
    let at = careerbrew_workday::stamp();
    let at = at.get(..25).filter(|_| at.len() == 25)?.to_owned();
    let seq = 1 + kept.iter().map(|s| s.seq).max().unwrap_or(0).max(0);
    let id = new_id(RUN, &kept, &folder, &at, seq)?;
    let path = folder.join(format!("{id}.html"));
    let html = render(&page, &id);
    let data = summary_json(&page, &at, &id, &path.display().to_string(), seq, terms);
    std::fs::write(&path, &html).ok()?;
    std::fs::write(folder.join(format!("{id}.json")), &data).ok()?;
    std::fs::write(folder.join("latest.html"), &html).ok()?;
    std::fs::write(folder.join("latest.json"), &data).ok()?;
    // `_prune`: the new page is the newest; older pages of this run past
    // the newest twenty go.
    let mine: Vec<&Summary> = kept
        .iter()
        .filter(|s| s.get("run").and_then(Json::as_str) == Some(RUN))
        .collect();
    for old in mine.iter().skip(KEEP_PER_RUN - 1) {
        let Some(old_id) = old.get("id").and_then(Json::as_str) else {
            continue;
        };
        let _ = std::fs::remove_file(folder.join(format!("{old_id}.json")));
        let _ = std::fs::remove_file(folder.join(format!("{old_id}.html")));
    }
    emit_write(ctx);
    out(
        say(&format!("page: {}", path.display()))
            + &say(&format!(
                "{} (agents: careerbrew report latest --json)",
                summary_line(&page)
            )),
        0,
    )
}

fn url_path(root: &Path, day: &str) -> std::path::PathBuf {
    root.join("day").join(format!("sessions-page-{day}.json"))
}

/// `daypage.read_url`: the saved link, or "" when none or not a link.
fn read_url(root: &Path, day: &str) -> Option<String> {
    let path = url_path(root, day);
    // `paths.sub("day", ...)` makes the folder.
    std::fs::create_dir_all(root.join("day")).ok()?;
    if !path.exists() {
        return Some(String::new());
    }
    let context = vault_context()?;
    let got = context
        .store()
        .read_json(&path, Canon::Map(Vec::new()), true)
        .ok()?;
    let Canon::Map(pairs) = got else {
        return Some(String::new());
    };
    let mut url = None;
    for (key, value) in &pairs {
        if matches!(key, Canon::Str(k) if k == "artifact_url") {
            url = Some(value);
        }
    }
    match url {
        Some(Canon::Str(text)) => {
            if text.chars().any(|c| c < ' ' || c == '\u{7f}') {
                return None;
            }
            Some(if url_ok(text) {
                text.clone()
            } else {
                String::new()
            })
        }
        _ => Some(String::new()),
    }
}

// ---------- `daypage.parse` ----------

#[derive(Clone)]
struct HostSession {
    text: Vec<(&'static str, String)>,
    running: bool,
}

impl HostSession {
    fn get(&self, key: &str) -> &str {
        self.text
            .iter()
            .find(|(k, _)| *k == key)
            .map_or("", |(_, v)| v.as_str())
    }
}

struct Merged {
    repo: String,
    number: i64,
    url: String,
    kind: String,
}

struct Host {
    sessions: Vec<HostSession>,
    merged: Vec<Merged>,
    decisions: Vec<String>,
    messages: Vec<[String; 4]>,
}

/// True when every string escape is plain and no string holds a raw control
/// character. Python reports the others as "not valid JSON".
fn plain_json(text: &str) -> bool {
    let b = text.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    while i < b.len() {
        let c = b[i];
        if in_str {
            if c < 0x20 {
                return false;
            }
            if c == b'\\' {
                match b.get(i + 1) {
                    Some(b'u') => {
                        let Some(hex) = b.get(i + 2..i + 6) else {
                            return false;
                        };
                        if !hex.iter().all(u8::is_ascii_hexdigit) {
                            return false;
                        }
                        i += 6;
                        continue;
                    }
                    Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => {
                        i += 2;
                        continue;
                    }
                    _ => return false,
                }
            }
            if c == b'"' {
                in_str = false;
            }
        } else if c == b'"' {
            in_str = true;
        } else if c < 0x20 && !matches!(c, b' ' | b'\t' | b'\n' | b'\r') {
            return false;
        }
        i += 1;
    }
    true
}

/// A JSON number token in the form `json` reads: `-?(0|[1-9]\d*)(\.\d+)?([eE][+-]?\d+)?`.
fn number_ok(text: &str) -> bool {
    let b = text.as_bytes();
    let mut i = usize::from(b.first() == Some(&b'-'));
    let start = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i == start || (b[start] == b'0' && i - start > 1) {
        return false;
    }
    if b.get(i) == Some(&b'.') {
        i += 1;
        let s = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == s {
            return false;
        }
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(b.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let s = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == s {
            return false;
        }
    }
    i == b.len()
}

/// Every number well formed, every object free of duplicate keys, and no
/// string with a character the checks could treat differently.
fn plain_value(value: &Json) -> bool {
    match value {
        Json::Number(text) => number_ok(text),
        Json::Str(text) => !text.chars().any(odd_char),
        Json::Array(items) => items.iter().all(plain_value),
        Json::Object(pairs) => pairs.iter().enumerate().all(|(i, (key, v))| {
            !key.chars().any(odd_char)
                && pairs[..i].iter().all(|(other, _)| other != key)
                && plain_value(v)
        }),
        Json::Null | Json::Bool(_) => true,
    }
}

type Checked<T> = Result<T, String>;

fn get<'a>(pairs: &'a [(String, Json)], key: &str) -> Option<&'a Json> {
    pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// `_text`: a one-line string within its limit.
fn host_text(at: &str, value: &Json, limit: usize) -> Checked<String> {
    let Json::Str(text) = value else {
        return Err(format!("{at}: must be a string"));
    };
    if text.chars().count() > limit {
        return Err(format!("{at}: longer than {limit} characters"));
    }
    if text.contains(['\r', '\n', '\0']) {
        return Err(format!("{at}: must be one line"));
    }
    Ok(text.clone())
}

fn host_url(at: &str, url: &str) -> Checked<()> {
    if !url.is_empty() && !url_ok(url) {
        return Err(format!("{at}: must be an https:// link"));
    }
    Ok(())
}

/// `_obj`. Outer None: an unknown key whose `repr` this module does not
/// print.
fn host_obj<'a>(
    at: &str,
    value: &'a Json,
    allowed: &[&str],
    required: &[&str],
    terms: &[String],
) -> Option<Checked<&'a [(String, Json)]>> {
    let Json::Object(pairs) = value else {
        return Some(Err(format!("{at}: must be an object")));
    };
    let mut extra: Vec<&str> = pairs
        .iter()
        .map(|(k, _)| k.as_str())
        .filter(|k| !allowed.contains(k))
        .collect();
    extra.sort_unstable();
    if let Some(first) = extra.first() {
        let shown = careerbrew_policy::outputs::cut(first, 40, terms);
        if !shown.chars().all(|c| (' '..='~').contains(&c)) || shown.contains(['\'', '\\']) {
            return None;
        }
        return Some(Err(format!("{at}: unknown key '{shown}'")));
    }
    if let Some(missing) = required.iter().find(|k| get(pairs, k).is_none()) {
        return Some(Err(format!("{at}: missing '{missing}'")));
    }
    Some(Ok(pairs))
}

fn host_list<'a>(at: &str, value: &'a Json) -> Checked<&'a [Json]> {
    let Json::Array(items) = value else {
        return Err(format!("{at}: must be a list"));
    };
    if items.len() > MAX_ROWS {
        return Err(format!("{at}: more than {MAX_ROWS} entries"));
    }
    Ok(items)
}

fn id_ok(id: &str) -> bool {
    (1..=80).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

/// `daypage.parse`. Outer None refuses; the inner error is Python's message.
fn parse(text: &str, terms: &[String]) -> Option<Checked<Host>> {
    if text.chars().count() > MAX_INPUT {
        return Some(Err(format!("input: larger than {MAX_INPUT} characters")));
    }
    if text
        .bytes()
        .all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'))
    {
        return Some(Err("input: not valid JSON".into()));
    }
    let invalid = || Some(Err("input: not valid JSON".into()));
    if !plain_json(text) {
        return invalid();
    }
    let Ok(doc) = crate::registry::parse(text) else {
        return invalid();
    };
    if !plain_value(&doc) {
        return Some(Err(ODD_INPUT.into()));
    }
    parse_doc(&doc, terms)
}

fn parse_doc(doc: &Json, terms: &[String]) -> Option<Checked<Host>> {
    let pairs = match host_obj(
        "input",
        doc,
        &["sessions", "merged", "decisions", "messages"],
        &["sessions"],
        terms,
    )? {
        Ok(pairs) => pairs,
        Err(e) => return Some(Err(e)),
    };
    let mut host = Host {
        sessions: Vec::new(),
        merged: Vec::new(),
        decisions: Vec::new(),
        messages: Vec::new(),
    };
    let list = match host_list("sessions", get(pairs, "sessions")?) {
        Ok(list) => list,
        Err(e) => return Some(Err(e)),
    };
    let mut seen: Vec<String> = Vec::new();
    let keys: Vec<&str> = SESSION.iter().map(|(k, _)| *k).collect();
    for (n, s) in list.iter().enumerate() {
        let w = format!("sessions[{n}]");
        let s = match host_obj(&w, s, &keys, &["id", "title"], terms)? {
            Ok(s) => s,
            Err(e) => return Some(Err(e)),
        };
        let mut row = HostSession {
            text: Vec::new(),
            running: false,
        };
        for (k, limit) in SESSION {
            if k == "running" {
                match get(s, k) {
                    None => row.running = false,
                    Some(Json::Bool(v)) => row.running = *v,
                    Some(_) => return Some(Err(format!("{w}.running: must be true or false"))),
                }
            } else {
                let empty = Json::Str(String::new());
                let v = get(s, k).unwrap_or(&empty);
                match host_text(&format!("{w}.{k}"), v, limit) {
                    Ok(v) => row.text.push((k, v)),
                    Err(e) => return Some(Err(e)),
                }
            }
        }
        let id = row.get("id").to_owned();
        if !id_ok(&id) {
            return Some(Err(format!(
                "{w}.id: use letters, digits, and . _ : - (at most 80)"
            )));
        }
        if seen.contains(&id) {
            return Some(Err(format!("{w}.id: listed twice")));
        }
        seen.push(id);
        if row.get("title").trim().is_empty() {
            return Some(Err(format!("{w}.title: empty")));
        }
        if !CI.contains(&row.get("ci")) {
            return Some(Err(format!("{w}.ci: one of none, pending, pass, fail")));
        }
        if let Err(e) = host_url(&format!("{w}.pr"), row.get("pr")) {
            return Some(Err(e));
        }
        host.sessions.push(row);
    }
    let none = Json::Array(Vec::new());
    let list = match host_list("merged", get(pairs, "merged").unwrap_or(&none)) {
        Ok(list) => list,
        Err(e) => return Some(Err(e)),
    };
    let keys: Vec<&str> = MERGED.iter().map(|(k, _)| *k).collect();
    for (n, m) in list.iter().enumerate() {
        let w = format!("merged[{n}]");
        let m = match host_obj(&w, m, &keys, &keys, terms)? {
            Ok(m) => m,
            Err(e) => return Some(Err(e)),
        };
        let number = match get(m, "number")? {
            Json::Number(t) if !t.contains(['.', 'e', 'E']) => {
                let digits = t.trim_start_matches('-');
                if t.starts_with('-') || digits.len() > 9 {
                    None
                } else {
                    digits.parse::<i64>().ok().filter(|v| *v > 0)
                }
            }
            _ => None,
        };
        let Some(number) = number else {
            return Some(Err(format!("{w}.number: must be a positive whole number")));
        };
        let row = (|| -> Checked<Merged> {
            let repo = host_text(&format!("{w}.repo"), get(m, "repo").unwrap_or(&none), 100)?;
            let url = host_text(&format!("{w}.url"), get(m, "url").unwrap_or(&none), 300)?;
            host_url(&format!("{w}.url"), &url)?;
            let kind = host_text(&format!("{w}.kind"), get(m, "kind").unwrap_or(&none), 10)?;
            Ok(Merged {
                repo,
                number,
                url,
                kind,
            })
        })();
        let row = match row {
            Ok(row) => row,
            Err(e) => return Some(Err(e)),
        };
        if !KINDS.contains(&row.kind.as_str()) {
            return Some(Err(format!("{w}.kind: one of feat, fix, perf")));
        }
        if row.repo.trim().is_empty() {
            return Some(Err(format!("{w}.repo: empty")));
        }
        host.merged.push(row);
    }
    let list = match host_list("decisions", get(pairs, "decisions").unwrap_or(&none)) {
        Ok(list) => list,
        Err(e) => return Some(Err(e)),
    };
    for (n, d) in list.iter().enumerate() {
        let d = match host_text(&format!("decisions[{n}]"), d, 300) {
            Ok(d) => d,
            Err(e) => return Some(Err(e)),
        };
        if d.trim().is_empty() {
            return Some(Err(format!("decisions[{n}]: empty")));
        }
        host.decisions.push(d);
    }
    let list = match host_list("messages", get(pairs, "messages").unwrap_or(&none)) {
        Ok(list) => list,
        Err(e) => return Some(Err(e)),
    };
    for (n, m) in list.iter().enumerate() {
        let w = format!("messages[{n}]");
        let keys = ["from", "to", "sent", "read"];
        let m = match host_obj(&w, m, &keys, &keys[..3], terms)? {
            Ok(m) => m,
            Err(e) => return Some(Err(e)),
        };
        let empty = Json::Str(String::new());
        let row = [("from", 80), ("to", 80), ("sent", 40), ("read", 40)]
            .map(|(k, limit)| host_text(&format!("{w}.{k}"), get(m, k).unwrap_or(&empty), limit));
        let [from, to, sent, read] = match row {
            [Ok(a), Ok(b), Ok(c), Ok(d)] => [a, b, c, d],
            row => return row.into_iter().find_map(Result::err).map(Err),
        };
        if !id_ok(&from) || !id_ok(&to) || sent.trim().is_empty() {
            return Some(Err(format!(
                "{w}: needs sender and recipient session ids and a sent time"
            )));
        }
        host.messages.push([from, to, sent, read]);
    }
    Some(Ok(host))
}

// ---------- `daypage.build` ----------

struct Row {
    id: String,
    // Keep merge provenance in the model. The report does not publish it.
    #[allow(dead_code)]
    source: &'static str,
    title: String,
    cwd: String,
    branch: String,
    pr: String,
    ci: String,
    waits: String,
    deadline: String,
    attention: &'static str,
    doing: String,
    ask: String,
    asks: usize,
}

struct Ask {
    text: String,
    step: String,
    id: String,
}

struct Model {
    sessions: Vec<Row>,
    asks: Vec<Ask>,
    merged: Vec<Merged>,
    decisions: Vec<String>,
    messages: Vec<[String; 4]>,
    counts: [usize; 4],
}

/// A string field Python reads with `.get(key, "")`: missing is "", a
/// non-string refuses. A null reads as "" only where `allow_null`.
fn field_text(row: &Value, key: &str, allow_null: bool) -> Option<String> {
    match row.get(key) {
        None => Some(String::new()),
        Some(v) if v.is_null() && allow_null => Some(String::new()),
        Some(v) => {
            let text = v.as_str()?;
            if text.chars().any(odd_char) {
                return None;
            }
            Some(text.to_owned())
        }
    }
}

fn attention(text: &str) -> Option<&'static str> {
    ORDER.iter().copied().find(|a| *a == text)
}

fn build(host: &Host, rows: &[Value], open_q: &[Value]) -> Option<Model> {
    let mut asks = Vec::new();
    for q in open_q {
        asks.push(Ask {
            text: field_text(q, "text", false)?,
            step: field_text(q, "step", false)?,
            id: field_text(q, "id", false)?,
        });
    }
    let asks_of = |id: &str| -> Vec<&Ask> {
        let step = careerbrew_workday::work_session::step_of(id);
        asks.iter().filter(|a| a.step == step).collect()
    };
    let mut mine: Vec<(String, &Value)> = Vec::new();
    for r in rows {
        let id = r.get("id")?.as_str()?.to_owned();
        if mine.iter().any(|(other, _)| *other == id) {
            return None;
        }
        mine.push((id, r));
    }
    let mut out = Vec::new();
    for h in &host.sessions {
        let id = h.get("id");
        let found = mine.iter().position(|(other, _)| other == id);
        let r = found.map(|at| mine.remove(at).1);
        let these = asks_of(id);
        let (att, doing) = match r {
            Some(r) => {
                let mut att = attention(r.get("attention")?.as_str()?)?;
                if h.running && att != "now" {
                    att = "working";
                }
                let activity = r.get("activity")?;
                let doing = if !h.get("last").is_empty() {
                    h.get("last").to_owned()
                } else {
                    let handoff = field_text(r, "handoff", true)?;
                    if !handoff.is_empty() {
                        handoff
                    } else {
                        field_text(activity, "title", true)?
                    }
                };
                (att, doing)
            }
            None => {
                let att = if !these.is_empty() {
                    "now"
                } else if h.running {
                    "working"
                } else {
                    "soon"
                };
                (att, h.get("last").to_owned())
            }
        };
        out.push(Row {
            id: id.to_owned(),
            source: if r.is_some() { "both" } else { "host" },
            title: h.get("title").to_owned(),
            cwd: h.get("cwd").to_owned(),
            branch: h.get("branch").to_owned(),
            pr: h.get("pr").to_owned(),
            ci: h.get("ci").to_owned(),
            waits: h.get("waits").to_owned(),
            deadline: h.get("deadline").to_owned(),
            attention: att,
            doing,
            ask: these.first().map_or(String::new(), |a| a.text.clone()),
            asks: these.len(),
        });
    }
    for (id, r) in mine {
        let these = asks_of(&id);
        let activity = r.get("activity")?;
        let handoff = field_text(r, "handoff", true)?;
        let doing = if !handoff.is_empty() {
            handoff
        } else {
            field_text(activity, "title", true)?
        };
        let project = r.get("project")?.as_str()?;
        if project.chars().any(odd_char) {
            return None;
        }
        out.push(Row {
            id,
            source: "careerbrew",
            title: project.to_owned(),
            cwd: String::new(),
            branch: String::new(),
            pr: field_text(r, "handoff_link", false)?,
            ci: String::new(),
            waits: String::new(),
            deadline: String::new(),
            attention: attention(r.get("attention")?.as_str()?)?,
            doing,
            ask: these.first().map_or(String::new(), |a| a.text.clone()),
            asks: these.len(),
        });
    }
    let rank = |a: &str| ORDER.iter().position(|o| *o == a).unwrap_or(0);
    out.sort_by(|a, b| {
        (rank(a.attention), a.title.to_lowercase(), &a.id).cmp(&(
            rank(b.attention),
            b.title.to_lowercase(),
            &b.id,
        ))
    });
    let mut counts = [0usize; 4];
    for s in &out {
        counts[rank(s.attention)] += 1;
    }
    Some(Model {
        sessions: out,
        asks,
        merged: host
            .merged
            .iter()
            .map(|m| Merged {
                repo: m.repo.clone(),
                number: m.number,
                url: m.url.clone(),
                kind: m.kind.clone(),
            })
            .collect(),
        decisions: host.decisions.clone(),
        messages: host.messages.clone(),
        counts,
    })
}

#[test]
fn sessions_merge_and_sort_by_id_without_moving_the_ask() {
    let host = parse(r#"{
        "sessions": [
            {"id":"h-idle","title":"Host beta"},
            {"id":"h-run","title":"Host alpha","running":true,"last":"Building"}
        ],
        "merged": [{"repo":"example/tool","number":4,"url":"https://example.com/pull/4","kind":"fix"}]
    }"#, &[]).unwrap().ok().unwrap();
    let rows = [
        serde_json::json!({"id":"h-idle","project":"beta","attention":"done","activity":{}}),
        serde_json::json!({"id":"cb-only","project":"gamma","attention":"soon","activity":{}}),
        serde_json::json!({"id":"h-run","project":"alpha","attention":"now","activity":{}}),
    ];
    let asks = [
        serde_json::json!({"id":"q1","step":"session:h-run","text":"Approve the synthetic plan?"}),
    ];
    let model = build(&host, &rows, &asks).unwrap();
    let pairs: Vec<_> = model
        .sessions
        .iter()
        .map(|row| (row.id.as_str(), row.attention, row.source))
        .collect();
    assert_eq!(
        pairs,
        [
            ("h-run", "now", "both"),
            ("cb-only", "soon", "careerbrew"),
            ("h-idle", "done", "both"),
        ]
    );
    assert_eq!(model.counts, [1, 1, 0, 1]);
    assert_eq!(model.sessions[0].title, "Host alpha");
    assert_eq!(model.sessions[0].doing, "Building");
    assert_eq!(model.sessions[1].title, "gamma");
    assert_eq!(model.sessions[2].title, "Host beta");
    assert_eq!(model.sessions[0].ask, "Approve the synthetic plan?");
    assert_eq!(model.sessions[0].asks, 1);
    assert!(model.sessions[1..]
        .iter()
        .all(|row| row.ask.is_empty() && row.asks == 0));
    assert_eq!(
        (&*model.asks[0].id, &*model.asks[0].step),
        ("q1", "session:h-run")
    );
    assert_eq!(model.merged.len(), 1);
    assert_eq!(
        (&*model.merged[0].repo, model.merged[0].number),
        ("example/tool", 4)
    );
}

/// The last page of an earlier day: its `prs_merged`, or None.
fn before_merged(kept: &[Summary], day: &str) -> Option<Option<i64>> {
    for s in kept {
        if s.get("run").and_then(Json::as_str) != Some(RUN) {
            continue;
        }
        let at: String = s.at.chars().take(10).collect();
        if at.as_str() >= day {
            continue;
        }
        let Some(Json::Object(counts)) = s.get("counts") else {
            return None;
        };
        return match get(counts, "prs_merged") {
            None => Some(Some(0)),
            Some(Json::Number(t)) if number_ok(t) && !t.contains(['.', 'e', 'E']) => {
                Some(Some(t.parse().ok()?))
            }
            Some(_) => None,
        };
    }
    Some(None)
}

// ---------- `runs.day_sessions` ----------

pub(super) enum Cell {
    Text(String),
    Link(String, String),
}

pub(super) struct Table {
    pub(super) title: &'static str,
    pub(super) headers: &'static [&'static str],
    pub(super) rows: Vec<Vec<Cell>>,
    pub(super) foot: Vec<Cell>,
    pub(super) empty: &'static str,
}

struct Page {
    title: String,
    counts: Vec<(&'static str, i64)>,
    tables: Vec<Table>,
    verdict: String,
    headline: String,
}

fn t(text: impl Into<String>) -> Cell {
    Cell::Text(text.into())
}

fn last_part(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    trimmed.rsplit('/').next().unwrap_or("").to_owned()
}

fn emoji(attention: &str) -> &'static str {
    match attention {
        "now" => "\u{1f534}",
        "soon" => "\u{1f7e1}",
        "working" => "\u{1f7e2}",
        _ => "\u{26aa}",
    }
}

/// Python's `round` (ties to even) of `100 * (n - b) / b`.
fn change_pct(n: i64, b: i64) -> i64 {
    let value = 100.0 * (n - b) as f64 / b as f64;
    value.round_ties_even() as i64
}

fn day_sessions(model: &Model, day: &str, before: Option<i64>) -> Page {
    let c = model.counts;
    let merged = &model.merged;
    let mut counts: Vec<(&'static str, i64)> = vec![
        ("now", c[0] as i64),
        ("soon", c[1] as i64),
        ("working", c[2] as i64),
        ("done", c[3] as i64),
        ("sessions", model.sessions.len() as i64),
        ("open_asks", model.asks.len() as i64),
        ("prs_merged", merged.len() as i64),
    ];
    let mut change = String::new();
    if let Some(b) = before.filter(|b| *b != 0) {
        let pct = change_pct(merged.len() as i64, b);
        counts.push(("merged_change_pct", pct));
        change = format!(" ({}{pct}% vs {b})", if pct >= 0 { "+" } else { "" });
    }
    let mut tables = Vec::new();
    let asks: Vec<Vec<Cell>> = model
        .asks
        .iter()
        .map(|q| {
            let key = q.step.strip_prefix("session:");
            let who = model
                .sessions
                .iter()
                .rev()
                .find(|s| Some(s.id.as_str()) == key)
                .map_or(q.step.clone(), |s| s.title.clone());
            vec![
                t(q.text.clone()),
                t(who),
                t(format!(
                    "careerbrew day question close {} (after you answer)",
                    q.id
                )),
            ]
        })
        .collect();
    tables.push(Table {
        title: "Needed from you",
        headers: &["Ask", "From", "Where to act"],
        rows: asks,
        foot: Vec::new(),
        empty: "Nothing needs you now.",
    });
    let mut rows = Vec::new();
    let mut repos: Vec<String> = Vec::new();
    for s in &model.sessions {
        let pr = if s.pr.is_empty() {
            t("no PR")
        } else {
            Cell::Link(format!("#{}", last_part(&s.pr)), s.pr.clone())
        };
        let branch = if s.branch.is_empty() { "-" } else { &s.branch };
        let ci = if !s.ci.is_empty() && s.ci != "none" {
            format!("CI {}", s.ci)
        } else {
            String::new()
        };
        let repo = if s.cwd.is_empty() {
            "-".to_owned()
        } else {
            last_part(&s.cwd)
        };
        if repo != "-" && !repos.contains(&repo) {
            repos.push(repo.clone());
        }
        let waits: Vec<&str> = [s.waits.as_str(), s.deadline.as_str()]
            .into_iter()
            .filter(|x| !x.is_empty())
            .collect();
        let waits = if waits.is_empty() {
            "-".to_owned()
        } else {
            waits.join(" until ")
        };
        rows.push(vec![
            t(format!("{} {}", emoji(s.attention), s.title)),
            t(repo),
            t(format!("{branch} {ci}").trim().to_owned()),
            pr,
            t(if s.doing.is_empty() { "-" } else { &s.doing }),
            t(waits),
            t(if s.ask.is_empty() { "-" } else { &s.ask }),
        ]);
    }
    let foot = if rows.is_empty() {
        Vec::new()
    } else {
        vec![
            t(format!("{} session(s)", rows.len())),
            t(format!("{} repo(s)", repos.len())),
            t(""),
            t(format!(
                "{} PR(s)",
                model.sessions.iter().filter(|s| !s.pr.is_empty()).count()
            )),
            t(""),
            t(format!(
                "{} waiting",
                model
                    .sessions
                    .iter()
                    .filter(|s| !s.waits.is_empty())
                    .count()
            )),
            t(format!(
                "{} ask(s)",
                model.sessions.iter().map(|s| s.asks).sum::<usize>()
            )),
        ]
    };
    tables.push(Table {
        title: "Sessions",
        headers: &[
            "Session",
            "Repo",
            "Branch and CI",
            "PR",
            "Doing now",
            "Waits on (deadline)",
            "Open ask",
        ],
        rows,
        foot,
        empty: "No sessions today.",
    });
    let mut done: Vec<&Merged> = merged.iter().collect();
    done.sort_by_key(|m| (m.repo.to_lowercase(), m.number));
    let mut merged_repos: Vec<&str> = Vec::new();
    for m in merged {
        if !merged_repos.contains(&m.repo.as_str()) {
            merged_repos.push(&m.repo);
        }
    }
    let done_rows: Vec<Vec<Cell>> = done
        .iter()
        .map(|m| {
            vec![
                t(m.repo.clone()),
                Cell::Link(format!("#{}", m.number), m.url.clone()),
                t(m.kind.clone()),
            ]
        })
        .collect();
    let done_foot = if done_rows.is_empty() {
        Vec::new()
    } else {
        vec![
            t(format!("{} repo(s)", merged_repos.len())),
            t(format!("{} PR(s)", merged.len())),
            t(""),
        ]
    };
    tables.push(Table {
        title: "Done today",
        headers: &["Repo", "PR", "Kind"],
        rows: done_rows,
        foot: done_foot,
        empty: "No feat, fix or perf PR merged today.",
    });
    if !model.messages.is_empty() {
        tables.push(Table {
            title: "Session messages",
            headers: &["From", "To", "Sent", "Read"],
            rows: model
                .messages
                .iter()
                .map(|[from, to, sent, read]| {
                    let read = if read.is_empty() { "Unread" } else { read };
                    vec![
                        t(from.clone()),
                        t(to.clone()),
                        t(sent.clone()),
                        t(read.to_owned()),
                    ]
                })
                .collect(),
            foot: Vec::new(),
            empty: "",
        });
    }
    tables.push(Table {
        title: "Decisions",
        headers: &["Decision"],
        rows: model.decisions.iter().map(|d| vec![t(d.clone())]).collect(),
        foot: Vec::new(),
        empty: "No decisions recorded today.",
    });
    let verdict = if c[0] > 0 {
        format!("{} session(s) need you now", c[0])
    } else {
        String::new()
    };
    let headline = format!(
        "sessions {day}: {} now, {} soon, {} working, {} done; {} open ask(s); {} PR(s) merged{change}",
        c[0],
        c[1],
        c[2],
        c[3],
        model.asks.len(),
        merged.len()
    );
    Page {
        title: format!("Sessions for {day}"),
        counts,
        tables,
        verdict,
        headline,
    }
}

// ---------- `report.py` ----------

/// `report.CSS`.
pub(super) const CSS: &str = "\n:root{color-scheme:light;--bg:#fcfcfb;--text:#0b0b0b;--muted:#52514e;--line:#e4e3df;--code-bg:#f2f1ee;\n--good:#0a7a0a;--bad:#c62f2e;--accent:#2a78d6;--tangerine:#a84a00;--good-bg:#e9f5e9;--bad-bg:#fbeaea}\n@media (prefers-color-scheme: dark){:root:not([data-theme=\"light\"]){color-scheme:dark;--bg:#1a1a19;--text:#f0efec;\n--muted:#c3c2b7;--line:#3a3936;--code-bg:#2c2b29;--good:#5cc05c;--bad:#ee7b7a;--accent:#5a9fec;--tangerine:#ffa45c;--good-bg:#1f2e1f;--bad-bg:#3a2424}}\n:root[data-theme=\"dark\"]{color-scheme:dark;--bg:#1a1a19;--text:#f0efec;--muted:#c3c2b7;--line:#3a3936;--code-bg:#2c2b29;\n--good:#5cc05c;--bad:#ee7b7a;--accent:#5a9fec;--tangerine:#ffa45c;--good-bg:#1f2e1f;--bad-bg:#3a2424}\n*{box-sizing:border-box}\nbody{margin:0;background:var(--bg);color:var(--text);font:15px/1.5 -apple-system,system-ui,\"Segoe UI\",sans-serif}\nmain{max-width:860px;margin:0 auto;padding:24px 16px 48px}\nh1{font-size:22px;margin:0 0 4px}h2{font-size:17px;margin:28px 0 8px}\n.muted{color:var(--muted)}.small{font-size:13px}\n.status{display:inline-block;font-weight:600;padding:2px 10px;border-radius:999px;margin:8px 0}\n.status-ok{background:var(--good-bg);color:var(--good)}.status-blocked{background:var(--bad-bg);color:var(--bad)}\n.kpis{display:flex;flex-wrap:wrap;gap:8px 24px;margin:12px 0 4px;padding:0;list-style:none}\n.kpis b{display:block;font-size:22px;line-height:1.2}\n.items{padding-left:22px;margin:0}\n.items>li{margin:0 0 12px;padding-left:4px;overflow-wrap:anywhere;font-weight:600}\n.items>li>div{font-weight:400}\n.commands .items>li{font-weight:400}\n.count{font-size:13px;color:var(--muted);font-weight:400}\ncode,pre{font:13px/1.45 ui-monospace,SFMono-Regular,Menlo,monospace;background:var(--code-bg);border-radius:6px}\ncode{padding:1px 6px;overflow-wrap:anywhere;word-break:break-word}\npre{padding:10px 12px;white-space:pre-wrap;overflow-wrap:anywhere;margin:6px 0 0}\n.fix{margin-top:2px}.fix b,a{color:var(--accent)}\n.blockers .items>li{color:var(--bad)}.blockers .items>li>div{color:var(--text)}\n.empty{color:var(--muted);margin:0}\ndetails{margin:6px 0;border-top:1px solid var(--line);padding-top:6px}summary{cursor:pointer}\n.tbl{overflow-x:auto;margin:0}table{border-collapse:collapse;width:100%;font-size:14px}\nth,td{text-align:left;vertical-align:top;padding:6px 8px;border-bottom:1px solid var(--line);overflow-wrap:anywhere}\nth{color:var(--tangerine);border-bottom:2px solid var(--tangerine);font-weight:600}tfoot td{font-weight:600}\nfooter{margin-top:32px;padding-top:12px;border-top:1px solid var(--line);color:var(--muted);font-size:13px}\n";

const COMMAND: &str = "careerbrew day sessions-page";

fn summary_line(page: &Page) -> String {
    format!(
        "{RUN}: ok: {}; 0 done, 0 blocker(s), 0 next action(s)",
        page.headline
    )
}

/// `html.escape(str(x))`.
pub(super) fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(c),
        }
    }
    out
}

/// `report._words`: today's ISO day as "Mon Nov 30". Only the run's own
/// day appears in these titles.
fn words(text: &str, day: &str) -> String {
    let d = careerbrew_workday::today();
    text.replace(day, &format!("{} {}", d.format("%a %b"), d.format("%-d")))
}

/// `report._when` of the run's own time: "Mon Nov 30, 09:00".
pub(super) fn when() -> String {
    let t = careerbrew_workday::now();
    format!(
        "{} {}, {}",
        t.format("%a %b"),
        t.format("%-d"),
        t.format("%H:%M")
    )
}

pub(super) fn slug(title: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in title.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c);
        } else {
            dash = true;
        }
    }
    if out.is_empty() {
        "t-table".into()
    } else {
        format!("t-{out}")
    }
}

fn cell(c: &Cell) -> String {
    match c {
        Cell::Link(text, href) if href.starts_with("https://") || href.starts_with("http://") => {
            format!(
                "<td><a href=\"{}\" target=\"_blank\" rel=\"noopener\">{}</a></td>",
                esc(href),
                esc(text)
            )
        }
        Cell::Link(text, _) | Cell::Text(text) => format!("<td>{}</td>", esc(text)),
    }
}

#[test]
fn an_unsafe_table_url_leaves_only_the_separate_label() {
    let table = Table {
        title: "T",
        headers: &["a"],
        rows: vec![vec![Cell::Link(
            "click".into(),
            "javascript:alert(1)".into(),
        )]],
        foot: Vec::new(),
        empty: "",
    };
    let page = self::table(&table);
    assert!(page.contains("<td>click</td>"), "{page}");
    assert!(!page.contains("javascript:"), "{page}");
}

pub(super) fn table(tb: &Table) -> String {
    let id = slug(tb.title);
    let body = if tb.rows.is_empty() {
        format!("<p class=\"empty\">{}</p>", esc(tb.empty))
    } else {
        let head: String = tb
            .headers
            .iter()
            .map(|h| format!("<th scope=\"col\">{}</th>", esc(h)))
            .collect();
        let rows: String = tb
            .rows
            .iter()
            .map(|r| format!("<tr>{}</tr>", r.iter().map(cell).collect::<String>()))
            .collect();
        let foot = if tb.foot.is_empty() {
            String::new()
        } else {
            format!(
                "<tfoot><tr>{}</tr></tfoot>",
                tb.foot.iter().map(cell).collect::<String>()
            )
        };
        format!("<div class=\"tbl\"><table><thead><tr>{head}</tr></thead><tbody>{rows}</tbody>{foot}</table></div>")
    };
    format!(
        "<section aria-labelledby=\"{id}\"><h2 id=\"{id}\">{} <span class=\"count\">({})</span></h2>{body}</section>",
        esc(tb.title),
        tb.rows.len()
    )
}

fn render(page: &Page, id: &str) -> String {
    let day = page.title.trim_start_matches("Sessions for ");
    let verdict = if page.verdict.is_empty() {
        "OK: nothing blocks"
    } else {
        &page.verdict
    };
    let kpis: String = page
        .counts
        .iter()
        .map(|(k, v)| format!("<li><b>{v}</b>{}</li>", esc(&k.replace('_', " "))))
        .collect();
    let jump: Vec<String> = page
        .tables
        .iter()
        .map(|tb| {
            format!(
                "<a href=\"#{}\">{} ({})</a>",
                esc(&slug(tb.title)),
                esc(tb.title),
                tb.rows.len()
            )
        })
        .collect();
    let title = esc(&words(&page.title, day));
    let mut html = String::new();
    html.push_str("<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
    html.push_str(&format!(
        "<title>{title}</title><style>{CSS}</style></head><body><main>"
    ));
    html.push_str(&format!(
        "<h1>{title}</h1><p class=\"muted small\">{} · run <code>{}</code></p>",
        esc(&when()),
        esc(id)
    ));
    html.push_str(&format!(
        "<p class=\"status status-ok\" role=\"status\"><strong>Verdict:</strong> {}</p>",
        esc(verdict)
    ));
    html.push_str(&format!(
        "<p class=\"headline\">{}</p>",
        esc(&words(&page.headline, day))
    ));
    html.push_str(&format!("<p class=\"small jump\">{}</p>", jump.join(" · ")));
    html.push_str(&format!("<ul class=\"kpis\">{kpis}</ul>"));
    for tb in &page.tables {
        html.push_str(&table(tb));
    }
    html.push_str(&format!(
        "<section class=\"commands\" aria-labelledby=\"h-commands\"><h2 id=\"h-commands\">Commands run</h2><ul class=\"items\"><li><code>{}</code></li></ul></section>",
        esc(COMMAND)
    ));
    html.push_str(&format!(
        "<footer><p>Holds your own data. It stays on this machine: open it with <code>careerbrew open --report latest</code>; do not publish it.</p><p>Agents: <code>careerbrew report latest --json</code> gives the counts, ids, statuses, and commands, with no page text. careerbrew {}.</p></footer>",
        esc(crate::events::version())
    ));
    html.push_str("</main></body></html>");
    html
}

fn s(text: &str) -> Json {
    Json::Str(text.to_owned())
}

/// `json.dumps({**summary(r, page), "seq": seq}, indent=1, sort_keys=True)`.
fn summary_json(page: &Page, at: &str, id: &str, path: &str, seq: i64, terms: &[String]) -> String {
    let mut counts: Vec<(String, Json)> = page
        .counts
        .iter()
        .map(|(k, v)| ((*k).to_owned(), Json::Number(v.to_string())))
        .collect();
    counts.sort_by(|a, b| a.0.cmp(&b.0));
    let pairs = vec![
        ("at".to_owned(), s(at)),
        ("blockers".to_owned(), Json::Array(Vec::new())),
        (
            "commands".to_owned(),
            Json::Array(vec![s(&clean(COMMAND, terms))]),
        ),
        ("counts".to_owned(), Json::Object(counts)),
        ("done".to_owned(), Json::Array(Vec::new())),
        ("headline".to_owned(), s(&clean(&page.headline, terms))),
        ("id".to_owned(), s(id)),
        ("next".to_owned(), Json::Array(Vec::new())),
        ("page".to_owned(), s(path)),
        ("personal".to_owned(), Json::Bool(true)),
        ("run".to_owned(), s(RUN)),
        ("seq".to_owned(), Json::Number(seq.to_string())),
        ("status".to_owned(), s("ok")),
        ("title".to_owned(), s(&clean(&page.title, terms))),
    ];
    crate::render::py_dumps(&Json::Object(pairs))
}

/// `report._clean`: collapse whitespace, redact, then keep 300 characters.
pub(super) fn clean(text: &str, terms: &[String]) -> String {
    let words = text
        .split(careerbrew_setup::redaction::py_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    careerbrew_policy::outputs::redact(&words, terms)
        .chars()
        .take(300)
        .collect()
}

/// `report._new_id`.
pub(super) fn new_id(
    run: &str,
    kept: &[Summary],
    folder: &Path,
    at: &str,
    seq: i64,
) -> Option<String> {
    let digits: String = at.chars().take(19).filter(char::is_ascii_digit).collect();
    if digits.len() != 14 {
        return None;
    }
    let base = format!("{run}-{}-{}", &digits[..8], &digits[8..14]);
    let prefix = format!("{base}-");
    let same = kept.iter().any(|s| {
        s.get("id")
            .and_then(Json::as_str)
            .is_some_and(|id| id == base || id.starts_with(&prefix))
    });
    Some(if same || folder.join(format!("{base}.html")).exists() {
        format!("{base}-{seq}")
    } else {
        base
    })
}

/// The `report.write` event row, keys sorted as `json.dumps` sorts them.
fn emit_write(ctx: &Ctx) {
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let mut line = String::from(
        "{\"blockers\": 0, \"command\": \"day-sessions\", \"done\": 0, \"event\": \"report.write\", \"next\": 0, \"status\": \"ok\", \"ts\": ",
    );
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
