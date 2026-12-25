//! `jobs market` (#1838): the port of `jobs/market.py` and `cmd_jobs_market`.
//! Public rows live in `knowledge/job-market.yaml`, yours in
//! `jobs/market.yaml` in the data root. Yours win by `id` and print only with
//! `--show`. It reads the two files and uses no network.

use super::rust16::out;
use super::rust18::same_repo;
use super::rust20::indented_json_with_finite_floats;
use super::{Ctx, Said};
use crate::{args::Parsed, Outcome};
use careerbrew_policy::text::{is_space, strip};
use careerbrew_vault::{canon::Canon, json_yaml::yaml_read, transfer::Context};
use std::{collections::BTreeSet, path::Path};

const NAME: &str = "jobs/market.yaml";
const SECTIONS: [&str; 4] = ["pay", "postings", "hiring", "permits"];
const FILTERS: [&str; 3] = ["role", "level", "city"];
const HEADER: [&str; 11] = [
    "city",
    "role",
    "level",
    "company",
    "low",
    "mid",
    "high",
    "currency",
    "pay",
    "basis",
    "confidence",
];

type Row = Vec<(Canon, Canon)>;
/// The four sections' rows, in `SECTIONS` order.
type Rows = [Vec<Row>; 4];

enum Stop {
    /// `cli.main` catches it: (error class, message).
    Said(&'static str, String),
    Refuse,
}

struct Market {
    as_of: String,
    review_by: String,
    rows: Rows,
    hidden: usize,
}

pub(super) fn run(args: &Parsed, ctx: &Ctx, terms: &[String]) -> Option<Outcome> {
    let json = args.flag("json");
    let cashcast = json && std::env::var("CAREERBREW_READER").is_ok_and(|v| v == "cashcast");
    // Any other piped caller: --show is ignored.
    let show = args.flag("show") && (cashcast || ctx.business_visibility()?);
    let wanted = FILTERS.map(|name| args.text(name));
    let market = match load(ctx, show).and_then(|market| select(market, wanted)) {
        Ok(market) => market,
        Err(Stop::Said(class, message)) => return ctx.python_error("jobs.market", class, &message),
        Err(Stop::Refuse) => return None,
    };
    if json {
        let text = indented_json_with_finite_floats(&document(&market))?;
        // Asked for by name: cashcast selects a row by its real id and
        // company, never [REDACTED].
        let result = out(format!("{text}\n"), 0);
        if show {
            return Some(result);
        }
        return super::said(result, terms, Said::One);
    }
    let today = careerbrew_teacher::now_local(&ctx.root).date_naive();
    let text = lines(&market, today)?
        .iter()
        .map(|line| super::say_text(line, terms))
        .collect();
    Some(out(text, 0))
}

fn get<'a>(row: &'a Row, key: &str) -> Option<&'a Canon> {
    row.iter()
        .find(|(k, _)| matches!(k, Canon::Str(k) if k == key))
        .map(|(_, value)| value)
}

fn truthy(value: &Canon) -> bool {
    match value {
        Canon::Null => false,
        Canon::Bool(value) => *value,
        Canon::Int(value) => value.to_string() != "0",
        Canon::Float(value) => *value != 0.0,
        Canon::Str(value) => !value.is_empty(),
        Canon::List(items) => !items.is_empty(),
        Canon::Map(pairs) => !pairs.is_empty(),
        Canon::Date(_) | Canon::DateTime(_) => true,
    }
}

/// `str(value)` of a plain value; None for a list or a mapping.
fn text(value: &Canon) -> Option<String> {
    Some(match value {
        Canon::Null => "None".into(),
        Canon::Bool(true) => "True".into(),
        Canon::Bool(false) => "False".into(),
        Canon::Int(value) => value.to_string(),
        Canon::Float(value) => careerbrew_career::py::float_repr(*value),
        Canon::Str(value) | Canon::Date(value) => value.clone(),
        Canon::DateTime(value) => value.replacen('T', " ", 1),
        Canon::List(_) | Canon::Map(_) => return None,
    })
}

/// `str(row.get(key) or other)`.
fn or(row: &Row, key: &str, other: &str) -> Option<String> {
    match get(row, key).filter(|value| truthy(value)) {
        Some(value) => text(value),
        None => Some(other.into()),
    }
}

fn private(row: &Row) -> bool {
    get(row, "private").is_some_and(truthy)
}

/// The text of a row's required field.
fn field(row: &Row, key: &str) -> Option<String> {
    text(get(row, key)?)
}

