//! `research.refresh` for `careerbrew checkup` (#2129): `work/research.py`
//! and the `@_writes` writers of `work/projects.py` are the reference.
//!
//! [`plan`] makes every read and writes nothing, so a source it cannot
//! read as Python does hands the run over with the home as it was:
//! - a web page that is no GitHub pull request or issue;
//! - a memory source while project memory sync is on;
//! - a notes file or an answer the shared readers refuse.
//!
//! [`Refresh::apply`] then writes the notes, the marks, the stamps and the
//! proposals, and logs Python's `work.project` rows.

use careerbrew_vault::canon::Canon;

use super::super::rust24::{
    emit_json, get, get_mut, load_projects, plain_map, pop, put, quoted, record_mut, save_yaml,
    truthy,
};
use super::super::rust28absorb as absorb;
use super::super::Ctx;

const READING_OFF: &str = "reading business data is off here (run checkup in your terminal)";

type Records = Vec<(String, Canon)>;

/// One stale source, as `projects.stale_sources` lists it.
pub(super) struct Stale {
    /// Tenths of a day; None for a source never checked.
    pub(super) age: Option<i64>,
    pub(super) project: String,
    pub(super) kind: String,
    pub(super) reference: String,
    /// The agent reads it itself, so checkup does not count it.
    pub(super) agent: bool,
}

#[derive(Default)]
struct Read {
    notes: Vec<String>,
    /// (kind, ref, title) of each related source the read found.
    proposed: Vec<(String, String, String)>,
}

/// The writes of one refresh, decided before the first of them.
pub(super) struct Refresh {
    before: String,
    pub(super) every: Records,
    memory: Vec<(String, String, Vec<String>)>,
    /// How many sources each `check` stamped.
    checks: Vec<usize>,
    pub(super) refreshed: usize,
    pub(super) proposed: usize,
}

/// Stalest first, never checked before all; file order for ties.
pub(super) fn stale_sources(
    ctx: &Ctx,
    reading: &careerbrew_projects::views::Reading,
    now: chrono::DateTime<chrono::FixedOffset>,
    every: &[(String, Canon)],
) -> Option<Vec<Stale>> {
    use super::super::rust24::printable;
    let mut stale = Vec::new();
    for (name, project) in every {
        let record = plain_map(project)?;
        if !printable(name) {
            return None;
        }
        let limit = match get(record, "stale_after_days") {
            None => 7,
            Some(Canon::Int(n)) => n.to_string().parse::<i64>().ok()?,
            _ => return None,
        };
        let limit = chrono::Duration::try_days(limit)?;
        if get(record, "archived_at").is_some_and(truthy) {
            continue;
        }
        let Canon::List(sources) = get(record, "sources")? else {
            return None;
        };
        for source in sources {
            let fields = plain_map(source)?;
            let (kind, reference) = absorb::kind_ref(source)?;
            if !printable(kind) || !printable(reference) {
                return None;
            }
            match get(fields, "reference") {
                Some(Canon::Bool(true)) => continue,
                Some(Canon::Bool(false)) => (),
                None | Some(Canon::Null) => {
                    // A link without a plugin has the built-in rules only.
                    let why = if ctx.plugins_present() || !reference.contains("://") {
                        reading.unreadable_reason(reference, kind)?
                    } else {
                        absorb::no_reader(reference)?
                    };
                    if !why.is_empty() {
                        continue;
                    }
                }
                _ => return None,
            }
            let age = match get(fields, "checked_at") {
                None | Some(Canon::Null) => None,
                Some(Canon::Str(stamp)) if stamp.is_empty() => None,
                Some(Canon::Str(stamp)) => {
                    let age = now - chrono::DateTime::parse_from_rfc3339(stamp).ok()?;
                    if age <= limit {
                        continue;
                    }
                    // Python sorts the rounded age. Leave half-tenths to Python.
                    let micros = age.num_microseconds()?;
                    if micros % 8_640_000_000 == 4_320_000_000 {
                        return None;
                    }
                    Some((micros as f64 / 8_640_000_000.0).round() as i64)
                }
                _ => return None,
            };
            stale.push(Stale {
                age,
                project: name.clone(),
                kind: kind.to_owned(),
                reference: reference.to_owned(),
                agent: reading.reader(kind, reference)? == "agent",
            });
        }
    }
    stale.sort_by_key(|s| s.age.map(std::cmp::Reverse));
    Some(stale)
}

/// `source.get("checked_at")` of the first source of this kind and ref.
fn checked_at(every: &[(String, Canon)], stale: &Stale) -> Option<String> {
    let record = plain_map(&every.iter().find(|(n, _)| n == &stale.project)?.1)?;
    let Canon::List(sources) = get(record, "sources")? else {
        return None;
    };
    let source = sources
        .iter()
        .find(|s| absorb::kind_ref(s) == Some((stale.kind.as_str(), stale.reference.as_str())))?;
    match get(plain_map(source)?, "checked_at") {
        Some(Canon::Str(stamp)) => Some(stamp.clone()),
        _ => Some(String::new()),
    }
}

