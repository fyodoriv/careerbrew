//! Recompute the report on every read and after edits, including older reports.

use super::model::{Meaning, Private, Report, Row, Sample};
use super::rules::{self, Country, ASK_FIRST, LEVELS, WRONG_MAX};
use careerbrew_career::career_ops::company_key;
use careerbrew_career::profession_rules;
use indexmap::IndexMap;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};

const RECENT_MS: f64 = 30.0 * 86_400_000.0;
const MIN_APPLICATIONS: usize = 10;
const SWITCH: (f64, f64) = (0.25, 0.75);
const FORMULA: &str = "1 - (1 - p) ** n";

type Rows<'a> = Vec<&'a Row>;

#[derive(Clone, Serialize)]
pub struct Check {
    pub found: usize,
    pub sampled: usize,
    pub labelled: usize,
    pub right: usize,
    pub status: &'static str,
    pub value: Option<usize>,
    pub low: Option<usize>,
    pub high: Option<usize>,
    pub share_low: Option<f64>,
}

impl Check {
    fn new(found: usize, rows: &[Sample], rule: &str, floor: Option<f64>) -> Self {
        let right = rows.iter().filter(|r| r.label == "right").count();
        let labelled = right + rows.iter().filter(|r| r.label == "wrong").count();
        let mut check = Self {
            found,
            sampled: rows.len(),
            labelled,
            right,
            status: "not checked",
            value: None,
            low: None,
            high: None,
            share_low: None,
        };
        if labelled < rows.len() || (found > 0 && rows.is_empty()) {
            return check;
        }
        let limit = if rule == "pay" {
            profession_rules::pay_wrong_limit(rows.len(), floor)
        } else {
            WRONG_MAX
        };
        if rule != "ask-first" && labelled - right >= limit {
            check.status = "too many wrong";
        } else {
            check.status = "checked";
            let share = if rows.is_empty() {
                1.0
            } else {
                right as f64 / rows.len() as f64
            };
            let (value, low, high, share_low) = if rows.len() == found {
                (right, right, right, share)
            } else {
                let (low, high) = rules::wilson(right, rows.len());
                (
                    (found as f64 * share).round_ties_even() as usize,
                    (found as f64 * low).floor() as usize,
                    (found as f64 * high).ceil() as usize,
                    low,
                )
            };
            check.value = Some(value);
            check.low = Some(low);
            check.high = Some(high);
            check.share_low = Some(share_low);
        }
        check
    }

    fn count_text(&self, reopened: usize, ask: usize) -> String {
        if self.status == "too many wrong" {
            return format!(
                "not shown ({} of {} sample rows wrong)",
                self.labelled - self.right,
                self.sampled
            );
        }
        if self.status != "checked" {
            return format!(
                "not checked ({} of {} sample rows labeled)",
                self.labelled, self.sampled
            );
        }
        let value = self.value.unwrap_or_default() + reopened;
        let mut notes = Vec::new();
        if self.sampled != 0 || reopened + ask == 0 {
            notes.push(format!(
                "{} of {} sample rows right",
                self.right, self.sampled
            ));
        }
        if reopened > 0 {
            notes.push(format!("{reopened} open again after your mark"));
        }
        if ask > 0 {
            notes.push(format!("{ask} ask first"));
        }
        let count = if ask > 0 {
            format!("{value} to {}", value + ask)
        } else {
            value.to_string()
        };
        format!("{count} ({})", notes.join("; "))
    }

    fn spread(&self, share: f64) -> (f64, f64) {
        let slack = 1.0 - self.share_low.unwrap_or_default();
        ((share - slack).max(0.0), (share + slack).min(1.0))
    }
}

fn jobs<'a>(rows: impl Iterator<Item = &'a Row>, country: &Country) -> Rows<'a> {
    let mut ranked: Vec<_> = rows.map(|row| (row.version_rank(country), row)).collect();
    ranked.sort_by(|(rank_a, a), (rank_b, b)| {
        rank_a
            .cmp(rank_b)
            .then(
                a.posted_ms
                    .unwrap_or_default()
                    .total_cmp(&b.posted_ms.unwrap_or_default()),
            )
            .then(a.id.cmp(&b.id))
    });
    ranked
        .into_iter()
        .map(|(_, row)| {
            (
                (company_key(&row.company), rules::title_key(&row.title)),
                row,
            )
        })
        .collect::<IndexMap<_, _>>()
        .into_values()
        .collect()
}

fn companies<'a>(rows: impl Iterator<Item = &'a Row>) -> Rows<'a> {
    let mut ordered: Vec<_> = rows.collect();
    ordered.sort_by(|a, b| {
        b.posted_ms
            .unwrap_or_default()
            .total_cmp(&a.posted_ms.unwrap_or_default())
            .then(a.id.cmp(&b.id))
    });
    ordered
        .into_iter()
        .rev()
        .map(|r| (company_key(&r.company), r))
        .collect::<IndexMap<_, _>>()
        .into_values()
        .collect()
}

fn ask_companies<'a>(asks: &[&'a Row], slug: &str, open: &[&Row]) -> Rows<'a> {
    let known: HashSet<_> = open.iter().map(|r| company_key(&r.company)).collect();
    companies(
        asks.iter()
            .copied()
            .filter(|r| r.meaning == slug && !known.contains(&company_key(&r.company))),
    )
}

fn wrong(report: &Report, rule: &str) -> HashSet<String> {
    report
        .samples
        .iter()
        .filter(|(key, _)| key.starts_with("openings:") || key.as_str() == rule)
        .flat_map(|(_, rows)| {
            rows.iter()
                .filter(|r| r.label == "wrong")
                .map(|r| r.row.id.clone())
        })
        .collect()
}

