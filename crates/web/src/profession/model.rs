//! A saved report's inputs. The stored result is recomputed from these facts.

use super::rules::{countries_in, Country, LEVELS};
use serde::Deserialize;
use serde_json::Number;
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct Report {
    pub id: String,
    pub at: String,
    pub question: Question,
    pub private: Private,
    pub boards: Vec<Board>,
    pub rates: BTreeMap<String, f64>,
    pub occupations: BTreeMap<String, Occupation>,
    pub rows: Vec<Row>,
    pub samples: BTreeMap<String, Vec<Sample>>,
    pub sources: Vec<Source>,
}

#[derive(Deserialize)]
pub struct Question {
    pub from: String,
    pub to: String,
    pub country: String,
    pub place: String,
    pub meanings: Vec<Meaning>,
    pub from_soc: String,
}

#[derive(Deserialize)]
pub struct Meaning {
    pub name: String,
    pub titles: Vec<String>,
    pub soc: String,
    pub slug: String,
}

#[derive(Deserialize)]
pub struct Private {
    pub education: Option<String>,
    pub currency: Option<String>,
    pub pay_floor: Option<f64>,
    pub current_base: Option<f64>,
    pub current_total: Option<f64>,
    pub current_base_currency: Option<String>,
    pub current_total_currency: Option<String>,
    pub hours_week: f64,
    pub weeks: f64,
    pub hours_application: f64,
    pub skills: Vec<String>,
    pub funnel: Funnel,
}

#[derive(Deserialize)]
pub struct Funnel {
    pub applied: usize,
    pub offer: usize,
    pub screen: usize,
}

#[derive(Deserialize)]
pub struct Occupation {
    pub knowledge: BTreeMap<String, f64>,
    pub education: serde_json::Value,
}

#[derive(Deserialize)]
pub struct Board {
    pub name: String,
    pub error: String,
}

#[derive(Deserialize)]
pub struct Source {
    pub name: String,
    pub url: String,
    pub terms: String,
}

#[derive(Deserialize)]
pub struct Row {
    pub id: String,
    pub meaning: String,
    pub company: String,
    pub title: String,
    pub url: String,
    pub location: String,
    pub workplace: String,
    pub posted_ms: Option<f64>,
    pub open_here: bool,
    pub why_not: String,
    pub has_text: bool,
    pub education: Education,
    pub pay: Vec<Band>,
    pub tools: Vec<String>,
}

#[derive(Deserialize)]
pub struct Education {
    pub level: usize,
    pub quote: String,
}

#[derive(Deserialize)]
pub struct Band {
    pub low: Number,
    pub high: Number,
    pub basis: String,
    pub currency: String,
    pub region: String,
    pub quote: String,
}

#[derive(Deserialize)]
pub struct Sample {
    #[serde(flatten)]
    pub row: Row,
    pub label: String,
}

impl Row {
    pub fn pay_here(&self, country: &Country, basis: &str) -> Option<&Band> {
        self.pay
            .iter()
            .filter(|p| p.basis == basis && !p.currency.is_empty())
            .filter_map(|p| {
                let regions = countries_in(&p.region);
                let priority = if regions.contains(country.code) {
                    0
                } else if regions.is_empty() && p.currency == country.currency {
                    1
                } else if p.region.is_empty() {
                    2
                } else {
                    return None;
                };
                Some((priority, p))
            })
            .min_by_key(|(priority, _)| *priority)
            .map(|(_, p)| p)
    }

    pub fn version_rank(&self, country: &Country) -> (bool, bool, bool) {
        let pay = ["base", "total"].map(|basis| self.pay_here(country, basis));
        let local_pay = pay.iter().flatten().any(|p| {
            p.currency == country.currency || countries_in(&p.region).contains(country.code)
        });
        (
            local_pay,
            countries_in(&self.location).contains(country.code),
            pay.iter().any(Option::is_some),
        )
    }
}

impl Report {
    pub fn validate(&self) -> Result<(), &'static str> {
        if super::rules::country(&self.question.country).is_none()
            || self
                .private
                .education
                .as_deref()
                .is_some_and(|level| !LEVELS.contains(&level))
            || self.private.hours_application <= 0.0
            || self
                .rows
                .iter()
                .chain(self.samples.values().flatten().map(|s| &s.row))
                .any(|row| row.education.level >= LEVELS.len())
            || self
                .question
                .meanings
                .iter()
                .any(|m| !self.samples.contains_key(&format!("openings:{}", m.slug)))
            || ["education", "pay", "tools"]
                .iter()
                .any(|rule| !self.samples.contains_key(*rule))
        {
            return Err("invalid profession report");
        }
        Ok(())
    }
}
