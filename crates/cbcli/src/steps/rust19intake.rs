//! US-129. Plan the proof merge and its snapshots before writing either store.
use super::proof_ids::plain_id;
use super::rust16::{out, pin_clock};
use super::rust24::{emit_json, quoted};
use super::Ctx;
use crate::{args::Parsed, Outcome};
use careerbrew_setup::value::{from_canon, to_canon};
use careerbrew_vault::{canon::Canon, json_yaml::json_line, store::Store, transfer::Context};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const STEP: super::Step = super::Step {
    id: "rust-19intake",
    commands: &["work.proofs.save", "work.proofs.import"],
    run,
};

fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let argument = if name == "work.proofs.save" {
        args.text("file")?
    } else {
        args.text("folder")?
    };
    let stdin = name == "work.proofs.save" && argument == "-";
    let path_arg = crate::events::expand_user(argument, std::env::var("HOME").ok())?;
    let terms = ctx.say_terms()?;
    let vault = Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    pin_clock(&ctx.root)?;
    let now = careerbrew_teacher::now_local(&ctx.root)
        .to_utc()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    let unsupported = |message: &str| out(format!("error: {message} (breaks US-129)\n"), 2);
    // The launcher keeps a piped proof list, so a hand-over can give it to
    // Python again. Without that copy, this invocation owns what it has read.
    let kept = std::env::var_os("CAREERBREW_NATIVE_STDIN_BUFFERED").is_some_and(|flag| flag == "1");
    let plan_and_write = || -> Option<Outcome> {
        let mut input = String::new();
        if stdin && std::io::stdin().read_to_string(&mut input).is_err() {
            return (!kept).then(|| unsupported("cannot read the proofs file"));
        }
        if !stdin {
            if let Some(message) = bad_input(name, &path_arg)? {
                return Some(unsupported(message));
            }
        }
        // A rating or a one-to-one record that stands beside a proof list,
        // saved after the list.
        let mut beside = None;
        let mut meeting = None;
        if name == "work.proofs.save" {
            let text = if stdin {
                Some(input.clone())
            } else {
                std::fs::read_to_string(&path_arg).ok()
            };
            if let Some((kind, value, listed)) = text.as_deref().and_then(one_to_one_part) {
                if !listed {
                    let said = super::one_to_one::save(ctx, &store, kind, &value);
                    return super::said(said, &terms, super::Said::One);
                }
                // With the step off, the list is saved as before (#10).
                if super::one_to_one::on(&ctx.root, super::one_to_one::PREDICT) {
                    meeting = Some((kind, value));
                }
            }
            if let Some((rating, listed)) = text.as_deref().and_then(rating_part) {
                if !listed {
                    let json = args.flag("json");
                    return Some(super::claim_draft::save_rating(ctx, &store, &rating, json));
                }
                // A rating of the wrong shape refuses the whole file.
                if let Err(shape) = careerbrew_career::claim_check::Rating::parse(&rating) {
                    return Some(unsupported(shape));
                }
                beside = Some(rating);
            }
        }
        let mut skipped = 0usize;
        let (action, verb, items) = match name {
            "work.proofs.save" => {
                let read = if stdin {
                    proof_items(&input)
                } else {
                    save_file(&path_arg)
                };
                match read? {
                    Ok(items) => ("save", "saved", items),
                    Err(message) => return Some(unsupported(message)),
                }
            }
            "work.proofs.import" => match cache(&store, &path_arg)? {
                Ok((items, lost)) => {
                    skipped = lost;
                    ("import", "imported", items)
                }
                Err(message) => return Some(unsupported(message)),
            },
            _ => return None,
        };
        let mut records = Vec::new();
        for (index, item) in items.iter().enumerate() {
            if let Some(mut record) = record(item, args, &now) {
                // A repeated save with an automatic timestamp is not a fresh judgment.
                if item
                    .get("judged_at")
                    .is_some_and(|v| !v.is_null() && v != "")
                {
                    record["explicit_judgment"] = json!(true);
                }
                records.push(record);
                continue;
            }
            // `None`: Python may accept this proof, so only Python decides.
            let why = refusal(item, args.text("verdict"));
            if action == "import" {
                why?;
                match raw_row(item, args, &now)? {
                    Some(record) => records.push(record),
                    None => skipped += 1,
                }
                continue;
            }
            return match why {
                Some(why) => Some(unsupported(&format!("proof {}: {why}", index + 1))),
                None => (stdin && !kept).then(|| {
                    unsupported(&format!(
                        "proof {}: check the proof fields and save it again",
                        index + 1
                    ))
                }),
            };
        }
        let snapshots = plan_snapshots(ctx, &mut records)?;
        let mut saved = store_records(
            ctx,
            &store,
            (action, verb),
            args.flag("json"),
            (records, skipped),
            snapshots,
            &now,
        )?;
        if let Some(rating) = beside.filter(|_| saved.code == 0) {
            let rated = super::claim_draft::save_rating(ctx, &store, &rating, false);
            if rated.code != 0 {
                // The shape was read before the save, so only the write fails.
                let why = "the proofs are saved, the rating is not: save the file again";
                return Some(super::claim_draft::fail(why, "US-129"));
            }
            // With `--json` the answer stays the one object of the proofs.
            if !args.flag("json") {
                saved.stdout.push_str(&rated.stdout);
            }
        }
        if let Some((kind, value)) = meeting.filter(|_| saved.code == 0) {
            let kept = super::one_to_one::save(ctx, &store, kind, &value);
            saved.code = kept.code;
            if !args.flag("json") {
                saved.stdout.push_str(&kept.stdout);
            } else if kept.code != 0 {
                // The answer stays the one object of the proofs.
                saved.stderr = super::say_text(kept.stdout.trim_end(), &terms);
            }
        }
        Some(saved)
    };
    let result = plan_and_write().or_else(|| {
        (stdin && !kept).then(|| unsupported("could not save the proofs from standard input"))
    })?;
    if args.flag("json") && (result.code == 0 || !result.stderr.is_empty()) {
        Some(result)
    } else {
        super::said(result, &terms, super::Said::One)
    }
}

fn refused(why: &str) -> Outcome {
    out(format!("error: {why} (breaks US-129)\n"), 2)
}