struct RowsByRule<'a> {
    open: Rows<'a>,
    ask_jobs: Rows<'a>,
    openings: BTreeMap<String, Rows<'a>>,
    asks: Rows<'a>,
    education: Rows<'a>,
    pay: Rows<'a>,
    tools: Rows<'a>,
}

impl<'a> RowsByRule<'a> {
    fn new(report: &'a Report, country: &Country) -> Self {
        Self::from_rows(
            &report.rows,
            report.question.meanings.iter().map(|m| m.slug.as_str()),
            country,
        )
    }

    fn from_rows(
        rows: &'a [Row],
        slugs: impl Iterator<Item = &'a str> + Clone,
        country: &Country,
    ) -> Self {
        let open = jobs(rows.iter().filter(|r| r.open_here), country);
        let ask_jobs = jobs(
            rows.iter().filter(|r| r.why_not.starts_with(ASK_FIRST)),
            country,
        );
        let openings: BTreeMap<_, _> = slugs
            .clone()
            .map(|slug| {
                (
                    format!("openings:{slug}"),
                    companies(open.iter().copied().filter(|r| r.meaning == slug)),
                )
            })
            .collect();
        let asks: Vec<_> = slugs
            .flat_map(|slug| ask_companies(&ask_jobs, slug, &openings[&format!("openings:{slug}")]))
            .collect();
        let education = jobs(rows.iter().filter(|r| r.has_text), country);
        let pay = open
            .iter()
            .chain(&asks)
            .copied()
            .filter(|r| {
                ["base", "total"]
                    .iter()
                    .any(|basis| r.pay_here(country, basis).is_some())
            })
            .collect();
        let tools = education
            .iter()
            .copied()
            .filter(|r| !r.tools.is_empty())
            .collect();
        Self {
            open,
            ask_jobs,
            openings,
            asks,
            education,
            pay,
            tools,
        }
    }

    fn count(&self, rule: &str) -> Option<usize> {
        Some(match rule {
            "ask-first" => self.asks.len(),
            "education" => self.education.len(),
            "pay" => self.pay.len(),
            "tools" => self.tools.len(),
            _ => self.openings.get(rule)?.len(),
        })
    }
}

pub(super) fn samples<'a>(
    raw: &[Value],
    slugs: impl Iterator<Item = &'a str> + Clone,
    country: &Country,
    seed: &str,
) -> Option<serde_json::Map<String, Value>> {
    let rows: Vec<Row> = raw
        .iter()
        .cloned()
        .map(serde_json::from_value)
        .collect::<Result<_, _>>()
        .ok()?;
    let by_id: BTreeMap<_, _> = rows
        .iter()
        .zip(raw)
        .map(|(row, raw)| (row.id.as_str(), raw))
        .collect();
    let rules = RowsByRule::from_rows(&rows, slugs.collect::<Vec<_>>().into_iter(), country);
    rules
        .openings
        .into_iter()
        .chain([
            ("ask-first".into(), rules.asks),
            ("education".into(), rules.education),
            ("pay".into(), rules.pay),
            ("tools".into(), rules.tools),
        ])
        .map(|(rule, mut rows)| {
            rows.sort_by(|a, b| a.id.cmp(&b.id));
            let selected = super::sample::select(rows, seed, &rule)
                .into_iter()
                .map(|row| {
                    let mut labelled = (*by_id.get(row.id.as_str())?).clone();
                    labelled["label"] = json!("");
                    Some(labelled)
                })
                .collect::<Option<Vec<_>>>()?;
            Some((rule, json!(selected)))
        })
        .collect()
}

#[derive(Serialize)]
pub struct Rate {
    pub low: f64,
    pub high: f64,
    #[serde(rename = "from")]
    pub source: String,
}

impl Rate {
    fn new(k: usize, n: usize, assumed: (f64, f64)) -> Self {
        let ((low, high), source) = if n >= MIN_APPLICATIONS {
            (rules::wilson(k, n), format!("your {n} past applications"))
        } else {
            (
                assumed,
                format!("assumption (you have under {MIN_APPLICATIONS} logged applications)"),
            )
        };
        Self { low, high, source }
    }
}

#[derive(Default, Serialize)]
pub struct PayBand {
    pub postings: Option<usize>,
    pub low: Option<i64>,
    pub median: Option<i64>,
    pub note: String,
    pub high: Option<i64>,
    pub current: Option<i64>,
    pub change_pct: Option<f64>,
}

#[derive(Serialize)]
pub struct Pay {
    pub currency: String,
    pub base: PayBand,
    pub total: PayBand,
    #[serde(skip_serializing_if = "Option::is_none")]
    floor_share: Option<(f64, f64)>,
    pub status: &'static str,
}

fn median(values: impl Iterator<Item = f64>) -> Option<f64> {
    let mut values: Vec<_> = values.collect();
    values.sort_by(f64::total_cmp);
    match values.len() {
        0 => None,
        n if n.is_multiple_of(2) => Some((values[n / 2 - 1] + values[n / 2]) / 2.0),
        n => Some(values[n / 2]),
    }
}

fn leans_on(middles: &[(&str, f64)], center: Option<f64>) -> String {
    let Some(center) = center else {
        return String::new();
    };
    let mut names: Vec<_> = middles.iter().map(|(name, _)| *name).collect();
    names.sort_unstable();
    names.dedup();
    if names.len() == 1 {
        return format!("one employer only: {}", names[0]);
    }
    let mut edge = ("", center, 0.0);
    for name in names {
        let other =
            median(middles.iter().filter(|(c, _)| *c != name).map(|(_, v)| *v)).unwrap_or(center);
        let gap = (other - center).abs();
        if gap > edge.2 {
            edge = (name, other, gap);
        }
    }
    let moved = (edge.1 / center - 1.0) * 100.0;
    if moved.abs() >= 5.0 {
        format!(
            "without {}: {}, {moved:+.1}%",
            edge.0,
            grouped(format!("{:.0}", edge.1))
        )
    } else {
        String::new()
    }
}

