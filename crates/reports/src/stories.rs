//! `review.story_metrics`: the outcome metrics of stories US-17..US-25.
//! None means Python has to answer.

use crate::funnel::truthy;
use crate::review::{
    get, need_number, or_empty_map, plain_map, py_sum, round, small_int, story_iso, str_of, Clock,
    Metrics, Num, Pairs, Reader,
};
use careerbrew_career::{career_ops::company_key, ranking::own_prep};
use careerbrew_teacher::interview::{companies, find_company};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::transfer::Context;
use chrono::{DateTime, Duration, FixedOffset};
use std::path::{Path, PathBuf};

/// The done tasks in `work/tasks.yaml`: id -> its `done_at` local day.
pub fn done_tasks(r: &Reader, clock: &Clock) -> Option<Vec<(String, String)>> {
    let data = or_empty_map(r.yaml(&r.path("work/tasks.yaml"))?)?;
    let tasks = match get(&data, "tasks") {
        None => Vec::new(),
        Some(Canon::List(items)) => items.clone(),
        Some(_) => return None,
    };
    let mut out: Vec<(String, String)> = Vec::new();
    for task in &tasks {
        let task = plain_map(task)?;
        match get(task, "status") {
            Some(Canon::Str(status)) if status == "done" => {}
            None | Some(Canon::Str(_) | Canon::Null) => continue,
            Some(_) => return None,
        }
        let id = str_of(task, "id")?.to_owned();
        let day = match get(task, "done_at") {
            None | Some(Canon::Null) => String::new(),
            Some(Canon::Str(text)) => clock.story_day(text)?,
            Some(_) => return None,
        };
        match out.iter_mut().find(|(other, _)| *other == id) {
            Some(slot) => slot.1 = day,
            None => out.push((id, day)),
        }
    }
    Some(out)
}

pub fn plan_files(r: &Reader) -> Option<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(r.path("day")) else {
        return Some(out);
    };
    for entry in entries {
        let entry = entry.ok()?;
        let name = entry.file_name().into_string().ok()?;
        if name.starts_with("plan-") && name.ends_with(".json") {
            if !entry.path().is_file() {
                return None;
            }
            let stem = name.strip_suffix(".json")?;
            out.push((stem[5..].to_owned(), entry.path()));
        }
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    Some(out)
}

/// The companies of the strategy's dream and target tiers, in that order.
pub fn top_companies(r: &Reader) -> Option<Vec<String>> {
    let plan = or_empty_map(r.json(&r.path("jobs/strategy.json"), Canon::Map(Vec::new()))?)?;
    let tiers = match get(&plan, "tiers") {
        None | Some(Canon::Null) => Vec::new(),
        Some(value) => or_empty_map(value.clone())?,
    };
    let mut out = Vec::new();
    for tier in ["dream", "target"] {
        match get(&tiers, tier) {
            None => {}
            Some(Canon::List(rows)) => {
                for row in rows {
                    out.push(str_of(plain_map(row)?, "company")?.to_owned());
                }
            }
            Some(_) => return None,
        }
    }
    Some(out)
}

/// US-17: the share of those companies with a sourced interview loop.
fn sourced_share(companies: &[(String, Pairs)], tops: &[String]) -> Option<Option<Num>> {
    let mut sourced = 0_i64;
    for name in tops {
        sourced += i64::from(find_company(companies, name)?.is_some());
    }
    Some((!tops.is_empty()).then(|| Num::Float(round(sourced as f64 / tops.len() as f64, 3))))
}

