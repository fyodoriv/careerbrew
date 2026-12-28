//! The PM update from `day/log.py` (#1073): `_pm_build`, `pm_lines`,
//! `_learned_pm_lines`, `_why_shown` and `pm_report`.
//! `ranked` is `project_priority.entries()` and `d` is the day dict of
//! `build`. An error of class `PYTHON_RAISES` means Python raises on this
//! input. Any other error means Rust cannot answer: ask Python.
//! No state: each call reads its arguments and the data root. `report`
//! writes what Python writes: the day's shown draft, after every check, so
//! an error leaves no file.
use crate::impact;
use crate::log_detail::{self, Group};
use crate::pm_text::{self, Ticket};
use crate::promises::view::{self, Workdays};
use crate::{
    casefold_full, field, iso_day, log_parts, pm_checks, pm_hints, pm_learn, py_str, splitlines,
    store_read_text, strip, text, truthy, value_error, Result,
};
use careerbrew_career::py::Re;
use careerbrew_projects::projects;
use chrono::NaiveDate;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// `PM_GROUPS`, in Python's order.
const PM_GROUPS: [(&str, &str); 3] = [
    ("Shipped", "change"),
    ("Other work", "item"),
    ("Meetings", "meeting"),
];
pub(crate) const PROMISE: &str = "Yesterday's promise:";

/// One group of `groups`: the line's parts and its tasks.
#[derive(Default)]
struct Line {
    parts: Group,
    tasks: Vec<Option<Value>>,
}

impl Line {
    fn size(&self) -> i64 {
        let parts = &self.parts;
        let lens = [
            parts.done.len(),
            parts.next.len(),
            parts.late.len(),
            parts.impact.len(),
            self.tasks.len(),
        ];
        lens.iter().sum::<usize>() as i64
    }
}

/// The groups in the order Python adds them.
#[derive(Default)]
struct Groups(Vec<(String, Line)>);

impl Groups {
    fn at(&mut self, label: String) -> &mut Line {
        let found = self.0.iter().position(|(name, _)| *name == label);
        let index = found.unwrap_or_else(|| {
            self.0.push((label, Line::default()));
            self.0.len() - 1
        });
        &mut self.0[index].1
    }
}

/// The class of an error that means Python raises on the input.
pub const PYTHON_RAISES: &str = "PythonRaises";

fn hand_over(what: &str) -> crate::DayError {
    value_error(format!("hand to Python: {what}"))
}

fn raises(what: &str) -> crate::DayError {
    crate::DayError::new(PYTHON_RAISES, format!("Python raises on {what}"))
}

pub(crate) fn impact_raises() -> crate::DayError {
    raises(impact::CRASH)
}

/// True when Python would raise on a task's impact record.
pub fn is_impact_crash(error: &crate::DayError) -> bool {
    error.message.contains(impact::CRASH)
}

/// Python cannot iterate null, a number or a bool: a TypeError.
fn not_iterable(value: &Value) -> bool {
    value.is_null() || value.is_number() || value.is_boolean()
}

/// The inputs `_pm_build` raises on. Without this check each of them reads
/// as "nothing there" and gives an empty report.
fn check_input(d: &Value) -> Result<()> {
    let present = |value: &Value, key: &str| field(value, key).filter(|v| truthy(Some(v))).cloned();
    let done = field(d, "done")
        .and_then(Value::as_object)
        .ok_or_else(|| raises("done"))?;
    // `_pm_build` reads only the `PM_GROUPS` of `done`.
    if PM_GROUPS
        .iter()
        .any(|(name, _)| done.get(*name).is_some_and(not_iterable))
    {
        return Err(raises("a done group"));
    }
    let details = present(d, "details").unwrap_or_else(|| json!({}));
    if !details.is_object() {
        return Err(raises("details"));
    }
    // It iterates every group of `details.done`.
    match present(&details, "done") {
        Some(Value::Object(groups)) if groups.values().any(not_iterable) => {
            return Err(raises("a details.done group"));
        }
        Some(Value::Object(_)) | None => {}
        Some(_) => return Err(raises("details.done")),
    }
    // Read only when the detail rows are empty.
    for key in ["blockers", "planned"] {
        let fallback = field(d, key);
        if present(&details, key).is_none() && fallback.is_some_and(not_iterable) {
            return Err(raises(key));
        }
    }
    Ok(())
}