#[cfg(test)]
mod map_2088_tests {
    use super::*;

    fn posting(index: usize) -> Value {
        json!({
            "id": format!("r{index:03}"), "meaning":"ai", "company":format!("Synthetic {index}"),
            "title":"AI Engineer", "url":format!("https://example.com/{index}"),
            "location":"Canada","workplace":"remote","open_here":true,"why_not":"",
            "has_text":false,"education":{"level":0,"quote":""},"pay":[],"tools":[]
        })
    }

    fn opening_sample(rows: &[Value], seed: &str) -> Vec<Sample> {
        let map = samples(
            rows,
            ["ai"].into_iter(),
            rules::country("CA").unwrap(),
            seed,
        )
        .unwrap();
        serde_json::from_value(map["openings:ai"].clone()).unwrap()
    }

    #[test]
    fn opening_samples_are_bounded_seeded_and_independent_of_input_order() {
        let mut rows: Vec<_> = (0..200).map(posting).collect();
        let picked = |rows: &[Value], seed: &str| {
            opening_sample(rows, seed)
                .into_iter()
                .map(|sample| sample.row.id)
                .collect::<Vec<_>>()
        };
        let first = picked(&rows[..], "sample");
        assert_eq!(first.len(), 30);
        rows.reverse();
        assert_eq!(picked(&rows, "sample"), first);
        assert_ne!(picked(&rows, "other"), first);
    }

    #[test]
    fn opening_counts_require_a_finished_sample_and_stop_at_six_wrong_rows() {
        let rows: Vec<_> = (0..200).map(posting).collect();
        let mut sample = opening_sample(&rows, "sample");
        for row in &mut sample[..29] {
            row.label = "right".into();
        }
        let pending = Check::new(200, &sample, "openings:ai", None);
        assert_eq!((pending.status, pending.value), ("not checked", None));
        assert!(pending.count_text(0, 0).starts_with("not checked"));
        for (wrong, status, value) in [
            (3, "checked", Some(180)),
            (5, "checked", Some(167)),
            (6, "too many wrong", None),
        ] {
            for (i, row) in sample.iter_mut().enumerate() {
                row.label = if i < wrong { "wrong" } else { "right" }.into();
            }
            let check = Check::new(200, &sample, "openings:ai", None);
            assert_eq!((check.status, check.value), (status, value));
            if wrong == 3 {
                assert!(check.low.unwrap() < 180 && check.high.unwrap() > 180);
                assert!(check.high.unwrap() <= 200);
            }
            if wrong == 6 {
                assert_eq!(
                    check.count_text(0, 0),
                    "not shown (6 of 30 sample rows wrong)"
                );
            }
        }
        let mut few = opening_sample(&rows[..5], "sample");
        for (i, row) in few.iter_mut().enumerate() {
            row.label = if i == 0 { "wrong" } else { "right" }.into();
        }
        let exact = Check::new(5, &few, "openings:ai", None);
        assert_eq!(
            (exact.value, exact.low, exact.high),
            (Some(4), Some(4), Some(4))
        );
    }

    #[test]
    fn pay_sensitivity_names_the_employer_that_moves_the_median() {
        for (values, expected) in [
            (&[][..], ""),
            (&[("One", 100.), ("One", 120.)], "one employer only: One"),
            (
                &[("One", 95.), ("Two", 95.), ("Big", 105.), ("Big", 105.)],
                "without Big: 95, -5.0%",
            ),
            (&[("One", 96.), ("Two", 100.), ("Three", 104.)], ""),
        ] {
            let center = median(values.iter().map(|(_, value)| *value));
            assert_eq!(leans_on(values, center), expected, "{values:?}");
        }
    }

    #[test]
    fn job_identity_keeps_seniority_and_language_but_omits_the_place() {
        for title in [
            "AI Engineer",
            "AI Engineer (Canada)",
            "AI Engineer - New York, NY",
            "Remote AI engineer, Toronto",
        ] {
            assert_eq!(rules::title_key(title), "ai engineer");
        }
        assert_ne!(
            rules::title_key("Senior AI Engineer"),
            rules::title_key("AI Engineer")
        );
        assert_ne!(
            rules::title_key("C++ AI Engineer"),
            rules::title_key("C AI Engineer")
        );
    }

    fn report(private: Value) -> Report {
        let mut row = posting(1);
        row["has_text"] = json!(true);
        row["education"]["level"] = json!(2);
        row["pay"] = json!([{
            "low":150000, "high":190000, "basis":"base",
            "currency":"CAD", "region":"Canada", "quote":"Synthetic range"
        }]);
        let rows = vec![row];
        let mut picked = samples(
            &rows,
            ["ai"].into_iter(),
            rules::country("CA").unwrap(),
            "sample",
        )
        .unwrap();
        for sample in picked.values_mut() {
            for item in sample.as_array_mut().unwrap() {
                item["label"] = json!("right");
            }
        }
        serde_json::from_value(json!({
            "id":"synthetic", "at":"2026-12-01T12:00:00Z",
            "question":{"from":"Developer","to":"Engineer","country":"CA","place":"remote",
                "meanings":[{"name":"AI Engineer","titles":["AI Engineer"],"soc":"","slug":"ai"}],
                "from_soc":""},
            "private":private, "boards":[], "occupations":{}, "rows":rows, "samples":picked,
            "sources":[], "rates":{"CAD":1.5,"USD":1.2,"EUR":1.0}
        }))
        .unwrap()
    }

