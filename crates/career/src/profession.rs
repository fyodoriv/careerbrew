//! The saved profession-switch report as the Job hunt page reads it
//! (`jobs/profession.py`, US-131): the view, and the marks on a sample.
//!
//! The web crate collects job boards, O*NET and exchange rates for both entry points.
//! None means Python answers: a damaged file, or a value Python would read
//! another way or crash on. Every None comes before the first data write.

use crate::career_ops::{company_key, report_files_utf8, tracker_stages_utf8};
use crate::profession_rules::{
    self as rules, commas, general, map, percent, text, Check, Pay, ASK_FIRST, DAY, LEVELS,
};
use careerbrew_projects::python_round;
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const MIN_APPLICATIONS: i64 = 10;
const OFFER_RATE: (f64, f64) = (0.002, 0.02);
const SCREEN_RATE: (f64, f64) = (0.02, 0.10);
const SWITCH: (f64, f64) = (0.25, 0.75);
const WEB_INPUTS: [&str; 4] = ["education", "pay_floor", "current_base", "currency"];
const SHORT_NAMES: [&str; 10] = [
    "Excel",
    "PowerPoint",
    "Azure",
    "Kafka",
    "Spark",
    "Hadoop",
    "Airflow",
    "Photoshop",
    "Illustrator",
    "Kubernetes",
];
const BASES: [&str; 2] = ["base", "total"];

type Pairs = Vec<(Canon, Canon)>;

// ---------- stored values ----------

fn pairs_of(value: &Canon) -> Option<&Pairs> {
    match value {
        Canon::Map(items) => Some(items),
        _ => None,
    }
}

/// `d.get(key)`: the last entry, as `json.loads` keeps it.
fn field<'a>(value: &'a Canon, key: &str) -> Option<&'a Canon> {
    pairs_of(value)?
        .iter()
        .rev()
        .find(|(k, _)| matches!(k, Canon::Str(name) if name == key))
        .map(|(_, v)| v)
}

fn str_of(value: &Canon) -> Option<&str> {
    match value {
        Canon::Str(s) => Some(s),
        _ => None,
    }
}

fn string(value: &Canon, key: &str) -> Option<String> {
    str_of(field(value, key)?).map(str::to_owned)
}

fn int_of(value: &Canon) -> Option<i64> {
    match value {
        Canon::Int(n) => n.to_string().parse().ok(),
        _ => None,
    }
}

/// A finite number of a size that fits a float exactly.
fn number_of(value: &Canon) -> Option<f64> {
    match value {
        Canon::Int(n) => n
            .to_string()
            .parse::<i64>()
            .ok()
            .filter(|n| n.unsigned_abs() < (1 << 52))
            .map(|n| n as f64),
        Canon::Float(f) => (f.is_finite() && f.abs() < 1e15).then_some(*f),
        _ => None,
    }
}

fn list_of(value: &Canon) -> Option<&[Canon]> {
    match value {
        Canon::List(items) => Some(items),
        _ => None,
    }
}

fn strings(value: &Canon) -> Option<Vec<String>> {
    list_of(value)?
        .iter()
        .map(|v| str_of(v).map(str::to_owned))
        .collect()
}

use crate::stored::truthy;
use careerbrew_tutor::casefold;

fn put(items: &mut Pairs, key: &str, value: Canon) {
    match items
        .iter_mut()
        .find(|(k, _)| matches!(k, Canon::Str(name) if name == key))
    {
        Some(slot) => slot.1 = value,
        None => items.push((text(key), value)),
    }
}

fn count(value: usize) -> Canon {
    Canon::Int(value.into())
}

fn int(value: i64) -> Canon {
    Canon::Int(value.into())
}

fn float(value: f64) -> Canon {
    Canon::Float(value)
}

fn level_of(name: &str) -> Option<usize> {
    LEVELS.iter().position(|l| *l == name)
}

/// Each name with its count, in the order of first appearance (`Counter`).
fn counter<'a>(names: impl Iterator<Item = &'a str>) -> Vec<(&'a str, usize)> {
    let mut out: Vec<(&str, usize)> = Vec::new();
    for name in names {
        match out.iter_mut().find(|(have, _)| *have == name) {
            Some(slot) => slot.1 += 1,
            None => out.push((name, 1)),
        }
    }
    out
}

// ---------- one report ----------

#[derive(Clone)]
struct Row {
    id: String,
    meaning: String,
    company: String,
    key: String,
    title: String,
    url: String,
    location: String,
    workplace: String,
    posted: f64,
    open_here: bool,
    why_not: String,
    has_text: bool,
    level: usize,
    quote: String,
    pay: Vec<Pay>,
    tools: Vec<String>,
    label: String,
}

fn row(value: &Canon) -> Option<Row> {
    let education = field(value, "education")?;
    let company_name = string(value, "company")?;
    let pay = list_of(field(value, "pay")?)?
        .iter()
        .map(|p| {
            Some(Pay {
                currency: string(p, "currency")?,
                low: int_of(field(p, "low")?)?,
                high: int_of(field(p, "high")?)?,
                region: string(p, "region").filter(|t| !rules::reads_apart(t))?,
                basis: string(p, "basis")?,
                quote: string(p, "quote")?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let level = usize::try_from(int_of(field(education, "level")?)?).ok()?;
    Some(Row {
        id: string(value, "id")?,
        meaning: string(value, "meaning")?,
        key: company_key(&company_name),
        company: company_name,
        title: string(value, "title").filter(|t| !rules::places_differ(t))?,
        url: string(value, "url")?,
        location: string(value, "location").filter(|t| !rules::reads_apart(t))?,
        workplace: string(value, "workplace")?,
        posted: match field(value, "posted_ms")? {
            Canon::Null => 0.0,
            other => number_of(other)?,
        },
        open_here: truthy(field(value, "open_here")?),
        why_not: string(value, "why_not")?,
        has_text: truthy(field(value, "has_text")?),
        level: (level < LEVELS.len()).then_some(level)?,
        quote: string(education, "quote")?,
        pay,
        tools: strings(field(value, "tools")?)?,
        label: match field(value, "label") {
            None => String::new(),
            Some(label) => str_of(label)?.to_owned(),
        },
    })
}

struct Meaning {
    stored: Pairs,
    name: String,
    titles: Vec<String>,
    soc: String,
    slug: String,
}

struct Report {
    stored: Pairs,
    id: String,
    at: String,
    now_ms: f64,
    from: String,
    to: String,
    country: String,
    place: String,
    from_soc: String,
    meanings: Vec<Meaning>,
    me: Canon,
    rows: Vec<Row>,
    /// Each rule with its sample, in stored order.
    samples: Vec<(String, Vec<Row>)>,
}

/// `at` as `datetime.fromisoformat` reads it, with an offset.
fn instant(at: &str) -> Option<chrono::DateTime<chrono::FixedOffset>> {
    careerbrew_vault::clock::aware_at(at)
}

fn report(value: Canon) -> Option<Report> {
    let stored = pairs_of(&value)?.clone();
    if !crate::stored::unique(&stored) {
        return None;
    }
    let question = field(&value, "question")?;
    let at = string(&value, "at")?;
    let now = instant(&at)?;
    let country = string(question, "country")?;
    rules::country_name(&country)?;
    let meanings = list_of(field(question, "meanings")?)?
        .iter()
        .map(|m| {
            Some(Meaning {
                stored: pairs_of(m)?.clone(),
                name: string(m, "name")?,
                titles: strings(field(m, "titles")?)?,
                soc: string(m, "soc")?,
                slug: string(m, "slug")?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let rows = list_of(field(&value, "rows")?)?
        .iter()
        .map(row)
        .collect::<Option<Vec<_>>>()?;
    let samples = pairs_of(field(&value, "samples")?)?
        .iter()
        .map(|(rule, rows)| {
            // Python reads `r["label"]` of every sample row.
            let rows = list_of(rows)?
                .iter()
                .map(|r| field(r, "label").and_then(|_| row(r)))
                .collect::<Option<Vec<_>>>()?;
            Some((str_of(rule)?.to_owned(), rows))
        })
        .collect::<Option<Vec<_>>>()?;
    let me = field(&value, "private")?.clone();
    pairs_of(&me)?;
    // Python indexes both: a report without one is not an empty one.
    field(&value, "rates")?;
    let occupations = pairs_of(field(&value, "occupations")?)?;
    if occupations.iter().any(|(_, o)| pairs_of(o).is_none()) {
        return None;
    }
    Some(Report {
        id: string(&value, "id")?,
        now_ms: now.timestamp_micros() as f64 / 1000.0,
        at,
        from: string(question, "from")?,
        to: string(question, "to")?,
        place: string(question, "place")?,
        from_soc: string(question, "from_soc")?,
        country,
        meanings,
        me,
        rows,
        samples,
        stored,
    })
}

// ---------- which rows ----------

/// One row per company, the newest first.
fn companies<'a>(rows: &[&'a Row]) -> Vec<&'a Row> {
    let mut newest = rows.to_vec();
    newest.sort_by(|a, b| b.posted.total_cmp(&a.posted).then_with(|| a.id.cmp(&b.id)));
    newest.reverse();
    keep_last(newest, |r| r.key.clone())
}

/// A dict built from `rows`: keys in first-seen order, the last value of each.
fn keep_last(rows: Vec<&Row>, key: impl Fn(&Row) -> String) -> Vec<&Row> {
    let mut at = BTreeMap::new();
    let mut out: Vec<&Row> = Vec::new();
    for row in rows {
        let slot = *at.entry(key(row)).or_insert(out.len());
        if slot == out.len() {
            out.push(row);
        } else {
            out[slot] = row;
        }
    }
    out
}

fn version_rank(row: &Row, country: &str) -> (bool, bool, bool) {
    let own = rules::currency_of(country);
    let here: Vec<&Pay> = BASES
        .iter()
        .filter_map(|basis| rules::pay_here(&row.pay, country, basis))
        .collect();
    (
        here.iter().any(|p| {
            Some(p.currency.as_str()) == own || rules::countries_in(&p.region).contains(country)
        }),
        rules::countries_in(&row.location).contains(country),
        !here.is_empty(),
    )
}

/// One row per job; the version for this country wins.
fn jobs<'a>(rows: &[&'a Row], country: &str) -> Vec<&'a Row> {
    let mut ranked: Vec<((bool, bool, bool), &Row)> = rows
        .iter()
        .map(|r| (version_rank(r, country), *r))
        .collect();
    ranked.sort_by(|(a, x), (b, y)| {
        a.cmp(b)
            .then_with(|| x.posted.total_cmp(&y.posted))
            .then_with(|| x.id.cmp(&y.id))
    });
    keep_last(ranked.into_iter().map(|(_, r)| r).collect(), |r| {
        format!("{}\u{0}{}", r.key, rules::title_key(&r.title))
    })
}

fn ask_jobs<'a>(rows: &'a [Row], country: &str) -> Vec<&'a Row> {
    let marked: Vec<&Row> = rows
        .iter()
        .filter(|r| r.why_not.starts_with(ASK_FIRST))
        .collect();
    jobs(&marked, country)
}

