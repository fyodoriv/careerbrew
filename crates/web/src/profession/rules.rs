//! Rules for the facts already captured in a profession report.

use regex::Regex;
use std::collections::BTreeSet;
use std::sync::LazyLock;

pub const PLACES: &[&str] = &["remote", "hybrid", "office", "any"];
pub const LEVELS: &[&str] = &["none", "diploma", "bachelor", "master", "phd"];
pub const ASK_FIRST: &str = "ask first: ";
pub const WRONG_MAX: usize = 6;

pub struct Country {
    pub code: &'static str,
    pub name: &'static str,
    pub currency: &'static str,
    names: Regex,
    cities: Regex,
}

static COUNTRIES: LazyLock<Vec<Country>> = LazyLock::new(|| {
    [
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
    ]
    .into_iter()
    .map(|(code, name, currency, names, cities)| Country {
        code,
        name,
        currency,
        names: Regex::new(names).unwrap(),
        cities: Regex::new(&format!(r"(?i:\b(?:{cities})\b)")).unwrap(),
    })
    .collect()
});

pub fn countries() -> &'static [Country] {
    &COUNTRIES
}

pub fn country(code: &str) -> Option<&'static Country> {
    countries().iter().find(|country| country.code == code)
}

const STATES: &str = "AL AK AZ AR CA CO CT DE FL GA HI ID IL IN IA KS KY LA ME MD MA MI MN MS MO MT NE NV NH NJ NM NY NC ND OH OK OR PA RI SC SD TN TX UT VT VA WA WV WI WY DC";
const PROVINCES: &str = "ON BC QC AB MB SK NS NB NL PE";
const STATE_NAMES: &str = "alabama|alaska|arizona|arkansas|california|colorado|connecticut|delaware|florida|georgia|hawaii|idaho|illinois|indiana|iowa|kansas|kentucky|louisiana|maine|maryland|massachusetts|michigan|minnesota|mississippi|missouri|montana|nebraska|nevada|new hampshire|new jersey|new mexico|north carolina|north dakota|ohio|oklahoma|oregon|pennsylvania|rhode island|south carolina|south dakota|tennessee|texas|utah|vermont|virginia|washington|west virginia|wisconsin|wyoming";
const PROVINCE_NAMES: &str =
    "ontario|qu[eé]bec|british columbia|alberta|manitoba|saskatchewan|nova scotia|new brunswick";
static STATE_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i:\b(?:{STATE_NAMES})\b)")).unwrap());
static PROVINCE_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i:\b(?:{PROVINCE_NAMES})\b)")).unwrap());
static LOCATION_CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*([A-Z]{2})\b").unwrap());
static LOCATION_SEP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[;|·•\n]|\s/\s").unwrap());

fn location_code(part: &str) -> Option<&str> {
    if part.trim_start().starts_with("US-") {
        return None;
    }
    Some(LOCATION_CODE.captures(part)?.get(1)?.as_str())
}

fn one_place(parts: &[&str]) -> BTreeSet<&'static str> {
    let text = parts.join(", ");
    let named: BTreeSet<_> = countries()
        .iter()
        .filter(|c| c.names.is_match(&text))
        .map(|c| c.code)
        .collect();
    if !named.is_empty() {
        return named;
    }
    let cities: BTreeSet<_> = countries()
        .iter()
        .filter(|c| c.cities.is_match(&text))
        .map(|c| c.code)
        .collect();
    let codes: Vec<_> = parts
        .iter()
        .skip(1)
        .filter_map(|p| location_code(p))
        .collect();
    if PROVINCE_NAME.is_match(&text) {
        return BTreeSet::from(["CA"]);
    }
    let own: BTreeSet<_> = cities
        .iter()
        .copied()
        .filter(|c| codes.contains(c))
        .collect();
    if !own.is_empty() {
        return own;
    }
    if PROVINCES.split_whitespace().any(|c| codes.contains(&c)) {
        return BTreeSet::from(["CA"]);
    }
    if STATES.split_whitespace().any(|c| codes.contains(&c)) || STATE_NAME.is_match(&text) {
        return BTreeSet::from(["US"]);
    }
    let named_codes: BTreeSet<_> = codes
        .iter()
        .filter_map(|c| country(c).map(|c| c.code))
        .collect();
    if named_codes.is_empty() {
        cities
    } else {
        named_codes
    }
}

pub fn countries_in(text: &str) -> BTreeSet<&'static str> {
    let mut result = BTreeSet::new();
    let text = careerbrew_career::profession_rules::plain_regions(text);
    for segment in LOCATION_SEP.split(&text) {
        let mut place = Vec::new();
        for part in segment.split(',') {
            let trimmed = part.trim();
            let belongs = location_code(part).is_some()
                || STATE_NAME.find(trimmed).is_some_and(|m| m.start() == 0)
                || PROVINCE_NAME.find(trimmed).is_some_and(|m| m.start() == 0)
                || countries().iter().any(|c| {
                    c.names
                        .find(trimmed)
                        .is_some_and(|m| m.start() == 0 && !trimmed[m.end()..].starts_with('-'))
                });
            if !place.is_empty() && !belongs {
                result.extend(one_place(&place));
                place.clear();
            }
            place.push(part);
        }
        result.extend(one_place(&place));
    }
    result
}

static TITLE_LOCATION: LazyLock<Regex> = LazyLock::new(|| {
    let mut patterns = Vec::new();
    for country in countries() {
        patterns.push(country.names.as_str().to_owned());
        patterns.push(country.cities.as_str().to_owned());
    }
    let codes: BTreeSet<_> = STATES
        .split_whitespace()
        .chain(PROVINCES.split_whitespace())
        .collect();
    patterns.push(format!(
        r", (?:{})\b",
        codes.into_iter().collect::<Vec<_>>().join("|")
    ));
    patterns.push(PROVINCE_NAME.as_str().into());
    patterns.push(r"(?i:\bworldwide\b|\bglobal(?:ly)?\b|\banywhere\b|\bnorth america\b|\bnamer\b|\bamericas\b|\bus ?(?:/|&|and) ?can(?:ada)?\b|\beurope(?:an union)?\b|\bemea\b|\b(?:remote|hybrid|on-?site)\b)|\bEU\b".into());
    Regex::new(&patterns.join("|")).unwrap()
});

// Python applies re.I to the " in" exception as well as "anywhere".
static ANYWHERE_IN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^ [iİı]n").unwrap());
static TITLE_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}_+#]+").unwrap());

pub fn title_key(title: &str) -> String {
    let stripped = TITLE_LOCATION.replace_all(title, |m: &regex::Captures<'_>| {
        let word = m.get(0).unwrap();
        if word.as_str().eq_ignore_ascii_case("anywhere")
            && ANYWHERE_IN.is_match(&title[word.end()..])
        {
            return word.as_str().to_owned();
        }
        " ".to_owned()
    });
    let folded = casefold(&stripped);
    TITLE_WORD
        .find_iter(&folded)
        .map(|m| m.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

pub use careerbrew_learn::casefold;

pub fn wilson(k: usize, n: usize) -> (f64, f64) {
    if n == 0 {
        return (0.0, 1.0);
    }
    let n = n as f64;
    let p = k as f64 / n;
    let zz = 1.96 * 1.96 / n;
    let mid = (p + zz / 2.0) / (1.0 + zz);
    let half = 1.96 * (p * (1.0 - p) / n + zz / (4.0 * n)).sqrt() / (1.0 + zz);
    ((mid - half).max(0.0), (mid + half).min(1.0))
}