    #[test]
    fn estimate_and_verdict_use_the_same_range_and_only_modeled_conditions() {
        let base = json!({
            "hours_week":6, "weeks":26, "hours_application":2, "skills":[],
            "funnel":{"applied":0,"screen":0,"offer":0}
        });
        let bare = report(base.clone());
        let rate = Rate::new(0, 0, (0.01, 0.04));
        let estimate = Estimate::new(&bare.private, 10, 40, &rate);
        assert_eq!(
            (estimate.planned, estimate.n_low, estimate.n_high),
            (78, 10, 40)
        );
        assert!(estimate.limited_by_jobs);
        assert!((estimate.low - (1.0 - 0.9975_f64.powi(10))).abs() < 0.001);
        assert!((estimate.high - (1.0 - 0.97_f64.powi(40))).abs() < 0.001);
        assert!(Estimate::new(&bare.private, 500, 900, &rate).low > estimate.low);
        assert_eq!(convert(&bare, 150.0, "CAD", "USD"), Some(120.0));
        assert_eq!(convert(&bare, 150.0, "CAD", "XXX"), None);
        assert_eq!(
            careerbrew_career::profession_rules::stop_line(0.05, 0.15),
            Some(22)
        );
        assert_eq!(
            careerbrew_career::profession_rules::stop_line(0.0, 0.0),
            None
        );
        for (education, floor) in [
            (None, None),
            (Some("bachelor"), None),
            (Some("bachelor"), Some(1)),
        ] {
            let mut private = base.clone();
            private["education"] = json!(education);
            private["pay_floor"] = json!(floor);
            let report = report(private);
            let result = compute(&report).unwrap();
            let verdict = &result.verdicts[0];
            let range = verdict.estimate.as_ref().unwrap().range();
            assert!(
                verdict.text.starts_with(&format!("Estimate: {range} ")),
                "{}",
                verdict.text
            );
            assert_eq!(
                verdict.text.contains("accept the education you have now"),
                education.is_some()
            );
            assert_eq!(verdict.text.contains("above your floor"), floor.is_some());
        }
    }
}

