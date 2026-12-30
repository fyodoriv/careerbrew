//! US-125. Validate the whole plan in memory before replacing any file.
use super::{deck_paths, hard_problems, invalid, locations, read_cards, regular};
use crate::{cards, casefold, context, digest, public, strings, text, truthy, Result};
use careerbrew_setup::value::{from_canon, to_canon};
use careerbrew_vault::{atomic, canon::Canon, store::Store};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

struct Plan {
    public: BTreeMap<String, Value>,
    private: BTreeMap<String, Vec<Value>>,
    saved: Value,
    overrides: Value,
    history: BTreeSet<String>,
    version: String,
    prompt: String,
    samples: BTreeSet<String>,
    applied: BTreeSet<String>,
    dropped: usize,
    changed: BTreeSet<String>,
    public_changed: bool,
}

fn applied_names(
    store: &Store<'_>,
    root: &Path,
    samples: &BTreeSet<String>,
) -> Result<BTreeSet<String>> {
    static SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i),?\s+(?:inc|corp|corporation|llc|ltd|gmbh|co)\.?$").unwrap()
    });
    let mut names = BTreeSet::new();
    for row in store.read_jsonl(&root.join("jobs/applications.jsonl"), false)? {
        let value = from_canon(&row);
        let raw = value["company"].as_str().unwrap_or("").trim();
        let name = SUFFIX.replace(raw, "");
        let name = name.trim();
        let lower = casefold(name);
        if name.chars().count() >= 3
            && !samples.contains(&lower)
            && !samples.contains(lower.split(' ').next().unwrap_or(""))
        {
            names.insert(name.to_owned());
        }
    }
    Ok(names)
}

fn mentions(question: &str, name: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    question.match_indices(name).any(|(i, _)| {
        !question[..i].chars().next_back().is_some_and(word)
            && !question[i + name.len()..].chars().next().is_some_and(word)
    })
}

fn edit_fields(item: &Value, card: &mut Value, public: bool) {
    for key in ["question", "answer", "topic", "tags", "explanation"] {
        let Some(value) = item.get(key) else { continue };
        match key {
            "tags" => {
                card[key] = json!(strings(Some(value))
                    .iter()
                    .take(5)
                    .map(|s| casefold(s))
                    .collect::<Vec<_>>())
            }
            "topic" => card[key] = json!(casefold(&text(Some(value)))),
            "explanation" if !public => {}
            _ => card[key] = value.clone(),
        }
    }
}

impl Plan {
    fn load(root: &Path, repo: &Path, dir: &Path, store: &Store<'_>) -> Result<Self> {
        let mut public = BTreeMap::new();
        let mut cards = read_cards(store, dir)?;
        crate::links::overlay(&mut cards, &crate::links::read(root, dir)?);
        for card in cards {
            let id = card["id"].as_str().ok_or_else(invalid)?.to_owned();
            if public.insert(id, card).is_some() {
                return Err(invalid());
            }
        }
        let mut private = BTreeMap::new();
        for path in deck_paths(&root.join("tutor/decks"))? {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .ok_or_else(invalid)?;
            if path != root.join(cards::deck_path(name)) || !regular(&path, false)? {
                return Err(invalid());
            }
            let mut deck = from_canon(&store.read_yaml(&path, Canon::Null, false)?);
            let rows = deck["cards"].as_array_mut().ok_or_else(invalid)?;
            private.insert(name.to_owned(), std::mem::take(rows));
        }
        let load_json = |relative: &str| -> Result<Value> {
            let path = root.join(relative);
            regular(&path, false)?;
            let v = from_canon(&store.read_json(&path, Canon::Map(vec![]), false)?);
            v.is_object().then_some(v).ok_or_else(invalid)
        };
        let history = load_json("tutor/card-state.json")?
            .as_object()
            .ok_or_else(invalid)?
            .keys()
            .cloned()
            .collect();
        let ledger = load_json("tutor/card-refresh.json")?;
        let saved = ledger.get("cards").cloned().unwrap_or_else(|| json!({}));
        if !saved.is_object() {
            return Err(invalid());
        }
        let overrides = load_json(cards::overrides_path())?;
        let samples = public::sample_companies(&repo.join("knowledge/companies"))?;
        let applied = applied_names(store, root, &samples)?;
        Ok(Self {
            public,
            private,
            history,
            saved,
            overrides,
            samples,
            applied,
            version: digest(&std::fs::read_to_string(
                repo.join("prompts/card-rules.md"),
            )?)[..8]
                .to_owned(),
            prompt: public::prompt_version(repo)?,
            dropped: 0,
            changed: BTreeSet::new(),
            public_changed: false,
        })
    }