/// `research.read`: the notes, or the reason Python records. None when
/// only Python can read it.
fn read(
    vault: &careerbrew_vault::transfer::Context,
    reading: &careerbrew_projects::views::Reading,
    stale: &Stale,
    since: Option<&str>,
) -> Option<Result<Read, String>> {
    use super::super::rust24;
    let (kind, reference) = (stale.kind.as_str(), stale.reference.as_str());
    let why = reading.unreadable_reason(reference, kind)?;
    if !why.is_empty() {
        return Some(Err(why));
    }
    if stale.agent {
        return Some(Err(format!(
            "the agent reads {kind} sources itself (plugin agent_reads), so careerbrew never fetches them"
        )));
    }
    let root = &vault.root;
    if kind == "memory" && careerbrew_memory::memory_sync::enabled(root).ok()? {
        return None;
    }
    let notes = |notes| {
        Some(Ok(Read {
            notes,
            ..Read::default()
        }))
    };
    if let Some(changed) = careerbrew_memory::research::file_change(root, kind, reference, since) {
        if !changed {
            return notes(Vec::new());
        }
        let path = crate::events::expand_user(reference, std::env::var("HOME").ok())?;
        let path = root.join(path);
        return notes(absorb::local_notes(&vault.store(), root, path.to_str()?)?);
    }
    match kind {
        "repo" => match rust24::repo_pulls(vault, reference)? {
            Ok(pulls) => {
                let updated = |pull: &serde_json::Value| {
                    pull.get("updated_at")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("")
                        .to_owned()
                };
                let fresh = pulls
                    .into_iter()
                    .filter(|pull| since.is_none_or(|since| updated(pull).as_str() > since))
                    .collect::<Vec<_>>();
                notes(absorb::pull_notes(&fresh)?)
            }
            Err(reason) => Some(Err(reason)),
        },
        "tracker" | "chat" | "doc" => Some(
            rust24::project_network_read(vault, kind, reference, since)?.map(|read| Read {
                notes: read.notes,
                proposed: read
                    .proposed
                    .into_iter()
                    .map(|(key, title)| ("tracker".to_owned(), key, title))
                    .collect(),
            }),
        ),
        "url" => {
            absorb::refs::github_item(reference)??;
            if let Some(reason) = rust24::github_refusal(vault)? {
                return Some(Err(reason));
            }
            let item = rust24::github_item_notes(vault, reference)?;
            let changed = since
                .is_none_or(|since| careerbrew_memory::research::after(&item.updated, Some(since)));
            notes(if changed { item.notes } else { Vec::new() })
        }
        _ => Some(Err(format!("no reader for {kind}"))),
    }
}

/// Stamp every source saved as `reference`; how many there were.
fn stamp_sources(
    every: &mut Records,
    project: &str,
    reference: &str,
    change: impl Fn(&mut Vec<(Canon, Canon)>),
) -> Option<usize> {
    let Canon::List(sources) = get_mut(record_mut(every, project)?, "sources")? else {
        return None;
    };
    let mut hits = 0;
    for source in sources {
        if absorb::kind_ref(source)?.1 != reference {
            continue;
        }
        let Canon::Map(pairs) = source else {
            return None;
        };
        change(pairs);
        hits += 1;
    }
    Some(hits)
}

/// `projects.add_proposals` for one found source.
fn propose(
    every: &mut Records,
    project: &str,
    found: &(String, String, String),
    parent: &str,
) -> Option<()> {
    let (kind, reference, title) = found;
    let record = record_mut(every, project)?;
    let extra = [("title", title.as_str()), ("parent", parent)]
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(key, value)| {
            let words = value.split_whitespace().collect::<Vec<_>>().join(" ");
            (key, words.chars().take(200).collect::<String>())
        })
        .collect::<Vec<_>>();
    let same = |source: &Canon| absorb::kind_ref(source) == Some((kind, reference));
    let tracked =
        matches!(get(record, "sources"), Some(Canon::List(list)) if list.iter().any(same));
    let mut proposed = match get(record, "proposed") {
        None => Vec::new(),
        Some(Canon::List(list)) => list.clone(),
        _ => return None,
    };
    if let Some(old) = proposed.iter_mut().find(|item| same(item)) {
        let Canon::Map(pairs) = old else {
            return None;
        };
        for (key, value) in extra {
            if !get(pairs, key).is_some_and(truthy) {
                put(pairs, key, Canon::Str(value));
            }
        }
    } else if !tracked {
        let mut pairs = vec![
            (Canon::Str("kind".into()), Canon::Str(kind.clone())),
            (Canon::Str("ref".into()), Canon::Str(reference.clone())),
        ];
        for (key, value) in extra {
            pairs.push((Canon::Str(key.into()), Canon::Str(value)));
        }
        proposed.push(Canon::Map(pairs));
    } else {
        return Some(());
    }
    put(record, "proposed", Canon::List(proposed));
    Some(())
}

