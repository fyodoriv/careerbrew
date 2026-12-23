//! Read-only US-125 commands. Count drift before filtering the export so
//! a duplicate in a different topic still counts.
use crate::{casefold, context, digest, public, pyyaml, strings, truthy, Result, TutorError};
use careerbrew_setup::value::{from_canon, to_canon};
use careerbrew_vault::{canon::Canon, store::Store};
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const WAITING: &str = "No answer written";
type Reasons = Vec<&'static str>;
type Review = BTreeMap<String, Reasons>;

fn hard_problems(question: &str, answer: &str) -> Reasons {
    static LIST: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^\s*(?:[-*•]|\d+[.)])\s").unwrap());
    static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x60[^\x60]*\x60").unwrap());
    static MARKUP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"<\s*/?\s*[a-zA-Z][\w-]*[^>]*>").unwrap());
    static LINK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\W*(?:\[[^\]]*\]\()?https?://\S+\)?\W*$").unwrap());
    let mut why = Vec::new();
    let answer = answer.trim();
    if !question.trim().ends_with('?') {
        why.push("H1-question");
    }
    if answer.starts_with(WAITING) {
        return why;
    }
    if answer.split_whitespace().count() > 60 {
        why.push("H2-long-answer");
    }
    if LIST.find_iter(answer).count() > 3 {
        why.push("H3-enumeration");
    }
    if [question, answer]
        .iter()
        .any(|s| MARKUP.is_match(&CODE.replace_all(s, "")))
        || LINK.is_match(answer)
    {
        why.push("H5-markup");
    }
    why
}

fn invalid() -> TutorError {
    TutorError::value("invalid card review data")
}

