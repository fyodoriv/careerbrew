//! Native CLI handlers owned by `rust-12` (see `steps/mod.rs`): `learn list`,
//! `learn note`, and the text forms of `learn status` and `learn next`,
//! through the `careerbrew-learn` crate.
//!
//! Python's `cmd_learn_list` and `cmd_learn_note` (`src/careerbrew/cli.py`)
//! are the reference. Each handler checks every input it would read first
//! and refuses (Python then runs the command) on any form whose Python
//! result it cannot repeat exactly: a malformed record, an unknown clock
//! form, a missing key, a symlink on the note path, or any read error.
//!
//! Wave 4 adds `learn tour approve` and `learn tour export` for a tour that
//! does not exist (or a name that is not a tour name): Python's `ValueError`
//! and `KeyError` lines.
//!
//! Wave 7 adds `learn concepts`: `--check` in any data folder, the import's
//! "not imported" error, and an import into a plaintext data folder that
//! writes only `concepts.yaml` and the concepts deck (no stale list to
//! clear, no retest to drop), each for a concepts file in the shape
//! `concepts_ok` names.
use super::{Ctx, Said};
use crate::args::Parsed;
use crate::registry::Json;
use crate::{events, Outcome};
use careerbrew_learn::project as lp;
use careerbrew_policy::approvals::py_repr;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// The route keys this module serves. Each one must be routed `native` in
/// `config/native-routes.txt` and have a parity case in
/// `crates/cbcli/tests/step_rust12.rs`.
pub const COMMANDS: &[&str] = &[
    "learn.list",
    "learn.note",
    "learn.status",
    "learn.next",
    "learn.tour.approve",
    "learn.tour.export",
    "learn.concepts",
];

/// This module's entry in `super::STEPS`, collected by `build.rs`.
pub const STEP: super::Step = super::Step {
    id: "rust-12",
    commands: COMMANDS,
    run,
};

const BLOOM: &[&str] = &[
    "remember",
    "understand",
    "apply",
    "analyze",
    "evaluate",
    "create",
];
const CONFIDENCE: &[&str] = &["low", "medium", "high"];

/// Runs one of `COMMANDS`; None refuses (exit 64) and Python runs it.
pub fn run(name: &str, args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    if !ctx.root.is_absolute() {
        return None;
    }
    // Python reads `settings.yaml` for the clock and stops on a damaged one
    // (#2139). This comes before any write.
    super::rust16::zone_settings(&ctx.root)?;
    // Python prints each text through `privacy.redact` (`say`). The terms
    // are read first, so a refusal here comes before any write.
    let terms = ctx.say_terms()?;
    let (out, how) = match name {
        // One `say` per project, section or step line. These three write no
        // record, so `Said::Unknown` may refuse after the handler.
        "learn.list" => (list(ctx)?, Said::Unknown),
        "learn.status" => (status(args, ctx)?, Said::Unknown),
        "learn.next" => (next(args, ctx)?, Said::Unknown),
        // `say(project.note(...))` and `saved note ...` are one text each.
        "learn.note" => (note(args, ctx)?, Said::One),
        "learn.tour.approve" => (tour(args, ctx, true)?, Said::One),
        "learn.tour.export" => (tour(args, ctx, false)?, Said::One),
        // `--check` prints one `say` per problem and writes nothing; an
        // import prints one line.
        "learn.concepts" if args.flag("check") => (concepts(args, ctx)?, Said::Unknown),
        "learn.concepts" => (concepts(args, ctx)?, Said::One),
        _ => return None,
    };
    // An error line (exit 2) is one `say` text, printed after its event row.
    let how = if out.code == 2 { Said::One } else { how };
    super::said(out, &terms, how)
}

fn done(stdout: String) -> Option<Outcome> {
    Some(Outcome {
        stdout,
        stderr: String::new(),
        code: 0,
        emit_event: true,
    })
}

/// `paths.data_root()`: Python makes the root and sets its mode on every
/// call; `paths.sub` makes each parent folder.
fn touch_dirs(root: &Path, dirs: &[PathBuf]) -> Option<()> {
    std::fs::create_dir_all(root).ok()?;
    let _ = std::fs::set_permissions(root, std::fs::Permissions::from_mode(0o700));
    for dir in dirs {
        std::fs::create_dir_all(dir).ok()?;
    }
    Some(())
}

fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_symlink())
}

fn key_present() -> bool {
    careerbrew_vault::transfer::Context::from_env().is_ok_and(|ctx| ctx.key_file.is_file())
}

/// `calendar.now()` reads `CAREERBREW_NOW` with `fromisoformat`, the learn
/// crate with RFC 3339; serve only the form both read as the same instant
/// at whole seconds (`YYYY-MM-DDTHH:MM:SS` then `Z` or `+HH:MM`).
fn clock_ok() -> bool {
    let Ok(value) = careerbrew_vault::clock::read() else {
        return true;
    };
    if value.is_empty() {
        return true;
    }
    let bytes = value.as_bytes();
    let digits = |range: std::ops::Range<usize>| bytes[range].iter().all(u8::is_ascii_digit);
    let base = bytes.len() >= 19
        && digits(0..4)
        && bytes[4] == b'-'
        && digits(5..7)
        && bytes[7] == b'-'
        && digits(8..10)
        && bytes[10] == b'T'
        && digits(11..13)
        && bytes[13] == b':'
        && digits(14..16)
        && bytes[16] == b':'
        && digits(17..19);
    let zone = match &bytes[19.min(bytes.len())..] {
        b"Z" => true,
        [sign, h1, h2, b':', m1, m2] => {
            matches!(sign, b'+' | b'-') && [h1, h2, m1, m2].iter().all(|b| b.is_ascii_digit())
        }
        _ => false,
    };
    base && zone && careerbrew_learn::parse_at(&value).is_ok()
}

/// Why `learn list` or `work feed transcript` cannot go on (#2275).
pub(super) enum Stop {
    /// A key or an I/O error. Python says it.
    HandOver,
    /// The file, and what is wrong in it.
    Damaged(String, String),
    Repair(String),
}

pub(super) fn damaged<T>(file: &str, problem: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Damaged(file.to_owned(), problem.into()))
}

pub(super) fn filled(value: &serde_json::Value) -> bool {
    careerbrew_setup::value::bool_value(Some(value))
}

/// The text and the seal flag of this exact record, or None if absent.
pub(super) fn file_text(
    store: &Store,
    root: &Path,
    file: &str,
) -> Result<Option<(String, bool)>, Stop> {
    let path = root.join(file);
    if path.is_dir() {
        return damaged(file, "is a folder, not a file");
    }
    match store.read_record(&path, false) {
        Err(_) => Err(Stop::HandOver),
        Ok(None) => Ok(None),
        Ok(Some((bytes, sealed))) => match String::from_utf8(bytes) {
            Ok(text) => Ok(Some((text, sealed))),
            Err(_) => damaged(file, "is not UTF-8 text"),
        },
    }
}

/// One YAML or JSON file, by its extension. A missing file is None.
pub(super) fn load(
    store: &Store,
    root: &Path,
    file: &str,
) -> Result<Option<serde_json::Value>, Stop> {
    let Some((text, sealed)) = file_text(store, root, file)? else {
        return Ok(None);
    };
    if file.ends_with(".yaml") {
        let value = yaml(file, &text, sealed)?;
        return Ok(Some(careerbrew_setup::value::from_canon(&value)));
    }
    if let Some(value) = python_value(&text) {
        return Ok(Some(value));
    }
    let line = serde_json::from_str::<serde_json::Value>(&text).map_or_else(|e| e.line(), |_| 0);
    if file.starts_with("learn/") {
        let place = if !sealed && text.lines().count() > 1 {
            format!("line {line}")
        } else {
            "item 1".into()
        };
        return Err(Stop::Repair(careerbrew_vault::damaged::message(
            file,
            &place,
            "project record is not readable JSON",
            "restore it from a backup",
        )));
    }
    let problem = format!("is not valid JSON (line {line})");
    rejected(&text).and_then(|()| damaged(file, problem))
}

/// Parse project and team YAML before ingest. Other callers keep their own error policy.
fn yaml(file: &str, text: &str, sealed: bool) -> Result<Canon, Stop> {
    use careerbrew_vault::pyyaml_read::{read, NoValue};
    match read(text) {
        Ok(value) => Ok(value),
        Err(_) if file.starts_with("learn/") || file == "work/team.yaml" => {
            let key = if file == "work/team.yaml" {
                "team"
            } else if file.ends_with("concepts.yaml") && !file.contains("/decks/") {
                "concepts"
            } else {
                "cards"
            };
            let place = if sealed {
                format!("item 1, key {key}")
            } else {
                let line = careerbrew_vault::damaged::line_of(text, "yaml", &[key]).unwrap_or(1);
                format!("line {line}")
            };
            Err(Stop::Repair(careerbrew_vault::damaged::message(
                file,
                &place,
                &format!("key {key} is not readable YAML"),
                "restore it from a backup",
            )))
        }
        Err(NoValue::Error) => damaged(file, "is not valid YAML"),
        Err(NoValue::Refused(_)) => Err(Stop::HandOver),
    }
}

/// `json.loads`. Python also takes `NaN`, `Infinity` and a lone surrogate.
/// This app only counts and compares these files, so it never writes the
/// values that stand for them.
pub(super) fn python_value(text: &str) -> Option<serde_json::Value> {
    use super::rust13::{python_json, PyJson};
    use careerbrew_feed::transcript::{mend, mend_numbers};
    serde_json::from_str(text).ok().or_else(|| {
        matches!(python_json(text), PyJson::Reads)
            .then(|| serde_json::from_str(&mend_numbers(&mend(text))).ok())
            .flatten()
    })
}

/// Ok when Python rejects the text too. It reads `NaN` and a lone surrogate.
fn rejected(text: &str) -> Result<(), Stop> {
    use super::rust13::{python_json, PyJson};
    (text.trim().is_empty() || matches!(python_json(text), PyJson::Rejects))
        .then_some(())
        .ok_or(Stop::HandOver)
}

/// A JSON object on each line. Python skips blank lines and no other.
pub(super) fn rows(
    store: &Store,
    root: &Path,
    file: &str,
) -> Result<Vec<(usize, serde_json::Value)>, Stop> {
    let (text, sealed) = file_text(store, root, file)?.unwrap_or_default();
    let mut out = Vec::new();
    for (number, line) in text.split('\n').enumerate() {
        for piece in careerbrew_feed::transcript::python_lines(line) {
            if piece.trim().is_empty() {
                continue;
            }
            match python_value(piece) {
                Some(row) if row.is_object() => {
                    out.push((number + 1, row));
                    continue;
                }
                Some(_) => {}
                None if file.starts_with("learn/") => {
                    let place = if sealed {
                        format!("item {}", out.len() + 1)
                    } else {
                        format!("line {}", number + 1)
                    };
                    return Err(Stop::Repair(careerbrew_vault::damaged::message(
                        file,
                        &place,
                        "record is not readable JSON",
                        "restore it from a backup",
                    )));
                }
                None => rejected(piece)?,
            }
            return damaged(file, format!("line {} is not a JSON object", number + 1));
        }
    }
    Ok(out)
}

