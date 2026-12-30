//! Public study cards, private explanations, and the generation queue.

use crate::{
    casefold, digest, field, now, read_json, read_yaml, read_yaml_abs, stamp_at, strings, text,
    truthy, write_json, write_text_abs, Result, TutorError,
};
use careerbrew_vault::canon::Canon;
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const SECTIONS: &[&str] = &[
    "## In plain words",
    "## How it works",
    "## Example",
    "## Common mistakes",
    "## In the interview",
];
pub const MIN_WORDS: usize = 150;
pub const MAX_WORDS: usize = 700;
pub const LAPSES_TO_REWRITE: u64 = 3;
const PERSONAL_TOPICS: &[&str] = &[
    "behavioural",
    "behavioral",
    "leadership",
    "tech lead",
    "business/product",
];

fn publish_error(message: impl Into<String>) -> TutorError {
    TutorError::new("PublishError", message)
}

pub fn normalize(question: &str) -> String {
    static SEPARATOR: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"[^a-z0-9]+").expect("public normalize regex"));
    SEPARATOR
        .replace_all(&casefold(question), " ")
        .trim()
        .to_owned()
}

/// Stored IDs and link hashes must keep the original spelling rules.
pub fn qhash(question: &str) -> String {
    digest(&normalize(question))[..12].to_owned()
}

/// Only compare signs when the words themselves have the same legacy hash.
fn signed_key(question: &str, mut hash: String) -> String {
    use std::fmt::Write;
    let folded = casefold(question);
    let mut chars = folded.chars().peekable();
    let mut words = 0;
    let mut in_word = false;
    while let Some(ch) = chars.next() {
        if ch.is_ascii_alphanumeric() {
            if !in_word {
                words += 1;
            }
            in_word = true;
        } else {
            if matches!(ch, '+' | '#' | '*')
                || (ch == '.' && chars.peek().is_some_and(char::is_ascii_alphanumeric))
            {
                write!(hash, ":{words}{ch}").expect("write to string");
            }
            in_word = false;
        }
    }
    hash
}

pub fn comparison_key(question: &str) -> String {
    signed_key(question, qhash(question))
}

/// A link to different wording is explicit. Only an equal legacy hash
/// can prove that the same words have conflicting signs.
pub fn link_key(question: &str, hash: String) -> String {
    if hash == qhash(question) {
        signed_key(question, hash)
    } else {
        format!("link:{hash}")
    }
}

fn alternate(key: &str) -> String {
    digest(&format!("card:{key}"))[..12].to_owned()
}

/// Look up the exact question and both possible saved source IDs.
pub fn lookup_keys(question: &str) -> [String; 3] {
    let hash = qhash(question);
    let key = signed_key(question, hash.clone());
    let other = alternate(&key);
    [key, format!("link:{other}"), format!("link:{hash}")]
}

/// Exact wording, then a link specific to these signs, then a legacy link.
/// File order can break ties only within a single key.
pub fn best_match<T>(keys: &[String; 3], mut lookup: impl FnMut(&str) -> Option<T>) -> Option<T> {
    keys.iter().find_map(|key| lookup(key))
}

/// One queue or publication batch owns this index. Keep existing assignments.
/// Otherwise the smallest signed key keeps the legacy ID, independent of order.
#[derive(Clone, Default)]
pub struct SourceIds {
    owners: BTreeMap<String, (u8, String)>,
    assigned: BTreeMap<String, String>,
    deck_keys: BTreeMap<String, BTreeSet<String>>,
    private_ids: BTreeSet<String>,
}

impl SourceIds {
    fn register(&mut self, question: &str, saved: Option<&str>) {
        let hash = qhash(question);
        let key = signed_key(question, hash.clone());
        self.register_key(&hash, key, saved);
    }

    fn register_key(&mut self, hash: &str, key: String, saved: Option<&str>) {
        let extra = alternate(&key);
        if saved == Some(extra.as_str()) {
            self.assigned.insert(key, extra);
            return;
        }
        let candidate = (u8::from(saved != Some(hash)), key);
        let slot = self
            .owners
            .entry(hash.to_owned())
            .or_insert_with(|| candidate.clone());

        if candidate < *slot {
            *slot = candidate;
        }
    }

    pub fn include(&mut self, question: &str) {
        self.register(question, None);
    }

    /// Only questions in the learner's decks can own a private explanation.
    pub fn include_private(&mut self, question: &str) {
        let hash = qhash(question);
        let key = signed_key(question, hash.clone());
        self.deck_keys
            .entry(hash.clone())
            .or_default()
            .insert(key.clone());
        self.register_key(&hash, key, None);
    }

    pub fn saved(&mut self, id: &str, question: &str) {
        if let Some(source) = id.strip_prefix("me-") {
            self.private_ids.insert(source.to_owned());
        }
        self.register(
            question,
            id.strip_prefix("kb-").or_else(|| id.strip_prefix("me-")),
        );
    }

    /// A legacy skip cannot identify which spelling was private. Cover
    /// every spelling even if the deck now assigns it a different ID.
    pub fn queue_source(&self, question: &str, skipped: impl Fn(&str) -> bool) -> (String, bool) {
        let specific = alternate(&comparison_key(question));
        if skipped(&specific) {
            return (specific, true);
        }
        let hash = qhash(question);
        let personal = skipped(&hash);
        // Leave the shared note in place. Each new note gets its own ID.
        if personal && self.reserved(&hash) {
            return (specific, true);
        }
        (self.id(question), personal)
    }

    fn ambiguous(&self, hash: &str) -> bool {
        self.deck_keys.get(hash).is_some_and(|keys| keys.len() > 1)
    }

    fn reserved(&self, hash: &str) -> bool {
        self.private_ids.contains(hash) && self.ambiguous(hash)
    }

    /// The signed key identifies the original question even after a rewrite.
    pub fn private_links(
        &mut self,
        question: &str,
        links: Vec<String>,
        source_key: Option<&str>,
    ) -> Vec<String> {
        let Some(key) = source_key else {
            return links
                .into_iter()
                .map(|hash| link_key(question, hash))
                .collect();
        };
        let hash = key.split(':').next().unwrap_or_default();
        self.register_key(hash, key.to_owned(), links.first().map(String::as_str));
        vec![key.to_owned()]
    }

