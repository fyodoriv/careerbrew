//! The Job hunt projection, in the order used by the Python HTTP encoder.

use super::compute::{general, grouped, Computed, Gap, Verdict};
use super::model::{Report, Row};
use super::rules::{self, Country, ASK_FIRST, LEVELS, PLACES};
use crate::json::{obj, s, J};

pub const WEB_INPUTS: &[&str] = &["education", "pay_floor", "current_base", "currency"];

pub fn response(me: J, report: J) -> J {
    obj(vec![
        ("report", report),
        ("me", me),
        (
            "countries",
            J::List(
                rules::countries()
                    .iter()
                    .map(|c| J::List(vec![s(c.code), s(c.name)]))
                    .collect(),
            ),
        ),
        ("places", strings(PLACES)),
        ("levels", strings(LEVELS)),
    ])
}

fn strings(values: &[&str]) -> J {
    J::List(values.iter().map(|value| s(*value)).collect())
}

pub fn project(report: &Report, computed: &Computed<'_>, sample_order: &[String]) -> J {
    let q = &report.question;
    let country = rules::country(&q.country).unwrap();
    let meanings = q
        .meanings
        .iter()
        .map(|m| {
            let mut text = format!("{}={}", m.name, m.titles.join(","));
            if !m.soc.is_empty() {
                text.push('@');
                text.push_str(&m.soc);
            }
            s(text)
        })
        .collect();
    let verdicts = computed
        .verdicts
        .iter()
        .map(|v| {
            obj(vec![
                ("name", s(&v.meaning.name)),
                ("text", s(&v.text)),
                ("first_step", s(&v.first_step)),
                (
                    "stop_after",
                    v.stop_after.map_or(J::Null, |n| J::Int(n as i64)),
                ),
                ("state", s(v.state)),
                (
                    "estimate",
                    v.estimate
                        .as_ref()
                        .filter(|e| !e.wide())
                        .map_or(J::Null, |e| s(e.range())),
                ),
            ])
        })
        .collect();
    let samples = sample_order
        .iter()
        .map(|rule| {
            let check = &computed.checks[rule];
            let rows = report.samples[rule]
                .iter()
                .map(|sample| {
                    obj(vec![
                        ("id", s(&sample.row.id)),
                        ("company", s(&sample.row.company)),
                        ("title", s(&sample.row.title)),
                        ("url", s(&sample.row.url)),
                        ("label", s(&sample.label)),
                        ("claim", s(claim(rule, &sample.row, country))),
                    ])
                })
                .collect();
            obj(vec![
                ("rule", s(rule)),
                ("status", s(check.status)),
                ("right", J::Int(check.right as i64)),
                ("labelled", J::Int(check.labelled as i64)),
                ("rows", J::List(rows)),
            ])
        })
        .collect();
    obj(vec![
        ("id", s(&report.id)),
        ("at", s(&report.at)),
        (
            "question",
            obj(vec![
                ("from", s(&q.from)),
                ("to", s(&q.to)),
                ("country", s(&q.country)),
                ("place", s(&q.place)),
                ("meanings", J::List(meanings)),
            ]),
        ),
        ("verdicts", J::List(verdicts)),
        ("tables", J::List(tables(report, computed))),
        ("samples", J::List(samples)),
    ])
}

pub fn claim(rule: &str, row: &Row, country: &Country) -> String {
    match rule {
        "education" => format!(
            "needs: {} | \"{}\"",
            LEVELS[row.education.level], row.education.quote
        ),
        "pay" => ["base", "total"]
            .iter()
            .filter_map(|basis| {
                let p = row.pay_here(country, basis)?;
                Some(format!(
                    "{basis} pay here: {} to {} {} | \"{}\"",
                    grouped(p.low.to_string()),
                    grouped(p.high.to_string()),
                    p.currency,
                    p.quote,
                ))
            })
            .collect::<Vec<_>>()
            .join(" | "),
        "ask-first" => format!(
            "closed to you, another country only | \"{}\"",
            without_ask_prefix(row)
        ),
        "tools" => format!("asks for: {}", row.tools.join(", ")),
        _ => {
            let slug = rule.split_once(':').map_or("", |(_, slug)| slug);
            let place = if row.workplace.is_empty() {
                "workplace not stated"
            } else {
                &row.workplace
            };
            let location: String = row.location.chars().take(120).collect();
            format!("an opening for {slug} here, {place} | {location}")
        }
    }
}

fn without_ask_prefix(row: &Row) -> &str {
    row.why_not.strip_prefix(ASK_FIRST).unwrap_or(&row.why_not)
}

fn table(title: impl Into<String>, headers: &[&str], rows: Vec<J>, empty: &str) -> J {
    obj(vec![
        ("title", s(title)),
        ("headers", strings(headers)),
        ("rows", J::List(rows)),
        ("empty", s(empty)),
    ])
}

fn amount(n: Option<i64>) -> String {
    n.filter(|n| *n != 0)
        .map_or_else(|| "-".into(), |n| grouped(n.to_string()))
}