/// One "ask first" job for each company with no open job of this meaning.
fn ask_companies<'a>(rows: &'a [Row], country: &str, meaning: &str, open: &[&Row]) -> Vec<&'a Row> {
    let known: BTreeSet<&str> = open.iter().map(|r| r.key.as_str()).collect();
    let asked: Vec<&Row> = ask_jobs(rows, country)
        .into_iter()
        .filter(|r| r.meaning == meaning && !known.contains(r.key.as_str()))
        .collect();
    companies(&asked)
}

fn rule_rows(report: &Report) -> BTreeMap<String, Vec<&Row>> {
    let (rows, country) = (&report.rows, report.country.as_str());
    let open: Vec<&Row> = rows.iter().filter(|r| r.open_here).collect();
    let here = jobs(&open, country);
    let mut out = BTreeMap::new();
    let mut asked = Vec::new();
    for m in &report.meanings {
        let mine: Vec<&Row> = here
            .iter()
            .copied()
            .filter(|r| r.meaning == m.slug)
            .collect();
        out.insert(format!("openings:{}", m.slug), companies(&mine));
    }
    for m in &report.meanings {
        let openings = &out[&format!("openings:{}", m.slug)];
        asked.extend(ask_companies(rows, country, &m.slug, openings));
    }
    let texted: Vec<&Row> = rows.iter().filter(|r| r.has_text).collect();
    let education = jobs(&texted, country);
    let pay = here
        .iter()
        .chain(&asked)
        .copied()
        .filter(|r| {
            BASES
                .iter()
                .any(|basis| rules::pay_here(&r.pay, country, basis).is_some())
        })
        .collect();
    let tools = education
        .iter()
        .copied()
        .filter(|r| !r.tools.is_empty())
        .collect();
    out.insert("ask-first".into(), asked);
    out.insert("education".into(), education);
    out.insert("pay".into(), pay);
    out.insert("tools".into(), tools);
    out
}

/// The rows a person marked wrong, by rule.
fn wrong(report: &Report) -> BTreeMap<String, BTreeSet<String>> {
    let mut out: BTreeMap<String, BTreeSet<String>> = report
        .samples
        .iter()
        .map(|(rule, rows)| {
            let ids = rows
                .iter()
                .filter(|r| r.label == "wrong")
                .map(|r| r.id.clone())
                .collect();
            (rule.clone(), ids)
        })
        .collect();
    let openings: BTreeSet<String> = out
        .iter()
        .filter(|(rule, _)| rule.starts_with("openings:"))
        .flat_map(|(_, ids)| ids.iter().cloned())
        .collect();
    out.insert("openings".into(), openings.clone());
    out.entry("ask-first".into()).or_default();
    for ids in out.values_mut() {
        ids.extend(openings.iter().cloned());
    }
    out
}

// ---------- the arithmetic ----------

/// `convert`: the amount in `to`, or None when a rate is missing.
/// The outer None forwards a rate Python would read another way.
fn convert(amount: f64, currency: &str, to: &str, rates: &Canon) -> Option<Option<f64>> {
    if currency == to {
        return Some(Some(amount));
    }
    match (field(rates, currency), field(rates, to)) {
        (Some(from), Some(into)) => {
            let from = number_of(from).filter(|r| *r != 0.0)?;
            Some(Some(amount / from * number_of(into)?))
        }
        _ => Some(None),
    }
}

/// What the person told careerbrew, as `compute` reads it.
struct Me {
    education: Option<String>,
    floor: Option<f64>,
    currency: Option<String>,
}

fn me(report: &Report) -> Option<Me> {
    let get = |key: &str| field(&report.me, key).filter(|v| truthy(v));
    Some(Me {
        education: match get("education") {
            Some(v) => Some(str_of(v)?.to_owned()),
            None => None,
        },
        floor: match get("pay_floor") {
            Some(v) => Some(number_of(v)?),
            None => None,
        },
        currency: match get("currency") {
            Some(v) => Some(str_of(v)?.to_owned()),
            None => None,
        },
    })
}

fn may_fit(row: &Row, report: &Report, person: &Me) -> Option<bool> {
    if let Some(own) = &person.education {
        if row.has_text && row.level > level_of(own)? {
            return Some(false);
        }
    }
    let country = report.country.as_str();
    let currency = match &person.currency {
        Some(c) => c.as_str(),
        None => rules::currency_of(country)?,
    };
    let top = match rules::pay_here(&row.pay, country, "base") {
        Some(band) => convert(
            band.high as f64,
            &band.currency,
            currency,
            field_or_empty(report, "rates"),
        )?,
        None => None,
    };
    Some(
        !person
            .floor
            .is_some_and(|floor| top.is_some_and(|t| t < floor)),
    )
}

fn field_or_empty<'a>(report: &'a Report, key: &str) -> &'a Canon {
    static EMPTY: Canon = Canon::Null;
    report
        .stored
        .iter()
        .find(|(k, _)| matches!(k, Canon::Str(name) if name == key))
        .map_or(&EMPTY, |(_, v)| v)
}

struct Rate {
    low: f64,
    high: f64,
    from: String,
}

impl Rate {
    fn new(k: i64, n: i64, assumed: (f64, f64)) -> Rate {
        if n >= MIN_APPLICATIONS {
            let (low, high) = rules::wilson(k as f64, n as f64);
            Rate {
                low,
                high,
                from: format!("your {n} past applications"),
            }
        } else {
            Rate {
                low: assumed.0,
                high: assumed.1,
                from: format!("assumption (you have under {MIN_APPLICATIONS} logged applications)"),
            }
        }
    }

    fn canon(&self) -> Canon {
        map(vec![
            ("low", float(self.low)),
            ("high", float(self.high)),
            ("from", text(&self.from)),
        ])
    }
}

#[derive(Clone)]
struct Side {
    postings: Option<usize>,
    low: Option<i64>,
    median: Option<i64>,
    note: String,
    high: Option<i64>,
    current: Option<i64>,
    change: Option<f64>,
}

impl Side {
    fn canon(&self) -> Canon {
        let number = |v: Option<i64>| v.map_or(Canon::Null, int);
        map(vec![
            ("postings", self.postings.map_or(Canon::Null, count)),
            ("low", number(self.low)),
            ("median", number(self.median)),
            ("note", text(&self.note)),
            ("high", number(self.high)),
            ("current", number(self.current)),
            ("change_pct", self.change.map_or(Canon::Null, float)),
        ])
    }
}

struct PayFacts {
    currency: String,
    base: Side,
    total: Side,
    floor_share: Option<(f64, f64)>,
}

/// Python's `leans_on`: the note for a middle pay that rests on one employer.
fn leans_on(middles: &[(String, f64)]) -> String {
    let names: BTreeSet<&str> = middles.iter().map(|(c, _)| c.as_str()).collect();
    if names.len() == 1 {
        return format!("one employer only: {}", middles[0].0);
    }
    if names.is_empty() {
        return String::new();
    }
    let values: Vec<f64> = middles.iter().map(|(_, v)| *v).collect();
    let full = rules::median(&values);
    let mut best: Option<(&str, f64)> = None;
    for name in &names {
        let rest: Vec<f64> = middles
            .iter()
            .filter(|(c, _)| c != name)
            .map(|(_, v)| *v)
            .collect();
        let without = rules::median(&rest);
        if best.is_none_or(|(_, have)| (without - full).abs() > (have - full).abs()) {
            best = Some((*name, without));
        }
    }
    let Some((name, without)) = best else {
        return String::new();
    };
    let moved = (without / full - 1.0) * 100.0;
    if moved.abs() >= 5.0 {
        format!("without {name}: {}, {moved:+.1}%", rules::whole(without))
    } else {
        String::new()
    }
}