pub fn grouped(text: String) -> String {
    let (negative, unsigned) = text
        .strip_prefix('-')
        .map_or(("", text.as_str()), |t| ("-", t));
    let (whole, fraction) = unsigned
        .split_once('.')
        .map_or((unsigned, ""), |(int, frac)| (int, frac));
    let mut out = negative.to_owned();
    for (index, ch) in whole.chars().enumerate() {
        if index != 0 && (whole.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

fn currency<'a>(owner: &'a Private, country: &'a Country) -> &'a str {
    owner
        .currency
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(country.currency)
}

fn convert(report: &Report, amount: f64, from: &str, to: &str) -> Option<f64> {
    if from == to {
        return Some(amount);
    }
    Some(amount / report.rates.get(from)? * report.rates.get(to)?)
}

fn pay_facts(rows: &[&Row], report: &Report, country: &Country) -> Pay {
    let owner = &report.private;
    let currency = currency(owner, country);
    let mut floor_share = None;
    let mut band = |basis, current: Option<f64>, own_currency: Option<&str>| {
        let names: BTreeMap<_, _> = rows
            .iter()
            .map(|r| (company_key(&r.company), r.company.as_str()))
            .collect();
        let bands: Vec<_> = rows
            .iter()
            .filter_map(|row| {
                let band = row.pay_here(country, basis)?;
                let lo = convert(report, band.low.as_f64()?, &band.currency, currency)?;
                let hi = convert(report, band.high.as_f64()?, &band.currency, currency)?;
                Some((names[&company_key(&row.company)], lo, hi))
            })
            .collect();
        let middles: Vec<_> = bands
            .iter()
            .map(|(name, lo, hi)| (*name, (lo + hi) / 2.0))
            .collect();
        let median = median(middles.iter().map(|(_, value)| *value));
        let current = current.filter(|n| *n != 0.0).and_then(|n| {
            convert(
                report,
                n,
                own_currency.filter(|s| !s.is_empty()).unwrap_or(currency),
                currency,
            )
        });
        if let Some(floor) = owner
            .pay_floor
            .filter(|n| *n != 0.0 && !bands.is_empty() && basis == "base")
        {
            let len = bands.len() as f64;
            floor_share = Some((
                bands.iter().filter(|(_, low, _)| *low >= floor).count() as f64 / len,
                bands.iter().filter(|(_, _, high)| *high >= floor).count() as f64 / len,
            ));
        }
        let integer = |value: f64| value.round_ties_even() as i64;
        PayBand {
            postings: Some(bands.len()),
            low: bands
                .iter()
                .map(|b| b.1)
                .reduce(f64::min)
                .map(integer)
                .filter(|n| *n != 0),
            median: median.map(integer),
            note: leans_on(&middles, median),
            high: bands
                .iter()
                .map(|b| b.2)
                .reduce(f64::max)
                .map(integer)
                .filter(|n| *n != 0),
            current: current.map(integer),
            change_pct: median
                .zip(current)
                .filter(|(m, c)| *m != 0.0 && *c != 0.0)
                .map(|(m, c)| rounded((m / c - 1.0) * 100.0, 1)),
        }
    };
    let base = band(
        "base",
        owner.current_base,
        owner.current_base_currency.as_deref(),
    );
    let total = band(
        "total",
        owner.current_total,
        owner.current_total_currency.as_deref(),
    );
    Pay {
        currency: currency.into(),
        base,
        total,
        floor_share,
        status: "",
    }
}

fn rounded(n: f64, places: usize) -> f64 {
    format!("{n:.places$}").parse().unwrap_or(n)
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum Gap {
    Share {
        kind: &'static str,
        what: String,
        share: f64,
        of: usize,
    },
    Knowledge {
        kind: &'static str,
        what: String,
        points: f64,
    },
}

fn tool_names(name: &str) -> Vec<String> {
    let base = name.strip_suffix(" software").unwrap_or(name).trim();
    let words: Vec<_> = base.split_whitespace().collect();
    let mut names = vec![base.to_owned()];
    if let Some(last) = words.last() {
        if words.len() > 2
            && (2..=6).contains(&last.len())
            && last.bytes().all(|c| c.is_ascii_uppercase())
        {
            names.push(words[..words.len() - 1].join(" "));
            names.push((*last).to_owned());
        }
        if words.len() == 2
            && [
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
            ]
            .contains(last)
        {
            names.push((*last).to_owned());
        }
    }
    names
        .into_iter()
        .filter(|s| s.chars().count() > 1)
        .collect()
}

fn levels(rows: &[&Row]) -> IndexMap<&'static str, usize> {
    let mut out = IndexMap::new();
    for row in rows {
        *out.entry(LEVELS[row.education.level]).or_default() += 1;
    }
    out
}

fn gaps(
    meaning: &Meaning,
    texted: &[&Row],
    report: &Report,
    checks: &BTreeMap<String, Check>,
) -> Vec<Gap> {
    let mut out = Vec::new();
    let of = texted.len();
    if let Some(own) = own_level(&report.private) {
        if checks["education"].status == "checked" {
            let above = levels(
                &texted
                    .iter()
                    .copied()
                    .filter(|r| r.education.level > own)
                    .collect::<Vec<_>>(),
            );
            if !above.is_empty() {
                out.push(Gap::Share {
                    kind: "education",
                    what: above.keys().copied().collect::<Vec<_>>().join(" or "),
                    share: above.values().sum::<usize>() as f64 / of as f64,
                    of,
                });
            }
        }
    }
    if checks["tools"].status == "checked" && of != 0 {
        let skills = rules::casefold(&report.private.skills.join(" | "));
        let wrong = wrong(report, "tools");
        let mut asked = IndexMap::new();
        for row in texted.iter().filter(|row| !wrong.contains(&row.id)) {
            for tool in &row.tools {
                *asked.entry(tool).or_insert(0usize) += 1;
            }
        }
        let mut asked: Vec<_> = asked.into_iter().collect();
        asked.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        out.extend(
            asked
                .into_iter()
                .filter(|(tool, _)| {
                    !tool_names(tool).iter().any(|name| {
                        let name = rules::casefold(name);
                        profession_rules::names_skill(&skills, &name)
                    })
                })
                .take(5)
                .map(|(tool, n)| Gap::Share {
                    kind: "tool",
                    what: tool.to_string(),
                    share: n as f64 / of as f64,
                    of,
                }),
        );
    }
    if let Some((here, there)) = report
        .occupations
        .get(&report.question.from_soc)
        .zip(report.occupations.get(&meaning.soc))
    {
        let mut more: Vec<_> = there
            .knowledge
            .iter()
            .map(|(k, v)| (*v - here.knowledge.get(k).copied().unwrap_or_default(), k))
            .collect();
        more.sort_by(|(a, ka), (b, kb)| b.total_cmp(a).then(kb.cmp(ka)));
        out.extend(
            more.into_iter()
                .take(3)
                .filter(|(delta, _)| *delta >= 1.0)
                .map(|(delta, key)| Gap::Knowledge {
                    kind: "knowledge",
                    what: key.clone(),
                    points: rounded(delta, 1),
                }),
        );
    }
    out
}

fn own_level(owner: &Private) -> Option<usize> {
    LEVELS
        .iter()
        .position(|level| Some(*level) == owner.education.as_deref())
}

fn preparation(name: &str, gaps: &[Gap]) -> Option<String> {
    if let Some(what) = gaps.iter().find_map(|g| match g {
        Gap::Share {
            kind: "education",
            what,
            share,
            ..
        } if *share >= 0.5 => Some(what),
        _ => None,
    }) {
        return Some(format!("Ask one person who hires for this job if experience can replace a {what}. Most postings read here ask for one."));
    }
    let tools: Vec<_> = gaps
        .iter()
        .filter_map(|gap| match gap {
            Gap::Share {
                kind: "tool", what, ..
            } => Some(what.as_str()),
            _ => None,
        })
        .take(2)
        .collect();
    if !tools.is_empty() {
        return Some(format!("Build one small public project that uses {}. Postings ask for them and your profile does not list them.", tools.join(" and ")));
    }
    for gap in gaps {
        if let Gap::Knowledge { what, points, .. } = gap {
            return Some(if *points >= 2.0 {
                format!("Ask the regulator or one school which licence and program this job needs ({name}). It needs much more {what} than your job now.")
            } else {
                format!("Take one short course in {what}. It is the largest knowledge difference between the two jobs.")
            });
        }
    }
    None
}

#[derive(Serialize)]
pub struct Estimate {
    label: &'static str,
    low: f64,
    high: f64,
    pub planned: usize,
    n_low: usize,
    n_high: usize,
    pub limited_by_jobs: bool,
    formula: &'static str,
}

impl Estimate {
    fn new(owner: &Private, jobs_low: usize, jobs_high: usize, offer: &Rate) -> Self {
        let planned = (owner.hours_week * owner.weeks / owner.hours_application).floor() as usize;
        let n_low = planned.min(jobs_low);
        let n_high = planned.min(jobs_high);
        Self {
            label: "estimate",
            low: rounded(1.0 - (1.0 - offer.low * SWITCH.0).powf(n_low as f64), 3),
            high: rounded(1.0 - (1.0 - offer.high * SWITCH.1).powf(n_high as f64), 3),
            planned,
            n_low,
            n_high,
            limited_by_jobs: n_low < planned || n_high < planned,
            formula: FORMULA,
        }
    }
    pub fn wide(&self) -> bool {
        profession_rules::wide(self.low, self.high)
    }
    pub fn range(&self) -> String {
        format!("{:.0}% to {:.0}%", self.low * 100.0, self.high * 100.0)
    }
    pub fn explanation(&self) -> String {
        let formula = if self.limited_by_jobs {
            format!(
                "{}; few jobs limit n to {} to {}",
                self.formula, self.n_low, self.n_high
            )
        } else {
            self.formula.into()
        };
        if self.wide() {
            format!("{formula} = {}", self.range())
        } else {
            formula
        }
    }
}

pub struct Verdict<'a> {
    pub meaning: &'a Meaning,
    pub openings: Check,
    pub openings_text: String,
    pub pay: Pay,
    waiting: Vec<String>,
    stopped: Vec<String>,
    pub estimate: Option<Estimate>,
    pub text: String,
    pub education: Value,
    pub inputs: Value,
    pub gaps: Vec<Gap>,
    pub first_step: String,
    pub stop_after: Option<u64>,
    pub state: &'static str,
}

pub struct Computed<'a> {
    pub checks: BTreeMap<String, Check>,
    pub verdicts: Vec<Verdict<'a>>,
    pub screen: Rate,
    pub unread: Vec<String>,
    pub ask: Rows<'a>,
}

impl Computed<'_> {
    pub fn stored_result(&self) -> Value {
        let verdicts: Vec<_> = self.verdicts.iter().map(|v| json!({
            "name": v.meaning.name, "titles": v.meaning.titles, "slug": v.meaning.slug, "soc": v.meaning.soc,
            "openings": v.openings, "openings_text": v.openings_text, "pay": v.pay, "waiting": v.waiting,
            "stopped": v.stopped, "estimate": v.estimate, "text": v.text, "education": v.education, "inputs": v.inputs,
            "gaps": v.gaps, "first_step": v.first_step, "stop_after": v.stop_after, "state": v.state,
        })).collect();
        json!({"verdicts": verdicts, "checks": self.checks, "screen_rate": self.screen, "unread": self.unread})
    }
}