/// `row[key]` where Python needs a string.
fn need_str<'a>(row: &'a Value, key: &str) -> Result<&'a str> {
    field(row, key)
        .and_then(Value::as_str)
        .ok_or_else(|| hand_over(key))
}

/// `str(value)`.
fn shown(value: Option<&Value>) -> Result<String> {
    py_str(value.unwrap_or(&Value::Null)).ok_or_else(|| hand_over("a value only Python can print"))
}

/// `value or []` as rows of objects.
fn rows(value: Option<&Value>) -> Result<Vec<Value>> {
    match value.filter(|value| truthy(Some(value))) {
        None => Ok(Vec::new()),
        Some(Value::Array(rows)) if rows.iter().all(Value::is_object) => Ok(rows.clone()),
        Some(_) => Err(hand_over("rows that are not objects")),
    }
}

/// `value or []` as strings.
fn strings(value: Option<&Value>) -> Result<Vec<String>> {
    match value.filter(|value| truthy(Some(value))) {
        None => Ok(Vec::new()),
        Some(value) => {
            serde_json::from_value(value.clone()).map_err(|_| hand_over("rows that are not text"))
        }
    }
}

/// `d.get(key)`, null when absent.
fn map<'a>(d: &'a Value, key: &str) -> &'a Value {
    field(d, key).unwrap_or(&Value::Null)
}

/// `d["day"]` as a date, when it is truthy.
fn day_of(d: &Value) -> Result<Option<NaiveDate>> {
    match field(d, "day").filter(|day| truthy(Some(day))) {
        None => Ok(None),
        Some(day) => iso_day(day.as_str().ok_or_else(|| hand_over("day"))?).map(Some),
    }
}

/// `promises.completed_source_links()`.
fn completed_links(root: &Path, changed: Option<&Value>) -> Result<BTreeSet<String>> {
    let saved;
    let every = if let Some(every) = changed {
        every
    } else {
        saved = projects::load(root)?;
        &saved
    };
    let mut out = BTreeSet::new();
    for project in every.as_object().into_iter().flat_map(Map::values) {
        if !project.is_object() {
            return Err(hand_over("a project that is not an object"));
        }
        let closed = field(map(project, "promise"), "closed");
        if field(project, "kind") != Some(&json!("promise"))
            || !truthy(field(project, "archived_at"))
            || closed != Some(&json!("done"))
            || truthy(map(project, "promise").get("ask"))
        {
            continue;
        }
        for source in rows(field(project, "sources"))? {
            let kind = field(&source, "kind").and_then(Value::as_str);
            if matches!(kind, Some("url" | "chat")) {
                if let Some(Value::String(link)) = field(&source, "ref") {
                    if !link.is_empty() {
                        out.insert(link.clone());
                    }
                }
            }
        }
    }
    Ok(out)
}

/// The done rows of one group, each with its title.
fn done_rows(
    d: &Value,
    name: &str,
    kept: &BTreeSet<String>,
    groups: &mut Groups,
    ticket: &Ticket,
) -> Result<()> {
    let titles = strings(field(map(d, "done"), name))?;
    let details = rows(field(map(map(d, "details"), "done"), name))?;
    let default = PM_GROUPS
        .iter()
        .find(|(group, _)| *group == name)
        .map_or("item", |(_, noun)| noun);
    let empty = json!({});
    let reviews = Re::new(r"^Reviewed (\d+) pull requests?$", false);
    let standup = Re::new(r"\b(?:stand-?ups?|daily (?:sync|scrum|huddle))\b", true);
    let hosted = Re::new(r"^(?:Hosted|Organized):\s*", true);
    for (index, title) in titles.iter().enumerate() {
        let x = if details.is_empty() {
            &empty
        } else {
            match details.get(index) {
                Some(x) => x,
                None => break,
            }
        };
        if pm_checks::no_action(title, false) {
            continue;
        }
        let mut kind = text(field(x, "kind"));
        if kind.is_empty() {
            kind = default.to_owned();
        }
        let count = (kind == "github")
            .then(|| reviews.captures(title))
            .flatten()
            .and_then(|mut found| found.pop().flatten());
        let mut noun = match kind.as_str() {
            _ if count.is_some() => "review",
            "pr" => "PR",
            "commit" => "commit",
            "jira" => "ticket",
            "gdocs" => "doc",
            "meeting" => "meeting",
            "zoom" | "outlook" => "hosted meeting",
            "slack" => "shout-out in Slack",
            "pagerduty" => "incident",
            "github" => "PR",
            _ => default,
        };
        if matches!(noun, "meeting" | "hosted meeting")
            && (truthy(field(x, "led")) || kind == "zoom")
            && !truthy(field(x, "recurring"))
            && !standup.search(title)
        {
            noun = "led meeting";
        }
        let count = match count {
            Some(count) => count
                .parse::<i64>()
                .map_err(|_| hand_over("a review count"))?,
            None => 0,
        };
        let mut noted = x.clone();
        noted["title"] = json!(title);
        let linked = field(x, "url")
            .and_then(Value::as_str)
            .is_some_and(|url| kept.contains(url));
        let item = json!({
            "title": hosted.sub(title, ""),
            "noun": noun,
            "meeting_summary": field(x, "meeting_summary"),
            "promise_done": noun == "PR" && linked,
            "repo": field(x, "repo").cloned().unwrap_or_else(|| json!("")),
            "reviews": count,
            "state_note": pm_text::state_note(&noted),
        });
        let label = pm_text::label(x, title, ticket);
        groups.at(label).parts.done.push(item);
    }
    Ok(())
}

