//! Native CLI handlers owned by `rust-28e` (see `steps/mod.rs`):
//! `metrics field`, text and `--json`.
//!
//! Python's `cmd_metrics_field` (`src/careerbrew/cli.py`) and `field.py`
//! are the reference; `careerbrew_reports::field::compute` holds the totals.
//! The handler serves a run only when:
//! - no redaction input exists (every text line goes through
//!   `privacy.redact`);
//! - `field-salt` already exists (Python writes a new random salt when it
//!   is missing) and reads as printable ASCII;
//! - the host name is printable ASCII;
//! - every event-log row the reader counts has a shape Python reads the
//!   same way (a string stamp, a finite run time, no NaN token), and the
//!   run-time sum needs no compensation (Python 3.12's float `sum`);
//! - every `time_baseline_*` setting is one `time_saved` reads the same way.
//!
//! It writes `out/field.json` (a plaintext-by-design folder) only when the
//! text changed, as `store.write_json_if_changed` does.
//!
//! `metrics weekly` is served by `rust28e3.rs`.
//!
//! The helpers below are private copies of the ones in `rust24.rs`.
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use std::path::Path;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28e.rs`.
pub const COMMANDS: &[&str] = &["metrics.field"];

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if ctx.redact_inputs_present() || !ctx.root.is_absolute() {
        return None;
    }
    match name {
        "metrics.field" => field(args, ctx),
        _ => None,
    }
}

type Pairs = Vec<(Canon, Canon)>;

fn said(stdout: String) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

fn printable(text: &str) -> bool {
    text.chars().all(|c| (' '..='~').contains(&c))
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

fn plain_map(value: &Canon) -> Option<&Pairs> {
    match value {
        Canon::Map(pairs)
            if pairs.iter().enumerate().all(|(i, (key, _))| {
                matches!(key, Canon::Str(_)) && pairs[..i].iter().all(|(other, _)| other != key)
            }) =>
        {
            Some(pairs)
        }
        _ => None,
    }
}

fn get<'a>(pairs: &'a Pairs, key: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

fn plain_path_text(path: &str) -> bool {
    path.starts_with('/')
        && !(path.contains("//")
            || path.contains("/./")
            || path.ends_with("/.")
            || path.contains("/../")
            || path.ends_with("/..")
            || (path.len() > 1 && path.ends_with('/')))
}

fn small_int(value: &Canon) -> Option<i64> {
    let Canon::Int(n) = value else {
        return None;
    };
    let n: i64 = n.to_string().parse().ok()?;
    (n.abs() < (1_i64 << 53)).then_some(n)
}

fn plain_decimal(text: &str) -> bool {
    let body = text.strip_prefix('-').unwrap_or(text);
    let (whole, frac) = match body.split_once('.') {
        Some((whole, frac)) => (whole, Some(frac)),
        None => (body, None),
    };
    let digits = |part: &str| {
        !part.is_empty() && part.len() <= 15 && part.bytes().all(|b| b.is_ascii_digit())
    };
    digits(whole) && frac.is_none_or(digits)
}

/// A `time_baseline_*` value `time_saved.baseline` reads the same way here.
fn baseline_ok(value: Option<&Canon>) -> bool {
    match value {
        None | Some(Canon::Null | Canon::Bool(_)) => true,
        Some(int @ Canon::Int(_)) => small_int(int).is_some(),
        Some(Canon::Float(f)) => f.is_finite(),
        Some(Canon::Str(text)) => text.is_empty() || plain_decimal(text),
        Some(_) => false,
    }
}

fn leap(year: u32) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

/// `%Y-%m-%dT%H:%M:%SZ` with a real date and time.
fn utc_stamp(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() != 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
        || b[19] != b'Z'
    {
        return false;
    }
    let num = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = &text[range];
        if part.bytes().all(|b| b.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let (Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)) = (
        num(0..4),
        num(5..7),
        num(8..10),
        num(11..13),
        num(14..16),
        num(17..19),
    ) else {
        return false;
    };
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap(year) => 29,
        2 => 28,
        _ => return false,
    };
    (1971..=9000).contains(&year)
        && (1..=days).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60
}

fn nonfinite_inside(value: &Canon) -> bool {
    match value {
        Canon::Float(f) => !f.is_finite(),
        Canon::List(items) => items.iter().any(nonfinite_inside),
        Canon::Map(pairs) => pairs
            .iter()
            .any(|(k, v)| nonfinite_inside(k) || nonfinite_inside(v)),
        _ => false,
    }
}

fn negative_zero_inside(value: &Canon) -> bool {
    match value {
        Canon::Float(f) => *f == 0.0 && f.is_sign_negative(),
        Canon::List(items) => items.iter().any(negative_zero_inside),
        Canon::Map(pairs) => pairs.iter().any(|(_, v)| negative_zero_inside(v)),
        _ => false,
    }
}

/// One row `field._rows` or `time_saved._runs` counts, in a shape both
/// readers read the same way. Returns its run time in seconds (or None
/// when it has none), or Err to refuse.
fn counted_row(line: &str) -> Result<Option<f64>, ()> {
    let row = careerbrew_vault::json_yaml::json_read(line).map_err(|_| ())?;
    let pairs = plain_map(&row).ok_or(())?;
    if nonfinite_inside(&row) {
        return Err(());
    }
    let event = match get(pairs, "event") {
        Some(Canon::Str(event)) => event.as_str(),
        _ => return Ok(None),
    };
    if !matches!(event, "cli.run" | "cli.error" | "web.timing") {
        return Ok(None);
    }
    for key in ["saves", "step"] {
        if matches!(get(pairs, key), Some(Canon::List(_) | Canon::Map(_))) {
            return Err(());
        }
    }
    let mut seconds = None;
    for key in ["ms", "seconds"] {
        match get(pairs, key) {
            None | Some(Canon::Null | Canon::Str(_)) => {}
            Some(int @ Canon::Int(_)) => {
                let n = small_int(int).ok_or(())?;
                if key == "ms" {
                    seconds = Some(n as f64 / 1000.0);
                }
            }
            Some(Canon::Float(f)) => {
                if key == "ms" {
                    seconds = Some(f / 1000.0);
                }
            }
            Some(_) => return Err(()),
        }
    }
    if !matches!(get(pairs, "ts"), Some(Canon::Str(ts)) if utc_stamp(ts)) {
        return Err(());
    }
    Ok(if event == "web.timing" { None } else { seconds })
}

/// Python 3.12's float `sum` adds a Neumaier compensation; serve only when
/// it is zero, so the plain sum the native reader takes is the same.
fn plain_sum_is_exact(values: &[f64]) -> bool {
    let (mut sum, mut comp) = (0.0_f64, 0.0_f64);
    for &x in values {
        let t = sum + x;
        if sum.abs() >= x.abs() {
            comp += (sum - t) + x;
        } else {
            comp += (x - t) + sum;
        }
        sum = t;
    }
    comp == 0.0
}

/// The event log, when Python's `read_text().splitlines()` and the native
/// reader split it into the same lines and every counted row is safe.
fn event_log_ok(log: &Path) -> Option<()> {
    let meta = match std::fs::symlink_metadata(log) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(()),
        Err(_) => return None,
    };
    if !meta.is_file() {
        return None;
    }
    let text = String::from_utf8(std::fs::read(log).ok()?).ok()?;
    if text.contains([
        '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}',
    ]) || text.contains("NaN")
        || text.contains("Infinity")
    {
        return None;
    }
    let mut seconds = Vec::new();
    for line in text.split('\n') {
        if !(line.contains("\"cli.run\"")
            || line.contains("\"cli.error\"")
            || line.contains("\"web.timing\""))
        {
            continue;
        }
        if let Some(s) = counted_row(line).ok()? {
            seconds.push(s);
        }
    }
    plain_sum_is_exact(&seconds).then_some(())
}

/// The host name `platform.node()` reads (`uname().nodename`).
fn host_name() -> Option<String> {
    extern "C" {
        fn gethostname(name: *mut std::ffi::c_char, len: usize) -> std::ffi::c_int;
    }
    let mut buf = [0_u8; 256];
    // SAFETY: the buffer is valid for `len` bytes; one byte stays zero.
    let rc = unsafe { gethostname(buf.as_mut_ptr().cast(), buf.len() - 1) };
    if rc != 0 {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0)?;
    let name = std::str::from_utf8(&buf[..end]).ok()?;
    (!name.is_empty() && printable(name)).then(|| name.to_owned())
}

/// `field.machine_label` when the salt already exists.
fn machine_label(store: &careerbrew_vault::store::Store, root: &Path) -> Option<String> {
    let salt_file = root.join("field-salt");
    if !std::fs::metadata(&salt_file).ok()?.is_file() {
        return None;
    }
    let salt = store.read_text(&salt_file, None, false).ok()??;
    let salt = salt.trim_matches([' ', '\t', '\n']);
    if !printable(salt) || salt.starts_with(' ') || salt.ends_with(' ') {
        return None;
    }
    let node = host_name()?;
    let digest = careerbrew_policy::canary::sha256_hex(&format!("{salt}:{node}"));
    Some(format!("m-{}", &digest[..10]))
}

/// `json.dumps(indent=2)` text as `indent=1`.
fn indent_one(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let body = line.trim_start_matches(' ');
        let pad = line.len() - body.len();
        out.push_str(&" ".repeat(pad / 2));
        out.push_str(body);
    }
    out
}

/// `str()` of an int or a float, as an f-string prints it.
fn py_number(value: &Canon) -> Option<String> {
    match value {
        Canon::Float(f) => Some(careerbrew_reports::py_repr(*f)),
        int @ Canon::Int(_) => small_int(int).map(|n| n.to_string()),
        _ => None,
    }
}

fn field_text(data: &Pairs, path: &str) -> Option<String> {
    let Some(Canon::Str(machine)) = get(data, "machine") else {
        return None;
    };
    let runs = small_int(get(data, "runs")?)?;
    let since = match get(data, "since")? {
        Canon::Null => "now".to_owned(),
        Canon::Str(s) if s.is_empty() => "now".to_owned(),
        Canon::Str(s) => s.clone(),
        _ => return None,
    };
    let rate = match get(data, "success_rate")? {
        Canon::Null => "no runs yet".to_owned(),
        value => format!("{}% ok", py_number(value)?),
    };
    let saved = py_number(get(data, "minutes_saved")?)?;
    let line = format!(
        "field {machine}: {runs} run(s) since {since}, {rate}, {saved} min saved; wrote {path}"
    );
    printable(&line).then(|| format!("{line}\n"))
}

fn field(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let root = ctx.root.to_str()?;
    if !plain_path_text(root) || !printable(root) {
        return None;
    }
    let vault = vault_context()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let settings = careerbrew_vault::settings::read_settings(&store).ok()?;
    let settings = plain_map(&settings)?;
    for (action, _, _) in careerbrew_reports::time_saved::ACTIONS {
        if !baseline_ok(get(settings, &format!("time_baseline_{action}"))) {
            return None;
        }
    }
    let log = ctx.root.join("logs").join("events.jsonl");
    event_log_ok(&log)?;
    let label = machine_label(&store, &ctx.root)?;
    let value =
        careerbrew_reports::field::compute(&log, &careerbrew_reports::field::Pinned(label)).ok()?;
    let data = careerbrew_reports::canon(&value);
    if negative_zero_inside(&data) || nonfinite_inside(&data) {
        return None;
    }
    let pairs = plain_map(&data)?;
    let file_text = careerbrew_vault::json_yaml::json_write(&data).ok()?;
    let path = ctx.root.join("out").join("field.json");
    let stdout = if args.flag("json") {
        let mut text = indent_one(&file_text);
        text.push('\n');
        text
    } else {
        field_text(pairs, &format!("{root}/out/field.json"))?
    };
    // `out/` is plaintext by design; an old sealed file would need the key.
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if !meta.is_file() => return None,
        Ok(_) => {
            let raw = std::fs::read(&path).ok()?;
            if raw.starts_with(careerbrew_vault::MAGIC) || raw.starts_with(b"gAAAAA") {
                return None;
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    match std::fs::symlink_metadata(ctx.root.join("out")) {
        Ok(meta) if !meta.is_dir() => return None,
        _ => {}
    }
    std::fs::create_dir_all(ctx.root.join("out")).ok()?;
    store.write_text_if_changed(&path, &file_text).ok()?;
    said(stdout)
}
//! Native CLI handlers owned by `rust-28e` (see `steps/mod.rs`):
//! `metrics field`, text and `--json`.
//!
//! Python's `cmd_metrics_field` (`src/careerbrew/cli.py`) and `field.py`
//! are the reference; `careerbrew_reports::field::compute` holds the totals.
//! The handler serves a run only when:
//! - no redaction input exists (every text line goes through
//!   `privacy.redact`);
//! - `field-salt` already exists (Python writes a new random salt when it
//!   is missing) and reads as printable ASCII;
//! - the host name is printable ASCII;
//! - every event-log row the reader counts has a shape Python reads the
//!   same way (a string stamp, a finite run time, no NaN token), and the
//!   run-time sum needs no compensation (Python 3.12's float `sum`);
//! - every `time_baseline_*` setting is one `time_saved` reads the same way.
//!
//! It writes `out/field.json` (a plaintext-by-design folder) only when the
//! text changed, as `store.write_json_if_changed` does.
//!
//! `metrics weekly` stays on Python: its `collect` runs `review.run`, which
//! reads the job, tutor and interview data and appends a sealed
//! `review.jsonl` row.
//!
//! The helpers below are private copies of the ones in `rust24.rs`.
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use std::path::Path;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust28e.rs`.
pub const COMMANDS: &[&str] = &["metrics.field"];

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if ctx.redact_inputs_present() || !ctx.root.is_absolute() {
        return None;
    }
    match name {
        "metrics.field" => field(args, ctx),
        _ => None,
    }
}

