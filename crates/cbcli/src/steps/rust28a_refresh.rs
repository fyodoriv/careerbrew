//! `research.refresh` for `careerbrew checkup` (#2129): `work/research.py`
//! and the `@_writes` writers of `work/projects.py` are the reference.
//!
//! [`plan`] writes nothing. It first prepares every read, so a source it
//! cannot read as Python does hands the run over before the first request,
//! with the home as it was: an address or a proxy setting this client cannot
//! use as `urllib` does, or a notes file or a connector setting the shared
//! readers refuse.
//!
//! [`Refresh::apply`] then writes the notes, and under the locks loads the
//! records again and puts the marks, the stamps and the proposals on them,
//! as each Python writer does. It logs Python's `work.project` rows.

use careerbrew_vault::canon::Canon;

use super::super::rust24::{
    emit_json, get, get_mut, load_projects, plain_map, pop, put, quoted, record_mut, save_yaml,
    truthy,
};
use super::super::rust28absorb as absorb;
use super::super::Ctx;

const READING_OFF: &str = "reading business data is off here (run checkup in your terminal)";

type Records = Vec<(String, Canon)>;

/// The link's own host, when it and an `allowed_hosts` entry both hold a
/// character outside host names: `Reading` cannot read such a host itself.
fn odd_host(reading: &careerbrew_projects::views::Reading, reference: &str) -> Option<String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    let mut entries = reading.allowed_hosts.iter().flatten();
    if !reference.contains("://") || entries.all(|host| host.chars().all(plain)) {
        return None;
    }
    absorb::refs::python_host(reference).filter(|host| !host.chars().all(plain))
}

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
    /// The memory synchronizer reads this source, at the time of the write.
    synced: bool,
    /// (kind, ref, title) of each related source the read found.
    proposed: Vec<(String, String, String)>,
}

/// One writer call of `research.refresh`.
#[derive(Clone)]
enum Change {
    /// `projects.mark_unreadable`.
    Unread {
        project: String,
        reference: String,
        reason: String,
    },
    /// `projects.check`.
    Check {
        project: String,
        reference: String,
        status: Option<String>,
        /// The memory synchronizer reads this source.
        synced: bool,
    },
    /// `projects.add_proposals` for one found source.
    Propose {
        project: String,
        found: (String, String, String),
        parent: String,
    },
}

/// The writes of one refresh, decided before the first of them.
pub(super) struct Refresh {
    /// A source was asked: from here a hand-over would ask it again.
    pub(super) sent: bool,
    /// The records as the writes leave them, for the checkup row.
    pub(super) every: Records,
    changes: Vec<Change>,
    /// The `checked_at` of each check.
    stamp: String,
    memory: Vec<(String, String, Vec<String>)>,
    /// A synced memory file is among the reads.
    synced: bool,
    pub(super) refreshed: usize,
    pub(super) proposed: usize,
}

/// Stalest first, never checked before all; file order for ties. With
/// `written`, the writes are out, and a link no check reads counts as stale.
pub(super) fn stale_sources(
    ctx: &Ctx,
    reading: &careerbrew_projects::views::Reading,
    now: chrono::DateTime<chrono::FixedOffset>,
    every: &[(String, Canon)],
    written: bool,
) -> Option<Vec<Stale>> {
    // Python compares a link's whole host with each `allowed_hosts` entry,
    // so the entries are spelled as the stand-in host is.
    let judged = careerbrew_projects::views::Reading {
        data_root: reading.data_root.clone(),
        home: reading.home.clone(),
        now: reading.now,
        agent_reads: reading.agent_reads.clone(),
        allowed_hosts: reading
            .allowed_hosts
            .as_ref()
            .map(|hosts| hosts.iter().map(|host| absorb::stand_in(host)).collect()),
    };
    let mut stale = Vec::new();
    for (name, project) in every {
        let record = plain_map(project)?;
        let limit = careerbrew_projects::views::stale_days(get(record, "stale_after_days"))?;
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
            // The link checks take ASCII only; the host decides them. After
            // the writes a link no check reads counts as stale.
            let ascii = absorb::checkable(reference).or_else(|| written.then(String::new))?;
            match get(fields, "reference") {
                Some(Canon::Bool(true)) => continue,
                Some(Canon::Bool(false)) => (),
                None | Some(Canon::Null) => {
                    // A link without a plugin has the built-in rules only.
                    let why = if ctx.plugins_present() || !reference.contains("://") {
                        judged.unreadable_reason(&ascii, kind)
                    } else {
                        absorb::no_reader(&ascii)
                    };
                    // After the writes a link no check reads counts as stale.
                    let why = why.or_else(|| written.then(String::new))?;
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
                    let age = now - careerbrew_vault::clock::aware_at(stamp)?;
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
                agent: judged
                    .reader(kind, &ascii)
                    .or_else(|| written.then_some("you"))?
                    == "agent",
            });
        }
    }
    stale.sort_by_key(|s| s.age.map(std::cmp::Reverse));
    Some(stale)
}

