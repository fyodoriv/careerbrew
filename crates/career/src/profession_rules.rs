//! The pure rules the saved profession-switch report needs
//! (`jobs/profession_rules.py`): places, pay, samples and the likelihood
//! arithmetic. Posting text is read by Python's `check`, which saves the facts.

use careerbrew_vault::canon::Canon;
use regex::Regex;
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::sync::OnceLock;

pub const LEVELS: [&str; 5] = ["none", "diploma", "bachelor", "master", "phd"];
pub const PLACES: [&str; 4] = ["remote", "hybrid", "office", "any"];
pub const ASK_FIRST: &str = "ask first: ";
pub const WRONG_MAX: f64 = 6.0;
pub const DAY: i64 = 24 * 3600;

const WORLD: &str = r"(?i:\bworldwide\b|\bglobal(?:ly)?\b|(?P<anywhere>\banywhere\b))";
const NORTH_AMERICA: &str =
    r"(?i:\bnorth america\b|\bnamer\b|\bamericas\b|\bus ?(?:/|&|and) ?can(?:ada)?\b)";
const EUROPE: &str = r"(?i:\beurope(?:an union)?\b|\bemea\b)|\bEU\b";
const STATES: &str = "AL AK AZ AR CA CO CT DE FL GA HI ID IL IN IA KS KY LA ME MD MA MI MN MS MO MT NE NV NH NJ NM NY NC ND OH OK OR PA RI SC SD TN TX UT VT VA WA WV WI WY DC";
const PROVINCES: &str = "ON BC QC AB MB SK NS NB NL PE";
const STATE_NAMES: &str = "alabama|alaska|arizona|arkansas|california|colorado|connecticut|delaware|florida|georgia|hawaii|idaho|illinois|indiana|iowa|kansas|kentucky|louisiana|maine|maryland|massachusetts|michigan|minnesota|mississippi|missouri|montana|nebraska|nevada|new hampshire|new jersey|new mexico|north carolina|north dakota|ohio|oklahoma|oregon|pennsylvania|rhode island|south carolina|south dakota|tennessee|texas|utah|vermont|virginia|washington|west virginia|wisconsin|wyoming";
const PROVINCE_NAMES: &str =
    "ontario|qu[eé]bec|british columbia|alberta|manitoba|saskatchewan|nova scotia|new brunswick";

/// code, name, currency, its names, its cities.
pub const COUNTRIES: [(&str, &str, &str, &str, &str); 12] = [
    ("CA", "Canada", "CAD", r"(?i:\bcanad(?:a|ian)\b)|\bCAN\b", "toronto|vancouver|montr[eé]al|calgary|ottawa|waterloo|kitchener|edmonton|winnipeg|halifax|mississauga"),
    ("US", "United States", "USD", r"(?i:\bunited states\b)|\bUSA?\b|\bU\.S\.", "new york|san francisco|seattle|austin|boston|chicago|los angeles|denver|atlanta"),
    ("GB", "United Kingdom", "GBP", r"(?i:\bunited kingdom\b|\bengland\b|\bscotland\b|\bwales\b)|\bUK\b", "london|manchester|edinburgh|bristol"),
    ("DE", "Germany", "EUR", r"(?i:\bgermany\b|\bdeutschland\b)", "berlin|munich|münchen|hamburg|frankfurt|cologne|köln"),
    ("FR", "France", "EUR", r"(?i:\bfrance\b)", "paris|lyon|toulouse"),
    ("NL", "Netherlands", "EUR", r"(?i:\bnetherlands\b)", "amsterdam|rotterdam|utrecht"),
    ("IE", "Ireland", "EUR", r"(?i:\bireland\b)", "dublin"),
    ("ES", "Spain", "EUR", r"(?i:\bspain\b)", "madrid|barcelona"),
    ("SE", "Sweden", "SEK", r"(?i:\bsweden\b)", "stockholm|gothenburg|göteborg|malmö"),
    ("PL", "Poland", "PLN", r"(?i:\bpoland\b)", "warsaw|krak[oó]w"),
    ("AU", "Australia", "AUD", r"(?i:\baustralia\b)", "sydney|melbourne|brisbane|perth"),
    ("IN", "India", "INR", r"(?i:\bindia\b)", "bangalore|bengaluru|hyderabad|mumbai|delhi|pune"),
];