/// The sentence for a damaged file, exit 1, or the hand-over.
pub(super) fn say_stop(ctx: &Ctx, command: &str, stop: Stop, fix: &str) -> Option<Outcome> {
    match stop {
        Stop::HandOver => None,
        Stop::Repair(message) => Some(Outcome {
            stdout: String::new(),
            stderr: format!("{message}\n"),
            code: 1,
            emit_event: false,
        }),
        Stop::Damaged(file, problem) => {
            say_damaged(ctx, command, "valueerror", &file, &problem, fix)
        }
    }
}

/// A value as Python compares it as a `dict` key: `1`, `1.0` and `true` are
/// one key, `"1"` is another. `None`: a list or mapping, which Python cannot
/// hash.
fn py_key(value: &serde_json::Value) -> Option<String> {
    Some(match value {
        serde_json::Value::Null => "none".to_owned(),
        serde_json::Value::Bool(flag) => format!("n{}", u8::from(*flag)),
        serde_json::Value::Number(number) => match (number.as_i64(), number.as_f64()) {
            (Some(number), _) => format!("n{number}"),
            (None, Some(number)) if number.fract() == 0.0 => format!("n{number:.0}"),
            _ => format!("n{number}"),
        },
        serde_json::Value::String(text) => format!("s{text}"),
        _ => return None,
    })
}

/// `_mastered` (learn/project.py) for one concept. It reads a `level` only of
/// a second good answer, and stops at the first one that is `apply` or higher.
/// `Err`: Python stops on a level that is missing or not in its list.
fn is_mastered(rows: &[serde_json::Value]) -> Result<bool, ()> {
    let missed = rows.iter().rposition(|row| {
        (row["mode"] == "retest" || row["mode"] == "review")
            && (row["result"] == "wrong" || row["result"] == "dontknow")
    });
    let good = rows[missed.map_or(0, |at| at + 1)..]
        .iter()
        .filter(|row| {
            row["mode"] != "pretest" && row["result"] == "correct" && row["confidence"] != "low"
        })
        .collect::<Vec<_>>();
    if good.len() < 2 {
        return Ok(false);
    }
    for row in good {
        let level = row["level"].as_str();
        let at = level.and_then(|level| BLOOM.iter().position(|known| *known == level));
        match at {
            None => return Err(()),
            Some(at) if at >= 2 => return Ok(true),
            Some(_) => {}
        }
    }
    Ok(false)
}

/// Scalar identifiers use Python's date and time spelling.
fn card_key(id: &Canon) -> String {
    match id {
        Canon::Date(text) => text.clone(),
        Canon::DateTime(text) => text.replacen('T', " ", 1),
        other => super::rust19levels::py_str(other),
    }
}

/// The line `learn list` prints for one project, from the files of
/// `learn/<dir>`. It reads each key that Python's `status` and card `stats`
/// require, and stops where they stop.
fn list_line(store: &Store, root: &Path, name: &str, dir: &str) -> Result<String, Stop> {
    let at = |file: &str| format!("learn/{dir}/{file}");
    let object = |file: &str| -> Result<serde_json::Value, Stop> {
        let value = load(store, root, &at(file))?.unwrap_or_default();
        if filled(&value) && !value.is_object() {
            return damaged(&at(file), "does not hold a mapping");
        }
        Ok(value)
    };
    // Python iterates an empty mapping or text as it does an empty list.
    let items = |value: &serde_json::Value| {
        let empty =
            value.as_object().is_some_and(serde_json::Map::is_empty) || value.as_str() == Some("");
        value.as_array().cloned().or_else(|| empty.then(Vec::new))
    };
    let mut concepts = Vec::new();
    let mut subjects = BTreeMap::new();
    let file = at("concepts.yaml");
    if let Some(list) = object("concepts.yaml")?.get("concepts") {
        let Some(list) = items(list) else {
            return damaged(&file, "key concepts is not a list");
        };
        for (n, concept) in list.iter().enumerate() {
            for key in ["id", "section"] {
                match concept.get(key).map(py_key) {
                    None => return damaged(&file, format!("key concepts[{n}].{key} is missing")),
                    Some(None) => return Err(Stop::HandOver),
                    Some(Some(_)) => {}
                }
            }
            subjects.insert(
                py_key(&concept["id"]).ok_or(Stop::HandOver)?,
                lp::subject(concept),
            );
            concepts.push(concept["id"].clone());
        }
    }
    // The keys of `retests` are texts, so only a text id has retests.
    let ids = concepts
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect::<BTreeSet<_>>();
    let file = at("model.json");
    let model = object("model.json")?;
    // The `due` of each retest with no result.
    let mut pending = Vec::new();
    if let Some(retests) = model.get("retests") {
        let Some(retests) = retests.as_object() else {
            return damaged(&file, "key retests is not a mapping");
        };
        for (id, list) in retests.iter().filter(|(id, _)| ids.contains(id.as_str())) {
            let read = |row: &serde_json::Value| {
                row.get("kind").is_some() && (row.get("result").is_some() || row["due"].is_string())
            };
            let Some(list) = items(list).filter(|list| list.iter().all(read)) else {
                let problem =
                    format!("key retests.{id} is not a list of retests with kind and due");
                return damaged(&file, problem);
            };
            let open = list.iter().filter(|row| row.get("result").is_none());
            pending.extend(
                open.filter_map(|row| row["due"].as_str().map(|due| (id.clone(), due.to_owned()))),
            );
        }
    }
    if let Some(log) = model.get("retest_log") {
        let read = |row: &serde_json::Value| row.get("kind").is_some();
        if !items(log).is_some_and(|log| log.iter().all(read)) {
            return damaged(&file, "key retest_log is not a list of rows with kind");
        }
    }
    let file = at("log.jsonl");
    let mut answers = BTreeMap::<String, Vec<serde_json::Value>>::new();
    let mut replaced = BTreeSet::new();
    for (line, row) in rows(store, root, &file)? {
        let missing = |key: &str| row.get(key).is_none();
        if missing("concept") || missing("mode") || (row["mode"] != "pretest" && missing("result"))
        {
            return damaged(&file, format!("line {line} needs concept, mode and result"));
        }
        let Some(concept) = py_key(&row["concept"]) else {
            return Err(Stop::HandOver);
        };
        // `_brier` reads the confidence of each of these rows.
        let sure = row["confidence"].as_str();
        if row["mode"] != "pretest"
            && row["result"] != "partial"
            && !sure.is_some_and(|sure| CONFIDENCE.contains(&sure))
        {
            let problem = format!("line {line} needs confidence low, medium or high");
            return damaged(&file, problem);
        }
        if row
            .get("subject")
            .zip(subjects.get(&concept))
            .is_some_and(|(key, current)| key != current)
        {
            if let Some(id) = row["concept"].as_str() {
                replaced.insert(id.to_owned());
            }
        } else {
            answers.entry(concept).or_default().push(row);
        }
    }
    let mut mastered = 0;
    let mut mastered_ids = BTreeSet::new();
    for id in &concepts {
        let rows = py_key(id).and_then(|key| answers.get(&key));
        let Ok(done) = is_mastered(rows.map_or(&[], Vec::as_slice)) else {
            let problem = format!(
                "has an answer whose level is not one of {}",
                BLOOM.join(", ")
            );
            return damaged(&file, problem);
        };
        if done {
            mastered_ids.extend(id.as_str());
        }
        mastered += usize::from(done);
    }
    let file = at("manifest.json");
    let manifest = load(store, root, &file)?.unwrap_or_default();
    if !manifest
        .as_object()
        .is_some_and(|fields| !fields.is_empty())
    {
        return damaged(&file, "does not describe a project");
    }
    // Python takes `len` of `sources`.
    if manifest
        .get("sources")
        .is_some_and(|value| !(value.is_array() || value.is_string() || value.is_object()))
    {
        return damaged(&file, "key sources is not a list");
    }
    // `all_cards` reads every deck, by name.
    let mut decks = Vec::new();
    if let Ok(entries) = std::fs::read_dir(root.join(at("srs/decks"))) {
        for entry in entries {
            let deck = entry.map_err(|_| Stop::HandOver)?.file_name();
            let deck = deck.into_string().map_err(|_| Stop::HandOver)?;
            if deck.ends_with(".yaml") {
                decks.push(format!("srs/decks/{deck}"));
            }
        }
    }
    decks.sort();
    // By id, as Python keeps them: the last card of an id wins, in the place
    // of the first one.
    let mut cards = BTreeMap::new();
    let mut order = Vec::new();
    for deck in decks {
        let file = at(&deck);
        let Some((text, sealed)) = file_text(store, root, &file)? else {
            continue;
        };
        let canon = yaml(&file, &text, sealed)?;
        let doc = careerbrew_setup::value::from_canon(&canon);
        if filled(&doc) && !doc.is_object() {
            return damaged(&file, "does not hold a mapping");
        }
        let ids = match super::rust14::get(&canon, "cards") {
            Some(Canon::List(cards)) => cards
                .iter()
                .map(|card| super::rust14::get(card, "id"))
                .collect(),
            _ => Vec::new(),
        };
        let Some(rows) = doc.get("cards") else {
            continue;
        };
        let Some(rows) = items(rows) else {
            return damaged(&file, "key cards is not a list");
        };
        for (n, card) in rows.iter().enumerate() {
            let Some(id) = card.get("id") else {
                return damaged(&file, format!("key cards[{n}].id is missing"));
            };
            if id.is_array() || id.is_object() {
                let line = if sealed {
                    None
                } else {
                    careerbrew_vault::damaged::line_of(
                        &text,
                        "yaml",
                        &["cards", &n.to_string(), "id"],
                    )
                };
                let place =
                    line.map_or_else(|| format!("item {}", n + 1), |line| format!("line {line}"));
                return Err(Stop::Repair(careerbrew_vault::damaged::message(
                    &file,
                    &place,
                    "key id needs a single value",
                    "write id as a quoted string",
                )));
            }
            let key = ids.get(n).copied().flatten().map(card_key);
            let key = match key {
                Some(key) => key,
                None if id.is_string() => id.as_str().unwrap_or_default().to_owned(),
                None => return Err(Stop::HandOver),
            };
            let topic = match card.get("topic") {
                None => Some("is missing"),
                Some(topic) if topic.is_array() || topic.is_object() => Some("is not a text"),
                Some(_) => None,
            };
            let problem =
                topic.map(|topic| (file.clone(), format!("key cards[{n}].topic {topic}")));
            if cards.insert(key.clone(), problem).is_none() {
                order.push(key);
            }
        }
    }
    // `stats` reads the topic of the card that won, after it read every deck.
    if let Some((file, problem)) = order.iter().find_map(|id| cards[id].clone()) {
        return damaged(&file, problem);
    }
    let states = object("srs/card-state.json")?;
    let meta = object("srs/card-meta.json")?;
    let reviews = rows(store, root, &at("srs/card-reviews.jsonl"))?;
    let states_fit = states
        .as_object()
        .is_none_or(|states| states.values().all(card_state_fits));
    let meta_fits = meta.get("suspended").is_none_or(|value| match value {
        serde_json::Value::Array(ids) => ids.iter().all(|id| !id.is_array() && !id.is_object()),
        other => other.is_string() || other.is_object(),
    });
    let reviews_fit = reviews.iter().all(|(_, row)| {
        row["at"].as_str().is_some_and(stamp_ok)
            && row
                .get("card")
                .is_some_and(|card| !card.is_array() && !card.is_object())
            && row.get("rating").is_some()
            && row.get("topic").is_some()
    });
    // Python's card counts stop on any other form, so it gets the command.
    if !(states_fit && meta_fits && reviews_fit) {
        return Err(Stop::HandOver);
    }
    if let Some(note) = careerbrew_vault::damaged::unlisted(root, &at("srs/decks")) {
        return Ok(format!(
            "{name}: {mastered}/{} mastered, cards due not counted: {note}",
            concepts.len()
        ));
    }
    let folder = root.join("learn").join(dir);
    let card_ids = cards
        .into_keys()
        .filter(|id| {
            !replaced.contains(id)
                || answers
                    .get(&format!("s{id}"))
                    .is_some_and(|rows| rows.iter().any(|row| row["mode"] != "pretest"))
        })
        .collect();
    let (mut due, now) =
        careerbrew_learn::cards::due_now(root, &folder, &card_ids).map_err(|_| Stop::HandOver)?;
    due += pending
        .iter()
        .filter(|(id, due)| {
            (!replaced.contains(id) || mastered_ids.contains(id.as_str())) && *due <= now
        })
        .count() as u64;
    Ok(format!(
        "{name}: {mastered}/{} mastered, {due} due",
        concepts.len()
    ))
}

