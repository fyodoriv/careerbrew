//! Crucial documents (#33). A doc source marked `crucial` is checked by each
//! watch pass: a local file by its content, a remote document by the change
//! time the connector or the agent gives. A new revision adds one project
//! update, and the live session of the project is told once. The text of a
//! document is only hashed: it is never saved, printed or logged.

use super::*;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::time::{Duration, Instant};

/// A larger file is named, not read.
const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// The time for all documents of one pass, and for one request.
const PASS_LIMIT: Duration = Duration::from_secs(10);
const REQUEST_LIMIT: Duration = Duration::from_secs(5);
const UPDATES_KEPT: usize = 20;

// ---------- marking a source ----------

/// `work project source <name> doc <ref> --crucial on|off [--changed-at <time>]`.
pub(super) fn mark(args: &Parsed, ctx: &Ctx, name: &str) -> Option<Outcome> {
    let refuse = |message: &str| project_error(ctx, message);
    if args.text("remove").is_some() || args.text("undo_remove").is_some() {
        return refuse("--crucial and --changed-at do not go with a removal");
    }
    let (Some(kind), Some(raw)) = (args.text("kind"), args.text("ref")) else {
        return refuse("give doc <ref> with --crucial or --changed-at");
    };
    if kind != "doc" {
        return refuse("only a doc source can be crucial");
    }
    if !typed_line(raw) || raw.trim() != raw || raw.is_empty() {
        return refuse("the ref must be one line with no space around it");
    }
    let crucial = match args.text("crucial") {
        None => None,
        Some("on") => Some(true),
        Some("off") => Some(false),
        Some(_) => return refuse("--crucial takes on or off"),
    };
    let changed_at = match args.text("changed_at") {
        None => None,
        Some(_) if crucial == Some(false) => {
            return refuse("--changed-at does not go with --crucial off")
        }
        Some(value) => match source_time(value) {
            Some(time) => Some(revision_stamp(time)),
            None => return refuse("--changed-at takes an ISO time, as 2026-10-06T09:00:00Z"),
        },
    };
    let norm = match super::super::rust28absorb::refs::source_ref("doc", raw) {
        Some(Ok(norm)) => norm,
        Some(Err(())) => return refuse("this link is not a document: add it as its own kind"),
        None => return refuse("careerbrew cannot read this ref"),
    };
    project_write(ctx, |store| {
        let mut every = load_projects(store, &ctx.root)?;
        if let Some(message) = unknown_text(&every, name)? {
            return Some(Change::Error(message));
        }
        let found = {
            let record = record_mut(&mut every, name)?;
            if get(record, "sources").is_none() {
                put(record, "sources", Canon::List(Vec::new()));
            }
            let Canon::List(sources) = get(record, "sources")? else {
                return None;
            };
            doc_index(sources, &norm, raw)
        };
        if found.is_none() {
            if crucial != Some(true) {
                return Some(Change::Error(format!(
                    "{raw} is not a doc source of {name}: add it with --crucial on"
                )));
            }
            super::super::rust28absorb::append_source(&mut every, name, "doc", &norm)?;
        }
        let record = record_mut(&mut every, name)?;
        let Canon::List(sources) = get_mut(record, "sources")? else {
            return None;
        };
        let index = doc_index(sources, &norm, raw)?;
        let Canon::Map(source) = &mut sources[index] else {
            return None;
        };
        if crucial == Some(false) {
            for key in ["crucial", "changed_at", "fresh", "seen", "untold"] {
                pop(source, key);
            }
        } else {
            if crucial == Some(true) {
                put(source, "crucial", Canon::Bool(true));
            }
            if get(source, "crucial") != Some(&Canon::Bool(true)) {
                return Some(Change::Error(
                    "--changed-at is for a crucial doc source: add --crucial on".into(),
                ));
            }
            if let Some(time) = &changed_at {
                put(source, "changed_at", Canon::Str(time.clone()));
                // The next pass takes it as a new look at the document.
                put(source, "fresh", Canon::Bool(true));
            }
            baseline(ctx, source, &norm);
        }
        let out = match crucial {
            Some(false) => format!("{name}: {raw} is no longer crucial\n"),
            Some(true) => {
                format!("{name}: {raw} is crucial, so each watch pass checks it for a change\n")
            }
            None => format!("{name}: change time noted for {raw}\n"),
        };
        Some(Change::Save {
            yaml: save_yaml(&every)?,
            out,
            event: Some(vec![("action", quoted("source")), ("status", quoted("ok"))]),
        })
    })
}

