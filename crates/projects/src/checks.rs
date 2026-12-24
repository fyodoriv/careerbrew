//! Recurring checks (US-138): when each last ran, what it found and what is
//! still pending.
//!
//! The owner's checks live in `work/checks.yaml`, encrypted like the other
//! work records. A plugin's `provides: checks:` files add more. Those are data
//! only: an entry with any other key is skipped, so none can name a command.

use crate::{read_yaml, write_yaml, ProjectError, Result};
use careerbrew_vault::canon::Canon;
use chrono::{Days, Months, NaiveDate};
use serde_json::{json, Map, Value};
use std::path::Path;

pub const FILE: &str = "work/checks.yaml";
pub const KEEP_RUNS: usize = 20;
const MAX_NAME: usize = 80;
const MAX_TEXT: usize = 500;
const MAX_PENDING: usize = 20;
const DEFINITION: &[&str] = &["every", "about", "link", "project"];

/// Where a check stands. The order is the order of the rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Overdue,
    Due,
    Never,
    Ok,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            State::Overdue => "overdue",
            State::Due => "due",
            State::Never => "never",
            State::Ok => "ok",
        }
    }
}

/// One check with its last run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub state: State,
    pub every: String,
    pub last: Option<NaiveDate>,
    pub next_due: Option<NaiveDate>,
    pub result: String,
    pub pending: Vec<String>,
    pub evidence: String,
    pub about: String,
    pub link: String,
    pub project: String,
    /// The plugin that ships the check, or empty.
    pub plugin: String,
}

impl Row {
    /// The row as `--json` and `/api/checks` give it. Without `show` it holds
    /// no free text but the name: results and pending items are business data.
    pub fn json(&self, show: bool) -> Value {
        let day = |value: Option<NaiveDate>| value.map_or(Value::Null, |d| json!(d.to_string()));
        let mut row = json!({
            "name": self.name,
            "state": self.state.word(),
            "every": self.every,
            "last": day(self.last),
            "next_due": day(self.next_due),
            "pending_count": self.pending.len(),
            "line": due_line(self),
        });
        if show {
            row["result"] = json!(self.result);
            row["pending"] = json!(self.pending);
            row["evidence"] = json!(self.evidence);
            row["about"] = json!(self.about);
            row["link"] = json!(self.link);
            row["project"] = json!(self.project);
            row["plugin"] = json!(self.plugin);
        }
        row
    }
}

/// The checks as they stand, and how many plugin entries or files were skipped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Listing {
    pub rows: Vec<Row>,
    pub skipped: usize,
}

fn problem(message: impl Into<String>) -> ProjectError {
    ProjectError::new("CheckError", message)
}