/// True when `Card.from_dict` of Python's FSRS library takes this state.
fn card_state_fits(state: &serde_json::Value) -> bool {
    let number = |key: &str| {
        state
            .get(key)
            .is_some_and(|value| value.is_null() || value.is_number())
    };
    let stamp = |value: &serde_json::Value| value.as_str().is_some_and(stamp_ok);
    (state["card_id"].is_i64() || state["card_id"].is_u64())
        && state["state"]
            .as_u64()
            .is_some_and(|value| (1..=3).contains(&value))
        && state.get("step").is_some()
        && number("stability")
        && number("difficulty")
        && stamp(&state["due"])
        && state
            .get("last_review")
            .is_some_and(|last| last.is_null() || stamp(last))
}

fn project_shape(root: &Path, name: &str) -> Option<()> {
    let base = format!("learn/{name}");
    let manifest =
        careerbrew_learn::read_json(root, &format!("{base}/manifest.json"), Default::default())
            .ok()?;
    let fields = manifest.as_object().filter(|rows| !rows.is_empty())?;
    if fields.get("sources").is_some_and(|value| !value.is_array()) {
        return None;
    }
    let doc =
        careerbrew_learn::read_yaml(root, &format!("{base}/concepts.yaml"), Default::default())
            .ok()?;
    if !doc.is_null() {
        let rows = doc.as_object()?;
        if let Some(list) = rows.get("concepts") {
            let strings = list.as_array()?.iter().all(|concept| {
                ["id", "section"]
                    .iter()
                    .all(|key| concept.get(*key).is_some_and(|value| value.is_string()))
            });
            if !strings {
                return None;
            }
        }
    }
    let model =
        careerbrew_learn::read_json(root, &format!("{base}/model.json"), Default::default())
            .ok()?;
    if !model.is_null() {
        let rows = model.as_object()?;
        if let Some(retests) = rows.get("retests") {
            for list in retests.as_object()?.values() {
                for row in list.as_array()? {
                    let fields = row.as_object()?;
                    let result = fields.get("result");
                    if !fields.get("kind").is_some_and(|value| value.is_string())
                        || result.is_some_and(|value| !value.is_string())
                        || (result.is_none()
                            && !fields.get("due").is_some_and(|value| value.is_string()))
                    {
                        return None;
                    }
                }
            }
        }
        if let Some(rows) = rows.get("retest_log") {
            for row in rows.as_array()? {
                if !row.get("kind").is_some_and(|value| value.is_string()) {
                    return None;
                }
            }
        }
    }
    for row in careerbrew_learn::read_jsonl(root, &format!("{base}/log.jsonl")).ok()? {
        let text = |key: &str| row.get(key).and_then(|value| value.as_str());
        if text("concept").is_none() || text("mode").is_none() || text("result").is_none() {
            return None;
        }
        if !text("confidence").is_some_and(|value| CONFIDENCE.contains(&value))
            || !text("level").is_some_and(|value| BLOOM.contains(&value))
        {
            return None;
        }
    }
    // Python's card calls read every `*.yaml` deck in `srs/decks/`; the
    // learn crate reads only `concepts.yaml`.
    let decks = root.join(&base).join("srs/decks");
    if decks.is_dir() {
        for entry in std::fs::read_dir(&decks).ok()? {
            let file = entry.ok()?.file_name();
            let file = file.to_str()?;
            if file.ends_with(".yaml") && file != "concepts.yaml" {
                return None;
            }
        }
    }
    let deck = decks.join("concepts.yaml");
    if std::fs::symlink_metadata(&deck).is_ok() {
        deck_shape(&deck)?;
    }
    Some(())
}

/// Python's `cards.stats` takes `(doc or {}).get("cards", [])` and reads
/// `id` and `topic` of each card. It stops on any other shape, so the
/// command hands over.
fn deck_shape(path: &Path) -> Option<()> {
    if !path.is_file() {
        return None;
    }
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    let doc = vault.store().read_yaml(path, Canon::Null, false).ok()?;
    if matches!(doc, Canon::Null) {
        return Some(());
    }
    let top = str_map(&doc)?;
    let Some(cards) = lookup(&top, "cards") else {
        return Some(());
    };
    let Canon::List(cards) = cards else {
        return None;
    };
    for card in cards {
        let card = str_map(card)?;
        if !matches!(lookup(&card, "id"), Some(Canon::Str(_))) {
            return None;
        }
        if matches!(
            lookup(&card, "topic"),
            None | Some(Canon::List(_) | Canon::Map(_))
        ) {
            return None;
        }
    }
    Some(())
}

/// What Python expects in a saved file.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    /// A YAML mapping, or an empty value.
    Mapping,
    /// A JSON object, or an empty value.
    Object,
    /// A JSON object that is not empty: Python stops on an empty one another way.
    Manifest,
    /// One JSON object on each line.
    Lines,
}

/// The event class and the problem of a file that Python surely stops on. Ok(None): nothing wrong that this reader can prove.
/// Err: it cannot tell, so the command is handed over.
type Damage = Result<Option<(&'static str, &'static str)>, ()>;

fn damage(store: &careerbrew_vault::store::Store, path: &Path, kind: Kind) -> Damage {
    use super::rust13::{python_json, python_splits_alike, PyJson};
    if path.is_dir() {
        return Ok(Some(("isadirectoryerror", "is a folder, not a file")));
    }
    let Some(bytes) = store.read_bytes(path, false).map_err(drop)? else {
        return Ok(None);
    };
    let Ok(text) = String::from_utf8(bytes) else {
        return Ok(Some(("unicodedecodeerror", "is not UTF-8 text")));
    };
    let filled = |value: &serde_json::Value| match value {
        serde_json::Value::Null | serde_json::Value::Bool(false) => false,
        serde_json::Value::String(text) => !text.is_empty(),
        serde_json::Value::Array(items) => !items.is_empty(),
        _ => value.as_f64() != Some(0.0),
    };
    let json = |text: &str| match python_json(text) {
        PyJson::Rejects => Ok(None),
        PyJson::Reads => serde_json::from_str::<serde_json::Value>(text)
            .map(Some)
            .map_err(drop),
        PyJson::Unknown => Err(()),
    };
    match kind {
        // Another YAML reader may read what this one cannot, such as a merge key.
        Kind::Mapping => Ok(match careerbrew_vault::json_yaml::yaml_read(&text) {
            Ok(Canon::Map(_)) => None,
            Ok(value) if super::rust13::truthy(&value) => {
                // `config.get` asks `key in data` of the settings: a number
                // or a date raises TypeError there.
                let settings = path.ends_with("settings.yaml");
                let asks = matches!(value, Canon::Str(_) | Canon::List(_));
                let class = if settings && !asks {
                    "typeerror"
                } else {
                    "attributeerror"
                };
                Some((class, "does not hold a mapping"))
            }
            Ok(_) => None,
            Err(_) => return Err(()),
        }),
        Kind::Object | Kind::Manifest if text.trim().is_empty() => Err(()),
        Kind::Object | Kind::Manifest => Ok(match json(&text)? {
            None => Some(("jsondecodeerror", "is not valid JSON")),
            Some(value) if !value.is_object() && filled(&value) => {
                Some(("attributeerror", "does not hold a JSON object"))
            }
            Some(value) if matches!(kind, Kind::Manifest) && !filled(&value) => return Err(()),
            Some(_) => None,
        }),
        Kind::Lines => {
            if !python_splits_alike(&text) {
                return Err(());
            }
            // Python parses every line before it reads any of them.
            let mut other = false;
            for line in text.lines().filter(|line| !line.trim().is_empty()) {
                match json(line)? {
                    None => {
                        let problem = "has a line that is not valid JSON";
                        return Ok(Some(("jsondecodeerror", problem)));
                    }
                    Some(value) => other |= !value.is_object(),
                }
            }
            Ok(other.then_some(("typeerror", "has a line that is not a JSON object")))
        }
    }
}

/// Name the first of these files that Python stops on, on stderr with the next
/// step, exit 1, before any write.
pub(super) fn refuse_damaged(
    ctx: &Ctx,
    command: &str,
    files: &[(&str, Kind)],
    fix: &str,
) -> Option<Outcome> {
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != ctx.root {
        return None;
    }
    let store = vault.store();
    // Python reads every file before it uses a value, then uses the log,
    // the model and the manifest in that order.
    let mut found: Option<(u8, &str, &str, &str)> = None;
    for &(file, kind) in files {
        let Some((class, problem)) = damage(&store, &ctx.root.join(file), kind).ok()? else {
            continue;
        };
        let used = match (kind, class) {
            (Kind::Lines, "typeerror") => 1,
            (Kind::Object, "attributeerror") => 2,
            (Kind::Manifest, "attributeerror") => 3,
            _ => 0,
        };
        if found.is_none_or(|(first, ..)| used < first) {
            found = Some((used, file, class, problem));
        }
        if used == 0 {
            break;
        }
    }
    let (_, file, class, problem) = found?;
    say_damaged(ctx, command, class, file, problem, fix)
}

fn say_damaged(
    ctx: &Ctx,
    command: &str,
    class: &str,
    file: &str,
    problem: &str,
    fix: &str,
) -> Option<Outcome> {
    let line = format!("error: {file} {problem} (fix: {fix})");
    let line = super::say_text(&line, &ctx.say_terms()?);
    super::rust04::error_row(ctx, command, class);
    Some(Outcome {
        // Standard output, where Python prints its errors.
        stdout: line,
        stderr: String::new(),
        code: 1,
        emit_event: false,
    })
}