/// Whether a granted refresh would read a source: one that is stale and was
/// not checked today.
pub(super) fn due(
    ctx: &Ctx,
    reading: &careerbrew_projects::views::Reading,
    now: chrono::DateTime<chrono::FixedOffset>,
    mut every: Records,
) -> Option<bool> {
    absorb::normalize_for_add(&mut every, false)?;
    let today = now.naive_utc().date().to_string();
    for stale in stale_sources(ctx, reading, now, &every, false)? {
        if checked_at(&every, &stale)?.get(..10) != Some(today.as_str()) {
            return Some(true);
        }
    }
    Some(false)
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

/// One source, with every decision made that needs no request.
enum Job {
    /// Read already: a local file.
    Done(Vec<String>),
    Repo(super::super::rust24::RepoTarget),
    Item(super::super::rust24::ItemTarget),
    Network(super::super::rust24::NetworkTarget),
    Page(super::super::rust24::PageTarget),
    /// A memory file while project memory sync is on: the synchronizer reads
    /// it into the project, so there are no notes to copy.
    Synced,
}

/// `research.read` up to its first request: the job, or the reason Python
/// records. None when only Python can read it.
fn prepare(
    vault: &careerbrew_vault::transfer::Context,
    reading: &careerbrew_projects::views::Reading,
    stale: &Stale,
    since: Option<&str>,
) -> Option<Result<Job, String>> {
    use super::super::rust24;
    let (kind, reference) = (stale.kind.as_str(), stale.reference.as_str());
    let why = match odd_host(reading, reference) {
        Some(host) => reading.host_reason(&host, kind),
        None => reading.unreadable_reason(reference, kind)?,
    };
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
        return Some(Ok(Job::Synced));
    }
    if let Some(changed) = careerbrew_memory::research::file_change(root, kind, reference, since) {
        if !changed {
            return Some(Ok(Job::Done(Vec::new())));
        }
        let path = crate::events::expand_user(reference, std::env::var("HOME").ok())?;
        let path = root.join(path);
        let notes = absorb::local_notes(&vault.store(), root, kind, path.to_str()?)?;
        return Some(notes.map(Job::Done));
    }
    match kind {
        "repo" => Some(rust24::repo_source_target(vault, reference)?.map(Job::Repo)),
        "tracker" | "chat" | "doc" => {
            Some(rust24::source_target(vault, kind, reference)?.map(Job::Network))
        }
        "url" => match absorb::refs::github_item(reference)? {
            Some(_) => Some(rust24::github_item_target(vault, reference)?.map(Job::Item)),
            // Python allows and requests such a host by its own rules. A
            // plain proxy gets none: the address does not encode.
            None if !absorb::ascii_host(reference)
                && !careerbrew_sources::transport::Transport::from_env()
                    .refuses_unsent(reference) =>
            {
                None
            }
            None => Some(rust24::page_target(reference)?.map(Job::Page)),
        },
        _ => Some(Err(format!("no reader for {kind}"))),
    }
}