pub fn country_name(code: &str) -> Option<&'static str> {
    COUNTRIES.iter().find(|c| c.0 == code).map(|c| c.1)
}

pub fn currency_of(code: &str) -> Option<&'static str> {
    COUNTRIES.iter().find(|c| c.0 == code).map(|c| c.2)
}

fn re(source: &str) -> Regex {
    Regex::new(source).unwrap_or_else(|e| panic!("pattern {source}: {e}"))
}

struct Patterns {
    /// Each country's names, in `COUNTRIES` order.
    names: Vec<Regex>,
    name_starts: Vec<Regex>,
    cities: Vec<Regex>,
    code: Regex,
    state_start: Regex,
    state_name: Regex,
    province_start: Regex,
    province_name: Regex,
    segments: Regex,
    place_words: Regex,
    letter: Regex,
}

fn patterns() -> &'static Patterns {
    static CELL: OnceLock<Patterns> = OnceLock::new();
    CELL.get_or_init(|| {
        let mut codes: Vec<&str> = STATES.split(' ').chain(PROVINCES.split(' ')).collect();
        codes.sort_unstable();
        codes.dedup();
        let mut words: Vec<String> = COUNTRIES
            .iter()
            .map(|c| format!(r"{}|(?i:\b(?:{})\b)", c.3, c.4))
            .collect();
        words.push(format!(r", (?:{})\b", codes.join("|")));
        words.push(format!(r"(?i:\b(?:{PROVINCE_NAMES})\b)"));
        words.extend([WORLD, NORTH_AMERICA, EUROPE].map(str::to_owned));
        words.push(r"(?i:\b(?:remote|hybrid|on-?site)\b)".to_owned());
        Patterns {
            names: COUNTRIES.iter().map(|c| re(c.3)).collect(),
            name_starts: COUNTRIES
                .iter()
                .map(|c| re(&format!("^(?:{})", c.3)))
                .collect(),
            cities: COUNTRIES
                .iter()
                .map(|c| re(&format!(r"(?i)\b(?:{})\b", c.4)))
                .collect(),
            code: re(r"^\s*([A-Z]{2})\b"),
            state_start: re(&format!(r"(?i)^\b(?:{STATE_NAMES})\b")),
            state_name: re(&format!(r"(?i)\b(?:{STATE_NAMES})\b")),
            province_start: re(&format!(r"(?i)^\b(?:{PROVINCE_NAMES})\b")),
            province_name: re(&format!(r"(?i)\b(?:{PROVINCE_NAMES})\b")),
            segments: re(r"[;|·•\n]|\s/\s"),
            place_words: re(&words.join("|")),
            letter: re(r"\w"),
        }
    })
}

/// `_CODE.match`: two capitals at the start, but "US-Remote" is a place of its own.
fn code_at(part: &str) -> Option<&str> {
    if part.trim_start().starts_with("US-") {
        return None;
    }
    patterns()
        .code
        .captures(part)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
}

