//! Native CLI handlers owned by `rust-22` (see `steps/mod.rs`): the
//! exercise list, plus the cases of `check`, `sync` and `submit` that run
//! no learner or reference code.
//!
//! `exercises list` reads the exercise catalog (plain YAML in the repo, or
//! `CAREERBREW_EXERCISES`), the owner's attempts and the synced solved list.
//! It refuses on unreadable redaction terms, a catalog entry Python could list or format differently (a hidden
//! or non-file `*.yaml`, an order that is not a whole number, a text field
//! that is not text), and an attempt row Python would crash on.
//!
//! `exercises check` and `exercises submit` run the reference or the
//! learner's code with the checkout's Python. `exercises sync` marks the
//! given exercises, or what a public LeetCode profile solved. Each refuses
//! before its first write. On a corporate machine `sync` and `submit` print
//! the role refusal, and `list` answers as anywhere.
//!
//! The small value helpers here are private copies of the ones in
//! `rust20.rs`: step modules may not share code outside their own file.
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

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
    let terms = ctx.say_terms()?;
    if name == "exercises.check" {
        return check(args, ctx, &terms);
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    // `exercises list` reads no machine role; `sync` and `submit` guard the
    // `jobs` group before they read anything else.
    if name == "exercises.list" {
        if let Some(number) = args.text("number") {
            let prompt = careerbrew_teacher::seams::numbered_prompt(&exercises_dir()?, number);
            return Some(Outcome {
                code: if prompt.is_some() { 0 } else { 2 },
                stdout: super::say_text(
                    prompt
                        .as_deref()
                        .unwrap_or("Unknown exercise number. See careerbrew exercises list."),
                    &terms,
                ),
                stderr: String::new(),
                emit_event: true,
            });
        }
        return list(&vault, &terms);
    }
    if corporate(&vault)? {
        return ctx.python_error(name, "roleerror", WORK_MACHINE);
    }
    let out = match name {
        "exercises.sync" => sync(args, &vault),
        "exercises.submit" => return submit(args, ctx, &vault, &terms),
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

/// `machine.guard_decision` for the `jobs` group.
const WORK_MACHINE: &str = "`jobs` is personal-only and this machine's role is corporate. Run it on your personal machine (job-hunt data never goes on employer hardware).";

/// A corporate machine role, or a machine file this cannot read the way
/// Python does: the component entry points leave both to Python.
fn personal(vault: &careerbrew_vault::transfer::Context) -> Option<()> {
    (!corporate(vault)?).then_some(())
}

/// Whether the machine role is corporate; None for a machine file this
/// cannot read the way Python does.
fn corporate(vault: &careerbrew_vault::transfer::Context) -> Option<bool> {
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
        Some(Canon::Str(role)) => Some(role == "corporate"),
        None => Some(false),
        Some(_) => None,
    }
}

/// The checkout whose exercises and Python these commands use.
fn checkout() -> Option<PathBuf> {
    match std::env::var("CAREERBREW_NATIVE_REPO") {
        Ok(repo) if repo.starts_with('/') => Some(PathBuf::from(repo)),
        Ok(_) => None,
        Err(_) => careerbrew_vault::checkout::program().canonicalize().ok(),
    }
}

/// `exercises.exercises_dir()`: `CAREERBREW_EXERCISES` when set and not
/// empty, else the checkout's `knowledge/exercises`.
fn exercises_dir() -> Option<PathBuf> {
    match std::env::var("CAREERBREW_EXERCISES") {
        Ok(dir) if !dir.is_empty() => Some(PathBuf::from(dir)),
        Ok(_) | Err(std::env::VarError::NotPresent) => {
            Some(checkout()?.join("knowledge/exercises"))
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

/// `str(pathlib.PurePosixPath(path))`: no `.` part and no doubled or final
/// slash. Exactly two leading slashes stay.
fn pure_path(path: &str) -> String {
    let root = match path.len() - path.trim_start_matches('/').len() {
        0 => "",
        2 => "//",
        _ => "/",
    };
    let parts: Vec<&str> = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    match format!("{root}{}", parts.join("/")) {
        empty if empty.is_empty() => ".".to_owned(),
        out => out,
    }
}

/// Text whose `repr` is the text between single quotes: no quote, backslash
/// or character that `repr` escapes. Outside ASCII this takes letters,
/// digits and combining accents only.
fn plain_repr(text: &str) -> bool {
    text.chars().all(|c| match c {
        '\'' | '\\' => false,
        ' '..='~' => true,
        '\u{300}'..='\u{36f}' => true,
        _ => !c.is_ascii() && c.is_alphanumeric(),
    })
}

enum Read {
    Text,
    /// The `FileNotFoundError` message `cli.main` prints.
    Missing(String),
}

/// `Path(path).read_text(encoding="utf-8")`: readable text, the
/// missing-file error, or None for any other outcome.
fn read_file(path: &str) -> Option<(Read, String)> {
    let path = pure_path(path);
    match std::fs::read(&path) {
        // Text mode reads every line ending as a line feed.
        Ok(bytes) => String::from_utf8(bytes)
            .ok()
            .map(|text| (Read::Text, text.replace("\r\n", "\n").replace('\r', "\n"))),
        Err(e) if e.raw_os_error() == Some(2) && plain_repr(&path) => Some((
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

/// The answer of a practice command on a machine with no Python 3.
fn no_python() -> Option<Outcome> {
    let line = format!(
        "error: {}",
        careerbrew_exercises::runner::NO_PRACTICE_PYTHON
    );
    done(&[line], 1)
}

/// `validate(e)`: the fields, then the reference solution's own run.
fn problems_of(
    language: &careerbrew_exercises::runner::Language,
    row: &Canon,
) -> Option<Vec<String>> {
    careerbrew_exercises::runner::validate(language, &careerbrew_setup::value::from_canon(row)).ok()
}

/// `cmd_exercises_check`.
fn check(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let file = args.text("file").filter(|file| !file.is_empty());
    let mut rows = Vec::new();
    if let Some(file) = file {
        let (read, text) = read_file(file)?;
        if let Read::Missing(message) = read {
            let out = cli_error(ctx, "exercises.check", "filenotfounderror", &message)?;
            return super::said(out, terms, super::Said::One);
        }
        rows = match careerbrew_vault::json_yaml::yaml_read(&text).ok()? {
            Canon::List(items) => items,
            other => vec![other],
        };
    }
    let Some(runner) = careerbrew_web::teach_view::practice_runner(&checkout()?) else {
        return no_python();
    };
    let language = runner.language().ok()?;
    let mut problems = Vec::new();
    if file.is_some() {
        for row in &rows {
            if !plain_map(row) {
                return None;
            }
            let id = id_text(row)?;
            let found = problems_of(&language, row)?;
            problems.extend(found.into_iter().map(|p| format!("{id}: {p}")));
        }
    } else {
        rows = load_maps()?;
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
            let found = problems_of(&language, row)?;
            problems.extend(found.into_iter().map(|p| format!("{shown}: {p}")));
        }
    }
    let code = i32::from(!problems.is_empty());
    let summary = format!(
        "exercises: {} checked, {} problem(s)",
        rows.len(),
        problems.len()
    );
    problems.push(summary);
    let mut out = done(&[], code)?;
    out.stdout = problems
        .iter()
        .map(|problem| super::say_text(problem, terms))
        .collect();
    Some(out)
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

/// `cmd_exercises_sync`: `exercises.sync_leetcode` with `--leetcode`, else
/// `exercises.mark_solved`.
fn sync(args: &Parsed, vault: &careerbrew_vault::transfer::Context) -> Option<Outcome> {
    match args.get("username") {
        crate::args::Value::Missing => {}
        crate::args::Value::Text(name) if name.is_empty() => {}
        crate::args::Value::Text(name) => return sync_profile(name),
        _ => return None,
    }
    let at = careerbrew_teacher::stamp(&vault.root);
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

/// `cmd_exercises_submit`: a missing file, an unknown id, or one graded run.
fn submit(
    args: &Parsed,
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    terms: &[String],
) -> Option<Outcome> {
    let id = args.text("id")?;
    let file = args.text("file")?;
    let (read, code) = read_file(file)?;
    if let Read::Missing(message) = read {
        let out = cli_error(ctx, "exercises.submit", "filenotfounderror", &message)?;
        return super::said(out, terms, super::Said::One);
    }
    let mut known = false;
    for row in load_maps()? {
        match get(&row, "id")? {
            Canon::Str(other) => known |= other == id,
            _ => return None,
        }
    }
    if !known {
        if !plain_repr(id) {
            return None;
        }
        let out = cli_error(
            ctx,
            "exercises.submit",
            "keyerror",
            &format!("'unknown exercise {id}'"),
        )?;
        return super::said(out, terms, super::Said::One);
    }
    let repo = checkout()?;
    let public = repo.join("knowledge/cards");
    if careerbrew_web::teach_view::practice_runner(&repo).is_none() {
        return no_python();
    }
    let teacher = careerbrew_web::teach_view::practice_ctx(vault, repo, public)?;
    let seconds = args.int("seconds");
    match practice(&teacher, id, &code, seconds) {
        Ok((lines, exit)) => {
            let mut out = done(&[], exit)?;
            out.stdout = lines
                .iter()
                .map(|line| super::say_text(line, terms))
                .collect();
            Some(out)
        }
        // The interpreter failed before the attempt was written.
        Err(error) if error.class == "RuntimeError" => None,
        Err(_) => done(
            &["error: could not finish the exercise. Check `careerbrew exercises list` before trying again.".to_owned()],
            1,
        ),
    }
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
    let (lines, code) = practice(ctx, id, code, seconds)?;
    Ok(done(&lines, code).expect("rendered outcome"))
}

/// One graded run: the lines Python says, and its exit code.
fn practice(
    ctx: &careerbrew_teacher::Ctx,
    id: &str,
    code: &str,
    seconds: Option<i64>,
) -> careerbrew_teacher::Result<(Vec<String>, i32)> {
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
    if g["style_checked"] == false {
        summary.push_str(" · Style: Not checked");
    }
    let mut lines = vec![summary];
    if let Some(warning) = g["readability_warning"].as_str() {
        lines.push(warning.to_owned());
    }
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
    Ok((lines, i32::from(g["correct"] != true)))
}
