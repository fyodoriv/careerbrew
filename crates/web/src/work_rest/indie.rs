//! Saved Indie board rows that can be read without refreshing the checkout.
use super::{indie_amount, mget, truthy, unique, Pairs};
use crate::json::{self, J};
use crate::views::canon_to_j;
use careerbrew_projects::python_round;
use careerbrew_vault::canon::Canon;
use chrono::{Datelike, NaiveDate, TimeDelta};
use std::path::Path;
use std::sync::OnceLock;

const WINDOW_DAYS: i64 = 28;

fn fields(value: &Canon) -> Option<&Pairs> {
    match value {
        Canon::Map(fields) if unique(fields) => Some(fields),
        _ => None,
    }
}

fn string<'a>(row: &'a Pairs, key: &str) -> Option<&'a str> {
    match mget(row, key)? {
        Canon::Str(value) => Some(value),
        _ => None,
    }
}

fn value(row: &Pairs, key: &str, fallback: J) -> Option<J> {
    match mget(row, key) {
        Some(Canon::Float(value)) => number(*value),
        Some(value) => canon_to_j(value),
        None => Some(fallback),
    }
}

fn has(row: &Pairs, key: &str) -> bool {
    mget(row, key).is_some_and(truthy)
}

fn number(value: f64) -> Option<J> {
    crate::reads::float_repr(value).map(J::Num)
}

fn optional(value: Option<f64>) -> Option<J> {
    value.map_or(Some(J::Null), number)
}

fn pct(new: f64, old: Option<f64>) -> Option<f64> {
    old.filter(|old| *old != 0.0)
        .map(|old| python_round(100.0 * (new - old) / old.abs(), 1))
}

fn fact(value: J, source: &str, why: &str, extra: Vec<(&str, J)>) -> J {
    let (source, why) = if value == J::Null {
        ("", why)
    } else {
        (source, "")
    };
    let mut fields = vec![
        ("value", value),
        ("source", json::s(source)),
        ("why", json::s(why)),
    ];
    fields.extend(extra);
    json::obj(fields)
}

fn unknown(why: &str) -> J {
    fact(J::Null, "", why, Vec::new())
}

fn matching<'a>(
    rows: &'a [Canon],
    id: &'a str,
) -> impl DoubleEndedIterator<Item = &'a Pairs> + Clone {
    rows.iter()
        .filter_map(fields)
        .filter(move |row| string(row, "bet") == Some(id))
}

fn metric(
    facts: &[Canon],
    bet: &Pairs,
    id: &str,
    key: &str,
    hint: &str,
) -> Option<(J, Option<f64>)> {
    let configured = has(bet, &format!("{key}_command")) || key == "mrr" && has(bet, "mrr_stripe");
    let rows = matching(facts, id).filter(|row| string(row, "field") == Some(key));
    for sources in [&["command", "stripe"][..], &["typed"][..]] {
        if sources.len() == 2 && !configured {
            continue;
        }
        let mut rows = rows
            .clone()
            .filter(|row| string(row, "source").is_some_and(|src| sources.contains(&src)));
        let Some(last) = rows.next_back() else {
            continue;
        };
        let at = string(last, "at")?;
        let amount = indie_amount(mget(last, "value")?)?;
        let earlier = rows
            .rev()
            .find(|row| string(row, "at").is_some_and(|prior| prior.get(..10) < at.get(..10)));
        let previous = match earlier {
            Some(row) => Some(indie_amount(mget(row, "value")?)?),
            None => None,
        };
        let cell = fact(
            number(amount)?,
            string(last, "source")?,
            "",
            vec![
                ("at", json::s(at)),
                ("change_pct", optional(pct(amount, previous))?),
            ],
        );
        return Some((cell, Some(amount)));
    }
    let why = if configured {
        format!("its {key} command or connector gave no number: run it in the repo, then careerbrew indie dashboard --refresh")
    } else {
        hint.to_owned()
    };
    Some((unknown(&why), None))
}

fn total(values: impl Iterator<Item = f64>) -> Option<f64> {
    values.reduce(|sum, value| sum + value)
}