fn doc_index(sources: &[Canon], norm: &str, raw: &str) -> Option<usize> {
    let kind_ref = super::super::rust28absorb::kind_ref;
    [norm, raw].iter().find_map(|wanted| {
        sources
            .iter()
            .position(|source| kind_ref(source) == Some(("doc", wanted)))
    })
}

/// The revision a newly marked source starts from. A file that changed after
/// its last check gets none, so the next pass reports that change.
fn baseline(ctx: &Ctx, source: &mut Pairs, reference: &str) {
    if get(source, "seen").is_some() {
        return;
    }
    let checked = text_of(source, "checked_at");
    if let Some(path) = local(ctx, reference) {
        let changed = !checked.is_empty()
            && careerbrew_memory::research::file_change(
                &ctx.root,
                "doc",
                reference,
                Some(&checked),
            ) == Some(true);
        if let (false, Ok(hash)) = (changed, content_hash(&path)) {
            put(source, "seen", Canon::Str(hash));
        }
    } else if checked.is_empty() {
        let given = text_of(source, "changed_at");
        if !given.is_empty() {
            put(source, "seen", Canon::Str(given));
        }
    }
}

fn text_of(pairs: &Pairs, key: &str) -> String {
    match get(pairs, key) {
        Some(Canon::Str(value)) => value.clone(),
        _ => String::new(),
    }
}

/// A revision keeps its fraction: two changes can share one second.
fn revision_stamp(time: chrono::DateTime<chrono::Utc>) -> String {
    time.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, false)
}

// ---------- reading a revision ----------

/// The file a ref names, when it names a file and not a remote document.
fn local(ctx: &Ctx, reference: &str) -> Option<PathBuf> {
    if reference.contains("://") {
        return None;
    }
    let path = match reference.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var_os("HOME")?).join(rest),
        None => ctx.root.join(reference),
    };
    // A document id has no dot and no slash.
    let written_as_path = reference.contains(['/', '.']) || reference.starts_with('~');
    (written_as_path || path.exists()).then_some(path)
}

fn content_hash(path: &Path) -> Result<String, &'static str> {
    let why = |error: std::io::Error| match error.kind() {
        std::io::ErrorKind::NotFound => "the file is not there",
        std::io::ErrorKind::PermissionDenied => "permission to read the file is denied",
        _ => "the file cannot be read",
    };
    // Before the open: a pipe would wait for a writer.
    if !std::fs::metadata(path).map_err(why)?.is_file() {
        return Err("it is not a file");
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(why)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(why)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err("the file is larger than 8 MiB");
    }
    Ok(format!("{:x}", Sha256::digest(&bytes)))
}

/// What one pass may use to read a remote document.
struct Remote {
    vault: Context,
    reading: careerbrew_projects::views::Reading,
    show: bool,
}

impl Remote {
    fn new(ctx: &Ctx) -> Option<Self> {
        let policy = careerbrew_setup::plugins::effective_policy().ok()?;
        let show = ctx.terminal() || policy.get("agent_may_read_business")?.as_bool()?;
        Some(Self {
            vault: vault_context()?,
            reading: project_reading(ctx, &policy)?,
            show,
        })
    }

    /// The change time Google Drive gives: one request, the time field only.
    fn modified(
        &self,
        reference: &str,
        limit: Duration,
    ) -> Result<chrono::DateTime<chrono::Utc>, String> {
        let id = reference
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
        if !id {
            return Err("careerbrew has no reader for this link".into());
        }
        if !self.show {
            return Err(careerbrew_memory::research::READING_OFF.into());
        }
        let blocked = self.reading.host_reason("", "doc");
        if !blocked.is_empty() {
            return Err(blocked);
        }
        if self.reading.host_reader("", "doc", reference) == Some("agent") {
            return Err("the agent reads this document itself".into());
        }
        let target = source_target(&self.vault, "doc", reference)
            .ok_or("the gdocs connector cannot be used here")??;
        let url =
            format!("https://www.googleapis.com/drive/v3/files/{reference}?fields=modifiedTime");
        let answer = target
            .api
            .transport
            .within(limit)
            .get_json_as_urllib(
                &url,
                &[("Authorization", target.api.auth.clone())],
                target.api.allowed.as_deref(),
            )
            .map_err(|error| read_error("doc", &error))?;
        answer["modifiedTime"]
            .as_str()
            .and_then(source_time)
            .ok_or_else(|| "the answer has no change time".into())
    }
}

