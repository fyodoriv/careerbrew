//! `cargo xtask import-research`: turn `knowledge/research/interview-research*.yaml`
//! into the committed knowledge files.
//!
//! The base files (`interview-research.yaml`, `ai-policy-research.yaml`) hold the
//! shared steps, the claims and the sample companies. Optional batch files
//! (`interview-research-*.yaml`, `ai-policy-research-*.yaml`) add your own
//! companies; the base output never depends on them.
//!
//! Writes under `knowledge/`:
//! - `sources.yaml`: one id per distinct URL the base files cite (plus the
//!   fixed research sources below);
//! - `sources-extra.yaml`: sources only the batch files cite (removed when
//!   there are none);
//! - `interview/steps.yaml`: shared steps; each tip and trap cites its step's
//!   sources;
//! - `companies/<id>.yaml`: base company loops; each loop step and tip cites its
//!   own sources;
//! - `companies-extra/<id>.yaml`: company loops from the batch files;
//! - `strategy.yaml`: strategy rules mapped to research claims.
//!
//! Every file is built in memory first, so a refused input changes nothing, and
//! each file is then replaced in one rename.
//!
//! The bytes are the ones `yaml.safe_dump` wrote in the retired Python script,
//! through the emitter the CLI uses. One limit: a YAML alias in a research file
//! is read as a copy, so the output repeats the value.

use careerbrew_vault::{atomic, canon::Canon, json_yaml::yaml_read};
use chrono::NaiveDate;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::ExitCode,
};

#[allow(dead_code)]
#[path = "../../crates/cbcli/src/pyyaml.rs"]
mod pyyaml;

const WIDTH: usize = 200;
const COMMAND: &str = "cargo xtask import-research";
/// Marks a list that one step repeats, until the YAML anchor replaces it.
const SHARED: char = '\u{E000}';

/// id, title, url, kind.
const EXTRA_SOURCES: &[(&str, &str, &str, &str)] = &[
    (
        "rohrer-taylor-2007-interleaving",
        "Rohrer & Taylor (2007), The shuffling of mathematics problems improves learning, Instructional Science",
        "https://doi.org/10.1007/s11251-007-9015-8",
        "research",
    ),
    (
        "anki-manual-leeches",
        "Anki Manual: Leeches",
        "https://docs.ankiweb.net/leeches.html",
        "guide",
    ),
    (
        "anki-manual-daily-limits",
        "Anki Manual: Deck Options, Daily Limits",
        "https://docs.ankiweb.net/deck-options.html",
        "guide",
    ),
    (
        "wozniak-twenty-rules",
        "Wozniak (1999), Effective learning: Twenty rules of formulating knowledge, SuperMemo",
        "https://www.supermemo.com/en/blog/twenty-rules-of-formulating-knowledge",
        "research",
    ),
    (
        "spearman-1904",
        "Spearman (1904), The proof and measurement of association between two things, American Journal of Psychology",
        "https://doi.org/10.2307/1412159",
        "research",
    ),
    (
        "apple-energy-efficiency",
        "Apple: Energy Efficiency Guide for Mac Apps",
        "https://developer.apple.com/library/archive/documentation/Performance/Conceptual/power_efficiency_guidelines_osx/index.html",
        "official",
    ),
    (
        "sep-expected-utility",
        "Stanford Encyclopedia of Philosophy: Normative Theories of Rational Choice: Expected Utility",
        "https://plato.stanford.edu/entries/rationality-normative-utility/",
        "research",
    ),
];