fn word(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// One trimmed line of at most `max` characters.
fn line(value: &str, what: &str, max: usize) -> Result<String> {
    let value = value.trim();
    if value.chars().any(char::is_control) || value.chars().count() > max {
        return Err(problem(format!(
            "{what} must be one line of at most {max} characters"
        )));
    }
    Ok(value.to_owned())
}

/// `1d`, `2w`, `1m` or `1y` after `from`.
pub fn next_day(from: NaiveDate, every: &str) -> Option<NaiveDate> {
    let unit = every.chars().last()?;
    let number = every.strip_suffix(unit)?;
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let count: u32 = number.parse().ok().filter(|n| (1..=999).contains(n))?;
    match unit {
        'd' => from.checked_add_days(Days::new(u64::from(count))),
        'w' => from.checked_add_days(Days::new(u64::from(count) * 7)),
        'm' => from.checked_add_months(Months::new(count)),
        'y' => from.checked_add_months(Months::new(count * 12)),
        _ => None,
    }
}

fn day_of(value: Option<&Value>) -> Option<NaiveDate> {
    value.and_then(Value::as_str)?.parse().ok()
}

/// The owner's stored records. A file of another shape is an error, so that no
/// write replaces what this cannot read.
fn stored(root: &Path) -> Result<Vec<Value>> {
    let data = read_yaml(root, FILE, json!({"checks": []}))?;
    data.get("checks")
        .and_then(Value::as_array)
        .filter(|rows| {
            rows.iter()
                .all(|row| row.get("name").is_some_and(Value::is_string))
        })
        .cloned()
        .ok_or_else(|| {
            problem(
                "work/checks.yaml is not a list of checks: careerbrew data edit work/checks.yaml",
            )
        })
}

fn runs(record: &Value) -> Vec<Value> {
    record
        .get("runs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// A plugin's entry, or None when it holds anything but check data.
fn plugin_entry(entry: &Value) -> Option<Map<String, Value>> {
    let entry = entry.as_object()?;
    for (key, value) in entry {
        let fine = match key.as_str() {
            "name" => value
                .as_str()
                .is_some_and(|v| !v.trim().is_empty() && line(v, "name", MAX_NAME).is_ok()),
            "every" => value
                .as_str()
                .is_some_and(|v| next_day(NaiveDate::default(), v).is_some()),
            "about" | "link" | "project" => value
                .as_str()
                .is_some_and(|v| line(v, key, MAX_TEXT).is_ok()),
            "last_known" => value.as_object().is_some_and(|known| {
                day_of(known.get("at")).is_some()
                    && known.iter().all(|(key, value)| match key.as_str() {
                        "at" => true,
                        "result" | "evidence" => value
                            .as_str()
                            .is_some_and(|v| line(v, key, MAX_TEXT).is_ok()),
                        _ => false,
                    })
            }),
            _ => false,
        };
        if !fine {
            return None;
        }
    }
    (entry.contains_key("name") && entry.contains_key("every")).then(|| entry.clone())
}

/// (plugin, entry) for one check a plugin ships.
type Shipped = (String, Map<String, Value>);

/// The checks the installed plugins ship, and the count of entries and files
/// that could not be used.
fn shipped(root: &Path) -> (Vec<Shipped>, usize) {
    let mut found = Vec::new();
    let mut skipped = 0;
    if !careerbrew_setup::plugins::lock_path(root).exists() {
        return (found, skipped);
    }
    let files = careerbrew_setup::redaction::installed()
        .and_then(|plugins| careerbrew_setup::redaction::plugin_resources(&plugins, "checks"));
    let Some(files) = files else {
        return (found, 1);
    };
    for (origin, file) in files {
        let entries = std::fs::read_to_string(file)
            .ok()
            .and_then(|text| careerbrew_vault::json_yaml::yaml_read(&text).ok())
            .map(|canon| careerbrew_setup::value::from_canon(&canon));
        let Some(entries) = entries
            .as_ref()
            .and_then(|data| data.get("checks"))
            .and_then(Value::as_array)
        else {
            skipped += 1;
            continue;
        };
        for entry in entries {
            match plugin_entry(entry) {
                Some(entry) => found.push((origin.clone(), entry)),
                None => skipped += 1,
            }
        }
    }
    (found, skipped)
}

fn row(
    name: String,
    own: Option<&Value>,
    plugin: Option<&Shipped>,
    today: NaiveDate,
) -> Option<Row> {
    let shipped = plugin.map(|(_, entry)| Value::Object(entry.clone()));
    let field = |key: &str| {
        own.map(|record| word(record, key))
            .filter(|value| !value.is_empty())
            .or_else(|| shipped.as_ref().map(|entry| word(entry, key)))
            .unwrap_or_default()
    };
    let every = field("every");
    // A run of a plugin's check outlives the plugin; alone it is no check.
    if every.is_empty() {
        return None;
    }
    let mut history = own.map(runs).unwrap_or_default();
    // The plugin's `last_known` counts only until the first `done`.
    if history.is_empty() {
        history.extend(shipped.as_ref().and_then(|e| e.get("last_known")).cloned());
    }
    let latest = history
        .iter()
        .filter_map(|run| Some((day_of(run.get("at"))?, run)))
        .max_by_key(|(at, _)| *at);
    let last = latest.map(|(at, _)| at);
    let next_due = last.and_then(|at| next_day(at, &every));
    let state = match (last, next_due) {
        (None, _) => State::Never,
        (_, Some(due)) if due < today => State::Overdue,
        (_, Some(due)) if due == today => State::Due,
        _ => State::Ok,
    };
    let run = latest.map(|(_, run)| run);
    Some(Row {
        state,
        last,
        next_due,
        result: run.map(|r| word(r, "result")).unwrap_or_default(),
        evidence: run.map(|r| word(r, "evidence")).unwrap_or_default(),
        pending: run
            .and_then(|r| r.get("pending"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect(),
        about: field("about"),
        link: field("link"),
        project: field("project"),
        plugin: plugin.map(|(origin, _)| origin.clone()).unwrap_or_default(),
        every,
        name,
    })
}

/// Every check, the most overdue first. The owner's own fields win over a
/// plugin's; of two plugins with one name the first wins.
pub fn list(root: &Path, today: NaiveDate) -> Result<Listing> {
    let own = stored(root)?;
    let (shipped, skipped) = shipped(root);
    let mut rows: Vec<Row> = Vec::new();
    let names = own
        .iter()
        .map(|record| word(record, "name"))
        .chain(shipped.iter().map(|(_, entry)| {
            entry
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        }));
    for name in names {
        if rows.iter().any(|row| same(&row.name, &name)) {
            continue;
        }
        let record = own.iter().find(|r| same(&word(r, "name"), &name));
        let plugin = shipped.iter().find(|(_, entry)| {
            entry
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|other| same(other, &name))
        });
        rows.extend(row(name.trim().to_owned(), record, plugin, today));
    }
    rows.sort_by(|a, b| {
        (a.state, a.next_due, a.name.to_lowercase()).cmp(&(
            b.state,
            b.next_due,
            b.name.to_lowercase(),
        ))
    });
    Ok(Listing { rows, skipped })
}

/// The checks that wait for a run: overdue, due today or never run.
pub fn due(root: &Path, today: NaiveDate) -> Result<Vec<Row>> {
    let mut rows = list(root, today)?.rows;
    rows.retain(|row| row.state != State::Ok);
    Ok(rows)
}

/// One line per waiting check, with no result and no pending text. A list that
/// cannot be read gives one line that says so.
pub fn due_lines(root: &Path, today: NaiveDate) -> Vec<String> {
    let Ok(rows) = due(root, today) else {
        return vec!["the check list could not be read: careerbrew work check list".to_owned()];
    };
    rows.iter().map(due_line).collect()
}

/// `check overdue: <name> (due <day>), 2 pending`
pub fn due_line(row: &Row) -> String {
    let when = match row.next_due {
        Some(day) if row.state != State::Never => format!("due {day}"),
        _ => "never run".to_owned(),
    };
    let pending = match row.pending.len() {
        0 => String::new(),
        n => format!(", {n} pending"),
    };
    format!("check {}: {} ({when}){pending}", row.state.word(), row.name)
}

/// A day plan with `recurring_checks`: names, states and counts, never a result
/// or a pending text. Unchanged when no check waits. None for a plan that is
/// not a map.
pub fn in_plan(record: Canon, due: &[Row]) -> Option<Canon> {
    let Canon::Map(mut pairs) = record else {
        return None;
    };
    if !due.is_empty() {
        let key = "recurring_checks";
        pairs.retain(|(k, _)| !matches!(k, Canon::Str(k) if k == key));
        let at = pairs
            .iter()
            .position(|(k, _)| matches!(k, Canon::Str(k) if k.as_str() > key))
            .unwrap_or(pairs.len());
        let rows = Value::Array(due.iter().map(|row| row.json(false)).collect());
        let value = careerbrew_setup::value::to_canon(&rows);
        pairs.insert(at, (Canon::Str(key.into()), value));
    }
    Some(Canon::Map(pairs))
}

/// `in_plan` for the checks that wait on `day`. A list that cannot be read adds
/// nothing here; the day log and `work check list` say so.
pub fn add_to_plan(record: Canon, root: &Path, day: &str) -> Option<Canon> {
    let due = day.parse().ok().and_then(|day| due(root, day).ok());
    in_plan(record, &due.unwrap_or_default())
}

/// Changes the stored records under their lock.
fn change<T>(root: &Path, edit: impl FnOnce(&mut Vec<Value>) -> Result<T>) -> Result<T> {
    let _lock = careerbrew_vault::lock::acquire_parent(&root.join(FILE))?;
    let mut records = stored(root)?;
    let answer = edit(&mut records)?;
    write_yaml(root, FILE, &json!({ "checks": records }))?;
    Ok(answer)
}

fn position(records: &[Value], name: &str) -> Option<usize> {
    records
        .iter()
        .position(|record| same(&word(record, "name"), name))
}

/// What `add` saves. An empty text keeps what the check already has.
#[derive(Debug, Default)]
pub struct Definition<'a> {
    pub name: &'a str,
    pub every: &'a str,
    pub about: &'a str,
    pub link: &'a str,
    pub project: &'a str,
}

/// Defines a check, or changes one. True when it is new.
pub fn add(root: &Path, given: &Definition) -> Result<bool> {
    let name = line(given.name, "the name", MAX_NAME)?;
    if name.is_empty() {
        return Err(problem("the name is empty"));
    }
    if next_day(NaiveDate::default(), given.every).is_none() {
        return Err(problem(
            "--every takes a number and d, w, m or y, such as 1w",
        ));
    }
    let values = [given.every, given.about, given.link, given.project];
    let mut fields = Vec::new();
    for (key, value) in DEFINITION.iter().zip(values) {
        let value = line(value, key, MAX_TEXT)?;
        if !value.is_empty() {
            fields.push((*key, value));
        }
    }
    change(root, |records| {
        let at = position(records, &name);
        let index = at.unwrap_or_else(|| {
            records.push(json!({"name": name, "runs": []}));
            records.len() - 1
        });
        for (key, value) in fields {
            records[index][key] = json!(value);
        }
        Ok(at.is_none())
    })
}

/// Records a run and keeps the last `KEEP_RUNS`. Returns the next due day.
pub fn done(
    root: &Path,
    name: &str,
    at: NaiveDate,
    result: &str,
    pending: &[String],
    today: NaiveDate,
) -> Result<Option<NaiveDate>> {
    let name = line(name, "the name", MAX_NAME)?;
    if at > today {
        return Err(problem("--at is a day after today"));
    }
    let result = line(result, "--result", MAX_TEXT)?;
    if pending.len() > MAX_PENDING {
        return Err(problem(format!("at most {MAX_PENDING} --pending items")));
    }
    let pending = pending
        .iter()
        .map(|item| line(item, "--pending", MAX_TEXT))
        .collect::<Result<Vec<_>>>()?;
    let known = list(root, today)?
        .rows
        .into_iter()
        .find(|row| same(&row.name, &name))
        .ok_or_else(|| {
            problem(format!(
                "no check named {name}: careerbrew work check add \"{name}\" --every 1w"
            ))
        })?;
    change(root, |records| {
        let index = position(records, &name).unwrap_or_else(|| {
            records.push(json!({"name": known.name, "runs": []}));
            records.len() - 1
        });
        let mut history = runs(&records[index]);
        history.sort_by_key(|run| day_of(run.get("at")));
        // A run older than all the runs kept would be recorded and dropped at once.
        let oldest = history.len().checked_sub(KEEP_RUNS);
        if oldest.is_some_and(|first| day_of(history[first].get("at")) > Some(at)) {
            return Err(problem(format!(
                "--at is older than the {KEEP_RUNS} runs kept, so it is not recorded"
            )));
        }
        history.push(json!({"at": at.to_string(), "result": result, "pending": pending}));
        history.sort_by_key(|run| day_of(run.get("at")));
        let extra = history.len().saturating_sub(KEEP_RUNS);
        history.drain(..extra);
        let latest = history.last().and_then(|run| day_of(run.get("at")));
        records[index]["runs"] = Value::Array(history);
        Ok(latest.and_then(|day| next_day(day, &known.every)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn shipped_check(last: &str) -> (String, Map<String, Value>) {
        let entry = json!({"name": "parity check", "every": "1w",
            "last_known": {"at": last, "result": "2 gaps", "evidence": "doc 4"}});
        ("plugin:acme".to_owned(), plugin_entry(&entry).unwrap())
    }

    #[test]
    fn intervals_count_days_weeks_months_and_years() {
        let from = day("2026-01-31");
        assert_eq!(next_day(from, "1d"), Some(day("2026-02-01")));
        assert_eq!(next_day(from, "2w"), Some(day("2026-02-14")));
        assert_eq!(next_day(from, "1m"), Some(day("2026-02-28")));
        assert_eq!(next_day(from, "1y"), Some(day("2027-01-31")));
        for bad in ["", "w", "0d", "1000d", "1h", "-1w", "+1w", "1 w"] {
            assert_eq!(next_day(from, bad), None, "{bad}");
        }
    }

    #[test]
    fn a_plugin_entry_is_data_only() {
        for bad in [
            json!({"name": "x", "every": "1w", "verify": "rm -rf ."}),
            json!({"name": "x"}),
            json!({"name": "x", "every": "soon"}),
            json!({"name": "x", "every": "1w", "last_known": {"result": "no day"}}),
            json!({"name": "x", "every": "1w", "last_known": {"at": "2026-01-01", "run": "ls"}}),
        ] {
            assert!(plugin_entry(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn last_known_counts_only_until_the_first_done() {
        let plugin = shipped_check("2026-12-01");
        let seeded = row(
            "parity check".into(),
            None,
            Some(&plugin),
            day("2026-12-20"),
        )
        .unwrap();
        assert_eq!(
            (
                seeded.state,
                seeded.result.as_str(),
                seeded.evidence.as_str()
            ),
            (State::Overdue, "2 gaps", "doc 4")
        );
        let own = json!({"name": "parity check",
            "runs": [{"at": "2026-11-20", "result": "older run", "pending": ["a"]}]});
        let run = row(
            "parity check".into(),
            Some(&own),
            Some(&plugin),
            day("2026-12-20"),
        )
        .unwrap();
        assert_eq!(run.last, Some(day("2026-11-20")));
        assert_eq!(
            (run.result.as_str(), run.evidence.as_str()),
            ("older run", "")
        );
    }

    #[test]
    fn a_state_follows_the_next_due_day() {
        let plugin = shipped_check("2026-12-01");
        let state = |today| {
            row("p".into(), None, Some(&plugin), day(today))
                .unwrap()
                .state
        };
        assert_eq!(state("2026-12-07"), State::Ok);
        assert_eq!(state("2026-12-08"), State::Due);
        assert_eq!(state("2026-12-09"), State::Overdue);
        let fresh = json!({"name": "new", "every": "1d", "runs": []});
        let never = row("new".into(), Some(&fresh), None, day("2026-12-09")).unwrap();
        assert_eq!(never.state, State::Never);
        assert!(State::Overdue < State::Due && State::Never < State::Ok);
    }

    #[test]
    fn a_hidden_row_holds_no_result_and_no_pending_text() {
        let own = json!({"name": "metrics read", "every": "1w", "about": "canary-about",
            "runs": [{"at": "2026-12-01", "result": "canary-result", "pending": ["canary-item"]}]});
        let row = row("metrics read".into(), Some(&own), None, day("2026-12-20")).unwrap();
        let hidden = row.json(false).to_string();
        assert!(!hidden.contains("canary"), "{hidden}");
        assert_eq!(row.json(false)["pending_count"], 1);
        assert!(!due_line(&row).contains("canary"));
        assert_eq!(row.json(true)["result"], "canary-result");
    }
}
