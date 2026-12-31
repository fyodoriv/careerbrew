//! Native tutor views and acts (rust-29e, #452): the Practice, Library,
//! Goals and Teacher reads, and the explanation flag, answered here instead
//! of by the Python handler.
//!
//! Served now:
//! - `GET /api/mistakes`: `mistakes.summary()`.
//! - `GET /api/goals`: `goals.load()` with its focus, days left and kinds,
//!   for every goal; a `grow` goal and a company loop come from the teacher.
//! - `POST /api/goals`: see `goals_act`.
//! - `GET /api/exercises`: the exercise catalog with `exercises.status()`.
//! - `GET /api/library` and `GET /api/library/<id>`: the public deck's and
//!   the private explanations' pages, then the imported Notion pages.
//! - `GET /api/cards`: `cards.queue(limit=30)` and `cards.stats()`.
//! - `GET /api/teach/improvements`: `teacher.improvements()`.
//! - `POST /api/explanations/<id>/flag`: `public.flag`.
//! - `POST /api/cards/<id>/review`: `cards.review`, through the same FSRS code
//!   as the native CLI. py-fsrs draws a random fuzz for a Review interval, and
//!   so does this: those due times differ between any two runs.
//!
//! Each one answers exactly like its Python view, or returns None, and the
//! front forwards the request to the Python handler. None comes for any
//! shape Python would read another way or crash on: a map with a key twice
//! or a key that is not text, a field of an unexpected type, a date value,
//! a timestamp that is not `YYYY-MM-DDTHH:MM:SS[.ffffff]+HH:MM`, a hidden
//! or non-file `*.yaml` entry, an unreadable file, or a pinned clock it
//! cannot read. A refusal always comes before any write.
//!
//! Left in Python, with the reason:
//! - `GET /api/teach`: `teacher.next_step()` starts the step timer and
//!   reads the interview loop and the exercise runner's catalog state.
//! - `GET /api/drill`: `engine.next_item` reads FSRS mastery of every item.

use crate::acts::{bad_request, plain_repr, py_int, refusal, text_field};
use crate::json::{self, J};
use crate::views::Answer;
use careerbrew_vault::atomic::StoreError;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use chrono::{DateTime, FixedOffset, NaiveDate, Utc};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

type Pairs = Vec<(Canon, Canon)>;
/// A response object's fields, in order.
type Fields = Vec<(String, J)>;

/// `goals.KINDS`.
const KINDS: &[&str] = &[
    "interview",
    "learn",
    "job-search",
    "promotion",
    "custom",
    "grow",
];
/// `goals.CODING_STEPS` is only read for an interview loop, which forwards.
const DEFAULT_NEW_PER_DAY: i64 = 20;
const QUEUE_LIMIT: usize = 30;

/// `teacher.AUTO`.
const AUTO: &[(&str, &str)] = &[
    (
        "repeat-mistake",
        "applied: exercises now open with a 'watch out' tip for the mistake kinds you make most",
    ),
    (
        "stuck-exercise",
        "applied: a worked example after two failures, the reference solution after three, and the exercise comes back later",
    ),
    (
        "low-confirm",
        "applied: the lesson comes back with a worked example",
    ),
    (
        "card-leech",
        "applied: the card is suspended so it stops costing time",
    ),
];

/// `exercises.PATTERNS`.
const PATTERNS: &[&str] = &[
    "arrays and hashing",
    "two pointers",
    "sliding window",
    "stack",
    "binary search",
    "linked list",
    "trees",
    "tries",
    "heap",
    "backtracking",
    "graphs",
    "advanced graphs",
    "1-d dynamic programming",
    "2-d dynamic programming",
    "greedy",
    "intervals",
    "math and geometry",
    "bit manipulation",
];

/// `exercises.AI_TOPIC` and `exercises.AI_PATTERNS`.
const AI_TOPIC: &str = "ai engineering";
const AI_PATTERNS: &[&str] = &[
    "python for ai work",
    "calling a model",
    "prompts and context",
    "search and retrieval",
    "evals",
    "agents and tools",
    "safety",
    "cost speed and logs",
    "how models work",
];

/// A served GET view, or None to forward. `dist` is the `--dist` folder,
/// `REPO_ROOT/web/dist` when Python starts the front.
pub fn read(ctx: &Context, dist: &Path, path: &str) -> Option<Answer> {
    std::panic::catch_unwind(AssertUnwindSafe(|| serve_get(ctx, dist, path)))
        .ok()
        .flatten()
}

/// A served POST act (after the front's length and JSON checks), or None.
pub fn act(ctx: &Context, dist: &Path, path: &str, body: &Value) -> Option<Answer> {
    act_with_practice(ctx, dist, path, body, None, false)
}

pub(crate) fn act_with_practice(
    ctx: &Context,
    dist: &Path,
    path: &str,
    body: &Value,
    practice: Option<crate::teach_view::PracticeRunnerFactory>,
    owner_grade: bool,
) -> Option<Answer> {
    std::panic::catch_unwind(AssertUnwindSafe(|| {
        serve_post(ctx, dist, path, body, practice, owner_grade)
    }))
    .ok()
    .flatten()
}

fn serve_get(ctx: &Context, dist: &Path, path: &str) -> Option<Answer> {
    if let Some(id) = path.strip_prefix("/api/library/") {
        return library(ctx, dist, Some(&unquote(id)?));
    }
    match path {
        "/api/mistakes" => mistakes_view(ctx).map(Ok),
        "/api/goals" => goals_view(ctx, dist).map(Ok),
        "/api/growth" => growth_view(ctx, dist).map(Ok),
        "/api/exercises" => exercises_view(ctx, dist).map(Ok),
        "/api/library" => library(ctx, dist, None),
        "/api/cards" => cards_view(ctx, dist).map(Ok),
        "/api/study" => study_view(ctx, dist).map(Ok),
        "/api/teach" => crate::teach_view::read(ctx, repo(dist)?, public_dir(dist)?),
        "/api/teach/improvements" => improvements_view(ctx, dist).map(Ok),
        _ => None,
    }
}

fn serve_post(
    ctx: &Context,
    dist: &Path,
    path: &str,
    body: &Value,
    practice: Option<crate::teach_view::PracticeRunnerFactory>,
    owner_grade: bool,
) -> Option<Answer> {
    let body = body.as_object()?;
    if path == "/api/goals" {
        return crate::goals_act::post(ctx, repo(dist)?, body);
    }
    if path == "/api/teach/complete" {
        let body = Value::Object(body.clone());
        return crate::teach_view::complete_with_practice(
            ctx,
            repo(dist)?,
            public_dir(dist)?,
            &body,
            practice,
            owner_grade,
        );
    }
    match path.split('/').collect::<Vec<_>>().as_slice() {
        ["", "api", "explanations", id, "flag"] => flag(ctx, dist, &unquote(id)?, body),
        ["", "api", "cards", id, "review"] => match unquote(id) {
            Some(id) => card_review(ctx, dist, &id, body),
            // Without the id we cannot check the schedule before forwarding.
            None if body.get("queue_only") == Some(&Value::Bool(true)) => Some(bad_request(
                "cannot decode the card ID. Refresh Practice before grading again.",
            )),
            None => None,
        },
        _ => None,
    }
}

// ---------- value helpers ----------

fn s(text: &str) -> Canon {
    Canon::Str(text.to_owned())
}

/// A map whose keys are all text and none twice: the only maps read here.
pub(crate) fn plain(value: &Canon) -> bool {
    let Canon::Map(pairs) = value else {
        return false;
    };
    let mut seen = HashSet::new();
    pairs
        .iter()
        .all(|(k, _)| matches!(k, Canon::Str(k) if seen.insert(k.as_str())))
}

fn field<'a>(value: &'a Canon, key: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = value else {
        return None;
    };
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

fn text<'a>(value: &'a Canon, key: &str) -> Option<&'a str> {
    match field(value, key)? {
        Canon::Str(t) => Some(t),
        _ => None,
    }
}

/// `d[key] = value`: in place when the key is there, else at the end.
fn put(pairs: &mut Pairs, key: &str, value: Canon) {
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
    {
        Some(slot) => slot.1 = value,
        None => pairs.push((s(key), value)),
    }
}

fn pairs_of(value: &Canon) -> Option<Pairs> {
    match value {
        Canon::Map(pairs) if plain(value) => Some(pairs.clone()),
        _ => None,
    }
}

pub(crate) fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(b) => *b,
        Canon::Int(n) => n.to_string() != "0",
        Canon::Float(f) => *f != 0.0,
        Canon::Str(t) => !t.is_empty(),
        Canon::Date(_) | Canon::DateTime(_) => true,
        Canon::List(items) => !items.is_empty(),
        Canon::Map(pairs) => !pairs.is_empty(),
    }
}

fn is_true(value: Option<&Canon>) -> bool {
    value.is_some_and(truthy)
}

fn int(value: &Canon) -> Option<i64> {
    match value {
        Canon::Int(n) => n.to_string().parse().ok(),
        _ => None,
    }
}

/// An int or a finite float as f64 (never a bool).
fn number(value: &Canon) -> Option<f64> {
    match value {
        Canon::Int(n) => n.to_string().parse().ok(),
        Canon::Float(f) if f.is_finite() => Some(*f),
        _ => None,
    }
}