fn pay_facts(rows: &[&Row], report: &Report, person: &Me) -> Option<PayFacts> {
    let country = report.country.as_str();
    let currency = match &person.currency {
        Some(c) => c.clone(),
        None => rules::currency_of(country)?.to_owned(),
    };
    let rates = field_or_empty(report, "rates");
    let mut floor_share = None;
    let mut sides = Vec::new();
    for basis in BASES {
        let mut bands = Vec::new();
        let mut middles = Vec::new();
        for r in rows {
            let Some(band) = rules::pay_here(&r.pay, country, basis) else {
                continue;
            };
            let low = convert(band.low as f64, &band.currency, &currency, rates)?;
            let high = convert(band.high as f64, &band.currency, &currency, rates)?;
            let (Some(low), Some(high)) = (low, high) else {
                continue;
            };
            bands.push((low, high));
            middles.push((r.key.clone(), (low + high) / 2.0));
        }
        let now = match field(&report.me, &format!("current_{basis}")).filter(|v| truthy(v)) {
            Some(value) => {
                let now = number_of(value)?;
                let from = match field(&report.me, &format!("current_{basis}_currency"))
                    .filter(|v| truthy(v))
                {
                    Some(v) => str_of(v)?,
                    None => currency.as_str(),
                };
                convert(now, from, &currency, rates)?
            }
            None => None,
        };
        let values: Vec<f64> = middles.iter().map(|(_, v)| *v).collect();
        let median = (!values.is_empty()).then(|| rules::median(&values));
        let named: BTreeMap<&str, &str> = rows
            .iter()
            .map(|r| (r.key.as_str(), r.company.as_str()))
            .collect();
        let named_middles: Vec<(String, f64)> = middles
            .iter()
            .map(|(key, m)| (named[key.as_str()].to_owned(), *m))
            .collect();
        let nonzero = |v: f64| Some(v.round_ties_even() as i64).filter(|v| *v != 0);
        sides.push(Side {
            postings: Some(bands.len()),
            low: nonzero(bands.iter().map(|b| b.0).reduce(f64::min).unwrap_or(0.0)),
            median: median
                .filter(|m| *m != 0.0)
                .map(|m| m.round_ties_even() as i64),
            note: leans_on(&named_middles),
            high: nonzero(bands.iter().map(|b| b.1).reduce(f64::max).unwrap_or(0.0)),
            current: now
                .filter(|n| *n != 0.0)
                .map(|n| n.round_ties_even() as i64),
            change: match (median.filter(|m| *m != 0.0), now.filter(|n| *n != 0.0)) {
                (Some(median), Some(now)) => Some(python_round((median / now - 1.0) * 100.0, 1)),
                _ => None,
            },
        });
        if basis == "base" && !bands.is_empty() {
            if let Some(floor) = person.floor {
                let n = bands.len() as f64;
                floor_share = Some((
                    bands.iter().filter(|b| b.0 >= floor).count() as f64 / n,
                    bands.iter().filter(|b| b.1 >= floor).count() as f64 / n,
                ));
            }
        }
    }
    let total = sides.pop()?;
    let base = sides.pop()?;
    Some(PayFacts {
        currency,
        base,
        total,
        floor_share,
    })
}

enum Gap {
    Education(String, f64, usize),
    Tool(String, f64, usize),
    Knowledge(String, f64),
}

impl Gap {
    fn canon(&self) -> Canon {
        match self {
            Gap::Education(what, share, of) | Gap::Tool(what, share, of) => map(vec![
                (
                    "kind",
                    text(if matches!(self, Gap::Education(..)) {
                        "education"
                    } else {
                        "tool"
                    }),
                ),
                ("what", text(what)),
                ("share", float(*share)),
                ("of", count(*of)),
            ]),
            Gap::Knowledge(what, points) => map(vec![
                ("kind", text("knowledge")),
                ("what", text(what)),
                ("points", float(*points)),
            ]),
        }
    }

    fn shown(&self) -> Option<String> {
        Some(match self {
            Gap::Education(what, share, of) | Gap::Tool(what, share, of) => {
                format!("{what} ({} of {of} postings)", percent(*share))
            }
            Gap::Knowledge(what, points) => {
                format!("{what} (O*NET importance +{})", general(*points)?)
            }
        })
    }
}

/// `_tool_names`: the spellings of one tool.
fn tool_names(name: &str) -> Vec<String> {
    let trimmed = name.trim_end();
    let base = match trimmed.strip_suffix("software") {
        Some(head) if trimmed == name && head.ends_with(char::is_whitespace) => head,
        _ => name,
    }
    .trim()
    .to_owned();
    let words: Vec<&str> = base.split_whitespace().collect();
    let mut out = vec![base.clone()];
    if let Some(last) = words.last() {
        if words.len() > 2
            && (2..=6).contains(&last.len())
            && last.bytes().all(|b| b.is_ascii_uppercase())
        {
            out.push(words[..words.len() - 1].join(" "));
            out.push((*last).to_owned());
        }
    }
    if words.len() == 2 && SHORT_NAMES.contains(&words[1]) {
        out.push(words[1].to_owned());
    }
    out.retain(|n| n.chars().count() > 1);
    out
}

fn gaps(
    meaning: &Meaning,
    texted: &[&Row],
    report: &Report,
    person: &Me,
    checked: &BTreeSet<&str>,
) -> Option<Vec<Gap>> {
    let own = level_of(person.education.as_deref().unwrap_or("none"))?;
    let mut out = Vec::new();
    if person.education.is_some() && !texted.is_empty() && checked.contains("education") {
        let above = counter(
            texted
                .iter()
                .filter(|r| r.level > own)
                .map(|r| LEVELS[r.level]),
        );
        if !above.is_empty() {
            let total: usize = above.iter().map(|a| a.1).sum();
            let names: Vec<&str> = above.iter().map(|a| a.0).collect();
            out.push(Gap::Education(
                names.join(" or "),
                total as f64 / texted.len() as f64,
                texted.len(),
            ));
        }
    }
    if checked.contains("tools") && !texted.is_empty() {
        let skills = casefold(&strings(field(&report.me, "skills")?)?.join(" | "));
        let misread = wrong(report).remove("tools")?;
        let mut asked = counter(
            texted
                .iter()
                .filter(|r| !misread.contains(&r.id))
                .flat_map(|r| r.tools.iter().map(String::as_str)),
        );
        asked.sort_by_key(|a| std::cmp::Reverse(a.1));
        let mut missing = 0;
        for (tool, n) in asked {
            let mut known = false;
            for name in tool_names(tool) {
                known |= rules::names_skill(&skills, &casefold(&name));
            }
            if !known && missing < 5 {
                missing += 1;
                out.push(Gap::Tool(
                    tool.to_owned(),
                    n as f64 / texted.len() as f64,
                    texted.len(),
                ));
            }
        }
    }
    let occupations = field_or_empty(report, "occupations");
    let here = field(occupations, &report.from_soc).filter(|v| truthy(v));
    let there = field(occupations, &meaning.soc).filter(|v| truthy(v));
    if let (Some(here), Some(there)) = (here, there) {
        let here = field(here, "knowledge")?;
        let mut more = Vec::new();
        for (key, value) in pairs_of(field(there, "knowledge")?)? {
            let key = str_of(key)?;
            let Canon::Float(value) = value else {
                return None;
            };
            let have = match field(here, key) {
                Some(v) => number_of(v)?,
                None => 0.0,
            };
            more.push((value - have, key));
        }
        more.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.cmp(a.1)));
        out.extend(
            more.iter()
                .take(3)
                .filter(|(d, _)| *d >= 1.0)
                .map(|(d, k)| Gap::Knowledge((*k).to_owned(), python_round(*d, 1))),
        );
    }
    Some(out)
}

fn preparation(name: &str, gaps: &[Gap]) -> Option<String> {
    let tools: Vec<&str> = gaps
        .iter()
        .filter_map(|g| match g {
            Gap::Tool(what, ..) => Some(what.as_str()),
            _ => None,
        })
        .take(2)
        .collect();
    let degree = gaps.iter().find_map(|g| match g {
        Gap::Education(what, share, _) => Some((what, *share)),
        _ => None,
    });
    if let Some((what, share)) = degree {
        if share >= 0.5 {
            return Some(format!("Ask one person who hires for this job if experience can replace a {what}. Most postings read here ask for one."));
        }
    }
    if !tools.is_empty() {
        return Some(format!("Build one small public project that uses {}. Postings ask for them and your profile does not list them.", tools.join(" and ")));
    }
    let known = gaps.iter().find_map(|g| match g {
        Gap::Knowledge(what, points) => Some((what, *points)),
        _ => None,
    });
    match known {
        Some((what, points)) if points >= 2.0 => Some(format!("Ask the regulator or one school which licence and program this job needs ({name}). It needs much more {what} than your job now.")),
        Some((what, _)) => Some(format!("Take one short course in {what}. It is the largest knowledge difference between the two jobs.")),
        None => None,
    }
}

#[derive(Clone, Copy)]
struct Estimate {
    low: f64,
    high: f64,
    planned: i64,
    n_low: i64,
    n_high: i64,
    limited: bool,
}

const FORMULA: &str = "1 - (1 - p) ** n";