/// US-22: the shortest time from a plugin's first install to its first
/// evidence, in minutes. A plugin is its lock entry.
fn setup_minutes(plugins: &[serde_json::Value], evidence: &[Pairs]) -> Option<Option<Num>> {
    let mut best: Option<f64> = None;
    for plugin in plugins {
        // Python takes any true value and reads `str(value)`; only a
        // string is read here.
        let installed = match plugin.get("first_installed_at") {
            Some(first) if truthy(first) => first.as_str()?,
            _ => match plugin.get("installed_at") {
                None => "",
                Some(value) => value.as_str()?,
            },
        };
        let installed = story_iso(installed).ok()?;
        let mut first = None;
        for row in evidence {
            // Python reads `p["origin"]` only for a row it compares.
            let origin = plugin.get("origin")?.as_str()?;
            if !matches!(get(row, "origin"), Some(Canon::Str(o)) if o == origin) {
                continue;
            }
            let collected = match get(row, "collected_at") {
                None => "",
                Some(Canon::Str(text)) => text.as_str(),
                Some(_) => return None,
            };
            let Some(at) = story_iso(collected).ok()? else {
                continue;
            };
            if installed.is_none_or(|since| at >= since) {
                first = Some(first.map_or(at, |held: DateTime<FixedOffset>| held.min(at)));
            }
        }
        if let (Some(since), Some(first)) = (installed, first) {
            let minutes = (first - since).num_microseconds()? as f64 / 1e6 / 60.0;
            best = Some(best.map_or(minutes, |held| held.min(minutes)));
        }
    }
    Some(best.map(|minutes| Num::Float(round(minutes, 1))))
}

