//! Indie board rows from saved records and local checkout facts.
mod github;
mod local;
use super::{indie_amount, mget, truthy, unique, Pairs};
use crate::json::{self, J};
use crate::views::canon_to_j;
use careerbrew_projects::python_round;
use careerbrew_reports::review::{py_sum, Num};
use careerbrew_vault::{canon::Canon, transfer::Context};
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, TimeDelta};
use std::path::Path;
use std::sync::OnceLock;

thread_local! {
    static PROXY_STOP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// True when the last board on this thread stopped because the proxy settings
/// cannot be used and no saved file is damaged. Read once.
pub fn take_proxy_stop() -> bool {
    PROXY_STOP.take()
}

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
    zone: chrono_tz::Tz,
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
        // Readings are stored in UTC; a day is one on the owner's clock.
        let day = |at: &str| {
            careerbrew_vault::clock::aware_at(at).map_or_else(
                || at.chars().take(10).collect(),
                |at| at.with_timezone(&zone).date_naive().to_string(),
            )
        };
        let today: String = day(at);
        let earlier = rows
            .rev()
            .find(|row| string(row, "at").is_some_and(|prior| day(prior) < today));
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

/// Python's `sum` of floats, which carries the lost digits; None for no value.
fn compensated(values: impl Iterator<Item = f64>) -> Option<f64> {
    let values: Vec<_> = values.map(Num::Float).collect();
    (!values.is_empty()).then(|| py_sum(&values).f())
}

fn revenue(rows: &[Canon], id: &str, month: &str, previous: &str) -> Option<(J, Option<f64>)> {
    let amount = |month: &str| -> Option<Option<f64>> {
        let rows = matching(rows, id).filter(|row| string(row, "month") == Some(month));
        let values = rows
            .map(|row| indie_amount(mget(row, "amount")?))
            .collect::<Option<Vec<_>>>()?;
        // Python adds a month's income one row at a time, without `sum`.
        Some(values.into_iter().reduce(|sum, value| sum + value))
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
    terms: &'a [String],
    ctx: &'a Context,
    at: DateTime<FixedOffset>,
    today: NaiveDate,
    day_cutoff: String,
    month: String,
    previous: String,
    measures: &'a [Canon],
    days: &'a [Canon],
    facts: &'a [Canon],
    income: &'a [Canon],
    refresh: bool,
}

struct Project {
    row: J,
    users: Option<f64>,
    mrr: Option<f64>,
    revenue: Option<f64>,
    hours: Option<f64>,
    unknown: usize,
    rust: bool,
    public: bool,
    ci_green: bool,
    open_tasks: i64,
    outcomes: i64,
    attention: u8,
    cache: Option<local::Pending>,
}

fn saved_project(snapshot: &Snapshot<'_>, id: &str, bet: &Pairs) -> Option<Project> {
    let path = Path::new(string(bet, "path")?);
    // A relative path resolves against the working folder, as in Python. An
    // empty one is Python's ".": leave that bet to it.
    if path.as_os_str().is_empty() {
        return None;
    }
    let exists = match path.metadata() {
        Ok(info) => info.is_dir(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        _ => return None,
    };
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
        let date = crate::day_views::iso_day(deadline)?;
        Some((date - snapshot.today).num_days())
    };
    let (income, income_amount) =
        revenue(snapshot.income, id, &snapshot.month, &snapshot.previous)?;
    let hours = matching(snapshot.days, id)
        .filter(|row| string(row, "day").is_some_and(|day| day > snapshot.day_cutoff.as_str()))
        .map(|row| indie_amount(mget(row, "hours")?))
        .collect::<Option<Vec<_>>>()?;
    let hours = compensated(hours.into_iter()).map(|value| python_round(value, 2));
    let github = GITHUB.get_or_init(|| {
        regex::Regex::new(r"github\.com[:/]([A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+?)(?:\.git)?/?$")
            .unwrap()
    });
    let repo = string(bet, "origin")
        .and_then(|origin| github.captures(origin))
        .and_then(|captures| captures.get(1))
        .map(|repo| repo.as_str());
    let no_github = if repo.is_some() {
        "gh is missing or signed out (gh auth login), or origin is not a GitHub repo: careerbrew indie dashboard --refresh after"
    } else {
        "origin is not a GitHub repo"
    };
    let red_first = exists
        && crate::views::effective_values(snapshot.ctx)?
            .into_iter()
            .any(|(key, value)| key == "indie_red_first" && value == serde_json::Value::Bool(true));
    let red = if red_first {
        local::red_pull_request(snapshot.ctx, path)?
    } else {
        None
    };
    let cache = if exists {
        Some(local::cache(
            snapshot.ctx,
            path,
            bet,
            id,
            repo,
            snapshot.refresh,
        )?)
    } else {
        None
    };
    let remote_data = cache.as_ref().and_then(|cache| cache.github.as_ref());
    let remote = match remote_data {
        Some(data) => Some(github::Facts::read(data)?),
        None => None,
    };
    let local = if exists {
        let fixed = careerbrew_vault::clock::aware().is_some();
        let zone = if fixed {
            None
        } else {
            Some(crate::token::zone_name(snapshot.ctx).parse().ok()?)
        };
        let repo = github::Repo {
            slug: repo,
            why: no_github,
            task_count: remote_data.and_then(|data| data["taskIssues"]["totalCount"].as_i64()),
        };
        Some(local::Facts::read(
            path,
            snapshot.at,
            zone,
            if active { id } else { "" },
            repo,
            red,
            snapshot.terms,
        )?)
    } else {
        None
    };
    let sampled;
    let facts = if let Some(pending) = cache
        .as_ref()
        .and_then(|cache| cache.pending.as_ref())
        .filter(|pending| !pending.samples.is_empty())
    {
        sampled = [snapshot.facts, &pending.samples].concat();
        &sampled
    } else {
        snapshot.facts
    };
    let zone = careerbrew_tutor::local_zone(&snapshot.ctx.root);
    let (users, users_amount) = metric(facts, bet, id, "users",
        &format!("no source: careerbrew indie bet {id} --users-command '<command that prints the count>' (PostHog, D1, a script) or --users N"), zone)?;
    let (mrr, mrr_amount) = metric(facts, bet, id, "mrr",
        &format!("no source: careerbrew indie bet {id} --mrr-stripe keychain:<item> (read-only key), --mrr-command '<command>', or --mrr N"), zone)?;
    let goal = if has(bet, "goal") {
        goal(bet, id)?
    } else {
        local
            .as_ref()
            .and_then(|facts| facts.goal.clone())
            .unwrap_or(goal(bet, id)?)
    };
    let mut reasons = Vec::new();
    if !exists {
        reasons.push(json::s("its folder is gone"));
    }
    if held {
        reasons.push(json::s("its metric was under the pivot line twice: decide"));
    }
    if let Some(days) = days_left.filter(|days| active && *days < 0) {
        reasons.push(json::s(format!(
            "its bet deadline passed {} day(s) ago",
            -days
        )));
    }
    if remote
        .as_ref()
        .is_some_and(|facts| facts.ci_status == "red")
    {
        reasons.push(json::s("CI is red on the default branch"));
    }
    let now = !reasons.is_empty();
    if cache.as_ref().is_some_and(|cache| cache.stripe_failed) {
        reasons.push(json::s("Stripe unavailable. Revenue was not refreshed."));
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
    let attention = if now {
        0
    } else if reasons.is_empty() {
        2
    } else {
        1
    };
    let (level, label) = [
        ("now", "needs you now"),
        ("soon", "look soon"),
        ("ok", "fine"),
    ][usize::from(attention)];
    let known_license = local.as_ref().and_then(|facts| facts.license);
    let license = if let Some(spdx) = remote.as_ref().and_then(|facts| facts.license.as_deref()) {
        fact(json::s(spdx), "gh", "", vec![])
    } else {
        fact(
            known_license.map_or(J::Null, json::s),
            "LICENSE file",
            if remote.is_some() {
                "no license file: the code is all rights reserved"
            } else {
                "no license file, and gh could not read the repo"
            },
            vec![],
        )
    };
    let workflow = local.as_ref().is_some_and(|facts| facts.workflow);
    let local_rust = local.as_ref().is_some_and(|facts| facts.rust);
    let rust = remote.as_ref().map_or(local_rust, |facts| facts.rust);
    let unknown_count = usize::from(remote.is_none())
        + usize::from(
            known_license.is_none() && remote.as_ref().is_none_or(|facts| facts.license.is_none()),
        )
        + usize::from(remote.is_none() && !workflow)
        + usize::from(remote.is_none() && !local_rust)
        + usize::from(!exists)
        + [users_amount, mrr_amount, income_amount]
            .iter()
            .filter(|n| n.is_none())
            .count()
        + usize::from(state == J::Null)
        + usize::from(!has(bet, "goal") && local.as_ref().is_none_or(|facts| facts.goal.is_none()));
    let row = json::obj(vec![
        ("id", json::s(id)),
        ("path_exists", J::Bool(exists)),
        (
            "read_at",
            json::s(cache.as_ref().map_or("", |cache| &cache.read_at)),
        ),
        (
            "cached",
            J::Bool(cache.as_ref().is_none_or(|cache| cache.pending.is_none())),
        ),
        ("users", users),
        ("mrr", mrr),
        ("revenue", income),
        (
            "open_source",
            remote
                .as_ref()
                .map_or_else(|| unknown(no_github), |facts| facts.open_source.clone()),
        ),
        ("license", license),
        (
            "ci",
            remote.as_ref().map_or_else(
                || {
                    fact(
                        if workflow {
                            json::s("GitHub Actions")
                        } else {
                            J::Null
                        },
                        ".github/workflows",
                        "no workflow folder, and gh could not read the repo",
                        vec![("status", json::s("unknown"))],
                    )
                },
                |facts| facts.ci.clone(),
            ),
        ),
        (
            "rust",
            remote.as_ref().map_or_else(
                || {
                    fact(
                        if rust { J::Bool(true) } else { J::Null },
                        "Cargo.toml",
                        "no Cargo.toml, and gh could not read the language stats",
                        vec![("share_pct", J::Null)],
                    )
                },
                |facts| facts.language.clone(),
            ),
        ),
        (
            "stars",
            remote
                .as_ref()
                .map_or_else(|| unknown(no_github), |facts| facts.stars.clone()),
        ),
        (
            "open_prs",
            remote
                .as_ref()
                .map_or_else(|| unknown(no_github), |facts| facts.open_prs.clone()),
        ),
        (
            "outside_authors",
            remote
                .as_ref()
                .map_or_else(|| unknown(no_github), |facts| facts.outside_authors.clone()),
        ),
        (
            "release",
            remote
                .as_ref()
                .map_or_else(|| unknown(no_github), |facts| facts.release.clone()),
        ),
        (
            "tasks",
            local
                .as_ref()
                .map(|facts| facts.tasks.clone())
                .unwrap_or_else(|| {
                    fact(
                        J::Null,
                        "",
                        "the folder is gone",
                        vec![("open", unknown("no TASKS.md: add the first task"))],
                    )
                }),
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
            local
                .as_ref()
                .map(|facts| facts.next.clone())
                .unwrap_or_else(|| {
                    json::obj(vec![
                        ("kind", json::s("decide")),
                        ("do", json::s("restore the folder or kill the bet")),
                    ])
                }),
        ),
        (
            "last_commit",
            local
                .as_ref()
                .map(|facts| facts.last_commit.clone())
                .unwrap_or_else(|| fact(J::Null, "", "no commits", vec![("days", J::Null)])),
        ),
        (
            "outcomes",
            fact(
                local
                    .as_ref()
                    .map_or(J::Null, |facts| J::Int(facts.outcomes)),
                "git (feat, fix, perf)",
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
                vec![
                    ("days", J::Int(WINDOW_DAYS)),
                    (
                        "per_outcome",
                        optional(
                            hours
                                .zip(local.as_ref().filter(|facts| facts.outcomes > 0))
                                .map(|(hours, facts)| {
                                    python_round(hours / facts.outcomes as f64, 2)
                                }),
                        )?,
                    ),
                ],
            ),
        ),
        (
            "attention",
            json::obj(vec![
                ("level", json::s(level)),
                ("label", json::s(label)),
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
        rust,
        public: remote.as_ref().is_some_and(|facts| facts.public),
        ci_green: remote
            .as_ref()
            .is_some_and(|facts| facts.ci_status == "green"),
        open_tasks: local.as_ref().map_or(0, |facts| facts.open_tasks),
        outcomes: local.as_ref().map_or(0, |facts| facts.outcomes),
        attention,
        cache: cache.and_then(|cache| cache.pending),
    })
}

static GITHUB: OnceLock<regex::Regex> = OnceLock::new();

pub(super) struct Board {
    pub projects: Vec<J>,
    pub totals: J,
    pub unknown: i64,
    pub cached: i64,
    writes: Vec<local::Pending>,
}

impl Board {
    pub(super) fn save(&self, ctx: &Context, facts_path: &Path) -> Option<()> {
        let store = ctx.store();
        for pending in &self.writes {
            let saved = if pending.samples.is_empty() {
                store.write_json(&pending.path, &pending.entry).is_ok()
            } else {
                use careerbrew_vault::{json_yaml, lock};
                lock::with_lock(facts_path, || -> Option<()> {
                    let mut facts = store.read_text(facts_path, Some(""), false).ok()??;
                    if !facts.is_empty() && !facts.ends_with('\n') {
                        return None;
                    }
                    for sample in &pending.samples {
                        facts.push_str(&json_yaml::json_line(sample).ok()?);
                    }
                    let entry = json_yaml::json_write(&pending.entry).ok()?;
                    store
                        .write_text_pair((facts_path, &facts), (&pending.path, &entry))
                        .ok()
                })
                .ok()
                .flatten()
                .is_some()
            };
            saved.then_some(())?;
        }
        Some(())
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn board(
    ctx: &Context,
    at: DateTime<FixedOffset>,
    bets: &Canon,
    measures: &[Canon],
    days: &[Canon],
    income: &[Canon],
    facts: impl FnOnce() -> Option<Vec<Canon>>,
    refresh: bool,
    terms: &[String],
) -> Option<Board> {
    let today = at.date_naive();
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
            terms,
            ctx,
            at,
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
            refresh,
        };
        live.sort_by_key(|(id, _)| *id);
        for (id, bet) in live {
            projects.push(saved_project(&snapshot, id, bet)?);
        }
    }
    let writes: Vec<_> = projects
        .iter_mut()
        .filter_map(|project| project.cache.take())
        .collect();
    let misses = writes.len();
    projects.sort_by_key(|project| (project.attention, std::cmp::Reverse(project.outcomes)));
    let count = i64::try_from(projects.len()).ok()?;
    let unknown = i64::try_from(projects.iter().map(|p| p.unknown).sum::<usize>()).ok()?;
    let sum = |field: fn(&Project) -> Option<f64>| {
        optional(compensated(projects.iter().filter_map(field)).map(|value| python_round(value, 2)))
    };
    let totals = json::obj(vec![
        ("projects", J::Int(count)),
        ("users", sum(|p| p.users)?),
        ("mrr", sum(|p| p.mrr)?),
        ("revenue", sum(|p| p.revenue)?),
        (
            "open_source",
            J::Int(
                projects
                    .iter()
                    .filter(|p| p.public)
                    .count()
                    .try_into()
                    .ok()?,
            ),
        ),
        (
            "ci_green",
            J::Int(
                projects
                    .iter()
                    .filter(|p| p.ci_green)
                    .count()
                    .try_into()
                    .ok()?,
            ),
        ),
        (
            "rust",
            J::Int(projects.iter().filter(|p| p.rust).count().try_into().ok()?),
        ),
        (
            "open_tasks",
            J::Int(projects.iter().map(|p| p.open_tasks).sum()),
        ),
        (
            "outcomes",
            J::Int(projects.iter().map(|p| p.outcomes).sum()),
        ),
        ("agent_hours", sum(|p| p.hours)?),
        (
            "needs_you",
            J::Int(
                projects
                    .iter()
                    .filter(|p| p.attention == 0)
                    .count()
                    .try_into()
                    .ok()?,
            ),
        ),
    ]);
    let cached = i64::try_from(projects.len().checked_sub(misses)?).ok()?;
    Some(Board {
        projects: projects.into_iter().map(|project| project.row).collect(),
        totals,
        unknown,
        cached,
        writes,
    })
}