fn one_place(parts: &[&str]) -> BTreeSet<&'static str> {
    let p = patterns();
    let text = parts.join(", ");
    let found = |list: &[Regex]| -> BTreeSet<&'static str> {
        COUNTRIES
            .iter()
            .zip(list)
            .filter(|(_, rx)| rx.is_match(&text))
            .map(|(c, _)| c.0)
            .collect()
    };
    let named = found(&p.names);
    if !named.is_empty() {
        return named;
    }
    let cities = found(&p.cities);
    let codes: Vec<&str> = parts.iter().skip(1).filter_map(|p| code_at(p)).collect();
    if p.province_name.is_match(&text) {
        return BTreeSet::from(["CA"]);
    }
    let own: BTreeSet<&str> = cities
        .iter()
        .copied()
        .filter(|city| codes.contains(city))
        .collect();
    if !own.is_empty() {
        return own;
    }
    if codes.iter().any(|c| PROVINCES.split(' ').any(|p| p == *c)) {
        return BTreeSet::from(["CA"]);
    }
    if codes.iter().any(|c| STATES.split(' ').any(|s| s == *c)) || p.state_name.is_match(&text) {
        return BTreeSet::from(["US"]);
    }
    let coded: BTreeSet<&str> = COUNTRIES
        .iter()
        .map(|c| c.0)
        .filter(|c| codes.contains(c))
        .collect();
    if coded.is_empty() {
        cities
    } else {
        coded
    }
}

fn python_letter(c: char) -> bool {
    c == '_' || careerbrew_policy::text::is_alnum(c)
}

/// True for a character that only one of Python's and Rust's `\w` and `\b` reads
/// as a letter, such as a combining mark.
fn read_apart(c: char) -> bool {
    !c.is_ascii() && python_letter(c) != patterns().letter.is_match(c.encode_utf8(&mut [0; 4]))
}

/// True when Python may find other words in a place text than Rust does.
pub fn reads_apart(text: &str) -> bool {
    text.chars().any(read_apart)
}

/// True when Python finds other place words in a title than Rust does.
pub fn places_differ(title: &str) -> bool {
    if !reads_apart(title) {
        return false;
    }
    // The title as Python's boundaries see it.
    let seen: String = title
        .chars()
        .map(|c| match read_apart(c) {
            false => c,
            true if python_letter(c) => '\u{298}',
            true => '\u{fffd}',
        })
        .collect();
    let words = &patterns().place_words;
    let found = words.find_iter(title).map(|m| m.as_str());
    !found.eq(words.find_iter(&seen).map(|m| m.as_str()))
}

/// "New South Wales" is Australia, not Wales, and "Bavaria, DE" is Germany,
/// not Delaware.
pub fn plain_regions(text: &str) -> Cow<'_, str> {
    static REGIONS: OnceLock<[Regex; 2]> = OnceLock::new();
    let [wales, land] = REGIONS.get_or_init(|| {
        [
            r"(?i)\bnew south wales\b",
            r"(?i)\b(?:bavaria|bayern|baden-württemberg|hesse|hessen|lower saxony|niedersachsen|saxony|sachsen|north rhine-westphalia|nordrhein-westfalen)\s*,\s*(?-i:DE)\b",
        ]
        .map(|pattern| Regex::new(pattern).expect("a fixed pattern"))
    });
    match wales.replace_all(text, "Australia") {
        Cow::Borrowed(text) => land.replace_all(text, "Germany"),
        Cow::Owned(text) => Cow::Owned(land.replace_all(&text, "Germany").into_owned()),
    }
}

/// Whether your skills name this one, as whole words: "django" is not Go.
/// Both are casefolded. A digit or a plural "s" may follow, as in "python3".
pub fn names_skill(skills: &str, name: &str) -> bool {
    names_directly(skills, name)
        || include_str!("profession_skills.tsv")
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .any(|(tool, skill)| name == skill && names_directly(skills, tool))
}

fn names_directly(skills: &str, name: &str) -> bool {
    let joined = |c: char| c.is_alphanumeric() || c == '_';
    !name.is_empty()
        && skills.match_indices(name).any(|(at, _)| {
            let after = &skills[at + name.len()..];
            let after = after.strip_prefix('s').unwrap_or(after);
            !skills[..at].chars().next_back().is_some_and(joined)
                && !after
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_alphabetic() || matches!(c, '_' | '+' | '#'))
        })
}

