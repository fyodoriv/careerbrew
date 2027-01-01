//! Interview flashcards, FSRS reviews, leeches, and local-day statistics.

use crate::fsrs::{self, CardState, Phase};
use crate::{
    append_jsonl, astimezone_zone, casefold, digest, emit, field, read_json, read_jsonl, read_yaml,
    stamp_at, strings, text, truthy, write_json, Result, TutorError,
};
use careerbrew_vault::canon::Canon;
use chrono::{DateTime, Duration, FixedOffset, NaiveDate};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

pub const LEECH_LAPSES: u64 = 8;
pub const DEFAULT_NEW_PER_DAY: i64 = 20;

fn slug(value: &str) -> String {
    let folded = casefold(value);
    let slug = Regex::new(r"[^a-z0-9]+")
        .expect("card slug regex")
        .replace_all(&folded, "-")
        .trim_matches('-')
        .to_owned();
    if slug.is_empty() {
        "card".into()
    } else {
        slug
    }
}

fn state_path() -> &'static str {
    "tutor/card-state.json"
}

fn reviews_path() -> &'static str {
    "tutor/card-reviews.jsonl"
}

fn meta_path() -> &'static str {
    "tutor/card-meta.json"
}

pub(crate) fn overrides_path() -> &'static str {
    "tutor/card-overrides.json"
}

pub(crate) fn deck_path(name: &str) -> String {
    format!("tutor/decks/{}.yaml", slug(name))
}

/// True when a correction was migrated or a stale correction was dropped.
fn apply_override(
    overrides: &mut Map<String, Value>,
    id: &str,
    question: &str,
    markup: Option<&str>,
    answer: &mut String,
) -> bool {
    let Some(ov) = overrides.get_mut(id) else {
        return false;
    };
    let previous = text(ov.get("original_answer").or_else(|| field(ov, "previous")));
    let fixed = text(field(ov, "answer"));
    // Refresh can write the approved pair back after import has applied the fix.
    if ov["question"] == question && *answer == fixed {
        return false;
    }
    let question_key = if ov["original_question"].is_string() {
        "original_question"
    } else {
        "question"
    };
    let saved = text(field(ov, question_key));
    let migrate = saved != question
        && markup.is_some_and(|raw| crate::notion::previous_spelling(raw) == saved);
    if (saved == question || migrate) && (answer == &previous || answer == &fixed) {
        *answer = fixed;
        if migrate {
            ov[question_key] = json!(question);
        }
        migrate
    } else {
        overrides.remove(id);
        true
    }
}

/// YAML resolves unquoted yes and no to booleans. The private deck stores
/// Python's text spelling while the decision ledger retains the scalar.
pub(crate) fn deck_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::Bool(true)) => "True".into(),
        Some(Value::Bool(false)) => "False".into(),
        other => text(other),
    }
}

pub fn write_deck(root: &Path, name: &str, deck: &[Value]) -> Result<usize> {
    let saved = read_json(root, overrides_path(), json!({}))?;
    let mut overrides = saved.as_object().cloned().unwrap_or_default();
    let mut changed = false;
    let mut clean = Vec::new();
    for card in deck {
        let question = text(field(card, "question")).trim().to_owned();
        let mut answer = deck_text(field(card, "answer")).trim().to_owned();
        if question.is_empty() || answer.is_empty() {
            continue;
        }
        let id = text(field(card, "id"));
        changed |= apply_override(
            &mut overrides,
            &id,
            &question,
            card.get("original_markup").and_then(Value::as_str),
            &mut answer,
        );
        let tags = strings(field(card, "tags"));
        let topic = text(field(card, "topic"));
        let topic = if topic.is_empty() {
            tags.first().cloned().unwrap_or_else(|| "general".into())
        } else {
            topic
        };
        let mut row = json!({
            "id": id,
            "question": question,
            "answer": answer,
            "topic": casefold(&topic),
            "tags": tags,
        });
        if truthy(field(card, "source")) {
            row["source"] = field(card, "source").cloned().unwrap_or(Value::Null);
        }
        clean.push(stored_card(&row));
    }
    let count = clean.len();
    write_stored_deck(
        root,
        &deck_path(name),
        vec![(Canon::Str("cards".into()), Canon::List(clean))],
    )?;
    if changed {
        write_json(root, overrides_path(), &Value::Object(overrides))?;
    }
    Ok(count)
}

type Pairs = Vec<(Canon, Canon)>;

/// Preserve the key order used by Python's deck writer for additions and imports.
fn stored_card(card: &Value) -> Canon {
    Canon::Map(
        ["id", "question", "answer", "topic", "tags", "source"]
            .into_iter()
            .filter_map(|key| {
                Some((
                    Canon::Str(key.into()),
                    careerbrew_setup::value::to_canon(card.get(key)?),
                ))
            })
            .collect(),
    )
}

/// A deck as stored, so a rewrite keeps the key order of every card.
fn read_deck(root: &Path, relative: &str) -> Result<Pairs> {
    let empty = Canon::Map(vec![(Canon::Str("cards".into()), Canon::List(Vec::new()))]);
    let value = crate::context()?
        .store()
        .read_yaml(&root.join(relative), empty, true)?;
    Ok(match value {
        Canon::Map(pairs) => pairs,
        _ => Vec::new(),
    })
}