impl Estimate {
    fn canon(&self) -> Canon {
        map(vec![
            ("label", text("estimate")),
            ("low", float(self.low)),
            ("high", float(self.high)),
            ("planned", int(self.planned)),
            ("n_low", int(self.n_low)),
            ("n_high", int(self.n_high)),
            ("limited_by_jobs", Canon::Bool(self.limited)),
            ("formula", text(FORMULA)),
        ])
    }
}

/// The values behind one verdict that the page's inputs table shows.
#[derive(Default)]
struct Shown {
    offer_low: f64,
    offer_high: f64,
    offer_from: String,
    hours_week: f64,
    weeks: f64,
    hours_application: f64,
    jobs_low: i64,
    jobs_high: i64,
}

struct Verdict {
    name: String,
    openings_text: String,
    pay: PayFacts,
    estimate: Option<Estimate>,
    text: String,
    own: Option<String>,
    read: usize,
    enough: Option<usize>,
    education_checked: bool,
    gaps: Vec<Gap>,
    first_step: String,
    stop_after: Option<i64>,
    state: &'static str,
    shown: Shown,
    pay_status: &'static str,
}

struct Computed {
    canon: Canon,
    verdicts: Vec<Verdict>,
    checks: Vec<(String, Check)>,
    unread: Vec<String>,
    ask_first: Vec<Row>,
}

/// Every number of the report, from the saved rows and labels alone.
fn compute(report: &Report) -> Option<Computed> {
    let person = me(report)?;
    let found = rule_rows(report);
    let mut checks = Vec::new();
    for (rule, rows) in &report.samples {
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        let limit = if rule == "ask-first" {
            f64::INFINITY
        } else if rule == "pay" {
            rules::pay_wrong_limit(rows.len(), person.floor) as f64
        } else {
            rules::WRONG_MAX
        };
        checks.push((
            rule.clone(),
            Check::checked(found.get(rule)?.len(), &labels, limit),
        ));
    }
    let check = |rule: &str| checks.iter().find(|(r, _)| r == rule).map(|(_, c)| c);
    let funnel = field(&report.me, "funnel")?;
    let applied = int_of(field(funnel, "applied")?)?;
    let offer = Rate::new(int_of(field(funnel, "offer")?)?, applied, OFFER_RATE);
    let screen = Rate::new(int_of(field(funnel, "screen")?)?, applied, SCREEN_RATE);
    let wrong = wrong(report);
    let reopened: Vec<&Row> = found["ask-first"]
        .iter()
        .copied()
        .filter(|r| wrong["ask-first"].contains(&r.id))
        .collect();
    let open: Vec<&Row> = report.rows.iter().filter(|r| r.open_here).collect();
    let mut open_jobs: Vec<&Row> = jobs(&open, &report.country)
        .into_iter()
        .filter(|r| !wrong["openings"].contains(&r.id))
        .collect();
    open_jobs.extend(&reopened);
    let checked: BTreeSet<&str> = checks
        .iter()
        .filter(|(_, c)| c.status == "checked")
        .map(|(r, _)| r.as_str())
        .collect();

    let mut verdicts = Vec::new();
    let mut stored = Vec::new();
    for m in &report.meanings {
        let mine: Vec<&Row> = open_jobs
            .iter()
            .copied()
            .filter(|r| r.meaning == m.slug)
            .collect();
        let openings_rule = format!("openings:{}", m.slug);
        let openings = check(&openings_rule)?;
        let texted: Vec<&Row> = found["education"]
            .iter()
            .copied()
            .filter(|r| {
                r.meaning == m.slug && !wrong.get("education").is_some_and(|w| w.contains(&r.id))
            })
            .collect();
        wrong.get("education")?;
        let good: Vec<&Row> = found
            .get(&openings_rule)?
            .iter()
            .copied()
            .filter(|r| !wrong["openings"].contains(&r.id))
            .collect();
        let again: Vec<&Row> = reopened
            .iter()
            .copied()
            .filter(|r| r.meaning == m.slug)
            .collect();
        let ask: Vec<&Row> = ask_companies(&report.rows, &report.country, &m.slug, &good)
            .into_iter()
            .filter(|r| !wrong["ask-first"].contains(&r.id))
            .collect();
        let mut needed = vec![openings_rule.clone()];
        let mine_of = |key: &str| field(&report.me, key);
        let (hours_week, weeks, hours_application) = (
            mine_of("hours_week")?,
            mine_of("weeks")?,
            mine_of("hours_application")?,
        );
        let mut shown = Shown {
            offer_low: offer.low,
            offer_high: offer.high,
            offer_from: offer.from.clone(),
            hours_week: number_of(hours_week)?,
            weeks: number_of(weeks)?,
            hours_application: number_of(hours_application)?,
            ..Shown::default()
        };
        let mut inputs: Vec<(&str, Canon)> = vec![
            ("country", text(&report.country)),
            ("place", text(&report.place)),
            ("hours_week", hours_week.clone()),
            ("weeks", weeks.clone()),
            ("hours_application", hours_application.clone()),
            ("offer_rate_low", float(offer.low)),
            ("offer_rate_high", float(offer.high)),
            ("offer_rate_from", text(&offer.from)),
            ("switch_low", float(SWITCH.0)),
            ("switch_high", float(SWITCH.1)),
            ("switch_from", text("assumption")),
        ];
        let mut shares = Vec::new();
        let own = person.education.clone();
        let enough = match &own {
            Some(own) if !texted.is_empty() => {
                let level = level_of(own)?;
                Some(texted.iter().filter(|r| r.level <= level).count())
            }
            Some(_) => Some(0),
            None => None,
        };
        if let (Some(own), false) = (&own, texted.is_empty()) {
            needed.push("education".into());
            inputs.push(("education", text(own)));
            let share = enough.unwrap_or(0) as f64 / texted.len() as f64;
            shares.push(spread(share, check("education")?));
        }
        let paid: Vec<&Row> = {
            let misread = wrong.get("pay")?;
            mine.iter()
                .copied()
                .filter(|r| !misread.contains(&r.id))
                .collect()
        };
        let mut pay = pay_facts(&paid, report, &person)?;
        let floor = mine_of("pay_floor");
        if rules::needs_pay_check(person.floor, pay.floor_share, check("pay")?.status) {
            needed.push("pay".into());
        }
        if let Some((low, high)) = pay.floor_share {
            inputs.push(("pay_floor", floor?.clone()));
            let check = check("pay")?;
            shares.push((spread(low, check).0, spread(high, check).1));
        }
        let mut waiting = Vec::new();
        let mut stopped = Vec::new();
        for rule in &needed {
            let status = check(rule)?.status;
            if status != "checked" {
                waiting.push(rule.clone());
            }
            if status == "too many wrong"
                && (openings.found > 0 || !again.is_empty() || !ask.is_empty())
            {
                stopped.push(rule.clone());
            }
        }
        let pay_status = if openings.status == "too many wrong" {
            "not shown"
        } else {
            check("pay")?.status
        };
        if pay_status != "checked" {
            for side in [&mut pay.base, &mut pay.total] {
                *side = Side {
                    postings: None,
                    low: None,
                    median: None,
                    note: String::new(),
                    high: None,
                    current: side.current,
                    change: None,
                };
            }
            pay.floor_share = None;
        }
        let read = check("education")?.status == "checked";
        let mut levels = Vec::new();
        if read {
            levels = counter(texted.iter().map(|r| LEVELS[r.level]));
        }
        let openings_text = openings.count_text(again.len(), ask.len());
        use rules::Outlook;
        let outlook;
        let mut estimate = None;
        let said: String;
        if !(openings.found > 0 || !again.is_empty() || !ask.is_empty()) {
            outlook = Outlook::NoOpenings;
            said = format!("{}: no opening found here in the sources read, so there is no estimate. It does not mean that there are no jobs.", m.name);
        } else if !stopped.is_empty() {
            outlook = Outlook::Withheld;
            said = rules::withheld(
                &m.name,
                &stopped,
                (check("pay")?.labelled - check("pay")?.right) as usize,
            );
        } else if !waiting.is_empty() {
            outlook = Outlook::Unchecked;
            said = format!(
                "{}: not checked. Label the samples first: {}.",
                m.name,
                waiting.join(", ")
            );
        } else {
            let here: Vec<&Row> = good.iter().chain(&again).chain(&ask).copied().collect();
            let (_, low_count, high_count, _) = openings.values?;
            let most = high_count + again.len() as i64 + ask.len() as i64;
            let recent = if here.is_empty() {
                0.0
            } else {
                here.iter()
                    .filter(|r| {
                        r.posted != 0.0 && report.now_ms - r.posted <= (30 * DAY * 1000) as f64
                    })
                    .count() as f64
                    / here.len() as f64
            };
            let new = most as f64 * recent * shown.weeks / (52.0 / 12.0);
            let (mut low, mut high) = (1.0, 1.0);
            for (a, b) in &shares {
                low *= a;
                high *= b;
            }
            shown.jobs_low = ((low_count + again.len() as i64) as f64 * low) as i64;
            shown.jobs_high = ((most as f64 + new) * high - 1e-9).ceil() as i64;
            if shown.jobs_high == 0 {
                for r in mine.iter().chain(&ask) {
                    if may_fit(r, report, &person)? {
                        shown.jobs_high = 1;
                        break;
                    }
                }
            }
            inputs.push(("jobs_low", int(shown.jobs_low)));
            inputs.push(("jobs_high", int(shown.jobs_high)));
            let modelled = |key: &str| {
                inputs.iter().any(|(k, v)| {
                    *k == key && !matches!(v, Canon::Str(s) if s.is_empty()) && *v != Canon::Null
                })
            };
            if most == 0 {
                outlook = Outlook::AllRejected;
                said = format!("{}: every sample row was wrong, so no opening counts here. Change the job titles of this meaning and check again.", m.name);
            } else if shown.jobs_high != 0 {
                outlook = Outlook::Estimate;
                if shown.hours_application == 0.0 {
                    return None;
                }
                let planned = (shown.hours_week * shown.weeks / shown.hours_application).floor();
                if !planned.is_finite() || !(0.0..1e12).contains(&planned) || shown.jobs_low < 0 {
                    return None;
                }
                let planned = planned as i64;
                let n_low = planned.min(shown.jobs_low);
                let n_high = planned.min(shown.jobs_high);
                let at_least_one = |p: f64, n: i64| 1.0 - (1.0 - p).powf(n as f64);
                let found = Estimate {
                    low: python_round(at_least_one(offer.low * SWITCH.0, n_low), 3),
                    high: python_round(at_least_one(offer.high * SWITCH.1, n_high), 3),
                    planned,
                    n_low,
                    n_high,
                    limited: n_high < planned || n_low < planned,
                };
                let kind = match report.place.as_str() {
                    "any" => "any workplace",
                    "office" => "in an office",
                    other => other,
                };
                let mut clauses = vec![
                    format!("{}, {kind}", rules::country_name(&report.country)?),
                    format!("within {} weeks", general(shown.weeks)?),
                ];
                if person.education.is_some() && inputs.iter().any(|(k, _)| *k == "education") {
                    clauses
                        .push("counting only jobs that accept the education you have now".into());
                }
                if person.floor.is_some() && inputs.iter().any(|(k, _)| *k == "pay_floor") {
                    clauses.push("posted base pay at or above your floor".into());
                }
                said = if rules::wide(found.low, found.high) {
                    rules::wide_verdict(
                        &m.name,
                        (offer.low, offer.high),
                        (n_low as f64, n_high as f64),
                        SWITCH,
                    )
                } else {
                    format!(
                        "Estimate: {} chance of at least one offer as {} ({}).",
                        rules::range_text(found.low, found.high),
                        m.name,
                        clauses.join("; ")
                    )
                };
                // Python raises here: a condition with no input behind it.
                if m.name.is_empty() || rules::unmodelled(&said.replace(&m.name, ""), modelled) {
                    return None;
                }
                estimate = Some(found);
            } else {
                outlook = Outlook::NoFit;
                let mut limits = Vec::new();
                for (key, words) in [
                    ("education", "the education you have now"),
                    ("pay_floor", "your pay floor"),
                ] {
                    if inputs.iter().any(|(k, _)| *k == key) {
                        limits.push(words);
                    }
                }
                let limits = if limits.is_empty() {
                    "the place you asked for".to_owned()
                } else {
                    limits.join(" and ")
                };
                said = format!(
                    "{}: openings here: {openings_text}, and none fits {limits}.",
                    m.name
                );
            }
        }
        let onet = field(field_or_empty(report, "occupations"), &m.soc)
            .and_then(|o| field(o, "education"))
            .cloned()
            .unwrap_or_else(|| map(Vec::new()));
        let mut found_gaps = gaps(m, &texted, report, &person, &checked)?;
        let mut step = outlook.step(
            preparation(&m.name, &found_gaps),
            person.floor,
            &pay.currency,
            pay.floor_share,
        );
        let mut stop_after = rules::stop_line(screen.low * SWITCH.0, screen.high * SWITCH.1);
        let state = if estimate.is_some() {
            "estimate"
        } else if !stopped.is_empty() {
            "not shown"
        } else if !waiting.is_empty() {
            "not checked"
        } else {
            "no estimate"
        };
        if !stopped.is_empty() {
            found_gaps = Vec::new();
            step = String::new();
            stop_after = None;
        }

        let mut pay_stored = vec![
            ("currency", text(&pay.currency)),
            ("base", pay.base.canon()),
        ];
        if let Some((low, high)) = pay.floor_share {
            pay_stored.push(("floor_share", Canon::List(vec![float(low), float(high)])));
        }
        pay_stored.push(("total", pay.total.canon()));
        pay_stored.push(("status", text(pay_status)));
        let enough_shown = if read { enough } else { None };
        let mut out = m.stored.clone();
        for (key, value) in [
            ("openings", openings.canon()),
            ("openings_text", text(&openings_text)),
            ("pay", map(pay_stored)),
            ("waiting", Canon::List(waiting.iter().map(text).collect())),
            ("stopped", Canon::List(stopped.iter().map(text).collect())),
            ("estimate", estimate.map_or(Canon::Null, |e| e.canon())),
            ("text", text(&said)),
            (
                "education",
                map(vec![
                    (
                        "own",
                        own.as_deref().map_or_else(
                            || mine_of("education").cloned().unwrap_or(Canon::Null),
                            text,
                        ),
                    ),
                    ("read", count(texted.len())),
                    ("enough", enough_shown.map_or(Canon::Null, count)),
                    (
                        "levels",
                        Canon::Map(levels.iter().map(|(l, n)| (text(*l), count(*n))).collect()),
                    ),
                    ("checked", Canon::Bool(read)),
                    ("onet", onet),
                ]),
            ),
            ("inputs", map(inputs.clone())),
            (
                "gaps",
                Canon::List(found_gaps.iter().map(Gap::canon).collect()),
            ),
            ("first_step", text(&step)),
            ("stop_after", stop_after.map_or(Canon::Null, int)),
            ("state", text(state)),
        ] {
            put(&mut out, key, value);
        }
        stored.push(Canon::Map(out));
        verdicts.push(Verdict {
            name: m.name.clone(),
            openings_text,
            pay,
            estimate,
            text: said,
            own,
            read: texted.len(),
            enough: enough_shown,
            education_checked: read,
            gaps: found_gaps,
            first_step: step,
            stop_after,
            state,
            shown,
            pay_status,
        });
    }
    let ask_first: Vec<Row> = ask_jobs(&report.rows, &report.country)
        .into_iter()
        .filter(|r| !wrong["ask-first"].contains(&r.id))
        .cloned()
        .collect();
    let unread = unread(report, &person, ask_first.len())?;
    let canon = map(vec![
        ("verdicts", Canon::List(stored)),
        (
            "checks",
            Canon::Map(checks.iter().map(|(r, c)| (text(r), c.canon())).collect()),
        ),
        ("screen_rate", screen.canon()),
        ("unread", Canon::List(unread.iter().map(text).collect())),
    ]);
    Some(Computed {
        canon,
        verdicts,
        checks,
        unread,
        ask_first,
    })
}