fn store_records(
    ctx: &Ctx,
    store: &Store,
    (action, verb): (&str, &str),
    json: bool,
    (records, skipped): (Vec<Value>, usize),
    snapshots: BTreeMap<PathBuf, String>,
    now: &str,
) -> Option<Outcome> {
    let path = ctx.root.join("work/proofs/records.jsonl");
    let lock = careerbrew_vault::lock::writer_lock(&path);
    if !super::record_state::usable(&ctx.root, &lock) {
        return None;
    }
    let io_failure =
        || super::rust14::cli_error(ctx, "work.proofs", "oserror", "could not save proofs");
    let existed = lock.is_file();
    let result = careerbrew_vault::lock::with_exact_lock(&lock, || {
        let before = store.read_jsonl(&path, false).ok()?;
        let mut rows = before.iter().map(from_canon).collect::<Vec<_>>();
        // Refuse a representation we could not write back without changing it.
        for (original, row) in before.iter().zip(&rows) {
            if json_line(original).ok()? != json_line(&to_canon(row)).ok()? {
                return None;
            }
        }
        // #673: keyed names, for the saved proofs first and then these.
        let mut records = records;
        let old_names = super::proof_ids::needs_move(&ctx.root, &rows);
        let key = match super::proof_ids::open(store, &ctx.root, &rows) {
            Ok(key) => key,
            Err(why) => return Some(refused(why)),
        };
        for record in &mut records {
            for source in record["sources"].as_array_mut()? {
                let name = source["snapshot"].as_str().map(|name| key.snapshot(name));
                if let Some(name) = name {
                    source["snapshot"] = json!(name);
                }
            }
        }
        let moved = old_names && super::proof_ids::migrate(&mut rows, &key);
        let counts = fold_records(&mut rows, records, &key, now)?;
        let new_snapshots = snapshots
            .into_iter()
            .map(|(path, text)| {
                let name = key.snapshot(path.file_stem()?.to_str()?);
                let keyed = path.with_file_name(format!("{name}.txt"));
                Some((path, keyed, text))
            })
            .collect::<Option<Vec<_>>>()?
            .into_iter()
            // A file with the old plain name is moved below, not new (#673).
            .filter(|(plain, keyed, _)| {
                super::rust24::absent(plain) && super::rust24::absent(keyed)
            })
            .map(|(_, keyed, text)| (keyed, text))
            .collect::<Vec<_>>();
        let snapshot_count = new_snapshots.len();
        let Intake {
            added,
            merged,
            unchanged,
            older,
            retired,
            ids,
        } = counts;
        let text = if json {
            let mut summary = json!({"added":added,"merged":merged,"unchanged":unchanged,"skipped":skipped,"snapshots":snapshot_count,"retired":retired,"ids":ids});
            if older != 0 {
                summary["older_judgments_ignored"] = json!(older);
            }
            json_line(&to_canon(&summary)).ok()?
        } else {
            let mut text = format!(
                "proofs {verb}: {added} added, {merged} merged, {unchanged} unchanged, {skipped} skipped; {snapshot_count} new snapshot(s)\n"
            );
            if older != 0 {
                let plural = if older == 1 { "" } else { "s" };
                text.push_str(&format!(
                    "  {older} older judgment{plural} ignored. The newer judgment stays.\n"
                ));
            }
            if retired != 0 {
                text.push_str(&format!(
                    "  {retired} of them stay retired: readers skip a retired proof\n"
                ));
            }
            if skipped != 0 {
                text.push_str("  skipped: an entry or a source file that could not be read (no claim, no url, a bad field, or a file outside the folder)\n");
            }
            text
        };
        if old_names {
            if let Err(why) = super::proof_ids::move_snapshots(store, &ctx.root, &key) {
                return Some(refused(why));
            }
        } else if added + merged != 0 && key.keep(store, &ctx.root).is_err() {
            return Some(io_failure());
        }
        for (path, text) in new_snapshots {
            if !super::record_state::usable(&ctx.root, &path)
                || store.write_text(&path, &text).is_err()
            {
                return Some(io_failure());
            }
        }
        if moved || added + merged != 0 {
            let rows = rows.iter().map(to_canon).collect::<Vec<_>>();
            if store.write_jsonl(&path, &rows).is_err() {
                return Some(io_failure());
            }
        }
        emit_json(
            ctx,
            "work.proofs",
            &[
                (
                    "action",
                    quoted(if action == "save" { "save" } else { "import" }),
                ),
                ("status", quoted("ok")),
                ("added", added.to_string()),
                ("merged", merged.to_string()),
                ("unchanged", unchanged.to_string()),
                ("skipped", skipped.to_string()),
                ("snapshots", snapshot_count.to_string()),
            ],
        );
        Some(out(text, 0))
    });
    match result {
        Ok(outcome) if existed => outcome,
        Ok(outcome) => Some(outcome.unwrap_or_else(io_failure)),
        Err(_) => Some(io_failure()),
    }
}

/// `Some(message)` when Python refuses the input before it reads any proof.
/// `Some(None)` means the input goes on to the save.
fn bad_input(name: &str, path: &str) -> Option<Option<&'static str>> {
    if name == "work.proofs.import" {
        let folder = path;
        if folder.is_empty() || folder.starts_with('~') {
            return Some(None);
        }
        let missing = match std::fs::metadata(folder) {
            Ok(meta) => !meta.is_dir(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
            // Python raises on any other failure, such as no permission.
            Err(_) => return None,
        };
        return Some(missing.then_some("the evidence cache folder does not exist"));
    }
    let file = path;
    if file == "-" || file.is_empty() || file.starts_with('~') {
        return Some(None);
    }
    Some(match std::fs::read_to_string(file) {
        // One line of words is a YAML scalar, never a list or a mapping.
        Ok(text) => {
            let line = text.strip_suffix('\n').unwrap_or(&text);
            (!line.is_empty() && line.chars().all(|c| c == ' ' || c.is_ascii_alphabetic()))
                .then_some(NO_PROOF_LIST)
        }
        // Missing, or not UTF-8 text.
        Err(error) => matches!(
            error.kind(),
            std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData
        )
        .then_some("cannot read the proofs file"),
    })
}

/// The entries of a proofs file, or Python's refusal of it.
fn save_file(file: &str) -> Option<Result<Vec<Value>, &'static str>> {
    if file == "-" || file.starts_with('~') || !Path::new(file).is_file() {
        return None;
    }
    proof_items(&std::fs::read_to_string(file).ok()?)
}

/// The proofs of one text, from a file or from standard input.
fn proof_items(text: &str) -> Option<Result<Vec<Value>, &'static str>> {
    let data = match proof_yaml(text)? {
        Ok(data) => data,
        Err(()) => return Some(Err(NOT_YAML)),
    };
    let items = list_entries(plain(&data)?);
    // Python refuses a lone surrogate only in a snapshot, and reads it elsewhere.
    if items.iter().flatten().any(stray_surrogate) {
        return None;
    }
    Some(items.ok_or(NO_PROOF_LIST))
}

/// The `rating:` mapping of a file that holds the manager's rating (#9).
fn rating_part(text: &str) -> Option<(Value, bool)> {
    let data = plain(&proof_yaml(text)?.ok()?)?;
    Some((data.get("rating")?.clone(), listed(&data)))
}

fn listed(data: &Value) -> bool {
    LIST_KEYS.iter().any(|key| data[*key].is_array())
}

/// The one-to-one record a mapping holds (issue #10).
fn one_to_one_part(text: &str) -> Option<(&'static str, Value, bool)> {
    let data = plain(&proof_yaml(text)?.ok()?)?;
    ["prediction", "outcome"]
        .into_iter()
        .find_map(|kind| Some((kind, data.get(kind)?.clone(), listed(&data))))
}

const NOT_YAML: &str = "the file is not JSON or YAML";

/// Both proof lists and cache indexes use Python's safe loader.
fn proof_yaml(text: &str) -> Option<Result<Canon, ()>> {
    use careerbrew_vault::pyyaml_read::{read, NoValue};
    // A backslash in a plain, single-quoted or block scalar is literal.
    let parsed = read(text).or_else(|why| {
        if !text.contains("\\u") {
            return Err(why);
        }
        let marked =
            careerbrew_vault::pyyaml_read::retry_quoted(text, |s| mark_surrogates(s, false))
                .ok_or(why)?;
        read(&marked)
    });
    match parsed {
        Ok(data) => Some(Ok(data)),
        Err(NoValue::Error) => Some(Err(())),
        Err(NoValue::Refused(_)) => unclosed_flow(text).then_some(Err(())),
    }
}

/// With no quote and no comment, every bracket of a flow document is an
/// indicator, so more openers than closers cannot be read.
fn unclosed_flow(text: &str) -> bool {
    let text = text.trim();
    let count = |marks: [char; 2]| text.matches(marks).count();
    text.starts_with(['{', '['])
        && !text.contains(['"', '\'', '#'])
        && count(['{', '[']) > count(['}', ']'])
}