/// id, text, the claim or source ids behind it.
const RULES: &[(&str, &str, &[&str])] = &[
    ("season-tiers", "Apply to practice companies before target and dream companies; practice loops raise later pass rates.", &["practice-interviews-before-target-companies"]),
    ("one-loop-per-season", "Each company gives about one loop per season; reapply cooldowns are 6-12 months or more, so a used company leaves the plan.", &["company-cooldown-periods"]),
    ("readiness-gates", "Move from practice to target to dream only when drill readiness and practice pass rate clear their gates.", &["practice-interviews-before-target-companies", "retrieval-practice"]),
    ("expected-value", "Inside a tier, rank applications by expected value: P(offer) x Want.", &["sep-expected-utility"]),
    ("drill-retrieval", "Drills ask before they show: retrieval practice beats re-reading.", &["retrieval-practice"]),
    ("drill-spacing", "Reviews are spaced over days, not massed.", &["spacing-effect"]),
    ("drill-interleave", "The weekly plan rotates rounds and topics instead of finishing one topic first.", &["interleaving", "rohrer-taylor-2007-interleaving"]),
    ("drill-deliberate", "After due reviews, the next new drill comes from your weakest topic and is graded on binary criteria at once.", &["deliberate-practice", "effective-feedback"]),
    ("drill-fading", "System design practice goes from a full worked example to faded steps to solving alone.", &["faded-worked-examples", "worked-examples"]),
    ("weekly-calibration", "Each week, compare your own ready rating with your scored drills and mocks, and study where they differ.", &["calibration"]),
    ("drill-fsrs", "FSRS schedules each review from your rating.", &["fsrs-scheduler"]),
    ("binary-rubrics", "Answers are graded on structured, binary criteria, like structured interviews.", &["structured-interviews-predict-performance"]),
    ("star-stories", "Behavioral answers follow STAR, and the story bank needs coverage across competencies.", &["star-method"]),
    ("task-ranking", "Tasks rank by cost of delay over job size (WSJF), tilted toward promotion gaps.", &["wsjf-prioritization"]),
    ("calibrated-plans", "Plans inflate estimates by your measured actual/estimate ratio and leave a 20% buffer.", &["planning-fallacy"]),
    ("evidence-capture", "Record wins as they happen in a brag document; memory fades by review time.", &["brag-document"]),
    ("outcome-metrics", "Every metric answers a question tied to a goal (Goal-Question-Metric).", &["goal-question-metric"]),
    ("salary-range", "Know the market range and your walk-away number before the offer call.", &["salary-negotiation"]),
];

type Result<T> = std::result::Result<T, String>;

// ---------- reading parsed YAML as the script's dicts ----------

fn text(s: &str) -> Canon {
    Canon::Str(s.to_owned())
}

fn map(pairs: Vec<(&str, Canon)>) -> Canon {
    Canon::Map(pairs.into_iter().map(|(k, v)| (text(k), v)).collect())
}

fn list(items: &[String]) -> Canon {
    Canon::List(items.iter().map(|s| text(s)).collect())
}

fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(b) => *b,
        Canon::Int(n) => n.to_string() != "0",
        Canon::Float(f) => *f != 0.0,
        Canon::Str(s) => !s.is_empty(),
        Canon::List(l) => !l.is_empty(),
        Canon::Map(m) => !m.is_empty(),
        Canon::Date(_) | Canon::DateTime(_) => true,
    }
}

/// Python's `str()` for the scalar kinds a research file holds.
fn py_str(value: &Canon) -> Result<String> {
    Ok(match value {
        Canon::Str(s) | Canon::Date(s) => s.clone(),
        Canon::Int(n) => n.to_string(),
        Canon::Bool(b) => if *b { "True" } else { "False" }.to_owned(),
        Canon::Null => "None".to_owned(),
        _ => return Err("a research value that must be text is not".to_owned()),
    })
}

fn pairs<'a>(value: &'a Canon, what: &str) -> Result<&'a [(Canon, Canon)]> {
    match value {
        Canon::Map(m) => Ok(m),
        _ => Err(format!("{what}: not a mapping")),
    }
}

/// `dict.get(key)`.
fn get<'a>(value: &'a Canon, key: &str) -> Result<Option<&'a Canon>> {
    Ok(pairs(value, key)?
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(s) if s == key))
        .map(|(_, v)| v))
}

/// `dict.get(key)` when the value is truthy.
fn some<'a>(value: &'a Canon, key: &str) -> Result<Option<&'a Canon>> {
    Ok(get(value, key)?.filter(|v| truthy(v)))
}

/// `dict[key]`.
fn need<'a>(value: &'a Canon, key: &str) -> Result<&'a Canon> {
    get(value, key)?.ok_or_else(|| format!("missing key '{key}'"))
}

fn or_default(value: &Canon, key: &str, default: Canon) -> Result<Canon> {
    Ok(get(value, key)?.cloned().unwrap_or(default))
}

fn items<'a>(value: &'a Canon, what: &str) -> Result<&'a [Canon]> {
    match value {
        Canon::List(l) => Ok(l),
        _ => Err(format!("{what}: not a list")),
    }
}

/// `for x in dict.get(key, [])`.
fn each<'a>(value: &'a Canon, key: &str) -> Result<&'a [Canon]> {
    get(value, key)?.map_or(Ok(&[]), |v| items(v, key))
}