/// `store.write_yaml`: PyYAML's bytes, or the plain emitter for a value the
/// PyYAML one does not serve.
fn write_stored_deck(root: &Path, relative: &str, deck: Pairs) -> Result<()> {
    let path = root.join(relative);
    let deck = Canon::Map(deck);
    let context = crate::context()?;
    match crate::pyyaml::safe_dump(&deck) {
        Some(text) => context.store().write_text(&path, &text)?,
        None => context.store().write_yaml(&path, &deck)?,
    }
    Ok(())
}

fn key<'a>(pairs: &'a mut Pairs, name: &str) -> Option<&'a mut Canon> {
    pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == name))
        .map(|(_, v)| v)
}

/// The deck's card list, added at the end when the file has none.
fn rows_of(deck: &mut Pairs) -> Vec<Canon> {
    match key(deck, "cards") {
        Some(Canon::List(rows)) => std::mem::take(rows),
        _ => Vec::new(),
    }
}

fn put_rows(deck: &mut Pairs, rows: Vec<Canon>) {
    match key(deck, "cards") {
        Some(slot) => *slot = Canon::List(rows),
        None => deck.push((Canon::Str("cards".into()), Canon::List(rows))),
    }
}

// Keep and reapply must agree on which correction belongs to a rewrite.
pub(crate) fn corrects_rewrite(decision: &Value, correction: &Value) -> bool {
    decision["action"] == "rewrite"
        && decision["question"] == correction["question"]
        && correction["answer"].is_string()
        && decision["original_answer"].is_string()
        && decision["original_answer"] == correction["original_answer"]
}

pub(crate) fn holds_rewrite(decision: &Value, card: &Value, correction: &Value) -> bool {
    decision["action"] == "rewrite"
        && decision["question"] == card["question"]
        && (deck_text(decision.get("answer")).trim() == deck_text(card.get("answer")).trim()
            || (corrects_rewrite(decision, correction) && correction["answer"] == card["answer"]))
}

/// `cards.update`: update one card's answer in place, keeping its id and FSRS state.
pub fn update(root: &Path, card_id: &str, answer: &str) -> Result<Value> {
    if answer.trim().is_empty() {
        return Err(TutorError::value("a card needs an answer"));
    }
    let folder = root.join("tutor/decks");
    let mut paths = std::fs::read_dir(&folder)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "yaml"))
        .collect::<Vec<_>>();
    paths.sort();
    for path in paths {
        let relative = format!(
            "tutor/decks/{}",
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        );
        let mut data = read_deck(root, &relative)?;
        let mut rows = rows_of(&mut data);
        let mut updated = None;
        let mut before = Value::Null;
        for row in &mut rows {
            let card = careerbrew_setup::value::from_canon(row);
            if text(field(&card, "id")) != card_id {
                continue;
            }
            before = card;
            let Canon::Map(pairs) = row else { continue };
            let fixed = Canon::Str(answer.trim().into());
            match key(pairs, "answer") {
                Some(slot) => *slot = fixed,
                None => pairs.push((Canon::Str("answer".into()), fixed)),
            }
            updated = Some(careerbrew_setup::value::from_canon(row));
        }
        let Some(mut card) = updated else {
            continue;
        };
        put_rows(&mut data, rows);
        // Both files are checked before the first write.
        crate::check_entries(root, overrides_path())?;
        let ledger = read_json(root, "tutor/card-refresh.json", Value::Null)?;
        let decision = &ledger["cards"][card_id];
        let mut overrides = read_json(root, overrides_path(), json!({}))?
            .as_object()
            .cloned()
            .unwrap_or_default();
        let previous = deck_text(before.get("answer")).trim().to_owned();
        let mut correction = json!({
            "question": text(field(&card, "question")).trim(),
            "previous": previous,
            "answer": answer.trim(),
        });
        // Import compares the source, while refresh sees the intermediate rewrite.
        let original_question = decision
            .get("original_question")
            .unwrap_or(&decision["question"]);
        let old = overrides.get(card_id).unwrap_or(&Value::Null);
        if decision["action"] == "rewrite"
            && decision["original_answer"].is_string()
            && (holds_rewrite(decision, &before, old)
                || (*original_question == before["question"]
                    && decision["original_answer"] == previous))
        {
            correction["question"] = decision["question"].clone();
            correction["original_question"] = original_question.clone();
            correction["original_answer"] = decision["original_answer"].clone();
        }
        overrides.insert(card_id.to_owned(), correction);
        write_stored_deck(root, &relative, data)?;
        write_json(root, overrides_path(), &Value::Object(overrides))?;
        let deck = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        card["deck"] = json!(deck);
        return Ok(card);
    }
    Err(TutorError::new(
        "KeyError",
        format!("unknown card {card_id}"),
    ))
}

pub fn add(
    root: &Path,
    question: &str,
    answer: &str,
    tags: &[String],
    deck: &str,
) -> Result<Value> {
    if question.trim().is_empty() {
        return Err(TutorError::value("a card needs a question"));
    }
    if answer.trim().is_empty() {
        return Err(TutorError::value("a card needs an answer"));
    }
    let relative = deck_path(deck);
    let mut data = read_deck(root, &relative)?;
    let id = format!("{}-{}", slug(deck), &digest(question)[..10]);
    let topic = casefold(tags.first().map(String::as_str).unwrap_or("general"));
    let card = json!({
        "id": id,
        "question": question.trim(),
        "answer": answer.trim(),
        "topic": topic,
        "tags": tags,
    });
    let row = stored_card(&card);
    let mut rows = rows_of(&mut data);
    rows.retain(|old| text(field(&careerbrew_setup::value::from_canon(old), "id")) != id);
    rows.push(row);
    put_rows(&mut data, rows);
    write_stored_deck(root, &relative, data)?;
    emit(root, "cards.add", vec![("status", Canon::Str("ok".into()))])?;
    let mut card = card;
    card["deck"] = json!(slug(deck));
    Ok(card)
}

