//! Native job-hunt views (rust-29i, #452): the Job hunt postings and the
//! interview loops, answered here instead of by the Python handler.
//!
//! Served now:
//! - `GET /api/jobs`: the saved strategy, the filtered postings with their
//!   Want score, features, rating and loop flag (`server.jobs`), the reject
//!   counts and the imported Notion job board.
//! - `GET /api/interviews`: every sourced company loop with its last prep
//!   score, and the shared loop patterns (`server.interviews`).
//! - `GET /api/interviews/<company>`: one company's loop, or the shared
//!   default loop for an unknown company, with its cited sources and the
//!   stale mark (`server.interview_detail`); an empty name is Python's 400.
//!
//! Each one answers exactly like its Python view, or returns None, and the
//! front forwards the request to the Python handler. None comes for any
//! shape Python would read another way or crash on: an installed plugin (it
//! can add company files), a map with a key twice or a key that is not text,
//! a field of an unexpected type, a number too large for 64 bits, a company
//! name Python would fold another way, a posting with no posted pay while
//! saved levels.fyi bands exist (`levels.level_median`), or an unreadable
//! file. A view here only reads: it makes the folders Python's `paths.sub`
//! makes, and nothing else.
//!
//! Left in Python, with the reason:
//! - `GET /api/jobs/search`: `center.build` reads the job-search measure
//!   (`search.compute`), the job news page and the switch plan.
//! - `POST /api/jobs/choose` and `/api/jobs/unchoose`: both rebuild the
//!   strategy, whose readiness is FSRS retrievability over the tutor cards
//!   and which adds tutor gap items.

use crate::json::{self, J};
use crate::views::Answer;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};

type Pairs = Vec<(Canon, Canon)>;

/// A served GET view, or None to forward. `dist` is the `--dist` folder,
/// `REPO_ROOT/web/dist` when Python starts the front.
pub fn read(ctx: &Context, dist: &Path, path: &str) -> Option<Answer> {
    if !(path == "/api/jobs" || path == "/api/interviews" || path.starts_with("/api/interviews/")) {
        return None;
    }
    std::panic::catch_unwind(AssertUnwindSafe(|| serve_get(ctx, dist, path)))
        .ok()
        .flatten()
}

fn serve_get(ctx: &Context, dist: &Path, path: &str) -> Option<Answer> {
    // `plugins.resources("knowledge")` can add company files.
    if ctx.root.join("plugins.lock.json").exists() {
        return None;
    }
    let k = Know {
        ctx,
        knowledge: repo(dist)?.join("knowledge"),
    };
    if let Some(name) = path.strip_prefix("/api/interviews/") {
        return k.interview_detail(&unquote(name)?);
    }
    match path {
        "/api/interviews" => k.interviews_view().map(Ok),
        "/api/jobs" => k.jobs_view().map(Ok),
        _ => None,
    }
}

// ---------- value helpers ----------

fn s(text: &str) -> Canon {
    Canon::Str(text.to_owned())
}

/// A dict lookup by text key.
fn get<'a>(pairs: &'a [(Canon, Canon)], key: &str) -> Option<&'a Canon> {
    pairs.iter().find_map(|(k, v)| match k {
        Canon::Str(name) if name == key => Some(v),
        _ => None,
    })
}

/// `d[key] = value`: in place when the key is there, else at the end.
fn put(pairs: &mut Pairs, key: &str, value: Canon) {
    match pairs
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
    {
        Some(slot) => slot.1 = value,
        None => pairs.push((s(key), value)),
    }
}

/// A map whose keys are all text and none twice: the only maps read here.
fn plain(pairs: &[(Canon, Canon)]) -> bool {
    pairs.iter().enumerate().all(|(i, (k, _))| {
        matches!(k, Canon::Str(_)) && !pairs[..i].iter().any(|(have, _)| have == k)
    })
}

fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(b) => *b,
        Canon::Int(n) => n.to_string() != "0",
        Canon::Float(f) => *f != 0.0,
        Canon::Str(t) => !t.is_empty(),
        Canon::Date(_) | Canon::DateTime(_) => true,
        Canon::List(items) => !items.is_empty(),
        Canon::Map(pairs) => !pairs.is_empty(),
    }
}

/// `value or {}` as a plain map; None for a truthy value that is not one.
fn or_map(value: Canon) -> Option<Pairs> {
    match value {
        Canon::Map(pairs) if plain(&pairs) => Some(pairs),
        other if !truthy(&other) => Some(Vec::new()),
        _ => None,
    }
}

/// `(d.get(key) or {})` as a plain map.
fn map_at(pairs: &[(Canon, Canon)], key: &str) -> Option<Pairs> {
    match get(pairs, key) {
        None => Some(Vec::new()),
        Some(value) => or_map(value.clone()),
    }
}

fn int64(value: &Canon) -> Option<i64> {
    match value {
        Canon::Int(n) => n.to_string().parse().ok(),
        _ => None,
    }
}

/// `float(v)` for an int or a float (never a bool or text).
fn number(value: &Canon) -> Option<f64> {
    match value {
        Canon::Int(n) => n.to_string().parse().ok(),
        Canon::Float(f) => Some(*f),
        _ => None,
    }
}

