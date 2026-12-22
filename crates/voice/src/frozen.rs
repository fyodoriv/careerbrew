//! The frozen eval set: the cases a person labels to check the judge.
//!
//! The list in `evals/frozen.yaml` is the output of [`pick`], never a hand
//! choice (rule: `evals/README.md`, "The frozen set"). Labels are offered for
//! it first, and [`stats_lines`] reports its two halves apart.

use crate::judge::{self, Agreement};
use crate::{field, py_str, repo_root, sha16, Error, Result};
use careerbrew_vault::json_yaml::yaml_read;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub const SEED: &str = "careerbrew-frozen-v1";
pub const PER_KIND: usize = 30;
pub const HALVES: [&str; 2] = ["tune", "held-out"];
const KINDS: [&str; 2] = ["act", "refrain"];
/// A criterion with one of these phrases asks what happens after the reply, so
/// one reply cannot show it.
pub const LATER_TURN: [&str; 7] = [
    "until",
    "at the next",
    "later",
    "next pass",
    "each pass",
    "resumes",
    "waits for",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: String,
    pub half: String,
}

#[derive(Debug)]
pub struct Picked {
    pub cases: Vec<Entry>,
    pub left_out: Vec<String>,
    pub pool: usize,
    /// Hash of the ids, skills and kinds the rule saw.
    pub pool_sha: String,
}

fn text(case: &Value, key: &str) -> String {
    field(case, key).map(py_str).unwrap_or_default()
}

fn rank(salt: &str, value: &str) -> String {
    sha16(&format!("{SEED}:{salt}:{value}"))
}

/// Both kinds can be asked in one reply, and no criterion needs a later turn.
pub fn judgeable(case: &Value) -> bool {
    KINDS.contains(&text(case, "should").as_str())
        && judge::criteria(case).iter().all(|criterion| {
            let low = criterion.to_lowercase();
            !LATER_TURN.iter().any(|marker| low.contains(marker))
        })
}

/// The selection rule. Input order does not matter.
pub fn pick(cases: &[Value]) -> Picked {
    let llm = judge::llm_cases(cases);
    let mut left_out = Vec::new();
    let mut seen = Vec::new();
    let mut skills: BTreeMap<String, [Vec<(String, String)>; 2]> = BTreeMap::new();
    for case in &llm {
        let (id, skill, kind) = (text(case, "id"), text(case, "skill"), text(case, "should"));
        seen.push(format!("{id}:{skill}:{kind}"));
        if !judgeable(case) {
            left_out.push(id);
            continue;
        }
        let slot = usize::from(kind == "refrain");
        skills.entry(skill).or_default()[slot].push((rank("case", &id), id));
    }
    seen.sort();
    left_out.sort();
    let mut order: Vec<_> = skills.into_iter().collect();
    order.sort_by_key(|(skill, _)| rank("skill", skill));
    for (_, kinds) in &mut order {
        for list in kinds {
            // Largest first, so `pop` takes the smallest.
            list.sort();
            list.reverse();
        }
    }
    let mut taken: [Vec<String>; 2] = Default::default();
    let mut round = 0;
    loop {
        let before = taken[0].len() + taken[1].len();
        for (i, (_, kinds)) in order.iter_mut().enumerate() {
            let want = (i + round) % 2;
            for slot in [want, 1 - want] {
                if taken[slot].len() < PER_KIND {
                    if let Some((_, id)) = kinds[slot].pop() {
                        taken[slot].push(id);
                        break;
                    }
                }
            }
        }
        if taken[0].len() + taken[1].len() == before {
            break;
        }
        round += 1;
    }
    let mut picked = Vec::new();
    for ids in &mut taken {
        ids.sort_by_key(|id| rank("half", id));
        for (i, id) in ids.iter().enumerate() {
            picked.push(Entry {
                id: id.clone(),
                half: HALVES[i % 2].to_owned(),
            });
        }
    }
    picked.sort_by_key(|entry| rank("order", &entry.id));
    Picked {
        cases: picked,
        left_out,
        pool: llm.len(),
        pool_sha: sha16(&seen.join("\n")),
    }
}

/// What `evals/frozen.yaml` holds. JSON is YAML, so `freeze` prints this.
pub fn to_json(picked: &Picked) -> Value {
    let half = |half: &str| {
        let mut ids: Vec<_> = picked.cases.iter().filter(|e| e.half == half).collect();
        ids.sort_by(|a, b| a.id.cmp(&b.id));
        ids.iter().map(|e| e.id.as_str()).collect::<Vec<_>>()
    };
    json!({"seed": SEED, "pool": picked.pool, "left_out": picked.left_out.len(),
        "pool_sha": picked.pool_sha, "tune": half("tune"), "held-out": half("held-out")})
}