pub fn all_cards(root: &Path, public_dir: &Path) -> Result<BTreeMap<String, Value>> {
    Ok(load_cards(root, public_dir, |_| {})?.cards)
}

/// Python dict iteration keeps the first position and the last value of each id.
/// The review queue still uses sorted ids from `all_cards`.
pub fn ordered_cards(root: &Path, public_dir: &Path) -> Result<Vec<Value>> {
    let mut order = Vec::new();
    let mut cards = load_cards(root, public_dir, |id| order.push(id.to_owned()))?.cards;
    Ok(order
        .into_iter()
        .filter_map(|id| cards.remove(&id))
        .collect())
}

struct Decks {
    cards: BTreeMap<String, Value>,
    public: Vec<Value>,
}

fn read_decks(
    study: bool,
    root: &Path,
    mut first: impl FnMut(&str),
    on_error: impl Fn(&Path, TutorError) -> TutorError,
) -> Result<BTreeMap<String, Value>> {
    let folder = root.join("tutor/decks");
    let mut files = std::fs::read_dir(&folder)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "yaml")
        })
        .collect::<Vec<_>>();
    files.sort();
    let mut out = BTreeMap::new();
    for path in files {
        let data =
            crate::read_yaml_abs(&path, json!({})).map_err(|error| on_error(&path, error))?;
        if study && (!data.is_object() || data.get("cards").is_some_and(|v| !v.is_array())) {
            return Err(on_error(&path, damaged("tutor deck")));
        }
        for mut card in field(&data, "cards")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
        {
            if study && !card.is_object() {
                return Err(on_error(&path, damaged("tutor deck")));
            }
            let id = text(field(&card, "id"));
            card["deck"] = json!(path.file_stem().unwrap_or_default().to_string_lossy());
            if !out.contains_key(&id) {
                first(&id);
            }
            out.insert(id, card);
        }
    }
    Ok(out)
}

pub(crate) fn publication_cards(root: &Path) -> Result<Vec<Value>> {
    let decks = read_decks(
        false,
        root,
        |_| {},
        |path, _| {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let message =
                format!("Cannot read tutor/decks/{name}. Check the deck before publishing.");
            let Ok(terms) = careerbrew_setup::redaction::terms_for_print(root) else {
                return TutorError::new(
                    "PublishError",
                    "Cannot read a tutor deck. Check the decks before publishing.",
                );
            };
            let safe = careerbrew_policy::outputs::redact(&message, &terms);
            TutorError::new(
                "PublishError",
                careerbrew_policy::outputs::cut(&safe, 400, &terms),
            )
        },
    )?;
    Ok(decks
        .into_values()
        .filter(|card| card["deck"] != "public")
        .collect())
}

fn load_cards(root: &Path, public_dir: &Path, first: impl FnMut(&str)) -> Result<Decks> {
    load_decks(root, public_dir, first, false)
}

pub(crate) fn study_cards(root: &Path, public_dir: &Path) -> Result<BTreeMap<String, Value>> {
    Ok(load_decks(root, public_dir, |_| {}, true)?.cards)
}

fn load_decks(
    root: &Path,
    public_dir: &Path,
    mut first: impl FnMut(&str),
    study: bool,
) -> Result<Decks> {
    let mut out = read_decks(study, root, &mut first, |path, error| {
        if !study {
            return error;
        }
        damaged(&format!(
            "tutor/decks/{}",
            path.file_name().unwrap_or_default().to_string_lossy()
        ))
    })?;
    let mine = out
        .values()
        .flat_map(|card| crate::public::lookup_keys(&text(field(card, "question"))))
        .collect::<BTreeSet<_>>();
    let public = crate::public::load_linked(root, public_dir)?;
    for card in &public {
        let mut matches = crate::public::links_for(card);
        matches.push(crate::public::comparison_key(&text(field(
            card, "question",
        ))));
        if matches.iter().all(|hash| !mine.contains(hash)) {
            let id = text(field(card, "id"));
            if !out.contains_key(&id) {
                first(&id);
            }
            out.insert(
                id,
                json!({
                    "id": text(field(card, "id")),
                    "question": text(field(card, "question")),
                    "answer": text(field(card, "answer")),
                    "topic": text(field(card, "topic")),
                    "tags": strings(field(card, "tags")),
                    "deck": "public",
                }),
            );
        }
    }
    Ok(Decks { cards: out, public })
}

pub fn with_explanation(root: &Path, public_dir: &Path, card: Value) -> Result<Value> {
    let explanation =
        crate::public::explanation_for(root, public_dir, &text(field(&card, "question")))?;
    Ok(attach_explanation(card, explanation.as_ref()))
}

fn attach_explanation(mut card: Value, explanation: Option<&Value>) -> Value {
    card["explanation"] = json!(explanation
        .map(|row| text(field(row, "explanation")))
        .unwrap_or_default());
    card["explanation_id"] = json!(explanation
        .map(|row| text(field(row, "id")))
        .unwrap_or_default());
    card
}