/// `_pm_build(d)`: the raw draft's lines and each line's owner-only note.
pub fn build(
    root: &Path,
    d: &Value,
    ranked: &[Value],
    is_workday: Workdays,
) -> Result<(Vec<String>, BTreeMap<String, String>)> {
    build_in(root, d, ranked, is_workday, StagedInputs::default())
}

#[derive(Default, Clone, Copy)]
pub struct StagedInputs<'a> {
    pub tasks: Option<&'a [Value]>,
    pub projects: Option<&'a Value>,
}

fn build_in(
    root: &Path,
    d: &Value,
    ranked: &[Value],
    is_workday: Workdays,
    staged: StagedInputs<'_>,
) -> Result<(Vec<String>, BTreeMap<String, String>)> {
    // Every caller that shows the draft loads the same list and stops without it.
    let terms = careerbrew_setup::redaction::terms_for_print(root).map_err(crate::value_error)?;
    check_input(d)?;
    let details = map(d, "details");
    let planned = rows(field(details, "planned"))?;
    let blockers = rows(field(details, "blockers"))?;
    let mut links = Vec::new();
    for group in map(details, "done")
        .as_object()
        .into_iter()
        .flat_map(Map::values)
    {
        links.extend(rows(Some(group))?);
    }
    links.extend(planned.iter().chain(&blockers).cloned());
    let links = links
        .iter()
        .map(|row| text(field(row, "url")))
        .collect::<Vec<_>>();
    let ticket = Ticket::new(
        ranked,
        &links.iter().map(String::as_str).collect::<Vec<_>>(),
    );
    let mut groups = Groups::default();

    let mut tasks = BTreeMap::new();
    let saved_tasks;
    let task_rows = if let Some(tasks) = staged.tasks {
        tasks
    } else {
        saved_tasks = impact::tasks(root)?;
        &saved_tasks
    };
    for task in task_rows {
        match field(task, "id") {
            Some(Value::String(id)) => tasks.insert(id.clone(), task.clone()),
            Some(Value::Number(_) | Value::Bool(_) | Value::Null) => None,
            _ => return Err(hand_over("a task with no usable id")),
        };
    }
    let task_of = |row: &Value| tasks.get(&text(field(row, "task"))).cloned();
    let kept = completed_links(root, staged.projects)?;

    for (name, _) in PM_GROUPS {
        done_rows(d, name, &kept, &mut groups, &ticket)?;
    }
    for signal in rows(field(details, "signals"))? {
        let project = json!({"project": field(&signal, "project")});
        let label = pm_text::label(&project, "", &ticket);
        let get = |key| {
            field(&signal, key)
                .cloned()
                .ok_or_else(|| hand_over("signal"))
        };
        groups.at(label).parts.done.push(json!({
            "title": get("channel")?, "noun": get("signal")?, "url": get("url")?,
            "repo": "", "reviews": 0,
        }));
    }

    let mut late = blockers;
    if late.is_empty() {
        let overdue = Re::new(r"^\S+ (.+) is overdue \(due (.+)\)$", false);
        for x in strings(field(d, "blockers"))? {
            if let Some(found) = overdue.captures(&x) {
                late.push(json!({"title": found[0], "due": found[1]}));
            }
        }
    }
    // `row.get("task") or row["title"]`.
    let ident = |row: &Value| -> Result<String> {
        let key = if truthy(field(row, "task")) {
            "task"
        } else {
            "title"
        };
        need_str(row, key).map(str::to_owned)
    };
    let mut named = BTreeSet::new();
    for b in &late {
        let title = need_str(b, "title")?;
        let due = shown(Some(field(b, "due").ok_or_else(|| hand_over("due"))?))?;
        let line = groups.at(pm_text::label(b, title, &ticket));
        line.parts.late.push(format!(
            "{} (due {due})",
            pm_text::plain_hiding(title, 70, &ticket, &terms)
        ));
        line.tasks.push(task_of(b));
        named.insert(ident(b)?);
    }

    let mut plan = rows(field(details, "later_today"))?;
    if planned.is_empty() {
        let suffix = Re::new(r" \((?:project next step|added by .*)\)$", false);
        for x in strings(field(d, "planned"))? {
            let title = x.split_once(' ').map_or(x.as_str(), |(_, rest)| rest);
            plan.push(json!({"title": suffix.sub(title, "")}));
        }
    } else {
        plan.extend(planned);
    }
    for p in &plan {
        if named.contains(&ident(p)?) {
            continue;
        }
        let title = need_str(p, "title")?;
        let plain = pm_text::plain_hiding(title, 70, &ticket, &terms);
        if plain.is_empty() {
            continue;
        }
        let line = groups.at(pm_text::label(p, title, &ticket));
        line.parts.next.push(plain);
        line.tasks.push(task_of(p));
    }

    let day = day_of(d)?;
    if let Some(day) = day {
        let wanted = day.to_string();
        for t in impact::tasks(root)? {
            let measured = map(&t, "measured_impact");
            if truthy(Some(measured)) && !measured.is_object() {
                return Err(raises(impact::CRASH));
            }
            let at = field(measured, "at").map_or(Ok(String::new()), |at| shown(Some(at)))?;
            if at.chars().take(10).collect::<String>() != wanted
                || !truthy(field(measured, "result"))
            {
                continue;
            }
            let title = need_str(&t, "title")?;
            let label = pm_text::label(&json!({"project": ""}), title, &ticket);
            let line = groups.at(label);
            // Python joins the results of a line, so each must be text.
            if field(measured, impact::NOT_TEXT).is_some() {
                return Err(raises(impact::CRASH));
            }
            line.parts
                .impact
                .push(need_str(measured, "result")?.to_owned());
            line.tasks.push(Some(t));
        }
    }

    let mut rank = BTreeMap::new();
    for entry in ranked {
        let place = field(entry, "rank").and_then(Value::as_i64);
        rank.insert(
            need_str(entry, "name")?.to_owned(),
            place.ok_or_else(|| hand_over("rank"))?,
        );
    }
    let mut order = groups.0;
    order.sort_by_cached_key(|(name, line)| match rank.get(name) {
        Some(place) => (0, *place, String::new()),
        None if name.is_empty() => (2, 0, String::new()),
        None => (1, -line.size(), name.clone()),
    });
    let mut lines = Vec::new();
    let mut notes = BTreeMap::new();
    for (name, line) in &order {
        let written = log_detail::line(name, &line.parts, &ticket, &terms)?;
        if written.is_empty() {
            continue;
        }
        lines.push(written);
        let tasks = line.tasks.iter().map(Option::as_ref).collect::<Vec<_>>();
        let label = if name.is_empty() { "Other" } else { name };
        notes.insert(label.to_owned(), log_detail::why(name, &tasks, &rank)?);
    }
    if lines.is_empty() {
        lines.push("Nothing recorded yet.".into());
    }
    if let Some(day) = day {
        lines.extend(view::report_lines(root, day, is_workday)?);
    }
    Ok((lines, notes))
}