fn revenue(rows: &[Canon], id: &str, month: &str, previous: &str) -> Option<(J, Option<f64>)> {
    let amount = |month: &str| -> Option<Option<f64>> {
        let rows = matching(rows, id).filter(|row| string(row, "month") == Some(month));
        let values = rows
            .map(|row| indie_amount(mget(row, "amount")?))
            .collect::<Option<Vec<_>>>()?;
        Some(total(values.into_iter()))
    };
    let extra = vec![("month", json::s(month))];
    let Some(amount_now) = amount(month)? else {
        let why = format!("no income recorded for {month}: careerbrew indie income --yes --month {month} --amount N --bet {id}");
        return Some((fact(J::Null, "", &why, extra), None));
    };
    let rounded = python_round(amount_now, 2);
    let mut extra = extra;
    extra.push(("change_pct", optional(pct(amount_now, amount(previous)?))?));
    Some((
        fact(number(rounded)?, "indie income", "", extra),
        Some(rounded),
    ))
}

struct Reading<'a> {
    position: usize,
    status: &'a str,
    at: &'a str,
    value: f64,
}

fn readings<'a>(rows: &'a [Canon], id: &'a str) -> Option<Vec<Reading<'a>>> {
    matching(rows, id)
        .enumerate()
        .filter(|(_, row)| !has(row, "removed"))
        .map(|(index, row)| {
            Some(Reading {
                position: index + 1,
                status: string(row, "status")?,
                at: string(row, "at")?,
                value: indie_amount(mget(row, "value")?)?,
            })
        })
        .collect()
}

fn lacks(bet: &Pairs) -> Vec<&'static str> {
    [
        "kind",
        "hypothesis",
        "metric",
        "success",
        "pivot",
        "measure",
    ]
    .into_iter()
    .filter(|field| match *field {
        "success" | "pivot" => matches!(mget(bet, field), None | Some(Canon::Null)),
        _ => !has(bet, field),
    })
    .collect()
}

fn goal(bet: &Pairs, id: &str) -> Option<J> {
    Some(if has(bet, "goal") {
        fact(value(bet, "goal", J::Null)?, "indie bet", "", vec![])
    } else {
        unknown(&format!(
            "no goal: careerbrew indie bet {id} --goal '<next goal>', or a VISION.md"
        ))
    })
}

struct Snapshot<'a> {
    today: NaiveDate,
    day_cutoff: String,
    month: String,
    previous: String,
    measures: &'a [Canon],
    days: &'a [Canon],
    facts: &'a [Canon],
    income: &'a [Canon],
}

struct Project {
    row: J,
    users: Option<f64>,
    mrr: Option<f64>,
    revenue: Option<f64>,
    hours: Option<f64>,
    unknown: usize,
}