/// The requests of one job: the notes, or the reason Python records.
fn send(job: Job, kind: &str, since: Option<&str>) -> Result<Read, String> {
    let notes = |notes| Read {
        notes,
        ..Read::default()
    };
    match job {
        Job::Done(found) => Ok(notes(found)),
        Job::Synced => Ok(Read {
            synced: true,
            ..Read::default()
        }),
        Job::Page(target) => target.send().map(|text| notes(absorb::key_lines(&text))),
        Job::Repo(target) => match target.send() {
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
                // A pull request of another shape is Python's `KeyError`.
                absorb::pull_notes(&fresh)
                    .map(notes)
                    .ok_or_else(|| format!("{kind} could not be read (KeyError)"))
            }
            Err(reason) => Err(reason),
        },
        Job::Item(target) => target.send().map(|item| {
            let changed = since
                .is_none_or(|since| careerbrew_memory::research::after(&item.updated, Some(since)));
            notes(if changed { item.notes } else { Vec::new() })
        }),
        // An answer of another shape is Python's `KeyError`: the requests
        // are out, so it is recorded here.
        Job::Network(target) => match target.read(since) {
            Some(read) => read.map(|read| Read {
                notes: read.notes,
                proposed: read
                    .proposed
                    .into_iter()
                    .map(|(key, title)| ("tracker".to_owned(), key, title))
                    .collect(),
                synced: false,
            }),
            None => Err(format!("{kind} could not be read (KeyError)")),
        },
    }
}

/// Every refusal that saved input alone decides about saving the answers:
/// a hand-over after the first request would send them again.
fn savable(
    ctx: &Ctx,
    every: &Records,
    jobs: &[(Stale, Option<String>, Result<Job, String>)],
) -> Option<()> {
    let projects = careerbrew_setup::value::from_canon(&whole(every.clone()));
    let mut writes = false;
    for (stale, since, job) in jobs {
        let Ok(job) = job else { continue };
        if matches!(job, Job::Done(found) if found.is_empty()) {
            continue;
        }
        since.as_deref().map_or(Some(""), |s| s.get(..10))?;
        let record = plain_map(&every.iter().find(|(n, _)| n == &stale.project)?.1)?;
        if !matches!(get(record, "proposed"), None | Some(Canon::List(_))) {
            return None;
        }
        // The synchronizer writes, with or without a notes path.
        writes |= matches!(job, Job::Synced);
        let path = careerbrew_projects::projects::notes_path(&projects, &stale.project);
        if !path.is_empty() {
            absorb::usable_notes(ctx, &path, None)?;
            writes = true;
        }
    }
    if writes {
        super::super::rust16::keeping_clock(|| super::super::rust16::pin_clock(&ctx.root))?;
    }
    Some(())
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
    let mut every = loaded;
    absorb::normalize_for_add(&mut every, false)?;
    let stamp = absorb::utc_now(ctx, &store)?;
    let today = stamp.get(..10)?.to_owned();
    // Every token and address first: a hand-over sends no request.
    let mut jobs = Vec::new();
    let mut checked_sync = false;
    for stale in stale_sources(ctx, reading, now, &every, false)? {
        let checked = checked_at(&every, &stale)?;
        if checked.get(..10) == Some(today.as_str()) {
            continue;
        }
        let since = Some(checked).filter(|s| !s.is_empty());
        let job = if read_allowed {
            prepare(vault, reading, &stale, since.as_deref())?
        } else {
            Err(READING_OFF.to_owned())
        };
        if matches!(job, Ok(Job::Synced)) && !checked_sync {
            // The refresh does not repair old source refs (#2327).
            if super::super::rust24::sync_ready(ctx, false)?.repair {
                return None;
            }
            checked_sync = true;
        }
        jobs.push((stale, since, job));
    }
    savable(ctx, &every, &jobs)?;
    let mut memory = Vec::new();
    let mut synced = false;
    let mut sent = false;
    let mut changes = Vec::new();
    let mut found = Vec::new();
    let mut done = Vec::new();
    let (mut refreshed, mut proposed) = (0, 0);
    for (stale, since, job) in jobs {
        let since = since.as_deref();
        let source = (stale.project.clone(), stale.reference.clone());
        if done.contains(&source) {
            continue;
        }
        if matches!(job, Ok(Job::Synced)) && stamped_by_a_note(&ctx.root, &every, &stale, &memory) {
            continue;
        }
        // Another step may have checked it since the list was read (#2286).
        let checked = load_projects(&store, &ctx.root).and_then(|now| checked_at(&now, &stale));
        if checked.is_some_and(|at| at.get(..10) == Some(today.as_str())) {
            continue;
        }
        let got = match job {
            Ok(job) => {
                sent |= !matches!(job, Job::Done(_) | Job::Synced);
                send(job, &stale.kind, since)
            }
            Err(reason) => Err(reason),
        };
        let got = match got {
            Ok(got) => got,
            Err(reason) => {
                changes.push(Change::Unread {
                    project: stale.project,
                    reference: stale.reference,
                    reason: reason.chars().take(200).collect(),
                });
                continue;
            }
        };
        let projects = careerbrew_setup::value::from_canon(&whole(every.clone()));
        let path = careerbrew_projects::projects::notes_path(&projects, &stale.project);
        // Asked before this source's own note is added: Python knows what
        // it knew before the read.
        // What the write of an earlier note added from this file's edit.
        let imported = note_reached(&ctx.root, &every, &stale.project, &memory)
            .then(|| memory_of(&every, &stale.project))
            .flatten()
            .and_then(|file| careerbrew_memory::memory_sync::preview_of(&ctx.root, file).ok())
            .unwrap_or_default();
        let record = record_mut(&mut every, &stale.project)?;
        let own_memory = get(record, "memory").is_some_and(truthy);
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
        synced |= got.synced;
        changes.push(Change::Check {
            project: stale.project.clone(),
            reference: stale.reference.clone(),
            // A synced file's status comes from its own `status:` line.
            status: (!got.synced).then(|| format!("refreshed: {} note(s)", got.notes.len())),
            synced: got.synced,
        });
        for item in got.proposed {
            let is_known = known
                .iter()
                .any(|s| absorb::kind_ref(s) == Some((item.0.as_str(), item.1.as_str())))
                || imports_hold(&imported, &stale.project, &item.0, &item.1);
            if !is_known {
                proposed += 1;
                found.push(Change::Propose {
                    project: stale.project.clone(),
                    found: item,
                    parent: stale.reference.clone(),
                });
            }
        }
        done.push(source);
        refreshed += 1;
    }
    changes.extend(found);
    change_all(&mut every, &changes, &stamp)?;
    if !memory.is_empty() || synced {
        super::super::rust16::pin_clock(&ctx.root)?;
    }
    Some(Refresh {
        sent,
        every,
        changes,
        stamp,
        memory,
        synced,
        refreshed,
        proposed,
    })
}

