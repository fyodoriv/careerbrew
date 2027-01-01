//! `inbox.regenerate` for a watcher turn in a home with planned tasks,
//! goals or results (#1665). It adds what `day inbox` leaves to Python in
//! such a home: the task-done proposals and impact questions of today's
//! results, proposals from tasks and installed plugins, and the goal rule of
//! a saved goal list.
//!
//! `plan` reads and merges before any write; `write` merges again under the
//! lock, as `_merge` does.
use super::{
    competency_questions, complete_proposals, goal_item, inbox_items, merge_fresh, plain_or_absent,
    saved_ticket, task_list, top_gap, unmapped_task, Field, TicketSearch,
};
use crate::handover::{watch_blame, WATCH_SUGGESTIONS, WATCH_TASKS};
use crate::steps::Ctx;
use careerbrew_day::inbox::{self, cstr, ctext, Pairs};
use careerbrew_vault::canon::Canon;
use careerbrew_vault::store::Store;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// `inbox.SHIPPED`.
const SHIPPED: [&str; 4] = ["commit", "pr", "github", "jira"];

pub(in crate::steps) struct Inbox {
    lock: PathBuf,
    path: PathBuf,
    fresh: Vec<(String, Pairs)>,
    plugins: std::ops::Range<usize>,
    /// The tasks behind the plan proposals: (item id, task).
    proposed: Vec<(String, Canon)>,
    /// The class Python's inbox step fails with; nothing is merged then.
    pub(in crate::steps) failed: Option<&'static str>,
    tickets: Option<Tickets>,
}

/// The assigned-tickets search of the first Jira source, checked before any
/// write and sent once by `write`.
struct Tickets {
    search: TicketSearch,
    /// The open task titles: a ticket one of them names is tracked.
    tracked: String,
    /// Where its candidates go among the others.
    at: usize,
}

/// `inbox._assigned_tickets`'s source: the first Jira one of
/// `evidence.sources_list()`. None for a source file read another way.
fn jira_source(store: &Store<'_>, root: &Path) -> Option<Option<Canon>> {
    let plugins = careerbrew_setup::redaction::installed()?;
    let sources = crate::steps::rust28b2_collect::evidence_sources(root, store, &plugins)?;
    let jira = sources
        .into_iter()
        .map(|(_, source)| source)
        .find(|source| cstr(source, "kind") == Some("jira"))
        .filter(|source| {
            // TicketSearch checks the credentials and uses its own query.
            // Only the evidence reader needs the configured days and JQL.
            cstr(source, "base_url")
                .is_some_and(crate::steps::rust29b_connectors::connector_address)
        });
    Some(jira)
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
    careerbrew_day::done_elsewhere::Signals::load(
        &rows_of(store, &root.join("work/evidence.jsonl"))?,
        &rows_of(store, &careerbrew_feed::feed::events_path(root))?,
        careerbrew_projects::zone::local_zone(root),
    )
}

fn rows_of(store: &Store<'_>, path: &Path) -> Option<Vec<Value>> {
    let rows = store.read_jsonl(path, false).ok()?;
    let rows = rows.iter().map(careerbrew_setup::value::from_canon);
    Some(rows.collect())
}

/// The saved notices are no JSON for Python either. Its notify step fails,
/// and its inbox step when the turn rebuilds; the other steps run. A file
/// with Python's JSON grammar that Rust cannot hold is not broken.
pub(in crate::steps) fn broken_notices(store: &Store<'_>, root: &Path) -> bool {
    let path = root.join("day/notifications.json");
    let Ok(Some(text)) = store.read_text(&path, None, false) else {
        return false;
    };
    !careerbrew_vault::json_yaml::is_python_json(&text)
}