/// For a pay-dependent estimate, a majority can fail even a short sample.
pub fn pay_wrong_limit(sample: usize, floor: Option<f64>) -> usize {
    let limit = WRONG_MAX as usize;
    if floor.is_some_and(|amount| amount > 0.) {
        limit.min(sample / 2 + 1)
    } else {
        limit
    }
}

pub fn withheld(name: &str, stopped: &[String], wrong_pay: usize) -> String {
    let reason = if stopped.iter().any(|r| r == "pay") && wrong_pay < WRONG_MAX as usize {
        if stopped.len() == 1 {
            "Most sample rows were wrong for pay.".to_owned()
        } else {
            format!(
                "Too many sample rows were wrong for {}.",
                stopped.join(", ")
            )
        }
    } else {
        format!(
            "{WRONG_MAX} or more sample rows were wrong for {}.",
            stopped.join(", ")
        )
    };
    format!("{name}: not shown. {reason} {}", after_wrong_rows(stopped))
}

/// A rejected sample still matters when filtering it removed the last band.
pub fn needs_pay_check(floor: Option<f64>, share: Option<(f64, f64)>, status: &str) -> bool {
    share.is_some() || (floor.is_some_and(|n| n > 0.0) && status == "too many wrong")
}

/// Only an estimate permits the fallback advice to apply. A specific
/// preparation step (for example, checking a licence) can still help
/// before a search finds openings or the sample is complete.
pub enum Outlook {
    NoOpenings,
    Withheld,
    Unchecked,
    AllRejected,
    Estimate,
    NoFit,
}

impl Outlook {
    pub fn step(
        &self,
        preparation: Option<String>,
        floor: Option<f64>,
        currency: &str,
        share: Option<(f64, f64)>,
    ) -> String {
        match self {
            Self::Withheld => String::new(),
            Self::AllRejected => "Change the job titles of this meaning and check again.".into(),
            Self::NoFit => {
                if let (Some(amount), Some((_, 0.0))) = (floor, share) {
                    return format!("No opening meets your pay floor. Look for roles that pay at least {currency} {}.", whole(amount));
                }
                preparation.unwrap_or_else(|| {
                    "Look for openings that match your qualifications and location.".into()
                })
            }
            Self::NoOpenings => {
                preparation.unwrap_or_else(|| "Try other job titles or check more sources.".into())
            }
            Self::Unchecked => preparation
                .unwrap_or_else(|| "Label the sample rows before choosing openings.".into()),
            Self::Estimate => preparation.unwrap_or_else(|| {
                "Apply to the three newest openings in the sample and log each one.".into()
            }),
        }
    }
}

/// What helps after too many wrong rows. Other job titles change which openings
/// are read, not how their pay or degree is read.
pub fn after_wrong_rows(stopped: &[String]) -> &'static str {
    if stopped.iter().any(|rule| rule.starts_with("openings:")) {
        "Change the job titles of this meaning and check again."
    } else {
        "Other job titles do not fix this: the program read these rows wrong. Report one of the wrong lines as a problem."
    }
}

/// Every country a location names, sorted.
pub fn countries_in(text: &str) -> BTreeSet<&'static str> {
    let p = patterns();
    let text = plain_regions(text);
    let text = text.as_ref();
    let mut out = BTreeSet::new();
    for segment in p.segments.split(text) {
        let mut place: Vec<&str> = Vec::new();
        for part in segment.split(',') {
            let bare = part.trim();
            let belongs = code_at(part).is_some()
                || p.state_start.is_match(bare)
                || p.province_start.is_match(bare)
                || p.name_starts.iter().any(|rx| {
                    rx.find(bare)
                        .is_some_and(|m| !bare[m.end()..].starts_with('-'))
                });
            if !place.is_empty() && !belongs {
                out.extend(one_place(&place));
                place.clear();
            }
            place.push(part);
        }
        out.extend(one_place(&place));
    }
    out
}

