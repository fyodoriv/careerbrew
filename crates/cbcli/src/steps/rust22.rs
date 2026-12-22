//! Native CLI handlers owned by `rust-22` (see `steps/mod.rs`): the
//! exercise list, plus the cases of `check`, `sync` and `submit` that run
//! no learner or reference code.
//!
//! `exercises list` reads the exercise catalog (plain YAML in the repo, or
//! `CAREERBREW_EXERCISES`), the owner's attempts and the synced solved list.
//! It refuses on unreadable redaction terms, a plugin lock, a corporate machine
//! role, a catalog entry Python could list or format differently (a hidden
//! or non-file `*.yaml`, an order that is not a whole number, a text field
//! that is not text), and an attempt row Python would crash on.
//!
//! `exercises check` is served only when no reference solution would run:
//! an empty catalog, rows that each miss a required field (Python's
//! `validate` returns before it starts the child), or a missing file.
//! `exercises sync <slug>...` (no `--leetcode`, which reaches the network)
//! is served in a plaintext home with a pinned clock. `exercises submit` is
//! served only for a missing solution file or an unknown exercise id; a
//! known id runs the learner's code in a limited child, left to Python.
//!
//! The small value helpers here are private copies of the ones in
//! `rust20.rs`: step modules may not share code outside their own file.
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust22.rs`.
pub const COMMANDS: &[&str] = &[
    "exercises.list",
    "exercises.check",
    "exercises.sync",
    "exercises.submit",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-22",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| serve(name, args, ctx)))
        .ok()
        .flatten()
}

fn serve(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if ctx.plugins_present() {
        return None;
    }
    let terms = ctx.say_terms()?;
    if name == "exercises.check" {
        return check(args, ctx, &terms);
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    personal(&vault)?;
    let out = match name {
        "exercises.list" => return list(&vault, &terms),
        "exercises.sync" => sync(args, &vault),
        "exercises.submit" => submit(args, ctx),
        _ => None,
    }?;
    super::said(out, &terms, super::Said::One)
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

fn text<'a>(value: &'a Canon, key: &str) -> Option<&'a str> {
    match get(value, key) {
        Some(Canon::Str(text)) => Some(text),
        _ => None,
    }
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

/// `exercises.exercises_dir()`: `CAREERBREW_EXERCISES` when set and not
/// empty, else the checkout's `knowledge/exercises`.
fn exercises_dir() -> Option<PathBuf> {
    match std::env::var("CAREERBREW_EXERCISES") {
        Ok(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        Ok(_) | Err(std::env::VarError::NotPresent) => {
            let repo = match std::env::var("CAREERBREW_NATIVE_REPO") {
                Ok(repo) if repo.starts_with('/') => PathBuf::from(repo),
                Ok(_) => return None,
                Err(_) => Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../..")
                    .canonicalize()
                    .ok()?,
            };
            Some(repo.join("knowledge/exercises"))
        }
        Err(_) => None,
    }
}

/// One catalog row: order, pattern, difficulty, id.
struct Exercise {
    order: i64,
    pattern: String,
    difficulty: String,
    id: String,
}

/// `exercises.load()`: `sorted(dir.glob("*.yaml"))`, parsed, then a stable
/// sort by `order`.
fn load() -> Option<Vec<Exercise>> {
    let dir = exercises_dir()?;
    if !dir.is_dir() {
        return Some(Vec::new());
    }
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&dir).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        if !name.ends_with(".yaml") {
            continue;
        }
        if name.starts_with('.') || !entry.path().is_file() {
            return None;
        }
        names.push(name);
    }
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let raw = std::fs::read(dir.join(name)).ok()?;
        if raw.starts_with(careerbrew_vault::MAGIC) {
            return None;
        }
        let data = careerbrew_vault::json_yaml::yaml_read(&String::from_utf8(raw).ok()?).ok()?;
        if !plain_map(&data) {
            return None;
        }
        let order = match get(&data, "order")? {
            Canon::Int(order) => order.to_string().parse().ok()?,
            _ => return None,
        };
        out.push(Exercise {
            order,
            pattern: text(&data, "pattern")?.to_owned(),
            difficulty: text(&data, "difficulty")?.to_owned(),
            id: text(&data, "id")?.to_owned(),
        });
    }
    out.sort_by_key(|exercise| exercise.order);
    Some(out)
}

#[derive(Default)]
struct Status {
    attempts: usize,
    solved: bool,
    synced: bool,
}

fn is_number(value: &Canon) -> bool {
    matches!(value, Canon::Int(_)) || matches!(value, Canon::Float(f) if f.is_finite())
}

/// `exercises.status()`, the part the list prints: attempts, solved, synced.
fn status(vault: &careerbrew_vault::transfer::Context) -> Option<BTreeMap<String, Status>> {
    let store = vault.store();
    let mut out: BTreeMap<String, Status> = BTreeMap::new();
    let synced = store
        .read_json(
            &vault.root.join("tutor/synced-solved.json"),
            Canon::Null,
            false,
        )
        .ok()?;
    let synced = match &synced {
        Canon::Null => Vec::new(),
        Canon::List(items) if items.is_empty() => Vec::new(),
        Canon::Map(pairs) if pairs.is_empty() => Vec::new(),
        data if plain_map(data) => match get(data, "exercises") {
            None => Vec::new(),
            Some(Canon::List(items)) => items
                .iter()
                .map(|item| match item {
                    Canon::Str(id) => Some(id.clone()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?,
            Some(_) => return None,
        },
        _ => return None,
    };
    let rows = store
        .read_jsonl(&vault.root.join("tutor/exercise-attempts.jsonl"), false)
        .ok()?;
    for row in &rows {
        if !plain_map(row) {
            return None;
        }
        let id = text(row, "exercise")?;
        if !get(row, "score").is_some_and(is_number) {
            return None;
        }
        let correct = match get(row, "correct")? {
            Canon::Bool(correct) => *correct,
            _ => return None,
        };
        match get(row, "seconds") {
            None | Some(Canon::Null) => {}
            Some(seconds) if is_number(seconds) => {}
            Some(_) => return None,
        }
        let entry = out.entry(id.to_owned()).or_default();
        entry.attempts += 1;
        entry.solved |= correct;
    }
    for id in synced {
        out.entry(id).or_default().synced = true;
    }
    Some(out)
}

fn list(vault: &careerbrew_vault::transfer::Context, terms: &[String]) -> Option<Outcome> {
    let status = status(vault)?;
    let mut out = String::new();
    for exercise in load()? {
        let mark = match status.get(&exercise.id) {
            Some(s) if s.solved => "solved".to_owned(),
            Some(s) if s.synced => "synced".to_owned(),
            Some(s) if s.attempts > 0 => format!("{} tries", s.attempts),
            _ => String::new(),
        };
        let row = format!(
            "{:>3}  {:<24} {:<6} {:<36} {mark}",
            exercise.order, exercise.pattern, exercise.difficulty, exercise.id
        );
        out.push_str(&super::say_text(&row, terms));
    }
    Some(Outcome {
        stdout: out,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// `exercises.REQUIRED`, in Python's order.
const REQUIRED: &[&str] = &[
    "id",
    "order",
    "pattern",
    "difficulty",
    "title",
    "statement",
    "function",
    "signature",
    "tests",
    "solution",
    "hints",
    "lesson",
];

/// `exercises.load()` as raw rows: every catalog file a plain mapping with
/// a whole-number `order`, stably sorted by it.
fn load_maps() -> Option<Vec<Canon>> {
    let dir = exercises_dir()?;
    if !dir.is_dir() {
        return Some(Vec::new());
    }
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&dir).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        if !name.ends_with(".yaml") {
            continue;
        }
        if name.starts_with('.') || !entry.path().is_file() {
            return None;
        }
        names.push(name);
    }
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let raw = std::fs::read(dir.join(name)).ok()?;
        if raw.starts_with(careerbrew_vault::MAGIC) || raw.contains(&b'\r') {
            return None;
        }
        let data = careerbrew_vault::json_yaml::yaml_read(&String::from_utf8(raw).ok()?).ok()?;
        if !plain_map(&data) {
            return None;
        }
        let order: i64 = match get(&data, "order")? {
            Canon::Int(order) => order.to_string().parse().ok()?,
            _ => return None,
        };
        out.push((order, data));
    }
    out.sort_by_key(|(order, _)| *order);
    Some(out.into_iter().map(|(_, data)| data).collect())
}

/// `str(e.get("id"))` for the values this prints the way Python does.
fn id_text(row: &Canon) -> Option<String> {
    match get(row, "id") {
        None | Some(Canon::Null) => Some("None".to_owned()),
        Some(Canon::Str(id)) => Some(id.clone()),
        Some(Canon::Int(id)) => Some(id.to_string()),
        Some(_) => None,
    }
}

/// `validate(e)` when it stops at missing fields; None when every field is
/// there (the reference solution would run in a child).
fn missing(row: &Canon) -> Option<Vec<String>> {
    let found: Vec<String> = REQUIRED
        .iter()
        .filter(|key| get(row, key).is_none())
        .map(|key| format!("missing {key}"))
        .collect();
    (!found.is_empty()).then_some(found)
}

/// Printable ASCII with no quote or backslash: `repr` shows it in single
/// quotes, unchanged.
fn plain_ascii(text: &str) -> bool {
    text.bytes()
        .all(|b| (0x20..0x7f).contains(&b) && b != b'\'' && b != b'\\')
}

/// A path `pathlib.Path` prints exactly as typed.
fn plain_path(path: &str) -> bool {
    !path.is_empty()
        && plain_ascii(path)
        && (path == "/" || !path.ends_with('/'))
        && !path.contains("//")
        && path.split('/').all(|part| part != ".")
}

enum Read {
    Text,
    /// The `FileNotFoundError` message `cli.main` prints.
    Missing(String),
}

/// `Path(path).read_text(encoding="utf-8")`: readable text, the
/// missing-file error, or None for any other outcome.
fn read_file(path: &str) -> Option<(Read, String)> {
    if !plain_path(path) {
        return None;
    }
    match std::fs::read(path) {
        Ok(bytes) if !bytes.contains(&b'\r') => {
            String::from_utf8(bytes).ok().map(|text| (Read::Text, text))
        }
        Ok(_) => None,
        Err(e) if e.raw_os_error() == Some(2) => Some((
            Read::Missing(format!("[Errno 2] No such file or directory: '{path}'")),
            String::new(),
        )),
        Err(_) => None,
    }
}

fn quote(text: &str) -> String {
    let mut out = String::new();
    crate::render::py_string(text, &mut out);
    out
}

/// One `events.emit` row; each value is already a JSON token. A private
/// copy of `rust10::work::emit`.
fn emit(ctx: &Ctx, event: &str, fields: &[(&str, String)]) {
    use std::io::Write;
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

/// `cli.main` on a caught error: `error: <message>`, exit 2, one
/// `cli.error` row and no `cli.run` row.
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

fn done(lines: &[String], code: i32) -> Option<Outcome> {
    let mut stdout = String::new();
    for line in lines {
        stdout.push_str(line);
        stdout.push('\n');
    }
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

/// `cmd_exercises_check`, for the cases no reference solution runs in.
fn check(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let mut problems = Vec::new();
    let n = match args.text("file") {
        Some(file) if !file.is_empty() => {
            let (read, text) = read_file(file)?;
            if let Read::Missing(message) = read {
                let out = cli_error(ctx, "exercises.check", "filenotfounderror", &message)?;
                return super::said(out, terms, super::Said::One);
            }
            let data = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
            let rows = match data {
                Canon::List(items) => items,
                other => vec![other],
            };
            for row in &rows {
                if !plain_map(row) {
                    return None;
                }
                let id = id_text(row)?;
                problems.extend(missing(row)?.into_iter().map(|p| format!("{id}: {p}")));
            }
            rows.len()
        }
        Some(_) | None => {
            let rows = load_maps()?;
            let mut ids: Vec<Option<String>> = Vec::new();
            let mut orders: Vec<String> = Vec::new();
            for row in &rows {
                let id = match get(row, "id") {
                    None | Some(Canon::Null) => None,
                    Some(Canon::Str(id)) => Some(id.clone()),
                    Some(_) => return None,
                };
                let order = match get(row, "order")? {
                    Canon::Int(order) => order.to_string(),
                    _ => return None,
                };
                let shown = id.clone().unwrap_or_else(|| "None".to_owned());
                if ids.contains(&id) {
                    problems.push(format!("{shown}: duplicate id"));
                }
                if orders.contains(&order) {
                    problems.push(format!("{shown}: duplicate order {order}"));
                }
                ids.push(id);
                orders.push(order);
                problems.extend(missing(row)?.into_iter().map(|p| format!("{shown}: {p}")));
            }
            rows.len()
        }
    };
    let code = i32::from(!problems.is_empty());
    let summary = format!("exercises: {n} checked, {} problem(s)", problems.len());
    problems.push(summary);
    let mut out = done(&[], code)?;
    out.stdout = problems
        .iter()
        .map(|problem| super::say_text(problem, terms))
        .collect();
    Some(out)
}

/// A stamp `YYYY-MM-DDTHH:MM:SS` with an optional `+HH:MM`/`-HH:MM`
/// offset, which `fromisoformat` and the domain crates read alike.
fn pinned_ok(text: &str) -> bool {
    let b = text.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    let base = b.len() >= 19
        && (0..4).all(digit)
        && b[4] == b'-'
        && (5..7).all(digit)
        && b[7] == b'-'
        && (8..10).all(digit)
        && b[10] == b'T'
        && (11..13).all(digit)
        && b[13] == b':'
        && (14..16).all(digit)
        && b[16] == b':'
        && (17..19).all(digit)
        && b[17] <= b'5';
    base && match b.len() {
        19 => true,
        25 => {
            (b[19] == b'+' || b[19] == b'-')
                && (20..22).all(digit)
                && b[22] == b':'
                && (23..25).all(digit)
        }
        _ => false,
    }
}

/// `calendar.now_utc().isoformat(timespec="seconds")` for a pinned clock;
/// None for the wall clock or a `timezone` setting the crates could read
/// another way.
fn pinned_utc(vault: &careerbrew_vault::transfer::Context) -> Option<String> {
    let pinned = std::env::var("CAREERBREW_NOW").ok()?;
    if !pinned_ok(&pinned) {
        return None;
    }
    let settings = vault
        .store()
        .read_yaml(&vault.root.join("settings.yaml"), Canon::Null, false)
        .ok()?;
    match &settings {
        Canon::Null => {}
        data if plain_map(data) => match get(data, "timezone") {
            None | Some(Canon::Null) => {}
            Some(Canon::Str(name)) if name.is_empty() => {}
            Some(Canon::Str(name)) if careerbrew_feed::local_zone().name() == name => {}
            Some(_) => return None,
        },
        _ => return None,
    }
    Some(
        careerbrew_feed::now_utc()
            .format("%Y-%m-%dT%H:%M:%S+00:00")
            .to_string(),
    )
}

/// Python truthiness for the values `x or {}` may see.
fn falsy(value: &Canon) -> bool {
    match value {
        Canon::Null => true,
        Canon::Bool(b) => !b,
        Canon::Int(n) => n.to_string() == "0",
        Canon::Float(f) => *f == 0.0,
        Canon::Str(s) => s.is_empty(),
        Canon::List(items) => items.is_empty(),
        Canon::Map(pairs) => pairs.is_empty(),
        Canon::Date(_) | Canon::DateTime(_) => false,
    }
}

/// `cmd_exercises_sync` without `--leetcode`: `exercises.mark_solved`.
fn sync(args: &Parsed, vault: &careerbrew_vault::transfer::Context) -> Option<Outcome> {
    match args.get("username") {
        crate::args::Value::Missing => {}
        crate::args::Value::Text(name) if name.is_empty() => {}
        _ => return None,
    }
    let store = vault.store();
    // A sealed write differs on every run; leave it to Python.
    if store.encryption_enabled() {
        return None;
    }
    let at = pinned_utc(vault)?;
    mark_solved(vault, args.list("solved"), at, "manual")
}

fn mark_solved(
    vault: &careerbrew_vault::transfer::Context,
    solved: &[String],
    at: String,
    source: &str,
) -> Option<Outcome> {
    let store = vault.store();
    let rows = load_maps()?;
    // `{e.get("leetcode"): e["id"] ...} | {e["id"]: e["id"] ...}`
    let mut by_slug: BTreeMap<String, String> = BTreeMap::new();
    let mut ids = Vec::new();
    for row in &rows {
        let id = text(row, "id")?.to_owned();
        match get(row, "leetcode") {
            None => {}
            Some(Canon::Str(slug)) if !slug.is_empty() => {
                by_slug.insert(slug.clone(), id.clone());
            }
            Some(value) if falsy(value) => {}
            Some(_) => return None,
        }
        ids.push(id);
    }
    for id in ids {
        by_slug.insert(id.clone(), id);
    }
    let path = vault.root.join("tutor/synced-solved.json");
    let data = store.read_json(&path, Canon::Map(Vec::new()), false).ok()?;
    let mut have: BTreeSet<String> = BTreeSet::new();
    if !falsy(&data) {
        if !plain_map(&data) {
            return None;
        }
        match get(&data, "exercises") {
            None => {}
            Some(Canon::List(items)) => {
                for item in items {
                    let Canon::Str(id) = item else {
                        return None;
                    };
                    have.insert(id.clone());
                }
            }
            Some(_) => return None,
        }
    }
    let matched: BTreeSet<String> = solved
        .iter()
        .filter_map(|slug| by_slug.get(slug).cloned())
        .collect();
    let unknown = solved.iter().filter(|s| !by_slug.contains_key(*s)).count();
    let new = matched.difference(&have).count();
    let all: BTreeSet<String> = have.union(&matched).cloned().collect();
    let total = all.len();
    let value = Canon::Map(vec![
        (
            Canon::Str("exercises".to_owned()),
            Canon::List(all.into_iter().map(Canon::Str).collect()),
        ),
        (
            Canon::Str("source".to_owned()),
            Canon::Str(source.to_owned()),
        ),
        (Canon::Str("at".to_owned()), Canon::Str(at)),
    ]);
    store.write_json(&path, &value).ok()?;
    if source == "leetcode" {
        let _ = careerbrew_tutor::emit(
            &vault.root,
            "exercise.sync",
            vec![
                ("status", Canon::Str("ok".into())),
                ("items", Canon::Int(matched.len().into())),
            ],
        );
    }
    let tail = if unknown > 0 {
        format!(" · not in the curriculum: {unknown}")
    } else {
        String::new()
    };
    done(
        &[format!(
            "marked solved: {} exercise(s) ({new} new; {total} total){tail}",
            matched.len()
        )],
        0,
    )
}

/// `cmd_exercises_submit` up to the point where the learner's code would
/// run: a missing file, or an id the catalog does not hold.
fn submit(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let id = args.text("id")?;
    let file = args.text("file")?;
    if let (Read::Missing(message), _) = read_file(file)? {
        return cli_error(ctx, "exercises.submit", "filenotfounderror", &message);
    }
    for row in load_maps()? {
        match get(&row, "id")? {
            Canon::Str(known) if known == id => return None,
            Canon::Str(_) => {}
            _ => return None,
        }
    }
    if !plain_ascii(id) {
        return None;
    }
    cli_error(
        ctx,
        "exercises.submit",
        "keyerror",
        &format!("'unknown exercise {id}'"),
    )
}

/// Component entry points for measuring the remaining CLI cases. The released
/// dispatcher above stays on its verified subset until closure measurements.
pub fn sync_profile(username: &str) -> Option<Outcome> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    personal(&vault)?;
    let profile = match careerbrew_sources::leetcode::read(username) {
        Ok(profile) => profile,
        Err(e) if e.class == "ValueError" => return done(&[e.message], 1),
        Err(e) => {
            let message = format!("LeetCode is unreachable from this machine ({}); nothing changed. Check the network and try again.", e.class);
            return done(&[message], 1);
        }
    };
    let result = mark_solved(
        &vault,
        &profile.slugs,
        careerbrew_teacher::stamp(&vault.root),
        "leetcode",
    )?;
    if profile.slugs.is_empty() {
        let count = profile
            .total
            .filter(|&n| n > 0)
            .map(|n| format!(" (your profile shows {n} solved)"))
            .unwrap_or_default();
        return done(&[format!("LeetCode returned no recent accepted submissions{count}. LeetCode only lists recent solves, and only when the profile shows them; mark older ones with `careerbrew exercises sync <slug> ...`.")],0);
    }
    Some(result)
}

pub fn submit_practice(
    ctx: &careerbrew_teacher::Ctx,
    id: &str,
    code: &str,
    seconds: Option<i64>,
) -> careerbrew_teacher::Result<Outcome> {
    let vault = careerbrew_vault::transfer::Context::from_env()
        .map_err(|_| careerbrew_teacher::err("RuntimeError", "cannot open practice store"))?;
    if vault.root != ctx.root || personal(&vault).is_none() {
        return Err(careerbrew_teacher::err("PermissionError", "personal-only"));
    }
    let result = careerbrew_teacher::seams::submit(ctx, id, code, seconds, 0)?;
    let g = &result["grade"];
    let mut summary = format!(
        "{}/{} tests · score {}",
        g["passed"], g["total"], g["score"]
    );
    if let Some(expected) = g["complexity"]["expected"].as_str() {
        let verdict = if g["complexity"]["ok"] == true {
            "ok"
        } else {
            "too slow"
        };
        summary.push_str(&format!(" · complexity {expected}: {verdict}"));
    }
    let mut lines = vec![summary];
    if let Some(error) = result["error"].as_str().filter(|s| !s.is_empty()) {
        lines.push(format!("error: {error}"))
    }
    for m in result["mistakes"].as_array().into_iter().flatten() {
        let repeat = if m["repeat"] == true { "repeat " } else { "" };
        lines.push(format!(
            "{repeat}mistake ({}): {}",
            m["kind"].as_str().unwrap_or_default(),
            m["tip"].as_str().unwrap_or_default()
        ));
    }
    Ok(done(&lines, i32::from(g["correct"] != true)).expect("rendered outcome"))
}