fn study_index<'a>(
    cards: &BTreeMap<String, Value>,
    public: &'a [Value],
    private: &'a [Value],
) -> crate::public::Explanations<'a, Value> {
    let mut sources = crate::public::SourceIds::default();
    if !private.is_empty() {
        for card in cards.values() {
            if card["deck"] != "public" {
                sources.include_private(&text(field(card, "question")));
            }
        }
    }
    let mut index = crate::public::Explanations::new(sources);
    for card in public {
        index.add_public(
            card,
            &text(field(card, "id")),
            &text(field(card, "question")),
            strings(field(card, "match")),
        );
    }
    for card in private {
        index.add_private(
            card,
            &text(field(card, "id")),
            &text(field(card, "question")),
            strings(field(card, "match")),
            card["source_key"].as_str(),
        );
    }
    index
}

pub(crate) fn study_explanation(
    root: &Path,
    public_dir: &Path,
    question: &str,
) -> Result<Option<Value>> {
    let Decks { cards, public } = load_cards(root, public_dir, |_| {})?;
    let private = crate::public::private_cards(root)?;
    Ok(study_index(&cards, &public, &private).of(question).cloned())
}

pub fn states(root: &Path) -> Result<BTreeMap<String, CardState>> {
    states_at(root, state_path())
}

fn damaged(path: &str) -> TutorError {
    TutorError::value(format!("Check {path} before continuing."))
}

fn states_at(root: &Path, path: &str) -> Result<BTreeMap<String, CardState>> {
    let raw = read_json(root, path, json!({}))?;
    let mut out = BTreeMap::new();
    for (id, value) in raw.as_object().into_iter().flatten() {
        out.insert(id.clone(), CardState::from_json(value)?);
    }
    Ok(out)
}

pub(crate) fn study_states(root: &Path) -> Result<BTreeMap<String, CardState>> {
    let path = state_path();
    let raw = read_json(root, path, json!({})).map_err(|_| damaged(path))?;
    let mut out = BTreeMap::new();
    for (id, value) in raw.as_object().ok_or_else(|| damaged(path))? {
        out.insert(
            id.clone(),
            CardState::from_json(value).map_err(|_| damaged(path))?,
        );
    }
    Ok(out)
}

pub fn scheduled(root: &Path) -> Result<BTreeSet<String>> {
    Ok(states(root)?.into_keys().collect())
}

pub(crate) fn suspended(root: &Path) -> Result<BTreeSet<String>> {
    suspended_at(root, meta_path())
}

fn suspended_at(root: &Path, path: &str) -> Result<BTreeSet<String>> {
    let meta = read_json(root, path, json!({}))?;
    Ok(strings(field(&meta, "suspended")).into_iter().collect())
}

pub(crate) fn study_suspended(root: &Path) -> Result<BTreeSet<String>> {
    let path = meta_path();
    let meta = read_json(root, path, json!({})).map_err(|_| damaged(path))?;
    if !meta.is_object() || meta.get("suspended").is_some_and(|v| !v.is_array()) {
        return Err(damaged(path));
    }
    Ok(strings(field(&meta, "suspended")).into_iter().collect())
}

/// One deck per process. Recheck decrypted bytes before every use, including
/// under the review lock. A different path or edited prefix replaces the deck.
#[derive(Default)]
struct ReviewHistory {
    path: PathBuf,
    source: String,
    rows: Arc<Vec<Canon>>,
    invalid_row: bool,
    lapses: BTreeMap<String, u64>,
}

impl ReviewHistory {
    fn refresh(&mut self, path: &Path, source: String) -> Result<usize> {
        if self.path == path && self.source == source {
            return Ok(0);
        }
        let append =
            self.path == path && self.source.ends_with('\n') && source.starts_with(&self.source);
        let start = if append { self.source.len() } else { 0 };
        let rows = careerbrew_vault::store::jsonl_rows(&source[start..])?;
        if !append {
            *self = Self {
                path: path.to_owned(),
                ..Self::default()
            };
        }
        for row in &rows {
            self.invalid_row |= !matches!(row, Canon::Map(_));
            let row = careerbrew_setup::value::from_canon(row);
            if field(&row, "lapse") == Some(&Value::Bool(true)) {
                *self.lapses.entry(text(field(&row, "card"))).or_default() += 1;
            }
        }
        let parsed = rows.len();
        Arc::make_mut(&mut self.rows).extend(rows);
        self.source = source;
        Ok(parsed)
    }
}

static HISTORY: OnceLock<Mutex<ReviewHistory>> = OnceLock::new();

fn with_history<T>(
    store: &careerbrew_vault::store::Store<'_>,
    path: &Path,
    create_key: bool,
    get: impl FnOnce(&ReviewHistory) -> T,
) -> Result<T> {
    let mut history = HISTORY
        .get_or_init(Default::default)
        .lock()
        .expect("review history");
    // Capture the bytes in cache order so an older reader cannot undo an append.
    let source = store
        .read_text(path, Some(""), create_key)?
        .unwrap_or_default();
    history.refresh(path, source)?;
    Ok(get(&history))
}

/// Snapshot shared by the Cards and Study views. Never create a key on a view read.
pub fn review_rows(
    store: &careerbrew_vault::store::Store<'_>,
    path: &Path,
) -> Result<Arc<Vec<Canon>>> {
    with_history(store, path, false, |h| Arc::clone(&h.rows))
}

pub fn reviews(root: &Path) -> Result<Vec<Value>> {
    read_jsonl(root, reviews_path())
}

