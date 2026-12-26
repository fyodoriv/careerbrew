//! Native CLI handlers owned by `rust-18` (see `steps/mod.rs`): career
//! evidence notes, ladder listings, ladder import, promotion gaps and the
//! day's work plan, through the `careerbrew-career` component crate. The
//! imported ladder is written with `crate::pyyaml::safe_dump`.
//!
//! Every handler refuses (exit 64, Python runs it) before any write when:
//! - terms cannot be read, team defaults can change a setting, or plugin
//!   policy allows business text this port does not render,
//! - the clock or its zone cannot be read the way `calendar.now()` reads it,
//! - a stored value has a shape Python could read differently or crash on,
//! - or a domain call fails (Python prints its own `error:` line).
//!
//! The helpers marked `pub(super)` are shared with `rust19`.
use super::Ctx;
use crate::args::Parsed;
use crate::Outcome;
use careerbrew_career::{evidence, ladder_grade, promo, py, standup, when};
use careerbrew_day::clock;
pub(super) use careerbrew_day::clock::{as_map, read_map_yaml};
use careerbrew_day::standup as assembly;
use careerbrew_vault::canon::Canon;
use std::io::Write;
use std::path::Path;

/// `serde_json::Map` and `serde_json::Value`, the types the career crate
/// returns, named through a public alias (this crate's manifest does not
/// list `serde_json`, and step modules leave the manifest alone).
pub(super) type Map = careerbrew_voice::judge::Label;
pub(super) type Value = <Map as std::ops::Index<&'static str>>::Output;

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust18.rs`.
pub const COMMANDS: &[&str] = &[
    "work.note",
    "work.gaps",
    "ladder.list",
    "ladder.levels",
    "ladder.import",
    "work.plan",
    "work.standup",
    "day.log",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-18",
    commands: COMMANDS,
    run,
};

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !same_repo() || (matches!(name, "day.log" | "work.standup") && ctx.incomplete_feed_plugins())
    {
        return None;
    }
    let terms = ctx.say_terms()?;
    let out = match name {
        "work.note" => work_note(args, ctx),
        "work.gaps" => return work_gaps(args, ctx, &terms),
        "ladder.list" => return ladder_list(&terms),
        "ladder.levels" => return ladder_levels(args, ctx, &terms),
        "ladder.import" => ladder_import(args, ctx),
        "work.plan" => return work_plan(args, ctx, &terms),
        "work.standup" => return work_standup(args, ctx, &terms),
        "day.log" => return day_log(args, ctx, &terms),
        _ => None,
    }?;
    let how = match name {
        "work.note" | "ladder.import" => super::Said::One,
        _ => super::Said::Lines,
    };
    super::said(out, &terms, how)
}

pub(super) fn ok(stdout: String, code: i32) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: true,
    })
}

/// The base ladders and knowledge files are read from the checkout this
/// binary was built from; the console script names its own checkout in
/// `CAREERBREW_NATIVE_REPO`. Another checkout goes to Python.
pub(super) fn same_repo() -> bool {
    std::env::var_os("CAREERBREW_NATIVE_REPO").is_none_or(|repo| matches_repo(Path::new(&repo)))
}

/// A caller from outside the CLI must name the checkout it serves.
pub(super) fn named_same_repo() -> bool {
    std::env::var_os("CAREERBREW_NATIVE_REPO").is_some_and(|repo| matches_repo(Path::new(&repo)))
}

fn matches_repo(repo: &Path) -> bool {
    let built = careerbrew_vault::checkout::program();
    match (repo.canonicalize(), built.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// `read_map_yaml` for a check before a refusal: it never creates a key.
pub(super) fn peek_map_yaml(path: &Path) -> Option<Map> {
    let value = careerbrew_career::peek_yaml(path, Map::new().into()).ok()?;
    as_map(&value)
}

pub(super) fn zone_name(ctx: &Ctx) -> Option<String> {
    clock::zone_name(&ctx.root)
}

/// `zone_name` for a zone this machine also has a file for, so Python's
/// `ZoneInfo` loads it.
pub(super) fn zone_file_name(ctx: &Ctx) -> Option<String> {
    let name = zone_name(ctx)?;
    super::rust20::zone_ok(&name, &name).then_some(name)
}

pub(super) fn py_now(ctx: &Ctx) -> Option<when::At> {
    clock::py_now(&ctx.root)
}

pub(super) fn py_now_utc(ctx: &Ctx) -> Option<when::At> {
    careerbrew_career::clock::py_now_utc(&ctx.root)
}

/// Appends one `events.emit(event, **fields)` row (keys sorted, as
/// `json.dumps(sort_keys=True)` writes them). Every value must already be a
/// lowercase id that `events.clean` keeps.
pub(super) fn emit(ctx: &Ctx, event: &str, fields: &[(&str, &str)]) {
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let stamp = crate::events::stamp(secs);
    let mut pairs: Vec<(&str, &str)> = vec![
        ("event", event),
        ("ts", &stamp),
        ("v", crate::events::version()),
    ];
    pairs.extend_from_slice(fields);
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let mut line = String::from("{");
    for (i, (key, value)) in pairs.iter().enumerate() {
        if i > 0 {
            line.push_str(", ");
        }
        crate::render::py_string(key, &mut line);
        line.push_str(": ");
        crate::render::py_string(value, &mut line);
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

/// `a.flag or default`: an empty value falls back, as Python's `or` does.
fn given<'a>(args: &'a Parsed, name: &str) -> Option<&'a str> {
    args.text(name).filter(|text| !text.is_empty())
}

// ---------- work note ----------

fn work_note(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let title = args.text("title")?;
    // `a.tags.split(",") if a.tags else []`: empty parts stay, as in Python.
    let tags: Vec<String> = match given(args, "tags") {
        Some(text) => text.split(',').map(str::to_owned).collect(),
        None => Vec::new(),
    };
    let impact = args.text("impact").unwrap_or("");
    let at = when::iso_seconds(&py_now(ctx)?);
    let item = match evidence::note(title, &tags, impact, Some(&at), &[]) {
        Ok(item) => item,
        Err(error) if error.class == "EvidenceWriteError" => {
            return Some(super::rust16::fail(&error.message, "US-59"));
        }
        Err(_) => return None,
    };
    emit(ctx, "work.note", &[("status", "ok")]);
    let id = item.get("id")?.as_str()?;
    let shown: Vec<&str> = item
        .get("tags")?
        .as_array()?
        .iter()
        .map(Value::as_str)
        .collect::<Option<_>>()?;
    ok(format!("noted {id} tags={}\n", shown.join(",")), 0)
}

// ---------- ladders ----------

fn strings(value: Option<&Value>) -> Option<Vec<String>> {
    value?
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect()
}

/// Every ladder as `promo.ladders()` returns it, when each id and level is
/// text (Python sorts and joins them; another type could crash there).
pub(super) fn ladders() -> Option<std::collections::BTreeMap<String, Value>> {
    let lads = promo::ladders().ok()?;
    for lad in lads.values() {
        lad.get("id")?.as_str()?;
        strings(lad.get("levels"))?;
        lad.get("origin")?.as_str()?;
    }
    Some(lads)
}

fn ladder_list(terms: &[String]) -> Option<Outcome> {
    let mut out = String::new();
    for (id, lad) in ladders()? {
        let levels = strings(lad.get("levels"))?.join(",");
        let origin = lad.get("origin")?.as_str()?;
        out.push_str(&super::say_text(
            &format!("{id:<20} levels={levels} origin={origin}"),
            terms,
        ));
    }
    ok(out, 0)
}

/// `str(value)` of a setting, as `ladder_grade.target()` reads it, for the
/// text values it can hold here.
fn target(ctx: &Ctx) -> Option<(String, String)> {
    let settings = read_map_yaml(&ctx.root.join("settings.yaml"))?;
    let layers = ctx.team_layers()?;
    let setting = |key: &str, default: &str| -> Option<String> {
        if let Some(value) = settings.get(key) {
            return value.as_str().map(str::to_owned);
        }
        match layers.get(key) {
            None => Some(default.to_owned()),
            Some((Canon::Str(text), _)) => Some(text.clone()),
            _ => None,
        }
    };
    Some((
        setting("ladder", "generic-swe")?,
        setting("target_level", "senior")?,
    ))
}

/// The value text a dimension field may hold: text, or None for a null.
fn text_or_null(value: &Value) -> Option<Option<&str>> {
    if value.is_null() {
        Some(None)
    } else {
        value.as_str().map(Some)
    }
}

fn ladder_levels(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let (lid, lvl) = target(ctx)?;
    let lid = given(args, "ladder").map_or(lid, str::to_owned);
    let lvl = given(args, "level").map_or(lvl, str::to_owned);
    let lads = ladders()?;
    let Some(lad) = lads.get(&lid) else {
        let have: Vec<String> = lads.keys().cloned().collect();
        let msg = format!("unknown ladder {lid}; have {}", py::list_repr(&have));
        return ok(
            super::say_text(&format!("error: {msg} (breaks US-88)"), terms),
            2,
        );
    };
    let names = strings(lad.get("levels"))?;
    if !names.contains(&lvl) {
        let msg = format!("level {lvl} not in {}", py::list_repr(&names));
        return ok(
            super::say_text(&format!("error: {msg} (breaks US-88)"), terms),
            2,
        );
    }
    // The shapes `levels()` reads, checked so that a value Python would
    // list, crash on or print another way goes to Python.
    for c in lad.get("competencies")?.as_array()? {
        if let Some(ex) = c
            .get("examples")
            .filter(|v| careerbrew_career::truthy(Some(v)))
        {
            if let Some(level) = ex.get(&lvl).filter(|v| careerbrew_career::truthy(Some(v))) {
                for key in ["looks_like", "doesnt_look_like"] {
                    if let Some(list) = level
                        .as_object()?
                        .get(key)
                        .filter(|v| careerbrew_career::truthy(Some(v)))
                    {
                        if !list.is_string() {
                            strings(Some(list))?;
                        }
                    }
                }
            }
        }
        if let Some(how) = c.get("how_to_close") {
            how.as_str()?;
        }
    }
    let dims = ladder_grade::levels(&lid, &lvl).ok()?;
    for d in &dims {
        d.get("id")?.as_str()?;
        d.get("name")?.as_str()?;
        text_or_null(d.get("description")?)?;
    }
    if args.flag("json") {
        return ok(levels_json(&lid, &lvl, &dims)? + "\n", 0);
    }
    let mut out = String::new();
    for d in &dims {
        let id = d.get("id")?.as_str()?;
        let name = d.get("name")?.as_str()?;
        let mut row = format!("{id:<14} {name}");
        if let Some(desc) = text_or_null(d.get("description")?)?.filter(|t| !t.is_empty()) {
            row.push_str(&format!(" — {desc}"));
        }
        out.push_str(&super::say_text(&row, terms));
    }
    ok(out, 0)
}

/// `json.dumps({"ladder", "level", "dimensions"}, indent=2)` in insertion
/// order, with `ensure_ascii` escapes.
fn levels_json(lid: &str, lvl: &str, dims: &[Value]) -> Option<String> {
    let s = |text: &str| {
        let mut out = String::new();
        crate::render::py_string(text, &mut out);
        out
    };
    let list = |items: &[String], indent: &str| -> String {
        if items.is_empty() {
            return "[]".into();
        }
        let inner = format!("{indent}  ");
        let body: Vec<String> = items.iter().map(|i| format!("{inner}{}", s(i))).collect();
        format!("[\n{}\n{indent}]", body.join(",\n"))
    };
    let mut out = format!("{{\n  \"ladder\": {},\n  \"level\": {},\n", s(lid), s(lvl));
    if dims.is_empty() {
        out.push_str("  \"dimensions\": []\n}");
        return Some(out);
    }
    out.push_str("  \"dimensions\": [\n");
    let mut rows = Vec::new();
    for d in dims {
        let field = |key: &str| -> Option<String> {
            Some(match text_or_null(d.get(key)?)? {
                Some(text) => s(text),
                None => "null".into(),
            })
        };
        let looks = strings(d.get("looks_like"))?;
        let not_looks = strings(d.get("doesnt_look_like"))?;
        let parts = [
            format!("      \"id\": {}", field("id")?),
            format!("      \"name\": {}", field("name")?),
            format!("      \"description\": {}", field("description")?),
            format!("      \"looks_like\": {}", list(&looks, "      ")),
            format!("      \"doesnt_look_like\": {}", list(&not_looks, "      ")),
            format!("      \"how_to_close\": {}", field("how_to_close")?),
        ];
        rows.push(format!("    {{\n{}\n    }}", parts.join(",\n")));
    }
    out.push_str(&rows.join(",\n"));
    out.push_str("\n  ]\n}");
    Some(out)
}

// ---------- work gaps ----------

/// True when Python's `fromisoformat(at.replace("Z", "+00:00"))` reads the
/// stamp as Rust does: an aware time. A naive one would raise in Python.
fn aware_stamp(text: &str) -> bool {
    matches!(when::parse(&text.replace('Z', "+00:00")), Ok((_, Some(_))))
}

fn work_gaps(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let assessment = assessment(args, ctx)?;
    let mut out = String::new();
    for (i, g) in promo::gaps(&assessment).iter().enumerate() {
        let row = format!(
            "{}. {:<14} coverage {}  priority {}  -> {}",
            i + 1,
            g.id,
            py::percent(g.coverage),
            py::float_repr(g.priority),
            g.how_to_close
        );
        out.push_str(&super::say_text(&row, terms));
    }
    ok(out, 0)
}

/// `cli._assessment(a)`, when every value it reads has a shape Rust reads
/// as Python does.
pub(super) fn assessment(args: &Parsed, ctx: &Ctx) -> Option<promo::Assessment> {
    let store = careerbrew_vault::transfer::Context::from_env().ok()?;
    let file = ctx.root.join("goals.yaml");
    if let Some(text) = store.store().read_text(&file, None, false).ok()? {
        let goals = careerbrew_setup::value::yaml_read(&text).ok()?;
        let goals = goals.as_object()?;
        for key in ["long_term", "queue"] {
            if let Some(value) = goals.get(key).filter(|value| !value.is_null()) {
                for goal in value.as_array()? {
                    let goal = goal.as_object()?;
                    for field in ["text", "date"] {
                        if goal
                            .get(field)
                            .is_some_and(|v| !v.is_string() && !v.is_null())
                        {
                            return None;
                        }
                    }
                }
            }
        }
    }
    coverage_assessment(args, ctx)
}

/// Checkup shows only overall coverage. Its caller checks the goal records
/// before promo reads the words used to rank individual gaps.
pub(super) fn coverage_assessment(args: &Parsed, ctx: &Ctx) -> Option<promo::Assessment> {
    let (ladder, level) = target(ctx)?;
    let ladder = given(args, "ladder").map_or(ladder, str::to_owned);
    let level = given(args, "level").map_or(level, str::to_owned);
    let lads = ladders()?;
    // An unknown ladder or level raises LadderError: Python prints it and
    // logs `cli.error`, which this binary does not write.
    let lad = lads.get(&ladder)?;
    if !strings(lad.get("levels"))?.contains(&level) {
        return None;
    }
    if lad
        .get("window_months")
        .is_some_and(|value| !(value.is_i64() || value.is_u64()))
    {
        return None;
    }
    for comp in lad.get("competencies")?.as_array()? {
        comp.get("id")?.as_str()?;
        comp.get("name")?.as_str()?;
        if !comp.get("weight")?.is_number() {
            return None;
        }
        if comp.get("effort").is_some_and(|v| !v.is_number()) {
            return None;
        }
        if !comp.get("expect")?.get(&level)?.is_number() {
            return None;
        }
        if comp.get("how_to_close").is_some_and(|v| !v.is_string()) {
            return None;
        }
    }
    for item in evidence::load().ok()? {
        let item = item.as_object()?;
        if let Some(at) = item.get("at") {
            if !aware_stamp(at.as_str()?) {
                return None;
            }
        }
        if let Some(title) = item.get("title") {
            title.as_str()?;
        }
        if let Some(tags) = item.get("tags") {
            strings(Some(tags))?;
        }
    }
    let at = py_now(ctx)?;
    promo::assess(&ladder, &level, &at).ok()
}

/// `coverage_step` after a collect that wrote its rows: the assessment, or the
/// error Python raises on a new row. Nothing hands over here (#2162).
pub(super) fn coverage_after_collect(
    args: &Parsed,
    ctx: &Ctx,
) -> Result<promo::Assessment, &'static str> {
    const UNREAD: &str = "OSError";
    let (ladder, level) = target(ctx).ok_or(UNREAD)?;
    let ladder = given(args, "ladder").map_or(ladder, str::to_owned);
    let level = given(args, "level").map_or(level, str::to_owned);
    let lads = ladders().ok_or(UNREAD)?;
    let lad = lads.get(&ladder).ok_or(UNREAD)?;
    let items = evidence::load().map_err(|_| UNREAD)?;
    if let Some(raised) = python_raises(&items, lad) {
        return Err(raised);
    }
    let at = py_now(ctx).ok_or(UNREAD)?;
    promo::assess(&ladder, &level, &at).map_err(|_| UNREAD)
}

/// The error Python's `promo.assess` raises on these rows, in its order: for
/// each competency every match first, then each match's time (`at - when`).
/// Titles are text: stored rows are checked before the collect, and the
/// collect stores no other.
fn python_raises(items: &[Value], lad: &Value) -> Option<&'static str> {
    let texts = |value: Option<&Value>| -> Vec<String> {
        let list = value.and_then(Value::as_array).into_iter().flatten();
        list.filter_map(|v| v.as_str().map(str::to_owned)).collect()
    };
    for comp in lad.get("competencies")?.as_array()? {
        let dim = format!("dim:{}", comp.get("id")?.as_str()?);
        let wanted = texts(comp.get("signals").and_then(|s| s.get("tags")));
        let mut matched = Vec::new();
        for item in items {
            let tags = texts(item.get("tags"));
            let tagged = tags.contains(&dim) || tags.iter().any(|t| wanted.contains(t));
            if !tagged && !promo::matches(item, comp) {
                continue;
            }
            matched.push(item);
        }
        for item in matched {
            match item.get("at") {
                None => {}
                Some(Value::String(text)) => {
                    if let Ok((_, None)) = when::parse(&text.replace('Z', "+00:00")) {
                        return Some("TypeError");
                    }
                }
                Some(_) => return Some("AttributeError"),
            }
        }
    }
    None
}

// ---------- ladder import ----------

/// True when `text` (a loaded ladder id) names one plain file in `ladders/`.
fn plain_id(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('.')
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
}

/// The text of a `Canon` string.
fn canon_str(value: &Canon) -> Option<&str> {
    match value {
        Canon::Str(text) => Some(text),
        _ => None,
    }
}

/// The value under the text key `key` of a mapping (the first one: a
/// mapping with a repeated key never reaches the dump, which refuses it).
fn canon_get<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
    pairs
        .iter()
        .find(|(k, _)| canon_str(k) == Some(key))
        .map(|(_, v)| v)
}

/// `promo.validate_ladder(data)` passes, for the shapes Rust checks the way
/// Python does: a mapping with a text id, a list of text levels, and a list
/// of competency mappings, each with every key and an expectation per level.
/// Any other shape (one Python could read another way, or rejects with a
/// `LadderError`) returns None.
fn valid_ladder(data: &Canon) -> Option<String> {
    let Canon::Map(top) = data else { return None };
    let id = canon_str(canon_get(top, "id")?)?;
    if !plain_id(id) {
        return None;
    }
    let Canon::List(levels) = canon_get(top, "levels")? else {
        return None;
    };
    let Canon::List(comps) = canon_get(top, "competencies")? else {
        return None;
    };
    if levels.is_empty() || comps.is_empty() {
        return None;
    }
    let levels: Vec<&str> = levels.iter().map(canon_str).collect::<Option<_>>()?;
    for comp in comps {
        let Canon::Map(c) = comp else { return None };
        for key in ["id", "name", "weight", "signals", "expect"] {
            canon_get(c, key)?;
        }
        let Canon::Map(expect) = canon_get(c, "expect")? else {
            return None;
        };
        if levels.iter().any(|lvl| canon_get(expect, lvl).is_none()) {
            return None;
        }
        for key in ["descriptions", "examples"] {
            if let Some(value) = canon_get(c, key) {
                if !matches!(value, Canon::Map(_)) {
                    return None;
                }
            }
        }
    }
    Some(id.to_owned())
}

/// `validate_ladder`'s first check: not a mapping, or no `id`, `levels` or
/// `competencies` value. Python keeps the last of a repeated key.
fn lacks_parts(data: &Canon) -> bool {
    let Canon::Map(top) = data else { return true };
    let empty = |value: &Canon| match value {
        Canon::Null | Canon::Bool(false) => true,
        Canon::Int(n) => n.to_string() == "0",
        Canon::Float(n) => *n == 0.0,
        Canon::Str(text) => text.is_empty(),
        Canon::List(items) => items.is_empty(),
        Canon::Map(items) => items.is_empty(),
        _ => false,
    };
    ["id", "levels", "competencies"].iter().any(|key| {
        top.iter()
            .rev()
            .find(|(k, _)| canon_str(k) == Some(key))
            .is_none_or(|(_, value)| empty(value))
    })
}

/// True when PyYAML could read `text` in a way this module does not model:
/// anchors and aliases (shared objects dump with `&id001`), tags,
/// directives, complex keys, a BOM or a carriage return.
fn odd_yaml(text: &str) -> bool {
    static SPECIAL_TOKEN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(^|[\s\[\]{},:])[&*!][^\s\[\]{},]+").expect("YAML token")
    });
    text.contains(['\r', '\u{feff}'])
        || SPECIAL_TOKEN.is_match(text)
        || text.lines().any(|line| {
            let line = line.trim_start();
            line.starts_with('%') || line.starts_with('?')
        })
}

fn ladder_import(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let file = args.text("file")?;
    if file.is_empty() {
        return None;
    }
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let src = Path::new(file);
    let refused = || {
        Some(super::rust14::cli_error(
            ctx,
            "ladder.import",
            "laddererror",
            "a ladder needs id, levels, and competencies",
        ))
    };
    match std::fs::symlink_metadata(src) {
        Ok(meta) if meta.is_file() => {}
        // Python ends with IsADirectoryError.
        Ok(meta) if meta.is_dir() => {
            return Some(super::rust14::cli_error(
                ctx,
                "ladder.import",
                "isadirectoryerror",
                "that is a folder; name the ladder YAML file",
            ))
        }
        // Python reads a missing file as an empty mapping.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return refused(),
        _ => return None,
    }
    let raw = std::fs::read(src).ok()?;
    if raw.starts_with(careerbrew_vault::MAGIC) || raw.starts_with(b"gAAAAA") {
        return None;
    }
    let text = String::from_utf8(raw).ok()?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    if odd_yaml(&text) {
        return None;
    }
    let data = careerbrew_vault::pyyaml_read::read(&text).ok()?;
    if lacks_parts(&data) {
        return refused();
    }
    let id = valid_ladder(&data)?;
    let dump = crate::pyyaml::safe_dump(&data)?;
    let dir = ctx.root.join("ladders");
    if std::fs::symlink_metadata(&dir).is_ok_and(|meta| !meta.is_dir()) {
        return None;
    }
    let path = dir.join(format!("{id}.yaml"));
    if std::fs::symlink_metadata(&path).is_ok_and(|meta| !meta.is_file()) {
        return None;
    }
    if store.encryption_enabled() {
        store.read_bytes(&path, false).ok()?;
    }
    if store.write_text(&path, &dump).is_err() {
        return Some(super::rust14::cli_error(
            ctx,
            "ladder.import",
            "oserror",
            "could not confirm the ladder write; check ladder list before retrying",
        ));
    }
    ok(format!("imported ladder {id}\n"), 0)
}

// ---------- work plan ----------

/// `f"{value:g}"`: six significant digits, trailing zeros dropped, and the
/// exponent form outside 1e-4 to 1e6.
pub(super) fn py_g(value: f64) -> Option<String> {
    value
        .is_finite()
        .then(|| careerbrew_projects::python_g(value))
}

/// `priorities._num`: `float(value)`, or `default` for what `float` refuses
/// or what is not finite.
fn py_num(value: Option<&Value>, default: f64) -> f64 {
    let number = match value {
        Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        Some(Value::String(text)) => py::float(text),
        Some(value) => value.as_f64(),
        None => None,
    };
    number
        .filter(|number| number.is_finite())
        .unwrap_or(default)
}

/// `priorities.estimate(t)`.
fn py_estimate(task: &Map) -> f64 {
    let hours = py_num(task.get("estimate_h"), 1.0);
    if hours > 0.0 && hours <= 200.0 {
        hours
    } else {
        1.0
    }
}

/// Days since 1970-01-01 for the ISO dates Python accepts.
fn civil_days(text: &str) -> Option<i64> {
    use chrono::Datelike;
    let date = super::rust16::iso_date(text)?
        .parse::<chrono::NaiveDate>()
        .ok()?;
    Some(i64::from(date.num_days_from_ce()) - 719_163)
}

/// One ranked task: its id, score, promotion bonus and estimate.
struct Ranked {
    id: String,
    /// None when the task stores none.
    title: Option<String>,
    score: f64,
    bonus: f64,
    estimate: f64,
}

/// Python's `max(values, default=0.0)` for finite floats.
fn py_max(values: impl Iterator<Item = f64>) -> f64 {
    values
        .fold(None, |acc: Option<f64>, p| {
            Some(acc.map_or(p, |a| if p > a { p } else { a }))
        })
        .unwrap_or(0.0)
}

/// `priorities.rank(gap_priorities)` for tasks whose fields Rust reads as
/// Python does.
fn rank(ctx: &Ctx, gaps: &[(String, f64)]) -> Option<Vec<Ranked>> {
    use careerbrew_projects::{project_priority, projects};
    let settings = read_map_yaml(&ctx.root.join("settings.yaml"))?;
    let layers = ctx.team_layers()?;
    let priority = settings.get("project_priority").cloned().or_else(|| {
        layers
            .get("project_priority")
            .map(|(value, _)| careerbrew_setup::value::from_canon(value))
    });
    let ranked_projects = match priority.as_ref() {
        Some(value) if careerbrew_career::truthy(Some(value)) => {
            strings(Some(value))?;
            project_priority::entries_from(value)
        }
        _ => Vec::new(),
    };
    if !project_priority::patterns_supported(&ranked_projects) {
        return None;
    }
    let linked = if ranked_projects.is_empty() {
        Map::new()
    } else {
        projects::task_projects(&ctx.root).ok()?
    };
    let lid = target(ctx)?.0;
    let day = when::strftime(&py_now(ctx)?, "%Y-%m-%d");
    let today = civil_days(&day)?;
    let push = careerbrew_projects::growth::push(&ctx.root, day.parse().ok()?).ok()?;
    let top = py_max(gaps.iter().map(|(_, p)| *p));
    let top = if top == 0.0 { 1.0 } else { top };
    let file = read_map_yaml(&ctx.root.join("work").join("tasks.yaml"))?;
    let mut tasks = match file.get("tasks") {
        None => Vec::new(),
        Some(value) => value.as_array()?.clone(),
    };
    let mut out = Vec::new();
    let mut soon = Vec::new();
    for task_value in &mut tasks {
        if task_value
            .get("link")
            .is_some_and(|link| !(link.is_null() || link.is_string()))
        {
            return None;
        }
        careerbrew_projects::priorities::migrate_link(task_value);
        let task = task_value.as_object()?;
        let open = match task.get("status") {
            None => true,
            Some(value) => value.as_str() == Some("open"),
        };
        if !open {
            continue;
        }
        let id = task.get("id")?.as_str()?.to_owned();
        let title = match task.get("title") {
            None => String::new(),
            Some(value) => value.as_str()?.to_owned(),
        };
        // `project_priority.of_task` reads the links even with no projects.
        if let Some(links) = task.get("links") {
            if careerbrew_career::truthy(Some(links))
                && !links
                    .as_array()?
                    .iter()
                    .all(|link| link.is_string() || link.is_object())
            {
                return None;
            }
        }
        let mut urgency = py_num(task.get("urgency"), 3.0);
        let mut due_soon = false;
        if let Some(due) = task.get("due") {
            if careerbrew_career::truthy(Some(due)) {
                let days = match due.as_str() {
                    Some(text) => civil_days(text),
                    None if due.is_i64() || due.is_u64() => civil_days(&due.to_string()),
                    None => None,
                };
                if days.is_some_and(|d| d - today <= 2) {
                    urgency += 3.0;
                    due_soon = true;
                }
            }
        }
        let tags: Vec<String> = match task.get("competencies") {
            Some(value) if careerbrew_career::truthy(Some(value)) => value
                .as_array()?
                .iter()
                .map(|c| c.as_str().map(str::to_owned))
                .collect::<Option<_>>()?,
            _ => Vec::new(),
        };
        let grown = push
            .as_ref()
            .filter(|push| push.area(&title, &tags).is_some())
            .map_or(0.0, |push| push.bonus);
        let own = tags.clone();
        let mut dims = careerbrew_projects::growth::ladder_tags(tags, push.is_some());
        if dims.is_empty() {
            dims = ladder_grade::dims_of(&title, Some(&lid))
                .ok()?
                .iter()
                .map(|c| c.as_str().map(str::to_owned))
                .collect::<Option<_>>()?;
        }
        let ladder = |dims: &[String]| {
            let best = py_max(dims.iter().map(|c| {
                gaps.iter()
                    .rev()
                    .find(|(id, _)| id == c)
                    .map_or(0.0, |(_, p)| *p)
            }));
            3.0 * best / top
        };
        let bonus = ladder(&dims);
        // The goal drops `ai-*` tags; the goal-off score keeps them.
        let goal_off = if own.is_empty() { bonus } else { ladder(&own) };
        let impact = py_num(task.get("impact"), 3.0);
        let estimate = py_estimate(task);
        let size = if estimate > 0.25 { estimate } else { 0.25 };
        let project_bonus = match project_priority::of_task(task_value, &linked, &ranked_projects) {
            Some(project) => project_priority::bonus(
                usize::try_from(project["rank"].as_u64()?).ok()?,
                ranked_projects.len(),
            ),
            None => 0.0,
        };
        let score = (impact + urgency + bonus + project_bonus + grown) / size.sqrt();
        if !bonus.is_finite() {
            return None;
        }
        soon.push((
            py::round(
                (impact + urgency + goal_off + project_bonus) / size.sqrt(),
                2,
            ),
            due_soon,
        ));
        out.push(Ranked {
            id,
            title: task.contains_key("title").then_some(title),
            score: py::round(score, 2),
            bonus: py::round(bonus, 2),
            estimate,
        });
    }
    let seen = out
        .iter()
        .zip(&soon)
        .map(|(r, (base, due))| (r.id.as_str(), *base, r.score, *due))
        .collect::<Vec<_>>();
    let scores = careerbrew_projects::growth::capped(&seen);
    for (r, score) in out.iter_mut().zip(scores) {
        r.score = score;
    }
    out.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.id.cmp(&b.id))
    });
    Some(out)
}

/// `repr(value)` for a value Rust prints as Python does (no exponent).
pub(super) fn plain_repr(value: f64) -> Option<String> {
    (value == 0.0 || (value.abs() >= 1e-4 && value.abs() < 1e15)).then(|| py::float_repr(value))
}

fn work_plan(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let show = ctx.business_visibility()?;
    // Python cannot print stored text where stdout is not UTF-8.
    if show && !super::unowned::utf8_stdout() {
        return None;
    }
    let crate::args::Value::Number(hours) = args.get("hours") else {
        return None;
    };
    let capacity: f64 = hours.parse().ok()?;
    if !capacity.is_finite() {
        return None;
    }
    let assessment = assessment(args, ctx)?;
    let gaps: Vec<(String, f64)> = promo::gaps(&assessment)
        .iter()
        .map(|g| (g.tag_key(), g.priority))
        .collect();
    if gaps.iter().any(|(_, p)| !p.is_finite()) {
        return None;
    }
    let ranked = rank(ctx, &gaps)?;
    let mut chosen = Vec::new();
    let mut used = 0.0;
    for task in &ranked {
        if used + task.estimate <= capacity {
            chosen.push(task);
            used += task.estimate;
        }
    }
    let mut out = super::say_text(
        &format!("plan: {}h of {}h", py_g(used)?, py_g(capacity)?),
        terms,
    );
    for task in &chosen {
        // Python stops on a task with no title once it may show one.
        let title = if show {
            task.title.as_deref()?
        } else {
            "(title hidden; run in your terminal)"
        };
        let row = format!(
            "- {} score {} promo+{} est {}h  {title}",
            task.id,
            py::float_repr(task.score),
            py::float_repr(task.bonus),
            py_g(task.estimate)?
        );
        out.push_str(&super::say_text(&row, terms));
    }
    emit_counts(
        ctx,
        "work.plan",
        &[("status", "ok")],
        &[("tasks", chosen.len())],
    );
    ok(out, 0)
}

/// `emit` with whole-number fields as well as text ones.
fn emit_counts(ctx: &Ctx, event: &str, texts: &[(&str, &str)], counts: &[(&str, usize)]) {
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let stamp = crate::events::stamp(secs);
    let quote = |text: &str| {
        let mut out = String::new();
        crate::render::py_string(text, &mut out);
        out
    };
    let mut pairs: Vec<(&str, String)> = vec![
        ("event", quote(event)),
        ("ts", quote(&stamp)),
        ("v", quote(crate::events::version())),
    ];
    for (key, value) in texts {
        pairs.push((key, quote(value)));
    }
    for (key, value) in counts {
        pairs.push((key, value.to_string()));
    }
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let body: Vec<String> = pairs
        .iter()
        .map(|(key, value)| format!("{}: {value}", quote(key)))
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

// ---------- work standup ----------
//
// Build reports from validated standup inputs. Unsupported row shapes and
// output visibility still use the CLI's fallback.

/// `standup.CSS`, byte for byte.
const STANDUP_CSS: &str = r#"
:root { color-scheme: light dark; --fg: #1d1d1f; --muted: #6e6e73; --bg: #ffffff; --line: #e3e3e8; --accent: #2f6fde; --mine: #f2f6ff; }
@media (prefers-color-scheme: dark) { :root { --fg: #f2f2f7; --muted: #a1a1a6; --bg: #1c1c1e; --line: #3a3a3c; --accent: #6ea8ff; --mine: #22283a; } }
* { box-sizing: border-box; overflow-wrap: anywhere; }
body { margin: 0; background: var(--bg); color: var(--fg); font: 16px/1.5 -apple-system, BlinkMacSystemFont, "Segoe UI", system-ui, sans-serif; }
main { max-width: 760px; margin: 0 auto; padding: 24px 16px 48px; }
h1 { font-size: 1.6rem; margin: 0 0 4px; }
h2 { font-size: 1.15rem; margin: 0 0 6px; }
section { border-top: 1px solid var(--line); padding: 16px 12px; }
section.mine { background: var(--mine); border-radius: 8px; }
.talk { font-size: 1.05rem; margin: 0 0 6px; }
.by { font-size: 0.875rem; border: 1px solid var(--line); border-radius: 4px; padding: 0 4px; color: var(--muted); white-space: nowrap; }
.window, .status, .note, footer, time, .kinds, .repo, .via { color: var(--muted); }
.status { margin: 0 0 8px; font-size: 0.95rem; }
ul.evidence { margin: 0; padding-left: 18px; }
li.action { margin: 4px 0; }
.key { font: 0.8rem ui-monospace, SFMono-Regular, Menlo, monospace; border: 1px solid var(--line); border-radius: 4px; padding: 0 4px; margin-left: 4px; }
.kinds, .repo, .via, time { font-size: 0.85rem; }
ul.proofs { margin: 8px 0 0; padding-left: 18px; font-size: 0.9rem; }
.proofs .source { color: var(--muted); }
a { color: var(--accent); }
footer { margin-top: 32px; font-size: 0.85rem; }
"#;

const STANDUP_HIDDEN: &str =
    "titles hidden: stdout is not a terminal and no plugin policy allows agents to read business data";

/// True when `pathlib.Path` prints `path` unchanged.
fn plain_root(path: &str) -> bool {
    !(path.is_empty()
        || path.contains("//")
        || path.contains("/./")
        || path.contains("/../")
        || path.starts_with("./")
        || path.ends_with("/.")
        || path.ends_with("/..")
        || (path.len() > 1 && path.ends_with('/'))
        || path == ".")
}

/// `html.escape(text, quote=True)`.
fn html_escape(text: &str) -> String {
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

/// Some(()) when `path` is absent or a plain folder (Python's `mkdir`
/// would then succeed); None otherwise.
fn standup_dir_ok(path: &Path) -> Option<()> {
    match std::fs::symlink_metadata(path) {
        Err(_) => Some(()),
        Ok(meta) if meta.is_dir() => Some(()),
        Ok(_) => None,
    }
}

/// `work standup`: the report, then the `cli.run` row Python writes for it
/// (with `saves`, which the shared row has no field for).
fn work_standup(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let started = std::time::Instant::now();
    let streams = ["rows", "talk", "extra", "proof"]
        .into_iter()
        .filter(|key| args.text(key) == Some("-"))
        .count();
    let names = stream_names(args);
    // A read spends its input, and a hand-over can replay only one as `-`, so
    // Python takes a call with two before any read.
    if streams < 2 && names.len() > 1 {
        return None;
    }
    let stream = stream_input(args, &names);
    let (stdout, code) = if streams > 1 {
        (
            super::say_text(
                "only one of --rows, --talk, --extra, and --proof can read stdin (-); pass the others as files",
                terms,
            ),
            2,
        )
    } else {
        let mut bytes = Vec::new();
        let input = if let Some(key) = stream {
            // A path that cannot be opened is left to Python, with nothing read.
            let mut source = open_stream(args, key)?;
            if source.read_to_end(&mut bytes).is_err() {
                return super::said(
                    super::rust16::fail(
                        "could not read standup stdin; pass an input file and retry",
                        "US-110",
                    ),
                    terms,
                    super::Said::One,
                );
            }
            Some((key, bytes.as_slice()))
        } else {
            None
        };
        if let Some((kind, message)) = rows_refusal(args, input) {
            super::rust04::error_row(ctx, "work.standup", kind);
            return Some(Outcome {
                stdout: super::say_text(&format!("error: {message}"), terms),
                stderr: String::new(),
                code: 2,
                emit_event: false,
            });
        }
        if notes_without_rows(args, ctx, input) {
            super::rust04::error_row(ctx, "work.standup", "standuperror");
            return Some(Outcome {
                stdout: super::say_text(
                    "error: no rows to report on yet (fix: pass them with --rows first)",
                    terms,
                ),
                stderr: String::new(),
                code: 2,
                emit_event: false,
            });
        }
        match standup_report(args, ctx, terms, input) {
            Some((stdout, code, _)) => (stdout, code),
            None if input.is_some() && !careerbrew_vault::write_mark::started() => {
                return standup_handover(args, ctx, terms, input?);
            }
            None => return None,
        }
    };
    let ms = started.elapsed().as_millis().to_string();
    let quote = |text: &str| {
        let mut out = String::new();
        crate::render::py_string(text, &mut out);
        out
    };
    crate::events::ran();
    standup_emit(
        ctx,
        vec![
            ("command", quote("work.standup")),
            ("event", quote("cli.run")),
            ("ms", ms),
            ("saves", quote("standup")),
            ("status", quote(if code == 0 { "ok" } else { "fail" })),
            ("via", quote(ctx.env.caps.via)),
        ],
    );
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code,
        emit_event: false,
    })
}

/// The paths that name standard input. Only Linux has `/proc`: elsewhere
/// Python reports a missing file for it.
#[cfg(target_os = "linux")]
const STDIN_PATHS: &[&str] = &["/dev/stdin", "/dev/fd/0", "/proc/self/fd/0"];
#[cfg(not(target_os = "linux"))]
const STDIN_PATHS: &[&str] = &["/dev/stdin", "/dev/fd/0"];

/// The inputs that can be read only once: `-`, a path that names standard
/// input, or a named pipe.
fn stream_names(args: &Parsed) -> Vec<&'static str> {
    ["rows", "talk", "extra", "proof"]
        .into_iter()
        .filter(|key| {
            args.text(key)
                .is_some_and(|name| name == "-" || STDIN_PATHS.contains(&name) || named_pipe(name))
        })
        .collect()
}

/// The file an input names, with `~` expanded as Python does.
fn input_path(name: &str) -> Option<String> {
    crate::events::expand_user(name, std::env::var("HOME").ok())
}

fn named_pipe(name: &str) -> bool {
    use std::os::unix::fs::FileTypeExt;
    input_path(name)
        .and_then(|path| std::fs::metadata(path).ok())
        .is_some_and(|file| file.file_type().is_fifo())
}

/// The one input that native reads here and replays as `-` on a hand-over:
/// `-`, a file or pipe on standard input, or a named pipe.
fn stream_input(args: &Parsed, names: &[&'static str]) -> Option<&'static str> {
    let &[key, ..] = names else {
        return None;
    };
    let name = args.text(key)?;
    let file = || std::fs::metadata(name).is_ok_and(|file| file.is_file());
    (name == "-" || named_pipe(name) || file()).then_some(key)
}

/// Python reads the inputs in this order and stops at the first that fails,
/// so it opens a named pipe only after each earlier file was read.
fn open_stream(args: &Parsed, stream: &str) -> Option<Box<dyn std::io::Read>> {
    let name = args.text(stream)?;
    if name == "-" {
        return Some(Box::new(std::io::stdin()));
    }
    for key in ["rows", "talk", "extra", "proof"] {
        if key == stream {
            break;
        }
        if let Some(earlier) = given(args, key) {
            let path = input_path(earlier)?;
            if !Path::new(&path).is_file() || std::fs::read_to_string(path).is_err() {
                return None;
            }
        }
    }
    Some(Box::new(std::fs::File::open(input_path(name)?).ok()?))
}

/// Python's `FIX` hint for a refused `--rows` input.
const ROWS_FIX: &str = r#"fix: pass a JSON list of rows, each with a title, for example [{"title": "Order export", "status": "In review", "owner": "me", "keys": ["PROJ-12"]}]"#;

/// Python's error class and message for a `--rows` input that both refuse,
/// when native can say it exactly. None leaves the input to the usual path.
fn rows_refusal(args: &Parsed, stdin: Option<(&str, &[u8])>) -> Option<(&'static str, String)> {
    let name = given(args, "rows")?;
    let text = match stdin.filter(|(stream, _)| *stream == "rows") {
        Some((_, bytes)) => std::str::from_utf8(bytes).ok()?.replace('\r', "\n"),
        None => {
            if name == "-" {
                return None;
            }
            let path = input_path(name)?;
            // Python prints the path as `pathlib` writes it.
            let plain = path.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
                && !path.contains(['\'', '\\'])
                && !path.contains("//")
                && !path.contains("/./")
                && !path.starts_with("./")
                && !path.ends_with('/')
                && !path.ends_with("/.");
            match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound && plain => {
                    return Some((
                        "filenotfounderror",
                        format!("[Errno 2] No such file or directory: '{path}'"),
                    ));
                }
                Err(_) => return None,
            }
        }
    };
    Some(("standuperror", rows_message(&text)?))
}

/// The first thing Python says is wrong with these rows, for the faults native
/// reads the same way: no rows, a cut-off list, a missing title, a bad key,
/// and a group that matches nothing.
fn rows_message(text: &str) -> Option<String> {
    let none = format!("no rows ({ROWS_FIX}; an empty list [] clears them)");
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Some(none);
    }
    let Ok(canon) = careerbrew_vault::json_yaml::yaml_read(text) else {
        // A list or map that never closes is not YAML either.
        let cut = trimmed.starts_with(['{', '['])
            && !trimmed.ends_with(['}', ']'])
            && !trimmed.ends_with("...")
            && !trimmed.contains('#');
        return cut.then(|| format!("the rows are not JSON or YAML ({ROWS_FIX})"));
    };
    if !super::rust16::plain_canon(&canon) {
        return None;
    }
    let data = careerbrew_setup::value::from_canon(&canon);
    let rows = if data.is_array() {
        &data
    } else if data.is_object() && !data["rows"].is_null() {
        &data["rows"]
    } else {
        return Some(none);
    };
    let rows = rows.as_array().filter(|rows| rows.len() <= 300)?;
    if !data["ticket_projects"].is_null() {
        return None;
    }
    let groups = match &data["groups"] {
        Value::Null => &[][..],
        groups => groups.as_array()?.as_slice(),
    };
    let parsed = |rows: Value, groups: Value| {
        standup::parse_rows(&serde_json::json!({"rows": rows, "groups": groups}), "")
    };
    let blank = |v: &Value| v.is_null() || v.as_str().is_some_and(|s| s.trim().is_empty());
    for (n, row) in (1..).zip(rows) {
        let map = row.as_object()?;
        if blank(&row["title"]) {
            return Some(format!(
                "row {n}: missing title (fix: every row needs a title)"
            ));
        }
        if parsed(serde_json::json!([row]), Value::Null).is_some() {
            continue;
        }
        // Only the keys are at fault when the row reads without them.
        let mut rest = map.clone();
        rest.remove("keys");
        rest.remove("key");
        parsed(serde_json::json!([rest]), Value::Null)?;
        let mut keys = Vec::new();
        for field in ["keys", "key"] {
            match &row[field] {
                Value::Null => {}
                Value::String(key) => keys.push(key.as_str()),
                list => {
                    for key in list.as_array()? {
                        keys.push(key.as_str()?);
                    }
                }
            }
        }
        let valid = regex::Regex::new(r"^[A-Za-z][A-Za-z0-9]+-[0-9]+$").ok()?;
        let bad = keys
            .iter()
            .map(|key| key.split_whitespace().collect::<Vec<_>>().join(" "))
            .find(|key| !key.is_empty() && !valid.is_match(key))?;
        let shown: String = bad.chars().take(40).collect();
        let plain = shown.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
            && !shown.contains(['\'', '\\']);
        return plain
            .then(|| format!("row {n}: key '{shown}' is not a ticket key such as PROJ-12"));
    }
    let mut taken = vec!["other work".to_owned()];
    for (n, group) in (1..).zip(groups) {
        let map = group.as_object()?;
        let label = group["label"].as_str()?.to_ascii_lowercase();
        let label = label.split_whitespace().collect::<Vec<_>>().join(" ");
        if label.is_empty() || !label.is_ascii() || taken.contains(&label) {
            return None;
        }
        taken.push(label);
        if map.get("never_rows").is_some_and(|v| !v.is_boolean()) {
            return None;
        }
        let read = parsed(serde_json::json!([]), serde_json::json!([group]))?;
        let read = &read["groups"][0];
        let matchless = group["project"].is_null()
            && ["keys", "repos", "aliases"]
                .iter()
                .all(|field| read[*field].as_array().is_some_and(Vec::is_empty));
        if matchless {
            return Some(format!(
                "group {n}: a group needs at least one of project, keys, repos, aliases (fix: for example {{label: Tooling, repos: [agentbrew], never_rows: true}})"
            ));
        }
    }
    None
}

/// Python's `save_notes` refuses notes for rows that were never saved. It
/// reads the files and the window first, so those must pass here too.
fn notes_without_rows(args: &Parsed, ctx: &Ctx, stdin: Option<(&str, &[u8])>) -> bool {
    let notes: Vec<(&str, &str)> = ["talk", "extra", "proof"]
        .into_iter()
        .filter_map(|key| Some((key, given(args, key)?)))
        .collect();
    given(args, "rows").is_none()
        && !notes.is_empty()
        && assembly::cfg(&ctx.root)
            .and_then(|cfg| assembly::window(&ctx.root, &cfg))
            .is_some()
        && careerbrew_career::read_json(&ctx.root.join("work/standup.json"), Value::Null)
            .is_ok_and(|saved| saved.is_null())
        && notes.iter().all(|(key, name)| {
            if let Some((_, bytes)) = stdin.filter(|(stream, _)| stream == key) {
                return std::str::from_utf8(bytes).is_ok();
            }
            crate::events::expand_user(name, std::env::var("HOME").ok()).is_some_and(|path| {
                std::fs::metadata(&path).is_ok_and(|file| file.is_file())
                    && std::fs::read_to_string(path).is_ok()
            })
        })
}

/// Replay a consumed stream only when the native report has written nothing.
fn standup_handover(
    args: &Parsed,
    ctx: &Ctx,
    terms: &[String],
    (stream, input): (&str, &[u8]),
) -> Option<Outcome> {
    use std::io::ErrorKind;
    use std::process::{Command, Stdio};

    let delegate = || {
        let python = super::rust28a::checkout_python()?;
        let mut command = Command::new(python);
        command.args(["-m", "careerbrew", "work", "standup"]);
        for (key, flag) in [
            ("rows", "--rows"),
            ("talk", "--talk"),
            ("extra", "--extra"),
            ("proof", "--proof"),
        ] {
            if let Some(text) = given(args, key) {
                let text = if key == stream { "-" } else { text };
                command.arg(format!("{flag}={text}"));
            }
        }
        if args.flag("show") {
            command.arg("--show");
        }
        let mut child = command
            .env("CAREERBREW_NATIVE", "off")
            .env("CAREERBREW_HOME", &ctx.root)
            .stdin(Stdio::piped())
            .spawn()
            .ok()?;
        if let Some(mut stdin) = child.stdin.take() {
            let sent = stdin.write_all(input);
            if sent.is_err_and(|error| error.kind() != ErrorKind::BrokenPipe) {
                let _ = child.wait();
                return None;
            }
        }
        let status = child.wait().ok()?;
        Some(Outcome {
            stdout: String::new(),
            stderr: String::new(),
            code: status.code().unwrap_or(1),
            emit_event: false,
        })
    };
    delegate().or_else(|| {
        super::said(
            super::rust16::fail(
                "could not use standup stdin; pass an input file and retry",
                "US-110",
            ),
            terms,
            super::Said::One,
        )
    })
}

pub(super) fn publish_live_standup(ctx: &Ctx, terms: &[String]) -> Option<usize> {
    let (_, code, rows) = standup_report(&Parsed::default(), ctx, terms, None)?;
    (code == 0).then_some(rows)
}

fn standup_report(
    args: &Parsed,
    ctx: &Ctx,
    terms: &[String],
    stdin: Option<(&str, &[u8])>,
) -> Option<(String, i32, usize)> {
    // `--show` adds row titles when the current output can show business text.
    let show = ctx.business_visibility()?;
    if show && !super::unowned::utf8_stdout() {
        return None;
    }
    let mut inputs = serde_json::json!({});
    for key in ["rows", "talk", "extra", "proof"] {
        if let Some(name) = given(args, key) {
            let piped = stdin.filter(|(stream, _)| *stream == key);
            let text = if name == "-" || piped.is_some() {
                std::str::from_utf8(piped?.1)
                    .ok()?
                    .replace("\r\n", "\n")
                    .replace('\r', "\n")
            } else {
                let path = crate::events::expand_user(name, std::env::var("HOME").ok())?;
                if !Path::new(&path).is_file() {
                    return None;
                }
                std::fs::read_to_string(path).ok()?
            };
            // JSON is also YAML. Use the same loader for both input forms.
            let data = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
            if !super::rust16::plain_canon(&data) {
                return None;
            }
            inputs[key] = careerbrew_setup::value::from_canon(&data);
        }
    }
    let save_notes = ["talk", "extra", "proof"]
        .iter()
        .any(|key| inputs.get(*key).is_some());
    let root = ctx.root.to_str()?;
    if !plain_root(root) {
        return None;
    }
    let cfg = assembly::cfg(&ctx.root)?;
    let w = assembly::window(&ctx.root, &cfg)?;
    let stamp = when::iso_seconds(&py_now(ctx)?);
    let rows_path = ctx.root.join("work/standup.json");
    let saved = match inputs.get("rows") {
        Some(data) => standup::parse_rows(data, &stamp)
            .or_else(|| crate::handover::blame("The --rows input cannot be used"))?,
        None => careerbrew_career::read_json(&rows_path, Value::Null).ok()?,
    };
    let rows = saved["rows"].as_array();
    if !saved.is_null() && rows.is_none() {
        return None;
    }
    let updated = assembly::updated(
        &ctx.root,
        match saved.get("saved_at") {
            None | Some(Value::Null) => "",
            Some(v) => v.as_str()?,
        },
        &w,
        &cfg,
    )?;
    let notes_path = ctx.root.join("work/standup-notes.json");
    let current = careerbrew_career::read_json(&notes_path, Value::Null).ok()?;
    let window = when::iso(&w.range.start);
    if save_notes && rows.is_none() {
        return None;
    }
    let notes = if save_notes {
        standup::parse_notes(&w.range, &saved, &current, &inputs, &stamp)
            .or_else(|| crate::handover::blame("A --talk, --extra or --proof input is refused"))?
    } else if current["window"] == window {
        current.clone()
    } else {
        Value::Null
    };
    if (!notes["talk"].is_null() && !notes["talk"].is_object())
        || (!notes["extra"].is_null() && !notes["extra"].is_array())
        || (!notes["proof"].is_null() && !notes["proof"].is_object())
    {
        return None;
    }
    let report = assembly::report(&ctx.root, &cfg, &w, &saved, &notes)?;
    for dir in ["work", "work/feed", "out"] {
        standup_dir_ok(&ctx.root.join(dir))?;
    }
    let page = ctx.root.join("out/standup.html");
    if let Ok(meta) = std::fs::symlink_metadata(&page) {
        if !meta.is_file() {
            return None;
        }
    }
    let page_text = page.to_str()?.to_owned();

    let standup::Report {
        sections,
        actions,
        on_rows,
        shown,
        yours,
        hidden,
        gated,
        failed,
        groups,
        rows: shown_rows,
        group_data,
        ..
    } = report;
    let has_rows = rows.is_some_and(|r| !r.is_empty());
    let cleared = rows.is_some_and(Vec::is_empty) || (gated && shown == 0 && !failed.is_empty());
    let passed = if gated { shown } else { 0 };

    let mut html: Vec<String> = vec![
        "<!doctype html>".to_owned(),
        "<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">".to_owned(),
        format!(
            "<title>Standup since {}</title><style>{STANDUP_CSS}</style></head><body><main>",
            html_escape(&w.since)
        ),
        "<h1>Standup</h1>".to_owned(),
        format!(
            "<p class=\"window\">Compares against the {} standup: since {} until {} ({}) \u{b7} {actions} action{} of yours{}</p>",
            html_escape(&w.compares),
            html_escape(&w.since),
            html_escape(&w.until),
            html_escape(&w.tz_name),
            if actions==1{""}else{"s"},
            if updated.is_empty() {
                String::new()
            } else {
                format!(" \u{b7} {}", html_escape(&updated))
            }
        ),
    ];
    if cleared {
        html.push("<p class=\"note\">No row passed the proof check.</p>".to_owned());
    } else if !has_rows {
        html.push("<p class=\"note\">No rows to report on yet: a plugin or an agent passes them with <code>careerbrew work standup --rows &lt;file.json|-&gt;</code>.</p>".to_owned());
    }
    html.extend(sections);
    if hidden > 0 {
        html.push(format!(
            "<p class=\"note\">{hidden} row{} with no update hidden.</p>",
            if hidden == 1 { "" } else { "s" }
        ));
    }
    html.push("<footer>Made by careerbrew from your local evidence and work feed. It holds business data: keep it on this machine, and delete it when you are done.</footer></main></body></html>".to_owned());
    let html = html.join("\n") + "\n";

    let mut out = String::new();
    let mut say = |text: &str| out.push_str(&super::say_text(text, terms));
    let mut note_fields = vec![];
    if save_notes {
        let talk = notes["talk"].as_object()?.len();
        let extra = notes["extra"].as_array()?.len();
        let checks = notes["proof"].as_object().map_or(0, |p| p.len());
        let plural = |n: usize| if n == 1 { "" } else { "s" };
        let proofs = if gated {
            format!(", {checks} proof check{}", plural(checks))
        } else {
            String::new()
        };
        say(&format!("agent notes: {talk} talking point{}, {extra} extra action{}{proofs} (kept until the next standup)",plural(talk),plural(extra)));
        note_fields = vec![
            ("event", "\"work.standup.notes\"".into()),
            ("status", "\"ok\"".into()),
            ("talk", talk.to_string()),
            ("extra", extra.to_string()),
            ("gated", gated.to_string()),
            ("proofs", checks.to_string()),
        ];
    }
    say(&format!(
        "standup since {} ({}), until {}; compares against the {} standup (standup_window {})",
        w.since, w.tz_name, w.until, w.compares, cfg.mode
    ));
    let tail = |sep: &str, close: &str| {
        if updated.is_empty() {
            String::new()
        } else {
            format!("{sep}{updated}{close}")
        }
    };
    if has_rows {
        say(&format!(
            "rows: {shown} shown ({yours} yours, {} matched by your work), {hidden} with no update hidden{}",
            shown-yours,
            tail(", ", "")
        ));
    }
    if gated {
        say(&format!("proof check: {passed} passed, {} failed (failed rows stay off the page; standup_proof_minutes {})",failed.len(),cfg.proof_minutes));
        for failure in &failed {
            let mut row = format!("  failed row {}", failure.row);
            let named = show && args.flag("show");
            if named {
                row.push_str(&format!(" {}", failure.title));
            }
            row.push_str(&format!(": {}", failure.errors.join("; ")));
            if named {
                let reason = failure.reason.as_deref()?;
                if !reason.is_empty() {
                    row.push_str(&format!(" (agent: {reason})"));
                }
            }
            say(&row);
        }
    }
    if cleared {
        say(&format!("no row passed the proof check{}", tail(" (", ")")));
    } else if !has_rows {
        say("no rows to report on yet: a plugin or an agent passes them with careerbrew work standup --rows <file.json|-> (title, status, owner, keys; see docs/plugins.md)");
    }
    let mut action_line = format!("your actions: {actions} ({on_rows} on rows");
    for (label, n) in groups {
        action_line.push_str(&format!(", {n} in {label}"));
    }
    action_line.push(')');
    say(&action_line);
    say(&format!(
        "page: {page_text} (or the Standup view in the web app)"
    ));
    if args.flag("show") && show {
        // `load_rows` cleans the saved rows once more before Python prints
        // them, so a space left at a cut is gone there.
        let clean = |text: &str, limit: usize| -> String {
            let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
            words.chars().take(limit).collect()
        };
        for row in &shown_rows {
            let status = match clean(row["status"].as_str()?, 60).as_str() {
                "" => String::new(),
                status => format!(" [{status}]"),
            };
            say(&format!(
                "- {}{status}: {}",
                clean(row["title"].as_str()?, 200),
                row["talking_point"].as_str()?
            ));
        }
        for group in &group_data {
            say(&format!(
                "- {}: {}",
                group["label"].as_str()?,
                group["talking_point"].as_str()?
            ));
        }
    } else if args.flag("show") {
        say(STANDUP_HIDDEN);
    }

    let mut row_fields = vec![];
    if inputs.get("rows").is_some() {
        row_fields = vec![
            ("event", "\"work.standup.rows\"".into()),
            ("status", "\"ok\"".into()),
            ("rows", rows?.len().to_string()),
            ("groups", saved["groups"].as_array()?.len().to_string()),
        ];
    }
    for path in [&rows_path, &notes_path] {
        if std::fs::symlink_metadata(path).is_ok_and(|m| !m.is_file()) {
            return None;
        }
    }
    // Once writes start, never restart the transaction in Python.
    for dir in ["work", "work/feed", "out"] {
        if std::fs::create_dir_all(ctx.root.join(dir)).is_err() {
            return Some((
                "error: could not prepare the standup folders\n".into(),
                1,
                0,
            ));
        }
    }
    let Ok(_notes_lock) = careerbrew_vault::lock::acquire_parent(&notes_path) else {
        return Some(("error: could not check standup notes\n".into(), 1, 0));
    };
    if save_notes {
        let latest = careerbrew_career::read_json(&notes_path, Value::Null);
        if !latest.is_ok_and(|latest| latest == current) {
            return Some((
                "error: standup notes changed while preparing the report; retry\n".into(),
                1,
                0,
            ));
        }
    }
    for (path, value, fields) in [
        (&rows_path, &saved, row_fields),
        (&notes_path, &notes, note_fields),
    ] {
        if !fields.is_empty() {
            if careerbrew_career::write_json(path, value).is_err() {
                return Some(("error: could not save standup data\n".into(), 1, 0));
            }
            standup_emit(ctx, fields);
        }
    }
    if notes_path.is_file() {
        let Ok(latest) = careerbrew_career::read_json(&notes_path, Value::Null) else {
            return Some(("error: could not check standup notes\n".into(), 1, 0));
        };
        let empty = latest["window"] != window
            || (!careerbrew_career::truthy(latest.get("talk"))
                && !careerbrew_career::truthy(latest.get("extra"))
                && !latest["proof"].is_object());
        if empty
            && std::fs::remove_file(&notes_path)
                .is_err_and(|error| error.kind() != std::io::ErrorKind::NotFound)
        {
            return Some((
                "error: could not clear expired standup notes\n".into(),
                1,
                0,
            ));
        }
    }
    if std::fs::write(&page, html).is_err() {
        return Some(("error: could not write standup page\n".into(), 1, 0));
    }
    standup_emit(
        ctx,
        vec![
            ("actions", actions.to_string()),
            ("event", "\"work.standup\"".to_owned()),
            ("failed", failed.len().to_string()),
            ("gated", gated.to_string()),
            ("hidden", hidden.to_string()),
            ("on_rows", on_rows.to_string()),
            ("passed", passed.to_string()),
            ("rows", shown.to_string()),
            ("status", "\"ok\"".to_owned()),
        ],
    );
    Some((out, 0, shown_rows.len()))
}

/// Appends one event row whose values are JSON text already, with `ts`
/// and `v`, keys sorted as `json.dumps(sort_keys=True)` writes them.
fn standup_emit(ctx: &Ctx, fields: Vec<(&str, String)>) {
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let quote = |text: &str| {
        let mut out = String::new();
        crate::render::py_string(text, &mut out);
        out
    };
    let mut pairs = fields;
    pairs.push(("ts", quote(&crate::events::stamp(secs))));
    pairs.push(("v", quote(crate::events::version())));
    pairs.sort_by(|a, b| a.0.cmp(b.0));
    let body: Vec<String> = pairs
        .iter()
        .map(|(key, value)| format!("{}: {value}", quote(key)))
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

/// `paths.sub("day", ...)`: Python makes the `day` folder even for a read.
/// None when it exists as anything but a folder (Python's `mkdir` fails);
/// false when it is missing (the caller makes it after its last refusal).
fn day_dir(ctx: &Ctx) -> Option<(std::path::PathBuf, bool)> {
    let dir = ctx.root.join("day");
    if std::fs::symlink_metadata(&dir).is_err() {
        return Some((dir, false));
    }
    std::fs::metadata(&dir)
        .ok()?
        .is_dir()
        .then_some((dir, true))
}

/// The newest kept log dates. Refuse names Python could read differently.
pub(super) fn log_history(dir: &Path) -> Option<Vec<String>> {
    let mut days = Vec::new();
    for entry in std::fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        if name.chars().any(char::is_control) {
            return None;
        }
        let lower = name.to_lowercase();
        let near = lower.starts_with("log-") && lower.ends_with(".md");
        let exact = name.len() >= 7 && name.starts_with("log-") && name.ends_with(".md");
        if near != exact {
            return None;
        }
        if !exact {
            continue;
        }
        if entry.file_type().ok()?.is_symlink() {
            return None;
        }
        days.push(name["log-".len()..name.len() - ".md".len()].to_owned());
    }
    days.sort();
    days.reverse();
    days.truncate(60);
    Some(days)
}

/// Read a saved log for an explicit date, or build it when it is missing.
fn day_log(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let started = std::time::Instant::now();
    let (dir, there) = day_dir(ctx)?;
    let out = if args.flag("list") {
        args.accept(&["date", "show"]); // The list has dates only.
        let days = if there {
            log_history(&dir)?
        } else {
            Vec::new()
        };
        let mut line = format!("{} kept log(s)", days.len());
        if !days.is_empty() {
            let head: Vec<&str> = days.iter().take(14).map(String::as_str).collect();
            line.push_str(": ");
            line.push_str(&head.join(", "));
        }
        std::fs::create_dir_all(&dir).ok()?;
        super::say_text(&line, terms)
    } else {
        let requested = match given(args, "date") {
            Some(text) => Some(
                super::rust16::iso_date(text)?
                    .parse::<chrono::NaiveDate>()
                    .ok()?,
            ),
            None => None,
        };
        let show = args.flag("show") && ctx.business_visibility()?;
        if show && !super::unowned::utf8_stdout() {
            return None;
        }
        let kept = if let Some(day) = requested {
            let store_ctx = careerbrew_vault::transfer::Context::from_env().ok()?;
            let path = dir.join(format!("log-{day}.md"));
            match store_ctx.store().read_text_nofollow(&path, false) {
                Ok(text) => Some(text),
                Err(careerbrew_vault::atomic::StoreError::Io(error))
                    if error.kind() == std::io::ErrorKind::NotFound =>
                {
                    None
                }
                Err(_) => {
                    return super::said(
                        super::rust16::fail(
                            "cannot read the saved day log; restore it from a good backup",
                            "US-59",
                        ),
                        terms,
                        super::Said::One,
                    );
                }
            }
        } else {
            None
        };
        let mut line = if let Some(text) = kept {
            if show {
                super::say_text(&text, terms)
            } else {
                String::new()
            }
        } else {
            let (line, saved) = super::rust28c::rebuild_log(ctx, requested, show, terms)?;
            if !saved {
                return Some(Outcome {
                    stdout: if line.is_empty() {
                        "error: could not save today's log (breaks US-59)\n".into()
                    } else {
                        line
                    },
                    stderr: String::new(),
                    code: 1,
                    emit_event: true,
                });
            }
            line
        };
        if args.flag("show") && !show {
            line.push_str(&super::say_text(
                "log text hidden: stdout is not a terminal and no plugin policy allows agents to read business data (open it in the web app)",
                terms,
            ));
        }
        line
    };
    let quote = |text: &str| {
        let mut out = String::new();
        crate::render::py_string(text, &mut out);
        out
    };
    // `cli.run` with `saves` (`time_saved.COMMAND_ACTION`), as for
    // `work standup`: the shared row has no field for it.
    crate::events::ran();
    standup_emit(
        ctx,
        vec![
            ("command", quote("day.log")),
            ("event", quote("cli.run")),
            ("ms", started.elapsed().as_millis().to_string()),
            ("saves", quote("day_log")),
            ("status", quote("ok")),
            ("via", quote(ctx.env.caps.via)),
        ],
    );
    Some(Outcome {
        stdout: out,
        stderr: String::new(),
        code: 0,
        emit_event: false,
    })
}
