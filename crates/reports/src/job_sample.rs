//! The job-market posting sample (#1293): reads saved or live answers of public
//! job boards, applies the rules of `config/job-sample.yaml`, and prints the
//! medians and postings in the format of `knowledge/job-market.yaml`.
//! The result depends only on the answers, the rules and the date.

use careerbrew_sources::transport::Transport;
use regex::Regex;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::time::Duration;

const HOSTS: [&str; 3] = [
    "boards-api.greenhouse.io",
    "api.ashbyhq.com",
    "api.lever.co",
];
/// A smaller number is an hourly or monthly figure, not a salary per year.
const LEAST_SALARY: i64 = 30_000;

pub const USAGE: &str = "usage: job-sample (--saved DIR | --live) [--date YYYY-MM-DD] \
[--rows FILE] [--rules FILE] [--timeout SECONDS] [--pause SECONDS]";

/// Where the answers come from.
pub enum Source<'a> {
    Saved(&'a Path),
    /// A time limit for each board and a pause between two boards.
    Live {
        timeout: Duration,
        pause: Duration,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct Pay {
    low: i64,
    high: i64,
    currency: Option<String>,
    /// The words before the range: they can name the city it is for.
    label: String,
}

struct Ad {
    title: String,
    places: Vec<String>,
    url: String,
    pay: Vec<Pay>,
}

#[derive(Clone)]
struct Posting {
    /// Positions in the rules: role (0 ai, 1 ml), city, level (0 senior, 1 staff).
    group: (usize, usize, usize),
    /// The company's name in one form, so that each company counts once.
    company: String,
    /// The name in the row's id: the board's, when the company has one.
    slug: String,
    title: String,
    low: i64,
    high: i64,
    url: String,
}

struct City {
    name: String,
    short: String,
    currency: String,
    places: Regex,
    /// The words that say a pay range is for this city or its country.
    marks: Regex,
    country_wide: Option<String>,
}

struct Rules {
    title_words: Regex,
    job_words: Regex,
    ml_words: Regex,
    left_out: Regex,
    /// Senior first, so that its position is its place in the output.
    levels: Vec<(String, Regex)>,
    cities: Vec<City>,
    boards: Vec<(String, String, String)>,
    /// The rules in words, for the head of the output.
    head: String,
}

const ROLES: [(&str, &str); 2] = [("ai-engineer", "ai"), ("ml-engineer", "ml")];

fn yaml(text: &str) -> Result<Value, String> {
    let canon = careerbrew_vault::json_yaml::yaml_read(text).map_err(|error| error.to_string())?;
    Ok(careerbrew_setup::value::from_canon(&canon))
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or("")
}

fn rows<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn words(row: &Value, key: &str) -> Vec<String> {
    rows(row, key)
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn any_word(words: &[String]) -> Result<Regex, String> {
    if words.is_empty() {
        return Err("a word list in the rules is empty".into());
    }
    let list: Vec<String> = words.iter().map(|word| regex::escape(word)).collect();
    Regex::new(&format!(r"(?i)\b(?:{})\b", list.join("|"))).map_err(|error| error.to_string())
}

fn parse_rules(source: &str) -> Result<Rules, String> {
    let file = yaml(source)?;
    let mut levels = Vec::new();
    for name in ["senior", "staff"] {
        let row = rows(&file, "levels")
            .iter()
            .find(|row| text(row, "name") == name)
            .ok_or_else(|| format!("the rules have no level {name}"))?;
        levels.push((name.to_owned(), any_word(&words(row, "words"))?));
    }
    let mut cities = Vec::new();
    let mut said = Vec::new();
    for row in rows(&file, "cities") {
        let places = words(row, "places");
        let country = Some(text(row, "country_wide")).filter(|country| !country.is_empty());
        let wide = country.map_or(String::new(), |c| format!(" or all of {c}"));
        said.push(format!(
            "{} ({}): {}{wide}",
            text(row, "name"),
            text(row, "currency"),
            places.join(", ")
        ));
        let currency = text(row, "currency");
        // "US" counts in capitals only: "join us" names no country.
        let nation = match currency {
            "USD" => r"\bUS\b|\bU\.S\.|\bUSA\b|(?i:\bUnited States\b)",
            "CAD" => r"(?i:\bCanad(?:a|ian)\b)",
            _ => return Err(format!("the rules have no country words for {currency}")),
        };
        let found = any_word(&places)?;
        let marks = Regex::new(&format!("{nation}|(?:{})", found.as_str()))
            .map_err(|error| error.to_string())?;
        cities.push(City {
            marks,
            name: text(row, "name").into(),
            short: text(row, "short").into(),
            currency: currency.into(),
            places: found,
            country_wide: country.map(str::to_lowercase),
        });
    }
    let boards = rows(&file, "boards")
        .iter()
        .map(|row| {
            (
                text(row, "kind").to_owned(),
                text(row, "slug").to_owned(),
                text(row, "company").to_owned(),
            )
        })
        .collect();
    let head = format!(
        "# Title words: {}; with {}.\n# Titles left out: {}.\n# Levels: plain Senior or Staff.\n# Places and currency: {}.\n# One posting per company: the middle one.\n",
        words(&file, "title_words").join(", "),
        words(&file, "job_words").join(" or "),
        words(&file, "titles_left_out").join(", "),
        said.join("; "),
    );
    Ok(Rules {
        title_words: any_word(&words(&file, "title_words"))?,
        job_words: any_word(&words(&file, "job_words"))?,
        ml_words: any_word(&words(&file, "ml_words"))?,
        left_out: any_word(&words(&file, "titles_left_out"))?,
        levels,
        cities,
        boards,
        head,
    })
}

/// HTML to plain text. Greenhouse sends its HTML with the markup escaped, so
/// the entities are read before and after the tags go.
fn plain(html: &str) -> String {
    fn unescape(text: &str) -> String {
        text.replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&#39;", "'")
            .replace("&nbsp;", " ")
            .replace("&mdash;", "—")
            .replace("&ndash;", "–")
            .replace("&amp;", "&")
    }
    let tags = Regex::new(r"<[^>]*>").expect("a fixed pattern");
    let text = unescape(&tags.replace_all(&unescape(html), " "));
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn amount(text: &str) -> Option<i64> {
    let text = text.replace([',', ' '], "");
    let number = match text.strip_suffix(['K', 'k']) {
        Some(thousands) => thousands.parse::<f64>().ok()? * 1000.0,
        None => text.parse::<f64>().ok()?,
    };
    Some(number.round() as i64)
}

/// The salary ranges written in a text.
fn pay_in_text(text: &str) -> Vec<Pay> {
    let number = r"(\d{2,3}(?:,\d{3})+(?:\.\d+)?|\d{2,3}(?:\.\d+)?\s?[Kk]\b)";
    let range = Regex::new(&format!(
        r"(?:(?:\b(CAD|USD)\s*|(CA|C|US)?)(\$)\s?)?{number}\s*(CAD|USD)?\s*(?:-|–|—|\bto\b|\band\b)\s*(?:(?:\b(CAD|USD)\s*|(?:CA|C|US)?)\$\s?)?{number}(?:\s*(CAD|USD)\b)?"
    ))
    .expect("a fixed pattern");
    let mut found = Vec::new();
    let mut end = 0;
    while let Some(row) = range.captures_at(text, end) {
        let whole = row.get(0).expect("group 0 is the match");
        let group = |index| row.get(index).map(|m: regex::Match| m.as_str());
        let before = &text[end..whole.start()];
        // A code after this range opens the next one only when this range has
        // another code, and a range starts at it with no code after its own
        // numbers. A match that starts at a code has only that code in front
        // of its dollar sign. With no other code ("$1-$2 CAD $3-$4") either
        // range could own it, so it stays here, as before.
        let other = [1, 2, 5, 6].into_iter().any(|index| group(index).is_some());
        let next = row.get(8).filter(|code| {
            other
                && range.captures_at(text, code.start()).is_some_and(|found| {
                    found.get(0).map(|m| m.start()) == Some(code.start()) && found.get(8).is_none()
                })
        });
        end = next.map_or(whole.end(), |code| code.start());
        let after = group(8).filter(|_| next.is_none());
        // A code after a number wins over one before the dollar sign.
        let currency = after
            .or(group(5))
            .or(group(1))
            .or(group(6))
            .map(str::to_owned)
            .or(match group(2) {
                Some("CA" | "C") => Some("CAD".to_owned()),
                Some("US") => Some("USD".to_owned()),
                _ => None,
            });
        // Without a dollar sign or a currency code, the numbers are not pay.
        if group(3).is_none() && currency.is_none() {
            continue;
        }
        let (Some(low), Some(high)) = (group(4).and_then(amount), group(7).and_then(amount)) else {
            continue;
        };
        if low < LEAST_SALARY || high < low {
            continue;
        }
        let skip = before.chars().count().saturating_sub(160);
        found.push(Pay {
            low,
            high,
            currency,
            label: before.chars().skip(skip).collect(),
        });
    }
    found
}

fn number(value: Option<&Value>) -> Option<i64> {
    value?.as_f64().map(|n| n.round() as i64)
}

fn pay_of(low: Option<i64>, high: Option<i64>, currency: &str, label: &str) -> Option<Pay> {
    let (low, high) = (low?, high?);
    (low >= LEAST_SALARY && high >= low).then(|| Pay {
        low,
        high,
        currency: Some(currency.to_owned()),
        label: label.to_owned(),
    })
}

fn greenhouse(job: &Value) -> Ad {
    Ad {
        title: text(job, "title").into(),
        places: vec![text(&job["location"], "name").into()],
        url: text(job, "absolute_url").into(),
        pay: pay_in_text(&plain(text(job, "content"))),
    }
}

fn ashby(job: &Value) -> Ad {
    let mut places = vec![text(job, "location").to_owned()];
    for other in rows(job, "secondaryLocations") {
        places.push(text(other, "location").to_owned());
    }
    let pay_data = &job["compensation"];
    let mut pay = Vec::new();
    for tier in rows(pay_data, "compensationTiers") {
        for part in rows(tier, "components") {
            if text(part, "compensationType") == "Salary" && text(part, "interval") == "1 YEAR" {
                pay.extend(pay_of(
                    number(part.get("minValue")),
                    number(part.get("maxValue")),
                    text(part, "currencyCode"),
                    text(tier, "title"),
                ));
            }
        }
    }
    Ad {
        title: text(job, "title").into(),
        places,
        url: text(job, "jobUrl").into(),
        pay,
    }
}

fn lever(job: &Value) -> Ad {
    let categories = &job["categories"];
    let mut places = vec![text(categories, "location").to_owned()];
    places.extend(words(categories, "allLocations"));
    let range = &job["salaryRange"];
    let mut pay = Vec::new();
    if text(range, "interval").contains("year") {
        pay.extend(pay_of(
            number(range.get("min")),
            number(range.get("max")),
            text(range, "currency"),
            "",
        ));
    }
    if pay.is_empty() {
        let body = [text(job, "descriptionPlain"), text(job, "additionalPlain")].join(" ");
        pay = pay_in_text(&plain(&body));
    }
    Ad {
        title: text(job, "text").into(),
        places,
        url: text(job, "hostedUrl").into(),
        pay,
    }
}

/// How one kind of board states an ad.
type Reader = fn(&Value) -> Ad;

/// The ads of one board's answer.
fn ads(kind: &str, answer: &Value) -> Result<Vec<Ad>, String> {
    let (list, read): (_, Reader) = match kind {
        "greenhouse" => (answer["jobs"].as_array(), greenhouse),
        "ashby" => (answer["jobs"].as_array(), ashby),
        "lever" => (answer.as_array(), lever),
        other => return Err(format!("unknown board kind {other}")),
    };
    Ok(list
        .ok_or("the answer has no job list")?
        .iter()
        .map(read)
        .collect())
}

fn url(kind: &str, slug: &str) -> String {
    match kind {
        "greenhouse" => {
            format!("https://boards-api.greenhouse.io/v1/boards/{slug}/jobs?content=true")
        }
        "ashby" => {
            format!("https://api.ashbyhq.com/posting-api/job-board/{slug}?includeCompensation=true")
        }
        _ => format!("https://api.lever.co/v0/postings/{slug}?mode=json"),
    }
}

fn in_city(city: &City, places: &[String]) -> bool {
    let split = Regex::new(r"(?i)[;|/•]|\bor\b|\band\b").expect("a fixed pattern");
    let found = places
        .iter()
        .flat_map(|place| split.split(place))
        .any(|part| {
            if city.places.is_match(part) {
                return true;
            }
            let Some(country) = &city.country_wide else {
                return false;
            };
            let lower = part.to_lowercase();
            let left: Vec<&str> = lower
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| !matches!(*word, "" | "remote" | "within" | "anywhere" | "in"))
                .collect();
            left == [country.as_str()]
        });
    found
}

/// Whether the country or city that a range's label names last has another
/// currency. A range with no currency code is then not this city's pay.
fn elsewhere(rules: &Rules, city: &City, label: &str) -> bool {
    rules
        .cities
        .iter()
        .filter_map(|other| {
            let last = other.marks.find_iter(label).last()?;
            Some((last.start(), other.currency != city.currency))
        })
        .max()
        .is_some_and(|(_, other_currency)| other_currency)
}

/// The range for a city: in its currency, and the one whose label names it when
/// there are several (else the highest). A range with no currency code counts
/// only when the ad counts in one city and its label names no other country.
fn pay_for<'a>(rules: &Rules, city: &City, pay: &'a [Pay], only_city: bool) -> Option<&'a Pay> {
    let fits: Vec<&Pay> = pay
        .iter()
        .filter(|p| match &p.currency {
            Some(currency) => *currency == city.currency,
            None => only_city && !elsewhere(rules, city, &p.label),
        })
        .collect();
    let named = fits.iter().find(|p| {
        city.places.is_match(&p.label)
            || city
                .country_wide
                .as_ref()
                .is_some_and(|country| p.label.to_lowercase().contains(country.as_str()))
    });
    named
        .copied()
        .or_else(|| fits.iter().copied().max_by_key(|p| (p.low, p.high)))
}

struct Matched {
    role: usize,
    level: usize,
}

fn matched(rules: &Rules, title: &str) -> Option<Matched> {
    if !rules.title_words.is_match(title)
        || !rules.job_words.is_match(title)
        || rules.left_out.is_match(title)
    {
        return None;
    }
    let level = (0..rules.levels.len())
        .rev()
        .find(|&at| rules.levels[at].1.is_match(title))?;
    Some(Matched {
        role: usize::from(rules.ml_words.is_match(title)),
        level,
    })
}

fn company_slug(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_lowercase()
}

/// Rows added by hand (a board that blocks scripts): the output's own format.
fn hand_rows(rules: &Rules, source: &str) -> Result<Vec<Posting>, String> {
    let file = yaml(source)?;
    let mut found = Vec::new();
    for row in rows(&file, "postings") {
        let title = text(row, "title");
        let bad = |what: &str| format!("--rows: \"{title}\" has no valid {what}");
        let company = title.split(',').next().unwrap_or("").trim();
        if company.is_empty() || company == title {
            return Err(bad("title (\"Company, Title\")"));
        }
        let role = ROLES
            .iter()
            .position(|(role, _)| *role == text(row, "role"))
            .ok_or_else(|| bad("role"))?;
        let city = rules
            .cities
            .iter()
            .position(|city| city.name == text(row, "city"))
            .ok_or_else(|| bad("city"))?;
        let level = rules
            .levels
            .iter()
            .position(|(level, _)| level == text(row, "level"))
            .ok_or_else(|| bad("level"))?;
        // A board's company by its name or its board name, as one company.
        let typed = company_slug(company);
        let (name, slug) = rules
            .boards
            .iter()
            .find(|(_, slug, name)| company_slug(name) == typed || company_slug(slug) == typed)
            .map_or_else(
                || (typed.clone(), typed.clone()),
                |(_, slug, name)| (company_slug(name), company_slug(slug)),
            );
        found.push(Posting {
            group: (role, city, level),
            company: name,
            slug,
            title: title.into(),
            low: number(row.get("low")).ok_or_else(|| bad("low"))?,
            high: number(row.get("high")).ok_or_else(|| bad("high"))?,
            url: text(row, "source").into(),
        });
    }
    Ok(found)
}

/// One posting for each company in each city, role and level: the middle one.
fn middle_ones(postings: Vec<Posting>) -> Vec<Posting> {
    let mut companies: BTreeMap<_, Vec<Posting>> = BTreeMap::new();
    for posting in postings {
        companies
            .entry((posting.group, posting.company.clone()))
            .or_default()
            .push(posting);
    }
    companies
        .into_values()
        .map(|mut ads| {
            ads.sort_by(|a, b| (a.low + a.high, &a.url).cmp(&(b.low + b.high, &b.url)));
            ads.swap_remove((ads.len() - 1) / 2)
        })
        .collect()
}

/// The median of the values, rounded to a thousand.
fn median(mut values: Vec<i64>) -> i64 {
    values.sort_unstable();
    let twice = values[(values.len() - 1) / 2] + values[values.len() / 2];
    (twice + 1000) / 2000 * 1000
}

fn quoted(text: &str) -> String {
    Value::from(text).to_string()
}

fn print(rules: &Rules, postings: &[Posting], date: &str) -> String {
    let mut groups: BTreeMap<_, Vec<&Posting>> = BTreeMap::new();
    for posting in postings {
        groups.entry(posting.group).or_default().push(posting);
    }
    let mut out = String::from("pay:\n");
    for (&(role, city, level), ads) in &groups {
        let (role, city, level) = (ROLES[role].0, &rules.cities[city], &rules.levels[level].0);
        let short = &city.short;
        let count = ads.len();
        let few = if count < 3 {
            " Too few to trust alone."
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "  - {{id: \"{short}-{role}-{level}\", city: \"{}\", currency: \"{}\", role: \"{role}\", level: \"{level}\", low: {}, mid: {}, high: {}, salary_only: true, reports: {count}, basis: \"postings\", notes: \"Medians of {count} companies' posted salary ranges, one posting each ([[postings]]). No bonus or stock.{few}\", source: {}, confidence: \"estimate\"}}",
            city.name,
            city.currency,
            median(ads.iter().map(|ad| ad.low).collect()),
            // The middle of each posting's range.
            median(ads.iter().map(|ad| (ad.low + ad.high) / 2).collect()),
            median(ads.iter().map(|ad| ad.high).collect()),
            quoted(&ads[0].url),
        );
    }
    out.push_str("\npostings:\n");
    for ((role, city, level), ads) in &groups {
        let (role, short) = (ROLES[*role], &rules.cities[*city]);
        let level = &rules.levels[*level].0;
        for ad in ads {
            let _ = writeln!(
                out,
                "  - {{id: \"{}-{}-{level}-{}\", city: \"{}\", currency: \"{}\", role: \"{}\", level: \"{level}\", title: {}, low: {}, high: {}, date: \"open {date}\", source: {}, confidence: \"verified\"}}",
                short.short,
                role.1,
                ad.slug,
                short.name,
                short.currency,
                role.0,
                quoted(&ad.title),
                ad.low,
                ad.high,
                quoted(&ad.url),
            );
        }
    }
    out
}

/// The whole sample as YAML. A board that cannot be read is named in a comment.
pub fn sample(
    rules: &str,
    hand: Option<&str>,
    source: &Source,
    date: &str,
) -> Result<String, String> {
    let rules = parse_rules(rules)?;
    let allowed: Vec<String> = HOSTS.map(str::to_owned).to_vec();
    let mut postings = match hand {
        Some(text) => hand_rows(&rules, text)?,
        None => Vec::new(),
    };
    let mut notes = Vec::new();
    let mut read = 0;
    for (at, (kind, slug, company)) in rules.boards.iter().enumerate() {
        let transport = match source {
            Source::Saved(folder) => Transport::Recorded(folder.to_path_buf()),
            Source::Live { timeout, pause } => {
                if at > 0 {
                    std::thread::sleep(*pause);
                }
                Transport::Network { deadline: None }.within(*timeout)
            }
        };
        let found = transport
            .get_json(&url(kind, slug), &[], Some(&allowed))
            .map_err(|error| error.message)
            .and_then(|answer| ads(kind, &answer));
        let found = match found {
            Ok(found) => found,
            Err(error) => {
                notes.push(format!(
                    "# Not read: {company} ({kind}: {}). Add its ads by hand with --rows.",
                    error.replace('\n', " ")
                ));
                continue;
            }
        };
        read += 1;
        let mut unpaid = 0;
        for ad in found {
            let Some(kept) = matched(&rules, &ad.title) else {
                continue;
            };
            let cities: Vec<usize> = (0..rules.cities.len())
                .filter(|&at| in_city(&rules.cities[at], &ad.places))
                .collect();
            for &city in &cities {
                let Some(pay) = pay_for(&rules, &rules.cities[city], &ad.pay, cities.len() == 1)
                else {
                    unpaid += 1;
                    continue;
                };
                postings.push(Posting {
                    group: (kept.role, city, kept.level),
                    company: company_slug(company),
                    slug: company_slug(slug),
                    title: format!("{company}, {}", ad.title.trim()),
                    low: pay.low,
                    high: pay.high,
                    url: ad.url.clone(),
                });
            }
        }
        if unpaid > 0 {
            notes.push(format!(
                "# {company}: {unpaid} matching ad(s) state no pay range in the city's currency."
            ));
        }
    }
    let postings = middle_ones(postings);
    if postings.is_empty() {
        return Err(format!(
            "no posting matched; {read} of {} board(s) were read\n{}",
            rules.boards.len(),
            notes.join("\n")
        ));
    }
    notes.sort();
    let mut out = format!(
        "# Posting sample of {date}: {read} of {} board(s) read.\n{}",
        rules.boards.len(),
        rules.head
    );
    for note in notes {
        out.push_str(&note);
        out.push('\n');
    }
    out.push_str(&print(&rules, &postings, date));
    Ok(out)
}

/// The command line: flags only. `today` is the date when `--date` is absent.
pub fn run(args: &[String], default_rules: &str, today: &str) -> Result<String, String> {
    let (mut saved, mut live, mut date) = (None, false, today.to_owned());
    let (mut rules, mut hand) = (default_rules.to_owned(), None);
    let (mut timeout, mut pause) = (30, 1);
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        if flag == "--live" {
            live = true;
            continue;
        }
        let value = args.next().ok_or(USAGE)?;
        let file = || std::fs::read_to_string(value).map_err(|error| format!("{value}: {error}"));
        let seconds = || value.parse::<u64>().map_err(|_| USAGE.to_owned());
        match flag.as_str() {
            "--saved" => saved = Some(value.clone()),
            "--date" => date = value.clone(),
            "--rules" => rules = file()?,
            "--rows" => hand = Some(file()?),
            "--timeout" => timeout = seconds()?,
            "--pause" => pause = seconds()?,
            _ => return Err(USAGE.into()),
        }
    }
    let source = match (&saved, live) {
        (Some(folder), false) => Source::Saved(Path::new(folder)),
        (None, true) => Source::Live {
            timeout: Duration::from_secs(timeout.max(1)),
            // A polite pause: never less than a second between two boards.
            pause: Duration::from_secs(pause.max(1)),
        },
        _ => return Err(USAGE.into()),
    };
    chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d").map_err(|_| USAGE.to_owned())?;
    sample(&rules, hand.as_deref(), &source, &date)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: &str = include_str!("../../../config/job-sample.yaml");
    const SAVED: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/job-sample"
    );

    /// The written rules with the synthetic boards in place of the real ones.
    fn rules(boards: &[&str]) -> String {
        let head = RULES.split("boards:\n").next().expect("boards are last");
        format!("{head}boards:\n{}\n", boards.join("\n"))
    }

    const EXAMPLE: &str = "  - {kind: greenhouse, slug: exampleco, company: ExampleCo}";
    const SAMPLE: &str = "  - {kind: ashby, slug: sampleco, company: SampleCo}";
    const TESTCO: &str = "  - {kind: lever, slug: testco, company: TestCo}";
    const BLOCKED: &str = "  - {kind: greenhouse, slug: blockedco, company: BlockedCo}";

    fn saved(rules: &str, hand: Option<&str>) -> String {
        sample(rules, hand, &Source::Saved(Path::new(SAVED)), "2026-01-05").expect("a sample")
    }

    fn line<'a>(out: &'a str, id: &str) -> &'a str {
        let start = format!("  - {{id: \"{id}\"");
        out.lines()
            .find(|line| line.starts_with(&start))
            .unwrap_or_else(|| panic!("no row {id} in\n{out}"))
    }

    #[test]
    fn saved_answers_give_the_same_sample_each_time() {
        let forward = rules(&[EXAMPLE, SAMPLE, TESTCO, BLOCKED]);
        let out = saved(&forward, None);
        assert_eq!(out, saved(&forward, None));
        // The order of the boards changes nothing.
        assert_eq!(
            out,
            saved(&rules(&[BLOCKED, TESTCO, SAMPLE, EXAMPLE]), None)
        );
        assert!(out.contains("# Not read: BlockedCo"), "{out}");
        assert!(
            out.contains("# TestCo: 1 matching ad(s) state no pay range"),
            "{out}"
        );
        let medians = line(&out, "toronto-ai-engineer-senior");
        assert!(
            medians.contains("low: 155000, mid: 175000, high: 195000"),
            "{medians}"
        );
        assert!(medians.contains("reports: 2"), "{medians}");
        assert!(line(&out, "toronto-ml-staff-sampleco").contains("low: 210000, high: 260000"));
        for left_out in [
            "AI Engineer Manager",
            "Principal AI",
            "Senior Backend Engineer",
        ] {
            assert!(!out.contains(left_out), "{out}");
        }
        // The output is the data file's own format.
        let parsed = yaml(&out).expect("the sample is YAML");
        assert_eq!(rows(&parsed, "postings").len(), 4, "{out}");
        assert_eq!(rows(&parsed, "pay").len(), 3, "{out}");
    }

    #[test]
    fn an_ad_for_san_francisco_and_remote_canada_counts_in_both_cities() {
        let out = saved(&rules(&[EXAMPLE]), None);
        let toronto = line(&out, "toronto-ai-senior-exampleco");
        let sf = line(&out, "sf-ai-senior-exampleco");
        for row in [toronto, sf] {
            assert!(row.contains("ExampleCo, Senior AI Engineer"), "{row}");
        }
        assert!(toronto.contains("low: 180000, high: 220000"), "{toronto}");
        assert!(sf.contains("low: 200000, high: 250000"), "{sf}");
    }

    #[test]
    fn a_hand_row_joins_the_medians() {
        let hand = "postings:\n  - {city: toronto, role: ai-engineer, level: senior, title: \"Handco, Senior AI Engineer\", low: 300000, high: 320000, source: \"https://example.com/1\"}\n";
        let out = saved(&rules(&[EXAMPLE, TESTCO]), Some(hand));
        let medians = line(&out, "toronto-ai-engineer-senior");
        assert!(medians.contains("low: 180000"), "{medians}");
        assert!(medians.contains("reports: 3"), "{medians}");
    }

    #[test]
    fn a_range_of_another_country_is_no_local_pay() {
        let rules = parse_rules(RULES).expect("the written rules parse");
        let low = |city: usize, text: &str| {
            let pay = pay_in_text(text);
            pay_for(&rules, &rules.cities[city], &pay, true).map(|pay| pay.low)
        };
        let (toronto, sf) = (0, 1);
        for abroad in [
            "US: $200,000 - $250,000",
            "United States pay range: $200,000 - $250,000",
            "San Francisco: $200,000 - $250,000",
        ] {
            assert_eq!(low(toronto, abroad), None, "{abroad}");
        }
        assert_eq!(low(sf, "Canada: $150,000 - $180,000"), None);
        let both = "US: $200,000 - $250,000 Canada: $150,000 - $180,000";
        assert_eq!(low(toronto, both), Some(150_000));
        let ours = "Join us in Toronto. Pay: $150,000 - $170,000";
        assert_eq!(low(toronto, ours), Some(150_000));
    }

    #[test]
    fn a_currency_code_before_the_dollar_sign_is_read() {
        let read = |text: &str| -> Vec<(i64, i64, Option<String>)> {
            pay_in_text(text)
                .into_iter()
                .map(|pay| (pay.low, pay.high, pay.currency))
                .collect()
        };
        let cad = || Some("CAD".to_owned());
        let usd = || Some("USD".to_owned());
        let both = [(200_000, 240_000, usd()), (140_000, 160_000, cad())];
        for text in [
            "USD $200,000–$240,000. CAD $140,000–$160,000",
            "USD $200,000–$240,000 CAD $140,000–$160,000",
            "USD$200,000 to USD $240,000, CAD$140,000–CAD$160,000",
        ] {
            assert_eq!(read(text), both, "{text}");
        }
        let after = [(140_000, 160_000, cad())];
        for text in [
            "$140,000–$160,000 CAD",
            "$140,000–$160,000 CAD $5,000 signing bonus",
        ] {
            assert_eq!(read(text), after, "{text}");
        }
        let rules = parse_rules(RULES).expect("the written rules parse");
        let pay = pay_in_text("USD $200,000–$240,000. CAD $140,000–$160,000");
        let toronto = pay_for(&rules, &rules.cities[0], &pay, true).expect("Toronto pay");
        assert_eq!((toronto.low, toronto.high), (140_000, 160_000));
    }

    #[test]
    fn a_code_between_two_ranges_stays_unless_it_can_only_open_the_next_one() {
        let read = |text: &str| -> Vec<(i64, i64, String)> {
            pay_in_text(text)
                .into_iter()
                .map(|pay| {
                    let currency = pay.currency.unwrap_or_default();
                    (pay.low / 1000, pay.high / 1000, currency)
                })
                .collect()
        };
        let row = |low, high, currency: &str| (low, high, currency.to_owned());
        for (text, want) in [
            (
                "140k-160k CAD $200,000-$240,000 USD",
                vec![row(140, 160, "CAD"), row(200, 240, "USD")],
            ),
            (
                "$120,000 - $140,000 CAD $150,000 - $170,000 CAD",
                vec![row(120, 140, "CAD"), row(150, 170, "CAD")],
            ),
            (
                "$200,000 - $240,000 USD $140,000 - $160,000 CAD",
                vec![row(200, 240, "USD"), row(140, 160, "CAD")],
            ),
            (
                "USD $200,000 - $240,000 CAD $140,000 - $160,000",
                vec![row(200, 240, "USD"), row(140, 160, "CAD")],
            ),
            (
                "$200,000-$240,000 USD $140,000-$160,000 CAD $150,000-$170,000 USD",
                vec![
                    row(200, 240, "USD"),
                    row(140, 160, "CAD"),
                    row(150, 170, "USD"),
                ],
            ),
            // No other code says which range this one is for.
            (
                "$140,000-$160,000 CAD $150,000-$170,000",
                vec![row(140, 160, "CAD"), row(150, 170, "")],
            ),
        ] {
            assert_eq!(read(text), want, "{text}");
        }
    }

    #[test]
    fn a_hand_row_and_a_board_row_of_one_company_count_once() {
        let board = "  - {kind: greenhouse, slug: exampleco, company: Example Labs}";
        for company in ["Example Labs", "ExampleCo"] {
            let hand = format!("postings:\n  - {{city: toronto, role: ai-engineer, level: senior, title: \"{company}, Senior AI Engineer\", low: 300000, high: 320000, source: \"https://example.com/1\"}}\n");
            let out = saved(&rules(&[board]), Some(&hand));
            let medians = line(&out, "toronto-ai-engineer-senior");
            assert!(medians.contains("reports: 1,"), "{company}: {medians}");
            line(&out, "toronto-ai-senior-exampleco");
        }
    }

    #[test]
    fn the_medians_are_those_of_the_2026_12_21_sample() {
        // Ten Toronto senior ranges and five staff ranges from knowledge/job-market.yaml.
        let lows = [
            153000, 116200, 135000, 144000, 140000, 189700, 158000, 144000, 142800, 154400,
        ];
        let highs = [
            213000, 155000, 210000, 152000, 195000, 237100, 264000, 176000, 184800, 193000,
        ];
        let mids = lows.iter().zip(highs).map(|(low, high)| (low + high) / 2);
        assert_eq!(median(lows.to_vec()), 144000);
        assert_eq!(median(mids.collect()), 170000);
        assert_eq!(median(highs.to_vec()), 194000);
        assert_eq!(median(vec![350000, 217900, 204900, 187000, 160000]), 205000);
    }

    #[test]
    fn places_count_only_where_they_apply() {
        let rules = parse_rules(RULES).expect("the written rules parse");
        let cities = |place: &str| -> Vec<&str> {
            rules
                .cities
                .iter()
                .filter(|city| in_city(city, &[place.to_owned()]))
                .map(|city| city.name.as_str())
                .collect()
        };
        assert_eq!(cities("Remote - US or Canada"), ["toronto"]);
        assert_eq!(cities("Canada"), ["toronto"]);
        assert_eq!(cities("Vancouver, Canada"), Vec::<&str>::new());
        assert_eq!(cities("Remote - US"), Vec::<&str>::new());
        assert_eq!(
            cities("Palo Alto, CA | Toronto"),
            ["toronto", "san-francisco"]
        );
    }

    #[test]
    fn live_reading_needs_its_flag() {
        let today = "2026-01-05";
        assert_eq!(run(&[], RULES, today), Err(USAGE.to_owned()));
        let both = ["--saved", SAVED, "--live"].map(str::to_owned);
        assert_eq!(run(&both, RULES, today), Err(USAGE.to_owned()));
        let args = ["--saved", SAVED].map(str::to_owned);
        let out = run(&args, &rules(&[EXAMPLE]), today).expect("one command");
        assert!(out.starts_with("# Posting sample of 2026-01-05"), "{out}");
    }
}