fn number(value: Option<&Canon>) -> Option<f64> {
    match value? {
        Canon::Int(value) => value.to_string().parse().ok(),
        Canon::Float(value) => Some(*value),
        _ => None,
    }
    .filter(|value: &f64| value.is_finite())
}

fn text_fields(section: &str) -> &'static [&'static str] {
    match section {
        "pay" | "postings" => &["id", "city", "role", "level", "currency"],
        "hiring" => &["id", "role", "fact", "source"],
        _ => &["id", "country", "fact", "source"],
    }
}

fn number_fields(section: &str) -> &'static [&'static str] {
    match section {
        "pay" => &["low", "mid", "high"],
        "postings" => &["low", "high"],
        _ => &[],
    }
}

/// Your own rows, checked. A message names the problem, never a value.
fn private_rows(ctx: &Context, root: &Path) -> Result<Rows, Stop> {
    let fix = format!("fix it with `careerbrew data edit {NAME}`");
    let fail = |message: String| Stop::Said("valueerror", message);
    let path = root.join("jobs").join("market.yaml");
    let saved = ctx
        .store()
        .read_text(&path, None, false)
        .map_err(|_| Stop::Refuse)?;
    let data = match saved {
        None => Canon::Null,
        // Python reads a file with a second byte-order mark.
        Some(saved) if careerbrew_vault::json_yaml::stray_mark(&saved) => return Err(Stop::Refuse),
        Some(saved) => {
            yaml_read(&saved).map_err(|_| fail(format!("{NAME} is not valid YAML; {fix}")))?
        }
    };
    let pairs = match data {
        Canon::Null => Vec::new(),
        Canon::Map(pairs) => pairs,
        _ => {
            let known = SECTIONS.join(", ");
            return Err(fail(format!(
                "{NAME} must be a mapping of sections ({known}); {fix}"
            )));
        }
    };
    let known = |key: &Canon| matches!(key, Canon::Str(k) if SECTIONS.contains(&k.as_str()) || k == "as_of" || k == "review_by");
    if pairs.iter().any(|(key, _)| !known(key)) {
        // A key may be a company: never named.
        let known = SECTIONS.join(", ");
        return Err(fail(format!(
            "{NAME} has unknown sections (known: {known}); {fix}"
        )));
    }
    let mut out = Rows::default();
    for (section, rows) in SECTIONS.iter().zip(&mut out) {
        let list = match get(&pairs, section).filter(|value| truthy(value)) {
            None => continue,
            Some(Canon::List(list)) => list,
            Some(_) => return Err(fail(format!("{NAME}: `{section}` must be a list; {fix}"))),
        };
        for (number_at, row) in list.iter().enumerate() {
            let at = format!("{NAME}: `{section}` row {}", number_at + 1);
            let Canon::Map(row) = row else {
                return Err(fail(format!("{at} must be a mapping; {fix}")));
            };
            let missing = text_fields(section)
                .iter()
                .filter(|key| !matches!(get(row, key), Some(Canon::Str(v)) if !strip(v).is_empty()))
                .copied()
                .collect::<Vec<_>>();
            if !missing.is_empty() {
                let missing = missing.join(", ");
                return Err(fail(format!("{at} needs text in: {missing}; {fix}")));
            }
            let bad = number_fields(section)
                .iter()
                .filter(|key| number(get(row, key)).is_none())
                .copied()
                .collect::<Vec<_>>();
            if !bad.is_empty() {
                let bad = bad.join(", ");
                return Err(fail(format!("{at} needs a number in: {bad}; {fix}")));
            }
            rows.push(row.clone());
        }
    }
    Ok(out)
}