/// `dict.items()` with text keys.
fn entries(value: &Canon, what: &str) -> Result<Vec<(String, Canon)>> {
    pairs(value, what)?
        .iter()
        .map(|(k, v)| match k {
            Canon::Str(k) => Ok((k.clone(), v.clone())),
            _ => Err(format!("{what}: a key is not text")),
        })
        .collect()
}

/// `dict.get(key) or {}`.
fn sub(value: &Canon, key: &str) -> Result<Canon> {
    Ok(some(value, key)?
        .cloned()
        .unwrap_or_else(|| Canon::Map(Vec::new())))
}

/// A company id or AI policy key, without case, hyphens and spaces.
fn policy_name(name: &str) -> String {
    name.replace(['-', ' '], "").to_lowercase()
}

/// A strict YYYY-MM-DD calendar date; the file's mtime is never a checked date.
fn day(value: Option<&Canon>, place: &str) -> Result<String> {
    let raw = match value.filter(|v| truthy(v)) {
        Some(v) => py_str(v).unwrap_or_default(),
        None => String::new(),
    };
    let day = raw.trim();
    let shaped = day.len() == 10
        && day.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        });
    let real =
        shaped && !day.starts_with("0000") && NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok();
    if real {
        Ok(day.to_owned())
    } else {
        Err(format!(
            "{place}: needs a real YYYY-MM-DD date (fix: set it to the day you opened the sources)"
        ))
    }
}

/// Python's `repr` of a list of text.
fn repr(items: &[String]) -> String {
    let quoted: Vec<String> = items
        .iter()
        .map(|s| {
            let quote = if s.contains('\'') && !s.contains('"') {
                '"'
            } else {
                '\''
            };
            let body = s
                .replace('\\', "\\\\")
                .replace(quote, &format!("\\{quote}"));
            format!("{quote}{body}{quote}")
        })
        .collect();
    format!("[{}]", quoted.join(", "))
}

fn slug(value: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in value.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if gap && !out.is_empty() {
                out.push('-');
            }
            gap = false;
            out.push(c);
        } else {
            gap = true;
        }
    }
    out.truncate(48);
    out
}

/// Every loop step, tip, presence, and remote policy cites its own sources
/// (never the company's whole list).
fn validate(cid: &str, company: &Canon, steps: &HashSet<String>) -> Result<()> {
    if some(company, "sources")?.is_none() {
        return Err(format!(
            "{cid}: no company sources (fix: list the pages you opened)"
        ));
    }
    let walk = items(need(company, "loop")?, "loop")?;
    let mut unknown = Vec::new();
    for entry in walk {
        let step = py_str(need(entry, "step")?)?;
        if !steps.contains(&step) {
            unknown.push(step);
        }
    }
    if !unknown.is_empty() {
        return Err(format!("{cid}: uses unknown steps {}", repr(&unknown)));
    }
    for entry in walk {
        if some(entry, "sources")?.is_none() {
            let step = py_str(need(entry, "step")?)?;
            return Err(format!("{cid}: loop step {step} has no sources (fix: list the source URLs that back this step)"));
        }
    }
    for tip in each(company, "company_tips")? {
        if !matches!(tip, Canon::Map(_)) || some(tip, "sources")?.is_none() {
            return Err(format!(
                "{cid}: each company tip must be a {{text, sources}} mapping with its own sources"
            ));
        }
    }
    let mut keys = vec!["remote_policy".to_owned()];
    keys.extend(
        entries(company, cid)?
            .into_iter()
            .map(|(k, _)| k)
            .filter(|k| k.ends_with("_presence")),
    );
    for key in keys {
        if let Some(value) = some(company, &key)? {
            if some(value, "sources")?.is_none() {
                return Err(format!("{cid}: {key} has no sources"));
            }
        }
    }
    Ok(())
}

// ---------- sources ----------

struct Source {
    checked: String,
    title: Canon,
    url: String,
    kind: String,
}

struct Sources {
    by_url: HashMap<String, String>,
    by_id: HashMap<String, Source>,
    /// The checked date a source without its own date takes.
    checked: String,
    /// Base source ids: a batch file never changes them.
    frozen: HashSet<String>,
    /// Hosts that mark a base source official.
    base_hosts: Vec<String>,
    /// Hosts that mark a batch source official.
    all_hosts: Vec<String>,
}