/// Stands for a lone surrogate escape, which Rust text cannot hold.
const SURROGATE: &str = "\u{10fffd}surrogate\u{10fffd}";

fn mark_surrogates(text: &str, json_pairs: bool) -> String {
    let code = |at: &str| {
        let hex = at.strip_prefix("\\u")?.get(..4)?;
        u32::from_str_radix(hex, 16).ok()
    };
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('\\') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let (taken, kept) = match code(rest) {
            Some(0xd800..=0xdbff)
                if json_pairs && matches!(code(&rest[6..]), Some(0xdc00..=0xdfff)) =>
            {
                (12, true)
            }
            // PyYAML leaves even adjacent halves as separate code points.
            Some(0xd800..=0xdfff) => (6, false),
            // Any other escape passes whole, so `\\\\ud800` stays text.
            _ => (1 + rest[1..].chars().next().map_or(0, char::len_utf8), true),
        };
        if kept {
            out.push_str(&rest[..taken]);
        } else {
            // Keep the code unit for snapshots that Python serializes as JSON.
            out.push_str(SURROGATE);
            out.push_str(&rest[2..6].to_ascii_lowercase());
        }
        rest = &rest[taken..];
    }
    out.push_str(rest);
    out
}

const NO_PROOF_LIST: &str = "the file holds a list of proofs, or {proofs: [...]}";
const LIST_KEYS: &[&str] = &["proofs", "claims", "entries", "items"];
const INDEX_NAMES: &[&str] = &["index.json", "index.yaml", "index.yml", "index.jsonl"];

/// The fields whose text a YAML date would change: Python refuses a date
/// there, or writes it in another shape.
const DATELESS_KEYS: &[&str] = &[
    "project",
    "co_owners",
    "co-owners",
    "metric",
    "value",
    "metric_scope",
    "scope",
    "url",
    "source_url",
    "sources",
    "files",
    "file",
    "path",
    "snapshot",
    "content",
    "raw",
    "text",
    "body",
];

/// Keep YAML dates in claims and projects non-text through `from_canon`
/// so the normal proof checks report the first invalid field in Python's order.
fn plain(data: &Canon) -> Option<Value> {
    fn keep(data: &Canon, key: &str) -> Option<Canon> {
        Some(match data {
            // Serialize structured snapshots before conversion to JSON Value,
            // where Infinity and NaN would turn into null.
            Canon::List(_) | Canon::Map(_) | Canon::Float(_) if TEXT_FIELDS.contains(&key) => {
                use careerbrew_vault::json_yaml::json_compact_python;
                let mut json = json_compact_python(data).ok()?;
                // Restore escapes after quoting so literal backslashes stay doubled.
                if json.contains("surrogate") {
                    let marker = json_compact_python(&Canon::Str(SURROGATE.into())).ok()?;
                    json = json.replace(marker.trim_matches('"'), r"\u");
                }
                Canon::Str(json)
            }
            // A boolean also fails the whole-number check, unlike null.
            Canon::Float(n) if !n.is_finite() && key == "round" => Canon::Bool(true),
            // A non-finite timestamp must fail validation, never become a missing time.
            Canon::Float(n) if !n.is_finite() && FETCH_FIELDS.contains(&key) => Canon::Float(1e20),
            Canon::Float(n) if !n.is_finite() && key == "metric" => Canon::Str(if n.is_nan() {
                "nan".into()
            } else {
                n.to_string()
            }),
            Canon::Float(n)
                if !n.is_finite()
                    && (DATELESS_KEYS.contains(&key)
                        || matches!(
                            key,
                            "date" | "window" | "status" | "role" | "verdict" | "judged_at"
                        )) =>
            {
                return None
            }
            Canon::Date(_) | Canon::DateTime(_) if matches!(key, "claim" | "project") => {
                Canon::Bool(true)
            }
            Canon::Date(day) if key == "metric" => Canon::Str(day.clone()),
            Canon::DateTime(time) if key == "date" || key == "window" => {
                Canon::Date(time.get(..10)?.to_owned())
            }
            Canon::Date(_) | Canon::DateTime(_) if DATELESS_KEYS.contains(&key) => return None,
            // The items of a list are values of the same field.
            Canon::List(items) => Canon::List(
                items
                    .iter()
                    .map(|item| keep(item, key))
                    .collect::<Option<_>>()?,
            ),
            Canon::Map(pairs) => Canon::Map(
                pairs
                    .iter()
                    .map(|(name, value)| {
                        let key = match name {
                            Canon::Str(name) => name.as_str(),
                            _ => "",
                        };
                        Some((name.clone(), keep(value, key)?))
                    })
                    .collect::<Option<_>>()?,
            ),
            other => other.clone(),
        })
    }
    Some(from_canon(&keep(data, "")?))
}

fn list_entries(mut data: Value) -> Option<Vec<Value>> {
    if let Some(fields) = data.as_object_mut() {
        let key = LIST_KEYS
            .iter()
            .find(|&&name| fields.get(name).is_some_and(Value::is_array))?;
        data = fields.remove(*key)?;
    }
    match data {
        Value::Array(items) => Some(items),
        _ => None,
    }
}

/// The entries of a cache folder, and how many entries and files are skipped.
type Cache = (Vec<Value>, usize);

fn cache(store: &Store, folder: &str) -> Option<Result<Cache, &'static str>> {
    if folder.starts_with('~') || folder.is_empty() {
        return None;
    }
    let canonical = Path::new(folder).canonicalize().ok()?;
    let mut paths = Vec::new();
    for entry in std::fs::read_dir(folder).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name();
        let name = name.to_str()?;
        if INDEX_NAMES.contains(&name) {
            continue;
        }
        if name.ends_with(".jsonl") {
            if !entry.file_type().ok()?.is_file() {
                return None;
            }
            paths.push(entry.path());
        }
    }
    paths.sort();
    if let Some(index) = INDEX_NAMES
        .iter()
        .map(|name| Path::new(folder).join(name))
        .find(|path| path.is_file())
    {
        paths.insert(0, index);
    }
    if paths.is_empty() {
        return Some(Err("the folder has no index file (index.json, index.yaml or index.jsonl) and no *.jsonl file"));
    }
    let mut items = Vec::new();
    let mut skipped = 0;
    for path in paths {
        let Ok(text) = store.read_text_nofollow(&path, false) else {
            // Python counts a plain file that is not UTF-8 and goes on.
            let bytes = std::fs::read(&path).ok()?;
            if bytes.starts_with(careerbrew_vault::MAGIC) || std::str::from_utf8(&bytes).is_ok() {
                return None;
            }
            skipped += 1;
            continue;
        };
        let modified = stamp_of(&path)?;
        if path.extension().is_some_and(|ext| ext == "jsonl") {
            for line in careerbrew_policy::text::splitlines(&text) {
                let line = careerbrew_policy::text::strip(line);
                // A line that is no object is skipped, whatever else it is.
                if line.starts_with('{') {
                    match json_line_value(line)? {
                        Some(item) => items.push((item, modified.clone())),
                        None => skipped += 1,
                    }
                } else if !line.is_empty() {
                    skipped += 1;
                }
            }
        } else {
            let data = match proof_yaml(&text)? {
                Ok(data) => data,
                Err(()) => {
                    skipped += 1;
                    continue;
                }
            };
            for entry in index_entries(&data)? {
                if stray_surrogate(&entry) {
                    return None;
                }
                items.push((entry, modified.clone()));
            }
        }
    }
    let mut imported = Vec::new();
    for (mut item, fallback) in items {
        let Some(fields) = item.as_object_mut() else {
            skipped += 1;
            continue;
        };
        let listed = fields.remove("files");
        let one = fields.remove("file");
        let listed = listed.filter(|value| !value.is_null()).or(one);
        let sources = fields
            .remove("sources")
            .map(|value| value.as_array().cloned())
            .unwrap_or_else(|| Some(Vec::new()))?;
        let mut kept = Vec::new();
        let mut add = |found: Option<Value>| match found {
            Some(source) => kept.push(source),
            None => skipped += 1,
        };
        for source in sources {
            if cache_name(&source).is_some() {
                add(cache_source(store, &canonical, &source, None)?);
            } else {
                add(Some(source));
            }
        }
        let files = match listed {
            Some(Value::Array(files)) => files,
            Some(file @ (Value::String(_) | Value::Object(_))) => vec![file],
            _ => Vec::new(),
        };
        for source in files {
            add(cache_source(store, &canonical, &source, fields.get("url"))?);
        }
        const OWN: &[&str] = &[
            "url",
            "fetched_at",
            "fetched",
            "fetch_time",
            "snapshot",
            "content",
            "raw",
            "text",
            "body",
        ];
        if kept.is_empty() && fields.get("url").is_some_and(truthy) {
            kept.push(Value::Object(
                OWN.iter()
                    .filter_map(|key| Some(((*key).to_owned(), fields.get(*key)?.clone())))
                    .filter(|(_, value)| !value.is_null())
                    .collect(),
            ));
        }
        for source in &mut kept {
            if let Some(url) = source.as_str() {
                *source = json!({"url": url, "fetched_at": fallback});
            } else if let Some(source) = source.as_object_mut() {
                let timed = FETCH_FIELDS.iter().any(|key| {
                    source
                        .get(*key)
                        .is_some_and(|value| !value.is_null() && value != "")
                });
                if !timed {
                    source.insert("fetched_at".into(), json!(fallback));
                }
            }
        }
        for key in OWN {
            fields.remove(*key);
        }
        fields.insert("sources".into(), json!(kept));
        imported.push(item);
    }
    Some(Ok((imported, skipped)))
}