    fn edit_public(
        &mut self,
        root: &Path,
        item: &Value,
        action: &str,
        mut id: String,
        ids: &public::SourceIds,
    ) -> Result<Option<String>> {
        self.public_changed = true;
        let mut card = if action == "add" {
            let question = text(item.get("question"));
            id = format!("kb-{}", ids.id(&question));
            if let Some(other) = self.public.get(&id) {
                let old = text(other.get("question"));
                if public::comparison_key(&question) == public::comparison_key(&old) {
                    return Ok(Some("a public card already asks this question".into()));
                }
                return Ok(Some(public::occupied_message(root, &old)?));
            }
            json!({"id":id,"question":"","answer":"","topic":"general","tags":[],"explanation":"","match":[],"prompt":self.prompt})
        } else if let Some(card) = self.public.get(&id) {
            card.clone()
        } else {
            return Ok(Some(format!("unknown public card {id}")));
        };
        if matches!(action, "merge" | "delete") {
            if action == "merge" {
                let into = text(item.get("into"));
                let Some(dest) = self.public.get_mut(&into).filter(|_| into != id) else {
                    return Ok(Some("merge needs `into`, another public card".into()));
                };
                let mut hashes: BTreeSet<_> = strings(dest.get("match")).into_iter().collect();
                hashes.extend(strings(card.get("match")));
                dest["match"] = json!(hashes);
            }
            self.dropped += usize::from(self.history.contains(&id));
            self.public.remove(&id);
            return Ok(None);
        }
        edit_fields(item, &mut card, true);
        if let Some(explanation) = item.get("explanation") {
            card["explanation"] = json!(format!("{}\n", text(Some(explanation)).trim()));
            card["prompt"] = json!(self.prompt);
        }
        card["refreshed"] = json!(self.version);
        let mut bad = public::lint(&card);
        let q = text(card.get("question"));
        bad.extend(
            hard_problems(&q, &text(card.get("answer")))
                .into_iter()
                .map(str::to_owned),
        );
        // A changed topic also becomes a public file name. The publisher's
        // normal check covers the question, answer, explanation and tags.
        if !public::personal_hits(root, &card)?.is_empty()
            || (item.get("topic").is_some()
                && !public::personal_hits(root, &json!({"question": card["topic"]}))?.is_empty())
        {
            bad.push("personal data".to_owned());
        }
        bad.extend(public::company_hits(&card, &self.samples));
        if self.applied.iter().any(|name| mentions(&q, name)) {
            bad.push("names a company from your applications".to_owned());
        }
        if !bad.is_empty() {
            return Ok(Some(format!("({id}): {}", bad.join("; "))));
        }
        self.public.insert(id, card);
        Ok(None)
    }

    fn locate(&self, id: &str) -> Option<(String, usize)> {
        self.private.iter().find_map(|(name, rows)| {
            rows.iter()
                .position(|c| c["id"] == id)
                .map(|i| (name.clone(), i))
        })
    }