/// A share widened by the wrong-label rate its sample still allows.
fn spread(share: f64, check: &Check) -> (f64, f64) {
    let slack = 1.0 - check.values.map_or(0.0, |v| v.3);
    ((share - slack).max(0.0), (share + slack).min(1.0))
}

fn unread(report: &Report, person: &Me, asked: usize) -> Option<Vec<String>> {
    let rows = &report.rows;
    let boards = list_of(field_or_empty(report, "boards"))?;
    let mut failed = Vec::new();
    for board in boards {
        if truthy(field(board, "error")?) {
            failed.push(string(board, "name")?);
        }
    }
    let mut out = Vec::new();
    if !failed.is_empty() {
        out.push(format!(
            "{} of {} job sources could not be read: {}.",
            failed.len(),
            boards.len(),
            failed[..failed.len().min(12)].join(", ")
        ));
    }
    let silent = rows.iter().filter(|r| !r.has_text).count();
    if silent > 0 {
        out.push(format!("{silent} of {} postings came without their text, so their education and tools are unknown.", rows.len()));
    }
    let texted: Vec<&Row> = rows.iter().filter(|r| r.has_text).collect();
    let read = jobs(&texted, &report.country);
    let biggest = counter(read.iter().map(|r| r.key.as_str()))
        .iter()
        .map(|c| c.1)
        .max();
    if let Some(biggest) = biggest.filter(|b| b * 4 > read.len()) {
        out.push(format!("One company wrote {biggest} of the {} jobs read, so the education and tool shares lean toward it.", read.len()));
    }
    if asked > 0 {
        let words = if asked == 1 {
            "1 job is open here by its label, but its text opens it".to_owned()
        } else {
            format!("{asked} jobs are open here by their label, but their text opens them")
        };
        out.push(format!("{words} to another country only. The low end of a count leaves such a job out and the high end counts it. Ask the employer first."));
    }
    let bare = rows
        .iter()
        .filter(|r| r.pay.iter().any(|p| p.currency.is_empty()))
        .count();
    if bare > 0 {
        out.push(format!("{bare} postings give pay with a bare \"$\". The currency is unknown, so that pay is not used."));
    }
    out.push(if matches!(report.country.as_str(), "CA" | "SE") {
        "The national job bank gives only its first results for each meaning, so the real number of openings can be higher.".into()
    } else {
        "No national job bank was read for this country. The counts come from tech company boards and Hacker News, so they are too low for most other jobs.".into()
    });
    let set = |key: &str| field(&report.me, key).is_some_and(truthy);
    if !set("education") {
        out.push("Your education is not set, so no verdict says if it is enough: careerbrew jobs profession set --set education=bachelor".into());
    }
    let typed_total = set("current_total") && !set("current_total_currency");
    if person.currency.is_none() && (typed_total || set("current_base") || set("pay_floor")) {
        out.push(format!("Your pay has no currency, so it was read as {}: careerbrew jobs profession set --set currency=CAD", rules::currency_of(&report.country)?));
    }
    if !set("pay_floor") {
        out.push("Your pay floor is not set, so no verdict includes pay: careerbrew jobs profession set --set pay_floor=100000".into());
    }
    out.extend(
        [
            "The subject of a degree is not checked, only its level.",
            "A licence or registration that the job needs is not checked. Look at the regulator for this country.",
            "O*NET describes jobs in the United States. It can differ here.",
            "A sample finds wrong rows. It cannot find postings that the search missed.",
            "Months without a posting date count as no new jobs.",
        ]
        .map(str::to_owned),
    );
    Some(out)
}