    /// An ambiguous legacy link can show notes but cannot prove completion.
    pub fn private_keys<'a>(&self, question: &str, keys: &'a [String; 3]) -> &'a [String] {
        let hash = qhash(question);
        // Public cards and the new wording of a note are not private sources.
        let unique = match self.deck_keys.get(&hash) {
            Some(candidates) => candidates.len() == 1 && candidates.contains(&keys[0]),
            None => self.id(question) == hash,
        };
        if unique {
            keys
        } else {
            &keys[..2]
        }
    }

    pub fn id(&self, question: &str) -> String {
        let hash = qhash(question);
        let key = signed_key(question, hash.clone());
        if let Some(saved) = self.assigned.get(&key) {
            return saved.clone();
        }
        if self
            .owners
            .get(&hash)
            .is_some_and(|(_, owner)| owner != &key)
        {
            alternate(&key)
        } else {
            hash
        }
    }
}

/// One study request owns the index. Search all private links before
/// public links. Within a key keep the first private and last public link.
pub struct Explanations<'a, T> {
    sources: SourceIds,
    private: BTreeMap<String, &'a T>,
    public: BTreeMap<String, &'a T>,
    questions: BTreeMap<String, &'a T>,
}

impl<'a, T> Explanations<'a, T> {
    pub fn new(sources: SourceIds) -> Self {
        Self {
            sources,
            private: BTreeMap::new(),
            public: BTreeMap::new(),
            questions: BTreeMap::new(),
        }
    }

    pub fn add_public(&mut self, card: &'a T, id: &str, question: &str, links: Vec<String>) {
        self.sources.saved(id, question);
        self.questions
            .entry(comparison_key(question))
            .or_insert(card);
        for hash in links {
            self.public.insert(link_key(question, hash), card);
        }
    }

    pub fn add_private(
        &mut self,
        card: &'a T,
        id: &str,
        question: &str,
        links: Vec<String>,
        source_key: Option<&str>,
    ) {
        self.sources.saved(id, question);
        for key in self.sources.private_links(question, links, source_key) {
            self.private.entry(key).or_insert(card);
        }
    }

    pub fn of(&self, question: &str) -> Option<&'a T> {
        let keys = lookup_keys(question);
        let visible = if self.sources.ambiguous(&qhash(question)) {
            &keys[..]
        } else {
            self.sources.private_keys(question, &keys)
        };
        visible
            .iter()
            .find_map(|key| self.private.get(key))
            .or_else(|| best_match(&keys, |key| self.public.get(key)))
            .or_else(|| self.questions.get(&keys[0]))
            .copied()
    }
}

pub fn comparison_keys(question: &str, links: Vec<String>) -> Vec<String> {
    let mut keys = vec![comparison_key(question)];
    keys.extend(links.into_iter().map(|hash| link_key(question, hash)));
    keys
}

pub(crate) fn links_for(card: &Value) -> Vec<String> {
    let question = text(field(card, "question"));
    strings(field(card, "match"))
        .into_iter()
        .map(|hash| link_key(&question, hash))
        .collect()
}

pub(crate) fn topic_file(public_dir: &Path, topic: &str) -> PathBuf {
    let slug = Regex::new(r"[^a-z0-9]+")
        .expect("public topic regex")
        .replace_all(&casefold(topic), "-")
        .trim_matches('-')
        .to_owned();
    public_dir.join(format!(
        "{}.yaml",
        if slug.is_empty() {
            "general".into()
        } else {
            slug
        }
    ))
}

pub fn prompt_version(repo_root: &Path) -> Result<String> {
    Ok(digest(&std::fs::read_to_string(
        repo_root.join("prompts/card-explainer.md"),
    )?)[..8]
        .to_owned())
}

pub fn load(public_dir: &Path) -> Result<Vec<Value>> {
    let mut files = std::fs::read_dir(public_dir)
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
    let mut out = Vec::new();
    for path in files {
        let data = read_yaml_abs(&path, json!({}))?;
        out.extend(
            field(&data, "cards")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default(),
        );
    }
    Ok(out)
}

pub fn private_cards(root: &Path) -> Result<Vec<Value>> {
    let data = read_yaml(root, "tutor/private-explanations.yaml", json!({}))?;
    Ok(field(&data, "cards")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default())
}

/// The public cards with the private links of this user.
pub fn load_linked(root: &Path, public_dir: &Path) -> Result<Vec<Value>> {
    let mut cards = load(public_dir)?;
    crate::links::overlay(&mut cards, &crate::links::read(root, public_dir)?);
    Ok(cards)
}

fn by_match(root: &Path, public_dir: &Path) -> Result<BTreeMap<String, Value>> {
    let mut out = BTreeMap::new();
    for card in load_linked(root, public_dir)? {
        for hash in links_for(&card) {
            out.insert(hash, card.clone());
        }
    }
    Ok(out)
}

pub fn explanation_for(root: &Path, public_dir: &Path, question: &str) -> Result<Option<Value>> {
    crate::cards::study_explanation(root, public_dir, question)
}