fn list(ctx: &Ctx) -> Option<Outcome> {
    let root = &ctx.root;
    let base = root.join("learn");
    // Python lists no project then, and says so.
    if base.exists() && !base.is_dir() {
        return None;
    }
    let mut names = Vec::new();
    if base.is_dir() {
        for entry in std::fs::read_dir(&base).ok()? {
            let entry = entry.ok()?;
            let manifest = std::fs::metadata(entry.path().join("manifest.json"));
            // Python stops on a project folder it cannot enter.
            if manifest
                .as_ref()
                .is_err_and(|error| error.kind() == std::io::ErrorKind::PermissionDenied)
            {
                return None;
            }
            if manifest.is_ok() {
                let name = entry.file_name().to_string_lossy().into_owned();
                // Python reads `learn/<slug(name)>`. With no manifest there,
                // it stops.
                if !base.join(lp::slug(&name)).join("manifest.json").exists() {
                    return None;
                }
                names.push(name);
            }
        }
    }
    if !names.is_empty() {
        super::rust24::pin_zoneless_clock(root)?;
        if !(clock_ok() && key_present()) {
            return None;
        }
    }
    names.sort();
    let vault = careerbrew_vault::transfer::Context::from_env().ok()?;
    if vault.root != *root {
        return None;
    }
    let store = vault.store();
    let mut lines = Vec::new();
    for name in &names {
        let dir = lp::slug(name);
        let stop = match list_line(&store, root, name, &dir) {
            Ok(line) => {
                lines.push(line);
                continue;
            }
            Err(Stop::HandOver) => return None,
            Err(stop @ Stop::Repair(_)) => return say_stop(ctx, "learn.list", stop, ""),
            Err(stop) => stop,
        };
        // The order `status` reads them in.
        let files = [
            ("concepts.yaml", Kind::Mapping),
            ("model.json", Kind::Object),
            ("log.jsonl", Kind::Lines),
            ("manifest.json", Kind::Manifest),
        ]
        .map(|(file, kind)| (format!("learn/{dir}/{file}"), kind));
        let files = files.each_ref().map(|(file, kind)| (file.as_str(), *kind));
        let fix = format!("restore it from a good backup, or move learn/{dir} aside");
        let refused = refuse_damaged(ctx, "learn.list", &files, &fix)
            .or_else(|| say_stop(ctx, "learn.list", stop, &fix))?;
        // Python prints each earlier project before it reaches this one.
        let mut said = String::new();
        for line in &lines {
            said.push_str(&super::say_text(line, &ctx.say_terms()?));
        }
        return Some(Outcome {
            stdout: said + &refused.stdout,
            ..refused
        });
    }
    let out = if names.is_empty() {
        careerbrew_learn::cli::learn_list(root).ok()?.stdout
    } else {
        lines.push(format!("{} learn project(s).\n", names.len()));
        lines.join("\n")
    };
    let mut dirs = vec![base.clone()];
    dirs.extend(
        names
            .iter()
            .map(|name| base.join(lp::slug(name)).join("srs")),
    );
    touch_dirs(root, &dirs)?;
    done(out)
}

/// A JSON value with no objects, as the registry writes it.
fn json_of(value: &Value) -> Option<Json> {
    Some(if value.is_null() {
        Json::Null
    } else if let Some(flag) = value.as_bool() {
        Json::Bool(flag)
    } else if let Some(number) = value.as_u64() {
        Json::Number(number.to_string())
    } else if let Some(number) = value.as_i64() {
        Json::Number(number.to_string())
    } else if let Some(number) = value.as_f64() {
        Json::Number(careerbrew_projects::python_float(number))
    } else if let Some(text) = value.as_str() {
        Json::Str(text.to_owned())
    } else {
        Json::Array(
            value
                .as_array()?
                .iter()
                .map(json_of)
                .collect::<Option<_>>()?,
        )
    })
}

/// A YAML value as `json.dumps` writes it, keys in file order.
fn json_of_canon(value: &Canon) -> Option<Json> {
    Some(match value {
        Canon::Null => Json::Null,
        Canon::Bool(flag) => Json::Bool(*flag),
        Canon::Int(number) => Json::Number(number.to_string()),
        Canon::Str(text) => Json::Str(text.clone()),
        Canon::List(items) => Json::Array(items.iter().map(json_of_canon).collect::<Option<_>>()?),
        Canon::Map(_) => Json::Object(
            str_map(value)?
                .into_iter()
                .map(|(key, value)| Some((key.to_owned(), json_of_canon(value)?)))
                .collect::<Option<_>>()?,
        ),
        _ => return None,
    })
}

/// `json.dumps(value, indent=2)`. No string holds a raw newline, so only
/// the indent of `py_dumps` needs doubling.
fn dumps_two(value: &Json) -> String {
    let mut out = String::new();
    for line in crate::render::py_dumps(value).split('\n') {
        let indent = line.len() - line.trim_start_matches(' ').len();
        out.push_str(&line[..indent]);
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// The dict `project.status` returns, in its key order.
fn status_json(st: &Value, order: &[String]) -> Option<String> {
    let sections = st.get("sections")?.as_object()?;
    let mut rows = Vec::new();
    for name in order {
        let row = sections.get(name)?;
        let fields = ["concepts", "mastered", "remaining", "known_pct"]
            .iter()
            .map(|key| Some(((*key).to_owned(), json_of(row.get(*key)?)?)))
            .collect::<Option<Vec<_>>>()?;
        rows.push((name.clone(), Json::Object(fields)));
    }
    let mut sections = Some(Json::Object(rows));
    let fields = [
        "project",
        "concepts",
        "mastered",
        "sections",
        "taught",
        "scheduled_share",
        "due_reviews",
        "due_retests",
        "retention_7d",
        "retest_retained_7d",
        "brier",
        "answers",
        "sources",
        "stale",
    ]
    .iter()
    .map(|key| {
        let value = if *key == "sections" {
            sections.take()?
        } else {
            json_of(st.get(*key)?)?
        };
        Some(((*key).to_owned(), value))
    })
    .collect::<Option<Vec<_>>>()?;
    Some(dumps_two(&Json::Object(fields)))
}

/// The dict `next_step` returns. The question and the cites are the
/// concept's own values, in the order its file writes them.
fn step_json(root: &Path, slug: &str, step: &Value) -> Option<String> {
    let plain = |key: &str| Some((key.to_owned(), json_of(step.get(key)?)?));
    let mut fields = vec![plain("mode")?, plain("why")?];
    if let Some(skipped) = step.get("skipped") {
        fields.push((
            "skipped".into(),
            json_of_canon(&careerbrew_setup::value::to_canon(skipped))?,
        ));
    }
    if let Some(id) = str_of(step, "concept") {
        for key in ["concept", "section", "title", "level"] {
            fields.push(plain(key)?);
        }
        let path = root.join("learn").join(slug).join("concepts.yaml");
        let doc = careerbrew_vault::transfer::Context::from_env()
            .ok()?
            .store()
            .read_yaml(&path, Canon::Null, false)
            .ok()?;
        let top = str_map(&doc)?;
        let Canon::List(concepts) = lookup(&top, "concepts")? else {
            return None;
        };
        let concept = concepts
            .iter()
            .filter_map(str_map)
            .find(|row| matches!(lookup(row, "id"), Some(Canon::Str(known)) if known == id))?;
        let asked = step.get("question")?;
        let (prompt, level) = (str_of(asked, "prompt")?, str_of(asked, "bloom")?);
        let Canon::List(questions) = lookup(&concept, "questions")? else {
            return None;
        };
        // The first question with this level and prompt: the stable sort of
        // `_step` keeps file order among equal levels.
        let question = questions.iter().find(|question| {
            str_map(question).is_some_and(|row| {
                matches!(lookup(&row, "bloom"), Some(Canon::Str(b)) if b == level)
                    && matches!(lookup(&row, "prompt"), Some(Canon::Str(p)) if p == prompt)
            })
        })?;
        fields.push(("question".to_owned(), json_of_canon(question)?));
        fields.push((
            "cites".to_owned(),
            json_of_canon(lookup(&concept, "cites")?)?,
        ));
    }
    Some(dumps_two(&Json::Object(fields)))
}

/// The checks `project.note` makes before it reads or writes, so that a
/// refusal never follows a write: the project exists, and the note path is
/// plain (no empty, `.` or `..` part, ends in `.md`).
fn note(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let project = args.text("project")?;
    let given = args.text("path")?;
    // Python's `if a.set:` treats an empty value as no value.
    // Python reads `str(Path(a.set))`, so `./x` is `x` in its error text.
    let set = args
        .text("set")
        .filter(|value| !value.is_empty())
        .map(super::rust28b2_indie::py_path);
    let set = set.as_deref();
    let consume = args.flag("consume");
    let root = &ctx.root;
    // Python reads the `--set` file before it looks up the project.
    if set.is_none() {
        if let Some(outcome) = unknown_project(ctx, "learn.note", project) {
            return Some(outcome);
        }
    }
    let plaintext = careerbrew_vault::transfer::Context::from_env()
        .is_ok_and(|ctx| !ctx.store().encryption_enabled());
    if !(plaintext || key_present()) {
        return None;
    }
    if let Some(source) = set {
        // A mistyped `--set` file is Python's first error.
        if !source.chars().any(char::is_control)
            && matches!(Path::new(source).try_exists(), Ok(false))
        {
            return ctx.python_error(
                "learn.note",
                "filenotfounderror",
                &format!("[Errno 2] No such file or directory: {}", py_repr(source)),
            );
        }
        if Path::new(source).is_file() {
            if let Some(outcome) = unknown_project(ctx, "learn.note", project) {
                return Some(outcome);
            }
        }
    }
    let slug = lp::slug(project);
    let manifest = careerbrew_learn::read_json(
        root,
        &format!("learn/{slug}/manifest.json"),
        Default::default(),
    )
    .ok()?;
    manifest.as_object().filter(|rows| !rows.is_empty())?;
    let rel = given.trim_matches('/');
    if rel.contains('\0') {
        return None;
    }
    // `cmd_learn_note` reads the `--set` file first: a bad path is the
    // error only after that read works.
    if (!rel.ends_with(".md") || rel.split('/').any(|part| part == ".."))
        && set.is_none_or(|source| Path::new(source).is_file())
    {
        return ctx.python_error(
            "learn.note",
            "valueerror",
            "a note path is relative and ends in .md, e.g. 01-overview/data-flow.md",
        );
    }
    if rel
        .split('/')
        .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return None;
    }
    // The vault seals by the resolved path; a symlink anywhere on the way
    // could resolve outside the data root, so it goes to Python.
    let folder = root.join("learn").join(&slug);
    let mut chain = vec![root.join("learn"), folder.clone(), folder.join("notes")];
    let mut at = folder.join("notes");
    for part in rel.split('/') {
        at = at.join(part);
        chain.push(at.clone());
    }
    let target = at;
    if chain.iter().any(|path| is_symlink(path)) {
        return None;
    }
    let parents = &chain[..chain.len() - 1];
    if parents.iter().any(|path| path.exists() && !path.is_dir()) {
        return None;
    }
    match set {
        Some(source) => {
            if target.exists() && !target.is_file() {
                return None;
            }
            let meta = std::fs::metadata(source).ok()?;
            if !meta.is_file() {
                return None;
            }
            let input = std::fs::read_to_string(source).ok()?;
            // `Path.read_text` turns `\r\n` and `\r` into `\n`.
            let text = input.replace("\r\n", "\n").replace('\r', "\n");
            lp::note(root, project, rel, Some(&text)).ok()?;
            if consume {
                if let Err(error) = consume_input(source, &input, &[&target]) {
                    return Some(consume_error(ctx, "learn.note", error));
                }
            }
            touch_dirs(root, &[])?;
            done(format!("saved note {given}\n"))
        }
        None => {
            if !target.exists() {
                return ctx.python_error(
                    "learn.note",
                    "filenotfounderror",
                    &format!("no note {rel} in {project}"),
                );
            }
            if !target.is_file() {
                return None;
            }
            let text = lp::note(root, project, rel, None).ok()?;
            touch_dirs(root, &[])?;
            done(text + "\n")
        }
    }
}

// ---------- learn status and learn next (text forms only) ----------

/// `serde_json::Value`, named through a public alias of a domain crate:
/// this crate does not depend on `serde_json` directly (a private copy of
/// the alias in `rust16`).
type Value = <<careerbrew_sources::connectors::Fetch<'static> as ReturnOf>::R as OkOf>::T;

trait ReturnOf {
    type R;
}

impl<R> ReturnOf for &'static mut dyn FnMut(&str) -> R {
    type R = R;
}

