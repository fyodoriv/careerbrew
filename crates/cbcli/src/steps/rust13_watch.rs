//! `inbox.regenerate` for a watcher turn in a home with planned tasks,
//! goals or results (#1665). It adds what `day inbox` leaves to Python in
//! such a home: the task-done proposals and impact questions of today's
//! results, the plan proposals of tasks an agent added, and the goal rule of
//! a saved goal list.
//!
//! `plan` reads and merges before any write; `write` merges again under the
//! lock, as `_merge` does.
use super::{
    competency_questions, complete_proposals, goal_item, inbox_items, merge_fresh, plain_or_absent,
    task_list, top_gap, unmapped_task, Field,
};
use crate::steps::Ctx;
use careerbrew_day::inbox::{self, cstr, ctext, Pairs};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// `inbox.SHIPPED`.
const SHIPPED: [&str; 4] = ["commit", "pr", "github", "jira"];

pub(in crate::steps) struct Inbox {
    lock: PathBuf,
    path: PathBuf,
    fresh: Vec<(String, Pairs)>,
    /// The tasks behind the plan proposals: (item id, task).
    proposed: Vec<(String, Canon)>,
}

/// The inbox after `_merge`, with what its done-elsewhere check changed.
struct Merged {
    items: Vec<Canon>,
    expired: usize,
    maybe: usize,
}

/// `done_elsewhere.signals`: from the kept evidence and the work feed.
fn signals(ctx: &Ctx, store: &Store<'_>) -> Option<careerbrew_day::done_elsewhere::Signals> {
    let root = ctx.root.as_path();
    let rows = |path: PathBuf| {
        let rows = store.read_jsonl(&path, false).ok()?;
        let rows = rows.iter().map(careerbrew_setup::value::from_canon);
        Some(rows.collect::<Vec<_>>())
    };
    careerbrew_day::done_elsewhere::Signals::load(
        &rows(root.join("work/evidence.jsonl"))?,
        &rows(careerbrew_feed::feed::events_path(root))?,
    )
}

/// The titles and impacts of the noted results: `inbox.candidates` asks no
/// impact question that one of them answers.
fn noted(ctx: &Ctx, store: &Store<'_>) -> Option<String> {
    let rows = store
        .read_jsonl(&ctx.root.join("work/evidence.jsonl"), false)
        .ok()?;
    let mut notes = Vec::new();
    for row in &rows {
        if cstr(row, "kind") != Some("note") {
            continue;
        }
        // `str(None)` is "None"; a number or a list is Python's to print.
        let impact = match super::super::rust14::get(row, "impact") {
            None => "",
            Some(Canon::Null) => "None",
            Some(Canon::Str(impact)) => impact,
            Some(_) => return None,
        };
        notes.push(format!("{} {impact}", cstr(row, "title")?));
    }
    Some(notes.join(" "))
}

/// The impacts tasks already hold (#214): a shipped row one of them names
/// gets no impact question.
#[derive(Default)]
struct Recorded {
    links: BTreeSet<String>,
    titles: Vec<String>,
}

/// None refuses a task whose recorded impact Python cannot read.
pub(super) fn readable_record(task: &Canon) -> Option<()> {
    Recorded::default().add(task)
}

impl Recorded {
    /// None refuses a record Python cannot read.
    fn add(&mut self, task: &Canon) -> Option<()> {
        let record = match super::super::rust14::get(task, "measured_impact") {
            None => return Some(()),
            Some(record) if !inbox::truthy(record) => return Some(()),
            Some(record @ Canon::Map(_)) => record,
            Some(_) => return None,
        };
        if !super::super::rust14::get(record, "result").is_some_and(inbox::truthy) {
            return Some(());
        }
        self.titles.push(cstr(task, "title")?.to_owned());
        match super::super::rust14::get(record, "evidence") {
            None => {}
            Some(Canon::List(links)) => {
                for link in links {
                    let Canon::Str(link) = link else {
                        return None;
                    };
                    self.links.insert(link.clone());
                }
            }
            Some(_) => return None,
        }
        Some(())
    }