/// Keep Python's JSON extensions out of strings and preserve duplicate keys.
fn json_line_value(line: &str) -> Option<Option<Value>> {
    use careerbrew_vault::json_yaml::json_read;
    match json_read(line).or_else(|_| json_read(&mark_surrogates(line, true))) {
        Ok(data) => {
            let item = plain(&data)?;
            (!stray_surrogate(&item)).then_some(Some(item))
        }
        Err(_) => serde_json::from_str::<Value>(line)
            .err()?
            .is_eof()
            .then_some(None),
    }
}

/// Python's truth of a JSON value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(fields) => !fields.is_empty(),
    }
}

/// The cache file a source names: `file or path`, by Python's truth.
fn cache_name(source: &Value) -> Option<&Value> {
    ["file", "path"]
        .iter()
        .find_map(|key| source.get(*key).filter(|value| truthy(value)))
}

fn stamp_of(path: &Path) -> Option<String> {
    let modified = path.metadata().ok()?.modified().ok()?;
    Some(
        chrono::DateTime::<chrono::Utc>::from(modified)
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
    )
}

/// The entries of an index, in the order of the file, as Python's dict keeps
/// them: a repeated key stays at its first place and has its last value.
fn index_entries(data: &Canon) -> Option<Vec<Value>> {
    if let Canon::List(items) = data {
        return items.iter().map(plain).collect();
    }
    let Canon::Map(all) = data else { return None };
    let all = in_file_order(all);
    let mut claims = &all;
    let inner;
    // The first list key that holds a list or a mapping wins.
    if let Some(found) = LIST_KEYS.iter().find_map(|name| {
        all.iter().find(|(key, value)| {
            matches!(key, Canon::Str(key) if key == name)
                && matches!(value, Canon::List(_) | Canon::Map(_))
        })
    }) {
        match found.1 {
            Canon::List(items) => return items.iter().map(plain).collect(),
            Canon::Map(fields) => {
                inner = in_file_order(fields);
                claims = &inner;
            }
            _ => {}
        }
    }
    claims
        .iter()
        .map(|(claim, data)| {
            let claim = claim_value(claim);
            // A date is no text, so it is no list of files either.
            let listed = matches!(data, Canon::Str(_) | Canon::List(_));
            let data = plain(data)?;
            Some(if let Value::Object(mut fields) = data {
                fields.entry("claim").or_insert(claim);
                Value::Object(fields)
            } else if listed {
                json!({"claim": claim, "files": data})
            } else {
                // Not an entry: the import counts it as skipped.
                Value::Null
            })
        })
        .collect()
}

fn in_file_order(pairs: &[(Canon, Canon)]) -> Vec<(&Canon, &Canon)> {
    let mut out: Vec<(&Canon, &Canon)> = Vec::new();
    for (key, value) in pairs {
        match out.iter_mut().find(|(seen, _)| *seen == key) {
            Some(entry) => entry.1 = value,
            None => out.push((key, value)),
        }
    }
    out
}

/// A claim written as a key. A number or a date is no text, and Python
/// refuses such a claim.
fn claim_value(key: &Canon) -> Value {
    match key {
        Canon::Str(key) => json!(key),
        _ => json!(0),
    }
}

const TEXT_FIELDS: &[&str] = &["snapshot", "content", "raw", "text", "body"];
const FETCH_FIELDS: &[&str] = &["fetched_at", "fetched", "fetch_time"];

fn cache_source(
    store: &Store,
    folder: &Path,
    source: &Value,
    default_url: Option<&Value>,
) -> Option<Option<Value>> {
    let Some(name) = source
        .as_str()
        .or_else(|| cache_name(source)?.as_str())
        .filter(|name| !careerbrew_policy::text::strip(name).is_empty())
    else {
        return Some(None);
    };
    let actual = match folder.join(name).canonicalize() {
        Ok(actual) => actual,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(None),
        Err(_) => return None,
    };
    if !actual.starts_with(folder) || !actual.is_file() {
        return Some(None);
    }
    let text = store.read_text_nofollow(&actual, false).ok()?;
    let mut fields = serde_json::from_str::<Value>(&text)
        .ok()
        .filter(|inner| {
            (inner.get("url").or_else(|| inner.get("source_url"))).is_some()
                && TEXT_FIELDS
                    .iter()
                    .any(|key| inner.get(key).is_some_and(|value| !value.is_null()))
        })
        .and_then(|inner| inner.as_object().cloned())
        .unwrap_or_else(|| serde_json::Map::from_iter([("snapshot".into(), json!(text))]));
    if let Some(meta) = source.as_object() {
        fields.extend(
            meta.iter()
                .filter(|(key, _)| !matches!(key.as_str(), "file" | "path"))
                .map(|(key, value)| (key.clone(), value.clone())),
        );
    }
    let own = ["url", "source_url"]
        .iter()
        .find_map(|key| fields.get(*key).filter(|value| truthy(value)));
    let Some(url) = own.or_else(|| default_url.filter(|value| truthy(value))) else {
        return Some(None);
    };
    let stamp = if let Some(value) = first_field(&fields, FETCH_FIELDS) {
        value.as_str()?.to_owned()
    } else {
        stamp_of(&actual)?
    };
    Some(Some(
        json!({"url":url, "fetched_at":stamp, "snapshot":first_field(&fields, TEXT_FIELDS)?}),
    ))
}

fn first_field<'a>(fields: &'a serde_json::Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    keys.iter()
        .find_map(|key| fields.get(*key).filter(|value| !value.is_null()))
}