/// Python `int(text)` for a str: surrounding whitespace, one sign, and
/// ASCII digits with single `_` between them.
fn python_int_text(text: &str) -> Option<i64> {
    let trimmed = text.trim_matches(|c: char| c.is_whitespace() || ('\x1c'..='\x1f').contains(&c));
    let (negative, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let valid = !digits.is_empty()
        && !digits.starts_with('_')
        && !digits.ends_with('_')
        && !digits.contains("__")
        && digits.chars().all(|c| c.is_ascii_digit() || c == '_');
    if !valid {
        return None;
    }
    let number = digits.replace('_', "").parse::<i64>().ok()?;
    Some(if negative { -number } else { number })
}

/// `max(0, int(settings.get("cards_new_per_day", 20)))`, and 20 when
/// `int()` raises `TypeError` or `ValueError`. Like Python, a float is
/// truncated, a bool counts as 0 or 1, and a string may carry spaces.
fn new_per_day(root: &Path) -> Result<i64> {
    let settings = read_yaml(root, "settings.yaml", json!({}))?;
    let parsed = match field(&settings, "cards_new_per_day") {
        None => Some(DEFAULT_NEW_PER_DAY),
        Some(Value::Bool(flag)) => Some(i64::from(*flag)),
        Some(Value::Number(number)) => match number.as_i64() {
            Some(whole) => Some(whole),
            None => match number.as_f64() {
                Some(float) if float.is_infinite() => {
                    return Err(TutorError::new(
                        "OverflowError",
                        "cannot convert float infinity to integer",
                    ))
                }
                Some(float) if float.is_finite() => Some(float.trunc() as i64),
                _ => None,
            },
        },
        Some(Value::String(text)) => python_int_text(text),
        Some(_) => None,
    };
    Ok(parsed.unwrap_or(DEFAULT_NEW_PER_DAY).max(0))
}

fn interleave(rows: &[Value]) -> Vec<Value> {
    let mut by_topic = BTreeMap::<String, Vec<Value>>::new();
    for row in rows {
        by_topic
            .entry(text(field(row, "topic")))
            .or_default()
            .push(row.clone());
    }
    let mut indices = BTreeMap::<String, usize>::new();
    let mut out = Vec::new();
    loop {
        let mut added = false;
        for (topic, values) in &by_topic {
            let index = indices.entry(topic.clone()).or_default();
            if let Some(value) = values.get(*index) {
                out.push(value.clone());
                *index += 1;
                added = true;
            }
        }
        if !added {
            return out;
        }
    }
}

fn day(_root: &Path, at: DateTime<FixedOffset>) -> NaiveDate {
    at.with_timezone(&astimezone_zone()).date_naive()
}

fn review_day(root: &Path, value: &Value) -> Option<NaiveDate> {
    field(value, "at")
        .and_then(Value::as_str)
        .and_then(careerbrew_vault::clock::aware_at)
        .map(|at| day(root, at))
}

/// Split before interleaving or applying the daily cap. Due cards never enter this queue.
pub fn order_new<T>(
    fresh: Vec<T>,
    topics: &[String],
    topic: impl Fn(&T) -> String,
    tags: impl Fn(&T) -> Vec<String>,
    interleave: impl Fn(Vec<T>) -> Vec<T>,
) -> Vec<T> {
    if topics.is_empty() {
        return interleave(fresh);
    }
    let wanted = topics
        .iter()
        .map(|topic| casefold(topic))
        .collect::<BTreeSet<_>>();
    let (focused, rest) = fresh.into_iter().partition(|card| {
        wanted.contains(&casefold(&topic(card)))
            || tags(card).iter().any(|tag| wanted.contains(&casefold(tag)))
    });
    let mut ordered = interleave(focused);
    ordered.extend(interleave(rest));
    ordered
}

pub fn queue(
    root: &Path,
    public_dir: &Path,
    at: DateTime<FixedOffset>,
    cap: Option<i64>,
    limit: usize,
    topics: &[String],
) -> Result<Vec<Value>> {
    queue_tagged(root, public_dir, at, cap, limit, topics, None)
}

/// `queue(tags=...)`: the same queue over the cards with one of `tags` only.
pub fn queue_tagged(
    root: &Path,
    public_dir: &Path,
    at: DateTime<FixedOffset>,
    cap: Option<i64>,
    limit: usize,
    topics: &[String],
    tags: Option<&BTreeSet<String>>,
) -> Result<Vec<Value>> {
    let cap = match cap {
        Some(cap) => cap,
        None => new_per_day(root)?,
    };
    let Decks { cards, public } = load_cards(root, public_dir, |_| {})?;
    let eligible = cards.iter().filter(|(_, card)| {
        tags.is_none_or(|tags| {
            strings(field(card, "tags"))
                .iter()
                .any(|t| tags.contains(t))
        })
    });
    let states = states(root)?;
    let suspended = suspended(root)?;
    let mut due = eligible
        .clone()
        .filter(|(id, _)| {
            !suspended.contains(*id) && states.get(*id).is_some_and(|state| state.due <= at)
        })
        .map(|(id, card)| {
            let mut card = card.clone();
            card["mode"] = json!("review");
            (states[id].due, id.clone(), card)
        })
        .collect::<Vec<_>>();
    due.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)));
    let due_rows = interleave(&due.into_iter().map(|(_, _, card)| card).collect::<Vec<_>>());
    let today = day(root, at);
    let introduced = reviews(root)?
        .iter()
        .filter(|row| {
            field(row, "first") == Some(&Value::Bool(true)) && review_day(root, row) == Some(today)
        })
        .map(|row| text(field(row, "card")))
        .collect::<BTreeSet<_>>();
    let slots = (cap - introduced.len() as i64).max(0) as usize;
    let fresh = eligible
        .filter(|(id, _)| !states.contains_key(*id) && !suspended.contains(*id))
        .map(|(_, card)| {
            let mut card = card.clone();
            card["mode"] = json!("new");
            card
        })
        .collect::<Vec<_>>();
    let new_rows = order_new(
        fresh,
        topics,
        |card| text(field(card, "topic")),
        |card| strings(field(card, "tags")),
        |group| interleave(&group),
    )
    .into_iter()
    .take(slots);
    let mut rows = due_rows.into_iter().chain(new_rows).take(limit).peekable();
    if rows.peek().is_none() {
        return Ok(Vec::new());
    }
    let private = crate::public::private_cards(root)?;
    let index = study_index(&cards, &public, &private);
    Ok(rows
        .map(|card| {
            let found = index.of(&text(field(&card, "question")));
            attach_explanation(card, found)
        })
        .collect())
}