/// `_learned_pm_lines(lines, ranked, learned)`: the lessons shape every
/// line but yesterday's promises, which stay last.
pub fn learned_lines(
    root: &Path,
    lines: &[String],
    ranked: &[Value],
    learned: Option<&Value>,
) -> Result<Vec<String>> {
    let loaded;
    let learned = match learned {
        Some(learned) => learned,
        None => {
            loaded = pm_learn::rules(root, None)?;
            &loaded
        }
    };
    let (protected, normal): (Vec<String>, Vec<String>) = lines
        .iter()
        .cloned()
        .partition(|line| line.starts_with(PROMISE));
    let names = ranked
        .iter()
        .map(|entry| need_str(entry, "name").map(str::to_owned))
        .collect::<Result<BTreeSet<_>>>()?;
    let mut out = pm_learn::apply(&normal, &names, learned);
    out.extend(protected);
    Ok(out)
}

/// `pm_lines(d, learn)`.
pub fn lines(
    root: &Path,
    d: &Value,
    ranked: &[Value],
    is_workday: Workdays,
    learn: bool,
) -> Result<Vec<String>> {
    let (lines, _) = build(root, d, ranked, is_workday)?;
    if !learn {
        return Ok(lines);
    }
    learned_lines(root, &lines, ranked, None)
}