pub fn compute(report: &Report) -> Result<Computed<'_>, String> {
    report.validate().map_err(str::to_owned)?;
    let q = &report.question;
    let owner = &report.private;
    let country = rules::country(&q.country).unwrap();
    let rows = RowsByRule::new(report, country);
    let checks: BTreeMap<_, _> = report
        .samples
        .iter()
        .map(|(rule, sample)| {
            let count = rows
                .count(rule)
                .ok_or_else(|| "invalid profession sample rule".to_owned())?;
            Ok((
                rule.clone(),
                Check::new(count, sample, rule, owner.pay_floor),
            ))
        })
        .collect::<Result<_, String>>()?;
    let offer = Rate::new(owner.funnel.offer, owner.funnel.applied, (0.002, 0.02));
    let screen = Rate::new(owner.funnel.screen, owner.funnel.applied, (0.02, 0.10));
    let p = (screen.low * SWITCH.0 + screen.high * SWITCH.1) / 2.0;
    let stop = (0.0 < p && p < 1.0).then(|| (0.1_f64.ln() / (1.0 - p).ln()).ceil() as u64);
    let at_ms = careerbrew_vault::clock::aware_at(&report.at)
        .ok_or_else(|| "invalid profession report date".to_owned())?
        .timestamp_millis() as f64;
    let wrong_openings = wrong(report, "openings");
    let wrong_ask = wrong(report, "ask-first");
    let wrong_education = wrong(report, "education");
    let wrong_pay = wrong(report, "pay");
    let reopened: Rows<'_> = rows
        .asks
        .iter()
        .copied()
        .filter(|r| wrong_ask.contains(&r.id))
        .collect();
    let open: Rows<'_> = rows
        .open
        .iter()
        .copied()
        .filter(|r| !wrong_openings.contains(&r.id))
        .chain(reopened.iter().copied())
        .collect();
    let mut verdicts = Vec::new();
    for meaning in &q.meanings {
        let name = &meaning.name;
        let opening_rule = format!("openings:{}", meaning.slug);
        let mine: Rows<'_> = open
            .iter()
            .copied()
            .filter(|r| r.meaning == meaning.slug)
            .collect();
        let texted: Rows<'_> = rows
            .education
            .iter()
            .copied()
            .filter(|r| r.meaning == meaning.slug && !wrong_education.contains(&r.id))
            .collect();
        let openings = &checks[&opening_rule];
        let good: Rows<'_> = rows.openings[&opening_rule]
            .iter()
            .copied()
            .filter(|r| !wrong_openings.contains(&r.id))
            .collect();
        let again: Rows<'_> = reopened
            .iter()
            .copied()
            .filter(|r| r.meaning == meaning.slug)
            .collect();
        let asks: Rows<'_> = ask_companies(&rows.ask_jobs, &meaning.slug, &good)
            .into_iter()
            .filter(|r| !wrong_ask.contains(&r.id))
            .collect();
        let mut needed = vec![opening_rule];
        let mut inputs = json!({
            "country": q.country, "place": q.place, "hours_week": owner.hours_week, "weeks": owner.weeks,
            "hours_application": owner.hours_application, "offer_rate_low": offer.low, "offer_rate_high": offer.high,
            "offer_rate_from": offer.source, "switch_low": SWITCH.0, "switch_high": SWITCH.1, "switch_from": "assumption",
        });
        let mut shares = Vec::new();
        let enough =
            own_level(owner).map(|own| texted.iter().filter(|r| r.education.level <= own).count());
        if let Some(enough) = enough.filter(|_| !texted.is_empty()) {
            needed.push("education".into());
            inputs["education"] = json!(owner.education);
            shares.push(checks["education"].spread(enough as f64 / texted.len() as f64));
        }
        let mut pay = pay_facts(
            &mine
                .iter()
                .copied()
                .filter(|r| !wrong_pay.contains(&r.id))
                .collect::<Vec<_>>(),
            report,
            country,
        );
        if profession_rules::needs_pay_check(owner.pay_floor, pay.floor_share, checks["pay"].status)
        {
            needed.push("pay".into());
        }
        if let Some((low, high)) = pay.floor_share {
            inputs["pay_floor"] = json!(owner.pay_floor);
            shares.push((checks["pay"].spread(low).0, checks["pay"].spread(high).1));
        }
        let any_open = openings.found > 0 || !again.is_empty() || !asks.is_empty();
        let waiting: Vec<_> = needed
            .iter()
            .filter(|r| checks[*r].status != "checked")
            .cloned()
            .collect();
        let stopped: Vec<_> = needed
            .iter()
            .filter(|r| any_open && checks[*r].status == "too many wrong")
            .cloned()
            .collect();
        pay.status = if openings.status == "too many wrong" {
            "not shown"
        } else {
            checks["pay"].status
        };
        if pay.status != "checked" {
            pay.base = PayBand {
                current: pay.base.current,
                ..Default::default()
            };
            pay.total = PayBand {
                current: pay.total.current,
                ..Default::default()
            };
            pay.floor_share = None;
        }
        let read = checks["education"].status == "checked";
        let level_counts: BTreeMap<_, _> = if read {
            levels(&texted).into_iter().collect()
        } else {
            BTreeMap::new()
        };
        let education = json!({
            "own": owner.education, "read": texted.len(), "enough": if read { enough } else { None },
            "levels": level_counts, "checked": read, "onet": report.occupations.get(&meaning.soc).map(|o| o.education.clone()).unwrap_or_else(|| json!({})),
        });
        let openings_text = openings.count_text(again.len(), asks.len());
        use profession_rules::Outlook;
        let outlook;
        let mut estimate = None;
        let text = if !any_open {
            outlook = Outlook::NoOpenings;
            format!("{name}: no opening found here in the sources read, so there is no estimate. It does not mean that there are no jobs.")
        } else if !stopped.is_empty() {
            outlook = Outlook::Withheld;
            profession_rules::withheld(name, &stopped, checks["pay"].labelled - checks["pay"].right)
        } else if !waiting.is_empty() {
            outlook = Outlook::Unchecked;
            format!(
                "{name}: not checked. Label the samples first: {}.",
                waiting.join(", ")
            )
        } else {
            let here = good.len() + again.len() + asks.len();
            let most = openings.high.unwrap_or_default() + again.len() + asks.len();
            let recent = if here == 0 {
                0.0
            } else {
                good.iter()
                    .chain(&again)
                    .chain(&asks)
                    .filter(|r| {
                        r.posted_ms
                            .is_some_and(|ms| ms != 0.0 && at_ms - ms <= RECENT_MS)
                    })
                    .count() as f64
                    / here as f64
            };
            let new = most as f64 * recent * owner.weeks / (52.0 / 12.0);
            let (low_share, high_share) = shares
                .into_iter()
                .fold((1.0, 1.0), |(a, b), (c, d)| (a * c, b * d));
            let low =
                ((openings.low.unwrap_or_default() + again.len()) as f64 * low_share) as usize;
            let mut high = ((most as f64 + new) * high_share - 1e-9).ceil() as usize;
            if high == 0
                && mine
                    .iter()
                    .chain(&asks)
                    .any(|r| may_fit(r, report, country))
            {
                high = 1;
            }
            inputs["jobs_low"] = json!(low);
            inputs["jobs_high"] = json!(high);
            if most == 0 {
                outlook = Outlook::AllRejected;
                format!("{name}: every sample row was wrong, so no opening counts here. Change the job titles of this meaning and check again.")
            } else if high > 0 {
                outlook = Outlook::Estimate;
                let value = Estimate::new(owner, low, high, &offer);
                let kind = match q.place.as_str() {
                    "any" => "any workplace",
                    "office" => "in an office",
                    other => other,
                };
                let mut clauses = vec![
                    format!("{}, {kind}", country.name),
                    format!("within {} weeks", general(owner.weeks)),
                ];
                if !inputs["education"].is_null() {
                    clauses
                        .push("counting only jobs that accept the education you have now".into());
                }
                if !inputs["pay_floor"].is_null() {
                    clauses.push("posted base pay at or above your floor".into());
                }
                let text = if value.wide() {
                    profession_rules::wide_verdict(
                        name,
                        (offer.low, offer.high),
                        (value.n_low as f64, value.n_high as f64),
                        SWITCH,
                    )
                } else {
                    format!(
                        "Estimate: {} chance of at least one offer as {name} ({}).",
                        value.range(),
                        clauses.join("; ")
                    )
                };
                estimate = Some(value);
                text
            } else {
                outlook = Outlook::NoFit;
                let limits: Vec<_> = [
                    ("education", "the education you have now"),
                    ("pay_floor", "your pay floor"),
                ]
                .into_iter()
                .filter_map(|(k, label)| (!inputs[k].is_null()).then_some(label))
                .collect();
                let limits = if limits.is_empty() {
                    "the place you asked for".into()
                } else {
                    limits.join(" and ")
                };
                format!("{name}: openings here: {openings_text}, and none fits {limits}.")
            }
        };
        let state = if estimate.is_some() {
            "estimate"
        } else if !stopped.is_empty() {
            "not shown"
        } else if !waiting.is_empty() {
            "not checked"
        } else {
            "no estimate"
        };
        let (gaps, first_step, stop_after) = if stopped.is_empty() {
            let gaps = gaps(meaning, &texted, report, &checks);
            let step = outlook.step(
                preparation(name, &gaps),
                owner.pay_floor,
                &pay.currency,
                pay.floor_share,
            );
            (gaps, step, stop)
        } else {
            (Vec::new(), String::new(), None)
        };
        verdicts.push(Verdict {
            meaning,
            openings: openings.clone(),
            openings_text,
            pay,
            waiting,
            stopped,
            estimate,
            text,
            education,
            inputs,
            gaps,
            first_step,
            stop_after,
            state,
        });
    }
    let ask: Rows<'_> = rows
        .ask_jobs
        .into_iter()
        .filter(|r| !wrong_ask.contains(&r.id))
        .collect();
    let unread = unread(report, country, &rows.education, ask.len());
    Ok(Computed {
        checks,
        verdicts,
        screen,
        unread,
        ask,
    })
}