/// `cards.next_new`: the first unseen card with one of `tags`, in the order of
/// `tags`, or None when today's share of new cards is used.
pub fn next_new(
    root: &Path,
    public_dir: &Path,
    tags: &[String],
    at: DateTime<FixedOffset>,
) -> Result<Option<Value>> {
    let today = day(root, at);
    let introduced = reviews(root)?
        .iter()
        .filter(|row| {
            field(row, "first") == Some(&Value::Bool(true)) && review_day(root, row) == Some(today)
        })
        .map(|row| text(field(row, "card")))
        .collect::<BTreeSet<_>>();
    if new_per_day(root)? - (introduced.len() as i64) < 1 {
        return Ok(None);
    }
    let states = states(root)?;
    let suspended = suspended(root)?;
    let cards = all_cards(root, public_dir)?;
    for tag in tags {
        let found = cards.iter().find(|(id, card)| {
            !states.contains_key(*id)
                && !suspended.contains(*id)
                && strings(field(card, "tags")).contains(tag)
        });
        if let Some((_, card)) = found {
            let mut card = card.clone();
            card["mode"] = json!("new");
            return Ok(Some(with_explanation(root, public_dir, card)?));
        }
    }
    Ok(None)
}

/// `cards.unseen`: cards with `tag` that were never reviewed and are not suspended.
pub fn unseen(root: &Path, public_dir: &Path, tag: &str) -> Result<usize> {
    let states = states(root)?;
    let suspended = suspended(root)?;
    Ok(all_cards(root, public_dir)?
        .iter()
        .filter(|(id, card)| {
            !states.contains_key(*id)
                && !suspended.contains(*id)
                && strings(field(card, "tags")).iter().any(|t| t == tag)
        })
        .count())
}

pub fn review(
    root: &Path,
    public_dir: &Path,
    id: &str,
    rating: &str,
    at: DateTime<FixedOffset>,
    seconds: Option<i64>,
) -> Result<Value> {
    fsrs::rating_of(rating)?;
    let cards = all_cards(root, public_dir)?;
    let card = cards
        .get(id)
        .ok_or_else(|| TutorError::new("KeyError", format!("unknown card {id}")))?;
    let files = deck();
    let topic = text(field(card, "topic"));
    review_in(root, &files, &topic, id, rating, at, seconds)
}

/// The three files of one deck's schedule, under the data root.
pub struct ReviewFiles<'a> {
    pub state: &'a str,
    pub reviews: &'a str,
    pub meta: &'a str,
}

/// `cards._review_locked` for the deck whose schedule is in `files`.
pub fn review_in(
    root: &Path,
    files: &ReviewFiles,
    topic: &str,
    id: &str,
    rating: &str,
    at: DateTime<FixedOffset>,
    seconds: Option<i64>,
) -> Result<Value> {
    fsrs::rating_of(rating)?;
    let _review = careerbrew_vault::lock::acquire_parent(&root.join(files.state))?;
    let (next, row, _) = prepare::<false>(root, files, topic, id, rating, at, seconds)?;
    if row["leech"] == true && root.join(files.meta).is_symlink() {
        return Err(TutorError::value("check the link at card-meta.json"));
    }
    publish(root, files, &next, &row, None)?;
    Ok(row)
}

pub(crate) fn deck() -> ReviewFiles<'static> {
    ReviewFiles {
        state: state_path(),
        reviews: reviews_path(),
        meta: meta_path(),
    }
}