pub fn lint(card: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    for key in ["id", "question", "answer", "explanation", "topic"] {
        if text(field(card, key)).trim().is_empty() {
            problems.push(format!("missing {key}"));
        }
    }
    if !problems.is_empty() {
        return problems;
    }
    let question = text(field(card, "question"));
    let answer = text(field(card, "answer"));
    let explanation = text(field(card, "explanation"));
    if question.chars().count() > 220 {
        problems.push("question longer than 220 characters".into());
    }
    if !(20..=600).contains(&answer.chars().count()) {
        problems.push("answer must be 20-600 characters".into());
    }
    let words = explanation.split_whitespace().count();
    if !(MIN_WORDS..=MAX_WORDS).contains(&words) {
        problems.push(format!(
            "explanation has {words} words (bar: {MIN_WORDS}-{MAX_WORDS})"
        ));
    }
    let positions = SECTIONS
        .iter()
        .map(|section| {
            explanation
                .find(section)
                .map(|index| index as i64)
                .unwrap_or(-1)
        })
        .collect::<Vec<_>>();
    if positions.iter().any(|position| *position < 0) {
        let missing = SECTIONS
            .iter()
            .zip(&positions)
            .filter(|(_, position)| **position < 0)
            .map(|(section, _)| section[3..].to_owned())
            .collect::<Vec<_>>()
            .join(", ");
        problems.push(format!("explanation lacks a section: {missing}"));
    } else if !positions.windows(2).all(|pair| pair[0] <= pair[1]) {
        problems.push("explanation sections are out of order".into());
    }
    if !explanation.matches("```").count().is_multiple_of(2) {
        problems.push("unclosed code fence".into());
    }
    let link = Regex::new(r"http://").expect("http regex");
    let xml = Regex::new(r#"xmlns(?::\w{1,3})?=\"$"#).expect("xml namespace regex");
    let host = Regex::new(
        r"^(?:localhost|127\.0\.0\.1|0\.0\.0\.0|\[::1\]|[\w.-]*example\.(?:com|org|net))\b",
    )
    .expect("local HTTP host regex");
    for found in link.find_iter(&explanation) {
        let prefix = &explanation[..found.start()];
        let suffix = &explanation[found.end()..];
        if !xml.is_match(prefix) && !host.is_match(suffix) {
            problems.push("plain http link (use https; http is fine only for localhost or example.com in code)".into());
            break;
        }
    }
    problems
}

/// `public._personal_terms`: `privacy.sensitive_terms()`, then the name and
/// employer.
fn personal_terms(root: &Path) -> Result<Vec<String>> {
    let mut terms = careerbrew_setup::redaction::terms_or_reason(root).map_err(publish_error)?;
    let profile = read_yaml(root, "profile.yaml", json!({}))?;
    for key in ["name", "employer"] {
        let value = text(field(&profile, key)).trim().to_owned();
        if value.chars().count() >= 3 && !matches!(value.as_str(), "Your Name" | "Your Employer") {
            terms.push(value);
        }
    }
    Ok(terms)
}

/// Every text of a card that goes into the public deck, source addresses too.
fn shown_text(card: &Value) -> String {
    ["question", "answer", "explanation", "tags", "sources"]
        .iter()
        .map(|key| match field(card, key) {
            Some(Value::Array(_) | Value::Object(_)) => {
                serde_json::to_string(&card[key]).unwrap_or_default()
            }
            _ => text(field(card, key)),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn personal_hits(root: &Path, card: &Value) -> Result<Vec<String>> {
    let terms = personal_terms(root)?;
    Ok(careerbrew_policy::find_leaks(&shown_text(card), &terms))
}

pub fn flags(root: &Path) -> Result<Value> {
    read_json(root, "tutor/explanation-flags.json", json!({}))
}

/// One writer at a time for the private explanations, the reports on them,
/// the skips and the public deck: each is read, changed and saved whole (#3298).
pub fn writers_lock(root: &Path) -> std::io::Result<careerbrew_vault::lock::Held> {
    careerbrew_vault::lock::hold_exact(&root.join("tutor/.explanations.lock"))
}

pub fn flag(root: &Path, public_dir: &Path, card_id: &str, note: &str) -> Result<Value> {
    let known = load(public_dir)?
        .into_iter()
        .chain(private_cards(root)?)
        .map(|card| text(field(&card, "id")))
        .collect::<BTreeSet<_>>();
    if !known.contains(card_id) {
        return Err(TutorError::new(
            "KeyError",
            format!("unknown explanation {card_id}"),
        ));
    }
    let cleaned = note.split_whitespace().collect::<Vec<_>>().join(" ");
    let terms =
        careerbrew_setup::redaction::terms_for_print(root).map_err(crate::TutorError::value)?;
    let cleaned = careerbrew_policy::outputs::cut(&cleaned, 500, &terms);
    let entry = json!({"note": if cleaned.is_empty() { "unclear or wrong".into() } else { cleaned }, "at": stamp_at(now())});
    let _lock = writers_lock(root)?;
    let mut all = flags(root)?;
    all[card_id] = entry.clone();
    write_json(root, "tutor/explanation-flags.json", &all)?;
    Ok(entry)
}

pub fn skipped(root: &Path) -> Result<Value> {
    read_json(root, "tutor/public-skipped.json", json!({}))
}

fn lapses(root: &Path) -> Result<BTreeMap<String, u64>> {
    let mut out = BTreeMap::new();
    for review in crate::cards::reviews(root)? {
        if text(field(&review, "rating")) == "again" {
            let id = text(field(&review, "card"));
            *out.entry(id).or_default() += 1;
        }
    }
    Ok(out)
}

pub fn explain_queue(
    root: &Path,
    public_dir: &Path,
    repo_root: &Path,
    limit: Option<usize>,
) -> Result<Vec<Value>> {
    let public = load_linked(root, public_dir)?;
    let terms =
        careerbrew_setup::redaction::terms_for_print(root).map_err(crate::TutorError::value)?;
    let mut covered = by_match(root, public_dir)?;
    for card in &public {
        covered.insert(comparison_key(&text(field(card, "question"))), card.clone());
    }
    let skip = skipped(root)?;
    let version = prompt_version(repo_root)?;
    let lapses = lapses(root)?;
    let private = private_cards(root)?;
    let cards = crate::cards::ordered_cards(root, public_dir)?;
    let mut sources = SourceIds::default();
    for card in &cards {
        if card["deck"] != "public" {
            sources.include_private(&text(field(card, "question")));
        }
    }
    for card in public.iter().chain(&private) {
        sources.saved(&text(field(card, "id")), &text(field(card, "question")));
    }
    let private_done = private
        .iter()
        .flat_map(|card| {
            sources.private_links(
                &text(field(card, "question")),
                strings(field(card, "match")),
                card["source_key"].as_str(),
            )
        })
        .collect::<BTreeSet<_>>();
    let mut items = Vec::new();
    let mut seen = BTreeSet::new();
    // Python walks `all_cards()` in deck-file order, so the first card of a
    // shared question wins the dedupe below.
    for card in &cards {
        if text(field(card, "deck")) == "public" {
            continue;
        }
        let question = text(field(card, "question"));
        let (hash, personal_skip) = sources.queue_source(&question, |id| skip.get(id).is_some());
        let keys = lookup_keys(&question);
        if !seen.insert(keys[0].clone()) {
            continue;
        }
        if personal_skip {
            if !sources
                .private_keys(&question, &keys)
                .iter()
                .any(|key| private_done.contains(key))
            {
                items.push(json!({
                    "source_id": hash,
                    "question": question,
                    "topic": field(card, "topic").cloned().unwrap_or_else(|| json!("general")),
                    "hint": "",
                    "reason": "personal: explain privately",
                    "private": true,
                }));
            }
            continue;
        }
        match best_match(&keys, |key| covered.get(key)) {
            None => {
                let personal =
                    PERSONAL_TOPICS.contains(&casefold(&text(field(card, "topic"))).as_str());
                let hint = if personal {
                    String::new()
                } else {
                    text(field(card, "answer"))
                };
                items.push(json!({
                    "source_id": hash,
                    "question": question,
                    "topic": field(card, "topic").cloned().unwrap_or_else(|| json!("general")),
                    "hint": careerbrew_policy::outputs::cut(&hint,1500,&terms),
                    "reason": "new",
                }));
            }
            Some(pub_card)
                if lapses
                    .get(&text(field(card, "id")))
                    .copied()
                    .unwrap_or_default()
                    >= LAPSES_TO_REWRITE =>
            {
                items.push(json!({
                    "source_id": hash,
                    "question": text(field(pub_card, "question")),
                    "topic": text(field(pub_card, "topic")),
                    "hint": "",
                    "reason": "learners keep failing it: make it clearer",
                    "rewrite": text(field(pub_card, "id")),
                }));
            }
            _ => {}
        }
    }
    let flagged = flags(root)?;
    for card in public.iter().chain(&private) {
        let id = text(field(card, "id"));
        if flagged.get(&id).is_some()
            && !items.iter().any(|item| text(field(item, "rewrite")) == id)
        {
            let is_private = id.starts_with("me-");
            let matches = strings(field(card, "match"));
            let source_id = matches
                .first()
                .cloned()
                .unwrap_or_else(|| sources.id(&text(field(card, "question"))));
            let mut item = json!({
                "source_id": source_id,
                "question": text(field(card, "question")),
                "topic": text(field(card, "topic")),
                "hint": "",
                "reason": format!("a reader reported: {}", text(field(&flagged[&id], "note"))),
                "rewrite": id,
            });
            if is_private {
                item["private"] = json!(true);
            }
            items.push(item);
        }
    }
    for card in &public {
        let id = text(field(card, "id"));
        // A public card names it `explainer`, a private one `prompt`.
        let written = field(card, "explainer").or_else(|| field(card, "prompt"));
        let mut why = if text(written) == version {
            String::new()
        } else {
            "written with an older prompt".into()
        };
        if why.is_empty() {
            let problems = lint(card);
            if !problems.is_empty() {
                why = format!("fails lint: {}", problems.join("; "));
            }
        }
        if !why.is_empty() && !items.iter().any(|item| text(field(item, "rewrite")) == id) {
            let matches = strings(field(card, "match"));
            let source_id = matches
                .first()
                .cloned()
                .unwrap_or_else(|| sources.id(&text(field(card, "question"))));
            items.push(json!({
                "source_id": source_id,
                "question": text(field(card, "question")),
                "topic": text(field(card, "topic")),
                "hint": "",
                "reason": why,
                "rewrite": id,
            }));
        }
    }
    items.sort_by(|left, right| {
        let order = |item: &Value| {
            if text(field(item, "reason")) == "new" {
                2
            } else {
                0
            }
        };
        order(left)
            .cmp(&order(right))
            .then(text(field(left, "topic")).cmp(&text(field(right, "topic"))))
            .then(text(field(left, "question")).cmp(&text(field(right, "question"))))
    });
    Ok(items
        .into_iter()
        .take(limit.unwrap_or(usize::MAX))
        .collect())
}

fn find<'a>(cards: &'a [(String, Value)], id: &str) -> Option<&'a Value> {
    cards
        .iter()
        .find(|(known, _)| known == id)
        .map(|(_, card)| card)
}

/// A dict write: a known id keeps its place, a new one goes last.
fn upsert<T>(cards: &mut Vec<(String, T)>, id: String, card: T) {
    match cards.iter_mut().find(|(known, _)| *known == id) {
        Some(slot) => slot.1 = card,
        None => cards.push((id, card)),
    }
}

/// The saved explanations with these cards merged in, in question order. A
/// saved card keeps the order of its keys.
/// The saved private explanations by id. `publish` reads them before its
/// first write: a damaged file stops it, and is never written over.
fn saved_private(root: &Path) -> Result<Vec<(String, Canon)>> {
    let path = root.join("tutor/private-explanations.yaml");
    let saved = crate::context()?
        .store()
        .read_yaml(&path, Canon::Null, true)?;
    let damaged =
        || TutorError::value("tutor/private-explanations.yaml is damaged: fix it by hand");
    let rows = match &saved {
        Canon::Null => return Ok(Vec::new()),
        Canon::Map(_) => match canon_field(&saved, "cards") {
            None => return Ok(Vec::new()),
            Some(Canon::List(rows)) => rows,
            Some(_) => return Err(damaged()),
        },
        _ => return Err(damaged()),
    };
    let mut cards = Vec::new();
    for card in rows {
        match (canon_field(card, "id"), canon_field(card, "question")) {
            (Some(Canon::Str(id)), Some(Canon::Str(_))) => {
                upsert(&mut cards, id.clone(), card.clone())
            }
            _ => return Err(damaged()),
        }
    }
    Ok(cards)
}

fn write_private(
    root: &Path,
    mut cards: Vec<(String, Canon)>,
    new: &[(String, Value)],
) -> Result<()> {
    let path = root.join("tutor/private-explanations.yaml");
    let context = crate::context()?;
    let store = context.store();
    for (id, card) in new {
        upsert(&mut cards, id.clone(), ordered_card(card));
    }
    cards.sort_by_key(|(_, card)| match canon_field(card, "question") {
        Some(Canon::Str(question)) => casefold(question),
        _ => String::new(),
    });
    let cards = cards.into_iter().map(|(_, card)| card).collect();
    // `store.write_yaml`: PyYAML's `safe_dump` at its default width.
    let document = Canon::Map(vec![(Canon::Str("cards".into()), Canon::List(cards))]);
    let body = crate::pyyaml::safe_dump_width(&document, 80)
        .ok_or_else(|| publish_error("cannot encode private explanations"))?;
    store.write_text(&path, &body)?;
    Ok(())
}

fn canon_field<'a>(value: &'a Canon, key: &str) -> Option<&'a Canon> {
    let Canon::Map(pairs) = value else {
        return None;
    };
    pairs
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, value)| value)
}