type Pairs = Vec<(Canon, Canon)>;

fn said(stdout: String) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

fn printable(text: &str) -> bool {
    text.chars().all(|c| (' '..='~').contains(&c))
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

fn plain_map(value: &Canon) -> Option<&Pairs> {
    match value {
        Canon::Map(pairs)
            if pairs.iter().enumerate().all(|(i, (key, _))| {
                matches!(key, Canon::Str(_)) && pairs[..i].iter().all(|(other, _)| other != key)
            }) =>
        {
            Some(pairs)
        }
        _ => None,
    }
}

fn get<'a>(pairs: &'a Pairs, key: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, v)| v)
}

fn plain_path_text(path: &str) -> bool {
    path.starts_with('/')
        && !(path.contains("//")
            || path.contains("/./")
            || path.ends_with("/.")
            || path.contains("/../")
            || path.ends_with("/..")
            || (path.len() > 1 && path.ends_with('/')))
}

fn small_int(value: &Canon) -> Option<i64> {
    let Canon::Int(n) = value else {
        return None;
    };
    let n: i64 = n.to_string().parse().ok()?;
    (n.abs() < (1_i64 << 53)).then_some(n)
}

fn plain_decimal(text: &str) -> bool {
    let body = text.strip_prefix('-').unwrap_or(text);
    let (whole, frac) = match body.split_once('.') {
        Some((whole, frac)) => (whole, Some(frac)),
        None => (body, None),
    };
    let digits = |part: &str| {
        !part.is_empty() && part.len() <= 15 && part.bytes().all(|b| b.is_ascii_digit())
    };
    digits(whole) && frac.is_none_or(digits)
}