impl Sources {
    /// The id of one cited source, made on its first use.
    fn id(&mut self, source: &Canon) -> Result<String> {
        let url = match need(source, "url")? {
            Canon::Str(s) => s.trim().to_owned(),
            _ => return Err("a source url is not text".to_owned()),
        };
        let checked = match some(source, "checked")? {
            Some(v) => day(Some(v), &format!("source {url} checked"))?,
            None => self.checked.clone(),
        };
        if let Some(key) = self.by_url.get(&url) {
            let key = key.clone();
            if !self.frozen.contains(&key) {
                if let Some(entry) = self.by_id.get_mut(&key) {
                    if checked > entry.checked {
                        entry.checked = checked;
                    }
                }
            }
            return Ok(key);
        }
        let rest = url
            .strip_prefix("https://")
            .or_else(|| url.strip_prefix("http://"));
        let rest = rest.map_or(url.as_str(), |r| r.strip_prefix("www.").unwrap_or(r));
        let host = rest.split('/').next().unwrap_or_default().to_owned();
        let title = get(source, "title")?;
        let named = match title {
            Some(v) => py_str(v)?,
            None => String::new(),
        };
        let first = host.split('.').next().unwrap_or_default();
        let mut base = slug(&format!("{first}-{named}"));
        base.truncate(40);
        if base.is_empty() {
            base = slug(&host);
        }
        let mut key = base.clone();
        let mut n = 2;
        while self.by_id.contains_key(&key) {
            key = format!("{base}-{n}");
            n += 1;
        }
        let hosts = if self.frozen.is_empty() {
            &self.base_hosts
        } else {
            &self.all_hosts
        };
        let official = hosts.iter().any(|w| host.contains(w.as_str()));
        let entry = Source {
            checked,
            title: title.cloned().unwrap_or_else(|| text(&host)),
            url: url.clone(),
            kind: if official { "official" } else { "guide" }.to_owned(),
        };
        self.by_id.insert(key.clone(), entry);
        self.by_url.insert(url, key.clone());
        Ok(key)
    }

    fn ids(&mut self, sources: &[Canon]) -> Result<Vec<String>> {
        sources.iter().map(|s| self.id(s)).collect()
    }

    /// The `sources:` mapping of one file, sorted by id.
    fn table(&self, frozen: bool) -> Vec<(Canon, Canon)> {
        let mut keys: Vec<&String> = self
            .by_id
            .keys()
            .filter(|k| self.frozen.contains(*k) == frozen)
            .collect();
        keys.sort();
        keys.into_iter()
            .map(|key| {
                let s = &self.by_id[key];
                let row = map(vec![
                    ("checked", text(&s.checked)),
                    ("title", s.title.clone()),
                    ("url", text(&s.url)),
                    ("kind", text(&s.kind)),
                ]);
                (text(key), row)
            })
            .collect()
    }
}

// ---------- the run ----------

fn load(path: &Path) -> Result<Canon> {
    let name = path.display();
    let raw = fs::read_to_string(path).map_err(|e| format!("{name}: {e}"))?;
    yaml_read(&raw).map_err(|e| format!("{name}: {e}"))
}

/// `yaml.safe_load(...) or {}`.
fn load_or_empty(path: &Path) -> Result<Canon> {
    let value = load(path)?;
    Ok(if truthy(&value) {
        value
    } else {
        Canon::Map(Vec::new())
    })
}

/// The research batch files with this prefix, by name.
fn batches(folder: &Path, prefix: &str) -> Result<Vec<(String, PathBuf)>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(prefix) && name.ends_with(".yaml") {
            found.push((name, entry.path()));
        }
    }
    found.sort();
    Ok(found)
}

fn dump(header: &str, value: &Canon, ascii: bool) -> Result<String> {
    let body = if ascii {
        pyyaml::safe_dump_ascii_width(value, WIDTH)
    } else {
        pyyaml::safe_dump_width(value, WIDTH)
    };
    body.map(|body| format!("{header}{body}"))
        .ok_or_else(|| "a research value has no exact YAML form".to_owned())
}

