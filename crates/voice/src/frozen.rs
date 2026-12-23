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
/// A criterion with one of these phrases asks for a later turn, so one reply
/// cannot show it. "until" and "waits for" stay in: a reply shows that it asks
/// before it acts.
pub const LATER_TURN: [&str; 4] = ["at the next", "later", "next pass", "each pass"];
/// A frozen label counts only when this route wrote its answer.
pub const ROUTE_PREFIX: &str = "claude-code:";
/// The share of failed answers the judge must catch to be trusted.
pub const CATCH: f64 = 0.70;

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

/// What the person graded, apart from the answer text (`answer_sha` covers it).
pub fn case_sha(case: &Value) -> String {
    let graded = ["input", "should", "expect"].map(|key| field(case, key).cloned());
    sha16(&json!(graded).to_string())
}

/// The extra fields of a frozen label. `skill_sha` dates the answer to the
/// skill version that wrote it; a later skill change keeps the label.
pub fn extras(case: &Value, model: &str) -> Result<Vec<(&'static str, String)>> {
    let skill = text(case, "skill");
    let version = sha16(&judge::skill_text(&skill)?);
    Ok(vec![
        ("model", format!("{ROUTE_PREFIX}{model}")),
        ("case_sha", case_sha(case)),
        ("skill", skill),
        ("skill_sha", version),
    ])
}

fn label_of<'a>(row: &'a judge::Label, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// The labels that count: current, for a listed case, on the frozen route.
pub fn counted(list: &[Entry], labels: &[judge::Label], cases: &[Value]) -> Vec<judge::Label> {
    let llm = judge::llm_cases(cases);
    judge::current_labels(labels, cases)
        .into_iter()
        .filter(|(id, row)| {
            list.iter().any(|e| e.id == *id)
                && label_of(row, "model").starts_with(ROUTE_PREFIX)
                && llm
                    .iter()
                    .any(|c| text(c, "id") == *id && label_of(row, "case_sha") == case_sha(c))
        })
        .map(|(_, row)| row)
        .collect()
}

/// The first frozen case with no label that counts. The `skipped` ids come
/// last, in the order they were skipped.
pub fn next(
    list: &[Entry],
    labels: &[judge::Label],
    cases: &[Value],
    skipped: &[String],
) -> Option<Value> {
    let done = counted(list, labels, cases);
    let llm = judge::llm_cases(cases);
    let mut open: Vec<_> = list
        .iter()
        .filter(|e| !done.iter().any(|row| label_of(row, "case") == e.id))
        .collect();
    open.sort_by_key(|e| {
        skipped
            .iter()
            .position(|id| *id == e.id)
            .map_or(0, |at| at + 1)
    });
    open.iter()
        .find_map(|e| llm.iter().find(|c| text(c, "id") == e.id).cloned())
}

/// Trust comes from the held-out half only, once all of it is graded: the
/// agreement target, and enough of the failed answers caught.
pub fn trust_line(a: &Agreement, list: &[Entry]) -> String {
    let total = list.iter().filter(|e| e.half == HALVES[1]).count();
    let rows: Vec<_> = a
        .rows
        .iter()
        .filter(|(id, _, _)| list.iter().any(|e| e.half == HALVES[1] && e.id == *id))
        .collect();
    let n = rows.len();
    if total == 0 || n < total {
        return format!("judge trust: not measured yet ({n} of {total} held-out cases graded)");
    }
    let agree = rows.iter().filter(|(_, o, j)| o == j).count();
    let failed = rows.iter().filter(|(_, o, _)| o == "fail").count();
    let caught = rows
        .iter()
        .filter(|(_, o, j)| o == "fail" && j == "fail")
        .count();
    if failed == 0 {
        return "judge trust: not trusted (no held-out answer was graded fail, so catching failures is unmeasured)".to_owned();
    }
    let rate = agree as f64 / n as f64;
    let trusted = rate >= judge::TARGET && caught as f64 / failed as f64 >= CATCH;
    format!(
        "judge trust: {} (held-out: {agree} of {n} agree, {}; failed answers caught {caught} of {failed}; needs {} and {})",
        if trusted { "trusted" } else { "not trusted" },
        judge::percent(rate),
        judge::percent(judge::TARGET),
        judge::percent(CATCH)
    )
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
    labels: &[judge::Label],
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
    out.push_str(&format!("\n{}\n", trust_line(agreement, list)));
    out.push_str(
        "\n## Pass rate per skill (judge)\n\nEach answer and label is a dated result for the skill version named.\n\n| Skill | Version | Pass | Cases |\n|---|---|---|---|\n",
    );
    for (skill, (pass, n)) in &skills {
        let mut versions: Vec<_> = labels
            .iter()
            .filter(|row| label_of(row, "skill") == skill)
            .map(|row| {
                label_of(row, "skill_sha")
                    .chars()
                    .take(8)
                    .collect::<String>()
            })
            .collect();
        versions.sort();
        versions.dedup();
        out.push_str(&format!(
            "| {skill} | {} | {pass} | {n} |\n",
            versions.join(", ")
        ));
    }
    out
}