/// A `time_baseline_*` value `time_saved.baseline` reads the same way here.
fn baseline_ok(value: Option<&Canon>) -> bool {
    match value {
        None | Some(Canon::Null | Canon::Bool(_)) => true,
        Some(int @ Canon::Int(_)) => small_int(int).is_some(),
        Some(Canon::Float(f)) => f.is_finite(),
        Some(Canon::Str(text)) => text.is_empty() || plain_decimal(text),
        Some(_) => false,
    }
}

fn leap(year: u32) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

/// `%Y-%m-%dT%H:%M:%SZ` with a real date and time.
fn utc_stamp(text: &str) -> bool {
    let b = text.as_bytes();
    if b.len() != 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
        || b[19] != b'Z'
    {
        return false;
    }
    let num = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = &text[range];
        if part.bytes().all(|b| b.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let (Some(year), Some(month), Some(day), Some(hour), Some(minute), Some(second)) = (
        num(0..4),
        num(5..7),
        num(8..10),
        num(11..13),
        num(14..16),
        num(17..19),
    ) else {
        return false;
    };
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap(year) => 29,
        2 => 28,
        _ => return false,
    };
    (1971..=9000).contains(&year)
        && (1..=days).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60
}

fn nonfinite_inside(value: &Canon) -> bool {
    match value {
        Canon::Float(f) => !f.is_finite(),
        Canon::List(items) => items.iter().any(nonfinite_inside),
        Canon::Map(pairs) => pairs
            .iter()
            .any(|(k, v)| nonfinite_inside(k) || nonfinite_inside(v)),
        _ => false,
    }
}

