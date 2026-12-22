//! `GET /api/teach` (#1280, `server.teach_view`): the next step, today's
//! summary and the rules version, from the teacher component. It reads only,
//! so None forwards the request to the Python handler.
//!
//! `serde_json` sorts object keys, so the answer is written in the order
//! Python keeps: the objects the teacher builds in a fixed order, and a
//! stored record (a card, a mistake, an approval, a job, an exercise's maps)
//! in the order of the file it came from.

use crate::json::J;
use crate::views::Answer;
use careerbrew_teacher::seams::{Planner, Runner, Seams};
use careerbrew_teacher::{interview::KnowledgeLoops, teacher};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const ANSWER: &[&str] = &["step", "summary", "rules_version"];
const STEP: &[&str] = &[
    "kind",
    "title",
    "why",
    "started",
    "approval",
    "setup",
    "mistake",
    "summary",
    "card",
    "pattern",
    "lesson",
    "prompt",
    "example",
    "guides",
    "exercise",
    "attempts",
    "job",
    "tier",
    "checklist",
];
const SUMMARY: &[&str] = &["steps", "minutes", "by_kind", "mistake_repeat_rate"];
const EXERCISE: &[&str] = &[
    "id",
    "order",
    "pattern",
    "difficulty",
    "title",
    "statement",
    "signature",
    "lesson",
    "starter",
    "hints",
    "worked_example",
    "watch_out",
    "tests",
];
const EXAMPLE: &[&str] = &["title", "statement", "solution"];
const TEST: &[&str] = &["args", "expected", "note"];
/// A public card as `all_cards` builds it, and the keys every card gains.
const CARD: &[&str] = &[
    "id",
    "question",
    "answer",
    "topic",
    "tags",
    "deck",
    "mode",
    "explanation",
    "explanation_id",
];

/// Reading a step runs no code and rebuilds no plan.
struct ReadOnly;

impl Runner for ReadOnly {
    fn run(&self, _: &Value, _: &str) -> careerbrew_teacher::Result<Value> {
        Err(refused())
    }
    fn grade(&self, _: &Value, _: &str, _: &Value) -> careerbrew_teacher::Result<Value> {
        Err(refused())
    }
}

impl Planner for ReadOnly {
    fn replan(&self) -> careerbrew_teacher::Result<Value> {
        Err(refused())
    }
}

fn refused() -> careerbrew_teacher::TutorError {
    std::io::Error::other("a read route does not act").into()
}

/// The key order of an object the teacher builds under `name`.
fn built(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "" => ANSWER,
        "step" => STEP,
        "summary" => SUMMARY,
        "exercise" => EXERCISE,
        "example" | "worked_example" => EXAMPLE,
        "tests" => TEST,
        _ => return None,
    })
}

/// The key orders of the stored records a step can hold.
#[derive(Default)]
struct Stored {
    /// By the whole record, for one the step holds unchanged.
    whole: HashMap<String, Vec<String>>,
    /// By id, for a card, which gains keys on the way out.
    cards: HashMap<String, Vec<String>>,
}

fn key_text(key: &Canon) -> Option<String> {
    match key {
        Canon::Str(text) => Some(text.clone()),
        Canon::Int(n) => Some(n.to_string()),
        _ => None,
    }
}

impl Stored {
    fn add(&mut self, value: &Canon) {
        match value {
            Canon::List(items) => items.iter().for_each(|item| self.add(item)),
            Canon::Map(pairs) => {
                let keys: Vec<String> = pairs.iter().filter_map(|(k, _)| key_text(k)).collect();
                let whole = careerbrew_setup::value::from_canon(value).to_string();
                self.whole.entry(whole).or_insert(keys);
                pairs.iter().for_each(|(_, v)| self.add(v));
            }
            _ => {}
        }
    }

    fn add_cards(&mut self, deck: &Canon) {
        let Canon::Map(pairs) = deck else {
            return;
        };
        let cards = pairs
            .iter()
            .find(|(k, _)| key_text(k).as_deref() == Some("cards"));
        let Some((_, Canon::List(cards))) = cards else {
            return;
        };
        for card in cards {
            let Canon::Map(fields) = card else {
                continue;
            };
            let id = fields
                .iter()
                .find(|(k, _)| key_text(k).as_deref() == Some("id"))
                .and_then(|(_, id)| key_text(id));
            if let Some(id) = id {
                let keys = fields.iter().filter_map(|(k, _)| key_text(k)).collect();
                // A later deck wins, as in `all_cards`.
                self.cards.insert(id, keys);
            }
            self.add(card);
        }
    }