/// Caller holds the deck directory lock through publication. Study records
/// this exact result before writing either file, including the fuzz draw.
pub(crate) fn prepare<const STUDY: bool>(
    root: &Path,
    files: &ReviewFiles,
    topic: &str,
    id: &str,
    rating: &str,
    at: DateTime<FixedOffset>,
    seconds: Option<i64>,
) -> Result<(CardState, Value, Value)> {
    let rating_number = fsrs::rating_of(rating)?;
    if suspended_at(root, files.meta)?.contains(id) {
        return Err(TutorError::value(format!(
            "card {id} is suspended as a leech; rewrite it, then `careerbrew cards unsuspend {id}`"
        )));
    }
    crate::check_entries(root, files.state)?;
    let states = states_at(root, files.state)?;
    let first = !states.contains_key(id);
    let lapse = rating == "again"
        && !first
        && states
            .get(id)
            .is_some_and(|state| state.phase == Phase::Review);
    let initial;
    let old = match states.get(id) {
        Some(state) => Some(state),
        None => {
            initial = CardState::generated(at);
            Some(&initial)
        }
    };
    let next = fsrs::fuzz(fsrs::next_state(old, rating_number, at)?, at)?;
    let lapses = with_history(
        &crate::context()?.store(),
        &root.join(files.reviews),
        true,
        |h| (!STUDY || !h.invalid_row).then(|| h.lapses.get(id).copied().unwrap_or_default()),
    )
    .map_err(|_| damaged(files.reviews))?
    .ok_or_else(|| damaged(files.reviews))?
        + u64::from(lapse);
    let meta = read_json(root, files.meta, json!({}))?;
    let base = field(&meta, "lapse_base")
        .and_then(|rows| rows.get(id))
        .and_then(Value::as_i64);
    // Python adds to a negative base too, so the threshold is signed.
    let threshold = base.map_or(LEECH_LAPSES as i64, |base| {
        base.saturating_add(LEECH_LAPSES as i64 / 2)
    });
    let leech = lapse && lapses as i64 >= threshold;
    let row = json!({
        "card": id,
        "topic": topic,
        "rating": rating,
        "first": first,
        "at": stamp_at(at),
        "due": stamp_at(next.due),
        "seconds": seconds,
        "lapse": lapse,
        "lapses": lapses,
        "leech": leech,
    });
    Ok((
        next,
        row,
        states.get(id).map(CardState::to_json).unwrap_or_default(),
    ))
}

pub(crate) fn publish(
    root: &Path,
    files: &ReviewFiles,
    next: &CardState,
    row: &Value,
    previous: Option<&Value>,
) -> Result<()> {
    let id = text(field(row, "card"));
    let mut states = if previous.is_some() {
        study_states(root)?
    } else {
        states_at(root, files.state)?
    };
    let current = states.get(&id).map(CardState::to_json).unwrap_or_default();
    // An intervening ordinary review owns the schedule and suspension.
    if let Some(old) = previous {
        if current != *old && current != next.to_json() {
            return append_jsonl(root, files.reviews, std::slice::from_ref(row));
        }
        if row["leech"] == true {
            study_suspended(root)?;
        }
    }
    if current != next.to_json() {
        states.insert(id.clone(), next.clone());
        write_json(root, files.state, &fsrs::states_json(&states))?;
    }
    if row["leech"] == true {
        let mut meta = read_json(root, files.meta, json!({}))?;
        let mut ids = suspended_at(root, files.meta)?;
        if ids.insert(id) {
            meta["suspended"] = json!(ids);
            write_json(root, files.meta, &meta)?;
        }
    }
    append_jsonl(root, files.reviews, std::slice::from_ref(row))?;
    emit(
        root,
        "cards.review",
        vec![("status", Canon::Str(text(field(row, "rating"))))],
    )?;
    Ok(())
}

pub fn suspend(root: &Path, public_dir: &Path, id: &str) -> Result<()> {
    if !all_cards(root, public_dir)?.contains_key(id) {
        return Err(TutorError::new("KeyError", format!("unknown card {id}")));
    }
    let mut meta = read_json(root, meta_path(), json!({}))?;
    let ids = suspended(root)?
        .into_iter()
        .chain([id.to_owned()])
        .collect::<BTreeSet<_>>();
    meta["suspended"] = json!(ids.into_iter().collect::<Vec<_>>());
    write_json(root, meta_path(), &meta)
}

pub fn unsuspend(root: &Path, public_dir: &Path, id: &str) -> Result<()> {
    if !all_cards(root, public_dir)?.contains_key(id) {
        return Err(TutorError::new("KeyError", format!("unknown card {id}")));
    }
    let mut meta = read_json(root, meta_path(), json!({}))?;
    let remaining = suspended(root)?
        .into_iter()
        .filter(|known| known != id)
        .collect::<Vec<_>>();
    meta["suspended"] = json!(remaining);
    let lapses = reviews(root)?
        .iter()
        .filter(|row| {
            text(field(row, "card")) == id && field(row, "lapse") == Some(&Value::Bool(true))
        })
        .count() as u64;
    meta["lapse_base"][id] = json!(lapses);
    write_json(root, meta_path(), &meta)
}

fn retention(rows: &[Value]) -> Value {
    if rows.is_empty() {
        return Value::Null;
    }
    let kept = rows
        .iter()
        .filter(|row| text(field(row, "rating")) != "again")
        .count() as f64;
    json!(careerbrew_projects::python_round(
        kept / rows.len() as f64,
        3
    ))
}

fn end_of_day_in(at: DateTime<FixedOffset>, zone: chrono_tz::Tz) -> DateTime<FixedOffset> {
    let local = at.with_timezone(&zone).fixed_offset();
    local
        .date_naive()
        .and_hms_micro_opt(23, 59, 59, 999_999)
        .expect("valid local day end")
        .and_local_timezone(*local.offset())
        .single()
        .expect("a fixed offset has one local time")
}

fn end_of_day(at: DateTime<FixedOffset>) -> DateTime<FixedOffset> {
    end_of_day_in(at, astimezone_zone())
}

