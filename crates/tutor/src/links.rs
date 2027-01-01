//! The link from a public study card to the private cards it came from (#3).
//!
//! A hash of a private question is private: a short text can be guessed.
//! So the link lives only in the private store, and no public card file holds
//! it. A reader adds the links to the cards in memory, as their `match` list.

use crate::{field, read_json, strings, text, write_json, Result};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::write_mark;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

const FILE: &str = "tutor/public-links.json";

/// Public card id to the question hashes of its private cards.
pub type Links = BTreeMap<String, Vec<String>>;

/// The links of this user. Card files held them before, so the first read
/// takes them from the git history of those files. Without this step a card
/// that the user learned would come back as a new public card.
pub fn read(root: &Path, public_dir: &Path) -> Result<Links> {
    read_links(root, public_dir, true)
}

/// Read the same links during a check that must leave the store intact.
pub fn read_only(root: &Path, public_dir: &Path) -> Result<Links> {
    read_links(root, public_dir, false)
}

fn read_links(root: &Path, public_dir: &Path, cache: bool) -> Result<Links> {
    if root.join(FILE).exists() {
        let saved = read_json(root, FILE, json!({}))?;
        return Ok(saved
            .as_object()
            .into_iter()
            .flatten()
            .map(|(id, hashes)| (id.clone(), strings(Some(hashes))))
            .collect());
    }
    if !root.join("tutor").is_dir() {
        return Ok(Links::new());
    }
    let Some(old) = from_history(public_dir) else {
        return Ok(Links::new());
    };
    if !cache {
        return Ok(old);
    }
    // A store that cannot write now reads the history again next time.
    // Running this copy again is safe, so it does not count as a data change:
    // a web request can still hand over after it.
    let changed = write_mark::started();
    let _ = write_json(root, FILE, &json!(old));
    if !changed {
        write_mark::reset();
    }
    Ok(old)
}

/// Adds the `match` lists of these cards to the private links.
pub fn save<'a>(
    root: &Path,
    public_dir: &Path,
    cards: impl IntoIterator<Item = &'a Value>,
) -> Result<()> {
    let mut links = read(root, public_dir)?;
    let before = links.clone();
    for card in cards {
        let hashes = strings(field(card, "match"));
        if !hashes.is_empty() {
            links.insert(text(field(card, "id")), hashes);
        }
    }
    if links != before {
        write_json(root, FILE, &json!(links))?;
    }
    Ok(())
}

fn merged(known: Vec<String>, more: &[String]) -> Vec<String> {
    let all: BTreeSet<String> = known.into_iter().chain(more.iter().cloned()).collect();
    all.into_iter().collect()
}

/// Puts the private links on cards read from the public files.
pub fn overlay(cards: &mut [Value], links: &Links) {
    for card in cards {
        if let Some(hashes) = links.get(&text(field(card, "id"))) {
            card["match"] = json!(merged(strings(field(card, "match")), hashes));
        }
    }
}

/// `overlay` for a card read in the vault's own value type.
pub fn overlay_canon(card: &mut Canon, links: &Links) {
    let Canon::Map(pairs) = card else { return };
    let named = |key: &Canon, name: &str| matches!(key, Canon::Str(key) if key == name);
    let Some(hashes) = pairs.iter().find_map(|(key, value)| match value {
        Canon::Str(id) if named(key, "id") => links.get(id),
        _ => None,
    }) else {
        return;
    };
    let at = pairs.iter().position(|(key, _)| named(key, "match"));
    let known = match at.map(|at| &pairs[at].1) {
        Some(Canon::List(items)) => items
            .iter()
            .filter_map(|item| match item {
                Canon::Str(hash) => Some(hash.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    let all = Canon::List(merged(known, hashes).into_iter().map(Canon::Str).collect());
    match at {
        Some(at) => pairs[at].1 = all,
        None => pairs.push((Canon::Str("match".into()), all)),
    }
}

/// The links of the last revision whose card files still held them. None
/// for a folder that is not in git, or whose history never held one.
fn from_history(public_dir: &Path) -> Option<Links> {
    let git = |args: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(public_dir)
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .ok()
            .filter(|done| done.status.success())
            .and_then(|done| String::from_utf8(done.stdout).ok())
    };
    let last = git(&["log", "-1", "--format=%H", "-G^  match:", "--", "."])?;
    let last = last.trim();
    if last.is_empty() {
        return None;
    }
    // The last change either wrote the links or removed them.
    for revision in [last.to_owned(), format!("{last}^")] {
        let mut links = Links::new();
        let names = git(&["ls-tree", "--name-only", &revision, "--", "."]).unwrap_or_default();
        for name in names.lines().filter(|name| name.ends_with(".yaml")) {
            let body = git(&["show", &format!("{revision}:./{name}")])?;
            let data = careerbrew_vault::json_yaml::yaml_read(&body).ok()?;
            let data = careerbrew_setup::value::from_canon(&data);
            for card in data["cards"].as_array().into_iter().flatten() {
                let hashes = strings(field(card, "match"));
                if !hashes.is_empty() {
                    links.insert(text(field(card, "id")), hashes);
                }
            }
        }
        if !links.is_empty() {
            return Some(links);
        }
    }
    None
}