/// The feed-rule proposals: from the marks, the dismissed ask notices and
/// the rules the owner has.
fn feed_rules(store: &Store<'_>, root: &Path) -> Option<Vec<(String, Pairs)>> {
    let saved = store
        .read_jsonl(&careerbrew_feed::feed::events_path(root), false)
        .ok()?;
    let notices = careerbrew_live::notify::load(root).ok()?;
    let notices = notices["items"].as_array().cloned().unwrap_or_default();
    let mut rules = careerbrew_feed::feed::rules(root).ok()?;
    rules.retain(|rule| rule["builtin"] == Value::Bool(false));
    careerbrew_feed::feed::rule_proposals(&super::rule_places(&saved), &notices, &rules)
        .iter()
        .map(|found| inbox::feed_rule_item(found).ok())
        .collect()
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
        let impact = match super::super::rust14::get(row, "impact") {
            None => String::new(),
            Some(value) => careerbrew_day::py_str_ordered(value)?,
        };
        // `e.get("title", "")`: an absent title is empty text.
        let title = match super::super::rust14::get(row, "title") {
            None => "",
            Some(Canon::Str(title)) => title,
            Some(_) => return None,
        };
        notes.push(format!("{title} {impact}"));
    }
    Some(notes.join(" "))
}

/// The impacts tasks already hold (#214): a shipped row one of them names
/// gets no impact question.
#[derive(Default)]
pub(super) struct Recorded {
    links: BTreeSet<String>,
    titles: Vec<String>,
}