/// The public facts. With `show`, your rows replace a public row of the same
/// id, and a new id is appended. Without it only their number is kept.
fn load(ctx: &Ctx, show: bool) -> Result<Market, Stop> {
    if !same_repo() {
        return Err(Stop::Refuse);
    }
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../knowledge/job-market.yaml");
    let saved = std::fs::read_to_string(file).map_err(|_| Stop::Refuse)?;
    let Canon::Map(public) = yaml_read(&saved).map_err(|_| Stop::Refuse)? else {
        return Err(Stop::Refuse);
    };
    let vault = Context::from_env().map_err(|_| Stop::Refuse)?;
    let mine = private_rows(&vault, &ctx.root)?;
    let hidden = if show {
        0
    } else {
        mine.iter().map(Vec::len).sum()
    };
    let mut rows = Rows::default();
    for (at, section) in SECTIONS.iter().enumerate() {
        let mut merged: Vec<(String, Row)> = Vec::new();
        let list = match get(&public, section) {
            Some(Canon::List(list)) => list.as_slice(),
            _ => &[],
        };
        let own = mine[at].iter().filter(|_| show).map(|row| {
            let mut row = row.clone();
            let flag = (Canon::Str("private".into()), Canon::Bool(true));
            match row.iter_mut().find(|(k, _)| *k == flag.0) {
                Some(found) => found.1 = flag.1,
                None => row.push(flag),
            }
            row
        });
        let public_rows = list.iter().map(|row| match row {
            Canon::Map(row) => Ok(row.clone()),
            _ => Err(Stop::Refuse),
        });
        for row in public_rows.chain(own.map(Ok)) {
            let row = row?;
            let id = field(&row, "id").ok_or(Stop::Refuse)?;
            match merged.iter_mut().find(|(known, _)| *known == id) {
                Some(found) => found.1 = row,
                None => merged.push((id, row)),
            }
        }
        rows[at] = merged.into_iter().map(|(_, row)| row).collect();
    }
    Ok(Market {
        as_of: field(&public, "as_of").ok_or(Stop::Refuse)?,
        review_by: field(&public, "review_by").ok_or(Stop::Refuse)?,
        rows,
        hidden,
    })
}

fn hidden_note(market: &Market) -> String {
    match market.hidden {
        0 => String::new(),
        count => format!(
            "{count} private row(s) hidden; they print only in your own terminal, with `--show`."
        ),
    }
}