/// `_why_shown(draft, notes, learned, saved=saved)`.
pub fn why_shown(
    draft: &str,
    notes: &BTreeMap<String, String>,
    learned: &Value,
    saved: Option<&str>,
) -> Result<Vec<Value>> {
    let mut raw_labels = BTreeMap::<String, Vec<&String>>::new();
    for (old, new) in map(learned, "rename").as_object().into_iter().flatten() {
        raw_labels.entry(text(Some(new))).or_default().push(old);
    }
    let mut generated = BTreeMap::new();
    let mut in_order = Vec::new();
    for line in splitlines(draft) {
        let (label, _) = pm_learn::split(&line);
        let note = match raw_labels.get(&label) {
            // Python takes the last of the labels renamed alike; that order
            // is lost here, so their notes must agree.
            Some(olds) => {
                let note = notes.get(olds[0]);
                if olds.iter().any(|old| notes.get(*old) != note) {
                    return Err(hand_over("two labels renamed alike"));
                }
                note
            }
            None => notes.get(&label),
        };
        if let Some(note) = note.filter(|note| !note.is_empty()) {
            generated.insert(line.clone(), json!({"label": label, "note": note}));
        }
        in_order.push(line);
    }
    let Some(saved) = saved.filter(|saved| !saved.is_empty()) else {
        return Ok(in_order
            .iter()
            .filter_map(|line| generated.get(line).cloned())
            .collect());
    };
    let mut out = Vec::new();
    for raw in splitlines(saved) {
        let line = strip(&raw);
        let title = strip(line.trim_start_matches(['-', '•', '◦', ' ']));
        let heading = title
            .trim_matches(['#', '*', '_', ' '])
            .trim_end_matches(':');
        let heading = casefold_full(heading.trim_matches(['*', '_', ' ']));
        if title.is_empty() || heading == "today" || heading == "tomorrow" {
            continue;
        }
        let note = match generated.get(line) {
            Some(bound) => bound["note"].clone(),
            None => json!(format!("Not sure: {}.", log_detail::NO_IMPACT)),
        };
        out.push(json!({"label": title, "note": note}));
    }
    Ok(out)
}

/// What `pm_report` reads besides the day and the data root.
pub struct Settings<'a> {
    /// `config.get("pm_report_title")`.
    pub title: &'a str,
    /// `config.get("pm_send_via")`.
    pub via: &'a str,
    /// `config.get("pm_slack")` or `config.get("pm_email")`, as `via` says.
    pub to: &'a str,
    /// `_slack_source()` found a source.
    pub slack_source: bool,
    /// `ladder_grade.target()`.
    pub ladder: (&'a str, &'a str),
}

/// `pm_report(d)`.
pub fn report(
    root: &Path,
    d: &Value,
    settings: &Settings,
    ranked: &[Value],
    is_workday: Workdays,
) -> Result<Value> {
    let drafted = draft(root, d, settings, ranked, is_workday)?;
    drafted.remember(root)?;
    let updated = drafted.updated_at(root)?;
    let mut answer = drafted.answer;
    answer["updated_at"] = json!(updated);
    Ok(answer)
}

/// `pm_report(d)` with every check made and nothing written, for a caller
/// with writes of its own to make between the checks and the answer.
pub struct Drafted {
    /// The answer, with `updated_at` still empty.
    pub answer: Value,
    day: String,
    raw: String,
    text: String,
    /// The file `updated_at` reads, under the data folder.
    kept: String,
}