/// The title without its place, so one job in two cities has one key.
pub fn title_key(title: &str) -> String {
    let p = patterns();
    let bare = p.place_words.replace_all(title, |found: &regex::Captures| {
        // `\banywhere\b(?! in)`: "anywhere in ..." stays.
        let after = found
            .name("anywhere")
            .and_then(|m| title[m.end()..].get(..3));
        match after {
            Some(next) if next.eq_ignore_ascii_case(" in") => found[0].to_owned(),
            _ => " ".to_owned(),
        }
    });
    // Python casefolds: a final sigma is the same letter as any other.
    let bare = careerbrew_tutor::casefold(&bare);
    // Python's `[\w+#]+`: unlike Rust's `\w`, no combining mark is a letter.
    let apart = |c: char| !(matches!(c, '_' | '+' | '#') || careerbrew_policy::text::is_alnum(c));
    bare.split(apart)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// One pay range of a saved posting.
#[derive(Clone, Debug)]
pub struct Pay {
    pub currency: String,
    pub low: i64,
    pub high: i64,
    pub region: String,
    pub basis: String,
    pub quote: String,
}

/// The range that applies in this country; never one for another region.
pub fn pay_here<'a>(ranges: &'a [Pay], country: &str, basis: &str) -> Option<&'a Pay> {
    let own = currency_of(country)?;
    let usable = || {
        ranges
            .iter()
            .filter(|r| r.basis == basis && !r.currency.is_empty())
    };
    usable()
        .find(|r| countries_in(&r.region).contains(country))
        .or_else(|| usable().find(|r| r.currency == own && countries_in(&r.region).is_empty()))
        .or_else(|| usable().find(|r| r.region.is_empty()))
}

/// `statistics.median` of a list that is not empty.
pub fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let half = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[half]
    } else {
        (sorted[half - 1] + sorted[half]) / 2.0
    }
}

/// `format(n, ",")` for the digits of a whole number.
pub fn commas(digits: &str) -> String {
    let (sign, digits) = match digits.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", digits),
    };
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("{sign}{out}")
}

/// `f"{value:,.0f}"`.
pub fn whole(value: f64) -> String {
    commas(&format!("{value:.0}"))
}

/// `f"{value:g}"`: six significant digits.
pub fn general(value: f64) -> Option<String> {
    if value == 0.0 {
        return Some("0".into());
    }
    let science = format!("{value:.5e}");
    let (mantissa, exponent) = science.split_once('e')?;
    let exponent: i32 = exponent.parse().ok()?;
    let trim = |text: &str| {
        if text.contains('.') {
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        } else {
            text.to_owned()
        }
    };
    if (-4..6).contains(&exponent) {
        let places = usize::try_from(5 - exponent).ok()?;
        return Some(trim(&format!("{value:.places$}")));
    }
    let sign = if exponent < 0 { '-' } else { '+' };
    Some(format!(
        "{}e{sign}{:02}",
        trim(mantissa),
        exponent.unsigned_abs()
    ))
}

/// `wilson(k, n)`: the 95% range of a share.
pub fn wilson(k: f64, n: f64) -> (f64, f64) {
    if n <= 0.0 {
        return (0.0, 1.0);
    }
    let z = 1.96_f64;
    let (p, zz) = (k / n, z * z / n);
    let mid = (p + zz / 2.0) / (1.0 + zz);
    let half = z * (p * (1.0 - p) / n + zz / (4.0 * n)).sqrt() / (1.0 + zz);
    ((mid - half).max(0.0), (mid + half).min(1.0))
}

/// A count with its check (`checked`).
#[derive(Clone, Debug)]
pub struct Check {
    pub found: i64,
    pub sampled: i64,
    pub labelled: i64,
    pub right: i64,
    pub status: &'static str,
    /// value, low, high, share_low, when the status is "checked".
    pub values: Option<(i64, i64, i64, f64)>,
}