fn compact_name(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Mail scan saves a domain, not an employer. Shared senders give no hint.
fn sender_hint(domain: &str) -> Option<String> {
    let domain = domain.trim().trim_end_matches('.').to_lowercase();
    let mut labels = domain.rsplit('.');
    let suffix = labels.next()?;
    let mut name = labels.next()?;
    // Common two-part endings such as co.uk and com.au.
    if suffix.len() == 2 && matches!(name, "co" | "com" | "org" | "net" | "ac" | "gov") {
        name = labels.next()?;
    }
    let name = compact_name(name);
    match name.as_str() {
        "" | "greenhouse" | "greenhousemail" | "lever" | "levermail" | "ashby" | "ashbyhq"
        | "workday" | "myworkday" | "myworkdayjobs" | "workable" | "smartrecruiters" | "icims"
        | "jobvite" | "bamboohr" | "linkedin" | "indeed" | "taleo" | "gmail" | "googlemail"
        | "outlook" | "hotmail" | "live" | "yahoo" | "icloud" | "proton" | "protonmail" | "aol"
        | "fastmail" | "gmx" | "mail" => None,
        _ => Some(name),
    }
}

fn domain_matches(hint: &str, company: &str) -> bool {
    let (short, long) = if hint.len() <= company.len() {
        (hint, company)
    } else {
        (company, hint)
    };
    short.chars().filter(|c| c.is_alphabetic()).nth(2).is_some() && long.contains(short)
}

/// `review.story_metrics(at)`. `vault` is the data root of `r`; `repo` is
/// the checkout Python reads.
pub fn story_metrics(r: &Reader, vault: &Context, clock: &Clock, repo: &Path) -> Option<Metrics> {
    let at = clock.at;
    let mut out = Vec::new();
    let tops = top_companies(r)?;
    let sourced = if tops.is_empty() {
        None
    } else {
        sourced_share(&companies(vault, &repo.join("knowledge"))?, &tops)?
    };
    out.push(("loops_sourced", sourced));

    let mut scores = Vec::new();
    if let Ok(entries) = std::fs::read_dir(r.path("prep")) {
        let mut files = Vec::new();
        for entry in entries {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            if name.ends_with(".json") {
                files.push(entry.path());
            }
        }
        files.sort();
        for file in files {
            let data = or_empty_map(r.json(&file, Canon::Map(Vec::new()))?)?;
            let runs = match get(&data, "runs") {
                None | Some(Canon::Null) => continue,
                Some(Canon::List(runs)) => runs.clone(),
                Some(_) => return None,
            };
            let Some(last) = runs.last() else { continue };
            let last = plain_map(last)?;
            let Some(d) = story_iso(str_of(last, "at")?).ok()? else {
                continue;
            };
            if (at - d) <= Duration::days(14) {
                scores.push(need_number(get(last, "score"))?);
            }
        }
    }
    out.push((
        "prep_score",
        (!scores.is_empty())
            .then(|| Num::Float(round(py_sum(&scores).f() / scores.len() as f64, 3))),
    ));

    let mut inbox = r.rows(&r.path("jobs/inbox.jsonl"))?;
    let mut seen = std::collections::HashSet::new();
    inbox.reverse(); // Last copy of a message wins, as in the Python review.
    inbox.retain(|row| match str_of(row, "id") {
        Some(id) if !id.is_empty() => seen.insert(id.to_owned()),
        _ => true,
    });
    let company = |row: &Pairs| company_key(str_of(row, "company").unwrap_or_default());
    let mut apps = Vec::new();
    for row in r.rows(&r.path("jobs/applications.jsonl"))? {
        if let Some(d) = story_iso(str_of(&row, "at")?).ok()? {
            let name = company(&row);
            apps.push((d, compact_name(&name), name));
        }
    }
    let mut followed = 0_i64;
    let mut eligible = 0_i64;
    for message in &inbox {
        let received = match get(message, "received") {
            None => continue,
            Some(Canon::Str(text)) => text,
            Some(_) => return None,
        };
        let Some(start) = story_iso(received).ok()? else {
            continue;
        };
        let deadline = start.checked_add_signed(Duration::days(2))?;
        let sender = company(message);
        let hint = str_of(message, "sender_domain").and_then(sender_hint);
        let answered = apps.iter().any(|(step, compact, name)| {
            if *step < start || *step > deadline || *step > at {
                return false;
            }
            if name.is_empty() {
                return true;
            }
            if !sender.is_empty() {
                return sender == *name;
            }
            hint.as_deref()
                .is_none_or(|domain| domain_matches(domain, compact))
        });
        followed += i64::from(answered);
        eligible += i64::from(answered || deadline <= at);
    }
    out.push((
        "interview_followup",
        (eligible > 0).then(|| Num::Float(round(followed as f64 / eligible as f64, 3))),
    ));
    let plugins: Vec<_> = careerbrew_setup::plugins::installed_in(vault, true)
        .ok()?
        .into_iter()
        .map(|plugin| plugin.entry)
        .collect();
    let evidence = r.rows(&r.path("work/evidence.jsonl"))?;
    out.push(("plugin_setup_minutes", setup_minutes(&plugins, &evidence)?));

    let mut hist = watch_history(r)?;
    hist.sort_by(|a, b| a.f().total_cmp(&b.f()));
    out.push((
        "watcher_cpu_ms",
        (!hist.is_empty()).then(|| {
            let index = ((0.95 * hist.len() as f64) as usize).min(hist.len() - 1);
            Num::Float(hist[index].f())
        }),
    ));

    let done = done_tasks(r, clock)?;
    let mut suggestions = Vec::new();
    for row in r.rows(&r.path("day/suggestions.jsonl"))? {
        if get(&row, "plugin").is_none() && str_of(&row, "kind") != Some("gate") {
            suggestions.push((
                str_of(&row, "task")?.to_owned(),
                str_of(&row, "at")?.to_owned(),
            ));
        }
    }
    out.push((
        "suggestion_follow_rate",
        if suggestions.is_empty() {
            None
        } else {
            let mut hits = 0_i64;
            for (task, when) in &suggestions {
                let day = clock.story_day(when)?;
                if done.iter().any(|(id, d)| id == task && *d == day) {
                    hits += 1;
                }
            }
            Some(Num::Float(round(hits as f64 / suggestions.len() as f64, 3)))
        },
    ));

    // Match the planner's previous_workdays horizon, including weekends.
    let oldest = (clock.date() - Duration::days(7)).to_string();
    let today = clock.date().to_string();
    let past: Vec<_> = plan_files(r)?
        .into_iter()
        .filter(|(stem, _)| oldest <= *stem && *stem < today)
        .collect();
    out.push((
        "plan_done_rate",
        match past.last() {
            None => None,
            Some((_, path)) => {
                let data = or_empty_map(r.json(path, Canon::Map(Vec::new()))?)?;
                let schedule = match get(&data, "schedule") {
                    None | Some(Canon::Null) => Vec::new(),
                    Some(Canon::List(items)) => items.clone(),
                    Some(_) => return None,
                };
                let mut hits = 0_i64;
                let mut planned = 0_i64;
                for item in &schedule {
                    let task = str_of(plain_map(item)?, "task")?;
                    if own_prep(task) {
                        continue;
                    }
                    planned += 1;
                    if done.iter().any(|(id, _)| id == task) {
                        hits += 1;
                    }
                }
                (planned > 0).then(|| Num::Float(round(hits as f64 / planned as f64, 3)))
            }
        },
    ));
    Some(out)
}

/// `watch.read_state()["cpu_history"]`: every entry must be a number.
pub fn watch_history(r: &Reader) -> Option<Vec<Num>> {
    let state = r.json(&r.path("day/watch.json"), Canon::Null)?;
    let state = or_empty_map(state)?;
    match get(&state, "version") {
        None => {}
        Some(value) => {
            small_int(value)?;
        }
    }
    match get(&state, "cpu_history") {
        None | Some(Canon::Null) => Some(Vec::new()),
        Some(Canon::List(items)) => items.iter().map(|x| need_number(Some(x))).collect(),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(pairs: &[(&str, &str)]) -> Pairs {
        let text = |t: &str| Canon::Str(t.into());
        pairs.iter().map(|(k, v)| (text(k), text(v))).collect()
    }

    #[test]
    fn a_company_counts_once_under_any_spelling() {
        let companies = vec![("acme".to_owned(), row(&[("name", "Acme Inc.")]))];
        let tops = ["ACME llc".to_owned(), "Example Shop".to_owned()];
        assert_eq!(
            sourced_share(&companies, &tops),
            Some(Some(Num::Float(0.5)))
        );
        assert_eq!(sourced_share(&companies, &[]), Some(None));
    }

    #[test]
    fn setup_time_runs_from_the_first_install_to_the_first_later_evidence() {
        let plugin = json!({"origin": "plugin:a", "installed_at": "2026-11-20T10:00:00+00:00",
            "first_installed_at": "2026-11-20T09:00:00+00:00"});
        let evidence = [
            row(&[
                ("origin", "plugin:a"),
                ("collected_at", "2026-11-20T08:00:00+00:00"),
            ]),
            row(&[
                ("origin", "plugin:a"),
                ("collected_at", "2026-11-20T11:00:00+00:00"),
            ]),
            row(&[
                ("origin", "plugin:a"),
                ("collected_at", "2026-11-20T09:07:30Z"),
            ]),
            row(&[
                ("origin", "plugin:b"),
                ("collected_at", "2026-11-20T09:01:00+00:00"),
            ]),
        ];
        assert_eq!(
            setup_minutes(std::slice::from_ref(&plugin), &evidence),
            Some(Some(Num::Float(7.5)))
        );
        assert_eq!(setup_minutes(&[plugin], &[]), Some(None));
        assert_eq!(setup_minutes(&[], &evidence), Some(None));
    }

    #[test]
    fn a_first_install_that_is_set_and_not_text_is_refused() {
        let with = |first: serde_json::Value| {
            json!({"origin": "plugin:a", "installed_at": "2026-11-20T09:00:00+00:00",
                "first_installed_at": first})
        };
        let evidence = [row(&[
            ("origin", "plugin:a"),
            ("collected_at", "2026-11-20T09:30:00+00:00"),
        ])];
        for set in [json!(20261120), json!(true), json!(["x"])] {
            assert_eq!(setup_minutes(&[with(set)], &evidence), None);
        }
        for unset in [json!(null), json!(false), json!(0), json!("")] {
            assert_eq!(
                setup_minutes(&[with(unset)], &evidence),
                Some(Some(Num::Float(30.0)))
            );
        }
    }

    #[test]
    fn a_time_without_a_zone_is_utc_and_a_missing_origin_is_refused_once_compared() {
        let plugin = json!({"origin": "plugin:a", "installed_at": "2026-11-20T09:00:00"});
        let evidence = [row(&[
            ("origin", "plugin:a"),
            ("collected_at", "2026-11-20T09:15:00+00:00"),
        ])];
        assert_eq!(
            setup_minutes(&[plugin], &evidence),
            Some(Some(Num::Float(15.0)))
        );
        let nameless = json!({"installed_at": "2026-11-20T09:00:00+00:00"});
        assert_eq!(
            setup_minutes(std::slice::from_ref(&nameless), &evidence),
            None
        );
        assert_eq!(setup_minutes(&[nameless], &[]), Some(None));
    }
}