    /// `from_record` of `inbox.candidates`, for one result row.
    fn answers(&self, row: &Value, title: &str) -> Option<bool> {
        let mut link = "";
        for field in ["url", "ref"] {
            match &row[field] {
                Value::Null => {}
                Value::String(text) if text.is_empty() => {}
                Value::String(text) => {
                    link = text;
                    break;
                }
                _ => return None,
            }
        }
        let head: String = title.chars().take(40).collect();
        Some(self.links.contains(link) || self.titles.join(" ").contains(&head))
    }
}

/// `inbox._full`.
fn full(text: &str) -> String {
    careerbrew_day::words(text)
        .join(" ")
        .chars()
        .take(500)
        .collect()
}

/// `inbox._words`.
fn words(text: &str) -> std::collections::BTreeSet<String> {
    text.to_lowercase()
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .filter(|w| w.len() >= 4)
        .filter(|w| {
            ![
                "with", "from", "that", "this", "into", "feat", "fix", "chore",
            ]
            .contains(w)
        })
        .map(str::to_owned)
        .collect()
}

pub(super) fn item_id(kind: &str, of: &str) -> Option<String> {
    let digest = careerbrew_vault::helpers::digest(&[ctext(kind), ctext(of)]).ok()?;
    Some(format!("{kind}-{}", digest.get(..8)?))
}

pub(super) fn item(
    id: String,
    kind: (&str, &str),
    text: String,
    why: Option<String>,
    data: Canon,
) -> Pairs {
    let mut pairs = vec![
        (ctext("id"), ctext(id)),
        (ctext("type"), ctext(kind.0)),
        (ctext("kind"), ctext(kind.1)),
        (ctext("text"), ctext(text)),
    ];
    if let Some(why) = why {
        pairs.push((ctext("why"), ctext(why)));
    }
    pairs.push((ctext("data"), data));
    pairs
}

/// Whether the saved goals ask for a new goal: Some(Some(false)) with no
/// goal saved, Some(Some(true)) when every saved date has passed, and
/// Some(None) while one is current.
pub(super) fn wants_goal(store: &Store<'_>, ctx: &Ctx, today: &str) -> Option<Option<bool>> {
    let data = store
        .read_yaml(&ctx.root.join("goals.yaml"), Canon::Null, false)
        .ok()?;
    let top = match &data {
        empty if !careerbrew_day::inbox::truthy(empty) => return Some(Some(false)),
        Canon::Map(pairs) => pairs,
        _ => return None,
    };
    // Python stops on any other `long_term`.
    match super::super::rust14::get(&data, "long_term") {
        None => {}
        Some(Canon::List(goals)) if goals.iter().all(|g| matches!(g, Canon::Map(_))) => {}
        _ => return None,
    }
    let queue = match super::super::rust14::get(&data, "queue") {
        Some(Canon::List(queue)) => queue.clone(),
        Some(Canon::Map(queue)) if queue.is_empty() => Vec::new(),
        None | Some(Canon::Null) => match top.iter().find(|(k, _)| *k == ctext("upcoming")) {
            // `goals.load`: every empty value means no goal.
            Some((_, goal)) if careerbrew_day::inbox::truthy(goal) => match goal {
                Canon::Map(_) => vec![goal.clone()],
                _ => return None,
            },
            _ => Vec::new(),
        },
        _ => return None,
    };
    if queue.is_empty() {
        return Some(Some(false));
    }
    // Python sorts every entry, so each one is checked before the first
    // current one answers. It cannot compare a YAML date with today's text.
    let readable = |goal: &Canon| {
        matches!(goal, Canon::Map(_))
            && matches!(
                super::super::rust14::get(goal, "date"),
                None | Some(Canon::Null | Canon::Str(_))
            )
    };
    if !queue.iter().all(readable) {
        return None;
    }
    for goal in &queue {
        match super::super::rust14::get(goal, "date") {
            Some(Canon::Str(date)) if !date.is_empty() && date.as_str() < today => {}
            _ => return Some(None),
        }
    }
    Some(Some(true))
}