fn negative_zero_inside(value: &Canon) -> bool {
    match value {
        Canon::Float(f) => *f == 0.0 && f.is_sign_negative(),
        Canon::List(items) => items.iter().any(negative_zero_inside),
        Canon::Map(pairs) => pairs.iter().any(|(_, v)| negative_zero_inside(v)),
        _ => false,
    }
}

/// One row `field._rows` or `time_saved._runs` counts, in a shape both
/// readers read the same way. Returns its run time in seconds (or None
/// when it has none), or Err to refuse.
fn counted_row(line: &str) -> Result<Option<f64>, ()> {
    let row = careerbrew_vault::json_yaml::json_read(line).map_err(|_| ())?;
    let pairs = plain_map(&row).ok_or(())?;
    if nonfinite_inside(&row) {
        return Err(());
    }
    let event = match get(pairs, "event") {
        Some(Canon::Str(event)) => event.as_str(),
        _ => return Ok(None),
    };
    if !matches!(event, "cli.run" | "cli.error" | "web.timing") {
        return Ok(None);
    }
    for key in ["saves", "step"] {
        if matches!(get(pairs, key), Some(Canon::List(_) | Canon::Map(_))) {
            return Err(());
        }
    }
    let mut seconds = None;
    for key in ["ms", "seconds"] {
        match get(pairs, key) {
            None | Some(Canon::Null | Canon::Str(_)) => {}
            Some(int @ Canon::Int(_)) => {
                let n = small_int(int).ok_or(())?;
                if key == "ms" {
                    seconds = Some(n as f64 / 1000.0);
                }
            }
            Some(Canon::Float(f)) => {
                if key == "ms" {
                    seconds = Some(f / 1000.0);
                }
            }
            Some(_) => return Err(()),
        }
    }
    if !matches!(get(pairs, "ts"), Some(Canon::Str(ts)) if utc_stamp(ts)) {
        return Err(());
    }
    Ok(if event == "web.timing" { None } else { seconds })
}