/// Writes each shared list once as `&idNNN` and then as `*idNNN`, as PyYAML
/// does for a list one mapping holds more than once.
fn anchor(mut yaml: String, shared: &[Vec<String>]) -> Result<String> {
    for (index, ids) in shared.iter().enumerate() {
        let name = format!("id{:03}", index + 1);
        let marker = format!("- {SHARED}{index}{SHARED}\n");
        let mut first = true;
        while let Some(at) = yaml.find(&marker) {
            let head = yaml[..at].trim_end_matches(' ');
            let indent = at - head.len();
            let start = head.len() - usize::from(head.ends_with('\n'));
            let value = if !first {
                format!(" *{name}\n")
            } else if ids.is_empty() {
                format!(" &{name} []\n")
            } else {
                let mut block = format!(" &{name}\n");
                for line in dump("", &list(ids), false)?.lines() {
                    block.push_str(&" ".repeat(indent));
                    block.push_str(line);
                    block.push('\n');
                }
                block
            };
            first = false;
            yaml.replace_range(start..at + marker.len(), &value);
        }
    }
    if yaml.contains(SHARED) {
        return Err("a research value holds a reserved private-use character".to_owned());
    }
    Ok(yaml)
}

struct Outputs {
    /// In the order they are written; None removes the file.
    files: Vec<(PathBuf, Option<String>)>,
    summary: String,
}