/// The `memory` field of a project.
fn memory_of<'a>(every: &'a Records, project: &str) -> Option<&'a str> {
    let (_, record) = every.iter().find(|(name, _)| name == project)?;
    match get(plain_map(record)?, "memory")? {
        Canon::Str(memory) => Some(memory),
        _ => None,
    }
}

/// A note found earlier in this refresh goes into the memory file of
/// `project`: that write first imports an unread edit of the file.
fn note_reached(
    root: &std::path::Path,
    every: &Records,
    project: &str,
    notes: &[(String, String, Vec<String>)],
) -> bool {
    let file = |path: &str| {
        let path = crate::events::expand_user(path, std::env::var("HOME").ok())?;
        root.join(path).canonicalize().ok()
    };
    let Some(target) = memory_of(every, project).and_then(file) else {
        return false;
    };
    notes
        .iter()
        .any(|(path, _, _)| file(path).as_ref() == Some(&target))
}

/// Whether the imported projects track this source.
fn imports_hold(imports: &serde_json::Value, project: &str, kind: &str, reference: &str) -> bool {
    imports[project]["sources"]
        .as_array()
        .is_some_and(|sources| {
            sources
                .iter()
                .any(|source| source["kind"] == kind && source["ref"] == reference)
        })
}

/// A note reads the unread edit of this memory file before the source is
/// reached, and stamps it, so Python skips the source.
fn stamped_by_a_note(
    root: &std::path::Path,
    every: &Records,
    stale: &Stale,
    notes: &[(String, String, Vec<String>)],
) -> bool {
    memory_of(every, &stale.project) == Some(stale.reference.as_str())
        && note_reached(root, every, &stale.project, notes)
        && careerbrew_memory::memory_sync::unread_edit(root, &stale.reference).unwrap_or(false)
}