/// The goal proposal's reason when every saved date has passed.
pub(super) fn passed_why(why: &str) -> Option<String> {
    let gap = why.strip_suffix("you have no upcoming goal")?;
    Some(format!("{gap}your last goal's date has passed"))
}

/// What `inbox.candidates` reads in `work/projects.yaml`.
struct Projects {
    /// `_source_item` for each proposed source of a project that is watched.
    proposals: Vec<(String, Pairs)>,
    /// Every saved source.
    refs: BTreeSet<String>,
}

/// Some(None) with no project. None refuses a shape Python reads in
/// another way.
fn project_inputs(store: &Store<'_>, root: &std::path::Path) -> Option<Option<Projects>> {
    let names = super::project_names(store, root, true)?;
    if names.is_empty() {
        return Some(None);
    }
    let every = careerbrew_projects::projects::load(root).ok()?;
    let mut out = Projects {
        proposals: Vec::new(),
        refs: BTreeSet::new(),
    };
    let mut proposed = BTreeSet::new();
    for name in &names {
        let project = every.get(name)?;
        for source in project.get("sources")?.as_array()? {
            out.refs.insert(source.get("ref")?.as_str()?.to_owned());
        }
        if careerbrew_day::truthy(project.get("archived_at")) {
            continue;
        }
        let Some(list) = project.get("proposed") else {
            continue;
        };
        for found in list.as_array()? {
            let (id, fields) = source_item(name, found)?;
            // Python keeps one item of an id.
            proposed.insert(id.clone()).then_some(())?;
            out.proposals.push((id, fields));
        }
    }
    Some(Some(out))
}

/// `inbox._source_item`.
fn source_item(name: &str, found: &Value) -> Option<(String, Pairs)> {
    let text = |key: &str| match found.get(key) {
        None | Some(Value::Null) => Some(""),
        Some(value) => value.as_str(),
    };
    let kind = found.get("kind")?.as_str()?;
    let reference = found.get("ref")?.as_str()?;
    let (title, parent, via) = (full(text("title")?), text("parent")?, text("via")?);
    let why = if !parent.is_empty() {
        format!("{reference} is a child of {parent}, which project {name} already follows; adding it makes its work count for {name}")
    } else if via == "memory" {
        format!("project {name}'s memory file names {reference}, but it is not one of the project's sources yet")
    } else {
        format!("a refresh of project {name} found {reference} linked to one of its sources")
    };
    let mut line = format!("Add {kind} {reference} to project {name}");
    if !title.is_empty() {
        line.push_str(": ");
        line.push_str(&title);
    }
    let pairs = [
        ("project", name),
        ("kind", kind),
        ("ref", reference),
        ("title", title.as_str()),
        ("parent", parent),
        ("via", via),
    ];
    let data = Canon::Map(
        pairs
            .map(|(key, value)| (ctext(key), ctext(value)))
            .to_vec(),
    );
    let id = item_id("source", &format!("{name}:{reference}"))?;
    let fields = item(id.clone(), ("proposal", "source"), line, Some(why), data);
    Some((id, fields))
}

/// The question for a ticket that no project has.
fn project_question(reference: &str) -> Option<(String, Pairs)> {
    let id = item_id("project", reference)?;
    let text = format!("Which project is {reference} part of? (answer with a project name)");
    let data = Canon::Map(vec![
        (ctext("kind"), ctext("tracker")),
        (ctext("ref"), ctext(reference)),
    ]);
    let fields = item(id.clone(), ("question", "project"), text, None, data);
    Some((id, fields))
}