/// Filter pay, postings and hiring. A hiring row with no level or city covers
/// every one; permits always stay.
fn select(mut market: Market, given: [Option<&str>; 3]) -> Result<Market, Stop> {
    let mut wanted = Vec::new();
    for (name, value) in FILTERS.iter().zip(given) {
        let Some(value) = value else { continue };
        let value = value
            .to_lowercase()
            .split(is_space)
            .filter(|word| !word.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        let known = market.rows[..3]
            .iter()
            .flatten()
            .filter_map(|row| get(row, name).filter(|v| truthy(v)))
            .filter_map(text)
            .collect::<BTreeSet<_>>();
        if !known.contains(&value) {
            let list = known.into_iter().collect::<Vec<_>>().join(", ");
            let mut message = format!("unknown {name} `{value}`; on file: {list}.");
            let note = hidden_note(&market);
            if !note.is_empty() {
                message = format!("{message} {note}");
            }
            return Err(Stop::Said("unknownvalue", message));
        }
        wanted.push((*name, value));
    }
    for (section, rows) in SECTIONS.iter().zip(&mut market.rows).take(3) {
        rows.retain(|row| {
            wanted.iter().all(|(name, value)| {
                matches!(get(row, name), Some(Canon::Str(v)) if v == value)
                    || (*section == "hiring" && !get(row, name).is_some_and(truthy))
            })
        });
    }
    Ok(market)
}

fn document(market: &Market) -> Canon {
    let entry = |key: &str, value| (Canon::Str(key.into()), value);
    let mut pairs = vec![
        entry("schema", Canon::Str("careerbrew.jobs-market/1".into())),
        entry("as_of", Canon::Str(market.as_of.clone())),
        entry("review_by", Canon::Str(market.review_by.clone())),
    ];
    for (section, rows) in SECTIONS.iter().zip(&market.rows) {
        let rows = rows.iter().map(|row| plain(&Canon::Map(row.clone())));
        pairs.push(entry(section, Canon::List(rows.collect())));
    }
    if market.hidden > 0 {
        let count = i64::try_from(market.hidden).unwrap_or(i64::MAX);
        pairs.push(entry("private_hidden", Canon::Int(count.into())));
    }
    Canon::Map(pairs)
}

/// `json.dumps(default=str)`: a date prints as its text.
fn plain(value: &Canon) -> Canon {
    match value {
        Canon::Date(_) | Canon::DateTime(_) => Canon::Str(text(value).unwrap_or_default()),
        Canon::List(items) => Canon::List(items.iter().map(plain).collect()),
        Canon::Map(pairs) => Canon::Map(
            pairs
                .iter()
                .map(|(key, value)| (key.clone(), plain(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// `f"{value:,.0f}"`.
fn money(value: f64) -> String {
    let whole = format!("{value:.0}");
    let digits = whole.strip_prefix('-').unwrap_or(&whole);
    let mut out = String::from(if whole.starts_with('-') { "-" } else { "" });
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn rstrip(line: String) -> String {
    line.trim_end_matches(is_space).to_owned()
}

/// The plain view: pay rows, the postings behind each median, then hiring and
/// permit facts with links.
fn lines(market: &Market, today: chrono::NaiveDate) -> Option<Vec<String>> {
    let [pay, postings, hiring, permits] = &market.rows;
    let mut out = vec![format!(
        "Job market facts as of {} (yearly pay before tax)",
        market.as_of
    )];
    let review = chrono::NaiveDate::parse_from_str(&market.review_by, "%Y-%m-%d").ok()?;
    if today > review {
        out.push(format!(
            "These facts are stale: their review was due {}. Check them again before you rely on them.",
            market.review_by
        ));
    }
    let mut table = vec![HEADER.map(str::to_owned).to_vec()];
    for row in pay {
        let mark = if private(row) { " (private)" } else { "" };
        let salary = get(row, "salary_only").is_some_and(truthy);
        table.push(vec![
            field(row, "city")?,
            field(row, "role")?,
            field(row, "level")?,
            format!("{}{mark}", or(row, "company", "-")?),
            money(number(get(row, "low"))?),
            money(number(get(row, "mid"))?),
            money(number(get(row, "high"))?),
            field(row, "currency")?,
            if salary { "salary only" } else { "total" }.into(),
            or(row, "basis", "-")?,
            or(row, "confidence", "-")?,
        ]);
    }
    out.push(String::new());
    if pay.is_empty() {
        out.push("No pay rows match.".into());
    } else {
        let width = |at: usize| table.iter().map(|r| r[at].chars().count()).max();
        let widths = (0..HEADER.len()).map(width).collect::<Option<Vec<_>>>()?;
        for row in &table {
            let cells = row.iter().zip(&widths);
            let cells = cells.map(|(cell, width)| format!("{cell:<width$}"));
            out.push(rstrip(cells.collect::<Vec<_>>().join("  ")));
        }
        out.push(String::new());
        out.push("Sources and notes:".into());
        for row in pay {
            let company = match get(row, "company").filter(|v| truthy(v)) {
                Some(company) => format!(" {}", text(company)?),
                None => String::new(),
            };
            out.push(rstrip(format!(
                "  {} {} {}{company}: {} {}",
                field(row, "city")?,
                field(row, "role")?,
                field(row, "level")?,
                or(row, "source", "no source")?,
                or(row, "notes", "")?
            )));
        }
    }
    let median = |row: &&Row| {
        matches!(get(row, "basis"), Some(Canon::Str(v)) if v == "postings")
            && !get(row, "company").is_some_and(truthy)
    };
    let medians = pay.iter().filter(median).collect::<Vec<_>>();
    if !medians.is_empty() {
        out.push(String::new());
        out.push("Postings behind each median:".into());
        for row in medians {
            let same = |posting: &&Row| {
                FILTERS.iter().all(|key| get(posting, key) == get(row, key))
                    && private(posting) == private(row)
            };
            out.push(format!(
                "  {} {} {}: {}",
                field(row, "city")?,
                field(row, "role")?,
                field(row, "level")?,
                postings.iter().filter(same).count()
            ));
        }
    }
    for (rows, title, scope) in [
        (hiring, "Hiring", "role"),
        (permits, "Work permits", "country"),
    ] {
        if rows.is_empty() {
            continue;
        }
        out.push(String::new());
        out.push(format!("{title}:"));
        for row in rows {
            let city = match get(row, "city").filter(|v| truthy(v)) {
                Some(city) => format!(" {}", text(city)?),
                None => String::new(),
            };
            out.push(format!(
                "  [{}{city}] {} {}",
                field(row, scope)?,
                field(row, "fact")?,
                field(row, "source")?
            ));
        }
    }
    let note = hidden_note(market);
    if !note.is_empty() {
        out.push(String::new());
        out.push(note);
    }
    out.push(String::new());
    out.push(
        "For tax, rent, take-home pay or savings, use cashcast (`cashcast jobs compare`).".into(),
    );
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::money;

    #[test]
    fn money_reads_as_python_formats_it() {
        for (value, text) in [
            (0.0, "0"),
            (999.5, "1,000"),
            (2.5, "2"),
            (-1234567.0, "-1,234,567"),
            (144000.0, "144,000"),
        ] {
            assert_eq!(money(value), text, "{value}");
        }
    }
}