/// Companies in the owner's application log, as written, without a legal
/// suffix. Read locally, never printed.
fn applied_companies(root: &Path) -> Result<BTreeSet<String>> {
    let path = root.join("jobs/applications.jsonl");
    // Only a missing log is silent. Any other failure warns, as in Python.
    if let Err(error) = std::fs::metadata(&path) {
        if error.kind() == std::io::ErrorKind::NotFound {
            return Ok(BTreeSet::new());
        }
        return Err(error.into());
    }
    let rows = crate::context()?.store().read_jsonl(&path, false)?;
    let suffix = regex::Regex::new(r"(?i),?\s+(?:inc|corp|corporation|llc|ltd|gmbh|co)\.?$")
        .map_err(|_| TutorError::value("company suffix"))?;
    Ok(rows
        .iter()
        .map(careerbrew_setup::value::from_canon)
        .map(|row| {
            let name = text(field(&row, "company"));
            suffix.replace(name.trim(), "").trim().to_owned()
        })
        .filter(|name| !name.is_empty())
        .collect())
}

/// The application log is there but cannot be read, so `publish` does not
/// check the questions against it.
pub fn application_log_unreadable(root: &Path) -> bool {
    applied_companies(root).is_err()
}

/// A question that names a company from the applications, case-sensitively
/// and as whole words, so "Linear" never blocks "linear search".
fn applied_hit(
    card: &Value,
    samples: &BTreeSet<String>,
    applied: &BTreeSet<String>,
) -> Option<String> {
    let question = text(field(card, "question"));
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-');
    applied
        .iter()
        .filter(|name| name.chars().count() >= 3)
        .filter(|name| {
            let folded = casefold(name);
            let first = folded.split(' ').next().unwrap_or_default();
            !samples.contains(&folded) && !samples.contains(first)
        })
        .any(|name| {
            question.char_indices().any(|(at, _)| {
                question[at..].starts_with(name.as_str())
                    && !part(question[..at].chars().next_back())
                    && !part(question[at + name.len()..].chars().next())
            })
        })
        .then(|| "names a company from your applications".to_owned())
}

