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
    let reads_team = matches!(
        name,
        "work.gaps" | "ladder.levels" | "work.plan" | "work.standup"
    ) || (name == "day.log" && !args.flag("list") && args.text("date").is_none());
    if !same_repo() || (reads_team && ctx.team_defaults_present()) {
        return None;
    }
    let terms = ctx.say_terms()?;
    let reads_business =
        name == "work.plan" || (matches!(name, "work.standup" | "day.log") && args.flag("show"));
    if reads_business
        && careerbrew_setup::plugins::effective_policy()
            .ok()?
            .get("agent_may_read_business")?
            .as_bool()?
    {
        return None;
    }
    let out = match name {
        "work.note" => work_note(args, ctx),
        "work.gaps" => return work_gaps(args, ctx, &terms),
        "ladder.list" => return ladder_list(&terms),
        "ladder.levels" => return ladder_levels(args, ctx, &terms),
        "ladder.import" => ladder_import(args, ctx),
        "work.plan" => return work_plan(args, ctx, &terms),
        "work.standup" => return work_standup(args, ctx, &terms),
        "day.log" => day_log(args, ctx),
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
    let Some(repo) = std::env::var_os("CAREERBREW_NATIVE_REPO") else {
        return true;
    };
    let built = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    match (Path::new(&repo).canonicalize(), built.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// `store.read_yaml(path, {}) or {}` as a mapping, or None when Python would
/// crash on `.get` (a truthy value that is not a mapping) or the read fails.
pub(super) fn read_map_yaml(path: &Path) -> Option<Map> {
    let value = careerbrew_career::read_yaml(path, Map::new().into()).ok()?;
    as_map(&value)
}

/// `read_map_yaml` for a check before a refusal: it never creates a key.
pub(super) fn peek_map_yaml(path: &Path) -> Option<Map> {
    let value = careerbrew_career::peek_yaml(path, Map::new().into()).ok()?;
    as_map(&value)
}

/// `value or {}` as a mapping (None for a truthy non-mapping).
pub(super) fn as_map(value: &Value) -> Option<Map> {
    if let Some(map) = value.as_object() {
        Some(map.clone())
    } else if !careerbrew_career::truthy(Some(value)) {
        Some(Map::new())
    } else {
        None
    }
}

/// The zone name `calendar.local_tz()` uses: the `timezone` setting, else
/// `TZ`, else the `/etc/localtime` link. None when Python would raise or fall
/// back to UTC with a warning, or when the name is not one the Rust zone
/// table holds.
pub(super) fn zone_name(ctx: &Ctx) -> Option<String> {
    let settings = read_map_yaml(&ctx.root.join("settings.yaml"))?;
    let setting = settings.get("timezone");
    let name = if careerbrew_career::truthy(setting) {
        setting?.as_str()?.to_owned()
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

/// `zone_name` for a zone this machine also has a file for, so Python's
/// `ZoneInfo` loads it.
pub(super) fn zone_file_name(ctx: &Ctx) -> Option<String> {
    let name = zone_name(ctx)?;
    super::rust20::zone_ok(&name, &name).then_some(name)
}

/// `calendar.now()`, truncated to whole seconds (every caller here prints
/// `isoformat(timespec="seconds")` or a date).
pub(super) fn py_now(ctx: &Ctx) -> Option<when::At> {
    let pinned = std::env::var("CAREERBREW_NOW")
        .ok()
        .filter(|value| !value.is_empty());
    if let Some(pinned) = pinned {
        let (naive, offset) = when::parse(&pinned).ok()?;
        return Some(match offset {
            Some(offset) => when::fixed(naive, offset),
            None => when::attach(naive, when::zone(&zone_name(ctx)?).ok()?),
        });
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    let (naive, offset) = when::parse(&crate::events::stamp(secs)).ok()?;
    let utc = when::fixed(naive, offset?);
    Some(when::into(&utc, when::zone(&zone_name(ctx)?).ok()?))
}

/// `calendar.now_utc()`.
pub(super) fn py_now_utc(ctx: &Ctx) -> Option<when::At> {
    Some(when::into(&py_now(ctx)?, when::zone("UTC").ok()?))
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
    let item = evidence::note(title, &tags, impact, Some(&at), &[]).ok()?;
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
fn ladders() -> Option<std::collections::BTreeMap<String, Value>> {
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
    for key in ["ladder", "target_level"] {
        if settings.get(key).is_some_and(|value| !value.is_string()) {
            return None;
        }
    }
    let (lid, lvl) = ladder_grade::target().ok()?;
    Some((lid, lvl))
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
                        strings(Some(list))?;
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
    // Long-term goal words come from `goals.load()`; that reader stays Python.
    if ctx.root.join("goals.yaml").exists() {
        return None;
    }
    let settings = read_map_yaml(&ctx.root.join("settings.yaml"))?;
    let setting = |key: &str, default: &str| -> Option<String> {
        match settings.get(key) {
            None => Some(default.to_owned()),
            Some(value) => value.as_str().map(str::to_owned),
        }
    };
    let ladder = match given(args, "ladder") {
        Some(text) => text.to_owned(),
        None => setting("ladder", "generic-swe")?,
    };
    let level = match given(args, "level") {
        Some(text) => text.to_owned(),
        None => setting("target_level", "senior")?,
    };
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

/// True when PyYAML could read `text` in a way this module does not model:
/// anchors and aliases (shared objects dump with `&id001`), tags, merge
/// keys, directives, complex keys, a BOM or a carriage return.
fn odd_yaml(text: &str) -> bool {
    text.contains(['&', '*', '!', '\r', '\u{feff}'])
        || text.contains("<<")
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
    if !std::fs::symlink_metadata(src).ok()?.is_file() {
        return None;
    }
    let raw = std::fs::read(src).ok()?;
    if raw.starts_with(careerbrew_vault::MAGIC) || raw.starts_with(b"gAAAAA") {
        return None;
    }
    let text = String::from_utf8(raw).ok()?;
    if odd_yaml(&text) {
        return None;
    }
    let data = careerbrew_vault::json_yaml::yaml_read(&text).ok()?;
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
    std::fs::create_dir_all(&dir).ok()?;
    store.write_text(&path, &dump).ok()?;
    ok(format!("imported ladder {id}\n"), 0)
}

// ---------- work plan ----------

/// `f"{value:g}"`: six significant digits, trailing zeros dropped, and the
/// exponent form outside 1e-4 to 1e6.
fn py_g(value: f64) -> Option<String> {
    if !value.is_finite() {
        return None;
    }
    if value == 0.0 {
        return Some(if value.is_sign_negative() { "-0" } else { "0" }.into());
    }
    let sci = format!("{value:.5e}");
    let (mantissa, exp) = sci.split_once('e')?;
    let exp: i32 = exp.parse().ok()?;
    let trim = |text: &str| -> String {
        if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            text.to_owned()
        }
    };
    if (-4..6).contains(&exp) {
        let precision = (5 - exp) as usize;
        Some(trim(&format!("{value:.precision$}")))
    } else {
        let sign = if exp < 0 { '-' } else { '+' };
        Some(format!("{}e{sign}{:02}", trim(mantissa), exp.abs()))
    }
}

/// `float(value)` for a stored task field, or `default` where Python's
/// `_num` falls back. None for a value whose `float()` this does not model
/// (text, a huge int).
fn py_num(value: Option<&Value>, default: f64) -> Option<f64> {
    let Some(value) = value else {
        return Some(default);
    };
    if let Some(b) = value.as_bool() {
        return Some(if b { 1.0 } else { 0.0 });
    }
    if value.is_null() || value.is_array() || value.is_object() {
        return Some(default);
    }
    if value.is_string() {
        return None;
    }
    if (value.is_i64() || value.is_u64()) && value.as_f64()?.abs() > 1e15 {
        return None;
    }
    let number = value.as_f64()?;
    Some(if number.is_finite() { number } else { default })
}

/// `priorities.estimate(t)`.
fn py_estimate(task: &Map) -> Option<f64> {
    let hours = py_num(task.get("estimate_h"), 1.0)?;
    Some(if hours.is_finite() && hours > 0.0 && hours <= 200.0 {
        hours
    } else {
        1.0
    })
}

/// Days since 1970-01-01 for a strict `YYYY-MM-DD`, or Some(None) for a date
/// of that shape that does not exist (`date.fromisoformat` raises, which
/// `rank` reads as no due date). None for another shape.
fn civil_days(text: &str) -> Option<Option<i64>> {
    let b = text.as_bytes();
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || ![0, 1, 2, 3, 5, 6, 8, 9]
            .iter()
            .all(|&i| b[i].is_ascii_digit())
    {
        return None;
    }
    let year: i64 = text[0..4].parse().ok()?;
    let month: i64 = text[5..7].parse().ok()?;
    let day: i64 = text[8..10].parse().ok()?;
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let last = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return Some(None),
    };
    if year < 1 || day < 1 || day > last {
        return Some(None);
    }
    // Howard Hinnant's days_from_civil.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(Some(era * 146_097 + doe - 719_468))
}

/// One ranked task: its id, score, promotion bonus and estimate.
struct Ranked {
    id: String,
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
/// Python does, with no `project_priority` setting (so no project bonus).
fn rank(ctx: &Ctx, gaps: &[(String, f64)]) -> Option<Vec<Ranked>> {
    let settings = read_map_yaml(&ctx.root.join("settings.yaml"))?;
    if careerbrew_career::truthy(settings.get("project_priority")) {
        return None;
    }
    let lid = target(ctx)?.0;
    let day = when::strftime(&py_now(ctx)?, "%Y-%m-%d");
    let today = civil_days(&day)??;
    let push = careerbrew_projects::growth::push(&ctx.root, day.parse().ok()?).ok()?;
    let top = py_max(gaps.iter().map(|(_, p)| *p));
    let top = if top == 0.0 { 1.0 } else { top };
    let file = read_map_yaml(&ctx.root.join("work").join("tasks.yaml"))?;
    let tasks = match file.get("tasks") {
        None => Vec::new(),
        Some(value) => value.as_array()?.clone(),
    };
    let mut out = Vec::new();
    for task in &tasks {
        let task = task.as_object()?;
        // `_migrate` rewrites an old `link`; that path stays Python.
        if task.contains_key("link") {
            return None;
        }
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
        let mut urgency = py_num(task.get("urgency"), 3.0)?;
        if let Some(due) = task.get("due") {
            if careerbrew_career::truthy(Some(due)) {
                let days = match due.as_str() {
                    Some(text) => civil_days(text)?,
                    // `str(True)` never parses; a number may (`20261120`).
                    None if due.is_boolean() => None,
                    None => return None,
                };
                if days.is_some_and(|d| d - today <= 2) {
                    urgency += 3.0;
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
        let mut dims = careerbrew_projects::growth::ladder_tags(tags);
        if dims.is_empty() {
            dims = ladder_grade::dims_of(&title, Some(&lid))
                .ok()?
                .iter()
                .map(|c| c.as_str().map(str::to_owned))
                .collect::<Option<_>>()?;
        }
        let best = py_max(dims.iter().map(|c| {
            gaps.iter()
                .rev()
                .find(|(id, _)| id == c)
                .map_or(0.0, |(_, p)| *p)
        }));
        let bonus = 3.0 * best / top;
        let impact = py_num(task.get("impact"), 3.0)?;
        let estimate = py_estimate(task)?;
        let size = if estimate > 0.25 { estimate } else { 0.25 };
        let score = (impact + urgency + bonus + grown) / size.sqrt();
        if !score.is_finite() || !bonus.is_finite() {
            return None;
        }
        out.push(Ranked {
            id,
            score: py::round(score, 2),
            bonus: py::round(bonus, 2),
            estimate,
        });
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
fn plain_repr(value: f64) -> Option<String> {
    (value == 0.0 || (value.abs() >= 1e-4 && value.abs() < 1e15)).then(|| py::float_repr(value))
}

fn work_plan(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    // A terminal shows each title; that output stays Python.
    if ctx.terminal() {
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
        .map(|g| (g.id.clone(), g.priority))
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
        let row = format!(
            "- {} score {} promo+{} est {}h  (title hidden; run in your terminal)",
            task.id,
            plain_repr(task.score)?,
            plain_repr(task.bonus)?,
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
// Build reports for non-terminal callers. Inputs outside the JSON subset and
// cases that could display business text stay with Python.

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

/// The standup settings `standup.window` reads, in the forms served here.
struct StandupCfg {
    days: Vec<i64>,
    hh: u32,
    mm: u32,
    minutes: i64,
    mode: &'static str,
    tz: String,
    proof_minutes: i64,
    me: Vec<String>,
}

/// The window `standup.window` returns, as the report prints it.
struct StandupWindow {
    range: standup::Window,
    end_day: String,
    since: String,
    until: String,
    compares: String,
    tz_name: String,
}

/// Text that is printable ASCII only, so every Python string operation on
/// it (`split`, `strip`, `\d`, `json.dumps`, `yaml.safe_load`) agrees with
/// the byte operations here.
fn printable(text: &str) -> bool {
    text.bytes().all(|b| (0x20..0x7f).contains(&b))
}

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

/// `standup.window`'s settings, or None for a value Python could read
/// another way or crash on.
fn standup_cfg(ctx: &Ctx) -> Option<StandupCfg> {
    let settings = read_map_yaml(&ctx.root.join("settings.yaml"))?;
    let falsy = |key: &str| !careerbrew_career::truthy(settings.get(key));
    let days: Vec<i64> = match settings.get("standup_days") {
        None => vec![0, 1, 2, 3, 4],
        Some(value) => value
            .as_array()?
            .iter()
            .map(|d| if d.is_boolean() { None } else { d.as_i64() })
            .collect::<Option<_>>()?,
    };
    if days.is_empty() {
        return None;
    }
    let time = match settings.get("standup_time") {
        None => "10:00",
        Some(value) => value.as_str()?,
    };
    let (h, m) = time.split_once(':')?;
    let short =
        |part: &str| (1..=2).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit());
    if !short(h) || !short(m) {
        return None;
    }
    let (hh, mm): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    if hh > 23 || mm > 59 {
        return None;
    }
    let minutes = match settings.get("standup_minutes") {
        None => 15,
        Some(value) if !value.is_boolean() => value.as_i64()?,
        Some(_) => return None,
    };
    if !(0..=100_000).contains(&minutes) {
        return None;
    }
    let mode = if falsy("standup_window") {
        "previous-day"
    } else {
        match settings.get("standup_window")?.as_str()? {
            "previous-day" => "previous-day",
            "since-last" => "since-last",
            _ => return None,
        }
    };
    let proof_minutes = match settings.get("standup_proof_minutes") {
        None => 60,
        Some(v) => v.as_i64()?,
    };
    let me = if falsy("standup_me") {
        vec![]
    } else {
        strings(settings.get("standup_me"))?
    };
    if !falsy("project_priority") {
        strings(settings.get("project_priority"))?;
    }
    let tz = if falsy("standup_tz") {
        zone_name(ctx)?
    } else {
        let name = settings.get("standup_tz")?.as_str()?;
        let shape = name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_+-/".contains(&b));
        if !shape || when::zone(name).is_err() {
            return None;
        }
        name.to_owned()
    };
    Some(StandupCfg {
        days,
        hh,
        mm,
        minutes,
        mode,
        tz,
        proof_minutes,
        me,
    })
}

/// `standup.window(now)`, or None when Python would raise or when the
/// start day has a UTC offset change (its wall time could read two ways).
fn standup_window(ctx: &Ctx, cfg: &StandupCfg) -> Option<StandupWindow> {
    let tz = when::zone(&cfg.tz).ok()?;
    let end = when::into(&py_now(ctx)?, tz);
    let end_naive = end.naive_local();
    let end_wall = end_naive.and_utc().timestamp();
    let mut day = end.date_naive();
    if cfg.mode == "previous-day" {
        day = day.pred_opt()?;
    }
    for _ in 0..15 {
        let weekday: i64 = day.format("%u").to_string().parse::<i64>().ok()? - 1;
        if cfg.days.contains(&weekday) {
            let start_naive = day.and_hms_opt(cfg.hh, cfg.mm, 0)?;
            let start_wall = start_naive.and_utc().timestamp();
            if start_wall + cfg.minutes * 60 <= end_wall {
                let start = when::attach(start_naive, tz);
                let offsets: Vec<i32> = [day.and_hms_opt(0, 0, 0)?, day.and_hms_opt(23, 59, 59)?]
                    .into_iter()
                    .map(|naive| when::attach(naive, tz).offset().local_minus_utc())
                    .collect();
                if offsets
                    .iter()
                    .any(|o| *o != start.offset().local_minus_utc())
                {
                    return None;
                }
                let label = "%a %b %d, %H:%M";
                return Some(StandupWindow {
                    range: standup::Window {
                        start,
                        end,
                        zone: tz,
                        minutes: cfg.proof_minutes,
                    },
                    end_day: end.date_naive().to_string(),
                    since: when::strftime(&start, label),
                    until: when::strftime(&end, label),
                    compares: when::strftime(&start, "%a %b %d"),
                    tz_name: cfg.tz.clone(),
                });
            }
        }
        day = day.pred_opt()?;
    }
    None
}

/// The rows of a JSONL store file, or None when a line break, a read or a
/// row could read another way in Python.
fn standup_jsonl(path: &Path) -> Option<Vec<Value>> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let text = store
        .read_text(path, Some(""), true)
        .ok()?
        .unwrap_or_default();
    if text.chars().any(|c| {
        matches!(
            c,
            '\r' | '\u{0b}'
                | '\u{0c}'
                | '\u{1c}'
                | '\u{1d}'
                | '\u{1e}'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        )
    }) {
        return None;
    }
    Some(
        store
            .read_jsonl(path, true)
            .ok()?
            .iter()
            .map(careerbrew_setup::value::from_canon)
            .collect(),
    )
}

/// `standup.updated(saved_at, w)`, for a saved time with an offset.
fn standup_updated(saved_at: &str, w: &StandupWindow, cfg: &StandupCfg) -> Option<String> {
    if saved_at.is_empty() {
        return Some(String::new());
    }
    let b = saved_at.as_bytes();
    if b.len() != 25 || !printable(saved_at) || b[10] != b'T' || !matches!(b[19], b'+' | b'-') {
        return None;
    }
    let (naive, offset) = when::parse(saved_at).ok()?;
    let at = when::into(&when::fixed(naive, offset?), when::zone(&cfg.tz).ok()?);
    Some(if at.date_naive().to_string() == w.end_day {
        format!("updated {}", when::strftime(&at, "%H:%M"))
    } else {
        format!("updated {}", when::strftime(&at, "%a %b %d, %H:%M"))
    })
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
    let (stdout, code) = standup_report(args, ctx, terms)?;
    let ms = started.elapsed().as_millis().to_string();
    let quote = |text: &str| {
        let mut out = String::new();
        crate::render::py_string(text, &mut out);
        out
    };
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

fn standup_report(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<(String, i32)> {
    if ctx.terminal() {
        return None;
    }
    let mut inputs = serde_json::json!({});
    for key in ["rows", "talk", "extra", "proof"] {
        if let Some(name) = given(args, key) {
            if name.starts_with('~') || !Path::new(name).is_file() {
                return None;
            }
            let text = std::fs::read_to_string(name).ok()?;
            let data: Value = serde_json::from_str(&text).ok()?;
            // The reference loader is YAML, even on a JSON file.
            if careerbrew_setup::value::yaml_read(&text).ok()? != data {
                return None;
            }
            inputs[key] = data;
        }
    }
    let save_notes = ["talk", "extra", "proof"]
        .iter()
        .any(|key| inputs.get(*key).is_some());
    let root = ctx.root.to_str()?;
    if !plain_root(root) {
        return None;
    }
    let cfg = standup_cfg(ctx)?;
    let w = standup_window(ctx, &cfg)?;
    let stamp = when::iso_seconds(&py_now(ctx)?);
    let rows_path = ctx.root.join("work/standup.json");
    let saved = match inputs.get("rows") {
        Some(data) => standup::parse_rows(data, &stamp)?,
        None => careerbrew_career::read_json(&rows_path, Value::Null).ok()?,
    };
    let rows = saved["rows"].as_array();
    if !saved.is_null() && rows.is_none() {
        return None;
    }
    let updated = standup_updated(
        match saved.get("saved_at") {
            None | Some(Value::Null) => "",
            Some(v) => v.as_str()?,
        },
        &w,
        &cfg,
    )?;
    let notes_path = ctx.root.join("work/standup-notes.json");
    let current = careerbrew_career::read_json(&notes_path, Value::Null).ok()?;
    let notes = if save_notes {
        standup::parse_notes(&w.range, &saved, &current, &inputs, &stamp)?
    } else {
        current
    };
    if save_notes || std::fs::symlink_metadata(&notes_path).is_ok() {
        // Python owns deletion of expired notes. Do not bypass that write.
        if notes["window"] != when::iso(&w.range.start)
            || (!careerbrew_career::truthy(notes.get("talk"))
                && !careerbrew_career::truthy(notes.get("extra"))
                && !notes["proof"].is_object())
            || (!notes["talk"].is_null() && !notes["talk"].is_object())
            || (!notes["proof"].is_null() && !notes["proof"].is_object())
        {
            return None;
        }
    }
    let report = standup::build(
        &w.range,
        standup::Inputs {
            saved: &saved,
            notes: &notes,
            evidence: &standup_jsonl(&ctx.root.join("work/evidence.jsonl"))?,
            feed: &standup_jsonl(&ctx.root.join("work/feed/events.jsonl"))?,
            ranked: &careerbrew_projects::project_priority::entries(&ctx.root).ok()?,
            me: &cfg.me,
        },
    )?;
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
        for message in &failed {
            say(message.strip_suffix('\n').unwrap_or(message));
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
    if args.flag("show") {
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
    for dir in ["work", "work/feed", "out"] {
        std::fs::create_dir_all(ctx.root.join(dir)).ok()?;
    }
    // After a successful save, never restart the transaction in Python.
    for (path, value, fields) in [
        (&rows_path, &saved, row_fields),
        (&notes_path, &notes, note_fields),
    ] {
        if !fields.is_empty() {
            if careerbrew_career::write_json(path, value).is_err() {
                return Some(("error: could not save standup data\n".into(), 1));
            }
            standup_emit(ctx, fields);
        }
    }
    if std::fs::write(&page, html).is_err() {
        return Some(("error: could not write standup page\n".into(), 1));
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
    Some((out, 0))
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

/// `date.fromisoformat` for the plain `YYYY-MM-DD` form of a valid date
/// only; any other form Python may read (or reject) goes to Python.
fn iso_day(text: &str) -> Option<()> {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    if ![0..4, 5..7, 8..10]
        .into_iter()
        .all(|r| b[r].iter().all(u8::is_ascii_digit))
    {
        return None;
    }
    let year: u32 = text[0..4].parse().ok()?;
    let month: u32 = text[5..7].parse().ok()?;
    let day: u32 = text[8..10].parse().ok()?;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let last = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (year >= 1 && (1..=last).contains(&day)).then_some(())
}

/// `daylog.history()`: the kept log days, newest first, at most 60. A name
/// Python could match or print differently (not UTF-8, a control character,
/// a case variant of the pattern, a symlink) goes to Python.
fn log_history(dir: &Path) -> Option<Vec<String>> {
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

/// `day log`: only `--list`, and `--date` for a day whose log is already
/// kept (no rebuild: `daylog.save` builds the plan and stays Python). With
/// `--show`, only the hidden-text line when stdout is not a terminal (no
/// policy grants access: `run` checks it before calling this handler).
fn day_log(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let started = std::time::Instant::now();
    let (dir, there) = day_dir(ctx)?;
    let out = if args.flag("list") {
        let days = if there {
            log_history(&dir)?
        } else {
            Vec::new()
        };
        let mut out = format!("{} kept log(s)", days.len());
        if !days.is_empty() {
            let head: Vec<&str> = days.iter().take(14).map(String::as_str).collect();
            out.push_str(": ");
            out.push_str(&head.join(", "));
        }
        out.push('\n');
        out
    } else if args.text("date").is_none() {
        let (mut line, saved) = super::rust28c::log_today(ctx)?;
        if !saved {
            return Some(Outcome {
                stdout: "error: could not save today's log (breaks US-59)\n".into(),
                stderr: String::new(),
                code: 1,
                emit_event: true,
            });
        }
        if args.flag("show") {
            line.push_str("log text hidden: stdout is not a terminal and no plugin policy allows agents to read business data (open it in the web app)\n");
        }
        line
    } else {
        let date = args.text("date")?;
        iso_day(date)?;
        if !there || (args.flag("show") && ctx.terminal()) {
            return None;
        }
        let path = dir.join(format!("log-{date}.md"));
        if !path.exists() {
            return None;
        }
        let store_ctx = careerbrew_vault::transfer::Context::from_env().ok()?;
        store_ctx.store().read_text(&path, None, false).ok()??;
        if args.flag("show") {
            "log text hidden: stdout is not a terminal and no plugin policy allows agents to read business data (open it in the web app)\n".to_owned()
        } else {
            String::new()
        }
    };
    // A new log already created the folder. Never refuse after saving it.
    if args.flag("list") || args.text("date").is_some() {
        std::fs::create_dir_all(&dir).ok()?;
    }
    let quote = |text: &str| {
        let mut out = String::new();
        crate::render::py_string(text, &mut out);
        out
    };
    // `cli.run` with `saves` (`time_saved.COMMAND_ACTION`), as for
    // `work standup`: the shared row has no field for it.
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