    /// The orders of the file the step of this `kind` reads its record from.
    /// A file that cannot be read adds nothing: the teacher has read it.
    fn load(ctx: &careerbrew_teacher::Ctx, vault: &Context, kind: &str) -> Self {
        let mut stored = Self::default();
        let store = vault.store();
        let empty = || Canon::Map(Vec::new());
        match kind {
            "approve" => {
                if let Ok(v) = store.read_json(&ctx.root.join("approvals.json"), empty(), false) {
                    stored.add(&v);
                }
            }
            "mistake" => {
                if let Ok(rows) = store.read_jsonl(&ctx.root.join("tutor/mistakes.jsonl"), false) {
                    rows.iter().for_each(|row| stored.add(row));
                }
            }
            "resume" => {
                if let Ok(v) = store.read_json(&ctx.root.join("jobs/strategy.json"), empty(), false)
                {
                    stored.add(&v);
                }
            }
            "card" | "validate" => {
                for path in yaml_in(&ctx.root.join("tutor/decks")) {
                    if let Ok(deck) = store.read_yaml(&path, empty(), false) {
                        stored.add_cards(&deck);
                    }
                }
            }
            "lesson" | "exercise" => {
                let folder = std::env::var_os("CAREERBREW_EXERCISES")
                    .map_or_else(|| ctx.repo.join("knowledge/exercises"), PathBuf::from);
                for path in yaml_in(&folder) {
                    let read = std::fs::read_to_string(path).ok();
                    if let Some(v) =
                        read.and_then(|t| careerbrew_vault::json_yaml::yaml_read(&t).ok())
                    {
                        stored.add(&v);
                    }
                }
            }
            _ => {}
        }
        stored
    }

    /// The order of the keys of `value`, the object under `name`.
    fn order(&self, value: &Value, name: &str) -> Vec<String> {
        let fixed = |keys: &[&str]| keys.iter().map(|k| (*k).to_owned()).collect::<Vec<_>>();
        if let Some(keys) = built(name) {
            return fixed(keys);
        }
        if name == "card" {
            let id = value["id"]
                .as_str()
                .map_or_else(|| value["id"].to_string(), str::to_owned);
            let mut keys = self.cards.get(&id).cloned().unwrap_or_default();
            keys.extend(fixed(CARD));
            return keys;
        }
        self.whole
            .get(&value.to_string())
            .cloned()
            .unwrap_or_default()
    }
}

fn yaml_in(folder: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yaml"))
        .collect();
    files.sort();
    files
}

fn out(value: &Value, name: &str, stored: &Stored) -> Option<J> {
    Some(match value {
        Value::Null => J::Null,
        Value::Bool(flag) => J::Bool(*flag),
        Value::Number(number) => {
            let text = number.to_string();
            if text.contains(['.', 'e', 'E']) {
                // Python's `repr`: `1e-05` and `1e+16`.
                J::Num(
                    careerbrew_vault::json_yaml::json_compact_python(&Canon::Float(
                        number.as_f64().filter(|f| f.is_finite())?,
                    ))
                    .ok()?,
                )
            } else {
                J::Num(text)
            }
        }
        Value::String(text) => J::Str(text.clone()),
        Value::Array(items) => J::List(
            items
                .iter()
                .map(|item| out(item, name, stored))
                .collect::<Option<_>>()?,
        ),
        Value::Object(map) => {
            let keys = stored.order(value, name);
            let place = |key: &str| keys.iter().position(|k| k == key).unwrap_or(keys.len());
            let mut fields: Vec<(&String, &Value)> = map.iter().collect();
            fields.sort_by_key(|(key, _)| place(key));
            J::Obj(
                fields
                    .into_iter()
                    .map(|(key, value)| Some((key.clone(), out(value, key, stored)?)))
                    .collect::<Option<_>>()?,
            )
        }
    })
}

/// `repo` is the checkout Python reads, `public` its card folder.
pub fn read(ctx: &Context, repo: PathBuf, public: PathBuf) -> Option<Answer> {
    // Python reads an empty override as unset.
    if std::env::var_os("CAREERBREW_EXERCISES").is_some_and(|dir| dir.is_empty()) {
        return None;
    }
    let vault = ctx;
    let ctx = careerbrew_teacher::Ctx {
        root: ctx.root.clone(),
        public,
        seams: Seams {
            runner: Box::new(ReadOnly),
            loops: Box::new(KnowledgeLoops {
                base: repo.join("knowledge"),
            }),
            planner: Box::new(ReadOnly),
            plant_utc_day: false,
        },
        repo,
    };
    let view = json!({
        "step": teacher::next_step(&ctx).ok()?,
        "summary": teacher::summary(&ctx).ok()?,
        "rules_version": teacher::rules_version(&ctx).ok()?,
    });
    let kind = view["step"]["kind"].as_str()?.to_owned();
    let stored = Stored::load(&ctx, vault, &kind);
    Some(Ok(out(&view, "", &stored)?))
}