    fn edit_private(&mut self, item: &Value, action: &str, mut id: String) -> Option<String> {
        let mut entry = json!({"action":action,"rules":self.version});
        let (name, index, mut card) = if action == "add" {
            let question = text(item.get("question"));
            id = format!("mine-{}", &digest(question.trim())[..10]);
            entry["action"] = json!("rewrite");
            (
                "mine".to_owned(),
                None,
                json!({"id":id,"question":question.trim(),"answer":"","topic":"general","tags":[]}),
            )
        } else if let Some((name, i)) = self.locate(&id) {
            let card = self.private[&name][i].clone();
            (name, Some(i), card)
        } else {
            return Some(format!("unknown private card {id}"));
        };
        self.changed.insert(name.clone());
        if matches!(action, "delete" | "merge") {
            if action == "merge" {
                let into = text(item.get("into"));
                if into == id || (self.locate(&into).is_none() && !self.public.contains_key(&into))
                {
                    return Some("merge needs `into`, another card".into());
                }
                entry["into"] = json!(into);
            }
            self.dropped += usize::from(self.history.contains(&id));
            self.private
                .get_mut(&name)
                .unwrap()
                .retain(|c| c["id"] != id);
        } else {
            let old = &self.saved[&id];
            let fix = &self.overrides[&id];
            if action == "rewrite" {
                let approved = cards::holds_rewrite(old, &card, fix);
                for (field, source) in [
                    ("question", "original_question"),
                    ("answer", "original_answer"),
                ] {
                    let original = old.get(source).filter(|_| approved).unwrap_or(&card[field]);
                    entry[source] = json!(cards::deck_text(Some(original)).trim());
                }
            }
            edit_fields(item, &mut card, false);
            if action == "keep" && cards::holds_rewrite(old, &card, fix) {
                entry = old.clone();
                entry["rules"] = json!(self.version);
            }
            if text(card.get("answer")).trim().is_empty() {
                return Some(format!("({id}): missing answer"));
            }
            let bad = hard_problems(&text(card.get("question")), &text(card.get("answer")));
            if !bad.is_empty() {
                return Some(format!("({id}): {}", bad.join("; ")));
            }
            if matches!(action, "add" | "rewrite") {
                for key in ["question", "answer", "topic", "tags"] {
                    if let Some(value) = card.get(key) {
                        entry[key] = value.clone();
                    }
                }
            }
            let rows = self.private.entry(name).or_default();
            if let Some(i) = index {
                rows[i] = card;
            } else {
                rows.push(card);
            }
        }
        if truthy(item.get("personal")) {
            entry["personal"] = json!(true);
        }
        self.saved[id] = entry;
        None
    }

    /// Build every public file before touching either deck.
    fn render(&self, dir: &Path) -> Result<BTreeMap<PathBuf, String>> {
        let mut topics = BTreeMap::<PathBuf, Vec<Value>>::new();
        for card in self.public.values() {
            let topic = card["topic"].as_str().ok_or_else(invalid)?;
            topics
                .entry(public::topic_file(dir, topic))
                .or_default()
                .push(card.clone());
        }
        let mut files = BTreeMap::new();
        for (path, mut rows) in topics {
            rows.sort_by_cached_key(|row| casefold(&text(row.get("question"))));
            files.insert(path, public::public_yaml(&rows)?);
        }
        Ok(files)
    }

    fn save(&self, root: &Path, dir: &Path, store: &Store<'_>, previous: &[PathBuf]) -> Result<()> {
        let files = self.public_changed.then(|| self.render(dir)).transpose()?;
        store.prepare_write_key()?;
        if let Some(files) = files {
            // The links go to the private store before the files that do not hold them.
            crate::links::save(root, dir, self.public.values())?;
            std::fs::create_dir_all(dir)?;
            for (path, body) in &files {
                let output = format!("# Public study cards. Generated by the card-explainer skill; edit through `careerbrew cards publish`.\n{body}");
                atomic::write_bytes(path, output.as_bytes())?;
            }
            for path in previous {
                if !files.contains_key(path) {
                    std::fs::remove_file(path)?;
                }
            }
        }
        for name in &self.changed {
            cards::write_deck(root, name, &self.private[name])?;
        }
        store.write_json(
            &root.join("tutor/card-refresh.json"),
            &to_canon(&json!({"rules":self.version,"cards":self.saved})),
        )?;
        Ok(())
    }
}

fn locked_dir(path: &Path) -> Result<Option<std::fs::File>> {
    if !regular(path, true)? {
        return Ok(None);
    }
    let file = std::fs::File::open(path)?;
    file.lock()?;
    Ok(Some(file))
}