/// The sentence a person marks right or wrong.
fn claim(rule: &str, row: &Row, country: &str) -> String {
    match rule {
        "education" => format!("needs: {} | \"{}\"", LEVELS[row.level], row.quote),
        "pay" => BASES
            .iter()
            .filter_map(|basis| {
                let p = rules::pay_here(&row.pay, country, basis)?;
                Some(format!(
                    "{basis} pay here: {} to {} {} | \"{}\"",
                    commas(&p.low.to_string()),
                    commas(&p.high.to_string()),
                    p.currency,
                    p.quote
                ))
            })
            .collect::<Vec<_>>()
            .join(" | "),
        "ask-first" => format!(
            "closed to you, another country only | \"{}\"",
            row.why_not.strip_prefix(ASK_FIRST).unwrap_or(&row.why_not)
        ),
        "tools" => format!("asks for: {}", row.tools.join(", ")),
        _ => format!(
            "an opening for {} here, {} | {}",
            rule.split_once(':').map_or("", |(_, slug)| slug),
            if row.workplace.is_empty() {
                "workplace not stated"
            } else {
                &row.workplace
            },
            row.location.chars().take(120).collect::<String>()
        ),
    }
}

// ---------- the page ----------

fn table(title: String, headers: &[&str], rows: Vec<Vec<Canon>>, empty: &str) -> Canon {
    map(vec![
        ("title", text(title)),
        (
            "headers",
            Canon::List(headers.iter().map(|h| text(*h)).collect()),
        ),
        (
            "rows",
            Canon::List(rows.into_iter().map(Canon::List).collect()),
        ),
        ("empty", text(empty)),
    ])
}

fn amount(value: Option<i64>) -> String {
    value
        .filter(|v| *v != 0)
        .map_or_else(|| "-".into(), |v| commas(&v.to_string()))
}

fn link(label: &str, url: &str) -> Canon {
    Canon::List(vec![text(label), text(url)])
}

/// The tables of `runs.profession_switch`, without the sample tables.
fn tables(report: &Report, result: &Computed) -> Option<Vec<Canon>> {
    const EMPTY: &str = "Nothing here.";
    let (mut verdicts, mut meanings, mut pay, mut inputs) = (vec![], vec![], vec![], vec![]);
    for v in &result.verdicts {
        let enough = match (&v.own, v.enough) {
            (Some(_), enough) if v.education_checked => format!(
                "{} of {} postings",
                enough.map_or_else(|| "None".into(), |n| n.to_string()),
                v.read
            ),
            _ => "not checked".into(),
        };
        verdicts.push(vec![
            text(&v.name),
            text(v.estimate.map_or_else(
                || v.state.to_owned(),
                |e| {
                    if rules::wide(e.low, e.high) {
                        "Too uncertain".into()
                    } else {
                        format!("{} (estimate)", rules::range_text(e.low, e.high))
                    }
                },
            )),
            text(&v.openings_text),
            text(&v.text),
        ]);
        let gaps = v
            .gaps
            .iter()
            .map(Gap::shown)
            .collect::<Option<Vec<_>>>()?
            .join("; ");
        let rest = [
            enough,
            if gaps.is_empty() {
                "none found yet".into()
            } else {
                gaps
            },
            v.first_step.clone(),
            v.stop_after.filter(|n| *n != 0).map_or_else(
                || "-".into(),
                |n| format!("{n} applications with no interview"),
            ),
        ];
        let mut row = vec![text(&v.name)];
        row.extend(rest.into_iter().map(|cell| {
            text(if v.state == "not shown" {
                "not shown".into()
            } else {
                cell
            })
        }));
        meanings.push(row);
        for (basis, p) in [("base", &v.pay.base), ("total", &v.pay.total)] {
            let note = if p.note.is_empty() {
                String::new()
            } else {
                format!(" ({})", p.note)
            };
            pay.push(vec![
                text(&v.name),
                text(basis),
                text(&v.pay.currency),
                text(p.postings.map_or_else(|| "-".into(), |n| n.to_string())),
                text(amount(p.low)),
                text(format!("{}{note}", amount(p.median))),
                text(amount(p.high)),
                text(amount(p.current)),
                text(p.change.map_or_else(|| "-".into(), |c| format!("{c:+.1}%"))),
                text(v.pay_status),
            ]);
        }
        if let Some(est) = v.estimate {
            let s = &v.shown;
            let limited = if est.limited {
                format!("; few jobs limit n to {} to {}", est.n_low, est.n_high)
            } else {
                String::new()
            };
            inputs.push(vec![
                text(&v.name),
                text(format!(
                    "{:.1}% to {:.1}% ({})",
                    s.offer_low * 100.0,
                    s.offer_high * 100.0,
                    s.offer_from
                )),
                text(format!(
                    "{} to {} (assumption)",
                    general(SWITCH.0)?,
                    general(SWITCH.1)?
                )),
                text(format!(
                    "{} ({} h x {} weeks / {} h)",
                    est.planned,
                    general(s.hours_week)?,
                    general(s.weeks)?,
                    general(s.hours_application)?
                )),
                text(format!("{} to {}", s.jobs_low, s.jobs_high)),
                text(if rules::wide(est.low, est.high) {
                    format!(
                        "{FORMULA}{limited} = {}",
                        rules::range_text(est.low, est.high)
                    )
                } else {
                    format!("{FORMULA}{limited}")
                }),
            ]);
        }
    }
    let mut out = vec![
        table(
            format!(
                "{} to {}: the verdicts ({}, {})",
                report.from, report.to, report.country, report.place
            ),
            &[
                "Meaning",
                "Chance of one offer",
                "Companies hiring now",
                "Verdict",
            ],
            verdicts,
            EMPTY,
        ),
        table(
            "What you have, what is missing, and the next step".into(),
            &[
                "Meaning",
                "Education enough",
                "Gaps",
                "First step",
                "Change course after",
            ],
            meanings,
            EMPTY,
        ),
        table(
            "Posted yearly pay against yours".into(),
            &[
                "Meaning", "Kind", "Currency", "Postings", "Lowest", "Middle", "Highest",
                "You now", "Change", "Sample",
            ],
            pay,
            EMPTY,
        ),
        table(
            "The inputs behind each estimate".into(),
            &[
                "Meaning",
                "Offer rate per application",
                "Switch factor",
                "Applications (n)",
                "Jobs you fit",
                "Formula",
            ],
            inputs,
            "No estimate yet: label the samples first.",
        ),
    ];
    if !result.ask_first.is_empty() {
        out.push(table(
            "Ask first: the label says here, the text says another country".into(),
            &["Company", "Title", "Label", "Text"],
            result
                .ask_first
                .iter()
                .map(|r| {
                    vec![
                        link(&r.company, &r.url),
                        text(&r.title),
                        text(&r.location),
                        text(r.why_not.strip_prefix(ASK_FIRST).unwrap_or(&r.why_not)),
                    ]
                })
                .collect(),
            EMPTY,
        ));
    }
    out.push(table(
        "Not read or not checked".into(),
        &["What"],
        result.unread.iter().map(|u| vec![text(u)]).collect(),
        EMPTY,
    ));
    let sources = list_of(field_or_empty(report, "sources"))?
        .iter()
        .map(|s| {
            Some(vec![
                link(&string(s, "name")?, &string(s, "url")?),
                text(string(s, "terms")?),
            ])
        })
        .collect::<Option<Vec<_>>>()?;
    out.push(table(
        "Sources and their terms".into(),
        &["Source", "Terms"],
        sources,
        EMPTY,
    ));
    Some(out)
}