trait OkOf {
    type T;
}

impl<T, E> OkOf for Result<T, E> {
    type T = T;
}

fn str_of<'a>(row: &'a Value, key: &str) -> Option<&'a str> {
    row.get(key)?.as_str()
}

/// A stamp both `datetime.fromisoformat` and RFC 3339 read as the same
/// instant: `YYYY-MM-DDTHH:MM:SS`, an optional `.` and 1 to 6 digits, then
/// `Z` or `+HH:MM`.
fn stamp_ok(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() < 20 {
        return false;
    }
    let digits = |range: std::ops::Range<usize>| bytes[range].iter().all(u8::is_ascii_digit);
    let base = digits(0..4)
        && bytes[4] == b'-'
        && digits(5..7)
        && bytes[7] == b'-'
        && digits(8..10)
        && bytes[10] == b'T'
        && digits(11..13)
        && bytes[13] == b':'
        && digits(14..16)
        && bytes[16] == b':'
        && digits(17..19);
    let mut rest = &bytes[19..];
    if rest.first() == Some(&b'.') {
        let count = rest[1..].iter().take_while(|b| b.is_ascii_digit()).count();
        if !(1..=6).contains(&count) {
            return false;
        }
        rest = &rest[1 + count..];
    }
    let zone = match rest {
        b"Z" => true,
        [sign, h1, h2, b':', m1, m2] => {
            matches!(sign, b'+' | b'-') && [h1, h2, m1, m2].iter().all(|b| b.is_ascii_digit())
        }
        _ => false,
    };
    base && zone && careerbrew_learn::parse_at(value).is_ok()
}

/// The concepts in file order, as Python's `concepts()` reads them.
fn concept_rows(root: &Path, slug: &str) -> Option<Vec<Value>> {
    let doc = careerbrew_learn::read_yaml(
        root,
        &format!("learn/{slug}/concepts.yaml"),
        Default::default(),
    )
    .ok()?;
    if doc.is_null() {
        return Some(Vec::new());
    }
    match doc.as_object()?.get("concepts") {
        None => Some(Vec::new()),
        Some(list) => Some(list.as_array()?.clone()),
    }
}

/// Each section once, in the order its first concept appears: the order of
/// Python's `sections` dict. The learn crate keeps them in a sorted map.
fn section_order(concepts: &[Value]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for concept in concepts {
        if let Some(section) = str_of(concept, "section") {
            if !out.iter().any(|known| known == section) {
                out.push(section.to_owned());
            }
        }
    }
    out
}

/// True for an absent value, or a list of strings.
fn string_list_or_absent(value: Option<&Value>) -> bool {
    match value {
        None => true,
        Some(value) => value
            .as_array()
            .is_some_and(|items| items.iter().all(|item| item.is_string())),
    }
}

/// The card files (`srs/`) in the shape Python's card calls read without an
/// error, with every card id a concept id.
fn cards_ok(root: &Path, slug: &str, ids: &[&str]) -> Option<()> {
    let base = format!("learn/{slug}/srs");
    let deck = careerbrew_learn::read_yaml(
        root,
        &format!("{base}/decks/concepts.yaml"),
        Default::default(),
    )
    .ok()?;
    if !deck.is_null() {
        if let Some(cards) = deck.as_object()?.get("cards") {
            for card in cards.as_array()? {
                let id = str_of(card, "id")?;
                if !ids.contains(&id) || str_of(card, "topic").is_none() {
                    return None;
                }
                if card
                    .get("tags")
                    .is_some_and(|tags| !(tags.is_null() || tags.is_array()))
                {
                    return None;
                }
            }
        }
    }
    let meta =
        careerbrew_learn::read_json(root, &format!("{base}/card-meta.json"), Default::default())
            .ok()?;
    if !meta.is_null() && !string_list_or_absent(meta.as_object()?.get("suspended")) {
        return None;
    }
    let states =
        careerbrew_learn::read_json(root, &format!("{base}/card-state.json"), Default::default())
            .ok()?;
    if !states.is_null() {
        for state in states.as_object()?.values() {
            let fields = state.as_object()?;
            for key in ["card_id", "step", "stability", "difficulty"] {
                fields.get(key)?;
            }
            if !fields
                .get("state")
                .and_then(|value| value.as_u64())
                .is_some_and(|value| (1..=3).contains(&value))
                || !str_of(state, "due").is_some_and(stamp_ok)
                || !fields
                    .get("last_review")
                    .is_some_and(|last| last.is_null() || last.as_str().is_some_and(stamp_ok))
            {
                return None;
            }
        }
    }
    for row in careerbrew_learn::read_jsonl(root, &format!("{base}/card-reviews.jsonl")).ok()? {
        if !str_of(&row, "at").is_some_and(stamp_ok)
            || ["card", "rating", "topic"]
                .iter()
                .any(|key| str_of(&row, key).is_none())
            || row.get("first").is_some_and(|first| !first.is_boolean())
        {
            return None;
        }
    }
    Some(())
}

/// True when `learn/<slug(project)>` does not exist.
fn no_folder(root: &Path, project: &str) -> bool {
    let folder = root.join("learn").join(lp::slug(project));
    matches!(folder.try_exists(), Ok(false))
}

/// `learn status` on a project with no folder: Python's `KeyError`. Its text holds the name in quotes, so the `repr` of the
/// whole message takes double quotes. None when the project has a folder or
/// the name needs escapes: the caller's own checks then decide.
fn unknown_project(ctx: &Ctx, command: &str, project: &str) -> Option<Outcome> {
    let plain = project
        .chars()
        .all(|c| (' '..='~').contains(&c) && !matches!(c, '\'' | '"' | '\\'));
    if !plain || !no_folder(&ctx.root, project) {
        return None;
    }
    super::rust16::pin_naive_clock(&ctx.root)?;
    let message = format!(
        "\"no learn project '{project}'; start with `careerbrew learn start {project} --repo PATH`\""
    );
    ctx.python_error(command, "keyerror", &message)
}

/// The checks `learn status` and `learn next` share: the clock and key, the
/// records `project_shape` checks, a plain `stale` list, and the card files.
/// Returns the concepts in file order.
fn study_shape(root: &Path, slug: &str) -> Option<Vec<Value>> {
    super::rust16::pin_naive_clock(root)?;
    // A plaintext store needs no key to be read.
    let plaintext = careerbrew_vault::transfer::Context::from_env()
        .is_ok_and(|ctx| !ctx.store().encryption_enabled());
    if !(clock_ok() && (plaintext || key_present())) {
        return None;
    }
    project_shape(root, slug)?;
    let manifest = careerbrew_learn::read_json(
        root,
        &format!("learn/{slug}/manifest.json"),
        Default::default(),
    )
    .ok()?;
    let stale = manifest.as_object()?.get("stale");
    if !(stale.is_some_and(|value| value.is_null()) || string_list_or_absent(stale)) {
        return None;
    }
    let concepts = concept_rows(root, slug)?;
    let ids = concepts
        .iter()
        .map(|concept| str_of(concept, "id"))
        .collect::<Option<Vec<_>>>()?;
    cards_ok(root, slug, &ids)?;
    Some(concepts)
}

/// `cmd_learn_status` without `--json`: sections in Python's order, then the
/// summary line and any stale sources.
fn status(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let project = args.text("project")?;
    let root = &ctx.root;
    let slug = lp::slug(project);
    if let Some(outcome) = unknown_project(ctx, "learn.status", project) {
        return Some(outcome);
    }
    let concepts = study_shape(root, &slug)?;
    let st = lp::status(root, project, None).ok()?;
    if args.flag("json") {
        let text = status_json(&st, &section_order(&concepts))?;
        touch_dirs(root, &[root.join("learn").join(&slug).join("srs")])?;
        return done(text);
    }
    let sections = st.get("sections")?.as_object()?;
    let mut out = String::new();
    for name in section_order(&concepts) {
        let row = sections.get(&name)?;
        out.push_str(&format!(
            "  {:>3}%  {name}  ({} left)\n",
            row.get("known_pct")?.as_u64()?,
            row.get("remaining")?.as_array()?.len()
        ));
    }
    let count = |key: &str| st.get(key).and_then(|value| value.as_u64());
    let optional = |key: &str| match st.get(key) {
        Some(value) if value.is_null() => Some("n/a".to_owned()),
        Some(value) => value.as_f64().map(careerbrew_projects::python_float),
        None => None,
    };
    out.push_str(&format!(
        "{project}: {}/{} mastered · due: {} review(s), {} retest(s) · 7-day retest kept: {} · calibration (Brier): {}\n",
        count("mastered")?,
        count("concepts")?,
        count("due_reviews")?,
        count("due_retests")?,
        optional("retest_retained_7d")?,
        optional("brier")?,
    ));
    let stale = match st.get("stale")? {
        value if value.is_null() => Vec::new(),
        value => value
            .as_array()?
            .iter()
            .map(|item| item.as_str())
            .collect::<Option<Vec<_>>>()?,
    };
    if !stale.is_empty() {
        out.push_str(&format!(
            "changed sources to re-teach: {}\n",
            stale.join(", ")
        ));
    }
    touch_dirs(root, &[root.join("learn").join(&slug).join("srs")])?;
    done(out)
}

/// The concept, question and log shapes Python's `next_step` reads without
/// an error, with unique ids.
fn next_shape(root: &Path, slug: &str, concepts: &[Value]) -> Option<()> {
    let mut ids: Vec<&str> = Vec::new();
    for concept in concepts {
        let id = str_of(concept, "id")?;
        if ids.contains(&id) {
            return None;
        }
        ids.push(id);
        str_of(concept, "title")?;
        str_of(concept, "section")?;
        concept.get("cites")?;
        let questions = concept.get("questions")?.as_array()?;
        if questions.is_empty() {
            return None;
        }
        for question in questions {
            if !str_of(question, "bloom").is_some_and(|level| BLOOM.contains(&level)) {
                return None;
            }
            str_of(question, "prompt")?;
        }
        if !string_list_or_absent(concept.get("prereqs")) {
            return None;
        }
    }
    for row in careerbrew_learn::read_jsonl(root, &format!("learn/{slug}/log.jsonl")).ok()? {
        str_of(&row, "section")?;
    }
    Some(())
}

