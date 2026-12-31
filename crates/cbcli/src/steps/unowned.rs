//! Native CLI handlers owned by `unowned` (see `steps/mod.rs`): the run
//! page readers (`report latest`, `report list`) and the data folder
//! commands (`data encrypt`, `data decrypt`, `data show`), and the outcome
//! review (`review`) in a data folder that holds no outcome data yet.
//!
//! Each handler refuses (exit 64, Python runs it) before any write when a
//! case could differ from Python:
//! - a business grant on data show, or unreadable redaction terms;
//! - a run page summary Python would read, sort or print differently (an
//!   unsure JSON form, a duplicate key, a number Python re-spells, a tie in
//!   the sort, a missing field Python would crash on);
//! - a path Python's `pathlib` would print differently, a symlink in the
//!   data folder, a replay checkout, or a backup key this module cannot
//!   prove usable;
//! - non-ASCII output when stdout may not be UTF-8 in Python.
use super::Ctx;
use crate::args::Parsed;
use crate::registry::Json;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_unowned.rs`.
pub const COMMANDS: &[&str] = &[
    "report.latest",
    "report.list",
    "data.encrypt",
    "data.decrypt",
    "data.show",
    "report.public",
    "data.set",
    "review",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "unowned",
    commands: COMMANDS,
    run,
};

/// The sentence for a public export that cannot be built.
pub const PUBLIC_REFUSED: &str = "check that --out is not another user's ~ folder and that the .metrics files and saved report pages hold only what careerbrew wrote.";

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    // `data set` uses `print`. Confirmed `data decrypt` redacts its output.
    if name == "data.set" {
        return data_set(args, ctx);
    }
    if name == "data.decrypt" && args.flag("yes") {
        return data_decrypt(args, ctx);
    }
    let terms = ctx.say_terms()?;
    let result = match name {
        "report.public" => report_public(args, ctx, &terms).or_else(|| {
            Some(Outcome {
                stdout: format!("public export refused: {PUBLIC_REFUSED}\n"),
                stderr: String::new(),
                code: 1,
                emit_event: true,
            })
        }),
        "report.latest" => report_latest(args, ctx, &terms),
        "report.list" => report_list(args, ctx, &terms),
        "data.encrypt" => data_encrypt(ctx),
        "data.decrypt" => data_decrypt(args, ctx),
        "data.show" => data_show(args, ctx),
        "review" => review(args, ctx, &terms),
        _ => None,
    }?;
    if name == "report.public" && result.code == 0 {
        // JSON and the paths written are separate say calls.
        return Some(result);
    }
    let how = match name {
        "data.show" if args.flag("keys") && result.code == 0 => super::Said::Lines,
        "review" => super::Said::Lines,
        _ => super::Said::One,
    };
    super::said(result, &terms, how)
}

pub(super) fn ok(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

/// True when `pathlib.Path` prints `path` unchanged.
fn plain_path(path: &str) -> bool {
    !(path.is_empty()
        || path.contains("//")
        || path.contains("/./")
        || path.starts_with("./")
        || path.ends_with("/.")
        || (path.len() > 1 && path.ends_with('/'))
        || path == ".")
}

pub(super) use careerbrew_teacher::interview::extra_knowledge_named as knowledge_changed;

/// True when Python's stdout encodes UTF-8: no `PYTHONIOENCODING`, and a
/// UTF-8 or C/POSIX (coerced to UTF-8) locale, or UTF-8 mode on.
pub(super) fn utf8_stdout() -> bool {
    let get = |key: &str| std::env::var(key).ok().filter(|v| !v.is_empty());
    if get("PYTHONIOENCODING").is_some() {
        return false;
    }
    match get("PYTHONUTF8").as_deref() {
        Some("1") => return true,
        Some(_) => return false,
        None => {}
    }
    let locale = get("LC_ALL")
        .or_else(|| get("LC_CTYPE"))
        .or_else(|| get("LANG"));
    match locale {
        None => true,
        Some(value) => {
            let lower = value.to_ascii_lowercase();
            value == "C" || value == "POSIX" || lower.contains("utf-8") || lower.contains("utf8")
        }
    }
}

/// The printed text, or None when Python could print it differently.
pub(super) fn printable(text: String) -> Option<String> {
    (text.is_ascii() || utf8_stdout()).then_some(text)
}

pub(super) struct NowClock;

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

/// `events.emit(event, status=..., items=...)`; a failed log write is
/// ignored, as Python's command output is already decided.
fn emit(root: &Path, event: &str, status: &str, items: Option<usize>) {
    let mut fields = vec![(Canon::Str("status".into()), Canon::Str(status.into()))];
    if let Some(items) = items {
        fields.push((
            Canon::Str("items".into()),
            Canon::Int((items as u64).into()),
        ));
    }
    let _ = careerbrew_vault::events::emit(
        root,
        std::env::var("CAREERBREW_EVENTS").ok().as_deref(),
        event,
        &Canon::Map(fields),
        &NowClock,
    );
}

// ---------- run pages (`report.py`) ----------

const NO_PAGES: &str = "no run pages yet: run scripts/checkup.sh, `careerbrew`, or `careerbrew review` (the run_pages setting must be on)";

fn no_pages_text(ctx: &Ctx) -> &'static str {
    let settings = super::rust18::peek_map_yaml(&ctx.root.join("settings.yaml"));
    if settings
        .as_ref()
        .and_then(|map| map.get("run_pages"))
        .and_then(serde_json::Value::as_bool)
        == Some(false)
    {
        "no run pages yet: run `careerbrew review` to make a page. Pages are off, so first run `careerbrew config set run_pages true`."
    } else {
        "no run pages yet: run `careerbrew review` to make a page."
    }
}

fn digits(text: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

/// `^[a-z][a-z0-9-]{0,30}$` on an ASCII string.
fn run_word(text: &str) -> bool {
    let bytes = text.as_bytes();
    (1..=31).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes[1..]
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// `report.ID_RE`: `^[a-z][a-z0-9-]{0,30}-\d{8}-\d{6}(?:-\d{1,9})?$`, for
/// an ASCII stem with no control character (so `$` cannot match before a
/// trailing newline).
fn page_id(stem: &str) -> bool {
    let base = |text: &str| -> bool {
        // <word>-<8 digits>-<6 digits>
        let Some((head, six)) = text.rsplit_once('-') else {
            return false;
        };
        let Some((word, eight)) = head.rsplit_once('-') else {
            return false;
        };
        digits(six, 6, 6) && digits(eight, 8, 8) && run_word(word)
    };
    if base(stem) {
        return true;
    }
    match stem.rsplit_once('-') {
        Some((head, tail)) => digits(tail, 1, 9) && base(head),
        None => false,
    }
}

/// True when no string in `text` holds a raw control character, which
/// Python's strict `json.loads` rejects and the registry reader accepts.
fn strict_strings(text: &str) -> bool {
    let mut in_string = false;
    let mut escaped = false;
    for byte in text.bytes() {
        if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            } else if byte < 0x20 {
                return false;
            }
        } else if byte == b'"' {
            in_string = true;
        }
    }
    !in_string
}

/// True when Python's `json.dumps(json.loads(text))` spells the number as
/// `text`: a plain int, or a float in the range `repr` writes without an
/// exponent and in its shortest form.
fn python_number(text: &str) -> bool {
    let body = text.strip_prefix('-').unwrap_or(text);
    let int_part = body.split('.').next().unwrap_or("");
    let plain_int = int_part == "0"
        || (!int_part.is_empty() && !int_part.starts_with('0') && digits(int_part, 1, 300));
    if !plain_int {
        return false;
    }
    match body.split_once('.') {
        None => text != "-0",
        Some((_, frac)) => {
            if frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
            let Ok(value) = text.parse::<f64>() else {
                return false;
            };
            let size = value.abs();
            if !value.is_finite() || size >= 1e16 || (size != 0.0 && size < 1e-4) {
                return false;
            }
            let mut repr = format!("{value}");
            if !repr.contains('.') {
                repr.push_str(".0");
            }
            repr == text
        }
    }
}

/// True for a value Python reads and writes back the same way: canonical
/// numbers and no duplicate object keys.
fn round_trips(value: &Json) -> bool {
    match value {
        Json::Number(text) => python_number(text),
        Json::Array(items) => items.iter().all(round_trips),
        Json::Object(pairs) => pairs.iter().enumerate().all(|(i, (key, item))| {
            !pairs[..i].iter().any(|(other, _)| other == key) && round_trips(item)
        }),
        _ => true,
    }
}

pub(crate) struct Summary {
    pub(crate) json: Json,
    pub(crate) seq: i64,
    pub(crate) at: String,
}

impl Summary {
    pub(crate) fn get(&self, key: &str) -> Option<&Json> {
        self.json.get(key)
    }
}

/// `report.all_summaries()`: every kept summary, newest first. None when
/// Python could read, keep or order one differently.
pub(crate) fn summaries(folder: &Path) -> Option<Vec<Summary>> {
    read_summaries(folder, false, |value| match value {
        Json::Number(text) => text.parse().ok(),
        _ => None,
    })
}

pub(super) fn summaries_with_seq(
    folder: &Path,
    read_seq: impl Fn(&Json) -> Option<i64>,
) -> Option<Vec<Summary>> {
    // Collection must reject ambiguous names before a source can run.
    // Start and checkup only inspect files with a recognized report ID.
    read_summaries(folder, true, read_seq)
}

fn read_summaries(
    folder: &Path,
    collecting: bool,
    read_seq: impl Fn(&Json) -> Option<i64>,
) -> Option<Vec<Summary>> {
    let mut rows = Vec::new();
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(rows),
        Err(_) => return None,
    };
    for entry in entries {
        let entry = entry.ok()?;
        let name = entry.file_name();
        if collecting {
            let text = name.to_str()?;
            if text.to_ascii_lowercase().ends_with(".json")
                && (!text.is_ascii() || !text.ends_with(".json") || text.bytes().any(|b| b < 0x20))
            {
                return None;
            }
        }
        let Some(stem) = name.to_str().and_then(|name| name.strip_suffix(".json")) else {
            continue;
        };
        if !page_id(stem) {
            continue;
        }
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path).ok()?;
        if !meta.is_file() {
            return None;
        }
        let bytes = std::fs::read(&path).ok()?;
        if careerbrew_reports::python_skips_json(&bytes) {
            continue;
        }
        let text = String::from_utf8(bytes).ok()?;
        if !strict_strings(&text) {
            return None;
        }
        let Json::Object(mut pairs) = crate::registry::parse(&text).ok()? else {
            return None;
        };
        if !round_trips(&Json::Object(pairs.clone())) {
            return None;
        }
        // `{**json, "id": stem}`: a read id keeps its place.
        match pairs.iter_mut().find(|(key, _)| key == "id") {
            Some((_, value)) => *value = Json::Str(stem.to_owned()),
            None => pairs.push(("id".to_owned(), Json::Str(stem.to_owned()))),
        }
        let json = Json::Object(pairs);
        let seq = json.get("seq").map_or(Some(0), &read_seq)?;
        let at = match json.get("at") {
            None => String::new(),
            Some(Json::Str(text)) => text.clone(),
            Some(_) => return None,
        };
        rows.push(Summary { json, seq, at });
    }
    rows.sort_by(|a, b| (b.seq, &b.at).cmp(&(a.seq, &a.at)));
    // Python's sort is stable over the directory order; a tie would make
    // the order depend on it.
    if rows
        .windows(2)
        .any(|pair| pair[0].seq == pair[1].seq && pair[0].at == pair[1].at)
    {
        return None;
    }
    Some(rows)
}

/// The data root as Python prints it, or None when `pathlib` would fold it.
pub(super) fn shown_root(ctx: &Ctx) -> Option<String> {
    let root: PathBuf = ctx.root.components().collect();
    let text = root.to_str()?.to_owned();
    plain_path(&text).then_some(text)
}

/// `report.folder()`, created as Python creates it.
pub(super) fn reports_folder(ctx: &Ctx) -> PathBuf {
    ctx.root.join("out").join("reports")
}

fn text_of(value: Option<&Json>) -> Option<&str> {
    value.and_then(Json::as_str)
}

/// `x.get(key)` used as a truth value then printed: None for a falsy value,
/// the text for a non-empty string; any other type refuses (outer None).
fn optional_text(value: Option<&Json>) -> Option<Option<&str>> {
    match value {
        None | Some(Json::Null) => Some(None),
        Some(Json::Str(text)) if text.is_empty() => Some(None),
        Some(Json::Str(text)) => Some(Some(text)),
        Some(_) => None,
    }
}

fn items(value: Option<&Json>) -> Option<&[Json]> {
    value.and_then(Json::as_array)
}

// Hide a sensitive id before splitting it into words. The complete answer
// still goes through `said` after formatting, including newly joined words.
fn report_word(id: &str, terms: &[String]) -> String {
    let safe = careerbrew_policy::outputs::redact(id, terms);
    if safe == id && careerbrew_web::id_shaped(id) {
        careerbrew_web::label(id)
    } else {
        safe
    }
}

/// `report.text_lines(s)`.
fn text_lines(s: &Summary, terms: &[String]) -> Option<Vec<String>> {
    let run = text_of(s.get("run"))?;
    let head = match optional_text(s.get("headline"))? {
        Some(text) => format!("{text}; "),
        None => String::new(),
    };
    let done = items(s.get("done"))?;
    let blockers = items(s.get("blockers"))?;
    let next = items(s.get("next"))?;
    let mut out = vec![format!(
        "{}: {} at {}: {head}{} done, {} blocker(s), {} next action(s)",
        report_word(run, terms),
        report_word(text_of(s.get("status"))?, terms),
        text_of(s.get("at"))?,
        done.len(),
        blockers.len(),
        next.len()
    )];
    for d in done {
        let mut line = format!("done     {}", text_of(d.get("label"))?);
        if let Some(evidence) = optional_text(d.get("evidence"))? {
            line.push_str(&format!(": {evidence}"));
        }
        out.push(line);
    }
    for b in blockers {
        let mut line = format!(
            "blocker  {}: {}",
            text_of(b.get("label"))?,
            text_of(b.get("why"))?
        );
        if let Some(command) = optional_text(b.get("command"))? {
            line.push_str(&format!(" -> fix: {command}"));
        }
        out.push(line);
    }
    for (n, x) in next.iter().enumerate() {
        let mut line = format!("next {}. {}", n + 1, text_of(x.get("label"))?);
        if let Some(command) = optional_text(x.get("command"))? {
            line.push_str(&format!(" -> {command}"));
        }
        out.push(line);
    }
    Some(out)
}

fn report_list(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let top = args.int("top")?;
    let json = args.flag("json");
    let root = shown_root(ctx)?;
    let folder = reports_folder(ctx);
    let rows = summaries(&folder)?;
    // `rows[:top]`, a negative `top` counting from the end.
    let len = rows.len() as i64;
    let keep = if top >= 0 {
        top.min(len)
    } else {
        (len + top).max(0)
    } as usize;
    let rows = &rows[..keep];
    let mut out = String::new();
    if json {
        let array = Json::Array(rows.iter().map(|s| s.json.clone()).collect());
        out.push_str(&crate::render::py_dumps(&array));
        out.push('\n');
    } else {
        let names = rows
            .iter()
            .map(|s| {
                let id = text_of(s.get("id"))?;
                let name = text_of(s.get("run"))
                    .filter(|run| run_word(run))
                    .unwrap_or("report");
                Some(format!("{} [{id}]", report_word(name, terms)))
            })
            .collect::<Option<Vec<_>>>()?;
        let width = names.iter().map(String::len).max().unwrap_or(0);
        for (s, name) in rows.iter().zip(names) {
            out.push_str(&format!(
                "{name:<width$} {:<8} {} done, {} blocker(s), {} next\n",
                report_word(text_of(s.get("status"))?, terms),
                items(s.get("done"))?.len(),
                items(s.get("blockers"))?.len(),
                items(s.get("next"))?.len()
            ));
        }
        if rows.is_empty() {
            out.push_str(no_pages_text(ctx));
        } else {
            out.push_str(&format!(
                "{} run page(s) in {root}/out/reports; open one: careerbrew open --report <id>",
                rows.len()
            ));
        }
        out.push('\n');
    }
    let out = printable(out)?;
    std::fs::create_dir_all(&folder).ok()?;
    ok(out, 0)
}

fn report_latest(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let run = args.text("run");
    let json = args.flag("json");
    let root = shown_root(ctx)?;
    let folder = reports_folder(ctx);
    let rows = summaries(&folder)?;
    let found = rows.iter().find(|s| match run {
        None => true,
        Some(run) => text_of(s.get("run")) == Some(run),
    });
    let (out, code) = match found {
        None => {
            let mut have = Vec::new();
            for s in &rows {
                have.push(text_of(s.get("run"))?.to_owned());
            }
            have.sort();
            have.dedup();
            let line = match run {
                Some(run) if !run.is_empty() && !have.is_empty() => {
                    format!(
                        "no run page for {run} (runs with pages: {})",
                        have.join(", ")
                    )
                }
                _ if json => NO_PAGES.to_owned(),
                _ => no_pages_text(ctx).to_owned(),
            };
            (format!("{line}\n"), 1)
        }
        Some(s) if json => {
            let mut out = crate::render::py_dumps(&s.json);
            out.push('\n');
            (out, 0)
        }
        Some(s) => {
            let mut out = format!("page: {root}/out/reports/{}.html\n", text_of(s.get("id"))?);
            for line in text_lines(s, terms)? {
                out.push_str(&line);
                out.push('\n');
            }
            (out, 0)
        }
    };
    let out = printable(out)?;
    std::fs::create_dir_all(&folder).ok()?;
    ok(out, code)
}

// ---------- the data folder (`vault.py`) ----------

/// Keep the default-environment requirement for changes to the vault.
fn vault_context(ctx: &Ctx) -> Option<careerbrew_vault::transfer::Context> {
    if std::env::var_os("CAREERBREW_ENCRYPT").is_some() {
        return None;
    }
    read_context(ctx)
}

/// The record header selects how to read it, independent of the write mode.
fn read_context(ctx: &Ctx) -> Option<careerbrew_vault::transfer::Context> {
    let home = std::env::var("HOME").ok()?;
    if !home.starts_with('/') || !plain_path(&home) {
        return None;
    }
    if let Some(value) = std::env::var_os("CAREERBREW_KEY_FILE") {
        let value = value.into_string().ok()?;
        if !value.starts_with('/') || !plain_path(&value) {
            return None;
        }
    }
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    // The key path is printed: it must print as Python's `str(Path)`.
    let key_file = context.key_file.to_str()?;
    if context.root != ctx.root || !(key_file.is_ascii() || utf8_stdout()) {
        return None;
    }
    Some(context)
}

fn encrypt_line(context: &careerbrew_vault::transfer::Context, verb: &str, n: usize) -> String {
    if verb == "encrypted" {
        format!(
            "encrypted {n} file(s); encryption at rest is on. Keep the key ({}) in your password manager: without it the data cannot be opened\n",
            context.key_file.display()
        )
    } else {
        format!(
            "decrypted {n} file(s); encryption at rest is off (`careerbrew data encrypt` turns it back on)\n"
        )
    }
}

const STORAGE_RECOVERY: &str =
    "could not change data encryption; check the data files and restore the data key if needed, then retry";

fn changed_record(ctx: &Ctx, command: &str, path: &Path) -> Option<Outcome> {
    let message = format!(
        "{} kept changing after 3 retries. Stop the other writer and try again.",
        path.display()
    );
    ctx.python_error(command, "vaulterror", &message)
}

fn data_encrypt(ctx: &Ctx) -> Option<Outcome> {
    use careerbrew_vault::bulk;
    let context = vault_context(ctx)?;
    let fail = || ctx.python_error("data.encrypt", "vaulterror", STORAGE_RECOVERY);
    let store = context.store();
    let Ok((targets, copies)) = bulk::files_and_copies(&store) else {
        return fail();
    };
    match bulk::check_encrypt_targets(&targets) {
        Ok(()) => {}
        Err(bulk::BulkError::Bundle) => {
            return ctx.python_error(
                "data.encrypt",
                "vaulterror",
                "move backup and sync bundles outside the data folder before encryption",
            )
        }
        Err(_) => return fail(),
    }
    // Check existing sealed records before the marker can change. A new
    // key is safe only when the store has no sealed records.
    for path in &targets {
        if !matches!(store.read_bytes(path, false), Ok(Some(_))) {
            return fail();
        }
    }
    if !targets.is_empty()
        && careerbrew_vault::backup::load_key(&ctx.root, &context.key_file, true)
            .ok()
            .is_none_or(|key| careerbrew_vault::seal(&key, b"").is_err())
    {
        return fail();
    }
    let n = match careerbrew_vault::bulk::encrypt_all(&store) {
        Ok(n) => n,
        Err(careerbrew_vault::bulk::BulkError::Changed(path)) => {
            return changed_record(ctx, "data.encrypt", &path);
        }
        Err(_) => return fail(),
    };
    emit(&ctx.root, "data.encrypt", "on", Some(n));
    let line = encrypt_line(&context, "encrypted", n);
    if copies.is_empty() {
        return ok(line, 0);
    }
    // Never say that encryption is on while a plain text copy is left.
    let line = line.replacen("; encryption at rest is on.", ".", 1);
    ok(line + &bulk::interrupted_notice(&copies), 1)
}

fn data_decrypt(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !args.flag("yes") {
        return ok(
            "this writes every data file as plaintext and turns encryption off; rerun with --yes to confirm\n".to_owned(),
            1,
        );
    }
    let context = vault_context(ctx)?;
    let terms = crate::say_terms(&ctx.root)?;
    let fail = || ctx.python_error("data.decrypt", "vaulterror", STORAGE_RECOVERY);
    let store = context.store();
    let Ok(targets) = careerbrew_vault::bulk::decrypt_files(&store) else {
        return fail();
    };
    for path in &targets {
        match store.read_bytes(path, false) {
            Ok(Some(_)) => {}
            Err(careerbrew_vault::atomic::StoreError::Vault)
                if matches!(context.key_file.try_exists(), Ok(false)) =>
            {
                return ctx.python_error(
                    "data.decrypt",
                    "vaulterror",
                    &format!("the key at {} is missing but data files are encrypted (fix: restore the key from your password manager)", context.key_file.display()),
                );
            }
            _ => return fail(),
        }
    }
    let n = match careerbrew_vault::bulk::decrypt_all(&store) {
        Ok(n) => n,
        Err(careerbrew_vault::bulk::BulkError::Changed(path)) => {
            return changed_record(ctx, "data.decrypt", &path);
        }
        Err(_) => return fail(),
    };
    emit(&ctx.root, "data.encrypt", "off", Some(n));
    super::said(
        ok(encrypt_line(&context, "decrypted", n), 0)?,
        &terms,
        super::Said::One,
    )
}

fn data_show(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let show = ctx.business_visibility()?;
    if !utf8_stdout() {
        return None;
    }
    let file = args.text("file")?;
    let name = file.strip_prefix("private/").unwrap_or(file);
    if name.is_empty() || name.chars().any(char::is_control) {
        return None;
    }
    // The vault resolves the target before checking its visibility.
    let context = read_context(ctx)?;
    // Python reads a YAML file with a second byte-order mark.
    let yaml = [".yaml", ".yml"].iter().any(|end| name.ends_with(end));
    let saved = yaml.then(|| context.store().read_text(&ctx.root.join(name), None, false));
    if saved
        .and_then(|read| read.ok().flatten())
        .is_some_and(|text| careerbrew_vault::json_yaml::stray_mark(&text))
    {
        return None;
    }
    match careerbrew_vault::cli::cmd_data_show(
        &context.store(),
        file,
        args.flag("keys"),
        show,
        std::env::var("CAREERBREW_EVENTS").ok().as_deref(),
        &NowClock,
    ) {
        Ok(outcome) => ok(outcome.stdout, i32::from(outcome.code)),
        Err(_) => ctx.python_error(
            "data.show",
            "vaulterror",
            "could not read the data file; check the file and local data key",
        ),
    }
}

// ---------- the public repo health export (`repo_health.py`) ----------

/// Python's `paths.REPO_ROOT`: the checkout the console script names, else
/// the one this binary was built from.
pub(super) fn repo_root() -> Option<PathBuf> {
    match std::env::var("CAREERBREW_NATIVE_REPO") {
        Ok(repo) if repo.starts_with('/') => Some(PathBuf::from(repo)),
        Ok(_) => None,
        Err(std::env::VarError::NotPresent) => {
            careerbrew_vault::checkout::program().canonicalize().ok()
        }
        Err(_) => None,
    }
}

/// True when a `.metrics` file reads the same in Python's `json.loads`
/// (with `str.splitlines` for the event log) and in the native reader: UTF-8,
/// no NaN or Infinity, no lone surrogate escape, no digit run Python's int
/// limit could reject, and no line break other than `\n` and `\r\n`.
fn metrics_text_ok(path: &Path) -> bool {
    let raw = match std::fs::read(path) {
        Ok(raw) => raw,
        // Both sides read a missing or unreadable file as empty.
        Err(_) => return true,
    };
    let Ok(text) = std::str::from_utf8(&raw) else {
        return false;
    };
    if text.contains("NaN") || text.contains("Infinity") || text.starts_with('\u{feff}') {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    if [
        "\\ud8", "\\ud9", "\\uda", "\\udb", "\\udc", "\\udd", "\\ude", "\\udf",
    ]
    .iter()
    .any(|escape| lower.contains(escape))
    {
        return false;
    }
    let mut run = 0;
    for byte in text.bytes() {
        run = if byte.is_ascii_digit() { run + 1 } else { 0 };
        if run > 300 {
            return false;
        }
    }
    let bytes = text.as_bytes();
    for (i, ch) in text.char_indices() {
        let breaks = matches!(
            ch,
            '\u{0b}'
                | '\u{0c}'
                | '\u{1c}'
                | '\u{1d}'
                | '\u{1e}'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        );
        if breaks || (ch == '\r' && bytes.get(i + 1) != Some(&b'\n')) {
            return false;
        }
    }
    true
}

/// `^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d{1,6})?(Z|[+-]\d{2}:\d{2})?$`
/// in ASCII: a stamp Python's `fromisoformat` and the native one read alike.
fn plain_stamp(text: &str) -> bool {
    let b = text.as_bytes();
    let digit = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    if b.len() < 19
        || ![0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18]
            .iter()
            .all(|i| digit(*i))
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
    {
        return false;
    }
    let mut rest = &text[19..];
    if let Some(frac) = rest.strip_prefix('.') {
        let n = frac.bytes().take_while(u8::is_ascii_digit).count();
        if !(1..=6).contains(&n) {
            return false;
        }
        rest = &frac[n..];
    }
    match rest {
        "" | "Z" => true,
        offset => {
            let o = offset.as_bytes();
            o.len() == 6
                && (o[0] == b'+' || o[0] == b'-')
                && o[1].is_ascii_digit()
                && o[2].is_ascii_digit()
                && o[3] == b':'
                && o[4].is_ascii_digit()
                && o[5].is_ascii_digit()
        }
    }
}

/// True when no object holds a duplicate key (Python keeps the last one;
/// the registry reader may keep another).
fn distinct_keys(value: &Json) -> bool {
    match value {
        Json::Array(items) => items.iter().all(distinct_keys),
        Json::Object(pairs) => pairs.iter().enumerate().all(|(i, (key, item))| {
            !pairs[..i].iter().any(|(other, _)| other == key) && distinct_keys(item)
        }),
        _ => true,
    }
}

/// True when every gate row in the event log is one the native export
/// counts as Python does: a torn line is skipped, else a plain stamp, and no negative zero seconds.
fn gate_rows_ok(path: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(path) else {
        return true;
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        // Python skips a torn line (the gate appends while this reads).
        if serde_json::from_str::<serde_json::Value>(line).is_err() {
            continue;
        }
        if !strict_strings(line) {
            return false;
        }
        let Ok(row) = crate::registry::parse(line) else {
            return false;
        };
        if !distinct_keys(&row) {
            return false;
        }
        if row.get("event").and_then(Json::as_str) != Some("check.step") {
            continue;
        }
        match row.get("ts") {
            Some(Json::Str(ts)) if plain_stamp(ts) => {}
            _ => return false,
        }
        if let Some(Json::Number(secs)) = row.get("seconds") {
            if secs.starts_with('-') && secs.parse::<f64>().is_ok_and(|x| x == 0.0) {
                return false;
            }
        }
    }
    true
}

/// Python's exception class name for an `OSError` of this kind.
pub(in crate::steps) fn os_error_name(error: &std::io::Error) -> &'static str {
    use std::io::ErrorKind;
    match error.kind() {
        ErrorKind::PermissionDenied => "PermissionError",
        ErrorKind::NotFound => "FileNotFoundError",
        ErrorKind::AlreadyExists => "FileExistsError",
        ErrorKind::IsADirectory => "IsADirectoryError",
        ErrorKind::NotADirectory => "NotADirectoryError",
        _ => "OSError",
    }
}

/// The Python error class of a failed store write.
pub(in crate::steps) fn store_error_name(
    error: &careerbrew_vault::atomic::StoreError,
) -> &'static str {
    match error {
        careerbrew_vault::atomic::StoreError::Io(error) => os_error_name(error),
        _ => "ValueError",
    }
}

/// Where `--out` writes, decided before the export runs (it logs an event).
enum OutPlan {
    /// `write_rows` refuses: the target is inside this private folder.
    Inside(String),
    /// The resolved folder, and `--out` as Python prints it.
    Write(PathBuf, String),
}

/// The `--out` plan, or None for a `~` form this reader cannot expand.
fn out_plan(out: &str, ctx: &Ctx, repo_root: &Path, repo: &Path) -> Option<OutPlan> {
    let home = std::env::var("HOME")
        .ok()
        .filter(|home| home.starts_with('/'));
    let expanded = crate::events::expand_user(out, home)?;
    let target = careerbrew_live::resolve(Path::new(&expanded))?;
    target.to_str()?;
    for private in [&ctx.root, &repo_root.join("private"), &repo.join("private")] {
        let private = careerbrew_live::resolve(private)?;
        if target.starts_with(&private) {
            return Some(OutPlan::Inside(private.to_str()?.to_owned()));
        }
    }
    let shown: PathBuf = Path::new(&expanded)
        .components()
        .filter(|part| !matches!(part, std::path::Component::CurDir))
        .collect();
    let shown = match shown.to_str()? {
        "" => ".",
        text => text,
    };
    Some(OutPlan::Write(target, shown.to_owned()))
}

/// `json.dumps(value, indent=1)` nested one level deeper, as a value inside
/// a one-key object or a one-item list.
fn nested(text: &str) -> String {
    text.replace('\n', "\n ")
}

fn public_refused(ctx: &Ctx, message: &str) -> Option<Outcome> {
    let line = printable(format!("public export refused: {message}\n"))?;
    emit(&ctx.root, "report.public", "refused", None);
    ok(line, 1)
}

fn report_public(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let days = args.int("days")?;
    let json = args.flag("json");
    let out = args.text("out").filter(|text| !text.is_empty());
    if !(1..=366).contains(&days) {
        return public_refused(ctx, "--days must be 1 to 366");
    }
    let repo_root = repo_root()?;
    // `_repo()`: `CAREERBREW_REPO_DIR or REPO_ROOT`. The domain crate reads
    // the variable, so an unset one is set to Python's checkout.
    let repo = match std::env::var("CAREERBREW_REPO_DIR") {
        Ok(dir) if !dir.is_empty() => PathBuf::from(dir),
        Ok(_) | Err(std::env::VarError::NotPresent) => {
            std::env::set_var("CAREERBREW_REPO_DIR", &repo_root);
            repo_root.clone()
        }
        Err(_) => return None,
    };
    let metrics = repo.join(".metrics");
    if !metrics_text_ok(&metrics.join("events.jsonl"))
        || !metrics_text_ok(&metrics.join("e2e-results.json"))
        || !gate_rows_ok(&metrics.join("events.jsonl"))
    {
        return None;
    }
    // The newest repo checkup page, read as `report.latest` reads it; its
    // status must be hashable for `in STATUSES`.
    let pages = summaries(&reports_folder(ctx))?;
    if let Some(page) = pages
        .iter()
        .find(|s| s.get("run").and_then(Json::as_str) == Some("repo-checkup"))
    {
        if matches!(page.get("status"), Some(Json::Array(_) | Json::Object(_))) {
            return None;
        }
    }
    let plan = match out {
        None => None,
        Some(out) => Some(out_plan(out, ctx, &repo_root, &repo)?),
    };
    let payload = match careerbrew_reports::repo_health::collect(days) {
        Ok(payload) => payload,
        // A crate-side failure Python has no message for goes to Python; it
        // fails before the export logs anything.
        Err(error) if error.0.starts_with("internal: ") || error.0.starts_with("cannot ") => {
            return None
        }
        Err(error) => return public_refused(ctx, &error.0),
    };
    let mut written = Vec::new();
    match plan {
        None => {}
        Some(OutPlan::Inside(private)) => {
            return public_refused(
                ctx,
                &format!("--out must be outside {private}: these files are meant to be published"),
            )
        }
        Some(OutPlan::Write(target, shown)) => {
            if let Err(error) = std::fs::create_dir_all(&target) {
                return public_refused(
                    ctx,
                    &format!(
                        "--out {shown} is not a folder careerbrew can write ({})",
                        os_error_name(&error)
                    ),
                );
            }
            let mut summary = payload["summary"].clone();
            let row = summary.as_object_mut()?;
            row.insert("generated_at".to_owned(), payload["generated_at"].clone());
            row.insert("window_days".to_owned(), payload["window_days"].clone());
            let summary_rows = format!("[\n {}\n]", nested(&careerbrew_reports::pretty(&summary)));
            let files = [
                ("summary", summary_rows),
                ("steps", careerbrew_reports::pretty(&payload["steps"])),
                ("daily", careerbrew_reports::pretty(&payload["daily"])),
            ];
            for (name, rows) in files {
                let path = target.join(format!("{name}.json"));
                let text = format!("{{\n \"rows\": {}\n}}\n", nested(&rows));
                let result = match std::fs::remove_file(&path) {
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                    _ => std::fs::write(&path, text),
                };
                if let Err(error) = result {
                    return public_refused(
                        ctx,
                        &format!(
                            "could not write {name}.json in --out ({})",
                            os_error_name(&error)
                        ),
                    );
                }
                written.push(path);
            }
        }
    }
    let mut text = String::new();
    if json {
        text = super::say_text(&careerbrew_reports::pretty(&payload), terms);
    } else {
        let s = &payload["summary"];
        text.push_str(&format!(
            "repo health, last {} days: {} gate run(s), {}/{} step run(s) failed, e2e {}/{}, checkup {}, {} open PR(s)\n",
            payload["window_days"],
            s["gate_runs"],
            s["failed_steps"],
            s["step_runs"],
            s["e2e_passed"],
            s["e2e_total"],
            s["checkup_status"].as_str()?,
            s["open_prs"]
        ));
        for row in payload["steps"].as_array()?.iter().take(5) {
            text.push_str(&format!(
                "  {:<14} {}/{} failed, {} s on average\n",
                row["step"].as_str()?,
                row["failed"],
                row["runs"],
                row["seconds_avg"]
            ));
        }
        text = crate::say_lines(&text, terms);
    }
    for path in written {
        text.push_str(&super::say_text(
            &format!("wrote {}", path.to_str()?),
            terms,
        ));
    }
    ok(printable(text)?, 0)
}

// ---------- `data set` (`machine.set_profile_fields`) ----------

const PROFILE_FAIL: &str =
    "profile update failed; check the profile and encryption key, then use the editor if needed\n";

fn data_set_fail(ctx: &Ctx) -> Option<Outcome> {
    emit(&ctx.root, "data.set", "fail", None);
    ok(PROFILE_FAIL.to_owned(), 1)
}

/// Find the end of a single-line scalar before a YAML comment.
fn profile_scalar_end(value: &str) -> Option<usize> {
    let mut chars = value.char_indices().peekable();
    let (_, first) = chars.next()?;
    if matches!(first, '"' | '\'') {
        while let Some((offset, ch)) = chars.next() {
            if ch == '\\' && first == '"' {
                chars.next()?;
            } else if ch == first {
                if first == '\'' && chars.peek().is_some_and(|(_, next)| *next == first) {
                    chars.next();
                } else {
                    let end = offset + 1;
                    let rest = &value[end..];
                    let tail = rest.trim_start_matches(' ');
                    return (tail.is_empty() || (tail.starts_with('#') && tail.len() < rest.len()))
                        .then_some(end);
                }
            }
        }
        return None;
    }
    if matches!(first, '|' | '>' | '!' | '&' | '*') {
        return None;
    }
    let comment = value
        .match_indices(" #")
        .next()
        .map_or(value.len(), |(offset, _)| offset);
    Some(value[..comment].trim_end_matches(' ').len())
}

/// Split a flow map at its own commas, not commas inside values.
fn flow_profile_spans<'a>(
    text: &str,
    fields: &[(&'a str, &'a str)],
) -> Option<Vec<(&'a str, usize, usize)>> {
    let map = text.trim_start().trim_end_matches('\n');
    let base = text.len() - text.trim_start().len();
    let mut chars = map.char_indices().peekable();
    (chars.next()? == (0, '{')).then_some(())?;
    let mut quote = None;
    let mut depth = 0;
    let mut start = 1;
    let mut spans = Vec::new();
    while let Some((end, ch)) = chars.next() {
        if let Some(current) = quote {
            if ch == '\\' && current == '"' {
                chars.next()?;
            } else if ch == current {
                if ch == '\'' && chars.peek().is_some_and(|(_, next)| *next == ch) {
                    chars.next();
                } else {
                    quote = None;
                }
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '[' | '{' => depth += 1,
            ']' | '}' if depth > 0 => depth -= 1,
            ',' | '}' if depth == 0 => {
                let entry = &map[start..end];
                if let Some((key, value)) = entry.split_once(':') {
                    let key = key.trim().trim_matches(['"', '\'']);
                    if let Some((_, replacement)) = fields.iter().find(|(name, _)| *name == key) {
                        let field = value.trim_start_matches([' ', '\r', '\n']);
                        let scalar = field.trim_end_matches([' ', '\r', '\n']);
                        if scalar.contains('\n') || (scalar.is_empty() && value.contains('\n')) {
                            return None;
                        }
                        let offset = base + end - field.len();
                        let len = if scalar.is_empty() {
                            0
                        } else {
                            profile_scalar_end(scalar)?
                        };
                        spans.push((*replacement, offset, offset + len));
                    }
                }
                if ch == '}' {
                    return Some(spans);
                }
                start = end + 1;
            }
            _ => {}
        }
    }
    None
}

/// Locate only the requested scalar spans. The full YAML map is validated
/// separately, so nested values and comments on other fields stay intact.
fn profile_spans<'a>(
    text: &str,
    fields: &[(&'a str, &'a str)],
) -> Option<Vec<(&'a str, usize, usize)>> {
    let mut spans = Vec::new();
    let mut target = false;
    let mut root_indent = None;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let body = line
            .strip_suffix("\r\n")
            .unwrap_or_else(|| line.trim_end_matches('\n'));
        let stripped = body.trim_start_matches(' ');
        if stripped.is_empty() || stripped.starts_with('#') {
            continue;
        }
        if body == "..."
            || body.strip_prefix("---").is_some_and(|rest| {
                rest.trim_matches(' ').is_empty()
                    || (rest.starts_with(' ') && rest.trim_start_matches(' ').starts_with('#'))
            })
        {
            target = false;
            continue;
        }
        let indent = body.len() - stripped.len();
        if indent != *root_indent.get_or_insert(indent) || stripped.starts_with("- ") {
            if target {
                // An empty inline value may have a single scalar on the next line.
                let (_, from, to) = spans.last_mut()?;
                if from != to || indent <= root_indent? || stripped.starts_with("- ") {
                    return None;
                }
                *from = start + indent;
                *to = *from + profile_scalar_end(stripped)?;
            }
            continue;
        }
        let (raw_key, after) = stripped.split_once(':')?;
        let spelling = raw_key.trim_end_matches(' ');
        let spelling = spelling
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .or_else(|| {
                spelling
                    .strip_prefix('\'')
                    .and_then(|v| v.strip_suffix('\''))
            })
            .unwrap_or(spelling);
        target = false;
        if let Some((_, value)) = fields.iter().find(|(name, _)| *name == spelling) {
            target = true;
            let colon_end = start + indent + raw_key.len() + 1;
            let scalar = after.trim_start_matches(' ');
            if scalar.is_empty() || (scalar.starts_with('#') && scalar.len() < after.len()) {
                spans.push((*value, colon_end, colon_end));
            } else if after.starts_with(' ') {
                let at = colon_end + after.len() - scalar.len();
                spans.push((*value, at, at + profile_scalar_end(scalar)?));
            } else {
                return None;
            }
        }
    }
    Some(spans)
}

/// `json.dumps(value, ensure_ascii=False)` for printable ASCII.
fn json_quote(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        if ch == '"' || ch == '\\' {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

/// The profile text `set_profile_fields` writes, or None when this reader
/// cannot prove Python would write it (or would fail).
fn profile_update(raw: &[u8], fields: &[(&str, &str)]) -> Option<String> {
    if raw.starts_with(careerbrew_vault::MAGIC) {
        return None;
    }
    let original = std::str::from_utf8(raw).ok()?;
    let body = super::saved_yaml(original)?;
    let prefix = &original[..original.len() - body.len()];
    let mut text = body.to_owned();
    let parse = |text: &str| {
        careerbrew_vault::json_yaml::settings_for_edit_with_decimals(&text.replace("\r\n", "\n"))
            .ok()
    };
    let Canon::Map(mut expected) = parse(&text)? else {
        return None;
    };
    let flow = text.trim_start().starts_with('{');
    let mut found = if flow {
        flow_profile_spans(&text, fields)?
    } else {
        profile_spans(&text, fields)?
    };
    let mut missing = Vec::new();
    let mut present = 0;
    for (name, value) in fields {
        match expected
            .iter_mut()
            .find(|(key, _)| matches!(key, Canon::Str(key) if key == name))
        {
            None => {
                missing.push((*name, *value));
                expected.push((Canon::Str((*name).into()), Canon::Str((*value).into())));
            }
            Some((_, old @ (Canon::Str(_) | Canon::Null))) => {
                present += 1;
                *old = Canon::Str((*value).into());
            }
            Some(_) => return None,
        }
    }
    if found.len() != present || (flow && !missing.is_empty()) {
        return None;
    }
    found.sort_by_key(|row| std::cmp::Reverse(row.1));
    for (value, start, end) in found {
        let separator = if start == end { " " } else { "" };
        text = format!(
            "{}{separator}{}{}",
            &text[..start],
            json_quote(value),
            &text[end..]
        );
    }
    if !missing.is_empty() {
        let mut grown = text.trim_end_matches('\n').to_owned();
        grown.push('\n');
        for (name, value) in missing {
            grown.push_str(&format!("{name}: {}\n", json_quote(value)));
        }
        text = grown;
    }
    (parse(&text)? == Canon::Map(expected)).then(|| format!("{prefix}{text}"))
}

fn data_set(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    use std::os::unix::fs::OpenOptionsExt;
    if args.text("file")? != "profile.yaml" {
        emit(&ctx.root, "data.set", "fail", None);
        return ok("data set supports only profile.yaml\n".to_owned(), 1);
    }
    // `sorted(fields)`: employer before name.
    let fields: Vec<(&str, &str)> = ["employer", "name"]
        .iter()
        .filter_map(|name| args.text(name).map(|value| (*name, value)))
        .collect();
    if fields.is_empty() {
        return data_set_fail(ctx);
    }
    for (_, value) in &fields {
        if value.chars().all(careerbrew_setup::redaction::py_space)
            || value.chars().count() > 256
            || value.chars().any(|ch| ch < ' ' || ch == '\u{7f}')
        {
            return data_set_fail(ctx);
        }
    }
    let context = vault_context(ctx)?;
    let root = ctx.root.canonicalize().ok()?;
    let lock_path = root.join(".profile-set.lock");
    match std::fs::symlink_metadata(&lock_path) {
        Ok(meta) if !meta.is_file() => return data_set_fail(ctx),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return data_set_fail(ctx),
    }
    let target = root.join("profile.yaml");
    let read = || context.store().read_text_nofollow(&target, false);
    if let Ok(raw) = read() {
        profile_update(raw.as_bytes(), &fields)?;
    } else if target.symlink_metadata().is_ok() {
        return data_set_fail(ctx);
    }
    let Ok(lock) = std::fs::OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(&lock_path)
    else {
        return data_set_fail(ctx);
    };
    if !lock.metadata().is_ok_and(|meta| meta.is_file()) || lock.lock().is_err() {
        return data_set_fail(ctx);
    }
    let Ok(raw) = read() else {
        return data_set_fail(ctx);
    };
    let Some(text) = profile_update(raw.as_bytes(), &fields) else {
        return data_set_fail(ctx);
    };
    if context.store().write_text(&target, &text).is_err() {
        return data_set_fail(ctx);
    }
    drop(lock);
    emit(&ctx.root, "data.set", "ok", Some(fields.len()));
    let names: Vec<&str> = fields.iter().map(|(name, _)| *name).collect();
    ok(
        format!("saved profile.yaml fields: {}\n", names.join(", ")),
        0,
    )
}

// ---------- the outcome review (`review.py`, `runs.review`) ----------

/// The sentence for a home the review cannot be built from.
pub const REVIEW_REFUSED: &str = "The review cannot be built, so check goals.yaml, settings.yaml, the saved report pages and the files under tutor, work, jobs and day with careerbrew data show.";

/// True for a month day that exists.
fn real_day(year: u32, month: u32, day: u32) -> bool {
    let leap = (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400);
    let last = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    (1..=last).contains(&day)
}

/// `CAREERBREW_NOW` unset or empty (the wall clock), or
/// `YYYY-MM-DDTHH:MM:SS` with no zone, `Z`, or `+HH:MM`/`-HH:MM`: forms
/// Python's `fromisoformat` and `careerbrew_feed::now` read as one instant.
pub(super) fn review_clock_ok() -> bool {
    match careerbrew_vault::clock::read() {
        Ok(value) => value.is_empty() || full_clock(&value),
        Err(std::env::VarError::NotPresent) => true,
        Err(_) => false,
    }
}

fn full_clock(value: &str) -> bool {
    let b = value.as_bytes();
    if b.len() < 19 || !b.is_ascii() {
        return false;
    }
    let num = |from: usize, to: usize| -> Option<u32> {
        let part = &value[from..to];
        if part.bytes().all(|c| c.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let shape = b[4] == b'-' && b[7] == b'-' && b[10] == b'T' && b[13] == b':' && b[16] == b':';
    let (Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)) = (
        num(0, 4),
        num(5, 7),
        num(8, 10),
        num(11, 13),
        num(14, 16),
        num(17, 19),
    ) else {
        return false;
    };
    let zone = &value[19..];
    let zone_ok = match zone.len() {
        0 => true,
        1 => zone == "Z",
        6 => {
            let z = zone.as_bytes();
            (z[0] == b'+' || z[0] == b'-')
                && z[3] == b':'
                && num(20, 22).is_some_and(|h| h < 24)
                && num(23, 25).is_some_and(|m| m < 60)
        }
        _ => false,
    };
    shape
        && zone_ok
        && year >= 1
        && real_day(year, month, day)
        && hour < 24
        && minute < 60
        && second < 60
}

/// `report._clean` for careerbrew's own ASCII words (no redaction input).
/// Python report._clean redacts after joining words and before truncation.
pub(super) fn clean_summary(text: &str, terms: &[String]) -> Json {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    Json::Str(
        careerbrew_policy::outputs::redact(&joined, terms)
            .chars()
            .take(300)
            .collect(),
    )
}

pub(super) fn json_int(value: usize) -> Json {
    Json::Number(value.to_string())
}

/// `events.emit(event, **fields)`; a failed log write is ignored.
pub(super) fn emit_fields(root: &Path, event: &str, fields: &[(&str, Canon)]) {
    let map = Canon::Map(
        fields
            .iter()
            .map(|(k, v)| (Canon::Str((*k).into()), v.clone()))
            .collect(),
    );
    let _ = careerbrew_vault::events::emit(
        root,
        std::env::var("CAREERBREW_EVENTS").ok().as_deref(),
        event,
        &map,
        &NowClock,
    );
}

pub(super) fn canon_int(value: usize) -> Canon {
    Canon::Int((value as u64).into())
}

/// `html.escape(text)` (quote=True).
pub(super) fn html_esc(text: &str) -> String {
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

/// One `report.Item` (a fresh review has no `detail` and no `why`).
/// The folders `review.measure` creates through `paths.sub`.
const MEASURE_DIRS: &[&str] = &["jobs", "tutor", "work", "prep", "day"];

const REVIEW_TITLE: &str = "Outcome review: KEEP, WATCH, PIVOT";

/// Python's `str` of a saved goal value; `default` when the goal lacks it.
fn goal_text(goal: &careerbrew_reports::review::Pairs, key: &str, default: &str) -> Option<String> {
    match careerbrew_reports::review::get(goal, key) {
        None => Some(default.to_owned()),
        Some(Canon::Null) => Some("None".to_owned()),
        Some(Canon::Int(number)) => Some(number.to_string()),
        Some(Canon::Float(number)) => Some(careerbrew_reports::py_repr(*number)),
        Some(Canon::Str(text)) => Some(text.clone()),
        Some(_) => None,
    }
}

/// `careerbrew review` (`cli.cmd_review`).
fn review(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    review_run(args, ctx, terms).or_else(|| {
        Some(Outcome {
            stdout: format!("error: {REVIEW_REFUSED}\n"),
            stderr: String::new(),
            code: 1,
            emit_event: true,
        })
    })
}

/// The command that moves a metric when its goal names none. Never
/// `careerbrew review`: that is the command that just ran (#3188).
fn next_step(metric: &str) -> &'static str {
    match metric {
        "readiness" | "retention" | "practice_pass_rate" => "careerbrew drill next",
        "estimate_ratio" | "plan_done_rate" | "suggestion_follow_rate" => {
            "careerbrew open --view week"
        }
        "gap_closure" => "careerbrew work gaps",
        "watcher_cpu_ms" => "careerbrew config",
        "loops_sourced" => "careerbrew interview-patterns",
        _ => "careerbrew goals show",
    }
}

fn review_run(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    use super::run_page::{Count, Item, Run};
    use careerbrew_reports::review::{get, Clock, Reader};

    if !review_clock_ok() {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let reader = Reader {
        store: vault.store(),
        root: ctx.root.clone(),
    };
    if reader.store.encryption_enabled() {
        reader
            .store
            .read_text(&reader.path("review.jsonl"), None, false)
            .ok()?;
    }
    let pages = super::run_page::open_for_any_team(ctx)?;
    let repo = repo_root()?;
    let clock = Clock::now(&ctx.root)?;
    let review = careerbrew_reports::run::evaluate(&reader, &vault, &clock, &repo)?;
    let html = args.flag("html");
    let dashboard = if html {
        Some(format!("{}/out/dashboard.html", shown_root(ctx)?))
    } else {
        None
    };

    let mut lines = String::new();
    let mut done = Vec::new();
    let mut blockers = Vec::new();
    let mut next = Vec::new();
    let mut watched = Vec::new();
    let mut kpis = Vec::new();
    let mut text = Vec::new();
    let (mut keeps, mut watches, mut pivots, mut empty) = (0_usize, 0_usize, 0_usize, 0_usize);
    let metrics: Vec<_> = review
        .rows
        .iter()
        .map(|row| {
            let name = report_word(&row.metric, terms);
            format!("{name} [{}]", row.metric)
        })
        .collect();
    let width = metrics
        .iter()
        .map(|metric| metric.chars().count())
        .max()
        .unwrap_or(0);
    for (row, metric) in review.rows.iter().zip(metrics) {
        let value = row.value.map_or_else(|| "None".to_owned(), |v| v.text());
        let success = goal_text(&row.goal, "success", "None")?;
        let pivot = goal_text(&row.goal, "pivot", "None")?;
        let higher = !matches!(get(&row.goal, "higher_is_better"), Some(Canon::Bool(false)));
        let (keep, piv) = if higher { (">=", "<") } else { ("<=", ">") };
        let bar = format!("value {value}, keep {keep} {success}, pivot {piv} {pivot}");
        let action = goal_text(&row.goal, "pivot_action", "")?;
        let command = Some(super::rust28b2_collect::command_in(&action))
            .filter(|found| !found.is_empty())
            .unwrap_or_else(|| next_step(&row.metric).to_owned());
        let shown = if row.status == "PIVOT" {
            action.as_str()
        } else {
            ""
        };
        lines.push_str(&format!(
            "{:<8} {metric:<width$} {value:<8} {shown}\n",
            row.status
        ));
        if row.value.is_some() {
            kpis.push((row.metric.replace('_', " "), value.clone()));
        }
        let (chart_keep, chart_pivot) = if higher {
            ("\u{2265}", "<")
        } else {
            ("\u{2264}", ">")
        };
        text.push(
            format!(
                "{}: {} = {value} (keep {chart_keep} {success}, pivot {chart_pivot} {pivot}). {shown}",
                row.status, row.metric
            )
            .trim()
            .to_owned(),
        );
        let item = |label: String, evidence: String, why: String, command: String| Item {
            label,
            id: row.metric.clone(),
            evidence,
            why,
            command,
        };
        match row.status {
            "KEEP" => {
                keeps += 1;
                done.push(item(
                    format!("{} is KEEP", row.metric),
                    bar,
                    String::new(),
                    String::new(),
                ));
            }
            "no-data" => {
                empty += 1;
                done.push(item(
                    format!("{}: no data yet", row.metric),
                    format!("keep {keep} {success}, pivot {piv} {pivot}"),
                    String::new(),
                    String::new(),
                ));
            }
            "PIVOT" => {
                pivots += 1;
                blockers.push(item(
                    format!("{} is PIVOT", row.metric),
                    String::new(),
                    format!("{bar}. {action}").trim().to_owned(),
                    command.clone(),
                ));
                next.push(item(
                    format!("Act on {}: {action}", row.metric)
                        .trim_end_matches([':', ' '])
                        .to_owned(),
                    String::new(),
                    String::new(),
                    command,
                ));
            }
            _ => {
                watches += 1;
                watched.push(item(
                    format!("Watch {} (value {value}, keep at {success})", row.metric),
                    String::new(),
                    String::new(),
                    command,
                ));
            }
        }
    }
    next.append(&mut watched);
    let n = review.rows.len();
    done.insert(
        0,
        Item {
            label: format!("Measured {n} outcome metric(s)"),
            id: "measure".into(),
            evidence: format!("{keeps} KEEP, {watches} WATCH, {pivots} PIVOT, {empty} no data"),
            command: "careerbrew review".into(),
            ..Item::default()
        },
    );
    let chart_page = match &dashboard {
        None => None,
        Some(path) => {
            if Path::new(path).is_dir() {
                return None;
            }
            done.push(Item {
                label: "Wrote the dashboard".into(),
                id: "dashboard".into(),
                evidence: path.clone(),
                command: "careerbrew review --html".into(),
                ..Item::default()
            });
            let now = careerbrew_feed::now().with_timezone(&chrono::Utc);
            let mut page = careerbrew_reports::charts::Report::new(
                "careerbrew dashboard",
                &format!(
                    "Generated {} from your private data. Stays on this machine.",
                    now.format("%Y-%m-%dT%H:%M+00:00")
                ),
            );
            kpis.truncate(6);
            page.kpis(&kpis);
            page.heading("Review");
            page.text(&text);
            careerbrew_reports::review::charts(&reader, &clock, &repo, &mut page)?;
            Some(page.html())
        }
    };
    if next.is_empty() {
        next.push(Item {
            label: "Measure again next week".into(),
            id: "again".into(),
            command: "careerbrew review".into(),
            ..Item::default()
        });
    }
    let headline =
        format!("{n} metric(s): {keeps} KEEP, {watches} WATCH, {pivots} PIVOT, {empty} no data");
    let counts = [
        ("metrics", n),
        ("keep", keeps),
        ("watch", watches),
        ("pivot", pivots),
        ("no_data", empty),
    ]
    .into_iter()
    .map(|(name, count)| Count {
        name,
        shown: count.to_string(),
        json: count.to_string(),
    })
    .collect();
    let run = Run {
        run: "review",
        title: REVIEW_TITLE,
        done,
        blockers,
        next,
        counts,
        commands: if html {
            &["careerbrew review --html"]
        } else {
            &["careerbrew review"]
        },
        tables: Vec::new(),
        page_headline: headline.clone(),
        headline,
    };
    let printed = !pages.on();
    if let Some(path) = &dashboard {
        lines.push_str(&format!("dashboard: {path}\n"));
    }

    // Every refusal is above; from here the run makes Python's writes.
    let _ = std::fs::set_permissions(
        &ctx.root,
        std::os::unix::fs::PermissionsExt::from_mode(0o700),
    );
    for dir in MEASURE_DIRS {
        std::fs::create_dir_all(ctx.root.join(dir)).ok()?;
    }
    careerbrew_reports::run::record(&reader, &clock, &review)?;
    if let (Some(path), Some(page)) = (&dashboard, &chart_page) {
        std::fs::create_dir_all(ctx.root.join("out")).ok()?;
        std::fs::write(path, page).ok()?;
    }
    let finished = pages.finish(&run, terms)?;
    if let Some(event) = &finished.event {
        emit_fields(
            &ctx.root,
            "report.write",
            &[
                ("command", Canon::Str(event.command.into())),
                ("status", Canon::Str(event.status.into())),
                ("done", canon_int(usize::try_from(event.done).ok()?)),
                ("blockers", canon_int(usize::try_from(event.blockers).ok()?)),
                ("next", canon_int(usize::try_from(event.next).ok()?)),
            ],
        );
    }
    let stdout = if printed { lines } else { finished.stdout };
    ok(printable(stdout)?, 0)
}

/// `report.CSS`, byte for byte.
pub(super) const PAGE_CSS: &str = r##"
:root{color-scheme:light;--bg:#fcfcfb;--text:#0b0b0b;--muted:#52514e;--line:#e4e3df;--code-bg:#f2f1ee;
--good:#0a7a0a;--bad:#c62f2e;--accent:#2a78d6;--tangerine:#a84a00;--good-bg:#e9f5e9;--bad-bg:#fbeaea}
@media (prefers-color-scheme: dark){:root:not([data-theme="light"]){color-scheme:dark;--bg:#1a1a19;--text:#f0efec;
--muted:#c3c2b7;--line:#3a3936;--code-bg:#2c2b29;--good:#5cc05c;--bad:#ee7b7a;--accent:#5a9fec;--tangerine:#ffa45c;--good-bg:#1f2e1f;--bad-bg:#3a2424}}
:root[data-theme="dark"]{color-scheme:dark;--bg:#1a1a19;--text:#f0efec;--muted:#c3c2b7;--line:#3a3936;--code-bg:#2c2b29;
--good:#5cc05c;--bad:#ee7b7a;--accent:#5a9fec;--tangerine:#ffa45c;--good-bg:#1f2e1f;--bad-bg:#3a2424}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--text);font:15px/1.5 -apple-system,system-ui,"Segoe UI",sans-serif}
main{max-width:860px;margin:0 auto;padding:24px 16px 48px}
h1{font-size:22px;margin:0 0 4px}h2{font-size:17px;margin:28px 0 8px}
.muted{color:var(--muted)}.small{font-size:13px}
.status{display:inline-block;font-weight:600;padding:2px 10px;border-radius:999px;margin:8px 0}
.status-ok{background:var(--good-bg);color:var(--good)}.status-blocked{background:var(--bad-bg);color:var(--bad)}
.kpis{display:flex;flex-wrap:wrap;gap:8px 24px;margin:12px 0 4px;padding:0;list-style:none}
.kpis b{display:block;font-size:22px;line-height:1.2}
.items{padding-left:22px;margin:0}
.items>li{margin:0 0 12px;padding-left:4px;overflow-wrap:anywhere;font-weight:600}
.items>li>div{font-weight:400}
.commands .items>li{font-weight:400}
.count{font-size:13px;color:var(--muted);font-weight:400}
code,pre{font:13px/1.45 ui-monospace,SFMono-Regular,Menlo,monospace;background:var(--code-bg);border-radius:6px}
code{padding:1px 6px;overflow-wrap:anywhere;word-break:break-word}
pre{padding:10px 12px;white-space:pre-wrap;overflow-wrap:anywhere;margin:6px 0 0}
.fix{margin-top:2px}.fix b,a{color:var(--accent)}
.blockers .items>li{color:var(--bad)}.blockers .items>li>div{color:var(--text)}
.empty{color:var(--muted);margin:0}
details{margin:6px 0;border-top:1px solid var(--line);padding-top:6px}summary{cursor:pointer}
.tbl{overflow-x:auto;margin:0}table{border-collapse:collapse;width:100%;font-size:14px}
th,td{text-align:left;vertical-align:top;padding:6px 8px;border-bottom:1px solid var(--line);overflow-wrap:anywhere}
th{color:var(--tangerine);border-bottom:2px solid var(--tangerine);font-weight:600}tfoot td{font-weight:600}
footer{margin-top:32px;padding-top:12px;border-top:1px solid var(--line);color:var(--muted);font-size:13px}
"##;