/// `inbox.candidates` in this home, merged once to refuse before any write.
/// `keys`: every key `settings.yaml` may hold.
pub(in crate::steps) fn plan(ctx: &Ctx, store: &Store<'_>, keys: &[&str]) -> Option<Inbox> {
    let root = ctx.root.as_path();
    let at = super::super::rust18::py_now(ctx)?;
    let day = at.date_naive();
    let today = day.to_string();
    let path = root.join("day/inbox.json");
    let lock = root.join("day/inbox.lock");
    if !plain_or_absent(&lock) || !super::super::rust16::suggestion_rows(store, root)?.is_empty() {
        return None;
    }
    let rows = careerbrew_day::results::load(root, day).ok()?;
    let mut results = Vec::new();
    for row in &rows {
        let title = row["title"].as_str().unwrap_or("");
        match &row["id"] {
            Value::String(id) if !id.is_empty() && !title.trim().is_empty() => {
                results.push((id.as_str(), row["kind"].as_str().unwrap_or(""), title, row));
            }
            // Python skips a row with no id or title.
            Value::Null | Value::String(_) => {}
            _ => return None,
        }
    }
    let mut fresh: Vec<(String, Pairs)> = Vec::new();
    let mut planned = Vec::new();
    let mut proposed = Vec::new();
    let mut recorded = Recorded::default();
    let mut unmapped = Vec::new();
    for task in task_list(store, &root.join("work/tasks.yaml"), true)? {
        let task = Canon::Map(task);
        let status = match super::super::rust14::get(&task, "status") {
            None => "open",
            Some(_) => cstr(&task, "status")?,
        };
        recorded.add(&task)?;
        if status == "proposed" {
            let tid = cstr(&task, "id")?;
            // As `day inbox`: an agent's task with the id careerbrew gave it.
            if cstr(&task, "source")? != "agent"
                || !tid
                    .strip_prefix('t')
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            {
                return None;
            }
            let title = cstr(&task, "title")?;
            let why = cstr(&task, "why")?;
            let (id, fields) = inbox::agent_task_item(tid, title, why).ok()?;
            proposed.push((id.clone(), task.clone()));
            planned.push((id, fields));
        }
        if status != "open" {
            continue;
        }
        let tid = cstr(&task, "id")?;
        let title = cstr(&task, "title")?;
        let wanted = words(title);
        let shipped = results
            .iter()
            .filter(|(_, kind, ..)| SHIPPED.contains(kind) || *kind == "note")
            .find(|(_, _, row, _)| {
                row.contains(tid)
                    || (!wanted.is_empty()
                        && wanted.intersection(&words(row)).count() as f64 / wanted.len() as f64
                            >= 0.6)
            });
        if let Some((_, _, row, _)) = shipped {
            let id = item_id("task-done", tid)?;
            let text = format!(
                "Mark {tid} done: matching work shipped today ({})",
                full(row)
            );
            let why = format!(
                "today you shipped \"{}\", which matches task {tid} ({})",
                full(row),
                full(title)
            );
            let data = Canon::Map(vec![
                (ctext("task"), ctext(tid)),
                (ctext("title"), ctext(full(title))),
            ]);
            let kind = ("proposal", "task-done");
            fresh.push((id.clone(), item(id, kind, text, Some(why), data)));
        }
        if unmapped_task(&task)? {
            let source = match super::super::rust14::get(&task, "source") {
                None | Some(Canon::Null) => "user",
                Some(Canon::Str(s)) if s.is_empty() => "user",
                Some(Canon::Str(s)) => s,
                Some(_) => return None,
            };
            unmapped.push((tid.to_owned(), title.to_owned(), source.to_owned()));
        }
    }
    // `inbox.candidates` asks to plan these after the task-done rows.
    fresh.extend(planned);
    let projects = project_inputs(store, root)?;
    let refs = projects.as_ref().map(|p| &p.refs);
    fresh.extend(projects.iter().flat_map(|p| p.proposals.iter().cloned()));
    if let Some(passed) = wants_goal(store, ctx, &today)? {
        if let Some(gap) = top_gap(ctx, &at, keys, None)? {
            let mut when = day;
            for _ in 0..90 {
                when = when.succ_opt()?;
            }
            let (id, text, mut why, data) = goal_item(gap, when.to_string())?;
            if passed {
                why = passed_why(&why)?;
            }
            let kind = ("proposal", "goal");
            fresh.push((id.clone(), item(id, kind, text, Some(why), data)));
        }
    }
    let noted = noted(ctx, store)?;
    let ticket = regex::Regex::new(r"\b[A-Z][A-Z0-9]+-\d+\b").ok()?;
    let mut asked = BTreeSet::new();
    for (row, kind, title, source) in &results {
        if !SHIPPED.contains(kind) {
            continue;
        }
        // The project of each ticket the row names, after its impact.
        let unknown = ticket
            .find_iter(title)
            .map(|found| found.as_str())
            .filter(|key| refs.is_some_and(|refs| !refs.contains(*key)))
            .filter(|key| asked.insert(key.to_string()))
            .map(project_question)
            .collect::<Option<Vec<_>>>()?;
        if *kind == "commit"
            || noted.contains(&title.chars().take(40).collect::<String>())
            || recorded.answers(source, title)?
        {
            fresh.extend(unknown);
            continue;
        }
        let id = item_id("impact", row)?;
        let text = format!(
            "What was the impact of: {}? (a number if you have one)",
            full(title)
        );
        let data = Canon::Map(vec![
            (
                ctext("title"),
                ctext(title.chars().take(200).collect::<String>()),
            ),
            (ctext("source"), ctext(*kind)),
        ]);
        let item = item(id.clone(), ("question", "impact"), text, None, data);
        fresh.push((id, item));
        fresh.extend(unknown);
    }
    fresh.extend(competency_questions(ctx, &unmapped)?);
    fresh.extend(super::memory_questions(store, root, true)?);
    let inbox = Inbox {
        lock,
        path,
        fresh,
        proposed,
    };
    inbox.merged(ctx, store)?;
    Some(inbox)
}