fn page(report: &Report, result: &Computed) -> Option<Canon> {
    let meanings = report
        .meanings
        .iter()
        .map(|m| {
            let soc = if m.soc.is_empty() {
                String::new()
            } else {
                format!("@{}", m.soc)
            };
            text(format!("{}={}{soc}", m.name, m.titles.join(",")))
        })
        .collect();
    let verdicts = result
        .verdicts
        .iter()
        .map(|v| {
            map(vec![
                ("name", text(&v.name)),
                ("text", text(&v.text)),
                ("first_step", text(&v.first_step)),
                ("stop_after", v.stop_after.map_or(Canon::Null, int)),
                ("state", text(v.state)),
                (
                    "estimate",
                    v.estimate
                        .filter(|e| !rules::wide(e.low, e.high))
                        .map_or(Canon::Null, |e| text(rules::range_text(e.low, e.high))),
                ),
            ])
        })
        .collect();
    let mut samples = Vec::new();
    for (rule, rows) in &report.samples {
        let (_, check) = result.checks.iter().find(|(r, _)| r == rule)?;
        let rows = rows
            .iter()
            .map(|r| {
                map(vec![
                    ("id", text(&r.id)),
                    ("company", text(&r.company)),
                    ("title", text(&r.title)),
                    ("url", text(&r.url)),
                    ("label", text(&r.label)),
                    ("claim", text(claim(rule, r, &report.country))),
                ])
            })
            .collect();
        samples.push(map(vec![
            ("rule", text(rule)),
            ("status", text(check.status)),
            ("right", int(check.right)),
            ("labelled", int(check.labelled)),
            ("rows", Canon::List(rows)),
        ]));
    }
    Some(map(vec![
        ("id", text(&report.id)),
        ("at", text(&report.at)),
        (
            "question",
            map(vec![
                ("from", text(&report.from)),
                ("to", text(&report.to)),
                ("country", text(&report.country)),
                ("place", text(&report.place)),
                ("meanings", Canon::List(meanings)),
            ]),
        ),
        ("verdicts", Canon::List(verdicts)),
        ("tables", Canon::List(tables(report, result)?)),
        ("samples", Canon::List(samples)),
    ]))
}

// ---------- the command line ----------

/// One sample row as `jobs profession label` prints it.
pub struct SampleRow {
    pub id: String,
    pub company: String,
    pub title: String,
    pub url: String,
    pub claim: String,
}

/// One keyword rule with its sample.
pub struct Sampled {
    pub rule: String,
    pub sampled: i64,
    pub labelled: i64,
    pub right: i64,
    pub checked: bool,
    pub rows: Vec<SampleRow>,
}

/// A saved report as `careerbrew jobs profession` prints it.
pub struct Printed {
    pub id: String,
    /// What `--json` prints: id, at, question, result and sources.
    pub document: Canon,
    pub verdicts: Vec<String>,
    pub board_source: Option<String>,
    /// The tables of `runs.profession_switch`, sample tables last.
    pub tables: Vec<Canon>,
    pub samples: Vec<Sampled>,
    pub rows: usize,
    pub boards: usize,
}

pub enum Loaded {
    /// A `ProfessionError`: there is no report to print.
    Refused(String),
    Report(Box<Printed>),
}

/// `profession.load(reference)`: the newest report, or the one named, with
/// every number computed again. None for a file this cannot read as Python does.
pub fn load(root: &Path, vault: &Context, reference: &str) -> Option<Loaded> {
    let (folder, ids) = saved(root)?;
    let named = ids.iter().position(|id| id == reference);
    if named.is_none() && (reference != "latest" || ids.is_empty()) {
        return Some(Loaded::Refused(if ids.is_empty() {
            "no report yet: careerbrew jobs profession check --from <job> --to <job> --country CA"
                .into()
        } else {
            "no such report".into()
        }));
    }
    let mut reports = all_reports(vault, &folder, &ids)?;
    let report = reports.swap_remove(named.or_else(|| latest(&reports))?);
    printed(&report).map(|p| Loaded::Report(Box::new(p)))
}

/// Every saved report loads and prints.
pub fn all_load(root: &Path, vault: &Context) -> bool {
    // `saved` makes the folder, and this check writes nothing.
    if !root.join("jobs/profession").exists() {
        return true;
    }
    saved(root)
        .and_then(|(folder, ids)| all_reports(vault, &folder, &ids))
        .is_some_and(|reports| reports.iter().all(|report| printed(report).is_some()))
}

fn printed(report: &Report) -> Option<Printed> {
    let result = compute(report)?;
    let stored = |key: &str| crate::stored::get(&report.stored, key).cloned();
    let document = map(vec![
        ("id", text(&report.id)),
        ("at", text(&report.at)),
        ("question", stored("question")?),
        ("result", result.canon.clone()),
        ("sources", stored("sources")?),
    ]);
    let mut shown = tables(report, &result)?;
    let mut samples = Vec::new();
    for (rule, rows) in &report.samples {
        let (_, check) = result.checks.iter().find(|(r, _)| r == rule)?;
        let rows: Vec<SampleRow> = rows
            .iter()
            .map(|r| SampleRow {
                id: r.id.clone(),
                company: r.company.clone(),
                title: r.title.clone(),
                url: r.url.clone(),
                claim: claim(rule, r, &report.country),
            })
            .collect();
        let labels = &report.samples.iter().find(|(name, _)| name == rule)?.1;
        shown.push(table(
            format!(
                "Sample for {rule}: {} right of {} labeled, {} rows",
                check.right, check.labelled, check.sampled
            ),
            &["#", "Company", "Title", "What the rule says", "Label"],
            rows.iter()
                .zip(labels)
                .enumerate()
                .map(|(n, (row, stored))| {
                    vec![
                        text((n + 1).to_string()),
                        link(&row.company, &row.url),
                        text(&row.title),
                        text(&row.claim),
                        text(if stored.label.is_empty() {
                            "not read"
                        } else {
                            &stored.label
                        }),
                    ]
                })
                .collect(),
            "Nothing here.",
        ));
        samples.push(Sampled {
            rule: rule.clone(),
            sampled: check.sampled,
            labelled: check.labelled,
            right: check.right,
            checked: check.status == "checked",
            rows,
        });
    }
    Some(Printed {
        id: report.id.clone(),
        document,
        verdicts: result.verdicts.iter().map(|v| v.text.clone()).collect(),
        board_source: list_of(field_or_empty(report, "sources"))?
            .iter()
            .filter_map(|source| string(source, "name"))
            .find(|name| name.contains("portals.example.yml") || name.contains("portals.yml")),
        tables: shown,
        samples,
        rows: report.rows.len(),
        boards: list_of(field_or_empty(report, "boards"))?.len(),
    })
}

// ---------- the files ----------

fn yaml(vault: &Context, path: &Path) -> Option<Pairs> {
    let value = vault
        .store()
        .read_yaml(path, Canon::Map(Vec::new()), false)
        .ok()?;
    let items = crate::stored::pairs(value)?;
    crate::stored::unique(&items).then_some(items)
}

/// The page's own fields of `private_inputs`, after a check that Python could
/// read every other file it reads there.
fn my_inputs(root: &Path, vault: &Context) -> Option<Canon> {
    let raw = yaml(vault, &root.join("jobs/profession.yaml"))?;
    let profile = yaml(vault, &root.join("profile.yaml"))?;
    if matches!(
        crate::stored::get(&profile, "skills"),
        Some(v @ (Canon::Int(_) | Canon::Float(_) | Canon::Bool(_))) if truthy(v)
    ) {
        return None;
    }
    let prefs = yaml(vault, &root.join("jobs/preferences-2027.yaml"))?;
    // Python takes the mean of the current pay, which overflows on a huge int.
    if crate::stored::get(&raw, "current_total").is_none() {
        if let Some(pay) = crate::stored::get(&prefs, "current_pay_cad_year") {
            let ends = match pay {
                Canon::List(items) => items.as_slice(),
                other => std::slice::from_ref(other),
            };
            if ends
                .iter()
                .any(|p| matches!(p, Canon::Int(_)) && int_of(p).is_none())
            {
                return None;
            }
        }
    }
    let search = vault
        .store()
        .read_json(&root.join("jobs/search.json"), Canon::Null, false)
        .ok()?;
    // `float()` in `search.settings` raises on an int too large for a float.
    if let Canon::Map(items) = &search {
        let huge = [
            "baseline_hours",
            "baseline_weeks",
            "cap_hours_week",
            "hours_per_week",
        ]
        .iter()
        .any(|key| {
            matches!(crate::stored::get(items, key), Some(Canon::Int(n))
                if !n.to_string().parse::<f64>().is_ok_and(f64::is_finite))
        });
        if huge {
            return None;
        }
    }
    let logged = vault
        .store()
        .read_jsonl(&root.join("jobs/applications.jsonl"), false)
        .ok()?;
    if !logged.iter().all(|r| matches!(r, Canon::Map(_))) {
        return None;
    }
    // Only tracked applications use evaluation reports to resolve company names.
    if !tracker_stages_utf8(root, &[])?.is_empty() {
        report_files_utf8(root)?;
        let picks = vault
            .store()
            .read_json(
                &root.join("jobs/chosen.json"),
                Canon::Map(Vec::new()),
                false,
            )
            .ok()?;
        crate::stored::pairs(picks)?;
    }
    let mut out = Vec::new();
    for key in WEB_INPUTS {
        match crate::stored::get(&raw, key) {
            None | Some(Canon::Null) => {}
            Some(Canon::Str(s)) if s.is_empty() => {}
            Some(value @ (Canon::Str(_) | Canon::Bool(_) | Canon::Int(_))) => {
                out.push((key, value.clone()));
            }
            Some(value @ Canon::Float(f)) if f.is_finite() => out.push((key, value.clone())),
            Some(_) => return None,
        }
    }
    Some(map(out))
}

/// `saved()`: the report ids, sorted. It makes the folder, as `paths.sub` does.
fn saved(root: &Path) -> Option<(PathBuf, Vec<String>)> {
    let folder = root.join("jobs/profession");
    std::fs::create_dir_all(&folder).ok()?;
    let mut ids = Vec::new();
    for entry in std::fs::read_dir(&folder).ok()? {
        let name = entry.ok()?.file_name().into_string().ok()?;
        if let Some(stem) = name.strip_suffix(".json") {
            if name.starts_with('.') {
                return None;
            }
            ids.push(stem.to_owned());
        }
    }
    ids.sort();
    Some((folder, ids))
}