/// Why a card may not be public: the publish step's check.
fn gate(
    card: &Value,
    terms: &[String],
    samples: &BTreeSet<String>,
    applied: &BTreeSet<String>,
) -> Vec<String> {
    let mut bad = lint(card);
    let hits = careerbrew_policy::find_leaks(&shown_text(card), terms);
    if !hits.is_empty() {
        bad.push(format!("personal data ({})", hits.join(", ")));
    }
    let mut named = company_hits(card, samples);
    named.extend(applied_hit(card, samples, applied));
    if !named.is_empty() {
        bad.push(format!(
            "{} (fix: ask it as \"Why this company?\" with `rewrite: kb-182800cfcc4c`, or skip it as personal)",
            named.join("; ")
        ));
    }
    bad
}

/// The public cards that still pass the publish check for this user.
pub fn verified(root: &Path, public_dir: &Path, repo_root: &Path) -> Result<Vec<Value>> {
    let terms = personal_terms(root)?;
    let samples = sample_companies(&repo_root.join("knowledge/companies"))?;
    let applied = applied_companies(root).unwrap_or_default();
    let mut cards = load(public_dir)?;
    cards.retain(|card| gate(card, &terms, &samples, &applied).is_empty());
    Ok(cards)
}

pub(crate) fn occupied_message(root: &Path, other: &str) -> Result<String> {
    let terms = personal_terms(root)?;
    let safe = careerbrew_policy::outputs::redact(other, &terms);
    let shown = careerbrew_policy::outputs::cut(&safe, 220, &terms);
    Ok(format!("another question already uses this ID ({shown}). Run cards explain-queue --json and use the new source_id, or specify rewrite with the intended card ID."))
}