impl Check {
    pub fn checked(found: usize, labels: &[&str], limit: f64) -> Check {
        let right = labels.iter().filter(|l| **l == "right").count();
        let labelled = labels
            .iter()
            .filter(|l| matches!(**l, "right" | "wrong"))
            .count();
        let rows = labels.len();
        let mut check = Check {
            found: found as i64,
            sampled: rows as i64,
            labelled: labelled as i64,
            right: right as i64,
            status: "checked",
            values: None,
        };
        if labelled < rows || (found > 0 && rows == 0) {
            check.status = "not checked";
        } else if (labelled - right) as f64 >= limit {
            check.status = "too many wrong";
        } else if rows == found {
            let share = if found > 0 {
                right as f64 / found as f64
            } else {
                1.0
            };
            check.values = Some((check.right, check.right, check.right, share));
        } else {
            let share = right as f64 / rows as f64;
            let (low, high) = wilson(right as f64, rows as f64);
            let found = found as f64;
            check.values = Some((
                (found * share).round_ties_even() as i64,
                (found * low).floor() as i64,
                (found * high).ceil() as i64,
                low,
            ));
        }
        check
    }

    pub fn canon(&self) -> Canon {
        let number = |v: Option<i64>| v.map_or(Canon::Null, |v| Canon::Int(v.into()));
        map(vec![
            ("found", Canon::Int(self.found.into())),
            ("sampled", Canon::Int(self.sampled.into())),
            ("labelled", Canon::Int(self.labelled.into())),
            ("right", Canon::Int(self.right.into())),
            ("status", text(self.status)),
            ("value", number(self.values.map(|v| v.0))),
            ("low", number(self.values.map(|v| v.1))),
            ("high", number(self.values.map(|v| v.2))),
            (
                "share_low",
                self.values.map_or(Canon::Null, |v| Canon::Float(v.3)),
            ),
        ])
    }