fn build(root: &Path) -> Result<Outputs> {
    let knowledge = root.join("knowledge");
    let research = knowledge.join("research");
    let base_file = load(&research.join("interview-research.yaml"))?;
    // Extra company research files add companies; the base file owns steps and claims.
    let base_checked = day(
        get(&sub(&base_file, "meta")?, "researched_on")?,
        "interview-research.yaml meta.researched_on",
    )?;
    let steps = entries(need(&base_file, "steps")?, "steps")?;
    let step_ids: HashSet<String> = steps.iter().map(|(k, _)| k.clone()).collect();
    let mut companies = entries(need(&base_file, "companies")?, "companies")?;
    let base_companies: HashSet<String> = companies.iter().map(|(k, _)| k.clone()).collect();
    let mut company_checked: HashMap<String, String> = companies
        .iter()
        .map(|(k, _)| (k.clone(), base_checked.clone()))
        .collect();
    for (cid, company) in &companies {
        validate(cid, company, &step_ids)?;
    }
    let mut base_hosts: Vec<String> = base_companies.iter().cloned().collect();
    base_hosts.push("sec.gov".to_owned());
    let mut all_hosts = base_hosts.clone();
    for (name, path) in batches(&research, "interview-research-")? {
        let more = load_or_empty(&path)?;
        let meta = sub(&more, "meta")?;
        if let Some(hosts) = some(&meta, "official_hosts")? {
            for host in items(hosts, "official_hosts")? {
                all_hosts.push(py_str(host)?);
            }
        }
        let extra_checked = day(
            get(&meta, "researched_on")?,
            &format!("{name} meta.researched_on"),
        )?;
        for (cid, company) in entries(&sub(&more, "companies")?, "companies")? {
            if some(&company, "loop")?.is_none() {
                println!("skipped {cid}: no verified interview steps in {name}");
                continue;
            }
            if company_checked.contains_key(&cid) {
                return Err(format!(
                    "{name}: company {cid} already researched elsewhere"
                ));
            }
            validate(&cid, &company, &step_ids)?;
            let checked = match some(&company, "checked")? {
                Some(v) => day(Some(v), &format!("{cid} checked"))?,
                None => extra_checked.clone(),
            };
            company_checked.insert(cid.clone(), checked);
            companies.push((cid, company));
        }
    }
    let mut sources = Sources {
        by_url: HashMap::new(),
        by_id: HashMap::new(),
        checked: base_checked.clone(),
        frozen: HashSet::new(),
        base_hosts,
        all_hosts,
    };

    let mut files = Vec::new();
    let header = format!("# Generated by {COMMAND} from knowledge/research/interview-research.yaml. Edit the research file, then rerun.\n");
    let mut step_rows = Vec::new();
    let mut shared: Vec<Vec<String>> = Vec::new();
    for (step_id, step) in &steps {
        let ids = sources.ids(each(step, "sources")?)?;
        let tips = items(need(step, "tips")?, "tips")?;
        let traps = items(need(step, "traps")?, "traps")?;
        let cited = if tips.is_empty() && traps.is_empty() {
            list(&ids)
        } else {
            shared.push(ids.clone());
            Canon::List(vec![text(&format!("{SHARED}{}{SHARED}", shared.len() - 1))])
        };
        let cite = |rows: &[Canon]| {
            Canon::List(
                rows.iter()
                    .map(|t| map(vec![("text", t.clone()), ("sources", cited.clone())]))
                    .collect(),
            )
        };
        let prep = tips
            .iter()
            .take(2)
            .map(|t| Ok(text(&format!("You practiced this: {}", py_str(t)?))))
            .collect::<Result<Vec<_>>>()?;
        let row = map(vec![
            ("name", need(step, "name")?.clone()),
            ("description", need(step, "description")?.clone()),
            ("evaluated", need(step, "evaluated")?.clone()),
            (
                "typical_minutes",
                or_default(step, "typical_minutes", text("varies"))?,
            ),
            ("tips", cite(tips)),
            ("traps", cite(traps)),
            ("prep", Canon::List(prep)),
            ("sources", cited.clone()),
        ]);
        step_rows.push((text(step_id), row));
    }
    let steps_yaml = dump(&header, &map(vec![("steps", Canon::Map(step_rows))]), false)?;
    files.push((
        knowledge.join("interview/steps.yaml"),
        Some(anchor(steps_yaml, &shared)?),
    ));

    let ai_file = research.join("ai-policy-research.yaml");
    let ai = if ai_file.exists() {
        load_or_empty(&ai_file)?
    } else {
        Canon::Map(Vec::new())
    };
    let base_policies: HashMap<String, Canon> = entries(&sub(&ai, "ai_policy")?, "ai_policy")?
        .into_iter()
        .collect();
    // Batch rules only reach batch companies: a base company file never changes.
    let mut ai_policies = base_policies.clone();
    for (_, path) in batches(&research, "ai-policy-research-")? {
        let more = load_or_empty(&path)?;
        for (cid, policy) in entries(&sub(&more, "ai_policy")?, "ai_policy")? {
            ai_policies.entry(cid).or_insert(policy);
        }
    }

    let write_company = |sources: &mut Sources,
                         cid: &str,
                         c: &Canon|
     -> Result<(PathBuf, Option<String>)> {
        if cid.contains('/') || cid.contains('\0') {
            return Err(format!("{cid}: a company id cannot hold a path"));
        }
        sources.checked = company_checked
            .get(cid)
            .cloned()
            .unwrap_or_else(|| base_checked.clone());
        let ids = sources.ids(each(c, "sources")?)?;
        let mut out = vec![
            ("id", text(cid)),
            ("name", need(c, "name")?.clone()),
            ("careers_url", or_default(c, "careers_url", text(""))?),
            ("checked", text(&sources.checked)),
        ];
        if let Some(aliases) = some(c, "aliases")? {
            let named = matches!(aliases, Canon::List(l) if l.iter().all(|a| matches!(a, Canon::Str(s) if !s.trim().is_empty())));
            if !named {
                return Err(format!("invalid aliases for {cid}"));
            }
            out.push(("aliases", aliases.clone()));
        }
        // Batch research files name this key after a place.
        let presence = match some(c, "local_presence")? {
            Some(v) => Some(v.clone()),
            None => entries(c, cid)?
                .into_iter()
                .find(|(k, _)| k.ends_with("_presence"))
                .map(|(_, v)| v)
                .filter(truthy),
        };
        if let Some(tp) = presence {
            let value = or_default(&tp, "value", Canon::Null)?;
            let note = or_default(&tp, "note", text(""))?;
            let cited = sources.ids(each(&tp, "sources")?)?;
            out.push((
                "local_presence",
                map(vec![
                    ("value", value),
                    ("note", note),
                    ("sources", list(&cited)),
                ]),
            ));
        }
        if let Some(rp) = some(c, "remote_policy")? {
            let summary = match some(rp, "summary")? {
                Some(v) => v.clone(),
                None => or_default(rp, "text", text(""))?,
            };
            let cited = sources.ids(each(rp, "sources")?)?;
            out.push((
                "remote_policy",
                map(vec![("text", summary), ("sources", list(&cited))]),
            ));
        }
        let mut walk = Vec::new();
        for entry in items(need(c, "loop")?, "loop")? {
            let step = need(entry, "step")?.clone();
            let notes = or_default(entry, "notes", text(""))?;
            let cited = sources.ids(each(entry, "sources")?)?;
            walk.push(map(vec![
                ("step", step),
                ("notes", notes),
                ("sources", list(&cited)),
            ]));
        }
        out.push(("loop", Canon::List(walk)));
        // The sources confirm every round; without it the loop is partial (issue #780).
        if get(c, "complete")? == Some(&Canon::Bool(true)) {
            out.push(("complete", Canon::Bool(true)));
        }
        let mut tips = Vec::new();
        for tip in each(c, "company_tips")? {
            let line = need(tip, "text")?.clone();
            let cited = sources.ids(items(need(tip, "sources")?, "sources")?)?;
            tips.push(map(vec![("text", line), ("sources", list(&cited))]));
        }
        out.push(("company_tips", Canon::List(tips)));
        out.push((
            "values_or_principles",
            or_default(c, "values_or_principles", Canon::List(Vec::new()))?,
        ));
        let base = base_companies.contains(cid);
        let policies = if base { &base_policies } else { &ai_policies };
        // A key matches without case, hyphens or spaces (#785). Two rules for
        // one company stop the import, also when one is empty: picking one could
        // allow AI wrongly.
        let mut keys: Vec<&str> = policies
            .keys()
            .map(|key| key.as_str())
            .filter(|key| policy_name(key) == policy_name(cid))
            .collect();
        keys.sort_unstable();
        if keys.len() > 1 {
            return Err(format!(
                "{cid}: ai_policy keys {} name one company (fix: keep one rule)",
                keys.join(" and ")
            ));
        }
        let policy = keys.first().and_then(|key| policies.get(*key));
        if let Some(pol) = policy.filter(|p| truthy(p)) {
            if let Some(cited) = some(pol, "sources")? {
                if let Some(v) = some(pol, "checked")? {
                    sources.checked = day(Some(v), &format!("{cid} ai_policy checked"))?;
                }
                let allowed = or_default(pol, "allowed", text("unknown"))?;
                let summary = or_default(pol, "summary", text(""))?;
                let rounds = or_default(pol, "rounds", Canon::Map(Vec::new()))?;
                let checked = text(&sources.checked);
                let cited = sources.ids(items(cited, "sources")?)?;
                out.push((
                    "ai_policy",
                    map(vec![
                        ("allowed", allowed),
                        ("summary", summary),
                        ("rounds", rounds),
                        ("checked", checked),
                        ("sources", list(&cited)),
                    ]),
                ));
            }
        }
        out.push(("sources", list(&ids)));
        let folder = if base { "companies" } else { "companies-extra" };
        Ok((
            knowledge.join(folder).join(format!("{cid}.yaml")),
            Some(dump(&header, &map(out), false)?),
        ))
    };

    let (base, extra): (Vec<_>, Vec<_>) = companies
        .iter()
        .partition(|(cid, _)| base_companies.contains(cid));
    for (cid, company) in base {
        files.push(write_company(&mut sources, cid, company)?);
    }
    let mut claims: Vec<(Canon, Canon)> = Vec::new();
    let mut claim_ids: HashMap<String, Vec<String>> = HashMap::new();
    for claim in items(need(&base_file, "claims")?, "claims")? {
        let id = py_str(need(claim, "claim_id")?)?;
        let ids = sources.ids(items(need(claim, "sources")?, "sources")?)?;
        careerbrew_vault::canon::insert(&mut claims, text(&id), list(&ids));
        claim_ids.insert(id, ids);
    }
    sources.checked = match get(&sub(&ai, "meta")?, "checked")? {
        Some(v) => py_str(v)?,
        None => base_checked.clone(),
    };
    let mut patterns = Vec::new();
    for pattern in each(&ai, "shared_patterns")? {
        if let Some(cited) = some(pattern, "sources")? {
            let line = need(pattern, "text")?.clone();
            let ids = sources.ids(items(cited, "sources")?)?;
            patterns.push(map(vec![("text", line), ("sources", list(&ids))]));
        }
    }
    for (id, title, url, kind) in EXTRA_SOURCES {
        let entry = Source {
            checked: base_checked.clone(),
            title: text(title),
            url: (*url).to_owned(),
            kind: (*kind).to_owned(),
        };
        sources.by_id.insert((*id).to_owned(), entry);
    }
    if let Some(study) = some(&base_file, "study_sources")? {
        for (id, source) in entries(study, "study_sources")? {
            let entry = Source {
                checked: day(get(&source, "checked")?, &format!("{id} checked"))?,
                title: need(&source, "title")?.clone(),
                url: py_str(need(&source, "url")?)?,
                kind: "research".to_owned(),
            };
            if sources.by_id.insert(id.clone(), entry).is_some() {
                return Err(format!("duplicate study source {id}"));
            }
        }
    }
    sources.frozen = sources.by_id.keys().cloned().collect();
    for (cid, company) in extra {
        files.push(write_company(&mut sources, cid, company)?);
    }
    let known: HashSet<String> = companies.iter().map(|(cid, _)| policy_name(cid)).collect();
    let mut unknown: Vec<&String> = ai_policies
        .keys()
        .filter(|key| !known.contains(&policy_name(key)))
        .collect();
    unknown.sort();
    for key in unknown {
        println!("skipped ai_policy {key}: no imported company has this name (fix: use the company's id as the key)");
    }
    let rules: Vec<Canon> = RULES
        .iter()
        .map(|(id, line, refs)| {
            let mut ids = Vec::new();
            for r in *refs {
                match claim_ids.get(*r) {
                    Some(found) => ids.extend(found.iter().cloned()),
                    None => ids.push((*r).to_owned()),
                }
            }
            ids.sort();
            ids.dedup();
            map(vec![
                ("id", text(id)),
                ("text", text(line)),
                ("sources", list(&ids)),
            ])
        })
        .collect();
    let summary = format!(
        "sources {}, steps {}, companies {}, rules {}",
        sources.by_id.len(),
        steps.len(),
        companies.len(),
        rules.len()
    );
    let strategy = map(vec![
        ("rules", Canon::List(rules)),
        ("claims", Canon::Map(claims)),
        ("ai_shared_patterns", Canon::List(patterns)),
    ]);
    files.push((
        knowledge.join("strategy.yaml"),
        Some(dump(
            &format!("# Strategy rules careerbrew applies, each with its sources. Generated by {COMMAND}.\n"),
            &strategy,
            true,
        )?),
    ));
    files.push((
        knowledge.join("sources.yaml"),
        Some(dump(
            &format!("# Every public source careerbrew cites. Generated by {COMMAND}; checked by cargo xtask check-sources.\n"),
            &map(vec![("sources", Canon::Map(sources.table(true)))]),
            false,
        )?),
    ));
    let only_batch = sources.table(false);
    let extra_yaml = if only_batch.is_empty() {
        None
    } else {
        Some(dump(
            &format!("# Sources only the batch research files cite. Generated by {COMMAND}.\n"),
            &map(vec![("sources", Canon::Map(only_batch))]),
            false,
        )?)
    };
    files.push((knowledge.join("sources-extra.yaml"), extra_yaml));
    Ok(Outputs { files, summary })
}