pub fn publish(
    root: &Path,
    public_dir: &Path,
    repo_root: &Path,
    rows: &[Value],
    dry_run: bool,
) -> Result<Value> {
    let version = prompt_version(repo_root)?;
    // Held from the first read to the last write. A dry run writes nothing.
    let _lock = (!dry_run).then(|| writers_lock(root)).transpose()?;
    let mut public: Vec<(String, Value)> = Vec::new();
    for card in load_linked(root, public_dir)? {
        upsert(&mut public, text(field(&card, "id")), card);
    }
    let by_q = public
        .iter()
        .map(|(_, card)| {
            (
                comparison_key(&text(field(card, "question"))),
                text(field(card, "id")),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut skip = skipped(root)?;
    let mine = saved_private(root)?;
    // Public IDs depend only on public wording. Never write the private
    // source hash into a public file.
    let mut published = SourceIds::default();
    let mut personal = SourceIds::default();
    let mut saved_questions = BTreeMap::new();
    let mut source_keys = BTreeMap::new();
    for (id, card) in &public {
        published.saved(id, &text(field(card, "question")));
    }
    for (id, card) in &mine {
        if let Some(Canon::Str(q)) = canon_field(card, "question") {
            personal.saved(id, q);
            if let Some(Canon::Str(key)) = canon_field(card, "source_key") {
                let hash = key.split(':').next().unwrap_or_default();
                personal.register_key(hash, key.clone(), id.strip_prefix("me-"));
                source_keys.insert(id.clone(), key.clone());
            }
            saved_questions.insert(id.clone(), q.clone());
        }
    }
    // Resolve queue IDs before the new wording can affect the assignments.
    let mut deck_keys = BTreeMap::new();
    let mut sources = personal.clone();
    if rows
        .iter()
        .any(|row| truthy(field(row, "private")) && !truthy(field(row, "skip")))
    {
        let cards = crate::cards::publication_cards(root)?;
        for (id, card) in &public {
            sources.saved(id, &text(field(card, "question")));
        }
        for card in &cards {
            sources.include_private(&text(field(card, "question")));
        }
        for card in cards {
            let q = text(field(&card, "question"));
            let key = comparison_key(&q);
            deck_keys.insert(sources.id(&q), key.clone());
            // A specific skip keeps its ID even when the other spelling goes away.
            deck_keys.insert(alternate(&key), key);
        }
    }
    for row in rows {
        let q = text(field(row, "question"));
        if truthy(field(row, "private")) || truthy(field(row, "skip")) {
            personal.include(&q);
        } else {
            published.include(&q);
        }
    }
    let mut new: Vec<(String, Value)> = Vec::new();
    let mut new_private: Vec<(String, Value)> = Vec::new();
    let mut problems = Vec::new();
    let samples = sample_companies(&repo_root.join("knowledge/companies"))?;
    // Python warns and goes on without this check; the caller prints it.
    let applied = applied_companies(root).unwrap_or_default();
    let mut skipped_count = 0;
    for (index, row) in rows.iter().enumerate() {
        let question = text(field(row, "question"));
        let mut source = text(field(row, "source_id"));
        let rewrite = text(field(row, "rewrite"));
        // Older clients can submit a shared ID. Resolve it before the new
        // wording in this batch can change the ID assignment.
        if rewrite.is_empty()
            && truthy(field(row, "private"))
            && !truthy(field(row, "skip"))
            && sources.reserved(&source)
            && saved_questions
                .get(&format!("me-{source}"))
                .is_none_or(|saved| comparison_key(saved) != comparison_key(&question))
        {
            let key = comparison_key(&question);
            if !sources
                .deck_keys
                .get(&source)
                .is_some_and(|keys| keys.contains(&key))
            {
                problems.push(format!(
                    "card {}: the shared ID does not identify this question. Run cards explain-queue --json and use the new source_id.",
                    index + 1
                ));
                continue;
            }
            source = alternate(&key);
        } else if (truthy(field(row, "private")) || truthy(field(row, "skip")))
            && rewrite.is_empty()
            && source == qhash(&question)
        {
            source = personal.id(&question);
        }
        if truthy(field(row, "skip")) {
            if !source.is_empty() {
                skip[&source] = json!(if text(field(row, "reason")).is_empty() {
                    "personal".into()
                } else {
                    text(field(row, "reason"))
                });
                skipped_count += 1;
            }
            continue;
        }
        let hash = qhash(&question);
        let id = if !rewrite.is_empty() {
            rewrite.clone()
        } else {
            by_q.get(&comparison_key(&question))
                .cloned()
                .unwrap_or_else(|| format!("kb-{}", published.id(&question)))
        };
        if rewrite.is_empty() && !truthy(field(row, "private")) {
            let occupied = find(&new, &id).or_else(|| find(&public, &id));
            // Without a source, a standalone write cannot identify which
            // member of an existing collision the caller meant to replace.
            let original = if source.is_empty() && rows.len() == 1 {
                find(&public, &format!("kb-{hash}"))
            } else {
                None
            };
            if let Some(other) = occupied.or(original) {
                let old = text(field(other, "question"));
                if comparison_key(&old) != comparison_key(&question) {
                    problems.push(format!(
                        "card {}: {}",
                        index + 1,
                        occupied_message(root, &old)?
                    ));
                    continue;
                }
            }
        }
        let mut matches = strings(find(&public, &id).and_then(|card| field(card, "match")));
        matches.extend(strings(
            find(&new, &id).and_then(|card| field(card, "match")),
        ));
        if !source.is_empty() {
            matches.push(source.clone());
        }
        matches.sort();
        matches.dedup();
        let topic = text(field(row, "topic"));
        let topic = if topic.is_empty() {
            "general".to_owned()
        } else {
            topic
        };
        let mut card = json!({
            "id": id,
            "question": question.trim(),
            "answer": text(field(row, "answer")).trim(),
            "topic": casefold(&topic),
            "tags": strings(field(row, "tags")).iter().map(|tag| casefold(tag)).take(5).collect::<Vec<_>>(),
            "explanation": format!("{}\n", text(field(row, "explanation")).trim()),
            "match": matches,
            "prompt": version,
        });
        take_sources(&mut card, row);
        if truthy(field(row, "private")) {
            let private_id = if !rewrite.is_empty() {
                rewrite
            } else {
                format!(
                    "me-{}",
                    if source.is_empty() {
                        personal.id(&question)
                    } else {
                        source.clone()
                    }
                )
            };
            if text(field(row, "rewrite")).is_empty() {
                if let Some(old) = saved_questions.get(&private_id) {
                    if comparison_key(old) != comparison_key(&question) {
                        problems.push(format!(
                            "card {}: {}",
                            index + 1,
                            occupied_message(root, old)?
                        ));
                        continue;
                    }
                }
            }
            if let Some(key) = source_keys.get(&private_id).or_else(|| {
                // The smallest key owns the queue ID, not necessarily the old text.
                if sources.ambiguous(&source) && saved_questions.contains_key(&private_id) {
                    None
                } else {
                    deck_keys.get(&source)
                }
            }) {
                card["source_key"] = json!(key);
            }
            saved_questions.insert(private_id.clone(), question.clone());
            card["id"] = json!(private_id);
            card["match"] = json!(if source.is_empty() {
                Vec::<String>::new()
            } else {
                vec![source]
            });
            let bad = lint(&card);
            if bad.is_empty() {
                upsert(&mut new_private, text(field(&card, "id")), card);
            } else {
                problems.push(format!("card {}: {}", index + 1, bad.join("; ")));
            }
            continue;
        }
        let bad = gate(&card, &personal_terms(root)?, &samples, &applied);
        if bad.is_empty() {
            upsert(&mut new, text(field(&card, "id")), card);
        } else {
            problems.push(format!("card {}: {}", index + 1, bad.join("; ")));
        }
    }
    if !problems.is_empty() {
        return Err(publish_error(format!(
            "{} card(s) not published; fix them and publish again:\n{}",
            problems.len(),
            problems.join("\n")
        )));
    }
    let mut merged = public.clone();
    for (id, card) in &new {
        upsert(&mut merged, id.clone(), card.clone());
    }
    let result = json!({"published": new.len(), "skipped": skipped_count, "total": merged.len(), "private": new_private.len()});
    if dry_run {
        return Ok(result);
    }
    let done = new
        .iter()
        .chain(&new_private)
        .map(|(id, _)| id.clone())
        .collect::<BTreeSet<_>>();
    let flagged = flags(root)?;
    if done.iter().any(|id| flagged.get(id).is_some()) {
        let remaining = flagged
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(id, _)| !done.contains(*id))
            .map(|(id, value)| (id.clone(), value.clone()))
            .collect::<Map<_, _>>();
        write_json(
            root,
            "tutor/explanation-flags.json",
            &Value::Object(remaining),
        )?;
    }
    if !new_private.is_empty() {
        write_private(root, mine, &new_private)?;
    }
    // The links go to the private store before the files that do not hold them.
    crate::links::save(root, public_dir, merged.iter().map(|(_, card)| card))?;
    let mut files = BTreeMap::<PathBuf, Vec<Value>>::new();
    for (_, card) in &merged {
        files
            .entry(topic_file(public_dir, &text(field(card, "topic"))))
            .or_default()
            .push(card.clone());
    }
    std::fs::create_dir_all(public_dir)?;
    for path in std::fs::read_dir(public_dir)?
        .flatten()
        .map(|entry| entry.path())
    {
        if path
            .extension()
            .is_some_and(|extension| extension == "yaml")
            && !files.contains_key(&path)
        {
            std::fs::remove_file(path)?;
        }
    }
    for (path, mut cards) in files {
        cards.sort_by_key(|card| casefold(&text(field(card, "question"))));
        let body = public_yaml(&cards)?;
        write_text_abs(
            &path,
            &format!("# Public study cards. Generated by the card-explainer skill; edit through `careerbrew cards publish`.\n{body}"),
        )?;
    }
    write_json(root, "tutor/public-skipped.json", &skip)?;
    Ok(result)
}

/// A written card keeps the pages its row names. A rewrite without them drops the old ones: nobody
/// checked the new text against them. `cargo xtask ai-coverage` names an AI card without a source.
fn take_sources(card: &mut Value, row: &Value) {
    if let Some(sources) = field(row, "sources").filter(|sources| truthy(Some(sources))) {
        card["sources"] = sources.clone();
    }
}

/// The key order `publish` builds a card in. A loaded card keeps these keys
/// first; any other key follows in sorted order (Python keeps its file
/// order, which a parsed `Value` has lost: an evidence limit in
/// `docs/rust-migration.md`, rust-20).
const CARD_KEYS: [&str; 9] = [
    "id",
    "question",
    "answer",
    "topic",
    "tags",
    "explanation",
    "match",
    "prompt",
    "explainer",
];

/// The keys a public card file may hold. Any other key can carry a value from
/// a private card, so the public check fails on it (#3).
const PUBLIC_KEYS: [&str; 9] = [
    "id",
    "question",
    "answer",
    "topic",
    "tags",
    "explanation",
    "explainer",
    "refreshed",
    "sources",
];

/// The card as a public file holds it: no link to a private card, and the
/// version of the public explainer prompt under the name `explainer`.
fn public_card(card: &Value) -> Value {
    let mut card = card.clone();
    if let Some(items) = card.as_object_mut() {
        items.remove("match");
        items.remove("source_key");
        if let Some(version) = items.remove("prompt") {
            items.insert("explainer".into(), version);
        }
    }
    card
}

/// A card with its keys in the order `publish` builds them.
fn ordered_card(card: &Value) -> Canon {
    let items = card.as_object().cloned().unwrap_or_default();
    let mut pairs = CARD_KEYS
        .iter()
        .filter_map(|key| {
            items.get(*key).map(|value| {
                (
                    Canon::Str((*key).into()),
                    careerbrew_setup::value::to_canon(value),
                )
            })
        })
        .collect::<Vec<_>>();
    pairs.extend(
        items
            .iter()
            .filter(|(key, _)| !CARD_KEYS.contains(&key.as_str()))
            .map(|(key, value)| {
                (
                    Canon::Str(key.clone()),
                    careerbrew_setup::value::to_canon(value),
                )
            }),
    );
    Canon::Map(pairs)
}

/// `yaml.safe_dump({"cards": cards}, sort_keys=False, allow_unicode=True,
/// width=100)`: insertion key order and PyYAML's fold at 100 columns, so a
/// native publish leaves an unchanged deck file byte for byte.
pub(crate) fn public_yaml(cards: &[Value]) -> Result<String> {
    let ordered = cards
        .iter()
        .map(|card| ordered_card(&public_card(card)))
        .collect::<Vec<_>>();
    let document = Canon::Map(vec![(Canon::Str("cards".into()), Canon::List(ordered))]);
    crate::pyyaml::safe_dump_width(&document, 100)
        .ok_or_else(|| publish_error("cannot encode public cards"))
}

/// `public.WHY_COMPANY`: a question that asks why one named company (never a technology question).
fn why_company() -> &'static Regex {
    static RE: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    RE.get_or_init(|| {
        let name = r"[A-Z][\w.&-]*(?: [A-Z][\w.&-]*)*?";
        Regex::new(&format!(
            r"\b[Ww]hy (?:do you want to (?:work (?:at|for)|join)|would you (?:like to )?join|did you apply (?:to|at)|are you interested in (?:joining |working (?:at|for) )?)\s*(?P<asked>{name})(?:'s)?\b|^\s*[Ww]hy (?P<bare>{name})(?:'s)?\s*\?\s*$"
        ))
        .expect("why company regex")
    })
}

/// Sample names are YAML file stems and string-valued top-level names.
pub fn sample_companies(companies_dir: &Path) -> Result<BTreeSet<String>> {
    use careerbrew_vault::{canon::Canon, json_yaml::yaml_read};

    let mut out = BTreeSet::new();
    let entries = match std::fs::read_dir(companies_dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        Err(err) => return Err(err.into()),
    };
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_none_or(|extension| extension != "yaml") {
            continue;
        }
        if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
            out.insert(casefold(stem));
        }
        let body = std::fs::read_to_string(&path)?;
        if let Canon::Map(fields) =
            yaml_read(&body).map_err(|_| TutorError::value("invalid sample company YAML"))?
        {
            for (key, value) in fields {
                let (Canon::Str(key), Canon::Str(name)) = (key, value) else {
                    continue;
                };
                if key == "name" && !name.is_empty() {
                    out.insert(casefold(&name));
                }
            }
        }
    }
    Ok(out)
}