/// Python 3.12's float `sum` adds a Neumaier compensation; serve only when
/// it is zero, so the plain sum the native reader takes is the same.
fn plain_sum_is_exact(values: &[f64]) -> bool {
    let (mut sum, mut comp) = (0.0_f64, 0.0_f64);
    for &x in values {
        let t = sum + x;
        if sum.abs() >= x.abs() {
            comp += (sum - t) + x;
        } else {
            comp += (x - t) + sum;
        }
        sum = t;
    }
    comp == 0.0
}

/// The event log, when Python's `read_text().splitlines()` and the native
/// reader split it into the same lines and every counted row is safe.
fn event_log_ok(log: &Path) -> Option<()> {
    let meta = match std::fs::symlink_metadata(log) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(()),
        Err(_) => return None,
    };
    if !meta.is_file() {
        return None;
    }
    let text = String::from_utf8(std::fs::read(log).ok()?).ok()?;
    if text.contains([
        '\r', '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}',
    ]) || text.contains("NaN")
        || text.contains("Infinity")
    {
        return None;
    }
    let mut seconds = Vec::new();
    for line in text.split('\n') {
        if !(line.contains("\"cli.run\"")
            || line.contains("\"cli.error\"")
            || line.contains("\"web.timing\""))
        {
            continue;
        }
        if let Some(s) = counted_row(line).ok()? {
            seconds.push(s);
        }
    }
    plain_sum_is_exact(&seconds).then_some(())
}

/// The host name `platform.node()` reads (`uname().nodename`).
fn host_name() -> Option<String> {
    extern "C" {
        fn gethostname(name: *mut std::ffi::c_char, len: usize) -> std::ffi::c_int;
    }
    let mut buf = [0_u8; 256];
    // SAFETY: the buffer is valid for `len` bytes; one byte stays zero.
    let rc = unsafe { gethostname(buf.as_mut_ptr().cast(), buf.len() - 1) };
    if rc != 0 {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0)?;
    let name = std::str::from_utf8(&buf[..end]).ok()?;
    (!name.is_empty() && printable(name)).then(|| name.to_owned())
}