pub(super) fn run(path: &Path, dry_run: bool, keep: bool) -> Result<(bool, String)> {
    let ctx = context()?;
    let root = &ctx.root;
    let store = ctx.store();
    let (repo, dir) = locations();
    let tutor = root.join("tutor");
    let decks = tutor.join("decks");
    if !regular(path, false)?
        || careerbrew_setup::inside(&dir, root)
        || careerbrew_setup::inside(root, &dir)
        || careerbrew_setup::inside(path, &dir)
        || careerbrew_setup::inside(path, &decks)
    {
        return Err(invalid());
    }
    let _public_lock = locked_dir(&dir)?;
    let _tutor_lock = locked_dir(&tutor)?;
    regular(&decks, true)?;
    let previous = deck_paths(&dir)?;
    for file in &previous {
        if !regular(file, false)? {
            return Err(invalid());
        }
        let data = from_canon(&store.read_yaml(file, Canon::Null, false)?);
        if !data["cards"].is_array() {
            return Err(invalid());
        }
    }
    let source = store.read_text_nofollow(path, false)?;
    let plan = careerbrew_vault::json_yaml::yaml_read(&source).map_err(|_| invalid())?;
    let plan = from_canon(&plan);
    let items = plan.as_array().ok_or_else(invalid)?;
    let mut state = Plan::load(root, &repo, &dir, &store)?;
    let mut ids = public::SourceIds::default();
    for (id, card) in &state.public {
        ids.saved(id, &text(card.get("question")));
    }
    for item in items {
        if item["deck"] == "public" && item["action"] == "add" {
            ids.include(&text(item.get("question")));
        }
    }
    let mut counts = BTreeMap::new();
    let mut problems = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let n = i + 1;
        let deck = item["deck"].as_str().unwrap_or("");
        let action = item["action"].as_str().unwrap_or("");
        if !matches!(deck, "public" | "private")
            || !matches!(action, "keep" | "rewrite" | "merge" | "delete" | "add")
        {
            problems.push(format!("item {n}: deck must be public or private and action one of keep, rewrite, merge, delete, add"));
            continue;
        }
        let id = text(item.get("id"));
        let problem = if deck == "public" {
            state.edit_public(root, item, action, id, &ids)?
        } else {
            state.edit_private(item, action, id)
        };
        if let Some(problem) = problem {
            let sep = if problem.starts_with('(') { " " } else { ": " };
            problems.push(format!("item {n}{sep}{problem}"));
        } else {
            *counts.entry(format!("{deck} {action}")).or_insert(0usize) += 1;
        }
    }
    if !problems.is_empty() {
        return Ok((
            false,
            format!(
                "{} plan item(s) refused; nothing written:\n{}\n",
                problems.len(),
                problems.join("\n")
            ),
        ));
    }
    // The shared writer drops incomplete cards. Never lose another row
    // as a side effect of an edit to the same deck.
    for name in &state.changed {
        if state.private[name].iter().any(|row| {
            ["id", "question", "answer"]
                .iter()
                .any(|&key| match &row[key] {
                    Value::String(s) => s.trim().is_empty(),
                    Value::Number(_) | Value::Bool(_) if key == "answer" => false,
                    _ => true,
                })
        }) {
            return Err(invalid());
        }
    }
    if !dry_run {
        state.save(root, &dir, &store, &previous)?;
        if !keep && store.read_text_nofollow(path, false)? == source {
            std::fs::remove_file(path)?;
        }
    }
    let counts = if counts.is_empty() {
        "no items".to_owned()
    } else {
        counts
            .into_iter()
            .map(|(k, v)| format!("{k} {v}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let (prefix, suffix) = if dry_run {
        ("dry run: ", "; nothing written")
    } else {
        ("", "")
    };
    let total: usize = state.private.values().map(Vec::len).sum();
    let dropped = state.dropped;
    let public = state.public.len();
    let report = format!("{prefix}{counts}; removed cards with review history {dropped}\npublic deck {public} card(s), private decks {total} card(s){suffix}\n");
    Ok((true, report))
}