fn plan_snapshots(
    ctx: &Ctx,
    records: &mut [Value],
) -> Option<BTreeMap<std::path::PathBuf, String>> {
    let mut planned = BTreeMap::new();
    for record in records {
        for source in record["sources"].as_array_mut()? {
            let fields = source.as_object_mut()?;
            let Some(raw) = fields.remove("snapshot_text") else {
                continue;
            };
            let text = raw.as_str()?;
            let sha = careerbrew_sessions::digest(text);
            let path = ctx
                .root
                .join("work/proofs/snapshots")
                .join(format!("{sha}.txt"));
            if !super::record_state::usable(&ctx.root, &path) {
                return None;
            }
            fields.insert("snapshot".into(), json!(sha));
            planned.insert(path, text.to_owned());
        }
    }
    Some(planned)
}

fn source(item: &Value) -> Option<Value> {
    let fields = item.as_object()?;
    let url = fields
        .get("url")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .or_else(|| fields.get("source_url").and_then(Value::as_str))?;
    let url = careerbrew_policy::text::strip(url);
    let fetched = fetch_stamp(first_field(fields, FETCH_FIELDS)?)?;
    if url.is_empty()
        || url.chars().count() > 2000
        || url.chars().any(careerbrew_policy::text::is_space)
    {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https") {
        return None;
    }
    let rest = rest.split('#').next()?;
    let (location, query) = rest.split_once('?').unwrap_or((rest, ""));
    let (host, path) = location.split_once('/').unwrap_or((location, ""));
    let hostname = match host.split_once(':') {
        Some((name, port)) if port.parse::<u16>().is_ok() => name,
        _ => host,
    };
    if hostname.is_empty()
        || !hostname
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b".-".contains(&c))
    {
        return None;
    }
    let mut url = format!("{scheme}://{}/{path}", host.to_ascii_lowercase());
    url.truncate(url.trim_end_matches('/').len());
    if !query.is_empty() {
        url.push('?');
        url.push_str(query);
    }
    let mut row = json!({"url":url,"fetched_at":fetched,"snapshot":""});
    if let Some(value) = first_field(fields, TEXT_FIELDS) {
        let snapshot = match value {
            Value::String(text) => text.clone(),
            other => careerbrew_vault::json_yaml::json_compact_python(&to_canon(other)).ok()?,
        };
        if snapshot.chars().count() > 2_000_000 {
            return None;
        }
        row["snapshot_text"] = json!(snapshot);
    }
    Some(row)
}

fn fetch_stamp(value: &Value) -> Option<String> {
    use chrono::{DateTime, SecondsFormat, Utc};
    if let Some(stamp) = value.as_str() {
        let stamp = careerbrew_policy::text::strip(stamp);
        if stamp.is_empty() || stamp.starts_with("0000") {
            return None;
        }
        instant(stamp).map(|_| stamp.to_owned())
    } else {
        let seconds = value.as_f64()?.floor();
        let utc = DateTime::<Utc>::from_timestamp(seconds as i64, 0)?;
        Some(utc.to_rfc3339_opts(SecondsFormat::Secs, false))
    }
}

fn date_window(value: Option<&Value>) -> Option<(String, String)> {
    use chrono::{Months, NaiveDate};
    let day = |value: &str| {
        let value = careerbrew_policy::text::strip(value);
        let day = NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?;
        (value.len() == 10 && !value.starts_with("0000") && day.to_string() == value)
            .then(|| day.to_string())
    };
    let Some(value) = value.filter(|v| !v.is_null() && v.as_str() != Some("")) else {
        return Some((String::new(), String::new()));
    };
    let (start, end) = match value {
        Value::Object(fields) => (
            day(fields.get("start")?.as_str()?)?,
            day(fields.get("end")?.as_str()?)?,
        ),
        Value::Array(dates) if dates.is_empty() => (String::new(), String::new()),
        Value::Array(dates) if dates.len() == 2 => {
            (day(dates[0].as_str()?)?, day(dates[1].as_str()?)?)
        }
        Value::String(date) => match careerbrew_policy::text::strip(date) {
            value if value.len() == 7 => {
                let start = day(&format!("{value}-01"))?;
                let first = NaiveDate::parse_from_str(&start, "%Y-%m-%d").ok()?;
                let last = first.checked_add_months(Months::new(1))?.pred_opt()?;
                (start, last.to_string())
            }
            value => match value.split_once("..") {
                Some((start, end)) => (day(start)?, day(end)?),
                None => (day(value)?, day(value)?),
            },
        },
        _ => return None,
    };
    (start <= end).then_some((start, end))
}

fn owner_names(value: Option<&Value>) -> Option<Vec<String>> {
    let names = match value {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(names)) => names.split(',').collect(),
        Some(Value::Array(names)) => names.iter().map(Value::as_str).collect::<Option<_>>()?,
        _ => return None,
    };
    let mut seen = BTreeSet::new();
    Some(
        names
            .into_iter()
            .map(careerbrew_policy::text::strip)
            .filter(|name| !name.is_empty() && seen.insert(*name))
            .map(str::to_owned)
            .collect(),
    )
}

pub(super) fn proof_token(value: &str) -> String {
    let lower = careerbrew_policy::text::lower(careerbrew_policy::text::strip(value));
    let mut token = String::new();
    let mut separator = false;
    for ch in lower.chars() {
        if ch == '_' || careerbrew_policy::text::is_space(ch) {
            if !separator {
                token.push('-');
            }
            separator = true;
        } else {
            token.push(ch);
            separator = false;
        }
    }
    token
}

fn record(item: &Value, args: &Parsed, now: &str) -> Option<Value> {
    let fields = item.as_object()?;
    let snapshot_refused = match item.get("sources") {
        Some(Value::Array(sources)) => sources.iter().any(bad_snapshot),
        _ => item.get("url").is_some_and(truthy) && bad_snapshot(item),
    };
    if snapshot_refused {
        return None;
    }
    let text = |k: &str| match item.get(k) {
        None | Some(Value::Null) => Some(""),
        Some(v) => v.as_str().map(careerbrew_policy::text::strip),
    };
    let claim = text("claim")?;
    if claim.is_empty() || item["claim"].as_str()?.chars().count() > 2000 {
        return None;
    }
    let window = fields
        .get("window")
        .filter(|value| !value.is_null() && value.as_str() != Some(""));
    let (start, end) = date_window(window.or_else(|| fields.get("date")))?;
    let status = proof_token(text("status")?);
    let status = match status.as_str() {
        "proof-of-concept" => "poc",
        "review" => "in-review",
        "in-progress" => "draft",
        other => other,
    };
    let role = proof_token(text("role")?);
    let verdict = proof_token(match text("verdict")? {
        "" => args.text("verdict").unwrap_or("unjudged"),
        value => value,
    });
    let round = match item.get("round") {
        Some(v) if !v.is_null() => v.as_i64()?,
        _ => args.int("round").unwrap_or(0),
    };
    let metric_field = fields.get("metric");
    let metric = metric_field
        .filter(|v| !v.is_object())
        .or_else(|| metric_field?.get("value"));
    let metric = metric
        .filter(|v| !v.is_null())
        .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
        .unwrap_or_default();
    let scope = metric_field
        .and_then(|v| v.get("scope"))
        .and_then(Value::as_str)
        .filter(|scope| !scope.is_empty())
        .unwrap_or(text("metric_scope")?);
    let scope = if scope.is_empty() {
        text("scope")?
    } else {
        scope
    };
    let metric = careerbrew_policy::text::strip(&metric);
    let scope = careerbrew_policy::text::strip(scope);
    let owners = owner_names(
        fields
            .get("co_owners")
            .filter(|v| !v.is_null())
            .or_else(|| fields.get("co-owners")),
    )?;
    if round < 0
        || !matches!(
            status,
            "" | "shipped"
                | "merged"
                | "in-review"
                | "draft"
                | "poc"
                | "research"
                | "closed"
                | "open"
        )
        || !matches!(role.as_str(), "" | "led" | "co-led" | "executed")
        || !matches!(verdict.as_str(), "pass" | "fail" | "unjudged")
        || (verdict == "pass" && (role.is_empty() || status.is_empty() || start.is_empty()))
        || (!metric.is_empty() && scope.is_empty())
    {
        return None;
    }
    let mut sources: Vec<Value> = Vec::new();
    if let Some(list) = item.get("sources").filter(|v| !v.is_null()) {
        for s in list.as_array()? {
            let normalized = source(s)?;
            if let Some(existing) = sources
                .iter_mut()
                .find(|existing| existing["url"] == normalized["url"])
            {
                *existing = normalized;
            } else {
                sources.push(normalized);
            }
        }
    } else if item
        .get("url")
        .and_then(Value::as_str)
        .is_some_and(|url| !url.is_empty())
    {
        sources.push(source(item)?);
    }
    let key = if sources.len() == 1 {
        format!("url:{}", sources[0]["url"].as_str()?)
    } else {
        format!("claim:{}", normalized_claim(claim)?)
    };
    let id = plain_id(&key);
    let judged = if verdict == "unjudged" {
        String::new()
    } else if let Some(value) = item
        .get("judged_at")
        .filter(|v| !v.is_null() && v.as_str() != Some(""))
    {
        fetch_stamp(value)?
    } else {
        now.to_owned()
    };
    Some(
        json!({"id":id,"key":key,"claim":claim,"project":text("project")?,"start":start,"end":end,
        "role":role,"status":status,"metric":metric,"metric_scope":scope,"co_owners":owners,"sources":sources,
        "verdict":verdict,"round":round,"judged_at":judged,"saved_at":now,"updated_at":now,"history":[]}),
    )
}