/// A list of text, or None.
fn texts(value: &Canon) -> Option<Vec<String>> {
    match value {
        Canon::List(items) => items
            .iter()
            .map(|item| match item {
                Canon::Str(t) => Some(t.clone()),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

/// Characters Python's `str.strip` and `str.split` treat as space and Rust does not.
fn odd_space(text: &str) -> bool {
    text.chars().any(|c| ('\u{1c}'..='\u{1f}').contains(&c))
}

/// `round(value, digits)`: Rust's exact decimal formatter and Python's round
/// both round the exact binary value, ties to even.
fn py_round(value: f64, digits: usize) -> f64 {
    if !value.is_finite() {
        return value;
    }
    format!("{value:.digits$}").parse().unwrap_or(value)
}

/// A float in `json.dumps` form; a non-finite one is `null` (`server._finite`).
fn float_j(value: f64) -> Option<J> {
    if !value.is_finite() {
        return Some(J::Null);
    }
    Some(J::Num(
        careerbrew_vault::json_yaml::json_compact_python(&Canon::Float(value)).ok()?,
    ))
}

/// A `YYYY-MM-DD` date as `str(date)` (`json.dumps(default=str)`).
fn iso_date(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

/// A stored value as response JSON in its stored key order. A date reads as
/// its text; a time stamp, or a map that is not plain, returns None.
fn cj(value: &Canon) -> Option<J> {
    Some(match value {
        Canon::Null => J::Null,
        Canon::Bool(b) => J::Bool(*b),
        Canon::Int(n) => J::Num(n.to_string()),
        Canon::Float(f) => float_j(*f)?,
        Canon::Str(t) => J::Str(t.clone()),
        Canon::Date(t) if iso_date(t) => J::Str(t.clone()),
        Canon::List(items) => J::List(items.iter().map(cj).collect::<Option<_>>()?),
        Canon::Map(pairs) if plain(pairs) => J::Obj(
            pairs
                .iter()
                .map(|(k, v)| match k {
                    Canon::Str(k) => Some((k.clone(), cj(v)?)),
                    _ => None,
                })
                .collect::<Option<_>>()?,
        ),
        _ => return None,
    })
}

fn obj(pairs: &[(Canon, Canon)]) -> Option<J> {
    cj(&Canon::Map(pairs.to_vec()))
}

/// `repr(float)` for a finite value Python prints without an exponent.
fn float_repr(value: f64) -> Option<String> {
    if value == 0.0 {
        return Some(
            if value.is_sign_negative() {
                "-0.0"
            } else {
                "0.0"
            }
            .into(),
        );
    }
    if !(1e-4..1e16).contains(&value.abs()) {
        return None;
    }
    let text = format!("{value}");
    Some(if text.contains('.') {
        text
    } else {
        text + ".0"
    })
}

/// `str(value)` for the scalars whose text is certain.
fn py_text(value: &Canon) -> Option<String> {
    Some(match value {
        Canon::Null => "None".into(),
        Canon::Bool(true) => "True".into(),
        Canon::Bool(false) => "False".into(),
        Canon::Int(n) => n.to_string(),
        Canon::Float(f) => float_repr(*f)?,
        Canon::Str(t) => t.clone(),
        Canon::Date(t) if iso_date(t) => t.clone(),
        _ => return None,
    })
}

/// Text Python casefolds the same way as ASCII lowercase.
fn ascii_fold(text: &str) -> Option<String> {
    text.is_ascii().then(|| text.to_ascii_lowercase())
}

/// The characters whose `casefold()` is plain ASCII: the Kelvin sign, the
/// long s, sharp s and the Latin ligatures.
fn folds_to_ascii(c: char) -> bool {
    matches!(
        c,
        '\u{212a}' | '\u{17f}' | '\u{df}' | '\u{1e9e}' | '\u{fb00}'..='\u{fb06}'
    )
}

/// Python `str.strip()` for text with no `odd_space` character.
fn py_strip(text: &str) -> &str {
    text.trim()
}

/// `urllib.parse.unquote` for an ASCII path part whose escapes decode to
/// UTF-8; None for anything else (Python would put U+FFFD in it).
fn unquote(part: &str) -> Option<String> {
    if !part.is_ascii() {
        return None;
    }
    let bytes = part.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| char::from(b).to_digit(16);
        if bytes[i] == b'%' {
            if let (Some(hi), Some(lo)) = (
                bytes.get(i + 1).copied().and_then(hex),
                bytes.get(i + 2).copied().and_then(hex),
            ) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).ok()
}

// ---------- paths and files ----------

/// The checkout whose `knowledge/` Python reads (`paths.REPO_ROOT`): the
/// one the console script names, the one `--dist` sits in, else the
/// checkout this binary was built from.
fn repo(dist: &Path) -> Option<PathBuf> {
    if let Ok(named) = std::env::var("CAREERBREW_NATIVE_REPO") {
        return named.starts_with('/').then(|| PathBuf::from(named));
    }
    if dist.ends_with("web/dist") {
        if let Some(root) = dist.parent().and_then(Path::parent) {
            if root.join("knowledge").is_dir() {
                return Some(root.to_path_buf());
            }
        }
    }
    let built = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .ok()?;
    built.join("knowledge").is_dir().then_some(built)
}

/// `paths.extra_knowledge()`.
fn extra_knowledge() -> bool {
    std::env::var("CAREERBREW_EXTRA_KNOWLEDGE").map_or(true, |value| value != "0")
}

struct Know<'a> {
    ctx: &'a Context,
    knowledge: PathBuf,
}

struct Patterns {
    companies: usize,
    share: Vec<(String, f64)>,
    typical: Vec<String>,
    transitions: Vec<(String, String, i64)>,
    ai: Vec<(String, i64)>,
    shared: Canon,
}

const DEFAULT_LOOP: &[&str] = &[
    "recruiter-screen",
    "technical-phone-screen",
    "coding-onsite",
    "system-design",
    "behavioral",
    "offer-negotiation",
];

fn bump<K: PartialEq>(counts: &mut Vec<(K, i64)>, key: K) {
    match counts.iter_mut().find(|(k, _)| *k == key) {
        Some(slot) => slot.1 += 1,
        None => counts.push((key, 1)),
    }
}

/// `round(k / n, 2)`, or None on a decimal tie at the third place.
fn round2(k: usize, n: usize) -> Option<f64> {
    let scaled = k * 200;
    if scaled.is_multiple_of(n) && !(scaled / n).is_multiple_of(2) {
        return None;
    }
    format!("{:.2}", k as f64 / n as f64).parse().ok()
}

/// The step ids of a company loop (`[s["step"] for s in c["loop"]]`).
fn loop_steps(c: &[(Canon, Canon)]) -> Option<Vec<(String, Pairs)>> {
    let Canon::List(items) = get(c, "loop")? else {
        return None;
    };
    items
        .iter()
        .map(|item| match item {
            Canon::Map(step) if plain(step) => match get(step, "step") {
                Some(Canon::Str(id)) => Some((id.clone(), step.clone())),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// `prep.history_path` file name: the casefolded name, every character that
/// is not a letter or digit a dash, dashes trimmed.
fn prep_slug(name: &str) -> Option<String> {
    let folded = ascii_fold(name)?;
    let slug: String = folded
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let slug = slug.trim_matches('-');
    Some(if slug.is_empty() {
        "company".into()
    } else {
        slug.into()
    })
}

impl Know<'_> {
    fn root(&self) -> &Path {
        &self.ctx.root
    }

    /// `paths.sub(*parts)`: the parent folder is made even for a read.
    fn sub(&self, rel: &str) -> Option<PathBuf> {
        let path = self.root().join(rel);
        std::fs::create_dir_all(path.parent()?).ok()?;
        Some(path)
    }

    /// `store.read_yaml(path, {}) or {}` as a plain map.
    fn yaml_map(&self, path: &Path) -> Option<Pairs> {
        let value = self
            .ctx
            .store()
            .read_yaml(path, Canon::Map(Vec::new()), true)
            .ok()?;
        or_map(value)
    }

    /// `store.read_json(path, default)`.
    fn json(&self, path: &Path, default: Canon) -> Option<Canon> {
        self.ctx.store().read_json(path, default, true).ok()
    }

    /// `interview.sources()`: id to source mapping, later files overriding.
    fn sources(&self) -> Option<Vec<(String, Pairs)>> {
        let files: &[&str] = if extra_knowledge() {
            &["sources-extra.yaml", "sources.yaml"]
        } else {
            &["sources.yaml"]
        };
        let mut out: Vec<(String, Pairs)> = Vec::new();
        for file in files {
            let data = self.yaml_map(&self.knowledge.join(file))?;
            for (key, value) in map_at(&data, "sources")? {
                let (Canon::Str(key), Canon::Map(value)) = (key, value) else {
                    return None;
                };
                if !plain(&value) {
                    return None;
                }
                match out.iter_mut().find(|(have, _)| *have == key) {
                    Some(slot) => slot.1 = value,
                    None => out.push((key, value)),
                }
            }
        }
        Some(out)
    }

    /// `interview.steps()`.
    fn steps(&self) -> Option<Pairs> {
        let data = self.yaml_map(&self.knowledge.join("interview/steps.yaml"))?;
        match get(&data, "steps") {
            None => Some(Vec::new()),
            Some(Canon::Map(steps)) if plain(steps) => Some(steps.clone()),
            _ => None,
        }
    }

    /// `interview._company_files()` without plugin files: every `*.yaml` in
    /// the company folders, in `Path` order.
    fn company_files(&self) -> Option<Vec<PathBuf>> {
        let base = &self.knowledge;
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
                if name.starts_with('.') || !std::fs::metadata(path.join(&name)).ok()?.is_file() {
                    return None;
                }
                found.push(((*dir).to_owned(), name));
            }
        }
        found.sort();
        Some(
            found
                .into_iter()
                .map(|(dir, name)| base.join(dir).join(name))
                .collect(),
        )
    }

    /// `interview.companies()`: casefolded id to company mapping.
    fn companies(&self) -> Option<Vec<(String, Pairs)>> {
        let mut out: Vec<(String, Pairs)> = Vec::new();
        for file in self.company_files()? {
            let data = self.yaml_map(&file)?;
            if !get(&data, "loop").is_some_and(truthy) {
                continue;
            }
            let id = match get(&data, "id") {
                None => file
                    .file_name()?
                    .to_str()?
                    .strip_suffix(".yaml")?
                    .to_owned(),
                Some(Canon::Str(id)) => id.clone(),
                Some(Canon::Int(id)) => id.to_string(),
                _ => return None,
            };
            let key = ascii_fold(&id)?;
            match out.iter_mut().find(|(have, _)| *have == key) {
                Some(slot) => slot.1 = data,
                None => out.push((key, data)),
            }
        }
        Some(out)
    }

    /// `interview.patterns(0.4)`.
    fn patterns(&self, cs: &[(String, Pairs)]) -> Option<Patterns> {
        let n = cs.len().max(1);
        let mut freq: Vec<(String, i64)> = Vec::new();
        let mut positions: Vec<(String, Vec<f64>)> = Vec::new();
        let mut pairs_seen: Vec<((String, String), i64)> = Vec::new();
        let mut ai: Vec<(String, i64)> = Vec::new();
        for (_, c) in cs {
            let steps: Vec<String> = loop_steps(c)?.into_iter().map(|(id, _)| id).collect();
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
                    Canon::Map(policy) if plain(policy) => match get(policy, "allowed") {
                        None => "unknown".to_owned(),
                        Some(value) => py_text(value)?,
                    },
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
            .filter(|(_, count)| *count as f64 / n as f64 >= 0.4)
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
        let strategy = self.yaml_map(&self.knowledge.join("strategy.yaml"))?;
        let shared = get(&strategy, "ai_shared_patterns")
            .cloned()
            .unwrap_or(Canon::List(Vec::new()));
        Some(Patterns {
            companies: cs.len(),
            share,
            typical: typical.into_iter().map(|(step, _)| step).collect(),
            transitions,
            ai,
            shared,
        })
    }

    // ---------- GET /api/interviews ----------

    fn interviews_view(&self) -> Option<J> {
        let mut cs = self.companies()?;
        let pt = self.patterns(&cs)?;
        cs.sort_by(|a, b| a.0.cmp(&b.0));
        let mut comps = Vec::new();
        for (cid, c) in &cs {
            let name = get(c, "name").cloned().unwrap_or_else(|| s(cid));
            let Canon::Str(name_text) = &name else {
                return None;
            };
            let path = self.sub(&format!("prep/{}.json", prep_slug(name_text)?))?;
            let hist = or_map(self.json(&path, Canon::Map(Vec::new()))?)?;
            let runs = match get(&hist, "runs") {
                None => Vec::new(),
                Some(Canon::List(items)) => items.clone(),
                Some(other) if !truthy(other) => Vec::new(),
                Some(_) => return None,
            };
            let score = match runs.last() {
                None => J::Null,
                Some(Canon::Map(run)) if plain(run) => cj(get(run, "score")?)?,
                Some(_) => return None,
            };
            let steps = loop_steps(c)?
                .into_iter()
                .map(|(id, _)| json::s(id))
                .collect();
            let ai = match get(c, "ai_policy") {
                Some(value) if truthy(value) => match value {
                    Canon::Map(policy) if plain(policy) => match get(policy, "allowed") {
                        None => json::s("unknown"),
                        Some(value) => cj(value)?,
                    },
                    _ => return None,
                },
                _ => json::s("unknown"),
            };
            comps.push(json::obj(vec![
                ("id", json::s(cid.clone())),
                ("name", cj(&name)?),
                ("steps", J::List(steps)),
                ("ai", ai),
                ("checked", get(c, "checked").map_or(Some(J::Null), cj)?),
                ("prep_score", score),
            ]));
        }
        Some(json::obj(vec![
            ("companies", J::List(comps)),
            ("patterns", patterns_j(&pt)?),
        ]))
    }

    // ---------- GET /api/interviews/<company> ----------

    fn interview_detail(&self, raw: &str) -> Option<Answer> {
        if odd_space(raw) {
            return None;
        }
        let company = py_strip(raw);
        if company.is_empty() {
            return Some(Err((
                400,
                "bad request: name a company, e.g. careerbrew interview Stripe".into(),
            )));
        }
        let cs = self.companies()?;
        let all_steps = self.steps()?;
        let step_base = |id: &str| -> Option<Pairs> {
            match get(&all_steps, id) {
                None => Some(Vec::new()),
                Some(Canon::Map(step)) if plain(step) => Some(step.clone()),
                _ => None,
            }
        };
        let mut info: Pairs = Vec::new();
        let mut ai_shared: Option<Canon> = None;
        match find_company(&cs, company)? {
            Some(c) => {
                let mut rows = Vec::new();
                for (id, step) in loop_steps(c)? {
                    let mut row = step_base(&id)?;
                    put(&mut row, "id", s(&id));
                    put(
                        &mut row,
                        "company_notes",
                        get(&step, "notes").cloned().unwrap_or_else(|| s("")),
                    );
                    put(
                        &mut row,
                        "company_sources",
                        get(&step, "sources")
                            .cloned()
                            .unwrap_or(Canon::List(Vec::new())),
                    );
                    rows.push(Canon::Map(row));
                }
                let or_list = |key: &str| get(c, key).cloned().unwrap_or(Canon::List(Vec::new()));
                let or_null = |key: &str| get(c, key).cloned().unwrap_or(Canon::Null);
                info.push((
                    s("company"),
                    get(c, "name").cloned().unwrap_or_else(|| s(company)),
                ));
                info.push((s("known"), Canon::Bool(true)));
                info.push((s("loop"), Canon::List(rows)));
                info.push((s("company_tips"), or_list("company_tips")));
                info.push((s("values"), or_list("values_or_principles")));
                info.push((s("sources"), or_list("sources")));
                info.push((s("remote_policy"), or_null("remote_policy")));
                info.push((s("local_presence"), or_null("local_presence")));
                info.push((s("ai_policy"), or_null("ai_policy")));
                info.push((s("checked"), or_null("checked")));
            }
            None => {
                let pt = self.patterns(&cs)?;
                let mut rows = Vec::new();
                for id in default_loop(&pt, 3) {
                    let mut row = step_base(&id)?;
                    put(&mut row, "id", s(&id));
                    put(&mut row, "company_notes", s(""));
                    put(&mut row, "company_sources", Canon::List(Vec::new()));
                    rows.push(Canon::Map(row));
                }
                info.push((s("company"), s(company)));
                info.push((s("known"), Canon::Bool(false)));
                info.push((s("loop"), Canon::List(rows)));
                info.push((s("company_tips"), Canon::List(Vec::new())));
                info.push((s("values"), Canon::List(Vec::new())));
                info.push((s("sources"), Canon::List(Vec::new())));
                info.push((s("ai_shared"), pt.shared.clone()));
                ai_shared = Some(pt.shared);
            }
        }
        // The cited source ids.
        let mut ids: Vec<String> = Vec::new();
        let mut add = |list: Option<&Canon>| -> Option<()> {
            let items = match list {
                None => Vec::new(),
                Some(value) => texts(value)?,
            };
            for id in items {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            Some(())
        };
        let Some(Canon::List(rows)) = get(&info, "loop") else {
            return None;
        };
        for row in rows {
            let Canon::Map(row) = row else { return None };
            add(get(row, "company_sources"))?;
            add(get(row, "sources"))?;
        }
        add(get(&info, "sources"))?;
        if let Some(shared) = &ai_shared {
            let Canon::List(items) = shared else {
                return None;
            };
            for item in items {
                let Canon::Map(p) = item else { return None };
                if !plain(p) {
                    return None;
                }
                add(get(p, "sources"))?;
            }
        }
        let src = self.sources()?;
        let mut cited: Vec<(String, String, &Pairs)> = Vec::new();
        for id in &ids {
            if let Some((_, value)) = src.iter().find(|(have, _)| have == id) {
                let title = match get(value, "title") {
                    None => String::new(),
                    Some(title) => ascii_fold(&py_text(title)?)?,
                };
                cited.push((title, id.clone(), value));
            }
        }
        cited.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        let source_list = J::Obj(
            cited
                .into_iter()
                .map(|(_, id, value)| Some((id, obj(value)?)))
                .collect::<Option<_>>()?,
        );
        // `prep.stale_mark(info["company"])`.
        let Some(Canon::Str(name)) = get(&info, "company") else {
            return None;
        };
        let name = name.clone();
        let marks = or_map(self.json(&self.sub("prep/stale.json")?, Canon::Map(Vec::new()))?)?;
        let stale = if marks.is_empty() {
            J::Null
        } else {
            get(&marks, &ascii_fold(&name)?).map_or(Some(J::Null), cj)?
        };
        let Some(J::Obj(mut out)) = obj(&info) else {
            return None;
        };
        out.push(("source_list".into(), source_list));
        out.push(("stale".into(), stale));
        Some(Ok(J::Obj(out)))
    }

    // ---------- GET /api/jobs ----------

    fn jobs_view(&self) -> Option<J> {
        let plan = self.json(&self.sub("jobs/strategy.json")?, Canon::Map(Vec::new()))?;
        let plan = if truthy(&plan) {
            cj(&plan)?
        } else {
            J::Obj(Vec::new())
        };
        let prof = Profile::read(self)?;
        let crit = Criteria::read(self)?;
        let postings = self.postings()?;
        let mut kept: Vec<Posting> = Vec::new();
        let mut rejected: Vec<(String, i64)> = Vec::new();
        for p in postings {
            match crit.reject_reason(&p)? {
                Some(reason) => bump(&mut rejected, reason.to_owned()),
                None => kept.push(p),
            }
        }
        let rated = self.ratings()?;
        let weights = self.weights()?;
        let tags = self.tag_words()?;
        let bands = self.root().join("jobs/pay-bands.json").exists();
        let cs = self.companies()?;
        let mut rows: Vec<(f64, J)> = Vec::new();
        for p in &kept {
            let target = crit.min_salary.map(|v| v as f64).or(prof.target_salary);
            // No posted pay: Python asks the saved levels.fyi bands.
            if bands && target.is_some() && p.salary_max.unwrap_or(0) == 0 {
                return None;
            }
            let f = features(p, &prof, &crit, target);
            let mut total = weights.iter().fold(0.0, |sum, v| sum + v);
            if total == 0.0 {
                total = 1.0;
            }
            let weighted = weights.iter().zip(&f).fold(0.0, |sum, (w, x)| sum + w * x);
            let want = py_round(100.0 * weighted / total * tag_factor(p, &tags)?, 1);
            let rating = rated
                .iter()
                .find(|(id, _)| *id == p.id)
                .map_or(J::Null, |(_, r)| J::Int(*r));
            let has_loop = find_company(&cs, &p.company)?.is_some();
            let features = J::Obj(
                KEYS.iter()
                    .zip(&f)
                    .map(|(k, v)| Some(((*k).to_owned(), float_j(*v)?)))
                    .collect::<Option<_>>()?,
            );
            rows.push((
                want,
                json::obj(vec![
                    ("id", json::s(p.id.clone())),
                    ("company", json::s(p.company.clone())),
                    ("title", json::s(p.title.clone())),
                    ("location", json::s(p.location.clone())),
                    ("region", json::s(p.region.clone())),
                    ("want", float_j(want)?),
                    ("features", features),
                    ("rating", rating),
                    ("url", json::s(p.url.clone())),
                    ("source", json::s(p.source_name.clone())),
                    ("has_loop", J::Bool(has_loop)),
                ]),
            ));
        }
        if rows.iter().any(|(want, _)| !want.is_finite()) {
            return None;
        }
        // `rows.sort(key=lambda r: -r["want"])`: stable, and 0.0 ties -0.0.
        rows.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        let postings = J::List(rows.into_iter().take(200).map(|(_, row)| row).collect());
        let rejected = J::Obj(
            rejected
                .into_iter()
                .map(|(reason, n)| (reason, J::Int(n)))
                .collect(),
        );
        Some(json::obj(vec![
            ("strategy", plan),
            ("postings", postings),
            ("rejected", rejected),
            ("board", self.board()?),
        ]))
    }

    /// `sources.load()`: every saved posting, in file order.
    fn postings(&self) -> Option<Vec<Posting>> {
        let data = self.json(&self.sub("jobs/postings.json")?, Canon::Map(Vec::new()))?;
        or_map(data)?
            .iter()
            .map(|(_, value)| Posting::read(value))
            .collect()
    }

    /// `want.ratings()`: posting id to its latest rating, in first-seen order.
    fn ratings(&self) -> Option<Vec<(String, i64)>> {
        let mut out: Vec<(String, i64)> = Vec::new();
        for (id, row) in self.rating_rows()? {
            let rating = int64(get(&row, "rating")?)?;
            match out.iter_mut().find(|(have, _)| *have == id) {
                Some(slot) => slot.1 = rating,
                None => out.push((id, rating)),
            }
        }
        Some(out)
    }

    /// Every row of `jobs/ratings.jsonl` with its text id.
    fn rating_rows(&self) -> Option<Vec<(String, Pairs)>> {
        let path = self.sub("jobs/ratings.jsonl")?;
        let rows = self.ctx.store().read_jsonl(&path, true).ok()?;
        rows.into_iter()
            .map(|row| match row {
                Canon::Map(fields) if plain(&fields) => match get(&fields, "id") {
                    Some(Canon::Str(id)) => Some((id.clone(), fields.clone())),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    }

    /// `want.tag_words()`: (disliked, liked) tags.
    fn tag_words(&self) -> Option<(Vec<String>, Vec<String>)> {
        let mut latest: Vec<(String, Pairs)> = Vec::new();
        for (id, row) in self.rating_rows()? {
            match latest.iter_mut().find(|(have, _)| *have == id) {
                Some(slot) => slot.1 = row,
                None => latest.push((id, row)),
            }
        }
        let mut low: Vec<(String, i64)> = Vec::new();
        let mut high: Vec<(String, i64)> = Vec::new();
        for (_, row) in &latest {
            let rating = int64(get(row, "rating")?)?;
            let tags = match get(row, "tags") {
                None => Vec::new(),
                Some(value) if !truthy(value) => Vec::new(),
                Some(value) => texts(value)?,
            };
            for tag in tags {
                if odd_space(&tag) {
                    return None;
                }
                let tag = py_strip(&tag).to_lowercase();
                if tag.is_empty() {
                    continue;
                }
                if rating <= 2 {
                    bump(&mut low, tag);
                } else if rating >= 4 {
                    bump(&mut high, tag);
                }
            }
        }
        let disliked: Vec<String> = low
            .into_iter()
            .filter(|(_, n)| *n >= 2)
            .map(|(t, _)| t)
            .collect();
        let liked = high
            .into_iter()
            .filter(|(t, n)| *n >= 2 && !disliked.contains(t))
            .map(|(t, _)| t)
            .collect();
        Some((disliked, liked))
    }

    /// `want.weights()`.
    fn weights(&self) -> Option<[f64; 6]> {
        let saved = self.yaml_map(&self.root().join("jobs/weights.yaml"))?;
        let mut out = [3.0, 2.0, 2.0, 1.0, 1.0, 2.0];
        for (i, key) in KEYS.iter().enumerate() {
            if let Some(value) = get(&saved, key) {
                out[i] = number(value)?;
            }
        }
        Some(out)
    }

    /// `notion_import.jobs_board()`, each row cut to the board's fields.
    fn board(&self) -> Option<J> {
        let data = self.json(
            &self.sub("jobs/notion-board.json")?,
            Canon::List(Vec::new()),
        )?;
        let rows = match data {
            Canon::List(rows) => rows,
            other if !truthy(&other) => Vec::new(),
            _ => return None,
        };
        let mut out = Vec::new();
        for row in &rows {
            let Canon::Map(j) = row else { return None };
            if !plain(j) {
                return None;
            }
            out.push(J::Obj(
                BOARD_KEYS
                    .iter()
                    .map(|k| Some(((*k).to_owned(), get(j, k).map_or(Some(J::Null), cj)?)))
                    .collect::<Option<_>>()?,
            ));
        }
        Some(J::List(out))
    }
}

const KEYS: [&str; 6] = [
    "comp",
    "tech_match",
    "growth",
    "learning",
    "remote",
    "company",
];
const BOARD_KEYS: [&str; 12] = [
    "id",
    "company",
    "role",
    "stage",
    "want",
    "salary",
    "location",
    "remote",
    "url",
    "reason_no",
    "last_their_contact",
    "created",
];

fn patterns_j(pt: &Patterns) -> Option<J> {
    Some(json::obj(vec![
        ("companies", J::Int(pt.companies as i64)),
        (
            "step_share",
            J::Obj(
                pt.share
                    .iter()
                    .map(|(step, v)| Some((step.clone(), float_j(*v)?)))
                    .collect::<Option<_>>()?,
            ),
        ),
        (
            "typical_order",
            J::List(pt.typical.iter().map(|t| json::s(t.clone())).collect()),
        ),
        (
            "transitions",
            J::List(
                pt.transitions
                    .iter()
                    .map(|(a, b, k)| {
                        J::List(vec![json::s(a.clone()), json::s(b.clone()), J::Int(*k)])
                    })
                    .collect(),
            ),
        ),
        (
            "ai_policy",
            J::Obj(pt.ai.iter().map(|(k, n)| (k.clone(), J::Int(*n))).collect()),
        ),
        ("ai_shared_patterns", cj(&pt.shared)?),
    ]))
}

/// `interview.default_loop(seniority)` from computed patterns.
fn default_loop(pt: &Patterns, seniority: i64) -> Vec<String> {
    let order: Vec<String> = if pt.typical.is_empty() {
        DEFAULT_LOOP.iter().map(|t| (*t).to_owned()).collect()
    } else {
        pt.typical.clone()
    };
    let mut out: Vec<String> = order
        .into_iter()
        .filter(|t| t != "offer-negotiation" && (seniority >= 3 || t != "system-design"))
        .collect();
    if seniority >= 3 && !out.iter().any(|t| t == "system-design") {
        let at = out.len().saturating_sub(1);
        out.insert(at, "system-design".to_owned());
    }
    out.push("offer-negotiation".to_owned());
    out
}

/// `interview.find_company(name)`: Some(None) when no company matches; None
/// when Python could fold a name another way.
fn find_company<'a>(cs: &'a [(String, Pairs)], name: &str) -> Option<Option<&'a Pairs>> {
    if odd_space(name) {
        return None;
    }
    // Every company key and name is ASCII here (a name is checked below).
    let key = if name.is_ascii() {
        Some(
            name.to_ascii_lowercase()
                .trim_matches(|c: char| c.is_ascii_whitespace() || c == '\u{0b}')
                .to_owned(),
        )
    } else if name
        .chars()
        .any(|c| folds_to_ascii(c) || (!c.is_ascii() && c.is_whitespace()))
    {
        return None;
    } else {
        // Its casefold keeps a character that is not ASCII: no key or name matches.
        None
    };
    if let Some(key) = &key {
        if let Some((_, c)) = cs.iter().find(|(k, _)| k == key) {
            return Some(Some(c));
        }
    }
    for (_, c) in cs {
        let folded = match get(c, "name") {
            None => String::new(),
            Some(Canon::Str(name)) => ascii_fold(name)?,
            _ => return None,
        };
        if key.as_deref() == Some(folded.as_str()) {
            return Some(Some(c));
        }
    }
    Some(None)
}

// ---------- postings, criteria and Want (jobs/sources.py, criteria.py, want.py) ----------

/// `sources.Posting(**v)` for a stored posting of the dataclass's own types.
struct Posting {
    id: String,
    company: String,
    title: String,
    location: String,
    remote: bool,
    url: String,
    salary_max: Option<i64>,
    seniority: i64,
    skills: Vec<String>,
    region: String,
    source_name: String,
}

const POSTING_FIELDS: [&str; 15] = [
    "id",
    "company",
    "title",
    "location",
    "remote",
    "url",
    "description",
    "salary_min",
    "salary_max",
    "seniority",
    "skills",
    "origin",
    "tier_hint",
    "region",
    "source_name",
];

impl Posting {
    fn read(value: &Canon) -> Option<Self> {
        let Canon::Map(v) = value else { return None };
        if !plain(v)
            || v.iter()
                .any(|(k, _)| !matches!(k, Canon::Str(k) if POSTING_FIELDS.contains(&k.as_str())))
        {
            return None;
        }
        let text = |key: &str| match get(v, key) {
            Some(Canon::Str(t)) => Some(t.clone()),
            _ => None,
        };
        let text_or = |key: &str| match get(v, key) {
            None => Some(String::new()),
            Some(Canon::Str(t)) => Some(t.clone()),
            _ => None,
        };
        let opt_int = |key: &str| match get(v, key) {
            None | Some(Canon::Null) => Some(None),
            Some(other) => int64(other).map(Some),
        };
        text("description")?;
        opt_int("salary_min")?;
        match get(v, "origin") {
            None | Some(Canon::Str(_)) => {}
            _ => return None,
        }
        match get(v, "tier_hint") {
            None | Some(Canon::Null) | Some(Canon::Str(_)) => {}
            _ => return None,
        }
        Some(Self {
            id: text("id")?,
            company: text("company")?,
            title: text("title")?,
            location: text("location")?,
            remote: match get(v, "remote")? {
                Canon::Bool(b) => *b,
                _ => return None,
            },
            url: text("url")?,
            salary_max: opt_int("salary_max")?,
            seniority: match get(v, "seniority") {
                None => 2,
                Some(other) => int64(other)?,
            },
            skills: match get(v, "skills") {
                None => Vec::new(),
                Some(list) => texts(list)?,
            },
            region: text_or("region")?,
            source_name: text_or("source_name")?,
        })
    }
}

/// The fields of `want.profile()` the Want score reads.
struct Profile {
    skills: Vec<String>,
    learn: Vec<String>,
    target_salary: Option<f64>,
    level: i64,
    office: bool,
    any: bool,
}

/// The text keys (or items) of `value or {}` lower-cased; None for a shape
/// Python would iterate another way.
fn lower_keys(value: Option<&Canon>) -> Option<Vec<String>> {
    let items: Vec<String> = match value {
        None => Vec::new(),
        Some(v) if !truthy(v) => Vec::new(),
        Some(Canon::Map(pairs)) if plain(pairs) => pairs
            .iter()
            .map(|(k, _)| match k {
                Canon::Str(k) => k.clone(),
                _ => String::new(),
            })
            .collect(),
        Some(list @ Canon::List(_)) => texts(list)?,
        Some(_) => return None,
    };
    Some(items.iter().map(|t| t.to_lowercase()).collect())
}

impl Profile {
    fn read(k: &Know) -> Option<Self> {
        let prof = k.yaml_map(&k.root().join("profile.yaml"))?;
        let target_salary = match get(&prof, "target_salary") {
            None => None,
            Some(v) if !truthy(v) => None,
            Some(v) => Some(number(v)?),
        };
        let pref = get(&prof, "remote_preference");
        Some(Self {
            skills: lower_keys(get(&prof, "skills"))?,
            learn: lower_keys(get(&prof, "want_to_learn"))?,
            target_salary,
            level: match get(&prof, "current_level") {
                None => 3,
                Some(v) => int64(v)?,
            },
            office: pref == Some(&s("office")),
            any: pref.is_none() || pref == Some(&s("any")),
        })
    }
}

/// `criteria.load()`: the defaults with the owner's file over them.
struct Criteria {
    titles_any: Vec<String>,
    titles_none: Vec<String>,
    min_seniority: i64,
    exclude: Vec<String>,
    regions_ok: Option<Vec<String>>,
    remote_required: bool,
    locations_any: Vec<String>,
    min_salary: Option<i64>,
    company_scores: Vec<(String, f64)>,
}

impl Criteria {
    fn read(k: &Know) -> Option<Self> {
        let user = k.yaml_map(&k.root().join("jobs/criteria.yaml"))?;
        let list_or = |key: &str, default: &[&str], falsy_ok: bool| -> Option<Vec<String>> {
            match get(&user, key) {
                None => Some(default.iter().map(|t| (*t).to_owned()).collect()),
                Some(v) if falsy_ok && !truthy(v) => Some(Vec::new()),
                Some(v) => texts(v),
            }
        };
        let regions_ok = match get(&user, "regions_ok") {
            None => None,
            Some(v) if !truthy(v) => None,
            Some(Canon::Str(label)) => Some(vec![label.clone()]),
            Some(v) => Some(texts(v)?),
        };
        let regions_ok = match regions_ok {
            None => None,
            Some(labels) => Some(
                labels
                    .iter()
                    .map(|l| {
                        let t = py_strip(l);
                        (!odd_space(l) && !t.is_empty()).then(|| t.to_lowercase())
                    })
                    .collect::<Option<Vec<_>>>()?,
            ),
        };
        let company_scores = match get(&user, "company_scores") {
            None => Vec::new(),
            Some(v) if !truthy(v) => Vec::new(),
            Some(Canon::Map(pairs)) if plain(pairs) => pairs
                .iter()
                .map(|(k, v)| match k {
                    Canon::Str(k) => Some((k.clone(), number(v)?)),
                    _ => None,
                })
                .collect::<Option<_>>()?,
            Some(_) => return None,
        };
        let opt_int = |key: &str| match get(&user, key) {
            None => Some(None),
            Some(v) if !truthy(v) => Some(None),
            Some(v) => int64(v).map(Some),
        };
        Some(Self {
            titles_any: list_or("titles_any", &["engineer", "developer"], true)?,
            titles_none: list_or(
                "titles_none",
                &["intern", "manager", "director", "recruiter"],
                false,
            )?,
            min_seniority: opt_int("min_seniority")?.unwrap_or(0),
            exclude: list_or("exclude_companies", &[], false)?,
            regions_ok,
            remote_required: get(&user, "remote") == Some(&s("required")),
            locations_any: list_or("locations_any", &[], true)?,
            min_salary: opt_int("min_salary")?,
            company_scores,
        })
    }

    /// `criteria.reject_reason(p, c)`.
    fn reject_reason(&self, p: &Posting) -> Option<Option<&'static str>> {
        let title = p.title.to_lowercase();
        if !self.titles_any.is_empty()
            && !self
                .titles_any
                .iter()
                .any(|t| title.contains(&t.to_lowercase()))
        {
            return Some(Some("title"));
        }
        if self
            .titles_none
            .iter()
            .any(|t| title.contains(&t.to_lowercase()))
        {
            return Some(Some("title-excluded"));
        }
        if p.seniority < self.min_seniority {
            return Some(Some("seniority"));
        }
        let company = p.company.to_lowercase();
        if self.exclude.iter().any(|x| x.to_lowercase() == company) {
            return Some(Some("company-excluded"));
        }
        if let Some(labels) = &self.regions_ok {
            if !p.region.is_empty() && !labels.contains(&p.region.to_lowercase()) {
                return Some(Some("region"));
            }
        }
        if self.remote_required && !p.remote {
            return Some(Some("not-remote"));
        }
        if !self.locations_any.is_empty() && !p.location.is_empty() && !p.remote {
            let at = p.location.to_lowercase();
            if !self
                .locations_any
                .iter()
                .any(|l| at.contains(&l.to_lowercase()))
            {
                return Some(Some("location"));
            }
        }
        if let (Some(min), Some(max)) = (self.min_salary, p.salary_max) {
            if max < min {
                return Some(Some("salary"));
            }
        }
        Some(None)
    }
}

/// `min(a, b)` and `max(a, b)` as Python picks them (the first on a tie).
fn py_min(a: f64, b: f64) -> f64 {
    if b < a {
        b
    } else {
        a
    }
}

fn py_max(a: f64, b: f64) -> f64 {
    if b > a {
        b
    } else {
        a
    }
}

/// `want.features(p, prof, crit)` in `KEYS` order.
fn features(p: &Posting, prof: &Profile, crit: &Criteria, target: Option<f64>) -> [f64; 6] {
    let top = p.salary_max.filter(|v| *v != 0);
    let comp = match (top, target) {
        (Some(top), Some(target)) => py_max(
            0.0,
            py_min(1.0, 0.5 + (top as f64 - target) / (2.0 * target) * 2.0),
        ),
        _ => 0.5,
    };
    let mut ps: Vec<String> = Vec::new();
    for skill in &p.skills {
        let low = skill.to_lowercase();
        if !ps.contains(&low) {
            ps.push(low);
        }
    }
    let shared = |set: &[String]| ps.iter().filter(|t| set.contains(t)).count() as f64;
    let tech = if ps.is_empty() {
        0.5
    } else {
        shared(&prof.skills) / ps.len() as f64
    };
    let growth = if p.seniority > prof.level {
        1.0
    } else if p.seniority == prof.level {
        0.6
    } else {
        0.2
    };
    let learning = if prof.learn.is_empty() {
        0.5
    } else {
        py_min(1.0, shared(&prof.learn) / 2.0)
    };
    let remote = if (p.remote && !prof.office) || prof.any {
        1.0
    } else {
        0.3
    };
    let company = crit
        .company_scores
        .iter()
        .find(|(name, _)| *name == p.company)
        .map_or(0.5, |(_, v)| *v);
    [comp, tech, growth, learning, remote, company]
}

/// An ASCII letter or digit (`[a-z0-9]` on lower-cased text).
fn word_char(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
}

/// `re.search(rf"(?<![a-z0-9]){re.escape(t)}(?![a-z0-9])", text)`.
fn has_word(text: &str, t: &str) -> bool {
    text.char_indices().any(|(i, _)| {
        text[i..].starts_with(t)
            && !word_char(text[..i].chars().next_back())
            && !word_char(text[i + t.len()..].chars().next())
    })
}

/// `want.tag_factor(p)`.
fn tag_factor(p: &Posting, tags: &(Vec<String>, Vec<String>)) -> Option<f64> {
    let (disliked, liked) = tags;
    if disliked.is_empty() && liked.is_empty() {
        return Some(1.0);
    }
    let mut parts = vec![p.title.clone(), p.company.clone(), p.location.clone()];
    parts.extend(p.skills.iter().cloned());
    let text = parts.join(" ").to_lowercase();
    let count = |set: &[String]| set.iter().filter(|t| has_word(&text, t)).count() as f64;
    Some(py_round(
        0.85_f64.powf(count(disliked)) * 1.1_f64.powf(count(liked)),
        4,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_words_match_like_the_python_pattern() {
        assert!(has_word("go developer", "go"));
        assert!(!has_word("google developer", "go"));
        assert!(has_word("senior rust-go", "go"));
        assert!(has_word("a b c", "b c"));
        assert!(!has_word("ab c", "b c"));
    }

    #[test]
    fn rounding_and_slugs_follow_python() {
        assert_eq!(py_round(2.675, 2), 2.67);
        assert_eq!(py_round(72.25, 1), 72.2);
        assert_eq!(round2(2, 5), Some(0.4));
        assert_eq!(round2(1, 8), None);
        assert_eq!(prep_slug("Example Co.").as_deref(), Some("example-co"));
        assert_eq!(prep_slug("!!").as_deref(), Some("company"));
        assert_eq!(unquote("Example%20Co").as_deref(), Some("Example Co"));
    }

    #[test]
    fn company_names_fold_only_where_python_folds_the_same_way() {
        let cs = vec![(
            "acme".to_owned(),
            vec![
                (s("name"), s("Acme Corp")),
                (s("loop"), Canon::List(vec![])),
            ],
        )];
        assert!(find_company(&cs, " ACME ").unwrap().is_some());
        assert!(find_company(&cs, "acme corp").unwrap().is_some());
        assert!(find_company(&cs, "Caf\u{e9}").unwrap().is_none());
        assert!(find_company(&cs, "\u{212a}acme").is_none());
    }
}