pub fn stats(root: &Path, public_dir: &Path, at: DateTime<FixedOffset>) -> Result<Value> {
    let cards = all_cards(root, public_dir)?;
    let states = states(root)?;
    let suspended = suspended(root)?;
    let reviews = reviews(root)?;
    // `isoformat()` keeps microseconds, so the bounds do too.
    let since = crate::stamp_state(at - Duration::days(30));
    let recent = reviews
        .iter()
        .filter(|row| {
            text(field(row, "at")) >= since && cards.contains_key(&text(field(row, "card")))
        })
        .cloned()
        .collect::<Vec<_>>();
    let week_since = crate::stamp_state(at - Duration::days(7));
    let week = recent
        .iter()
        .filter(|row| {
            text(field(row, "at")) >= week_since && field(row, "first") != Some(&Value::Bool(true))
        })
        .cloned()
        .collect::<Vec<_>>();
    let today = day(root, at);
    let end_of_day = end_of_day(at);
    let mut by_topic = BTreeMap::<String, Value>::new();
    for (id, card) in &cards {
        let topic = text(field(card, "topic"));
        let mut row = by_topic
            .remove(&topic)
            .unwrap_or_else(|| json!({"total": 0, "due": 0, "new": 0}));
        row["total"] = json!(
            field(&row, "total")
                .and_then(Value::as_u64)
                .unwrap_or_default()
                + 1
        );
        row["new"] = json!(
            field(&row, "new")
                .and_then(Value::as_u64)
                .unwrap_or_default()
                + u64::from(!states.contains_key(id))
        );
        row["due"] = json!(
            field(&row, "due")
                .and_then(Value::as_u64)
                .unwrap_or_default()
                + u64::from(
                    states
                        .get(id)
                        .is_some_and(|state| !suspended.contains(id) && state.due <= at)
                )
        );
        by_topic.insert(topic, row);
    }
    for (topic, row) in by_topic.iter_mut() {
        let rows = recent
            .iter()
            .filter(|review| text(field(review, "topic")) == *topic)
            .cloned()
            .collect::<Vec<_>>();
        row["retention"] = retention(&rows);
    }
    let days = reviews
        .iter()
        .filter_map(|row| review_day(root, row))
        .collect::<BTreeSet<_>>();
    let mut streak = 0;
    let mut current = if days.contains(&today) {
        today
    } else {
        today - Duration::days(1)
    };
    while days.contains(&current) {
        streak += 1;
        current -= Duration::days(1);
    }
    let new = cards.keys().filter(|id| !states.contains_key(*id)).count() as u64;
    let due_now = cards
        .keys()
        .filter(|id| {
            !suspended.contains(*id) && states.get(*id).is_some_and(|state| state.due <= at)
        })
        .count() as u64;
    let due_today = cards
        .keys()
        .filter(|id| {
            !suspended.contains(*id) && states.get(*id).is_some_and(|state| state.due <= end_of_day)
        })
        .count() as u64;
    let reviewed_today = reviews
        .iter()
        .filter(|row| review_day(root, row) == Some(today))
        .count() as u64;
    let suspended = suspended
        .into_iter()
        .filter(|id| cards.contains_key(id))
        .collect::<Vec<_>>();
    Ok(json!({
        "total": cards.len(),
        "new": new,
        "due_now": due_now,
        "due_today": due_today,
        "reviewed_today": reviewed_today,
        "retention_30d": retention(&recent),
        "retention_7d": retention(&week),
        "suspended": suspended,
        "streak_days": streak,
        "new_per_day": new_per_day(root)?,
        "by_topic": by_topic,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Timelike};

    #[test]
    fn a_slow_sealed_read_cannot_publish_over_a_newer_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("reviews.jsonl");
        std::fs::write(&path, careerbrew_vault::MAGIC).unwrap();
        let locked = std::cell::Cell::new(false);
        let keys = |_: bool| {
            // The vault has captured the bytes but has not opened them yet.
            let cache = HISTORY.get_or_init(Default::default);
            locked.set(matches!(
                cache.try_lock(),
                Err(std::sync::TryLockError::WouldBlock)
            ));
            Err(careerbrew_vault::atomic::StoreError::Vault)
        };
        let store = careerbrew_vault::store::Store::new(root.path(), true, &keys);
        assert!(review_rows(&store, &path).is_err());
        assert!(locked.get());
    }

    #[test]
    fn grade_and_both_refreshes_parse_each_review_once() {
        for n in [14_600, 29_200] {
            let line = "{\"card\":\"a\",\"at\":\"2026-01-01T00:00:00+00:00\",\"lapse\":true}\n";
            let mut history = ReviewHistory::default();
            let before = line.repeat(n);
            let path = Path::new("reviews.jsonl");
            let mut parsed = history.refresh(path, before.clone()).unwrap();
            parsed += history.refresh(path, before.clone()).unwrap();
            assert_eq!(history.lapses["a"], n as u64);
            let after = before + &line.replace("\"a\"", "\"b\"");
            parsed += history.refresh(path, after.clone()).unwrap();
            parsed += history.refresh(path, after.clone()).unwrap();
            assert_eq!(parsed, n + 1);
            assert_eq!(history.lapses["b"], 1);
            assert_eq!(history.rows.len(), n + 1);
            assert!(history.refresh(path, after + "{").is_err());
            assert_eq!(
                history
                    .refresh(path, line.replace("\"a\"", "\"c\""))
                    .unwrap(),
                1
            );
            assert!(!history.lapses.contains_key("a"));
            assert_eq!(history.lapses["c"], 1);
        }
    }

    #[test]
    fn end_of_day_keeps_the_offset_at_the_review_instant() {
        let zone = chrono_tz::America::New_York;
        let at = zone
            .with_ymd_and_hms(2026, 11, 1, 1, 30, 0)
            .earliest()
            .unwrap()
            .fixed_offset();
        let end = end_of_day_in(at, zone);
        assert_eq!(end.offset(), at.offset());
        assert_eq!(end.time().num_seconds_from_midnight(), 86_399);
    }
}