/// A source the pass looked at: its new revision, or why it has none.
struct Observed {
    project: String,
    reference: String,
    on_disk: bool,
    /// The given time, when the agent gave it since the last pass.
    given: Option<String>,
    revision: Result<String, String>,
}

fn observe(
    ctx: &Ctx,
    remote: &mut Option<Option<Remote>>,
    source: &Pairs,
    reference: &str,
    deadline: Instant,
) -> (bool, Result<String, String>) {
    let path = local(ctx, reference);
    let is_local = path.is_some();
    if get(source, "reference") == Some(&Canon::Bool(true)) {
        return (is_local, Err("marked as a reference".into()));
    }
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return (
            is_local,
            Err("not checked: the pass reached its time limit".into()),
        );
    }
    if let Some(path) = path {
        return (true, content_hash(&path).map_err(str::to_owned));
    }
    // A stored time says nothing about the document now.
    let given = fresh_time(source).and_then(|time| source_time(&time));
    let read = match remote.get_or_insert_with(|| Remote::new(ctx)) {
        Some(remote) => remote.modified(reference, left.min(REQUEST_LIMIT)),
        None => Err("the reading policy cannot be loaded".into()),
    };
    let revision = match (read, given) {
        (Ok(read), given) => Ok(revision_stamp(given.map_or(read, |given| given.max(read)))),
        (Err(_), Some(given)) => Ok(revision_stamp(given)),
        (Err(why), None) => Err(format!("{why}; give its change time with --changed-at")),
    };
    (false, revision)
}

fn fresh_time(source: &Pairs) -> Option<String> {
    (get(source, "fresh") == Some(&Canon::Bool(true))).then(|| text_of(source, "changed_at"))
}

/// An active project: not archived, and not quiet until a later day.
fn watched(record: &Canon, today: &str) -> bool {
    let value = careerbrew_setup::value::from_canon(record);
    let quiet = value["quiet_until"]
        .as_str()
        .is_some_and(|day| day >= today);
    careerbrew_projects::projects::status_fields(&value)["status"] != "inactive" && !quiet
}

fn crucial_sources(record: &Canon) -> Vec<(Pairs, String)> {
    let Some(Canon::List(sources)) = plain_map(record).and_then(|record| get(record, "sources"))
    else {
        return Vec::new();
    };
    sources
        .iter()
        .filter_map(|source| {
            let (kind, reference) = super::super::rust28absorb::kind_ref(source)?;
            let pairs = plain_map(source)?;
            (kind == "doc" && get(pairs, "crucial") == Some(&Canon::Bool(true)))
                .then(|| (pairs.clone(), reference.to_owned()))
        })
        .collect()
}

