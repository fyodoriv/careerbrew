//! The interview knowledge `careerbrew interview` and the teacher share
//! (`interview.py`): companies, the common patterns, and `loop_for`. None
//! means Python has to answer.
//!
//! `base` is the `knowledge/` folder of the checkout Python reads. Company
//! files of installed plugins are added to it.

use crate::seams::{InterviewLoop, Loops};
use crate::{err, Result};
pub use careerbrew_career::stored::{ascii_fold, float_repr, get, pairs, py_text, text_or, truthy};
use careerbrew_policy::text::{is_alnum, is_space};
use careerbrew_tutor::casefold;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use std::path::{Path, PathBuf};

pub type Pairs = Vec<(Canon, Canon)>;

/// `paths.extra_knowledge()`.
pub fn extra_knowledge() -> bool {
    std::env::var("CAREERBREW_EXTRA_KNOWLEDGE").map_or(true, |value| value != "0")
}

/// True when the variable names something else than `0`. A native command
/// that reads the knowledge files hands such a value to Python.
pub fn extra_knowledge_named() -> bool {
    std::env::var_os("CAREERBREW_EXTRA_KNOWLEDGE").is_some_and(|value| value != "0")
}

/// A list of text items (`d.get(key, [])` iterated as text); a missing key is
/// empty, any other shape refuses.
pub fn texts(value: Option<&Canon>) -> Option<Vec<String>> {
    match value {
        None => Some(Vec::new()),
        Some(Canon::List(items)) => items
            .iter()
            .map(|item| match item {
                Canon::Str(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// A list of mappings (`d.get(key, [])` iterated as dicts).
pub fn maps(value: Option<&Canon>) -> Option<Vec<&Pairs>> {
    match value {
        None => Some(Vec::new()),
        Some(Canon::List(items)) => items
            .iter()
            .map(|item| match item {
                Canon::Map(pairs) => Some(pairs),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// `(d.get(key) or {})` as a mapping.
pub fn map_or_empty(value: Option<&Canon>) -> Option<Pairs> {
    match value {
        None => Some(Vec::new()),
        Some(value) => pairs(value.clone()),
    }
}

/// `store.read_yaml(path, {}) or {}` as a mapping (a knowledge file).
pub fn yaml_map(vault: &Context, path: &Path) -> Option<Pairs> {
    let value = vault
        .store()
        .read_yaml(path, Canon::Map(Vec::new()), true)
        .ok()?;
    pairs(value)
}

/// `interview._company_files()`: sorted base files, then plugin resources.
pub fn company_files(base: &Path) -> Option<Vec<PathBuf>> {
    // `plugins.resources("knowledge")` also lists this base folder.
    if base.join("knowledge").symlink_metadata().is_ok() {
        return None;
    }
    let dirs: &[&str] = if extra_knowledge() {
        &["companies-extra", "companies"]
    } else {
        &["companies"]
    };
    let mut found: Vec<(String, String)> = Vec::new();
    for dir in dirs {
        let path = base.join(dir);
        match std::fs::metadata(&path) {
            Ok(meta) if meta.is_dir() => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            _ => return None,
        }
        for entry in std::fs::read_dir(&path).ok()? {
            let name = entry.ok()?.file_name().into_string().ok()?;
            if !name.ends_with(".yaml") {
                continue;
            }
            // A dot name has an odd `Path.stem`; a folder or a broken link
            // named `*.yaml` makes Python fail.
            if name.starts_with('.') || !std::fs::metadata(path.join(&name)).ok()?.is_file() {
                return None;
            }
            found.push(((*dir).to_owned(), name));
        }
    }
    found.sort();
    let mut files: Vec<_> = found
        .into_iter()
        .map(|(dir, name)| base.join(dir).join(name))
        .collect();
    let plugins = careerbrew_setup::redaction::installed()?;
    let knowledge = careerbrew_setup::redaction::plugin_resources(&plugins, "knowledge")?;
    files.extend(knowledge.into_iter().map(|(_, path)| path).filter(|path| {
        path.parent()
            .and_then(Path::file_name)
            .is_some_and(|name| name == "companies")
            || path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("company-"))
    }));
    Some(files)
}

/// `interview.companies()`: casefolded id to company mapping.
pub fn companies(vault: &Context, base: &Path) -> Option<Vec<(String, Pairs)>> {
    let mut out: Vec<(String, Pairs)> = Vec::new();
    for file in company_files(base)? {
        let data = yaml_map(vault, &file)?;
        if !get(&data, "loop").is_some_and(truthy) {
            continue;
        }
        let id = match get(&data, "id") {
            None => file.file_stem()?.to_str()?.to_owned(),
            Some(Canon::Str(id)) => id.clone(),
            Some(Canon::Int(id)) => id.to_string(),
            _ => return None,
        };
        let key = casefold(&id);
        match out.iter_mut().find(|(have, _)| *have == key) {
            Some(slot) => slot.1 = data,
            None => out.push((key, data)),
        }
    }
    Some(out)
}

/// `interview.find_company(name)`: Some(None) when no company matches.
pub fn find_company<'a>(cs: &'a [(String, Pairs)], name: &str) -> Option<Option<&'a Pairs>> {
    let key = casefold(name);
    let key = key.trim_matches(is_space);
    if let Some((_, c)) = cs.iter().find(|(k, _)| k == key) {
        return Some(Some(c));
    }
    let mut exact = None;
    let mut matched = None;
    let mut ambiguous = false;
    let wanted = company_key(key);
    for (id, c) in cs {
        let folded = match get(c, "name") {
            None => String::new(),
            Some(Canon::Str(name)) => casefold(name),
            _ => return None,
        };
        if folded == key && exact.replace(c).is_some() {
            return None;
        }
        let mut aliases = texts(get(c, "aliases"))?;
        aliases.push(id.clone());
        aliases.push(folded);
        if !wanted.is_empty() && aliases.iter().any(|alias| company_key(alias) == wanted) {
            ambiguous |= matched.replace(c).is_some();
        }
    }
    if exact.is_none() && ambiguous {
        return None;
    }
    Some(exact.or(matched))
}

/// `find_company`'s match form: `strategy.company_key`, letters and digits only.
pub fn company_key(name: &str) -> String {
    careerbrew_career::career_ops::company_key(name)
        .chars()
        .filter(|c| is_alnum(*c))
        .collect()
}

/// The step ids of a company loop (`[s["step"] for s in c["loop"]]`).
pub fn loop_steps(c: &[(Canon, Canon)]) -> Option<Vec<(String, &Pairs)>> {
    maps(Some(get(c, "loop")?))?
        .into_iter()
        .map(|s| match get(s, "step") {
            Some(Canon::Str(step)) => Some((step.clone(), s)),
            _ => None,
        })
        .collect()
}

/// `round(k / n, 2)`, or None on a decimal tie at the third place (where
/// Python's half-even rounding of the exact value needs care).
pub fn round2(k: usize, n: usize) -> Option<f64> {
    let scaled = k * 200;
    if scaled.is_multiple_of(n) && !(scaled / n).is_multiple_of(2) {
        return None;
    }
    format!("{:.2}", k as f64 / n as f64).parse().ok()
}

pub struct Patterns {
    pub companies: usize,
    pub median_length: Option<usize>,
    pub share: Vec<(String, f64)>,
    pub typical: Vec<String>,
    pub transitions: Vec<(String, String, i64)>,
    pub ai: Vec<(String, i64)>,
    pub shared: Canon,
}

pub fn bump<K: PartialEq>(counts: &mut Vec<(K, i64)>, key: K) {
    match counts.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 += 1,
        None => counts.push((key, 1)),
    }
}

/// A step belongs to the typical order when more
/// than half of the sourced companies use it (#784).
pub fn used_by_most(count: usize, companies: usize) -> bool {
    count * 2 > companies
}

/// Use an explicit completeness flag when available. Otherwise a loop
/// missing a study round is partial, as in the study focus (#780).
pub fn complete_for_median(company: &Pairs, steps: &[String]) -> bool {
    match get(company, "complete") {
        Some(Canon::Bool(complete)) => *complete,
        _ => ROUNDS
            .iter()
            .all(|(_, ids)| steps.iter().any(|step| ids.contains(&step.as_str()))),
    }
}

/// A whole number of rounds must fit below a fractional median.
pub fn median_length(lengths: &mut [usize]) -> Option<usize> {
    lengths.sort_unstable();
    let n = lengths.len();
    Some(usize::midpoint(
        lengths[n.checked_sub(1)? / 2],
        lengths[n / 2],
    ))
}

/// The patterns of the sourced loops.
pub fn patterns(vault: &Context, base: &Path) -> Option<Patterns> {
    let cs = companies(vault, base)?;
    let n = cs.len().max(1);
    let mut freq: Vec<(String, i64)> = Vec::new();
    let mut lengths = Vec::new();
    let mut positions: Vec<(String, Vec<f64>)> = Vec::new();
    let mut pairs_seen: Vec<((String, String), i64)> = Vec::new();
    let mut ai: Vec<(String, i64)> = Vec::new();
    for (_, c) in &cs {
        let steps: Vec<String> = loop_steps(c)?.into_iter().map(|(s, _)| s).collect();
        if complete_for_median(c, &steps) {
            lengths.push(steps.len());
        }
        let denom = steps.len().saturating_sub(1).max(1) as f64;
        let mut unique: Vec<&String> = Vec::new();
        for step in &steps {
            if !unique.contains(&step) {
                unique.push(step);
            }
        }
        for (i, step) in unique.iter().enumerate() {
            bump(&mut freq, (*step).clone());
            let at = i as f64 / denom;
            match positions.iter_mut().find(|(k, _)| k == *step) {
                Some(slot) => slot.1.push(at),
                None => positions.push(((*step).clone(), vec![at])),
            }
        }
        for pair in steps.windows(2) {
            bump(&mut pairs_seen, (pair[0].clone(), pair[1].clone()));
        }
        let policy = match get(c, "ai_policy") {
            Some(value) if truthy(value) => match value {
                Canon::Map(policy) => text_or(policy, "allowed", "unknown")?,
                _ => return None,
            },
            _ => "unknown".to_owned(),
        };
        bump(&mut ai, policy);
    }
    let mut ranked = freq.clone();
    ranked.sort_by_key(|(_, count)| -count);
    let median = |step: &str| -> f64 {
        let mut values = positions
            .iter()
            .find(|(k, _)| k == step)
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        values.sort_by(|a, b| a.total_cmp(b));
        values[values.len() / 2]
    };
    let mut typical: Vec<(String, f64)> = ranked
        .iter()
        .filter(|(_, count)| used_by_most(*count as usize, n))
        .map(|(step, _)| (step.clone(), median(step)))
        .collect();
    typical.sort_by(|a, b| a.1.total_cmp(&b.1));
    let share = ranked
        .iter()
        .map(|(step, count)| Some((step.clone(), round2(*count as usize, n)?)))
        .collect::<Option<Vec<_>>>()?;
    pairs_seen.sort_by_key(|(_, count)| -count);
    let transitions = pairs_seen
        .into_iter()
        .take(8)
        .map(|((a, b), k)| (a, b, k))
        .collect();
    let strategy = yaml_map(vault, &base.join("strategy.yaml"))?;
    let shared = get(&strategy, "ai_shared_patterns")
        .cloned()
        .unwrap_or(Canon::List(Vec::new()));
    Some(Patterns {
        companies: cs.len(),
        median_length: median_length(&mut lengths),
        share,
        typical: typical.into_iter().map(|(s, _)| s).collect(),
        transitions,
        ai,
        shared,
    })
}

pub const DEFAULT_LOOP: &[&str] = &[
    "recruiter-screen",
    "technical-phone-screen",
    "coding-onsite",
    "system-design",
    "behavioral",
    "offer-negotiation",
];

/// `interview.ROUNDS`: the kinds of round study prepares for, and their steps.
pub const ROUNDS: &[(&str, &[&str])] = &[
    (
        "coding",
        &[
            "technical-phone-screen",
            "coding-onsite",
            "online-assessment",
            "pair-programming",
            "take-home",
        ],
    ),
    ("system design", &["system-design"]),
    (
        "behavioral",
        &["behavioral", "hiring-manager", "bar-raiser"],
    ),
];

/// `interview.uncovered(steps, seniority)`: default-loop steps for a kind of
/// round the sourced loop does not name (issue #780).
pub fn uncovered(pt: &Patterns, steps: &[String], seniority: i64) -> Vec<String> {
    let have: Vec<&str> = ROUNDS
        .iter()
        .filter(|(_, ids)| ids.iter().any(|id| steps.iter().any(|s| s == id)))
        .map(|(kind, _)| *kind)
        .collect();
    default_loop(pt, seniority)
        .into_iter()
        .filter(|s| {
            ROUNDS
                .iter()
                .any(|(kind, ids)| ids.contains(&s.as_str()) && !have.contains(kind))
        })
        .collect()
}

/// `interview.default_loop(seniority)` from computed patterns.
pub fn default_loop(pt: &Patterns, seniority: i64) -> Vec<String> {
    let order: Vec<String> = if pt.typical.is_empty() {
        DEFAULT_LOOP.iter().map(|s| (*s).to_owned()).collect()
    } else {
        pt.typical.clone()
    };
    let mut out: Vec<String> = order
        .into_iter()
        .filter(|s| s != "offer-negotiation" && (seniority >= 3 || s != "system-design"))
        .collect();
    if seniority >= 3 && !out.iter().any(|s| s == "system-design") {
        let at = out.len().saturating_sub(1);
        out.insert(at, "system-design".to_owned());
    }
    // Keep the most common rounds, preferring the earlier round on a tie.
    // Reserve a slot for the offer. A partial guide uses this same loop
    // to fill gaps, so never remove the last step of a study round.
    if let Some(limit) = pt.median_length {
        let priority = |step: &String| {
            pt.share
                .iter()
                .find(|(id, _)| id == step)
                .map_or(0.0, |(_, share)| *share)
        };
        while out.len() >= limit {
            let removable = |&i: &usize| {
                ROUNDS.iter().all(|(_, ids)| {
                    !ids.contains(&out[i].as_str())
                        || out
                            .iter()
                            .enumerate()
                            .any(|(j, step)| j != i && ids.contains(&step.as_str()))
                })
            };
            let Some(drop) = (0..out.len())
                .rev()
                .filter(removable)
                .min_by(|&i, &j| priority(&out[i]).total_cmp(&priority(&out[j])))
            else {
                break;
            };
            out.remove(drop);
        }
    }
    out.push("offer-negotiation".to_owned());
    out
}

/// `{**all_steps.get(step, {}), "id": step, ...}`.
pub fn merged_step(all: &[(Canon, Canon)], step: &str, notes: Canon, srcs: Canon) -> Option<Pairs> {
    let mut out = match get(all, step) {
        None => Vec::new(),
        Some(Canon::Map(fields)) => fields.clone(),
        Some(_) => return None,
    };
    let s = |text: &str| Canon::Str(text.to_owned());
    careerbrew_vault::canon::insert(&mut out, s("id"), s(step));
    careerbrew_vault::canon::insert(&mut out, s("company_notes"), notes);
    careerbrew_vault::canon::insert(&mut out, s("company_sources"), srcs);
    Some(out)
}

/// `interview.loop_for(company, seniority)`: the company name, whether its
/// loop is known, and the merged steps.
pub fn loop_for(
    vault: &Context,
    base: &Path,
    company: &str,
    level: i64,
) -> Option<(String, bool, Vec<Pairs>)> {
    let cs = companies(vault, base)?;
    let steps_file = yaml_map(vault, &base.join("interview").join("steps.yaml"))?;
    let all = match get(&steps_file, "steps") {
        None => Vec::new(),
        Some(Canon::Map(all)) => all.clone(),
        Some(_) => return None,
    };
    let empty = || Canon::Str(String::new());
    match find_company(&cs, company)? {
        Some(c) => {
            let mut steps = Vec::new();
            for (step, s) in loop_steps(c)? {
                let notes = get(s, "notes").cloned().unwrap_or_else(empty);
                let srcs = get(s, "sources")
                    .cloned()
                    .unwrap_or(Canon::List(Vec::new()));
                steps.push(merged_step(&all, &step, notes, srcs)?);
            }
            let name = match get(c, "name") {
                None => company.to_owned(),
                Some(Canon::Str(name)) => name.clone(),
                Some(_) => return None,
            };
            Some((name, true, steps))
        }
        None => {
            let pt = patterns(vault, base)?;
            let steps = default_loop(&pt, level)
                .iter()
                .map(|id| merged_step(&all, id, empty(), Canon::List(Vec::new())))
                .collect::<Option<Vec<_>>>()?;
            Some((company.to_owned(), false, steps))
        }
    }
}

/// The rounds of `loop_for(company)` for the study focus: the loop's step ids,
/// and the default rounds a partly sourced loop does not name (issue #780).
pub fn rounds(vault: &Context, base: &Path, company: &str) -> Option<InterviewLoop> {
    let (_, known, merged) = loop_for(vault, base, company, 3)?;
    let steps = merged
        .iter()
        .map(|step| match get(step, "id") {
            Some(Canon::Str(id)) => Some(id.clone()),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let mut missed = Vec::new();
    if known {
        let cs = companies(vault, base)?;
        let c = find_company(&cs, company)??;
        if get(c, "complete") != Some(&Canon::Bool(true)) {
            missed = uncovered(&patterns(vault, base)?, &steps, 3);
        }
    }
    Some(InterviewLoop {
        steps,
        uncovered: missed,
        known,
    })
}

/// The [`Loops`] provider over the tracked knowledge files.
pub struct KnowledgeLoops {
    pub base: PathBuf,
}

impl Loops for KnowledgeLoops {
    fn loop_steps(&self, company: &str) -> Result<InterviewLoop> {
        Context::from_env()
            .ok()
            .and_then(|vault| rounds(&vault, &self.base, company))
            .ok_or_else(|| err("ValueError", "this interview loop needs Python"))
    }
}