fn read_report(vault: &Context, folder: &Path, id: &str) -> Option<Report> {
    let value = vault
        .store()
        .read_json(&folder.join(format!("{id}.json")), Canon::Null, false)
        .ok()?;
    let report = report(value)?;
    (report.id == id).then_some(report)
}

fn all_reports(vault: &Context, folder: &Path, ids: &[String]) -> Option<Vec<Report>> {
    ids.iter()
        .map(|id| read_report(vault, folder, id))
        .collect()
}

/// The first report with the greatest `at` (`max`).
fn latest(reports: &[Report]) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (i, report) in reports.iter().enumerate() {
        if best.is_none_or(|b| report.at > reports[b].at) {
            best = Some(i);
        }
    }
    best
}

fn view_of(me: Canon, newest: Option<&Report>) -> Option<Canon> {
    let shown = match newest {
        Some(report) => page(report, &compute(report)?)?,
        None => Canon::Null,
    };
    let countries = rules::COUNTRIES
        .iter()
        .map(|c| Canon::List(vec![text(c.0), text(c.1)]))
        .collect();
    Some(map(vec![
        ("report", shown),
        ("me", me),
        ("countries", Canon::List(countries)),
        (
            "places",
            Canon::List(rules::PLACES.iter().map(|p| text(*p)).collect()),
        ),
        (
            "levels",
            Canon::List(LEVELS.iter().map(|l| text(*l)).collect()),
        ),
    ]))
}

/// `profession.view()`: the newest report as the Job hunt page shows it.
pub fn view(root: &Path, vault: &Context) -> Option<Canon> {
    let me = my_inputs(root, vault)?;
    let (folder, ids) = saved(root)?;
    let reports = all_reports(vault, &folder, &ids)?;
    view_of(me, latest(&reports).map(|i| &reports[i]))
}

/// What `mark` did.
pub enum Marked {
    /// A `ProfessionError`: the message of the 400, with nothing written.
    Refused(String),
    Saved {
        id: String,
        view: Canon,
        rows: usize,
        meanings: usize,
        checked: usize,
        rules: usize,
    },
}

/// Lock the directory because a save replaces the report file. This also
/// works for older reports without a lock file and leaves refusals unchanged.
pub fn lock_reports(root: &Path) -> Result<std::fs::File, &'static str> {
    use std::io::ErrorKind;
    use std::time::{Duration, Instant};

    let deadline = Instant::now() + Duration::from_secs(2);
    let path = root.join("jobs/profession/.reports.lock");
    careerbrew_vault::lock::acquire_parent_unless(&path, || {
        if Instant::now() >= deadline {
            return Err(ErrorKind::TimedOut.into());
        }
        Ok(())
    })
    .map_err(|error| match error.kind() {
        ErrorKind::TimedOut => "Another save is in progress. Wait a moment and try again.",
        _ => "Cannot lock the report folder. Check its permissions and try again.",
    })
}

enum Marks<'a> {
    Rows(&'a BTreeMap<String, String>),
    Letters(&'a str),
}

/// Resolve positional CLI labels against the same rows we will update.
pub fn label(
    root: &Path,
    vault: &Context,
    reference: &str,
    rule: &str,
    letters: &str,
) -> Option<Marked> {
    save_marks(root, vault, reference, rule, Marks::Letters(letters), || {})
}

/// `profession.mark()` and the view after it. `marks` maps row ids to
/// `r`, `w` or `-`. The answer is built once before the one write, so every
/// None comes first.
pub fn mark(
    root: &Path,
    vault: &Context,
    reference: &str,
    rule: &str,
    marks: &BTreeMap<String, String>,
) -> Option<Marked> {
    mark_then(root, vault, reference, rule, marks, || {})
}

/// `mark`, with a step between the write and the second read, where a test
/// saves another report.
pub fn mark_then(
    root: &Path,
    vault: &Context,
    reference: &str,
    rule: &str,
    marks: &BTreeMap<String, String>,
    after_write: impl FnOnce(),
) -> Option<Marked> {
    save_marks(
        root,
        vault,
        reference,
        rule,
        Marks::Rows(marks),
        after_write,
    )
}

fn save_marks(
    root: &Path,
    vault: &Context,
    reference: &str,
    rule: &str,
    marks: Marks<'_>,
    after_write: impl FnOnce(),
) -> Option<Marked> {
    let refused = |message: &str| Some(Marked::Refused(message.to_owned()));
    let guard = match lock_reports(root) {
        Ok(guard) => guard,
        Err(message) => return refused(message),
    };
    let me = my_inputs(root, vault)?;
    let (folder, ids) = saved(root)?;
    let named = ids.iter().position(|id| id == reference);
    if named.is_none() && (reference != "latest" || ids.is_empty()) {
        return refused(if ids.is_empty() {
            "no report yet: careerbrew jobs profession check --from <job> --to <job> --country CA"
        } else {
            "no such report"
        });
    }
    let mut reports = all_reports(vault, &folder, &ids)?;
    let target = named.or_else(|| latest(&reports))?;
    let before = compute(&reports[target])?;
    let sample = reports[target]
        .samples
        .iter()
        .position(|(name, _)| name == rule);
    let rows: &[Row] = match sample {
        Some(i) => &reports[target].samples[i].1,
        None => &[],
    };
    let positional;
    let marks = match marks {
        Marks::Rows(marks) => marks,
        Marks::Letters(letters) => {
            if sample.is_none() {
                let rules: Vec<_> = reports[target]
                    .samples
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .collect();
                return refused(&format!("rule must be one of: {}", rules.join(", ")));
            }
            let count = rows.len();
            if letters.chars().count() != count || letters.chars().any(|c| !"rw-".contains(c)) {
                return refused(&format!(
                    "give {count} letters for {rule}: r (right), w (wrong) or - (not read)"
                ));
            }
            positional = rows
                .iter()
                .zip(letters.chars())
                .map(|(row, letter)| (row.id.clone(), letter.to_string()))
                .collect::<BTreeMap<_, _>>();
            // Two rows with one id would share a mark.
            if positional.len() != count {
                return None;
            }
            &positional
        }
    };
    if marks.is_empty() {
        return refused("mark at least one row first");
    }
    if marks.keys().any(|id| !rows.iter().any(|r| r.id == *id)) {
        return refused(
            "the sample changed since this page was read; load the page again, then mark the rows",
        );
    }
    if marks
        .values()
        .any(|v| !matches!(v.as_str(), "r" | "w" | "-"))
    {
        return refused("a mark is r (right), w (wrong) or - (not read)");
    }
    let sample = sample?;
    let labels: Vec<&str> = rows
        .iter()
        .map(|r| match marks.get(&r.id).map(String::as_str) {
            Some("r") => "right",
            Some("w") => "wrong",
            Some(_) => "",
            None => match r.label.as_str() {
                "right" => "right",
                "wrong" => "wrong",
                _ => "",
            },
        })
        .collect();
    let here: BTreeSet<String> = rows.iter().map(|r| r.id.clone()).collect();

    let mut stored = reports[target].stored.clone();
    put(&mut stored, "result", before.canon);
    let kept = match crate::stored::get(&stored, "labels") {
        None => Vec::new(),
        Some(value) => {
            let mut kept = Vec::new();
            for entry in list_of(value)? {
                let parts = list_of(entry)?;
                // Python reads both items of every label before it compares.
                let (named, id) = (str_of(parts.first()?)?, str_of(parts.get(1)?)?);
                if !(named == rule && here.contains(id)) {
                    kept.push(entry.clone());
                }
            }
            kept
        }
    };
    put(&mut stored, "labels", Canon::List(kept));
    let mut samples = pairs_of(crate::stored::get(&stored, "samples")?)?.clone();
    let Canon::List(sample_rows) = &mut samples.get_mut(sample)?.1 else {
        return None;
    };
    for (row, label) in sample_rows.iter_mut().zip(&labels) {
        let Canon::Map(items) = row else {
            return None;
        };
        put(items, "label", text(*label));
    }
    put(&mut stored, "samples", Canon::Map(samples));
    let mut labeled = report(Canon::Map(stored))?;
    let result = compute(&labeled)?;
    put(&mut labeled.stored, "result", result.canon.clone());
    let rows = labeled.rows.len();
    let meanings = labeled.meanings.len();
    let checked = result
        .checks
        .iter()
        .filter(|(_, c)| c.status == "checked")
        .count();
    let rules = result.checks.len();
    let written = Canon::Map(labeled.stored.clone());
    let path = folder.join(format!("{}.json", labeled.id));
    reports[target] = labeled;
    // The view must build before the write: nothing forwards after it.
    let held = view_of(me, latest(&reports).map(|i| &reports[i]))?;
    // A failed write cannot forward, so Python reports a read-only folder.
    if std::fs::metadata(&folder).ok()?.permissions().readonly() {
        return None;
    }
    vault.store().write_json(&path, &written).ok()?;
    drop(guard);
    after_write();
    // Python reads the files again, so a report saved meanwhile shows. The mark
    // is saved: when Rust cannot read them, it answers from what it held.
    let again = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| view(root, vault)));
    Some(Marked::Saved {
        id: reports[target].id.clone(),
        view: again.ok().flatten().unwrap_or(held),
        rows,
        meanings,
        checked,
        rules,
    })
}