/// Every read of `research.refresh`. None hands the run to Python.
pub(super) fn plan(
    ctx: &Ctx,
    vault: &careerbrew_vault::transfer::Context,
    reading: &careerbrew_projects::views::Reading,
    now: chrono::DateTime<chrono::FixedOffset>,
    read_allowed: bool,
    loaded: Records,
) -> Option<Refresh> {
    let store = vault.store();
    let before = save_yaml(&loaded)?;
    let mut every = loaded;
    absorb::normalize_for_add(&mut every)?;
    let stamp = absorb::utc_now(ctx, &store)?;
    let today = stamp.get(..10)?.to_owned();
    let mut memory = Vec::new();
    let mut checks = Vec::new();
    let mut found = Vec::new();
    let (mut refreshed, mut proposed) = (0, 0);
    for stale in stale_sources(ctx, reading, now, &every)? {
        let checked = checked_at(&every, &stale)?;
        if checked.get(..10) == Some(today.as_str()) {
            continue;
        }
        let since = Some(checked.as_str()).filter(|s| !s.is_empty());
        let got = if read_allowed {
            read(vault, reading, &stale, since)?
        } else {
            Err(READING_OFF.to_owned())
        };
        let got = match got {
            Ok(got) => got,
            Err(reason) => {
                let reason = reason.chars().take(200).collect::<String>();
                stamp_sources(&mut every, &stale.project, &stale.reference, |source| {
                    put(source, "stale_reason", Canon::Str(reason.clone()));
                })?;
                continue;
            }
        };
        let projects = careerbrew_setup::value::from_canon(&Canon::Map(
            every
                .iter()
                .map(|(n, p)| (Canon::Str(n.clone()), p.clone()))
                .collect(),
        ));
        let path = careerbrew_projects::projects::notes_path(&projects, &stale.project);
        let record = record_mut(&mut every, &stale.project)?;
        let own_memory = get(record, "memory").is_some_and(truthy);
        // `known`: the sources before this stamp.
        let known = match get(record, "sources")? {
            Canon::List(list) => list.clone(),
            _ => return None,
        };
        if !path.is_empty() && !got.notes.is_empty() {
            absorb::usable_notes(ctx, &path, None)?;
            let day = since.map_or(Some("first read"), |s| s.get(..10))?;
            let mut header = format!(
                "{today} {} {}: changes since {day}",
                stale.kind, stale.reference
            );
            if !own_memory {
                header.push_str(&format!(" (project {})", stale.project));
            }
            memory.push((path, header, got.notes.clone()));
        }
        let status = format!("refreshed: {} note(s)", got.notes.len());
        let synced_memory =
            stale.kind == "memory" && careerbrew_memory::memory_sync::enabled(&vault.root).ok()?;
        checks.push(stamp_sources(
            &mut every,
            &stale.project,
            &stale.reference,
            |source| {
                put(source, "checked_at", Canon::Str(stamp.clone()));
                pop(source, "stale_reason");
                if !synced_memory {
                    put(source, "status", Canon::Str(status.clone()));
                }
            },
        )?);
        for item in got.proposed {
            let is_known = known
                .iter()
                .any(|s| absorb::kind_ref(s) == Some((item.0.as_str(), item.1.as_str())));
            if !is_known {
                proposed += 1;
                found.push((stale.project.clone(), item, stale.reference.clone()));
            }
        }
        refreshed += 1;
    }
    for (project, item, parent) in &found {
        propose(&mut every, project, item, parent)?;
    }
    if !memory.is_empty() {
        super::super::rust16::pin_clock(&ctx.root)?;
    }
    Some(Refresh {
        before,
        every,
        memory,
        checks,
        refreshed,
        proposed,
    })
}

impl Refresh {
    /// None when the records could not be saved, or changed since the plan.
    pub(super) fn apply(&self, ctx: &Ctx) -> Option<()> {
        let vault = super::super::rust24::vault_context()?;
        let store = vault.store();
        for (path, header, notes) in &self.memory {
            careerbrew_memory::memory_sync::append(&ctx.root, path, header, notes).ok()?;
        }
        let after = save_yaml(&self.every)?;
        super::super::rust24::under_lock(ctx, || -> Option<()> {
            if save_yaml(&load_projects(&store, &ctx.root)?)? != self.before {
                return None;
            }
            if after != self.before {
                store
                    .write_text(&ctx.root.join("work").join("projects.yaml"), &after)
                    .ok()?;
            }
            Some(())
        })??;
        let event = |action: &str, count: usize| {
            emit_json(
                ctx,
                "work.project",
                &[
                    ("action", quoted(action)),
                    ("count", count.to_string()),
                    ("status", quoted("ok")),
                ],
            );
        };
        for hits in &self.checks {
            event("check", *hits);
        }
        event("refresh", self.refreshed);
        Some(())
    }
}