/// `cmd_learn_next` without `--json`, through the learn crate's text form.
fn next(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let json = args.flag("json");
    let project = args.text("project")?;
    let root = &ctx.root;
    let slug = lp::slug(project);
    // No folder means no concepts: Python says so, and makes the folder.
    if no_folder(root, project) {
        super::rust16::pin_naive_clock(root)?;
        touch_dirs(root, &[root.join("learn").join(&slug)])?;
        if json {
            let step = lp::next_step(root, project, None).ok()?;
            return done(step_json(root, &slug, &step)?);
        }
        return done("build: (no concepts yet: write notes, then `careerbrew learn concepts` (skills/careerbrew-learn-project))\n".into());
    }
    let concepts = study_shape(root, &slug)?;
    next_shape(root, &slug, &concepts)?;
    let out = careerbrew_learn::cli::learn_next(root, project).ok()?;
    if out.exit != 0 {
        return None;
    }
    // Python reaches the card queue (which makes `srs/`) on every path but
    // the first two: no concepts yet, or a retest due.
    let folder = root.join("learn").join(&slug);
    let mut dirs = vec![folder.clone()];
    if !(out.stdout.starts_with("build: ") || out.stdout.starts_with("retest: ")) {
        dirs.push(folder.join("srs"));
    }
    if json {
        let step = lp::next_step(root, project, None).ok()?;
        let text = step_json(root, &slug, &step)?;
        touch_dirs(root, &dirs)?;
        return done(text);
    }
    touch_dirs(root, &dirs)?;
    done(out.stdout)
}

// ---------- learn tour approve and export, for a tour that is not there ----------

/// Appends one `cli.error` row as `events.emit` writes it (keys sorted).
fn emit_error(ctx: &Ctx, command: &str, class: &str) {
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let stamp = events::stamp(secs);
    let pairs = [
        ("command", command),
        ("error", class),
        ("event", "cli.error"),
        ("ts", stamp.as_str()),
        ("v", events::version()),
        ("via", ctx.env.caps.via),
    ];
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

/// `cli.main` on a caught error: the `cli.error` row, `error: <message>`,
/// exit 2, and no `cli.run` row.
fn cli_error(ctx: &Ctx, class: &str, message: &str) -> Option<Outcome> {
    emit_error(ctx, "learn.tour", class);
    Some(Outcome {
        stdout: format!("error: {message}\n"),
        stderr: String::new(),
        code: 2,
        emit_event: false,
    })
}

/// `re.fullmatch(r"[a-z0-9][a-z0-9-]*", name)`.
fn tour_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
}

/// True when every part of `root/parts` is absent or a plain folder.
fn dirs_ok(root: &Path, parts: &[&str]) -> bool {
    let mut at = root.to_path_buf();
    for part in parts {
        at = at.join(part);
        if let Ok(meta) = std::fs::symlink_metadata(&at) {
            if !meta.is_dir() {
                return false;
            }
        }
    }
    true
}

/// `tour.approve` and `tour.export` both start with `_load`: a bad tour
/// name is a `ValueError` before any folder is made; otherwise `lp.folder`
/// makes `learn/<slug>/`, and a missing tour file is a `KeyError` (printed
/// as its repr). A tour that is there is approved or exported. A damaged
/// tour or project, and a project name with characters `repr` may escape,
/// go to Python.
fn tour(args: &Parsed, ctx: &Ctx, approve: bool) -> Option<Outcome> {
    let project = args.text("project")?;
    let name = args.text("name")?;
    let by = if approve { args.text("by")? } else { "" };
    if !tour_name(name) {
        return cli_error(
            ctx,
            "valueerror",
            "a tour name is lowercase letters, digits, and hyphens",
        );
    }
    if project.chars().any(char::is_control) {
        return None;
    }
    let slug = lp::slug(project);
    let root = &ctx.root;
    if !dirs_ok(root, &["learn", &slug, "tours"]) {
        return None;
    }
    let file = root
        .join("learn")
        .join(&slug)
        .join("tours")
        .join(format!("{name}.json"));
    match std::fs::symlink_metadata(&file) {
        Ok(meta) if meta.is_file() => return present_tour(ctx, project, name, &file, approve, by),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        _ => return None,
    }
    let plain = |c: char| (' '..='~').contains(&c) || c.is_alphanumeric();
    if !project.chars().all(plain) {
        return None;
    }
    touch_dirs(root, &[root.join("learn").join(&slug)])?;
    let message = format!(
        "no tour {name} in {project}; add one with `careerbrew learn tour add {project} {name} FILE`"
    );
    cli_error(ctx, "keyerror", &py_repr(&message))
}

/// A tour as `tour add` writes it: the staged repository it names, a title,
/// and at least one step with a file, a line and a description.
struct Tour {
    record: Value,
    repo: PathBuf,
}

fn read_tour(root: &Path, project: &str, name: &str) -> Option<Tour> {
    let slug = lp::slug(project);
    let relative = format!("learn/{slug}/tours/{name}.json");
    let record = careerbrew_learn::read_json(root, &relative, Value::Null).ok()?;
    let fields = record.as_object()?;
    fields.get("title")?.as_str()?;
    let steps = fields.get("steps")?.as_array()?;
    if steps.is_empty() {
        return None;
    }
    for step in steps {
        str_of(step, "file")?;
        step.get("line")?.as_u64()?;
        str_of(step, "description")?;
        if step
            .get("concept")
            .is_some_and(|c| !(c.is_null() || c.is_string()))
        {
            return None;
        }
    }
    let approved = fields.get("approved");
    if approved.is_some_and(|a| !a.is_null() && str_of(a, "sha").is_none()) {
        return None;
    }
    let label = str_of(&record, "repo")?;
    let manifest = lp::manifest(root, project).ok()?;
    let mut repo = None;
    for source in manifest.get("sources")?.as_array()? {
        if str_of(source, "kind")? == "repo" && str_of(source, "label")? == label {
            repo = Some(PathBuf::from(str_of(source, "path")?));
        }
    }
    Some(Tour {
        repo: repo?,
        record,
    })
}

/// `tour.approve` and `tour.export` of a tour that is there.
fn present_tour(
    ctx: &Ctx,
    project: &str,
    name: &str,
    file: &Path,
    approve: bool,
    by: &str,
) -> Option<Outcome> {
    let root = &ctx.root;
    super::rust16::pin_naive_clock(root)?;
    let plaintext = careerbrew_vault::transfer::Context::from_env()
        .is_ok_and(|ctx| !ctx.store().encryption_enabled());
    if !(clock_ok() && (plaintext || key_present())) {
        return None;
    }
    let tour = read_tour(root, project, name)?;
    // `subprocess.run(["git", ...])` raises without git on PATH.
    let git = std::process::Command::new("git").arg("--version").output();
    if !git.is_ok_and(|out| out.status.success()) {
        return None;
    }
    let slug = lp::slug(project);
    if approve {
        touch_dirs(
            root,
            &[root.join("learn").join(&slug), file.parent()?.to_path_buf()],
        )?;
        let record = careerbrew_learn::tour::approve(root, project, name, by).ok()?;
        let sha = record["approved"]["sha"].as_str()?.to_owned();
        let _ = careerbrew_feed::emit(
            root,
            "learn.tour",
            vec![("action", Canon::Str("approve".into()))],
        );
        return done(format!(
            "tour {name} approved at {}\n",
            sha.chars().take(12).collect::<String>()
        ));
    }
    export_tour(ctx, project, name, &tour)
}

/// `json.dumps(codetour, indent=2)`: insertion order and ASCII escapes.
fn codetour(title: &str, steps: &[(String, u64, String)]) -> String {
    let quote = |text: &str| {
        let mut out = String::new();
        crate::render::py_string(text, &mut out);
        out
    };
    let steps = steps
        .iter()
        .map(|(file, line, description)| {
            format!(
                "    {{\n      \"file\": {},\n      \"line\": {line},\n      \"description\": {}\n    }}",
                quote(file),
                quote(description)
            )
        })
        .collect::<Vec<_>>()
        .join(",\n");
    format!(
        "{{\n  \"$schema\": \"https://aka.ms/codetour-schema\",\n  \"title\": {},\n  \"steps\": [\n{steps}\n  ]\n}}",
        quote(title)
    )
}

fn export_tour(ctx: &Ctx, project: &str, name: &str, tour: &Tour) -> Option<Outcome> {
    let root = &ctx.root;
    let slug = lp::slug(project);
    let concepts = concept_rows(root, &slug)?;
    let mut titles = Vec::new();
    for concept in &concepts {
        titles.push((str_of(concept, "id")?, str_of(concept, "title")?));
    }
    let log = careerbrew_learn::read_jsonl(root, &format!("learn/{slug}/log.jsonl")).ok()?;
    if !log.iter().all(|row| {
        ["concept", "mode", "result", "confidence", "level"]
            .iter()
            .all(|key| str_of(row, key).is_some())
    }) {
        return None;
    }
    let log = lp::current_rows(&concepts, &log);
    let out_dir = root.join("out").join("tours");
    let out = out_dir.join(format!("{slug}-{name}.tour"));
    let plain_or_absent = |path: &Path| {
        std::fs::symlink_metadata(path).map_or_else(
            |error| error.kind() == std::io::ErrorKind::NotFound,
            |meta| meta.is_file(),
        )
    };
    if !dirs_ok(root, &["out", "tours"]) || !plain_or_absent(&out) {
        return None;
    }
    let shown = out.to_str()?;
    let review = careerbrew_learn::tour::review_state(root, project, &tour.record)
        .ok()
        .filter(|_| tour.repo.is_dir())?;
    let mut steps = Vec::new();
    let mut faded = 0_usize;
    for step in tour.record.get("steps")?.as_array()? {
        let concept = str_of(step, "concept").unwrap_or_default();
        let mastered =
            !concept.is_empty() && lp::mastered(log.get(concept).map_or(&[], Vec::as_slice));
        let description = if mastered {
            faded += 1;
            let title = titles.iter().rev().find(|(id, _)| *id == concept)?.1;
            careerbrew_learn::tour::FADED.replace("{title}", title)
        } else {
            str_of(step, "description")?.to_owned()
        };
        steps.push((
            str_of(step, "file")?.to_owned(),
            step.get("line")?.as_u64()?,
            description,
        ));
    }
    let state = review.state;
    if let Some(note) = review.warning() {
        let first = &mut steps.first_mut()?.2;
        *first = format!("**{note}**\n\n{first}");
    }
    touch_dirs(root, &[root.join("learn").join(&slug), out_dir])?;
    std::fs::write(&out, codetour(tour.record.get("title")?.as_str()?, &steps)).ok()?;
    let count = |n: usize| Canon::Int((n as u64).into());
    let _ = careerbrew_feed::emit(
        root,
        "learn.tour",
        vec![
            ("action", Canon::Str("export".into())),
            ("status", Canon::Str(state.to_owned())),
            ("steps", count(steps.len())),
            ("faded", count(faded)),
        ],
    );
    done(format!(
        "tour {name}: {state}, {faded}/{} step(s) faded to a prediction; open {shown} with CodeTour: Open Tour File\n",
        steps.len()
    ))
}

// ---------- wave 7: learn concepts ----------