fn saved_project(snapshot: &Snapshot<'_>, id: &str, bet: &Pairs) -> Option<Project> {
    let path = Path::new(string(bet, "path")?);
    if !path.is_absolute() {
        return None;
    }
    match path.metadata() {
        Ok(info) if !info.is_dir() => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        _ => return None,
    }
    let state = value(bet, "state", json::s("proposed"))?;
    let active = state == json::s("active");
    let proposed = state == json::s("proposed");
    let lacks = lacks(bet);
    let readings = readings(snapshot.measures, id)?;
    let boundary = match mget(bet, "decided_readings").filter(|value| truthy(value)) {
        Some(Canon::Int(value)) => value.to_string().parse::<i64>().ok()?,
        None => 0,
        _ => return None,
    };
    let held = matches!(readings.as_slice(), [.., prior, last]
        if prior.position as i128 > i128::from(boundary) && prior.status == "PIVOT" && last.status == "PIVOT");
    let (change, status, reading_at) = match readings.as_slice() {
        [.., prior, last] => (pct(last.value, Some(prior.value)), last.status, last.at),
        [last] => (None, last.status, last.at),
        [] => (None, "no-data", ""),
    };
    let deadline = match mget(bet, "deadline") {
        Some(Canon::Str(text)) => text.as_str(),
        None | Some(Canon::Null) => "",
        _ => return None,
    };
    let days_left = if deadline.is_empty() {
        None
    } else {
        let date = NaiveDate::parse_from_str(deadline, "%Y-%m-%d").ok()?;
        if date.to_string() != deadline {
            return None;
        }
        Some((date - snapshot.today).num_days())
    };
    let (users, users_amount) = metric(snapshot.facts, bet, id, "users",
        &format!("no source: careerbrew indie bet {id} --users-command '<command that prints the count>' (PostHog, D1, a script) or --users N"))?;
    let (mrr, mrr_amount) = metric(snapshot.facts, bet, id, "mrr",
        &format!("no source: careerbrew indie bet {id} --mrr-stripe keychain:<item> (read-only key), --mrr-command '<command>', or --mrr N"))?;
    let (income, income_amount) =
        revenue(snapshot.income, id, &snapshot.month, &snapshot.previous)?;
    let hours = matching(snapshot.days, id)
        .filter(|row| string(row, "day").is_some_and(|day| day > snapshot.day_cutoff.as_str()))
        .map(|row| indie_amount(mget(row, "hours")?))
        .collect::<Option<Vec<_>>>()?;
    let hours = total(hours.into_iter()).map(|value| python_round(value, 2));
    let goal = goal(bet, id)?;
    let github = OnceLock::get_or_init(&GITHUB, || {
        regex::Regex::new(r"github\.com[:/][A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+(?:\.git)?/?$").unwrap()
    });
    let no_github = if string(bet, "origin").is_some_and(|origin| github.is_match(origin)) {
        "gh is missing or signed out (gh auth login), or origin is not a GitHub repo: careerbrew indie dashboard --refresh after"
    } else {
        "origin is not a GitHub repo"
    };
    let mut reasons = vec![json::s("its folder is gone")];
    if held {
        reasons.push(json::s("its metric was under the pivot line twice: decide"));
    }
    if let Some(days) = days_left.filter(|days| active && *days < 0) {
        reasons.push(json::s(format!(
            "its bet deadline passed {} day(s) ago",
            -days
        )));
    }
    if proposed {
        reasons.push(json::s("no bet yet: say how it leads to income"));
    } else if active && !lacks.is_empty() {
        reasons.push(json::s(format!("the bet lacks {}", lacks.join(", "))));
    }
    if let Some(days) = days_left.filter(|days| active && (0..=7).contains(days)) {
        reasons.push(json::s(format!("its bet deadline is in {days} day(s)")));
    }
    if active
        && [users_amount, mrr_amount, income_amount]
            .iter()
            .all(Option::is_none)
    {
        reasons.push(json::s("no users or revenue source"));
    }
    let unknown_count = 5
        + [users_amount, mrr_amount, income_amount]
            .iter()
            .filter(|n| n.is_none())
            .count()
        + usize::from(state == J::Null)
        + usize::from(!has(bet, "goal"));
    let row = json::obj(vec![
        ("id", json::s(id)),
        ("path_exists", J::Bool(false)),
        ("read_at", json::s("")),
        ("cached", J::Bool(true)),
        ("users", users),
        ("mrr", mrr),
        ("revenue", income),
        ("open_source", unknown(no_github)),
        (
            "license",
            unknown("no license file, and gh could not read the repo"),
        ),
        (
            "ci",
            fact(
                J::Null,
                "",
                "no workflow folder, and gh could not read the repo",
                vec![("status", json::s("unknown"))],
            ),
        ),
        (
            "rust",
            fact(
                J::Null,
                "",
                "no Cargo.toml, and gh could not read the language stats",
                vec![("share_pct", J::Null)],
            ),
        ),
        ("stars", unknown(no_github)),
        ("open_prs", unknown(no_github)),
        ("outside_authors", unknown(no_github)),
        ("release", unknown(no_github)),
        (
            "tasks",
            fact(
                J::Null,
                "",
                "the folder is gone",
                vec![("open", unknown("no TASKS.md: add the first task"))],
            ),
        ),
        (
            "bet",
            fact(
                state,
                "indie bets",
                "",
                vec![
                    ("kind", value(bet, "kind", json::s(""))?),
                    ("hypothesis", value(bet, "hypothesis", json::s(""))?),
                    ("metric", value(bet, "metric", json::s(""))?),
                    ("success", value(bet, "success", J::Null)?),
                    ("pivot", value(bet, "pivot", J::Null)?),
                    ("lacks", J::List(lacks.into_iter().map(json::s).collect())),
                    ("held", J::Bool(held)),
                    ("reading", json::s(status)),
                    ("reading_at", json::s(reading_at)),
                    ("reading_change_pct", optional(change)?),
                    ("deadline", value(bet, "deadline", json::s(""))?),
                    ("days_left", days_left.map_or(J::Null, J::Int)),
                ],
            ),
        ),
        ("goal", goal),
        (
            "next",
            json::obj(vec![
                ("kind", json::s("decide")),
                ("do", json::s("restore the folder or kill the bet")),
            ]),
        ),
        (
            "last_commit",
            fact(J::Null, "", "no commits", vec![("days", J::Null)]),
        ),
        (
            "outcomes",
            fact(
                J::Null,
                "",
                "the folder is gone",
                vec![("days", J::Int(WINDOW_DAYS))],
            ),
        ),
        (
            "agent_hours",
            fact(
                optional(hours)?,
                "indie end",
                "no session recorded in 28 days",
                vec![("days", J::Int(WINDOW_DAYS)), ("per_outcome", J::Null)],
            ),
        ),
        (
            "attention",
            json::obj(vec![
                ("level", json::s("now")),
                ("label", json::s("needs you now")),
                ("reasons", J::List(reasons)),
            ]),
        ),
    ]);
    Some(Project {
        row,
        users: users_amount,
        mrr: mrr_amount,
        revenue: income_amount,
        hours,
        unknown: unknown_count,
    })
}