/// A list of text, or None.
fn texts(value: &Canon) -> Option<Vec<String>> {
    match value {
        Canon::List(items) => items
            .iter()
            .map(|item| match item {
                Canon::Str(t) => Some(t.clone()),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// `value.get(key, [])` as a list of text: absent is empty.
fn texts_or_absent(value: &Canon, key: &str) -> Option<Vec<String>> {
    match field(value, key) {
        None => Some(Vec::new()),
        Some(list) => texts(list),
    }
}

fn float_j(value: f64) -> Option<J> {
    if !value.is_finite() {
        return Some(J::Null);
    }
    Some(J::Num(
        careerbrew_vault::json_yaml::json_compact_python(&Canon::Float(value)).ok()?,
    ))
}

/// A stored value as response JSON in its stored key order; a non-finite
/// float is `null` (`server._finite`). A date or a map that is not plain
/// returns None.
pub(crate) fn cj(value: &Canon) -> Option<J> {
    Some(match value {
        Canon::Null => J::Null,
        Canon::Bool(b) => J::Bool(*b),
        Canon::Int(n) => J::Num(n.to_string()),
        Canon::Float(f) => float_j(*f)?,
        Canon::Str(t) => J::Str(t.clone()),
        Canon::List(items) => J::List(items.iter().map(cj).collect::<Option<_>>()?),
        Canon::Map(pairs) if plain(value) => J::Obj(
            pairs
                .iter()
                .map(|(k, v)| match k {
                    Canon::Str(k) => Some((k.clone(), cj(v)?)),
                    _ => None,
                })
                .collect::<Option<_>>()?,
        ),
        _ => return None,
    })
}

fn int_j(n: usize) -> J {
    J::Int(n as i64)
}

fn strs_j(items: &[String]) -> J {
    J::List(items.iter().map(|t| json::s(t.clone())).collect())
}

/// Characters Python's `str.split` treats as space and Rust does not.
fn odd_space(text: &str) -> bool {
    text.chars().any(|c| ('\u{1c}'..='\u{1f}').contains(&c))
}

/// `urllib.parse.unquote` for an ASCII path part whose escapes decode to
/// UTF-8; None for anything else (Python would put U+FFFD in it).
fn unquote(part: &str) -> Option<String> {
    if !part.is_ascii() {
        return None;
    }
    let bytes = part.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| char::from(b).to_digit(16);
        if bytes[i] == b'%' {
            if let (Some(hi), Some(lo)) = (
                bytes.get(i + 1).copied().and_then(hex),
                bytes.get(i + 2).copied().and_then(hex),
            ) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

// ---------- paths, files and clocks ----------

/// `paths.sub(...)`: the file's folder exists before Python opens it.
pub(crate) fn sub(root: &Path, rel: &str) -> Option<PathBuf> {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent()?).ok()?;
    Some(path)
}

/// The checkout whose `knowledge/` Python reads (`paths.REPO_ROOT`): the
/// one the console script names, the one `--dist` sits in, else the
/// checkout this binary was built from.
pub(crate) fn repo(dist: &Path) -> Option<PathBuf> {
    if let Ok(named) = std::env::var("CAREERBREW_NATIVE_REPO") {
        return named.starts_with('/').then(|| PathBuf::from(named));
    }
    if dist.ends_with("web/dist") {
        if let Some(root) = dist.parent().and_then(Path::parent) {
            if root.join("knowledge").is_dir() {
                return Some(root.to_path_buf());
            }
        }
    }
    let built = careerbrew_vault::checkout::root().canonicalize().ok()?;
    built.join("knowledge").is_dir().then_some(built)
}

/// `public.cards_dir()`: `CAREERBREW_PUBLIC_CARDS` when set and not empty.
pub(crate) fn public_dir(dist: &Path) -> Option<PathBuf> {
    match std::env::var("CAREERBREW_PUBLIC_CARDS") {
        Ok(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        Ok(_) | Err(std::env::VarError::NotPresent) => Some(repo(dist)?.join("knowledge/cards")),
        Err(_) => None,
    }
}

/// `exercises.exercises_dir()`: `CAREERBREW_EXERCISES` when set and not empty.
pub(crate) fn exercises_dir(dist: &Path) -> Option<PathBuf> {
    match std::env::var("CAREERBREW_EXERCISES") {
        Ok(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        Ok(_) | Err(std::env::VarError::NotPresent) => {
            Some(repo(dist)?.join("knowledge/exercises"))
        }
        Err(_) => None,
    }
}

/// `sorted(folder.glob("*.yaml")) if folder.is_dir() else []`, or None for
/// an entry Python could list another way (a hidden name, a non-file, a
/// name that is not UTF-8).
fn yaml_files(folder: &Path, skip_dead_links: bool) -> Option<Vec<PathBuf>> {
    if !folder.is_dir() {
        return Some(Vec::new());
    }
    let mut names = Vec::new();
    for entry in std::fs::read_dir(folder).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        if !name.ends_with(".yaml") {
            continue;
        }
        // A link to nothing, as an editor's lock: Python reads no card from it.
        let dead = std::fs::metadata(entry.path())
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
        if skip_dead_links && dead {
            continue;
        }
        if name.starts_with('.') || !entry.path().is_file() {
            return None;
        }
        names.push(name);
    }
    names.sort();
    Some(names.into_iter().map(|name| folder.join(name)).collect())
}

/// Parsed repository YAML files (the public deck, the exercise catalog),
/// by path with the file's size and modification time. Lifecycle: process
/// scope, like Python's `exercises._PARSED` and `public._load` caches; an
/// edited file has a new size or time and is parsed again.
type Parsed = HashMap<PathBuf, (u64, u128, Canon)>;
static PARSED: OnceLock<Mutex<Parsed>> = OnceLock::new();

/// A repository file Python reads with a plain YAML load (no vault).
fn repo_yaml(path: &Path) -> Option<Canon> {
    let meta = std::fs::metadata(path).ok()?;
    let stamp = meta
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let cache = PARSED.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some((len, at, value)) = cache.lock().ok()?.get(path) {
        if *len == meta.len() && *at == stamp {
            return Some(value.clone());
        }
    }
    let raw = std::fs::read(path).ok()?;
    if raw.starts_with(careerbrew_vault::MAGIC) {
        return None;
    }
    let value = careerbrew_vault::json_yaml::yaml_read(&String::from_utf8(raw).ok()?).ok()?;
    cache
        .lock()
        .ok()?
        .insert(path.to_path_buf(), (meta.len(), stamp, value.clone()));
    Some(value)
}

fn falsy_doc(value: &Canon) -> bool {
    !truthy(value)
}

/// `(data or {}).get(key, [])` for a document that must be a map: the
/// list of plain maps under `key`, or None when Python would crash on it
/// (or read a map this module does not).
fn rows_of(data: &Canon, key: &str) -> Option<Vec<Canon>> {
    if falsy_doc(data) {
        return Some(Vec::new());
    }
    if !plain(data) {
        return None;
    }
    match field(data, key) {
        None => Some(Vec::new()),
        Some(Canon::List(items)) if items.iter().all(plain) => Some(items.clone()),
        _ => None,
    }
}

fn read_yaml(ctx: &Context, path: &Path) -> Option<Canon> {
    ctx.store().read_yaml(path, Canon::Null, false).ok()
}

fn read_json(ctx: &Context, path: &Path) -> Option<Canon> {
    ctx.store().read_json(path, Canon::Null, false).ok()
}

/// `store.read_jsonl(path)`: rows that must be plain maps.
fn read_rows(ctx: &Context, path: &Path) -> Option<Vec<Canon>> {
    let rows = ctx.store().read_jsonl(path, false).ok()?;
    rows.iter().all(plain).then_some(rows)
}

/// `calendar.now()`: a pinned clock keeps its own offset; a naive pin and
/// the wall clock take the settings zone.
fn now_local(root: &Path) -> Option<DateTime<FixedOffset>> {
    let zone = careerbrew_memory::memory_sync::local_zone(root);
    match careerbrew_vault::clock::text() {
        Some(value) => careerbrew_tutor::pinned(&value, zone),
        None => Some(Utc::now().with_timezone(&zone).fixed_offset()),
    }
}

/// `calendar.now_utc()` in microseconds since the epoch.
fn now_micros(root: &Path) -> Option<i64> {
    let at = now_local(root)?;
    Some(at.timestamp() * 1_000_000 + i64::from(at.timestamp_subsec_micros()))
}

/// Python's `datetime.isoformat()` of a UTC instant in microseconds.
fn utc_iso(micros: i64) -> Option<String> {
    let at = DateTime::<Utc>::from_timestamp_micros(micros)?;
    let mut out = at.format("%Y-%m-%dT%H:%M:%S").to_string();
    if micros.rem_euclid(1_000_000) != 0 {
        out.push_str(&format!(".{:06}", micros.rem_euclid(1_000_000)));
    }
    out.push_str("+00:00");
    Some(out)
}

/// `YYYY-MM-DDTHH:MM:SS[.ffffff]+HH:MM`: the stamp `datetime.fromisoformat`
/// and RFC 3339 read the same way.
fn iso_stamp(text: &str) -> bool {
    let b = text.as_bytes();
    let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
    let head = b.len() >= 25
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
        && digits(17..19);
    if !head {
        return false;
    }
    let tail = match b.len() {
        25 => 19,
        32 if b[19] == b'.' && digits(20..26) => 26,
        _ => return false,
    };
    matches!(b[tail], b'+' | b'-')
        && digits(tail + 1..tail + 3)
        && b[tail + 3] == b':'
        && digits(tail + 4..tail + 6)
        && careerbrew_vault::clock::aware_at(text).is_some()
}

fn micros_of(stamp: &str) -> Option<i64> {
    let at = careerbrew_vault::clock::aware_at(stamp)?;
    Some(at.timestamp() * 1_000_000 + i64::from(at.timestamp_subsec_micros()))
}

/// `cards._day`: the machine's local calendar day of a stamp.
fn local_day(stamp: &str) -> Option<NaiveDate> {
    if !iso_stamp(stamp) {
        return None;
    }
    let zone = careerbrew_memory::memory_sync::astimezone_zone();
    Some(
        careerbrew_vault::clock::aware_at(stamp)?
            .with_timezone(&zone)
            .date_naive(),
    )
}

/// `round(x, 3)` as a float.
fn round3(value: f64) -> f64 {
    careerbrew_reports::py_round(value, 3)
}

/// Python's `str(KeyError(m)).strip("'\"")` when `repr` quotes `m` with no
/// escapes, so the stripped text is `m` itself; None otherwise.
fn key_error(message: String) -> Option<Answer> {
    message
        .chars()
        .all(|c| (' '..='~').contains(&c) && c != '\'' && c != '"' && c != '\\')
        .then_some(Err((404, message)))
}

// ---------- /api/mistakes ----------

/// `mistakes.load()`: rows with a text `pattern` and `kind` and a `repeat`.
fn mistakes(ctx: &Context) -> Option<Vec<Canon>> {
    let rows = read_rows(ctx, &sub(&ctx.root, "tutor/mistakes.jsonl")?)?;
    for row in &rows {
        text(row, "pattern")?;
        text(row, "kind")?;
        field(row, "repeat")?;
    }
    Some(rows)
}

fn mistake_key(row: &Canon) -> Option<String> {
    Some(format!("{}: {}", text(row, "pattern")?, text(row, "kind")?))
}

fn mistakes_view(ctx: &Context) -> Option<J> {
    let ms = mistakes(ctx)?;
    let mut by: Vec<(String, usize)> = Vec::new();
    for m in &ms {
        let key = mistake_key(m)?;
        match by.iter_mut().find(|(k, _)| *k == key) {
            Some(row) => row.1 += 1,
            None => by.push((key, 1)),
        }
    }
    by.sort_by_key(|row| std::cmp::Reverse(row.1));
    let repeats = ms.iter().filter(|m| is_true(field(m, "repeat"))).count();
    let rate = if ms.is_empty() {
        J::Null
    } else {
        float_j(round3(repeats as f64 / ms.len() as f64))?
    };
    let recent = ms
        .iter()
        .rev()
        .take(10)
        .map(cj)
        .collect::<Option<Vec<_>>>()?;
    Some(json::obj(vec![
        ("total", int_j(ms.len())),
        ("repeat_rate", rate),
        (
            "top",
            J::List(
                by.iter()
                    .take(8)
                    .map(|(k, n)| J::List(vec![json::s(k.clone()), int_j(*n)]))
                    .collect(),
            ),
        ),
        ("recent", J::List(recent)),
    ]))
}

// ---------- /api/goals ----------

/// `goals._current`: the nearest dated goal still ahead, else the first
/// undated one. Every goal must be a plain map with a text (or no) date.
fn current_goal(queue: &[Canon], today: &str) -> Option<Option<Canon>> {
    for goal in queue {
        if !plain(goal) {
            return None;
        }
        match field(goal, "date") {
            Some(Canon::Str(_)) => {}
            Some(value) if !truthy(value) => {}
            None => {}
            Some(_) => return None,
        }
    }
    let mut ahead = queue
        .iter()
        .filter_map(|g| match field(g, "date") {
            Some(Canon::Str(d)) if !d.is_empty() && d.as_str() >= today => Some((d.clone(), g)),
            _ => None,
        })
        .collect::<Vec<_>>();
    ahead.sort_by(|a, b| Ord::cmp(&a.0, &b.0));
    if let Some((_, goal)) = ahead.first() {
        return Some(Some((*goal).clone()));
    }
    Some(queue.iter().find(|g| !is_true(field(g, "date"))).cloned())
}

/// Whether `text` has the shape `dddd-dd-dd`.
fn dashed(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(at, byte)| match at {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

/// `goals.days_left(goal)`.
fn days_left(goal: Option<&Canon>, today: NaiveDate) -> Option<J> {
    let Some(goal) = goal.filter(|g| truthy(g)) else {
        return Some(J::Null);
    };
    match field(goal, "date") {
        Some(Canon::Str(d)) if !d.is_empty() => {
            let Some(date) = NaiveDate::parse_from_str(d, "%Y-%m-%d")
                .ok()
                .filter(|date| date.format("%Y-%m-%d").to_string() == *d)
            else {
                // Python also reads other forms (`20271231`, `2027-W50-1`),
                // so only a `YYYY-MM-DD` text that is no date names the cause.
                return dashed(d)
                    .then(|| crate::blame::blame("saved goal has an invalid date"))
                    .flatten();
            };
            Some(J::Int((date - today).num_days().max(0)))
        }
        _ => Some(J::Null),
    }
}

fn pats_j(items: &[&str]) -> J {
    J::List(items.iter().map(|t| json::s(*t)).collect())
}

/// `goals.focus(goal)` for the Goals page. A `grow` goal and an interview
/// goal with a company come from the teacher, which reads the interview loop.
fn page_focus(ctx: &Context, repo: PathBuf, goal: Option<&Canon>) -> Option<J> {
    let Some(goal) = goal.filter(|g| truthy(g)) else {
        return focus(None);
    };
    let company = field(goal, "company").filter(|c| is_true(Some(c)));
    let kind = field(goal, "kind");
    let grow = matches!(kind, Some(Canon::Str(k)) if k == "grow");
    let loops = matches!(kind, Some(Canon::Str(k)) if k == "interview") && company.is_some();
    if !grow && !loops {
        return focus(Some(goal));
    }
    // Python fails on topics that are not text.
    if let Some(topics) = field(goal, "topics").filter(|value| truthy(value)) {
        texts(topics)?;
    }
    let mut found = crate::teach_view::goal_focus(ctx, repo.clone(), goal)?;
    if let Some(Canon::Str(name)) = company.filter(|_| loops) {
        let base = repo.join("knowledge");
        let (_, known, _) = careerbrew_teacher::interview::loop_for(ctx, &base, name.trim(), 3)?;
        if !known {
            found["why"] = serde_json::json!(format!(
                "shared default loop for {name}. Ask the careerbrew-company-research skill to research this company."
            ));
        }
    }
    let mut fields = Vec::new();
    for key in ["patterns", "card_topics", "activities", "loop", "why"] {
        match found.get(key) {
            Some(Value::String(text)) => fields.push((key, json::s(text.clone()))),
            Some(Value::Array(items)) => fields.push((
                key,
                J::List(
                    items
                        .iter()
                        .map(|item| item.as_str().map(json::s))
                        .collect::<Option<Vec<_>>>()?,
                ),
            )),
            Some(_) => return None,
            None => {}
        }
    }
    Some(json::obj(fields))
}

/// The focus of every other goal; None for a shape Python reads another way.
fn focus(goal: Option<&Canon>) -> Option<J> {
    let Some(goal) = goal.filter(|g| truthy(g)) else {
        return Some(json::obj(vec![
            ("patterns", pats_j(PATTERNS)),
            ("card_topics", J::List(Vec::new())),
            ("activities", pats_j(&["exercise", "cards", "lesson"])),
            ("why", json::s("the default order (no upcoming goal yet)")),
        ]));
    };
    let topics = match field(goal, "topics") {
        Some(value) if truthy(value) => texts(value)?,
        _ => Vec::new(),
    };
    let topics_j = strs_j(&topics);
    let in_topics = |p: &&str| topics.iter().any(|t| t == p);
    let Canon::Str(kind) = field(goal, "kind")? else {
        return None;
    };
    let ai = kind != "promotion" && topics.iter().any(|t| t == AI_TOPIC);
    let focused = match kind.as_str() {
        "interview" => {
            let picked = PATTERNS
                .iter()
                .copied()
                .filter(in_topics)
                .collect::<Vec<_>>();
            let mut cards = vec![json::s("behavioural"), json::s("leadership")];
            cards.extend(topics.iter().map(|t| json::s(t.clone())));
            json::obj(vec![
                (
                    "patterns",
                    pats_j(if picked.is_empty() {
                        PATTERNS
                    } else {
                        &picked[..]
                    }),
                ),
                ("card_topics", J::List(cards)),
                (
                    "activities",
                    pats_j(&["exercise", "behavioural", "cards", "mistakes"]),
                ),
                ("loop", J::List(Vec::new())),
                ("why", json::s("the interview loop")),
            ])
        }
        "learn" => {
            let pats = PATTERNS
                .iter()
                .copied()
                .filter(in_topics)
                .collect::<Vec<_>>();
            let rest = topics
                .iter()
                .filter(|t| !pats.contains(&t.as_str()))
                .cloned()
                .collect::<Vec<_>>();
            let mut acts = if pats.is_empty() {
                Vec::new()
            } else {
                vec!["exercise"]
            };
            acts.extend(["lesson", "cards", "mistakes"]);
            json::obj(vec![
                (
                    "patterns",
                    pats_j(if pats.is_empty() { PATTERNS } else { &pats[..] }),
                ),
                ("card_topics", strs_j(&rest)),
                ("activities", pats_j(&acts)),
                ("why", json::s("your learning topics")),
            ])
        }
        "job-search" => json::obj(vec![
            ("patterns", pats_j(PATTERNS)),
            ("card_topics", topics_j),
            ("activities", pats_j(&["applications", "exercise", "cards"])),
            ("why", json::s("the jobs you chose")),
        ]),
        "promotion" => json::obj(vec![
            ("patterns", J::List(Vec::new())),
            ("card_topics", topics_j),
            ("activities", pats_j(&["promotion", "cards"])),
            ("why", json::s("your promotion case")),
        ]),
        _ => json::obj(vec![
            ("patterns", pats_j(PATTERNS)),
            ("card_topics", topics_j),
            ("activities", pats_j(&["exercise", "cards", "lesson"])),
            ("why", json::s("your goal")),
        ]),
    };
    Some(if ai { with_ai_track(focused) } else { focused })
}

/// The AI patterns first, and an exercise step when the kind had none.
fn with_ai_track(focused: J) -> J {
    let J::Obj(mut pairs) = focused else {
        return focused;
    };
    for (key, value) in &mut pairs {
        let J::List(items) = value else { continue };
        if key == "patterns" {
            items.splice(0..0, AI_PATTERNS.iter().map(|p| json::s(*p)));
        } else if key == "activities"
            && !items
                .iter()
                .any(|a| matches!(a, J::Str(a) if a == "exercise"))
        {
            items.insert(0, json::s("exercise"));
        }
    }
    J::Obj(pairs)
}

fn goals_view(ctx: &Context, dist: &Path) -> Option<J> {
    let today = careerbrew_teacher::today(&ctx.root);
    let data = read_yaml(ctx, &sub(&ctx.root, "goals.yaml")?)?;
    let data = if truthy(&data) {
        data
    } else {
        Canon::Map(Vec::new())
    };
    if !plain(&data) {
        return None;
    }
    let queue = match field(&data, "queue") {
        Some(Canon::Null) | None => match field(&data, "upcoming") {
            Some(goal) if truthy(goal) => vec![goal.clone()],
            _ => Vec::new(),
        },
        Some(Canon::List(items)) => items.clone(),
        Some(_) => return None,
    };
    let upcoming = current_goal(&queue, &today.to_string())?;
    let long_term = field(&data, "long_term")
        .cloned()
        .unwrap_or(Canon::List(Vec::new()));
    let history = field(&data, "history")
        .cloned()
        .unwrap_or(Canon::List(Vec::new()));
    let upcoming_j = match &upcoming {
        Some(goal) => cj(goal)?,
        None => J::Null,
    };
    Some(json::obj(vec![
        (
            "long_term",
            cj(&crate::goals_act::long_term_shown(&long_term))?,
        ),
        (
            "queue",
            J::List(queue.iter().map(cj).collect::<Option<_>>()?),
        ),
        ("upcoming", upcoming_j),
        ("history", cj(&history)?),
        ("focus", page_focus(ctx, repo(dist)?, upcoming.as_ref())?),
        ("days_left", days_left(upcoming.as_ref(), today)?),
        ("kinds", pats_j(KINDS)),
        ("today", json::s(today.to_string())),
    ]))
}

// ---------- /api/exercises ----------

/// `GET /api/growth`: `work/growth.py`'s report, with task titles (the owner's
/// own page). None forwards to Python.
fn growth_view(ctx: &Context, dist: &Path) -> Option<J> {
    let now = crate::token::local_now(ctx);
    let ranked = || careerbrew_career::ranking::open_ids(&ctx.root, now);
    let report =
        careerbrew_projects::growth::report(&ctx.root, &repo(dist)?, now, true, &ranked).ok()??;
    growth_j(&report)
}

/// The report as JSON; its bonus is the one float.
fn growth_j(value: &Canon) -> Option<J> {
    Some(match value {
        Canon::Float(f) => J::Num(careerbrew_projects::python_float(*f)),
        Canon::List(items) => J::List(items.iter().map(growth_j).collect::<Option<_>>()?),
        Canon::Map(pairs) => J::Obj(
            pairs
                .iter()
                .map(|(k, v)| match k {
                    Canon::Str(k) => Some((k.clone(), growth_j(v)?)),
                    _ => None,
                })
                .collect::<Option<_>>()?,
        ),
        other => crate::views::canon_to_j(other)?,
    })
}

/// `exercises.load()`: every catalog file in curriculum order (a stable
/// sort by a numeric `order`), each a plain map with the view's fields.
fn exercises(dist: &Path) -> Option<Vec<Canon>> {
    let mut out = Vec::new();
    for path in yaml_files(&exercises_dir(dist)?, false)? {
        let ex = repo_yaml(&path)?;
        if !plain(&ex) {
            return None;
        }
        number(field(&ex, "order")?)?;
        text(&ex, "id")?;
        for key in ["pattern", "difficulty", "title"] {
            field(&ex, key)?;
        }
        out.push(ex);
    }
    out.sort_by(|a, b| {
        let key = |e: &Canon| field(e, "order").and_then(number).unwrap_or(0.0);
        key(a).total_cmp(&key(b))
    });
    Some(out)
}

/// `exercises.status()`, as ordered maps by exercise id.
fn exercise_status(ctx: &Context) -> Option<Vec<(String, Pairs)>> {
    let synced = read_json(ctx, &sub(&ctx.root, "tutor/synced-solved.json")?)?;
    let synced = if truthy(&synced) {
        if !plain(&synced) {
            return None;
        }
        texts_or_absent(&synced, "exercises")?
    } else {
        Vec::new()
    };
    let mut out: Vec<(String, Pairs)> = Vec::new();
    let fresh = || {
        vec![
            (s("attempts"), Canon::Int(0.into())),
            (s("solved"), Canon::Bool(false)),
            (s("best"), Canon::Float(0.0)),
            (s("best_seconds"), Canon::Null),
        ]
    };
    for row in exercise_attempts(ctx)? {
        let id = text(&row, "exercise")?.to_owned();
        let at = match out.iter().position(|(k, _)| *k == id) {
            Some(at) => at,
            None => {
                out.push((id, fresh()));
                out.len() - 1
            }
        };
        let entry = &mut out[at].1;
        let attempts = int(&entry[0].1)? + 1;
        entry[0].1 = Canon::Int(attempts.into());
        let score = field(&row, "score")?;
        if number(score)? > number(&entry[2].1)? {
            entry[2].1 = score.clone();
        }
        if truthy(field(&row, "correct")?) {
            entry[1].1 = Canon::Bool(true);
            if let Some(seconds) = field(&row, "seconds").filter(|v| truthy(v)) {
                let value = number(seconds)?;
                let better = match &entry[3].1 {
                    Canon::Null => true,
                    best => value < number(best)?,
                };
                if better {
                    entry[3].1 = seconds.clone();
                }
            }
        }
    }
    let mut seen = HashSet::new();
    for id in synced {
        if !seen.insert(id.clone()) {
            continue;
        }
        let at = match out.iter().position(|(k, _)| *k == id) {
            Some(at) => at,
            None => {
                out.push((id, fresh()));
                out.len() - 1
            }
        };
        put(&mut out[at].1, "synced", Canon::Bool(true));
    }
    Some(out)
}

/// `exercises.attempts()`: rows with a text `exercise`, a numeric `score`
/// and a `correct`.
fn exercise_attempts(ctx: &Context) -> Option<Vec<Canon>> {
    let rows = read_rows(ctx, &sub(&ctx.root, "tutor/exercise-attempts.jsonl")?)?;
    for row in &rows {
        text(row, "exercise")?;
        number(field(row, "score")?)?;
        field(row, "correct")?;
    }
    Some(rows)
}

fn exercises_view(ctx: &Context, dist: &Path) -> Option<J> {
    let status = exercise_status(ctx)?;
    let mut rows = Vec::new();
    for ex in exercises(dist)? {
        let mut row = Vec::new();
        for key in ["id", "order", "pattern", "difficulty", "title"] {
            row.push((key.to_owned(), cj(field(&ex, key)?)?));
        }
        let id = text(&ex, "id")?;
        if let Some((_, st)) = status.iter().find(|(k, _)| k == id) {
            for (k, v) in st {
                let Canon::Str(k) = k else { return None };
                row.push((k.clone(), cj(v)?));
            }
        }
        rows.push(J::Obj(row));
    }
    Some(json::obj(vec![("exercises", J::List(rows))]))
}

// ---------- the public deck and the private explanations ----------

/// `public.load()`: every public card, each a plain map with a text `id`,
/// `question`, `answer` and `topic`, and `tags` and `match` lists of text.
fn public_cards(ctx: &Context, dist: &Path) -> Option<Vec<Canon>> {
    let mut out = Vec::new();
    let dir = public_dir(dist)?;
    let links = careerbrew_tutor::links::read(&ctx.root, &dir).ok()?;
    for path in yaml_files(&dir, false)? {
        for mut card in rows_of(&repo_yaml(&path)?, "cards")? {
            for key in ["id", "question", "answer", "topic"] {
                text(&card, key)?;
            }
            texts_or_absent(&card, "tags")?;
            texts_or_absent(&card, "match")?;
            careerbrew_tutor::links::overlay_canon(&mut card, &links);
            out.push(card);
        }
    }
    Some(out)
}

/// `public.private_cards()`: plain maps with a `match` list of text.
fn private_cards(ctx: &Context) -> Option<Vec<Canon>> {
    let data = read_yaml(ctx, &sub(&ctx.root, "tutor/private-explanations.yaml")?)?;
    let rows = rows_of(&data, "cards")?;
    for row in &rows {
        texts_or_absent(row, "match")?;
    }
    Some(rows)
}

/// `public._page(c, section)`.
fn page(card: &Canon, section: String) -> Option<Fields> {
    let markdown = format!(
        "**Short answer.** {}\n\n{}",
        text(card, "answer")?,
        text(card, "explanation")?
    );
    Some(vec![
        ("id".into(), cj(field(card, "id")?)?),
        ("title".into(), cj(field(card, "question")?)?),
        ("section".into(), json::s(section)),
        ("markdown".into(), json::s(markdown)),
    ])
}

/// Both Python routes build every card before selecting the index or a page.
fn library(ctx: &Context, dist: &Path, page_id: Option<&str>) -> Option<Answer> {
    let mut public = public_cards(ctx, dist)?;
    let mut keyed = Vec::new();
    for card in public.drain(..) {
        let topic = text(&card, "topic")?.to_owned();
        let question = careerbrew_learn::casefold(text(&card, "question")?);
        keyed.push((topic, question, card));
    }
    keyed.sort_by(|a, b| Ord::cmp(&(&a.0, &a.1), &(&b.0, &b.1)));
    let mut out = Vec::new();
    for (topic, _, card) in keyed {
        out.push((
            field(&card, "id")?.clone(),
            page(&card, format!("knowledge:{topic}"))?,
        ));
    }
    for card in private_cards(ctx)? {
        // public._page reads answer and explanation before the page metadata.
        if field(&card, "answer").is_some() && field(&card, "explanation").is_none() {
            return Some(Err((500, "server error: 'explanation'".into())));
        }
        field(&card, "question")?;
        out.push((
            field(&card, "id")?.clone(),
            page(&card, "my-explanations".into())?,
        ));
    }
    match page_id {
        Some(id) => library_page(ctx, out, id),
        None => library_view(ctx, out).map(Ok),
    }
}

/// `notion_import.library()`: the imported pages' index, plain maps with an
/// `id`; and the folder their files sit in.
fn notion_library(ctx: &Context) -> Option<(Vec<Canon>, PathBuf)> {
    let dir = sub(&ctx.root, "library/notion")?;
    let index = read_json(ctx, &dir.join("index.json"))?;
    let rows = match index {
        value if !truthy(&value) => Vec::new(),
        Canon::List(items) => items,
        _ => return None,
    };
    Some((rows, dir))
}

fn library_view(ctx: &Context, entries: Vec<(Canon, Fields)>) -> Option<J> {
    let mut pages = Vec::new();
    for (_, page) in entries {
        pages.push(J::Obj(page.into_iter().take(3).collect()));
    }
    for row in notion_library(ctx)?.0 {
        pages.push(cj(&row)?);
    }
    Some(json::obj(vec![("pages", J::List(pages))]))
}

fn library_page(ctx: &Context, entries: Vec<(Canon, Fields)>, page_id: &str) -> Option<Answer> {
    for (id, page) in entries {
        if matches!(&id, Canon::Str(id) if id == page_id) {
            return Some(Ok(J::Obj(page)));
        }
    }
    let (rows, dir) = notion_library(ctx)?;
    for row in &rows {
        if !plain(row) {
            return None;
        }
        if !matches!(field(row, "id")?, Canon::Str(id) if id == page_id) {
            continue;
        }
        let file = text(row, "file")?;
        let simple = Path::new(file)
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
        if file.is_empty() || !simple {
            return None;
        }
        let markdown = match ctx.store().read_text(&dir.join(file), None, false) {
            Ok(Some(text)) => text,
            Ok(None) => {
                return Some(Err((
                    404,
                    "The saved page is missing. Run `careerbrew import notion` and retry.".into(),
                )))
            }
            Err(error) => {
                let message = match error {
                    StoreError::Io(_) => "Cannot read the saved page. Check file access and retry.",
                    StoreError::Utf8 => "The saved page is not valid UTF-8. Run `careerbrew import notion` and retry.",
                    _ => "Cannot decode the saved page. Check the data key or import the page again and retry.",
                };
                return Some(Err((500, message.into())));
            }
        };
        let Some(J::Obj(mut out)) = cj(row) else {
            return None;
        };
        match out.iter_mut().find(|(k, _)| k == "markdown") {
            Some(slot) => slot.1 = json::s(markdown),
            None => out.push(("markdown".into(), json::s(markdown))),
        }
        return Some(Ok(J::Obj(out)));
    }
    Some(Err((404, "no such library page".into())))
}

// ---------- POST /api/explanations/<id>/flag ----------

fn flag(
    ctx: &Context,
    dist: &Path,
    card_id: &str,
    body: &serde_json::Map<String, Value>,
) -> Option<Answer> {
    let note = match body.get("note") {
        None => "",
        Some(Value::String(t)) => t.as_str(),
        Some(_) => return None,
    };
    if odd_space(note) {
        return None;
    }
    let mut known = HashSet::new();
    for card in public_cards(ctx, dist)?
        .iter()
        .chain(private_cards(ctx)?.iter())
    {
        match field(card, "id")? {
            Canon::Str(id) => known.insert(id.clone()),
            _ => return None,
        };
    }
    let path = sub(&ctx.root, "tutor/explanation-flags.json")?;
    // Held from the read to the save: a publish removes reports there.
    let Ok(_lock) = careerbrew_tutor::public::writers_lock(&ctx.root) else {
        return Some(Err((500, "could not save the report; try again".into())));
    };
    let flags = read_json(ctx, &path)?;
    let mut flags = if truthy(&flags) {
        pairs_of(&flags)?
    } else {
        Vec::new()
    };
    if !known.contains(card_id) {
        return key_error(format!("unknown explanation {card_id}"));
    }
    // Read before the write: unread terms stop the save.
    let terms = match careerbrew_setup::redaction::terms_for_print(&ctx.root) {
        Ok(terms) => terms,
        Err(message) => return Some(Err((500, message))),
    };
    let note = note.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut note = careerbrew_policy::outputs::cut(&note, 500, &terms);
    if note.is_empty() {
        note = "unclear or wrong".into();
    }
    let at = now_local(&ctx.root)?.with_timezone(&Utc);
    let entry = vec![
        (s("note"), Canon::Str(note)),
        (
            s("at"),
            Canon::Str(at.format("%Y-%m-%dT%H:%M:%S+00:00").to_string()),
        ),
    ];
    let answer = cj(&Canon::Map(entry.clone()))?;
    put(&mut flags, card_id, Canon::Map(entry));
    ctx.store().write_json(&path, &Canon::Map(flags)).ok()?;
    Some(Ok(json::obj(vec![("flag", answer)])))
}

// ---------- the cards ----------

/// Every card, in `cards.all_cards()` dict order: a later card with a
/// known id replaces the value but keeps the first position.
struct Cards {
    ids: Vec<String>,
    by_id: HashMap<String, Pairs>,
}

impl Cards {
    fn insert(&mut self, id: String, card: Pairs) {
        if !self.by_id.contains_key(&id) {
            self.ids.push(id.clone());
        }
        self.by_id.insert(id, card);
    }

    fn topic(&self, id: &str) -> &str {
        match get_pair(&self.by_id[id], "topic") {
            Some(Canon::Str(t)) => t,
            _ => "",
        }
    }
}

fn get_pair<'a>(pairs: &'a Pairs, key: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

/// `cards.all_cards()` for the interview deck: the owner's decks, then the
/// public cards the owner does not already have.
fn all_cards(ctx: &Context, public: &[Canon]) -> Option<Cards> {
    let mut cards = Cards {
        ids: Vec::new(),
        by_id: HashMap::new(),
    };
    let decks = sub(&ctx.root, "tutor/decks")?;
    for path in yaml_files(&decks, true)? {
        let stem = path.file_stem()?.to_str()?.to_owned();
        for card in rows_of(&read_yaml(ctx, &path)?, "cards")? {
            // `str(c["id"])` keys a number; the card itself keeps the number.
            let id = match field(&card, "id")? {
                Canon::Str(id) => id.clone(),
                Canon::Int(id) => id.to_string(),
                _ => return None,
            };
            text(&card, "question")?;
            text(&card, "topic")?;
            texts_or_absent(&card, "tags")?;
            let mut pairs = pairs_of(&card)?;
            put(&mut pairs, "deck", Canon::Str(stem.clone()));
            cards.insert(id, pairs);
        }
    }
    let mine: HashSet<String> = cards
        .by_id
        .values()
        .filter_map(|card| match get_pair(card, "question") {
            Some(Canon::Str(q)) => Some(careerbrew_tutor::public::lookup_keys(q)),
            _ => None,
        })
        .flatten()
        .collect();
    for card in public {
        let question = text(card, "question")?;
        let hashes =
            careerbrew_tutor::public::comparison_keys(question, texts_or_absent(card, "match")?);
        if hashes.iter().any(|h| mine.contains(h)) {
            continue;
        }
        let tags = field(card, "tags")
            .cloned()
            .unwrap_or(Canon::List(Vec::new()));
        let pairs = vec![
            (s("id"), field(card, "id")?.clone()),
            (s("question"), s(question)),
            (s("answer"), field(card, "answer")?.clone()),
            (s("topic"), field(card, "topic")?.clone()),
            (s("tags"), tags),
            (s("deck"), s("public")),
        ];
        cards.insert(text(card, "id")?.to_owned(), pairs);
    }
    Some(cards)
}

/// `cards._states()` as the due time of each scheduled card, in
/// microseconds. Every state must be one py-fsrs reads the same way.
fn due_times(ctx: &Context) -> Option<HashMap<String, i64>> {
    let raw = read_json(ctx, &sub(&ctx.root, "tutor/card-state.json")?)?;
    let mut due = HashMap::new();
    if !truthy(&raw) {
        return Some(due);
    }
    let Canon::Map(pairs) = &raw else {
        return None;
    };
    if !plain(&raw) {
        return None;
    }
    for (key, state) in pairs {
        let Canon::Str(id) = key else { return None };
        if !plain(state) {
            return None;
        }
        let stamp = text(state, "due")?;
        if !iso_stamp(stamp) {
            return None;
        }
        match field(state, "last_review")? {
            Canon::Str(last) if iso_stamp(last) => {}
            value if !truthy(value) => {}
            _ => return None,
        }
        due.insert(id.clone(), micros_of(stamp)?);
    }
    let parsed = careerbrew_tutor::cards::states(&ctx.root).ok()?;
    (parsed.len() == due.len()).then_some(due)
}

/// `cards._suspended()`.
fn suspended(ctx: &Context) -> Option<BTreeSet<String>> {
    let meta = read_json(ctx, &sub(&ctx.root, "tutor/card-meta.json")?)?;
    if !truthy(&meta) {
        return Some(BTreeSet::new());
    }
    if !plain(&meta) {
        return None;
    }
    match field(&meta, "lapse_base") {
        None => {}
        Some(base) if plain(base) => {}
        Some(_) => return None,
    }
    Some(texts_or_absent(&meta, "suspended")?.into_iter().collect())
}

/// `cards.reviews()`: rows with a text `card`, an aware ISO `at`, and a
/// boolean (or absent) `first` and `lapse`.
fn reviews(ctx: &Context) -> Option<Arc<Vec<Canon>>> {
    let path = sub(&ctx.root, "tutor/card-reviews.jsonl")?;
    let rows = careerbrew_tutor::cards::review_rows(&ctx.store(), &path).ok()?;
    for row in rows.iter() {
        if !plain(row) {
            return None;
        }
        text(row, "card")?;
        if !iso_stamp(text(row, "at")?) {
            return None;
        }
        for key in ["first", "lapse"] {
            match field(row, key) {
                None | Some(Canon::Bool(_)) => {}
                Some(_) => return None,
            }
        }
    }
    Some(rows)
}

/// `cards._new_per_day()` for an absent or whole-number setting.
fn new_per_day(ctx: &Context) -> Option<i64> {
    let settings = read_yaml(ctx, &ctx.root.join("settings.yaml"))?;
    if !truthy(&settings) {
        return Some(DEFAULT_NEW_PER_DAY);
    }
    if !plain(&settings) {
        return None;
    }
    match field(&settings, "cards_new_per_day") {
        None => Some(DEFAULT_NEW_PER_DAY),
        // `int("20")`: text Python cannot read leaves the default.
        Some(Canon::Str(text)) if text.is_ascii() && text.len() < 19 => {
            Some(crate::token::py_int(text).map_or(DEFAULT_NEW_PER_DAY, |n| n.max(0)))
        }
        Some(value) => Some(int(value)?.max(0)),
    }
}

/// What the card views read, checked once.
struct Deck {
    cards: Cards,
    due: HashMap<String, i64>,
    suspended: BTreeSet<String>,
    reviews: Arc<Vec<Canon>>,
    new_per_day: i64,
    at: i64,
}

fn deck(ctx: &Context, public: &[Canon]) -> Option<Deck> {
    Some(Deck {
        cards: all_cards(ctx, public)?,
        due: due_times(ctx)?,
        suspended: suspended(ctx)?,
        reviews: reviews(ctx)?,
        new_per_day: new_per_day(ctx)?,
        at: now_micros(&ctx.root)?,
    })
}

impl Deck {
    fn due_by(&self, id: &str, bound: i64) -> bool {
        self.due
            .get(id)
            .is_some_and(|when| !self.suspended.contains(id) && *when <= bound)
    }
}

/// `cards._interleave`: round-robin across sorted topics.
fn interleave(ids: Vec<String>, cards: &Cards) -> Vec<String> {
    let mut topics: Vec<(String, std::collections::VecDeque<String>)> = Vec::new();
    for id in ids {
        let topic = cards.topic(&id).to_owned();
        match topics.iter_mut().find(|(t, _)| *t == topic) {
            Some((_, q)) => q.push_back(id),
            None => topics.push((topic, std::collections::VecDeque::from([id]))),
        }
    }
    topics.sort_by(|a, b| Ord::cmp(&a.0, &b.0));
    let mut out = Vec::new();
    while topics.iter().any(|(_, q)| !q.is_empty()) {
        for (_, q) in topics.iter_mut() {
            if let Some(id) = q.pop_front() {
                out.push(id);
            }
        }
    }
    out
}

/// `public.explanation_for` over one read of the deck: the explanation and
/// its id for a question, or None (no explanation).
fn explanations<'a>(
    sources: careerbrew_tutor::public::SourceIds,
    public: &'a [Canon],
    private: &'a [Canon],
) -> Option<careerbrew_tutor::public::Explanations<'a, Canon>> {
    let mut index = careerbrew_tutor::public::Explanations::new(sources);
    for card in public {
        index.add_public(
            card,
            text(card, "id")?,
            text(card, "question")?,
            texts_or_absent(card, "match")?,
        );
    }
    for card in private {
        index.add_private(
            card,
            text(card, "id").unwrap_or(""),
            text(card, "question").unwrap_or(""),
            texts_or_absent(card, "match")?,
            text(card, "source_key"),
        );
    }
    Some(index)
}

/// The queued card ids with their mode, in the order `cards.queue` asks them.
fn picked(d: &Deck, topics: &[String]) -> Option<Vec<(String, &'static str)>> {
    let mut due = d
        .cards
        .ids
        .iter()
        .filter(|id| d.due_by(id, d.at))
        .map(|id| (d.due[id], id.clone()))
        .collect::<Vec<_>>();
    due.sort();
    let due_ids = interleave(due.into_iter().map(|(_, id)| id).collect(), &d.cards);
    let today = local_day(&utc_iso(d.at)?)?;
    let mut introduced = HashSet::new();
    for row in d.reviews.iter() {
        if is_true(field(row, "first")) && local_day(text(row, "at")?)? == today {
            introduced.insert(text(row, "card")?.to_owned());
        }
    }
    let slots = usize::try_from((d.new_per_day - introduced.len() as i64).max(0)).ok()?;
    let mut fresh = d
        .cards
        .ids
        .iter()
        .filter(|id| !d.due.contains_key(*id) && !d.suspended.contains(*id))
        .cloned()
        .collect::<Vec<_>>();
    fresh.sort();
    let new_ids = careerbrew_tutor::cards::order_new(
        fresh,
        topics,
        |id| d.cards.topic(id).to_owned(),
        |id| {
            get_pair(&d.cards.by_id[id], "tags")
                .and_then(texts)
                .unwrap_or_default()
        },
        |group| interleave(group, &d.cards),
    )
    .into_iter()
    .take(slots)
    .collect::<Vec<_>>();
    let picked = due_ids
        .into_iter()
        .map(|id| (id, "review"))
        .chain(new_ids.into_iter().map(|id| (id, "new")))
        .take(QUEUE_LIMIT);
    Some(picked.collect())
}

/// `cards.queue(limit=30)`.
fn queue(ctx: &Context, d: &Deck, public: &[Canon], topics: &[String]) -> Option<J> {
    let private = private_cards(ctx)?;
    let mut sources = careerbrew_tutor::public::SourceIds::default();
    if !private.is_empty() {
        for card in d.cards.by_id.values() {
            if matches!(get_pair(card,"deck"),Some(Canon::Str(deck)) if deck=="public") {
                continue;
            }
            if let Some(Canon::Str(q)) = get_pair(card, "question") {
                sources.include_private(q);
            }
        }
    }
    let explain = explanations(sources, public, &private)?;
    let mut rows = Vec::new();
    for (id, mode) in picked(d, topics)? {
        let mut card = d.cards.by_id[&id].clone();
        put(&mut card, "mode", s(mode));
        let Some(Canon::Str(question)) = get_pair(&card, "question").cloned() else {
            return None;
        };
        let (explanation, explanation_id) = match explain.of(&question) {
            Some(found) => (
                field(found, "explanation")?.clone(),
                field(found, "id")?.clone(),
            ),
            None => (s(""), s("")),
        };
        put(&mut card, "explanation", explanation);
        put(&mut card, "explanation_id", explanation_id);
        rows.push(cj(&Canon::Map(card))?);
    }
    Some(J::List(rows))
}

/// `round(kept / len(rows), 3)`, or None for no rows.
fn retention(rows: &[&Canon]) -> Option<J> {
    if rows.is_empty() {
        return Some(J::Null);
    }
    let kept = rows
        .iter()
        .filter(|r| !matches!(field(r, "rating"), Some(Canon::Str(t)) if t == "again"))
        .count();
    float_j(round3(kept as f64 / rows.len() as f64))
}

/// `cards.stats()`.
fn stats(d: &Deck) -> Option<J> {
    let at = d.at;
    let since = utc_iso(at - 30 * 86_400 * 1_000_000)?;
    let week_since = utc_iso(at - 7 * 86_400 * 1_000_000)?;
    let mut recent = Vec::new();
    for row in d.reviews.iter() {
        if text(row, "at")? >= since.as_str() && d.cards.by_id.contains_key(text(row, "card")?) {
            field(row, "rating")?;
            field(row, "topic")?;
            recent.push(row);
        }
    }
    let week = recent
        .iter()
        .copied()
        .filter(|r| {
            text(r, "at").is_some_and(|t| t >= week_since.as_str()) && !is_true(field(r, "first"))
        })
        .collect::<Vec<_>>();
    let zone = careerbrew_memory::memory_sync::astimezone_zone();
    let now = DateTime::<Utc>::from_timestamp_micros(at)?;
    let local = now.with_timezone(&zone);
    let today = local.date_naive();
    let offset = (local.naive_local() - now.naive_utc()).num_seconds();
    let end_of_day = today
        .and_hms_micro_opt(23, 59, 59, 999_999)?
        .and_utc()
        .timestamp_micros()
        - offset * 1_000_000;
    let mut topics: Vec<(String, usize, usize, usize)> = Vec::new();
    for id in &d.cards.ids {
        let topic = d.cards.topic(id).to_owned();
        let at_row = match topics.iter().position(|row| row.0 == topic) {
            Some(i) => i,
            None => {
                topics.push((topic, 0, 0, 0));
                topics.len() - 1
            }
        };
        let row = &mut topics[at_row];
        row.1 += 1;
        row.2 += usize::from(d.due_by(id, at));
        row.3 += usize::from(!d.due.contains_key(id));
    }
    let mut by_topic = Vec::new();
    for (topic, total, due, new) in &topics {
        let rows = recent
            .iter()
            .copied()
            .filter(|r| matches!(field(r, "topic"), Some(Canon::Str(t)) if t == topic))
            .collect::<Vec<_>>();
        by_topic.push((
            topic.clone(),
            json::obj(vec![
                ("total", int_j(*total)),
                ("due", int_j(*due)),
                ("new", int_j(*new)),
                ("retention", retention(&rows)?),
            ]),
        ));
    }
    let mut days = BTreeSet::new();
    let mut reviewed_today = 0;
    for row in d.reviews.iter() {
        let day = local_day(text(row, "at")?)?;
        reviewed_today += usize::from(day == today);
        days.insert(day);
    }
    let mut streak = 0usize;
    let mut day = if days.contains(&today) {
        today
    } else {
        today.pred_opt()?
    };
    while days.contains(&day) {
        streak += 1;
        day = day.pred_opt()?;
    }
    let ids = &d.cards.ids;
    let leeches = d
        .suspended
        .iter()
        .filter(|id| d.cards.by_id.contains_key(*id))
        .cloned()
        .collect::<Vec<_>>();
    Some(json::obj(vec![
        ("total", int_j(ids.len())),
        (
            "new",
            int_j(ids.iter().filter(|i| !d.due.contains_key(*i)).count()),
        ),
        (
            "due_now",
            int_j(ids.iter().filter(|i| d.due_by(i, at)).count()),
        ),
        (
            "due_today",
            int_j(ids.iter().filter(|i| d.due_by(i, end_of_day)).count()),
        ),
        ("reviewed_today", int_j(reviewed_today)),
        ("retention_30d", retention(&recent)?),
        ("retention_7d", retention(&week)?),
        ("suspended", strs_j(&leeches)),
        ("streak_days", int_j(streak)),
        ("new_per_day", J::Int(d.new_per_day)),
        ("by_topic", J::Obj(by_topic)),
    ]))
}

fn cards_view(ctx: &Context, dist: &Path) -> Option<J> {
    let public = public_cards(ctx, dist)?;
    let d = deck(ctx, &public)?;
    let topics = crate::teach_view::practice_topics(ctx, repo(dist)?, public_dir(dist)?)?;
    let queue = queue(ctx, &d, &public, &topics)?;
    let stats = stats(&d)?;
    Some(json::obj(vec![("queue", queue), ("stats", stats)]))
}

// ---------- /api/study ----------

pub const BAD_STUDY: &str = "The study records cannot be read, so check tutor/card-reviews.jsonl, tutor/card-state.json and the card decks with careerbrew data show.";

/// The study numbers of the Practice page (#539). Rust only: Python has no
/// such view. It reads the card files and writes nothing.
fn study_view(ctx: &Context, dist: &Path) -> Option<J> {
    const WEEK: i64 = 7 * 86_400 * 1_000_000;
    let d = deck(ctx, &public_cards(ctx, dist)?)?;
    let topics = crate::teach_view::practice_topics(ctx, repo(dist)?, public_dir(dist)?)?;
    let queued = picked(&d, &topics)?;
    let open = queued.first().map(|(id, _)| id);
    let open_question = match open {
        Some(id) => json::obj(vec![
            ("id", json::s(id)),
            ("topic", json::s(d.cards.topic(id))),
            (
                "question",
                json::s(match get_pair(&d.cards.by_id[id], "question")? {
                    Canon::Str(question) => question,
                    _ => return None,
                }),
            ),
        ]),
        None => J::Null,
    };
    let next_topic = open.map(|first| {
        let open_topic = d.cards.topic(first);
        queued
            .iter()
            .map(|(id, _)| d.cards.topic(id))
            .find(|topic| *topic != open_topic)
            .unwrap_or(open_topic)
    });
    // Four windows of seven days that end now, the oldest first.
    let mut weeks = [0usize; 4];
    let mut days = BTreeSet::new();
    let mut seconds = 0.0;
    for row in d.reviews.iter() {
        let stamp = text(row, "at")?;
        let age = d.at - micros_of(stamp)?;
        if !(0..4 * WEEK).contains(&age) {
            continue;
        }
        let week = usize::try_from(age / WEEK).ok()?;
        weeks[3 - week] += 1;
        if week == 0 {
            if let Some(spent) = field(row, "seconds").and_then(number) {
                seconds += spent;
                days.insert(local_day(stamp)?);
            }
        }
    }
    let mut week_rows = Vec::new();
    for (count, back) in weeks.iter().zip([4, 3, 2, 1]) {
        let from = local_day(&utc_iso(d.at - back * WEEK)?)?;
        week_rows.push(json::obj(vec![
            ("from", json::s(from.to_string())),
            ("reviews", int_j(*count)),
        ]));
    }
    let minutes = if days.is_empty() {
        J::Null
    } else {
        float_j(careerbrew_reports::py_round(
            seconds / 60.0 / days.len() as f64,
            1,
        ))?
    };
    Some(json::obj(vec![
        ("open_question", open_question),
        (
            "due_now",
            int_j(d.cards.ids.iter().filter(|i| d.due_by(i, d.at)).count()),
        ),
        ("reviews_week", int_j(weeks[3])),
        ("reviews_total", int_j(d.reviews.len())),
        ("next_topic", next_topic.map_or(J::Null, json::s)),
        ("weeks", J::List(week_rows)),
        ("minutes_per_study_day", minutes),
    ]))
}

// ---------- /api/cards/<id>/review ----------

/// Where a test makes `card_review` panic.
#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Plant {
    BeforeWrite,
    AfterWrite,
}

#[cfg(test)]
thread_local! {
    /// Test-only, thread scope: the owning test sets and clears it.
    pub(crate) static PLANT: std::cell::Cell<Option<Plant>> = const { std::cell::Cell::new(None) };
}

#[cfg(test)]
fn planted_panic(at: Plant) {
    assert!(
        PLANT.with(std::cell::Cell::get) != Some(at),
        "planted panic"
    );
}

/// `cards.review`. Every file it reads is checked before the call, so a
/// forwarded request never follows a partial native write. The refusals come
/// before the first write; any later error answers 500 and never forwards.
fn card_review(
    ctx: &Context,
    dist: &Path,
    card_id: &str,
    body: &serde_json::Map<String, Value>,
) -> Option<Answer> {
    // The server holds its Practice gate here. Check before any argument,
    // deck or metadata read can hand this grade to an unguarded handler.
    let queue_only = body.get("queue_only") == Some(&Value::Bool(true));
    if queue_only {
        let Some((due, now)) = due_times(ctx).zip(now_micros(&ctx.root)) else {
            return Some(Err((500, BAD_STUDY.into())));
        };
        if due.get(card_id).is_some_and(|when| *when > now) {
            return Some(Err((
                409,
                "This card is already scheduled for later. Refresh Practice before grading again."
                    .into(),
            )));
        }
    }
    // Python reads the rating, then `int(seconds)`, then checks the rating.
    let rating = text_field(body, "rating")?;
    let seconds = match body.get("seconds") {
        None | Some(Value::Null) => None,
        Some(value) => match py_int(value) {
            Ok(seconds) => Some(seconds),
            Err(error) => return refusal(error),
        },
    };
    if careerbrew_tutor::fsrs::rating_of(&rating).is_err() {
        return Some(bad_request(&format!(
            "rating must be one of ['again', 'hard', 'good', 'easy'], not {}",
            plain_repr(&rating)?
        )));
    }
    let public = public_cards(ctx, dist)?;
    deck(ctx, &public)?;
    // The core writes into the meta map: any other shape is Python's. Python
    // also fails on a `lapse_base` that is not a whole number.
    let meta = read_json(ctx, &ctx.root.join("tutor/card-meta.json"))?;
    if !matches!(meta, Canon::Map(_) | Canon::Null) {
        return None;
    }
    if let Some(Canon::Map(base)) = field(&meta, "lapse_base") {
        if base.iter().any(|(_, value)| int(value).is_none()) {
            return None;
        }
    }
    let public = public_dir(dist)?;
    careerbrew_tutor::cards::all_cards(&ctx.root, &public).ok()?;
    if !queue_only {
        careerbrew_tutor::cards::states(&ctx.root).ok()?;
    }
    let at = now_local(&ctx.root)?.with_timezone(&Utc).fixed_offset();
    #[cfg(test)]
    planted_panic(Plant::BeforeWrite);
    let outcome =
        careerbrew_tutor::cards::review(&ctx.root, &public, card_id, &rating, at, seconds);
    #[cfg(test)]
    planted_panic(Plant::AfterWrite);
    let row = match outcome {
        Ok(row) => row,
        // The unknown card and the suspended card are refused before any write.
        Err(error) if error.class == "KeyError" => return key_error(error.message),
        Err(error) if error.class == "ValueError" => return Some(bad_request(&error.message)),
        Err(error) => return Some(Err((500, format!("server error: {}", error.message)))),
    };
    let fields = [
        "card", "topic", "rating", "first", "at", "due", "seconds", "lapse", "lapses", "leech",
    ]
    .map(|key| {
        let value = match row.get(key) {
            Some(Value::String(text)) => json::s(text.as_str()),
            Some(Value::Bool(flag)) => J::Bool(*flag),
            Some(Value::Number(n)) => J::Num(n.to_string()),
            _ => J::Null,
        };
        (key, value)
    });
    Some(Ok(json::obj(vec![("review", json::obj(fields.to_vec()))])))
}

// ---------- /api/teach/improvements ----------

/// `teacher.log()`: step rows with a text `kind`, whole-number `seconds`,
/// an `outcome` and a text (or null) `ref`.
fn step_log(ctx: &Context) -> Option<Vec<Canon>> {
    let rows = read_rows(ctx, &sub(&ctx.root, "teach/steps.jsonl")?)?;
    for row in &rows {
        text(row, "kind")?;
        int(field(row, "seconds")?)?;
        field(row, "outcome")?;
        match field(row, "ref")? {
            Canon::Str(_) | Canon::Null => {}
            _ => return None,
        }
    }
    Some(rows)
}

/// `statistics.median` of whole numbers, as f64 (an even count averages).
fn median(values: &[i64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    if n % 2 == 1 {
        sorted[n / 2] as f64
    } else {
        (sorted[n / 2 - 1] as f64 + sorted[n / 2] as f64) / 2.0
    }
}

fn improvement(signal: &str, reference: J, proposal: String) -> Fields {
    vec![
        ("signal".into(), json::s(signal)),
        ("ref".into(), reference),
        ("proposal".into(), json::s(proposal)),
    ]
}

fn py_text(value: &Canon) -> String {
    match value {
        Canon::Str(t) => t.clone(),
        _ => "None".into(),
    }
}

fn improvements_view(ctx: &Context, dist: &Path) -> Option<J> {
    let rows = step_log(ctx)?;
    let mut out: Vec<Fields> = Vec::new();
    let mut by_kind: Vec<(String, Vec<i64>)> = Vec::new();
    for r in &rows {
        let kind = text(r, "kind")?.to_owned();
        let seconds = int(field(r, "seconds")?)?;
        match by_kind.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, list)) => list.push(seconds),
            None => by_kind.push((kind, vec![seconds])),
        }
    }
    for r in rows.iter().skip(rows.len().saturating_sub(50)) {
        let kind = text(r, "kind")?;
        let list = &by_kind.iter().find(|(k, _)| k == kind)?.1;
        if list.len() < 5 {
            continue;
        }
        let med = median(list);
        let seconds = int(field(r, "seconds")?)?;
        if med != 0.0 && seconds as f64 > 3.0 * med && seconds > 120 {
            let reference = field(r, "ref")?;
            let label = match reference {
                Canon::Str(t) if !t.is_empty() => t.clone(),
                _ => "this item".into(),
            };
            out.push(improvement(
                "slow-step",
                cj(reference)?,
                format!(
                    "{kind} step on {label} took {} min (median {} min): split it or add a lesson before it.",
                    seconds.div_euclid(60),
                    (med.trunc() as i64).div_euclid(60)
                ),
            ));
        }
    }
    let mut stuck: Vec<(String, i64)> = Vec::new();
    for a in exercise_attempts(ctx)? {
        let id = text(&a, "exercise")?.to_owned();
        let failed = !truthy(field(&a, "correct")?);
        match stuck.iter_mut().find(|(k, _)| *k == id) {
            Some(slot) => slot.1 = if failed { slot.1 + 1 } else { 0 },
            None => stuck.push((id, i64::from(failed))),
        }
    }
    for (k, n) in stuck.iter().filter(|(_, n)| *n >= 3) {
        out.push(improvement(
            "stuck-exercise",
            json::s(k.clone()),
            format!("{k}: {n} failed attempts. Add an easier warm-up exercise in its pattern, or a worked example in its lesson."),
        ));
    }
    let mut reps: Vec<(String, usize)> = Vec::new();
    for m in mistakes(ctx)? {
        if !is_true(field(&m, "repeat")) {
            continue;
        }
        let key = mistake_key(&m)?;
        match reps.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 += 1,
            None => reps.push((key, 1)),
        }
    }
    for (k, n) in reps.iter().filter(|(_, n)| *n >= 2) {
        out.push(improvement(
            "repeat-mistake",
            json::s(k.clone()),
            format!("{k} repeated {n} times. Add a pitfall tip for this kind to the pattern's exercises and a focused card."),
        ));
    }
    let skipped = rows
        .iter()
        .skip(rows.len().saturating_sub(6))
        .filter(|r| matches!(field(r, "outcome"), Some(Canon::Str(o)) if o == "skipped"))
        .map(|r| text(r, "kind").map(str::to_owned))
        .collect::<Option<Vec<_>>>()?;
    if skipped.len() >= 2 && skipped.iter().all(|k| *k == skipped[0]) {
        out.push(improvement(
            "skipped",
            json::s(skipped[0].clone()),
            format!(
                "{} steps were skipped twice in a row: move them later in the order, or ask why.",
                skipped[0]
            ),
        ));
    }
    let nots = rows
        .iter()
        .filter(|r| {
            text(r, "kind") == Some("lesson")
                && matches!(field(r, "outcome"), Some(Canon::Str(o)) if o == "not-yet")
        })
        .collect::<Vec<_>>();
    for r in nots.iter().skip(nots.len().saturating_sub(3)) {
        let reference = field(r, "ref")?;
        out.push(improvement(
            "low-confirm",
            cj(reference)?,
            format!(
                "The lesson for {} did not land: rewrite it with an analogy and a tiny example.",
                py_text(reference)
            ),
        ));
    }
    let public = public_cards(ctx, dist)?;
    let d = deck(ctx, &public)?;
    // `cards.stats()` runs whole in Python: check it reads every row the same way.
    stats(&d)?;
    for c in d
        .suspended
        .iter()
        .filter(|id| d.cards.by_id.contains_key(*id))
    {
        out.push(improvement(
            "card-leech",
            json::s(c.clone()),
            format!(
                "Card {c} is a leech: rewrite it smaller, or report it for a better explanation."
            ),
        ));
    }
    let written = read_rows(ctx, &sub(&ctx.root, "teach/feedback.jsonl")?)?;
    for f in written.iter().skip(written.len().saturating_sub(10)) {
        let reference = match field(f, "step") {
            Some(step) if truthy(step) => cj(step)?,
            _ => json::s(""),
        };
        out.push(improvement(
            "written",
            reference,
            format!("You wrote: {}", text(f, "text")?),
        ));
    }
    let rows = out
        .into_iter()
        .map(|mut row| {
            let signal = match &row[0].1 {
                J::Str(t) => t.clone(),
                _ => String::new(),
            };
            let auto = AUTO
                .iter()
                .find(|(k, _)| *k == signal)
                .map_or("", |(_, v)| *v);
            row.push(("auto".into(), json::s(auto)));
            J::Obj(row)
        })
        .collect();
    Some(json::obj(vec![("improvements", J::List(rows))]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_keeps_plus_notes_when_plain_tree_arrives() {
        use careerbrew_tutor::public::{comparison_key, qhash};
        use serde_json::json;
        let dir = tempfile::tempdir().unwrap();
        let ctx = crate::views::tests::context_at(dir.path());
        let tutor = dir.path().join("tutor");
        std::fs::create_dir_all(tutor.join("decks")).unwrap();
        let [plain, plus] = ["B tree", "B+ tree"];
        let hash = qhash(plus);
        let file = tutor.join("private-explanations.yaml");
        let mut notes = json!({"cards":[{
            "id":format!("me-{hash}"),"question":"How do leaves connect?",
            "match":[hash],"explanation":"My notes","source_key":comparison_key(plus)
        }]});
        let check = |order: &[&str], public: &[Canon], expected_plain: &str| {
            let cards = order
                .iter()
                .map(|q| json!({"id":q,"question":q,"topic":"trees","answer":"Hidden"}))
                .collect::<Vec<_>>();
            std::fs::write(
                tutor.join("decks/mine.yaml"),
                json!({"cards":cards}).to_string(),
            )
            .unwrap();
            let d = deck(&ctx, public).unwrap();
            let result = queue(&ctx, &d, public, &[]).unwrap();
            let rows: Value = serde_json::from_str(&json::dumps(&result)).unwrap();
            let rows = rows.as_array().unwrap();
            assert_eq!(rows.len(), order.len());
            for q in order {
                let row = rows.iter().find(|r| r["question"] == *q).unwrap();
                let body = if *q == plus {
                    "My notes"
                } else {
                    expected_plain
                };
                assert_eq!(row["explanation"], body);
                assert_eq!(
                    row["explanation_id"],
                    if body.is_empty() {
                        String::new()
                    } else {
                        format!("me-{hash}")
                    }
                );
            }
        };
        std::fs::write(&file, notes.to_string()).unwrap();
        check(&[plus], &[], "");
        for order in [[plain, plus], [plus, plain]] {
            check(&order, &[], "");
        }

        // Only the deck loop in queue knows about plus here. Without it the
        // public plain ID hides the ambiguous old notes on the plus question.
        notes["cards"][0]
            .as_object_mut()
            .unwrap()
            .remove("source_key");
        let old = notes.to_string();
        std::fs::write(&file, &old).unwrap();
        let public = [Canon::Map(vec![
            (s("id"), s(&format!("kb-{hash}"))),
            (s("question"), s(plain)),
            (s("explanation"), s("Shared")),
        ])];
        for order in [[plain, plus], [plus, plain]] {
            check(&order, &public, "My notes");
        }
        assert_eq!(std::fs::read_to_string(file).unwrap(), old);
    }

    #[test]
    fn private_rewording_beats_exact_public_links_for_only_one_tree() {
        use careerbrew_tutor::public::{qhash, SourceIds};
        let [plain, plus] = ["What is a B tree?", "What is a B+ tree?"];
        let hash = qhash(plain);
        let card = |id: &str, q: &str, body: &str| {
            Canon::Map(vec![
                (s("id"), s(id)),
                (s("question"), s(q)),
                (s("explanation"), s(body)),
                (s("match"), Canon::List(vec![s(&hash)])),
            ])
        };
        for order in [[plain, plus], [plus, plain]] {
            let public = order.map(|q| card(q, q, "Shared"));
            let mut private = [card("me-tree", "How does branching work?", "My notes")];
            if let Canon::Map(fields) = &mut private[0] {
                put(
                    fields,
                    "source_key",
                    s(&careerbrew_tutor::public::comparison_key(plain)),
                );
            }
            let mut sources = SourceIds::default();
            for q in order {
                sources.include(q);
            }
            let view = explanations(sources, &public, &private).unwrap();
            for (q, body, id) in [(plain, "My notes", "me-tree"), (plus, "Shared", plus)] {
                let actual = view.of(q).unwrap();
                assert_eq!(text(actual, "explanation"), Some(body));
                assert_eq!(text(actual, "id"), Some(id));
            }
        }
    }

    #[test]
    fn reworded_tree_views_prefer_the_specific_link_in_either_order() {
        let questions = ["What is a B tree?", "What is a B+ tree?"];
        let mut sources = careerbrew_tutor::public::SourceIds::default();
        for q in questions {
            sources.include(q);
        }
        let mut cards = questions.map(|q| {
            Canon::Map(vec![
                (s("id"), s(q)),
                (s("question"), s(&format!("Reworded {q}"))),
                (s("explanation"), s(q)),
                (s("match"), Canon::List(vec![s(&sources.id(q))])),
            ])
        });
        for _ in 0..2 {
            let view = explanations(Default::default(), &cards, &[]).unwrap();
            for q in questions {
                let found = view.of(q).unwrap();
                assert_eq!(text(found, "explanation"), Some(q));
                assert_eq!(text(found, "id"), Some(q));
            }
            cards.reverse();
        }
    }

    #[test]
    fn exercises_are_parsed_once_until_a_file_changes() {
        let temp = tempfile::tempdir().unwrap();
        let dist = temp.path().join("web/dist");
        let folder = temp.path().join("knowledge/exercises");
        std::fs::create_dir_all(&dist).unwrap();
        std::fs::create_dir_all(&folder).unwrap();
        let exercise = |id: &str, order: u8, title: &str| {
            format!("id: {id}\norder: {order}\ntitle: {title}\npattern: p\ndifficulty: easy\n")
        };
        let first = folder.join("a.yaml");
        std::fs::write(&first, exercise("a", 1, "A")).unwrap();
        let read = |key: &str| -> Vec<String> {
            exercises(&dist)
                .unwrap()
                .iter()
                .map(|ex| text(ex, key).unwrap().to_owned())
                .collect()
        };
        assert_eq!(read("title"), ["A"]);
        // The same size and time: the file is not parsed again.
        let written = std::fs::metadata(&first).unwrap().modified().unwrap();
        std::fs::write(&first, exercise("a", 1, "Z")).unwrap();
        let file = std::fs::File::options().write(true).open(&first).unwrap();
        file.set_modified(written).unwrap();
        assert_eq!(read("title"), ["A"]);
        std::fs::write(folder.join("b.yaml"), exercise("b", 0, "B")).unwrap();
        assert_eq!(read("id"), ["b", "a"]);
        std::fs::write(&first, exercise("a", 1, "Changed")).unwrap();
        assert_eq!(read("title"), ["B", "Changed"]);
    }

    #[test]
    fn helpers_follow_python() {
        assert_eq!(median(&[1, 3, 2]), 2.0);
        assert_eq!(median(&[1, 2, 3, 4]), 2.5);
        assert_eq!(utc_iso(0).as_deref(), Some("1970-01-01T00:00:00+00:00"));
        assert_eq!(
            utc_iso(1_500_000).as_deref(),
            Some("1970-01-01T00:00:01.500000+00:00")
        );
        assert!(iso_stamp("2026-11-20T10:00:00+00:00"));
        assert!(iso_stamp("2026-11-20T10:00:00.123456-05:00"));
        assert!(!iso_stamp("2026-11-20 10:00:00+00:00"));
        assert!(!iso_stamp("2026-11-20T10:00:00Z"));
        assert_eq!(unquote("kb-1%202").as_deref(), Some("kb-1 2"));
        assert_eq!(unquote("%FF"), None);
    }

    #[test]
    fn interleave_rotates_sorted_topics() {
        let mut cards = Cards {
            ids: Vec::new(),
            by_id: HashMap::new(),
        };
        for (id, topic) in [("a", "z"), ("b", "z"), ("c", "m"), ("d", "m"), ("e", "z")] {
            cards.insert(id.into(), vec![(s("topic"), s(topic))]);
        }
        let ids = ["a", "b", "c", "d", "e"].map(String::from).to_vec();
        assert_eq!(interleave(ids, &cards), ["c", "a", "d", "b", "e"]);
    }

    #[test]
    fn focus_follows_the_goal_kind() {
        let goal = |kind: &str| {
            Canon::Map(vec![
                (s("kind"), s(kind)),
                (s("topics"), Canon::List(vec![s("trees"), s("caching")])),
            ])
        };
        let learn = json::dumps(&focus(Some(&goal("learn"))).unwrap());
        assert!(learn.starts_with(r#"{"patterns": ["trees"], "card_topics": ["caching"], "activities": ["exercise", "lesson", "cards", "mistakes"]"#));
        assert!(json::dumps(&focus(None).unwrap())
            .ends_with(r#""why": "the default order (no upcoming goal yet)"}"#));
    }
}