/// A string `str.strip` and `str.trim` read the same way, that needs no
/// escape PyYAML and the vault reader could see differently: no control
/// character but `\n` and `\t`.
fn plain_text(text: &str) -> bool {
    !text
        .chars()
        .any(|c| (c < ' ' && c != '\n' && c != '\t') || c == '\u{7f}' || c == '\u{feff}')
}

fn map_pairs(value: &Canon) -> Option<&[(Canon, Canon)]> {
    match value {
        Canon::Map(pairs) => Some(pairs),
        _ => None,
    }
}

/// The value under a string key in a map whose keys are all strings, once
/// each; None (refuse) for any other key.
fn str_map(value: &Canon) -> Option<Vec<(&str, &Canon)>> {
    let mut out: Vec<(&str, &Canon)> = Vec::new();
    for (key, item) in map_pairs(value)? {
        let Canon::Str(key) = key else {
            return None;
        };
        if out.iter().any(|(known, _)| *known == key) {
            return None;
        }
        out.push((key, item));
    }
    Some(out)
}

fn lookup<'a>(map: &[(&str, &'a Canon)], key: &str) -> Option<&'a Canon> {
    map.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

/// Absent or a string (`str(c.get(key, ""))` then reads it as is).
fn opt_str<'a>(map: &[(&str, &'a Canon)], key: &str) -> Option<Option<&'a str>> {
    match lookup(map, key) {
        None => Some(None),
        Some(Canon::Str(text)) => Some(Some(text)),
        Some(_) => None,
    }
}

/// Absent, or a list whose items pass `item`.
fn opt_list<'a>(
    map: &[(&str, &'a Canon)],
    key: &str,
    item: impl Fn(&Canon) -> bool,
) -> Option<&'a [Canon]> {
    match lookup(map, key) {
        None => Some(&[]),
        Some(Canon::List(items)) if items.iter().all(item) => Some(items),
        Some(_) => None,
    }
}

/// True for every string inside `value` passing `plain_text`.
fn all_plain(value: &Canon) -> bool {
    match value {
        Canon::Str(text) => plain_text(text),
        Canon::List(items) => items.iter().all(all_plain),
        Canon::Map(pairs) => pairs.iter().all(|(k, v)| all_plain(k) && all_plain(v)),
        _ => true,
    }
}

/// The concept rows in the shape Python's `check_concepts` reads without an
/// error, and the learn crate reads the same way: maps with string keys;
/// `id` a non-empty string (absent once at most), unique, not "None";
/// `section` and `title` strings; `prereqs` and `cites` lists of strings
/// (no prerequisite "" or "None": Python keys an absent id as "None");
/// `questions` a list of maps with string `bloom`, `prompt`, `answer` and
/// `kind`, list `options` and `misconceptions`.
fn concepts_ok(rows: &[Canon]) -> Option<()> {
    let mut ids: Vec<&str> = Vec::new();
    let mut absent_ids = 0;
    for row in rows {
        let map = str_map(row)?;
        match opt_str(&map, "id")? {
            None => absent_ids += 1,
            Some(id) => {
                if id.is_empty() || id == "None" || ids.contains(&id) {
                    return None;
                }
                ids.push(id);
            }
        }
        opt_str(&map, "section")?;
        opt_str(&map, "title")?;
        let is_str = |v: &Canon| matches!(v, Canon::Str(_));
        for parent in opt_list(&map, "prereqs", is_str)? {
            if matches!(parent, Canon::Str(p) if p.is_empty() || p == "None") {
                return None;
            }
        }
        opt_list(&map, "cites", is_str)?;
        for question in opt_list(&map, "questions", |v| matches!(v, Canon::Map(_)))? {
            let q = str_map(question)?;
            for key in ["bloom", "prompt", "answer", "kind"] {
                opt_str(&q, key)?;
            }
            match lookup(&q, "options") {
                None | Some(Canon::Null) | Some(Canon::List(_)) => {}
                Some(_) => return None,
            }
            opt_list(&q, "misconceptions", |_| true)?;
        }
    }
    (absent_ids <= 1).then_some(())
}

/// The manifest in the shape `_cite_ok` reads without an error: absent, or
/// a map whose `sources` (when there) are maps with string `key` and
/// `kind`, a string `path` for a repo, and a string `file` when set.
fn manifest_ok(root: &Path, slug: &str) -> Option<Canon> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let manifest = context
        .store()
        .read_json(
            &root.join(format!("learn/{slug}/manifest.json")),
            Canon::Null,
            false,
        )
        .ok()?;
    if matches!(manifest, Canon::Null) {
        return Some(manifest);
    }
    let map = str_map(&manifest)?;
    for source in opt_list(&map, "sources", |v| matches!(v, Canon::Map(_)))? {
        let s = str_map(source)?;
        opt_str(&s, "key")??;
        let kind = opt_str(&s, "kind")??;
        opt_str(&s, "file")?;
        if kind == "repo" {
            opt_str(&s, "path")??;
        }
    }
    Some(manifest)
}

/// The notes folder as Python's `rglob("*.md")` and the learn crate's glob
/// both read it: no symlink, UTF-8 names, no `.MD` look-alike.
fn notes_ok(dir: &Path) -> Option<()> {
    let meta = match std::fs::symlink_metadata(dir) {
        Err(_) => return Some(()),
        Ok(meta) => meta,
    };
    if !meta.is_dir() {
        return None;
    }
    for entry in std::fs::read_dir(dir).ok()? {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        if name.to_lowercase().ends_with(".md") && !name.ends_with(".md") {
            return None;
        }
        if name.contains(['*', '?', '[', ']']) {
            return None;
        }
        let kind = entry.file_type().ok()?;
        if kind.is_symlink() {
            return None;
        }
        if kind.is_dir() {
            notes_ok(&entry.path())?;
        }
    }
    Some(())
}

/// The `model.json` that `import_concepts` writes: the old one without the
/// retests of concepts that are gone, or nothing to write.
fn model_kept(root: &Path, slug: &str, ids: &[&str]) -> Option<Option<Canon>> {
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let model = context
        .store()
        .read_json(
            &root.join(format!("learn/{slug}/model.json")),
            Canon::Null,
            false,
        )
        .ok()?;
    if matches!(model, Canon::Null) {
        return Some(None);
    }
    let map = str_map(&model)?;
    let Some(retests) = lookup(&map, "retests") else {
        return Some(None);
    };
    let rows = str_map(retests)?;
    if rows.iter().all(|(id, _)| ids.contains(id)) {
        return Some(None);
    }
    let kept = rows
        .into_iter()
        .filter(|(id, _)| ids.contains(id))
        .map(|(id, value)| (Canon::Str(id.to_owned()), value.clone()))
        .collect();
    Some(Some(with_value(&model, "retests", Canon::Map(kept))?))
}

/// `{**map, key: value}` for a key the map already has.
fn with_value(map: &Canon, key: &str, value: Canon) -> Option<Canon> {
    let mut pairs = map_pairs(map)?.to_vec();
    let slot = pairs
        .iter_mut()
        .find(|(known, _)| matches!(known, Canon::Str(known) if known == key))?;
    slot.1 = value;
    Some(Canon::Map(pairs))
}

/// What a successful import writes, worked out before anything is written.
struct Plan {
    concepts: String,
    deck: String,
    /// The manifest with its stale list cleared.
    manifest: Option<Canon>,
    /// The model without the retests of concepts that are gone.
    model: Option<Canon>,
}