static GITHUB: OnceLock<regex::Regex> = OnceLock::new();

pub(super) fn board(
    today: NaiveDate,
    bets: &Canon,
    measures: &[Canon],
    days: &[Canon],
    income: &[Canon],
    facts: impl FnOnce() -> Option<Vec<Canon>>,
) -> Option<(Vec<J>, J, i64)> {
    let entries = match bets {
        Canon::Map(top) if unique(top) => match mget(top, "bets") {
            Some(bets) => fields(bets)?.as_slice(),
            None => &[],
        },
        value if !truthy(value) => &[],
        _ => return None,
    };
    let mut live = Vec::new();
    for (id, bet) in entries {
        let (Canon::Str(id), Some(bet)) = (id, fields(bet)) else {
            return None;
        };
        if string(bet, "state") != Some("killed") {
            live.push((id, bet));
        }
    }
    let mut projects = Vec::new();
    if !live.is_empty() {
        let facts = facts()?;
        if [measures, days, income, &facts]
            .iter()
            .any(|rows| rows.iter().any(|row| fields(row).is_none()))
        {
            return None;
        }
        let last = today.with_day(1)?.pred_opt()?;
        let previous = last.with_day(1)?.pred_opt()?;
        let snapshot = Snapshot {
            today,
            day_cutoff: today
                .checked_sub_signed(TimeDelta::days(WINDOW_DAYS))?
                .to_string(),
            month: last.format("%Y-%m").to_string(),
            previous: previous.format("%Y-%m").to_string(),
            measures,
            days,
            facts: &facts,
            income,
        };
        live.sort_by_key(|(id, _)| *id);
        for (id, bet) in live {
            projects.push(saved_project(&snapshot, id, bet)?);
        }
    }
    let count = i64::try_from(projects.len()).ok()?;
    let unknown = i64::try_from(projects.iter().map(|p| p.unknown).sum::<usize>()).ok()?;
    let sum = |field: fn(&Project) -> Option<f64>| {
        optional(total(projects.iter().filter_map(field)).map(|value| python_round(value, 2)))
    };
    let totals = json::obj(vec![
        ("projects", J::Int(count)),
        ("users", sum(|p| p.users)?),
        ("mrr", sum(|p| p.mrr)?),
        ("revenue", sum(|p| p.revenue)?),
        ("open_source", J::Int(0)),
        ("ci_green", J::Int(0)),
        ("rust", J::Int(0)),
        ("open_tasks", J::Int(0)),
        ("outcomes", J::Int(0)),
        ("agent_hours", sum(|p| p.hours)?),
        ("needs_you", J::Int(count)),
    ]);
    Some((
        projects.into_iter().map(|p| p.row).collect(),
        totals,
        unknown,
    ))
}