impl Inbox {
    /// `inbox._merge`, with its done-elsewhere check.
    fn merged(&self, ctx: &Ctx, store: &Store<'_>) -> Option<Merged> {
        let at = super::super::rust18::py_now(ctx)?;
        let (_, stored) = inbox_items(store, &self.path)?;
        let created = careerbrew_career::when::iso_seconds(&at);
        let mut items = merge_fresh(stored, &self.fresh, &created, at.to_utc())?;
        // Only a plan proposal is an ask here, so no other item is checked.
        let (expired, maybe) = if self.proposed.is_empty() {
            (0, 0)
        } else {
            let signals = signals(ctx, store)?;
            complete_proposals(&signals, &mut items, &self.proposed, &created)?
        };
        Some(Merged {
            items,
            expired,
            maybe,
        })
    }

    /// The open (proposals, questions) after the write.
    pub(in crate::steps) fn write(&self, ctx: &Ctx, store: &Store<'_>) -> Option<(usize, usize)> {
        let Merged {
            items,
            expired,
            maybe,
        } = careerbrew_vault::lock::with_exact_lock(&self.lock, || {
            let merged = self.merged(ctx, store)?;
            let body = inbox::inbox_json(&merged.items).ok()?;
            store.write_text(&self.path, &body).ok()?;
            Some(merged)
        })
        .ok()
        .flatten()?;
        let open = |kind: &str| {
            items
                .iter()
                .filter(|i| cstr(i, "status") == Some("open") && cstr(i, "type") == Some(kind))
                .count()
        };
        let (proposals, questions) = (open("proposal"), open("question"));
        super::emit(
            ctx,
            "day.inbox",
            &[
                ("items", Field::Int(proposals + questions)),
                ("status", Field::Id("ok")),
            ],
        );
        if expired + maybe > 0 {
            super::emit(
                ctx,
                "day.inbox.expire",
                &[
                    ("expired", Field::Int(expired)),
                    ("maybe", Field::Int(maybe)),
                    ("status", Field::Id("ok")),
                    ("story", Field::Id("us-74")),
                ],
            );
        }
        Some((proposals, questions))
    }
}