/// Replace `path` in one rename. An old file keeps its mode, as the script's
/// write in place did, and the temporary file has that mode before it has text.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let old = match fs::metadata(path) {
        Ok(found) => Some(found.permissions()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = atomic::tmp_for(path);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    if old.is_some() {
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    let done = old
        .map_or(Ok(()), |mode| file.set_permissions(mode))
        .and_then(|()| file.write_all(bytes))
        .and_then(|()| fs::rename(&tmp, path));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

fn apply(root: &Path, files: &[(PathBuf, Option<String>)]) -> io::Result<()> {
    fs::create_dir_all(root.join("knowledge/companies"))?;
    for (path, body) in files {
        match body {
            Some(body) => replace(path, body.as_bytes())?,
            None => match fs::remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            },
        }
    }
    Ok(())
}

/// `import-research [--root DIR]`. The root is this checkout by default, from
/// any folder. Exit 0: written; 1: refused input or a failed write; 2: usage.
pub fn command(args: &[std::ffi::OsString]) -> ExitCode {
    let root = match args {
        [] => Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .map(Path::to_path_buf),
        [flag, dir] if flag == "--root" => Some(PathBuf::from(dir)),
        _ => None,
    };
    let Some(root) = root else {
        eprintln!("usage: {COMMAND} [--root DIR]");
        return ExitCode::from(2);
    };
    let done = build(&root).and_then(|out| {
        apply(&root, &out.files).map_err(|e| format!("import-research: {e}"))?;
        Ok(out.summary)
    });
    match done {
        Ok(summary) => {
            println!("{summary}");
            ExitCode::SUCCESS
        }
        Err(reason) => {
            eprintln!("{reason}");
            ExitCode::FAILURE
        }
    }
}