impl Drafted {
    /// The only write of `pm_report`.
    pub fn remember(&self, root: &Path) -> Result<()> {
        pm_learn::remember(root, &self.day, &self.raw, &self.text)?;
        Ok(())
    }

    /// When the shown text last changed: read after the day log is saved.
    pub fn updated_at(&self, root: &Path) -> Result<String> {
        Ok(log_parts::written_at(
            &root.join(&self.kept),
            careerbrew_feed::local_zone(),
        )?)
    }
}

/// Check the exact text to send against the records used to build the day.
pub fn checks_for_day(body: &str, d: &Value, ranked: &[Value]) -> Result<Vec<pm_checks::Check>> {
    let mut done = Vec::new();
    let groups = map(d, "done").as_object().cloned().unwrap_or_default();
    // `content_checks` iterates every group, not only `PM_GROUPS`.
    if groups.values().any(not_iterable) {
        return Err(raises("a done group"));
    }
    let order = ["Shipped", "Meetings", "Notes", "Other work"];
    if groups.keys().any(|name| !order.contains(&name.as_str())) {
        return Err(hand_over("an unknown group"));
    }
    for name in order {
        done.push((name.to_owned(), strings(groups.get(name))?));
    }
    let mut details = Vec::new();
    for group in map(map(d, "details"), "done")
        .as_object()
        .into_iter()
        .flat_map(Map::values)
    {
        details.extend(rows(Some(group))?);
    }
    Ok(pm_checks::content_checks_for(body, &done, &details, ranked))
}

/// The checks of `report`.
pub fn draft(
    root: &Path,
    d: &Value,
    settings: &Settings,
    ranked: &[Value],
    is_workday: Workdays,
) -> Result<Drafted> {
    draft_in(
        root,
        d,
        settings,
        ranked,
        is_workday,
        StagedInputs::default(),
    )
}

/// Build a draft from the records about to be saved by an Inbox decision.
pub fn draft_in(
    root: &Path,
    d: &Value,
    settings: &Settings,
    ranked: &[Value],
    is_workday: Workdays,
    staged: StagedInputs<'_>,
) -> Result<Drafted> {
    let day = need_str(d, "day")?;
    iso_day(day)?;
    // The build takes lock files, and a refusal must leave no new file.
    let history = careerbrew_feed::read_jsonl(root, pm_learn::HISTORY)?;
    let learned = pm_learn::rules(root, Some(&history))?;
    let (raw, notes) = build_in(root, d, ranked, is_workday, staged)?;
    let raw = pm_hints::arrange(root, day, ranked, raw);
    let draft = learned_lines(root, &raw, ranked, Some(&learned))?.join("\n");
    let edit = format!("day/pm-{day}.md");
    let saved = store_read_text(root, &edit)?.filter(|saved| !saved.is_empty());
    let kept = match saved {
        Some(_) => edit,
        None => format!("day/log-{day}.md"),
    };
    let body = saved.as_deref().unwrap_or(&draft);
    let normal = raw
        .iter()
        .filter(|line| !line.starts_with(PROMISE))
        .cloned()
        .collect::<Vec<_>>();
    let (left_out, cut_context) =
        pm_learn::cut_projection(root, &normal, body, &learned, &history)?;
    let ladder = log_parts::ladder(body, settings.ladder.0, settings.ladder.1)
        .map_err(|error| hand_over(&format!("ladder: {}", error.class)))?;

    let checks = checks_for_day(body, d, ranked)?
        .into_iter()
        .chain(pm_hints::for_day(root, day, body))
        .map(|check| json!({"rule": check.rule, "line": check.line, "fix": check.fix}))
        .collect::<Vec<_>>();
    let why = why_shown(&draft, &notes, &learned, saved.as_deref())?;
    let answer = json!({
        "subject": format!("{} {day}", settings.title),
        "body": body,
        "draft": draft,
        "edited": saved.is_some(),
        "updated_at": "",
        "via": settings.via,
        "slack_configured": settings.via == "slack" && settings.slack_source,
        "to": settings.to,
        "left_out": left_out,
        "cut_context": cut_context,
        "ladder": ladder,
        "why": why,
        "checks": checks,
    });
    Ok(Drafted {
        answer,
        day: day.to_owned(),
        raw: raw.join("\n"),
        text: draft,
        kept,
    })
}