/// The `checked_at` of the memory source saved as `reference`.
fn memory_stamp<'a>(every: &'a Records, project: &str, reference: &str) -> Option<&'a Canon> {
    let record = plain_map(&every.iter().find(|(n, _)| n == project)?.1)?;
    let Canon::List(sources) = get(record, "sources")? else {
        return None;
    };
    let source = sources
        .iter()
        .find(|s| absorb::kind_ref(s) == Some(("memory", reference)))?;
    get(plain_map(source)?, "checked_at")
}

fn tracks(every: &Records, project: &str, kind: &str, reference: &str) -> bool {
    let sources = every
        .iter()
        .find(|(n, _)| n == project)
        .and_then(|(_, record)| get(plain_map(record)?, "sources"));
    matches!(sources, Some(Canon::List(list)) if list.iter().any(|s| absorb::kind_ref(s) == Some((kind, reference))))
}

/// The changes of the plan once the first synced read has run, and the
/// refreshed and proposed counts. Python reads that file first, so a later
/// memory source it stamped is skipped, and a source it added is not
/// proposed. A failed read marks each synced source and keeps the rest.
fn after_sync(
    changes: &[Change],
    before: &Records,
    after: Result<&Records, String>,
    mut refreshed: usize,
    mut proposed: usize,
) -> (Vec<Change>, usize, usize) {
    let mut kept = Vec::new();
    let mut synced = false;
    // The sources whose read came after the sync.
    let mut later = Vec::new();
    for change in changes {
        match change {
            Change::Check {
                project,
                reference,
                synced: true,
                ..
            } => {
                match &after {
                    Err(reason) => {
                        refreshed -= 1;
                        kept.push(Change::Unread {
                            project: project.clone(),
                            reference: reference.clone(),
                            reason: reason.clone(),
                        });
                        continue;
                    }
                    Ok(after)
                        if synced
                            && memory_stamp(after, project, reference)
                                != memory_stamp(before, project, reference) =>
                    {
                        refreshed -= 1;
                        continue;
                    }
                    Ok(_) => (),
                }
                synced = true;
                later.push((project.clone(), reference.clone()));
            }
            Change::Check {
                project, reference, ..
            } if synced => later.push((project.clone(), reference.clone())),
            Change::Propose {
                project,
                found,
                parent,
            } => {
                let tracked = after
                    .as_ref()
                    .is_ok_and(|after| tracks(after, project, &found.0, &found.1));
                if tracked && later.iter().any(|(p, r)| p == project && r == parent) {
                    proposed -= 1;
                    continue;
                }
            }
            _ => (),
        }
        kept.push(change.clone());
    }
    (kept, refreshed, proposed)
}

/// Make each change on `every`; how many sources each check stamped. A
/// project or source that another run removed during the reads is left out.
fn change_all(every: &mut Records, changes: &[Change], stamp: &str) -> Option<Vec<usize>> {
    let mut checks = Vec::new();
    for change in changes {
        let (Change::Unread { project, .. }
        | Change::Check { project, .. }
        | Change::Propose { project, .. }) = change;
        if !every.iter().any(|(name, _)| name == project) {
            continue;
        }
        match change {
            Change::Unread {
                project,
                reference,
                reason,
            } => {
                stamp_sources(every, project, reference, |source| {
                    put(source, "stale_reason", Canon::Str(reason.clone()));
                })?;
            }
            Change::Check {
                project,
                reference,
                status,
                ..
            } => {
                let hits = stamp_sources(every, project, reference, |source| {
                    put(source, "checked_at", Canon::Str(stamp.to_owned()));
                    pop(source, "stale_reason");
                    if let Some(status) = status {
                        put(source, "status", Canon::Str(status.clone()));
                    }
                })?;
                if hits > 0 {
                    checks.push(hits);
                }
            }
            Change::Propose {
                project,
                found,
                parent,
            } => {
                propose(every, project, found, parent)?;
            }
        }
    }
    Some(checks)
}