/// `public.company_hits(card, samples)`: content-free, never the name itself.
pub fn company_hits(card: &Value, samples: &BTreeSet<String>) -> Vec<String> {
    let question = text(field(card, "question"));
    let Some(found) = why_company().captures(&question) else {
        return Vec::new();
    };
    let Some(name) = found.name("asked").or_else(|| found.name("bare")) else {
        return Vec::new();
    };
    let folded = casefold(name.as_str());
    let first = folded.split(' ').next().unwrap_or_default();
    if samples.contains(&folded) || samples.contains(first) {
        return Vec::new();
    }
    vec!["names a company in a 'Why <company>?' question".to_owned()]
}

pub fn check(public_dir: &Path) -> Result<Vec<String>> {
    let companies = public_dir
        .parent()
        .map(|parent| parent.join("companies"))
        .unwrap_or_default();
    check_with(public_dir, &sample_companies(&companies)?)
}

/// The gate check with the repo's sample companies (`public.check()`).
pub fn check_with(public_dir: &Path, samples: &BTreeSet<String>) -> Result<Vec<String>> {
    let mut problems = Vec::new();
    let mut seen = BTreeSet::new();
    for card in load(public_dir)? {
        let id = text(field(&card, "id"));
        if !seen.insert(id.clone()) {
            problems.push(format!("{id}: duplicate id"));
        }
        problems.extend(
            lint(&card)
                .into_iter()
                .map(|problem| format!("{id}: {problem}")),
        );
        problems.extend(company_hits(&card, samples).into_iter().map(|problem| {
            format!("{id}: {problem} (fix: reword it to 'this company' or remove the card)")
        }));
    }
    problems.extend(private_values(public_dir)?);
    Ok(problems)
}