/// None when a text cannot be proven identical.
fn import_plan(root: &Path, slug: &str, rows: &[Canon], manifest: &Canon) -> Option<Plan> {
    let mut cleared = None;
    if !matches!(manifest, Canon::Null) {
        let map = str_map(manifest)?;
        match lookup(&map, "stale") {
            None | Some(Canon::Null) => {}
            Some(Canon::List(items)) if items.is_empty() => {}
            Some(Canon::List(_)) => {
                cleared = Some(with_value(manifest, "stale", Canon::List(Vec::new()))?);
            }
            Some(_) => return None,
        }
    }
    let mut ids = Vec::new();
    let mut cards = Vec::new();
    for row in rows {
        let map = str_map(row)?;
        let id = opt_str(&map, "id")??;
        ids.push(id);
        let section = opt_str(&map, "section")??;
        let cites: Vec<&str> = opt_list(&map, "cites", |_| true)?
            .iter()
            .map(|cite| match cite {
                Canon::Str(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<Option<_>>()?;
        let questions = opt_list(&map, "questions", |_| true)?;
        let pick = questions
            .iter()
            .find(|q| {
                str_map(q).is_some_and(|q| matches!(opt_str(&q, "kind"), Some(None | Some("open"))))
            })
            .or_else(|| questions.first())?;
        let q = str_map(pick)?;
        let question = opt_str(&q, "prompt")??.trim();
        let answer = opt_str(&q, "answer")??.trim();
        if question.is_empty() || answer.is_empty() {
            return None;
        }
        let source = cites.join(", ");
        let s = |text: &str| Canon::Str(text.to_owned());
        let mut card = vec![
            (s("id"), s(id)),
            (s("question"), s(question)),
            (s("answer"), s(answer)),
            (s("topic"), Canon::Str(careerbrew_learn::casefold(section))),
            (s("tags"), Canon::List(vec![s(section)])),
        ];
        if !source.is_empty() {
            card.push((s("source"), Canon::Str(source)));
        }
        cards.push(Canon::Map(card));
    }
    let model = model_kept(root, slug, &ids)?;
    let key = |text: &str| Canon::Str(text.to_owned());
    let concepts = crate::pyyaml::safe_dump(&Canon::Map(vec![(
        key("concepts"),
        Canon::List(rows.to_vec()),
    )]))?;
    let deck = crate::pyyaml::safe_dump(&Canon::Map(vec![(key("cards"), Canon::List(cards))]))?;
    Some(Plan {
        concepts,
        deck,
        manifest: cleared,
        model,
    })
}

/// Appends one `learn.concepts` row as `events.emit` writes it (keys sorted).
fn emit_concepts(ctx: &Ctx, count: usize) {
    if !ctx.env.caps.events_on {
        return;
    }
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let stamp = events::stamp(secs);
    let mut line = String::from("{\"concepts\": ");
    line.push_str(&count.to_string());
    line.push_str(", \"event\": \"learn.concepts\", \"status\": \"ok\", \"ts\": ");
    crate::render::py_string(&stamp, &mut line);
    line.push_str(", \"v\": ");
    crate::render::py_string(events::version(), &mut line);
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

/// True when an `&` could start an anchor: not inside a word, such as
/// `R&D`, and not alone, such as `A & B`.
fn may_anchor(text: &str) -> bool {
    text.match_indices('&').any(|(at, _)| {
        let inside = text[..at]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric);
        let alone = text[at + 1..]
            .chars()
            .next()
            .is_none_or(char::is_whitespace);
        !(inside || alone)
    })
}

/// `learn concepts PROJECT FILE [--check] [--consume]`: the check (any data
/// folder), the import's "not imported" error, and an import
/// that writes only `concepts.yaml` and the deck.
fn concepts(args: &Parsed, ctx: &Ctx) -> Option<Outcome> {
    let project = args.text("project")?;
    let given = args.text("file")?;
    // Python reads `str(Path(a.file))`.
    let file = super::rust28b2_indie::py_path(given);
    let file = file.as_str();
    let check = args.flag("check");
    let json = args.flag("json");
    let consume = args.flag("consume");
    let root = &ctx.root;
    // A sealed folder needs the key (Python could make one); a plaintext
    // folder reads no key.
    let sealed = careerbrew_vault::transfer::Context::from_env()
        .ok()?
        .store()
        .encryption_enabled();
    if (sealed && !key_present()) || given.is_empty() {
        return None;
    }
    // The learn crate globs under the root; a pattern character breaks it.
    if root
        .to_str()
        .is_none_or(|r| r.contains(['*', '?', '[', ']']))
    {
        return None;
    }
    // A mistyped path.
    if !file.chars().any(char::is_control) && matches!(Path::new(file).try_exists(), Ok(false)) {
        return ctx.python_error(
            "learn.concepts",
            "filenotfounderror",
            &format!("[Errno 2] No such file or directory: {}", py_repr(file)),
        );
    }
    let meta = std::fs::metadata(file).ok()?;
    if !meta.is_file() {
        return None;
    }
    // `read_text` turns `\r\n` and `\r` into `\n`.
    let input = std::fs::read_to_string(file).ok()?;
    let text = input.replace("\r\n", "\n").replace('\r', "\n");
    // PyYAML skips one byte order mark at the start.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    // Anchors make PyYAML share objects (and write `&id001`); a second BOM,
    // tabs, directives and control characters are where the two YAML readers
    // could part.
    if !plain_text(text)
        || text.contains('\t')
        || may_anchor(text)
        || text.lines().any(|line| line.starts_with('%'))
    {
        return None;
    }
    let doc = careerbrew_vault::json_yaml::yaml_read(text).ok()?;
    if !all_plain(&doc) {
        return None;
    }
    // `(yaml.safe_load(...) or {}).get("concepts", [])`.
    let empty = match &doc {
        Canon::Null | Canon::Bool(false) => true,
        Canon::Int(n) => n.to_string() == "0",
        Canon::Str(s) => s.is_empty(),
        Canon::List(items) => items.is_empty(),
        Canon::Map(pairs) => pairs.is_empty(),
        _ => false,
    };
    // `concepts: []` empties the deck on purpose. A file without the list (a
    // mistyped key, an empty file) must not (#3296).
    let unlisted = empty
        || matches!(&doc, Canon::Map(pairs) if !pairs
            .iter()
            .any(|(key, _)| matches!(key, Canon::Str(key) if key == "concepts")));
    if unlisted && !check {
        emit_error(ctx, "learn.concepts", "valueerror");
        return Some(Outcome {
            stdout: "error: Missing concepts list. Kept the input, deck and retests. Add a `concepts:` list, then import again.\n".to_owned(),
            stderr: String::new(),
            code: 2,
            emit_event: false,
        });
    }
    let rows: Vec<Canon> = match &doc {
        _ if empty => Vec::new(),
        Canon::Map(_) => {
            let map = str_map(&doc)?;
            match lookup(&map, "concepts") {
                None => Vec::new(),
                Some(Canon::List(items)) => items.clone(),
                Some(_) => return None,
            }
        }
        // Any other truthy value has no `.get`: Python stops before it
        // reads or writes anything more.
        Canon::Bool(_) | Canon::Int(_) | Canon::Str(_) | Canon::List(_) => {
            emit_error(ctx, "learn.concepts", "attributeerror");
            return Some(Outcome {
                stdout: String::new(),
                stderr: "AttributeError: the file has no 'concepts' mapping\n".to_owned(),
                code: 1,
                emit_event: false,
            });
        }
        _ => return None,
    };
    concepts_ok(&rows)?;
    let slug = lp::slug(project);
    if !dirs_ok(root, &["learn", &slug]) {
        return None;
    }
    let folder = root.join("learn").join(&slug);
    let manifest = manifest_ok(root, &slug)?;
    notes_ok(&folder.join("notes"))?;
    if sealed && !check {
        // Validate both destinations before replacing either record.
        let context = careerbrew_vault::transfer::Context::from_env().ok()?;
        for name in ["concepts.yaml", "srs/decks/concepts.yaml"] {
            context.store().read_bytes(&folder.join(name), false).ok()?;
        }
    }
    // An import that may succeed must know its writes first; when it cannot
    // and the project folder is new, the check below would make the folder
    // before the refusal.
    let plan = if check {
        None
    } else {
        import_plan(root, &slug, &rows, &manifest)
    };
    if !check && plan.is_none() && !folder.is_dir() {
        return None;
    }
    let values: Vec<Value> = rows
        .iter()
        .map(careerbrew_setup::value::from_canon)
        .collect();
    touch_dirs(root, std::slice::from_ref(&folder))?;
    let mut problems = lp::check_concepts(root, project, &values).ok()?;
    if check {
        // The import refuses this file, so the check cannot pass it (#3309).
        if unlisted {
            problems.insert(0, "the file has no `concepts:` list".to_owned());
        }
        let mut out = String::new();
        for line in &problems {
            out.push_str(&format!("  {line}\n"));
        }
        out.push_str(&format!(
            "concepts check: {}\n",
            if problems.is_empty() {
                "pass".to_owned()
            } else {
                format!("{} problem(s)", problems.len())
            }
        ));
        return Some(Outcome {
            stdout: if json {
                format!("{}\n", serde_json::json!({"problems":problems}))
            } else {
                out
            },
            stderr: String::new(),
            code: i32::from(!problems.is_empty()),
            emit_event: true,
        });
    }
    if !problems.is_empty() {
        emit_error(ctx, "learn.concepts", "valueerror");
        return Some(Outcome {
            stdout: format!(
                "error: concepts not imported:\n  {}\n",
                problems.join("\n  ")
            ),
            stderr: String::new(),
            code: 2,
            emit_event: false,
        });
    }
    plan?;
    // `learn answer` can earn a retest meanwhile, so what is kept is worked
    // out again under the lock it takes (#3142).
    let _project = careerbrew_vault::lock::acquire_parent(&folder.join("model.json")).ok()?;
    if consume {
        if let Err(error) = check_input(file, &input) {
            return Some(consume_error(ctx, "learn.concepts", error));
        }
    }
    let manifest = manifest_ok(root, &slug)?;
    let mut plan = import_plan(root, &slug, &rows, &manifest)?;
    let mut staged =
        careerbrew_setup::value::from_canon(plan.manifest.as_ref().unwrap_or(&manifest));
    if lp::baseline_citations(&mut staged, &values).ok()? {
        plan.manifest = Some(careerbrew_setup::value::to_canon(&staged));
    }
    let context = careerbrew_vault::transfer::Context::from_env().ok()?;
    let store = context.store();
    let path = folder.join("concepts.yaml");
    let mut backup = None;
    let changed = match lp::changed_titles(root, project, &values) {
        Ok(changed) => changed,
        Err(_) => {
            // A log or key error must never authorize replacing a valid deck.
            let name = format!(
                "concepts-{}.yaml",
                careerbrew_learn::now().format("%Y-%m-%d-%H%M%S")
            );
            let copy = folder.join(&name);
            let saved = match store.read_text_nofollow(&path, false) {
                Ok(old) if careerbrew_vault::json_yaml::yaml_read(&old).is_err() => matches!(
                    store.write_text_checked(&copy, &old, |_| {
                        std::fs::symlink_metadata(&copy)
                            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                    }),
                    Ok(true)
                ),
                // Keep the exact bytes, including any vault envelope. The store
                // replaces the original by rename, leaving the backup intact.
                Err(careerbrew_vault::atomic::StoreError::Utf8) => {
                    std::fs::hard_link(&path, &copy).is_ok()
                }
                _ => return None,
            };
            if !saved {
                return Some(consume_error(ctx, "learn.concepts", &format!(
                    "Could not back up the damaged deck to {name}. Kept the original and the input. Check the destination and retry."
                )));
            }
            backup = Some(name);
            Vec::new()
        }
    };
    let decks = folder.join("srs").join("decks");
    let save = || {
        store.write_text(&path, &plan.concepts).ok()?;
        for (name, value) in [
            ("manifest.json", &plan.manifest),
            ("model.json", &plan.model),
        ] {
            if let Some(value) = value {
                store.write_json(&folder.join(name), value).ok()?;
            }
        }
        std::fs::create_dir_all(&decks).ok()?;
        store
            .write_text(&decks.join("concepts.yaml"), &plan.deck)
            .ok()
    };
    if save().is_none() {
        let name = backup.as_deref()?;
        return Some(consume_error(ctx, "learn.concepts", &format!(
            "Import stopped while saving. The old deck is in {name} beside concepts.yaml. Kept the input. Check the project files before retrying."
        )));
    }
    emit_concepts(ctx, rows.len());
    if consume {
        let saved: [&Path; 2] = [&folder.join("concepts.yaml"), &decks.join("concepts.yaml")];
        if let Err(error) = consume_input(file, &input, &saved) {
            if let Some(name) = &backup {
                return Some(consume_error(
                    ctx,
                    "learn.concepts",
                    &format!("{error} The old deck is in {name} beside concepts.yaml."),
                ));
            }
            return Some(consume_error(ctx, "learn.concepts", error));
        }
    }
    let mut sections: Vec<&str> = Vec::new();
    for row in &rows {
        let map = str_map(row)?;
        let section = opt_str(&map, "section")??;
        if !sections.contains(&section) {
            sections.push(section);
        }
    }
    if json {
        let mut result = serde_json::json!({"concepts":rows.len(),"sections":sections.len(),"changed_titles":changed});
        if let Some(name) = backup {
            result["backup"] = Value::String(name);
        }
        return done(format!("{result}\n"));
    }
    let mut summary = careerbrew_learn::cli::import_summary(rows.len(), sections.len(), &changed);
    if let Some(name) = backup {
        summary.push_str(&format!("Saved the damaged deck beside concepts.yaml as {name}. Kept all answers. Could not compare titles.\n"));
    }
    done(summary)
}

pub(super) const CHANGED_INPUT: &str =
    "The input changed during import. Kept the source. Check it and retry the import.";
const UNREADABLE_INPUT: &str =
    "cannot read the input. Check the source path and permissions, then retry the import.";

fn check_input(file: &str, input: &str) -> Result<(), &'static str> {
    if std::fs::read_to_string(file).map_err(|_| UNREADABLE_INPUT)? != input {
        return Err(CHANGED_INPUT);
    }
    Ok(())
}

pub(super) fn consume_error(ctx: &Ctx, command: &str, message: &str) -> Outcome {
    emit_error(ctx, command, "oserror");
    Outcome {
        stdout: String::new(),
        stderr: format!("error: {message}\n"),
        code: 2,
        emit_event: false,
    }
}

// Resolve aliases after saving, then compare the original bytes before removal.
pub(super) fn consume_input(file: &str, input: &str, saved: &[&Path]) -> Result<(), &'static str> {
    let source = Path::new(file)
        .canonicalize()
        .map_err(|_| UNREADABLE_INPUT)?;
    for path in saved {
        if path
            .canonicalize()
            .map_err(|_| "Check the saved copy before removing the source.")?
            == source
        {
            return Ok(());
        }
    }
    check_input(file, input)?;
    std::fs::remove_file(file)
        .map_err(|_| "Imported the file but could not remove the source. Check its permissions.")
}