/// The default verdict cannot hold a raw row, so it is kept as unjudged.
/// `Some(None)` means Python skips the row; `None` means only Python knows.
fn raw_row(item: &Value, args: &Parsed, now: &str) -> Option<Option<Value>> {
    let mut raw = item.clone();
    if let Some(fields) = raw.as_object_mut() {
        if !fields.get("verdict").is_some_and(truthy) {
            fields.insert("verdict".into(), json!("unjudged"));
        }
    }
    match record(&raw, args, now) {
        Some(record) => Some(Some(record)),
        None => refusal(&raw, None).map(|_| None),
    }
}

const BAD_DAY: &str = "a day is written YYYY-MM-DD";
const BAD_FETCH: &str = "a fetch time is an ISO time, such as 2026-12-01T09:30:00+00:00";

/// Why Python refuses a proof that `record` could not build. The checks run in
/// Python's order, and `None` means this cannot say for certain.
fn refusal(item: &Value, verdict: Option<&str>) -> Option<&'static str> {
    let Some(fields) = item.as_object() else {
        return Some("a proof is a mapping with a claim");
    };
    let claim = fields.get("claim").and_then(Value::as_str);
    let Some(claim) = claim.filter(|claim| !careerbrew_policy::text::strip(claim).is_empty())
    else {
        return Some("a proof needs a claim");
    };
    if claim.chars().count() > 2000 {
        return Some("a claim holds at most 2000 characters");
    }
    let window = fields
        .get("window")
        .filter(|value| !value.is_null() && value.as_str() != Some(""))
        .or_else(|| fields.get("date"));
    let dated = date_window(window);
    if dated.is_none() {
        return window_refusal(window?);
    }
    // A text field of the wrong type leaves the answer to Python.
    let text = |key: &str| match fields.get(key) {
        None | Some(Value::Null) => Some(""),
        Some(value) => value.as_str().map(careerbrew_policy::text::strip),
    };
    let metric = match fields.get("metric") {
        Some(Value::Object(metric)) => metric.get("value"),
        other => other,
    };
    let metric = match metric {
        None | Some(Value::Null) => "",
        Some(Value::String(metric)) => careerbrew_policy::text::strip(metric),
        Some(Value::Number(_)) => "0",
        Some(_) => return None,
    };
    let nested = fields.get("metric").and_then(|metric| metric.get("scope"));
    if !metric.is_empty()
        && !nested.is_some_and(truthy)
        && text("metric_scope")?.is_empty()
        && text("scope")?.is_empty()
    {
        return Some("a metric needs its scope: what it measures and for whom");
    }
    match fields.get("sources") {
        None | Some(Value::Null) => {
            if fields.get("url").is_some_and(truthy) {
                if let Some(why) = source_refusal(item) {
                    return Some(why);
                }
            }
        }
        Some(Value::Array(sources)) => {
            if let Some(why) = sources.iter().find_map(source_refusal) {
                return Some(why);
            }
        }
        Some(_) => return Some("sources is a list"),
    }
    let verdict = match text("verdict")? {
        "" => verdict.unwrap_or("unjudged"),
        value => value,
    };
    let verdict = proof_token(verdict);
    if !matches!(verdict.as_str(), "pass" | "fail" | "unjudged") {
        return Some("verdict is one of: pass, fail, unjudged");
    }
    match fields.get("round") {
        None | Some(Value::Null) => {}
        Some(round) if round.as_u64().is_some() => {}
        Some(_) => return Some("round is a whole number, 0 or more"),
    }
    let status = proof_token(text("status")?);
    if !matches!(
        status.as_str(),
        "" | "proof-of-concept" | "review" | "in-progress"
    ) && !STATUSES.contains(&status.as_str())
    {
        return Some(
            "status is one of: shipped, merged, in-review, draft, poc, research, closed, open",
        );
    }
    let role = proof_token(text("role")?);
    if !matches!(role.as_str(), "" | "led" | "co-led" | "executed") {
        return Some("role is one of: led, co-led, executed");
    }
    if verdict == "pass" && (status.is_empty() || role.is_empty() || dated?.0.is_empty()) {
        return Some("a proof with verdict pass needs a status, a role and a date or window");
    }
    if !matches!(
        fields.get("project"),
        None | Some(Value::Null | Value::String(_))
    ) {
        return Some("project is text");
    }
    let owners = fields
        .get("co_owners")
        .filter(|value| !value.is_null())
        .or_else(|| fields.get("co-owners"));
    owner_names(owners)
        .is_none()
        .then_some("co-owners is a list of names")
}

/// Why `date_window` could not read a window that Python also refuses.
pub(super) fn window_refusal(value: &Value) -> Option<&'static str> {
    let day = |value: &str| date_window(Some(&json!([value, value]))).map(|(start, _)| start);
    let pair = match value {
        Value::Array(dates) if dates.len() != 2 => {
            return Some("a window is two days: start and end")
        }
        Value::Array(dates) => (dates[0].as_str()?, dates[1].as_str()?),
        Value::String(date) => match date.split_once("..") {
            Some((start, end)) => (start, end),
            None => return Some(BAD_DAY),
        },
        _ => return None,
    };
    match (day(pair.0), day(pair.1)) {
        (Some(start), Some(end)) if start > end => Some("a window ends on or after its start"),
        (Some(_), Some(_)) => None,
        _ => Some(BAD_DAY),
    }
}

/// Why Python refuses one source. `None` also covers a source it accepts.
fn holds_surrogate(value: &Value) -> bool {
    match value {
        Value::String(text) => text.contains(SURROGATE),
        Value::Array(items) => items.iter().any(holds_surrogate),
        Value::Object(fields) => fields.values().any(holds_surrogate),
        _ => false,
    }
}