    /// `count_text`: the count in words.
    pub fn count_text(&self, reopened: usize, ask: usize) -> String {
        if self.status == "too many wrong" {
            let wrong = self.labelled - self.right;
            return format!("not shown ({wrong} of {} sample rows wrong)", self.sampled);
        }
        let Some((value, ..)) = self.values else {
            return format!(
                "not checked ({} of {} sample rows labeled)",
                self.labelled, self.sampled
            );
        };
        let value = value + reopened as i64;
        let mut notes = Vec::new();
        if self.sampled > 0 || (reopened == 0 && ask == 0) {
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
        let top = if ask > 0 {
            format!(" to {}", value + ask as i64)
        } else {
            String::new()
        };
        format!("{value}{top} ({})", notes.join("; "))
    }
}

pub fn text(value: impl Into<String>) -> Canon {
    Canon::Str(value.into())
}

pub fn map(items: Vec<(&str, Canon)>) -> Canon {
    Canon::Map(items.into_iter().map(|(k, v)| (text(k), v)).collect())
}

pub fn percent(value: f64) -> String {
    format!("{:.0}%", value * 100.0)
}

/// `range_text`, from the two rounded ends.
pub fn range_text(low: f64, high: f64) -> String {
    format!("{} to {}", percent(low), percent(high))
}

/// Estimates have already been rounded to thousandths.
pub fn wide(low: f64, high: f64) -> bool {
    (high * 1000.0).round() - (low * 1000.0).round() > 500.0
}

/// Compare the relative spreads of the three factors in the offer estimate.
pub fn wide_verdict(name: &str, rate: (f64, f64), jobs: (f64, f64), switch: (f64, f64)) -> String {
    let reason = if rate.0 == 0.0
        || (rate.1 * jobs.0 >= jobs.1 * rate.0 && rate.1 * switch.0 >= switch.1 * rate.0)
    {
        "your past applications give too little evidence about your offer rate"
    } else if jobs.1 * switch.0 >= switch.1 * jobs.0 {
        "it is unclear how many openings fit you"
    } else {
        "we do not know how switching fields will affect your offer rate"
    };
    format!("We cannot estimate your chance of an offer as {name} yet because {reason}.")
}

/// `stop_line`: applications with no interview before a change of course.
pub fn stop_line(screen_low: f64, screen_high: f64) -> Option<i64> {
    let p = (screen_low + screen_high) / 2.0;
    (0.0 < p && p < 1.0).then(|| (0.1_f64.ln() / (1.0 - p).ln()).ceil() as i64)
}

/// The conditions a verdict text states that no input models (`unmodelled`).
pub fn unmodelled(said: &str, modelled: impl Fn(&str) -> bool) -> bool {
    static CELL: OnceLock<Vec<(&str, Regex)>> = OnceLock::new();
    let conditions = CELL.get_or_init(|| {
        vec![
            (
                "place",
                re(r"(?i)\b(?:remote|hybrid|office|on-?site|canada|country)\b"),
            ),
            (
                "education",
                re(r"(?i)\b(?:education|degree|bachelor|master|ph\.?d|diploma)"),
            ),
            (
                "pay_floor",
                re(r"(?i)\b(?:pay|pays|paid|salary|earn|floor|income)\b|[$€£]"),
            ),
            ("weeks", re(r"(?i)\b(?:weeks?|months?|years?|hours?)\b")),
        ]
    });
    conditions
        .iter()
        .any(|(key, words)| words.is_match(said) && !modelled(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    // #1223: Python matched inside words and places. The native answer differs
    // on purpose.

    #[test]
    fn tools_cover_their_underlying_skills_in_one_direction() {
        for (tool, skill) in [
            ("typescript", "javascript"),
            ("react", "javascript"),
            ("next.js", "react"),
            ("next.js", "javascript"),
            ("postgresql", "sql"),
            ("mysql", "sql"),
            ("react native", "javascript"),
            ("typescript5", "javascript"),
            ("postgresql16", "sql"),
            ("mysql8", "sql"),
        ] {
            assert!(names_skill(tool, skill), "{tool} covers {skill}");
            assert!(!names_skill(skill, tool));
        }
        assert!(!names_skill("reactive", "javascript"));
        assert!(!names_skill("preact", "javascript"));
    }

    #[test]
    fn only_a_viable_search_can_recommend_applying() {
        for (outlook, expected) in [
            (Outlook::NoOpenings, "Try other job titles"),
            (Outlook::Unchecked, "Label the sample"),
            (Outlook::AllRejected, "Change the job titles"),
            (Outlook::NoFit, "Look for openings"),
            (Outlook::Estimate, "Apply to"),
        ] {
            assert!(outlook.step(None, None, "CAD", None).starts_with(expected));
        }
        assert_eq!(Outlook::Withheld.step(None, None, "CAD", None), "");
    }

    #[test]
    fn only_more_than_fifty_points_is_too_wide() {
        assert!(!wide(0.18, 0.68));
        assert!(wide(0.18, 0.681));
    }

    #[test]
    fn a_skill_is_a_whole_word_of_your_skills() {
        let skills = "django | c++ | python3 | rest apis | node.js";
        for (name, known) in [
            ("go", false),
            ("django", true),
            ("c++", true),
            ("python", true),
            ("rest api", true),
            ("node.js", true),
            ("api", true),
            ("ode.js", false),
        ] {
            assert_eq!(names_skill(skills, name), known, "{name}");
        }
    }

    #[test]
    fn a_region_name_does_not_add_a_second_country() {
        for (place, countries) in [
            ("Sydney, New South Wales", vec!["AU"]),
            ("New South Wales", vec!["AU"]),
            ("Cardiff, Wales", vec!["GB"]),
            ("Munich, Bavaria, DE", vec!["DE"]),
            ("Frankfurt, Hesse, DE", vec!["DE"]),
            ("Wilmington, DE", vec!["US"]),
            ("Berlin, DE", vec!["DE"]),
        ] {
            let read: Vec<_> = countries_in(place).into_iter().collect();
            assert_eq!(read, countries, "{place}");
        }
    }
}