/// `field.machine_label` when the salt already exists.
fn machine_label(store: &careerbrew_vault::store::Store, root: &Path) -> Option<String> {
    let salt_file = root.join("field-salt");
    if !std::fs::metadata(&salt_file).ok()?.is_file() {
        return None;
    }
    let salt = store.read_text(&salt_file, None, false).ok()??;
    let salt = salt.trim_matches([' ', '\t', '\n']);
    if !printable(salt) || salt.starts_with(' ') || salt.ends_with(' ') {
        return None;
    }
    let node = host_name()?;
    let digest = careerbrew_policy::canary::sha256_hex(&format!("{salt}:{node}"));
    Some(format!("m-{}", &digest[..10]))
}

/// `json.dumps(indent=2)` text as `indent=1`.
fn indent_one(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let body = line.trim_start_matches(' ');
        let pad = line.len() - body.len();
        out.push_str(&" ".repeat(pad / 2));
        out.push_str(body);
    }
    out
}

/// `str()` of an int or a float, as an f-string prints it.
fn py_number(value: &Canon) -> Option<String> {
    match value {
        Canon::Float(f) => Some(careerbrew_reports::py_repr(*f)),
        int @ Canon::Int(_) => small_int(int).map(|n| n.to_string()),
        _ => None,
    }
}

fn field_text(data: &Pairs, path: &str) -> Option<String> {
    let Some(Canon::Str(machine)) = get(data, "machine") else {
        return None;
    };
    let runs = small_int(get(data, "runs")?)?;
    let since = match get(data, "since")? {
        Canon::Null => "now".to_owned(),
        Canon::Str(s) if s.is_empty() => "now".to_owned(),
        Canon::Str(s) => s.clone(),
        _ => return None,
    };
    let rate = match get(data, "success_rate")? {
        Canon::Null => "no runs yet".to_owned(),
        value => format!("{}% ok", py_number(value)?),
    };
    let saved = py_number(get(data, "minutes_saved")?)?;
    let line = format!(
        "field {machine}: {runs} run(s) since {since}, {rate}, {saved} min saved; wrote {path}"
    );
    printable(&line).then(|| format!("{line}\n"))
}

fn field(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let root = ctx.root.to_str()?;
    if !plain_path_text(root) || !printable(root) {
        return None;
    }
    let vault = vault_context()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    let settings = careerbrew_vault::settings::read_settings(&store).ok()?;
    let settings = plain_map(&settings)?;
    for (action, _, _) in careerbrew_reports::time_saved::ACTIONS {
        if !baseline_ok(get(settings, &format!("time_baseline_{action}"))) {
            return None;
        }
    }
    let log = ctx.root.join("logs").join("events.jsonl");
    event_log_ok(&log)?;
    let label = machine_label(&store, &ctx.root)?;
    let value =
        careerbrew_reports::field::compute(&log, &careerbrew_reports::field::Pinned(label)).ok()?;
    let data = careerbrew_reports::canon(&value);
    if negative_zero_inside(&data) || nonfinite_inside(&data) {
        return None;
    }
    let pairs = plain_map(&data)?;
    let file_text = careerbrew_vault::json_yaml::json_write(&data).ok()?;
    let path = ctx.root.join("out").join("field.json");
    let stdout = if args.flag("json") {
        let mut text = indent_one(&file_text);
        text.push('\n');
        text
    } else {
        field_text(pairs, &format!("{root}/out/field.json"))?
    };
    // `out/` is plaintext by design; an old sealed file would need the key.
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if !meta.is_file() => return None,
        Ok(_) => {
            let raw = std::fs::read(&path).ok()?;
            if raw.starts_with(careerbrew_vault::MAGIC) || raw.starts_with(b"gAAAAA") {
                return None;
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return None,
    }
    match std::fs::symlink_metadata(ctx.root.join("out")) {
        Ok(meta) if !meta.is_dir() => return None,
        _ => {}
    }
    std::fs::create_dir_all(ctx.root.join("out")).ok()?;
    store.write_text_if_changed(&path, &file_text).ok()?;
    said(stdout)
}