/// The entries of `evals/frozen.yaml` (or `EVALS_FROZEN`; `off` turns the list
/// off) in the mixed order they are offered; empty with no list.
pub fn load() -> Result<Vec<Entry>> {
    let path = match std::env::var("EVALS_FROZEN") {
        Ok(value) if value == "off" => return Ok(Vec::new()),
        Ok(value) if !value.is_empty() => PathBuf::from(value),
        _ => repo_root().join("evals").join("frozen.yaml"),
    };
    if !path.exists() {
        return Ok(Vec::new());
    }
    let body = judge::read_resolved(&judge::checked_path(&path)?)?;
    let data = crate::canon_value(&yaml_read(&body).map_err(Error::llm)?);
    let mut entries = Vec::new();
    for half in HALVES {
        for id in data[half].as_array().into_iter().flatten() {
            entries.push(Entry {
                id: py_str(id),
                half: half.to_owned(),
            });
        }
    }
    entries.sort_by_key(|entry| rank("order", &entry.id));
    Ok(entries)
}

/// How many frozen cases have a current label.
pub fn done(list: &[Entry], labels: &[judge::Label], cases: &[Value]) -> usize {
    let current = judge::current_labels(labels, cases);
    list.iter()
        .filter(|e| current.iter().any(|(id, _)| *id == e.id))
        .count()
}

/// The first frozen case with no current label.
pub fn next(list: &[Entry], labels: &[judge::Label], cases: &[Value]) -> Option<Value> {
    let current = judge::current_labels(labels, cases);
    let llm = judge::llm_cases(cases);
    list.iter()
        .filter(|e| !current.iter().any(|(id, _)| *id == e.id))
        .find_map(|e| llm.iter().find(|c| text(c, "id") == e.id).cloned())
}

/// The Wilson score interval at 95% for `k` of `n`.
pub fn wilson(k: usize, n: usize) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let (z, n, p) = (1.96_f64, n as f64, k as f64 / n as f64);
    let scale = 1.0 + z * z / n;
    let middle = (p + z * z / (2.0 * n)) / scale;
    let half = z * (p * (1.0 - p) / n + z * z / (4.0 * n * n)).sqrt() / scale;
    ((middle - half).max(0.0), (middle + half).min(1.0))
}

/// One line for the labels of `half`: agreement, both error kinds, the share a
/// judge that always says pass would get right, and the 95% range. The judge
/// misses a failure when it does not say fail for an answer labeled fail.
fn half_line(a: &Agreement, list: &[Entry], half: &str) -> String {
    let rows: Vec<_> = a
        .rows
        .iter()
        .filter(|(id, _, _)| list.iter().any(|e| e.half == half && e.id == *id))
        .collect();
    let n = rows.len();
    if n == 0 {
        return format!("{half}: no labels yet");
    }
    let count = |keep: &dyn Fn(&str, &str) -> bool| {
        rows.iter()
            .filter(|(_, owner, judged)| keep(owner, judged))
            .count()
    };
    let agree = count(&|owner, judged| owner == judged);
    let failed = count(&|owner, _| owner == "fail");
    let missed = count(&|owner, judged| owner == "fail" && judged != "fail");
    let alarms = count(&|owner, judged| owner == "pass" && judged != "pass");
    let passed = n - failed;
    let share = |k: usize| judge::percent(k as f64 / n as f64);
    let (low, high) = wilson(agree, n);
    format!(
        "{half}: {agree} of {n} agree ({}, 95% range {} to {}); missed failures {missed} of {failed}; false alarms {alarms} of {passed}; \"always pass\" would be right {passed} of {n} ({})",
        share(agree),
        judge::percent(low),
        judge::percent(high),
        share(passed)
    )
}

pub fn stats_lines(a: &Agreement, list: &[Entry]) -> Vec<String> {
    HALVES.iter().map(|h| half_line(a, list, h)).collect()
}

/// The one-page report. `verdicts` holds the judge's verdict for each frozen case.
pub fn report_page(
    models: (&str, &str),
    list: &[Entry],
    verdicts: &[(Value, &str)],
    agreement: &Agreement,
    left_out: usize,
    date: &str,
) -> String {
    let mut skills: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for (case, verdict) in verdicts {
        let row = skills.entry(text(case, "skill")).or_default();
        row.0 += usize::from(*verdict == "pass");
        row.1 += 1;
    }
    let passed: usize = skills.values().map(|row| row.0).sum();
    let mut out = format!(
        "# Eval report, {date}\n\n- Answers: {}\n- Judge: {}\n- Frozen cases: {} ({left_out} left out, because one reply cannot show them)\n- Judged pass: {passed} of {}\n\n## Agreement with a person's labels\n\n",
        models.0,
        models.1,
        list.len(),
        verdicts.len()
    );
    for line in stats_lines(agreement, list) {
        out.push_str(&format!("- {line}\n"));
    }
    if !agreement.trusted() {
        out.push_str(
            "\nThe judge is not trusted yet: read the pass rates as unchecked machine output.\n",
        );
    }
    out.push_str("\n## Pass rate per skill (judge)\n\n| Skill | Pass | Cases |\n|---|---|---|\n");
    for (skill, (pass, n)) in &skills {
        out.push_str(&format!("| {skill} | {pass} | {n} |\n"));
    }
    out
}