fn pay(v: &Verdict<'_>) -> [J; 2] {
    [("base", &v.pay.base), ("total", &v.pay.total)].map(|(basis, p)| {
        let mut median = amount(p.median);
        if !p.note.is_empty() {
            median.push_str(&format!(" ({})", p.note));
        }
        J::List(vec![
            s(&v.meaning.name),
            s(basis),
            s(&v.pay.currency),
            s(p.postings.map_or_else(|| "-".into(), |n| n.to_string())),
            s(amount(p.low)),
            s(median),
            s(amount(p.high)),
            s(amount(p.current)),
            s(p.change_pct
                .map_or_else(|| "-".into(), |n| format!("{n:+.1}%"))),
            s(v.pay.status),
        ])
    })
}

fn meanings(v: &Verdict<'_>) -> J {
    let mut row = vec![s(&v.meaning.name)];
    if v.state == "not shown" {
        row.extend((0..4).map(|_| s("not shown")));
        return J::List(row);
    }
    let enough = if !v.education["own"].is_null() && v.education["checked"].as_bool() == Some(true)
    {
        format!(
            "{} of {} postings",
            v.education["enough"], v.education["read"]
        )
    } else {
        "not checked".to_owned()
    };
    let gaps = v
        .gaps
        .iter()
        .map(|gap| match gap {
            Gap::Share {
                what, share, of, ..
            } => format!("{what} ({:.0}% of {of} postings)", share * 100.0),
            Gap::Knowledge { what, points, .. } => {
                format!("{what} (O*NET importance +{})", general(*points))
            }
        })
        .collect::<Vec<_>>()
        .join("; ");
    row.extend([
        s(enough),
        s(if gaps.is_empty() {
            "none found yet".to_owned()
        } else {
            gaps
        }),
        s(&v.first_step),
        s(v.stop_after.map_or_else(
            || "-".into(),
            |n| format!("{n} applications with no interview"),
        )),
    ]);
    J::List(row)
}

fn inputs(v: &Verdict<'_>) -> Option<J> {
    let est = v.estimate.as_ref()?;
    let i = &v.inputs;
    Some(J::List(vec![
        s(&v.meaning.name),
        s(format!(
            "{:.1}% to {:.1}% ({})",
            i["offer_rate_low"].as_f64()? * 100.0,
            i["offer_rate_high"].as_f64()? * 100.0,
            i["offer_rate_from"].as_str()?
        )),
        s(format!(
            "{} to {} ({})",
            general(i["switch_low"].as_f64()?),
            general(i["switch_high"].as_f64()?),
            i["switch_from"].as_str()?
        )),
        s(format!(
            "{} ({} h x {} weeks / {} h)",
            est.planned,
            general(i["hours_week"].as_f64()?),
            general(i["weeks"].as_f64()?),
            general(i["hours_application"].as_f64()?)
        )),
        s(format!("{} to {}", i["jobs_low"], i["jobs_high"])),
        s(est.explanation()),
    ]))
}

fn tables(report: &Report, computed: &Computed<'_>) -> Vec<J> {
    let q = &report.question;
    let verdicts = &computed.verdicts;
    let empty = "Nothing here.";
    let mut result = vec![
        table(
            format!(
                "{} to {}: the verdicts ({}, {})",
                q.from, q.to, q.country, q.place
            ),
            &[
                "Meaning",
                "Chance of one offer",
                "Companies hiring now",
                "Verdict",
            ],
            verdicts
                .iter()
                .map(|v| {
                    J::List(vec![
                        s(&v.meaning.name),
                        s(v.estimate.as_ref().map_or_else(
                            || v.state.to_owned(),
                            |e| {
                                if e.wide() {
                                    "Too uncertain".into()
                                } else {
                                    format!("{} (estimate)", e.range())
                                }
                            },
                        )),
                        s(&v.openings_text),
                        s(&v.text),
                    ])
                })
                .collect(),
            empty,
        ),
        table(
            "What you have, what is missing, and the next step",
            &[
                "Meaning",
                "Education enough",
                "Gaps",
                "First step",
                "Change course after",
            ],
            verdicts.iter().map(meanings).collect(),
            empty,
        ),
        table(
            "Posted yearly pay against yours",
            &[
                "Meaning", "Kind", "Currency", "Postings", "Lowest", "Middle", "Highest",
                "You now", "Change", "Sample",
            ],
            verdicts.iter().flat_map(pay).collect(),
            empty,
        ),
        table(
            "The inputs behind each estimate",
            &[
                "Meaning",
                "Offer rate per application",
                "Switch factor",
                "Applications (n)",
                "Jobs you fit",
                "Formula",
            ],
            verdicts.iter().filter_map(inputs).collect(),
            "No estimate yet: label the samples first.",
        ),
    ];
    if !computed.ask.is_empty() {
        result.push(table(
            "Ask first: the label says here, the text says another country",
            &["Company", "Title", "Label", "Text"],
            computed
                .ask
                .iter()
                .map(|row| {
                    J::List(vec![
                        J::List(vec![s(&row.company), s(&row.url)]),
                        s(&row.title),
                        s(&row.location),
                        s(without_ask_prefix(row)),
                    ])
                })
                .collect(),
            empty,
        ));
    }
    result.push(table(
        "Not read or not checked",
        &["What"],
        computed
            .unread
            .iter()
            .map(|line| J::List(vec![s(line)]))
            .collect(),
        empty,
    ));
    result.push(table(
        "Sources and their terms",
        &["Source", "Terms"],
        report
            .sources
            .iter()
            .map(|source| {
                J::List(vec![
                    J::List(vec![s(&source.name), s(&source.url)]),
                    s(&source.terms),
                ])
            })
            .collect(),
        empty,
    ));
    result
}