fn source_refusal(item: &Value) -> Option<&'static str> {
    // Python checks the address and the fetch time before the snapshot.
    source_fields_refusal(item).or_else(|| bad_snapshot(item).then_some("a snapshot is UTF-8 text"))
}

/// The snapshot Python stores is the first text field that is not null.
fn bad_snapshot(source: &Value) -> bool {
    source
        .as_object()
        .and_then(|fields| first_field(fields, TEXT_FIELDS))
        .and_then(Value::as_str)
        .is_some_and(|text| text.contains(SURROGATE))
}

/// A lone surrogate anywhere but in a snapshot.
fn stray_surrogate(item: &Value) -> bool {
    let mut rest = item.clone();
    if let Some(fields) = rest.as_object_mut() {
        fields.remove("note");
    }
    let drop_snapshot = |source: &mut Value| {
        if let Some(fields) = source.as_object_mut() {
            let chosen = TEXT_FIELDS
                .iter()
                .find(|key| fields.get(**key).is_some_and(|v| !v.is_null()));
            let bad = chosen
                .and_then(|key| fields[*key].as_str())
                .is_some_and(|s| s.contains(SURROGATE));
            fields.retain(|key, _| {
                !TEXT_FIELDS.contains(&key.as_str()) || (!bad && chosen == Some(&key.as_str()))
            });
        }
    };
    if let Some(sources) = rest.get_mut("sources").and_then(Value::as_array_mut) {
        sources.iter_mut().for_each(drop_snapshot);
    } else if rest.get("url").is_some_and(truthy) {
        drop_snapshot(&mut rest);
    }
    holds_surrogate(&rest)
}

fn source_fields_refusal(item: &Value) -> Option<&'static str> {
    // Python reads a text source as `{url: text}`.
    let text_source;
    let fields = match item {
        Value::Object(fields) => fields,
        Value::String(url) => {
            text_source = serde_json::Map::from_iter([("url".to_owned(), json!(url))]);
            &text_source
        }
        _ => return Some("a source is a URL or {url, fetched_at, snapshot}"),
    };
    let url = ["url", "source_url"]
        .iter()
        .find_map(|key| fields.get(*key).filter(|value| truthy(value)))
        .and_then(Value::as_str)
        .map(careerbrew_policy::text::strip);
    let Some(_) = url.filter(|url| {
        !url.is_empty()
            && url.chars().count() <= 2000
            && !url.chars().any(careerbrew_policy::text::is_space)
    }) else {
        return Some("a source needs a url with no spaces");
    };
    let fetched = FETCH_FIELDS.iter().find_map(|key| {
        fields
            .get(*key)
            .filter(|value| !value.is_null() && value.as_str() != Some(""))
    });
    match fetched {
        None | Some(Value::Bool(_)) => {
            Some("a source needs fetched_at: when its snapshot was read")
        }
        // Python reads more ISO forms, and each starts with a year. Only a
        // text with no year is refused here.
        Some(Value::String(text)) => {
            let year = careerbrew_policy::text::strip(text).bytes().take(4);
            (year.filter(u8::is_ascii_digit).count() < 4).then_some(BAD_FETCH)
        }
        Some(value @ Value::Number(_)) => fetch_stamp(value).is_none().then_some(BAD_FETCH),
        Some(_) => None,
    }
}

const STATUSES: &[&str] = &[
    "shipped",
    "merged",
    "in-review",
    "draft",
    "poc",
    "research",
    "closed",
    "open",
];

#[derive(Default)]
struct Intake {
    added: usize,
    merged: usize,
    unchanged: usize,
    older: usize,
    retired: usize,
    ids: Vec<String>,
}