/// The newest live session of each project.
fn live_sessions(root: &Path, today: chrono::NaiveDate) -> Vec<(String, String)> {
    let Ok(state) = careerbrew_sessions::sessions::load(root) else {
        return Vec::new();
    };
    state["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .filter(|session| careerbrew_sessions::sessions::session_state(session, today) == "live")
        .filter_map(|session| {
            Some((
                session["project"].as_str()?.to_owned(),
                session["id"].as_str()?.to_owned(),
            ))
        })
        .collect()
}

// ---------- the pass ----------

/// One entry of the pass result.
pub(in crate::steps) struct Notice {
    pub project: String,
    pub reference: String,
    pub session: Option<String>,
    /// Empty for a change; else why the document could not be read.
    pub why: String,
}

/// The crucial documents of every watched project. `deliver` is off for a
/// run that nobody reads: it records changes and keeps them for later.
/// `None` when the records could not be read or saved.
pub(in crate::steps) fn check(ctx: &Ctx, deliver: bool) -> Option<Vec<Notice>> {
    let vault = vault_context()?;
    let store = vault.store();
    let every = load_projects(&store, &ctx.root)?;
    let now = careerbrew_teacher::now_local(&ctx.root);
    let today = now.date_naive();
    let deadline = Instant::now() + PASS_LIMIT;
    let mut remote = None;
    let mut observed = Vec::new();
    for (project, record) in &every {
        if !watched(record, &today.format("%Y-%m-%d").to_string()) {
            continue;
        }
        for (source, reference) in crucial_sources(record) {
            let (local, revision) = observe(ctx, &mut remote, &source, &reference, deadline);
            observed.push(Observed {
                project: project.clone(),
                reference,
                on_disk: local,
                given: fresh_time(&source),
                revision,
            });
        }
    }
    if observed.is_empty() {
        return Some(Vec::new());
    }
    let sessions = live_sessions(&ctx.root, today);
    let at = now
        .to_utc()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
    let (out, changes) = under_lock(ctx, || {
        let mut every = load_projects(&store, &ctx.root)?;
        let before = every.clone();
        let mut out = Vec::new();
        let mut changes = 0;
        for seen in &observed {
            let entry = |session, why| Notice {
                project: seen.project.clone(),
                reference: seen.reference.clone(),
                session,
                why,
            };
            let revision = match &seen.revision {
                Ok(revision) => revision,
                Err(why) => {
                    out.push(entry(None, why.clone()));
                    continue;
                }
            };
            let session = sessions
                .iter()
                .find(|(project, _)| *project == seen.project)
                .filter(|_| deliver)
                .map(|(_, id)| id.clone());
            let Some(record) = record_mut(&mut every, &seen.project) else {
                continue;
            };
            let Some(Canon::List(sources)) = get_mut(record, "sources") else {
                continue;
            };
            // Removed or unmarked since the read: nothing to say.
            let Some(index) = doc_index(sources, &seen.reference, &seen.reference) else {
                continue;
            };
            let Canon::Map(source) = &mut sources[index] else {
                continue;
            };
            if get(source, "crucial") != Some(&Canon::Bool(true)) {
                continue;
            }
            let changed = is_newer(source, revision, seen.on_disk, ctx, &seen.reference);
            // Used now, unless the agent gave another time since the read.
            if seen.given.is_some() && seen.given == fresh_time(source) {
                pop(source, "fresh");
            }
            if changed || get(source, "seen").is_none() {
                put(source, "seen", Canon::Str(revision.clone()));
            }
            if changed {
                put(source, "untold", Canon::Str(revision.clone()));
            }
            let waiting = get(source, "untold").is_some();
            if waiting && session.is_some() {
                pop(source, "untold");
                out.push(entry(session, String::new()));
            } else if changed {
                out.push(entry(None, String::new()));
            }
            if changed {
                add_update(record, &at, &seen.reference)?;
                changes += 1;
            }
        }
        if every != before {
            let file = ctx.root.join("work/projects.yaml");
            if !matches!(
                save_confirmed(&store, &file, &save_yaml(&every)?),
                Saved::Yes
            ) {
                return None;
            }
        }
        Some((out, changes))
    })??;
    if changes > 0 {
        emit_json(
            ctx,
            "work.project",
            &[
                ("action", quoted("crucial")),
                ("count", changes.to_string()),
                ("status", quoted("ok")),
            ],
        );
    }
    Some(out)
}

/// Whether `revision` is a new one. Content is new when it differs; a remote
/// time only when it is later. With nothing seen, the last check decides.
fn is_newer(source: &Pairs, revision: &str, local: bool, ctx: &Ctx, reference: &str) -> bool {
    let seen = text_of(source, "seen");
    let checked = text_of(source, "checked_at");
    if local {
        if !seen.is_empty() {
            return seen != revision;
        }
        return !checked.is_empty()
            && careerbrew_memory::research::file_change(
                &ctx.root,
                "doc",
                reference,
                Some(&checked),
            ) == Some(true);
    }
    let last = if seen.is_empty() { checked } else { seen };
    matches!(
        (source_time(revision), source_time(&last)),
        (Some(new), Some(old)) if new > old
    )
}

fn add_update(record: &mut Pairs, at: &str, reference: &str) -> Option<()> {
    let mut updates = match get(record, "updates") {
        None | Some(Canon::Null) => Vec::new(),
        Some(Canon::List(rows)) => rows[rows.len().saturating_sub(UPDATES_KEPT - 1)..].to_vec(),
        _ => return None,
    };
    let text: String = format!("crucial document changed: {reference}")
        .chars()
        .take(200)
        .collect();
    updates.push(Canon::Map(vec![
        (Canon::Str("at".into()), Canon::Str(at.into())),
        (Canon::Str("kind".into()), Canon::Str("project".into())),
        (Canon::Str("text".into()), Canon::Str(text)),
    ]));
    put(record, "updates", Canon::List(updates));
    Some(())
}