fn may_fit(row: &Row, report: &Report, country: &Country) -> bool {
    let owner = &report.private;
    if row.has_text && own_level(owner).is_some_and(|own| row.education.level > own) {
        return false;
    }
    let high = row.pay_here(country, "base").and_then(|p| {
        convert(
            report,
            p.high.as_f64()?,
            &p.currency,
            currency(owner, country),
        )
    });
    !owner
        .pay_floor
        .zip(high)
        .is_some_and(|(floor, high)| floor != 0.0 && high < floor)
}

pub fn general(n: f64) -> String {
    if n == 0.0 {
        return format!("{n:.0}");
    }
    let scientific = format!("{n:.5e}");
    let (mantissa, exponent) = scientific.split_once('e').unwrap();
    let power: i32 = exponent.parse().unwrap();
    if !(-4..6).contains(&power) {
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        return format!("{mantissa}e{power:+03}");
    }
    let decimals = (5 - power) as usize;
    let fixed = format!("{n:.decimals$}");
    if decimals == 0 {
        fixed
    } else {
        fixed.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

fn unread(report: &Report, country: &Country, education: &[&Row], ask_count: usize) -> Vec<String> {
    let mut out = Vec::new();
    let failed: Vec<_> = report
        .boards
        .iter()
        .filter(|b| !b.error.is_empty())
        .collect();
    if !failed.is_empty() {
        let names = failed
            .iter()
            .take(12)
            .map(|b| b.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        out.push(format!(
            "{} of {} job sources could not be read: {names}.",
            failed.len(),
            report.boards.len()
        ));
    }
    let silent = report.rows.iter().filter(|row| !row.has_text).count();
    if silent > 0 {
        out.push(format!("{silent} of {} postings came without their text, so their education and tools are unknown.", report.rows.len()));
    }
    let mut companies = BTreeMap::new();
    for row in education {
        *companies.entry(company_key(&row.company)).or_insert(0usize) += 1;
    }
    if let Some(biggest) = companies
        .values()
        .copied()
        .max()
        .filter(|n| n * 4 > education.len())
    {
        out.push(format!("One company wrote {biggest} of the {} jobs read, so the education and tool shares lean toward it.", education.len()));
    }
    if ask_count > 0 {
        let words = if ask_count == 1 {
            "1 job is open here by its label, but its text opens it".into()
        } else {
            format!("{ask_count} jobs are open here by their label, but their text opens them")
        };
        out.push(format!("{words} to another country only. The low end of a count leaves such a job out and the high end counts it. Ask the employer first."));
    }
    let bare = report
        .rows
        .iter()
        .filter(|row| row.pay.iter().any(|p| p.currency.is_empty()))
        .count();
    if bare > 0 {
        out.push(format!("{bare} postings give pay with a bare \"$\". The currency is unknown, so that pay is not used."));
    }
    out.push(if matches!(country.code, "CA" | "SE") {
        "The national job bank gives only its first results for each meaning, so the real number of openings can be higher."
    } else {
        "No national job bank was read for this country. The counts come from tech company boards and Hacker News, so they are too low for most other jobs."
    }.into());
    let owner = &report.private;
    if own_level(owner).is_none() {
        out.push("Your education is not set, so no verdict says if it is enough: careerbrew jobs profession set --set education=bachelor".into());
    }
    let has_amount = |n: Option<f64>| n.is_some_and(|n| n != 0.0);
    if owner.currency.as_deref().is_none_or(str::is_empty)
        && ((has_amount(owner.current_total)
            && owner
                .current_total_currency
                .as_deref()
                .is_none_or(str::is_empty))
            || has_amount(owner.current_base)
            || has_amount(owner.pay_floor))
    {
        out.push(format!("Your pay has no currency, so it was read as {}: careerbrew jobs profession set --set currency=CAD", country.currency));
    }
    if !has_amount(owner.pay_floor) {
        out.push("Your pay floor is not set, so no verdict includes pay: careerbrew jobs profession set --set pay_floor=100000".into());
    }
    out.extend([
        "The subject of a degree is not checked, only its level.",
        "A licence or registration that the job needs is not checked. Look at the regulator for this country.",
        "O*NET describes jobs in the United States. It can differ here.",
        "A sample finds wrong rows. It cannot find postings that the search missed.",
        "Months without a posting date count as no new jobs.",
    ].map(str::to_owned));
    out
}