/// Put the keys of `now` back in the order of `before`: the memory import
/// saves them sorted, and Python keeps the order of the file.
fn keep_order(now: &mut Canon, before: &Canon) {
    match (now, before) {
        (Canon::Map(now), Canon::Map(before)) => {
            now.sort_by_key(|(key, _)| {
                before
                    .iter()
                    .position(|(old, _)| old == key)
                    .unwrap_or(before.len())
            });
            for (key, value) in now {
                if let Some((_, old)) = before.iter().find(|(old, _)| old == key) {
                    keep_order(value, old);
                }
            }
        }
        (Canon::List(now), Canon::List(before)) => {
            for (value, old) in now.iter_mut().zip(before) {
                keep_order(value, old);
            }
        }
        _ => (),
    }
}

fn whole(every: Records) -> Canon {
    Canon::Map(
        every
            .into_iter()
            .map(|(name, project)| (Canon::Str(name), project))
            .collect(),
    )
}

impl Refresh {
    /// The saved records with the refreshed and proposed counts, or None when
    /// they could not be saved. The memory lock comes first, as in the memory
    /// synchronizer.
    pub(super) fn apply(&self, ctx: &Ctx) -> Option<(Records, usize, usize)> {
        use careerbrew_memory::memory_sync::{append_locked, with_lock};
        let vault = super::super::rust24::vault_context()?;
        let store = vault.store();
        let failed = || careerbrew_memory::error("OSError", "could not save the source states");
        let load = || load_projects(&store, &ctx.root).ok_or_else(failed);
        // Python reads a synced memory file before it stamps the source. The
        // synchronizer takes its own locks, so it runs before these.
        let before = load().ok()?;
        let order = whole(before.clone());
        let (mut refreshed, mut proposed) = (self.refreshed, self.proposed);
        let mut changes = self.changes.clone();
        if self.synced {
            let after = match careerbrew_memory::memory_sync::sync_in(&ctx.root) {
                Ok(read) => {
                    super::super::rust24::emit_memory_in(ctx, &read);
                    Ok(load().ok()?)
                }
                Err(error) => Err(format!("memory could not be read ({})", error.class)),
            };
            let after = after.as_ref().map_err(String::clone);
            (changes, refreshed, proposed) =
                after_sync(&changes, &before, after, refreshed, proposed);
        }
        let write = || {
            careerbrew_projects::projects::with_lock(&ctx.root, || {
                // Each append first imports what the notes file holds, which
                // writes the records.
                for (path, header, notes) in &self.memory {
                    append_locked(&ctx.root, path, header, notes, || Ok(()))?;
                }
                let current = load()?;
                let before = save_yaml(&current).ok_or_else(failed)?;
                let mut fresh = whole(current);
                keep_order(&mut fresh, &order);
                let Canon::Map(pairs) = fresh else {
                    return Err(failed());
                };
                let mut every = pairs
                    .into_iter()
                    .map(|(name, project)| match name {
                        Canon::Str(name) => Ok((name, project)),
                        _ => Err(failed()),
                    })
                    .collect::<Result<Records, _>>()?;
                absorb::normalize_for_add(&mut every, true).ok_or_else(failed)?;
                let checks = change_all(&mut every, &changes, &self.stamp).ok_or_else(failed)?;
                let after = save_yaml(&every).ok_or_else(failed)?;
                if after != before {
                    store
                        .write_text(&ctx.root.join("work").join("projects.yaml"), &after)
                        .map_err(|_| failed())?;
                }
                Ok((checks, every))
            })
        };
        // Python takes the memory lock only to write a note.
        let (checks, every) = if self.memory.is_empty() {
            write().ok()?
        } else {
            with_lock(&ctx.root, write).ok()?
        };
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
        for hits in &checks {
            event("check", *hits);
        }
        event("refresh", refreshed);
        Some((every, refreshed, proposed))
    }
}