impl Recorded {
    /// None refuses a record Python cannot read.
    pub(super) fn add(&mut self, task: &Canon) -> Option<()> {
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
            Some(Canon::Str(text)) => self.links.extend(text.chars().map(|c| c.to_string())),
            Some(Canon::Map(entries)) => {
                self.links
                    .extend(entries.iter().filter_map(|(k, _)| match k {
                        Canon::Str(text) => Some(text.clone()),
                        _ => None,
                    }))
            }
            Some(Canon::List(links)) => {
                for link in links {
                    // Only strings can equal a result URL. Python's set
                    // cannot contain an unhashable list or mapping.
                    match link {
                        Canon::Str(text) => {
                            self.links.insert(text.clone());
                        }
                        Canon::List(_) | Canon::Map(_) => return None,
                        _ => {}
                    }
                }
            }
            Some(_) => return None,
        }
        Some(())
    }

    /// `from_record` of `inbox.candidates`, for one result row.
    pub(super) fn answers(&self, row: &Value, title: &str) -> Option<bool> {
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

/// `inbox._full`, with the private terms hidden where the cut splits one.
fn full(text: &str, terms: &[String]) -> String {
    careerbrew_policy::outputs::cut(&careerbrew_day::words(text).join(" "), 500, terms)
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
        return watch_blame(crate::handover::WATCH_GOAL_DATE);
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
pub(in crate::steps) fn plan(ctx: &Ctx, store: &Store<'_>) -> Option<Inbox> {
    let root = ctx.root.as_path();
    let at = super::super::rust18::py_now(ctx)?;
    let day = at.date_naive();
    let today = day.to_string();
    let path = root.join("day/inbox.json");
    let lock = root.join("day/inbox.lock");
    if !plain_or_absent(&lock) {
        return None;
    }
    // `feed_rule_proposals` reads the notices, so `candidates` stops there.
    let suggestions = root.join(WATCH_SUGGESTIONS);
    if suggestions.is_symlink() && !crate::handover::checking_watch_inputs() {
        return crate::steps::rust15::linked_input();
    }
    let failed = if broken_notices(store, root)
        || (!crate::handover::checking_watch_inputs()
            && suggestions.is_file()
            && !suggestions.is_symlink()
            && store.read_jsonl(&suggestions, false).is_err())
    {
        Some("JSONDecodeError")
    } else if careerbrew_web::watch_input::invalid_rules(store, root)
        || careerbrew_web::watch_input::invalid_sources(store, root).is_some()
    {
        Some("ValueError")
    } else {
        None
    };
    if failed.is_some() {
        return Some(Inbox {
            lock,
            path,
            fresh: Vec::new(),
            plugins: 0..0,
            proposed: Vec::new(),
            failed,
            tickets: None,
        });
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
    // Every saved term, for the cuts of the item texts. A list that cannot
    // be read stops here.
    let (terms, _) = ctx.scan_terms()?;
    let mut fresh: Vec<(String, Pairs)> = Vec::new();
    let mut planned = Vec::new();
    let mut proposed = Vec::new();
    let mut tracked = Vec::new();
    let mut recorded = Recorded::default();
    let mut unmapped = Vec::new();
    for task in
        task_list(store, &root.join(WATCH_TASKS), true).or_else(|| watch_blame(WATCH_TASKS))?
    {
        let task = Canon::Map(task);
        let status = match super::super::rust14::get(&task, "status") {
            None => "open",
            Some(_) => cstr(&task, "status")?,
        };
        recorded
            .add(&task)
            .or_else(|| watch_blame(crate::handover::WATCH_IMPACT))?;
        if status == "proposed" {
            let (id, fields) = super::proposed_task(&task, &terms)?;
            proposed.push((id.clone(), task.clone()));
            planned.push((id, fields));
        }
        if status != "open" {
            continue;
        }
        let tid = cstr(&task, "id")?;
        let title = cstr(&task, "title")?;
        tracked.push(title.to_owned());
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
                full(row, &terms)
            );
            let why = format!(
                "today you shipped \"{}\", which matches task {tid} ({})",
                full(row, &terms),
                full(title, &terms)
            );
            let data = Canon::Map(vec![
                (ctext("task"), ctext(tid)),
                (ctext("title"), ctext(full(title, &terms))),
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
    // `inbox.candidates`: the feed's tasks, the plan proposals, then the
    // feed rules, all after the task-done rows.
    let events = rows_of(store, &careerbrew_feed::feed::events_path(root))?;
    for ask in careerbrew_feed::feed::open_asks_in(root, &events, false).ok()? {
        if ask.get("agent_analysis").is_some() {
            fresh.push(inbox::feed_task_item(&ask).ok()?);
        }
    }
    fresh.extend(planned);
    fresh.extend(feed_rules(store, root)?);
    let plugins_at = fresh.len();
    fresh.extend(super::plugin_items(store, root).or_else(|| watch_blame(WATCH_SUGGESTIONS))?);
    let tickets_at = fresh.len();
    let (proposals, saved_refs, has_projects) = super::project_sources(store, root, &terms)?;
    let refs = has_projects.then_some(&saved_refs);
    fresh.extend(proposals);
    if let Some(passed) = wants_goal(store, ctx, &today)? {
        if let Some(gap) = top_gap(ctx, &at, None)? {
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
            full(title, &terms)
        );
        let data = Canon::Map(vec![
            (
                ctext("title"),
                ctext(careerbrew_policy::outputs::cut(title, 200, &terms)),
            ),
            (ctext("source"), ctext(*kind)),
        ]);
        let item = item(id.clone(), ("question", "impact"), text, None, data);
        fresh.push((id, item));
        fresh.extend(unknown);
    }
    fresh.extend(competency_questions(ctx, &unmapped)?);
    fresh.extend(super::memory_questions(store, root)?);
    // A saved open ticket stays in this dry merge, as if Jira still gave it,
    // so an odd one hands over now. The token is read last.
    let jira = jira_source(store, root)?;
    let mut inbox = Inbox {
        lock,
        path,
        fresh,
        plugins: plugins_at..tickets_at,
        proposed,
        failed: None,
        tickets: None,
    };
    inbox.merged(ctx, store, inbox.fresh.clone(), jira.is_some())?;
    if let Some(config) = &jira {
        // `Some(None)`: Python gets no ticket from this source.
        inbox.tickets = TicketSearch::check(config)?.map(|search| Tickets {
            search,
            tracked: tracked.join(" "),
            at: tickets_at,
        });
    }
    Some(inbox)
}

impl Inbox {
    /// `inbox._merge`, with its done-elsewhere check.
    fn merged(
        &self,
        ctx: &Ctx,
        store: &Store<'_>,
        mut fresh: Vec<(String, Pairs)>,
        keep_tickets: bool,
    ) -> Option<Merged> {
        let at = super::super::rust18::py_now(ctx)?;
        let (_, stored) = inbox_items(store, &self.path)?;
        if keep_tickets {
            fresh.extend(stored.iter().filter_map(saved_ticket));
        }
        let created = careerbrew_career::when::iso_seconds(&at);
        let resets = inbox::signal_resets(store, ctx.root.as_path()).ok()?;
        let resets = resets.as_ref();
        let settings = careerbrew_vault::settings::read_settings(store).ok()?;
        let setting = |name: &str| super::super::rust14::get(&settings, name);
        // As `day inbox` reads it: a negative saved value fills no slots.
        let budget = match setting("questions_per_day") {
            Some(Canon::Int(n)) => {
                usize::try_from(n.to_string().parse::<i64>().ok()?.max(0)).ok()?
            }
            _ => super::DEFAULT_QUESTIONS_PER_DAY,
        };
        let mut items = merge_fresh(stored, &fresh, resets, &created, at.to_utc(), budget)?;
        // Check the same asks as day inbox.
        let off = setting("inbox_expire_done") == Some(&Canon::Bool(false));
        let asks = !self.proposed.is_empty()
            || items
                .iter()
                .any(|item| matches!(cstr(item, "kind"), Some("new-task" | "plugin")));
        let (expired, maybe) = if off || !asks {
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
    /// Err: the Python name of the error that stopped the write.
    pub(in crate::steps) fn write(
        &self,
        ctx: &Ctx,
        store: &Store<'_>,
    ) -> Result<(usize, usize), &'static str> {
        // Outside the lock, as `regenerate` asks its connectors.
        let mut fresh = self.fresh.clone();
        let mut keep_tickets = false;
        let mut status = "ok";
        if let Some(tickets) = &self.tickets {
            match tickets.search.send(ctx, &tickets.tracked) {
                Ok(assigned) => {
                    fresh.splice(tickets.at..tickets.at, assigned);
                }
                Err("Unavailable") => keep_tickets = true,
                Err("InvalidTicketList") => {
                    eprintln!("error: {}", super::TICKET_LOOKUP_FAILED);
                    super::emit(
                        ctx,
                        "day.source.error",
                        &[
                            ("source_kind", Field::Id("inbox")),
                            ("error", Field::Id("invalidticketlist")),
                        ],
                    );
                    status = "partial";
                    keep_tickets = true;
                }
                Err(class) => return Err(class),
            }
        }
        let Merged {
            items,
            expired,
            maybe,
        } = careerbrew_vault::lock::with_exact_lock(&self.lock, || {
            // A purge can finish while the ticket request is in flight.
            // Tickets were inserted immediately after this range.
            let plugins = super::plugin_items(store, &ctx.root).ok_or("ValueError")?;
            fresh.splice(self.plugins.clone(), plugins);
            let merged = self
                .merged(ctx, store, fresh, keep_tickets)
                .ok_or("ValueError")?;
            let body = inbox::inbox_json(&merged.items).map_err(|_| "ValueError")?;
            store
                .write_text(&self.path, &body)
                .map_err(|error| crate::steps::unowned::store_error_name(&error))?;
            Ok::<_, &'static str>(merged)
        })
        .map_err(|error| crate::steps::unowned::os_error_name(&error))??;
        let (proposals, questions) = open_counts(&items);
        super::emit(
            ctx,
            "day.inbox",
            &[
                ("items", Field::Int(proposals + questions)),
                ("status", Field::Id(status)),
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
        Ok((proposals, questions))
    }
}

/// The open (proposals, questions).
fn open_counts(items: &[Canon]) -> (usize, usize) {
    let open = |kind: &str| {
        items
            .iter()
            .filter(|i| cstr(i, "status") == Some("open") && cstr(i, "type") == Some(kind))
            .count()
    };
    (open("proposal"), open("question"))
}