/// One line for each value of a public card file that may come from a private
/// card, with its file and line. The value itself is never in the line.
fn private_values(public_dir: &Path) -> Result<Vec<String>> {
    let mut files = std::fs::read_dir(public_dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yaml"))
        .collect::<Vec<_>>();
    files.sort();
    let mut out = Vec::new();
    for path in files {
        let folder = public_dir.file_name().unwrap_or_default();
        let name = Path::new(folder).join(path.file_name().unwrap_or_default());
        let name = name.display();
        let body = std::fs::read_to_string(&path)?;
        // The line of each key, in file order.
        let lines = body
            .lines()
            .enumerate()
            .map(|(at, line)| {
                let line = line.trim_start();
                (at + 1, line.strip_prefix("- ").unwrap_or(line))
            })
            .collect::<Vec<_>>();
        let mut from = 0;
        let data = read_yaml_abs(&path, json!({}))?;
        for card in field(&data, "cards")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let id = text(field(card, "id"));
            let start = lines
                .iter()
                .skip(from)
                .position(|(_, line)| line.starts_with("id:") && line.contains(&id))
                .map_or(from, |at| from + at);
            from = start + 1;
            let line_of = |key: &str| {
                let key = format!("{key}:");
                lines
                    .iter()
                    .skip(start)
                    .find(|(_, line)| line.starts_with(&key))
                    .map_or(1, |(number, _)| *number)
            };
            if id.starts_with("me-") || id.starts_with("mine-") {
                out.push(format!("{name}:{}: a private card id", line_of("id")));
            }
            for key in card.as_object().into_iter().flatten().map(|(key, _)| key) {
                if !PUBLIC_KEYS.contains(&key.as_str()) {
                    out.push(format!(
                        "{name}:{}: `{key}` can carry a value from a private card (fix: remove it)",
                        line_of(key)
                    ));
                }
            }
        }
    }
    Ok(out)
}

fn page(card: &Value, section: &str) -> Value {
    json!({
        "id": text(field(card, "id")),
        "title": text(field(card, "question")),
        "section": section,
        "markdown": format!("**Short answer.** {}\n\n{}", text(field(card, "answer")), text(field(card, "explanation"))),
    })
}

pub fn library_entries(root: &Path, public_dir: &Path) -> Result<Vec<Value>> {
    let mut public = load(public_dir)?;
    public.sort_by(|left, right| {
        text(field(left, "topic"))
            .cmp(&text(field(right, "topic")))
            .then(
                casefold(&text(field(left, "question")))
                    .cmp(&casefold(&text(field(right, "question")))),
            )
    });
    let mut pages = public
        .iter()
        .map(|card| page(card, &format!("knowledge:{}", text(field(card, "topic")))))
        .collect::<Vec<_>>();
    pages.extend(
        private_cards(root)?
            .iter()
            .map(|card| page(card, "my-explanations")),
    );
    Ok(pages)
}

#[cfg(test)]
mod tests {
    use super::{public_yaml, shown_text, take_sources};
    use serde_json::json;

    #[test]
    fn a_private_word_in_a_source_address_stops_the_card() {
        let card = json!({"question": "q", "sources": [
            {"checked": "2000-01-01", "url": "https://docs.example.com/canary-employer-3x"}]});
        let terms = ["canary-employer-3x".to_owned()];
        assert!(!careerbrew_policy::find_leaks(&shown_text(&card), &terms).is_empty());
        assert!(
            careerbrew_policy::find_leaks(&shown_text(&json!({"question": "q"})), &terms)
                .is_empty()
        );
    }

    #[test]
    fn a_published_card_keeps_the_sources_of_its_row() {
        let sources = json!([{"checked": "2000-01-01", "url": "https://docs.example.com/a"}]);
        let mut card = json!({"id": "kb-1", "prompt": "p"});
        take_sources(&mut card, &json!({"sources": sources}));
        assert_eq!(card["sources"], sources);
        assert_eq!(
            public_yaml(&[card]).unwrap(),
            "cards:\n- id: kb-1\n  explainer: p\n  sources:\n  - checked: '2000-01-01'\n    url: https://docs.example.com/a\n"
        );
        let mut bare = json!({"id": "kb-2"});
        take_sources(&mut bare, &json!({"sources": []}));
        assert_eq!(bare, json!({"id": "kb-2"}));
    }
}