fn read_cards(store: &Store<'_>, dir: &Path) -> Result<Vec<Value>> {
    let mut paths = Vec::new();
    match std::fs::read_dir(dir) {
        Ok(files) => {
            for entry in files {
                let path = entry?.path();
                if path.extension().is_some_and(|ext| ext == "yaml") {
                    paths.push(path);
                }
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(err) => return Err(err.into()),
    }
    paths.sort();
    let mut rows = Vec::new();
    for path in paths {
        let mut data = from_canon(&store.read_yaml(&path, Canon::Null, false)?);
        if let Some(cards) = data.get_mut("cards") {
            rows.append(cards.as_array_mut().ok_or_else(invalid)?);
        }
    }
    Ok(rows)
}

fn review(
    cards: &[Value],
    version: &str,
    private: Option<(&Value, &BTreeSet<String>)>,
) -> Result<Review> {
    let mut seen = BTreeSet::new();
    let mut rows = Review::new();
    for card in cards {
        let id = card["id"].as_str().ok_or_else(invalid)?;
        let question = card["question"].as_str().ok_or_else(invalid)?;
        let mut why = hard_problems(question, card["answer"].as_str().unwrap_or(""));
        if let Some((ledger, covered)) = private {
            let entry = &ledger["cards"][id];
            // Drift replaces the ordinary findings and does not claim the question.
            if matches!(entry["action"].as_str(), Some("delete" | "merge")) {
                rows.insert(id.to_owned(), vec!["drift-removed-card-is-back"]);
                continue;
            }
            if entry["action"] == "rewrite"
                && ["question", "answer"].iter().any(|&key| {
                    entry
                        .get(key)
                        .is_some_and(|saved| crate::text(Some(saved)) != crate::text(card.get(key)))
                })
            {
                rows.insert(id.to_owned(), vec!["drift-rewrite-lost"]);
                continue;
            }
            if entry["rules"] != version {
                why.push("not-reviewed");
            }
            if covered.contains(&public::qhash(question)) && !truthy(entry.get("personal")) {
                why.push("H4-repeats-public");
            }
        } else if card["refreshed"] != version {
            why.push("not-reviewed");
        }
        if !seen.insert(public::normalize(question)) {
            why.push("H4-duplicate");
        }
        if !why.is_empty() {
            rows.insert(id.to_owned(), why);
        }
    }
    Ok(rows)
}

struct Deck {
    cards: Vec<Value>,
    need: Review,
}

impl Deck {
    fn summary(&self, name: &str, list: bool, out: &mut String) {
        let mut counts = BTreeMap::new();
        for reason in self.need.values().flatten() {
            *counts.entry(reason).or_insert(0usize) += 1;
        }
        let detail = if counts.is_empty() {
            "none".to_owned()
        } else {
            counts
                .iter()
                .map(|(code, n)| format!("{code} {n}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        writeln!(
            out,
            "{name}: {} card(s), {} need review ({detail})",
            self.cards.len(),
            self.need.len()
        )
        .unwrap();
        if list {
            for (id, reasons) in &self.need {
                writeln!(out, "  {id}  {}", reasons.join(" ")).unwrap();
            }
        }
    }

    fn export(&self, topic: Option<&str>, needs: bool, explanations: bool) -> Result<String> {
        let mut cards: Vec<_> = self
            .cards
            .iter()
            .filter(|card| topic.is_none_or(|t| t.is_empty() || card["topic"] == t))
            .collect();
        cards.sort_by_cached_key(|card| {
            (
                card["topic"].as_str().unwrap_or("None").to_owned(),
                casefold(card["question"].as_str().unwrap()),
            )
        });
        let mut rows = Vec::new();
        for card in cards {
            let reasons = self.need.get(card["id"].as_str().unwrap());
            if needs && reasons.is_none() {
                continue;
            }
            let mut pairs = Vec::new();
            for key in ["id", "question", "answer", "topic", "tags", "explanation"] {
                if key != "explanation" || explanations {
                    pairs.push((Canon::Str(key.to_owned()), to_canon(&card[key])));
                }
            }
            let why = reasons
                .into_iter()
                .flatten()
                .map(|s| Canon::Str((*s).to_owned()))
                .collect();
            pairs.push((Canon::Str("needs".into()), Canon::List(why)));
            rows.push(Canon::Map(pairs));
        }
        pyyaml::safe_dump_width(&Canon::List(rows), 100).ok_or_else(invalid)
    }
}

pub enum Request<'a> {
    Check {
        list: bool,
    },
    Export {
        private: bool,
        topic: Option<&'a str>,
        needs: bool,
        explanations: bool,
    },
}

/// Produce the entire report before printing so a failed read exposes no partial result.
pub fn run(request: Request) -> Result<(bool, String)> {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let public_dir = std::env::var_os("CAREERBREW_PUBLIC_CARDS")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| repo.join("knowledge/cards"));
    let hash = digest(&std::fs::read_to_string(
        repo.join("prompts/card-rules.md"),
    )?);
    let version = &hash[..8];
    let ctx = context()?;
    let store = ctx.store();
    let cards = read_cards(&store, &public_dir)?;
    let public = Deck {
        need: review(&cards, version, None)?,
        cards,
    };
    let mut covered = BTreeSet::new();
    for card in &public.cards {
        covered.extend(strings(card.get("match")));
        covered.insert(public::qhash(card["question"].as_str().unwrap()));
    }
    let ledger = from_canon(&store.read_json(
        &ctx.root.join("tutor/card-refresh.json"),
        Canon::Null,
        false,
    )?);
    let cards = read_cards(&store, &ctx.root.join("tutor/decks"))?;
    let personal = Deck {
        need: review(&cards, version, Some((&ledger, &covered)))?,
        cards,
    };
    match request {
        Request::Check { list } => {
            let mut out = String::new();
            public.summary("public", list, &mut out);
            personal.summary("private", list, &mut out);
            let waiting = personal
                .cards
                .iter()
                .filter(|row| {
                    row["answer"]
                        .as_str()
                        .is_some_and(|s| s.starts_with(WAITING))
                })
                .count();
            let total = public.need.len() + personal.need.len();
            writeln!(out, "private cards waiting for your own answer: {waiting}").unwrap();
            writeln!(out, "rules {version}: {total} change(s) needed").unwrap();
            Ok((total == 0, out))
        }
        Request::Export {
            private,
            topic,
            needs,
            explanations,
        } => {
            let deck = if private { &personal } else { &public };
            Ok((true, deck.export(topic, needs, explanations)?))
        }
    }
}