fn normalized_claim(claim: &str) -> Option<String> {
    Some(
        careerbrew_policy::text::lower(claim)
            .split(|c: char| !careerbrew_policy::text::is_alnum(c) && c != '_')
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn urls(row: &Value) -> Option<BTreeSet<String>> {
    row["sources"]
        .as_array()?
        .iter()
        .map(|source| Some(source["url"].as_str()?.to_owned()))
        .collect()
}

fn history(row: &Value) -> Option<&[Value]> {
    match row.get("history") {
        None => Some(&[]),
        Some(Value::Array(entries)) if entries.iter().all(Value::is_object) => Some(entries),
        _ => None,
    }
}

fn claim_matches(row: &Value, claim: &str) -> Option<bool> {
    if normalized_claim(row["claim"].as_str()?)? == claim {
        return Some(true);
    }
    for entry in history(row)? {
        if entry["kind"] == "correct" && entry["field"] == "claim" {
            if let Some(old) = entry["old"].as_str() {
                if normalized_claim(old)? == claim {
                    return Some(true);
                }
            }
        }
    }
    Some(false)
}

/// Find the same proof before changing the record. A reused source may
/// support multiple separately judged claims.
fn target(rows: &[Value], new: &Value) -> Option<(String, Option<usize>)> {
    let new_urls = urls(new)?;
    let claim = normalized_claim(new["claim"].as_str()?)?;
    let mut key = new["key"].as_str()?.to_owned();
    // A row with no `key` field still has its plain id.
    let by_key = |key: &str| {
        let id = plain_id(key);
        rows.iter()
            .position(|row| row["key"] == key || row["id"] == id)
    };
    let mut current = Vec::new();
    let mut corrected = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        if !new_urls.is_disjoint(&urls(row)?) {
            if normalized_claim(row["claim"].as_str()?)? == claim {
                current.push(index);
            } else if claim_matches(row, &claim)? {
                corrected.push(index);
            }
        }
    }
    let matches = if current.is_empty() {
        &corrected
    } else {
        &current
    };
    let mut found = by_key(&key);
    if let Some(index) = found {
        if new["verdict"] != "unjudged"
            && rows[index]["verdict"].as_str()? != "unjudged"
            && !claim_matches(&rows[index], &claim)?
        {
            key.push_str(&format!(" claim:{claim}"));
            found = by_key(&key);
        }
    }
    if let Some(index) = found.filter(|_| !new_urls.is_empty()) {
        let saved_urls = urls(&rows[index])?;
        let foreign = !saved_urls.is_empty() && saved_urls.is_disjoint(&new_urls);
        let outranked = !current.is_empty() && !current.contains(&index);
        let unclear = key.starts_with("claim:") && matches.len() > 1 && saved_urls != new_urls;
        if foreign || outranked || unclear {
            found = None;
        }
    }
    if found.is_none() {
        if matches.len() == 1 {
            found = matches.first().copied();
        } else {
            for index in matches {
                if urls(&rows[*index])? == new_urls {
                    found = Some(*index);
                    break;
                }
            }
        }
    }
    if found.is_none() && by_key(&key).is_some() {
        for url in new_urls {
            key.push_str(&format!(" url:{url}"));
        }
        found = by_key(&key);
    }
    Some((key, found))
}

fn corrected_fields(row: &Value) -> Option<HashSet<&str>> {
    let mut fields = HashSet::new();
    for item in history(row)? {
        if item["kind"] != "correct" {
            continue;
        }
        match item["field"].as_str()? {
            "when" => fields.extend(["start", "end"]),
            "co-owners" => {
                fields.insert("co_owners");
            }
            "metric-scope" => {
                fields.insert("metric_scope");
            }
            field => {
                fields.insert(field);
            }
        }
    }
    Some(fields)
}

fn instant(text: &str) -> Option<i64> {
    if text.is_empty() {
        return Some(i64::MIN);
    }
    // Offset-free stamps use UTC. Keep the original spelling in the record.
    let (time, offset) = careerbrew_vault::clock::parse(text).ok().or_else(|| {
        let day = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()?;
        Some((day.and_time(chrono::NaiveTime::MIN), None))
    })?;
    let utc = match offset {
        Some(zone) => time.checked_sub_offset(zone)?,
        None => time,
    };
    Some(utc.and_utc().timestamp_micros())
}

fn merge_record(row: &mut Value, new: &Value, now: &str, older: &mut usize) -> Option<bool> {
    const MERGED: &[&str] = &[
        "claim",
        "start",
        "end",
        "project",
        "status",
        "role",
        "co_owners",
        "metric",
        "metric_scope",
    ];
    let pinned = corrected_fields(row)?;
    let unjudged = row["verdict"].as_str()? == "unjudged";
    let judged = new["judged_at"].as_str()?;
    let order = if judged.is_empty() {
        std::cmp::Ordering::Less
    } else if unjudged {
        std::cmp::Ordering::Greater
    } else {
        instant(judged)?.cmp(&instant(
            row.get("judged_at").map_or(Some(""), Value::as_str)?,
        )?)
    };
    if order.is_lt() && !judged.is_empty() {
        *older += 1;
    }
    let newer = !order.is_lt();
    let rewrites = newer || unjudged;
    let reclaims = rewrites
        && !pinned.contains("claim")
        && normalized_claim(row["claim"].as_str()?)? != normalized_claim(new["claim"].as_str()?)?;
    let metric_pinned = pinned.contains("metric") || pinned.contains("metric_scope");
    let mut changes = Vec::new();
    for field in MERGED {
        let clear = reclaims && !(metric_pinned && matches!(*field, "metric" | "metric_scope"));
        if rewrites
            && !pinned.contains(field)
            && new[*field] != row[*field]
            && (clear || (new[*field] != "" && new[*field] != json!([])))
        {
            changes.push(json!({"at":now, "kind":"merge", "field":field, "old":row[*field]}));
        }
    }
    for change in &changes {
        let field = change["field"].as_str()?;
        row[field] = new[field].clone();
    }
    let sources = row["sources"].as_array_mut()?;
    for source in new["sources"].as_array()? {
        let Some(old) = sources.iter_mut().rfind(|old| old["url"] == source["url"]) else {
            sources.push(source.clone());
            changes.push(json!({"at":now, "kind":"source", "field":"added"}));
            continue;
        };
        let fetched = source["fetched_at"].as_str()?;
        let previous = old["fetched_at"].as_str()?;
        let snapshot = source["snapshot"].as_str()?;
        let previous_snapshot = old["snapshot"].as_str()?;
        if (fetched != previous || (!snapshot.is_empty() && snapshot != previous_snapshot))
            && instant(fetched)? >= instant(previous)?
        {
            changes.push(
                json!({"at":now, "kind":"source", "field":"refetched", "old":{
                    "fetched_at":previous,"snapshot":old.get("snapshot")?
                }}),
            );
            old["fetched_at"] = source["fetched_at"].clone();
            if !snapshot.is_empty() {
                old["snapshot"] = json!(snapshot);
            }
        }
    }
    if newer
        && (new["verdict"] != row["verdict"]
            || new["round"] != row["round"]
            || (new["explicit_judgment"] == true && order.is_gt()))
    {
        changes.push(json!({"at":now,"kind":"verdict","old":{
            "verdict":row["verdict"],"round":row.get("round")?,"judged_at":row.get("judged_at").cloned().unwrap_or_else(|| json!(""))
        }}));
        for field in ["verdict", "round", "judged_at"] {
            row[field] = new[field].clone();
        }
    }
    if changes.is_empty() {
        return Some(false);
    }
    if row.get("history").is_none() {
        row["history"] = json!([]);
    }
    row["history"].as_array_mut()?.extend(changes);
    row["updated_at"] = json!(now);
    Some(true)
}

fn fold_records(
    rows: &mut Vec<Value>,
    incoming: Vec<Value>,
    ids: &super::proof_ids::Key,
    now: &str,
) -> Option<Intake> {
    let mut known = HashSet::new();
    for row in rows.iter() {
        if !known.insert(row["id"].as_str()?) {
            return None;
        }
    }
    let mut counts = Intake::default();
    for mut new in incoming {
        let (key, found) = target(rows, &new)?;
        let index = if let Some(index) = found {
            let row = &mut rows[index];
            if merge_record(row, &new, now, &mut counts.older)? {
                counts.merged += 1;
            } else {
                counts.unchanged += 1;
            }
            match row.get("retired") {
                Some(Value::Bool(true)) => counts.retired += 1,
                Some(Value::Object(fields)) if !fields.is_empty() => counts.retired += 1,
                None | Some(Value::Bool(false) | Value::Null | Value::Object(_)) => {}
                _ => return None,
            }
            index
        } else {
            new.as_object_mut()?.remove("explicit_judgment");
            let id = ids.id(&key);
            new["key"] = json!(key);
            new["id"] = json!(id);
            rows.push(new);
            counts.added += 1;
            rows.len() - 1
        };
        let id = rows[index]["id"].as_str()?.to_owned();
        if !counts.ids.contains(&id) {
            counts.ids.push(id);
        }
    }
    Some(counts)
}

#[cfg(test)]
mod tests {
    use super::super::proof_ids::Key;
    use super::*;

    const FIRST: &str = "2026-11-20T08:00:00+00:00";
    const LATER: &str = "2026-11-20T09:00:00+00:00";

    fn judged(claim: &str, fetched: &str) -> Value {
        record(
            &json!({
                "claim": claim, "verdict": "pass", "date": "2026-11-19",
                "status": "shipped", "role": "led", "url": "https://example.com/item",
                "fetched_at": fetched,
            }),
            &Parsed::default(),
            fetched,
        )
        .unwrap()
    }

    #[test]
    fn a_refetch_keeps_the_corrected_claim_snapshot_and_retirement() {
        let mut saved = judged("Original claim", FIRST);
        let id = saved["id"].clone();
        saved["claim"] = json!("Corrected claim");
        saved["sources"][0]["snapshot"] = json!("synthetic-snapshot");
        saved["history"] = json!([{"at":FIRST,"kind":"correct","field":"claim","old":"Original claim","reason":"Synthetic review"}]);
        saved["retired"] = json!({"at":FIRST,"reason":"Synthetic retirement"});
        let mut rows = vec![saved];
        let item = judged("Original claim", LATER);
        let counts =
            fold_records(&mut rows, vec![item.clone(), item], &Key::test(), LATER).unwrap();
        assert_eq!(
            (
                counts.added,
                counts.merged,
                counts.unchanged,
                counts.retired
            ),
            (0, 1, 1, 2)
        );
        assert_eq!(counts.ids, [id.as_str().unwrap()]);
        assert_eq!(rows[0]["claim"], "Corrected claim");
        assert_eq!(rows[0]["sources"][0]["snapshot"], "synthetic-snapshot");
        assert_eq!(rows[0]["history"][1]["field"], "refetched");
        assert_eq!(rows[0]["retired"]["reason"], "Synthetic retirement");
    }

    #[test]
    fn two_judged_claims_about_the_same_source_keep_two_ids() {
        let first = judged("Original claim", FIRST);
        let mut rows = vec![first.clone()];
        let item = judged("Separate claim", LATER);
        let counts = fold_records(&mut rows, vec![item], &Key::test(), LATER).unwrap();
        assert_eq!((counts.added, counts.merged), (1, 0));
        assert_eq!(rows[0], first);
        assert_ne!(rows[0]["id"], rows[1]["id"]);
        assert_eq!(
            rows[1]["key"],
            "url:https://example.com/item claim:separate claim"
        );
    }
}
